//! Narrow admin operations. General challenge and repository edits retain their locks.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use crate::controllers::game::{project_challenge, ChallengeProjection};
use crate::services::{admin_accounts, challenge_mutations, challenge_scoring as scoring};
use axum::extract::Query;
use scoring::{Action, Scope};
use std::time::Duration;

#[cfg(test)]
mod tests;

#[derive(Deserialize)]
pub(in crate::controllers::edit) struct Page {
    #[serde(default)]
    offset: u32,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(in crate::controllers::edit) struct Request {
    change: Action,
    reason: String,
    expected_revision: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(in crate::controllers::edit) struct Confirm {
    preview_id: Uuid,
}

#[derive(Serialize, Deserialize)]
struct Ticket {
    id: Uuid,
    request: Request,
    digest: String,
    expires: DateTime<Utc>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Review {
    game_title: String,
    challenge_title: String,
    current_type: ChallengeType,
    target_type: ChallengeType,
    conversion: Option<scoring::Conversion>,
    #[serde(flatten)]
    standings: ChallengeProjection,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::controllers::edit) struct Preview {
    preview_id: Uuid,
    #[serde(with = "crate::utils::datetime::millis")]
    expires_at: DateTime<Utc>,
    #[serde(flatten)]
    review: Review,
}

fn key(scope: Scope, actor: &CurrentUser) -> String {
    format!(
        "challenge-control:v1:{}:{}:{}",
        scope.game, scope.challenge, actor.id
    )
}

fn encode(value: &impl Serialize) -> AppResult<Vec<u8>> {
    serde_json::to_vec(value).map_err(|error| AppError::internal(error.to_string()))
}

pub(in crate::controllers::edit) async fn history(
    State(st): State<SharedState>,
    AdminUser(actor): AdminUser,
    Path((game, challenge)): Path<(i32, i32)>,
    Query(page): Query<Page>,
) -> AppResult<RequestResponse<Vec<scoring::History>>> {
    let mut tx = st.pg().begin().await?;
    admin_accounts::require_actor(&mut tx, &actor).await?;
    let c = challenge_mutations::load_challenge_locked(&mut tx, game, challenge).await?;
    let rows = scoring::history(
        &mut tx,
        Scope { game, challenge },
        c.challenge_type,
        i64::from(page.offset),
    )
    .await?;
    tx.commit().await?;
    Ok(RequestResponse::ok(rows))
}

async fn evaluate(
    st: &SharedState,
    actor: &CurrentUser,
    scope: Scope,
    ticket: &Ticket,
    commit: bool,
) -> AppResult<(Review, String)> {
    if !actor.is_admin() {
        return Err(AppError::Forbidden);
    }
    let request = &ticket.request;
    let converting = matches!(request.change, Action::ChangeType { .. });
    let mut transition = if converting {
        Some(
            crate::services::challenge_workloads::acquire_runtime_transition_lock(
                st.pg(),
                scope.challenge,
            )
            .await?,
        )
    } else {
        None
    };
    let mut control = crate::services::game_authorization::organizer_control(
        st,
        actor,
        scope.game,
        transition.as_mut(),
    )
    .await?;
    let db = control.transaction_mut();
    if converting {
        crate::utils::single_flight::acquire_transaction_advisory_lock(
            db,
            &crate::services::challenge_workloads::definition_lock_key(scope.game, scope.challenge),
        )
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    }
    // Preserve the submission lock order. Preview never waits for operator
    // input with a database lock held. Confirmation reprojects under the fence.
    let event = update_support::load_game_locked(db, scope.game, commit).await?;
    let c = scope.lock(db).await?;
    if c.revision != request.expected_revision || c.review_status != ChallengeReviewStatus::Active {
        return Err(AppError::conflict(
            "Reload the approved challenge before continuing.",
        ));
    }
    let kind = c.challenge_type;
    let target = request.change.target(kind);
    let conversion = if converting {
        if target.is_king_of_the_hill() {
            validate_koth_game_shape_locked(db, scope.game).await?;
        }
        Some(scoring::check_conversion(db, st, &c, target).await?)
    } else {
        if !c.is_enabled {
            return Err(AppError::conflict(
                "Enable this challenge before changing its official scores.",
            ));
        }
        None
    };
    let current = scoring::policies(db, scope.game, kind, None, None)
        .await?
        .remove(&scope.challenge);
    if matches!(request.change, Action::Live {}) && current.is_none() {
        return Err(AppError::conflict(
            "This challenge already uses live scoring.",
        ));
    }
    let desired = scoring::selected(db, scope, kind, &request.change).await?;
    // Only disabled, drained challenges can be converted. They do not appear
    // in active standings and unrelated play must not block configuration.
    let standings = if converting {
        ChallengeProjection::default()
    } else {
        project_challenge(st, &event, &c, current.as_ref(), desired.as_ref()).await?
    };
    let review = Review {
        game_title: event.title.clone(),
        challenge_title: c.title.clone(),
        current_type: kind,
        target_type: target,
        conversion,
        standings,
    };
    let digest = crate::utils::codec::sha256_hex(&encode(&(
        scope,
        actor.id,
        ticket.id,
        request,
        event.configuration_revision,
        event.challenge_configuration_revision,
        c.revision,
        c.ad_control_revision,
        c.accepted_count,
        &current,
        &desired,
        &review,
    ))?);
    if commit {
        if digest != ticket.digest || ticket.expires <= Utc::now() {
            return Err(scoring::stale());
        }
        let revision = scoring::append(
            db,
            &scoring::Decision {
                id: ticket.id,
                actor: actor.id,
                scope,
                kind,
                action: &request.change,
                reason: &request.reason,
                digest: &digest,
                expires: ticket.expires,
                before: &review.standings.before,
                after: desired.as_ref(),
            },
        )
        .await?;
        update_support::enqueue_effects(db, scope.game, revision, true, converting).await?;
    }
    control.release().await?;
    if let Some(guard) = transition {
        guard.release().await?;
    }
    Ok((review, digest))
}

pub(in crate::controllers::edit) async fn preview(
    State(st): State<SharedState>,
    AdminUser(actor): AdminUser,
    Path((game, challenge)): Path<(i32, i32)>,
    Json(mut request): Json<Request>,
) -> AppResult<RequestResponse<Preview>> {
    request.reason = request.reason.trim().to_owned();
    if request.reason.is_empty()
        || request.reason.len() > 512
        || request.reason.chars().any(char::is_control)
    {
        return Err(AppError::bad_request(
            "Enter a one-line reason of up to 512 bytes.",
        ));
    }
    let scope = Scope { game, challenge };
    let mut ticket = Ticket {
        id: Uuid::new_v4(),
        request,
        digest: String::new(),
        expires: Utc::now() + chrono::Duration::seconds(120),
    };
    let (review, digest) = tokio::time::timeout(
        Duration::from_secs(10),
        evaluate(&st, &actor, scope, &ticket, false),
    )
    .await
    .map_err(|_| AppError::overloaded("Preview timed out. Retry shortly.", 1))??;
    ticket.digest = digest;
    st.cache
        .set(
            &key(scope, &actor),
            &encode(&ticket)?,
            Some(Duration::from_secs(120)),
        )
        .await;
    Ok(RequestResponse::ok(Preview {
        preview_id: ticket.id,
        expires_at: ticket.expires,
        review,
    }))
}

pub(in crate::controllers::edit) async fn apply(
    State(st): State<SharedState>,
    AdminUser(actor): AdminUser,
    Path((game, challenge)): Path<(i32, i32)>,
    Json(confirm): Json<Confirm>,
) -> AppResult<RequestResponse<JsonValue>> {
    let scope = Scope { game, challenge };
    let ticket = st
        .cache
        .get(&key(scope, &actor))
        .await
        .as_deref()
        .and_then(|data| serde_json::from_slice::<Ticket>(data).ok())
        .filter(|ticket| ticket.id == confirm.preview_id && ticket.expires > Utc::now())
        .ok_or_else(scoring::stale)?;
    tokio::time::timeout(
        Duration::from_secs(10),
        evaluate(&st, &actor, scope, &ticket, true),
    )
    .await
    .map_err(|_| AppError::overloaded("Check decision history before trying again.", 1))??;
    crate::services::scoreboard_invalidation::flush_scoreboards_for_games(&st, &[game]).await;
    crate::services::scoreboard_invalidation::invalidate_combined_scoreboard(&st, game).await;
    tokio::spawn(async move {
        if let Err(error) = update_support::process_configuration_effects(&st).await {
            tracing::warn!(%error,game_id=game,"score change effects deferred to maintenance");
        }
    });
    Ok(RequestResponse::ok(json!({"decisionId":ticket.id})))
}
