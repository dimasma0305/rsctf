//! Called from the disposable inventory PostgreSQL fixture.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use crate::services::traffic::inventory::{self, reconcile, restore};
use crate::storage::LocalBlobStorage;

async fn refs(pool: &PgPool, hash: &str) -> i64 {
    sqlx::query_scalar(r#"SELECT reference_count FROM "Files" WHERE hash=$1"#)
        .bind(hash)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn close(pool: &PgPool, root: &Path, name: &str, payload: &[u8]) -> PathBuf {
    let path = root.join("7/21").join(name);
    tokio::fs::create_dir_all(path.parent().unwrap())
        .await
        .unwrap();
    tokio::fs::write(&path, payload).await.unwrap();
    let file = InventoryFile::from_path(7, 21, &path).unwrap();
    register(pool, file, &path).await.unwrap();
    path
}

async fn reconcile_pending_closes(pool: &PgPool, root: &Path, original: &Path) {
    let identity: Uuid = sqlx::query_scalar(
        r#"SELECT closed_id FROM "TrafficCaptureFiles" WHERE challenge_id=7
           AND participation_id=21 AND file_name='closed.pcap'"#,
    )
    .fetch_one(pool)
    .await
    .unwrap();
    let changed = close(pool, root, "changed.pcap", b"old bytes").await;
    let missing = close(pool, root, "missing.pcap", b"removed").await;
    tokio::fs::write(&changed, b"new").await.unwrap();
    tokio::fs::remove_file(missing).await.unwrap();
    inventory::mark_reconcile_required(pool).await.unwrap();
    reconcile::reconcile_once(pool, root).await.unwrap();
    let rows: Vec<(String, Option<Uuid>, i64)> = sqlx::query_as(
        r#"SELECT file_name, closed_id, size_bytes FROM "TrafficCaptureFiles"
           WHERE challenge_id=7 AND participation_id=21 ORDER BY file_name"#,
    )
    .fetch_all(pool)
    .await
    .unwrap();
    let size = tokio::fs::metadata(original).await.unwrap().len() as i64;
    assert_eq!(
        rows,
        vec![
            ("changed.pcap".into(), None, 3),
            ("closed.pcap".into(), Some(identity), size),
        ]
    );
    let totals: (i32, i64) = sqlx::query_as(
        r#"SELECT file_count, total_bytes FROM "TrafficCaptureBuckets"
           WHERE challenge_id=7 AND participation_id=21"#,
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(totals, (2, size + 3));
    inventory::delete(pool, root, 7, Some(21), Some("changed.pcap"))
        .await
        .unwrap();
}

pub(in crate::services::traffic::inventory) async fn capture_lifecycle(pool: &PgPool, root: &Path) {
    for sql in crate::migrations::CAPTURE_STAGE_TEST_SQL {
        sqlx::raw_sql(sql).execute(pool).await.unwrap();
    }
    sqlx::raw_sql(
        r#"
        CREATE TABLE "Attachments" (local_file_id INTEGER);
        CREATE TABLE "AdServiceSnapshots" (local_file_id INTEGER);
        CREATE TABLE "AspNetUsers" (avatar_hash TEXT);
        CREATE TABLE "Games" (poster_hash TEXT, id INTEGER, end_time_utc TIMESTAMPTZ);
        CREATE TABLE "Configs" (config_key TEXT, value TEXT);
        ALTER TABLE "Participations" ADD COLUMN writeup_id INTEGER;
        ALTER TABLE "GameChallenges" ADD COLUMN original_archive_blob_path TEXT;
    "#,
    )
    .execute(pool)
    .await
    .unwrap();

    let storage = LocalBlobStorage::new(root.join("objects"));
    let peer = LocalBlobStorage::new(root.join("objects"));
    // Reconciliation alone must never assume a writer has finished.
    assert!(claim(pool).await.unwrap().is_none());
    let name = "closed.pcap";
    let bytes = b"synthetic immutable fixture";
    let path = close(pool, root, name, bytes).await;
    reconcile_pending_closes(pool, root, &path).await;

    let first = claim(pool).await.unwrap().unwrap();
    assert!(claim(pool).await.unwrap().is_none());
    let stage = first.stage(pool, &storage, &path).await.unwrap();
    // Simulate interruption between remote storage and the DB owner write.
    sqlx::query(
        r#"UPDATE "TrafficCaptureFiles" SET publish_after_utc=now()-interval '1 second'
        WHERE closed_id=$1"#,
    )
    .bind(first.closed_id)
    .execute(pool)
    .await
    .unwrap();
    let retry = claim(pool).await.unwrap().unwrap();
    assert_eq!(first.closed_id, retry.closed_id);
    assert!(first.finish(pool, &path, &stage).await.is_err());
    assert_eq!(refs(pool, &stage.blob.hash).await, 0);
    let fresh = retry.stage(pool, &peer, &path).await.unwrap();
    retry.finish(pool, &path, &fresh).await.unwrap();
    blob_refs::discard_unpublished_stage(pool, &storage, &stage)
        .await
        .unwrap();
    let hash = &fresh.blob.hash;
    assert_eq!(refs(pool, hash).await, 1);
    assert!(!blob_refs::purge_if_unreferenced(pool, &peer, hash)
        .await
        .unwrap());
    // Same bytes in another capture retain one additional owner.
    close(pool, root, "second.pcap", bytes).await;
    assert!(publish_one(pool, &storage, root).await.unwrap());
    assert_eq!(refs(pool, hash).await, 2);
    assert!(!blob_refs::release_by_hash(pool, hash).await.unwrap().found);
    assert_eq!(refs(pool, hash).await, 2);
    inventory::delete(pool, root, 7, Some(21), Some("second.pcap"))
        .await
        .unwrap();
    assert_eq!(refs(pool, hash).await, 1);

    tokio::fs::remove_file(&path).await.unwrap();
    inventory::mark_reconcile_required(pool).await.unwrap();
    reconcile::reconcile_once(pool, root).await.unwrap();
    assert_eq!(refs(pool, hash).await, 1);
    assert!(inventory::archive_file_names(pool, root, 7, 21, 1)
        .await
        .is_err());
    let names = inventory::archive_file_names(pool, root, 7, 21, 1024)
        .await
        .unwrap();
    assert_eq!(names, vec![name]);
    assert!(restore::resolve(pool, &peer, root, 7, 22, name)
        .await
        .is_err());
    let recovered = restore::resolve(pool, &peer, root, 7, 21, name)
        .await
        .unwrap();
    assert_eq!(tokio::fs::read(&recovered).await.unwrap(), bytes);

    // Deletion after upload but before publication cannot reacquire the file.
    let race = close(pool, root, "race.pcap", bytes).await;
    let lost = claim(pool).await.unwrap().unwrap();
    let pending = lost.stage(pool, &storage, &race).await.unwrap();
    inventory::delete(pool, root, 7, Some(21), Some("race.pcap"))
        .await
        .unwrap();
    // Even a new file at the same path is a different writer-close identity.
    close(pool, root, "race.pcap", bytes).await;
    assert!(lost.finish(pool, &race, &pending).await.is_err());
    blob_refs::discard_unpublished_stage(pool, &storage, &pending)
        .await
        .unwrap();
    assert_eq!(refs(pool, hash).await, 1);
    restore::tests::lost_owner(pool, &peer, root, &path, hash).await;
    assert_eq!(refs(pool, hash).await, 0);
    assert!(blob_refs::purge_if_unreferenced(pool, &storage, hash)
        .await
        .unwrap());
    assert!(!peer.exists(hash).await);
    assert!(restore::resolve(pool, &peer, root, 7, 21, name)
        .await
        .is_err());

    // Retention must include an object even if the whole working tree is gone.
    use crate::services::traffic::capture::purge_test_captures;
    close(pool, root, name, bytes).await;
    assert!(publish_one(pool, &storage, root).await.unwrap());
    tokio::fs::remove_dir_all(root.join("7")).await.unwrap();
    sqlx::query(r#"INSERT INTO "Games" (id,end_time_utc) VALUES (3,now()-interval '2 days')"#)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(purge_test_captures(pool, root, 8, 14).await.unwrap(), 0);
    assert_eq!(refs(pool, hash).await, 1);
    assert_eq!(purge_test_captures(pool, root, 8, 1).await.unwrap(), 1);
    assert_eq!(refs(pool, hash).await, 0);
    assert_eq!(
        blob_refs::purge_pending(pool, &storage, 16).await.unwrap(),
        1
    );
    assert!(!peer.exists(hash).await);
}
