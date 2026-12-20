use std::path::{Path, PathBuf};

use crate::app_state::SharedState;
use crate::utils::error::{AppError, AppResult};

use super::config::retention_days;

const MAX_RETENTION_SCAN_DIRECTORIES: usize = 100_000;
const EXPIRED_CAPTURE_IDS_SQL: &str = r#"
WITH candidates AS (
    SELECT DISTINCT id FROM unnest($1::integer[]) AS disk(id)
    UNION
    SELECT DISTINCT challenge_id FROM "TrafficCaptureFiles" WHERE local_file_id IS NOT NULL
)
SELECT candidate.id
  FROM candidates candidate
  LEFT JOIN "GameChallenges" challenge ON challenge.id = candidate.id
  LEFT JOIN "Games" game ON game.id = challenge.game_id
 WHERE challenge.id IS NULL
    OR game.end_time_utc < clock_timestamp() - ($2::bigint * interval '1 day')
 ORDER BY candidate.id LIMIT $3
"#;

fn capture_retention_candidates(root: &Path) -> AppResult<Vec<i32>> {
    match std::fs::symlink_metadata(root) {
        Ok(metadata) if metadata.is_dir() => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        _ => return Err(AppError::unavailable("Capture directory is unavailable")),
    }
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(AppError::internal(error.to_string())),
    };
    let mut candidates = Vec::new();
    for entry in entries.take(MAX_RETENTION_SCAN_DIRECTORIES) {
        let entry = entry.map_err(|error| AppError::internal(error.to_string()))?;
        let path = entry.path();
        let metadata = std::fs::symlink_metadata(&path)
            .map_err(|error| AppError::internal(error.to_string()))?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            continue;
        }
        let Some(challenge_id) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<i32>().ok())
            .filter(|id| *id > 0)
        else {
            continue;
        };
        candidates.push(challenge_id);
    }
    Ok(candidates)
}

/// Delete capture trees only after their game has been outside the configured
/// retention window. Numeric, regular directories under the fixed capture root
/// are the sole deletion targets; symlinks are never traversed.
pub(crate) async fn purge_expired_captures(state: &SharedState, batch: usize) -> AppResult<usize> {
    if batch == 0 {
        return Ok(0);
    }
    let root = PathBuf::from(&state.config.storage_root).join("capture");
    purge(state.pg(), &root, batch, retention_days()).await
}

pub(in crate::services::traffic) async fn purge(
    pool: &sqlx::PgPool,
    root: &Path,
    batch: usize,
    days: i64,
) -> AppResult<usize> {
    let scan_root = root.to_owned();
    let ids = tokio::task::spawn_blocking(move || capture_retention_candidates(&scan_root))
        .await
        .map_err(|error| AppError::internal(error.to_string()))??;
    let expired = sqlx::query_scalar::<_, i32>(EXPIRED_CAPTURE_IDS_SQL)
        .bind(&ids)
        .bind(days)
        .bind(batch.min(128) as i64)
        .fetch_all(pool)
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    // The local tree might already have been evicted or lost. Process stored
    // owners even when a complete scan found no remaining directories.
    let mut failed = false;
    for id in &expired {
        if crate::services::traffic::inventory::delete(pool, root, *id, None, None)
            .await
            .is_err()
        {
            failed = true;
        }
    }
    if failed {
        return Err(AppError::unavailable(
            "Capture retention could not finish all deletions",
        ));
    }
    Ok(expired.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retention_query_expires_deleted_challenges() {
        assert!(EXPIRED_CAPTURE_IDS_SQL.contains("challenge.id IS NULL"));
        assert!(EXPIRED_CAPTURE_IDS_SQL.contains("unnest($1::integer[])"));
    }
}
