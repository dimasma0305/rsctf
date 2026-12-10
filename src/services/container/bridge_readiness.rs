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
    observe(st, result.as_ref().err()).await;
    result
}

pub async fn observe(st: &SharedState, error: Option<&AppError>) {
    match error {
        Some(AppError::ContainerRuntimeUnavailable {
            phase: ContainerRuntimePhase::NetworkAttach,
            ..
        }) => st.cache.set_authoritative(KEY, b"unavailable", None).await,
        None => st.cache.set_authoritative(KEY, b"ready", None).await,
        _ => {}
    }
}

pub async fn warning(st: &SharedState) -> bool {
    st.cache
        .get_authoritative(KEY)
        .await
        .is_some_and(|value| value.as_ref() == b"unavailable")
}
