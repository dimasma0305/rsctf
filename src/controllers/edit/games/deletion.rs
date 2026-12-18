use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum DeletionEvidencePolicy {
    Preserve,
    Purge,
}

/// Extend the caller's per-game control transaction with every existing
/// challenge definition key in stable id order. This is deliberately done
/// before the game row is locked: an attachment writer that already owns a
/// definition key can finish its retained game-row check instead of forming a
/// definition <-> row-lock cycle. New children are excluded by the caller's
/// per-game control lock.
async fn acquire_game_definition_locks(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    game_id: i32,
) -> AppResult<()> {
    let challenge_ids = sqlx::query_scalar::<_, i32>(
        r#"SELECT id FROM "GameChallenges" WHERE game_id = $1 ORDER BY id"#,
    )
    .bind(game_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    for challenge_id in challenge_ids {
        crate::utils::single_flight::acquire_transaction_advisory_lock(
            tx,
            &crate::services::challenge_workloads::definition_lock_key(game_id, challenge_id),
        )
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    }
    Ok(())
}

/// Establish a durable deny-new-play marker and prove that hard deletion cannot
/// erase competition history. The caller owns the per-game control lock.
/// Updating the game row before taking every challenge JFLG fence matches
/// submit's lock order: an in-flight submit either commits first and becomes
/// visible to the evidence query, or observes the committed end marker and
/// cannot publish afterward. A committed marker is also the authorization for
/// teardown to finish after the scheduled start instant; retries still repeat
/// every policy-specific fence check.
async fn fence_game_for_deletion_with_policy(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    game_id: i32,
    evidence_policy: DeletionEvidencePolicy,
) -> AppResult<()> {
    acquire_game_definition_locks(tx, game_id).await?;
    let (already_pending, scheduled_start) = sqlx::query_as::<_, (bool, chrono::DateTime<Utc>)>(
        r#"SELECT deletion_pending, start_time_utc
              FROM "Games"
             WHERE id = $1
             FOR UPDATE"#,
    )
    .bind(game_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?
    .ok_or_else(|| AppError::not_found("Game not found"))?;
    let fence_at = sqlx::query_scalar::<_, chrono::DateTime<Utc>>("SELECT clock_timestamp()")
        .fetch_one(&mut **tx)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    let fenced = sqlx::query(
        r#"UPDATE "Games"
              SET start_time_utc = LEAST(
                      start_time_utc, $2 - interval '2 microseconds'
                  ),
                  end_time_utc = LEAST(
                      end_time_utc, $2 - interval '1 microsecond'
                  ),
                  freeze_time_utc = NULL,
                  practice_mode = FALSE,
                  hidden = TRUE,
                  deletion_pending = TRUE
            WHERE id = $1"#,
    )
    .bind(game_id)
    .bind(fence_at)
    .execute(&mut **tx)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    if fenced.rows_affected() != 1 {
        return Err(AppError::not_found("Game not found"));
    }

    let challenge_ids = sqlx::query_scalar::<_, i32>(
        r#"SELECT id FROM "GameChallenges" WHERE game_id = $1 ORDER BY id"#,
    )
    .bind(game_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    for challenge_id in challenge_ids {
        crate::utils::scoring::lock_jeopardy_flags_exclusive(tx, challenge_id).await?;
    }

    let participation_ids: Vec<i32> = sqlx::query_scalar(
        r#"SELECT id
              FROM "Participations"
             WHERE game_id = $1
             ORDER BY id
             FOR UPDATE"#,
    )
    .bind(game_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;

    if evidence_policy == DeletionEvidencePolicy::Purge {
        // Stop challenge work in the same commit that hides and ends the event.
        sqlx::query(
            r#"UPDATE "GameChallenges" SET is_enabled = FALSE WHERE game_id = $1 AND is_enabled"#,
        )
        .bind(game_id)
        .execute(&mut **tx)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
        return Ok(());
    }

    let mut protected = sqlx::query_scalar::<_, bool>(
        r#"SELECT (NOT $2 AND $3 <= clock_timestamp())
                  OR ($2 AND EXISTS (
                        SELECT 1 FROM "GamePurgeOperations"
                         WHERE game_id = game.id AND status = 0
                  ))
                  OR game.ad_scoring_start_round IS NOT NULL
                  OR game.koth_scoring_start_round IS NOT NULL
                  OR EXISTS (
                        SELECT 1 FROM "GameChallenges" challenge
                         WHERE challenge.game_id = game.id
                           AND (challenge.accepted_count <> 0
                                OR challenge.submission_count <> 0)
                  )
                  OR EXISTS (
                        SELECT 1 FROM "Submissions" submission
                         WHERE submission.game_id = game.id
                  )
                  OR EXISTS (
                        SELECT 1
                          FROM "FirstSolves" first_solve
                          JOIN "GameChallenges" challenge
                            ON challenge.id = first_solve.challenge_id
                         WHERE challenge.game_id = game.id
                  )
                  OR EXISTS (SELECT 1 FROM "AdRounds" round WHERE round.game_id = game.id)
                  OR EXISTS (SELECT 1 FROM "AdEpochRollups" rollup WHERE rollup.game_id = game.id)
                  OR EXISTS (SELECT 1 FROM "KothCrownCycles" cycle WHERE cycle.game_id = game.id)
                  OR EXISTS (SELECT 1 FROM "KothEpochRollups" rollup WHERE rollup.game_id = game.id)
                  OR EXISTS (SELECT 1 FROM "KothAcquisitions" acquisition WHERE acquisition.game_id = game.id)
                  OR EXISTS (SELECT 1 FROM "KothControlResults" result WHERE result.game_id = game.id)
                  OR EXISTS (SELECT 1 FROM "SuspicionEvents" event WHERE event.game_id = game.id)
                  OR EXISTS (SELECT 1 FROM "HoneypotHits" hit WHERE hit.game_id = game.id)
                  OR EXISTS (SELECT 1 FROM "ContainerAccessEvents" event WHERE event.game_id = game.id)
                  OR EXISTS (SELECT 1 FROM "FlagEgressEvents" event WHERE event.game_id = game.id)
                  OR EXISTS (
                        SELECT 1 FROM "TrafficCaptureFailures" failure
                         WHERE failure.challenge_id IN (
                                   SELECT id FROM "GameChallenges" WHERE game_id = game.id
                               )
                            OR failure.participation_id IN (
                                   SELECT id FROM "Participations" WHERE game_id = game.id
                               )
                  )
             FROM "Games" game
            WHERE game.id = $1"#,
    )
    .bind(game_id)
    .bind(already_pending)
    .bind(scheduled_start)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?
    .ok_or_else(|| AppError::not_found("Game not found"))?;
    if !protected {
        for participation_id in participation_ids {
            if crate::services::participation_evidence::has_competition_evidence(
                tx,
                participation_id,
            )
            .await?
            {
                protected = true;
                break;
            }
        }
    }
    if protected {
        return Err(AppError::bad_request(
            "This competition has started or has recorded history. Hide it to keep its history, or ask a Super Admin about permanent deletion.",
        ));
    }
    Ok(())
}

/// Fence an unstarted, evidence-free event for the ordinary safe delete path.
pub(super) async fn fence_game_for_deletion(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    game_id: i32,
) -> AppResult<()> {
    fence_game_for_deletion_with_policy(tx, game_id, DeletionEvidencePolicy::Preserve).await
}

/// Fence an event for the separately authorized competition-history purge.
/// This retains every writer lock and deny-new-play marker used by ordinary
/// deletion, but deliberately does not reject already-recorded evidence.
pub(super) async fn fence_game_for_purge(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    game_id: i32,
) -> AppResult<()> {
    fence_game_for_deletion_with_policy(tx, game_id, DeletionEvidencePolicy::Purge).await
}

/// Delete the A&D evidence owned by one game while the caller holds the
/// game-control transaction. The database cascades are the durable backstop;
/// spelling out the graph here also supports databases upgrading from the
/// original entity-derived schema, which had no A&D ownership foreign keys.
pub(super) async fn delete_ad_game_data(
    tx: &mut sqlx::Transaction<'static, sqlx::Postgres>,
    game_id: i32,
) -> AppResult<()> {
    sqlx::query(
        r#"DELETE FROM "AdFlagDeliveryResults"
            WHERE round_id IN (SELECT id FROM "AdRounds" WHERE game_id = $1)
               OR team_service_id IN (
                    SELECT id FROM "AdTeamServices" WHERE game_id = $1
                  )"#,
    )
    .bind(game_id)
    .execute(&mut **tx)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    sqlx::query(
        r#"DELETE FROM "AdAttacks" attack
            WHERE attack.round_id IN (SELECT id FROM "AdRounds" WHERE game_id = $1)
               OR attack.victim_team_service_id IN (
                    SELECT id FROM "AdTeamServices" WHERE game_id = $1
                  )
               OR attack.flag_id IN (
                    SELECT flag.id FROM "AdFlags" flag
                    JOIN "AdRounds" round ON round.id = flag.round_id
                    WHERE round.game_id = $1
                  )
               OR attack.attacker_participation_id IN (
                    SELECT id FROM "Participations" WHERE game_id = $1
                  )"#,
    )
    .bind(game_id)
    .execute(&mut **tx)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    sqlx::query(
        r#"DELETE FROM "AdCheckResults"
            WHERE round_id IN (SELECT id FROM "AdRounds" WHERE game_id = $1)
               OR team_service_id IN (
                    SELECT id FROM "AdTeamServices" WHERE game_id = $1
                  )"#,
    )
    .bind(game_id)
    .execute(&mut **tx)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    sqlx::query(
        r#"DELETE FROM "AdFlags"
            WHERE round_id IN (SELECT id FROM "AdRounds" WHERE game_id = $1)
               OR team_service_id IN (
                    SELECT id FROM "AdTeamServices" WHERE game_id = $1
                  )"#,
    )
    .bind(game_id)
    .execute(&mut **tx)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;

    for statement in [
        r#"DELETE FROM "AdEpochServiceRollups" WHERE game_id = $1"#,
        r#"DELETE FROM "AdEpochTeamRollups" WHERE game_id = $1"#,
        r#"DELETE FROM "AdEpochRollups" WHERE game_id = $1"#,
    ] {
        sqlx::query(statement)
            .bind(game_id)
            .execute(&mut **tx)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
    }
    sqlx::query(
        r#"DELETE FROM "AdTeamApiTokens"
            WHERE participation_id IN (
              SELECT id FROM "Participations" WHERE game_id = $1
            )"#,
    )
    .bind(game_id)
    .execute(&mut **tx)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    sqlx::query(
        r#"DELETE FROM "AdSshKeys"
            WHERE participation_id IN (
              SELECT id FROM "Participations" WHERE game_id = $1
            )"#,
    )
    .bind(game_id)
    .execute(&mut **tx)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    sqlx::query(r#"DELETE FROM "AdVpnPeers" WHERE game_id = $1"#)
        .bind(game_id)
        .execute(&mut **tx)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    sqlx::query(r#"DELETE FROM "AdTeamServices" WHERE game_id = $1"#)
        .bind(game_id)
        .execute(&mut **tx)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;

    // KotH evidence shares the A&D round clock. Remove the token-dependent row
    // first because KothAcquisitions deliberately RESTRICTS token deletion;
    // relying on PostgreSQL's order for two sibling round cascades is unsafe.
    sqlx::query(r#"DELETE FROM "KothAcquisitions" WHERE game_id = $1"#)
        .bind(game_id)
        .execute(&mut **tx)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    sqlx::query(r#"DELETE FROM "KothControlResults" WHERE game_id = $1"#)
        .bind(game_id)
        .execute(&mut **tx)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    sqlx::query(
        r#"DELETE FROM "KothTokens"
            WHERE ad_round_id IN (SELECT id FROM "AdRounds" WHERE game_id = $1)
               OR participation_id IN (
                    SELECT id FROM "Participations" WHERE game_id = $1
                  )"#,
    )
    .bind(game_id)
    .execute(&mut **tx)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    sqlx::query(r#"DELETE FROM "AdRounds" WHERE game_id = $1"#)
        .bind(game_id)
        .execute(&mut **tx)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    Ok(())
}

/// Delete game-owned rows from a schema-history table only when that relation
/// exists. Callers supply static identifiers and statements; no user input is
/// interpolated into SQL.
async fn delete_optional_game_rows(
    tx: &mut sqlx::Transaction<'static, sqlx::Postgres>,
    relation: &'static str,
    statement: &'static str,
    game_id: i32,
) -> AppResult<()> {
    let exists: bool = sqlx::query_scalar("SELECT to_regclass($1) IS NOT NULL")
        .bind(relation)
        .fetch_one(&mut **tx)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    if exists {
        sqlx::query(statement)
            .bind(game_id)
            .execute(&mut **tx)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
    }
    Ok(())
}

/// Remove rows whose intentionally restrictive foreign keys protect retained
/// competition or VPN evidence from an ordinary game cascade. This is called
/// only by the separately authorized purge path, inside the final game-control
/// transaction. Child evidence is removed before its restrictive parent.
pub(super) async fn delete_restricted_game_history(
    tx: &mut sqlx::Transaction<'static, sqlx::Postgres>,
    game_id: i32,
    operation_id: Uuid,
) -> AppResult<()> {
    sqlx::query_scalar::<_, String>(
        "SELECT set_config('rsctf.event_history_purge_operation', $1::text, TRUE)",
    )
    .bind(operation_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    // The game's telemetry usage leaves the global budget with it.
    crate::services::event_security::release_game_usage(tx, game_id).await?;
    // Early deployments could contain this short-lived scheduling table, but
    // it was never part of the current migration graph. Keep purge compatible
    // with both database histories without making a missing legacy table abort
    // the surrounding transaction.
    delete_optional_game_rows(
        tx,
        r#""EventVpnOverrideExpirations""#,
        r#"DELETE FROM "EventVpnOverrideExpirations" WHERE game_id = $1"#,
        game_id,
    )
    .await?;
    for statement in [
        r#"DELETE FROM "CheatInfo" WHERE game_id = $1"#,
        r#"DELETE FROM "SuspicionEvaluationOutbox" WHERE game_id = $1"#,
        r#"DELETE FROM "VpnDnsProviderBuckets" WHERE game_id = $1"#,
        r#"DELETE FROM "VpnFlagTransportEvents" WHERE game_id = $1"#,
        r#"DELETE FROM "VpnFlowTelemetryBuckets" WHERE game_id = $1"#,
        r#"DELETE FROM "VpnPeerNetworkObservations" WHERE game_id = $1"#,
        r#"DELETE FROM "EventVpnOverrideOperations" WHERE game_id = $1"#,
        r#"DELETE FROM "EventVpnGateOverrides" WHERE game_id = $1"#,
        r#"DELETE FROM "EventVpnPolicyAudit" WHERE game_id = $1"#,
        r#"DELETE FROM "EventVpnUserPeers" WHERE game_id = $1"#,
    ] {
        sqlx::query(statement)
            .bind(game_id)
            .execute(&mut **tx)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
    }
    Ok(())
}

/// Remove event-owned rows that intentionally have no cascading game foreign
/// key. Run this after deleting `Games`: cascades first clear every live child
/// that can reference a participation, then these detached audit/roster rows
/// can be removed without weakening their normal retention constraints.
pub(super) async fn delete_detached_game_history(
    tx: &mut sqlx::Transaction<'static, sqlx::Postgres>,
    game_id: i32,
) -> AppResult<()> {
    // This short-lived operation table is absent from the current migration
    // graph but can remain in older databases. Purge it when present without
    // making current installations fail after the game cascade succeeds.
    delete_optional_game_rows(
        tx,
        r#""ChallengeUpdateOperations""#,
        r#"DELETE FROM "ChallengeUpdateOperations" WHERE game_id = $1"#,
        game_id,
    )
    .await?;
    for statement in [
        r#"DELETE FROM "BuildRecords" WHERE game_id = $1"#,
        r#"DELETE FROM "GameEvents" WHERE game_id = $1"#,
        r#"DELETE FROM "GameNotices" WHERE game_id = $1"#,
        r#"DELETE FROM "SuspicionEvents" WHERE game_id = $1"#,
        r#"DELETE FROM "IdentityObservations" WHERE game_id = $1"#,
        r#"DELETE FROM "UserParticipations" WHERE game_id = $1"#,
        r#"DELETE FROM "Participations" WHERE game_id = $1"#,
    ] {
        sqlx::query(statement)
            .bind(game_id)
            .execute(&mut **tx)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
    }
    Ok(())
}
