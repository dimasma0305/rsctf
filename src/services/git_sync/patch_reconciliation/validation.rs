//! Fail closed on any package change outside the explicit ZIP settings.
use std::{collections::BTreeMap, io::Read};

use super::{data::Snapshot, Settings};
use crate::{
    app_state::SharedState,
    utils::error::{AppError, AppResult},
};

pub(super) async fn prepare(
    st: &SharedState,
    state: &Snapshot,
    snapshot: &super::super::CheckoutSnapshot,
) -> AppResult<Settings> {
    let root = snapshot.path();
    let manifest =
        super::super::manifest_candidate_in_checkout(root, Some(state.binding), &state.source)
            .ok_or_else(|| AppError::conflict("Repository challenge identity is unavailable"))?;
    // Resolve through the snapshot's containment checks, including legacy paths.
    snapshot.manifest_identity(&manifest).await?;
    let package = manifest.parent().ok_or_else(mixed)?;
    reject_symlinks(package).await?;
    let name = manifest
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(mixed)?
        .to_owned();
    let permit = crate::utils::upload::reserve_buffered(
        3 * crate::utils::upload::SOURCE_ARCHIVE_BLOB_BYTES,
    )?;
    let original = st
        .source_archives
        .verify_stored(&state.original_archive)
        .await
        .map_err(|_| {
            AppError::conflict(
                "Registered repository package is unavailable; use a maintenance window",
            )
        })?;
    let incoming = super::super::package::zip_context_dir_bounded(
        package,
        crate::utils::upload::SOURCE_ARCHIVE_BLOB_BYTES as u64,
    )
    .await?;
    let yaml = tokio::task::spawn_blocking(move || compare(&original, &incoming, &name))
        .await
        .map_err(|error| AppError::internal(error.to_string()))??;
    drop(permit);
    let ad = yaml.ad.as_ref().ok_or_else(mixed)?;
    let zip = ad.zip.as_ref().ok_or_else(mixed)?;
    if ad.self_hosted == Some(true) || ad.ssh.is_some() {
        return Err(mixed());
    }
    let prepared = super::super::patch_starter::prepare(
        Some(ad),
        crate::utils::enums::ChallengeType::AttackDefense,
        package,
    )
    .await?
    .ok_or_else(mixed)?;
    if prepared.registration.tree_id != state.tree {
        return Err(AppError::conflict("Repository src/ must exactly match the registered starter, including executable permissions"));
    }
    let policy = prepared.edit_policy.or_else(|| state.policy.clone());
    let recipe = zip
        .build_dockerfile
        .clone()
        .or_else(|| state.recipe.clone());
    let effective_recipe = match &recipe {
        Some(recipe) => recipe.as_bytes().to_vec(),
        None => {
            let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&prepared.archive))
                .map_err(|_| mixed())?;
            let mut bytes = Vec::new();
            archive
                .by_name("Dockerfile")
                .map_err(|_| mixed())?
                .take(65537)
                .read_to_end(&mut bytes)
                .map_err(|_| mixed())?;
            bytes
        }
    };
    crate::services::ad::patches::builds::validate_recipe(&effective_recipe).map_err(|_| {
        AppError::bad_request(
            "ad.zip.buildDockerfile must be an offline recipe using FROM rsctf-starter",
        )
    })?;
    Ok(Settings {
        patch_policy: policy,
        build_dockerfile: recipe,
        allow_starter_download: ad.allow_starter_download.unwrap_or(false),
        starter_download_after_unlock: ad.starter_download_after_unlock.unwrap_or(false),
        share_deployed_zips: zip.share_deployed_zips.unwrap_or(state.share_deployed_zips),
    })
}

fn mixed() -> AppError {
    AppError::conflict(
        "Repository changes outside ZIP patch settings require a normal maintenance window",
    )
}

async fn reject_symlinks(root: &std::path::Path) -> AppResult<()> {
    let mut directories = vec![root.to_path_buf()];
    while let Some(directory) = directories.pop() {
        let mut entries = tokio::fs::read_dir(directory).await.map_err(|_| mixed())?;
        while let Some(entry) = entries.next_entry().await.map_err(|_| mixed())? {
            let kind = entry.file_type().await.map_err(|_| mixed())?;
            if kind.is_dir() {
                directories.push(entry.path());
            } else if !kind.is_file() {
                return Err(mixed());
            }
        }
    }
    Ok(())
}

/// Compare all regular package files (checker, attachments and source included).
/// YAML formatting is immaterial; unknown non-patch fields remain in the
/// comparison so a future runtime setting cannot silently gain this exception.
fn compare(original: &[u8], incoming: &[u8], name: &str) -> AppResult<super::super::ChallengeYaml> {
    let (before, before_yaml) = package_projection(original, name)?;
    let (after, after_yaml) = package_projection(incoming, name)?;
    let incoming_yaml = std::str::from_utf8(&after_yaml)
        .map_err(|_| AppError::bad_request("YAML manifest must be UTF-8"))?;
    let (parsed, kind) = super::super::manifest::parse_challenge(incoming_yaml)?;
    if kind != crate::utils::enums::ChallengeType::AttackDefense {
        return Err(mixed());
    }
    if before != after || non_patch_yaml(&before_yaml)? != non_patch_yaml(&after_yaml)? {
        return Err(mixed());
    }
    Ok(parsed)
}

type Files = BTreeMap<String, (u32, String)>;
fn package_projection(bytes: &[u8], name: &str) -> AppResult<(Files, Vec<u8>)> {
    let mut files = BTreeMap::new();
    let mut yaml = None;
    crate::services::challenge_builds::visit_package_files(bytes, |path, mode, _, data| {
        if path == name {
            let mut content = Vec::new();
            data.take(super::super::manifest::MAX_MANIFEST_BYTES + 1)
                .read_to_end(&mut content)
                .map_err(|error| error.to_string())?;
            if content.len() as u64 > super::super::manifest::MAX_MANIFEST_BYTES {
                return Err("Challenge YAML exceeds limit".into());
            }
            yaml = Some(content);
        } else {
            use sha2::{Digest, Sha256};
            let mut hash = Sha256::new();
            let mut buffer = [0u8; 32 * 1024];
            loop {
                let count = data.read(&mut buffer).map_err(|error| error.to_string())?;
                if count == 0 {
                    break;
                }
                hash.update(&buffer[..count]);
            }
            files.insert(path.to_owned(), (mode, hex::encode(hash.finalize())));
        }
        Ok(())
    })
    .map_err(AppError::bad_request)?;
    Ok((files, yaml.ok_or_else(mixed)?))
}

fn non_patch_yaml(bytes: &[u8]) -> AppResult<serde_norway::Value> {
    use serde_norway::Value;
    let mut value: Value = serde_norway::from_slice(bytes).map_err(|_| mixed())?;
    let map = value.as_mapping_mut().ok_or_else(mixed)?;
    if let Some(ad) = map.get_mut(Value::String("ad".into())) {
        let ad = ad.as_mapping_mut().ok_or_else(mixed)?;
        for key in [
            "zip",
            "zipPatch",
            "starterZip",
            "allowStarterDownload",
            "starterDownloadAfterUnlock",
        ] {
            ad.remove(Value::String(key.into()));
        }
        // Nested ZIP is hosted. Explicit false and an omitted legacy default
        // have the same meaning; true/SSH still participates in the comparison.
        if ad.get(Value::String("selfHosted".into())) == Some(&Value::Bool(false)) {
            ad.remove(Value::String("selfHosted".into()));
        }
        if ad.is_empty() {
            map.remove(Value::String("ad".into()));
        }
    }
    Ok(value)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    #[test]
    fn only_zip_fields_are_excluded_from_comparison() {
        let baseline =
            b"name: Test\nad:\n  selfHosted: false\n  allowEgress: false\n  starterZip: src\n";
        let incoming = b"name: Test\nad:\n  allowEgress: false\n  zip:\n    patchPolicy: {editableDirectory: contracts, preserveExecutablePermissions: true}\n";
        assert_eq!(
            non_patch_yaml(baseline).unwrap(),
            non_patch_yaml(incoming).unwrap()
        );
        for mixed in [
            "name: Changed",
            "scoreCurve: 2",
            "ad: {allowEgress: true}",
            "ad: {ssh: {}}",
            "unknownRuntime: true",
        ] {
            assert_ne!(
                non_patch_yaml(baseline).unwrap(),
                non_patch_yaml(mixed.as_bytes()).unwrap()
            );
        }
    }
}
