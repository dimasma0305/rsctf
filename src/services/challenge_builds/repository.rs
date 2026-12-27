//! Build a staged repository candidate without invalidating the published image.
//! Only the importer may publish it, after checking the definition and scan lease.
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

use super::*;

pub(crate) async fn prepare_repository_image(
    st: &SharedState,
    candidate: &game_challenge::Model,
) -> AppResult<BuildOutcome> {
    let mut lock = crate::utils::single_flight::PgAdvisoryLock::acquire_build(
        st.pg(),
        &build_lock_key(candidate),
    )
    .await?;
    let result = async {
        ensure_cleanup_not_finalizing(lock.connection_mut(), candidate.container_image.as_deref()).await?;
        let started = Utc::now();
        let (outcome, ownership) = build_for_publication(st, candidate, BuildIntent::Requested).await;
        let _ = record_build(st, candidate, "Import", 1, started, &outcome).await;
        if outcome.status != ChallengeBuildStatus::Success || outcome.image_digest.is_none() {
            return Err(AppError::conflict("Repository image build failed. The published image was retained. Check the challenge build history."));
        }
        if let Some(owner) = ownership {
            let saved = sqlx::query(publication::UPSERT_IMAGE_OWNERSHIP_SQL)
                .bind(owner.installation_scope)
                .bind(owner.canonical_ref)
                .bind(owner.image_id)
                .execute(lock.connection_mut()).await?;
            if saved.rows_affected() != 1 {
                return Err(AppError::conflict("Image cleanup is in progress. Retry the scan."));
            }
        }
        Ok(outcome)
    }.await;
    lock.release().await?;
    result
}
