//! Single-service SLA review. A decision changes the denominator and recovery
//! chain only. Raw checks, delivery receipts, flags and captures are immutable.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use crate::app_state::SharedState;
use crate::middlewares::privilege_authentication::CurrentUser;
use crate::services::ad::scoring;
use crate::services::game_authorization::{lock_game_organizer, manager_or_admin};
use crate::services::scoreboard_invalidation::flush_ad_scoreboard;
use crate::utils::database::begin_sqlx_transaction;
use crate::utils::enums::ChallengeType;
use crate::utils::error::{AppError, AppResult};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use uuid::Uuid;

#[path = "override_check.rs"]
mod correction;
pub(crate) use correction::{override_check, CheckId};
mod timeline;
pub(crate) use timeline::history;
pub use timeline::{AdHistoryQuery, AdServiceHistory};

#[derive(Clone, Copy)]
pub(crate) struct GameId(pub i32);
#[derive(Clone, Copy)]
pub(crate) struct ServiceId(pub i32);
#[derive(Clone, Copy)]
pub(crate) struct RoundNumber(pub i32);
#[derive(Clone, Copy)]
pub(crate) struct Scope(pub GameId, pub ServiceId, pub RoundNumber);

/// Human label for a stored `AdCheckStatus` numeric (matches the `AdCheckStatus`
/// string enum the React console keys its status colours off of).
pub(crate) fn ad_check_status_label(status: i16) -> &'static str {
    match status {
        0 => "Ok",
        1 => "Mumble",
        2 => "Offline",
        4 => "AdminReset",
        _ => "InternalError",
    }
}

const REVIEW_TTL: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
pub enum SlaReason {
    PlatformOutage,
    CheckerFault,
    DeliveryFault,
    ReviewReversed,
}

impl SlaReason {
    fn excluded(self) -> bool {
        !matches!(self, Self::ReviewReversed)
    }

    fn label(self) -> &'static str {
        match self {
            Self::PlatformOutage => "PlatformOutage",
            Self::CheckerFault => "CheckerFault",
            Self::DeliveryFault => "DeliveryFault",
            Self::ReviewReversed => "ReviewReversed",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlaRequest {
    reason: SlaReason,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SlaConfirmation {
    preview_id: Uuid,
    expires_at: i64,
    reason: SlaReason,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlaPreview {
    confirmation: SlaConfirmation,
    service_id: i32,
    participation_id: i32,
    challenge_id: i32,
    round: i32,
    verdict: &'static str,
    #[serde(with = "crate::utils::datetime::millis")]
    checked_at: DateTime<Utc>,
    previously_excluded: bool,
    excluded: bool,
}

// Only the digest of this typed snapshot enters the review cache.
#[derive(Serialize, sqlx::FromRow)]
struct Evidence {
    game_id: i32,
    game_revision: i64,
    team_service_id: i32,
    participation_id: i32,
    challenge_id: i32,
    check_id: i32,
    check_version: String,
    number: i32,
    round_id: i32,
    status: i16,
    checked_at: DateTime<Utc>,
    sla_credit: Option<f64>,
    flag_verified: bool,
    delivered: Option<bool>,
    attempts: Option<i32>,
    revision: i64,
    exclusion_reason: Option<String>,
    reviewable: bool,
}

fn database(error: sqlx::Error) -> AppError {
    AppError::internal(error.to_string())
}

fn stale() -> AppError {
    AppError::conflict("The SLA preview expired or the evidence changed. Review this round again.")
}

impl Evidence {
    async fn read(
        db: &mut sqlx::PgConnection,
        Scope(GameId(game), ServiceId(service), RoundNumber(round)): Scope,
        reason: SlaReason,
    ) -> AppResult<Self> {
        let row = sqlx::query_as::<_, Self>(concat!(
            "WITH review AS (",
            include_str!("sla_evidence.sql"),
            r#")
             SELECT review.* FROM review
             JOIN "GameChallenges" c ON c.id=review.challenge_id AND c.game_id=review.game_id
             JOIN "Participations" p ON p.id=review.participation_id AND p.game_id=review.game_id
             WHERE review.game_id=$1 AND review.team_service_id=$2 AND review.number=$3
               AND c."Type"=$4 AND NOT c.deletion_pending"#,
        ))
        .bind(game)
        .bind(service)
        .bind(round)
        .bind(ChallengeType::AttackDefense as i16)
        .fetch_optional(db)
        .await
        .map_err(database)?
        .ok_or_else(|| AppError::not_found("Check result not found"))?;
        if row.exclusion_reason.is_some() == reason.excluded() {
            return Err(stale());
        }
        if reason.excluded() && !row.reviewable {
            return Err(AppError::conflict(
                "This check is not eligible for SLA exclusion.",
            ));
        }
        Ok(row)
    }

    fn digest(&self, key: &str, confirmation: &SlaConfirmation) -> AppResult<String> {
        let payload = serde_json::to_vec(&(key, self, confirmation))
            .map_err(|error| AppError::internal(error.to_string()))?;
        Ok(crate::utils::codec::sha256_hex(&payload))
    }

    async fn record(
        &self,
        db: &mut sqlx::PgConnection,
        actor: Uuid,
        reason: SlaReason,
    ) -> AppResult<()> {
        // Advance the Games.xmin scoreboard fence atomically with the audit.
        let changed = sqlx::query(
            r#"UPDATE "Games" SET ad_sla_revision=ad_sla_revision+1
                WHERE id=$1 AND ad_sla_revision=$2 AND NOT deletion_pending"#,
        )
        .bind(self.game_id)
        .bind(self.game_revision)
        .execute(&mut *db)
        .await
        .map_err(database)?;
        if changed.rows_affected() != 1 {
            return Err(stale());
        }
        // A concurrent correction to any checker field invalidates the preview.
        let inserted = sqlx::query(
            r#"INSERT INTO "AdSlaDecisions"
               (round_id,team_service_id,revision,excluded,reason,actor_id,
                original_status,checked_at,sla_credit,flag_verified,delivered,attempts)
               SELECT x.round_id,x.team_service_id,$1,$2,$3,$4,x.status,x.checked_at,
                      x.sla_credit,x.flag_verified,$5,$6
                 FROM "AdCheckResults" x
                WHERE x.id=$7 AND x.xmin::text=$8 AND x.sla_credit IS NOT NULL
                  AND x.round_id=$9 AND x.team_service_id=$10
                FOR UPDATE OF x
               ON CONFLICT DO NOTHING"#,
        )
        .bind(self.revision.checked_add(1).ok_or_else(stale)?)
        .bind(reason.excluded())
        .bind(reason.label())
        .bind(actor)
        .bind(self.delivered)
        .bind(self.attempts)
        .bind(self.check_id)
        .bind(&self.check_version)
        .bind(self.round_id)
        .bind(self.team_service_id)
        .execute(&mut *db)
        .await
        .map_err(database)?;
        if inserted.rows_affected() != 1 {
            return Err(stale());
        }
        scoring::invalidate_rollups_from_round(db, self.game_id, self.number).await
    }
}

fn preview_key(game: i32, actor: Uuid) -> String {
    format!("ad-sla-preview:{game}:{actor}")
}

pub(crate) async fn preview(
    st: &SharedState,
    actor: &CurrentUser,
    scope: Scope,
    request: SlaRequest,
) -> AppResult<SlaPreview> {
    let GameId(game) = scope.0;
    let evidence = {
        let mut tx = begin_sqlx_transaction(st.pg()).await.map_err(database)?;
        lock_game_organizer(&mut tx, actor, game).await?;
        let row = Evidence::read(&mut tx, scope, request.reason).await?;
        tx.commit().await.map_err(database)?;
        row
    };
    let confirmation = SlaConfirmation {
        preview_id: Uuid::new_v4(),
        expires_at: Utc::now().timestamp_millis() + REVIEW_TTL.as_millis() as i64,
        reason: request.reason,
    };
    let key = preview_key(game, actor.id);
    let digest = evidence.digest(&key, &confirmation)?;
    if !st
        .cache
        .set_authoritative_checked(&key, digest.as_bytes(), Some(REVIEW_TTL))
        .await
    {
        return Err(AppError::unavailable(
            "Could not retain the SLA preview. Retry shortly.",
        ));
    }
    Ok(SlaPreview {
        confirmation,
        service_id: evidence.team_service_id,
        participation_id: evidence.participation_id,
        challenge_id: evidence.challenge_id,
        round: evidence.number,
        verdict: ad_check_status_label(evidence.status),
        checked_at: evidence.checked_at,
        previously_excluded: evidence.exclusion_reason.is_some(),
        excluded: request.reason.excluded(),
    })
}

pub(crate) async fn apply(
    st: &SharedState,
    actor: &CurrentUser,
    scope: Scope,
    confirmation: SlaConfirmation,
) -> AppResult<()> {
    let GameId(game) = scope.0;
    manager_or_admin(st, actor, game).await?;
    let key = preview_key(game, actor.id);
    let expected = st.cache.get_authoritative(&key).await.ok_or_else(stale)?;
    let mut control = crate::services::ad_engine::acquire_ad_game_lock(&st.db, game).await?;
    let tx = control.transaction_mut();
    lock_game_organizer(tx, actor, game).await?;
    scoring::lock_epoch_rollups(tx, game).await?;
    let evidence = Evidence::read(tx, scope, confirmation.reason).await?;
    let digest = evidence.digest(&key, &confirmation)?;
    if confirmation.expires_at <= Utc::now().timestamp_millis()
        || expected.as_ref() != digest.as_bytes()
    {
        return Err(stale());
    }
    evidence.record(tx, actor.id, confirmation.reason).await?;
    control
        .release()
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    st.cache.compare_and_remove(&key, digest.as_bytes()).await;
    flush_ad_scoreboard(st, game).await;
    Ok(())
}
