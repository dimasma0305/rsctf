#![deny(clippy::unwrap_used, clippy::expect_used)]
use crate::{
    app_state::SharedState, middlewares::privilege_authentication::AdminUser,
    services::error_inbox::store, utils::error::AppResult,
};
use axum::{
    extract::{DefaultBodyLimit, Path, Query, State},
    http::StatusCode,
    routing::get,
    Json, Router,
};
use serde::Deserialize;
use uuid::Uuid;
pub fn router() -> Router<SharedState> {
    Router::new()
        .route("/api/admin/errors", get(list))
        .route("/api/admin/errors/{id}", get(detail).patch(update))
        .layer(DefaultBodyLimit::max(1024))
}
async fn list(
    _: AdminUser,
    State(state): State<SharedState>,
    Query(query): Query<store::ListQuery>,
) -> AppResult<Json<Vec<store::Issue>>> {
    Ok(Json(store::list(state.pg(), query).await?))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DetailQuery {
    reference: Option<Uuid>,
}
async fn detail(
    _: AdminUser,
    State(state): State<SharedState>,
    Path(id): Path<Uuid>,
    Query(query): Query<DetailQuery>,
) -> AppResult<Json<store::Detail>> {
    Ok(Json(store::detail(state.pg(), id, query.reference).await?))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Update {
    status: String,
}
async fn update(
    _: AdminUser,
    State(state): State<SharedState>,
    Path(id): Path<Uuid>,
    Json(input): Json<Update>,
) -> AppResult<StatusCode> {
    store::set_status(state.pg(), id, &input.status).await?;
    Ok(StatusCode::NO_CONTENT)
}
