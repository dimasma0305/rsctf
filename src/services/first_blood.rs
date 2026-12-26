//! One recognized result per event/challenge. Team and player are properties
//! of the same result. A missing owner never promotes a later player.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use super::static_flags::{GameId, SubmissionId};
use crate::utils::{
    enums::{AnswerResult, GamePermission},
    error::{AppError, AppResult},
};
use chrono::{DateTime, Utc};
use std::collections::HashMap;
use uuid::Uuid;

/// Called only after the eligible first solve is claimed under the existing
/// challenge lock. A partial or repeated answer has no matching full solve.
pub(crate) async fn claim_solve(
    connection: &mut sqlx::PgConnection,
    id: SubmissionId,
) -> AppResult<bool> {
    let result = sqlx::query(r#"INSERT INTO "ChallengeFirstBloods"
        (game_id,challenge_id,participation_id,team_id,user_id,submitted_at,submission_id)
        SELECT s.game_id,s.challenge_id,s.participation_id,s.team_id,s.user_id,s.submit_time_utc,s.id
          FROM "Submissions" s JOIN "FirstSolves" f ON f.submission_id=s.id
           AND f.challenge_id=s.challenge_id AND f.participation_id=s.participation_id
         WHERE s.id=$1 AND s.status=$2
        ON CONFLICT (game_id,challenge_id) DO NOTHING"#)
        .bind(id.0).bind(AnswerResult::Accepted as i16)
        .execute(connection).await.map_err(|e| AppError::internal(e.to_string()))?;
    Ok(result.rows_affected() == 1)
}

pub(crate) async fn solve_winners(
    pool: &sqlx::PgPool,
    game: GameId,
    cutoff: Option<DateTime<Utc>>,
) -> AppResult<HashMap<i32, i32>> {
    let rows = sqlx::query_as::<_, (i32, i32)>(
        r#"SELECT challenge_id,participation_id
        FROM "ChallengeFirstBloods" WHERE game_id=$1 AND submission_id IS NOT NULL
            AND ($2::timestamptz IS NULL OR submitted_at < $2)"#,
    )
    .bind(game.0)
    .bind(cutoff)
    .fetch_all(pool)
    .await
    .map_err(|e| AppError::internal(e.to_string()))?;
    Ok(rows.into_iter().collect())
}

#[derive(sqlx::FromRow)]
pub(crate) struct Credit {
    pub team_id: i32,
    pub challenge_id: i32,
    pub user_id: Option<Uuid>,
    pub user_name: Option<String>,
    pub capture: bool,
}

// Project only recognized, currently eligible winners. Never fall through to
// someone else on a roster change, account deletion or disqualification.
pub(crate) async fn credits(
    pool: &sqlx::PgPool,
    game: GameId,
    cutoff: Option<DateTime<Utc>>,
) -> AppResult<Vec<Credit>> {
    sqlx::query_as(r#"SELECT b.team_id,b.challenge_id,b.user_id,u.user_name,b.attack_id IS NOT NULL AS capture
        FROM "ChallengeFirstBloods" b
        JOIN "Participations" p ON p.id=b.participation_id AND p.team_id=b.team_id
             AND p.game_id=b.game_id AND p.status=$3
        JOIN "GameChallenges" c ON c.id=b.challenge_id AND c.game_id=b.game_id
             AND c.is_enabled AND c.review_status=$4
        JOIN "Games" g ON g.id=b.game_id
        LEFT JOIN "AspNetUsers" u ON u.id=b.user_id
        LEFT JOIN "Divisions" d ON d.id=p.division_id AND d.game_id=b.game_id
        LEFT JOIN "DivisionChallengeConfigs" cfg ON cfg.division_id=d.id AND cfg.challenge_id=b.challenge_id
       WHERE b.game_id=$1 AND ($2::timestamptz IS NULL OR b.submitted_at < $2)
         AND b.submitted_at >= g.start_time_utc AND b.submitted_at < g.end_time_utc
         AND (c.deadline_utc IS NULL OR b.submitted_at <= c.deadline_utc)
         AND (p.division_id IS NULL OR (d.id IS NOT NULL AND
              (COALESCE(cfg.permissions,d.default_permissions,0) & $5) = $5))
       ORDER BY b.challenge_id"#)
        .bind(game.0).bind(cutoff)
        .bind(crate::utils::enums::ParticipationStatus::Accepted as i16)
        .bind(crate::utils::enums::ChallengeReviewStatus::Active as i16)
        .bind(GamePermission::GET_SCORE | GamePermission::GET_BLOOD)
        .fetch_all(pool).await.map_err(|e| AppError::internal(e.to_string()))
}
