//! Canonical static-flag evidence. Callers own the submission transaction and
//! hold the existing team/challenge and shared flag-definition locks.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use crate::utils::{
    crypto_utils::ct_eq,
    enums::FlagSolveMode,
    error::{AppError, AppResult},
    flag_progress::FlagProgress,
};
use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use uuid::Uuid;

#[derive(Clone, Copy)]
pub(crate) struct GameId(pub i32);
#[derive(Clone, Copy)]
pub(crate) struct ChallengeId(pub i32);
#[derive(Clone, Copy)]
pub(crate) struct ParticipationId(pub i32);
#[derive(Clone, Copy)]
pub(crate) struct SubmissionId(pub i32);

pub(crate) type Snapshot = (
    i32,
    i32,
    DateTime<Utc>,
    Option<Uuid>,
    FlagProgress,
    Vec<DateTime<Utc>>,
);
type EvidenceRow = (i32, i32, DateTime<Utc>, Option<Uuid>, i32);

/// Shared decay/solve-count projection for catalog and organizer summaries.
pub(crate) async fn effective_counts(
    pool: &sqlx::PgPool,
    games: &[GameId],
    public: bool,
) -> AppResult<std::collections::HashMap<i32, (f64, i32)>> {
    use crate::utils::enums::{ChallengeReviewStatus, GamePermission, ParticipationStatus};
    if games.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let rows: Vec<(i32, f64, i64)> = sqlx::query_as(include_str!("static_flags/counts.sql"))
        .bind(games.iter().map(|id| id.0).collect::<Vec<_>>())
        .bind(ChallengeReviewStatus::Active as i16)
        .bind(ParticipationStatus::Accepted as i16)
        .bind(GamePermission::AFFECT_DYNAMIC_SCORE)
        .bind(public)
        .fetch_all(pool)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
    Ok(rows
        .into_iter()
        .map(|(id, count, full)| (id, (count, i32::try_from(full).unwrap_or(i32::MAX))))
        .collect())
}

/// Freeze and deadline cutoffs apply to each distinct flag, not the time of the
/// eventual full solve. The evidence table is bounded by teams × listed flags.
pub(crate) async fn snapshots(
    pool: &sqlx::PgPool,
    game_id: GameId,
    cutoff: Option<DateTime<Utc>>,
) -> AppResult<Vec<Snapshot>> {
    let rows: Vec<EvidenceRow> = sqlx::query_as(r#"
        SELECT p.participation_id, p.challenge_id, s.submit_time_utc, s.user_id, p.required_count
          FROM "StaticFlagProgress" p
          JOIN "Submissions" s ON s.id=p.submission_id AND s.participation_id=p.participation_id AND s.challenge_id=p.challenge_id
          JOIN "GameChallenges" c ON c.id=p.challenge_id AND c.game_id=s.game_id
          JOIN "Games" g ON g.id=c.game_id
         WHERE g.id=$1 AND c.flag_solve_mode=1 AND c.is_enabled AND c.review_status=$3
           AND s.status IN (1,4)
           AND s.submit_time_utc >= g.start_time_utc AND s.submit_time_utc < g.end_time_utc
           AND (c.deadline_utc IS NULL OR s.submit_time_utc <= c.deadline_utc)
           AND ($2::timestamptz IS NULL OR s.submit_time_utc < $2)
         ORDER BY p.participation_id,p.challenge_id,s.submit_time_utc,s.id
    "#).bind(game_id.0).bind(cutoff).bind(crate::utils::enums::ChallengeReviewStatus::Active as i16)
        .fetch_all(pool).await.map_err(|e| AppError::internal(e.to_string()))?;
    let mut accumulated = std::collections::BTreeMap::new();
    for (part, challenge, time, user, required) in rows {
        let row = accumulated.entry((part, challenge)).or_insert((
            time,
            user,
            0u32,
            required as u32,
            Vec::new(),
        ));
        row.0 = time;
        row.1 = user;
        row.2 += 1;
        row.4.push(time);
    }
    Ok(accumulated
        .into_iter()
        .map(
            |((part, challenge), (time, user, completed, required, steps))| {
                (
                    part,
                    challenge,
                    time,
                    user,
                    FlagProgress::new(FlagSolveMode::Required, completed, required),
                    steps,
                )
            },
        )
        .collect())
}

pub(crate) async fn player_progress(
    pool: &sqlx::PgPool,
    participation_id: ParticipationId,
    challenge_id: ChallengeId,
) -> AppResult<FlagProgress> {
    let (completed, required): (i64, i64) = sqlx::query_as(
        r#"SELECT
        (SELECT COUNT(*) FROM "StaticFlagProgress" WHERE participation_id=$1 AND challenge_id=$2),
        (SELECT COUNT(DISTINCT flag) FROM "FlagContexts" WHERE challenge_id=$2)"#,
    )
    .bind(participation_id.0)
    .bind(challenge_id.0)
    .fetch_one(pool)
    .await
    .map_err(|e| AppError::internal(e.to_string()))?;
    Ok(FlagProgress::new(
        FlagSolveMode::Required,
        completed as u32,
        required as u32,
    ))
}

pub(crate) struct MatchedFlag {
    key: [u8; 32],
    required: i32,
}

pub(crate) async fn grade(
    connection: &mut sqlx::PgConnection,
    challenge_id: ChallengeId,
    answer: &str,
) -> AppResult<Option<MatchedFlag>> {
    let rows: Vec<(i32, String)> = sqlx::query_as(
        r#"SELECT id, flag FROM "FlagContexts" WHERE challenge_id=$1 ORDER BY flag, id FOR SHARE"#,
    )
    .bind(challenge_id.0)
    .fetch_all(connection)
    .await
    .map_err(|e| AppError::internal(e.to_string()))?;
    // Duplicate configured values represent the same answer, not an impossible
    // extra phase. A digest keeps answer identity stable across archive restores
    // without exposing answers in the progress API.
    let mut flags = rows;
    flags.dedup_by(|a, b| a.1 == b.1);
    let required =
        i32::try_from(flags.len()).map_err(|_| AppError::internal("too many static flags"))?;
    Ok(flags
        .iter()
        .find(|(_, flag)| ct_eq(flag, answer))
        .map(|(_, flag)| MatchedFlag {
            key: Sha256::digest(flag.as_bytes()).into(),
            required,
        }))
}

/// Compute the verdict before writing immutable submission evidence. The caller
/// holds the participation/challenge lock through this read and `record`.
pub(crate) async fn next_progress(
    connection: &mut sqlx::PgConnection,
    participation_id: ParticipationId,
    challenge_id: ChallengeId,
    flag: &MatchedFlag,
) -> AppResult<FlagProgress> {
    let (count, repeated): (i64, bool) = sqlx::query_as(
        r#"SELECT COUNT(*), COALESCE(BOOL_OR(flag_key=$3),false)
        FROM "StaticFlagProgress" WHERE participation_id=$1 AND challenge_id=$2"#,
    )
    .bind(participation_id.0)
    .bind(challenge_id.0)
    .bind(flag.key.as_slice())
    .fetch_one(connection)
    .await
    .map_err(|e| AppError::internal(e.to_string()))?;
    Ok(FlagProgress::new(
        FlagSolveMode::Required,
        count as u32 + u32::from(!repeated),
        flag.required as u32,
    ))
}

pub(crate) async fn record(
    connection: &mut sqlx::PgConnection,
    participation_id: ParticipationId,
    challenge_id: ChallengeId,
    submission_id: SubmissionId,
    flag: &MatchedFlag,
) -> AppResult<bool> {
    let changed = sqlx::query(
        r#"INSERT INTO "StaticFlagProgress"
        (participation_id, challenge_id, flag_key, submission_id, required_count)
        VALUES ($1,$2,$3,$4,$5)
        ON CONFLICT (participation_id, challenge_id, flag_key) DO NOTHING"#,
    )
    .bind(participation_id.0)
    .bind(challenge_id.0)
    .bind(flag.key.as_slice())
    .bind(submission_id.0)
    .bind(flag.required)
    .execute(&mut *connection)
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
    .rows_affected()
        == 1;
    Ok(changed)
}
