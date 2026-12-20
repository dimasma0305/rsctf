use super::*;

/// Shared readers take the same keys and order as publication without
/// queuing a pool of waiters behind a roster change, reaper or rollout.
async fn authorized_reuse(
    st: &SharedState,
    caller: LiveParticipationIdentity<'_>,
    challenge: &game_challenge::Model,
) -> AppResult<sqlx::Transaction<'static, sqlx::Postgres>> {
    let mut tx = crate::utils::database::begin_sqlx_transaction(st.pg())
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    for key in [
        crate::services::live_roster::lock_key(caller.team_id),
        format!("shared-container:{}", challenge.id),
        crate::services::challenge_workloads::definition_lock_key(caller.game_id, challenge.id),
    ] {
        if !crate::utils::single_flight::try_acquire_transaction_advisory_lock_shared(&mut tx, &key)
            .await?
        {
            return Err(AppError::overloaded("Shared container is being updated", 1));
        }
    }
    if !player_container_request_is_eligible(
        &mut tx,
        caller,
        challenge.id,
        ContainerRequestMode::Shared,
    )
    .await?
    {
        return Err(AppError::Forbidden);
    }
    ensure_publication_definition_current(&mut tx, caller.game_id, challenge.id, challenge, None)
        .await?;
    Ok(tx)
}

/// A durable receipt proves a previous success, never current authorization.
/// Recheck the exact actor, backend publication and definition after waiting.
pub(crate) async fn authorize_receipt(
    st: &SharedState,
    caller: LiveParticipationIdentity<'_>,
    challenge: &game_challenge::Model,
    operation_id: Uuid,
    model: &ContainerInfoModel,
) -> AppResult<()> {
    let runtime = crate::services::challenge_workloads::resolve_runtime(st, challenge)?;
    let mut tx = authorized_reuse(st, caller, challenge).await?;
    let usable: bool = sqlx::query_scalar(
        r#"SELECT EXISTS(
            SELECT 1 FROM "PlayerContainerOperations" op
              JOIN "GameChallenges" ch ON ch.id=op.challenge_id AND ch.game_id=op.game_id
              JOIN "Containers" c ON c.id=ch.shared_container_id
             WHERE op.operation_id=$1 AND op.actor_user_id=$2 AND op.game_id=$3
               AND op.challenge_id=$4 AND op.participation_id IS NULL
               AND op.intent='Create' AND op.state='Succeeded' AND op.definition_fence=$5
               AND op.result->>'id'=$6 AND c.id::text=$6 AND c.status=$7
               AND c.expect_stop_at>statement_timestamp()
               AND NOT EXISTS (SELECT 1 FROM "ManagedContainerReapOperations" pending
                                WHERE pending.container_id=c.id AND pending.backend_id=c.container_id)
        )"#,
    )
    .bind(operation_id)
    .bind(caller.user_id)
    .bind(caller.game_id)
    .bind(challenge.id)
    .bind(runtime.publication_fence)
    .bind(&model.id)
    .bind(ContainerStatus::Running as i16)
    .fetch_one(&mut *tx).await.map_err(|error| AppError::internal(error.to_string()))?;
    tx.commit()
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    if !usable {
        return Err(AppError::conflict(
            "The shared instance changed. Refresh and retry.",
        ));
    }
    Ok(())
}

/// Port of RSCTF `GameInstanceRepository.GetOrCreateSharedContainer`. Engine
/// callers (`caller = None`) already own `shared-container:{challenge_id}`.
/// Player callers take that fence only for the short reuse/publication
/// transaction, never while probing or creating the external runtime. Unlike
/// RSCTF (`Flag = null`, static flag baked into the image), rsctf injects the
/// challenge's static flag as env.
pub(crate) async fn get_or_create_shared_container_locked(
    st: &SharedState,
    challenge: &game_challenge::Model,
    vpn_access_required: bool,
    caller: Option<LiveParticipationIdentity<'_>>,
    lifecycle_operation_id: Uuid,
    publication_id: Uuid,
    runtime_operation_id: Option<String>,
) -> AppResult<container::Model> {
    let container_policy =
        crate::services::container_policy::ContainerPolicy::load(st.pg()).await?;
    let game_id = challenge.game_id;
    let (challenge, workload, identity, publication_fence, legacy_image) =
        load_shared_definition_snapshot(st, game_id, challenge.id).await?;
    let player_operation = caller.map(|_| operations::ClaimedOperation {
        operation_id: lifecycle_operation_id,
        publication_id,
    });
    if let Some(operation) = player_operation.as_ref() {
        operations::bind_definition(st.pg(), operation, &publication_fence).await?;
    }

    if let Some(sid) = challenge.shared_container_id {
        if let Some(existing) = container::Entity::find_by_id(sid).one(&st.db).await? {
            if super::reaping::managed_reap_active(st.pg(), existing.id, &existing.container_id)
                .await?
            {
                return Err(AppError::overloaded(
                    "Shared container teardown is being reconciled",
                    2,
                ));
            }
            if crate::services::challenge_workloads::existing_runtime_is_reusable(
                st.containers.as_ref(),
                &existing.container_id,
                &existing.image,
                &identity,
                legacy_image.is_some(),
            )
            .await?
            {
                if let Some(caller) = caller {
                    let mut transaction = authorized_reuse(st, caller, &challenge).await?;
                    let stop_at = Utc::now()
                        + chrono::Duration::minutes(i64::from(container_policy.default_lifetime));
                    let refreshed = sqlx::query_scalar::<_, DateTime<Utc>>(
                        r#"UPDATE "Containers" container
                              SET expect_stop_at = GREATEST(container.expect_stop_at,$4)
                             FROM "GameChallenges" challenge
                            WHERE container.id = $1
                              AND container.container_id = $2
                              AND container.image = $3
                              AND container.status = $5
                              AND challenge.id = $6
                              AND challenge.shared_container_id = container.id
                              AND NOT EXISTS (SELECT 1 FROM "ManagedContainerReapOperations" pending
                                               WHERE pending.container_id=container.id
                                                 AND pending.backend_id=container.container_id)
                        RETURNING container.expect_stop_at"#,
                    )
                    .bind(sid)
                    .bind(&existing.container_id)
                    .bind(&identity)
                    .bind(stop_at)
                    .bind(ContainerStatus::Running as i16)
                    .bind(challenge.id)
                    .fetch_optional(&mut *transaction)
                    .await
                    .map_err(|error| AppError::internal(error.to_string()))?;
                    let Some(stop_at) = refreshed else {
                        transaction
                            .rollback()
                            .await
                            .map_err(|error| AppError::internal(error.to_string()))?;
                        return Err(AppError::conflict(
                            "Shared container ownership changed during provisioning",
                        ));
                    };
                    transaction
                        .commit()
                        .await
                        .map_err(|error| AppError::internal(error.to_string()))?;
                    let mut existing = existing;
                    existing.expect_stop_at = stop_at;
                    return Ok(existing);
                }
                let current = load_eligible_shared_challenge(st, challenge.id).await?;
                if current.shared_container_id != Some(sid) {
                    return Err(AppError::bad_request(
                        "Shared container ownership changed during provisioning",
                    ));
                }
                let stop_at = Utc::now()
                    + chrono::Duration::minutes(i64::from(container_policy.default_lifetime));
                let stop_at = existing.expect_stop_at.max(stop_at);
                let mut am: container::ActiveModel = existing.into();
                am.expect_stop_at = Set(stop_at);
                return Ok(am.update(&st.db).await?);
            }
            revoke_published_shared_container(
                st,
                challenge.id,
                existing.id,
                &existing.container_id,
            )
            .await?;
        }
    }

    let selected_static_flag = crate::services::challenge_workloads::load_selected_static_flag(
        st.pg(),
        challenge.id,
        challenge.challenge_type,
    )
    .await?;
    let flag = selected_static_flag.clone().unwrap_or_default();
    let ad_network = matches!(challenge.challenge_type, ChallengeType::KingOfTheHill)
        .then(crate::services::ad_vpn::services_network);
    let game_kind = crate::services::container::game_kind_for_challenge(challenge.challenge_type);
    let platform_proxy =
        crate::services::container_policy::container_port_mapping(st).await == "PlatformProxy";
    let is_proxy = crate::services::container::should_use_platform_proxy(
        game_kind,
        st.containers
            .profile_requires_proxy(challenge.runtime_profile.as_deref())?,
        platform_proxy,
        vpn_access_required,
    );
    let container_uuid = publication_id;
    let operation_id =
        runtime_operation_id.or_else(|| Some(format!("player-container:{lifecycle_operation_id}")));
    if let Some(operation) = player_operation.as_ref() {
        operations::mark_runtime_started(st.pg(), operation).await?;
    }
    let info = match workload {
        Some(spec) => {
            st.containers
                .create_workload(spec, operation_id, Some(flag), is_proxy)
                .await?
        }
        None => {
            st.containers
                .create(ContainerSpec {
                    runtime_profile: challenge.runtime_profile.clone(),
                    game_kind,
                    image: legacy_image
                        .clone()
                        .expect("a legacy definition has an immutable launch image"),
                    memory_limit: challenge.memory_limit.unwrap_or(64),
                    cpu_count: challenge.cpu_count.unwrap_or(1),
                    storage_limit: crate::services::container::storage_limit_or_default(
                        challenge.storage_limit,
                    ),
                    expose_port: challenge.expose_port.unwrap_or(80),
                    publish_port: true,
                    proxy_only: is_proxy,
                    env: Vec::new(),
                    flag: Some(flag),
                    ad_network,
                    allow_egress: challenge.ad_allow_egress,
                    control_plane_callback_ports: Vec::new(),
                    network_mode: challenge.network_mode.unwrap_or(NetworkMode::Open),
                    operation_id,
                })
                .await?
        }
    };
    crate::services::container::bridge_readiness::launched(st).await;
    if let Some(operation) = player_operation.as_ref() {
        operations::record_backend(st.pg(), operation, &info.id).await?;
    }

    let backend_id = info.id.clone();
    let now = Utc::now();
    let stop_at = now + chrono::Duration::minutes(i64::from(container_policy.default_lifetime));
    let mut transaction = crate::utils::database::begin_sqlx_transaction(st.pg())
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    let publication: AppResult<container::Model> = async {
        if let Some(caller) = caller {
            crate::utils::single_flight::acquire_transaction_advisory_lock_shared(
                &mut transaction,
                &crate::services::live_roster::lock_key(caller.team_id),
            )
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
            crate::utils::single_flight::acquire_transaction_advisory_lock(
                &mut transaction,
                &format!("shared-container:{}", challenge.id),
            )
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
        }
        crate::utils::single_flight::acquire_transaction_advisory_lock(
            &mut transaction,
            &crate::services::challenge_workloads::definition_lock_key(game_id, challenge.id),
        )
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
        ensure_publication_definition_current(
            &mut transaction,
            game_id,
            challenge.id,
            &challenge,
            selected_static_flag.as_deref(),
        )
        .await?;
        if let Some(caller) = caller {
            if !player_container_request_is_eligible(
                &mut transaction,
                caller,
                challenge.id,
                ContainerRequestMode::Shared,
            )
            .await?
            {
                return Err(AppError::Forbidden);
            }
        }
        super::publication::publish_challenge_container(
            &mut transaction,
            super::publication::ChallengePublication {
                owner: super::publication::ChallengeOwner::Shared(challenge.id),
                id: container_uuid,
                image: identity,
                runtime: info,
                is_proxy,
                start: now,
                stop: stop_at,
            },
        )
        .await
    }
    .await;
    let c = match publication {
        Ok(c) => c,
        Err(error) => {
            transaction.rollback().await.map_err(|rollback_error| {
                AppError::internal(format!("{error}; rollback failed: {rollback_error}"))
            })?;
            if let Err(destroy_error) = st.containers.destroy(&backend_id).await {
                tracing::warn!(%backend_id, error = %destroy_error, "unpublished shared container destroy failed");
            }
            return Err(error);
        }
    };
    if let Err(commit_error) = transaction.commit().await {
        let recovered = container::Entity::find_by_id(container_uuid)
            .one(&st.db)
            .await?
            .filter(|published| published.container_id == backend_id);
        if let Some(recovered) = recovered {
            return Ok(recovered);
        }
        if let Err(destroy_error) = st.containers.destroy(&backend_id).await {
            tracing::warn!(%backend_id, error = %destroy_error, "ambiguous shared container destroy failed");
        }
        return Err(AppError::internal(commit_error.to_string()));
    }
    Ok(c)
}
