//! One renewable, unscored SSH proof per hosted service. The flag itself stays
//! in AdFlags. A new attempt cannot extend a flag's lifetime or displace a newer one.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use crate::models::data::participation;
use crate::utils::enums::{ChallengeReviewStatus, ChallengeType, ParticipationStatus};
use crate::utils::error::{AppError, AppResult};

pub(crate) struct ChallengeId(pub i32);
pub(crate) struct FlagId(pub i32);

pub(crate) fn validate_policy(
    kind: ChallengeType,
    self_hosted: bool,
    requires_flag: bool,
    allow_own: bool,
) -> AppResult<()> {
    if allow_own && (kind != ChallengeType::AttackDefense || self_hosted || !requires_flag) {
        return Err(AppError::bad_request(
            "Own-flag SSH unlock requires a platform-hosted A&D challenge with a recent flag required for SSH.",
        ));
    }
    Ok(())
}

/// Called inside the existing submit transaction after the roster and challenge
/// visibility checks. Recheck the flag, service, policy and open round at write time.
pub(crate) async fn record(
    db: &mut sqlx::PgConnection,
    team: &participation::Model,
    challenge: ChallengeId,
    flag: FlagId,
) -> AppResult<bool> {
    Ok(sqlx::query_scalar(
        r#"WITH eligible AS MATERIALIZED (
            SELECT s.id AS service_id, s.participation_id, s.challenge_id,
                   f.id AS flag_id, planted.number AS planted_round
              FROM "AdFlags" f
              JOIN "AdTeamServices" s ON s.id=f.team_service_id
              JOIN "AdRounds" planted ON planted.id=f.round_id AND planted.game_id=s.game_id
              JOIN "Participations" p ON p.id=s.participation_id AND p.game_id=s.game_id
              JOIN "GameChallenges" c ON c.id=s.challenge_id AND c.game_id=s.game_id
              JOIN "Games" g ON g.id=s.game_id
              CROSS JOIN LATERAL (
                  SELECT number, finalized, flags_published_at FROM "AdRounds"
                   WHERE game_id=g.id ORDER BY number DESC LIMIT 1 FOR SHARE
              ) latest
             WHERE s.game_id=$1 AND p.id=$2 AND c.id=$3 AND f.id=$4
               AND p.status=$5 AND c."Type"=$6 AND c.review_status=$7
               AND c.is_enabled AND NOT c.deletion_pending AND NOT g.deletion_pending
               AND NOT c.ad_self_hosted AND c.ad_ssh_requires_flag AND c.ad_allow_own_flag_for_ssh_unlock
               AND NOT EXISTS (SELECT 1 FROM "AdPatchStarters" a WHERE a.challenge_id=c.id AND a.zip_patch_enabled)
               AND NOT g.ad_scoring_paused AND g.start_time_utc <= clock_timestamp()
               AND clock_timestamp() < g.end_time_utc
               AND NOT latest.finalized AND latest.flags_published_at IS NOT NULL
               AND planted.flags_published_at IS NOT NULL
               AND planted.start_time_utc > c.ad_ssh_own_flag_since
               AND f.planted_at > c.ad_ssh_own_flag_since
               AND planted.number BETWEEN latest.number - LEAST(50, GREATEST(COALESCE(g.ad_flag_lifetime_ticks,$8),1)) + 1
                                      AND latest.number
        ), written AS (
            INSERT INTO "AdSshOwnFlagProofs" AS previous
                (service_id, participation_id, challenge_id, flag_id, planted_round)
            SELECT service_id, participation_id, challenge_id, flag_id, planted_round FROM eligible
            ON CONFLICT (service_id) DO UPDATE SET
                participation_id=EXCLUDED.participation_id, challenge_id=EXCLUDED.challenge_id,
                flag_id=EXCLUDED.flag_id, planted_round=EXCLUDED.planted_round
            WHERE previous.planted_round < EXCLUDED.planted_round
        )
        SELECT EXISTS(SELECT 1 FROM eligible)"#,
    )
    .bind(team.game_id)
    .bind(team.id)
    .bind(challenge.0)
    .bind(flag.0)
    .bind(ParticipationStatus::Accepted as i16)
    .bind(ChallengeType::AttackDefense as i16)
    .bind(ChallengeReviewStatus::Active as i16)
    .bind(crate::services::ad::AD_FLAG_LIFETIME_TICKS_DEFAULT)
    .fetch_one(db)
    .await?)
}
