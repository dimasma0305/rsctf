//! Preparation of immutable artifacts from a pending challenge's reviewed source.

use std::path::Path;

use crate::app_state::SharedState;
use crate::models::data::game_challenge;
use crate::utils::error::{AppError, AppResult};

/// For a fresh import the prepared environment must come from the exact
/// staged blob that will be published. A live repair keeps its existing
/// reference and uses the separately compared, unchanged checkout source.
pub(super) async fn stage_import(
    st: &SharedState,
    archive: &super::archive::ArchiveIntent,
    destination: &str,
    source: &Path,
) -> AppResult<super::checker::PreparedChecker> {
    use super::archive::ArchiveIntent;
    match archive {
        ArchiveIntent::Keep => super::checker::stage_checker_venv(destination, source).await,
        ArchiveIntent::Clear => Err(AppError::internal("Checker source archive is missing")),
        ArchiveIntent::Staged(stage) => {
            let bytes = st.source_archives.verify_stored(&stage.blob.hash).await?;
            super::checker::stage_archive_checker(
                Path::new(&st.config.storage_root),
                destination,
                bytes,
                true,
            )
            .await?
            .ok_or_else(|| AppError::bad_request("Repository package is missing its checker"))
        }
    }
}

pub(super) async fn publish_import(
    st: &SharedState,
    archive: &super::archive::ArchiveIntent,
    dest: &str,
    source: &Path,
) -> AppResult<crate::utils::single_flight::PgAdvisoryLock> {
    let prepared = stage_import(st, archive, dest, source).await?;
    let guard = acquire_checker_artifact_guard(st).await?;
    if let Err(error) = prepared.publish().await {
        if let Err(release_error) = guard.release().await {
            tracing::warn!(%release_error, "checker publication guard release failed");
        }
        return Err(error);
    }
    Ok(guard)
}

/// Prepare or validate the process checker from the immutable source archive.
/// A prior failed approval may already have published a valid revision while the
/// challenge remained inert; that revision is safe to reuse on retry.
pub(crate) async fn prepare_checker(
    st: &SharedState,
    challenge: &game_challenge::Model,
) -> AppResult<Option<String>> {
    if let Some(path) = challenge
        .ad_checker_image
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        if super::checker::validate_prepared_checker_revision(
            Path::new(&st.config.storage_root),
            path,
        )
        .await
        .is_ok()
        {
            return Ok(Some(path.to_string()));
        }
        // Retry approval from the immutable source instead of reusing the
        // failed environment or changing it in place.
    }
    let hash = challenge
        .original_archive_blob_path
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| AppError::bad_request("Challenge source archive is unavailable."))?;
    let archive = st.source_archives.load(hash).await.map_err(|_| {
        tracing::warn!(
            challenge = challenge.id,
            "review checker source load failed"
        );
        AppError::bad_request("Challenge source archive is unavailable.")
    })?;
    super::checker::prepare_checker_from_archive(
        Path::new(&st.config.storage_root),
        challenge.game_id,
        &challenge.title,
        archive,
    )
    .await
}
/// Serialize checker publication with collection until its database reference commits.
pub(crate) async fn acquire_checker_artifact_guard(
    st: &crate::app_state::SharedState,
) -> crate::utils::error::AppResult<crate::utils::single_flight::PgAdvisoryLock> {
    super::checker_gc::acquire_checker_artifact_guard(st.pg()).await
}
