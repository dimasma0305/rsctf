#![deny(clippy::unwrap_used, clippy::expect_used)]
use crate::{
    app_state::SharedState,
    middlewares::privilege_authentication::MaybeUser,
    services::error_inbox::{self, BrowserReport as Report, Event},
    utils::error::{AppError, AppResult},
};
use axum::{
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode},
    routing::post,
    Json, Router,
};
use serde::Serialize;
#[cfg(test)]
mod tests;

pub fn router() -> Router<SharedState> {
    Router::new()
        .route("/api/errors/report", post(report))
        .route("/api/errors/feedback", post(feedback))
        .layer(DefaultBodyLimit::max(8192))
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    pub reference: String,
    pub accepted: bool,
}
async fn report(
    State(state): State<SharedState>,
    headers: HeaderMap,
    Json(input): Json<Report>,
) -> AppResult<(StatusCode, Json<Receipt>)> {
    if input.frames.len() > 8 || input.frames.iter().any(|f| !f.valid()) {
        return Err(AppError::bad_request("Invalid diagnostic frames"));
    }
    let session = error_inbox::session_hash(&headers, &state.config.jwt_secret)
        .ok_or_else(|| AppError::bad_request("Missing diagnostic session"))?;
    let mut event = Event::new("Browser", input.code.name());
    let explicit_build = input.release.is_some() && input.git_sha.is_some();
    event.context.document_release = Some(error_inbox::document_release(
        input.release.as_deref(),
        input.git_sha.as_deref(),
    ));
    if let Some(release) = input.release {
        let parts: Vec<_> = release.split('.').collect();
        if parts.len() != 3
            || !parts
                .iter()
                .all(|p| !p.is_empty() && p.len() <= 4 && p.bytes().all(|b| b.is_ascii_digit()))
        {
            return Err(AppError::bad_request("Invalid browser release"));
        }
        event.release = release;
    }
    if let Some(sha) = input.git_sha {
        if sha.len() != 40 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(AppError::bad_request("Invalid browser build"));
        }
        event.git_sha = sha;
    }
    if let Ok(id) = error_inbox::capture::REQUEST.try_with(|context| context.id) {
        event.id = id;
        event.context.request_id = Some(id);
    }
    event.route = input.route.template().into();
    event.session_hash = Some(session);
    event.context.browser = Some(input.browser);
    event.context.os = Some(input.os);
    event.context.asset_kind = input.asset_kind;
    event.context.same_origin = input.same_origin;
    event.context.hashed_static_asset = input.hashed_static_asset;
    event.context.extension_origin = input.extension_origin;
    event.context.document_before_release = input.document_before_release;
    if let Some(kind) = input.asset_kind {
        let origin = match (input.extension_origin, input.same_origin) {
            (Some(true), _) => "extension",
            (_, Some(true)) => "same origin",
            (_, Some(false)) => "external",
            _ => "unknown origin",
        };
        let hashed = if input.hashed_static_asset == Some(true) {
            " · hashed static"
        } else {
            ""
        };
        event.location = format!("{kind:?} · {origin}{hashed}");
    }
    if let Some(frame) = input.frames.first() {
        if !event.location.is_empty() {
            event.location.push_str(" · ");
        }
        event
            .location
            .push_str(&format!("browser:{}:{}", frame.line, frame.column));
    }
    event.context.frames = input.frames;
    if !explicit_build {
        // Event defaults describe the receiving server, not the loaded page.
        for frame in &mut event.context.frames {
            frame.asset_id = None;
        }
    }
    let reference = format!("ERR-{}", event.id);
    let accepted = state.error_inbox.send(event);
    Ok((
        StatusCode::ACCEPTED,
        Json(Receipt {
            reference,
            accepted,
        }),
    ))
}
async fn feedback(
    State(state): State<SharedState>,
    user: MaybeUser,
    headers: HeaderMap,
    Json(input): Json<error_inbox::store::FeedbackInput>,
) -> AppResult<StatusCode> {
    let session =
        error_inbox::session_hash(&headers, &state.config.jwt_secret).ok_or(AppError::Forbidden)?;
    if !state.error_inbox.admission(Some(&session)) {
        return Err(AppError::too_many_requests(60));
    }
    error_inbox::store::feedback(state.pg(), &session, user.0.map(|user| user.id), input).await?;
    Ok(StatusCode::NO_CONTENT)
}
