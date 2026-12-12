#![deny(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use crate::{
    controllers::error_reports::Receipt,
    services::{
        error_inbox::{self, challenge},
        live_roster::LiveParticipationIdentity,
    },
};

pub(super) async fn submit(
    State(state): State<SharedState>,
    user: CurrentUser,
    Path((game_id, challenge_id)): Path<(i32, i32)>,
    headers: HeaderMap,
    axum::Json(input): axum::Json<challenge::ChallengeReport>,
) -> AppResult<axum::Json<Receipt>> {
    let session = error_inbox::session_hash(&headers, &state.config.jwt_secret)
        .ok_or_else(|| AppError::bad_request("Missing diagnostic session"))?;
    let ctx = context_info(&state, &user, game_id, true).await?;
    let caller = LiveParticipationIdentity {
        user_id: user.id,
        expected_security_stamp: &user.security_stamp,
        game_id,
        team_id: ctx.participation.team_id,
        participation_id: ctx.participation.id,
    };
    let id = challenge::submit(&state, caller, challenge_id, session, input).await?;
    Ok(axum::Json(Receipt {
        reference: format!("ERR-{id}"),
        accepted: true,
    }))
}
