//! A&D provisioning and durable reconcile application operations.
use super::service_lifecycle::{
    destroy_team_backend, destroy_team_backend_after_capture, retain_created_backend_identity,
};
use crate::app_state::SharedState;
use crate::models::data::{ad_team_service, game, game_challenge, participation};
use crate::services::container::{ContainerLiveness, ContainerResourceLimits, ContainerSpec};
use crate::services::game_config::load_game;
use crate::utils::enums::{ChallengeReviewStatus, ChallengeType, ParticipationStatus};
use crate::utils::error::{AppError, AppResult};
use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use uuid::Uuid;

pub(crate) fn ad_service_operation_id(
    reconcile_operation_id: Option<Uuid>,
    game_id: i32,
    participation_id: i32,
    challenge_id: i32,
) -> Option<String> {
    reconcile_operation_id.map(|operation_id| {
        format!("ad-ensure:{operation_id}:{game_id}:{participation_id}:{challenge_id}")
    })
}

fn is_manual_operation_conflict(error: &AppError, operation_id: Option<Uuid>) -> bool {
    operation_id.is_some() && matches!(error, AppError::Conflict(_))
}

fn should_provision_vpn(
    vpn_enabled: bool,
    game_active: bool,
    has_engine_challenge: bool,
    ensure_vpn: bool,
) -> bool {
    vpn_enabled && game_active && has_engine_challenge && ensure_vpn
}

fn should_reconcile_vpn(need_vpn: bool, has_managed_challenges: bool) -> bool {
    need_vpn || has_managed_challenges
}

fn should_ensure_network(reconcile_vpn: bool, topology_owner: bool) -> bool {
    reconcile_vpn && topology_owner
}

struct CurrentAdPair {
    participation: participation::Model,
    challenge: game_challenge::Model,
    hosted_image: Option<String>,
}

async fn current_ad_pair(
    st: &SharedState,
    game_id: i32,
    participation_id: i32,
    challenge_id: i32,
    self_hosted: bool,
) -> AppResult<Option<CurrentAdPair>> {
    let game_exists = sqlx::query_scalar::<_, bool>(
        r#"SELECT EXISTS (
             SELECT 1 FROM "Games"
              WHERE id = $1
                AND deletion_pending = FALSE
                AND end_time_utc >= clock_timestamp()
           )"#,
    )
    .bind(game_id)
    .fetch_one(st.pg())
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    if !game_exists {
        return Ok(None);
    }
    let participation = participation::Entity::find()
        .filter(participation::Column::Id.eq(participation_id))
        .filter(participation::Column::GameId.eq(game_id))
        .filter(participation::Column::Status.eq(ParticipationStatus::Accepted))
        .one(&st.db)
        .await?;
    let Some(participation) = participation else {
        return Ok(None);
    };
    let team_is_live = sqlx::query_scalar::<_, bool>(
        r#"SELECT EXISTS (
             SELECT 1 FROM "Teams"
              WHERE id = $1 AND deletion_pending = FALSE
           )"#,
    )
    .bind(participation.team_id)
    .fetch_one(st.pg())
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    if !team_is_live {
        return Ok(None);
    }
    let challenge = game_challenge::Entity::find()
        .filter(game_challenge::Column::Id.eq(challenge_id))
        .filter(game_challenge::Column::GameId.eq(game_id))
        .filter(game_challenge::Column::IsEnabled.eq(true))
        .filter(game_challenge::Column::ReviewStatus.eq(ChallengeReviewStatus::Active))
        .filter(game_challenge::Column::ChallengeType.eq(ChallengeType::AttackDefense))
        .one(&st.db)
        .await?;
    let Some(challenge) = challenge.filter(|challenge| challenge.ad_self_hosted == self_hosted)
    else {
        return Ok(None);
    };
    // A team's last published image survives a stopped workload and an
    // interrupted repair. A new or legacy service uses the organizer build.
    let pin = sqlx::query_scalar::<_, Option<String>>(
        r#"SELECT service.published_image_ref FROM "GameChallenges" challenge
           LEFT JOIN "AdTeamServices" service
             ON NOT challenge.ad_self_hosted AND service.challenge_id=challenge.id
            AND service.game_id=challenge.game_id AND service.participation_id=$3
          WHERE challenge.id=$1 AND challenge.game_id=$2 AND NOT challenge.deletion_pending"#,
    )
    .bind(challenge_id)
    .bind(game_id)
    .bind(participation_id)
    .fetch_optional(st.pg())
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let Some(pin) = pin else {
        return Ok(None);
    };
    let hosted_image = if self_hosted {
        None
    } else {
        let Ok(image) = crate::services::challenge_images::runtime_image_with_pin(
            st,
            &challenge,
            pin.as_deref(),
        ) else {
            return Ok(None);
        };
        Some(image)
    };
    Ok(Some(CurrentAdPair {
        participation,
        challenge,
        hosted_image,
    }))
}

async fn deactivate_stale_pair(
    st: &SharedState,
    participation_id: i32,
    challenge_id: i32,
) -> AppResult<()> {
    let service = ad_team_service::Entity::find()
        .filter(ad_team_service::Column::ParticipationId.eq(participation_id))
        .filter(ad_team_service::Column::ChallengeId.eq(challenge_id))
        .one(&st.db)
        .await?;
    let Some(service) = service else {
        return Ok(());
    };
    let backend_id = service.container_id.clone();
    crate::services::ad_vpn::deactivate_team_service(&st.db, service.id).await?;
    if let Some(backend_id) = backend_id {
        destroy_team_backend_after_capture(st, participation_id, challenge_id, &backend_id).await?;
    }
    Ok(())
}

pub(crate) async fn run_ad_reconcile_job(
    st: &SharedState,
    claimed: &crate::services::control_jobs::ClaimedControlJob,
    ensure_vpn: bool,
    ensure_koth: bool,
) -> AppResult<(i32, i32)> {
    let game_id = claimed.model.game_id;
    let game = load_game(st, game_id).await?;
    let (has_managed_ad, has_engine_challenge): (bool, bool) = sqlx::query_as(
        r#"SELECT
             EXISTS (
               SELECT 1 FROM "GameChallenges"
                WHERE game_id = $1 AND is_enabled = TRUE
                  AND review_status = $2 AND "Type" = $3
                  AND ad_self_hosted = FALSE
             ),
             EXISTS (
               SELECT 1 FROM "GameChallenges"
                WHERE game_id = $1 AND is_enabled = TRUE
                  AND review_status = $2 AND "Type" IN ($3, $4)
             )"#,
    )
    .bind(game_id)
    .bind(ChallengeReviewStatus::Active as i16)
    .bind(ChallengeType::AttackDefense as i16)
    .bind(ChallengeType::KingOfTheHill as i16)
    .fetch_one(st.pg())
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let need_vpn = should_provision_vpn(
        crate::services::ad_vpn::enabled(),
        game.is_active(Utc::now()),
        has_engine_challenge,
        ensure_vpn,
    );
    if should_ensure_network(should_reconcile_vpn(need_vpn, has_managed_ad), true) {
        st.containers
            .ensure_network(
                &crate::services::ad_vpn::services_network(),
                &crate::services::ad_vpn::services_cidr(),
            )
            .await?;
    }
    const PARTICIPATION_PAGE_SIZE: i64 = 64;
    let participation_total: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM "Participations" WHERE game_id = $1 AND status = $2"#,
    )
    .bind(game_id)
    .bind(ParticipationStatus::Accepted as i16)
    .fetch_one(st.pg())
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let progress_total = i32::try_from(participation_total.max(1)).unwrap_or(i32::MAX);
    crate::services::control_jobs::set_progress(
        st.pg(),
        claimed.model.id,
        claimed.lease_token,
        0,
        progress_total,
    )
    .await?;
    let mut cursor = 0;
    let mut launched = 0i32;
    let mut failures = 0i32;
    let mut examined = 0i32;
    let mut cancelled = false;
    loop {
        let participation_ids = sqlx::query_scalar::<_, i32>(
            r#"SELECT id FROM "Participations"
                WHERE game_id = $1 AND status = $2 AND id > $3
                ORDER BY id LIMIT $4"#,
        )
        .bind(game_id)
        .bind(ParticipationStatus::Accepted as i16)
        .bind(cursor)
        .bind(PARTICIPATION_PAGE_SIZE)
        .fetch_all(st.pg())
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
        if participation_ids.is_empty() {
            break;
        }
        for participation_id in participation_ids {
            if crate::services::control_jobs::cancellation_requested(
                st.pg(),
                claimed.model.id,
                claimed.lease_token,
            )
            .await?
            {
                cancelled = true;
                break;
            }
            cursor = participation_id;
            let (page_launched, page_failures) = ensure_ad_containers(
                st,
                &game,
                Some(participation_id),
                ensure_vpn,
                false,
                false,
                Some(claimed.model.operation_id),
            )
            .await?;
            launched = launched.saturating_add(page_launched);
            failures = failures.saturating_add(page_failures);
            examined = examined.saturating_add(1).min(progress_total);
            crate::services::control_jobs::set_progress(
                st.pg(),
                claimed.model.id,
                claimed.lease_token,
                examined,
                progress_total,
            )
            .await?;
        }
        if cancelled {
            break;
        }
    }
    if cancelled {
        return Ok((launched, failures));
    }
    if ensure_vpn || has_managed_ad {
        crate::services::ad_vpn::reconcile_for_deployment(&st.db).await?;
    }
    if ensure_koth {
        let (_, blocked) =
            crate::services::ad::koth_provisioning::ensure_koth_hills_with_operation(
                st,
                game.id,
                Some(claimed.model.operation_id),
            )
            .await?;
        failures = failures.saturating_add(blocked);
    }
    Ok((launched, failures))
}

pub(crate) async fn request_ad_reconcile_job(
    st: &SharedState,
    game_id: i32,
    ensure_vpn: bool,
    ensure_koth: bool,
) -> AppResult<crate::services::control_jobs::ControlJobModel> {
    let input = serde_json::json!({ "ensureVpn": ensure_vpn, "ensureKoth": ensure_koth });
    let fingerprint = crate::services::control_jobs::fingerprint(&input)?;
    let job = crate::services::control_jobs::enqueue(
        st.pg(),
        crate::services::control_jobs::ControlJobKind::AdReconcile,
        &format!("game:{game_id}"),
        game_id,
        None,
        uuid::Uuid::new_v4(),
        &fingerprint,
        input,
    )
    .await?;
    crate::services::control_jobs::merge_reconcile_input(
        st.pg(),
        job.id,
        serde_json::json!({ "ensureVpn": ensure_vpn, "ensureKoth": ensure_koth }),
    )
    .await?;
    let job = crate::services::control_jobs::get(st.pg(), job.id)
        .await?
        .ok_or_else(|| AppError::internal("queued reconcile job disappeared"))?;
    crate::services::control_jobs::kick(st.clone());
    Ok(job)
}

/// Reusable core of [`ad_ensure_containers`]: launch the platform-hosted A&D
/// service container for every (accepted team, self-hosted A&D challenge) that
/// doesn't already have a live one. Mirrors `ad_ensure_containers`'s original
/// selection exactly — `AttackDefense` challenges that are not `ad_self_hosted`
/// and have a successfully pinned runtime image. Returns `(launched, failures)`.
///
/// `only_participation` narrows the accepted-team set to a single participation
/// (used by the participation-accept path to bring up just the newly-accepted
/// team's boxes); `None` provisions every accepted team (the manual endpoint).
///
/// Best-effort (accept path only): when the container runtime is unreachable and
/// we're scoped to one participation, a placeholder `ad_team_service` row is
/// registered (no `container_id`, `Offline` status) so the team still appears in
/// the A&D grid — a later `EnsureContainers` pass fills in the live host:port.
/// The manual endpoint (`only_participation == None`) keeps its historical
/// skip-on-failure behavior and registers no row.
pub(crate) async fn ensure_ad_containers(
    st: &SharedState,
    game: &game::Model,
    only_participation: Option<i32>,
    // When false, skip the WireGuard hub setup/sync (network + per-team peers +
    // `configure_interface`, which FLUSHES wg0's addresses/peers and briefly
    // disrupts live tunnels). The per-tick container reconcile passes false — a
    // recreated service container never changes the team peer set, so touching wg0
    // every tick is pure churn. Team accept / manual ensure pass true.
    ensure_vpn: bool,
    // The round pipeline repairs A&D before checking, but KotH only after the
    // checker has persisted a dead-backend receipt for the published holder.
    ensure_koth: bool,
    // Durable event jobs page participants and finalize topology exactly once
    // after the final page. Direct one-team acceptance keeps the old immediate
    // finalization behavior.
    finalize_topology: bool,
    // A manual reconcile keeps one request identity across retries. Binding it
    // to each service lets Docker/Kubernetes adopt a container created before
    // a lost response or process crash instead of launching a duplicate.
    reconcile_operation_id: Option<Uuid>,
) -> AppResult<(i32, i32)> {
    let all_ad: Vec<game_challenge::Model> = game_challenge::Entity::find()
        .filter(game_challenge::Column::GameId.eq(game.id))
        .filter(game_challenge::Column::IsEnabled.eq(true))
        .filter(game_challenge::Column::ReviewStatus.eq(ChallengeReviewStatus::Active))
        .filter(game_challenge::Column::ChallengeType.eq(ChallengeType::AttackDefense))
        .all(&st.db)
        .await?;
    // RSCTF `AdSelfHosted` = BYOC: the TEAM hosts the service container and the
    // platform only relays. So the platform launches per-team containers ONLY for
    // platform-hosted (`!ad_self_hosted`) challenges that ship an image; BYOC
    // challenges get a container-less relay row the team fills via `Byoc/Setup`.
    let challenges: Vec<&game_challenge::Model> = all_ad
        .iter()
        .filter(|c| {
            !c.ad_self_hosted
                && c.container_image
                    .as_deref()
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false)
        })
        .collect();
    let byoc: Vec<&game_challenge::Model> = all_ad.iter().filter(|c| c.ad_self_hosted).collect();

    let mut parts_query = participation::Entity::find()
        .filter(participation::Column::GameId.eq(game.id))
        .filter(participation::Column::Status.eq(ParticipationStatus::Accepted));
    if let Some(pid) = only_participation {
        parts_query = parts_query.filter(participation::Column::Id.eq(pid));
    }
    let parts: Vec<participation::Model> = parts_query.all(&st.db).await?;

    let salt = crate::utils::flag_generator::team_hash_salt(&game.private_key);
    let mut launched = 0;
    let mut failures = 0;
    let has_koth = game_challenge::Entity::find()
        .filter(game_challenge::Column::GameId.eq(game.id))
        .filter(game_challenge::Column::IsEnabled.eq(true))
        .filter(game_challenge::Column::ReviewStatus.eq(ChallengeReviewStatus::Active))
        .filter(game_challenge::Column::ChallengeType.eq(ChallengeType::KingOfTheHill))
        .one(&st.db)
        .await?
        .is_some();
    let has_engine_challenge = !challenges.is_empty() || !byoc.is_empty() || has_koth;
    let need_vpn = should_provision_vpn(
        crate::services::ad_vpn::enabled(),
        game.is_active(Utc::now()),
        has_engine_challenge,
        ensure_vpn,
    );
    let reconcile_vpn = should_reconcile_vpn(need_vpn, !challenges.is_empty());

    // Create the isolated service network before peer/firewall reconciliation,
    // then retain the allocator-selected address so BYOC rows can never drift
    // from WireGuard cryptokey routing after a collision probe.
    if should_ensure_network(reconcile_vpn, finalize_topology) {
        st.containers
            .ensure_network(
                &crate::services::ad_vpn::services_network(),
                &crate::services::ad_vpn::services_cidr(),
            )
            .await?;
    }
    let mut vpn_addresses = std::collections::HashMap::new();
    if need_vpn {
        for p in &parts {
            let peer = crate::services::ad_vpn::ensure_peer_deferred(&st.db, game.id, p.id).await?;
            vpn_addresses.insert(p.id, peer.address);
        }
    }

    // BYOC (self-hosted) challenges: NO per-team relay container (that would spawn
    // O(teams × challenges) proxy containers on the host). Instead the platform
    // runs a SINGLE WireGuard hub and hands each team a stable /32 (the same one
    // `Ad/Vpn/Config` issues); the team runs its own container behind that /32 and
    // the checker/attack engine reaches it directly at `{team_/32}:{expose_port}`
    // over the one tunnel — O(1) containers regardless of team/challenge count.
    // We register the service pointed at that routable address (no container_id),
    // Offline until the team's checker first answers.
    if need_vpn {
        for c in &byoc {
            for p in &parts {
                let distributed = crate::services::ad::service_lifecycle::acquire_publication_lock(
                    st.pg(),
                    game.id,
                    p.id,
                    c.id,
                )
                .await?;
                let Some(CurrentAdPair {
                    participation: p,
                    challenge: c,
                    ..
                }) = current_ad_pair(st, game.id, p.id, c.id, true).await?
                else {
                    distributed.release().await?;
                    continue;
                };
                let existing = ad_team_service::Entity::find()
                    .filter(ad_team_service::Column::ParticipationId.eq(p.id))
                    .filter(ad_team_service::Column::ChallengeId.eq(c.id))
                    .one(&st.db)
                    .await?;
                let host = vpn_addresses.get(&p.id).cloned().ok_or_else(|| {
                    AppError::internal("Could not allocate the team's VPN address")
                })?;
                let port = c.expose_port.unwrap_or(80);
                match existing {
                    Some(row) => {
                        if (row.host.is_empty() || row.host == host)
                            && (row.host != host || row.port != port)
                        {
                            let mut active: ad_team_service::ActiveModel = row.into();
                            active.host = Set(host);
                            active.port = Set(port);
                            active.update(&st.db).await?;
                        }
                    }
                    None => {
                        ad_team_service::ActiveModel {
                            game_id: Set(game.id),
                            participation_id: Set(p.id),
                            challenge_id: Set(c.id),
                            host: Set(host),
                            port: Set(port),
                            status: Set(crate::utils::enums::AdCheckStatus::Offline as i16),
                            container_id: Set(None),
                            last_reset_at: Set(None),
                            ..Default::default()
                        }
                        .insert(&st.db)
                        .await?;
                    }
                }
                if current_ad_pair(st, game.id, p.id, c.id, true)
                    .await?
                    .is_none()
                {
                    deactivate_stale_pair(st, p.id, c.id).await?;
                }
                distributed.release().await?;
            }
        }
    }

    for c in &challenges {
        for p in &parts {
            let distributed = crate::services::ad::service_lifecycle::acquire_publication_lock(
                st.pg(),
                game.id,
                p.id,
                c.id,
            )
            .await?;
            let Some(CurrentAdPair {
                participation: p,
                challenge: c,
                hosted_image: Some(image),
            }) = current_ad_pair(st, game.id, p.id, c.id, false).await?
            else {
                distributed.release().await?;
                continue;
            };
            if let Some(reason) = super::runtime_readiness::challenge_block(st, &c) {
                reason.report(st, game.id, c.id);
                failures += 1;
                distributed.release().await?;
                continue;
            }
            let existing = ad_team_service::Entity::find()
                .filter(ad_team_service::Column::ParticipationId.eq(p.id))
                .filter(ad_team_service::Column::ChallengeId.eq(c.id))
                .one(&st.db)
                .await?;
            if let Some(unpublished) = existing
                .as_ref()
                .filter(|row| row.host.is_empty() && row.port == 0)
            {
                if super::reset::owns_unpublished_service(st.pg(), unpublished).await? {
                    distributed.release().await?;
                    continue;
                }
            }
            // A published address can be reused once a workload stops. Only
            // retire it on positive evidence from the owning runtime.
            let retired_backend = existing.as_ref().and_then(|s| s.container_id.as_deref());
            if let Some(cid) = retired_backend {
                let endpoint_is_published = existing
                    .as_ref()
                    .is_some_and(|service| !service.host.trim().is_empty() && service.port > 0);
                if endpoint_is_published {
                    match st.containers.inspect_liveness(cid).await {
                        Ok(ContainerLiveness::Stopped) => {}
                        Ok(ContainerLiveness::Running) => {
                            distributed.release().await?;
                            continue;
                        }
                        observation => {
                            tracing::warn!(challenge = c.id, participation = p.id, backend_id = %cid,
                                ?observation, "could not establish A&D workload liveness; keeping published endpoint");
                            failures += 1;
                            distributed.release().await?;
                            continue;
                        }
                    }
                }
                crate::services::ad_vpn::deactivate_team_service(
                    &st.db,
                    existing.as_ref().unwrap().id,
                )
                .await?;
                // The withdrawn address may already have been recycled. Keep
                // the backend ID and writable layer until the image is ready.
                let stage =
                    if crate::services::worker::WorkerHandle::from_backend_id(cid)?.is_some() {
                        Ok(())
                    } else {
                        st.containers
                            .profile_pull_image(c.runtime_profile.as_deref(), &image)
                            .await
                    };
                if let Err(error) = stage {
                    tracing::warn!(challenge = c.id, participation = p.id, backend_id = %cid,
                        %error, "could not stage A&D repair image; retaining old workload");
                    failures += 1;
                    distributed.release().await?;
                    continue;
                }
            }
            let team_hash =
                crate::utils::flag_generator::team_challenge_hash(&salt, c.id, &p.token);
            let operation_id = ad_service_operation_id(reconcile_operation_id, game.id, p.id, c.id);
            let prepared_flag =
                crate::services::ad_engine::ProvisionFlag::read(st.pg(), game.id, p.id, c.id)
                    .await?;
            let mut spec = ContainerSpec::ad_service(
                image.clone(),
                ContainerResourceLimits {
                    memory_limit: c.memory_limit.unwrap_or(256),
                    cpu_count: c.cpu_count.unwrap_or(1),
                    storage_limit: crate::services::container::storage_limit_or_default(
                        c.storage_limit,
                    ),
                },
                c.expose_port.unwrap_or(80),
                p.team_id,
                c.ad_allow_egress,
                String::new(),
            );
            spec.runtime_profile = c.runtime_profile.clone();
            spec.operation_id = operation_id;
            let remote = crate::services::challenge_images::remote_team_challenge(st, &c);
            let storage = if remote {
                Ok(())
            } else {
                crate::services::container::TeamStorage::configure(
                    st, &mut spec, game.id, p.id, c.id,
                )
                .await
            };
            if let Err(error) = storage {
                tracing::warn!(challenge = c.id, participation = p.id, %error, "could not prepare the team's registered storage");
                failures += 1;
                distributed.release().await?;
                if is_manual_operation_conflict(&error, reconcile_operation_id) {
                    return Err(error);
                }
                continue;
            }
            let seed = retired_backend.or(spec.operation_id.as_deref());
            let flag = match (remote, &prepared_flag.official, seed) {
                // The worker definition persists across scoring rounds. Only
                // its warmup seed belongs in the environment; official flags
                // are written and confirmed separately before publication.
                (true, _, _) => crate::utils::flag_generator::generate_retryable_ad_flag(
                    &team_hash,
                    &super::service_lifecycle::service_lock_key(p.id, c.id),
                ),
                (_, Some(flag), _) => Ok(flag.clone()),
                (_, None, Some(operation_id)) => {
                    crate::utils::flag_generator::generate_retryable_ad_flag(
                        &team_hash,
                        operation_id,
                    )
                }
                (_, None, None) => crate::utils::flag_generator::generate_ad_flag(),
            };
            let flag = match flag {
                Ok(flag) => flag,
                Err(error) => {
                    tracing::error!(challenge = c.id, %error, "A&D warmup flag generation failed");
                    failures += 1;
                    distributed.release().await?;
                    continue;
                }
            };
            spec.set_ad_launch_flag(flag, prepared_flag.official.is_some());
            if let Some((service, cid)) = existing.as_ref().zip(retired_backend) {
                match prepared_flag
                    .repair_data_volumes(st, service, &spec, cid)
                    .await
                {
                    Ok(Some(id)) => {
                        launched += 1;
                        distributed.release().await?;
                        if c.enable_traffic_capture {
                            crate::services::traffic::start_container_capture(st, &id).await?;
                        }
                        continue;
                    }
                    Err(error) => {
                        tracing::warn!(challenge = c.id, participation = p.id, backend_id = %cid,
                                %error, "could not recover A&D service data volumes");
                        failures += 1;
                        distributed.release().await?;
                        if is_manual_operation_conflict(&error, reconcile_operation_id) {
                            return Err(error);
                        }
                        continue;
                    }
                    Ok(None) => {}
                }
                destroy_team_backend_after_capture(st, p.id, c.id, cid).await?;
            }
            let created = if remote {
                if c.enable_traffic_capture || !crate::services::ad_vpn::enabled() {
                    Err(AppError::bad_request("Remote A&D requires the private VPN and a challenge without host packet capture"))
                } else {
                    crate::services::worker::WorkerContainerManager::new(st.worker_store.clone())
                        .place_team_service(&spec, p.id, c.id)
                        .await
                }
            } else {
                st.containers.create(spec).await
            };
            let info = match created {
                Ok(i) => i,
                Err(error) => {
                    let operation_conflict =
                        is_manual_operation_conflict(&error, reconcile_operation_id);
                    // Best-effort (accept path): register a container-less service
                    // row so the team shows in the grid without failing the accept.
                    // Gated on `only_participation` so the manual endpoint keeps its
                    // exact skip-on-failure behavior. Guarded on `existing.is_none()`
                    // so a re-accept never inserts a duplicate row.
                    if only_participation.is_some() && existing.is_none() {
                        ad_team_service::ActiveModel {
                            game_id: Set(game.id),
                            participation_id: Set(p.id),
                            challenge_id: Set(c.id),
                            host: Set(String::new()),
                            port: Set(0),
                            status: Set(crate::utils::enums::AdCheckStatus::Offline as i16),
                            container_id: Set(None),
                            last_reset_at: Set(None),
                            ..Default::default()
                        }
                        .insert(&st.db)
                        .await?;
                    }
                    if current_ad_pair(st, game.id, p.id, c.id, false)
                        .await?
                        .is_none()
                    {
                        deactivate_stale_pair(st, p.id, c.id).await?;
                    }
                    failures += 1;
                    distributed.release().await?;
                    if operation_conflict {
                        return Err(error);
                    }
                    continue;
                }
            };
            let backend_id = info.id.clone();
            let retained =
                retain_created_backend_identity(st.pg(), game.id, p.id, c.id, &backend_id).await;
            match retained {
                Ok(true) => {}
                Ok(false) => {
                    destroy_team_backend(st, p.id, c.id, &backend_id).await?;
                    distributed.release().await?;
                    continue;
                }
                Err(error) => {
                    if let Err(destroy_error) =
                        destroy_team_backend(st, p.id, c.id, &backend_id).await
                    {
                        tracing::error!(
                            backend_id = %backend_id,
                            %destroy_error,
                            "failed to destroy A&D backend whose retry identity could not be retained"
                        );
                    }
                    return Err(error);
                }
            }
            match current_ad_pair(st, game.id, p.id, c.id, false).await {
                Ok(Some(_)) => {}
                Ok(None) => {
                    crate::services::ad::service_lifecycle::rollback_created_backend(
                        st,
                        p.id,
                        c.id,
                        &backend_id,
                    )
                    .await?;
                    distributed.release().await?;
                    continue;
                }
                Err(error) => {
                    crate::services::ad::service_lifecycle::rollback_created_backend(
                        st,
                        p.id,
                        c.id,
                        &backend_id,
                    )
                    .await?;
                    return Err(error);
                }
            }
            let publication = crate::services::ad::service_lifecycle::ManagedBackendPublication {
                game_id: game.id,
                participation_id: p.id,
                challenge_id: c.id,
                host: &info.ip,
                port: info.port,
                backend_id: &backend_id,
                image_ref: &image,
            };
            if let Err(error) = prepared_flag
                .initialize(st, p.id, c.id, &backend_id, Some(&backend_id))
                .await
            {
                tracing::warn!(challenge = c.id, participation = p.id, %error, "A&D service flag initialization failed");
                crate::services::ad::service_lifecycle::rollback_created_backend(
                    st,
                    p.id,
                    c.id,
                    &backend_id,
                )
                .await?;
                failures += 1;
                distributed.release().await?;
                continue;
            }
            let persisted = prepared_flag.publish(st.pg(), publication).await;
            match persisted {
                Ok(true) => {}
                Ok(false) => {
                    crate::services::ad::service_lifecycle::rollback_created_backend(
                        st,
                        p.id,
                        c.id,
                        &backend_id,
                    )
                    .await?;
                    distributed.release().await?;
                    continue;
                }
                Err(error) => {
                    let rollback =
                        crate::services::ad::service_lifecycle::rollback_created_backend(
                            st,
                            p.id,
                            c.id,
                            &backend_id,
                        )
                        .await;
                    if let Err(rollback_error) = rollback {
                        tracing::error!(
                            backend_id = %backend_id,
                            %rollback_error,
                            "failed to destroy unpublished A&D container after persistence failure"
                        );
                    }
                    return Err(error);
                }
            }
            match current_ad_pair(st, game.id, p.id, c.id, false).await {
                Ok(Some(_)) => {}
                Ok(None) => {
                    crate::services::ad::service_lifecycle::rollback_created_backend(
                        st,
                        p.id,
                        c.id,
                        &backend_id,
                    )
                    .await?;
                    distributed.release().await?;
                    continue;
                }
                Err(error) => {
                    crate::services::ad::service_lifecycle::rollback_created_backend(
                        st,
                        p.id,
                        c.id,
                        &backend_id,
                    )
                    .await?;
                    return Err(error);
                }
            }
            launched += 1;
            distributed.release().await?;
            if c.enable_traffic_capture {
                crate::services::traffic::start_container_capture(st, &backend_id).await?;
            }
        }
    }

    // Reconcile the wg0 hub with the (possibly newly-created) peer set.
    if reconcile_vpn && finalize_topology {
        crate::services::ad_vpn::reconcile_for_deployment(&st.db).await?;
    }

    if ensure_koth && finalize_topology {
        let (_, blocked) =
            crate::services::ad::koth_provisioning::ensure_koth_hills_with_operation(
                st,
                game.id,
                reconcile_operation_id,
            )
            .await?;
        failures += blocked;
    }

    Ok((launched, failures))
}

#[cfg(test)]
#[allow(clippy::items_after_test_module)]
mod tests;

/// Port of RSCTF `ParticipationRepository.EnsureInstances`
/// (`ParticipationRepository.cs:14`): insert a `GameInstance` row for every
/// enabled + `Active`-review challenge in the game that this participation does
/// not already have one for. Run when a participation is Accepted so the team's
/// jeopardy play surface exists immediately (each row is what a player later
/// loads a container for). Idempotent — existing `(participation, challenge)`
/// rows are skipped, so a re-accept is a no-op. Returns the number inserted.
///
/// NOTE: this is generic participation-repository logic; the source mirror would
/// place it under `repositories/participation`. It lives here only because this
/// change is scoped to `edit/ad/` + `admin/mod.rs` and `admin/mod.rs` is at the
/// enforced ~1000-line ceiling.
pub(crate) async fn ensure_instances(
    st: &SharedState,
    participation_id: i32,
    game_id: i32,
) -> AppResult<usize> {
    let flight_key = format!("game-container:{participation_id}");
    let _flight = crate::utils::single_flight::coalesce(&flight_key).await;
    let distributed =
        crate::utils::single_flight::PgAdvisoryLock::acquire(st.pg(), &flight_key).await?;
    let inserted = sqlx::query(
        r#"INSERT INTO "GameInstances"
              (challenge_id, participation_id, is_loaded, last_container_operation,
               flag_id, container_id)
           SELECT challenge.id, participation.id, FALSE, clock_timestamp(), NULL, NULL
             FROM "Participations" participation
             JOIN "GameChallenges" challenge
               ON challenge.game_id = participation.game_id
            WHERE participation.id = $1
              AND participation.game_id = $2
              AND participation.status = $3
              AND challenge.is_enabled = TRUE
              AND challenge.review_status = $4
           ON CONFLICT (participation_id, challenge_id) DO NOTHING"#,
    )
    .bind(participation_id)
    .bind(game_id)
    .bind(ParticipationStatus::Accepted as i16)
    .bind(ChallengeReviewStatus::Active as i16)
    .execute(st.pg())
    .await
    .map_err(|error| AppError::internal(error.to_string()))?
    .rows_affected() as usize;
    distributed.release().await?;
    Ok(inserted)
}

/// Provision a freshly-accepted participation's play resources — the rsctf
/// analogue of what RSCTF's `UpdateParticipationStatus` triggers on `Accepted`.
/// (1) [`ensure_instances`] — a `GameInstance` per enabled+Active challenge the
/// team lacks; (2) [`ensure_ad_containers`] scoped to this participation — the
/// team's self-hosted A&D service containers (best-effort on a Docker outage).
/// Called from `admin::update_participation`.
pub(crate) async fn provision_accepted_participation(
    st: &SharedState,
    game_id: i32,
    participation_id: i32,
) -> AppResult<()> {
    ensure_instances(st, participation_id, game_id).await?;
    if let Some(game) = game::Entity::find_by_id(game_id).one(&st.db).await? {
        let (_, failures) =
            ensure_ad_containers(st, &game, Some(participation_id), true, true, true, None).await?;
        if failures > 0 {
            return Err(AppError::unavailable(format!(
                "{failures} accepted-participation service workload(s) remain unavailable"
            )));
        }
    }
    Ok(())
}
