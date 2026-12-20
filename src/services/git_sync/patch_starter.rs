//! Prepare a starter ZIP from the immutable organizer repository snapshot.

use std::path::Path;

use crate::services::ad::patches::starter::Registration;
use crate::utils::enums::ChallengeType;
use crate::utils::error::{AppError, AppResult};
use crate::utils::upload::{reserve_buffered, SOURCE_ARCHIVE_BLOB_BYTES};

use super::package::{find_dockerfile_context, zip_context_dir_bounded};
use super::{AdSection, MAX_REPO_FILE_BYTES};

pub(super) struct PreparedStarter {
    pub(super) edit_policy: Option<serde_json::Value>,
    pub(super) archive: Vec<u8>,
    pub(super) registration: Registration,
    _permit: tokio::sync::SemaphorePermit<'static>,
}

pub(super) async fn prepare(
    ad: Option<&AdSection>,
    challenge_type: ChallengeType,
    package: &Path,
) -> AppResult<Option<PreparedStarter>> {
    let Some(section) = ad.filter(|section| section.configures_zip_access()) else {
        return Ok(None);
    };
    if challenge_type != ChallengeType::AttackDefense
        || (section.self_hosted == Some(true) && section.ssh.is_none())
    {
        return Err(AppError::bad_request(
            "Starter ZIP access settings apply only to platform-hosted AttackDefense",
        ));
    }
    if section.zip_patch_requested() == Some(true)
        || section.allow_starter_download == Some(true)
        || section.starter_download_after_unlock == Some(true)
    {
        return pack_source(
            package,
            section
                .zip
                .as_ref()
                .and_then(|zip| zip.patch_policy.clone()),
        )
        .await
        .map(Some);
    }
    Ok(None)
}

async fn pack_source(
    package: &Path,
    policy: Option<super::manifest::PatchPolicy>,
) -> AppResult<PreparedStarter> {
    let src = package.join("src");
    if find_dockerfile_context(package).as_deref() != Some(src.as_path()) {
        return Err(AppError::bad_request(
            "A&D ZIP access requires a regular src/Dockerfile",
        ));
    }
    let permit = reserve_buffered(16 * 1024 * 1024 + 3 * MAX_REPO_FILE_BYTES as usize)?;
    let archive = zip_context_dir_bounded(&src, MAX_REPO_FILE_BYTES).await?;
    tokio::task::spawn_blocking(move || validate(archive, permit, policy))
        .await
        .map_err(|error| AppError::internal(error.to_string()))?
}

fn validate(
    archive: Vec<u8>,
    permit: tokio::sync::SemaphorePermit<'static>,
    policy: Option<super::manifest::PatchPolicy>,
) -> AppResult<PreparedStarter> {
    if archive.len() > SOURCE_ARCHIVE_BLOB_BYTES {
        return Err(AppError::bad_request(
            "A&D starter exceeds the 72 MiB ZIP limit",
        ));
    }
    let manifest = crate::services::ad::patches::PatchManifest::from_zip(&archive)
        .map_err(AppError::bad_request)?;
    let registration = Registration::from_manifest(&archive, &manifest)
        .map_err(|error| AppError::bad_request(format!("A&D starter ZIP: {error}")))?;
    let edit_policy = policy
        .map(|policy| {
            crate::services::ad::patches::edit_policy::projection(
                manifest,
                &policy.editable_directory,
                &policy.protected_files,
                policy.preserve_executable_permissions,
            )
        })
        .transpose()
        .map_err(|error| AppError::bad_request(format!("ad.zip.patchPolicy: {error}")))?;
    Ok(PreparedStarter {
        edit_policy,
        archive,
        registration,
        _permit: permit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Read};

    async fn prepare_hosted(ad: &AdSection, package: &Path) -> AppResult<Option<PreparedStarter>> {
        prepare(Some(ad), ChallengeType::AttackDefense, package).await
    }

    #[tokio::test]
    async fn requires_hosted_ad_and_only_packs_when_zip_access_is_enabled() {
        let package =
            std::env::temp_dir().join(format!("rsctf-patch-starter-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&package).unwrap();
        let mut ad = AdSection {
            zip_patch: Some(false),
            allow_starter_download: Some(false),
            ..Default::default()
        };
        assert!(prepare_hosted(&ad, &package).await.unwrap().is_none());
        assert!(prepare(Some(&ad), ChallengeType::KingOfTheHill, &package)
            .await
            .is_err());
        ad.self_hosted = Some(true);
        assert!(prepare_hosted(&ad, &package).await.is_err());
        ad.self_hosted = Some(false);
        ad.allow_starter_download = Some(true);
        assert!(prepare_hosted(&ad, &package).await.is_err());
        std::fs::remove_dir_all(package).unwrap();
    }

    #[test]
    fn nested_modes_validate_and_map_to_access_controls() {
        for (access, always, gated) in [
            ("disabled", false, false),
            ("afterPatchUnlock", false, true),
            ("always", true, false),
        ] {
            let ad: AdSection =
                serde_norway::from_str(&format!("zip: {{starterZipDownloadAccess: {access}}}"))
                    .unwrap();
            assert_eq!(ad.zip_patch_requested(), Some(true));
            assert_eq!(ad.allow_starter_download, Some(always));
            assert_eq!(ad.starter_download_after_unlock, Some(gated));
        }
        let ssh: AdSection = serde_norway::from_str(
            "ssh: {serviceHostedBy: team, requireRecentFlagForSshAccess: true}",
        )
        .unwrap();
        assert_eq!(ssh.self_hosted, Some(true));
        assert_eq!(ssh.ssh_requires_flag, Some(true));
        assert_eq!(
            ssh.ssh.as_ref().unwrap().allow_own_flag_for_ssh_unlock,
            None
        );
        assert_eq!(ssh.zip_patch_requested(), Some(false));
        for invalid in [
            "ssh: {}\nzip: {}",
            "zipPatch: true\nzip: {}",
            "selfHosted: false\nssh: {}",
            "zip: {serviceHostedBy: team}",
            "ssh: {serviceHostedBy: organizer}",
            "ssh: {allowOwnFlagForSshUnlock: true}",
            "ssh: {serviceHostedBy: team, requireRecentFlagForSshAccess: true, allowOwnFlagForSshUnlock: true}",
            "zip: {allowOwnFlagForSshUnlock: true}",
            "zip: {starterZipDownloadAccess: public}",
        ] {
            assert!(
                serde_norway::from_str::<AdSection>(invalid).is_err(),
                "{invalid}"
            );
        }
    }

    #[test]
    fn existing_source_manifest_enables_patches_without_granting_downloads() {
        let source: AdSection = serde_norway::from_str("starterZip: src").unwrap();
        assert_eq!(source.zip_patch_requested(), Some(true));
        assert_eq!(source.allow_starter_download, None);
        let disabled: AdSection =
            serde_norway::from_str("starterZip: src\nzipPatch: false").unwrap();
        assert_eq!(disabled.zip_patch_requested(), Some(false));
        let archive: AdSection = serde_norway::from_str("starterZip: reviewed.zip").unwrap();
        assert_eq!(archive.zip_patch_requested(), None);
    }

    #[tokio::test]
    async fn packs_src_with_root_dockerfile_and_excludes_package_files() {
        let package =
            std::env::temp_dir().join(format!("rsctf-patch-src-{}", uuid::Uuid::new_v4()));
        let src = package.join("src");
        std::fs::create_dir_all(&src).unwrap();
        let ad = AdSection {
            zip_patch: Some(true),
            ..Default::default()
        };
        assert!(prepare_hosted(&ad, &package).await.is_err());
        std::fs::write(src.join("Dockerfile"), b"FROM scratch\n").unwrap();
        std::fs::write(src.join("banner.txt"), b"Starter\n").unwrap();
        std::fs::write(package.join("challenge.yaml"), b"").unwrap();
        let starter = prepare_hosted(&ad, &package).await.unwrap().unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(starter.archive)).unwrap();
        assert_eq!(zip.len(), 2);
        assert!(zip.by_name("Dockerfile").is_ok());
        let mut banner = String::new();
        zip.by_name("banner.txt")
            .unwrap()
            .read_to_string(&mut banner)
            .unwrap();
        assert_eq!(banner, "Starter\n");
        std::fs::remove_dir_all(package).unwrap();
    }
}
