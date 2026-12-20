use super::*;
use crate::app_state::SharedState;
use axum::{
    extract::{MatchedPath, State},
    http::{HeaderValue, Request},
    middleware::Next,
    response::Response,
};
use std::sync::{Arc, OnceLock, Weak};
use tracing_subscriber::{layer::Context as LayerContext, registry::LookupSpan, Layer};

pub const HEADER: &str = "x-rsctf-request-id";
pub const REPORTED_HEADER: &str = "x-rsctf-error-reported";
#[derive(Clone)]
pub(crate) struct RequestContext {
    pub id: Uuid,
    pub route: String,
    pub session: Option<String>,
}
tokio::task_local! {pub(crate) static REQUEST:RequestContext;}
static STATE: OnceLock<Weak<crate::app_state::AppState>> = OnceLock::new();
pub fn install(state: &SharedState) {
    let _ = STATE.set(Arc::downgrade(state));
}
pub(crate) fn reference() -> Option<String> {
    REQUEST.try_with(|c| format!("ERR-{}", c.id)).ok()
}
pub(crate) fn request_id() -> Option<Uuid> {
    REQUEST.try_with(|c| c.id).ok()
}
pub(crate) fn request_session() -> Option<String> {
    REQUEST.try_with(|c| c.session.clone()).ok().flatten()
}
pub(crate) fn linked_failure(
    state: &SharedState,
    source: &'static str,
    code: &'static str,
    id: Uuid,
    session: Option<String>,
    context: Context,
) {
    let mut event = Event::new(source, code);
    event.id = id;
    event.session_hash = session;
    event.context = context;
    state.error_inbox.send(event);
}
pub(crate) fn background_failure(
    state: &SharedState,
    source: &'static str,
    code: &'static str,
    context: Context,
) {
    let mut event = Event::new(source, code);
    event.context = context;
    state.error_inbox.send(event);
}
pub(crate) fn process_failure(source: &'static str, code: &'static str, context: Context) {
    if let Some(state) = STATE.get().and_then(Weak::upgrade) {
        background_failure(&state, source, code, context);
    }
}
pub(crate) fn control_failure(
    state: &SharedState,
    job: &crate::services::control_jobs::ClaimedControlJob,
    elapsed: std::time::Duration,
    error: Option<&crate::utils::error::AppError>,
) {
    let code = if error.is_some() {
        "ControlJobFailed"
    } else {
        "ControlJobTimeout"
    };
    linked_failure(
        state,
        "Job",
        code,
        job.model.id,
        job.error_session_hash.clone(),
        Context {
            trace: Some(trace::Trace::job(&job.model.kind, elapsed, error)),
            request_id: job.error_request_id,
            job_id: Some(job.model.id),
            operation_id: Some(job.model.operation_id),
            game_id: Some(job.model.game_id),
            challenge_id: job.model.challenge_id,
            ..Default::default()
        },
    );
}

pub async fn middleware(
    State(state): State<SharedState>,
    mut request: Request<axum::body::Body>,
    next: Next,
) -> Response {
    let started = std::time::Instant::now();
    let method = trace::Verb::from(request.method());
    let context = RequestContext {
        id: Uuid::new_v4(),
        route: request
            .extensions()
            .get::<MatchedPath>()
            .map_or("<unmatched>", MatchedPath::as_str)
            .to_owned(),
        session: session_hash(request.headers(), &state.config.jwt_secret),
    };
    // Ignore all client-supplied request references, including otherwise valid UUIDs.
    let frontend_age = request
        .uri()
        .path()
        .starts_with("/api/")
        .then(|| {
            request
                .extensions()
                .get::<crate::server::frontend_assets::Retention>()
                .and_then(|cache| cache.age())
        })
        .flatten();
    let header = HeaderValue::from_str(&format!("ERR-{}", context.id)).ok();
    request.headers_mut().remove(HEADER);
    if let Some(value) = header.clone() {
        request.headers_mut().insert(HEADER, value);
    }
    REQUEST
        .scope(context.clone(), async move {
            let mut response = next.run(request).await;
            if response.status().is_client_error() {
                CLIENT_ERRORS.fetch_add(1, Relaxed);
            }
            if response.status().is_server_error()
                && !(context.route == "/healthz"
                    && response
                        .extensions()
                        .get::<crate::services::health::DrainingProbe>()
                        .is_some())
                && !context.route.starts_with("/api/errors")
                && !context.route.starts_with("/api/admin/errors")
            {
                let code = response
                    .extensions()
                    .get::<FailureCode>()
                    .map_or("HttpServerFailure", |code| code.0);
                let mut event = Event::new("Api", code);
                event.id = context.id;
                event.context = response
                    .extensions()
                    .get::<FailureContext>()
                    .map_or_else(super::Context::default, |failure| failure.0.clone());
                event.context.request_id = Some(context.id);
                let retry_after = response
                    .headers()
                    .get(axum::http::header::RETRY_AFTER)
                    .and_then(|value| value.to_str().ok())
                    .and_then(|value| value.parse::<u32>().ok())
                    .filter(|seconds| *seconds <= 86_400);
                event.context.trace.get_or_insert_default().http(
                    method,
                    response.status(),
                    started.elapsed(),
                    retry_after,
                );
                event.route = context.route;
                event.session_hash = context.session;
                if state.error_inbox.send(event) {
                    response
                        .headers_mut()
                        .insert(REPORTED_HEADER, HeaderValue::from_static("1"));
                }
            }
            if let Some(value) = header {
                response.headers_mut().insert(HEADER, value);
            }
            if let Some(age) = frontend_age {
                response
                    .headers_mut()
                    .insert("x-rsctf-frontend-age-ms", age);
            }
            response
        })
        .await
}
#[derive(Clone)]
pub(crate) struct FailureCode(pub &'static str);
#[derive(Clone)]
pub(crate) struct FailureContext(pub super::Context);

/// Only code-authored metadata and explicitly typed identifiers are captured.
/// The visitor deliberately ignores messages, errors, paths, URLs and debug fields.
#[derive(Default, Clone)]
struct Identifiers(Context);
impl tracing::field::Visit for Identifiers {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if matches!(field.name(), "operation_id" | "job_id") {
            use std::fmt::Write;
            struct Bounded(String);
            impl std::fmt::Write for Bounded {
                fn write_str(&mut self, s: &str) -> std::fmt::Result {
                    if self.0.len() + s.len() > 36 {
                        return Err(std::fmt::Error);
                    }
                    self.0.push_str(s);
                    Ok(())
                }
            }
            let mut id = Bounded(String::with_capacity(36));
            if write!(&mut id, "{value:?}").is_ok() {
                self.record_str(field, &id.0);
            }
        }
    }
    fn record_i64(&mut self, field: &tracing::field::Field, value: i64) {
        if let Ok(value) = i32::try_from(value) {
            if value > 0 {
                match field.name() {
                    "game_id" | "game" => self.0.game_id = Some(value),
                    "challenge_id" | "challenge" => self.0.challenge_id = Some(value),
                    _ => {}
                }
            }
        }
    }
    fn record_u64(&mut self, field: &tracing::field::Field, value: u64) {
        if let Ok(value) = i64::try_from(value) {
            self.record_i64(field, value);
        }
    }
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        if let Ok(value) = Uuid::parse_str(value) {
            match field.name() {
                "operation_id" => self.0.operation_id = Some(value),
                "job_id" => self.0.job_id = Some(value),
                _ => {}
            }
        }
    }
}
pub struct ErrorLayer;
impl<S> Layer<S> for ErrorLayer
where
    S: tracing::Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(
        &self,
        attrs: &tracing::span::Attributes<'_>,
        id: &tracing::span::Id,
        ctx: LayerContext<'_, S>,
    ) {
        if let Some(span) = ctx.span(id) {
            let mut ids = Identifiers::default();
            attrs.record(&mut ids);
            span.extensions_mut().insert(ids);
        }
    }
    fn on_event(&self, event: &tracing::Event<'_>, ctx: LayerContext<'_, S>) {
        let meta = event.metadata();
        if *meta.level() != tracing::Level::ERROR
            || !meta.target().starts_with("rsctf")
            || meta.target().contains("error_inbox")
        {
            return;
        }
        // Request failures are captured once by HTTP middleware, including early 5xx.
        if REQUEST.try_with(|_| ()).is_ok() {
            return;
        }
        let Some(state) = STATE.get().and_then(Weak::upgrade) else {
            return;
        };
        let source = source(meta.target());
        let mut captured = Event::new(source, "BackgroundFailure");
        captured.location = format!("{}:{}", meta.target(), meta.line().unwrap_or(0));
        captured.location = captured.location.chars().take(256).collect();
        if let Some(scope) = ctx.event_scope(event) {
            for span in scope.from_root() {
                if let Some(ids) = span.extensions().get::<Identifiers>() {
                    let context = &mut captured.context;
                    context.game_id = ids.0.game_id.or(context.game_id);
                    context.challenge_id = ids.0.challenge_id.or(context.challenge_id);
                    context.operation_id = ids.0.operation_id.or(context.operation_id);
                    context.job_id = ids.0.job_id.or(context.job_id);
                }
            }
        }
        let mut ids = Identifiers(captured.context);
        event.record(&mut ids);
        captured.context = ids.0;
        if let (Some(file), Some(line)) = (meta.file(), meta.line()) {
            captured.context.trace = Some(trace::Trace::at(file, line, 0));
        }
        state.error_inbox.send(captured);
    }
}
fn source(target: &str) -> &'static str {
    if target.contains("checker") {
        "Checker"
    } else if target.contains("build") {
        "Build"
    } else if target.contains("container") {
        "Container"
    } else if target.contains("proxy") {
        "Proxy"
    } else if target.contains("worker") {
        "Worker"
    } else if target.contains("git_sync") || target.contains("repo_") {
        "Repository"
    } else {
        "Job"
    }
}

pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(state) = STATE.get().and_then(Weak::upgrade) {
            // Never inspect panic payloads: they may contain private runtime values.
            let mut event = Event::new("Process", "Panic");
            if let Some(site) = info.location() {
                event.context.trace =
                    Some(trace::Trace::at(site.file(), site.line(), site.column()));
            }
            if let Ok(context) = REQUEST.try_with(Clone::clone) {
                event.id = context.id;
                event.context.request_id = Some(context.id);
                event.route = context.route;
                event.session_hash = context.session;
            }
            state.error_inbox.send(event);
        }
        previous(info);
    }));
}
