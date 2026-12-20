//! services/container.rs — ported from RSCTF `Services/Container/*`.
//!
//! Container orchestration through a no-op, Docker, or Kubernetes backend.
//!
//! Docker uses `bollard` through the local daemon and preserves managed ownership.
//! 2. **Create** — for each per-instance challenge we:
//!    - best-effort pull the immutable repository digest (`create_image`
//!      streaming pull; a daemon-local image ID must already be present),
//!    - create a container with the memory limit (`HostConfig.memory`), the CPU
//!      quota (`HostConfig.nano_cpus`), a `PidsLimit`, per-mode environment,
//!      port bindings and installation-scoped ownership labels. Hosted A&D
//!      uses a private endpoint and receives the flag by file after startup,
//!    - start it and inspect it to read back the published host IP/port and the
//!      live lifecycle state.
//! 3. **Destroy** — force-remove by id, treating "not found" as success (the
//!    container is already gone, which is the desired end state).
//! 4. **Query** — inspect the container and map the Docker state enum to a
//!    coarse lifecycle status.
//!
//! Backends are selected at startup by [`from_env`], which returns the Docker
//! manager when a daemon is reachable and the Noop manager otherwise.
//!
//! The Kubernetes backend (`KubernetesManager`) is ported in
//! [`crate::services::k8s`] — a `KubernetesContainerManager` implementing this
//! same [`ContainerManager`] trait (Pod + Service per instance via the `kube`
//! crate); `k8s::from_env` is tried first at startup, falling back to the
//! Docker manager here. The game/A&D controllers thread `st.containers` through
//! and call create/destroy/exec/snapshot_changes for the full instance lifecycle.

use async_trait::async_trait;
use bollard::container::NetworkingConfig;
use bollard::container::{
    Config, CreateContainerOptions, ListContainersOptions, RemoveContainerOptions,
};
use bollard::models::{EndpointSettings, PortBinding};
use bollard::Docker;
use futures::StreamExt;
use rsctf_worker_protocol::GameKind;
use std::collections::HashMap;
use std::time::Duration;

use crate::services::docker_admission::docker_admission;
use crate::utils::enums::NetworkMode;
use crate::utils::error::{AppError, AppResult};
mod backend;
pub mod bridge_readiness;
pub mod capacity;
mod docker;
mod docker_change_api;
#[cfg(test)]
mod host_config_tests;
mod logging;
mod naming;
mod operation_lookup;
mod policy;
pub mod profiles;
#[cfg(test)]
mod real_docker_tests;
pub(crate) mod stateless;
#[cfg(test)]
mod tests;
pub(crate) use self::docker::launch_spec_fingerprint;
#[cfg(test)]
use self::docker::network::{bridge_network_matches, network_scope_matches};
pub use self::docker::proxy_links::initialize_proxy_links;
pub(crate) use self::docker::proxy_links::{open_proxy_link, LINK_PREFIX};
use self::docker::{
    adopt_operation_container, append_snapshot_chunk, discover_operation_container,
    image_requests_restricted_profile, is_conflict, is_not_found, snapshot_export_slots,
    stamp_restricted_profile, stamp_storage_quota_policy, validate_docker_container_spec,
    writable_layer_storage_option, LAUNCH_SPEC_LABEL, MAX_SNAPSHOT_EXPORT_BYTES,
    SNAPSHOT_EXPORT_ADMISSION_TIMEOUT, SNAPSHOT_EXPORT_MAX_DURATION,
};
pub use backend::{
    should_use_platform_proxy, ContainerBackendKind, ContainerExecAdmission, ContainerExecError,
    ContainerFile, ContainerLiveness, ContainerManager, ContainerStatus, FileChange,
    NoopContainerManager,
};
pub use capacity::CapacityGatedDockerManager;
pub use docker::{
    from_env, from_env_gated, from_env_required, from_env_required_gated, select_local_backend,
};
use logging::bounded_log_config;
use naming::{container_name, map_status};
pub(crate) use policy::validate_container_spec;
pub use policy::{
    game_kind_for_challenge, storage_limit_or_default, validate_network_mode_value,
    validate_storage_limit_value,
};

/// Label stamped on every rsctf-managed container so orphans left behind by a
/// crash can be reaped by a sweeper (mirrors RSCTF tagging containers with
/// team/challenge metadata).
const MANAGED_LABEL: &str = "rsctf.managed";
const OPERATION_LABEL: &str = "rsctf.operation";
const SCOPE_LABEL: &str = "rsctf.scope";
/// Ownership metadata stamped on images built from rsctf-managed archives.
/// Pulled and legacy images deliberately carry neither label and therefore
/// remain outside the admin image-deletion boundary.
pub(crate) const IMAGE_SCOPE_LABEL: &str = "rsctf.image.scope";
pub(crate) const IMAGE_REFERENCE_LABEL: &str = "rsctf.image.ref";
const DOCKER_SCOPE_ENV: &str = "RSCTF_DOCKER_SCOPE";
const JWT_SECRET_ENV: &str = "RSCTF_JWT_SECRET";
/// Environment names injected into rsctf-managed challenge containers.
pub(crate) const FLAG_ENV: &str = "RSCTF_FLAG";
pub(crate) const FLAG_FILE_ENV: &str = "RSCTF_FLAG_FILE";
pub(crate) const FLAG_FILE_PATH: &str = "/flag";
const TEAM_ENV: &str = "RSCTF_TEAM_ID";
const DEFAULT_MAX_MEMORY_MB: i32 = 4_096;
const DEFAULT_MAX_CPU_COUNT: i32 = 8;
pub const DEFAULT_CONTAINER_STORAGE_MB: i32 = 512;
const DEFAULT_MAX_STORAGE_MB: i32 = 1_048_576;
pub(super) const MAX_EXEC_OUTPUT_BYTES: usize = 1024 * 1024;
fn docker_workload_scope(explicit: Option<&str>, jwt_secret: Option<&str>) -> String {
    let (source, identity) = explicit
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| ("explicit", value))
        .or_else(|| {
            jwt_secret
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(|value| ("jwt", value))
        })
        // Normal startup rejects this fallback before a container backend is
        // used. Keeping it deterministic makes isolated manager tests useful.
        .unwrap_or(("development", "rsctf"));
    crate::utils::codec::sha256_str(&format!("{source}\0{identity}"))[..32].to_string()
}

/// Stable, non-secret installation identity shared by replicas that address
/// one Docker daemon. Image administration uses the same boundary as managed
/// containers and networks so two databases cannot claim each other's tags.
pub(crate) fn docker_installation_scope() -> String {
    docker_workload_scope(
        std::env::var(DOCKER_SCOPE_ENV).ok().as_deref(),
        std::env::var(JWT_SECRET_ENV).ok().as_deref(),
    )
}

pub(crate) fn scoped_managed_labels(scope: &str) -> HashMap<String, String> {
    HashMap::from([
        (MANAGED_LABEL.to_string(), scope.to_string()),
        (SCOPE_LABEL.to_string(), scope.to_string()),
    ])
}

fn scoped_operation_id(scope: &str, operation_id: Option<&str>) -> Option<String> {
    operation_id.map(|operation_id| format!("{scope}\0{operation_id}"))
}

pub(crate) fn managed_container_filters(scope: &str) -> HashMap<String, Vec<String>> {
    HashMap::from([(
        "label".to_string(),
        vec![
            format!("{MANAGED_LABEL}={scope}"),
            format!("{SCOPE_LABEL}={scope}"),
        ],
    )])
}

fn labels_match_scope(labels: Option<&HashMap<String, String>>, scope: &str) -> bool {
    labels.is_some_and(|labels| {
        labels.get(MANAGED_LABEL).map(String::as_str) == Some(scope)
            && labels.get(SCOPE_LABEL).map(String::as_str) == Some(scope)
    })
}

/// Requested container configuration.
///
/// Mirrors RSCTF `Models.Internal.ContainerConfig`: the challenge image, its
/// resource limits, the port the challenge exposes inside the container, any
/// injected environment variables, and the flag to bake into the environment
/// for dynamic-flag challenges.
#[derive(Debug, Clone)]
pub struct ContainerSpec {
    /// Administrator-approved runtime profile; absent preserves deployment default.
    pub runtime_profile: Option<String>,
    /// Competition semantics for routing. Network shape is not a safe proxy:
    /// admin tests and ended-game practice can omit the A&D services network.
    pub game_kind: GameKind,
    /// Immutable image reference: a repository digest or, for one Docker
    /// daemon, a content-addressed local image id.
    pub image: String,
    /// Hard memory limit in megabytes.
    pub memory_limit: i32,
    /// CPU quota expressed as a whole CPU count (0.1 CPU units in RSCTF).
    pub cpu_count: i32,
    /// Hard writable-layer limit in mebibytes.
    pub storage_limit: i32,
    /// Port the challenge process listens on inside the container.
    pub expose_port: i32,
    /// Whether the backend may publish the exposed port outside the workload.
    /// Interactive inspectors disable this because their sole entry point is
    /// the authenticated exec hub. Docker also gives a no-publish workload no
    /// network when `ad_network` is absent, preventing default-bridge egress.
    pub publish_port: bool,
    /// Bind a published Jeopardy port only to the configured private proxy entry.
    pub proxy_only: bool,
    /// Additional environment variables injected at creation time.
    pub env: Vec<(String, String)>,
    /// Optional creation-time value for non-rotating workloads. Hosted A&D
    /// uses verified file delivery after startup and never sets this field.
    pub flag: Option<String>,
    /// A&D-over-VPN Docker network. It publishes no host ports and exposes the
    /// assigned VPN address and internal port through `ContainerInfo`.
    pub ad_network: Option<String>,
    /// Whether an A&D/KotH container may use backend-isolated outbound access.
    /// Kubernetes enforces this with a per-workload NetworkPolicy. Docker
    /// rejects it because a shared external bridge cannot prevent east-west,
    /// private-network, or metadata access.
    pub allow_egress: bool,
    /// Service and target-pod ports for narrow Kubernetes callback egress.
    pub control_plane_callback_ports: Vec<i32>,
    /// Author-selected network isolation for legacy container definitions.
    pub network_mode: NetworkMode,
    /// Stable lifecycle identity for crash-recoverable create operations. When
    /// present, a backend must adopt the matching existing workload instead of
    /// launching a second one after a retry.
    pub operation_id: Option<String>,
}

/// Resource ceilings shared by every container backend.
#[derive(Debug, Clone, Copy)]
pub struct ContainerResourceLimits {
    pub memory_limit: i32,
    pub cpu_count: i32,
    pub storage_limit: i32,
}

impl ContainerSpec {
    pub(crate) fn flag_file_target(&self) -> Option<&str> {
        self.env
            .iter()
            .find(|(key, _)| key == FLAG_FILE_ENV)
            .map(|(_, value)| value.as_str())
    }

    /// Build the invariant placement for a platform-hosted A&D service: it joins
    /// the internal services network and is never published on a host port.
    /// Docker accepts only `allow_egress=false`; Kubernetes can enforce an
    /// allowed-egress policy per workload. Both the initial provision and every
    /// restart/reset must use this constructor.
    pub fn ad_service(
        image: String,
        resources: ContainerResourceLimits,
        expose_port: i32,
        team_id: i32,
        allow_egress: bool,
    ) -> Self {
        Self {
            game_kind: GameKind::AttackDefense,
            runtime_profile: None,
            image,
            memory_limit: resources.memory_limit,
            cpu_count: resources.cpu_count,
            storage_limit: resources.storage_limit,
            expose_port,
            publish_port: true,
            proxy_only: false,
            env: vec![
                (TEAM_ENV.into(), team_id.to_string()),
                (FLAG_FILE_ENV.into(), FLAG_FILE_PATH.into()),
            ],
            flag: None,
            ad_network: Some(crate::services::ad_vpn::services_network()),
            allow_egress,
            control_plane_callback_ports: Vec::new(),
            network_mode: NetworkMode::Open,
            operation_id: None,
        }
    }
}

/// Runtime information about a created / running container.
///
/// Mirrors the parts of RSCTF `Models.Data.Container` that callers need to
/// reach the running instance: its backend id, the routable IP, the mapped
/// public port, and a coarse status string.
#[derive(Debug, Clone)]
pub struct ContainerInfo {
    /// Backend-assigned container id (Docker id or K8s pod name).
    pub id: String,
    /// Routable IP address the proxy/user connects to.
    pub ip: String,
    /// Publicly mapped port.
    pub port: i32,
    /// Coarse lifecycle status, e.g. `pending` / `running` / `destroyed`.
    pub status: String,
}

/// Docker-backed container manager.
///
/// Wraps a `bollard::Docker` handle and implements the full create / destroy /
/// query lifecycle against the Docker Engine API (the Rust equivalent of
/// RSCTF's `DockerManager`, which uses `Docker.DotNet`).
#[derive(Debug, Default, Clone)]
pub struct DockerContainerManager {
    /// Docker daemon endpoint (unix socket path or `tcp://host:port`).
    ///
    /// Informational only — the live connection lives in [`Self::docker`].
    pub endpoint: Option<String>,
    /// Public host/IP that exposed container ports are advertised on. When set,
    /// [`ContainerInfo::ip`] is this value (matching RSCTF `PublicEntry`).
    pub public_entry: Option<String>,
    /// Private host-side address used only by the authenticated platform proxy.
    proxy_bind: Option<std::net::Ipv4Addr>,
    /// Hashed installation identity shared by replicas using the same Docker
    /// daemon. It prevents one deployment's orphan sweep or operation adoption
    /// from touching another deployment's workloads.
    scope: String,
    /// All configured Docker scopes share one host capacity budget.
    capacity_scopes: Vec<String>,
    /// Cached daemon capability used by both the create path and admin warning.
    storage_quota_enforced: std::sync::Arc<tokio::sync::OnceCell<bool>>,
    allow_unbounded_storage: bool,
    /// Platform pull settings, consulted only for a cold registry digest on a managed host.
    pull_settings: Option<sqlx::PgPool>,
    /// Live Docker client handle populated by [`Self::connect`].
    docker: Option<Docker>,
    #[cfg(test)]
    simulated_start_failure: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl DockerContainerManager {
    /// Connect to the local Docker daemon via `connect_with_local_defaults`
    /// (honours `DOCKER_HOST`, otherwise the platform unix socket / named pipe).
    ///
    /// The optional public entry (advertised host for published ports) is read
    /// from `RSCTF_DOCKER_PUBLIC_ENTRY` if unset.
    pub fn connect() -> AppResult<Self> {
        let docker = Docker::connect_with_local_defaults()
            .map_err(|e| AppError::internal(format!("failed to connect to docker daemon: {e}")))?;
        Ok(Self {
            endpoint: std::env::var("DOCKER_HOST").ok(),
            public_entry: std::env::var("RSCTF_DOCKER_PUBLIC_ENTRY").ok(),
            proxy_bind: docker::configured_proxy_bind()?,
            scope: docker_installation_scope(),
            capacity_scopes: profiles::config::docker_scopes(&docker_installation_scope())?,
            storage_quota_enforced: Default::default(),
            allow_unbounded_storage: docker::allow_unbounded_storage(
                std::env::var("RSCTF_DOCKER_ALLOW_UNBOUNDED_STORAGE").as_deref(),
            )?,
            docker: Some(docker),
            #[cfg(test)]
            simulated_start_failure: Default::default(),
            pull_settings: None,
        })
    }

    pub(crate) fn with_profile(mut self, profile: &profiles::RuntimeProfile) -> Self {
        self.scope = profile.scope(&self.scope);
        self
    }

    /// Borrow the live Docker handle.
    fn client(&self) -> AppResult<&Docker> {
        self.docker
            .as_ref()
            .ok_or_else(|| AppError::internal("docker manager is not connected"))
    }

    /// Probe daemon reachability with a short-timeout `ping`, driven on a
    /// dedicated thread + current-thread runtime so it is safe to call from a
    /// synchronous context regardless of whether an outer Tokio runtime is
    /// already active (avoids the "cannot start a runtime from within a
    /// runtime" panic).
    fn reachable_blocking(&self) -> bool {
        let Some(docker) = self.docker.clone() else {
            return false;
        };
        std::thread::spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return false;
            };
            rt.block_on(async move {
                matches!(
                    tokio::time::timeout(Duration::from_secs(2), docker.ping()).await,
                    Ok(Ok(_))
                )
            })
        })
        .join()
        .unwrap_or(false)
    }

    async fn detect_storage_quota_enforcement(&self) -> AppResult<bool> {
        self.storage_quota_enforced
            .get_or_try_init(|| self.probe_storage_quota_enforcement())
            .await
            .copied()
    }

    async fn probe_storage_quota_enforcement(&self) -> AppResult<bool> {
        let daemon_info = docker_admission()
            .read("info", self.client()?.info())
            .await?
            .map_err(|error| {
                AppError::unavailable(format!(
                    "could not inspect Docker writable-layer quota support: {error}"
                ))
            })?;
        let enforced = docker::storage::probe(self.client()?, &daemon_info).await?;
        if !enforced {
            let backing_filesystem = daemon_info
                .driver_status
                .as_ref()
                .and_then(|rows| {
                    rows.iter().find(|row| {
                        row.first()
                            .is_some_and(|key| key.eq_ignore_ascii_case("Backing Filesystem"))
                    })
                })
                .and_then(|row| row.get(1))
                .map(String::as_str)
                .unwrap_or("unknown");
            tracing::warn!(
                driver = daemon_info.driver.as_deref().unwrap_or("unknown"),
                backing_filesystem,
                allow_unbounded_storage = self.allow_unbounded_storage,
                "Docker cannot enforce writable-layer quotas; automatic mode allows challenges without disk limits. Monitor free disk space. Explicit strict mode blocks new launches."
            );
        }
        Ok(enforced)
    }
}

#[async_trait]
impl ContainerManager for DockerContainerManager {
    fn backend_kind(&self) -> ContainerBackendKind {
        ContainerBackendKind::Docker
    }

    async fn storage_quota_enforced(&self) -> Option<bool> {
        self.detect_storage_quota_enforcement().await.ok()
    }

    fn storage_quota_required(&self) -> bool {
        !self.allow_unbounded_storage
    }

    async fn image_exists(&self, image: &str) -> bool {
        match self.client() {
            Ok(docker) => docker_admission()
                .read("inspect_image", docker.inspect_image(image))
                .await
                .is_ok_and(|inspected| inspected.is_ok()),
            Err(_) => false,
        }
    }

    async fn local_image_available(&self, image: &str) -> AppResult<bool> {
        match self.inspect_image(image).await {
            Ok(Ok(_)) => Ok(true),
            Ok(Err(error)) if is_not_found(&error) => Ok(false),
            _ => Err(AppError::container_runtime_unavailable(
                crate::utils::error::ContainerRuntimePhase::Create,
            )),
        }
    }

    async fn pull_image(&self, image: &str) -> AppResult<()> {
        docker::pull_immutable_image(self, image).await
    }

    async fn list_managed(&self) -> Vec<String> {
        let Ok(docker) = self.client() else {
            return Vec::new();
        };
        let opts = ListContainersOptions {
            all: true,
            filters: managed_container_filters(&self.scope),
            ..Default::default()
        };
        match docker_admission()
            .read("list_containers", docker.list_containers(Some(opts)))
            .await
        {
            Ok(Ok(list)) => list.into_iter().filter_map(|c| c.id).collect(),
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "list_managed: docker list_containers failed");
                Vec::new()
            }
            Err(e) => {
                tracing::warn!(error = %e, "list_managed: docker admission rejected the list");
                Vec::new()
            }
        }
    }

    async fn find_operation_runtime(&self, operation_id: &str) -> AppResult<Option<String>> {
        operation_lookup::find_operation_runtime(self, operation_id).await
    }

    async fn create(&self, spec: ContainerSpec) -> AppResult<ContainerInfo> {
        self.launch(spec, None).await
    }

    async fn create_with_ad_ip(
        &self,
        spec: ContainerSpec,
        address: Option<std::net::Ipv4Addr>,
    ) -> AppResult<ContainerInfo> {
        self.launch(spec, address).await
    }

    async fn check_ad_runtime(&self, id: &str) -> AppResult<()> {
        if let Some(info) = self.inspect_scoped_container(self.client()?, id).await? {
            stateless::check_container(&info)?;
        }
        Ok(())
    }

    async fn check_ad_patch_image(&self, _previous: &str, spec: &ContainerSpec) -> AppResult<()> {
        let image = self
            .inspect_image(&spec.image)
            .await?
            .map_err(|_| AppError::conflict("Cannot inspect the hosted A&D image"))?;
        stateless::check_image(&image, &spec.image)
    }

    async fn destroy(&self, id: &str) -> AppResult<()> {
        let docker = self.client()?;
        let Some(info) = self.inspect_scoped_container(docker, id).await? else {
            return Ok(());
        };
        if info
            .config
            .as_ref()
            .and_then(|c| c.env.as_ref())
            .is_some_and(|env| {
                env.iter()
                    .any(|e| e.split_once('=').is_some_and(|(key, _)| key == TEAM_ENV))
            })
        {
            stateless::check_container(&info)?;
        }
        let canonical_id = info
            .id
            .as_deref()
            .ok_or_else(|| AppError::internal("inspected container has no backend identity"))?;
        match docker_admission()
            .lifecycle(
                "remove_container",
                docker.remove_container(
                    canonical_id,
                    Some(RemoveContainerOptions {
                        v: true,
                        force: true,
                        link: false,
                    }),
                ),
            )
            .await?
        {
            Ok(()) => Ok(()),
            // Already gone — that's the desired end state, treat as success.
            Err(e) if is_not_found(&e) => Ok(()),
            Err(e) => Err(AppError::internal(format!(
                "failed to remove container: {e}"
            ))),
        }
    }

    async fn ensure_network(&self, name: &str, subnet: &str) -> AppResult<()> {
        let mut network_owner = self.clone();
        network_owner.scope = docker_installation_scope();
        network_owner
            .ensure_bridge_network(name, Some(subnet), true, false)
            .await
    }

    async fn query(&self, id: &str) -> AppResult<ContainerStatus> {
        let docker = self.client()?;
        let info = self
            .inspect_scoped_container(docker, id)
            .await?
            .ok_or_else(|| AppError::not_found(format!("container not found: {id}")))?;

        let status = map_status(info.state.as_ref().and_then(|s| s.status));

        // Resource sample from the Docker stats API. Degrades to `None` on any
        // failure (daemon gone, container stopped, malformed frame) so a stats
        // hiccup never turns a successful lifecycle query into an error.
        let canonical_id = info
            .id
            .as_deref()
            .ok_or_else(|| AppError::internal("inspected container has no backend identity"))?;
        let sample = self.sample_stats(canonical_id).await;
        let network = sample.as_ref().and_then(docker::stats::network_bytes);
        let cpu_usage = match sample.as_ref() {
            Some(stats) => docker::stats::cpu_usage(canonical_id, stats, &info).await,
            None => None,
        };

        Ok(ContainerStatus {
            id: id.to_string(),
            status: status.to_string(),
            memory_bytes: sample.and_then(|stats| stats.memory_stats.usage),
            // An unlimited container can report the host's total RAM in stats.
            memory_limit_bytes: info
                .host_config
                .and_then(|config| config.memory)
                .filter(|limit| *limit > 0)
                .and_then(|limit| u64::try_from(limit).ok()),
            net_rx_bytes: network.map(|(rx, _)| rx),
            net_tx_bytes: network.map(|(_, tx)| tx),
            cpu_usage,
        })
    }

    /// Inspect-only liveness — no stats stream (unlike [`query`]).
    async fn inspect_liveness(&self, id: &str) -> AppResult<ContainerLiveness> {
        let docker = self.client()?;
        match self.inspect_scoped_container(docker, id).await? {
            Some(info) => Ok(docker::docker_liveness(
                info.state.as_ref().and_then(|state| state.status),
            )),
            None => Ok(ContainerLiveness::Stopped),
        }
    }

    /// RSCTF A&D snapshot diff: the container's filesystem changes vs its image,
    /// from the Docker `changes` API (`docker diff`).
    async fn snapshot_changes(&self, id: &str) -> AppResult<Vec<FileChange>> {
        let docker = self.client()?;
        let info = self
            .inspect_scoped_container(docker, id)
            .await?
            .ok_or_else(|| AppError::not_found(format!("container not found: {id}")))?;
        let canonical_id = info
            .id
            .as_deref()
            .ok_or_else(|| AppError::internal("inspected container has no backend identity"))?;
        // Bollard's convenience API materializes the complete attacker-sized
        // JSON response. This narrow client cancels the daemon body at a fixed
        // byte cap before deserializing; the forensics layer then applies its
        // separate entry/path/serialized-response ceilings.
        let changes =
            docker_change_api::container_changes(self.endpoint.as_deref(), canonical_id).await?;
        Ok(changes
            .into_iter()
            .map(|c| FileChange {
                path: c.path,
                // Docker Kind: 0 = Modified, 1 = Added, 2 = Deleted.
                kind: match c.kind as i64 {
                    0 => "Modified",
                    1 => "Added",
                    2 => "Deleted",
                    _ => "Unknown",
                }
                .to_string(),
            })
            .collect())
    }

    async fn read_file(&self, id: &str, path: &str, limit: usize) -> AppResult<ContainerFile> {
        self.read_bounded_file(id, path, limit).await
    }

    /// Exec a command in the container (KotH token plant/read-back), returning
    /// the combined output.
    async fn exec(&self, id: &str, cmd: Vec<String>) -> AppResult<String> {
        self.exec_with_attribution(id, cmd, ContainerExecAdmission::default())
            .await
            .map_err(ContainerExecError::into_app_error)
    }

    async fn exec_classified(
        &self,
        id: &str,
        cmd: Vec<String>,
        admission: ContainerExecAdmission,
    ) -> Result<String, ContainerExecError> {
        self.exec_with_attribution(id, cmd, admission).await
    }

    async fn resolve_interactive_exec_target(&self, id: &str) -> AppResult<String> {
        let docker = self.client()?;
        let info = self
            .inspect_scoped_container(docker, id)
            .await?
            .ok_or_else(|| AppError::not_found(format!("container not found: {id}")))?;
        info.id
            .ok_or_else(|| AppError::internal("inspected container has no backend identity"))
    }

    /// Export the container's filesystem via the Docker `export` endpoint
    /// (`docker export`), folding the streamed TAR into a byte buffer. Used to
    /// serve the A&D post-game snapshot; the archive is uncompressed TAR.
    async fn export(&self, id: &str) -> AppResult<Vec<u8>> {
        let docker = self.client()?;
        let info = self
            .inspect_scoped_container(docker, id)
            .await?
            .ok_or_else(|| AppError::not_found(format!("container not found: {id}")))?;
        let canonical_id = info
            .id
            .as_deref()
            .ok_or_else(|| AppError::internal("inspected container has no backend identity"))?;
        let _permit = tokio::time::timeout(
            SNAPSHOT_EXPORT_ADMISSION_TIMEOUT,
            snapshot_export_slots().acquire(),
        )
        .await
        .map_err(|_| AppError::unavailable("snapshot export capacity is busy; retry shortly"))?
        .map_err(|_| AppError::unavailable("snapshot export service is shutting down"))?;

        tokio::time::timeout(SNAPSHOT_EXPORT_MAX_DURATION, async {
            let mut stream = docker.export_container(canonical_id);
            let mut out = Vec::new();
            while let Some(chunk) = stream.next().await {
                let bytes = chunk.map_err(|e| {
                    if is_not_found(&e) {
                        AppError::not_found(format!("container not found: {id}"))
                    } else {
                        AppError::internal(format!("failed to export container: {e}"))
                    }
                })?;
                append_snapshot_chunk(&mut out, &bytes, MAX_SNAPSHOT_EXPORT_BYTES)?;
            }
            Ok(out)
        })
        .await
        .map_err(|_| AppError::unavailable("snapshot export exceeded its 120 second limit"))?
    }
}
