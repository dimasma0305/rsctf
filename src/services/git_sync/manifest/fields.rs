//! Rules for explicitly authored fields, independent of files and saved state.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Component, Path};

use super::{ChallengeYaml, ContainerSection};
use crate::services::git_sync::{grading::ResolvedChallengeScoring, package::parse_enum};
use crate::utils::enums::{ChallengeCategory, ChallengeType, ChallengeVariantMode};
use crate::utils::error::{AppError, AppResult};

impl ChallengeYaml {
    pub(in crate::services::git_sync) fn validate_fields(&self) -> AppResult<ChallengeType> {
        if self
            .name
            .as_deref()
            .is_none_or(|name| name.trim().is_empty())
        {
            return Err(AppError::bad_request(
                "challenge.yaml missing non-empty name",
            ));
        }
        if self.ignore == Some(true) {
            return Err(AppError::bad_request(
                "ignore: true prevents repository synchronization. Any existing challenge is retained.",
            ));
        }
        let kind = self
            .challenge_type
            .as_deref()
            .and_then(parse_enum::<ChallengeType>)
            .ok_or_else(|| AppError::bad_request("Missing or unknown challenge type"))?;
        if self
            .category
            .as_deref()
            .is_some_and(|value| parse_enum::<ChallengeCategory>(value).is_none())
        {
            return Err(AppError::bad_request(
                "Unknown challenge category. Omit category to infer it from the package.",
            ));
        }
        if let Some(path) = self.provide.as_deref() {
            let relative = path.trim();
            let path = Path::new(relative);
            if !path
                .components()
                .any(|part| matches!(part, Component::Normal(_)))
                || path
                    .components()
                    .any(|part| !matches!(part, Component::Normal(_) | Component::CurDir))
                || relative.contains('\\')
            {
                return Err(AppError::bad_request("provide must name a file or directory inside the package without parent traversal. Use forward slashes."));
            }
        }
        ResolvedChallengeScoring::resolve(self, None)?;
        crate::utils::flag_progress::validate_mode(
            self.flag_solve_mode.unwrap_or_default(),
            kind,
            self.variant_mode.unwrap_or(ChallengeVariantMode::Disabled),
        )?;
        if let Some(container) = &self.container {
            container.validate_fields(kind)?;
        }
        if self.ad.is_some() && !kind.uses_ad_engine() {
            return Err(AppError::bad_request(
                "ad applies only to AttackDefense and KingOfTheHill",
            ));
        }
        if kind.uses_ad_engine() {
            if self.flags.as_ref().is_some_and(|flags| !flags.is_empty())
                || self.flag_template.is_some()
                || self
                    .container
                    .as_ref()
                    .is_some_and(|c| c.flag_template.is_some())
            {
                return Err(AppError::bad_request(
                    "A&D and KotH cannot use flags or flagTemplate",
                ));
            }
            if let Some(ad) = &self.ad {
                if ad
                    .legacy_starter_zip
                    .as_deref()
                    .is_some_and(|value| value != "src")
                {
                    return Err(AppError::bad_request(
                        "ad.starterZip supports only src. Use ad.zip for ZIP patching.",
                    ));
                }
                if ad.starter_download_after_unlock == Some(true)
                    && ad.zip_patch_requested() == Some(false)
                {
                    return Err(AppError::bad_request(
                        "ad.starterDownloadAfterUnlock conflicts with disabled ZIP patching",
                    ));
                }
                if kind == ChallengeType::KingOfTheHill
                    && (ad.self_hosted == Some(true)
                        || ad.ssh.is_some()
                        || ad.ssh_requires_flag == Some(true)
                        || ad.configures_zip_access())
                {
                    return Err(AppError::bad_request(
                        "Team hosting, SSH and ZIP settings apply only to AttackDefense",
                    ));
                }
                if ad
                    .checker_image
                    .as_deref()
                    .map(str::trim)
                    .is_some_and(|image| !image.is_empty() && !image.contains("{{"))
                {
                    return Err(AppError::bad_request(
                        "container-based ad.checkerImage is unsupported. Use checker/run.py",
                    ));
                }
            }
        }
        Ok(kind)
    }
}

impl ContainerSection {
    fn validate_fields(&self, kind: ChallengeType) -> AppResult<()> {
        if !kind.is_container() {
            return Err(AppError::bad_request(
                "container applies only to container challenge types",
            ));
        }
        if self
            .container_image
            .as_deref()
            .is_some_and(|value| value.trim().is_empty())
        {
            return Err(AppError::bad_request(
                "Omit container.containerImage to build from a Dockerfile",
            ));
        }
        if self
            .runtime_profile
            .as_ref()
            .and_then(|profile| profile.as_deref())
            .is_some_and(|value| value.trim().is_empty())
        {
            return Err(AppError::bad_request(
                "Use container.runtimeProfile: null to select the deployment default",
            ));
        }
        if self.memory_limit.is_some_and(|value| value <= 0) {
            return Err(AppError::bad_request(
                "container.memoryLimit must be positive",
            ));
        }
        if self.cpu_count.is_some_and(|value| value <= 0) {
            return Err(AppError::bad_request("container.cpuCount must be positive"));
        }
        if let Some(storage_limit) = self.storage_limit {
            crate::services::container::validate_storage_limit_value(storage_limit)?;
        }
        if self
            .expose_port
            .is_some_and(|value| !(1..=65_535).contains(&value))
        {
            return Err(AppError::bad_request(
                "container.exposePort must be between 1 and 65535",
            ));
        }
        if let Some(network) = self.network_mode {
            crate::services::container::validate_network_mode_value(kind, network)?;
        }
        if self.enable_shared_container == Some(true) && kind != ChallengeType::StaticContainer {
            return Err(AppError::bad_request(
                "container.enableSharedContainer applies only to StaticContainer",
            ));
        }
        Ok(())
    }
}
