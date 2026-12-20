//! Private publication of closed capture files. A publisher never holds
//! inventory or database admission while hashing or uploading a body.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use super::{
    commit, database_error, locked_transaction, upsert_files_in, valid_capture_name, validate_ids,
    InventoryFile,
};
use crate::app_state::SharedState;
use crate::services::blob_refs::{self, StagedBlob};
use crate::storage::{BlobStorage, FileUpload};
use crate::utils::error::{AppError, AppResult};
use chrono::{DateTime, Utc};
use sqlx::PgPool;
use std::path::{Path, PathBuf};
use std::time::Duration;
use uuid::Uuid;

pub(super) const MAX_BYTES: i64 = 512 * 1024 * 1024;
const PUBLICATION_TIME: Duration = Duration::from_secs(120);

pub(in crate::services::traffic) fn publish_enabled(storage: &dyn BlobStorage) -> bool {
    if !matches!(
        std::env::var("RSCTF_CAPTURE_PUBLISH_CLOSED").as_deref(),
        Ok("true" | "1")
    ) {
        return false;
    }
    if !storage.is_object_store() {
        tracing::warn!("closed capture publication requires S3 storage, retaining working files");
        return false;
    }
    true
}

pub(super) async fn register(pool: &PgPool, file: InventoryFile, path: &Path) -> AppResult<()> {
    let mut tx = locked_transaction(pool).await?;
    if !matches_file(path, file.size_bytes, file.modified_at).await? {
        // A rotation or monitor deletion already removed the file.
        return commit(tx).await;
    }
    upsert_files_in(&mut tx, std::slice::from_ref(&file)).await?;
    sqlx::query(
        r#"UPDATE "TrafficCaptureFiles"
        SET closed_id = $1, publish_after_utc = clock_timestamp()
        WHERE challenge_id = $2 AND participation_id = $3 AND file_name = $4
          AND closed_id IS NULL AND local_file_id IS NULL
          AND size_bytes = $5 AND modified_at_utc = $6"#,
    )
    .bind(Uuid::new_v4())
    .bind(file.challenge_id)
    .bind(file.participation_id)
    .bind(&file.file_name)
    .bind(file.size_bytes)
    .bind(file.modified_at)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    commit(tx).await
}

fn same_file(metadata: &std::fs::Metadata, size: i64, time: DateTime<Utc>) -> bool {
    metadata.is_file()
        && metadata.len() == size as u64
        && metadata.modified().is_ok_and(|mtime| {
            DateTime::<Utc>::from(mtime).timestamp_micros() == time.timestamp_micros()
        })
}

async fn matches_file(path: &Path, size: i64, time: DateTime<Utc>) -> AppResult<bool> {
    match tokio::fs::symlink_metadata(path).await {
        Ok(metadata) => Ok(same_file(&metadata, size, time)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(unavailable()),
    }
}

fn unavailable() -> AppError {
    AppError::unavailable("Closed capture is unavailable")
}

#[derive(sqlx::FromRow)]
struct Claim {
    closed_id: Uuid,
    challenge_id: i32,
    participation_id: i32,
    file_name: String,
    size_bytes: i64,
    modified_at_utc: DateTime<Utc>,
    publish_after_utc: DateTime<Utc>,
}

async fn claim(pool: &PgPool) -> AppResult<Option<Claim>> {
    // One database statement per attempt. The lease timestamp is also the
    // compare-and-swap token. Interrupted work becomes claimable after expiry.
    sqlx::query_as(
        r#"WITH candidate AS (
          SELECT closed_id FROM "TrafficCaptureFiles"
           WHERE local_file_id IS NULL AND publish_after_utc <= clock_timestamp()
             AND closed_id IS NOT NULL
           ORDER BY publish_after_utc, closed_id LIMIT 1 FOR UPDATE SKIP LOCKED
        )
        UPDATE "TrafficCaptureFiles" f
           SET publish_after_utc = clock_timestamp() + interval '3 minutes'
          FROM candidate WHERE f.closed_id = candidate.closed_id
        RETURNING f.closed_id, f.challenge_id, f.participation_id,
                  f.file_name, f.size_bytes, f.modified_at_utc, f.publish_after_utc"#,
    )
    .fetch_optional(pool)
    .await
    .map_err(database_error)
}

impl Claim {
    async fn source_path(&self, root: &Path) -> AppResult<PathBuf> {
        validate_ids(self.challenge_id, self.participation_id)?;
        if !valid_capture_name(&self.file_name) || !(1..=MAX_BYTES).contains(&self.size_bytes) {
            return Err(unavailable());
        }
        let challenge = root.join(self.challenge_id.to_string());
        let directory = challenge.join(self.participation_id.to_string());
        for part in [root, challenge.as_path(), directory.as_path()] {
            if !tokio::fs::symlink_metadata(part)
                .await
                .map_err(|_| unavailable())?
                .is_dir()
            {
                return Err(unavailable());
            }
        }
        Ok(directory.join(&self.file_name))
    }

    async fn stage(
        &self,
        pool: &PgPool,
        storage: &dyn BlobStorage,
        path: &Path,
    ) -> AppResult<StagedBlob> {
        let mut options = tokio::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK);
        let file = options.open(path).await.map_err(|_| unavailable())?;
        let metadata = file.metadata().await.map_err(|_| unavailable())?;
        if !same_file(&metadata, self.size_bytes, self.modified_at_utc) {
            return Err(unavailable());
        }
        let input = FileUpload::prepare(file, self.size_bytes as u64).await?;
        if input.size != self.size_bytes as u64 {
            return Err(unavailable());
        }
        blob_refs::stage_capture(
            pool,
            storage,
            Uuid::new_v4(),
            &format!("capture:{}", self.closed_id),
            input,
        )
        .await
    }

    async fn finish(&self, pool: &PgPool, path: &Path, stage: &StagedBlob) -> AppResult<()> {
        let mut tx = locked_transaction(pool).await?;
        if !matches_file(path, self.size_bytes, self.modified_at_utc).await?
            || stage.blob.size != self.size_bytes
            || stage.owner_scope != format!("capture:{}", self.closed_id)
        {
            return Err(unavailable());
        }
        let file_id = blob_refs::publish_staged_blob(&mut tx, stage).await?;
        let update = sqlx::query(
            r#"UPDATE "TrafficCaptureFiles"
              SET local_file_id = $1, publish_after_utc = NULL
            WHERE closed_id = $2 AND publish_after_utc = $3
              AND publish_after_utc > clock_timestamp() AND local_file_id IS NULL
              AND size_bytes = $4 AND modified_at_utc = $5
              AND challenge_id = $6 AND participation_id = $7 AND file_name = $8"#,
        )
        .bind(file_id)
        .bind(self.closed_id)
        .bind(self.publish_after_utc)
        .bind(self.size_bytes)
        .bind(self.modified_at_utc)
        .bind(self.challenge_id)
        .bind(self.participation_id)
        .bind(&self.file_name)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
        if update.rows_affected() != 1 {
            return Err(AppError::conflict("Capture publication ownership changed"));
        }
        // The inventory row is the durable receipt. There is no public
        // operation ID or replay surface for an internal capture upload.
        sqlx::query(
            r#"DELETE FROM "BlobStagingOperations"
            WHERE operation_id = $1 AND state = 'Published' AND published_owner_scope = $2"#,
        )
        .bind(stage.operation_id)
        .bind(&stage.owner_scope)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
        commit(tx).await
    }
}

async fn publish_one(pool: &PgPool, storage: &dyn BlobStorage, root: &Path) -> AppResult<bool> {
    let Some(item) = claim(pool).await? else {
        return Ok(false);
    };
    let path = item.source_path(root).await?;
    let stage = item.stage(pool, storage, &path).await?;
    if let Err(error) = item.finish(pool, &path, &stage).await {
        // Published objects are protected even if the commit reply was lost.
        let _ = blob_refs::discard_unpublished_stage(pool, storage, &stage).await;
        return Err(error);
    }
    Ok(true)
}

pub(in crate::services::traffic) async fn run_publisher(state: SharedState) {
    let root = Path::new(&state.config.storage_root).join("capture");
    loop {
        match tokio::time::timeout(
            PUBLICATION_TIME,
            publish_one(state.pg(), state.storage.as_ref(), &root),
        )
        .await
        {
            Ok(Ok(true)) => continue,
            Ok(Ok(false)) => {}
            _ => tracing::warn!("closed capture publication deferred until the next lease"),
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

#[cfg(test)]
pub(super) mod tests;
