//! Live-roster and challenge visibility checks shared by play and reporting.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use std::collections::{BTreeSet, HashMap};

use crate::services::live_roster::{self, LiveParticipationIdentity};
use crate::utils::single_flight::PgAdvisoryLock;
use crate::utils::{
    enums::{ChallengeReviewStatus, GamePermission, ParticipationStatus},
    error::{AppError, AppResult},
};
use chrono::{DateTime, Utc};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PlayAccessPhase {
    Live,
    Archived,
}

#[derive(Debug)]
pub(crate) struct LockedPlayScope {
    practice_mode: bool,
    start_time_utc: DateTime<Utc>,
    end_time_utc: DateTime<Utc>,
}

type LockedPlayScopeRow = (bool, DateTime<Utc>, DateTime<Utc>, Option<i32>);

impl LockedPlayScope {
    /// Read the database clock only after every potentially-blocking advisory
    /// and row lock has been acquired. A request queued behind an editor or
    /// another ChallengeOpened writer can therefore never carry a stale live
    /// decision across the event deadline.
    pub(crate) async fn phase_at_db_clock(
        &self,
        connection: &mut sqlx::PgConnection,
    ) -> AppResult<PlayAccessPhase> {
        let observed_at: DateTime<Utc> = sqlx::query_scalar("SELECT clock_timestamp()")
            .fetch_one(connection)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
        if observed_at < self.start_time_utc {
            return Err(AppError::game_not_started());
        }
        Ok(if !self.practice_mode && observed_at >= self.end_time_utc {
            PlayAccessPhase::Archived
        } else {
            PlayAccessPhase::Live
        })
    }
}

/// Lock the exact game/participation, current division policy, and every
/// challenge that will be emitted. Official editor paths update the parent
/// Division row before replacing overrides, so its shared row lock also closes
/// the otherwise-unlockable "missing override gets inserted" race.
pub(crate) async fn lock_play_scope_on(
    connection: &mut sqlx::PgConnection,
    game_id: i32,
    team_id: i32,
    participation_id: i32,
    challenge_ids: &[i32],
) -> AppResult<LockedPlayScope> {
    let scope: Option<LockedPlayScopeRow> = sqlx::query_as(
        r#"SELECT game.practice_mode, game.start_time_utc, game.end_time_utc,
                  participation.division_id
             FROM "Games" game
             JOIN "Participations" participation
               ON participation.game_id = game.id
              AND participation.id = $2
              AND participation.team_id = $3
            WHERE game.id = $1
              AND game.deletion_pending = FALSE
              AND participation.status = $4
            FOR SHARE OF game, participation"#,
    )
    .bind(game_id)
    .bind(participation_id)
    .bind(team_id)
    .bind(ParticipationStatus::Accepted as i16)
    .fetch_optional(&mut *connection)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let Some((practice_mode, start_time_utc, end_time_utc, division_id)) = scope else {
        return Err(AppError::Forbidden);
    };

    // Callers can pass scoreboard-derived ids in arbitrary category order.
    // De-duplicate before comparing the exact authorized database set.
    let expected: Vec<i32> = challenge_ids
        .iter()
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    // Division policy writers always lock/update this parent before replacing
    // its override rows. Take it before challenge rows to preserve the global
    // game -> division -> challenge read order.
    let division_default = if let Some(division_id) = division_id {
        let stored: Option<i32> = sqlx::query_scalar(
            r#"SELECT default_permissions
                 FROM "Divisions"
                WHERE id = $1 AND game_id = $2
                FOR SHARE"#,
        )
        .bind(division_id)
        .bind(game_id)
        .fetch_optional(&mut *connection)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
        Some(stored.ok_or_else(|| AppError::not_found("Challenge not found"))?)
    } else {
        None
    };

    if !expected.is_empty() {
        let playable: Vec<i32> = sqlx::query_scalar(
            r#"SELECT challenge.id
             FROM "GameChallenges" challenge
            WHERE challenge.game_id = $1
              AND challenge.id = ANY($2)
              AND challenge.is_enabled = TRUE
              AND challenge.review_status = $3
              AND challenge.deletion_pending = FALSE
            ORDER BY challenge.id
            FOR SHARE OF challenge"#,
        )
        .bind(game_id)
        .bind(&expected)
        .bind(ChallengeReviewStatus::Active as i16)
        .fetch_all(&mut *connection)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
        if playable != expected {
            return Err(AppError::not_found("Challenge not found"));
        }
    }

    if let (Some(division_id), Some(default_permissions)) = (division_id, division_default) {
        let overrides: HashMap<i32, i32> = sqlx::query_as::<_, (i32, i32)>(
            r#"SELECT challenge_id, permissions
                 FROM "DivisionChallengeConfigs"
                WHERE division_id = $1 AND challenge_id = ANY($2)
                FOR SHARE"#,
        )
        .bind(division_id)
        .bind(&expected)
        .fetch_all(&mut *connection)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?
        .into_iter()
        .collect();
        let every_challenge_visible = expected.iter().all(|challenge_id| {
            GamePermission(
                overrides
                    .get(challenge_id)
                    .copied()
                    .unwrap_or(default_permissions),
            )
            .contains(GamePermission::VIEW_CHALLENGE)
        });
        if !every_challenge_visible {
            return Err(AppError::not_found("Challenge not found"));
        }
    }

    Ok(LockedPlayScope {
        practice_mode,
        start_time_utc,
        end_time_utc,
    })
}

pub(crate) async fn lock_live_challenge(
    pool: &sqlx::PgPool,
    caller: LiveParticipationIdentity<'_>,
    challenge_id: i32,
) -> AppResult<PgAdvisoryLock> {
    let mut roster = live_roster::try_acquire_participation_fence(
        pool,
        caller.user_id,
        caller.expected_security_stamp,
        caller.game_id,
        caller.team_id,
        caller.participation_id,
        true,
    )
    .await?
    .ok_or(AppError::Forbidden)?;
    let scope = lock_play_scope_on(
        roster.transaction_mut(),
        caller.game_id,
        caller.team_id,
        caller.participation_id,
        &[challenge_id],
    )
    .await?;
    if scope.phase_at_db_clock(roster.transaction_mut()).await? == PlayAccessPhase::Archived {
        return Err(AppError::game_ended());
    }
    Ok(roster)
}
