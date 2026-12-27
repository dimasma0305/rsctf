//! Jeopardy grading/scoring invariants for repository synchronization.

use sea_orm::{
    ActiveModelTrait, ConnectionTrait, DatabaseBackend, DatabaseTransaction, Set, Statement,
};

use super::ChallengeYaml;
use crate::models::data::{flag_context, game_challenge};
use crate::utils::enums::ScoreCurve;
use crate::utils::error::{AppError, AppResult};
use crate::utils::scoring::{
    validate_challenge_scoring, DEFAULT_CHALLENGE_SUBMISSION_LIMIT, DEFAULT_JEOPARDY_DIFFICULTY,
    DEFAULT_JEOPARDY_MIN_SCORE_RATE, DEFAULT_JEOPARDY_ORIGINAL_SCORE,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ResolvedChallengeScoring {
    pub submission_limit: i32,
    pub disable_blood_bonus: bool,
    pub original_score: i32,
    pub min_score_rate: f64,
    pub difficulty: f64,
    pub score_curve: ScoreCurve,
}

impl ResolvedChallengeScoring {
    /// A rescan that only changes a handout or one score field must not
    /// silently reset the other live settings to new-challenge defaults.
    pub(super) fn resolve(
        model: &ChallengeYaml,
        current: Option<&game_challenge::Model>,
    ) -> AppResult<Self> {
        let mut value = current.map(Self::from).unwrap_or(Self {
            original_score: DEFAULT_JEOPARDY_ORIGINAL_SCORE,
            min_score_rate: DEFAULT_JEOPARDY_MIN_SCORE_RATE,
            difficulty: DEFAULT_JEOPARDY_DIFFICULTY,
            submission_limit: DEFAULT_CHALLENGE_SUBMISSION_LIMIT,
            disable_blood_bonus: false,
            score_curve: ScoreCurve::Standard,
        });
        value.original_score = model.original_score.unwrap_or(value.original_score);
        value.min_score_rate = model.min_score_rate.unwrap_or(value.min_score_rate);
        value.difficulty = model.difficulty.unwrap_or(value.difficulty);
        value.submission_limit = model.submission_limit.unwrap_or(value.submission_limit);
        value.disable_blood_bonus = model
            .disable_blood_bonus
            .unwrap_or(value.disable_blood_bonus);
        value.score_curve = model.score_curve.unwrap_or(value.score_curve);
        validate_challenge_scoring(
            value.original_score,
            value.min_score_rate,
            value.difficulty,
            value.submission_limit,
        )?;
        Ok(value)
    }

    pub(super) fn apply(self, challenge: &mut game_challenge::ActiveModel) {
        challenge.original_score = Set(self.original_score);
        challenge.min_score_rate = Set(self.min_score_rate);
        challenge.difficulty = Set(self.difficulty);
        challenge.submission_limit = Set(self.submission_limit);
        challenge.disable_blood_bonus = Set(self.disable_blood_bonus);
        challenge.score_curve = Set(self.score_curve);
    }
}

impl From<&game_challenge::Model> for ResolvedChallengeScoring {
    fn from(c: &game_challenge::Model) -> Self {
        Self {
            original_score: c.original_score,
            min_score_rate: c.min_score_rate,
            difficulty: c.difficulty,
            submission_limit: c.submission_limit,
            disable_blood_bonus: c.disable_blood_bonus,
            score_curve: c.score_curve,
        }
    }
}

pub(super) struct GradingIntent<'a> {
    pub scoring: ResolvedChallengeScoring,
    pub flag_solve_mode: crate::utils::enums::FlagSolveMode,
    pub flag_template: Option<&'a str>,
    pub static_flags: &'a [String],
}

pub(super) struct GradingFence {
    pub protected: bool,
    pub update_deferred: bool,
}

pub(super) async fn refresh_scores(st: &crate::app_state::SharedState, game: &super::game::Model) {
    use crate::services::scoreboard_invalidation::{
        invalidate_standard_scoreboard, publish_scoreboard_changed,
        scoreboard_refresh_is_publicly_safe,
    };
    invalidate_standard_scoreboard(st, game.id).await;
    if scoreboard_refresh_is_publicly_safe(
        game.freeze_time_utc,
        game.end_time_utc,
        chrono::Utc::now(),
    ) {
        publish_scoreboard_changed(st, game.id, "jeopardy");
    }
}

/// Evaluate the event-wide immutable scoring boundary while the repository
/// caller owns the engine's exclusive per-game advisory lock. Normal
/// submissions take that same lock in shared mode, so no row lock is needed to
/// linearize the boundary with FirstSolve creation across replicas.
async fn competition_scoring_started_locked(
    transaction: &DatabaseTransaction,
    game_id: i32,
) -> AppResult<bool> {
    let row = transaction
        .query_one(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            r#"SELECT clock_timestamp() >= game.start_time_utc
                      OR game.ad_scoring_start_round IS NOT NULL
                      OR game.koth_scoring_start_round IS NOT NULL
                      OR EXISTS (
                           SELECT 1 FROM "StaticFlagProgress" progress
                           JOIN "Participations" participation ON participation.id=progress.participation_id
                           WHERE participation.game_id=game.id
                      )
                      OR EXISTS (
                           SELECT 1
                             FROM "FirstSolves" first_solve
                             JOIN "Participations" participation
                               ON participation.id = first_solve.participation_id
                            WHERE participation.game_id = game.id
                      ) AS scoring_started
                 FROM "Games" game
                WHERE game.id = $1"#,
            [game_id.into()],
        ))
        .await
        .map_err(|error| AppError::internal(error.to_string()))?
        .ok_or_else(|| AppError::not_found("Game not found"))?;
    row.try_get::<bool>("", "scoring_started")
        .map_err(|error| AppError::internal(error.to_string()))
}

async fn stored_static_flag_policy_locked(
    transaction: &DatabaseTransaction,
    challenge_id: i32,
) -> AppResult<Vec<String>> {
    let rows = transaction
        .query_all(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            r#"SELECT flag.flag
                 FROM "FlagContexts" flag
                WHERE flag.challenge_id = $1
                  AND flag.is_occupied = FALSE
                  AND NOT EXISTS (
                        SELECT 1 FROM "GameInstances" instance
                         WHERE instance.flag_id = flag.id
                  )
                ORDER BY flag.flag"#,
            [challenge_id.into()],
        ))
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    let mut flags = rows
        .into_iter()
        .map(|row| {
            row.try_get::<String>("", "flag")
                .map_err(|error| AppError::internal(error.to_string()))
        })
        .collect::<AppResult<Vec<_>>>()?;
    flags.sort();
    flags.dedup();
    Ok(flags)
}

/// Keep unchanged row IDs stable across retries. Never touch assigned runtime
/// flags, progress keys or submissions when replacing a static answer set.
pub(super) async fn publish_flags_locked(
    transaction: &DatabaseTransaction,
    challenge_id: i32,
    is_update: bool,
    flags: &[String],
) -> AppResult<()> {
    if is_update {
        if stored_static_flag_policy_locked(transaction, challenge_id).await? == flags {
            return Ok(());
        }
        transaction
            .execute(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                r#"DELETE FROM "FlagContexts" flag
                WHERE flag.challenge_id = $1
                  AND flag.is_occupied = FALSE
                  AND NOT EXISTS (
                      SELECT 1 FROM "GameInstances" instance
                       WHERE instance.flag_id = flag.id
                  )"#,
                [challenge_id.into()],
            ))
            .await?;
    }
    for flag in flags {
        flag_context::ActiveModel {
            flag: Set(flag.clone()),
            is_occupied: Set(false),
            challenge_id: Set(Some(challenge_id)),
            ..Default::default()
        }
        .insert(transaction)
        .await?;
    }
    Ok(())
}

pub(super) async fn grading_fence_locked(
    transaction: &DatabaseTransaction,
    game_id: i32,
    challenge: Option<&game_challenge::Model>,
    policy: super::ImportPolicy,
    intent: &GradingIntent<'_>,
) -> AppResult<GradingFence> {
    let Some(challenge) = challenge else {
        // New rows are always inert (`is_enabled = false`). They do not enter
        // scoring, and the review/eligibility boundary prevents enabling them
        // until a future event configuration.
        return Ok(GradingFence {
            protected: false,
            update_deferred: false,
        });
    };
    if challenge.challenge_type.uses_ad_engine() {
        return Ok(GradingFence {
            protected: false,
            update_deferred: false,
        });
    }
    let binding_scan = matches!(policy, super::ImportPolicy::BindingScan { .. });
    let competition_scoring_started =
        !binding_scan && competition_scoring_started_locked(transaction, game_id).await?;
    crate::utils::scoring::lock_jeopardy_flags_exclusive_orm(transaction, challenge.id).await?;
    // A leased repository scan edits the definition in place. Submissions,
    // progress and FirstSolves are independent evidence, never regenerated.
    if binding_scan {
        return Ok(GradingFence {
            protected: false,
            update_deferred: false,
        });
    }
    let row = transaction
        .query_one(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            r#"SELECT (
                       challenge.accepted_count > 0
                       OR challenge.submission_count > 0
                       OR EXISTS (
                             SELECT 1 FROM "StaticFlagProgress" progress
                              WHERE progress.challenge_id = challenge.id
                       )
                       OR EXISTS (
                             SELECT 1 FROM "Submissions" submission
                              WHERE submission.challenge_id = challenge.id
                       )
                       OR EXISTS (
                             SELECT 1 FROM "FirstSolves" solve
                              WHERE solve.challenge_id = challenge.id
                       )
                   ) AS protected
                 FROM "GameChallenges" challenge
                WHERE challenge.game_id = $1 AND challenge.id = $2"#,
            [game_id.into(), challenge.id.into()],
        ))
        .await
        .map_err(|error| AppError::internal(error.to_string()))?
        .ok_or_else(|| AppError::not_found("Challenge not found"))?;
    let protected = competition_scoring_started
        || row
            .try_get::<bool>("", "protected")
            .map_err(|error| AppError::internal(error.to_string()))?;
    if !protected {
        return Ok(GradingFence {
            protected: false,
            update_deferred: false,
        });
    }
    let stored_flags = stored_static_flag_policy_locked(transaction, challenge.id).await?;
    let update_deferred = ResolvedChallengeScoring::from(challenge) != intent.scoring
        || challenge.flag_solve_mode != intent.flag_solve_mode
        || challenge.flag_template.as_deref() != intent.flag_template
        || stored_flags != intent.static_flags;
    Ok(GradingFence {
        protected,
        update_deferred,
    })
}
