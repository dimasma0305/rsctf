#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use crate::services::traffic::inventory;
use crate::storage::LocalBlobStorage;

pub(in crate::services::traffic::inventory) async fn lost_owner(
    pool: &PgPool,
    peer: &dyn BlobStorage,
    root: &Path,
    path: &Path,
    hash: &str,
) {
    let object = sqlx::query_as::<_, Object>(
        r#"SELECT c.closed_id, f.hash, c.size_bytes, c.modified_at_utc
        FROM "TrafficCaptureFiles" c JOIN "Files" f ON f.id=c.local_file_id WHERE f.hash=$1"#,
    )
    .bind(hash)
    .fetch_one(pool)
    .await
    .unwrap();
    let limits = capture_limits();
    tokio::fs::remove_file(path).await.unwrap();
    let temp = fetch(peer, root, &object, limits).await.unwrap();
    inventory::delete(pool, root, 7, Some(21), None)
        .await
        .unwrap();
    assert!(finish(pool, path.to_owned(), object, temp, limits)
        .await
        .is_err());
    assert!(!path.exists());
}

#[tokio::test]
async fn corrupt_bodies_and_existing_files_never_publish() {
    let root = std::env::temp_dir().join(format!("capture-copy-{}", Uuid::new_v4()));
    tokio::fs::create_dir(&root).await.unwrap();
    let store_root = root.join("blobs");
    let storage = LocalBlobStorage::new(&store_root);
    let hash = storage
        .store("capture.pcap", b"fixture")
        .await
        .unwrap()
        .hash;
    let body = store_root.join(&hash[..2]).join(&hash[2..4]).join(&hash);
    let object = Object {
        closed_id: Uuid::new_v4(),
        hash,
        size_bytes: 7,
        modified_at_utc: Utc::now(),
    };
    let limits = LiveCaptureLimits {
        free_space_floor_bytes: 0,
        ..Default::default()
    };
    tokio::fs::write(&body, b"changed").await.unwrap();
    assert!(fetch(&storage, &root, &object, limits).await.is_err());
    tokio::fs::write(&body, b"short").await.unwrap();
    assert!(fetch(&storage, &root, &object, limits).await.is_err());
    tokio::fs::write(&body, b"fixture").await.unwrap();
    let target = root.join("7/21/sample.pcap");
    let small = LiveCaptureLimits {
        max_directory_bytes: 6,
        ..limits
    };
    assert!(fetch(&storage, &root, &object, small).await.is_err());
    let temp = fetch(&storage, &root, &object, limits).await.unwrap();
    tokio::fs::create_dir_all(target.parent().unwrap())
        .await
        .unwrap();
    tokio::fs::write(&target, b"live").await.unwrap();
    assert!(publish(temp, &target, &object, limits).is_err());
    assert_eq!(tokio::fs::read(&target).await.unwrap(), b"live");
    #[cfg(unix)]
    {
        let temp = fetch(&storage, &root, &object, limits).await.unwrap();
        let link = root.join("7/21/symlink.pcap");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(publish(temp, &link, &object, limits).is_err());
        assert_eq!(tokio::fs::read(&target).await.unwrap(), b"live");
    }
    tokio::fs::remove_dir_all(root).await.unwrap();
}
