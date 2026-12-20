//! Bounded recovery of a missing working copy. Authorization stays on the
//! existing monitor endpoints. A private hash never becomes a client URL.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use super::{
    commit, database_error, locked_transaction, objects::MAX_BYTES, valid_capture_name,
    validate_ids,
};
use crate::app_state::SharedState;
use crate::services::traffic::{
    capture::capture_limits, CaptureDiskReservation, LiveCaptureLimits,
};
use crate::storage::BlobStorage;
use crate::utils::error::{AppError, AppResult};
use chrono::{DateTime, Utc};
use futures::StreamExt;
use nix::fcntl::{Flock, FlockArg};
use sqlx::PgPool;
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{io::AsyncWriteExt, sync::Semaphore};
use uuid::Uuid;

static RESTORE_SLOTS: Semaphore = Semaphore::const_new(2);

fn unavailable() -> AppError {
    AppError::unavailable("Stored capture is temporarily unavailable")
}

fn missing() -> AppError {
    AppError::not_found("Capture not found")
}

#[derive(sqlx::FromRow)]
struct Object {
    closed_id: Uuid,
    hash: String,
    size_bytes: i64,
    modified_at_utc: DateTime<Utc>,
}

struct Temporary {
    path: PathBuf,
    lock: Flock<fs::File>,
    _space: CaptureDiskReservation,
}

impl Drop for Temporary {
    fn drop(&mut self) {
        let path = self.path.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn_blocking(move || {
                let _ = fs::remove_file(path);
            });
        }
    }
}

fn ensure_directory(path: &Path) -> AppResult<()> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(error)
            if error.kind() == ErrorKind::AlreadyExists
                && fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir()) =>
        {
            Ok(())
        }
        _ => Err(unavailable()),
    }
}

fn temporary(root: &Path, bytes: u64, limits: LiveCaptureLimits) -> AppResult<Temporary> {
    ensure_directory(root)?;
    let staging = root.join(".uploads");
    ensure_directory(&staging)?;
    let space = CaptureDiskReservation::reserve(&staging, limits.free_space_floor_bytes, bytes)?;
    let path = staging.join(format!("{}.upload", Uuid::new_v4()));
    let mut options = fs::OpenOptions::new();
    options.create_new(true).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(&path).map_err(|_| unavailable())?;
    let lock = Flock::lock(file, FlockArg::LockExclusiveNonblock).map_err(|_| unavailable())?;
    Ok(Temporary {
        path,
        lock,
        _space: space,
    })
}

async fn fetch(
    storage: &dyn BlobStorage,
    root: &Path,
    object: &Object,
    limits: LiveCaptureLimits,
) -> AppResult<Temporary> {
    let bytes = object.size_bytes as u64;
    if !(1..=MAX_BYTES).contains(&object.size_bytes)
        || bytes > limits.max_directory_bytes
        || storage
            .size(&object.hash)
            .await
            .map_err(|_| unavailable())?
            != bytes
    {
        return Err(unavailable());
    }
    let root = root.to_owned();
    let temp = tokio::task::spawn_blocking(move || temporary(&root, bytes, limits))
        .await
        .map_err(|_| unavailable())??;
    let mut output = tokio::fs::File::from_std(temp.lock.try_clone().map_err(|_| unavailable())?);
    let mut stream = storage
        .stream_range(&object.hash, 0..bytes)
        .await
        .map_err(|_| unavailable())?;
    let mut remaining = bytes;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| unavailable())?;
        remaining = remaining
            .checked_sub(chunk.len() as u64)
            .ok_or_else(unavailable)?;
        output.write_all(&chunk).await.map_err(|_| unavailable())?;
    }
    if remaining != 0 {
        return Err(unavailable());
    }
    output.flush().await.map_err(|_| unavailable())?;
    // Reuse the bounded background hash pass. Verify the actual file before
    // making any bytes visible to readers or the inventory scan.
    let checked = crate::storage::FileUpload::prepare(output, bytes)
        .await
        .map_err(|_| unavailable())?;
    if checked.size != bytes || checked.hash != object.hash {
        return Err(unavailable());
    }
    Ok(temp)
}

fn publish(
    temp: Temporary,
    path: &Path,
    object: &Object,
    limits: LiveCaptureLimits,
) -> AppResult<()> {
    let directory = path.parent().ok_or_else(unavailable)?;
    let challenge = directory.parent().ok_or_else(unavailable)?;
    let root = challenge.parent().ok_or_else(unavailable)?;
    ensure_directory(root)?;
    ensure_directory(challenge)?;
    ensure_directory(directory)?;
    // Recovery must never rotate another file to make room.
    let mut bytes = object.size_bytes as u64;
    let mut files = 1;
    let entries = fs::read_dir(directory).map_err(|_| unavailable())?;
    for (index, item) in entries.enumerate() {
        if index >= 4096 {
            return Err(unavailable());
        }
        let item = item.map_err(|_| unavailable())?;
        if !item.file_name().to_str().is_some_and(valid_capture_name) {
            continue;
        }
        let metadata = fs::symlink_metadata(item.path()).map_err(|_| unavailable())?;
        if !metadata.is_file() {
            return Err(unavailable());
        }
        if item.path() == path {
            // Another writer won. Never accept the file just because its
            // length matches, or overwrite a file we did not create.
            return Err(AppError::overloaded("Capture changed during recovery", 1));
        }
        files += 1;
        bytes = bytes.saturating_add(metadata.len());
    }
    if bytes > limits.max_directory_bytes || files > limits.max_directory_files {
        return Err(AppError::unavailable(
            "Capture recovery exceeds the working storage budget",
        ));
    }
    temp.lock
        .set_modified(object.modified_at_utc.into())
        .map_err(|_| unavailable())?;
    fs::hard_link(&temp.path, path).map_err(|_| unavailable())
}

async fn finish(
    pool: &PgPool,
    path: PathBuf,
    object: Object,
    temp: Temporary,
    limits: LiveCaptureLimits,
) -> AppResult<()> {
    let mut tx = locked_transaction(pool).await?;
    let owned = sqlx::query_scalar::<_, bool>(
        r#"SELECT EXISTS (
        SELECT 1 FROM "TrafficCaptureFiles" c JOIN "Files" f ON f.id=c.local_file_id
         WHERE c.closed_id=$1 AND f.hash=$2 AND f.reference_count>0 AND c.size_bytes=$3
    )"#,
    )
    .bind(object.closed_id)
    .bind(&object.hash)
    .bind(object.size_bytes)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    if !owned {
        return Err(missing());
    }
    // Cancellation cannot release the cross-replica deletion fence while a
    // blocking filesystem operation is still capable of linking the file.
    let tx = tokio::task::spawn_blocking(move || {
        publish(temp, &path, &object, limits)?;
        Ok::<_, AppError>(tx)
    })
    .await
    .map_err(|_| unavailable())??;
    commit(tx).await
}

async fn directory_exists(path: &Path) -> AppResult<bool> {
    match tokio::fs::symlink_metadata(path).await {
        Ok(meta) if meta.is_dir() => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        _ => Err(unavailable()),
    }
}

pub(crate) async fn cleanup_restores(state: &SharedState) -> AppResult<()> {
    let root = Path::new(&state.config.storage_root).join("capture");
    if directory_exists(&root).await? && directory_exists(&root.join(".uploads")).await? {
        state
            .capture_restore_files
            .purge_abandoned_uploads()
            .await?;
    }
    Ok(())
}

pub(crate) async fn working_path(
    state: &SharedState,
    challenge: i32,
    participation: i32,
    name: &str,
) -> AppResult<PathBuf> {
    let root = Path::new(&state.config.storage_root).join("capture");
    resolve(
        state.pg(),
        state.storage.as_ref(),
        &root,
        challenge,
        participation,
        name,
    )
    .await
}

pub(super) async fn resolve(
    pool: &PgPool,
    storage: &dyn BlobStorage,
    root: &Path,
    challenge: i32,
    participation: i32,
    name: &str,
) -> AppResult<PathBuf> {
    validate_ids(challenge, participation)?;
    if !valid_capture_name(name) {
        return Err(missing());
    }
    let parent = root.join(challenge.to_string());
    let directory = parent.join(participation.to_string());
    let path = directory.join(name);
    for part in [root, parent.as_path(), directory.as_path()] {
        if !directory_exists(part).await? {
            break;
        }
    }
    match tokio::fs::symlink_metadata(&path).await {
        Ok(meta) if meta.is_file() => return Ok(path),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        _ => return Err(missing()),
    }
    let object = sqlx::query_as::<_, Object>(
        r#"SELECT c.closed_id, f.hash, c.size_bytes, c.modified_at_utc
        FROM "TrafficCaptureFiles" c JOIN "Files" f ON f.id=c.local_file_id
        WHERE c.challenge_id=$1 AND c.participation_id=$2 AND c.file_name=$3
          AND c.closed_id IS NOT NULL AND c.size_bytes=f.file_size AND f.reference_count>0"#,
    )
    .bind(challenge)
    .bind(participation)
    .bind(name)
    .fetch_optional(pool)
    .await
    .map_err(database_error)?
    .ok_or_else(missing)?;
    let _flight =
        crate::utils::single_flight::try_coalesce(&format!("capture:{}", object.closed_id))
            .ok_or_else(|| AppError::overloaded("Capture recovery is already in progress", 2))?;
    let _permit = RESTORE_SLOTS
        .try_acquire()
        .map_err(|_| AppError::overloaded("Capture recovery is busy", 2))?;
    let limits = capture_limits();
    let temp = tokio::time::timeout(
        Duration::from_secs(120),
        fetch(storage, root, &object, limits),
    )
    .await
    .map_err(|_| unavailable())??;
    finish(pool, path.clone(), object, temp, limits).await?;
    Ok(path)
}

#[cfg(test)]
pub(super) mod tests;
