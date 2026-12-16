use super::*;
use crate::services::ad::patches::activity::{self, GameId, PolicyState, Update};
use axum::{routing, Json, Router};

pub(crate) fn router() -> Router<SharedState> {
    Router::new().route(
        "/api/edit/games/{id}/ad/patch-activity",
        routing::get(get).put(update),
    )
}

async fn get(
    State(st): State<SharedState>,
    user: CurrentUser,
    Path(game): Path<i32>,
) -> AppResult<Json<PolicyState>> {
    manager_or_admin(&st, &user, game).await?;
    activity::policy(st.pg(), GameId(game), &user)
        .await
        .map(Json)
}

async fn update(
    State(st): State<SharedState>,
    user: CurrentUser,
    Path(game): Path<i32>,
    Json(change): Json<Update>,
) -> AppResult<Json<PolicyState>> {
    manager_or_admin(&st, &user, game).await?;
    activity::update(st.pg(), &user, GameId(game), change)
        .await
        .map(Json)
}
