//! Distinguish a committed outcome from a cancellation, stale lease or
//! superseding input. Only the first may count as a finished retry.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Transition {
    Published,
    Cancelled,
    Superseded,
}

pub async fn complete(
    pool: &sqlx::PgPool,
    id: Uuid,
    lease_token: Uuid,
    input_revision: i32,
    result: Value,
) -> AppResult<bool> {
    Ok(success(pool, id, lease_token, input_revision, result).await? != Transition::Superseded)
}

pub async fn fail(
    pool: &sqlx::PgPool,
    id: Uuid,
    lease_token: Uuid,
    input_revision: i32,
    error: &str,
) -> AppResult<bool> {
    Ok(failure(pool, id, lease_token, input_revision, error).await? != Transition::Superseded)
}

pub(super) async fn success(
    pool: &sqlx::PgPool,
    id: Uuid,
    lease_token: Uuid,
    input_revision: i32,
    result: Value,
) -> AppResult<Transition> {
    if serde_json::to_vec(&result)
        .map_err(|error| AppError::internal(error.to_string()))?
        .len()
        > MAX_RESULT_BYTES
    {
        return Err(AppError::internal("control-job result exceeds its bound"));
    }
    let affected = sqlx::query(
        r#"UPDATE "ControlPlaneJobs"
              SET status = 2, result = $3, error = NULL,
                  progress_current = progress_total,
                  lease_token = NULL, lease_expires_at_utc = NULL,
                  updated_at_utc = clock_timestamp(),
                  finished_at_utc = clock_timestamp()
            WHERE id = $1 AND status = 1 AND lease_token = $2
              AND input_revision = $4
              AND (kind NOT IN ('AdReset','AdRollback','AdActivate') OR lease_expires_at_utc > clock_timestamp())
              AND cancel_requested_at_utc IS NULL"#,
    )
    .bind(id)
    .bind(lease_token)
    .bind(result)
    .bind(input_revision)
    .execute(pool)
    .await
    .map_err(database_error)?
    .rows_affected();
    if affected == 1 {
        return Ok(Transition::Published);
    }
    if finish_cancellation(pool, id, lease_token).await? {
        return Ok(Transition::Cancelled);
    }
    // A stronger trigger merged while this pass ran. Relinquish the lease and
    // leave the same durable job queued for exactly one newer generation.
    sqlx::query(
        r#"UPDATE "ControlPlaneJobs"
              SET status = 0, lease_token = NULL, lease_expires_at_utc = NULL,
                  updated_at_utc = clock_timestamp()
            WHERE id = $1 AND status = 1 AND lease_token = $2
              AND input_revision <> $3"#,
    )
    .bind(id)
    .bind(lease_token)
    .bind(input_revision)
    .execute(pool)
    .await
    .map_err(database_error)?;
    Ok(Transition::Superseded)
}

pub(super) async fn failure(
    pool: &sqlx::PgPool,
    id: Uuid,
    lease_token: Uuid,
    input_revision: i32,
    error: &str,
) -> AppResult<Transition> {
    let mut error = error.to_owned();
    while error.len() > MAX_ERROR_BYTES {
        error.pop();
    }
    let affected = sqlx::query(
        r#"UPDATE "ControlPlaneJobs"
              SET status = 3, error = $3, result = NULL,
                  lease_token = NULL, lease_expires_at_utc = NULL,
                  updated_at_utc = clock_timestamp(),
                  finished_at_utc = clock_timestamp()
            WHERE id = $1 AND status = 1 AND lease_token = $2
              AND input_revision = $4
              AND (kind NOT IN ('AdReset','AdRollback','AdActivate') OR lease_expires_at_utc > clock_timestamp())
              AND cancel_requested_at_utc IS NULL"#,
    )
    .bind(id)
    .bind(lease_token)
    .bind(error)
    .bind(input_revision)
    .execute(pool)
    .await
    .map_err(database_error)?
    .rows_affected();
    if affected == 1 {
        return Ok(Transition::Published);
    }
    if finish_cancellation(pool, id, lease_token).await? {
        return Ok(Transition::Cancelled);
    }
    sqlx::query(
        r#"UPDATE "ControlPlaneJobs"
              SET status = 0, error = NULL, lease_token = NULL,
                  lease_expires_at_utc = NULL, updated_at_utc = clock_timestamp()
            WHERE id = $1 AND status = 1 AND lease_token = $2
              AND input_revision <> $3"#,
    )
    .bind(id)
    .bind(lease_token)
    .bind(input_revision)
    .execute(pool)
    .await
    .map_err(database_error)?;
    Ok(Transition::Superseded)
}
