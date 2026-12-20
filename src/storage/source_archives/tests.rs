#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use crate::storage::{LocalBlobStorage, S3BlobStorage, StoredBlob};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use uuid::Uuid;

#[tokio::test]
async fn concurrent_reads_share_a_verified_buffer_and_fail_closed_after_deletion() {
    let root = std::env::temp_dir().join(format!("archive-cache-{}", Uuid::new_v4()));
    let storage = Arc::new(LocalBlobStorage::new(&root));
    let first = SourceArchives::new(storage.clone());
    let hash = storage.store("source", b"fixture").await.unwrap().hash;
    let (left, right) = tokio::join!(first.load(&hash), first.load(&hash));
    let left = left.unwrap();
    let right = right.unwrap();
    assert_eq!(left.as_ptr(), right.as_ptr());
    assert_eq!(&left[..], b"fixture");
    storage.delete(&hash).await.unwrap();
    assert!(first.load(&hash).await.is_err());
    assert!(first.recent(&hash).is_none());
    // The reader that already owned a snapshot can finish after teardown.
    assert_eq!(&right[..], b"fixture");

    let path = root.join(&hash[..2]).join(&hash[2..4]).join(&hash);
    tokio::fs::create_dir_all(path.parent().unwrap())
        .await
        .unwrap();
    tokio::fs::write(&path, b"changed").await.unwrap();
    assert!(first.load(&hash).await.is_err());
    assert!(first.recent(&hash).is_none());
    tokio::fs::write(&path, b"fixture").await.unwrap();
    assert_eq!(first.load(&hash).await.unwrap(), left);
    tokio::fs::write(&path, b"partial").await.unwrap();
    assert_eq!(first.load(&hash).await.unwrap(), left);
    assert!(first.verify_stored(&hash).await.is_err());
    assert!(first.recent(&hash).is_none());
    let cold = SourceArchives::new(storage);
    assert!(cold.load(&hash).await.is_err());
    tokio::fs::write(&path, b"fixture").await.unwrap();
    assert_eq!(first.verify_stored(&hash).await.unwrap(), left);
    tokio::fs::write(&path, b"short").await.unwrap();
    assert!(first.load(&hash).await.is_err());
    for invalid in ["", "..", &hash[..63], &"z".repeat(64)] {
        assert!(first.load(invalid).await.is_err());
    }
    tokio::fs::remove_dir_all(root).await.unwrap();
}

#[tokio::test]
async fn source_cache_enforces_byte_entry_and_reuse_limits() {
    let root = std::env::temp_dir().join(format!("archive-eviction-{}", Uuid::new_v4()));
    let storage = Arc::new(LocalBlobStorage::new(&root));
    let mut reader = SourceArchives::new(storage.clone());
    reader.limit = 8;
    let a = storage.store("a", b"aaaa").await.unwrap().hash;
    let b = storage.store("b", b"bbbb").await.unwrap().hash;
    let c = storage.store("c", b"cccc").await.unwrap().hash;
    for hash in [&a, &b, &a, &c] {
        reader.load(hash).await.unwrap();
    }
    assert!(reader.recent(&a).is_some());
    assert!(reader.recent(&b).is_none());
    assert!(reader.recent(&c).is_some());
    let large = storage.store("large", b"123456789").await.unwrap().hash;
    assert_eq!(reader.load(&large).await.unwrap().len(), 9);
    assert!(reader.recent(&large).is_none());

    reader.limit = RESIDENT_LIMIT;
    for n in 0..=MAX_ENTRIES {
        let hash = storage.store("small", &[n as u8]).await.unwrap().hash;
        reader.load(&hash).await.unwrap();
    }
    let expired = {
        let mut entries = reader.recent.lock().unwrap();
        assert_eq!(entries.len(), MAX_ENTRIES);
        let entry = entries.front_mut().unwrap();
        entry.inserted -= REUSE_WINDOW;
        entry.hash.clone()
    };
    assert!(reader.recent(&expired).is_none());
    tokio::fs::remove_dir_all(root).await.unwrap();
}

struct MeteredReader {
    inner: S3BlobStorage,
    metadata: AtomicU64,
    bodies: AtomicU64,
    transferred: AtomicU64,
}

#[async_trait::async_trait]
impl BlobStorage for MeteredReader {
    async fn store(&self, _: &str, _: &[u8]) -> AppResult<StoredBlob> {
        panic!("a reader cannot write")
    }

    async fn load(&self, _: &str) -> AppResult<Vec<u8>> {
        panic!("unbounded read")
    }

    async fn size(&self, hash: &str) -> AppResult<u64> {
        self.metadata.fetch_add(1, Relaxed);
        self.inner.size(hash).await
    }

    async fn load_bounded(&self, hash: &str, max: usize) -> AppResult<Vec<u8>> {
        let bytes = self.inner.load_bounded(hash, max).await?;
        self.bodies.fetch_add(1, Relaxed);
        self.transferred.fetch_add(bytes.len() as u64, Relaxed);
        Ok(bytes)
    }

    async fn delete(&self, _: &str) -> AppResult<()> {
        panic!("a reader cannot delete")
    }

    async fn exists(&self, hash: &str) -> bool {
        self.inner.exists(hash).await
    }
}

async fn measure_reads(storage: &Arc<MeteredReader>, hash: &str, data: &[u8], warm: bool) {
    const RUNS: usize = 20;
    let cache = SourceArchives::new(storage.clone());
    if warm {
        cache.load(hash).await.unwrap();
    }
    let before = storage.bodies.load(Relaxed);
    let sizes = storage.metadata.load(Relaxed);
    let transferred = storage.transferred.load(Relaxed);
    let mut elapsed = [0_u128; RUNS];
    for duration in &mut elapsed {
        let reader = SourceArchives::new(storage.clone());
        let start = Instant::now();
        let bytes = if warm { &cache } else { &reader }
            .load(hash)
            .await
            .unwrap();
        *duration = start.elapsed().as_micros();
        assert_eq!(bytes.as_ref(), data);
    }
    elapsed.sort_unstable();
    let bodies = storage.bodies.load(Relaxed) - before;
    let size_calls = storage.metadata.load(Relaxed) - sizes;
    let payload = storage.transferred.load(Relaxed) - transferred;
    assert_eq!(bodies, if warm { 0 } else { RUNS as u64 });
    assert_eq!(size_calls, if warm { RUNS as u64 } else { 0 });
    assert_eq!(payload, bodies * data.len() as u64);
    println!(
        "{}",
        serde_json::json!({
            "fixture": "source-archive", "warm": warm, "reads": RUNS,
            "storedBytes": data.len(), "payloadBytes": payload,
            "boundedLoads": bodies, "sizeCalls": size_calls,
            "p50Us": elapsed[RUNS / 2 - 1], "p95Us": elapsed[RUNS * 95 / 100 - 1]
        })
    );
}

#[tokio::test]
#[ignore = "requires a disposable S3-compatible endpoint via RSCTF_S3_*"]
async fn source_archive_s3_peer_eviction_delete_and_restore() {
    let endpoint = || Arc::new(S3BlobStorage::try_from_env().unwrap().unwrap());
    let publisher = endpoint();
    let peer = SourceArchives::new(endpoint());
    let mut evicting = SourceArchives::new(endpoint());
    evicting.limit = 1;
    let storage = Arc::new(MeteredReader {
        inner: S3BlobStorage::try_from_env().unwrap().unwrap(),
        metadata: AtomicU64::default(),
        bodies: AtomicU64::default(),
        transferred: AtomicU64::default(),
    });
    let data = Uuid::new_v4().as_bytes().repeat(65536);
    let hash = publisher.store("fixture", &data).await.unwrap().hash;
    measure_reads(&storage, &hash, &data, false).await;
    measure_reads(&storage, &hash, &data, true).await;
    let cold = peer.load(&hash).await.unwrap();
    assert_eq!(&cold[..], data.as_slice());
    assert_eq!(peer.load(&hash).await.unwrap().as_ptr(), cold.as_ptr());
    assert_eq!(evicting.load(&hash).await.unwrap(), cold);
    assert!(evicting.recent(&hash).is_none());
    publisher.delete(&hash).await.unwrap();
    assert!(peer.load(&hash).await.is_err());
    assert_eq!(publisher.store("fixture", &data).await.unwrap().hash, hash);
    assert_eq!(peer.load(&hash).await.unwrap(), cold);
    publisher.delete(&hash).await.unwrap();
}
