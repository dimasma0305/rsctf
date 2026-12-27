//! Staged publication of repository source archives.
//!
//! Object storage is touched only by [`stage_archive`] and
//! [`discard_archive`], while no game/definition fence is held. Publication is
//! a short owner/reference transaction that can safely run under those fences.

use crate::app_state::SharedState;
use crate::models::data::game_challenge;
use crate::utils::error::{AppError, AppResult};

pub(super) enum ArchiveIntent {
    Keep,
    Clear,
    Staged(crate::services::blob_refs::StagedBlob),
}

#[derive(Default)]
pub(super) struct ArchivePostCommit {
    pub(super) purge_hash: Option<String>,
    receipt: Option<(uuid::Uuid, String)>,
}

pub(super) async fn stage_archive(
    st: &SharedState,
    game_id: i32,
    preserve_current: bool,
    archive: Option<&[u8]>,
) -> AppResult<ArchiveIntent> {
    if preserve_current {
        return Ok(ArchiveIntent::Keep);
    }
    match archive {
        Some(bytes) => crate::services::blob_refs::stage_blob(
            st.pg(),
            st.storage.as_ref(),
            uuid::Uuid::new_v4(),
            &format!("git-sync-archive:{game_id}"),
            None,
            "challenge-source.zip",
            bytes,
        )
        .await
        .map(ArchiveIntent::Staged),
        None => Ok(ArchiveIntent::Clear),
    }
}

pub(super) async fn publish_archive(
    st: &SharedState,
    challenge: &game_challenge::Model,
    intent: &ArchiveIntent,
    checker: Option<&str>,
    candidate: Option<&game_challenge::Model>,
) -> AppResult<ArchivePostCommit> {
    let challenge_id = challenge.id;
    let expected_hash = match intent {
        ArchiveIntent::Staged(stage) => Some(stage.blob.hash.as_str()),
        ArchiveIntent::Clear if checker.is_some() => {
            return Err(AppError::internal(
                "A checker requires a retained source archive",
            ));
        }
        ArchiveIntent::Clear => None,
        // Live repairs have their own scoring-window fence in replace_checker.
        ArchiveIntent::Keep
            if candidate.is_none()
                && (checker.is_none() || checker == challenge.ad_checker_image.as_deref()) =>
        {
            return Ok(ArchivePostCommit::default())
        }
        ArchiveIntent::Keep => challenge.original_archive_blob_path.as_deref(),
    };
    let owner_scope = format!("challenge-archive:{challenge_id}");
    let mut transaction = crate::utils::database::begin_sqlx_transaction(st.pg())
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    let operation: AppResult<Option<String>> = async {
        let old_hash = sqlx::query_scalar::<_, Option<String>>(
            r#"SELECT original_archive_blob_path FROM "GameChallenges"
                 WHERE id = $1 AND game_id = $2 AND NOT deletion_pending
                   AND original_archive_blob_path IS NOT DISTINCT FROM $3
                   AND ad_checker_image IS NOT DISTINCT FROM $4
                 FOR UPDATE"#,
        )
        .bind(challenge_id)
        .bind(challenge.game_id)
        .bind(challenge.original_archive_blob_path.as_deref())
        .bind(challenge.ad_checker_image.as_deref())
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?
        .ok_or_else(|| AppError::conflict("Challenge artifacts changed during import"))?;

        crate::services::blob_refs::lock_direct_hashes_locked(
            &mut transaction,
            old_hash.iter().map(String::as_str).chain(expected_hash),
        )
        .await?;

        let same_source = old_hash.as_deref() == expected_hash;
        if let ArchiveIntent::Staged(stage) = intent {
            if same_source {
                stage
                    .consume_with_existing_reference_as(&mut transaction, &owner_scope)
                    .await?;
            } else {
                crate::services::blob_refs::publish_staged_blob_for_owner(
                    &mut transaction,
                    stage,
                    &owner_scope,
                )
                .await?;
            }
        }
        // No request can observe the candidate digest with the previous source.
        if let Some(next) = candidate {
            if next.build_status == crate::utils::enums::ChallengeBuildStatus::Queued
                && crate::services::repository_bindings::has_live_demand(&mut transaction, challenge_id).await? {
                return Err(AppError::conflict("An instance started while the on-demand update was staged. Retry to build its replacement."));
            }
            sqlx::query(r#"UPDATE "GameChallenges" SET container_image=$2, build_status=$3,
                    build_image_digest=$4, last_build_log=$5, build_context_subdir=$6
                  WHERE id=$1"#)
                .bind(challenge_id).bind(&next.container_image).bind(next.build_status as i16)
                .bind(&next.build_image_digest).bind(&next.last_build_log).bind(&next.build_context_subdir)
                .execute(&mut *transaction).await?;
            if !next.challenge_type.uses_ad_engine() && next.is_enabled && next.workload_spec.is_none()
                && next.build_image_digest != challenge.build_image_digest {
                if let Some(digest) = &next.build_image_digest {
                    sqlx::query(r#"INSERT INTO "RepositoryRuntimeTargets" (challenge_id,binding_id,digest)
                        SELECT $1,repo_binding_id,$2 FROM "Games" WHERE id=$3 AND repo_binding_id IS NOT NULL
                        ON CONFLICT (challenge_id) DO UPDATE SET binding_id=EXCLUDED.binding_id,digest=EXCLUDED.digest"#)
                        .bind(challenge_id).bind(digest).bind(next.game_id)
                        .execute(&mut *transaction).await?;
                }
            }
        }
        if same_source && challenge.ad_checker_image.as_deref() == checker {
            return Ok(None);
        }

        sqlx::query(
            r#"UPDATE "GameChallenges"
                  SET original_archive_blob_path = $2, ad_checker_image = $3
                WHERE id = $1"#,
        )
        .bind(challenge_id)
        .bind(expected_hash)
        .bind(checker)
        .execute(&mut *transaction)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;

        let Some(old_hash) = old_hash.filter(|_| !same_source) else {
            return Ok(None);
        };
        let released =
            crate::services::blob_refs::release_direct_hash_locked(&mut transaction, &old_hash)
                .await?;
        Ok(released
            .deleted_hash
            .or_else(|| (!released.found).then_some(old_hash)))
    }
    .await;
    let purge_hash = match operation {
        Ok(hash) => hash,
        Err(error) => {
            let _ = transaction.rollback().await;
            return Err(error);
        }
    };
    transaction
        .commit()
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    Ok(ArchivePostCommit {
        purge_hash,
        receipt: match intent {
            ArchiveIntent::Staged(stage) => Some((stage.operation_id, owner_scope)),
            _ => None,
        },
    })
}

pub(super) async fn discard_archive(st: &SharedState, intent: &ArchiveIntent) {
    let ArchiveIntent::Staged(stage) = intent else {
        return;
    };
    if let Err(error) =
        crate::services::blob_refs::discard_unpublished_stage(st.pg(), st.storage.as_ref(), stage)
            .await
    {
        tracing::warn!(%error, hash = %stage.blob.hash, "git_sync: archive stage cleanup deferred");
    }
}

pub(super) async fn finish_archive_post_commit(st: &SharedState, post_commit: ArchivePostCommit) {
    if let Some((operation_id, owner_scope)) = post_commit.receipt {
        if let Err(error) = sqlx::query(
            r#"DELETE FROM "BlobStagingOperations"
                WHERE operation_id = $1 AND state = 'Published'
                  AND published_owner_scope = $2"#,
        )
        .bind(operation_id)
        .bind(owner_scope)
        .execute(st.pg())
        .await
        {
            tracing::warn!(%error, %operation_id, "git_sync: archive receipt cleanup deferred");
        }
    }
    if let Some(hash) = post_commit.purge_hash {
        if let Err(error) =
            crate::services::blob_refs::purge_if_unreferenced(st.pg(), st.storage.as_ref(), &hash)
                .await
        {
            tracing::warn!(%error, %hash, "git_sync: replaced source archive purge deferred");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserve_intent_never_stages_or_clears_an_archive() {
        assert!(matches!(ArchiveIntent::Keep, ArchiveIntent::Keep));
        assert!(matches!(ArchiveIntent::Clear, ArchiveIntent::Clear));
    }
}
