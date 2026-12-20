//! Keep the original operation and backend fence across round and owner changes.

use crate::services::control_jobs::ClaimedControlJob;
use crate::utils::error::{AppError, AppResult};
use sqlx::{PgConnection, PgPool};

const CAPTURE_OUTAGE: &str = "platform capture owner unavailable during service replacement";

/// The service lock can outlive an executor lease. Before continuing a
/// withdrawn job or destroying its candidate, leave a new owner's work alone.
pub(in crate::services::ad) async fn require_current_claim(
    pool: &PgPool,
    claimed: &ClaimedControlJob,
) -> AppResult<()> {
    sqlx::query(
        r#"SELECT id FROM "ControlPlaneJobs"
            WHERE id=$1 AND lease_token=$2 AND input_revision=$3 AND status=1
              AND lease_expires_at_utc>clock_timestamp()"#,
    )
    .bind(claimed.model.id)
    .bind(claimed.lease_token)
    .bind(claimed.input_revision)
    .fetch_optional(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?
    .ok_or_else(|| AppError::conflict("Service replacement lease changed"))?;
    Ok(())
}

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
              AND lease_expires_at_utc > clock_timestamp()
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

/// Classify only pending checks while a replacement owns the withdrawn service.
/// A lost capture owner or timed-out stop is platform downtime. Preserve an
/// explicit organizer interruption across ticks. A normal player replacement
/// that spans a tick still counts as offline.
pub(in crate::services::ad) async fn void_interrupted_resets(
    connection: &mut PgConnection,
    game_id: i32,
    round_id: i32,
) -> AppResult<()> {
    sqlx::query(
        r#"WITH interrupted AS (
           SELECT s.id, s.container_id,
                  j.input @> '{"playerPolicy":true}' AS player,
                  j.kind='AdReset' AND j.input @> '{"playerPolicy":false}' AS organizer,
                  s.container_id IS NOT NULL
                  AND s.container_id = j.input->>'retiredBackendId'
                  AND (EXISTS (
                        SELECT 1 FROM "TrafficCaptureReconcileRequests" request
                         WHERE request.generation=(j.input->>'captureStopGeneration')::bigint
                           AND request.container_id=s.container_id AND request.action='Stop'
                           AND request.succeeded IS NULL
                       ) OR NOT EXISTS (
                        SELECT 1 FROM "TrafficCaptureOwnerState" WHERE id=1
                           AND owner_id IS NOT NULL AND NOT draining AND lease_expires_at > clock_timestamp()
                       )) AS outage
             FROM "ControlPlaneJobs" j
             JOIN "AdTeamServices" s ON s.game_id=j.game_id AND s.challenge_id=j.challenge_id
              AND j.scope_key='ad-service:' || s.id::text
             JOIN "GameChallenges" c ON c.id=s.challenge_id AND c.game_id=s.game_id
             JOIN "AdFlags" f ON f.round_id=$1 AND f.team_service_id=s.id
             JOIN "AdCheckResults" pending ON pending.round_id=$1 AND pending.team_service_id=s.id
            WHERE j.game_id=$2 AND j.kind IN ('AdReset','AdRollback','AdActivate') AND j.status IN (0,1)
              AND j.input @> jsonb_build_object('serviceId',s.id,'participationId',s.participation_id,
                                               'resetPrepared',true)
              AND NOT c.ad_self_hosted AND s.host='' AND s.port=0
              AND (s.container_id IS NULL OR s.container_id=COALESCE(
                   j.input->>'replacementBackendId',j.input->>'retiredBackendId'))
              AND pending.sla_credit IS NULL
              AND NOT EXISTS (SELECT 1 FROM "AdFlagDeliveryResults" recorded
                               WHERE recorded.round_id=$1 AND recorded.team_service_id=s.id)
        ), platform_failure AS (
           INSERT INTO "AdFlagDeliveryResults"
             (round_id, team_service_id, delivery_kind, container_id,
              delivered, attempts, failure_reason, completed_at)
           SELECT $1,id,'Managed',container_id,FALSE,0,$3,clock_timestamp()
             FROM interrupted WHERE outage
           ON CONFLICT (round_id, team_service_id) DO NOTHING
        )
        UPDATE "AdCheckResults" result
           SET status=CASE WHEN i.organizer THEN 4 ELSE 2 END,
               message=CASE WHEN i.organizer THEN 'administrator restart in progress'
                            ELSE 'player service replacement in progress' END,
               checked_at=clock_timestamp(), sla_credit=0.0, flag_verified=FALSE
          FROM interrupted i
         WHERE (i.player OR i.organizer) AND NOT i.outage AND result.round_id=$1
           AND result.team_service_id=i.id AND result.sla_credit IS NULL"#,
    )
    .bind(round_id)
    .bind(game_id)
    .bind(CAPTURE_OUTAGE)
    .execute(connection)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    Ok(())
}

/// Advance the leased job only while the exact service is still withdrawn.
/// A normal player replacement may span a tick without earning an SLA exclusion.
pub(super) async fn current_flag(
    pool: &PgPool,
    claimed: &ClaimedControlJob,
    service: &crate::models::data::ad_team_service::Model,
    backend: Option<&str>,
    prepared: Option<i32>,
) -> AppResult<crate::services::ad_engine::ProvisionFlag> {
    let current = crate::services::ad_engine::ProvisionFlag::read(
        pool,
        service.game_id,
        service.participation_id,
        service.challenge_id,
    )
    .await?;
    let Some(round) = current.round_id.filter(|id| Some(*id) != prepared) else {
        current.reset_flag(prepared)?;
        return Ok(current);
    };
    current.reset_flag(Some(round))?;
    let updated = sqlx::query(
        r#"UPDATE "ControlPlaneJobs" j
              SET input = j.input || jsonb_build_object('preparedRoundId', $5::integer),
                  updated_at_utc = clock_timestamp()
             FROM "AdTeamServices" s
             JOIN "AdRounds" active ON active.game_id=s.game_id AND active.id=$5 AND NOT active.finalized
             JOIN "AdFlags" f ON f.round_id=active.id AND f.team_service_id=s.id
            WHERE j.id=$1 AND j.status=1 AND j.lease_token=$2 AND j.input_revision=$3
              AND j.lease_expires_at_utc > clock_timestamp()
              AND j.kind IN ('AdReset','AdActivate','AdRollback')
              AND j.game_id=s.game_id AND j.challenge_id=s.challenge_id
              AND j.scope_key='ad-service:' || s.id::text
              AND s.id=$4 AND s.host='' AND s.port=0
              AND s.container_id IS NOT DISTINCT FROM $6
              AND (s.container_id IS NULL OR s.container_id=COALESCE(
                    j.input->>'replacementBackendId',j.input->>'retiredBackendId'))
              AND j.input @> jsonb_build_object('serviceId',s.id,'participationId',s.participation_id,
                                               'resetPrepared',true,'preparedRoundId',$7::integer)
              AND ($7 IS NULL OR EXISTS (SELECT 1 FROM "AdRounds" prior
                   WHERE prior.game_id=s.game_id AND prior.id=$7 AND prior.finalized
                     AND prior.number<active.number))
              AND NOT EXISTS (SELECT 1 FROM "AdRounds" newer WHERE newer.game_id=s.game_id
                              AND newer.number>active.number)"#,
    )
    .bind(claimed.model.id)
    .bind(claimed.lease_token)
    .bind(claimed.input_revision)
    .bind(service.id)
    .bind(round)
    .bind(backend)
    .bind(prepared)
    .execute(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    if updated.rows_affected() != 1 {
        return Err(AppError::conflict(
            "The service or round changed during replacement",
        ));
    }
    Ok(current)
}
