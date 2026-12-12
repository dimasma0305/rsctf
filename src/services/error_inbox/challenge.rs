//! Explicit, participant-initiated reports do not require a prior failure or solve.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use super::{capture, store, Event};
use crate::{
    app_state::SharedState,
    services::{live_roster::LiveParticipationIdentity, play_scope::lock_live_challenge},
    utils::error::{AppError, AppResult},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ChallengeReport {
    operation_id: Uuid,
    trying: String,
    expected: String,
    contact: bool,
}

pub(crate) async fn submit(
    state: &SharedState,
    caller: LiveParticipationIdentity<'_>,
    challenge_id: i32,
    session: String,
    input: ChallengeReport,
) -> AppResult<Uuid> {
    if !state.error_inbox.admission(Some(&session)) {
        return Err(AppError::too_many_requests(60));
    }
    let game_id = caller.game_id;
    let mut roster = lock_live_challenge(state.pg(), caller, challenge_id).await?;
    // A nonce alone must never let a browser choose an existing occurrence ID.
    // The session digest is server-keyed. Replays of this draft share a receipt.
    let mut hash = Sha256::new();
    hash.update(b"challenge-report\0");
    hash.update(session.as_bytes());
    hash.update(caller.user_id.as_bytes());
    hash.update(game_id.to_be_bytes());
    hash.update(challenge_id.to_be_bytes());
    hash.update(input.operation_id.as_bytes());
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&hash.finalize()[..16]);
    let reference = Uuid::from_bytes(bytes);
    let mut event = Event::new("Player", "ChallengeReport");
    event.id = reference;
    event.session_hash = Some(session);
    event.route = "/games/{id}/challenges".into();
    event.location = format!("Game #{game_id} · Challenge #{challenge_id}");
    event.context.request_id = capture::request_id();
    event.context.game_id = Some(game_id);
    event.context.challenge_id = Some(challenge_id);
    store::write_player_report(
        roster.transaction_mut(),
        event,
        caller.user_id,
        store::FeedbackInput {
            reference,
            trying: input.trying,
            expected: input.expected,
            contact: input.contact,
        },
    )
    .await?;
    roster.release().await?;
    Ok(reference)
}
