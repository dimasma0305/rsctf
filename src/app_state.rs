//! Shared application state — the composition root that RSCTF expressed via
//! ASP.NET dependency injection. Every router is `Router<SharedState>` and
//! handlers pull dependencies from here via `State<SharedState>`.

use std::sync::Arc;

use crate::models::internal::configs::AppConfig;
use crate::services::cache::Cache;
use crate::services::container::ContainerManager;
use crate::services::event_bus::EventBus;
use crate::services::health::ReadinessProbe;
use crate::services::runtime_topology::RuntimeTopologyProbe;
use crate::services::token::TokenService;
use crate::storage::BlobStorage;
use sea_orm::DatabaseConnection;

pub struct AppState {
    /// One durable authorization reader shared by this replica's active transports.
    pub(crate) authorization_changes: Arc<crate::services::authorization_lease::AuthorizationFeed>,
    pub(crate) error_inbox: crate::services::error_inbox::Queue,
    pub db: DatabaseConnection,
    pub config: Arc<AppConfig>,
    pub cache: Arc<dyn Cache>,
    pub storage: Arc<dyn BlobStorage>,
    pub(crate) source_archives: crate::storage::SourceArchives,
    pub(crate) capture_restore_files: crate::storage::LocalBlobStorage,
    pub token: TokenService,
    /// Single-flight public captcha-policy snapshot. Authentication itself
    /// always revalidates against the authoritative transactional policy.
    pub captcha_settings: crate::services::captcha::CaptchaSettingsSnapshot,
    pub containers: Arc<dyn ContainerManager>,
    /// Bounded, short-lived dependency readiness cache for `/healthz`.
    pub readiness: ReadinessProbe,
    /// In-memory snapshot of fresh cooperating runtime roles. The background
    /// heartbeat task updates it; health checks never query PostgreSQL twice.
    pub topology: RuntimeTopologyProbe,
    /// Real-time event bus — the SignalR-hub replacement. Handlers publish
    /// [`HubEvent`]s tagged with a client hub method (`target`) and an optional
    /// game id; each WebSocket hub subscribes and forwards only the targets it
    /// serves, filtered to its connection's game (see `hubs::signalr::serve`).
    pub events: EventBus,
    /// Live BYOC agent tunnels, keyed by `(participation, challenge)` — the
    /// in-process replacement for RSCTF's relay container.
    pub byoc: Arc<crate::services::byoc_tunnel::Registry>,
    /// Optional CA signer used only by the one-time trusted-worker enrollment
    /// endpoint. Ordinary API/web replicas never need the private key.
    pub worker_issuer: Option<Arc<crate::services::worker_pki::WorkerIssuer>>,
    /// Live worker control/data sessions on the singleton network owner.
    /// PostgreSQL remains authoritative; this registry is never replicated.
    pub workers: Option<Arc<crate::services::worker::WorkerService>>,
    /// Durable worker identities, sessions, placements and desired/observed
    /// workload state. Cheap clones share the application's PostgreSQL pool.
    pub worker_store: crate::services::worker_store::WorkerStore,
    /// Best-effort wakeup; durable control jobs are always discovered by polling.
    pub(crate) control_job_wakeup: tokio::sync::Notify,
    /// Sharded, process-local fairness limits for long-lived player proxies.
    pub(crate) proxy_admission: crate::services::proxy_admission::ProxyAdmission,
    /// Bounded active large-attachment streams. The permit is owned by the
    /// response body so slow or disconnected clients release capacity safely.
    pub(crate) asset_download_admission: crate::services::asset_admission::AssetDownloadAdmission,
    /// Per-replica row/byte-weighted admission for monitor XLSX snapshots/builds.
    pub(crate) monitor_export_admission: crate::services::monitor_export::MonitorExportAdmission,
    /// Response-owned local and deployment-wide admission for bulk archives and snapshots.
    pub(crate) bulk_export_admission: crate::services::bulk_export::BulkExportAdmission,
    /// Bounded handoff to the per-process best-effort user-activity writer.
    /// Requests only `try_send`; the worker owns all PostgreSQL interaction.
    pub(crate) user_activity: crate::middlewares::user_activity::ActivityQueue,
    /// Bounded post-commit handoff for submission and game-event live feeds.
    /// Cursor backfill remains authoritative if this best-effort queue is full.
    pub(crate) feed_publication: crate::services::feed_publication::PublicationQueue,
    /// Silent public honeypot admission plus a bounded aggregate-writer handoff.
    /// Request and TCP tasks never await PostgreSQL for best-effort telemetry.
    pub(crate) honeypot_telemetry: crate::services::honeypot_telemetry::HoneypotTelemetry,
    /// Short-lived, single-owner Event-VPN sensor contract snapshot.
    pub(crate) event_sensor_snapshot: crate::services::event_security::SensorSnapshotCache,
    /// Non-blocking bounded aggregation handoff for proxy flag-egress evidence.
    /// One supervised writer owns all PostgreSQL interaction.
    pub(crate) flag_egress_observations: crate::services::flag_egress_observations::Queue,
}

/// One real-time message: which client hub method to invoke, which game it
/// belongs to, and the already-shaped JSON payload that becomes the invocation
/// argument. Game-facing targets require `Some(game_id)`; `None` is reserved
/// for explicitly cataloged global/internal targets.
#[derive(Clone, Debug)]
pub struct HubEvent {
    pub target: &'static str,
    pub game_id: Option<i32>,
    pub payload: String,
}

impl AppState {
    /// Publish a real-time event to a specific client hub method, scoped to a
    /// game (best-effort; drops when no subscribers). `target` is the SignalR
    /// method the client subscribed to (e.g. `"ReceivedGameNotice"`,
    /// `"ReceivedSubmissions"`).
    pub fn publish_event(
        &self,
        target: &'static str,
        game_id: Option<i32>,
        payload: impl Into<String>,
    ) {
        self.events.publish(HubEvent {
            target,
            game_id,
            payload: payload.into(),
        });
    }
}

/// The `Clone`-able handle threaded through the router as axum state.
pub type SharedState = Arc<AppState>;

impl AppState {
    pub fn new(
        db: DatabaseConnection,
        config: Arc<AppConfig>,
        cache: Arc<dyn Cache>,
        storage: Arc<dyn BlobStorage>,
        token: TokenService,
        containers: Arc<dyn ContainerManager>,
    ) -> SharedState {
        Self::new_with_events(
            db,
            config,
            cache,
            storage,
            token,
            containers,
            EventBus::local(),
        )
    }

    /// Construct application state with an explicitly selected real-time bus.
    /// Single-node startup keeps using [`Self::new`]; replica-aware startup can
    /// pass [`EventBus::distributed`] without changing any handler or hub code.
    pub fn new_with_events(
        db: DatabaseConnection,
        config: Arc<AppConfig>,
        cache: Arc<dyn Cache>,
        storage: Arc<dyn BlobStorage>,
        token: TokenService,
        containers: Arc<dyn ContainerManager>,
        events: EventBus,
    ) -> SharedState {
        Self::new_with_events_and_worker_issuer(
            db, containers, config, cache, storage, token, events, None, None,
        )
    }

    /// Composition entry used by the server binary when worker enrollment is
    /// configured. Keeping the older constructor preserves lightweight tests
    /// and deployments that do not enable the worker plane.
    #[allow(clippy::too_many_arguments)]
    pub fn new_with_events_and_worker_issuer(
        db: DatabaseConnection,
        containers: Arc<dyn ContainerManager>,
        config: Arc<AppConfig>,
        cache: Arc<dyn Cache>,
        storage: Arc<dyn BlobStorage>,
        token: TokenService,
        events: EventBus,
        worker_issuer: Option<Arc<crate::services::worker_pki::WorkerIssuer>>,
        workers: Option<Arc<crate::services::worker::WorkerService>>,
    ) -> SharedState {
        let topology = RuntimeTopologyProbe::with_routing(
            config.runtime_role,
            crate::services::ad_vpn::enabled(),
            config.runtime_routing,
        );
        let worker_store = crate::services::worker_store::WorkerStore::new(
            db.get_postgres_connection_pool().clone(),
        );
        Arc::new(Self {
            authorization_changes: Default::default(),
            error_inbox: Default::default(),
            db,
            capture_restore_files: crate::storage::LocalBlobStorage::new(
                std::path::Path::new(&config.storage_root).join("capture"),
            ),
            config,
            cache,
            source_archives: crate::storage::SourceArchives::new(Arc::clone(&storage)),
            storage,
            token,
            captcha_settings: Default::default(),
            containers,
            readiness: ReadinessProbe::new(),
            topology,
            byoc: Arc::new(crate::services::byoc_tunnel::Registry::new(events.clone())),
            worker_issuer,
            workers,
            worker_store,
            control_job_wakeup: tokio::sync::Notify::new(),
            proxy_admission: crate::services::proxy_admission::ProxyAdmission::new(),
            asset_download_admission: Default::default(),
            monitor_export_admission: Default::default(),
            bulk_export_admission: Default::default(),
            events,
            user_activity: crate::middlewares::user_activity::ActivityQueue::new(),
            feed_publication: crate::services::feed_publication::PublicationQueue::new(),
            honeypot_telemetry: crate::services::honeypot_telemetry::HoneypotTelemetry::new(),
            event_sensor_snapshot: crate::services::event_security::SensorSnapshotCache::new(),
            flag_egress_observations: Default::default(),
        })
    }

    /// The underlying sqlx [`PgPool`](sqlx::PgPool) that sea-orm runs on — the
    /// entry point for hand-written raw SQL on the few hot/heavy queries where
    /// skipping the ORM's query-build + full-entity mapping (and, more
    /// importantly, over-fetch) is worth it. Same pool ⇒ the same connections and
    /// prepared-statement cache sea-orm uses; raw SQL and the ORM coexist.
    pub fn pg(&self) -> &sqlx::PgPool {
        self.db.get_postgres_connection_pool()
    }
}
