//! Explicit, reviewed patch-settings publication; never a general import bypass.
#![deny(clippy::unwrap_used, clippy::expect_used)]

mod data;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
mod validation;

use crate::{
    app_state::SharedState,
    middlewares::privilege_authentication::CurrentUser,
    utils::error::{AppError, AppResult},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ApplyRequest {
    pub source_commit: String,
    pub expected_revision: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Preview {
    pub source_commit: String,
    pub expected_revision: String,
    pub starter_tree: String,
    pub current: Settings,
    pub proposed: Settings,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Settings {
    pub patch_policy: Option<serde_json::Value>,
    pub build_dockerfile: Option<String>,
    pub allow_starter_download: bool,
    pub starter_download_after_unlock: bool,
    pub share_deployed_zips: bool,
}

/// Fetch only through the configured organizer binding. Apply pins the reviewed
/// immutable commit; neither operation imports or enqueues any runtime work.
pub(crate) async fn reconcile(
    st: &SharedState,
    admin: &CurrentUser,
    binding: i32,
    challenge: i32,
    apply: Option<ApplyRequest>,
) -> AppResult<Preview> {
    admin.require_role(crate::utils::enums::Role::Admin)?;
    if let Some(request) = &apply {
        if request.source_commit.len() != 40
            || !request.source_commit.bytes().all(|b| b.is_ascii_hexdigit())
            || request.expected_revision.len() != 64
        {
            return Err(AppError::bad_request(
                "Invalid reconciliation preview identity",
            ));
        }
    }
    let dest = std::path::PathBuf::from(&st.config.storage_root)
        .join("repos")
        .join(binding.to_string());
    let checkout = super::lock_checkout_distributed(st.pg(), &dest).await?;
    let state = data::load(
        &mut *st.pg().acquire().await.map_err(data::database)?,
        binding,
        challenge,
    )
    .await?;
    let repo = super::validate_binding_repo_url(&state.repo_url)?;
    let reference = super::validate_git_ref(state.git_ref.as_deref())?;
    let url = match &state.token {
        Some(token) if !token.is_empty() => super::GitCredentials::new(token.clone()).apply(&repo),
        _ => repo,
    };
    let target = match &apply {
        Some(request) => Some(request.source_commit.clone()),
        None => super::remote_head_sha(&url, reference.as_deref()).await?,
    };
    checkout
        .sync_repo(&url, target.as_deref().or(reference.as_deref()), &dest)
        .await?;
    let commit = super::head_sha(&dest).await?;
    if target.as_ref().is_some_and(|expected| expected != &commit) {
        return Err(AppError::conflict(
            "Repository commit changed; preview again",
        ));
    }
    let snapshot = checkout.immutable_snapshot(&dest, binding).await?;
    let result = from_snapshot(st, admin, state, &snapshot, commit, apply).await;
    snapshot.cleanup().await?;
    result
}

async fn from_snapshot(
    st: &SharedState,
    admin: &CurrentUser,
    state: data::Snapshot,
    snapshot: &super::CheckoutSnapshot,
    commit: String,
    apply: Option<ApplyRequest>,
) -> AppResult<Preview> {
    let proposed = validation::prepare(st, &state, snapshot).await?;
    let expected_revision = crate::utils::codec::sha256_hex(
        &serde_json::to_vec(&(&state.fingerprint, &commit, &proposed))
            .map_err(|error| AppError::internal(error.to_string()))?,
    );
    let preview = Preview {
        source_commit: commit,
        expected_revision,
        starter_tree: state.tree.clone(),
        current: state.settings(),
        proposed,
    };
    if let Some(request) = apply {
        if request.source_commit != preview.source_commit
            || request.expected_revision != preview.expected_revision
        {
            return Err(AppError::conflict("Patch settings changed; preview again"));
        }
        data::publish(st, admin, &state, &preview).await?;
    }
    Ok(preview)
}
