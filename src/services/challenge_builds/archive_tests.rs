use super::*;
use std::io::Cursor;
use std::io::Write;

use crate::models::internal::configs::RuntimeRole;
use crate::services::container::ContainerBackendKind;

mod failed_candidate;

#[test]
fn organizer_package_validation_does_not_relax_build_context_requirements() {
    let package = zip_entries(
        &[
            ("challenge.yaml", b"name: Test"),
            ("src/Dockerfile", b"FROM scratch"),
        ],
        zip::CompressionMethod::Stored,
    );
    let mut names = Vec::new();
    visit_package_files(&package, |name, _, _, data| {
        std::io::copy(data, &mut std::io::sink()).map_err(|error| error.to_string())?;
        names.push(name.to_owned());
        Ok(())
    })
    .unwrap();
    assert_eq!(names, ["challenge.yaml", "src/Dockerfile"]);
    assert!(zip_bytes_to_tar(&package, None).is_err());
    assert!(zip_bytes_to_tar(&package, Some("src")).is_ok());
    let bad = zip_entry("../outside", b"bad");
    assert!(visit_package_files(&bad, |_, _, _, _| Ok(())).is_err());
}

#[test]
fn archive_builds_use_buildkit_dockerfiles() {
    assert_eq!(
        ARCHIVE_BUILDER_VERSION,
        bollard::image::BuilderVersion::BuilderBuildKit
    );
}

#[tokio::test]
#[ignore = "requires a local Docker daemon with BuildKit"]
async fn buildkit_archive_transport_accepts_copy_chmod() {
    let archive = zip_entries(
        &[
            (
                "Dockerfile",
                b"FROM scratch\nCOPY --chmod=0555 payload /payload\n".as_slice(),
            ),
            ("payload", b"buildkit progress transport\n".as_slice()),
        ],
        zip::CompressionMethod::Stored,
    );

    verify_buildkit_archive(archive).await;
}

#[tokio::test]
#[ignore = "requires a local Docker daemon with BuildKit"]
async fn buildkit_accepts_checked_out_patch_revision() {
    use crate::services::ad::patches::{checkout::Checkout, revisions::SourceTree, PatchManifest};
    use std::collections::BTreeMap;
    use std::io::Read;

    let dockerfile = b"FROM scratch\nCOPY --chmod=0555 updated /payload\n";
    let original = zip_entry("Dockerfile", dockerfile);
    let candidate = zip_entries(
        &[("Dockerfile", dockerfile), ("updated", b"recovered source")],
        zip::CompressionMethod::Deflated,
    );
    let tree = SourceTree::prepare(&original, candidate.into(), &[]).unwrap();
    let mut checkout = Checkout::start(
        PatchManifest::from_record(&tree.manifest).unwrap(),
        &tree.oid,
        &original,
        &PatchManifest::from_zip(&original).unwrap().tree_id(),
        &BTreeMap::new(),
    )
    .unwrap();
    let rows = tree
        .storage_plan(&BTreeMap::new(), usize::MAX)
        .into_iter()
        .map(|blob| {
            (
                blob.oid.clone(),
                blob.deflated,
                blob.raw_size,
                blob.data.to_vec(),
            )
        })
        .collect();
    checkout.append_blobs(rows).unwrap();
    let mut archive = Vec::new();
    checkout
        .finish()
        .unwrap()
        .read_to_end(&mut archive)
        .unwrap();
    verify_buildkit_archive(archive).await;
}

async fn verify_buildkit_archive(archive: Vec<u8>) {
    let docker = Docker::connect_with_local_defaults().expect("local Docker client");
    let image = format!(
        "rsctf/diagnostic/buildkit-progress-test-{}:latest",
        uuid::Uuid::new_v4()
    );
    let outcome = build_from_context(&docker, &image, archive, None).await;
    let cleanup = docker
        .remove_image(
            &image,
            Some(bollard::image::RemoveImageOptions {
                force: false,
                noprune: false,
            }),
            None,
        )
        .await;

    assert_eq!(
        outcome.status,
        ChallengeBuildStatus::Success,
        "build log: {:?}",
        outcome.log
    );
    assert!(outcome
        .image_digest
        .as_deref()
        .is_some_and(crate::services::challenge_images::is_local_image_id));
    cleanup.expect("remove unique diagnostic image");
}

fn zip_entry(name: &str, data: &[u8]) -> Vec<u8> {
    zip_entries(&[(name, data)], zip::CompressionMethod::Deflated)
}

pub(super) fn zip_entries(entries: &[(&str, &[u8])], method: zip::CompressionMethod) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(method);
    for (name, data) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

#[test]
fn selected_build_context_accepts_bounded_large_handout_outside_subdir() {
    let handout = vec![0x5a; 40 * 1024 * 1024];
    let archive = zip_entries(
        &[
            ("src/Dockerfile", b"FROM scratch\n".as_slice()),
            ("dist/windows-build.zip", handout.as_slice()),
        ],
        zip::CompressionMethod::Stored,
    );

    let tar = zip_bytes_to_tar(&archive, Some("src")).unwrap();
    assert_eq!(tar_path(&tar, 0), "Dockerfile");
}

fn patch_uncompressed_size(archive: &mut [u8], declared_size: u32) {
    let declared_size = declared_size.to_le_bytes();
    for index in 0..archive.len().saturating_sub(4) {
        match archive[index..index + 4] {
            [0x50, 0x4b, 0x03, 0x04] if index + 26 <= archive.len() => {
                archive[index + 22..index + 26].copy_from_slice(&declared_size);
            }
            [0x50, 0x4b, 0x01, 0x02] if index + 28 <= archive.len() => {
                archive[index + 24..index + 28].copy_from_slice(&declared_size);
            }
            _ => {}
        }
    }
}

fn tar_field(field: &[u8]) -> &str {
    let end = field
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(field.len());
    std::str::from_utf8(&field[..end]).unwrap()
}

fn tar_path(tar: &[u8], offset: usize) -> String {
    let name = tar_field(&tar[offset..offset + 100]);
    let prefix = tar_field(&tar[offset + 345..offset + 500]);
    if prefix.is_empty() {
        name.to_string()
    } else {
        format!("{prefix}/{name}")
    }
}

fn tar_mode(tar: &[u8], offset: usize) -> u32 {
    u32::from_str_radix(tar_field(&tar[offset + 100..offset + 108]), 8).unwrap()
}

#[test]
fn image_lock_identity_normalizes_implicit_latest_and_docker_hub_aliases() {
    let expected = "docker.io/library/alpine:latest";
    assert_eq!(canonical_image_reference(Some("alpine")), expected);
    assert_eq!(canonical_image_reference(Some("alpine:latest")), expected);
    assert_eq!(canonical_image_reference(Some("library/alpine")), expected);
    assert_eq!(
        canonical_image_reference(Some("index.docker.io/library/alpine")),
        expected
    );
    assert_eq!(
        canonical_image_reference(Some("registry.example:5000/team/app")),
        "registry.example:5000/team/app:latest"
    );
    assert_eq!(
        canonical_image_reference(Some("ghcr.io/team/app:Release")),
        "ghcr.io/team/app:Release"
    );
}

#[test]
fn archive_build_policy_requires_one_explicit_split_docker_daemon() {
    assert_eq!(
        archive_build_rejection(RuntimeRole::All, ContainerBackendKind::Docker, false, false,),
        None
    );
    assert!(
        archive_build_rejection(RuntimeRole::Web, ContainerBackendKind::Docker, false, false,)
            .is_some()
    );
    assert_eq!(
        archive_build_rejection(RuntimeRole::Web, ContainerBackendKind::Docker, true, false,),
        None
    );
    assert!(archive_build_rejection(
        RuntimeRole::All,
        ContainerBackendKind::Kubernetes,
        true,
        false,
    )
    .is_some());
    assert!(
        archive_build_rejection(RuntimeRole::All, ContainerBackendKind::Docker, true, true,)
            .is_some()
    );
}

#[test]
fn terminal_publish_is_compare_and_swap_on_the_complete_definition() {
    assert!(PUBLISH_BUILD_OUTCOME_SQL.contains("build_image_digest = $4"));
    assert!(PUBLISH_BUILD_OUTCOME_SQL.contains("container_image IS NOT DISTINCT FROM $5"));
    assert!(
        PUBLISH_BUILD_OUTCOME_SQL.contains("original_archive_blob_path IS NOT DISTINCT FROM $6")
    );
    assert!(PUBLISH_BUILD_OUTCOME_SQL.contains("build_context_subdir IS NOT DISTINCT FROM $7"));
    assert!(UPSERT_IMAGE_OWNERSHIP_SQL
        .contains("ON CONFLICT (installation_scope, canonical_ref) DO UPDATE"));
    assert!(UPSERT_IMAGE_OWNERSHIP_SQL.contains("last_used_at_utc=CASE"));
}

#[test]
fn build_read_and_publication_reject_both_deletion_fences() {
    for sql in [BUILD_FINGERPRINT_SQL, PUBLISH_BUILD_OUTCOME_SQL] {
        assert!(sql.contains("challenge.deletion_pending = FALSE"));
        assert!(sql.contains("game.deletion_pending = FALSE"));
    }
}

#[test]
fn pulled_images_prefer_the_matching_portable_repository_digest() {
    let id = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let expected =
        "ghcr.io/team/app@sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    let inspected = bollard::models::ImageInspect {
        id: Some(id.to_string()),
        repo_digests: Some(vec![
            "ghcr.io/other/app@sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"
                .to_string(),
            expected.to_string(),
        ]),
        ..Default::default()
    };
    assert_eq!(
        immutable_image_reference(
            "ghcr.io/team/app:latest",
            &inspected,
            ImageOperation::RegistryPull,
            true,
        )
        .unwrap(),
        expected
    );
}

#[test]
fn portable_topology_never_falls_back_to_a_local_image_id() {
    let id = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let inspected = bollard::models::ImageInspect {
        id: Some(id.to_string()),
        ..Default::default()
    };
    assert!(immutable_image_reference(
        "registry.example/team/app:latest",
        &inspected,
        ImageOperation::RegistryPull,
        true,
    )
    .is_err());
    assert_eq!(
        immutable_image_reference(
            "rsctf/game/app:latest",
            &inspected,
            ImageOperation::ArchiveBuild,
            false,
        )
        .unwrap(),
        id
    );
}

#[test]
fn definition_edits_return_to_the_matching_unbuilt_state() {
    assert_eq!(
        invalidated_build_status(
            Some("registry.example/app:v2"),
            Some("archive-hash"),
            Some(".")
        ),
        ChallengeBuildStatus::Queued
    );
    assert_eq!(
        invalidated_build_status(Some("registry.example/app:v2"), None, Some(".")),
        ChallengeBuildStatus::Queued
    );
    assert_eq!(
        invalidated_build_status(Some("  "), Some("archive-hash"), Some(".")),
        ChallengeBuildStatus::NotApplicable
    );
    assert_eq!(
        invalidated_build_status(
            Some("registry.example/app:v2"),
            Some("audit-only-hash"),
            None
        ),
        ChallengeBuildStatus::Queued
    );
}

#[test]
fn build_archive_accepts_a_small_safe_zip() {
    let archive = zip_entry("Dockerfile", b"FROM scratch\n");
    let tar = zip_bytes_to_tar(&archive, None).unwrap();
    assert!(tar.len() >= 2 * 512);
    assert!(zip_bytes_to_tar(&archive, Some(".")).is_ok());
    assert!(zip_bytes_to_tar(&archive, Some("../escape")).is_err());
}

#[test]
fn repacking_source_does_not_change_the_build_context() {
    let files = [
        ("src/app", b"version 1".as_slice()),
        ("Dockerfile", b"FROM scratch"),
    ];
    let first = zip_entries(&files, zip::CompressionMethod::Stored);
    let second = zip_entries(&[files[1], files[0]], zip::CompressionMethod::Deflated);
    use crate::services::ad::patches::PatchManifest;
    assert!(PatchManifest::from_zip(&second)
        .unwrap()
        .changes_from(&PatchManifest::from_zip(&first).unwrap())
        .is_empty());
    assert_eq!(
        zip_bytes_to_tar(&first, None).unwrap(),
        zip_bytes_to_tar(&second, None).unwrap(),
    );
}

fn patch_zip(entries: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for &(name, bytes, mode) in entries {
        writer
            .start_file(
                name,
                zip::write::SimpleFileOptions::default().unix_permissions(mode),
            )
            .unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

#[test]
fn patch_tree_matches_git_sha256_for_nested_sources_and_executable_files() {
    use crate::services::ad::patches::PatchManifest;
    let zip = patch_zip(&[
        ("Dockerfile", b"FROM scratch\n", 0o644),
        ("app.js", b"flat", 0o644),
        ("app/run", b"script", 0o755),
        ("app/src/data", &[255, 0], 0o644),
    ]);
    // git init --object-format=sha256; git add .; git write-tree
    assert_eq!(
        PatchManifest::from_zip(&zip).unwrap().tree_id(),
        "2c69ab533fd523a0c51608033d1b32442978ea011d98d3f9862ea890277d4ab9"
    );
}

#[test]
fn patch_preview_reports_source_and_mode_changes_without_returning_file_contents() {
    use crate::services::ad::patches::{ChangeKind, PatchChange, PatchManifest};
    let current = patch_zip(&[
        ("Dockerfile", b"FROM scratch", 0o644),
        ("run", b"script", 0o644),
        ("old", b"", 0o644),
    ]);
    let candidate = patch_zip(&[
        ("run", b"script", 0o755),
        ("new", b"", 0o644),
        ("Dockerfile", b"FROM scratch\n", 0o644),
    ]);
    let changes = PatchManifest::from_zip(&candidate)
        .unwrap()
        .changes_from(&PatchManifest::from_zip(&current).unwrap());
    assert_eq!(
        changes,
        vec![
            PatchChange {
                path: "Dockerfile".into(),
                kind: ChangeKind::Modified
            },
            PatchChange {
                path: "new".into(),
                kind: ChangeKind::Added
            },
            PatchChange {
                path: "old".into(),
                kind: ChangeKind::Deleted
            },
            PatchChange {
                path: "run".into(),
                kind: ChangeKind::Modified
            },
        ]
    );
    assert!(PatchManifest::from_zip(&patch_zip(&[("missing", b"no Dockerfile", 0o644)])).is_err());
    assert!(PatchManifest::from_zip(&patch_zip(&[
        ("Dockerfile", b"FROM scratch", 0o644),
        ("src/.git/config", b"private metadata", 0o644)
    ]))
    .is_err());
}

#[test]
fn build_archive_rejects_a_file_also_used_as_a_parent_directory() {
    let archive = zip_entries(
        &[
            ("src/app", b"source"),
            ("src", b"conflict"),
            ("Dockerfile", b"FROM scratch"),
        ],
        zip::CompressionMethod::Stored,
    );
    assert!(zip_bytes_to_tar(&archive, None).is_err());
}

#[test]
fn build_archive_selects_reviewed_context_subdirectory() {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data, mode) in [
        ("challenge.yml", b"name: reviewed\n".as_slice(), 0o644),
        ("checker/run.py", b"print('check')\n".as_slice(), 0o755),
        ("src/Dockerfile", b"FROM scratch\n".as_slice(), 0o644),
        ("src/app", b"payload\n".as_slice(), 0o755),
    ] {
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .unix_permissions(mode);
        writer.start_file(name, options).unwrap();
        writer.write_all(data).unwrap();
    }
    let archive = writer.finish().unwrap().into_inner();
    let tar = zip_bytes_to_tar(&archive, Some("src")).unwrap();
    assert_eq!(tar_path(&tar, 0), "Dockerfile");
    assert_eq!(tar_path(&tar, 1024), "app");
    assert_eq!(tar_mode(&tar, 0), 0o644);
    assert_eq!(tar_mode(&tar, 1024), 0o755);
}

#[test]
fn build_archive_rejects_traversal_and_zip_bombs() {
    let traversal = zip_entry("../Dockerfile", b"FROM scratch\n");
    assert!(zip_bytes_to_tar(&traversal, None).is_err());

    let backslash_traversal = zip_entry("..\\Dockerfile", b"FROM scratch\n");
    assert!(zip_bytes_to_tar(&backslash_traversal, None).is_err());

    let parent_alias = zip_entry("context/../Dockerfile", b"FROM scratch\n");
    assert!(zip_bytes_to_tar(&parent_alias, None).is_err());

    let compressed_bomb = zip_entry("Dockerfile", &vec![0u8; 1024 * 1024]);
    assert!(zip_bytes_to_tar(&compressed_bomb, None)
        .unwrap_err()
        .contains("compression ratio"));
}

#[test]
fn build_archive_preserves_distinct_long_ustar_paths() {
    let prefix = "context".repeat(15);
    let first = format!("{prefix}/Dockerfile-a");
    let second = format!("{prefix}/Dockerfile-b");
    assert_eq!(&first.as_bytes()[..100], &second.as_bytes()[..100]);

    let archive = zip_entries(
        &[
            ("Dockerfile", b"FROM scratch\n"),
            (first.as_str(), b"a"),
            (second.as_str(), b"b"),
        ],
        zip::CompressionMethod::Stored,
    );
    let tar = zip_bytes_to_tar(&archive, None).unwrap();
    assert_eq!(tar_path(&tar, 1024), first);
    assert_eq!(tar_path(&tar, 2048), second);

    let unrepresentable = zip_entry(&"x".repeat(101), b"x");
    assert!(zip_bytes_to_tar(&unrepresentable, None)
        .unwrap_err()
        .contains("cannot be represented"));
}

#[test]
fn build_archive_rejects_forged_uncompressed_size() {
    let mut archive = zip_entries(
        &[("Dockerfile", b"FROM scratch\n")],
        zip::CompressionMethod::Stored,
    );
    patch_uncompressed_size(&mut archive, 1);
    assert!(zip_bytes_to_tar(&archive, None).is_err());
}
