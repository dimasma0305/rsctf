//! Organizer receipts. Never return job input, worker errors, or result payloads.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use super::{database_error, ControlJobStatus};
use crate::utils::{error::AppResult, shared::PageParams};
use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

pub(crate) struct GameId(pub i32);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResetPage {
    jobs: Vec<ResetReceipt>,
    has_more: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ResetReceipt {
    id: Uuid,
    team: Option<String>,
    challenge: Option<String>,
    status: ControlJobStatus,
    created_at_utc: i64,
    finished_at_utc: Option<i64>,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    team: Option<String>,
    challenge: Option<String>,
    status: i16,
    created_at_utc: DateTime<Utc>,
    finished_at_utc: Option<DateTime<Utc>>,
}

pub(crate) async fn list(
    pool: &sqlx::PgPool,
    game: GameId,
    page: PageParams,
) -> AppResult<ResetPage> {
    let limit = page.limit().min(50) as usize;
    // Take the page before resolving names. A removed participation must
    // neither erase its receipt nor match a team in a different game.
    let rows = sqlx::query_as::<_, Row>(
        r#"SELECT j.id, t.name AS team, c.title AS challenge, j.status,
                  j.created_at_utc, j.finished_at_utc
           FROM (
               SELECT id, game_id, challenge_id, status, created_at_utc, finished_at_utc,
                      (input->>'participationId')::integer AS participation_id
               FROM "ControlPlaneJobs"
               WHERE game_id = $1 AND kind = 'AdReset'
               ORDER BY (status IN (0,1)) DESC, created_at_utc DESC, id DESC
               LIMIT $2 OFFSET $3
           ) j
           LEFT JOIN "Participations" p ON p.game_id = j.game_id AND p.id = j.participation_id
           LEFT JOIN "Teams" t ON t.id = p.team_id
           LEFT JOIN "GameChallenges" c ON c.game_id = j.game_id AND c.id = j.challenge_id
           ORDER BY (j.status IN (0,1)) DESC, j.created_at_utc DESC, j.id DESC"#,
    )
    .bind(game.0)
    .bind(limit as i64 + 1)
    .bind(page.skip.min(i64::MAX as u64) as i64)
    .fetch_all(pool)
    .await
    .map_err(database_error)?;
    let has_more = rows.len() > limit;
    let mut jobs = Vec::with_capacity(limit);
    for row in rows.into_iter().take(limit) {
        jobs.push(ResetReceipt {
            id: row.id,
            team: row.team,
            challenge: row.challenge,
            status: ControlJobStatus::from_i16(row.status)?,
            created_at_utc: row.created_at_utc.timestamp_millis(),
            finished_at_utc: row.finished_at_utc.map(|time| time.timestamp_millis()),
        });
    }
    Ok(ResetPage { jobs, has_more })
}
