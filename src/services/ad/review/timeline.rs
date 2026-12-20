//! Operator-only round history. Keep the live polling query independent of history.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use super::{
    ad_check_status_label, manager_or_admin, AppError, AppResult, ChallengeType, CurrentUser,
    GameId, ServiceId, SharedState,
};
use crate::services::control_jobs::ControlJobStatus;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

const PAGE_SIZE: usize = 20;
const MAX_CHANGES: usize = 5;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdHistoryQuery {
    before_round: Option<i32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdServiceHistory {
    rounds: Vec<Round>,
    before_round: Option<i32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Round {
    number: i32,
    #[serde(with = "crate::utils::datetime::millis")]
    started_at: DateTime<Utc>,
    #[serde(with = "crate::utils::datetime::millis_opt")]
    checked_at: Option<DateTime<Utc>>,
    verdict: &'static str,
    reason: Option<&'static str>,
    excluded: bool,
    exclusion_reason: Option<String>,
    can_review_sla: bool,
    changes: Vec<Change>,
    changes_truncated: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Change {
    kind: String,
    status: ControlJobStatus,
    #[serde(with = "crate::utils::datetime::millis")]
    requested_at: DateTime<Utc>,
    #[serde(with = "crate::utils::datetime::millis_opt")]
    finished_at: Option<DateTime<Utc>>,
}

#[derive(Deserialize)]
struct StoredChange {
    kind: String,
    status: i16,
    requested_at: DateTime<Utc>,
    finished_at: Option<DateTime<Utc>>,
}

#[derive(sqlx::FromRow)]
struct Evidence {
    number: Option<i32>,
    started_at: Option<DateTime<Utc>>,
    checked_at: Option<DateTime<Utc>>,
    status: Option<i16>,
    player_change: bool,
    failed_attempts: Option<i32>,
    exclusion_reason: Option<String>,
    reviewable: bool,
    changes: sqlx::types::Json<Vec<StoredChange>>,
}

// Use typed evidence and a fixed vocabulary. Never project raw checker text,
// runtime errors, flags, operation inputs or container identifiers to the UI.
fn verdict(row: &Evidence) -> (&'static str, Option<&'static str>, bool) {
    let Some(status) = row.status else {
        return ("Unchecked", None, false);
    };
    if row.checked_at.is_none() {
        return ("Checking", None, false);
    }
    let label = ad_check_status_label(status);
    match status {
        4 => (label, Some("OrganizerRestart"), true),
        3 if row.failed_attempts == Some(0) => (label, Some("PlatformDelivery"), true),
        2 if row.player_change => (label, Some("PlayerReplacement"), false),
        2 if row.failed_attempts.is_some_and(|n| n > 0) => (label, Some("DeliveryFailed"), false),
        2 => (label, Some("Unavailable"), false),
        1 => (label, Some("UnexpectedResponse"), false),
        0 => (label, None, false),
        _ => (label, Some("CheckerError"), false),
    }
}

// A service has one replacement slot. Take its newest jobs before the next
// round and include a job carried over from the preceding round. Bound the
// index probe before filtering overlap so quiet rounds never scan old jobs.
const HISTORY: &str = concat!(
    "WITH review AS (",
    include_str!("sla_evidence.sql"),
    r#")
    SELECT r.number, r.start_time_utc AS started_at, result.status,
           CASE WHEN result.sla_credit IS NOT NULL THEN result.checked_at END AS checked_at,
           COALESCE(result.player_change,FALSE) AS player_change,
           CASE WHEN NOT result.delivered THEN result.attempts END AS failed_attempts,
           result.exclusion_reason, COALESCE(result.reviewable,FALSE) AS reviewable,
           COALESCE(changes.items,'[]'::jsonb) AS changes
      FROM "AdTeamServices" s
      JOIN "GameChallenges" c ON c.id=s.challenge_id AND c.game_id=s.game_id AND c."Type"=$3
      LEFT JOIN LATERAL (
        SELECT round.id,round.number,round.start_time_utc,
               (SELECT newer.start_time_utc FROM "AdRounds" newer
                 WHERE newer.game_id=s.game_id AND newer.number>round.number
                 ORDER BY newer.number LIMIT 1) AS next_start
          FROM "AdRounds" round
         WHERE round.game_id=s.game_id AND round.number < $4
         ORDER BY round.number DESC LIMIT $5
      ) r ON TRUE
      LEFT JOIN review result ON result.team_service_id=s.id AND result.round_id=r.id
      LEFT JOIN LATERAL (
        SELECT jsonb_agg(to_jsonb(j) ORDER BY j.requested_at DESC) AS items FROM (
            SELECT kind,status,created_at_utc AS requested_at,finished_at_utc AS finished_at
              FROM "ControlPlaneJobs"
             WHERE game_id=s.game_id AND challenge_id=s.challenge_id
               AND scope_key='ad-service:' || s.id::text
               AND kind IN ('AdActivate','AdRollback','AdReset')
               AND created_at_utc < COALESCE(r.next_start,statement_timestamp())
             ORDER BY created_at_utc DESC,id DESC LIMIT $6
        ) j WHERE j.finished_at IS NULL OR j.finished_at >= r.start_time_utc
      ) changes ON r.id IS NOT NULL
     WHERE s.game_id=$1 AND s.id=$2
     ORDER BY r.number DESC
"#
);

pub(crate) async fn history(
    st: &SharedState,
    user: &CurrentUser,
    GameId(game): GameId,
    ServiceId(service): ServiceId,
    query: AdHistoryQuery,
) -> AppResult<AdServiceHistory> {
    manager_or_admin(st, user, game).await?;
    let before = query.before_round.unwrap_or(i32::MAX);
    if before <= 0 {
        return Err(AppError::bad_request("Round number must be positive"));
    }
    let rows = sqlx::query_as::<_, Evidence>(HISTORY)
        .bind(game)
        .bind(service)
        .bind(ChallengeType::AttackDefense as i16)
        .bind(before)
        .bind((PAGE_SIZE + 1) as i64)
        .bind((MAX_CHANGES + 1) as i64)
        .fetch_all(st.pg())
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
    if rows.is_empty() {
        return Err(AppError::not_found("Service not found"));
    }
    let more = rows.len() > PAGE_SIZE;
    let mut rounds = Vec::with_capacity(PAGE_SIZE);
    for row in rows.into_iter().take(PAGE_SIZE) {
        let (Some(number), Some(started_at)) = (row.number, row.started_at) else {
            continue;
        };
        let (verdict, reason, excluded) = verdict(&row);
        let changes_truncated = row.changes.len() > MAX_CHANGES;
        let changes = row
            .changes
            .0
            .into_iter()
            .take(MAX_CHANGES)
            .map(|change| {
                Ok(Change {
                    kind: change.kind,
                    status: ControlJobStatus::from_i16(change.status)?,
                    requested_at: change.requested_at,
                    finished_at: change.finished_at,
                })
            })
            .collect::<AppResult<Vec<_>>>()?;
        rounds.push(Round {
            number,
            started_at,
            checked_at: row.checked_at,
            verdict,
            reason,
            excluded: excluded || row.exclusion_reason.is_some(),
            can_review_sla: row.reviewable || row.exclusion_reason.is_some(),
            exclusion_reason: row.exclusion_reason,
            changes,
            changes_truncated,
        });
    }
    let before_round = rounds.last().filter(|_| more).map(|round| round.number);
    Ok(AdServiceHistory {
        rounds,
        before_round,
    })
}
