//! Durable A&D service reset execution.
//!
//! HTTP handlers authorize and reserve the opaque operation before this code
//! enters provisioning admission. The expected backend fence prevents a late
//! retry from retiring a replacement created by an earlier operation.

use chrono::Utc;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::app_state::SharedState;
use crate::models::data::{ad_team_service, game, game_challenge, participation};
use crate::services::container::{
    storage_limit_or_default, ContainerResourceLimits, ContainerSpec,
};
use crate::utils::enums::{ChallengeReviewStatus, ChallengeType, ParticipationStatus};
use crate::utils::error::{AppError, AppResult};

pub(super) mod recovery;

const DEFAULT_PLAYER_COOLDOWN_SECONDS: i64 = 300;
const INFRASTRUCTURE_RESET_FLOOR_SECONDS: i64 = 30;

pub(crate) fn reset_cooldown_seconds(minutes: Option<i32>) -> i64 {
    minutes
        .map(|value| i64::from(value) * 60)
        .unwrap_or(DEFAULT_PLAYER_COOLDOWN_SECONDS)
        .max(INFRASTRUCTURE_RESET_FLOOR_SECONDS)
}

pub(crate) fn reset_remaining(
    last_reset_at: Option<chrono::DateTime<Utc>>,
    cooldown: i64,
    now: chrono::DateTime<Utc>,
) -> i64 {
    last_reset_at.map_or(0, |last| (cooldown - (now - last).num_seconds()).max(0))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResetJobInput {
    service_id: i32,
    participation_id: i32,
    expected_backend_id: Option<String>,
    player_policy: bool,
    #[serde(default)]
    reset_prepared: bool,
    #[serde(default)]
    prepared_round_id: Option<i32>,
    #[serde(default)]
    retired_backend_id: Option<String>,
    retired_host: Option<String>,
    #[serde(default)]
    prepared_image_ref: Option<String>,
    #[serde(default)]
    replacement_backend_id: Option<String>,
    previous_image_ref: Option<String>,
    candidate_image_ref: Option<String>,
    candidate_revision: Option<i32>,
    candidate_attempt: Option<uuid::Uuid>,
    candidate_runtime_profile: Option<String>,
    candidate_daemon_id: Option<String>,
    #[serde(default)]
    patch_runtime_generation: i64,
}

fn retained_address(host: &str, cidr: &str) -> AppResult<std::net::Ipv4Addr> {
    let subnet = cidr
        .parse::<ipnet::Ipv4Net>()
        .map_err(|_| AppError::internal("Invalid A&D service network"))?;
    host.parse::<std::net::Ipv4Addr>()
        .ok()
        .filter(|ip| subnet.contains(ip) && *ip != subnet.network() && *ip != subnet.broadcast())
        .ok_or_else(|| AppError::conflict("Service address is outside the configured A&D network"))
}

fn backend_matches(actual: Option<&str>, expected: Option<&str>) -> bool {
    actual.filter(|value| !value.is_empty()) == expected.filter(|value| !value.is_empty())
}

impl ResetJobInput {
    fn can_resume(&self, host: &str, port: i32, backend_id: Option<&str>) -> bool {
        if !self.reset_prepared && self.replacement_backend_id.is_none() {
            return backend_matches(backend_id, self.expected_backend_id.as_deref());
        }
        // Teardown clears the old identity before the replacement is retained.
        // A checkpoint can span both states, but never a newly published endpoint.
        let expected = self
            .replacement_backend_id
            .as_deref()
            .or(self.retired_backend_id.as_deref());
        host.is_empty()
            && port == 0
            && (backend_matches(backend_id, None) || backend_matches(backend_id, expected))
    }
}

/// Called under the service publication lock. A reset can have committed its
/// blank endpoint and lost its process before the replacement is published.
/// Its durable checkpoint still owns recovery when its worker lease expires.
pub(super) async fn owns_unpublished_service(
    pool: &sqlx::PgPool,
    service: &ad_team_service::Model,
) -> AppResult<bool> {
    sqlx::query_scalar(
        r#"SELECT EXISTS (SELECT 1 FROM "ControlPlaneJobs"
            WHERE kind IN ('AdReset','AdRollback','AdActivate') AND scope_key=$1 AND status IN (0,1)
              AND game_id=$2 AND challenge_id=$3 AND input @> $4
              AND NOT EXISTS(SELECT 1 FROM "AdPatchStarters" st WHERE st.challenge_id=$3
                  AND st.runtime_generation<>COALESCE((input->>'patchRuntimeGeneration')::bigint,0)))"#,
    )
    .bind(format!("ad-service:{}", service.id))
    .bind(service.game_id)
    .bind(service.challenge_id)
    .bind(json!({"serviceId":service.id,"participationId":service.participation_id,"resetPrepared":true}))
    .fetch_one(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))
}

pub async fn execute_job(
    st: &SharedState,
    claimed: &crate::services::control_jobs::ClaimedControlJob,
) -> AppResult<Value> {
    let job = &claimed.model;
    let input: ResetJobInput = serde_json::from_value(claimed.input.clone())
        .map_err(|error| AppError::internal(format!("invalid reset job input: {error}")))?;
    let rollback = job.kind == "AdRollback";
    let activation = job.kind == "AdActivate";
    if activation
        && (!input.player_policy
            || input.candidate_revision.is_none()
            || input.candidate_attempt.is_none()
            || !input.candidate_image_ref.as_deref().is_some_and(|image| {
                crate::services::challenge_images::is_repository_digest(image)
                    || crate::services::challenge_images::is_local_image_id(image)
            }))
    {
        return Err(AppError::conflict(
            "The activation has no verified player build",
        ));
    }
    if rollback && (!input.player_policy || input.previous_image_ref.is_none()) {
        return Err(AppError::conflict(
            "The rollback has no player image receipt",
        ));
    }
    if activation {
        if let Some(image) = input
            .candidate_image_ref
            .as_deref()
            .filter(|image| crate::services::challenge_images::is_local_image_id(image))
        {
            let daemon = input
                .candidate_daemon_id
                .as_deref()
                .ok_or_else(|| AppError::conflict("The patch has no verified runtime receipt"))?;
            crate::services::ad::patches::builds::verify_local_image(
                st,
                daemon,
                input.candidate_runtime_profile.as_deref(),
                input.expected_backend_id.as_deref(),
                image,
            )
            .await?;
        }
    }
    let initial = ad_team_service::Entity::find_by_id(input.service_id)
        .one(&st.db)
        .await?
        .filter(|service| {
            service.game_id == job.game_id && service.participation_id == input.participation_id
        })
        .ok_or_else(|| AppError::not_found("Service not found"))?;
    let lock_key = crate::services::ad::service_lifecycle::service_lock_key(
        initial.participation_id,
        initial.challenge_id,
    );
    let _local = crate::utils::single_flight::coalesce(&lock_key).await;
    let distributed = crate::services::ad::service_lifecycle::acquire_publication_lock(
        st.pg(),
        job.game_id,
        initial.participation_id,
        initial.challenge_id,
    )
    .await?;

    let service = ad_team_service::Entity::find_by_id(input.service_id)
        .one(&st.db)
        .await?
        .filter(|service| {
            service.game_id == job.game_id && service.participation_id == input.participation_id
        })
        .ok_or_else(|| AppError::not_found("Service not found"))?;
    let replacement_checkpointed = input.replacement_backend_id.is_some();
    if !super::maintenance::patch_images::job_generation_current(
        st.pg(),
        service.challenge_id,
        input.patch_runtime_generation,
    )
    .await?
    {
        return Err(AppError::conflict(
            "Maintenance replaced the patch base; request a new reset or rebuild the saved revision before activation",
        ));
    }
    let published = input
        .replacement_backend_id
        .as_deref()
        .filter(|&replacement| {
            service.container_id.as_deref() == Some(replacement)
                && !service.host.trim().is_empty()
                && service.port > 0
        });
    let recovering_preparation = input.reset_prepared && input.replacement_backend_id.is_none();
    if published.is_none()
        && !input.can_resume(&service.host, service.port, service.container_id.as_deref())
    {
        distributed.release().await?;
        return Ok(json!({ "reset": false, "alreadyReplaced": true }));
    }
    let part = participation::Entity::find()
        .filter(participation::Column::Id.eq(service.participation_id))
        .filter(participation::Column::GameId.eq(job.game_id))
        .filter(participation::Column::Status.eq(ParticipationStatus::Accepted))
        .one(&st.db)
        .await?
        .ok_or(AppError::Forbidden)?;
    let challenge = game_challenge::Entity::find()
        .filter(game_challenge::Column::Id.eq(service.challenge_id))
        .filter(game_challenge::Column::GameId.eq(job.game_id))
        .filter(game_challenge::Column::IsEnabled.eq(true))
        .filter(game_challenge::Column::ReviewStatus.eq(ChallengeReviewStatus::Active))
        .filter(game_challenge::Column::ChallengeType.eq(ChallengeType::AttackDefense))
        .one(&st.db)
        .await?
        .ok_or_else(|| AppError::not_found("Active A&D challenge not found"))?;
    if challenge.ad_self_hosted {
        return Err(AppError::bad_request(
            "Self-hosted services cannot be reset from the platform",
        ));
    }
    if activation
        && (input.candidate_runtime_profile != challenge.runtime_profile
            || !crate::services::container::stateless::supports_patch_activation(
                st,
                service.id,
                challenge.runtime_profile.as_deref(),
                input.expected_backend_id.as_deref(),
            )
            .await?)
    {
        return Err(AppError::conflict(
            "This runtime cannot transfer a hosted service to a patch image",
        ));
    }
    if input.player_policy && !challenge.ad_allow_self_reset {
        return Err(AppError::bad_request(
            "Self-reset is not allowed for this service",
        ));
    }
    let game = game::Entity::find_by_id(job.game_id)
        .one(&st.db)
        .await?
        .ok_or_else(|| AppError::not_found("Game not found"))?;
    if !game.is_active(Utc::now()) {
        return Err(AppError::bad_request(
            "Service reset is only available while the game is running",
        ));
    }
    if let Some(backend_id) = published {
        // The database publication can survive a process exit before the
        // capture owner or the VPN has acknowledged the new endpoint.
        distributed.release().await?;
        finish_publication(st, backend_id, challenge.enable_traffic_capture).await?;
        return Ok(json!({ "reset": true, "alreadyReplaced": true }));
    }
    // Activation is fenced by AdPatchActivationTargets both at enqueue and
    // preparation. Rollback retains the same ownership and history fences.
    if input.player_policy
        && job.kind == "AdReset"
        && !replacement_checkpointed
        && !recovering_preparation
        && reset_remaining(
            service.last_reset_at,
            reset_cooldown_seconds(game.ad_reset_cooldown_minutes),
            Utc::now(),
        ) > 0
    {
        return Err(AppError::conflict(
            "Reset cooldown is still active; retry later",
        ));
    }

    let resuming = replacement_checkpointed || recovering_preparation;
    if resuming {
        recovery::require_current_claim(st.pg(), claimed).await?;
    }
    if (rollback || activation) && resuming {
        // Recovery may be claimed after a division lost challenge access.
        let eligibility = if activation {
            r#"SELECT EXISTS(SELECT 1 FROM "AdPatchZipEligibleServices" WHERE service_id=$1)"#
        } else {
            r#"SELECT EXISTS(SELECT 1 FROM "AdPatchBuildEligibleServices" WHERE service_id=$1)"#
        };
        let eligible = sqlx::query_scalar::<_, bool>(eligibility)
            .bind(service.id)
            .fetch_one(st.pg())
            .await
            .map_err(|e| AppError::internal(e.to_string()))?;
        if !eligible {
            return Err(AppError::Forbidden);
        }
    }
    // A fresh player reset restores the organizer's original starter when
    // one was recorded. Admin restarts keep their existing rebuild behavior.
    // On recovery, the job's own preparation receipt takes precedence.
    let pinned = if resuming {
        if rollback && input.prepared_image_ref != input.previous_image_ref {
            return Err(AppError::conflict("The prepared rollback image changed"));
        }
        if activation && input.prepared_image_ref != input.candidate_image_ref {
            return Err(AppError::conflict("The prepared patch image changed"));
        }
        input.prepared_image_ref
    } else if activation {
        input.candidate_image_ref
    } else if rollback {
        input.previous_image_ref
    } else if input.player_policy {
        sqlx::query_scalar::<_, String>(
            r#"SELECT runtime_image_ref FROM "AdPatchStarters"
                WHERE challenge_id=$1 AND runtime_image_ref IS NOT NULL"#,
        )
        .bind(challenge.id)
        .fetch_optional(st.pg())
        .await
        .map_err(|error| AppError::internal(error.to_string()))?
    } else {
        None
    };
    let image = crate::services::challenge_images::runtime_image_with_pin(
        st,
        &challenge,
        pinned.as_deref(),
    )?;
    let retained_backend = input
        .retired_backend_id
        .as_deref()
        .filter(|retired| service.container_id.as_deref() == Some(*retired));
    let mut spec = ContainerSpec::ad_service(
        image.clone(),
        ContainerResourceLimits {
            memory_limit: challenge.memory_limit.unwrap_or(256),
            cpu_count: challenge.cpu_count.unwrap_or(1),
            storage_limit: storage_limit_or_default(challenge.storage_limit),
        },
        challenge.expose_port.unwrap_or(80),
        part.team_id,
        challenge.ad_allow_egress,
    );
    spec.runtime_profile = challenge.runtime_profile.clone();
    spec.operation_id = Some(format!("ad-reset:{}", job.operation_id));
    let worker_handle = input
        .expected_backend_id
        .as_deref()
        .map(crate::services::worker::WorkerHandle::from_backend_id)
        .transpose()?
        .flatten();
    // Concurrent resets can free several addresses before Docker allocates
    // any replacement. Pin each service to its own address before retirement.
    // After retirement only the durable job receipt still has that address.
    let address = if worker_handle.is_none()
        && st
            .containers
            .profile_backend_kind(spec.runtime_profile.as_deref())?
            == crate::services::container::ContainerBackendKind::Docker
    {
        let host = if resuming {
            input.retired_host.as_deref()
        } else {
            Some(service.host.as_str())
        };
        // A reset can also provision a service with no prior endpoint.
        host.filter(|host| !host.is_empty() || rollback || activation)
            .map(|host| retained_address(host, &crate::services::ad_vpn::services_cidr()))
            .transpose()?
    } else {
        None
    };
    // Live challenge settings and deployment limits can change between launches.
    // Check the replacement while the team's existing endpoint still serves.
    crate::services::container::validate_container_spec(&spec)?;
    // Repeat inspection even on reclaimed jobs before retiring the current endpoint.
    if worker_handle.is_none() {
        st.containers
            .profile_pull_image(challenge.runtime_profile.as_deref(), &image)
            .await?;
        let source = if resuming {
            retained_backend
        } else {
            service.container_id.as_deref()
        };
        if let Some(id) = source {
            st.containers.check_ad_runtime(id).await?;
        }
        st.containers
            .check_ad_patch_image(source.unwrap_or_default(), &spec)
            .await?;
    }
    let prepared = if resuming {
        None
    } else {
        let reason = if input.player_policy {
            "service reset before checker completion"
        } else {
            "administrator restart before checker completion"
        };
        Some(
            crate::services::ad_engine::prepare_service_reset(
                &st.db,
                job.game_id,
                service.id,
                input.expected_backend_id.as_deref(),
                job.id,
                claimed.lease_token,
                &image,
                reason,
            )
            .await?,
        )
    };
    if let (Some(ip), Some(receipt)) = (address, &prepared) {
        if receipt.retired_host != ip.to_string() {
            return Err(AppError::conflict(
                "The service address changed during preparation",
            ));
        }
    }
    if !replacement_checkpointed {
        crate::services::ad_vpn::ensure_hub_and_sync(&st.db).await?;
    }
    let prepared_round_id = prepared
        .as_ref()
        .map_or(input.prepared_round_id, |p| p.prepared_round_id);
    let retired = match &prepared {
        Some(p) => p.retired_container_id.as_deref(),
        None if recovering_preparation => retained_backend,
        None => None,
    };
    if let Some(id) = retired {
        if recovering_preparation && prepared_round_id.is_some() {
            let current = crate::services::ad_engine::ProvisionFlag::read(
                st.pg(),
                job.game_id,
                part.id,
                challenge.id,
            )
            .await?;
            if current.round_id.is_none() {
                current.reset_flag(prepared_round_id)?;
            }
        }
        if let Some(generation) = crate::services::traffic::poll_capture_stop(st, id).await? {
            recovery::defer(st.pg(), claimed, id, generation).await?;
            distributed.release().await?;
            return Ok(json!({ "reset": false, "waitingForCapture": true }));
        }
    }
    // Read after acknowledgement so a slow capture stop cannot install a stale flag.
    let provision_flag = recovery::current_flag(
        st.pg(),
        claimed,
        &service,
        service.container_id.as_deref(),
        prepared_round_id,
    )
    .await?;
    if provision_flag.round_id == prepared_round_id
        && prepared
            .as_ref()
            .is_some_and(|p| p.current_flag != provision_flag.official)
    {
        return Err(AppError::conflict(
            "The A&D flag changed after reset preparation",
        ));
    }
    let worker_backend = retired.filter(|_| worker_handle.is_some());
    if retired.is_some() {
        recovery::require_current_claim(st.pg(), claimed).await?;
    }
    let (info, retained_backend) = if let Some((id, handle)) = retired.zip(worker_handle) {
        let candidate =
            crate::services::worker::WorkerContainerManager::new(st.worker_store.clone())
                .revise_team_service(
                    handle,
                    part.id,
                    challenge.id,
                    &image,
                    &job.operation_id.to_string(),
                )
                .await?;
        if candidate.status != "running"
            || candidate.ip.trim().is_empty()
            || !(1..=65535).contains(&candidate.port)
        {
            recovery::require_current_claim(st.pg(), claimed).await?;
            super::service_lifecycle::destroy_team_backend(
                st,
                part.id,
                challenge.id,
                &candidate.id,
            )
            .await?;
            return Err(AppError::unavailable(
                "The replacement service has no running endpoint",
            ));
        }
        (candidate, Some(id))
    } else {
        let retained_backend = if let Some(id) = retired {
            crate::services::traffic::destroy_inactive_backend_with(
                st.pg(),
                id,
                super::service_lifecycle::destroy_team_backend(st, part.id, challenge.id, id),
            )
            .await?;
            // Successful teardown clears the service's inactive database pointer.
            None
        } else {
            service.container_id.as_deref()
        };
        (
            st.containers.create_with_ad_ip(spec, address).await?,
            retained_backend,
        )
    };
    let backend_id = info.id.clone();
    // Image startup and worker generation changes can cross a round too.
    // Bind the new flag to the same candidate without launching a second service.
    let initialization = async {
        let current = recovery::current_flag(
            st.pg(),
            claimed,
            &service,
            retained_backend,
            provision_flag.round_id,
        )
        .await?;
        if current.round_id == provision_flag.round_id && current != provision_flag {
            return Err(AppError::conflict("The prepared A&D flag changed"));
        }
        current
            .initialize(st, part.id, challenge.id, &backend_id, retained_backend)
            .await?;
        Ok(current.round_id)
    }
    .await;
    let publication_round = match initialization {
        Ok(round) => round,
        Err(error) => {
            if worker_handle.is_none() {
                recovery::require_current_claim(st.pg(), claimed).await?;
                super::service_lifecycle::destroy_team_backend(
                    st,
                    part.id,
                    challenge.id,
                    &backend_id,
                )
                .await?;
            }
            return Err(error);
        }
    };
    if worker_backend.is_none() {
        crate::services::ad_engine::checkpoint_reset_replacement(
            st.pg(),
            job.game_id,
            service.id,
            job.id,
            claimed.lease_token,
            input.replacement_backend_id.as_deref(),
            &backend_id,
        )
        .await?;
    }
    let publish = |round| {
        crate::services::ad_engine::publish_service_reset(
            &st.db,
            job.game_id,
            service.id,
            &info.ip,
            info.port,
            &backend_id,
            round,
            true,
            // A worker from before image checkpointing may already have launched
            // its replacement against a different organizer build.
            (!resuming || pinned.is_some()).then_some(image.as_str()),
            rollback || activation,
            challenge.runtime_profile.as_deref(),
            crate::services::ad_engine::ResetPublication {
                previous_worker: worker_backend,
                job: job.id,
                lease: claimed.lease_token,
                input_revision: claimed.input_revision,
            },
            if activation {
                input.candidate_revision
            } else {
                None
            },
        )
    };
    let confirm = async |round| -> AppResult<bool> {
        Ok(match publish(round).await {
            Ok(published) => published,
            Err(error) => {
                // A dropped commit response can leave a live endpoint. The service
                // lock still fences competing publishers while we check and retry.
                tracing::warn!(service_id = service.id, %error, "confirming reset publication");
                let committed: bool = sqlx::query_scalar(
                    r#"SELECT EXISTS(SELECT 1 FROM "AdTeamServices"
                    WHERE id=$1 AND game_id=$2 AND container_id=$3 AND host=$4 AND port=$5
                      AND NULLIF(BTRIM(host), '') IS NOT NULL AND port BETWEEN 1 AND 65535)"#,
                )
                .bind(service.id)
                .bind(job.game_id)
                .bind(&backend_id)
                .bind(&info.ip)
                .bind(info.port)
                .fetch_one(st.pg())
                .await
                .map_err(|error| AppError::internal(error.to_string()))?;
                committed || publish(round).await?
            }
        })
    };
    let mut published = confirm(publication_round).await?;
    let mut refresh_error = None;
    if !published {
        // One bounded retry if the tick changed during file verification.
        // The publication query still checks the exact round under the game lock.
        let retained = worker_backend.unwrap_or(&backend_id);
        let current = recovery::current_flag(
            st.pg(),
            claimed,
            &service,
            Some(retained),
            publication_round,
        )
        .await;
        match current {
            Err(error) => refresh_error = Some(error),
            Ok(current) if current.round_id != publication_round => {
                match current
                    .initialize(st, part.id, challenge.id, &backend_id, Some(retained))
                    .await
                {
                    // An uncertain database commit must leave the checkpointed
                    // candidate available for adoption on the next claim.
                    Ok(()) => published = confirm(current.round_id).await?,
                    Err(error) => refresh_error = Some(error),
                }
            }
            Ok(_) => {}
        }
    }
    if !published {
        if worker_backend.is_some() {
            return Err(refresh_error.unwrap_or_else(|| {
                AppError::conflict(
                    "The service changed before its worker generation could be published",
                )
            }));
        }
        recovery::require_current_claim(st.pg(), claimed).await?;
        crate::services::ad::service_lifecycle::rollback_created_backend(
            st,
            service.participation_id,
            service.challenge_id,
            &backend_id,
        )
        .await?;
        return Err(refresh_error.unwrap_or_else(|| {
            AppError::conflict("Service eligibility changed while the replacement was launching")
        }));
    }
    distributed.release().await?;
    finish_publication(st, &backend_id, challenge.enable_traffic_capture).await?;
    Ok(json!({ "reset": true, "alreadyReplaced": false }))
}

async fn finish_publication(st: &SharedState, backend_id: &str, capture: bool) -> AppResult<()> {
    if capture {
        crate::services::traffic::start_container_capture(st, backend_id).await?;
    }
    crate::services::ad_vpn::reconcile_for_deployment(&st.db).await
}

#[cfg(test)]
#[path = "reset_runtime_tests.rs"]
mod runtime_tests;

#[cfg(test)]
mod tests {
    use super::{backend_matches, ResetJobInput};

    #[test]
    fn reset_deadline_preserves_the_game_setting_and_floor() {
        let start = chrono::Utc::now();
        for (minutes, seconds) in [(None, 300), (Some(0), 30), (Some(7), 420)] {
            let cooldown = super::reset_cooldown_seconds(minutes);
            assert_eq!(cooldown, seconds);
            let deadline = start + chrono::Duration::seconds(seconds);
            assert_eq!(super::reset_remaining(None, cooldown, start), 0);
            assert_eq!(
                super::reset_remaining(
                    Some(start),
                    cooldown,
                    deadline - chrono::Duration::milliseconds(1)
                ),
                1
            );
            assert_eq!(super::reset_remaining(Some(start), cooldown, deadline), 0);
        }
    }

    #[test]
    fn backend_fence_treats_empty_as_absent_and_rejects_replacement() {
        assert!(backend_matches(None, Some("")));
        assert!(backend_matches(Some("old"), Some("old")));
        assert!(!backend_matches(Some("replacement"), Some("old")));
    }

    #[test]
    fn retained_addresses_must_belong_to_the_configured_bridge() {
        let subnet = "192.0.2.0/24";
        for invalid in ["", "192.0.2.0", "192.0.2.255", "192.0.3.4", "localhost"] {
            assert!(super::retained_address(invalid, subnet).is_err());
        }
        assert_eq!(
            super::retained_address("192.0.2.3", subnet)
                .unwrap()
                .octets(),
            [192, 0, 2, 3]
        );
    }

    #[test]
    fn preparation_checkpoint_distinguishes_warmup_from_no_checkpoint() {
        let input: ResetJobInput = serde_json::from_value(serde_json::json!({
            "serviceId": 7,
            "participationId": 9,
            "expectedBackendId": "old",
            "playerPolicy": true,
            "resetPrepared": true,
            "preparedRoundId": null,
            "retiredBackendId": "old"
        }))
        .unwrap();
        assert!(input.reset_prepared);
        assert_eq!(input.prepared_round_id, None);
        assert_eq!(input.retired_backend_id.as_deref(), Some("old"));
        assert!(input.can_resume("", 0, Some("old")));
        assert!(input.can_resume("", 0, None));
        assert!(!input.can_resume("replacement", 8080, Some("other")));
        assert!(!input.can_resume("", 0, Some("other")));
        assert!(!input.can_resume("byoc", 8080, None));
        let launched = ResetJobInput {
            replacement_backend_id: Some("new".into()),
            ..input
        };
        assert!(launched.can_resume("", 0, Some("new")));
        assert!(launched.can_resume("", 0, None));
        assert!(!launched.can_resume("", 0, Some("old")));
        assert!(!launched.can_resume("other", 8080, Some("other")));
    }
}
