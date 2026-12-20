//! Select the committed successor on replay. Only a new round needs a new window.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use super::*;

pub(super) async fn resolve(
    tx: &mut sqlx::Transaction<'static, sqlx::Postgres>,
    game_id: i32,
    game_settings: &GameSettings,
    expected_latest: Option<RoundCursor>,
    has_api_hill: bool,
    now: chrono::DateTime<Utc>,
) -> AppResult<(RoundRow, bool)> {
    let latest: Option<RoundRow> = sqlx::query_as(
        r#"SELECT id, number, start_time_utc, end_time_utc, finalized
             FROM "AdRounds"
            WHERE game_id = $1
            ORDER BY number DESC
            LIMIT 1
            FOR UPDATE"#,
    )
    .bind(game_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;

    let expected_identity = expected_latest.map(|round| (round.id, round.number));
    let latest_identity = latest.as_ref().map(|round| (round.0, round.1));
    match classify_round_target(latest_identity, expected_identity) {
        RoundTargetDisposition::Stale => {
            return Err(AppError::conflict(
                "Round advanced beyond the requested target. Refresh and retry.",
            ))
        }
        RoundTargetDisposition::Repair => {
            // Do not close the prior round twice or use the successor's end as
            // a new scheduling boundary. Validate both parts of the cursor.
            if let Some(previous) = expected_latest {
                sqlx::query(
                    r#"SELECT id FROM "AdRounds" WHERE game_id=$1 AND id=$2 AND number=$3
                          AND finalized AND pipeline_completed_at IS NOT NULL"#,
                )
                .bind(game_id)
                .bind(previous.id)
                .bind(previous.number)
                .fetch_optional(&mut **tx)
                .await
                .map_err(|error| AppError::internal(error.to_string()))?
                .ok_or_else(|| AppError::conflict("Round predecessor changed"))?;
            }
            let round = latest
                .filter(|row| !row.4)
                .ok_or_else(|| AppError::conflict("Round already finalized"))?;
            return Ok((round, false));
        }
        RoundTargetDisposition::Advance => {}
    }

    let target_number = expected_identity.map_or(1, |round| round.1 + 1);
    if let Some(expected) = expected_latest {
        let pipeline_complete: bool = sqlx::query_scalar(
            r#"SELECT pipeline_completed_at IS NOT NULL
                 FROM "AdRounds" WHERE id = $1 AND game_id = $2"#,
        )
        .bind(expected.id)
        .bind(game_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?
        .ok_or_else(|| AppError::conflict("Expected round no longer exists"))?;
        if !pipeline_complete {
            return Err(AppError::conflict(
                "The current round checker pipeline is still in flight",
            ));
        }
        sqlx::query(
            r#"UPDATE "AdCheckResults"
                  SET status = $2,
                      message = 'checker pass incomplete when the next round opened',
                      checked_at = $3,
                      sla_credit = 0.0,
                      flag_verified = FALSE
                WHERE round_id = $1 AND sla_credit IS NULL"#,
        )
        .bind(expected.id)
        .bind(AdCheckStatus::InternalError as i16)
        .bind(now)
        .execute(&mut **tx)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;

        sqlx::query(r#"UPDATE "AdRounds" SET finalized = TRUE WHERE id = $1"#)
            .bind(expected.id)
            .execute(&mut **tx)
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;

        sqlx::query(
            r#"INSERT INTO "KothControlResults"
                 (game_id, challenge_id, ad_round_id, controlling_participation_id,
                  responsible_participation_id, marker_observed, status,
                  error_message, checked_at,
                  is_scorable, void_reason, cycle_id, container_id,
                  confirmation_streak, confirmed_participation_id,
                  token_window_attempt)
               SELECT $1, target.challenge_id, $2, NULL, participation.id,
                      FALSE, 3,
                      'checker result unavailable; scoring sample void', $3,
                      FALSE, 'checker result unavailable; scoring sample void',
                      crown.id, target.container_id,
                      CASE WHEN crown.id IS NULL THEN NULL ELSE 0 END,
                      target.holder_participation_id,
                      COALESCE(crown.reset_attempt, 0)
                 FROM "KothTargets" target
                 JOIN "GameChallenges" challenge
                   ON challenge.id = target.challenge_id
                  AND challenge.game_id = target.game_id
                 LEFT JOIN "Participations" participation
                   ON participation.id = target.holder_participation_id
                  AND participation.game_id = target.game_id
                  AND participation.status = $4
                 LEFT JOIN LATERAL (
                   SELECT cycle.id, cycle.reset_attempt FROM "KothCrownCycles" cycle
                    WHERE cycle.game_id = target.game_id
                      AND cycle.challenge_id = target.challenge_id
                      AND (
                        SELECT number FROM "AdRounds" WHERE id = $2
                      ) BETWEEN cycle.planned_start_round AND cycle.planned_end_round
                    ORDER BY cycle.cycle_number DESC LIMIT 1
                 ) crown ON TRUE
                WHERE target.game_id = $1
                  AND challenge.is_enabled = TRUE
                  AND challenge.review_status = $5
                  AND challenge."Type" = $6
               ON CONFLICT (game_id, challenge_id, ad_round_id) DO NOTHING"#,
        )
        .bind(game_id)
        .bind(expected.id)
        .bind(now)
        .bind(ParticipationStatus::Accepted as i16)
        .bind(ChallengeReviewStatus::Active as i16)
        .bind(ChallengeType::KingOfTheHill as i16)
        .execute(&mut **tx)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    }

    let defaults = AdScoringConfig::from_env();
    let tick_seconds = game_settings
        .ad_tick_seconds
        .map(i64::from)
        .filter(|seconds| (30..=600).contains(seconds))
        .unwrap_or(defaults.tick_seconds.clamp(30, 600));
    let warmup_seconds = game_settings
        .ad_warmup_seconds
        .map(i64::from)
        .filter(|seconds| *seconds >= 0)
        .unwrap_or(defaults.warmup_seconds.max(0));
    // Derive the next identity from the prior boundary, then persist the actual
    // durable preparation boundary when polling arrived late. A platform-delay
    // interval is not presented to players as if it were playable round time.
    let (nominal_start, nominal_end) = authoritative_round_window(
        game_settings.start_time_utc,
        game_settings.end_time_utc,
        warmup_seconds,
        tick_seconds,
        latest.as_ref().map(|round| round.3),
    )
    .ok_or_else(|| AppError::conflict("No scoring round remains before the event deadline"))?;
    let grace_seconds = i64::from(
        game_settings
            .ad_min_grace_period_seconds
            .unwrap_or(super::super::DEFAULT_CHECKER_GRACE_SECONDS)
            .clamp(1, 60),
    );
    let minimum_duration_seconds = minimum_round_duration_seconds(grace_seconds, has_api_hill);
    let (scheduled_start, requested_ends_at, reanchored) = playable_round_window(
        (nominal_start, nominal_end),
        game_settings.end_time_utc,
        tick_seconds,
        now,
        minimum_duration_seconds,
    )
    .ok_or_else(|| {
        AppError::conflict(
            "No scoring round remains with enough publication and checker runway before the event deadline",
        )
    })?;
    if reanchored {
        // Do not replay elapsed time with live flags and lifecycle work after
        // scheduler delay. The visible boundary gap is field-wide platform
        // downtime; the next playable round starts at durable preparation.
        tracing::warn!(
            game = game_id,
            skipped_from = %nominal_start,
            recovered_at = %now,
            "re-anchoring A&D round after scheduler delay"
        );
    }
    if scheduled_start > now {
        return Err(AppError::conflict("The next round boundary is not due"));
    }
    let inserted: Option<RoundRow> = sqlx::query_as(
        r#"INSERT INTO "AdRounds"
             (game_id, number, start_time_utc, end_time_utc, finalized)
           VALUES ($1, $2, $3, $4, FALSE)
           ON CONFLICT (game_id, number) DO NOTHING
           RETURNING id, number, start_time_utc, end_time_utc, finalized"#,
    )
    .bind(game_id)
    .bind(target_number)
    .bind(scheduled_start)
    .bind(requested_ends_at)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let created = inserted.is_some();
    let round = match inserted {
        Some(round) => round,
        None => sqlx::query_as(
            r#"SELECT id, number, start_time_utc, end_time_utc, finalized
                 FROM "AdRounds"
                WHERE game_id = $1 AND number = $2
                FOR UPDATE"#,
        )
        .bind(game_id)
        .bind(target_number)
        .fetch_one(&mut **tx)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?,
    };

    Ok((round, created))
}
