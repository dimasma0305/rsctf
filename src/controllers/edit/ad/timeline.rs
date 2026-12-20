//! Organizer-only evidence and audited SLA corrections.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use crate::services::ad::review::{
    self, AdHistoryQuery, AdServiceHistory, GameId, RoundNumber, Scope, ServiceId, SlaConfirmation,
    SlaPreview, SlaRequest,
};

pub async fn ad_service_history(
    State(st): State<SharedState>,
    user: CurrentUser,
    Path((game, service)): Path<(i32, i32)>,
    Query(query): Query<AdHistoryQuery>,
) -> AppResult<RequestResponse<AdServiceHistory>> {
    review::history(&st, &user, GameId(game), ServiceId(service), query)
        .await
        .map(RequestResponse::ok)
}

pub async fn ad_preview_sla(
    State(st): State<SharedState>,
    actor: CurrentUser,
    Path((game, service, round)): Path<(i32, i32, i32)>,
    Json(request): Json<SlaRequest>,
) -> AppResult<RequestResponse<SlaPreview>> {
    let scope = Scope(GameId(game), ServiceId(service), RoundNumber(round));
    review::preview(&st, &actor, scope, request)
        .await
        .map(RequestResponse::ok)
}

pub async fn ad_apply_sla(
    State(st): State<SharedState>,
    actor: CurrentUser,
    Path((game, service, round)): Path<(i32, i32, i32)>,
    Json(confirmation): Json<SlaConfirmation>,
) -> AppResult<MessageResponse> {
    let scope = Scope(GameId(game), ServiceId(service), RoundNumber(round));
    review::apply(&st, &actor, scope, confirmation).await?;
    Ok(MessageResponse::ok(""))
}
