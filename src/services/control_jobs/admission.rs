use std::time::Duration;

use uuid::Uuid;

use super::{
    database_error, get_by_operation, ControlJobKind, ControlJobModel, ADMISSION_LOCK_KEY,
    MAX_OPERATION_ALIASES_PER_JOB,
};
use crate::utils::error::{AppError, AppResult};

pub(super) const TEAM_FULL: &str =
    "Your team is at its limit for service changes. Try again when one finishes.";

/// Keep the original image, backend and operation ID pinned while earlier
/// service changes finish. Each attempt releases its transaction before we sleep.
#[allow(clippy::too_many_arguments)]
pub async fn enqueue(
    pool: &sqlx::PgPool,
    kind: ControlJobKind,
    scope_key: &str,
    game_id: i32,
    challenge_id: Option<i32>,
    operation_id: Uuid,
    fingerprint: &str,
    input: serde_json::Value,
) -> AppResult<ControlJobModel> {
    super::validate_enqueue(scope_key, fingerprint, &input)?;
    let attempt = |payload| {
        super::enqueue_once(
            pool,
            kind,
            scope_key,
            game_id,
            challenge_id,
            operation_id,
            fingerprint,
            payload,
        )
    };
    if matches!(
        kind,
        ControlJobKind::AdActivate | ControlJobKind::AdRollback | ControlJobKind::AdReset
    ) {
        // Brief lock contention and full team slots are transient. Keep hard
        // event/global limits, conflicting requests and other failures immediate.
        for delay_ms in [100, 300, 700, 1_400, 2_000, 2_000] {
            match attempt(input.clone()).await {
                Err(AppError::RetryableUnavailable { title, .. })
                    if title == super::ADMISSION_BUSY_MESSAGE || title == TEAM_FULL =>
                {
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                }
                result => return result,
            }
        }
    }
    attempt(input).await
}

pub(super) enum Busy {
    SameOperation,
    OtherOperation,
}

/// Mark an in-flight service operation before taking the global capacity lock.
/// Both locks leave with the transaction, including on cancellation. No replica
/// waits on a database lock or treats ownership as proof of a committed job.
pub(super) async fn try_admit(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    kind: ControlJobKind,
    operation_id: Uuid,
) -> AppResult<Option<Busy>> {
    if matches!(
        kind,
        ControlJobKind::AdActivate | ControlJobKind::AdRollback | ControlJobKind::AdReset
    ) && !crate::utils::single_flight::try_acquire_transaction_advisory_lock(
        transaction,
        &format!("ad-service-operation:{operation_id}"),
    )
    .await?
    {
        return Ok(Some(Busy::SameOperation));
    }
    let admitted: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock($1)")
        .bind(ADMISSION_LOCK_KEY)
        .fetch_one(&mut **transaction)
        .await
        .map_err(database_error)?;
    Ok((!admitted).then_some(Busy::OtherOperation))
}

/// A simultaneous exact retry can observe the short deployment-wide admission
/// fence before the winning transaction commits. Recover it without retaining
/// a pool connection or joining an unbounded advisory-lock waiter queue.
pub(super) async fn recover_exact_after_busy(
    pool: &sqlx::PgPool,
    kind: ControlJobKind,
    scope_key: &str,
    operation_id: Uuid,
    fingerprint: &str,
    busy: Busy,
) -> AppResult<Option<ControlJobModel>> {
    // Only a known concurrent submission of this operation gets the longer
    // commit window. Keep the normal 35 ms overload policy for other work.
    let delays_ms: &[u64] = match busy {
        Busy::SameOperation => &[0, 5, 10, 20, 40, 80, 160, 320, 365],
        Busy::OtherOperation => &[0, 5, 10, 20],
    };
    for &delay in delays_ms {
        if delay != 0 {
            tokio::time::sleep(Duration::from_millis(delay)).await;
        } else {
            tokio::task::yield_now().await;
        }
        let Some(job) = get_by_operation(pool, operation_id).await? else {
            continue;
        };
        let same_request = job.kind == kind.as_str()
            && job.scope_key == scope_key
            && (job.fingerprint == fingerprint || kind == ControlJobKind::SecurityDerivation);
        if !same_request {
            return Err(AppError::conflict(
                "Idempotency-Key was already used for a different operation",
            ));
        }
        return Ok(Some(job));
    }
    Ok(None)
}

pub(super) async fn attach_operation_alias(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    job_id: Uuid,
    operation_id: Uuid,
) -> AppResult<()> {
    let aliases: i64 =
        sqlx::query_scalar(r#"SELECT COUNT(*) FROM "ControlPlaneJobOperations" WHERE job_id = $1"#)
            .bind(job_id)
            .fetch_one(&mut **transaction)
            .await
            .map_err(database_error)?;
    if aliases >= MAX_OPERATION_ALIASES_PER_JOB {
        return Err(AppError::overloaded(
            "This control-plane job has reached its retry-alias bound",
            2,
        ));
    }
    sqlx::query(
        r#"INSERT INTO "ControlPlaneJobOperations" (operation_id, job_id)
            VALUES ($1, $2)"#,
    )
    .bind(operation_id)
    .bind(job_id)
    .execute(&mut **transaction)
    .await
    .map_err(database_error)?;
    Ok(())
}
