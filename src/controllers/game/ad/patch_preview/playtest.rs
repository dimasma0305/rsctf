//! Debug builds only. No route exists unless the dev launcher sets a scope.
use super::{caller, lock_starter, AppError, AppResult, Json, Path, SharedState, State};
use crate::middlewares::privilege_authentication::AdminUser;
use crate::middlewares::rate_limiter::{limited, Policy};
use crate::services::ad::patches::playtest::batch;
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
            "/api/game/{id}/ad/challenges/{challengeId}/dev-qa-zips/{slot}/{revision}",
            limited(Policy::AdPatchMetadata, post(save_qa_zip)),
        )
        .route(
            "/api/game/{id}/ad/challenges/{challengeId}/dev-playtest-unlock",
            limited(Policy::Submit, post(unlock)).layer(DefaultBodyLimit::max(256)),
        )
        .layer(Extension(scope))
}

async fn save_qa_zip(
    State(st): State<SharedState>,
    AdminUser(user): AdminUser,
    Extension(scope): Extension<Scope>,
    Path((game, challenge, slot, revision)): Path<(i32, i32, u8, u8)>,
    request: axum::extract::Request,
) -> AppResult<StatusCode> {
    let who = caller(&st, &user, game).await?;
    if !scope.permits(st.pg(), &user, who, challenge) {
        return Err(AppError::Forbidden);
    }
    let target = batch::Target::new(game, challenge, slot, revision)?;
    let starter = super::authorized_download(st.pg(), who, challenge).await?;
    let (candidate, permit) =
        super::read_patch_zip(request, starter.archive_bytes as usize).await?;
    let original = super::load(st.pg(), challenge, &starter).await?;
    let (tree, _permit) = tokio::task::spawn_blocking(move || {
        target
            .prepare(&original, candidate)
            .map(|tree| (tree, permit))
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))??;
    let (mut roster, _, access) = lock_starter(st.pg(), who, challenge).await?;
    if !access.is_some_and(|a| {
        a.source == starter && a.patch_unlocked && a.allow_starter_download && a.zip_patch_enabled
    }) {
        return Err(AppError::Forbidden);
    }
    target
        .save(
            roster.transaction_mut(),
            who,
            &user.name,
            &starter.tree_id,
            tree,
        )
        .await?;
    roster.release().await?;
    Ok(StatusCode::NO_CONTENT)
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
