use sea_orm::DatabaseConnection;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use crate::utils::error::{AppError, AppResult};
#[path = "lease_proof.rs"]
mod proof;
use proof::{LeaseProof, QUERY_TIMEOUT_MS};

pub(super) const VPN_INSTANCE_LOCK: i64 = 0x5253_4354_4656_504e;
static OWNER_PID: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
const RECHECK_INTERVAL: Duration = Duration::from_secs(3);
static PROOF: LazyLock<LeaseProof> = LazyLock::new(LeaseProof::default);
static CLOCK: LazyLock<Instant> = LazyLock::new(Instant::now);
static LEASE_RELEASED: tokio::sync::Notify = tokio::sync::Notify::const_new();
static INSTANCE_LEASE_RELEASING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static INSTANCE_LEASE: std::sync::LazyLock<
    tokio::sync::Mutex<Option<sqlx::pool::PoolConnection<sqlx::Postgres>>>,
> = std::sync::LazyLock::new(|| tokio::sync::Mutex::new(None));

fn monotonic_millis() -> u64 {
    u64::try_from(CLOCK.elapsed().as_millis())
        .unwrap_or(u64::MAX - 1)
        .saturating_add(1)
}

fn wall_seconds() -> u64 {
    chrono::Utc::now().timestamp().max(0) as u64
}

pub(crate) fn lease_metrics() -> [(&'static str, f64); 5] {
    PROOF.metrics(monotonic_millis())
}

/// The in-process WireGuard interface, iptables policy, and BYOC registry are
/// singleton state. Hold a database session lock for the process lifetime so a
/// second network owner fails startup instead of serving divergent policy. BYOC
/// needs this ownership even when the optional WireGuard VPN is disabled.
pub async fn acquire_instance_lease(db: &DatabaseConnection) -> AppResult<()> {
    INSTANCE_LEASE_RELEASING.store(false, std::sync::atomic::Ordering::Release);
    let mut slot = INSTANCE_LEASE.lock().await;
    if slot.is_some() {
        return Ok(());
    }
    let mut connection = db
        .get_postgres_connection_pool()
        .acquire()
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    // From this point onward the server may grant a session advisory lock. If
    // this future is cancelled, or the query reaches PostgreSQL but its reply
    // is lost, returning the socket to the pool could strand an invisible lock
    // in an otherwise healthy pooled session. This dedicated lifetime lease is
    // cheap to close on every exit (including a clean explicit unlock).
    connection.close_on_drop();
    let started = monotonic_millis();
    let (acquired, pid): (bool, i32) = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        sqlx::query_as("SELECT pg_try_advisory_lock($1), pg_backend_pid()")
            .bind(VPN_INSTANCE_LOCK)
            .fetch_one(&mut *connection),
    )
    .await
    .map_err(|_| AppError::unavailable("network singleton lease attempt timed out"))?
    .map_err(|error| AppError::internal(error.to_string()))?;
    if !acquired {
        return Err(AppError::internal(
            "another rsctf replica already owns the singleton network/BYOC lease",
        ));
    }
    if monotonic_millis().saturating_sub(started) >= proof::FRESHNESS_MS {
        return Err(AppError::unavailable(
            "network ownership proof expired during acquisition",
        ));
    }
    *slot = Some(connection);
    OWNER_PID.store(pid, std::sync::atomic::Ordering::Release);
    PROOF.grant(started, wall_seconds());
    Ok(())
}

/// Release the process-wide network ownership session after network workers
/// have stopped. The dedicated checked-out connection closes on every exit;
/// it is never returned to the pool with ambiguous advisory-lock state.
pub async fn release_instance_lease() -> AppResult<()> {
    // Set this before waiting on the slot lock. If the monitor is concurrently
    // probing a connection which shutdown has made unhealthy, it must return
    // normally instead of racing intentional release with process::exit(1).
    INSTANCE_LEASE_RELEASING.store(true, std::sync::atomic::Ordering::Release);
    PROOF.revoke();
    LEASE_RELEASED.notify_waiters();
    let mut connection = INSTANCE_LEASE.lock().await.take();
    let Some(mut connection) = connection.take() else {
        return Ok(());
    };

    let unlocked = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        sqlx::query_scalar::<_, bool>("SELECT pg_advisory_unlock($1)")
            .bind(VPN_INSTANCE_LOCK)
            .fetch_one(&mut *connection),
    )
    .await;
    match unlocked {
        Ok(Ok(true)) => Ok(()),
        Ok(Ok(false)) => {
            connection.close_on_drop();
            Err(AppError::internal(
                "network singleton lease was not held by its owner session",
            ))
        }
        Ok(Err(error)) => {
            connection.close_on_drop();
            Err(AppError::internal(format!(
                "network singleton lease release failed: {error}"
            )))
        }
        Err(_) => {
            connection.close_on_drop();
            Err(AppError::internal(
                "network singleton lease release timed out",
            ))
        }
    }
}

/// Whether this process owns the kernel-local VPN/BYOC capability.
///
/// HTTP and engine-only replicas may share the same deployment configuration
/// without being allowed to touch another process's WireGuard namespace.
pub fn owns_instance_lease() -> bool {
    PROOF.valid_at(monotonic_millis())
}

pub(super) fn require_owner() -> Result<(), String> {
    if owns_instance_lease() {
        Ok(())
    } else {
        Err("A&D network ownership expired during reconciliation".into())
    }
}

pub(super) fn owner_pid() -> AppResult<i32> {
    require_owner().map_err(AppError::unavailable)?;
    Ok(OWNER_PID.load(std::sync::atomic::Ordering::Acquire))
}

async fn refresh_proof() -> bool {
    let started = monotonic_millis();
    if !PROOF.valid_at(started) {
        PROOF.revoke();
        return false;
    }
    let healthy = tokio::time::timeout(Duration::from_millis(QUERY_TIMEOUT_MS), async {
        let mut slot = INSTANCE_LEASE.lock().await;
        let Some(connection) = slot.as_mut() else {
            return false;
        };
        // A successful SELECT 1 alone is not proof that this exact session still
        // owns the lock (for example after an accidental explicit unlock).
        sqlx::query_scalar::<_, bool>(
            r#"SELECT EXISTS(SELECT 1 FROM pg_locks
            WHERE locktype = 'advisory' AND pid = pg_backend_pid() AND granted
              AND classid::bigint = $1 AND objid::bigint = $2 AND objsubid = 1
              AND database = (SELECT oid FROM pg_database WHERE datname = current_database()))"#,
        )
        .bind(VPN_INSTANCE_LOCK >> 32)
        .bind(VPN_INSTANCE_LOCK & 0xffff_ffff)
        .fetch_one(&mut **connection)
        .await
        .unwrap_or(false)
    })
    .await
    .unwrap_or(false);
    if !healthy {
        PROOF.revoke();
        return false;
    }
    PROOF.refresh(started, monotonic_millis(), wall_seconds())
}

pub fn start_instance_lease_monitor() -> tokio::task::JoinHandle<()> {
    tokio::spawn(async {
        struct RevokeOnExit;
        impl Drop for RevokeOnExit {
            fn drop(&mut self) {
                PROOF.revoke();
            }
        }
        let _revoke = RevokeOnExit;
        loop {
            if INSTANCE_LEASE_RELEASING.load(std::sync::atomic::Ordering::Acquire) {
                return;
            }
            tokio::select! {
                _ = LEASE_RELEASED.notified() => return,
                _ = tokio::time::sleep(RECHECK_INTERVAL) => {},
            }
            if !refresh_proof().await {
                if INSTANCE_LEASE_RELEASING.load(std::sync::atomic::Ordering::Acquire) {
                    tracing::info!("network singleton lease monitor stopped after release");
                    return;
                }
                tracing::error!("network singleton lease was lost; terminating fail-closed");
                std::process::exit(1);
            }
        }
    })
}

#[cfg(test)]
#[path = "lease_tests.rs"]
mod tests;
