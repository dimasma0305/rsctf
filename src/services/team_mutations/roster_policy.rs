//! Shared membership limits and policy for changing an existing team roster.
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

use sqlx::PgConnection;

use crate::utils::error::{AppError, AppResult};

const LOCK_TEAM_ON_ACCEPT_KEY: &str = "AccountPolicy:LockTeamOnEventAccept";
pub(crate) const MAX_TEAMS_PER_USER: i64 = 10;
pub(crate) const MAX_TEAM_MEMBERS: i32 = 100;

/// Map only the two named capacity constraints from m0416. Other insert
/// errors must still abort as infrastructure failures.
pub(crate) fn membership_insert_error(error: sqlx::Error) -> AppError {
    match error.as_database_error().and_then(|db| db.constraint()) {
        Some("rsctf_user_team_limit") => AppError::bad_request(format!(
            "You can belong to at most {MAX_TEAMS_PER_USER} teams. Leave a team before joining or creating another."
        )),
        Some("rsctf_team_member_limit") => AppError::bad_request("Team is full"),
        _ => AppError::internal(error.to_string()),
    }
}

/// Apply the optional legacy roster lock when a participation becomes accepted.
/// A missing setting is deliberately off. Official A&D/KotH scoring still
/// freezes removals and identity-changing roster mutations independently, while
/// late additions remain possible unless an organizer explicitly locks the team.
pub(crate) async fn lock_team_on_accept_if_enabled(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    team_id: i32,
) -> AppResult<bool> {
    let enabled: bool = sqlx::query_scalar(
        r#"SELECT COALESCE(
             (SELECT value = 'true' FROM "Configs" WHERE config_key = $1),
             FALSE
           )"#,
    )
    .bind(LOCK_TEAM_ON_ACCEPT_KEY)
    .fetch_one(&mut **transaction)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    if enabled {
        sqlx::query(r#"UPDATE "Teams" SET locked = TRUE WHERE id = $1"#)
            .bind(team_id)
            .execute(&mut **transaction)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
    }
    Ok(enabled)
}

async fn load_roster_state(
    connection: &mut PgConnection,
    team_id: i32,
) -> AppResult<(bool, bool, bool, Option<i32>)> {
    sqlx::query_as(
        r#"WITH checked_at AS MATERIALIZED (
               SELECT clock_timestamp() AS value
           ), target AS MATERIALIZED (
               SELECT id, locked FROM "Teams" WHERE id = $1
           )
           SELECT target.locked,
                  COALESCE(blocker.active_scoring, FALSE),
                  COALESCE(blocker.active, FALSE),
                  blocker.game_id
             FROM target
             CROSS JOIN checked_at
             LEFT JOIN LATERAL (
                 SELECT game.id AS game_id,
                        participation.status IN ($2, $3)
                        AND (game.ad_scoring_start_round IS NOT NULL
                             OR game.koth_scoring_start_round IS NOT NULL)
                        AND (
                            game.end_time_utc > checked_at.value
                            OR EXISTS (
                                SELECT 1 FROM "AdRounds" round
                                 WHERE round.game_id = game.id
                                   AND round.finalized = FALSE
                            )
                        ) AS active_scoring,
                        game.end_time_utc > checked_at.value AS active
                   FROM "Participations" participation
                   JOIN "Games" game ON game.id = participation.game_id
                  WHERE participation.team_id = target.id
                    AND (
                        (
                            participation.status IN ($2, $3)
                            AND (game.ad_scoring_start_round IS NOT NULL
                                 OR game.koth_scoring_start_round IS NOT NULL)
                            AND (
                                game.end_time_utc > checked_at.value
                                OR EXISTS (
                                    SELECT 1 FROM "AdRounds" round
                                     WHERE round.game_id = game.id
                                       AND round.finalized = FALSE
                                )
                            )
                        )
                        OR (target.locked AND game.end_time_utc > checked_at.value)
                    )
                  ORDER BY active_scoring DESC, game.id
                  LIMIT 1
             ) blocker ON TRUE"#,
    )
    .bind(team_id)
    .bind(crate::utils::enums::ParticipationStatus::Accepted as i16)
    .bind(crate::utils::enums::ParticipationStatus::Suspended as i16)
    .fetch_optional(connection)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?
    .ok_or_else(|| AppError::not_found("Team not found"))
}

fn reject_frozen_state(
    (locked, active_scoring, active, _blocking_game): (bool, bool, bool, Option<i32>),
    allow_scoring_addition: bool,
) -> AppResult<()> {
    if active_scoring && !allow_scoring_addition {
        return Err(AppError::bad_request(
            "Team membership cannot change after A&D/KotH epoch scoring has started",
        ));
    }
    if locked && active {
        return Err(AppError::bad_request("Team is locked by an active game"));
    }
    Ok(())
}

/// Cheap early rejection before reading a multipart profile body. This is only
/// an optimisation: callers must repeat [`ensure_roster_change_allowed`] under
/// the canonical roster and ordered game fences before publishing a mutation.
pub(crate) async fn preflight_roster_change_allowed(
    connection: &mut PgConnection,
    team_id: i32,
) -> AppResult<()> {
    reject_frozen_state(load_roster_state(connection, team_id).await?, false)
}

/// Reject a removal or profile mutation while an existing participation makes
/// the roster immutable. The caller already owns `team-roster:{team_id}`. Only the
/// oldest current blocker is fenced before one final predicate read; historical
/// participations never turn one profile mutation into an unbounded lock set.
pub(crate) async fn ensure_roster_change_allowed(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    team_id: i32,
) -> AppResult<()> {
    check_locked(transaction, team_id, false).await
}

/// Permit a new teammate during official scoring without changing the stable
/// participation/service roster. An explicitly locked team remains immutable.
/// The insert in the same transaction enforces both capacity constraints.
pub(crate) async fn ensure_roster_addition_allowed(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    team_id: i32,
) -> AppResult<()> {
    check_locked(transaction, team_id, true).await
}

async fn check_locked(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    team_id: i32,
    allow_scoring_addition: bool,
) -> AppResult<()> {
    let state = load_roster_state(transaction, team_id).await?;
    let Some(game_id) = state.3 else {
        return Ok(());
    };
    crate::utils::single_flight::acquire_transaction_advisory_lock(
        transaction,
        &crate::services::ad_engine::game_lock_key(game_id),
    )
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    // The blocker can end while its fence is being acquired. Re-evaluate at
    // the mutation's linearization point; a concurrent activation that starts
    // after this point is ordered after the completed profile mutation.
    reject_frozen_state(
        load_roster_state(transaction, team_id).await?,
        allow_scoring_addition,
    )
}

#[cfg(test)]
#[path = "roster_policy_tests.rs"]
mod tests;
