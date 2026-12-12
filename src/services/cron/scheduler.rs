//! Latency-sensitive A&D/KotH round scheduler.
//!
//! Maintenance, Docker reaping, and VPN reconciliation deliberately live on a
//! separate supervisor. This driver polls every five seconds and handles games
//! concurrently; per-game advisory locks and durable finish leases remain the
//! authority for retries and multi-replica safety.

use std::time::Duration as StdDuration;

use chrono::{Duration, Utc};
use futures::StreamExt;
use sea_orm::EntityTrait;

use super::round_finish::drive_round_pipeline;
use super::{RoundSchedulerScope, ADVANCE_BUDGET_SECS};
use crate::app_state::SharedState;
use crate::models::data::game;
use crate::utils::enums::{ChallengeReviewStatus, ChallengeType};
use crate::utils::error::AppResult;

const DEFAULT_WARMUP_SECONDS: i64 = 1_800;
const DEFAULT_GAME_CONCURRENCY: usize = 4;
const KOTH_START_NEEDED_SQL: &str = r#"
    SELECT challenge.id, challenge.runtime_profile, challenge.ad_allow_egress,
           NULLIF(BTRIM(challenge.container_image), '') IS NOT NULL
      FROM "GameChallenges" challenge
      JOIN "Games" game
        ON game.id = challenge.game_id
      LEFT JOIN "KothTargets" target
        ON target.game_id = challenge.game_id
       AND target.challenge_id = challenge.id
     WHERE challenge.game_id = $1
       AND challenge.is_enabled = TRUE
       AND challenge.review_status = $2
       AND challenge."Type" = $3
       AND game.koth_scoring_start_round IS NULL
       AND (
            NULLIF(BTRIM(challenge.container_image), '') IS NULL
            OR challenge.build_status = $4
       )
       AND (
            target.id IS NULL
            OR (
                NULLIF(BTRIM(challenge.container_image), '') IS NOT NULL
                AND target.container_id IS NULL
            )
       )
"#;

#[derive(Clone, Copy, Debug, sqlx::FromRow)]
struct ActiveGame {
    id: i32,
    start_time_utc: chrono::DateTime<Utc>,
    end_time_utc: chrono::DateTime<Utc>,
    ad_warmup_seconds: Option<i32>,
    ad_min_grace_period_seconds: Option<i32>,
    ad_scoring_paused: bool,
    network_bound: bool,
}

#[derive(Clone, Copy, Debug, sqlx::FromRow)]
struct LatestRound {
    id: i32,
    number: i32,
    end_time_utc: chrono::DateTime<Utc>,
    pipeline_complete: bool,
    pipeline_in_flight: bool,
}

impl LatestRound {
    fn cursor(self) -> crate::services::ad_engine::RoundCursor {
        crate::services::ad_engine::RoundCursor {
            id: self.id,
            number: self.number,
        }
    }
}

fn game_concurrency() -> usize {
    std::env::var("RSCTF_AD_GAME_CONCURRENCY")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| (1..=16).contains(value))
        .unwrap_or(DEFAULT_GAME_CONCURRENCY)
}

fn scope_accepts(scope: RoundSchedulerScope, network_bound: bool) -> bool {
    match scope {
        RoundSchedulerScope::All => true,
        RoundSchedulerScope::ManagedOnly => !network_bound,
        RoundSchedulerScope::NetworkBoundOnly => network_bound,
    }
}

fn required_network_bound(scope: RoundSchedulerScope) -> Option<bool> {
    match scope {
        RoundSchedulerScope::All => None,
        RoundSchedulerScope::ManagedOnly => Some(false),
        RoundSchedulerScope::NetworkBoundOnly => Some(true),
    }
}

fn minimum_round_runway_seconds(grace_seconds: Option<i32>) -> i64 {
    i64::from(
        grace_seconds
            .unwrap_or(crate::services::ad_engine::DEFAULT_CHECKER_GRACE_SECONDS)
            .clamp(1, 60),
    ) + i64::try_from(
        crate::services::ad_engine::FLAG_DELIVERY_PUBLICATION_RESERVE_SECONDS
            + crate::services::ad_engine::CHECKER_MINIMUM_RUNWAY_SECONDS
            + crate::services::ad_engine::CHECKER_SCHEDULER_OUTER_MARGIN_SECONDS,
    )
    .unwrap_or(i64::MAX)
}

fn has_minimum_round_runway(
    event_end: chrono::DateTime<Utc>,
    now: chrono::DateTime<Utc>,
    grace_seconds: Option<i32>,
) -> bool {
    event_end.signed_duration_since(now)
        >= Duration::seconds(minimum_round_runway_seconds(grace_seconds))
}

/// Advance every due game without allowing one slow game's checker pipeline to
/// delay the rest of the event field.
pub(super) async fn advance_ad_rounds(
    state: &SharedState,
    scope: RoundSchedulerScope,
) -> AppResult<u64> {
    let now = Utc::now();
    let games = sqlx::query_as::<_, ActiveGame>(concat!(
        r#"SELECT game.id, game.start_time_utc, game.end_time_utc,
                  game.ad_warmup_seconds, game.ad_min_grace_period_seconds,
                  game.ad_scoring_paused,
                  EXISTS (
                    SELECT 1
                      FROM "GameChallenges" challenge
                     WHERE challenge.game_id = game.id
                       AND challenge.is_enabled = TRUE
                       AND challenge.review_status = $2
                       AND challenge."Type" = $3
                       AND "#,
        include_str!("../ad/engine/network_bound_challenge.sql"),
        r#") AS network_bound
             FROM "Games" game
            WHERE game.start_time_utc <= $1 AND game.end_time_utc > $1"#
    ))
    .bind(now)
    .bind(ChallengeReviewStatus::Active as i16)
    .bind(ChallengeType::AttackDefense as i16)
    .fetch_all(state.pg())
    .await
    .map_err(|error| crate::utils::error::AppError::internal(error.to_string()))?;
    let games = games
        .into_iter()
        .filter(|game| scope_accepts(scope, game.network_bound));
    let mut work = futures::stream::iter(games)
        .map(|game| async move {
            let game_id = game.id;
            match advance_game(state, game, scope).await {
                Ok(advanced) => advanced,
                Err(error) => {
                    tracing::warn!(game = game_id, %error, "cron: game round driver failed");
                    false
                }
            }
        })
        .buffer_unordered(game_concurrency());
    let mut advanced = 0u64;
    while let Some(did_advance) = work.next().await {
        advanced += u64::from(did_advance);
    }
    Ok(advanced)
}

async fn advance_game(
    state: &SharedState,
    schedule: ActiveGame,
    scope: RoundSchedulerScope,
) -> AppResult<bool> {
    if crate::services::ad::maintenance::enter_if_due(state, schedule.id).await? {
        return Ok(true);
    }
    if schedule.ad_scoring_paused {
        return Ok(false);
    }

    let (has_engine_challenge, network_bound): (bool, bool) = sqlx::query_as(concat!(
        r#"SELECT
             EXISTS(
               SELECT 1 FROM "GameChallenges"
                WHERE game_id = $1 AND is_enabled = TRUE
                  AND review_status = $2 AND "Type" IN ($3,$4)
             ),
             EXISTS(
               SELECT 1 FROM "GameChallenges" challenge
                WHERE challenge.game_id = $1 AND challenge.is_enabled = TRUE
                  AND challenge.review_status = $2 AND challenge."Type" = $3
                  AND "#,
        include_str!("../ad/engine/network_bound_challenge.sql"),
        ")"
    ))
    .bind(schedule.id)
    .bind(ChallengeReviewStatus::Active as i16)
    .bind(ChallengeType::AttackDefense as i16)
    .bind(ChallengeType::KingOfTheHill as i16)
    .fetch_one(state.pg())
    .await
    .map_err(|error| crate::utils::error::AppError::internal(error.to_string()))?;
    if !has_engine_challenge || !scope_accepts(scope, network_bound) {
        return Ok(false);
    }

    let latest = sqlx::query_as::<_, LatestRound>(
        r#"SELECT id, number, end_time_utc,
                  pipeline_completed_at IS NOT NULL AS pipeline_complete,
                  pipeline_lease_token IS NOT NULL
                    AND pipeline_lease_until > clock_timestamp()
                    AS pipeline_in_flight
             FROM "AdRounds" WHERE game_id = $1
            ORDER BY number DESC, id DESC LIMIT 1"#,
    )
    .bind(schedule.id)
    .fetch_optional(state.pg())
    .await
    .map_err(|error| crate::utils::error::AppError::internal(error.to_string()))?;
    // A committed round may be unfinished after a crash. Recover it before
    // considering its successor; the durable lease rejects duplicate owners.
    // Once its authoritative deadline passes, fence remaining writers and turn
    // missing evidence into platform voids so checker latency cannot stretch
    // every later round.
    if let Some(current) = &latest {
        if !current.pipeline_complete {
            if current.pipeline_in_flight {
                return Ok(false);
            }
            let game = load_game_model(state, schedule.id).await?;
            spawn_round_pipeline(
                state,
                game,
                current.id,
                current.number,
                None,
                pipeline_budget(current.end_time_utc),
            );
            return Ok(true);
        }
    }

    let now = Utc::now();
    let warmup = schedule
        .ad_warmup_seconds
        .map(i64::from)
        .unwrap_or(DEFAULT_WARMUP_SECONDS);
    let due = latest.as_ref().map_or(
        now >= schedule.start_time_utc + Duration::seconds(warmup),
        |round| round.end_time_utc <= now,
    );
    if !due {
        // Warmup discovery must never delay recovery of an unfinished round.
        // A due round already reconciles both modes below. Leave completion
        // to the durable job instead of waiting on one hill in this scan.
        if koth_start_needed_with(state.pg(), schedule.id, |id, profile, egress| {
            if let Some(reason) =
                crate::services::ad::runtime_readiness::managed_block(state, profile, egress)
            {
                reason.report(state, schedule.id, id);
                false
            } else {
                true
            }
        })
        .await?
        {
            crate::services::ad::provision::request_ad_reconcile_job(
                state,
                schedule.id,
                false,
                true,
            )
            .await?;
        }
        return Ok(false);
    }
    if !has_minimum_round_runway(
        schedule.end_time_utc,
        now,
        schedule.ad_min_grace_period_seconds,
    ) {
        // A clipped terminal pseudo-round would make every participant's flag
        // and checker sample platform-owned. Stop cleanly instead; event-end
        // settlement closes the last real round.
        return Ok(false);
    }

    // Readiness work can include a slow container-runtime call. Keep that delay
    // outside the persisted scoring window so a healthy service still receives
    // a truthful tick after the platform becomes ready. Preparation revalidates
    // every service identity while holding the game lock.
    let game = load_game_model(state, schedule.id).await?;
    let repair_failures = match async {
        let job = crate::services::ad::provision::request_ad_reconcile_job(
            state,
            schedule.id,
            false,
            true,
        )
        .await?;
        let job = crate::services::control_jobs::wait_for_terminal(
            state.pg(),
            job.id,
            std::time::Duration::from_secs(90),
        )
        .await?;
        crate::services::control_jobs::result_count(&job, "failures")
    }
    .await
    {
        Ok(failures) => failures,
        Err(error) => {
            tracing::warn!(
                game = schedule.id,
                %error,
                "cron: managed A&D service readiness failed before round preparation"
            );
            1
        }
    };
    if repair_failures > 0 {
        tracing::warn!(
            game = schedule.id,
            failed = repair_failures,
            "cron: managed A&D service readiness was incomplete before round preparation"
        );
    }
    let now = Utc::now();
    if !has_minimum_round_runway(
        schedule.end_time_utc,
        now,
        schedule.ad_min_grace_period_seconds,
    ) {
        // Do not create a terminal pseudo-round when readiness consumed the
        // remaining event window. The failed work is platform downtime, not a
        // participant sample.
        return Ok(false);
    }

    let prepared = match crate::services::ad_engine::prepare_round(
        &state.db,
        schedule.id,
        latest.map(LatestRound::cursor),
        required_network_bound(scope),
        now,
    )
    .await
    {
        Ok(prepared) => prepared,
        Err(error) => {
            tracing::warn!(game = schedule.id, %error, "cron: round preparation failed");
            return Ok(false);
        }
    };
    state
        .cache
        .remove(&format!("latestround:{}", schedule.id))
        .await;
    let round_id = prepared.id;
    let round_number = prepared.number;
    let budget = pipeline_budget(prepared.ends_at);
    spawn_round_pipeline(state, game, round_id, round_number, Some(prepared), budget);
    Ok(true)
}

async fn koth_start_needed_with<'e, E>(
    executor: E,
    game_id: i32,
    mut eligible: impl FnMut(i32, Option<&str>, bool) -> bool,
) -> AppResult<bool>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    let mut candidates =
        sqlx::query_as::<_, (i32, Option<String>, bool, bool)>(KOTH_START_NEEDED_SQL)
            .bind(game_id)
            .bind(ChallengeReviewStatus::Active as i16)
            .bind(ChallengeType::KingOfTheHill as i16)
            .bind(crate::utils::enums::ChallengeBuildStatus::Success as i16)
            .fetch(executor);
    let mut needed = false;
    while let Some(candidate) = candidates.next().await {
        let (id, profile, egress, managed) = candidate?;
        needed |= !managed || eligible(id, profile.as_deref(), egress);
    }
    Ok(needed)
}

/// Run one game's long-lived publication/checker pipeline independently of the
/// five-second discovery scan. PostgreSQL's durable round lease remains the
/// authority when another replica or a later scan observes the same round.
/// Keeping this work out of the scan prevents one 60-second event from delaying
/// the boundary of every other concurrently active event.
fn spawn_round_pipeline(
    state: &SharedState,
    game: game::Model,
    round_id: i32,
    round_number: i32,
    prepared: Option<crate::services::ad_engine::AdvancedRound>,
    budget: StdDuration,
) {
    let state = state.clone();
    tokio::spawn(async move {
        if let Err(error) = drive_round_pipeline(&state, &game, round_id, prepared, budget).await {
            tracing::warn!(
                game = game.id,
                round = round_number,
                %error,
                "cron: round pipeline failed"
            );
        }
    });
}

/// Container reconciliation still consumes the established complete game
/// entity. Load it only for a due/recovery mutation; the five-second polling
/// path above remains a compact raw-sqlx projection.
async fn load_game_model(state: &SharedState, game_id: i32) -> AppResult<game::Model> {
    game::Entity::find_by_id(game_id)
        .one(&state.db)
        .await?
        .ok_or_else(|| crate::utils::error::AppError::not_found("Game not found"))
}

/// Leave a one-second persistence margin before the authoritative deadline.
/// The engine's configured 30..600 second tick remains the outer bound; the
/// global cap protects unusual long-tick events from a wedged checker.
fn pipeline_budget(deadline: chrono::DateTime<Utc>) -> StdDuration {
    let remaining = deadline
        .signed_duration_since(Utc::now())
        .to_std()
        .unwrap_or(StdDuration::from_secs(1));
    remaining
        .saturating_sub(StdDuration::from_secs(1))
        .max(StdDuration::from_secs(1))
        .min(StdDuration::from_secs(ADVANCE_BUDGET_SECS))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scheduler_scopes_partition_network_bound_games_without_overlap() {
        assert!(scope_accepts(RoundSchedulerScope::All, false));
        assert!(scope_accepts(RoundSchedulerScope::All, true));

        assert!(scope_accepts(RoundSchedulerScope::ManagedOnly, false));
        assert!(!scope_accepts(RoundSchedulerScope::ManagedOnly, true));

        assert!(!scope_accepts(RoundSchedulerScope::NetworkBoundOnly, false));
        assert!(scope_accepts(RoundSchedulerScope::NetworkBoundOnly, true));

        assert_eq!(required_network_bound(RoundSchedulerScope::All), None);
        assert_eq!(
            required_network_bound(RoundSchedulerScope::ManagedOnly),
            Some(false)
        );
        assert_eq!(
            required_network_bound(RoundSchedulerScope::NetworkBoundOnly),
            Some(true)
        );
    }

    #[test]
    fn game_concurrency_default_is_bounded() {
        let value = game_concurrency();
        assert!((1..=16).contains(&value));
    }

    #[test]
    fn terminal_round_runway_matches_the_validated_tick_reserve() {
        assert_eq!(minimum_round_runway_seconds(None), 15);
        assert_eq!(minimum_round_runway_seconds(Some(18)), 30);
    }

    #[test]
    fn readiness_delay_is_rechecked_before_a_max_grace_round_is_created() {
        let before_readiness = Utc::now();
        let event_end = before_readiness + Duration::seconds(72);
        assert!(has_minimum_round_runway(
            event_end,
            before_readiness,
            Some(60)
        ));
        assert!(!has_minimum_round_runway(
            event_end,
            before_readiness + Duration::seconds(1),
            Some(60)
        ));
    }

    #[test]
    fn pipeline_budget_keeps_a_deadline_margin_and_global_cap() {
        let short = pipeline_budget(Utc::now() + Duration::seconds(10));
        assert!((StdDuration::from_secs(8)..=StdDuration::from_secs(9)).contains(&short));
        let long = pipeline_budget(Utc::now() + Duration::seconds(600));
        assert_eq!(long, StdDuration::from_secs(ADVANCE_BUDGET_SECS));
    }

    #[tokio::test]
    #[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
    async fn managed_hill_is_requested_once_after_its_build_becomes_ready() {
        use sqlx::{Connection, PgConnection};

        let database_url = std::env::var("RSCTF_TEST_DATABASE_URL")
            .expect("RSCTF_TEST_DATABASE_URL must point to disposable PostgreSQL");
        let mut connection = PgConnection::connect(&database_url).await.unwrap();
        sqlx::query(
            r#"CREATE TEMP TABLE "Games" (
                   id INTEGER PRIMARY KEY,
                   koth_scoring_start_round INTEGER
               )"#,
        )
        .execute(&mut connection)
        .await
        .unwrap();
        sqlx::query(
            r#"CREATE TEMP TABLE "GameChallenges" (
                   id INTEGER PRIMARY KEY,
                   game_id INTEGER NOT NULL,
                   is_enabled BOOLEAN NOT NULL,
                   review_status SMALLINT NOT NULL,
                   "Type" SMALLINT NOT NULL,
                   container_image TEXT,
                   ad_allow_egress BOOLEAN NOT NULL DEFAULT FALSE,
                   runtime_profile TEXT,
                   build_status SMALLINT NOT NULL
               )"#,
        )
        .execute(&mut connection)
        .await
        .unwrap();
        sqlx::query(
            r#"INSERT INTO "Games" (id, koth_scoring_start_round)
               VALUES (11, NULL)"#,
        )
        .execute(&mut connection)
        .await
        .unwrap();
        sqlx::query(
            r#"CREATE TEMP TABLE "KothTargets" (
                   id INTEGER PRIMARY KEY,
                   game_id INTEGER NOT NULL,
                   challenge_id INTEGER NOT NULL,
                   container_id TEXT
               )"#,
        )
        .execute(&mut connection)
        .await
        .unwrap();
        sqlx::query(
            r#"INSERT INTO "GameChallenges"
                 (id, game_id, is_enabled, review_status, "Type",
                  container_image, build_status)
               VALUES (7, 11, TRUE, $1, $2, 'rsctf/hill:latest', $3)"#,
        )
        .bind(ChallengeReviewStatus::Active as i16)
        .bind(ChallengeType::KingOfTheHill as i16)
        .bind(crate::utils::enums::ChallengeBuildStatus::Failed as i16)
        .execute(&mut connection)
        .await
        .unwrap();

        let docker = |_: i32, _: Option<&str>, egress: bool| !egress;
        assert!(!koth_start_needed_with(&mut connection, 11, docker)
            .await
            .unwrap());
        sqlx::query(r#"UPDATE "GameChallenges" SET build_status = $1 WHERE id = 7"#)
            .bind(crate::utils::enums::ChallengeBuildStatus::Success as i16)
            .execute(&mut connection)
            .await
            .unwrap();
        assert!(koth_start_needed_with(&mut connection, 11, docker)
            .await
            .unwrap());

        sqlx::query(
            r#"INSERT INTO "GameChallenges"
            SELECT 8, game_id, is_enabled, review_status, "Type", container_image,
                   TRUE, 'docker', build_status FROM "GameChallenges" WHERE id=7"#,
        )
        .execute(&mut connection)
        .await
        .unwrap();
        // A blocked sibling cannot suppress a ready hill.
        assert!(koth_start_needed_with(&mut connection, 11, docker)
            .await
            .unwrap());

        sqlx::query(
            r#"INSERT INTO "KothTargets"
                 (id, game_id, challenge_id, container_id)
               VALUES (9, 11, 7, 'runtime-7')"#,
        )
        .execute(&mut connection)
        .await
        .unwrap();
        // The only missing target is incompatible. No new job until corrected.
        assert!(!koth_start_needed_with(&mut connection, 11, docker)
            .await
            .unwrap());
        assert!(koth_start_needed_with(&mut connection, 11, |_, _, _| true)
            .await
            .unwrap());
        sqlx::query(r#"UPDATE "GameChallenges" SET ad_allow_egress=FALSE WHERE id=8"#)
            .execute(&mut connection)
            .await
            .unwrap();
        assert!(koth_start_needed_with(&mut connection, 11, docker)
            .await
            .unwrap());

        sqlx::query(r#"DELETE FROM "KothTargets" WHERE id = 9"#)
            .execute(&mut connection)
            .await
            .unwrap();
        sqlx::query(r#"UPDATE "Games" SET koth_scoring_start_round = 1 WHERE id = 11"#)
            .execute(&mut connection)
            .await
            .unwrap();
        assert!(!koth_start_needed_with(&mut connection, 11, docker)
            .await
            .unwrap());
    }
}
