//! Offline repository preflight shared by the CLI and repository importer.

#[path = "checkout_validation.rs"]
mod checkout;
pub(super) use checkout::validate_checkout_manifests;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use chrono::{Duration, Utc};
use serde::de::DeserializeOwned;

use super::build_matrix::{collect_container_builds, RepositoryContainerBuild};
use super::checker::{checker_source_dir, validate_checker_source};
use super::manifest::ChallengeDiagnostics;
use super::package::find_dockerfile_context;
use super::{ChallengeYaml, GzEventModel};
use crate::services::game_config::GameConfiguration;
use crate::utils::enums::{ChallengeType, ChallengeVariantMode, SolveReceiptMode};
use crate::utils::error::{AppError, AppResult};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum RepositoryDiagnosticLevel {
    Error,
    Warning,
}

impl RepositoryDiagnosticLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RepositoryDiagnostic {
    pub level: RepositoryDiagnosticLevel,
    pub path: PathBuf,
    pub message: String,
}

#[derive(Debug, Default)]
pub struct RepositoryValidationReport {
    pub event_count: usize,
    pub challenge_count: usize,
    pub container_builds: Vec<RepositoryContainerBuild>,
    pub diagnostics: Vec<RepositoryDiagnostic>,
}

impl RepositoryValidationReport {
    pub fn error_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.level == RepositoryDiagnosticLevel::Error)
            .count()
    }

    pub fn warning_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.level == RepositoryDiagnosticLevel::Warning)
            .count()
    }

    pub fn is_valid(&self) -> bool {
        self.error_count() == 0
    }

    fn push(
        &mut self,
        level: RepositoryDiagnosticLevel,
        root: &Path,
        path: &Path,
        message: impl Into<String>,
    ) {
        self.diagnostics.push(RepositoryDiagnostic {
            level,
            path: path
                .strip_prefix(root)
                .ok()
                .filter(|relative| !relative.as_os_str().is_empty())
                .unwrap_or(path)
                .to_path_buf(),
            message: message.into(),
        });
    }

    fn error(&mut self, root: &Path, path: &Path, message: impl Into<String>) {
        self.push(RepositoryDiagnosticLevel::Error, root, path, message);
    }

    fn warning(&mut self, root: &Path, path: &Path, message: impl Into<String>) {
        self.push(RepositoryDiagnosticLevel::Warning, root, path, message);
    }

    fn sort(&mut self) {
        self.diagnostics.sort_by(|left, right| {
            left.path
                .cmp(&right.path)
                .then(left.level.cmp(&right.level))
                .then(left.message.cmp(&right.message))
        });
    }
}

fn event_configuration(model: &GzEventModel) -> GameConfiguration {
    let now = Utc::now();
    let ad = model.ad.as_ref();
    GameConfiguration {
        start_time_utc: model.start.unwrap_or(now + Duration::days(1)),
        end_time_utc: model.end.unwrap_or(now + Duration::days(30)),
        freeze_time_utc: None,
        team_member_count_limit: model
            .team_member_count_limit
            .unwrap_or_else(crate::services::game_config::default_team_member_count_limit),
        container_count_limit: model.container_count_limit.unwrap_or(3),
        ad_warmup_seconds: ad.and_then(|section| section.warmup_seconds),
        ad_snapshot_retention_days: ad.and_then(|section| section.snapshot_retention_days),
        ad_tick_seconds: ad.and_then(|section| section.tick_seconds),
        ad_flag_lifetime_ticks: ad.and_then(|section| section.flag_lifetime_ticks),
        ad_reset_cooldown_minutes: ad.and_then(|section| section.reset_cooldown_minutes),
        ad_getflag_window_fraction: ad.and_then(|section| section.getflag_window_fraction),
        ad_min_grace_period_seconds: ad.and_then(|section| section.min_grace_period_seconds),
        ad_epoch_ticks: 8,
        koth_epoch_ticks: 12,
        koth_cycle_ticks: 3,
        koth_champion_cooldown_ticks: 1,
        koth_claim_confirmation_ticks: 2,
    }
}

pub(super) fn validate_event(model: &GzEventModel) -> AppResult<()> {
    if model
        .title
        .as_deref()
        .is_none_or(|title| title.trim().is_empty())
    {
        return Err(AppError::bad_request(".gzevent missing non-empty title"));
    }
    event_configuration(model).validate()
}

async fn parse_yaml<T: DeserializeOwned>(
    root: &Path,
    path: &Path,
    kind: &str,
    report: &mut RepositoryValidationReport,
) -> Option<T> {
    let raw = match super::manifest::read_manifest(path).await {
        Ok(bytes) => bytes,
        Err(error) => {
            report.error(root, path, format!("invalid {kind}: {error}"));
            return None;
        }
    };
    match serde_norway::from_str(&raw) {
        Ok(model) => Some(model),
        Err(error) => {
            report.error(root, path, format!("invalid {kind}: {error}"));
            None
        }
    }
}

async fn validate_attachment(
    root: &Path,
    manifest: &Path,
    model: &ChallengeYaml,
    challenge_type: ChallengeType,
    report: &mut RepositoryValidationReport,
) {
    let package = manifest.parent().unwrap_or(root);
    let authored = model
        .provide
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if let Some(value) = authored {
        let canonical_package = match tokio::fs::canonicalize(package).await {
            Ok(path) => path,
            Err(error) => {
                report.error(
                    root,
                    manifest,
                    format!("cannot resolve challenge package: {error}"),
                );
                return;
            }
        };
        let target = match tokio::fs::canonicalize(package.join(value)).await {
            Ok(path) => path,
            Err(error) => {
                report.error(
                    root,
                    manifest,
                    format!("provide target {value:?} is unavailable: {error}"),
                );
                return;
            }
        };
        if target == canonical_package || !target.starts_with(&canonical_package) {
            report.error(
                root,
                manifest,
                format!("provide target {value:?} must remain within the challenge package"),
            );
            return;
        }
        let metadata = match tokio::fs::symlink_metadata(&target).await {
            Ok(metadata) => metadata,
            Err(error) => {
                report.error(
                    root,
                    manifest,
                    format!("provide target {value:?} is unavailable: {error}"),
                );
                return;
            }
        };
        if metadata.file_type().is_symlink() || !(metadata.is_file() || metadata.is_dir()) {
            report.error(
                root,
                manifest,
                format!("provide target {value:?} must be a regular file or directory"),
            );
        }
    } else if challenge_type == ChallengeType::DynamicAttachment && !package.join("dist").is_dir() {
        report.warning(
            root,
            manifest,
            "attachment challenge has neither provide nor a dist directory",
        );
    }
}

fn valid_generator_digest(value: &str) -> bool {
    value.len() == 71
        && value.starts_with("sha256:")
        && value[7..]
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn validate_provenance(
    root: &Path,
    manifest: &Path,
    model: &ChallengeYaml,
    challenge_type: ChallengeType,
    report: &mut RepositoryValidationReport,
) {
    let package = manifest.parent().unwrap_or(root);
    let generator = package.join("generator").join("Dockerfile");
    let has_local_generator = std::fs::symlink_metadata(generator.parent().unwrap_or(package))
        .is_ok_and(|metadata| metadata.file_type().is_dir())
        && std::fs::symlink_metadata(&generator)
            .is_ok_and(|metadata| metadata.file_type().is_file());
    let has_provenance = model.variant_mode.is_some()
        || model.variant_generator_image.is_some()
        || model.variant_generator_digest.is_some()
        || model.solve_receipt_mode.is_some()
        || model.receipt_verifier_identity.is_some()
        || has_local_generator;
    if challenge_type.uses_ad_engine() && has_provenance {
        report.error(
            root,
            manifest,
            "challenge variants and solve receipts apply only to Jeopardy challenges",
        );
        return;
    }

    match (
        model.variant_generator_image.as_deref(),
        model.variant_generator_digest.as_deref(),
    ) {
        (None, None) => {}
        (Some(image), Some(digest))
            if !image.trim().is_empty()
                && valid_generator_digest(digest)
                && image
                    .strip_suffix(digest)
                    .is_some_and(|prefix| prefix.ends_with('@')) => {}
        _ => report.error(
            root,
            manifest,
            "variantGeneratorImage and variantGeneratorDigest must be one matching immutable image@sha256 pair",
        ),
    }

    if model.variant_mode == Some(ChallengeVariantMode::PerParticipation)
        && !has_local_generator
        && (model.variant_generator_image.is_none() || model.variant_generator_digest.is_none())
    {
        report.error(
            root,
            manifest,
            "PerParticipation requires generator/Dockerfile or a matching immutable generator image and digest",
        );
    }
    if has_local_generator && model.variant_mode != Some(ChallengeVariantMode::PerParticipation) {
        report.warning(
            root,
            manifest,
            "generator/Dockerfile is present but variantMode is not PerParticipation",
        );
    }
    if model
        .solve_receipt_mode
        .unwrap_or(SolveReceiptMode::Disabled)
        != SolveReceiptMode::Disabled
        && !model
            .receipt_verifier_identity
            .as_deref()
            .is_some_and(|identity| (1..=128).contains(&identity.trim().len()))
    {
        report.error(
            root,
            manifest,
            "enabled solve receipts require a 1 to 128 character receiptVerifierIdentity",
        );
    }
}

fn validate_container(
    root: &Path,
    manifest: &Path,
    model: &ChallengeYaml,
    challenge_type: ChallengeType,
    report: &mut RepositoryValidationReport,
) {
    let package = manifest.parent().unwrap_or(root);
    let container = model.container.as_ref();
    if !challenge_type.is_container() {
        return;
    }

    let declared_image = container
        .and_then(|section| section.container_image.as_deref())
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if declared_image.is_none() && find_dockerfile_context(package).is_none() {
        report.error(
            root,
            manifest,
            "container challenge requires container.containerImage or src/Dockerfile (falling back to package Dockerfile)",
        );
    }
    if let Some(section) = container {
        if section.enable_traffic_capture == Some(true)
            && challenge_type != ChallengeType::AttackDefense
        {
            report.warning(
                root,
                manifest,
                "container.enableTrafficCapture is effective only for managed AttackDefense",
            );
        }
    }
}

async fn validate_ad_checker(
    root: &Path,
    manifest: &Path,
    model: &ChallengeYaml,
    challenge_type: ChallengeType,
    report: &mut RepositoryValidationReport,
) {
    if !challenge_type.uses_ad_engine() {
        return;
    }

    let checker = checker_source_dir(&manifest.parent().unwrap_or(root).join("checker"));
    match checker {
        Some(source) => {
            if let Err(error) = validate_checker_source(&source).await {
                report.error(root, manifest, error.to_string());
            }
        }
        None if model.ad.as_ref().and_then(|ad| ad.checker_image.as_deref())
            .is_some_and(|image| !image.trim().is_empty()) => report.error(
            root,
            manifest,
            "ad.checkerImage requests a local checker but checker/run.py is missing",
        ),
        None => report.warning(
            root,
            manifest,
            "A&D/KotH challenge has no checker/run.py; official epoch scoring cannot rely on a prepared functional checker",
        ),
    }
}

async fn validate_challenge(
    root: &Path,
    manifest: &Path,
    model: &ChallengeYaml,
    report: &mut RepositoryValidationReport,
) -> Option<String> {
    let name = model
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty());
    let challenge_type = match model.validate_fields() {
        Ok(kind) => kind,
        Err(error) => {
            report.error(root, manifest, error.to_string());
            return name.map(str::to_string);
        }
    };
    if let Err(error) = super::policy::validate_pending_manifest(model) {
        report.error(root, manifest, error.to_string());
    }

    let flag_template = model
        .container
        .as_ref()
        .and_then(|container| container.flag_template.as_deref())
        .or(model.flag_template.as_deref())
        .filter(|template| !crate::utils::flag_policy::is_blank(template));
    if challenge_type == ChallengeType::DynamicContainer {
        if let Some(template) = flag_template {
            if let Err(error) = crate::utils::flag_policy::validate_dynamic_template(template) {
                report.error(root, manifest, error.to_string());
            }
        }
    }

    let mut flags = BTreeSet::new();
    for flag in model.flags.as_deref().unwrap_or_default() {
        if crate::utils::flag_policy::is_blank(flag) {
            report.error(root, manifest, "flags must not contain an empty value");
        } else if !flags.insert(flag.as_str()) {
            report.error(root, manifest, "duplicate static flag");
        }
    }

    validate_attachment(root, manifest, model, challenge_type, report).await;
    validate_container(root, manifest, model, challenge_type, report);
    validate_ad_checker(root, manifest, model, challenge_type, report).await;
    if let Err(error) = super::patch_starter::prepare(
        model.ad.as_ref(),
        challenge_type,
        manifest.parent().unwrap_or(root),
    )
    .await
    {
        report.error(root, manifest, error.to_string());
    }
    validate_provenance(root, manifest, model, challenge_type, report);
    name.map(str::to_string)
}

fn overlapping_event_roots(events: &[PathBuf]) -> Vec<(PathBuf, PathBuf)> {
    let mut overlaps = Vec::new();
    for (index, left) in events.iter().enumerate() {
        let left_root = left.parent().unwrap_or_else(|| Path::new(""));
        for right in events.iter().skip(index + 1) {
            let right_root = right.parent().unwrap_or_else(|| Path::new(""));
            if left_root.starts_with(right_root) || right_root.starts_with(left_root) {
                overlaps.push((left.clone(), right.clone()));
            }
        }
    }
    overlaps
}

/// Validate one repository without a database, Docker daemon, or executable preparation.
pub async fn validate_repository(root: &Path) -> RepositoryValidationReport {
    validate_tree(root, Scope::Catalog).await
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Catalog,
    Checkout,
}

async fn validate_tree(root: &Path, scope: Scope) -> RepositoryValidationReport {
    let mut report = RepositoryValidationReport::default();
    match tokio::fs::symlink_metadata(root).await {
        Ok(metadata) if metadata.file_type().is_dir() => {}
        Ok(_) => {
            report.error(root, root, "repository path must be a directory");
            return report;
        }
        Err(error) => {
            report.error(root, root, format!("cannot open repository: {error}"));
            return report;
        }
    }

    let events = match super::discovery::discover_events(root).await {
        Ok(events) => events,
        Err(error) => {
            report.error(root, root, error.to_string());
            return report;
        }
    };
    report.event_count = events.len();
    if events.is_empty() && scope == Scope::Catalog {
        report.error(root, root, "repository contains no .gzevent manifest");
    }
    for (left, right) in overlapping_event_roots(&events) {
        report.error(
            root,
            &right,
            format!(
                "nested .gzevent roots are unsupported because they overlap {}",
                left.strip_prefix(root).unwrap_or(&left).display()
            ),
        );
    }

    let mut event_roots = Vec::new();
    let mut event_titles = BTreeMap::<String, PathBuf>::new();
    for event in &events {
        event_roots.push(event.parent().unwrap_or(root).to_path_buf());
        let Some(model) = parse_yaml::<GzEventModel>(root, event, ".gzevent", &mut report).await
        else {
            continue;
        };
        let title = model
            .title
            .as_deref()
            .map(str::trim)
            .filter(|title| !title.is_empty());
        if let Some(title) = title {
            if let Some(first) = event_titles.insert(title.to_string(), event.clone()) {
                report.warning(
                    root,
                    event,
                    format!(
                        "event title {title:?} is also used by {}",
                        first.strip_prefix(root).unwrap_or(&first).display()
                    ),
                );
            }
        }
        if let Err(error) = validate_event(&model) {
            report.error(root, event, error.to_string());
        }
    }

    let challenges = match super::discovery::discover_challenges(root).await {
        Ok(challenges) => challenges,
        Err(error) => {
            report.error(root, root, error.to_string());
            report.sort();
            return report;
        }
    };
    report.challenge_count = challenges.len();
    if scope == Scope::Catalog {
        match collect_container_builds(root, &challenges) {
            Ok(builds) => report.container_builds = builds,
            Err(error) => report.error(root, root, error),
        }
    }
    let mut packages = BTreeSet::new();
    let mut names_by_event = BTreeMap::<PathBuf, BTreeMap<String, PathBuf>>::new();
    for manifest in &challenges {
        if !packages.insert(manifest.parent().unwrap_or(root)) {
            report.error(
                root,
                manifest,
                "use only one of challenge.yml and challenge.yaml per package",
            );
        }
        let owners = event_roots
            .iter()
            .filter(|event_root| manifest.starts_with(event_root))
            .collect::<Vec<_>>();
        let owner = match owners.as_slice() {
            [] if scope == Scope::Checkout && events.is_empty() => None,
            [] => {
                report.error(
                    root,
                    manifest,
                    "challenge manifest is not beneath a .gzevent",
                );
                None
            }
            [owner] => Some((*owner).clone()),
            _ => {
                report.error(
                    root,
                    manifest,
                    "challenge manifest belongs to overlapping .gzevent roots",
                );
                owners
                    .into_iter()
                    .max_by_key(|owner| owner.components().count())
                    .cloned()
            }
        };
        let Some(fields) =
            parse_yaml::<ChallengeDiagnostics>(root, manifest, "challenge manifest", &mut report)
                .await
        else {
            continue;
        };
        for field in fields.unknown {
            report.error(
                root,
                manifest,
                format!("unknown challenge manifest field: {field}"),
            );
        }
        let model = fields.model;
        if scope == Scope::Checkout && model.ignore == Some(true) {
            continue;
        }
        let name = validate_challenge(root, manifest, &model, &mut report).await;
        if let (Some(owner), Some(name)) = (owner, name) {
            let names = names_by_event.entry(owner).or_default();
            if let Some(first) = names.insert(name.clone(), manifest.clone()) {
                report.error(
                    root,
                    manifest,
                    format!(
                        "duplicate challenge name {name:?}; first declared at {}",
                        first.strip_prefix(root).unwrap_or(&first).display()
                    ),
                );
            }
        }
    }

    report.sort();
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::git_sync::grading::ResolvedChallengeScoring;

    #[test]
    fn sparse_event_manifests_default_to_solo_but_respect_explicit_limits() {
        let mut manifest = GzEventModel::default();
        assert_eq!(event_configuration(&manifest).team_member_count_limit, 1);
        for limit in [0, 1, 5] {
            manifest.team_member_count_limit = Some(limit);
            assert_eq!(
                event_configuration(&manifest).team_member_count_limit,
                limit
            );
        }
    }

    fn test_root(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "rsctf-repository-validation-{label}-{}",
            uuid::Uuid::new_v4().simple()
        ))
    }

    fn write(path: &Path, contents: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, contents).unwrap();
    }

    fn cleanup(root: &Path) {
        if let Err(error) = std::fs::remove_dir_all(root) {
            if error.kind() != std::io::ErrorKind::NotFound {
                panic!("cleanup {}: {error}", root.display());
            }
        }
    }

    #[test]
    fn manifest_can_explicitly_exclude_a_challenge_from_event_bonuses() {
        for disabled in [true, false] {
            let yaml = format!(
                "name: Bonus policy\ntype: StaticAttachment\ndisableBloodBonus: {disabled}\n"
            );
            let model: ChallengeYaml = serde_norway::from_str(&yaml).unwrap();
            let resolved = ResolvedChallengeScoring::resolve(&model, None).unwrap();
            assert_eq!(resolved.disable_blood_bonus, disabled);
        }
    }

    #[test]
    fn omitted_scoring_fields_resolve_to_platform_defaults() {
        use crate::utils::scoring::{
            DEFAULT_CHALLENGE_SUBMISSION_LIMIT, DEFAULT_JEOPARDY_DIFFICULTY,
            DEFAULT_JEOPARDY_MIN_SCORE_RATE, DEFAULT_JEOPARDY_ORIGINAL_SCORE,
        };
        let model: ChallengeYaml = serde_norway::from_str(
            "name: Default scoring\ntype: StaticAttachment\ncategory: Misc\n",
        )
        .unwrap();
        assert_eq!(
            ResolvedChallengeScoring::resolve(&model, None).unwrap(),
            ResolvedChallengeScoring {
                original_score: DEFAULT_JEOPARDY_ORIGINAL_SCORE,
                score_curve: crate::utils::enums::ScoreCurve::Standard,
                disable_blood_bonus: false,
                min_score_rate: DEFAULT_JEOPARDY_MIN_SCORE_RATE,
                difficulty: DEFAULT_JEOPARDY_DIFFICULTY,
                submission_limit: DEFAULT_CHALLENGE_SUBMISSION_LIMIT,
            }
        );
    }

    #[test]
    fn invalid_authored_scoring_overrides_are_rejected() {
        for manifest in [
            "name: Invalid points\ntype: StaticAttachment\noriginalScore: -1\n",
            "name: Invalid points\ntype: StaticAttachment\nscore: -1\n",
            "name: Invalid floor\ntype: StaticAttachment\nminScoreRate: 1.01\n",
            "name: Invalid difficulty\ntype: StaticAttachment\ndifficulty: 0\n",
            "name: Invalid limit\ntype: StaticAttachment\nsubmissionLimit: -1\n",
        ] {
            let model: ChallengeYaml = serde_norway::from_str(manifest).unwrap();
            assert!(
                ResolvedChallengeScoring::resolve(&model, None).is_err(),
                "{manifest}"
            );
        }
    }

    #[tokio::test]
    async fn valid_minimal_repository_passes() {
        let root = test_root("valid");
        write(
            &root.join(".gzevent"),
            "title: Validation fixture\nhidden: true\n",
        );
        write(
            &root.join("challenges/Misc/example/challenge.yaml"),
            "name: Example\ntype: StaticAttachment\ncategory: Misc\nflags:\n  - rsctf{fixture}\n",
        );
        write(
            &root.join("challenges/Misc/example/dist/readme.txt"),
            "fixture\n",
        );

        let report = validate_repository(&root).await;
        assert!(report.is_valid(), "{:#?}", report.diagnostics);
        assert_eq!(report.event_count, 1);
        assert_eq!(report.challenge_count, 1);
        cleanup(&root);
    }

    #[tokio::test]
    async fn repository_validation_recognizes_score_curve_and_rejects_bad_names() {
        let root = test_root("score-curve");
        write(&root.join(".gzevent"), "title: Scoring fixture\n");
        let path = root.join("challenge.yml");
        for (key, value, valid) in [
            ("scoreCurve", "Standard", true),
            ("scoreCurve", "Linear", true),
            ("scoreCurve", "Logarithmic", true),
            ("ScoreCurve", "Linear", true),
            ("scoreCurve", "Unsupported", false),
        ] {
            write(
                &path,
                &format!(
                "name: Curve\ntype: StaticAttachment\nflags: ['flag{{test}}']\n{key}: {value}\n"
            ),
            );
            let report = validate_repository(&root).await;
            assert_eq!(report.is_valid(), valid, "{:#?}", report.diagnostics);
        }
        cleanup(&root);
    }

    #[tokio::test]
    async fn reports_unknown_fields_and_invalid_scoring_together() {
        let root = test_root("invalid-fields");
        write(
            &root.join(".gzevent"),
            "title: Validation fixture\nhiddden: true\n",
        );
        write(
            &root.join("challenge.yaml"),
            "name: Broken\ntype: StaticAttachment\ncategory: Misc\ndificulty: 4\nsubmissionLimit: -1\n",
        );

        let report = validate_repository(&root).await;
        let messages = report
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message.as_str())
            .collect::<Vec<_>>();
        assert!(messages.iter().any(|message| message.contains("hiddden")));
        assert!(messages.iter().any(|message| message.contains("dificulty")));
        assert!(messages
            .iter()
            .any(|message| message.contains("Submission limit")));
        cleanup(&root);
    }

    #[tokio::test]
    async fn reports_nested_events_and_unscoped_challenges() {
        let root = test_root("scope");
        write(&root.join("one/.gzevent"), "title: One\n");
        write(&root.join("one/nested/.gzevent"), "title: Two\n");
        write(
            &root.join("outside/challenge.yaml"),
            "name: Outside\ntype: StaticAttachment\ncategory: Misc\n",
        );
        write(&root.join("outside/dist/file.txt"), "fixture\n");

        let report = validate_repository(&root).await;
        let messages = report
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message.as_str())
            .collect::<Vec<_>>();
        assert!(messages
            .iter()
            .any(|message| message.contains("nested .gzevent")));
        assert!(messages
            .iter()
            .any(|message| message.contains("not beneath a .gzevent")));
        cleanup(&root);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn rejects_attachment_escape_through_an_intermediate_symlink() {
        use std::os::unix::fs::symlink;

        let root = test_root("attachment-symlink");
        let outside = test_root("attachment-outside");
        write(&root.join(".gzevent"), "title: Validation fixture\n");
        write(
            &root.join("challenge/challenge.yaml"),
            "name: Escaping attachment\ntype: StaticAttachment\nprovide: link/secret.txt\nflags:\n  - rsctf{fixture}\n",
        );
        write(&outside.join("secret.txt"), "outside\n");
        symlink(&outside, root.join("challenge/link")).unwrap();

        let report = validate_repository(&root).await;
        assert!(report.diagnostics.iter().any(|diagnostic| diagnostic
            .message
            .contains("must remain within the challenge package")));
        cleanup(&root);
        cleanup(&outside);
    }

    #[tokio::test]
    async fn immutable_generator_image_requires_the_at_digest_separator() {
        let root = test_root("generator-digest-separator");
        let digest = format!("sha256:{}", "a".repeat(64));
        write(&root.join(".gzevent"), "title: Validation fixture\n");
        write(
            &root.join("challenge/challenge.yaml"),
            &format!(
                "name: Broken generator\ntype: StaticAttachment\nprovide: dist\nvariantMode: PerParticipation\nvariantGeneratorImage: registry.example/generator{digest}\nvariantGeneratorDigest: {digest}\n"
            ),
        );
        write(&root.join("challenge/dist/readme.txt"), "fixture\n");

        let report = validate_repository(&root).await;
        assert!(report.diagnostics.iter().any(|diagnostic| diagnostic
            .message
            .contains("matching immutable image@sha256 pair")));
        cleanup(&root);
    }
}
