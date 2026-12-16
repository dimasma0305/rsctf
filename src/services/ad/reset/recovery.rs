//! Keep the original operation and backend fence while the capture owner is down.

use crate::services::control_jobs::ClaimedControlJob;
use crate::utils::error::{AppError, AppResult};
use sqlx::{PgConnection, PgPool};

const CAPTURE_OUTAGE: &str = "platform capture owner unavailable during service replacement";

/// Supersede this attempt under its lease. Normal completion then requeues
/// the same operation. The claim query skips it until the owner responds.
pub(in crate::services::ad) async fn defer(
    pool: &PgPool,
    claimed: &ClaimedControlJob,
    retired: &str,
    generation: i64,
) -> AppResult<()> {
    let updated = sqlx::query(
        r#"UPDATE "ControlPlaneJobs"
              SET input = input || jsonb_build_object('captureStopGeneration', $4::bigint),
                  input_revision = input_revision + 1, updated_at_utc = clock_timestamp()
            WHERE id = $1 AND status = 1 AND lease_token = $2 AND input_revision = $3
              AND input @> '{"resetPrepared":true}' AND input->>'retiredBackendId' = $5"#,
    )
    .bind(claimed.model.id)
    .bind(claimed.lease_token)
    .bind(claimed.input_revision)
    .bind(generation)
    .bind(retired)
    .execute(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    if updated.rows_affected() != 1 {
        return Err(AppError::conflict("Service replacement lease changed"));
    }
    Ok(())
}

/// Record a personal platform void before any delivery can target the retired
/// backend. Neither an ordinary player reset nor a teammate's verdict is voided.
pub(in crate::services::ad) async fn void_interrupted_resets(
    connection: &mut PgConnection,
    game_id: i32,
    round_id: i32,
) -> AppResult<()> {
    sqlx::query(
        r#"INSERT INTO "AdFlagDeliveryResults"
             (round_id, team_service_id, delivery_kind, container_id,
              delivered, attempts, failure_reason, completed_at)
           SELECT f.round_id, s.id, 'Managed', s.container_id, FALSE, 0, $3, clock_timestamp()
             FROM "AdFlags" f
             JOIN "AdTeamServices" s ON s.id = f.team_service_id
             JOIN "GameChallenges" c ON c.id = s.challenge_id AND c.game_id = s.game_id
             JOIN "ControlPlaneJobs" j ON j.game_id = s.game_id AND j.challenge_id = s.challenge_id
              AND j.scope_key = 'ad-service:' || s.id::text
              AND j.kind IN ('AdReset','AdActivate','AdRollback') AND j.status IN (0,1)
              AND j.input @> jsonb_build_object('serviceId',s.id,'participationId',s.participation_id,
                    'resetPrepared',true,'retiredBackendId',s.container_id)
            WHERE f.round_id = $1 AND s.game_id = $2 AND NOT c.ad_self_hosted
              AND s.host = '' AND s.port = 0 AND s.container_id IS NOT NULL
              AND (j.input ? 'captureStopGeneration' OR NOT EXISTS (
                  SELECT 1 FROM "TrafficCaptureOwnerState" WHERE id = 1
                    AND owner_id IS NOT NULL AND NOT draining AND lease_expires_at > clock_timestamp()))
           ON CONFLICT (round_id, team_service_id) DO NOTHING"#,
    )
    .bind(round_id)
    .bind(game_id)
    .bind(CAPTURE_OUTAGE)
    .execute(connection)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    Ok(())
}

/// A newer official flag is safe only for the exact backend whose scored
/// delivery was skipped by the platform for this round.
pub(in crate::services::ad) async fn can_refresh(
    pool: &PgPool,
    service_id: i32,
    retired: &str,
    round_id: i32,
) -> AppResult<bool> {
    sqlx::query_scalar(
        r#"SELECT EXISTS (SELECT 1 FROM "AdFlagDeliveryResults"
            WHERE round_id=$1 AND team_service_id=$2 AND container_id=$3
              AND NOT delivered AND attempts=0 AND failure_reason=$4)"#,
    )
    .bind(round_id)
    .bind(service_id)
    .bind(retired)
    .bind(CAPTURE_OUTAGE)
    .fetch_one(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))
}
