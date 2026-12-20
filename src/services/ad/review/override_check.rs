//! Administrator correction of a recorded verdict.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use super::*;

pub(crate) struct CheckId(pub i32);

/// Map a supported judge verdict to its stored status.
fn ad_check_status_from_label(s: &str) -> Option<i16> {
    match s {
        "Ok" => Some(0),
        "Mumble" => Some(1),
        "Offline" => Some(2),
        "InternalError" => Some(3),
        _ => None,
    }
}

/// An override corrects the verdict. A personal SLA exclusion must first be
/// reversed so a later review cannot silently restore a different verdict.
pub(crate) async fn override_check(
    st: &SharedState,
    actor: &CurrentUser,
    GameId(game_id): GameId,
    CheckId(check_id): CheckId,
    status: String,
    note: Option<String>,
) -> AppResult<()> {
    let new_status = ad_check_status_from_label(&status)
        .ok_or_else(|| AppError::bad_request("Unknown check status"))?;

    let mut control = crate::services::ad_engine::acquire_ad_game_lock(&st.db, game_id).await?;
    crate::services::admin_accounts::require_actor(control.transaction_mut(), actor).await?;
    scoring::lock_epoch_rollups(control.transaction_mut(), game_id).await?;
    let (previous_status, round_number, completion, excluded): (i16, i32, Option<f64>, bool) = sqlx::query_as(
        r#"SELECT result.status, round.number, result.sla_credit,
                  COALESCE((SELECT d.excluded FROM "AdSlaDecisions" d
                             WHERE d.round_id=result.round_id AND d.team_service_id=result.team_service_id
                             ORDER BY revision DESC LIMIT 1),FALSE)
             FROM "AdCheckResults" result
             JOIN "AdRounds" round ON round.id = result.round_id
            WHERE result.id = $1 AND round.game_id = $2
            FOR UPDATE OF result"#,
    )
    .bind(check_id)
    .bind(game_id)
    .fetch_optional(&mut **control.transaction_mut())
    .await
    .map_err(database)?
    .ok_or_else(|| AppError::not_found("Check result not found"))?;
    if excluded {
        return Err(AppError::conflict(
            "Reverse the SLA exclusion before overriding this verdict.",
        ));
    }
    if completion.is_none() {
        return Err(AppError::conflict(
            "The checker result is still pending. Retry after the pass completes.",
        ));
    }

    let previous = ad_check_status_label(previous_status);
    let message = note
        .filter(|note| !note.trim().is_empty())
        .map(|note| format!("[admin override: {previous} -> {status}] {note}"));
    // NULL identifies an unresolved round-preparation placeholder. The epoch
    // scorer recomputes credit from ordered statuses, so zero is only the
    // explicit completion marker and never the final score for this override.
    sqlx::query(
        r#"UPDATE "AdCheckResults"
              SET status = $2, sla_credit = 0.0,
                  message = COALESCE($3, message)
            WHERE id = $1"#,
    )
    .bind(check_id)
    .bind(new_status)
    .bind(message)
    .execute(&mut **control.transaction_mut())
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    scoring::invalidate_rollups_from_round(control.transaction_mut(), game_id, round_number)
        .await?;
    control
        .release()
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    flush_ad_scoreboard(st, game_id).await;

    Ok(())
}
