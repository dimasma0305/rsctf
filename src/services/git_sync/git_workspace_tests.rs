#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::super::super::testing::TestRoot;
use super::*;

fn limits() -> CheckoutLimits {
    CheckoutLimits {
        content: 1024,
        file: 1024,
        metadata: 1024,
    }
}

fn abandon(mut workspace: Workspace) -> PathBuf {
    drop(workspace.lease.take());
    std::mem::take(&mut workspace.root)
}

#[test]
fn capacity_includes_all_reservations_and_safety_margin_without_overflow() {
    assert!(require_space(RESERVE + 300, 100, 200).is_ok());
    let error = require_space(RESERVE + 299, 100, 200)
        .unwrap_err()
        .to_string();
    assert!(error.contains("free disk space"));
    assert!(require_space(u64::MAX - 1, u64::MAX, 1).is_err());
}

#[tokio::test]
async fn crash_cleanup_requires_marker_binding_identity_and_inactive_writer() {
    let root = TestRoot::new();
    let checkout = root.path().join("24");
    let mut workspace = Workspace::create(&checkout, limits()).await.unwrap();
    let stage_root = workspace.root.clone();
    std::fs::create_dir(&workspace.tree).unwrap();
    std::fs::write(workspace.tree.join("partial"), "partial clone").unwrap();
    assert!(
        cleanup(&checkout).await.is_err(),
        "active writer lease must prevent removal"
    );
    assert!(stage_root.exists());
    cleanup(&root.path().join("25")).await.unwrap();
    assert!(
        stage_root.exists(),
        "different binding cannot reclaim this workspace"
    );
    drop(workspace.lease.take());
    let stage_root = abandon(workspace);
    assert_eq!(
        abandoned_checkouts(root.path()).await.unwrap(),
        vec![checkout.clone()]
    );
    cleanup(&checkout).await.unwrap();
    assert!(!stage_root.exists());
}

#[tokio::test]
async fn cleanup_never_follows_symlinks_or_deletes_unmarked_directories() {
    let root = TestRoot::new();
    let checkout = root.path().join("24");
    let outside = root.path().join("unrelated");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("keep"), "keep").unwrap();
    let unmarked = root
        .path()
        .join(format!("{PREFIX}{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir(&unmarked).unwrap();
    let link = root
        .path()
        .join(format!("{PREFIX}{}", uuid::Uuid::new_v4().simple()));
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    let workspace = Workspace::create(&checkout, limits()).await.unwrap();
    std::os::unix::fs::symlink(&outside, &workspace.tree).unwrap();
    let owned = abandon(workspace);
    cleanup(&checkout).await.unwrap();
    assert!(!owned.exists());
    assert!(link.symlink_metadata().is_ok());
    assert!(unmarked.is_dir());
    assert_eq!(
        std::fs::read_to_string(outside.join("keep")).unwrap(),
        "keep"
    );
}

#[tokio::test]
async fn public_or_mismatched_markers_are_not_trusted() {
    let root = TestRoot::new();
    let checkout = root.path().join("24");
    let stage_root = abandon(Workspace::create(&checkout, limits()).await.unwrap());
    std::fs::set_permissions(
        stage_root.join("owner.json"),
        std::fs::Permissions::from_mode(0o644),
    )
    .unwrap();
    cleanup(&checkout).await.unwrap();
    assert!(stage_root.exists());
    std::fs::set_permissions(
        stage_root.join("owner.json"),
        std::fs::Permissions::from_mode(0o600),
    )
    .unwrap();
    let mut identity = owner(&stage_root).unwrap();
    identity.checkout = root.path().join("25");
    std::fs::write(
        stage_root.join("owner.json"),
        serde_json::to_vec(&identity).unwrap(),
    )
    .unwrap();
    cleanup(&checkout).await.unwrap();
    assert!(stage_root.exists());
    identity.checkout = checkout.clone();
    identity.id = uuid::Uuid::new_v4();
    std::fs::write(
        stage_root.join("owner.json"),
        serde_json::to_vec(&identity).unwrap(),
    )
    .unwrap();
    cleanup(&checkout).await.unwrap();
    assert!(stage_root.exists());
}

#[tokio::test]
async fn atomic_exchange_keeps_new_live_generation_and_reclaims_retired_tree() {
    let root = TestRoot::new();
    let checkout = root.path().join("24");
    std::fs::create_dir(&checkout).unwrap();
    std::fs::write(checkout.join("old"), "old").unwrap();
    let mut stage = Workspace::create(&checkout, limits()).await.unwrap();
    std::fs::create_dir(&stage.tree).unwrap();
    std::fs::write(stage.tree.join("new"), "new").unwrap();
    stage.publish().await.unwrap();
    let stage_root = abandon(stage);
    cleanup(&checkout).await.unwrap();
    assert!(checkout.join("new").is_file());
    assert!(!checkout.join("old").exists());
    assert!(!stage_root.exists());
}

#[tokio::test]
async fn inherited_writer_descriptor_blocks_cleanup_after_parent_closes() {
    let root = TestRoot::new();
    let checkout = root.path().join("24");
    let mut stage = Workspace::create(&checkout, limits()).await.unwrap();
    let writer = stage.lease.as_ref().unwrap().try_clone().unwrap();
    drop(stage.lease.take());
    let stage_root = abandon(stage);
    assert!(cleanup(&checkout).await.is_err());
    assert!(stage_root.exists());
    drop(writer);
    cleanup(&checkout).await.unwrap();
    assert!(!stage_root.exists());
}
