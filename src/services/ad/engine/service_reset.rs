//! Identity fencing for platform-hosted A&D service replacement.

use super::*;
use crate::services::ad::service_lifecycle::{lock_reset_assignment, WriteIntent};

const RETIRE_SERVICE_ENDPOINT_SQL: &str = r#"UPDATE "AdTeamServices"
       SET host = '', port = 0, status = $3
     WHERE id = $1 AND game_id = $2"#;

const PUBLISH_SERVICE_ENDPOINT_SQL: &str = r#"UPDATE "AdTeamServices" service
       SET host = $3, port = $4, container_id = $5::text,
           last_replaced_at = statement_timestamp(), status = $8,
           last_reset_at = CASE WHEN $14 THEN service.last_reset_at ELSE statement_timestamp() END,
           deploy_available_at = CASE WHEN $16 THEN statement_timestamp() + interval '30 seconds'
                                      ELSE service.deploy_available_at END,
           published_image_backend = CASE WHEN $12::text IS NOT NULL THEN $5::text END,
           published_image_ref = $12
      FROM "Participations" participation,
           "Teams" team, "GameChallenges" challenge, "Games" game
     WHERE service.id = $1
       AND service.game_id = $2
       AND service.host = ''
       AND service.port = 0
       AND service.container_id = $13
       AND (NOT $14 OR (challenge.ad_allow_self_reset
           AND challenge.runtime_profile IS NOT DISTINCT FROM $15 AND EXISTS (
           SELECT 1 FROM "AdPatchBuildEligibleServices" e WHERE e.service_id=service.id)))
       AND participation.id = service.participation_id
       AND participation.game_id = service.game_id
       AND participation.status = $6
       AND team.id = participation.team_id
       AND team.deletion_pending = FALSE
       AND challenge.id = service.challenge_id
       AND challenge.game_id = service.game_id
       AND challenge.is_enabled = TRUE
       AND challenge.ad_self_hosted = FALSE
       AND challenge.deletion_pending = FALSE
       AND challenge.review_status = $7
       AND challenge."Type" = $9
       AND game.id = service.game_id
       AND game.deletion_pending = FALSE
       AND (
         SELECT latest.id
           FROM "AdRounds" latest
          WHERE latest.game_id = service.game_id
            AND latest.finalized = FALSE
          ORDER BY latest.number DESC, latest.id DESC
          LIMIT 1
       ) IS NOT DISTINCT FROM $11
       AND (
         NOT $10
         OR (
           game.start_time_utc <= clock_timestamp()
           AND clock_timestamp() < game.end_time_utc
         )
       )"#;

fn valid_replacement_endpoint(host: &str, port: i32, container_id: &str) -> bool {
    !host.trim().is_empty() && (1..=65_535).contains(&port) && !container_id.trim().is_empty()
}

pub(crate) struct ServiceResetPreparation {
    /// Exact unfinalized round observed while the old endpoint was fenced.
    /// `None` is a real warmup identity, not a wildcard.
    pub(crate) prepared_round_id: Option<i32>,
    /// The official current-round flag. During warmup no file is delivered yet.
    pub(crate) current_flag: Option<String>,
    /// Backend identity retained on the now-blank service row until the traffic
    /// capture owner acknowledges removal of the old filter.
    pub(crate) retired_container_id: Option<String>,
    pub(crate) retired_host: String,
}

/// Fence the old endpoint before Docker work begins.
///
/// Checker persistence and this mutation share the per-game control lock. If a
/// real verdict committed first it remains evidence. Only a leased operator
/// reset can void a pending check. Player replacements still count as Offline.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn prepare_service_reset(
    db: &DatabaseConnection,
    game_id: i32,
    service_id: i32,
    expected_backend_id: Option<&str>,
    job_id: uuid::Uuid,
    lease_token: uuid::Uuid,
    image_ref: &str,
    reason: &str,
) -> AppResult<ServiceResetPreparation> {
    // Already admitted background jobs must serialize with sibling resets and
    // checker writes. The fail-fast operator lock can reject a healthy job.
    let mut control = super::koth_auth::acquire_engine_game_lock(db, game_id).await?;
    let tx = control.transaction_mut();
    if let Some(backend) = expected_backend_id {
        if !lock_reset_assignment(tx, game_id, service_id, backend, WriteIntent::Retain).await? {
            return Err(AppError::conflict(
                "The worker assignment changed before reset",
            ));
        }
    }
    #[allow(clippy::type_complexity)]
    let current: Option<(Option<i32>, Option<String>, bool, Option<String>, String)> = sqlx::query_as(
        r#"SELECT round.id,
                  CASE WHEN OCTET_LENGTH(flag.flag) = 38
                             AND flag.flag ~ '^flag[{][A-Za-z0-9_-]{32}[}]$'
                       THEN flag.flag END,
                  COALESCE(
                    NOT (OCTET_LENGTH(flag.flag) = 38
                         AND flag.flag ~ '^flag[{][A-Za-z0-9_-]{32}[}]$'),
                    FALSE
                  ) AS current_flag_invalid,
                  service.container_id, service.host
             FROM "AdTeamServices" service
             JOIN "Participations" participation
               ON participation.id = service.participation_id
              AND participation.game_id = service.game_id
             JOIN "Teams" team ON team.id = participation.team_id
             JOIN "GameChallenges" challenge
               ON challenge.id = service.challenge_id
              AND challenge.game_id = service.game_id
             JOIN "Games" game ON game.id = service.game_id
             LEFT JOIN LATERAL (
               SELECT id
                 FROM "AdRounds"
                WHERE game_id = service.game_id AND finalized = FALSE
                ORDER BY number DESC, id DESC
                LIMIT 1
             ) round ON TRUE
             LEFT JOIN "AdFlags" flag
               ON flag.round_id = round.id
              AND flag.team_service_id = service.id
            WHERE service.id = $1
              AND service.game_id = $2
              AND NULLIF(service.container_id, '') IS NOT DISTINCT FROM NULLIF($6, '')
              AND (NOT EXISTS (SELECT 1 FROM "ControlPlaneJobs" j WHERE j.id=$7 AND j.kind='AdRollback')
                   OR EXISTS (SELECT 1 FROM "AdPreviousImageTargets" t WHERE t.service_id=service.id
                                AND t.previous_image_ref=$8))
              AND NOT EXISTS (
                  SELECT 1 FROM "ControlPlaneJobs" j WHERE j.id=$7 AND j.kind='AdActivate'
                    AND NOT EXISTS (
                        SELECT 1 FROM "AdPatchActivationTargets" t
                        JOIN "AdPatchBuilds" b USING(service_id,revision,attempt)
                        JOIN "AdPatchCandidates" c USING(service_id,revision)
                        WHERE t.service_id=service.id AND t.registry_image_ref=$8
                          AND t.runtime_profile IS NOT DISTINCT FROM (j.input->>'candidateRuntimeProfile')
                          AND t.attempt::text=j.input->>'candidateAttempt'
                          AND t.revision::text=j.input->>'candidateRevision'
                        FOR SHARE OF b,c))
              AND participation.status = $3
              AND team.deletion_pending = FALSE
              AND game.deletion_pending = FALSE
              AND game.start_time_utc <= clock_timestamp()
              AND clock_timestamp() < game.end_time_utc
              AND challenge.is_enabled = TRUE
              AND challenge.ad_self_hosted = FALSE
              AND challenge.deletion_pending = FALSE
              AND challenge.review_status = $4
              AND challenge."Type" = $5
            FOR UPDATE OF service, participation, team, challenge, game"#,
    )
    .bind(service_id)
    .bind(game_id)
    .bind(ParticipationStatus::Accepted as i16)
    .bind(ChallengeReviewStatus::Active as i16)
    .bind(ChallengeType::AttackDefense as i16)
    .bind(expected_backend_id)
    .bind(job_id)
    .bind(image_ref)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let Some((round_id, current_flag, current_flag_invalid, retired_container_id, retired_host)) =
        current
    else {
        return Err(AppError::conflict(
            "A&D service is no longer eligible for replacement",
        ));
    };
    if current_flag_invalid {
        tracing::warn!(
            game_id,
            service_id,
            "invalid A&D flag blocked during service reset"
        );
        return Err(AppError::unavailable(
            "The current A&D flag is invalid; ask an administrator to repair it",
        ));
    }
    if round_id.is_some() && current_flag.is_none() {
        return Err(AppError::conflict(
            "The current round flag is not prepared; retry after round recovery",
        ));
    }

    // Even with packet collection off, retiring a backend needs an acknowledged
    // stop. Don't withdraw the address or charge downtime during owner recovery.
    // The later stop fence is still authoritative if ownership changes mid-job.
    if retired_container_id.is_some() {
        let ready: bool = sqlx::query_scalar(
            r#"SELECT EXISTS (
                SELECT 1 FROM "TrafficCaptureOwnerState"
                 WHERE id = 1 AND owner_id IS NOT NULL AND NOT draining
                   AND lease_expires_at > clock_timestamp()
            )"#,
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
        if !ready {
            return Err(AppError::unavailable(
                "Service replacement is temporarily unavailable. Your service was left unchanged. Retry shortly.",
            ));
        }
    }

    if let Some(round_id) = round_id {
        // Stored status 4 is an admin interruption, never a checker verdict.
        // Non-null credit closes the check. Epoch scoring omits this sample.
        sqlx::query(
            r#"UPDATE "AdCheckResults"
                  SET status = CASE WHEN EXISTS (
                        SELECT 1 FROM "ControlPlaneJobs" job
                         WHERE job.id = $6 AND job.game_id = $5
                           AND job.kind = 'AdReset' AND job.status = 1
                           AND job.lease_token = $7
                           AND job.scope_key = 'ad-service:' || $2::integer::text
                           AND job.input @> jsonb_build_object(
                               'playerPolicy', FALSE, 'serviceId', $2::integer)
                      ) THEN 4::smallint ELSE $3 END,
                      message = $4,
                      checked_at = LEAST(
                        clock_timestamp(),
                        (SELECT end_time_utc FROM "Games" WHERE id = $5)
                      ),
                      sla_credit = 0.0,
                      flag_verified = FALSE
                WHERE round_id = $1
                  AND team_service_id = $2
                  AND sla_credit IS NULL"#,
        )
        .bind(round_id)
        .bind(service_id)
        .bind(AdCheckStatus::Offline as i16)
        .bind(reason)
        .bind(game_id)
        .bind(job_id)
        .bind(lease_token)
        .execute(&mut **tx)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    }

    let revoked = sqlx::query(RETIRE_SERVICE_ENDPOINT_SQL)
        .bind(service_id)
        .bind(game_id)
        .bind(AdCheckStatus::Offline as i16)
        .execute(&mut **tx)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    if revoked.rows_affected() != 1 {
        return Err(AppError::conflict(
            "A&D service changed while replacement was starting",
        ));
    }
    // A reclaimed job must never commit downtime without the exact round
    // and backend needed to resume. A lost job lease rolls back all three writes.
    crate::services::control_jobs::checkpoint_input(
        &mut **tx,
        job_id,
        lease_token,
        serde_json::json!({
            "resetPrepared": true,
            "preparedImageRef": image_ref,
            "preparedRoundId": round_id,
            "retiredBackendId": retired_container_id,
            "retiredHost": retired_host,
        }),
    )
    .await?;
    control
        .release()
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    Ok(ServiceResetPreparation {
        prepared_round_id: round_id,
        current_flag,
        retired_container_id,
        retired_host,
    })
}

/// Keep the unpublished service and its job receipt on the same backend even
/// if the worker loses its connection while committing the replacement.
pub(crate) async fn checkpoint_reset_replacement(
    pool: &sqlx::PgPool,
    game_id: i32,
    service_id: i32,
    job_id: uuid::Uuid,
    lease_token: uuid::Uuid,
    previous_replacement: Option<&str>,
    backend_id: &str,
) -> AppResult<()> {
    let db_error = |e: sqlx::Error| AppError::internal(e.to_string());
    let mut tx = pool.begin().await.map_err(db_error)?;
    if !lock_reset_assignment(
        &mut tx,
        game_id,
        service_id,
        backend_id,
        WriteIntent::Retain,
    )
    .await?
    {
        return Err(AppError::conflict(
            "The replacement worker assignment changed",
        ));
    }
    let retained = sqlx::query(
        r#"UPDATE "AdTeamServices" SET container_id = $3
            WHERE id = $1 AND game_id = $2 AND host = '' AND port = 0
              AND (NULLIF(container_id, '') IS NULL OR container_id = $3 OR container_id = $4)"#,
    )
    .bind(service_id)
    .bind(game_id)
    .bind(backend_id)
    .bind(previous_replacement)
    .execute(&mut *tx)
    .await
    .map_err(db_error)?;
    if retained.rows_affected() != 1 {
        return Err(AppError::conflict("The service no longer owns this reset"));
    }
    crate::services::control_jobs::checkpoint_input(
        &mut *tx,
        job_id,
        lease_token,
        serde_json::json!({ "replacementBackendId": backend_id }),
    )
    .await?;
    tx.commit().await.map_err(db_error)
}

#[derive(Clone, Copy)]
pub(crate) struct ResetPublication<'a> {
    pub previous_worker: Option<&'a str>,
    pub job: uuid::Uuid,
    pub lease: uuid::Uuid,
    pub input_revision: i32,
}

/// Publish the new endpoint under the same identity fence used by checker
/// persistence. It must still be the blank placeholder installed above.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn publish_service_reset(
    db: &DatabaseConnection,
    game_id: i32,
    service_id: i32,
    host: &str,
    port: i32,
    container_id: &str,
    prepared_round_id: Option<i32>,
    require_running_game: bool,
    image_ref: Option<&str>,
    require_patch_access: bool,
    runtime_profile: Option<&str>,
    receipt: ResetPublication<'_>,
    activated_revision: Option<i32>,
) -> AppResult<bool> {
    if !valid_replacement_endpoint(host, port, container_id) {
        return Err(AppError::internal(
            "Container runtime returned an invalid A&D service endpoint",
        ));
    }
    let mut control = super::koth_auth::acquire_engine_game_lock(db, game_id).await?;
    if !lock_reset_assignment(
        control.transaction_mut(),
        game_id,
        service_id,
        container_id,
        WriteIntent::Publish,
    )
    .await?
    {
        return Ok(false);
    }
    let published = sqlx::query(PUBLISH_SERVICE_ENDPOINT_SQL)
        .bind(service_id)
        .bind(game_id)
        .bind(host)
        .bind(port)
        .bind(container_id)
        .bind(ParticipationStatus::Accepted as i16)
        .bind(ChallengeReviewStatus::Active as i16)
        // A replacement remains Offline until the checker verifies the new identity.
        .bind(AdCheckStatus::Offline as i16)
        .bind(ChallengeType::AttackDefense as i16)
        .bind(require_running_game)
        .bind(prepared_round_id)
        .bind(image_ref)
        .bind(receipt.previous_worker.unwrap_or(container_id))
        .bind(require_patch_access)
        .bind(runtime_profile)
        .bind(activated_revision.is_some())
        .execute(&mut **control.transaction_mut())
        .await
        .map_err(|error| AppError::internal(error.to_string()))?
        .rows_affected()
        == 1;
    if let Some(revision) = activated_revision.filter(|_| published) {
        sqlx::query(r#"UPDATE "AdSharedPatchChanges" SET published=true WHERE service_id=$1 AND revision=$2 AND NOT published"#)
            .bind(service_id).bind(revision).execute(&mut **control.transaction_mut()).await
            .map_err(|error| AppError::internal(error.to_string()))?;
    }
    // The service lock serializes endpoint writes, but a job can be reclaimed
    // while its old executor waits for that lock. Match the durable checkpoint
    // again before committing any endpoint, image history or sharing change.
    // Lost ownership is an error, never permission to clean up the candidate.
    sqlx::query(
        r#"SELECT job.id FROM "ControlPlaneJobs" job
             JOIN "AdTeamServices" service ON service.game_id=job.game_id
              AND service.challenge_id=job.challenge_id AND service.id=$1
            WHERE job.id=$2 AND job.game_id=$3 AND job.lease_token=$4
              AND job.input_revision=$5 AND job.status=1
              AND job.lease_expires_at_utc>clock_timestamp()
              AND job.kind IN ('AdReset','AdRollback','AdActivate')
              AND job.scope_key='ad-service:' || service.id::text
              AND job.input @> jsonb_build_object('serviceId',service.id,
                  'participationId',service.participation_id,'resetPrepared',true)
              AND (job.input->>'preparedRoundId') IS NOT DISTINCT FROM $6::integer::text
              AND (job.input->>'preparedImageRef') IS NOT DISTINCT FROM $7::text
              AND CASE WHEN $8::text IS NULL
                       THEN job.input->>'replacementBackendId'=$9
                       ELSE job.input->>'retiredBackendId'=$8
                            AND job.input->>'replacementBackendId' IS NULL END
              FOR UPDATE OF job"#,
    )
    .bind(service_id)
    .bind(receipt.job)
    .bind(game_id)
    .bind(receipt.lease)
    .bind(receipt.input_revision)
    .bind(prepared_round_id)
    .bind(image_ref)
    .bind(receipt.previous_worker)
    .bind(container_id)
    .fetch_optional(&mut **control.transaction_mut())
    .await
    .map_err(|error| AppError::internal(error.to_string()))?
    .ok_or_else(|| AppError::conflict("Service replacement lease or checkpoint changed"))?;
    if published && receipt.previous_worker.is_some() {
        // Commit the replacement receipt and the worker generation endpoint
        // switch together. Until then the service row still owns the previous generation.
        crate::services::control_jobs::checkpoint_input(
            &mut **control.transaction_mut(),
            receipt.job,
            receipt.lease,
            serde_json::json!({"replacementBackendId":container_id}),
        )
        .await?;
    }
    control
        .release()
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    Ok(published)
}

#[cfg(test)]
#[path = "service_reset_pg_tests.rs"]
mod pg_tests;

#[cfg(test)]
mod tests {
    use super::{
        valid_replacement_endpoint, PUBLISH_SERVICE_ENDPOINT_SQL, RETIRE_SERVICE_ENDPOINT_SQL,
    };

    fn same_prepared_round(prepared: Option<i32>, latest: Option<i32>) -> bool {
        prepared == latest
    }

    #[test]
    fn replacement_endpoint_must_be_probeable_and_identity_bound() {
        assert!(!valid_replacement_endpoint("", 31337, "container"));
        assert!(!valid_replacement_endpoint("10.13.37.2", 0, "container"));
        assert!(!valid_replacement_endpoint("10.13.37.2", 31337, ""));
        assert!(valid_replacement_endpoint("10.13.37.2", 31337, "container"));
    }

    #[test]
    fn replacement_requires_exact_round_identity_including_warmup() {
        assert!(same_prepared_round(None, None));
        assert!(same_prepared_round(Some(17), Some(17)));
        assert!(!same_prepared_round(None, Some(1)));
        assert!(!same_prepared_round(Some(17), Some(18)));
        assert!(!same_prepared_round(Some(17), None));
    }

    #[test]
    fn reset_retains_old_identity_until_capture_fence_clears_it() {
        assert!(!RETIRE_SERVICE_ENDPOINT_SQL.contains("container_id = NULL"));
        assert!(PUBLISH_SERVICE_ENDPOINT_SQL.contains("service.container_id = $13"));
        assert!(PUBLISH_SERVICE_ENDPOINT_SQL.contains("challenge.deletion_pending = FALSE"));
        assert!(PUBLISH_SERVICE_ENDPOINT_SQL.contains("game.deletion_pending = FALSE"));
        assert!(PUBLISH_SERVICE_ENDPOINT_SQL.contains("team.deletion_pending = FALSE"));
    }
}
