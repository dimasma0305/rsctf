//! Private, per-installation source bytes for internal builds and checker preparation.
//! The caller owns the database reference or a staged upload. No public reads,
//! authorization decisions or mutable checkout paths are cached here.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use bytes::Bytes;
use tokio::sync::Semaphore;

use super::BlobStorage;
use crate::utils::{
    codec::sha256_hex,
    error::{AppError, AppResult},
    single_flight::coalesce,
    upload::SOURCE_ARCHIVE_BLOB_BYTES,
};

const RESIDENT_LIMIT: usize = 80 * 1024 * 1024;
const MAX_ENTRIES: usize = 8;
const REUSE_WINDOW: Duration = Duration::from_secs(120);
const READ_DEADLINE: Duration = Duration::from_secs(45);

struct Entry {
    hash: String,
    bytes: Bytes,
    inserted: Instant,
}

pub(crate) struct SourceArchives {
    storage: Arc<dyn BlobStorage>,
    // Only bounded metadata and reference-count operations under this mutex.
    // No storage, hashing, async work or per-request byte copies.
    recent: Mutex<VecDeque<Entry>>,
    fills: Arc<Semaphore>,
    limit: usize,
}

impl SourceArchives {
    pub(crate) fn new(storage: Arc<dyn BlobStorage>) -> Self {
        Self {
            storage,
            recent: Mutex::default(),
            fills: Arc::new(Semaphore::new(2)),
            limit: RESIDENT_LIMIT,
        }
    }

    fn recent(&self, hash: &str) -> Option<Bytes> {
        let mut entries = self
            .recent
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        entries.retain(|entry| entry.inserted.elapsed() < REUSE_WINDOW);
        let index = entries.iter().position(|entry| entry.hash == hash)?;
        let entry = entries.remove(index)?;
        let bytes = entry.bytes.clone();
        entries.push_back(entry);
        Some(bytes)
    }

    fn remember(&self, hash: String, bytes: Bytes) {
        if bytes.len() > self.limit {
            return;
        }
        let mut entries = self
            .recent
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        entries.retain(|entry| entry.hash != hash && entry.inserted.elapsed() < REUSE_WINDOW);
        let mut total = entries.iter().map(|entry| entry.bytes.len()).sum::<usize>() + bytes.len();
        while entries.len() >= MAX_ENTRIES || total > self.limit {
            let Some(old) = entries.pop_front() else {
                return;
            };
            total -= old.bytes.len();
        }
        entries.push_back(Entry {
            hash,
            bytes,
            inserted: Instant::now(),
        });
    }

    pub(crate) async fn load(&self, hash: &str) -> AppResult<Bytes> {
        self.checked_load(hash, false).await
    }

    /// A live policy comparison or a newly staged publication must verify
    /// the actual persisted body, even if the previous copy has the same size.
    pub(crate) async fn verify_stored(&self, hash: &str) -> AppResult<Bytes> {
        self.checked_load(hash, true).await
    }

    async fn checked_load(&self, hash: &str, refresh: bool) -> AppResult<Bytes> {
        if hash.len() != 64
            || !hash
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err(AppError::bad_request("Invalid source archive identity"));
        }
        tokio::time::timeout(READ_DEADLINE, self.read(hash, refresh))
            .await
            .map_err(|_| AppError::unavailable("Source archive read timed out"))?
    }

    async fn read(&self, hash: &str, refresh: bool) -> AppResult<Bytes> {
        let _flight = coalesce(&format!("private-source:{hash}")).await;
        if refresh {
            self.recent
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .retain(|entry| entry.hash != hash);
        } else if let Some(bytes) = self.recent(hash) {
            // A warm replica must not hide missing objects after a delete or
            // incomplete restore. The durable owner is still checked by callers.
            match self.storage.size(hash).await {
                Ok(size) if size == bytes.len() as u64 => return Ok(bytes),
                _ => {
                    self.recent
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .retain(|entry| entry.hash != hash);
                    return Err(AppError::unavailable("Source archive is unavailable"));
                }
            }
        }
        let permit = self
            .fills
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| AppError::unavailable("Source archive loader stopped"))?;
        let bytes = self
            .storage
            .load_bounded(hash, SOURCE_ARCHIVE_BLOB_BYTES)
            .await
            .map_err(|_| AppError::unavailable("Source archive is unavailable"))?;
        let expected = hash.to_owned();
        let verified = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            if bytes.is_empty()
                || bytes.len() > SOURCE_ARCHIVE_BLOB_BYTES
                || sha256_hex(&bytes) != expected
            {
                return Err(AppError::unavailable("Source archive failed verification"));
            }
            // Trim excess vector capacity before charging the cache.
            Ok(Bytes::from(bytes.into_boxed_slice().into_vec()))
        })
        .await
        .map_err(|_| AppError::unavailable("Source archive verification interrupted"))??;
        self.remember(hash.to_owned(), verified.clone());
        Ok(verified)
    }
}

#[cfg(test)]
mod tests;
