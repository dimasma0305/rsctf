//! Repository event and challenge manifest wire models.

use std::path::Path;

use chrono::{DateTime, Utc};
use serde::Deserialize;

use crate::utils::enums::{ChallengeVariantMode, NetworkMode, ScoreCurve, SolveReceiptMode};
use crate::utils::error::{AppError, AppResult};

mod document;
mod fields;
#[cfg(test)]
mod tests;
pub(crate) use document::read_manifest;
pub(super) use document::{ChallengeDiagnostics, MAX_MANIFEST_BYTES};

/// In-memory shape of one `.gzevent` event manifest, mirroring RSCTF
/// `Models/Request/Edit/GzEventModel`. A title is required at validation.
/// Other settings seed a new game only and never overwrite operator edits.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, remote = "Self")]
pub struct GzEventModel {
    pub title: Option<String>,
    pub start: Option<DateTime<Utc>>,
    pub end: Option<DateTime<Utc>>,
    pub poster: Option<String>,
    pub hidden: Option<bool>,
    pub summary: Option<String>,
    pub content: Option<String>,
    pub accept_without_review: Option<bool>,
    pub invite_code: Option<String>,
    pub organizations: Option<Vec<String>>,
    pub team_member_count_limit: Option<i32>,
    pub container_count_limit: Option<i32>,
    pub practice_mode: Option<bool>,
    pub writeup_required: Option<bool>,
    pub writeup_deadline: Option<DateTime<Utc>>,
    pub writeup_note: Option<String>,
    pub blood_bonus: Option<i64>,
    pub overall_weights: Option<crate::models::data::OverallWeights>,
    pub ad: Option<GzEventAd>,
}

/// The `ad:` section of a `.gzevent` -- event-wide Attack & Defense knobs, each
/// optional and applied onto the Game only when named (mirrors `AdEventSection`).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GzEventAd {
    pub tick_seconds: Option<i32>,
    pub flag_lifetime_ticks: Option<i32>,
    pub warmup_seconds: Option<i32>,
    pub reset_cooldown_minutes: Option<i32>,
    pub allow_snapshot_download: Option<bool>,
    pub snapshot_retention_days: Option<i32>,
    pub getflag_window_fraction: Option<f64>,
    pub min_grace_period_seconds: Option<i32>,
}

/// A binding must reject malformed event settings even for an existing event.
pub async fn parse_event_manifest(path: &Path) -> AppResult<GzEventModel> {
    let raw = read_manifest(path).await?;
    let model: GzEventModel = serde_norway::from_str(&raw).map_err(|_| {
        AppError::bad_request("Invalid .gzevent. Run rsctf challenge check for details.")
    })?;
    super::validation::validate_event(&model)?;
    Ok(model)
}

pub(super) async fn read_challenge(
    path: &Path,
) -> AppResult<(ChallengeYaml, crate::utils::enums::ChallengeType)> {
    let raw = read_manifest(path).await?;
    parse_challenge(&raw)
}

pub(super) fn parse_challenge(
    raw: &str,
) -> AppResult<(ChallengeYaml, crate::utils::enums::ChallengeType)> {
    if raw.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(AppError::bad_request(
            "YAML manifest exceeds the 1 MiB limit",
        ));
    }
    // Parser errors can quote private flag or hint values. Only the local CLI
    // prints the detailed YAML diagnostic.
    let model: ChallengeYaml = serde_norway::from_str(raw).map_err(|_| {
        AppError::bad_request("Invalid challenge YAML. Run rsctf challenge check for details.")
    })?;
    let kind = model.validate_fields()?;
    Ok((model, kind))
}

/// In-memory shape of one `challenge.yml` / `challenge.yaml` file, mirroring
/// RSCTF `Models/Request/Edit/ChallengeYamlModel` -- the subset of the gzcli
/// template schema that maps onto a `GameChallenge`.
///
/// Sparse updates preserve omission semantics. Only declared aliases are valid.
#[derive(Debug, Default, Deserialize)]
#[serde(remote = "Self")]
pub struct ChallengeYaml {
    pub name: Option<String>,
    pub author: Option<String>,
    pub description: Option<String>,
    /// One of `StaticAttachment`, `StaticContainer`, `DynamicAttachment`,
    /// `DynamicContainer`, `AttackDefense`, `KingOfTheHill` (case-insensitive).
    #[serde(rename = "type")]
    pub challenge_type: Option<String>,
    pub category: Option<String>,
    #[serde(rename = "originalScore", alias = "score")]
    pub original_score: Option<i32>,
    #[serde(rename = "minScoreRate")]
    pub min_score_rate: Option<f64>,
    pub difficulty: Option<f64>,
    /// Omission preserves an existing selection; new challenges use Standard.
    #[serde(rename = "scoreCurve", alias = "ScoreCurve")]
    pub score_curve: Option<ScoreCurve>,
    #[serde(rename = "flagSolveMode", alias = "FlagSolveMode")]
    pub flag_solve_mode: Option<crate::utils::enums::FlagSolveMode>,
    /// When true the challenge opts out of sync entirely -- never created.
    pub ignore: Option<bool>,
    pub hints: Option<Vec<String>>,
    pub flags: Option<Vec<String>>,
    #[serde(rename = "flagTemplate")]
    pub flag_template: Option<String>,
    /// Attachment source (RSCTF `provide`): a file OR directory path relative to
    /// the challenge dir. When absent, the TCP1P `dist/` convention is used.
    pub provide: Option<String>,
    #[serde(rename = "disableBloodBonus")]
    pub disable_blood_bonus: Option<bool>,
    #[serde(rename = "submissionLimit")]
    pub submission_limit: Option<i32>,
    #[serde(rename = "variantMode")]
    pub variant_mode: Option<ChallengeVariantMode>,
    #[serde(rename = "variantGeneratorImage")]
    pub variant_generator_image: Option<String>,
    #[serde(rename = "variantGeneratorDigest")]
    pub variant_generator_digest: Option<String>,
    #[serde(rename = "solveReceiptMode")]
    pub solve_receipt_mode: Option<SolveReceiptMode>,
    #[serde(rename = "receiptVerifierIdentity")]
    pub receipt_verifier_identity: Option<String>,
    pub container: Option<ContainerSection>,
    /// Attack-&-Defense / King-of-the-Hill block -- only consulted when the
    /// challenge type uses the A&D engine.
    pub ad: Option<AdSection>,
}

/// Container knobs (`container:` block). Present on any container-typed
/// challenge; the image + ports also feed the A&D service container.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContainerSection {
    /// Omission preserves the current profile; null restores deployment default.
    #[serde(
        rename = "runtimeProfile",
        default,
        deserialize_with = "runtime_profile_value"
    )]
    pub runtime_profile: Option<Option<String>>,
    #[serde(rename = "containerImage")]
    pub container_image: Option<String>,
    #[serde(rename = "flagTemplate")]
    pub flag_template: Option<String>,
    #[serde(rename = "memoryLimit")]
    pub memory_limit: Option<i32>,
    #[serde(rename = "cpuCount")]
    pub cpu_count: Option<i32>,
    #[serde(rename = "storageLimit")]
    pub storage_limit: Option<i32>,
    #[serde(rename = "exposePort")]
    pub expose_port: Option<i32>,
    #[serde(rename = "enableTrafficCapture")]
    pub enable_traffic_capture: Option<bool>,
    #[serde(rename = "enableSharedContainer")]
    pub enable_shared_container: Option<bool>,
    #[serde(rename = "networkMode")]
    pub network_mode: Option<NetworkMode>,
}

/// A&D-specific per-challenge knobs (`ad:` block). Only the A&D-specific fields
/// live here; the service image + ports come from the shared `container:` block.
#[derive(Debug, Default, Deserialize)]
#[serde(remote = "Self", deny_unknown_fields)]
pub struct AdSection {
    pub(super) ssh: Option<SshSettings>,
    pub(super) zip: Option<ZipSettings>,
    #[serde(rename = "checkerImage")]
    pub checker_image: Option<String>,
    #[serde(rename = "allowEgress")]
    pub allow_egress: Option<bool>,
    #[serde(rename = "allowSelfReset")]
    pub allow_self_reset: Option<bool>,
    #[serde(rename = "sshRequiresFlag")]
    pub ssh_requires_flag: Option<bool>,
    #[serde(rename = "selfHosted")]
    pub self_hosted: Option<bool>,
    #[serde(rename = "zipPatch")]
    pub zip_patch: Option<bool>,
    #[serde(rename = "allowStarterDownload")]
    pub allow_starter_download: Option<bool>,
    #[serde(rename = "starterDownloadAfterUnlock")]
    pub starter_download_after_unlock: Option<bool>,
    #[serde(rename = "starterZip")]
    pub(super) legacy_starter_zip: Option<String>,
}

#[derive(Debug, Clone, Copy, serde::Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum ServiceHost {
    Team,
    Platform,
}

#[derive(Debug, serde::Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct SshSettings {
    pub service_hosted_by: Option<ServiceHost>,
    pub require_recent_flag_for_ssh_access: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_own_flag_for_ssh_unlock: Option<bool>,
}

#[derive(Debug, Clone, Copy, Default, serde::Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum StarterZipDownloadAccess {
    #[default]
    Disabled,
    AfterPatchUnlock,
    Always,
}

#[derive(Debug, Clone, serde::Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct ZipSettings {
    /// Organizer-owned offline recipe. Never read from a team's revision.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build_dockerfile: Option<String>,
    #[serde(default)]
    pub starter_zip_download_access: StarterZipDownloadAccess,
    /// An omitted value preserves the organizer's choice (default true on creation).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub share_deployed_zips: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patch_policy: Option<PatchPolicy>,
}

#[derive(Debug, Clone, serde::Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct PatchPolicy {
    pub editable_directory: String,
    #[serde(default)]
    pub protected_files: Vec<String>,
    #[serde(default)]
    pub preserve_executable_permissions: bool,
}

impl<'de> Deserialize<'de> for AdSection {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut ad = Self::deserialize(deserializer)?;
        if let Some(recipe) = ad
            .zip
            .as_ref()
            .and_then(|zip| zip.build_dockerfile.as_deref())
        {
            crate::services::ad::patches::builds::validate_recipe(recipe.as_bytes())
                .map_err(|_|serde::de::Error::custom("ad.zip.buildDockerfile must use only rsctf-starter, scratch, or prior build stages"))?;
        }
        if ad.ssh.is_some() || ad.zip.is_some() {
            if ad.ssh.is_some() && ad.zip.is_some() {
                return Err(serde::de::Error::custom(
                    "choose exactly one of ad.ssh and ad.zip",
                ));
            }
            if ad.configures_zip_access()
                || ad.legacy_starter_zip.is_some()
                || ad.self_hosted.is_some()
                || ad.ssh_requires_flag.is_some()
            {
                return Err(serde::de::Error::custom(
                    "nested patch mode conflicts with flat A&D patch settings",
                ));
            }
            ad.zip_patch = Some(ad.zip.is_some());
            let access = ad
                .zip
                .as_ref()
                .map(|zip| zip.starter_zip_download_access)
                .unwrap_or_default();
            ad.allow_starter_download = Some(matches!(access, StarterZipDownloadAccess::Always));
            ad.starter_download_after_unlock =
                Some(matches!(access, StarterZipDownloadAccess::AfterPatchUnlock));
            if let Some(ssh) = &ad.ssh {
                ad.self_hosted = Some(matches!(ssh.service_hosted_by, Some(ServiceHost::Team)));
                ad.ssh_requires_flag = ssh.require_recent_flag_for_ssh_access;
                if ssh.allow_own_flag_for_ssh_unlock == Some(true)
                    && (ad.self_hosted == Some(true) || ad.ssh_requires_flag != Some(true))
                {
                    return Err(serde::de::Error::custom(
                        "allowOwnFlagForSshUnlock requires platform hosting and requireRecentFlagForSshAccess: true",
                    ));
                }
            }
        }
        Ok(ad)
    }
}

impl AdSection {
    pub(super) fn zip_patch_requested(&self) -> Option<bool> {
        // Read existing source-based manifests without making the old field
        // an archive selector or letting it grant download permission.
        self.zip_patch
            .or_else(|| (self.legacy_starter_zip.as_deref() == Some("src")).then_some(true))
    }

    pub(super) fn configures_zip_access(&self) -> bool {
        self.zip_patch_requested().is_some()
            || self.allow_starter_download.is_some()
            || self.starter_download_after_unlock.is_some()
    }
}

fn runtime_profile_value<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(deserializer).map(Some)
}
