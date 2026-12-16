//! Durable admission and lease primitives for slow operator mutations.
//! Routes enqueue before scanning data or touching a runtime. A partial unique
//! index coalesces concurrent intent for one scope across replicas, while an
//! opaque operation id makes lost-response recovery deterministic.

use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::FromRow;
use uuid::Uuid;

use crate::app_state::{SharedState, SharedState as StateHandle};
use crate::utils::error::{AppError, AppResult};

#[path = "control_jobs/cancellation.rs"]
mod cancellation;
pub use cancellation::request as request_cancellation;
pub(crate) use cancellation::{finish as finish_cancellation, requested as cancellation_requested};
#[path = "control_jobs/admission.rs"]
mod admission;
pub use admission::enqueue;
#[path = "control_jobs/execution.rs"]
mod execution;
#[path = "control_jobs/supervisor.rs"]
mod supervisor;
pub use supervisor::{kick, start};
#[path = "control_jobs/lookup.rs"]
mod lookup;
pub use lookup::{get_ad_reset_for_participation, latest_for_game};
#[path = "control_jobs/security_derivation.rs"]
mod security_derivation;
pub use security_derivation::request as request_security_derivation;

const MAX_ACTIVE_JOBS: i64 = 256;
const MAX_ACTIVE_RESETS_PER_GAME: i64 = 32;
const MAX_ACTIVE_RESETS_PER_PARTICIPATION: i64 = 2;
const MAX_OPERATION_ALIASES_PER_JOB: i64 = 64;
const MAX_SCOPE_BYTES: usize = 256;
const MAX_INPUT_BYTES: usize = 16 * 1024;
const MAX_RESULT_BYTES: usize = 64 * 1024;
const MAX_ERROR_BYTES: usize = 4 * 1024;
pub(crate) const CONTROL_JOB_EXECUTION_BUDGET_SECONDS: u64 = 14 * 60;
const TERMINAL_RETENTION_DAYS: i32 = 7;
const MAX_PURGE_BATCH: i64 = 256;
const ADMISSION_LOCK_KEY: i64 = 0x5253_4354_464A_4F42;
const ADMISSION_BUSY_MESSAGE: &str = "Control-plane admission is busy; retry the same operation";

const PURGE_TERMINAL_SQL: &str = r#"WITH expired AS (
    SELECT id FROM "ControlPlaneJobs"
     WHERE status IN (2, 3, 4)
       AND finished_at_utc < clock_timestamp() - make_interval(days => $1)
     ORDER BY finished_at_utc, id
     FOR UPDATE SKIP LOCKED LIMIT $2
)
DELETE FROM "ControlPlaneJobs" job
 USING expired WHERE job.id = expired.id"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlJobKind {
    ChallengeBuild,
    BuildBatch,
    VariantGeneration,
    SecurityDerivation,
    WorkloadRollout,
    AdReconcile,
    AdReset,
    AdRollback,
    AdActivate,
    ImagePreflight,
    CompetitionResume,
}

impl ControlJobKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ChallengeBuild => "ChallengeBuild",
            Self::BuildBatch => "BuildBatch",
            Self::VariantGeneration => "VariantGeneration",
            Self::SecurityDerivation => "SecurityDerivation",
            Self::WorkloadRollout => "WorkloadRollout",
            Self::AdReconcile => "AdReconcile",
            Self::AdReset => "AdReset",
            Self::AdRollback => "AdRollback",
            Self::AdActivate => "AdActivate",
            Self::ImagePreflight => "ImagePreflight",
            Self::CompetitionResume => "CompetitionResume",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub enum ControlJobStatus {
    Queued,
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

impl ControlJobStatus {
    fn from_i16(value: i16) -> AppResult<Self> {
        match value {
            0 => Ok(Self::Queued),
            1 => Ok(Self::Running),
            2 => Ok(Self::Succeeded),
            3 => Ok(Self::Failed),
            4 => Ok(Self::Cancelled),
            _ => Err(AppError::internal("invalid stored control-job status")),
        }
    }
}

#[derive(Clone, Debug, FromRow)]
struct JobRow {
    error_session_hash: Option<String>,
    error_request_id: Option<Uuid>,
    id: Uuid,
    kind: String,
    scope_key: String,
    game_id: i32,
    challenge_id: Option<i32>,
    operation_id: Uuid,
    fingerprint: String,
    input: Value,
    input_revision: i32,
    status: i16,
    progress_current: i32,
    progress_total: i32,
    result: Option<Value>,
    error: Option<String>,
    lease_token: Option<Uuid>,
    cancel_requested_at_utc: Option<DateTime<Utc>>,
    created_at_utc: DateTime<Utc>,
    updated_at_utc: DateTime<Utc>,
    finished_at_utc: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ControlJobModel {
    pub id: Uuid,
    pub kind: String,
    pub scope_key: String,
    pub game_id: i32,
    pub challenge_id: Option<i32>,
    pub operation_id: Uuid,
    pub fingerprint: String,
    pub status: ControlJobStatus,
    pub progress_current: i32,
    pub progress_total: i32,
    pub requested_generation: i32,
    pub result: Option<Value>,
    pub error: Option<String>,
    pub cancellation_requested: bool,
    /// Unix milliseconds.
    #[serde(with = "crate::utils::datetime::millis")]
    #[schema(value_type = i64)]
    pub created_at_utc: DateTime<Utc>,
    /// Unix milliseconds.
    #[serde(with = "crate::utils::datetime::millis")]
    #[schema(value_type = i64)]
    pub updated_at_utc: DateTime<Utc>,
    /// Unix milliseconds, or null before completion.
    #[serde(with = "crate::utils::datetime::millis_opt")]
    #[schema(value_type = Option<i64>)]
    pub finished_at_utc: Option<DateTime<Utc>>,
}

impl TryFrom<JobRow> for ControlJobModel {
    type Error = AppError;

    fn try_from(row: JobRow) -> Result<Self, Self::Error> {
        Ok(Self {
            id: row.id,
            kind: row.kind,
            scope_key: row.scope_key,
            game_id: row.game_id,
            challenge_id: row.challenge_id,
            operation_id: row.operation_id,
            fingerprint: row.fingerprint,
            status: ControlJobStatus::from_i16(row.status)?,
            progress_current: row.progress_current,
            progress_total: row.progress_total,
            requested_generation: row.input_revision,
            result: row.result,
            error: row.error,
            cancellation_requested: row.cancel_requested_at_utc.is_some(),
            created_at_utc: row.created_at_utc,
            updated_at_utc: row.updated_at_utc,
            finished_at_utc: row.finished_at_utc,
        })
    }
}

#[derive(Clone, Debug)]
pub struct ClaimedControlJob {
    pub error_session_hash: Option<String>,
    pub error_request_id: Option<Uuid>,
    pub model: ControlJobModel,
    pub input: Value,
    pub lease_token: Uuid,
    pub input_revision: i32,
}

const JOB_COLUMNS: &str = r#"id, kind, scope_key, game_id, challenge_id, error_request_id, error_session_hash,
 operation_id, fingerprint, input, input_revision, status, progress_current, progress_total,
 result, error, lease_token, cancel_requested_at_utc, created_at_utc,
 updated_at_utc, finished_at_utc"#;
const JOB_COLUMNS_QUALIFIED: &str = r#"job.id, job.kind, job.scope_key, job.game_id, job.error_request_id, job.error_session_hash,
 job.challenge_id, job.operation_id, job.fingerprint, job.input, job.input_revision,
 job.status, job.progress_current, job.progress_total, job.result, job.error,
 job.lease_token, job.cancel_requested_at_utc, job.created_at_utc,
 job.updated_at_utc, job.finished_at_utc"#;

fn validate_enqueue(scope_key: &str, fingerprint: &str, input: &Value) -> AppResult<()> {
    if scope_key.is_empty() || scope_key.len() > MAX_SCOPE_BYTES {
        return Err(AppError::bad_request(
            "control-job scope must contain 1 to 256 bytes",
        ));
    }
    if fingerprint.len() != 64 || !fingerprint.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(AppError::bad_request(
            "control-job fingerprint must be a SHA-256 hex value",
        ));
    }
    let input_len = serde_json::to_vec(input)
        .map_err(|error| AppError::bad_request(error.to_string()))?
        .len();
    if input_len > MAX_INPUT_BYTES {
        return Err(AppError::bad_request("control-job input is too large"));
    }
    Ok(())
}

fn database_error(error: sqlx::Error) -> AppError {
    AppError::internal(error.to_string())
}

pub(crate) fn fingerprint(value: &impl serde::Serialize) -> AppResult<String> {
    let bytes = serde_json::to_vec(value)
        .map_err(|error| AppError::internal(format!("control-job fingerprint failed: {error}")))?;
    let encoded = String::from_utf8(bytes)
        .map_err(|_| AppError::internal("control-job input was not UTF-8 JSON"))?;
    Ok(crate::utils::codec::sha256_str(&encoded))
}

fn is_unique_violation(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .and_then(|error| error.code())
        .is_some_and(|code| code == "23505")
}

fn can_coalesce_active(
    kind: ControlJobKind,
    active_fingerprint: &str,
    requested_fingerprint: &str,
) -> bool {
    active_fingerprint == requested_fingerprint
        || matches!(
            kind,
            ControlJobKind::SecurityDerivation
                | ControlJobKind::AdReconcile
                | ControlJobKind::AdReset
        )
}

/// Atomically return an exact retry, coalesce with the active scope, or admit a
/// new job. The short transaction-wide admission lock makes the deployment-wide
/// active bound exact without retaining a connection during external work.
#[allow(clippy::too_many_arguments)]
async fn enqueue_once(
    pool: &sqlx::PgPool,
    kind: ControlJobKind,
    scope_key: &str,
    game_id: i32,
    challenge_id: Option<i32>,
    operation_id: Uuid,
    fingerprint: &str,
    mut input: Value,
) -> AppResult<ControlJobModel> {
    let mut transaction = pool.begin().await.map_err(database_error)?;
    if let Some(busy) = admission::try_admit(&mut transaction, kind, operation_id).await? {
        transaction.rollback().await.map_err(database_error)?;
        if let Some(job) = admission::recover_exact_after_busy(
            pool,
            kind,
            scope_key,
            operation_id,
            fingerprint,
            busy,
        )
        .await?
        {
            return Ok(job);
        }
        return Err(AppError::overloaded(ADMISSION_BUSY_MESSAGE, 1));
    }

    let exact_sql = format!(
        r#"SELECT {JOB_COLUMNS_QUALIFIED} FROM "ControlPlaneJobs" job
            JOIN "ControlPlaneJobOperations" operation ON operation.job_id = job.id
            WHERE operation.operation_id = $1"#
    );
    if let Some(row) = sqlx::query_as::<_, JobRow>(&exact_sql)
        .bind(operation_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(database_error)?
    {
        let same_request = row.kind == kind.as_str()
            && row.scope_key == scope_key
            && (row.fingerprint == fingerprint || kind == ControlJobKind::SecurityDerivation);
        if !same_request {
            transaction.rollback().await.map_err(database_error)?;
            return Err(AppError::conflict(
                "Idempotency-Key was already used for a different operation",
            ));
        }
        transaction.commit().await.map_err(database_error)?;
        return row.try_into();
    }

    let mut effective_fingerprint = fingerprint.to_owned();
    let security_generation = if kind == ControlJobKind::SecurityDerivation {
        let generation =
            security_derivation::bind_current_generation(&mut transaction, game_id, &mut input)
                .await?;
        effective_fingerprint = security_derivation::fingerprint(&input)?;
        Some(generation)
    } else {
        None
    };

    let active_sql = format!(
        r#"SELECT {JOB_COLUMNS} FROM "ControlPlaneJobs"
            WHERE (kind = $1 OR ($1 IN ('AdReset','AdRollback','AdActivate') AND kind IN ('AdReset','AdRollback','AdActivate')))
              AND scope_key = $2 AND status IN (0, 1)
            ORDER BY created_at_utc, id LIMIT 1
            FOR UPDATE"#
    );
    if let Some(mut row) = sqlx::query_as::<_, JobRow>(&active_sql)
        .bind(kind.as_str())
        .bind(scope_key)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(database_error)?
    {
        if row.kind != kind.as_str() {
            return Err(AppError::conflict(
                "A different replacement is already in progress for this service",
            ));
        }
        if !can_coalesce_active(kind, &row.fingerprint, &effective_fingerprint) {
            transaction.rollback().await.map_err(database_error)?;
            return Err(AppError::conflict(
                "A different revision is already active for this control-plane resource",
            ));
        }
        if let Some(generation) = security_generation {
            row = security_derivation::merge_active_generation(
                &mut transaction,
                row,
                generation.desired,
                &input,
                &effective_fingerprint,
            )
            .await?;
        }
        admission::attach_operation_alias(&mut transaction, row.id, operation_id).await?;
        transaction.commit().await.map_err(database_error)?;
        return row.try_into();
    }

    if let Some(generation) = security_generation.filter(|generation| generation.clean) {
        if let Some(row) = security_derivation::reusable_completed_generation(
            &mut transaction,
            game_id,
            scope_key,
            generation.desired,
        )
        .await?
        {
            admission::attach_operation_alias(&mut transaction, row.id, operation_id).await?;
            transaction.commit().await.map_err(database_error)?;
            return row.try_into();
        }
    }

    let active: i64 =
        sqlx::query_scalar(r#"SELECT COUNT(*) FROM "ControlPlaneJobs" WHERE status IN (0, 1)"#)
            .fetch_one(&mut *transaction)
            .await
            .map_err(database_error)?;
    if active >= MAX_ACTIVE_JOBS {
        transaction.rollback().await.map_err(database_error)?;
        return Err(AppError::overloaded(
            "Control-plane job capacity is full; retry later",
            2,
        ));
    }
    if matches!(
        kind,
        ControlJobKind::AdReset | ControlJobKind::AdRollback | ControlJobKind::AdActivate
    ) {
        let game_active: i64 = sqlx::query_scalar(
            r#"SELECT COUNT(*) FROM "ControlPlaneJobs"
                WHERE kind IN ('AdReset','AdRollback','AdActivate') AND game_id = $1 AND status IN (0, 1)"#,
        )
        .bind(game_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(database_error)?;
        if game_active >= MAX_ACTIVE_RESETS_PER_GAME {
            transaction.rollback().await.map_err(database_error)?;
            return Err(AppError::overloaded(
                "Event reset capacity is full; retry later",
                2,
            ));
        }
        if let Some(participation_id) = input
            .get("participationId")
            .and_then(Value::as_i64)
            .and_then(|value| i32::try_from(value).ok())
        {
            let participation_active: i64 = sqlx::query_scalar(
                r#"SELECT COUNT(*) FROM "ControlPlaneJobs"
                    WHERE kind IN ('AdReset','AdRollback','AdActivate') AND game_id = $1
                      AND status IN (0, 1)
                      AND (input->>'participationId')::integer = $2"#,
            )
            .bind(game_id)
            .bind(participation_id)
            .fetch_one(&mut *transaction)
            .await
            .map_err(database_error)?;
            if participation_active >= MAX_ACTIVE_RESETS_PER_PARTICIPATION {
                transaction.rollback().await.map_err(database_error)?;
                return Err(AppError::overloaded(admission::TEAM_FULL, 2));
            }
        }
    }

    let id = Uuid::new_v4();
    let insert_sql = format!(
        r#"INSERT INTO "ControlPlaneJobs"
              (id, kind, scope_key, game_id, challenge_id, operation_id,
               fingerprint, input, error_request_id, error_session_hash)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
            RETURNING {JOB_COLUMNS}"#
    );
    let row = match sqlx::query_as::<_, JobRow>(&insert_sql)
        .bind(id)
        .bind(kind.as_str())
        .bind(scope_key)
        .bind(game_id)
        .bind(challenge_id)
        .bind(operation_id)
        .bind(&effective_fingerprint)
        .bind(input)
        .bind(crate::services::error_inbox::capture::request_id())
        .bind(crate::services::error_inbox::capture::request_session())
        .fetch_one(&mut *transaction)
        .await
    {
        Ok(row) => row,
        Err(error) if is_unique_violation(&error) => {
            transaction.rollback().await.map_err(database_error)?;
            return get_active(pool, kind, scope_key)
                .await?
                .ok_or_else(|| AppError::conflict("control-job admission raced; retry"));
        }
        Err(error) => return Err(database_error(error)),
    };
    sqlx::query(
        r#"INSERT INTO "ControlPlaneJobOperations" (operation_id, job_id)
            VALUES ($1, $2)"#,
    )
    .bind(operation_id)
    .bind(row.id)
    .execute(&mut *transaction)
    .await
    .map_err(database_error)?;
    transaction.commit().await.map_err(database_error)?;
    row.try_into()
}

pub async fn get(pool: &sqlx::PgPool, id: Uuid) -> AppResult<Option<ControlJobModel>> {
    let sql = format!(r#"SELECT {JOB_COLUMNS} FROM "ControlPlaneJobs" WHERE id = $1"#);
    sqlx::query_as::<_, JobRow>(&sql)
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(database_error)?
        .map(TryInto::try_into)
        .transpose()
}

pub async fn get_by_operation(
    pool: &sqlx::PgPool,
    operation_id: Uuid,
) -> AppResult<Option<ControlJobModel>> {
    let sql = format!(
        r#"SELECT {JOB_COLUMNS_QUALIFIED} FROM "ControlPlaneJobs" job
            JOIN "ControlPlaneJobOperations" operation ON operation.job_id = job.id
            WHERE operation.operation_id = $1 LIMIT 1"#
    );
    sqlx::query_as::<_, JobRow>(&sql)
        .bind(operation_id)
        .fetch_optional(pool)
        .await
        .map_err(database_error)?
        .map(TryInto::try_into)
        .transpose()
}

const ACQUIRE_RESOURCE_SQL: &str = r#"INSERT INTO "ControlPlaneResourceLeases"
      (resource_key, owner_job_id, lease_expires_at_utc)
    VALUES ($1, $2, clock_timestamp() + make_interval(secs => $3))
    ON CONFLICT (resource_key) DO UPDATE
      SET owner_job_id = EXCLUDED.owner_job_id,
          lease_expires_at_utc = EXCLUDED.lease_expires_at_utc
    WHERE "ControlPlaneResourceLeases".owner_job_id = EXCLUDED.owner_job_id
       OR "ControlPlaneResourceLeases".lease_expires_at_utc <= clock_timestamp()
    RETURNING owner_job_id"#;

async fn try_acquire_resource_with<'e, E>(
    executor: E,
    resource_key: &str,
    owner_job_id: Uuid,
    lease: Duration,
) -> AppResult<bool>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    if resource_key.is_empty() || resource_key.len() > MAX_SCOPE_BYTES {
        return Err(AppError::bad_request("control resource key is invalid"));
    }
    let seconds = lease.as_secs().clamp(1, 15 * 60) as i64;
    let owner = sqlx::query_scalar::<_, Uuid>(ACQUIRE_RESOURCE_SQL)
        .bind(resource_key)
        .bind(owner_job_id)
        .bind(seconds)
        .fetch_optional(executor)
        .await
        .map_err(database_error)?;
    Ok(owner == Some(owner_job_id))
}

pub async fn try_acquire_resource(
    pool: &sqlx::PgPool,
    resource_key: &str,
    owner_job_id: Uuid,
    lease: Duration,
) -> AppResult<bool> {
    try_acquire_resource_with(pool, resource_key, owner_job_id, lease).await
}

pub(crate) async fn try_acquire_resource_on(
    connection: &mut sqlx::PgConnection,
    resource_key: &str,
    owner_job_id: Uuid,
    lease: Duration,
) -> AppResult<bool> {
    try_acquire_resource_with(connection, resource_key, owner_job_id, lease).await
}

pub async fn release_resource(
    pool: &sqlx::PgPool,
    resource_key: &str,
    owner_job_id: Uuid,
) -> AppResult<()> {
    sqlx::query(
        r#"DELETE FROM "ControlPlaneResourceLeases"
            WHERE resource_key = $1 AND owner_job_id = $2"#,
    )
    .bind(resource_key)
    .bind(owner_job_id)
    .execute(pool)
    .await
    .map_err(database_error)?;
    Ok(())
}

pub async fn checkpoint_input<'e>(
    executor: impl sqlx::PgExecutor<'e>,
    id: Uuid,
    lease_token: Uuid,
    patch: Value,
) -> AppResult<()> {
    if !patch.is_object()
        || serde_json::to_vec(&patch)
            .map_err(|error| AppError::internal(error.to_string()))?
            .len()
            > MAX_INPUT_BYTES
    {
        return Err(AppError::internal("control-job checkpoint is invalid"));
    }
    let affected = sqlx::query(
        r#"UPDATE "ControlPlaneJobs"
              SET input = input || $3, updated_at_utc = clock_timestamp()
            WHERE id = $1 AND status = 1 AND lease_token = $2"#,
    )
    .bind(id)
    .bind(lease_token)
    .bind(patch)
    .execute(executor)
    .await
    .map_err(database_error)?
    .rows_affected();
    if affected != 1 {
        return Err(AppError::conflict("Control job lost its execution lease"));
    }
    Ok(())
}

/// Merge stronger requirements into one active generation. Exact/superset
/// retries do not advance the revision; a running owner observes the revision
/// fence at completion and performs one subsequent effective pass.
pub async fn merge_reconcile_input(pool: &sqlx::PgPool, id: Uuid, input: Value) -> AppResult<()> {
    if serde_json::to_vec(&input)
        .map_err(|error| AppError::bad_request(error.to_string()))?
        .len()
        > MAX_INPUT_BYTES
    {
        return Err(AppError::bad_request("control-job input is too large"));
    }
    sqlx::query(
        r#"UPDATE "ControlPlaneJobs"
              SET input = input || jsonb_build_object(
                      'ensureVpn',
                      COALESCE((input->>'ensureVpn')::boolean, false)
                        OR COALESCE(($2->>'ensureVpn')::boolean, false),
                      'ensureKoth',
                      COALESCE((input->>'ensureKoth')::boolean, false)
                        OR COALESCE(($2->>'ensureKoth')::boolean, false)
                  ),
                  input_revision = input_revision + 1,
                  updated_at_utc = clock_timestamp()
            WHERE id = $1 AND status IN (0, 1)
              AND (
                  (COALESCE(($2->>'ensureVpn')::boolean, false)
                    AND NOT COALESCE((input->>'ensureVpn')::boolean, false))
                  OR
                  (COALESCE(($2->>'ensureKoth')::boolean, false)
                    AND NOT COALESCE((input->>'ensureKoth')::boolean, false))
              )
              AND input_revision < 1000000"#,
    )
    .bind(id)
    .bind(input)
    .execute(pool)
    .await
    .map_err(database_error)?;
    Ok(())
}

pub async fn wait_for_terminal(
    pool: &sqlx::PgPool,
    id: Uuid,
    timeout: Duration,
) -> AppResult<ControlJobModel> {
    let deadline = tokio::time::Instant::now() + timeout.min(Duration::from_secs(15 * 60));
    let mut delay = Duration::from_millis(200);
    loop {
        let job = get(pool, id)
            .await?
            .ok_or_else(|| AppError::not_found("Control job disappeared"))?;
        if matches!(
            job.status,
            ControlJobStatus::Succeeded | ControlJobStatus::Failed | ControlJobStatus::Cancelled
        ) {
            return Ok(job);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(AppError::unavailable(
                "Control job is still running; retry its status later",
            ));
        }
        tokio::time::sleep(delay).await;
        delay = delay.saturating_mul(2).min(Duration::from_secs(2));
    }
}

/// Retain enough terminal history for ordinary lost-response recovery while
/// bounding jobs, operation aliases, completed variant claims, and stale
/// resource leases through their cascading ownership graph.
pub async fn purge_terminal(pool: &sqlx::PgPool, limit: i64) -> AppResult<u64> {
    let removed = sqlx::query(PURGE_TERMINAL_SQL)
        .bind(TERMINAL_RETENTION_DAYS)
        .bind(limit.clamp(1, MAX_PURGE_BATCH))
        .execute(pool)
        .await
        .map_err(database_error)?
        .rows_affected();
    Ok(removed)
}

pub fn result_count(job: &ControlJobModel, key: &str) -> AppResult<usize> {
    if job.status != ControlJobStatus::Succeeded {
        return Err(AppError::unavailable(job.error.clone().unwrap_or_else(
            || format!("Control job ended as {:?}", job.status),
        )));
    }
    job.result
        .as_ref()
        .and_then(|result| result.get(key))
        .and_then(Value::as_u64)
        .and_then(|value| usize::try_from(value).ok())
        .ok_or_else(|| AppError::internal("control-job result is missing a bounded count"))
}

async fn get_active(
    pool: &sqlx::PgPool,
    kind: ControlJobKind,
    scope_key: &str,
) -> AppResult<Option<ControlJobModel>> {
    let sql = format!(
        r#"SELECT {JOB_COLUMNS} FROM "ControlPlaneJobs"
            WHERE kind = $1 AND scope_key = $2 AND status IN (0, 1)
            ORDER BY created_at_utc, id LIMIT 1"#
    );
    sqlx::query_as::<_, JobRow>(&sql)
        .bind(kind.as_str())
        .bind(scope_key)
        .fetch_optional(pool)
        .await
        .map_err(database_error)?
        .map(TryInto::try_into)
        .transpose()
}

pub async fn claim_next(
    pool: &sqlx::PgPool,
    kind: ControlJobKind,
    lease: Duration,
) -> AppResult<Option<ClaimedControlJob>> {
    claim_matching(pool, supervisor::Lane::for_kind(kind), &[kind], lease).await
}

async fn claim_matching(
    pool: &sqlx::PgPool,
    lane: supervisor::Lane,
    requested_kinds: &[ControlJobKind],
    lease: Duration,
) -> AppResult<Option<ClaimedControlJob>> {
    let requested: Vec<&str> = requested_kinds.iter().map(|kind| kind.as_str()).collect();
    // Empty queues are the normal case. Avoid transaction/lock round trips until
    // there may be work; this is only a hint, never admission or ownership proof.
    // The locked claim below rechecks expiry and capacity. Work arriving after
    // this read is picked up by the existing notification or one-second poll.
    let available: bool = sqlx::query_scalar(
        r#"SELECT EXISTS(SELECT 1 FROM "ControlPlaneJobs"
            WHERE kind = ANY($1)
              AND (status = 0 OR (status = 1
                   AND lease_expires_at_utc <= clock_timestamp())))"#,
    )
    .bind(&requested)
    .fetch_one(pool)
    .await
    .map_err(database_error)?;
    if !available {
        return Ok(None);
    }
    // Serialize admission by lane across every owner replica. A web scale-out
    // cannot increase the global build budget or consume reserved reset slots.
    let mut transaction = crate::utils::database::begin_sqlx_transaction(pool)
        .await
        .map_err(database_error)?;
    let owns_admission: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock($1)")
        .bind(lane.lock_key())
        .fetch_one(&mut *transaction)
        .await
        .map_err(database_error)?;
    if !owns_admission {
        return Ok(None);
    }
    let kinds: Vec<&str> = lane.kinds().iter().map(|kind| kind.as_str()).collect();
    let active: i64 = sqlx::query_scalar(
        r#"SELECT COUNT(*) FROM "ControlPlaneJobs"
            WHERE kind = ANY($1) AND status = 1
              AND lease_expires_at_utc > clock_timestamp()"#,
    )
    .bind(&kinds)
    .fetch_one(&mut *transaction)
    .await
    .map_err(database_error)?;
    if active >= lane.slots() {
        return Ok(None);
    }
    let lease_token = Uuid::new_v4();
    let lease_seconds = i64::try_from(lease.as_secs().clamp(5, 900)).unwrap_or(900);
    let sql = format!(
        r#"WITH candidate AS (
               SELECT candidate.id, candidate.status AS previous_status FROM "ControlPlaneJobs" candidate
                WHERE candidate.kind = ANY($1)
                  AND NOT EXISTS (
                      SELECT 1 FROM "TrafficCaptureReconcileRequests" pending
                       WHERE pending.generation = (candidate.input->>'captureStopGeneration')::bigint
                         AND pending.succeeded IS NULL)
                  AND (status = 0 OR (
                       status = 1 AND lease_expires_at_utc <= clock_timestamp()
                  ))
                ORDER BY (SELECT COUNT(*) FROM "ControlPlaneJobs" active
                           WHERE active.game_id = candidate.game_id
                             AND active.kind = ANY($4) AND active.status = 1
                             AND active.lease_expires_at_utc > clock_timestamp()),
                         candidate.created_at_utc, candidate.id
                FOR UPDATE OF candidate SKIP LOCKED LIMIT 1
           )
           UPDATE "ControlPlaneJobs" job
              SET status = 1, lease_token = $2,
                  lease_expires_at_utc = clock_timestamp() + make_interval(secs => $3),
                  updated_at_utc = clock_timestamp()
             FROM candidate WHERE job.id = candidate.id
         RETURNING {JOB_COLUMNS_QUALIFIED}, candidate.previous_status = 1 AS reclaimed"#
    );
    #[derive(FromRow)]
    struct ClaimRow {
        #[sqlx(flatten)]
        job: JobRow,
        reclaimed: bool,
    }
    let row = sqlx::query_as::<_, ClaimRow>(&sql)
        .bind(&requested)
        .bind(lease_token)
        .bind(lease_seconds as f64)
        .bind(&kinds)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(database_error)?;
    transaction.commit().await.map_err(database_error)?;
    row.map(|row| {
        if row.reclaimed {
            crate::services::observability_state::record_control_job_reclaim(&row.job.kind);
        }
        let row = row.job;
        let input = row.input.clone();
        let input_revision = row.input_revision;
        let lease_token = row
            .lease_token
            .ok_or_else(|| AppError::internal("claimed control job has no durable lease token"))?;
        Ok(ClaimedControlJob {
            error_session_hash: row.error_session_hash.clone(),
            error_request_id: row.error_request_id,
            model: row.try_into()?,
            input,
            lease_token,
            input_revision,
        })
    })
    .transpose()
}

pub async fn complete(
    pool: &sqlx::PgPool,
    id: Uuid,
    lease_token: Uuid,
    input_revision: i32,
    result: Value,
) -> AppResult<bool> {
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
        return Ok(true);
    }
    if finish_cancellation(pool, id, lease_token).await? {
        return Ok(true);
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
    Ok(false)
}

pub async fn set_progress(
    pool: &sqlx::PgPool,
    id: Uuid,
    lease_token: Uuid,
    current: i32,
    total: i32,
) -> AppResult<bool> {
    if current < 0 || total < 1 || current > total || total > 1_000_000 {
        return Err(AppError::internal("control-job progress is out of bounds"));
    }
    let affected = sqlx::query(
        r#"UPDATE "ControlPlaneJobs"
              SET progress_current = $3, progress_total = $4,
                  updated_at_utc = clock_timestamp()
            WHERE id = $1 AND status = 1 AND lease_token = $2"#,
    )
    .bind(id)
    .bind(lease_token)
    .bind(current)
    .bind(total)
    .execute(pool)
    .await
    .map_err(database_error)?
    .rows_affected();
    Ok(affected == 1)
}

pub async fn fail(
    pool: &sqlx::PgPool,
    id: Uuid,
    lease_token: Uuid,
    input_revision: i32,
    error: &str,
) -> AppResult<bool> {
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
        return Ok(true);
    }
    if finish_cancellation(pool, id, lease_token).await? {
        return Ok(true);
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
    Ok(false)
}

#[cfg(test)]
#[path = "control_jobs/tests.rs"]
mod tests;
