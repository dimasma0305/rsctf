//! git_sync::push_back — regenerate a `challenge.yml` from a persisted
//! `GameChallenge` row and git-push it back to the binding repo.
//!
//! Ports RSCTF `ChallengeYamlSerializer.Serialize` (the inverse of the parent
//! module's `import_manifest`) plus `GitRepoSyncService.CommitAndPushCoreAsync`,
//! driven by `EditController.TryPushBackAsync`. The git plumbing (`run_git`,
//! [`GitCredentials`](super::GitCredentials)) lives in the parent module and is
//! reused here via `super::`.

use std::path::Path;

use serde::Serialize;

use super::GitCredentials;
use crate::models::data::game_challenge;
use crate::utils::enums::{ChallengeVariantMode, NetworkMode, ScoreCurve, SolveReceiptMode};
use crate::utils::error::{AppError, AppResult};
use crate::utils::scoring::{
    DEFAULT_CHALLENGE_SUBMISSION_LIMIT, DEFAULT_JEOPARDY_DIFFICULTY,
    DEFAULT_JEOPARDY_MIN_SCORE_RATE,
};

/// Serializable mirror of [`ChallengeYaml`](super::ChallengeYaml) used to
/// REGENERATE a `challenge.yml` from the DB row (the inverse of
/// [`import_manifest`](super::import_manifest)). A separate struct so the read
/// model stays Deserialize-only. Most default/absent fields are omitted;
/// Jeopardy grading is explicit so a reset to defaults also round-trips.
#[derive(Debug, Serialize)]
struct ChallengeYamlOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    challenge_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    category: Option<String>,
    #[serde(rename = "flagTemplate", skip_serializing_if = "Option::is_none")]
    flag_template: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hints: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    flags: Option<Vec<String>>,
    /// Source-only attachment path. This cannot be reconstructed from the
    /// attachment row, so push-on-edit carries it forward from the owned yaml.
    #[serde(skip_serializing_if = "Option::is_none")]
    provide: Option<String>,
    #[serde(rename = "originalScore", skip_serializing_if = "Option::is_none")]
    original_score: Option<i32>,
    #[serde(rename = "minScoreRate", skip_serializing_if = "Option::is_none")]
    min_score_rate: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    difficulty: Option<f64>,
    // Always explicit: omitting Standard would preserve a different curve on re-import.
    #[serde(rename = "scoreCurve")]
    score_curve: ScoreCurve,
    #[serde(rename = "flagSolveMode")]
    flag_solve_mode: crate::utils::enums::FlagSolveMode,
    #[serde(rename = "submissionLimit", skip_serializing_if = "Option::is_none")]
    submission_limit: Option<i32>,
    #[serde(rename = "disableBloodBonus", skip_serializing_if = "Option::is_none")]
    disable_blood_bonus: Option<bool>,
    #[serde(rename = "variantMode", skip_serializing_if = "Option::is_none")]
    variant_mode: Option<ChallengeVariantMode>,
    #[serde(
        rename = "variantGeneratorImage",
        skip_serializing_if = "Option::is_none"
    )]
    variant_generator_image: Option<String>,
    #[serde(
        rename = "variantGeneratorDigest",
        skip_serializing_if = "Option::is_none"
    )]
    variant_generator_digest: Option<String>,
    #[serde(rename = "solveReceiptMode", skip_serializing_if = "Option::is_none")]
    solve_receipt_mode: Option<SolveReceiptMode>,
    #[serde(
        rename = "receiptVerifierIdentity",
        skip_serializing_if = "Option::is_none"
    )]
    receipt_verifier_identity: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    container: Option<ContainerOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ad: Option<AdOut>,
}

/// Serializable mirror of [`ContainerSection`](super::ContainerSection) (write
/// side of the `container:` block).
#[derive(Debug, Default, Serialize)]
struct ContainerOut {
    #[serde(rename = "runtimeProfile")]
    runtime_profile: Option<String>,
    #[serde(rename = "containerImage", skip_serializing_if = "Option::is_none")]
    container_image: Option<String>,
    #[serde(rename = "memoryLimit", skip_serializing_if = "Option::is_none")]
    memory_limit: Option<i32>,
    #[serde(rename = "cpuCount", skip_serializing_if = "Option::is_none")]
    cpu_count: Option<i32>,
    #[serde(rename = "storageLimit", skip_serializing_if = "Option::is_none")]
    storage_limit: Option<i32>,
    #[serde(rename = "exposePort", skip_serializing_if = "Option::is_none")]
    expose_port: Option<i32>,
    #[serde(
        rename = "enableTrafficCapture",
        skip_serializing_if = "Option::is_none"
    )]
    enable_traffic_capture: Option<bool>,
    #[serde(
        rename = "enableSharedContainer",
        skip_serializing_if = "Option::is_none"
    )]
    enable_shared_container: Option<bool>,
    #[serde(rename = "networkMode", skip_serializing_if = "Option::is_none")]
    network_mode: Option<NetworkMode>,
    #[serde(rename = "flagTemplate", skip_serializing_if = "Option::is_none")]
    flag_template: Option<String>,
}

/// Serializable mirror of [`AdSection`](super::AdSection) (write side of the
/// `ad:` block).
#[derive(Debug, Default, Serialize)]
struct AdOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    ssh: Option<super::manifest::SshSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    zip: Option<super::manifest::ZipSettings>,
    #[serde(rename = "checkerImage", skip_serializing_if = "Option::is_none")]
    checker_image: Option<String>,
    #[serde(rename = "allowEgress", skip_serializing_if = "Option::is_none")]
    allow_egress: Option<bool>,
    #[serde(rename = "allowSelfReset", skip_serializing_if = "Option::is_none")]
    allow_self_reset: Option<bool>,
    #[serde(rename = "sshRequiresFlag", skip_serializing_if = "Option::is_none")]
    ssh_requires_flag: Option<bool>,
    #[serde(rename = "selfHosted", skip_serializing_if = "Option::is_none")]
    self_hosted: Option<bool>,
    #[serde(rename = "zipPatch", skip_serializing_if = "Option::is_none")]
    zip_patch: Option<bool>,
    #[serde(
        rename = "allowStarterDownload",
        skip_serializing_if = "Option::is_none"
    )]
    allow_starter_download: Option<bool>,
    #[serde(
        rename = "starterDownloadAfterUnlock",
        skip_serializing_if = "Option::is_none"
    )]
    starter_download_after_unlock: Option<bool>,
}

/// Minimal durable challenge snapshot needed to regenerate repository YAML.
/// Repository push-back reads this shape with bound raw SQL on the transaction
/// that owns the game + definition fences, avoiding nested pool acquisition.
pub(crate) struct ChallengePushSnapshot {
    pub(crate) runtime_profile: Option<String>,
    pub(crate) game_id: i32,
    pub(crate) title: String,
    pub(crate) content: String,
    pub(crate) category: crate::utils::enums::ChallengeCategory,
    pub(crate) challenge_type: crate::utils::enums::ChallengeType,
    pub(crate) hints: Option<serde_json::Value>,
    pub(crate) submission_limit: i32,
    pub(crate) container_image: Option<String>,
    pub(crate) memory_limit: Option<i32>,
    pub(crate) storage_limit: Option<i32>,
    pub(crate) cpu_count: Option<i32>,
    pub(crate) expose_port: Option<i32>,
    pub(crate) flag_template: Option<String>,
    pub(crate) enable_traffic_capture: bool,
    pub(crate) enable_shared_container: bool,
    pub(crate) disable_blood_bonus: bool,
    pub(crate) original_score: i32,
    pub(crate) min_score_rate: f64,
    pub(crate) difficulty: f64,
    pub(crate) score_curve: ScoreCurve,
    pub(crate) flag_solve_mode: crate::utils::enums::FlagSolveMode,
    pub(crate) network_mode: Option<NetworkMode>,
    pub(crate) variant_mode: ChallengeVariantMode,
    pub(crate) variant_generator_image: Option<String>,
    pub(crate) variant_generator_digest: Option<String>,
    pub(crate) variant_generator_build_context_subdir: Option<String>,
    pub(crate) solve_receipt_mode: SolveReceiptMode,
    pub(crate) receipt_verifier_identity: Option<String>,
    pub(crate) ad_checker_image: Option<String>,
    pub(crate) ad_allow_egress: bool,
    pub(crate) ad_allow_self_reset: bool,
    pub(crate) ad_ssh_requires_flag: bool,
    pub(crate) ad_allow_own_flag_for_ssh_unlock: bool,
    pub(crate) ad_self_hosted: bool,
}

impl From<&game_challenge::Model> for ChallengePushSnapshot {
    fn from(challenge: &game_challenge::Model) -> Self {
        Self {
            runtime_profile: challenge.runtime_profile.clone(),
            game_id: challenge.game_id,
            title: challenge.title.clone(),
            content: challenge.content.clone(),
            category: challenge.category,
            challenge_type: challenge.challenge_type,
            hints: challenge.hints.clone(),
            submission_limit: challenge.submission_limit,
            container_image: challenge.container_image.clone(),
            memory_limit: challenge.memory_limit,
            storage_limit: challenge.storage_limit,
            cpu_count: challenge.cpu_count,
            expose_port: challenge.expose_port,
            flag_template: challenge.flag_template.clone(),
            enable_traffic_capture: challenge.enable_traffic_capture,
            enable_shared_container: challenge.enable_shared_container,
            disable_blood_bonus: challenge.disable_blood_bonus,
            original_score: challenge.original_score,
            min_score_rate: challenge.min_score_rate,
            difficulty: challenge.difficulty,
            score_curve: challenge.score_curve,
            flag_solve_mode: challenge.flag_solve_mode,
            network_mode: challenge.network_mode,
            variant_mode: challenge.variant_mode,
            variant_generator_image: challenge.variant_generator_image.clone(),
            variant_generator_digest: challenge.variant_generator_digest.clone(),
            variant_generator_build_context_subdir: challenge
                .variant_generator_build_context_subdir
                .clone(),
            solve_receipt_mode: challenge.solve_receipt_mode,
            receipt_verifier_identity: challenge.receipt_verifier_identity.clone(),
            ad_checker_image: challenge.ad_checker_image.clone(),
            ad_allow_egress: challenge.ad_allow_egress,
            ad_allow_self_reset: challenge.ad_allow_self_reset,
            ad_ssh_requires_flag: challenge.ad_ssh_requires_flag,
            ad_allow_own_flag_for_ssh_unlock: challenge.ad_allow_own_flag_for_ssh_unlock,
            ad_self_hosted: challenge.ad_self_hosted,
        }
    }
}

/// Regenerate a `challenge.yml` string from a persisted [`game_challenge::Model`]
/// plus its flag literals — the inverse of
/// [`import_manifest`](super::import_manifest)'s field mapping, mirroring RSCTF
/// `ChallengeYamlSerializer.Serialize`.
///
/// Write Jeopardy scoring explicitly because sparse rescans preserve saved
/// values. Platform-managed state (build status/log, archive path)
/// is never written. An AUTO-BUILT image tag (`rsctf/<game>/…`, see the parent
/// module's `image_tag`) is omitted so the "build from ./src" intent
/// round-trips instead of freezing into a "pull this registry image" on re-sync.
/// The same rule applies to the immutable identity resolved from a conventional
/// `generator/Dockerfile`: it is platform build output, not authored YAML.
/// The importer's `Author: **X**\n\n` content prefix is reversed back into a
/// dedicated `author:` field.
pub fn serialize_challenge(ch: &game_challenge::Model, flag_texts: &[String]) -> AppResult<String> {
    serialize_challenge_inner(&ChallengePushSnapshot::from(ch), flag_texts, None, None)
}

/// Regenerate a manifest while retaining supported fields that are owned only
/// by repository source. The existing manifest is parsed before any overwrite;
/// malformed yaml therefore fails closed instead of silently dropping its
/// attachment `provide:` or authored A&D ZIP access settings.
pub(crate) fn serialize_challenge_snapshot_preserving_source(
    ch: &ChallengePushSnapshot,
    flag_texts: &[String],
    source_yaml: &str,
) -> AppResult<String> {
    if source_yaml.len() as u64 > super::manifest::MAX_MANIFEST_BYTES {
        return Err(AppError::bad_request(
            "Source manifest exceeds the 1 MiB limit",
        ));
    }
    let source = serde_norway::from_str::<super::ChallengeYaml>(source_yaml).map_err(|_| {
        AppError::bad_request(
            "The current challenge manifest is invalid. Run rsctf challenge check before push-back.",
        )
    })?;
    let yaml = serialize_challenge_inner(ch, flag_texts, source.provide, source.ad.as_ref())?;
    // Apply the import rules to the final combination of saved and authored fields.
    super::manifest::parse_challenge(&yaml)?;
    Ok(yaml)
}

fn serialize_challenge_inner(
    ch: &ChallengePushSnapshot,
    flag_texts: &[String],
    provide: Option<String>,
    source_ad: Option<&super::AdSection>,
) -> AppResult<String> {
    let (description, author) = strip_author_prefix(&ch.content);
    let hints = ch
        .hints
        .as_ref()
        .and_then(|v| serde_json::from_value::<Vec<String>>(v.clone()).ok())
        .filter(|l| !l.is_empty());

    let managed_generator = ch.variant_generator_build_context_subdir.as_deref()
        == Some(super::GENERATOR_CONTEXT_SUBDIR);
    let jeopardy = !ch.challenge_type.uses_ad_engine();
    let mut out = ChallengeYamlOut {
        name: Some(ch.title.clone()),
        author,
        description: Some(description),
        challenge_type: Some(format!("{:?}", ch.challenge_type)),
        category: Some(format!("{:?}", ch.category)),
        flag_template: ch
            .flag_template
            .clone()
            .filter(|template| !crate::utils::flag_policy::is_blank(template)),
        hints,
        flags: if flag_texts.is_empty() {
            None
        } else {
            Some(flag_texts.to_vec())
        },
        provide: provide
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty()),
        original_score: jeopardy.then_some(ch.original_score),
        min_score_rate: (jeopardy || ch.min_score_rate != DEFAULT_JEOPARDY_MIN_SCORE_RATE)
            .then_some(ch.min_score_rate),
        difficulty: (jeopardy || ch.difficulty != DEFAULT_JEOPARDY_DIFFICULTY)
            .then_some(ch.difficulty),
        score_curve: ch.score_curve,
        flag_solve_mode: ch.flag_solve_mode,
        submission_limit: (jeopardy || ch.submission_limit != DEFAULT_CHALLENGE_SUBMISSION_LIMIT)
            .then_some(ch.submission_limit),
        disable_blood_bonus: Some(ch.disable_blood_bonus),
        variant_mode: (ch.variant_mode != ChallengeVariantMode::Disabled)
            .then_some(ch.variant_mode),
        variant_generator_image: (!managed_generator)
            .then(|| ch.variant_generator_image.clone())
            .flatten(),
        variant_generator_digest: (!managed_generator)
            .then(|| ch.variant_generator_digest.clone())
            .flatten(),
        solve_receipt_mode: (ch.solve_receipt_mode != SolveReceiptMode::Disabled)
            .then_some(ch.solve_receipt_mode),
        receipt_verifier_identity: ch.receipt_verifier_identity.clone(),
        container: None,
        ad: None,
    };

    if ch.challenge_type.is_container() {
        out.container = Some(ContainerOut {
            runtime_profile: ch.runtime_profile.clone(),
            container_image: ch
                .container_image
                .clone()
                .filter(|s| !s.is_empty() && !is_auto_built_tag(s, ch.game_id)),
            memory_limit: ch.memory_limit,
            cpu_count: ch.cpu_count,
            storage_limit: ch.storage_limit,
            expose_port: ch.expose_port,
            enable_traffic_capture: ch.enable_traffic_capture.then_some(true),
            enable_shared_container: ch.enable_shared_container.then_some(true),
            network_mode: ch.network_mode.filter(|mode| *mode != NetworkMode::Open),
            flag_template: ch
                .flag_template
                .clone()
                .filter(|template| !crate::utils::flag_policy::is_blank(template)),
        });
    }

    if ch.challenge_type.uses_ad_engine() {
        if ch.ad_allow_own_flag_for_ssh_unlock
            && source_ad.is_some_and(|ad| {
                ad.zip_patch_requested() == Some(true)
                    || ad.allow_starter_download == Some(true)
                    || ad.starter_download_after_unlock == Some(true)
            })
        {
            return Err(AppError::bad_request(
                "Choose SSH in the repository before enabling own-flag unlock. Existing ZIP access settings cannot be overwritten.",
            ));
        }
        let zip_access = source_ad.filter(|_| {
            ch.challenge_type == crate::utils::enums::ChallengeType::AttackDefense
                && !ch.ad_self_hosted
        });
        let nested = ch.ad_allow_own_flag_for_ssh_unlock
            || source_ad.is_some_and(|ad| ad.ssh.is_some() || ad.zip.is_some());
        let zip = zip_access.and_then(|ad| ad.zip.clone());
        let ssh = (nested
            && zip.is_none()
            && ch.challenge_type == crate::utils::enums::ChallengeType::AttackDefense)
            .then_some(super::manifest::SshSettings {
                service_hosted_by: Some(if ch.ad_self_hosted {
                    super::manifest::ServiceHost::Team
                } else {
                    super::manifest::ServiceHost::Platform
                }),
                require_recent_flag_for_ssh_access: Some(ch.ad_ssh_requires_flag),
                allow_own_flag_for_ssh_unlock: ch.ad_allow_own_flag_for_ssh_unlock.then_some(true),
            });
        let zip_access = zip_access.filter(|_| !nested);
        let ad = AdOut {
            ssh,
            zip,
            checker_image: ch.ad_checker_image.clone().filter(|s| {
                !s.is_empty()
                    && !is_auto_built_tag(s, ch.game_id)
                    && !is_managed_checker_revision(s, ch.game_id)
            }),
            // Egress is deny-by-default; emit only the explicit opt-in.
            allow_egress: ch.ad_allow_egress.then_some(true),
            allow_self_reset: (!ch.ad_allow_self_reset).then_some(false),
            ssh_requires_flag: (ch.ad_ssh_requires_flag && !nested).then_some(true),
            self_hosted: (ch.ad_self_hosted && !nested).then_some(true),
            zip_patch: zip_access.and_then(super::AdSection::zip_patch_requested),
            allow_starter_download: zip_access.and_then(|ad| ad.allow_starter_download),
            starter_download_after_unlock: zip_access
                .and_then(|ad| ad.starter_download_after_unlock),
        };
        // Skip the block entirely when nothing differs from the defaults.
        if ad.ssh.is_some()
            || ad.zip.is_some()
            || ad.checker_image.is_some()
            || ad.allow_egress.is_some()
            || ad.allow_self_reset.is_some()
            || ad.ssh_requires_flag.is_some()
            || ad.self_hosted.is_some()
            || ad.zip_patch.is_some()
            || ad.allow_starter_download.is_some()
            || ad.starter_download_after_unlock.is_some()
        {
            out.ad = Some(ad);
        }
    }

    serde_norway::to_string(&out)
        .map_err(|e| AppError::internal(format!("git_sync: serialize challenge yaml: {e}")))
}

/// True for a platform AUTO-BUILT image tag (`rsctf/<game>/<slug>:latest`, minted by
/// the parent module's `image_tag` on import). Such a tag is not
/// authored source and must never be serialized back into the pushed yaml — doing
/// so would flip a "build me" challenge into a "pull this registry image" on the
/// next sync. (RSCTF's equivalent keys off `rsctf-auto/`; this port's convention
/// is `rsctf/`.)
fn is_auto_built_tag(image: &str, game_id: i32) -> bool {
    let prefix = format!("rsctf/{game_id}/");
    let Some(slug) = image
        .strip_prefix(&prefix)
        .and_then(|value| value.strip_suffix(":latest"))
    else {
        return false;
    };
    !slug.is_empty()
        && !slug.starts_with('-')
        && !slug.ends_with('-')
        && slug
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// Prepared process-checker directories are publication state, not authored
/// manifest input. Re-emitting an absolute shared-storage path as checkerImage
/// would make the next replica reject or try to reuse another revision.
fn is_managed_checker_revision(path: &str, game_id: i32) -> bool {
    let components: Vec<_> = std::path::Path::new(path)
        .components()
        .filter_map(|component| match component {
            std::path::Component::Normal(value) => value.to_str(),
            _ => None,
        })
        .collect();
    let Some(suffix) = components.get(components.len().saturating_sub(5)..) else {
        return false;
    };
    suffix.len() == 5
        && suffix[0] == "checkers"
        && suffix[1] == game_id.to_string()
        && !suffix[2].is_empty()
        && suffix[3] == "revisions"
        && suffix[4].len() == 32
        && suffix[4].bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Reverse [`import_manifest`](super::import_manifest)'s author folding: it
/// prepends `Author: **X**\n\n` to the content when the yaml named an author.
/// Split that back out so a re-export gets a clean `author:` field instead of
/// doubling the prefix. Only the exact shape the importer writes is matched
/// (conservative), matching RSCTF `ChallengeYamlSerializer.StripAuthorPrefix`.
fn strip_author_prefix(content: &str) -> (String, Option<String>) {
    const PREFIX: &str = "Author: **";
    if let Some(rest) = content.strip_prefix(PREFIX) {
        if let Some(end) = rest.find("**\n\n") {
            return (rest[end + 4..].to_string(), Some(rest[..end].to_string()));
        }
    }
    (content.to_string(), None)
}

/// Commit and push a single already-written file in the checkout at `dest` to its
/// upstream branch, using `token` for auth. Ports RSCTF
/// `GitRepoSyncService.CommitAndPushCoreAsync`.
///
/// `rel_path` is the file's path RELATIVE to the checkout root (what `git add` and
/// the commit record). `repo_url` is the plain `https://…` origin; the token is
/// embedded as Basic-auth userinfo (see [`GitCredentials::apply`]) only for the
/// push and scrubbed from any error text.
///
/// Behavior faithful to upstream: a per-repo commit identity is set (never global
/// config), only the explicit path is staged (no wholesale `git add .`), an empty
/// staged diff short-circuits to a no-op (no empty commits), and the push targets
/// the checkout's ACTUAL attached branch — a detached (tag/SHA) checkout is
/// refused with a clear error rather than creating a phantom branch. The caller
/// must have run [`sync_repo`](super::sync_repo) first so the checkout exists at
/// HEAD.
pub async fn push_file(
    dest: &Path,
    rel_path: &str,
    repo_url: &str,
    token: &str,
    message: &str,
) -> AppResult<()> {
    push_files(dest, &[rel_path.to_string()], repo_url, token, message).await
}

/// Stage a bounded compatible batch and publish it as one upstream commit.
/// Queue ownership and checkout serialization belong to the caller.
pub async fn push_files(
    dest: &Path,
    rel_paths: &[String],
    repo_url: &str,
    token: &str,
    message: &str,
) -> AppResult<()> {
    let repo_url = super::validate_binding_repo_url(repo_url)?;
    if rel_paths.is_empty() || rel_paths.len() > 16 {
        return Err(AppError::internal(
            "git_sync: push batch must contain between 1 and 16 paths",
        ));
    }
    if token.is_empty() {
        return Err(AppError::internal("git_sync: push requires an auth token"));
    }
    if !dest.join(".git").exists() {
        return Err(AppError::internal(format!(
            "git_sync: checkout {} not cloned yet; sync before push",
            dest.display()
        )));
    }

    // Per-repo commit identity — avoid mutating the container's global git config.
    super::run_git(dest, &["config", "user.name", "rsctf admin"]).await?;
    super::run_git(dest, &["config", "user.email", "noreply@rsctf.local"]).await?;
    // Authenticated URL for this one push (token embedded; scrubbed from errors).
    // Pass it directly instead of persisting the PAT in `.git/config`.
    let auth_url = GitCredentials::new(token.to_string()).apply(&repo_url);

    // Stage ONLY the explicit paths — never a wholesale add that could sweep up
    // build artifacts a prior import wrote. "--" protects option-like paths.
    let mut add = vec!["add", "--"];
    add.extend(rel_paths.iter().map(String::as_str));
    super::run_git(dest, &add).await?;

    // No-op detection: an "edit" that wrote back identical yaml stages nothing —
    // skip the commit+push so history doesn't accrue empty commits.
    let staged = super::run_git(dest, &["diff", "--cached", "--name-only"]).await?;
    if staged.trim().is_empty() {
        tracing::info!(dir = %dest.display(), "git_sync: push batch has no changes; skip push");
        return Ok(());
    }

    super::run_git(dest, &["commit", "-m", message]).await?;

    // Push to the checkout's actual branch. `sync_repo` checks out a branch ref
    // attached; a tag/SHA ref lands DETACHED — refuse it rather than push to a
    // phantom branch (mirrors RSCTF's detached-HEAD guard).
    let dest_ref = super::run_git(dest, &["rev-parse", "--abbrev-ref", "HEAD"]).await?;
    let dest_ref = dest_ref.trim();
    if dest_ref.is_empty() || dest_ref == "HEAD" {
        return Err(AppError::internal(
            "git_sync: cannot push a detached checkout (tag/SHA ref); pin the binding to a branch",
        ));
    }
    let refspec = format!("HEAD:refs/heads/{dest_ref}");
    super::git::run_git_network(dest, &auth_url, &["push", "--", &auth_url, &refspec]).await?;
    tracing::info!(dir = %dest.display(), files = rel_paths.len(), branch = %dest_ref, "git_sync: pushed file batch");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        is_auto_built_tag, is_managed_checker_revision, serialize_challenge,
        serialize_challenge_snapshot_preserving_source, ChallengePushSnapshot,
        DEFAULT_JEOPARDY_MIN_SCORE_RATE,
    };
    use crate::models::data::game_challenge;
    use crate::services::git_sync::ChallengeYaml;
    use crate::utils::enums::{
        ChallengeBuildStatus, ChallengeCategory, ChallengeReviewStatus, ChallengeType,
        ChallengeVariantMode, NetworkMode, ScoreCurve, SolveReceiptMode,
    };

    fn challenge(challenge_type: ChallengeType) -> game_challenge::Model {
        game_challenge::Model {
            id: 7,
            game_id: 42,
            title: "Example Service".to_string(),
            content: "Description".to_string(),
            category: ChallengeCategory::Pwn,
            challenge_type,
            hints: None,
            released_hint_count: 0,
            is_enabled: false,
            revision: 1,
            ad_control_revision: 1,
            deadline_utc: None,
            submission_limit: 0,
            accepted_count: 0,
            submission_count: 0,
            container_image: None,
            memory_limit: None,
            storage_limit: None,
            cpu_count: None,
            expose_port: None,
            workload_spec: None,
            runtime_profile: None,
            file_name: None,
            flag_template: None,
            review_status: ChallengeReviewStatus::Active,
            review_note: None,
            submitted_by_user_id: None,
            submitted_at_utc: None,
            reviewed_at_utc: None,
            original_archive_blob_path: None,
            build_context_subdir: None,
            build_status: ChallengeBuildStatus::None,
            build_image_digest: None,
            last_build_log: None,
            source_yaml_path: None,
            attachment_id: None,
            test_container_id: None,
            enable_traffic_capture: false,
            enable_shared_container: false,
            disable_blood_bonus: false,
            original_score: 1000,
            min_score_rate: DEFAULT_JEOPARDY_MIN_SCORE_RATE,
            difficulty: 5.0,
            score_curve: ScoreCurve::Standard,
            flag_solve_mode: crate::utils::enums::FlagSolveMode::Any,
            shared_container_id: None,
            network_mode: Some(NetworkMode::Open),
            variant_mode: crate::utils::enums::ChallengeVariantMode::Disabled,
            variant_generator_image: None,
            variant_generator_digest: None,
            variant_generator_build_context_subdir: None,
            variant_generator_build_status: ChallengeBuildStatus::None,
            variant_generator_last_build_log: None,
            solve_receipt_mode: crate::utils::enums::SolveReceiptMode::Disabled,
            receipt_verifier_identity: None,
            ad_checker_image: None,
            ad_allow_egress: false,
            ad_allow_self_reset: true,
            ad_ssh_requires_flag: false,
            ad_allow_own_flag_for_ssh_unlock: false,
            ad_self_hosted: false,
            ad_scoring_weight: 1.0,
        }
    }

    fn parse(serialized: &str) -> ChallengeYaml {
        serde_norway::from_str(serialized).expect("serialized challenge must parse")
    }

    #[test]
    fn recognizes_only_exact_managed_image_tag_shape_for_the_game() {
        assert!(is_auto_built_tag("rsctf/42/example-service:latest", 42));
        assert!(is_auto_built_tag(
            "rsctf/42/example-service-checker:latest",
            42
        ));
        for authored in [
            "rsctf/41/example-service:latest",
            "rsctf/42/example-service:v2",
            "rsctf/42/nested/example-service:latest",
            "ghcr.io/acme/rsctf/example-service:latest",
            "registry.example/acme/rsctf/example-service@sha256:0123",
        ] {
            assert!(
                !is_auto_built_tag(authored, 42),
                "authored image was mistaken for a managed tag: {authored}"
            );
        }
    }

    #[test]
    fn source_round_trip_preserves_provide_egress_and_authored_image() {
        let mut challenge = challenge(ChallengeType::AttackDefense);
        challenge.container_image =
            Some("ghcr.io/acme/rsctf/example-service@sha256:0123".to_string());
        challenge.ad_allow_egress = true;

        let yaml = serialize_challenge_snapshot_preserving_source(
            &ChallengePushSnapshot::from(&challenge),
            &[],
            "name: old\nprovide: dist/handout.zip\n",
        )
        .unwrap();
        let parsed = parse(&yaml);
        assert_eq!(parsed.provide.as_deref(), Some("dist/handout.zip"));
        let container = parsed.container.expect("container block");
        assert_eq!(
            container.container_image.as_deref(),
            challenge.container_image.as_deref()
        );
        assert_eq!(container.network_mode, None);
        assert_eq!(
            parsed.ad.expect("ad block").allow_egress,
            Some(true),
            "allowEgress=true must survive a push and subsequent parse"
        );
    }

    #[test]
    fn isolated_network_round_trips_only_for_supported_types() {
        let mut snapshot = ChallengePushSnapshot::from(&challenge(ChallengeType::StaticContainer));
        snapshot.network_mode = Some(NetworkMode::Isolated);
        let render = |ch: &ChallengePushSnapshot| {
            serialize_challenge_snapshot_preserving_source(ch, &[], "name: Example")
        };
        let container = parse(&render(&snapshot).unwrap()).container.unwrap();
        assert_eq!(container.network_mode, Some(NetworkMode::Isolated));
        snapshot.challenge_type = ChallengeType::AttackDefense;
        assert!(render(&snapshot).is_err());
    }

    #[test]
    fn push_back_refuses_to_discard_unknown_settings() {
        let challenge = challenge(ChallengeType::StaticAttachment);
        let error = serialize_challenge_snapshot_preserving_source(
            &ChallengePushSnapshot::from(&challenge),
            &[],
            "name: Example\nmisspelled: private-example\n",
        )
        .unwrap_err();
        assert!(!error.to_string().contains("private-example"));
    }

    #[test]
    fn nested_modes_round_trip_with_shared_settings() {
        let mut challenge = challenge(ChallengeType::AttackDefense);
        challenge.ad_allow_egress = true;
        for (source, mode) in [
            ("zip: {starterZipDownloadAccess: afterPatchUnlock, shareDeployedZips: false, patchPolicy: {editableDirectory: contracts, protectedFiles: [contracts/Setup.sol], preserveExecutablePermissions: true}}", "zip"),
            ("ssh: {serviceHostedBy: platform, requireRecentFlagForSshAccess: false}", "ssh"),
        ] {
            let source = format!("name: example\nad:\n  {source}\n");
            let yaml = serialize_challenge_snapshot_preserving_source(&ChallengePushSnapshot::from(&challenge), &[], &source).unwrap();
            let expected: serde_norway::Value = serde_norway::from_str(&source).unwrap();
            let output: serde_norway::Value = serde_norway::from_str(&yaml).unwrap();
            assert_eq!(output["ad"][mode], expected["ad"][mode]);
            assert_eq!(parse(&yaml).ad.unwrap().allow_egress, Some(true));
        }
    }

    #[test]
    fn own_flag_opt_in_survives_ssh_pushback_and_defaults_off() {
        let mut challenge = challenge(ChallengeType::AttackDefense);
        challenge.ad_ssh_requires_flag = true;
        challenge.ad_allow_own_flag_for_ssh_unlock = true;
        for incompatible in ["zip: {}", "allowStarterDownload: true"] {
            let source = format!("name: example\nad:\n  {incompatible}\n");
            assert!(serialize_challenge_snapshot_preserving_source(
                &ChallengePushSnapshot::from(&challenge),
                &[],
                &source,
            )
            .is_err());
        }
        for source in [
            "name: example\nad:\n  sshRequiresFlag: true\n",
            "name: example\nad:\n  ssh: {serviceHostedBy: platform}\n",
        ] {
            let yaml = serialize_challenge_snapshot_preserving_source(
                &ChallengePushSnapshot::from(&challenge),
                &[],
                source,
            )
            .unwrap();
            let ad = parse(&yaml).ad.unwrap();
            assert_eq!(ad.ssh_requires_flag, Some(true));
            assert_eq!(ad.ssh.unwrap().allow_own_flag_for_ssh_unlock, Some(true));
            let mut disabled = ChallengePushSnapshot::from(&challenge);
            disabled.ad_allow_own_flag_for_ssh_unlock = false;
            let off =
                serialize_challenge_snapshot_preserving_source(&disabled, &[], &yaml).unwrap();
            assert_eq!(
                parse(&off)
                    .ad
                    .unwrap()
                    .ssh
                    .unwrap()
                    .allow_own_flag_for_ssh_unlock,
                None
            );
        }
    }

    #[test]
    fn source_round_trip_preserves_zip_access_for_hosted_ad_only() {
        let mut challenge = challenge(ChallengeType::AttackDefense);
        let source = "name: original\nad:\n  zipPatch: true\n  allowStarterDownload: false\n  starterDownloadAfterUnlock: true\n";
        let yaml = serialize_challenge_snapshot_preserving_source(
            &ChallengePushSnapshot::from(&challenge),
            &[],
            source,
        )
        .unwrap();
        let ad = parse(&yaml).ad.unwrap();
        assert_eq!(ad.zip_patch, Some(true));
        assert_eq!(ad.allow_starter_download, Some(false));
        assert_eq!(ad.starter_download_after_unlock, Some(true));
        challenge.ad_self_hosted = true;
        let yaml = serialize_challenge_snapshot_preserving_source(
            &ChallengePushSnapshot::from(&challenge),
            &[],
            source,
        )
        .unwrap();
        let ad = parse(&yaml).ad.unwrap();
        assert!(ad.zip_patch.is_none() && ad.allow_starter_download.is_none());
        assert!(ad.starter_download_after_unlock.is_none());
    }

    #[test]
    fn default_egress_and_network_mode_remain_sparse_and_managed_image_is_omitted() {
        let mut challenge = challenge(ChallengeType::AttackDefense);
        challenge.container_image = Some("rsctf/42/example-service:latest".to_string());

        let parsed = parse(&serialize_challenge(&challenge, &[]).unwrap());
        let container = parsed.container.expect("container block");
        assert_eq!(container.container_image, None);
        assert_eq!(container.network_mode, None);
        assert_eq!(parsed.min_score_rate, None);
        assert!(parsed.ad.is_none());
    }

    #[test]
    fn jeopardy_grading_round_trips_explicit_resets_and_enabled_bonuses() {
        let mut row = challenge(ChallengeType::StaticAttachment);
        for score in [0, 750, 1000] {
            row.original_score = score;
            let yaml = serialize_challenge(&row, &[]).unwrap();
            let parsed = parse(&yaml);
            assert_eq!(parsed.original_score, Some(score));
            assert_eq!(parsed.disable_blood_bonus, Some(false));
            assert_eq!(parsed.submission_limit, Some(0));
            assert_eq!(parsed.difficulty, Some(5.0));
            assert_eq!(parsed.min_score_rate, Some(DEFAULT_JEOPARDY_MIN_SCORE_RATE));
        }
    }

    #[test]
    fn authored_non_default_minimum_score_rate_is_preserved() {
        let mut challenge = challenge(ChallengeType::StaticAttachment);
        challenge.min_score_rate = 0.25;

        let parsed = parse(&serialize_challenge(&challenge, &[]).unwrap());
        assert_eq!(parsed.min_score_rate, Some(0.25));
    }

    #[test]
    fn every_score_curve_round_trips_explicitly_including_standard() {
        for curve in [
            ScoreCurve::Standard,
            ScoreCurve::Linear,
            ScoreCurve::Logarithmic,
        ] {
            let mut challenge = challenge(ChallengeType::StaticAttachment);
            challenge.score_curve = curve;
            let yaml = serialize_challenge(&challenge, &[]).unwrap();
            assert!(yaml.contains(&format!("scoreCurve: {curve:?}")));
            assert_eq!(parse(&yaml).score_curve, Some(curve));
        }
    }

    #[test]
    fn flag_solve_mode_round_trips_with_the_manifest_key() {
        for mode in [
            crate::utils::enums::FlagSolveMode::Any,
            crate::utils::enums::FlagSolveMode::Required,
        ] {
            let mut challenge = challenge(ChallengeType::StaticAttachment);
            challenge.flag_solve_mode = mode;
            let yaml = serialize_challenge(&challenge, &[]).unwrap();
            assert!(yaml.contains(&format!("flagSolveMode: {mode:?}")));
            assert_eq!(parse(&yaml).flag_solve_mode, Some(mode));
        }
    }

    #[test]
    fn runtime_profile_yaml_preserves_omission_and_explicit_default() {
        let sparse = parse("container: {}\n");
        assert_eq!(sparse.container.unwrap().runtime_profile, None);
        let mut challenge = challenge(ChallengeType::DynamicContainer);
        for selection in [None, Some("microvm".to_string())] {
            challenge.runtime_profile = selection.clone();
            let yaml = serialize_challenge(&challenge, &[]).unwrap();
            assert_eq!(
                parse(&yaml).container.unwrap().runtime_profile,
                Some(selection)
            );
        }
        assert!(
            serde_norway::from_str::<super::super::manifest::ChallengeYaml>(
                "container:\n  runtimeProfile: [docker]\n"
            )
            .is_err()
        );
    }

    #[test]
    fn malformed_source_fails_closed_before_provide_can_be_lost() {
        let challenge = challenge(ChallengeType::StaticAttachment);
        assert!(serialize_challenge_snapshot_preserving_source(
            &ChallengePushSnapshot::from(&challenge),
            &[],
            "provide: [",
        )
        .unwrap_err()
        .to_string()
        .contains("current challenge manifest is invalid"));
    }

    #[test]
    fn provenance_policy_round_trips_through_push_back() {
        let mut challenge = challenge(ChallengeType::StaticAttachment);
        let digest = format!("sha256:{}", "a".repeat(64));
        challenge.variant_mode = ChallengeVariantMode::PerParticipation;
        challenge.variant_generator_image =
            Some(format!("ghcr.io/example/provenance-generator@{digest}"));
        challenge.variant_generator_digest = Some(digest.clone());
        challenge.solve_receipt_mode = SolveReceiptMode::Required;
        challenge.receipt_verifier_identity = Some("example-verifier-v1".to_string());

        let parsed = parse(&serialize_challenge(&challenge, &[]).unwrap());
        assert_eq!(
            parsed.variant_mode,
            Some(ChallengeVariantMode::PerParticipation)
        );
        assert_eq!(
            parsed.variant_generator_image,
            challenge.variant_generator_image
        );
        assert_eq!(parsed.variant_generator_digest, Some(digest));
        assert_eq!(parsed.solve_receipt_mode, Some(SolveReceiptMode::Required));
        assert_eq!(
            parsed.receipt_verifier_identity.as_deref(),
            Some("example-verifier-v1")
        );
    }

    #[test]
    fn auto_built_generator_identity_is_not_written_back_to_yaml() {
        let mut challenge = challenge(ChallengeType::StaticAttachment);
        let digest = format!("sha256:{}", "b".repeat(64));
        challenge.variant_mode = ChallengeVariantMode::PerParticipation;
        challenge.variant_generator_image = Some(digest.clone());
        challenge.variant_generator_digest = Some(digest);
        challenge.variant_generator_build_context_subdir = Some("generator".to_string());
        challenge.variant_generator_build_status = ChallengeBuildStatus::Success;

        let parsed = parse(&serialize_challenge(&challenge, &[]).unwrap());
        assert_eq!(
            parsed.variant_mode,
            Some(ChallengeVariantMode::PerParticipation)
        );
        assert_eq!(parsed.variant_generator_image, None);
        assert_eq!(parsed.variant_generator_digest, None);
    }

    #[test]
    fn recognizes_only_managed_checker_revision_suffixes() {
        let revision = "0123456789abcdef0123456789abcdef";
        assert!(is_managed_checker_revision(
            &format!("/shared/checkers/42/service/revisions/{revision}"),
            42
        ));
        assert!(!is_managed_checker_revision(
            &format!("/shared/checkers/41/service/revisions/{revision}"),
            42
        ));
        assert!(!is_managed_checker_revision(
            "/shared/checkers/42/service/current",
            42
        ));
    }
}
