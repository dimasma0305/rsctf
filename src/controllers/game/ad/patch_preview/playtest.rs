//! Debug builds only. No route exists unless the dev launcher sets a scope.
use super::{caller, lock_starter, AppError, AppResult, Json, Path, SharedState, State};
use crate::middlewares::privilege_authentication::AdminUser;
use crate::middlewares::rate_limiter::{limited, Policy};
pub(crate) use crate::services::ad::patches::playtest::Scope;
use axum::{extract::DefaultBodyLimit, http::StatusCode, routing::post, Extension, Router};

pub(in crate::controllers::game::ad) fn configure(
    router: Router<SharedState>,
) -> Router<SharedState> {
    match std::env::var("RSCTF_DEV_PLAYTEST_SCOPE")
        .ok()
        .and_then(|v| Scope::parse(&v))
    {
        Some(scope) => scoped(router, scope),
        None => router,
    }
}

pub(super) fn scoped(router: Router<SharedState>, scope: Scope) -> Router<SharedState> {
    router
        .route(
            "/api/game/{id}/ad/challenges/{challengeId}/dev-playtest-unlock",
            limited(Policy::Submit, post(unlock)).layer(DefaultBodyLimit::max(256)),
        )
        .layer(Extension(scope))
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Confirm {
    tree_id: String,
}

async fn unlock(
    State(st): State<SharedState>,
    AdminUser(user): AdminUser,
    Extension(scope): Extension<Scope>,
    Path((game, challenge)): Path<(i32, i32)>,
    Json(confirm): Json<Confirm>,
) -> AppResult<StatusCode> {
    let who = caller(&st, &user, game).await?;
    if !scope.permits(st.pg(), &user, who, challenge) {
        return Err(AppError::Forbidden);
    }
    let (mut roster, service, access) = lock_starter(st.pg(), who, challenge).await?;
    let access = access
        .filter(|a| a.zip_patch_enabled)
        .ok_or(AppError::Forbidden)?;
    if access.source.tree_id != confirm.tree_id {
        return Err(AppError::conflict("Starter changed. Reload the challenge."));
    }
    crate::services::ad::patches::playtest::grant(
        roster.transaction_mut(),
        who,
        challenge,
        service,
        &user.name,
    )
    .await?;
    roster.release().await?;
    Ok(StatusCode::NO_CONTENT)
}
