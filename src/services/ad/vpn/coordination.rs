//! Durable request/ack coordination between API replicas and the network owner.
//!
//! Notifications only reduce latency. The singleton PostgreSQL cursor remains
//! authoritative across listener disconnects, process crashes, and lost
//! `NOTIFY` messages.

use std::{sync::atomic::Ordering::Relaxed, time::Duration};

use sea_orm::DatabaseConnection;
use sqlx::postgres::PgListener;

use crate::services::observability as metrics;
use crate::utils::error::{AppError, AppResult};

pub(super) const NOTIFY_CHANNEL: &str = "rsctf_ad_network_reconcile";
const APPLY_TIMEOUT: Duration = Duration::from_secs(15);
const APPLY_POLL_INTERVAL: Duration = Duration::from_millis(100);
const RECOVERY_INTERVAL: Duration = Duration::from_secs(5);
const SAFETY_AUDIT_INTERVAL: Duration = Duration::from_secs(30);
const LISTENER_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const LISTENER_RETRY_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Generation(i64);

impl Generation {
    fn value(self) -> i64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, sqlx::FromRow)]
struct Cursor {
    requested_generation: i64,
    applied_generation: i64,
}

impl Cursor {
    fn pending_snapshot(self) -> Option<Generation> {
        (self.requested_generation > self.applied_generation)
            .then_some(Generation(self.requested_generation))
    }

    fn has_applied(self, generation: Generation) -> bool {
        self.applied_generation >= generation.value()
    }
}

async fn load_cursor<'a>(pool: impl sqlx::PgExecutor<'a>) -> AppResult<Cursor> {
    sqlx::query_as::<_, Cursor>(
        r#"SELECT requested_generation, applied_generation
             FROM "AdNetworkReconcileState"
            WHERE id = 1"#,
    )
    .fetch_optional(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?
    .ok_or_else(|| AppError::internal("A&D network reconcile cursor is missing"))
}

/// Commit a new durable request before publishing its best-effort wake-up.
///
/// Callers invoke this only after their authoritative policy mutation has
/// committed. The update and `pg_notify` deliberately use separate autocommit
/// statements, so an owner can never observe the notification before the
/// generation row is visible. A crash between them is recovered by polling.
pub(super) async fn request(db: &DatabaseConnection) -> AppResult<Generation> {
    let pool = db.get_postgres_connection_pool();
    let generation: i64 = sqlx::query_scalar(
        r#"INSERT INTO "AdNetworkReconcileState"
               (id, requested_generation, applied_generation, requested_at, applied_at)
           VALUES (1, 1, 0, clock_timestamp(), NULL)
           ON CONFLICT (id) DO UPDATE
             SET requested_generation =
                     "AdNetworkReconcileState".requested_generation + 1,
                 requested_at = clock_timestamp()
           RETURNING requested_generation"#,
    )
    .fetch_one(pool)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    let generation = Generation(generation);

    if let Err(error) = sqlx::query("SELECT pg_notify($1, $2)")
        .bind(NOTIFY_CHANNEL)
        .bind(generation.value().to_string())
        .execute(pool)
        .await
    {
        metrics::NETWORK_NOTIFY_ERRORS.fetch_add(1, Relaxed);
        tracing::warn!(
            %error,
            generation = generation.value(),
            "A&D network reconcile wake-up failed; durable polling will recover"
        );
    }
    Ok(generation)
}

/// Keep the requested generation and its owner together. All cursor reads and
/// writes use the reconciliation lock's connection. Do not take a row lock
/// until the kernel update has finished, so new requests can still commit.
pub(super) struct OwnerSnapshot {
    guard: crate::utils::single_flight::PgAdvisoryLock,
    owner: i32,
    pending: Option<Generation>,
}

impl OwnerSnapshot {
    pub(super) async fn acquire(db: &DatabaseConnection) -> AppResult<Self> {
        let owner = super::lease::owner_pid()?;
        let mut guard = crate::utils::single_flight::PgAdvisoryLock::acquire(
            db.get_postgres_connection_pool(),
            "ad-vpn-kernel-reconcile",
        )
        .await
        .map_err(|error| AppError::internal(format!("lock VPN kernel reconciliation: {error}")))?;
        let pending = load_cursor(&mut **guard.transaction_mut())
            .await?
            .pending_snapshot();
        let snapshot = Self {
            guard,
            owner,
            pending,
        };
        snapshot.confirm_owner()?;
        Ok(snapshot)
    }

    pub(super) fn pending(&self) -> Option<Generation> {
        self.pending
    }

    fn confirm_owner(&self) -> AppResult<()> {
        if self.owner != super::lease::owner_pid()? {
            return Err(AppError::unavailable(
                "A&D network owner changed during publication",
            ));
        }
        Ok(())
    }

    /// Advance only the generation read before applying the policy. A newer
    /// request remains pending. Count an acknowledgement only after commit.
    pub(super) async fn acknowledge(mut self) -> AppResult<()> {
        let changed = match self.pending {
            Some(generation) => self.advance(generation).await?,
            None => false,
        };
        self.confirm_owner()?;
        self.guard
            .release()
            .await
            .map_err(|error| AppError::internal(error.to_string()))?;
        if changed {
            metrics::NETWORK_ACKNOWLEDGED.fetch_add(1, Relaxed);
        }
        Ok(())
    }

    async fn advance(&mut self, generation: Generation) -> AppResult<bool> {
        self.confirm_owner()?;
        let database_error = |error: sqlx::Error| AppError::internal(error.to_string());
        let cursor = sqlx::query_as::<_, Cursor>(
            r#"SELECT requested_generation, applied_generation FROM "AdNetworkReconcileState"
               WHERE id = 1 FOR UPDATE"#,
        )
        .fetch_one(&mut **self.guard.transaction_mut())
        .await
        .map_err(database_error)?;
        self.confirm_owner()?;
        if cursor.has_applied(generation) {
            return Ok(false);
        }
        // Local proof can still be fresh for a few seconds after the lease
        // connection dies. Require that exact session in PostgreSQL as well.
        let lock = super::lease::VPN_INSTANCE_LOCK;
        let updated = sqlx::query(
            r#"UPDATE "AdNetworkReconcileState"
                  SET applied_generation = $1, applied_at = clock_timestamp()
                WHERE id = 1 AND requested_generation >= $1 AND applied_generation < $1
                  AND EXISTS (SELECT 1 FROM pg_locks
                    WHERE locktype = 'advisory' AND pid = $2 AND granted AND mode = 'ExclusiveLock'
                      AND classid::bigint = $3 AND objid::bigint = $4 AND objsubid = 1
                      AND database = (SELECT oid FROM pg_database WHERE datname = current_database()))"#,
        )
        .bind(generation.value())
        .bind(self.owner)
        .bind(lock >> 32)
        .bind(lock & 0xffff_ffff)
        .execute(&mut **self.guard.transaction_mut())
        .await
        .map_err(database_error)?;
        if updated.rows_affected() != 1 {
            return Err(AppError::unavailable(
                "A&D network ownership or generation could not be confirmed",
            ));
        }
        Ok(true)
    }
}

/// Wait until the owner acknowledges this caller's committed mutation.
/// Non-owners fail closed rather than claiming the kernel policy is current.
pub(super) async fn wait_until_applied(
    db: &DatabaseConnection,
    generation: Generation,
) -> AppResult<()> {
    wait_until_applied_with(db, generation, APPLY_TIMEOUT, APPLY_POLL_INTERVAL).await
}

async fn wait_until_applied_with(
    db: &DatabaseConnection,
    generation: Generation,
    timeout: Duration,
    poll_interval: Duration,
) -> AppResult<()> {
    let started = tokio::time::Instant::now();
    loop {
        if load_cursor(db.get_postgres_connection_pool())
            .await?
            .has_applied(generation)
        {
            return Ok(());
        }
        let elapsed = started.elapsed();
        if elapsed >= timeout {
            metrics::NETWORK_WAIT_TIMEOUTS.fetch_add(1, Relaxed);
            return Err(AppError::unavailable(format!(
                "timed out waiting for A&D network reconcile generation {}",
                generation.value()
            )));
        }
        tokio::time::sleep(poll_interval.min(timeout.saturating_sub(elapsed))).await;
    }
}

async fn connect_listener(pool: &sqlx::PgPool) -> Result<PgListener, sqlx::Error> {
    let mut listener = PgListener::connect_with(pool).await?;
    listener.listen(NOTIFY_CHANNEL).await?;
    Ok(listener)
}

struct AbortTaskOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortTaskOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Run the network owner's immediate LISTEN wake-up plus durable recovery poll.
/// The public lifecycle entry remains `cron::start_network_reconcile`.
pub(crate) fn start_owner_listener(
    state: crate::app_state::SharedState,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        if !super::enabled() {
            return;
        }
        let mut capture_watchdog = AbortTaskOnDrop(tokio::spawn(run_capture_watchdog(
            state.clone(),
            shutdown.clone(),
        )));
        let mut recovery = tokio::time::interval(RECOVERY_INTERVAL);
        recovery.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut safety_audit = tokio::time::interval(SAFETY_AUDIT_INTERVAL);
        safety_audit.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        safety_audit.reset();
        tracing::info!(
            recovery_seconds = RECOVERY_INTERVAL.as_secs(),
            safety_audit_seconds = SAFETY_AUDIT_INTERVAL.as_secs(),
            "cron: A&D network reconcile listener started"
        );

        let mut connected_before = false;
        loop {
            let listener = tokio::select! {
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        return;
                    }
                    continue;
                }
                result = &mut capture_watchdog.0 => {
                    if let Err(error) = result {
                        tracing::error!(%error, "capture route watchdog task failed");
                    }
                    return;
                }
                _ = safety_audit.tick() => {
                    run_owner_audit(&state, "periodic safety audit").await;
                    continue;
                }
                listener = tokio::time::timeout(
                    LISTENER_CONNECT_TIMEOUT,
                    connect_listener(state.pg()),
                ) => listener,
            };
            let mut listener = match listener {
                Ok(Ok(listener)) => listener,
                Ok(Err(error)) => {
                    metrics::NETWORK_LISTENER_ERRORS.fetch_add(1, Relaxed);
                    tracing::warn!(%error, "cron: A&D network reconcile listener connect failed");
                    run_owner_pass(&state, OwnerWake::ListenerUnavailable).await;
                    if wait_for_listener_retry(&state, &mut shutdown, &mut safety_audit).await {
                        return;
                    }
                    continue;
                }
                Err(_) => {
                    metrics::NETWORK_LISTENER_ERRORS.fetch_add(1, Relaxed);
                    tracing::warn!(
                        timeout_seconds = LISTENER_CONNECT_TIMEOUT.as_secs(),
                        "cron: A&D network reconcile listener connect timed out"
                    );
                    run_owner_pass(&state, OwnerWake::ListenerUnavailable).await;
                    if wait_for_listener_retry(&state, &mut shutdown, &mut safety_audit).await {
                        return;
                    }
                    continue;
                }
            };

            // LISTEN is active before this recovery read. A request committed
            // before subscription is found here; one committed afterward also
            // queues a notification, closing the startup/reconnect race.
            if connected_before {
                run_owner_pass(&state, OwnerWake::Reconnected).await;
            } else {
                connected_before = true;
                run_owner_pass(&state, OwnerWake::Startup).await;
            }
            recovery.reset();

            loop {
                let wake = tokio::select! {
                    changed = shutdown.changed() => {
                        if changed.is_err() || *shutdown.borrow() {
                            return;
                        }
                        continue;
                    }
                    result = &mut capture_watchdog.0 => {
                        if let Err(error) = result {
                            tracing::error!(%error, "capture route watchdog task failed");
                        }
                        return;
                    }
                    _ = recovery.tick() => Some(OwnerWake::Recovery),
                    _ = safety_audit.tick() => Some(OwnerWake::SafetyAudit),
                    notification = listener.try_recv() => match notification {
                        Ok(Some(_)) => Some(OwnerWake::Notification),
                        // PgListener eagerly reconnects before returning None.
                        // Notifications lost during the gap are recovered from
                        // the durable requested/applied cursor immediately.
                        Ok(None) => Some(OwnerWake::Reconnected),
                        Err(error) => {
                            metrics::NETWORK_LISTENER_ERRORS.fetch_add(1, Relaxed);
                            tracing::warn!(%error, "cron: A&D network reconcile listener failed");
                            None
                        }
                    },
                };
                let Some(wake) = wake else {
                    break;
                };
                match wake {
                    OwnerWake::SafetyAudit => {
                        run_owner_audit(&state, "periodic safety audit").await
                    }
                    wake => run_owner_pass(&state, wake).await,
                }
            }

            if wait_for_listener_retry(&state, &mut shutdown, &mut safety_audit).await {
                return;
            }
        }
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OwnerWake {
    Startup,
    ListenerUnavailable,
    Notification,
    Recovery,
    Reconnected,
    SafetyAudit,
}

async fn run_owner_pass(state: &crate::app_state::SharedState, wake: OwnerWake) {
    if wake == OwnerWake::Reconnected {
        metrics::NETWORK_RECONNECTS.fetch_add(1, Relaxed);
        tracing::warn!("cron: A&D network reconcile listener reconnected");
    }
    match super::reconcile_pending_for_owner(&state.db).await {
        Ok(true) => {
            if wake != OwnerWake::Notification {
                metrics::NETWORK_RECOVERED.fetch_add(1, Relaxed);
            }
            tracing::debug!(?wake, "cron: applied pending A&D network generation");
        }
        Ok(false) => {}
        Err(error) => {
            tracing::warn!(%error, ?wake, "cron: A&D VPN capability reconciliation failed")
        }
    }
}

async fn run_owner_audit(state: &crate::app_state::SharedState, wake: &'static str) {
    match super::audit_owner_state(&state.db).await {
        Ok(true) => tracing::debug!(wake, "cron: audited A&D network owner state"),
        Ok(false) => {}
        Err(error) => tracing::warn!(%error, wake, "cron: A&D VPN safety audit failed"),
    }
}

async fn run_capture_refresh(state: &crate::app_state::SharedState) {
    if let Err(error) = super::capture_policy::refresh(&state.db).await {
        // Never refresh stale membership after a failed authoritative read.
        // Existing live entries expire in the kernel on their own.
        tracing::warn!(%error, "cron: capture route lease refresh failed closed");
    }
}

async fn run_capture_watchdog(
    state: crate::app_state::SharedState,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) {
    let mut refresh = tokio::time::interval(super::capture_policy::REFRESH_INTERVAL);
    refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    return;
                }
            }
            _ = refresh.tick() => run_capture_refresh(&state).await,
        }
    }
}

/// Returns true when shutdown wins the reconnect backoff.
async fn wait_for_listener_retry(
    state: &crate::app_state::SharedState,
    shutdown: &mut tokio::sync::watch::Receiver<bool>,
    safety_audit: &mut tokio::time::Interval,
) -> bool {
    tokio::select! {
        changed = shutdown.changed() => changed.is_err() || *shutdown.borrow(),
        _ = tokio::time::sleep(LISTENER_RETRY_INTERVAL) => false,
        _ = safety_audit.tick() => {
            run_owner_audit(state, "listener retry safety audit").await;
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use sea_orm::SqlxPostgresConnector;
    use sea_orm_migration::MigratorTrait;
    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

    use super::*;

    #[test]
    fn snapshot_does_not_absorb_a_newer_request() {
        let first = Cursor {
            requested_generation: 7,
            applied_generation: 6,
        };
        let snapshot = first.pending_snapshot().unwrap();
        let after_new_request_and_snapshot_ack = Cursor {
            requested_generation: 8,
            applied_generation: snapshot.value(),
        };
        assert_eq!(snapshot, Generation(7));
        assert_eq!(
            after_new_request_and_snapshot_ack.pending_snapshot(),
            Some(Generation(8))
        );
    }

    #[test]
    fn safety_audit_interval_bounds_ticketless_commit_recovery() {
        assert!(SAFETY_AUDIT_INTERVAL <= Duration::from_secs(30));
    }

    #[tokio::test]
    #[ignore = "requires migrated PostgreSQL via RSCTF_TEST_DATABASE_URL"]
    async fn postgres_ticket_notify_and_snapshot_ack_are_durable() {
        let database_url = std::env::var("RSCTF_TEST_DATABASE_URL")
            .expect("RSCTF_TEST_DATABASE_URL must point to disposable PostgreSQL");
        let admin = PgPoolOptions::new()
            .max_connections(1)
            .connect(&database_url)
            .await
            .unwrap();
        let schema = format!("rsctf_ad_network_{}", uuid::Uuid::new_v4().simple());
        sqlx::query(&format!(r#"CREATE SCHEMA "{schema}""#))
            .execute(&admin)
            .await
            .unwrap();
        let options = PgConnectOptions::from_str(&database_url)
            .unwrap()
            .options([("search_path", schema.as_str())]);
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await
            .unwrap();
        let db = SqlxPostgresConnector::from_sqlx_postgres_pool(pool.clone());
        crate::migrations::Migrator::up(&db, Some(54))
            .await
            .unwrap();
        sqlx::query(
            r#"UPDATE "AdNetworkReconcileState"
                  SET requested_generation = 0,
                      applied_generation = 0,
                      requested_at = clock_timestamp(),
                      applied_at = NULL
                WHERE id = 1"#,
        )
        .execute(&pool)
        .await
        .unwrap();

        let mut listener = connect_listener(&pool).await.unwrap();
        let first = request(&db).await.unwrap();
        let notification = tokio::time::timeout(Duration::from_secs(2), listener.recv())
            .await
            .expect("request notification timed out")
            .unwrap();
        assert_eq!(notification.channel(), NOTIFY_CHANNEL);
        assert_eq!(notification.payload(), first.value().to_string());

        assert!(OwnerSnapshot::acquire(&db).await.is_err());
        super::super::acquire_instance_lease(&db).await.unwrap();
        let owner = OwnerSnapshot::acquire(&db).await.unwrap();
        let snapshot = owner.pending().unwrap();
        let newer = request(&db).await.unwrap();
        let before = metrics::NETWORK_ACKNOWLEDGED.load(Relaxed);
        let timeouts = metrics::NETWORK_WAIT_TIMEOUTS.load(Relaxed);

        // Listener, lease, reconciliation and this blocker exhaust the pool.
        let blocker = pool.acquire().await.unwrap();
        assert_eq!(pool.size(), 4);
        assert_eq!(pool.num_idle(), 0);
        tokio::time::timeout(Duration::from_secs(2), owner.acknowledge())
            .await
            .unwrap()
            .unwrap();
        drop(blocker);
        let mut replay = OwnerSnapshot::acquire(&db).await.unwrap();
        assert_eq!(replay.pending(), Some(newer));
        replay.pending = Some(snapshot);
        replay.acknowledge().await.unwrap();
        assert_eq!(metrics::NETWORK_ACKNOWLEDGED.load(Relaxed), before + 1);
        let cursor = load_cursor(&pool).await.unwrap();
        assert!(cursor.has_applied(snapshot));
        assert_eq!(cursor.pending_snapshot(), Some(newer));
        assert!(
            wait_until_applied_with(&db, newer, Duration::ZERO, Duration::ZERO)
                .await
                .is_err()
        );
        assert_eq!(metrics::NETWORK_WAIT_TIMEOUTS.load(Relaxed), timeouts + 1);

        OwnerSnapshot::acquire(&db)
            .await
            .unwrap()
            .acknowledge()
            .await
            .unwrap();
        super::super::release_instance_lease().await.unwrap();
        assert_eq!(metrics::NETWORK_ACKNOWLEDGED.load(Relaxed), before + 2);
        wait_until_applied_with(
            &db,
            newer,
            Duration::from_secs(1),
            Duration::from_millis(10),
        )
        .await
        .unwrap();

        drop(listener);
        drop(db);
        pool.close().await;
        sqlx::query(&format!(r#"DROP SCHEMA "{schema}" CASCADE"#))
            .execute(&admin)
            .await
            .unwrap();
        admin.close().await;
    }
}
