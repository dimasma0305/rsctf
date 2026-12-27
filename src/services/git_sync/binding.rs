//! Admission and staging for automatic and manual repository binding scans.
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

use super::{
    archive::ArchiveIntent, fence::ImportSnapshot, game_challenge, patch_starter::PreparedStarter,
    ImportPolicy,
};
use crate::app_state::SharedState;
use crate::services::{
    ad::maintenance, challenge_builds, container_policy::ContainerPolicy, image_storage,
    repository_bindings,
};
use crate::utils::enums::{ChallengeBuildStatus, ChallengeType};
use crate::utils::error::{AppError, AppResult};

/// Keep a managed local tag stable across title-only edits.
pub(super) fn local_tag(
    existing: Option<&game_challenge::Model>,
    game_id: i32,
    name: &str,
) -> String {
    existing
        .filter(|c| c.build_context_subdir.is_some())
        .and_then(|c| c.container_image.as_ref())
        .filter(|tag| {
            tag.starts_with(&format!("rsctf/{game_id}/"))
                && challenge_builds::canonical_managed_image_tag(tag).is_some()
        })
        .cloned()
        .unwrap_or_else(|| super::package::image_tag(game_id, name))
}

pub(crate) async fn check_lease(
    db: &mut sqlx::PgConnection,
    binding: Option<i32>,
    policy: ImportPolicy,
) -> AppResult<()> {
    let ImportPolicy::BindingScan { owner, attempt, .. } = policy else {
        return Err(AppError::conflict("Repository scan lease missing"));
    };
    let current: bool = sqlx::query_scalar(
        r#"SELECT EXISTS(SELECT 1 FROM "RepoBindings"
            WHERE id=$1 AND scan_lease_owner=$2 AND scan_attempt=$3
            AND scan_lease_expires_at_utc > clock_timestamp())"#,
    )
    .bind(binding)
    .bind(owner)
    .bind(attempt)
    .fetch_one(db)
    .await?;
    if !current {
        return Err(AppError::conflict(
            "Repository scan lease expired. Retry the scan.",
        ));
    }
    Ok(())
}

pub(super) struct Plan<'a> {
    pub policy: ImportPolicy,
    pub kind: ChallengeType,
    pub starter: Option<&'a PreparedStarter>,
    pub archive: &'a ArchiveIntent,
    pub image: Option<&'a str>,
    pub selector: Option<&'a str>,
    pub runtime_profile: Option<&'a str>,
    pub self_hosted: bool,
    pub shared: bool,
    pub rebuild: bool,
    pub runtime_changed: bool,
}

impl Plan<'_> {
    /// A newly discovered challenge is inserted disabled and uses the usual
    /// import queue. Existing services keep their last verified image until a
    /// replacement has actually finished building.
    pub(super) async fn prepare(
        &self,
        st: &SharedState,
        snapshot: &mut ImportSnapshot,
    ) -> AppResult<Option<game_challenge::Model>> {
        if !matches!(self.policy, ImportPolicy::BindingScan { .. }) {
            return Ok(None);
        }
        let game = &snapshot.game;
        let mut candidate = None;
        if let Some(previous) = snapshot
            .existing
            .as_ref()
            .filter(|_| self.kind.is_container())
        {
            let source = match self.archive {
                ArchiveIntent::Staged(stage) => Some(stage.blob.hash.clone()),
                ArchiveIntent::Clear => None,
                ArchiveIntent::Keep => previous.original_archive_blob_path.clone(),
            };
            if self.kind == ChallengeType::AttackDefense {
                let tree = sqlx::query_scalar::<_, String>(
                    r#"SELECT tree_id FROM "AdPatchStarters" WHERE challenge_id=$1"#,
                )
                .bind(previous.id)
                .fetch_optional(st.pg())
                .await?;
                if let Some(tree) = tree {
                    if self
                        .starter
                        .is_some_and(|starter| starter.registration.tree_id != tree)
                        || previous.original_archive_blob_path != source
                        || previous.build_context_subdir.as_deref() != self.selector
                        || self.self_hosted
                    {
                        return Err(AppError::conflict("Registered ZIP starter source changed. A versioned starter migration is required before rollout."));
                    }
                }
            }
            if previous.is_enabled
                && !self.self_hosted
                && self.image.is_none()
                && previous.workload_spec.is_none()
            {
                return Err(AppError::bad_request("The enabled service needs a Dockerfile or registry image. Its previous image was retained."));
            }
            if previous.enable_shared_container != self.shared
                && repository_bindings::has_live_demand(&mut *st.pg().acquire().await?, previous.id)
                    .await?
            {
                return Err(AppError::conflict("Close existing instances before changing between shared and per-team ownership."));
            }

            if self.rebuild {
                let mut next = previous.clone();
                next.original_archive_blob_path = source;
                next.build_context_subdir = self.selector.map(str::to_owned);
                next.container_image = self.image.map(str::to_owned);
                next.runtime_profile = self.runtime_profile.map(str::to_owned);
                next.ad_self_hosted = self.self_hosted;
                next.build_status = ChallengeBuildStatus::Queued;
                next.build_image_digest = None;
                next.last_build_log = None;
                let policy = ContainerPolicy::load(st.pg()).await?;
                let defer = image_storage::lazy_build_eligible(&policy, &next)
                    && !repository_bindings::has_live_demand(
                        &mut *st.pg().acquire().await?,
                        next.id,
                    )
                    .await?;
                if !defer {
                    let outcome = challenge_builds::prepare_repository_image(st, &next).await?;
                    next.build_status = outcome.status;
                    next.build_image_digest = outcome.image_digest;
                    next.last_build_log = outcome.log;
                }
                candidate = Some(next);
            }
        }
        let scoring =
            game.ad_scoring_start_round.is_some() || game.koth_scoring_start_round.is_some();
        let image_changed = match (&snapshot.existing, &candidate) {
            (Some(old), Some(next)) => {
                old.build_image_digest != next.build_image_digest
                    || old.build_status != next.build_status
            }
            _ => self.rebuild,
        };
        if self.kind.uses_ad_engine()
            && (self.runtime_changed || image_changed)
            && (scoring
                || snapshot
                    .existing
                    .as_ref()
                    .is_some_and(|c| c.is_enabled && game.start_time_utc <= chrono::Utc::now()))
        {
            maintenance::repository::request(st, game.id, self.policy).await?;
            snapshot.confirm_maintenance(st).await?;
        }
        Ok(candidate)
    }
}
