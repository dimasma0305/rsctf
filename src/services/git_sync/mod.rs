//! services/git_sync.rs — git challenge-repo sync.
//!
//! Ported from RSCTF `Services/Transfer/GitRepoSyncService.cs` and its
//! background driver `RepoBindingScanService.cs`, but implemented WITHOUT a git
//! library — we shell out to the system `git` binary via
//! [`tokio::process::Command`]. This keeps the dependency surface small (git is
//! already present in the runtime image) and matches upstream, which also drives
//! git as a subprocess rather than linking libgit2.
//!
//! # RSCTF repo-binding scan flow
//!
//! An operator registers a *repo binding*: a GitHub repository (owner/repo, plus
//! an optional branch/tag/commit ref) whose tree contains one or more challenge
//! manifests. A background poller — RSCTF's `RepoBindingScanService`, a 30-second
//! ticking [`BackgroundService`] — walks every binding whose `NextScanUtc` has
//! elapsed and, for each, performs:
//!
//! 1. **Sync** — [`sync_repo`] shallow-clones the repo into a persistent
//!    per-binding checkout under a repo-cache root (`/app/repos/{kind}/{id}` in
//!    the original), or, when the checkout already exists, does a
//!    `fetch --depth 1` + `reset --hard FETCH_HEAD` so the steady-state poll is a
//!    small delta instead of a full re-download. Stale `*.lock` files left by a
//!    git process that was killed mid-operation (timeout, container restart) are
//!    swept first, since nothing legitimately holds them once the caller owns the
//!    per-binding lock.
//! 2. **Discover** — [`discover_challenges`] walks the checked-out tree for
//!    `challenge.yml` / `challenge.yaml` manifests. Each manifest is one
//!    challenge definition.
//! 3. **Import** — each manifest is deserialized and upserted into a
//!    `GameChallenge`, keyed by `(BindingId, manifest path)` so re-scanning an
//!    unchanged repo is idempotent and preserves its challenge identity.
//!
//! Faults are isolated per binding and `NextScanUtc` is always advanced (even on
//! failure) so a broken target can't hot-loop the poller. That scheduling policy
//! belongs to the background service; this module provides the pure sync +
//! discovery primitives it calls.
//!
//! # Auth
//!
//! Private repos need a GitHub PAT. [`GitCredentials`] rewrites an `https://` URL
//! to embed `x-access-token:<pat>` as HTTP Basic userinfo — GitHub's smart-HTTP
//! transport expects Basic auth with the documented user `x-access-token` and the
//! PAT as the password (a Bearer token works for the REST API but makes git fall
//! through to a credential prompt). Any embedded credential is scrubbed from
//! error messages before they reach a caller or log.

use std::path::Path;
#[cfg(test)]
use std::time::Duration;

use crate::app_state::SharedState;
use crate::models::data::{flag_context, game, game_challenge};
#[cfg(test)]
use crate::utils::enums::ChallengeReviewStatus;
use crate::utils::enums::{
    ChallengeBuildStatus, ChallengeType, ChallengeVariantMode, NetworkMode, ScoreCurve,
    SolveReceiptMode,
};
use crate::utils::error::{AppError, AppResult};
use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ConnectionTrait, DatabaseBackend, EntityTrait, Set, Statement,
    TransactionTrait,
};

mod checker;
use checker::{
    checker_dest_dir, checker_source_dir, cleanup_unpublished_checker, stage_checker_venv,
    validate_checker_source,
};
mod checker_gc;
pub(crate) use checker_gc::acquire_checker_execution_lease;
pub use checker_gc::collect_stale_checker_revisions;

/// Keep immutable checker publication and the conservative revision collector
/// mutually exclusive across replicas. Callers hold this through the database
/// write that makes the published path reachable.
pub(crate) async fn acquire_checker_artifact_guard(
    st: &SharedState,
) -> AppResult<crate::utils::single_flight::PgAdvisoryLock> {
    checker_gc::acquire_checker_artifact_guard(st.pg()).await
}

mod reviewed;
pub(crate) use reviewed::prepare_checker as prepare_reviewed_checker;

mod git;
use git::run_git;
pub use git::{
    head_sha, lock_checkout, lock_checkout_distributed, remote_head_sha, sync_repo,
    validate_binding_repo_url, validate_git_ref, validate_github_repo_url, CheckoutLockGuard,
    GitCredentials,
};
#[cfg(test)]
use git::{url_without_credentials, validate_sync_repo_url};
#[cfg(test)]
use limits::{checkout_usage_exceeds, validate_checkout_tree};
mod checkout_snapshot;
mod limits;
pub use checkout_snapshot::CheckoutSnapshot;
mod package;
use package::{find_dockerfile_context, image_tag, parse_enum, resolve_category, zip_context_dir};
mod archive;
use archive::{discard_archive, finish_archive_post_commit, publish_archive, stage_archive};
mod fence;
use fence::{reacquire_import, snapshot_import};
mod generator;
pub(crate) use generator::GENERATOR_CONTEXT_SUBDIR;

fn disable_blood_bonus_or_default(value: Option<bool>) -> bool {
    value.unwrap_or(true)
}
use generator::{ensure_source_archive_refresh_allowed, resolve_generator_import_intent};
mod manifest;
mod patch_starter;
pub use manifest::{
    parse_event_manifest, AdSection, ChallengeYaml, ContainerSection, GzEventAd, GzEventModel,
};
mod discovery;
pub use discovery::{discover_challenges, discover_events};
mod build_matrix;
pub use build_matrix::{RepositoryContainerBuild, RepositoryContainerKind};
mod validation;
use validation::resolve_challenge_scoring;
pub use validation::{
    validate_repository, RepositoryDiagnostic, RepositoryDiagnosticLevel,
    RepositoryValidationReport,
};
mod repository;
pub(crate) use repository::{manifest_candidate_in_checkout, tombstone_missing_challenges};
mod import_identity;
use import_identity::{associate_import_source_identity, durable_repo_manifest_path};
pub use import_identity::{
    import_manifest, import_manifest_with_source_identity, import_repository_snapshot_manifest,
};
mod runtime;
use runtime::{live_runtime_update_deferred, LiveRuntimeIntent};
mod grading;
use grading::{competition_scoring_started_locked, grading_fence_locked, GradingIntent};
mod policy;
pub use policy::ImportPolicy;
pub(crate) use policy::MAX_PENDING_CHALLENGES_PER_USER_GAME;
use policy::{
    initialize_new_import_review, validate_flag_definition, validate_pending_manifest,
    MAX_PENDING_MANIFEST_BYTES,
};
#[cfg(test)]
use policy::{MAX_PENDING_HINTS, MAX_PENDING_STATIC_FLAGS};
mod provenance;
use provenance::{publish_provenance_policy_locked, ProvenanceIntent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManifestImportResult {
    pub challenge_id: i32,
    pub created: bool,
    pub build_queued: bool,
    pub generator_build_queued: bool,
    pub runtime_update_deferred: bool,
    pub grading_update_deferred: bool,
    pub attachment_synced: bool,
}

const MAX_REPO_ENTRIES: usize = 4_096;
const MAX_REPO_FILES: usize = 2_048;
const MAX_REPO_FILE_BYTES: u64 = 64 * 1024 * 1024;
// Per-challenge archive expansion limits, independent of repository disk budgets.
const MAX_REPO_TOTAL_BYTES: u64 = 256 * 1024 * 1024;
const MAX_REPO_DEPTH: usize = 32;

/// Parse a `challenge.yml` / `challenge.yaml` manifest and persist the resulting
/// `GameChallenge` (plus its static `FlagContext` rows) under `game_id`.
///
/// Ports RSCTF `ChallengeImportService.ImportOneAsync` +
/// `ChallengeRepository.CreateChallenge`: deserialize the yaml
/// ([`ChallengeYaml`], mirroring `ChallengeYamlSerializer`'s model), map it onto
/// the flattened challenge/base fields, then persist. Repository-backed rows
/// are updated in place by durable manifest path so submissions and solve state
/// retain the same challenge id across scans.
///
/// This function owns a two-phase per-game A&D/KotH configuration fence: it
/// snapshots identity, releases all domain locks for blob/checker preparation,
/// then reacquires game -> definition and revalidates exact row revisions before
/// publication. Callers must not wrap it in another game-control transaction.
/// [`ImportPolicy`] establishes a new row's review state and decides whether
/// build/checker preparation may run; an update preserves its established
/// review and enabled state.
///
/// Errors: a missing/empty `name`, an unknown `type`, `ignore: true`, or a
/// nonexistent `game_id` all map to [`AppError::bad_request`]; a yaml parse
/// failure or a DB error maps through [`AppError`].
pub(super) async fn import_manifest_inner(
    st: &SharedState,
    game_id: i32,
    manifest: &Path,
    policy: ImportPolicy,
    import_source_identity: Option<&str>,
    source_yaml_path_override: Option<&str>,
) -> AppResult<ManifestImportResult> {
    if policy.is_pending() {
        let manifest_bytes = tokio::fs::metadata(manifest)
            .await
            .map_err(|e| AppError::internal(format!("git_sync: stat {}: {e}", manifest.display())))?
            .len();
        if manifest_bytes > MAX_PENDING_MANIFEST_BYTES {
            return Err(AppError::bad_request(format!(
                "user-submitted manifests may be at most {MAX_PENDING_MANIFEST_BYTES} bytes"
            )));
        }
    }

    let raw = tokio::fs::read_to_string(manifest)
        .await
        .map_err(|e| AppError::internal(format!("git_sync: read {}: {e}", manifest.display())))?;
    let model: ChallengeYaml = serde_norway::from_str(&raw)
        .map_err(|e| AppError::bad_request(format!("invalid challenge.yaml: {e}")))?;
    if policy.is_pending() {
        validate_pending_manifest(&model)?;
    }

    let name = model
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::bad_request("challenge.yaml missing 'name'"))?
        .to_string();

    // `ignore: true` opts the challenge out of sync entirely — never created.
    if model.ignore == Some(true) {
        return Err(AppError::bad_request(format!(
            "'{name}' has ignore: true — it is not synced; any existing challenge is retained, and repository removal requires deleting the manifest"
        )));
    }

    let raw_type = model.challenge_type.as_deref().unwrap_or("");
    let challenge_type = parse_enum::<ChallengeType>(raw_type)
        .ok_or_else(|| AppError::bad_request(format!("unknown challenge type '{raw_type}'")))?;
    // Take an exact, short database snapshot first. All package inspection,
    // blob loading/staging, and checker preparation below happens after these
    // domain locks have been released.
    let import_snapshot = snapshot_import(
        st,
        game_id,
        manifest,
        import_source_identity,
        source_yaml_path_override,
        policy,
    )
    .await?;
    let game = import_snapshot.game.clone();
    let existing = import_snapshot.existing.clone();
    let source_yaml_path = import_snapshot.source_yaml_path.clone();
    if existing
        .as_ref()
        .is_some_and(|challenge| challenge.challenge_type != challenge_type)
    {
        return Err(AppError::bad_request(
            "repository sync cannot change an existing challenge type; create a new manifest path instead",
        ));
    }
    // The package directory owns conventional `src/`, `checker/`, and
    // `generator/` build contexts as well as the player attachment.
    let package_dir = manifest.parent().unwrap_or_else(|| Path::new("."));
    let starter_access = model.ad.as_ref().filter(|ad| ad.configures_zip_access());
    if starter_access.is_some() && (source_yaml_path_override.is_none() || policy.is_pending()) {
        return Err(AppError::bad_request(
            "A&D ZIP access settings require a trusted Repository Binding",
        ));
    }
    let starter = patch_starter::prepare(model.ad.as_ref(), challenge_type, package_dir).await?;
    let current_variant_mode = existing
        .as_ref()
        .map_or(ChallengeVariantMode::Disabled, |challenge| {
            challenge.variant_mode
        });
    let current_receipt_mode = existing
        .as_ref()
        .map_or(SolveReceiptMode::Disabled, |challenge| {
            challenge.solve_receipt_mode
        });
    let current_verifier_identity = existing
        .as_ref()
        .and_then(|challenge| challenge.receipt_verifier_identity.clone());
    let variant_mode = model.variant_mode.unwrap_or(current_variant_mode);
    let generator_intent = resolve_generator_import_intent(
        st,
        &model,
        existing.as_ref(),
        package_dir,
        variant_mode,
        policy,
    )
    .await?;
    let receipt_mode = model.solve_receipt_mode.unwrap_or(current_receipt_mode);
    let verifier_identity = match model.receipt_verifier_identity.as_deref() {
        Some(value) => (!value.trim().is_empty()).then(|| value.trim().to_string()),
        None => current_verifier_identity.clone(),
    };
    let provenance_fields_present = model.variant_mode.is_some()
        || model.variant_generator_image.is_some()
        || model.variant_generator_digest.is_some()
        || model.solve_receipt_mode.is_some()
        || model.receipt_verifier_identity.is_some()
        || generator_intent.automatic;
    if provenance_fields_present {
        if generator_intent.automatic {
            crate::services::event_security::validate_challenge_provenance_modes(
                challenge_type,
                variant_mode,
                receipt_mode,
                verifier_identity.as_deref(),
                st.config.as_ref(),
            )?;
        } else {
            crate::services::event_security::validate_challenge_provenance_policy(
                challenge_type,
                variant_mode,
                generator_intent.image.as_deref(),
                generator_intent.digest.as_deref(),
                receipt_mode,
                verifier_identity.as_deref(),
                st.config.as_ref(),
            )?;
        }
    }
    let provenance_policy_changed = provenance_fields_present
        && (variant_mode != current_variant_mode
            || generator_intent.image
                != existing
                    .as_ref()
                    .and_then(|challenge| challenge.variant_generator_image.clone())
            || generator_intent.digest
                != existing
                    .as_ref()
                    .and_then(|challenge| challenge.variant_generator_digest.clone())
            || generator_intent.build_context_subdir
                != existing.as_ref().and_then(|challenge| {
                    challenge.variant_generator_build_context_subdir.clone()
                })
            || generator_intent.build_queued
            || receipt_mode != current_receipt_mode
            || verifier_identity != current_verifier_identity);
    if challenge_type == ChallengeType::KingOfTheHill {
        crate::services::ad_engine::koth_cycle::validate_crown_shape(
            game.koth_epoch_ticks,
            game.koth_cycle_ticks,
            game.koth_champion_cooldown_ticks,
            game.koth_claim_confirmation_ticks,
        )
        .map_err(|_| AppError::bad_request("Invalid KotH crown-cycle settings."))?;
    }

    // Category is inferred from the enclosing directories when it is absent.
    let category = resolve_category(model.category.as_deref(), package_dir);

    // Repository manifests share the exact defaults and validation policy used
    // by interactive challenge creation. Invalid authored values fail closed;
    // they are never silently clamped into a different scoring policy.
    let scoring = resolve_challenge_scoring(&model)?;
    let min_score_rate = scoring.min_score_rate;
    let difficulty = scoring.difficulty;
    let score_curve = model.score_curve.unwrap_or_else(|| {
        existing
            .as_ref()
            .map_or(ScoreCurve::Standard, |challenge| challenge.score_curve)
    });
    let submission_limit = scoring.submission_limit;

    // Author is folded into the content body ("Author: **X**\n\n...") exactly as
    // RSCTF's ApplyYamlToChallenge does, so a later re-export round-trips.
    let description = model.description.unwrap_or_default();
    let content = match model
        .author
        .as_deref()
        .map(str::trim)
        .filter(|a| !a.is_empty())
    {
        Some(author) => format!("Author: **{author}**\n\n{description}"),
        None => description,
    };

    let hints = match &model.hints {
        Some(list) if !list.is_empty() => Some(
            serde_json::to_value(list)
                .map_err(|e| AppError::internal(format!("git_sync: encode hints: {e}")))?,
        ),
        _ => None,
    };
    let released_hint_count = existing.as_ref().map_or(0, |challenge| {
        let next = model.hints.as_deref().unwrap_or_default();
        crate::utils::challenge_hints::retained_release_count(
            challenge.hints.as_ref(),
            next,
            challenge.released_hint_count,
        )
    });

    let container = model.container.as_ref();
    let flag_template = container
        .and_then(|c| c.flag_template.clone())
        .or(model.flag_template.clone())
        .filter(|template| !crate::utils::flag_policy::is_blank(template));

    // Container fields only apply to container-typed challenges. `provide:`
    // attachments and the image auto-build pipeline are separate slices.
    let is_container = challenge_type.is_container();
    let preserve_live_runtime = existing
        .as_ref()
        .is_some_and(|challenge| challenge.is_enabled && challenge.challenge_type.is_container());
    let preserve_completed_import_build = import_source_identity.is_some()
        && existing.as_ref().is_some_and(|challenge| {
            challenge.build_status == ChallengeBuildStatus::Success
                && challenge.build_image_digest.is_some()
        });
    ensure_source_archive_refresh_allowed(
        preserve_live_runtime,
        generator_intent.source_archive_refresh_required,
    )?;
    let declared_container_image = if is_container {
        container
            .and_then(|c| c.container_image.clone())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    } else {
        None
    };
    let memory_limit = if is_container {
        container.and_then(|c| c.memory_limit)
    } else {
        None
    };
    let cpu_count = if is_container {
        container.and_then(|c| c.cpu_count)
    } else {
        None
    };
    let storage_limit = if is_container {
        container.and_then(|c| c.storage_limit)
    } else {
        None
    };
    if let Some(storage_limit) = storage_limit {
        crate::services::container::validate_storage_limit_value(storage_limit)?;
    }
    let expose_port = if is_container {
        container.and_then(|c| c.expose_port)
    } else {
        None
    };
    let enable_traffic_capture = is_container
        && container
            .and_then(|c| c.enable_traffic_capture)
            .unwrap_or(false);
    // Shared container only makes sense for StaticContainer (single static flag).
    let enable_shared_container = challenge_type == ChallengeType::StaticContainer
        && container
            .and_then(|c| c.enable_shared_container)
            .unwrap_or(false);
    let network_mode = is_container.then_some(
        container
            .and_then(|c| c.network_mode)
            .unwrap_or(NetworkMode::Open),
    );
    if let Some(network_mode) = network_mode {
        crate::services::container::validate_network_mode_value(challenge_type, network_mode)?;
    }

    // A&D-engine knobs. Egress is deny-by-default; self-reset retains the
    // upstream default. A sparse manifest must opt into outbound access.
    let ad = model.ad.as_ref();
    let uses_ad = challenge_type.uses_ad_engine();
    let mut requested_static_flags = if uses_ad {
        Vec::new()
    } else {
        model.flags.as_deref().unwrap_or_default().to_vec()
    };
    requested_static_flags.sort();
    requested_static_flags.dedup();
    validate_flag_definition(
        challenge_type,
        flag_template.as_deref(),
        &requested_static_flags,
    )?;
    let disable_blood_bonus = disable_blood_bonus_or_default(model.disable_blood_bonus);
    let declared_checker_image = if uses_ad {
        ad.and_then(|a| a.checker_image.clone())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    } else {
        None
    };
    let ad_allow_egress = ad.and_then(|a| a.allow_egress).unwrap_or(false);
    let ad_allow_self_reset = ad.and_then(|a| a.allow_self_reset).unwrap_or(true);
    let ad_ssh_requires_flag = ad.and_then(|a| a.ssh_requires_flag).unwrap_or(false);
    let ad_self_hosted = ad.and_then(|a| a.self_hosted).unwrap_or(false);
    let runtime_profile = runtime::selected_profile(
        st,
        container,
        existing.as_ref(),
        challenge_type,
        ad_self_hosted,
        enable_traffic_capture,
    )?;
    if declared_checker_image
        .as_deref()
        .is_some_and(|value| !value.contains("{{"))
    {
        return Err(AppError::bad_request(
            "container-based ad.checkerImage references are not supported; include checker/run.py for the process sandbox",
        ));
    }

    // --- Auto-build resolution (port of ChallengeImportService.ResolveBuildIntent
    // + the ./checker auto-build). A container/AD challenge that names no usable
    // registry image but ships a Dockerfile in the conventional spot gets its image
    // AUTO-BUILT: generate a deterministic tag, persist the complete package plus
    // its Docker context selector (so source provenance and rebuild bytes stay
    // together), mark it Queued, and fire the build seam after INSERT. Without this,
    // imported container challenges land with container_image=NULL / build_status=None
    // and can never spawn. `is_container()` covers StaticContainer/DynamicContainer AND
    // AttackDefense/KingOfTheHill, so the A&D service / KotH hill image builds here too.
    let mut container_image = declared_container_image.clone();
    let mut build_status = ChallengeBuildStatus::None;
    // Pending uploads disappear when the request ends. Persist their complete
    // package before INSERT so a later reviewer can prepare the exact immutable
    // checker they inspected. Trusted repository imports publish their checker
    // inline, then retain the same complete package when a local image is built.
    let mut archive_package: Option<Vec<u8>> =
        if policy.is_pending() || generator_intent.retain_source_archive {
            Some(zip_context_dir(package_dir).await?)
        } else {
            None
        };
    let mut queue_challenge_build = false;
    let mut build_context_subdir = None;
    // Build locally when the operator named no registry image, or used a gzcli-style
    // "{{.slug}}:latest" template placeholder ("build whatever Dockerfile is here").
    // A concrete registry ref (nginx:alpine, ghcr.io/foo:tag) is resolved by the
    // pull seam below rather than built from local source.
    let wants_local_source = is_container
        && declared_container_image
            .as_deref()
            .map(|s| s.contains("{{"))
            .unwrap_or(true);
    let local_build_context = wants_local_source
        .then(|| find_dockerfile_context(package_dir))
        .flatten();
    if let Some(ctx_dir) = local_build_context.as_ref() {
        if ctx_dir == &package_dir.join("src") {
            // Pending review retains the complete immutable package for checker
            // preparation and audit. The builder deterministically selects this
            // subtree without replacing the source blob.
            build_context_subdir = Some("src".to_string());
        } else {
            build_context_subdir = Some(".".to_string());
        }
        container_image = Some(image_tag(game_id, &name));
        if !preserve_live_runtime {
            if policy.may_execute() {
                // Preserve the complete reviewed package, not only the Docker
                // subtree. `build_context_subdir` selects the exact bytes sent
                // to Docker while audit/checker provenance remains available.
                archive_package = Some(zip_context_dir(package_dir).await?);
            }
            build_status = ChallengeBuildStatus::Queued;
            queue_challenge_build = true;
        }
    }
    // Concrete registry tags are mutable too. Pull them through the same build
    // seam so Docker resolves and persists the exact repository digest before a
    // reviewed runtime may execute the challenge.
    if is_container
        && !preserve_live_runtime
        && container_image
            .as_deref()
            .is_some_and(|image| !image.trim().is_empty())
    {
        build_status = ChallengeBuildStatus::Queued;
        queue_challenge_build = true;
    }

    // A&D/KotH functional checker: prepare an isolated venv from ./checker/ (no
    // Docker), optionally installing constrained wheel-only requirements.
    // `ad_checker_image` now holds the prepared checker DIRECTORY
    // (`<dir>/venv/bin/python3` + `<dir>/src/run.py`) that the run path
    // sandbox-execs. A newly pending row deliberately stores no executable path:
    // its source is the durable archive above, and approval publishes a reviewed
    // immutable revision before activation. If its image build fails, the valid
    // path may remain on the still-inert row so a retry can reuse it safely.
    let checker_source = uses_ad
        .then(|| checker_source_dir(&package_dir.join("checker")))
        .flatten();
    if declared_checker_image.is_some() && checker_source.is_none() {
        return Err(AppError::bad_request(
            "ad.checkerImage requests a local checker but checker/run.py is missing",
        ));
    }
    if let Some(source) = checker_source.as_deref() {
        validate_checker_source(source).await?;
    }
    let runtime_update_deferred = match existing.as_ref().filter(|_| preserve_live_runtime) {
        Some(challenge) => {
            live_runtime_update_deferred(
                st,
                challenge,
                &LiveRuntimeIntent {
                    runtime_profile: runtime_profile.as_deref(),
                    container_image: container_image.as_deref(),
                    declared_container_image: declared_container_image.as_deref(),
                    memory_limit,
                    storage_limit,
                    cpu_count,
                    expose_port,
                    flag_template: flag_template.as_deref(),
                    build_context_subdir: build_context_subdir.as_deref(),
                    local_build_context: local_build_context.as_deref(),
                    checker_source: checker_source.as_deref(),
                    static_flags: &requested_static_flags,
                    enable_traffic_capture,
                    enable_shared_container,
                    network_mode,
                    ad_allow_egress,
                    ad_allow_self_reset,
                    ad_ssh_requires_flag,
                    ad_self_hosted,
                },
            )
            .await?
        }
        None => false,
    };
    let checker_prep = if policy.may_execute() && !preserve_live_runtime {
        checker_source.map(|source| {
            (
                checker_dest_dir(Path::new(&st.config.storage_root), game_id, &name),
                source,
            )
        })
    } else {
        None
    };
    let is_update = existing.is_some();
    let archive_intent = stage_archive(
        st,
        game_id,
        preserve_live_runtime,
        archive_package.as_deref(),
    )
    .await?;
    drop(archive_package);
    let attachment_intent = stage_attachment(
        st,
        game_id,
        package_dir,
        model.provide.as_deref(),
        is_update,
    )
    .await;
    let mut ad_checker_image = None;
    let mut checker_artifact_guard = None;

    // A trusted challenge is Active at INSERT time. Publish its immutable checker
    // revision first so no engine replica can observe a path while it is being
    // copied or while its venv is still under construction. Pending-review
    // imports remain inert and deliberately execute no checker preparation.
    let checker_prepared = if let Some((dest, src_dir)) = checker_prep.as_ref() {
        let prepared = match stage_checker_venv(dest, src_dir).await {
            Ok(prepared) => prepared,
            Err(error) => {
                discard_archive(st, &archive_intent).await;
                discard_attachment(st, &attachment_intent).await;
                return Err(error);
            }
        };
        let guard = match acquire_checker_artifact_guard(st).await {
            Ok(guard) => guard,
            Err(error) => {
                discard_archive(st, &archive_intent).await;
                discard_attachment(st, &attachment_intent).await;
                return Err(error);
            }
        };
        if let Err(error) = prepared.publish().await {
            if let Err(release_error) = guard.release().await {
                tracing::warn!(%release_error, "checker publication guard release failed");
            }
            discard_archive(st, &archive_intent).await;
            discard_attachment(st, &attachment_intent).await;
            return Err(error);
        }
        ad_checker_image = Some(dest.clone());
        checker_artifact_guard = Some(guard);
        true
    } else {
        false
    };

    let now = Utc::now();
    let mut mutation_fence = match reacquire_import(
        st,
        game_id,
        &import_snapshot,
        import_source_identity,
        policy,
    )
    .await
    {
        Ok(fence) => fence,
        Err(error) => {
            cleanup_unpublished_checker(
                checker_prepared,
                checker_prep.as_ref(),
                &mut checker_artifact_guard,
            )
            .await;
            discard_archive(st, &archive_intent).await;
            discard_attachment(st, &attachment_intent).await;
            return Err(error);
        }
    };
    let reserved_challenge_id = if is_update {
        None
    } else {
        match mutation_fence.reserve_created_challenge(game_id).await {
            Ok(challenge_id) => Some(challenge_id),
            Err(error) => {
                let _ = mutation_fence.release().await;
                cleanup_unpublished_checker(
                    checker_prepared,
                    checker_prep.as_ref(),
                    &mut checker_artifact_guard,
                )
                .await;
                discard_archive(st, &archive_intent).await;
                discard_attachment(st, &attachment_intent).await;
                return Err(error);
            }
        }
    };
    let mut am = existing
        .clone()
        .map(game_challenge::ActiveModel::from)
        .unwrap_or_default();
    if let Some(challenge_id) = reserved_challenge_id {
        am.id = Set(challenge_id);
    }
    am.game_id = Set(game_id);
    am.title = Set(name);
    am.content = Set(content);
    am.category = Set(category);
    am.challenge_type = Set(challenge_type);
    am.hints = Set(hints);
    am.released_hint_count = Set(released_hint_count);
    // Record the manifest's durable path so later scans update this same row.
    // Existing repository rows keep their primary key, solve aggregates,
    // submissions, enabled/review state, and live runtime ownership fields.
    am.source_yaml_path = Set(source_yaml_path);
    if !preserve_live_runtime {
        if !preserve_completed_import_build {
            am.container_image = Set(container_image);
            am.build_status = Set(build_status);
            am.build_image_digest = Set(None);
            am.last_build_log = Set(None);
            am.build_context_subdir = Set(build_context_subdir);
        }
        am.memory_limit = Set(memory_limit);
        am.runtime_profile = Set(runtime_profile);
        am.storage_limit = Set(storage_limit);
        am.cpu_count = Set(cpu_count);
        am.expose_port = Set(expose_port);
        am.enable_traffic_capture = Set(enable_traffic_capture);
        am.enable_shared_container = Set(enable_shared_container);
        am.network_mode = Set(network_mode);
        am.ad_checker_image = Set(ad_checker_image);
        am.ad_allow_egress = Set(ad_allow_egress);
        am.ad_allow_self_reset = Set(ad_allow_self_reset);
        am.ad_ssh_requires_flag = Set(ad_ssh_requires_flag);
        am.ad_self_hosted = Set(ad_self_hosted);
    }
    if !is_update {
        initialize_new_import_review(&mut am, policy, now);
    }
    // The broad ActiveModel write retains the stored/default policy whenever
    // provenance changes. Those fields are published separately with the
    // event-start predicate in that same UPDATE statement.
    if provenance_fields_present && !provenance_policy_changed {
        am.variant_mode = Set(variant_mode);
        am.variant_generator_image = Set(generator_intent.image.clone());
        am.variant_generator_digest = Set(generator_intent.digest.clone());
        am.variant_generator_build_context_subdir =
            Set(generator_intent.build_context_subdir.clone());
        am.variant_generator_build_status = Set(generator_intent.build_status);
        am.variant_generator_last_build_log = Set(generator_intent.last_build_log.clone());
        am.solve_receipt_mode = Set(receipt_mode);
        am.receipt_verifier_identity = Set(verifier_identity.clone());
    }
    let provenance_intent = ProvenanceIntent {
        variant_mode,
        generator_image: generator_intent.image.clone(),
        generator_digest: generator_intent.digest.clone(),
        generator_build_context_subdir: generator_intent.build_context_subdir.clone(),
        generator_build_status: generator_intent.build_status,
        generator_last_build_log: generator_intent.last_build_log.clone(),
        solve_receipt_mode: receipt_mode,
        receipt_verifier_identity: verifier_identity,
    };

    // Persist the row and its static flags together. On an update the loaded
    // ActiveModel carries the original id and progress fields, so no FK cascade
    // can erase Submissions or FirstSolves during a repository scan.
    // SeaORM is deliberately retained for this write: converting the complete
    // enum-rich challenge row to raw SQL would duplicate its field mapping and
    // lose the safe loaded-model merge that preserves fields not owned by YAML.
    let grading_intent = GradingIntent {
        submission_limit,
        disable_blood_bonus,
        original_score: crate::utils::scoring::DEFAULT_JEOPARDY_ORIGINAL_SCORE,
        min_score_rate,
        difficulty,
        score_curve,
        flag_template: flag_template.as_deref(),
        static_flags: &requested_static_flags,
    };
    let persisted: AppResult<(game_challenge::Model, bool)> = async {
        let transaction = st.db.begin().await?;
        let competition_scoring_started =
            competition_scoring_started_locked(&transaction, game_id).await?;
        if existing
            .as_ref()
            .is_some_and(|challenge| !challenge.challenge_type.uses_ad_engine())
        {
            crate::utils::scoring::lock_jeopardy_flags_exclusive_orm(
                &transaction,
                existing.as_ref().expect("update has an existing row").id,
            )
            .await?;
        }
        // Games is locked before JFLG, matching normal submissions. Slow
        // packaging/checker preparation therefore cannot leave a stale
        // pre-start decision capable of changing live or historical grading.
        let grading_fence = grading_fence_locked(
            &transaction,
            game_id,
            existing.as_ref(),
            competition_scoring_started,
            &grading_intent,
        )
        .await?;
        if !grading_fence.protected {
            am.submission_limit = Set(submission_limit);
            am.disable_blood_bonus = Set(disable_blood_bonus);
            am.original_score = Set(crate::utils::scoring::DEFAULT_JEOPARDY_ORIGINAL_SCORE);
            am.min_score_rate = Set(min_score_rate);
            am.difficulty = Set(difficulty);
            am.score_curve = Set(score_curve);
            if !preserve_live_runtime {
                am.flag_template = Set(flag_template.clone());
            }
        }
        let mut challenge = if is_update {
            am.update(&transaction).await?
        } else {
            am.insert(&transaction).await?
        };
        if let Some(source_identity) = import_source_identity {
            associate_import_source_identity(&transaction, challenge.id, source_identity).await?;
        }
        if provenance_policy_changed {
            if !publish_provenance_policy_locked(
                &transaction,
                challenge.id,
                game_id,
                &provenance_intent,
            )
            .await?
            {
                return Err(AppError::bad_request(
                    "Challenge variant and solve-receipt settings are frozen at event start.",
                ));
            }
            challenge = game_challenge::Entity::find_by_id(challenge.id)
                .one(&transaction)
                .await?
                .ok_or_else(|| AppError::not_found("Challenge not found"))?;
        }
        if is_update && !preserve_live_runtime && !grading_fence.protected {
            // Dynamic/runtime flags are ownership records, not repository
            // policy. Replace only unoccupied flags that no GameInstance still
            // references, all under the submit-side exclusive grading fence.
            transaction
                .execute(Statement::from_sql_and_values(
                    DatabaseBackend::Postgres,
                    r#"DELETE FROM "FlagContexts" flag
                        WHERE flag.challenge_id = $1
                          AND flag.is_occupied = FALSE
                          AND NOT EXISTS (
                              SELECT 1 FROM "GameInstances" instance
                               WHERE instance.flag_id = flag.id
                          )"#,
                    [challenge.id.into()],
                ))
                .await?;
        }
        if !preserve_live_runtime && !grading_fence.protected {
            for flag in &requested_static_flags {
                flag_context::ActiveModel {
                    flag: Set(flag.clone()),
                    is_occupied: Set(false),
                    challenge_id: Set(Some(challenge.id)),
                    ..Default::default()
                }
                .insert(&transaction)
                .await?;
            }
        }
        transaction.commit().await?;
        Ok((challenge, grading_fence.update_deferred))
    }
    .await;
    let (challenge, grading_update_deferred) = match persisted {
        Ok(result) => result,
        Err(error) => {
            let _ = mutation_fence.release().await;
            cleanup_unpublished_checker(
                checker_prepared,
                checker_prep.as_ref(),
                &mut checker_artifact_guard,
            )
            .await;
            discard_archive(st, &archive_intent).await;
            discard_attachment(st, &attachment_intent).await;
            return Err(error);
        }
    };
    // Bytes were staged before the mutation fence. Only short owner/refcount
    // transactions run here; cache invalidation and physical purge wait until
    // every game/definition lock has been released.
    let archive_post_commit = match publish_archive(st, challenge.id, &archive_intent).await {
        Ok(post_commit) => post_commit,
        Err(error) => {
            let _ = mutation_fence.release().await;
            if let Some(guard) = checker_artifact_guard.take() {
                let _ = guard.release().await;
            }
            discard_archive(st, &archive_intent).await;
            discard_attachment(st, &attachment_intent).await;
            return Err(error);
        }
    };
    let (attachment_synced, attachment_post_commit, attachment_publication_failed) =
        match publish_attachment(st, challenge.id, &attachment_intent, is_update).await {
            Ok((synced, post_commit)) => (synced, post_commit, false),
            Err(failure) => {
                tracing::warn!(error = %failure.error, challenge_id = challenge.id, "git_sync: attachment publication failed");
                (false, failure.post_commit, true)
            }
        };
    let starter_publication = mutation_fence
        .sync_patch_starter(&challenge, starter_access, starter)
        .await;
    let fence_release = mutation_fence.release().await;
    if let Some(guard) = checker_artifact_guard.take() {
        if let Err(error) = guard.release().await {
            tracing::warn!(%error, "checker publication guard release failed");
        }
    }
    finish_attachment_post_commit(st, attachment_post_commit).await;
    finish_archive_post_commit(st, archive_post_commit).await;
    if attachment_publication_failed {
        discard_attachment(st, &attachment_intent).await;
    }
    fence_release?;
    starter_publication?;

    Ok(ManifestImportResult {
        challenge_id: challenge.id,
        created: !is_update,
        build_queued: policy.may_execute() && queue_challenge_build,
        generator_build_queued: policy.may_execute() && generator_intent.build_queued,
        runtime_update_deferred,
        grading_update_deferred,
        attachment_synced,
    })
}

/// Push-back: regenerate a challenge's `challenge.yml` from its DB row and
/// git-push it upstream (RSCTF `ChallengeYamlSerializer.Serialize` +
/// `GitRepoSyncService.CommitAndPushCoreAsync`, driven by
/// `EditController.TryPushBackAsync`). See [`push_back`].
mod attach;
pub use attach::repair_missing_attachments;
use attach::{
    discard_attachment, finish_attachment_post_commit, publish_attachment, stage_attachment,
};
mod push_back;
pub use push_back::{push_file, push_files, serialize_challenge};
pub(crate) use push_back::{serialize_challenge_snapshot_preserving_source, ChallengePushSnapshot};

#[cfg(test)]
mod tests;
