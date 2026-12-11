//! Last observed Docker bridge outcome, shared across API replicas.
//! Docker owns host interfaces; this module only records lifecycle evidence.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use crate::app_state::SharedState;
use crate::utils::error::{AppError, AppResult, ContainerRuntimePhase};

const KEY: &str = "container-runtime:bridge-readiness:v1";

pub async fn observe_result<T>(
    st: &SharedState,
    result: AppResult<T>,
    game: i32,
    challenge: i32,
    operation: uuid::Uuid,
) -> AppResult<T> {
    let result = result.map_err(|error| error.with_container_operation(game, challenge, operation));
    if let Some(error) = result.as_ref().err() {
        observe_failure(st, error).await;
    }
    result
}

pub async fn observe_failure(st: &SharedState, error: &AppError) {
    match error {
        AppError::ContainerRuntimeUnavailable {
            phase: ContainerRuntimePhase::NetworkAttach,
            ..
        } => st.cache.set_authoritative(KEY, b"unavailable", None).await,
        _ => {}
    }
}

/// A successful request may merely reuse an already-running shared container.
/// Only a runtime launch provides evidence that the bridge recovered.
pub async fn launched(st: &SharedState) {
    st.cache.set_authoritative(KEY, b"ready", None).await;
}

pub async fn warning(st: &SharedState) -> bool {
    st.cache
        .get_authoritative(KEY)
        .await
        .is_some_and(|value| value.as_ref() == b"unavailable")
}
