//! Eviction and explicit removal serialize on the same inventory fence as
//! the final cache link. No storage backend requests are made under this lock.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use super::{
    commit, database_error, locked_transaction, mark_reconcile_required,
    mark_reconcile_required_after_failure, valid_capture_name, validate_ids,
};
use crate::services::traffic::{invalidate_inspection_directory, invalidate_inspection_path};
use crate::utils::error::{AppError, AppResult};
use sqlx::PgPool;
use std::path::Path;

pub(crate) async fn delete(
    pool: &PgPool,
    root: &Path,
    challenge: i32,
    participation: Option<i32>,
    name: Option<&str>,
) -> AppResult<()> {
    let names = name.map(str::to_owned).into_iter().collect::<Vec<_>>();
    mark_reconcile_required(pool).await?;
    let result = remove(pool, root, challenge, participation, &names).await;
    if result.is_err() {
        mark_reconcile_required_after_failure(pool).await;
    }
    result
}

async fn directory(path: &Path) -> AppResult<()> {
    match tokio::fs::symlink_metadata(path).await {
        Ok(metadata) if metadata.is_dir() => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => Err(AppError::unavailable("Capture directory is unavailable")),
    }
}

pub(super) async fn remove(
    pool: &PgPool,
    root: &Path,
    challenge: i32,
    participation: Option<i32>,
    names: &[String],
) -> AppResult<()> {
    validate_ids(challenge, participation.unwrap_or(1))?;
    if (!names.is_empty() && participation.is_none())
        || names.iter().any(|name| !valid_capture_name(name))
    {
        return Err(AppError::bad_request("Invalid capture deletion scope"));
    }
    let mut tx = locked_transaction(pool).await?;
    directory(root).await?;
    let mut dir = root.join(challenge.to_string());
    directory(&dir).await?;
    if let Some(id) = participation {
        dir.push(id.to_string());
        directory(&dir).await?;
    }
    if names.is_empty() {
        invalidate_inspection_directory(&dir);
        if let Err(error) = tokio::fs::remove_dir_all(&dir).await {
            if error.kind() != std::io::ErrorKind::NotFound {
                return Err(AppError::unavailable(
                    "Could not remove the capture directory",
                ));
            }
        }
    } else {
        for name in names {
            let path = dir.join(name);
            invalidate_inspection_path(&path);
            if let Err(error) = tokio::fs::remove_file(&path).await {
                if error.kind() != std::io::ErrorKind::NotFound {
                    return Err(AppError::unavailable("Could not remove the capture file"));
                }
            }
        }
    }
    // The inventory trigger updates bucket totals and releases each owned
    // object once. Never delete through the generic by-hash storage API.
    sqlx::query(
        r#"DELETE FROM "TrafficCaptureFiles"
        WHERE challenge_id=$1 AND ($2::int IS NULL OR participation_id=$2)
          AND (cardinality($3::text[])=0 OR file_name=ANY($3))"#,
    )
    .bind(challenge)
    .bind(participation)
    .bind(names)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    commit(tx).await
}
