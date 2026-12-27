//! Optional, fixed-capacity point-to-point Docker links. Each bridge has one
//! trusted proxy endpoint and room for exactly one statically addressed job.
//! Only the network singleton can initialize or use this process-local pool.
#![deny(clippy::unwrap_used, clippy::expect_used)]

mod deployment;
mod guard;
mod inspect;
#[cfg(test)]
mod tests;

use super::super::{ContainerSpec, DockerContainerManager, NetworkMode};
use crate::models::internal::configs::{AppConfig, RuntimeRole, RuntimeRouting};
use crate::services::{ad_vpn, docker_admission::docker_admission};
use crate::utils::error::{AppError, AppResult};
use bollard::container::{ListContainersOptions, NetworkingConfig};
use bollard::models::{
    ContainerInspectResponse, EndpointIpamConfig, EndpointSettings, HostConfig, Network,
};
use rsctf_worker_protocol::GameKind;
use std::collections::{HashMap, HashSet};
use std::net::Ipv4Addr;
use std::sync::OnceLock;
use tokio::net::TcpStream;
use tokio::sync::{Mutex, MutexGuard};

const SETTING: &str = "RSCTF_DOCKER_PROXY_LINKS";
const LINK_LABEL: &str = "rsctf.proxy-link.id";
const PORT_LABEL: &str = "rsctf.proxy-link.port";
/// Non-routable identifier persisted in Containers.ip. Never resolve as DNS.
pub(crate) const LINK_PREFIX: &str = "@rsctf-link-";
static POOL: OnceLock<Pool> = OnceLock::new();

struct Pool {
    manager: DockerContainerManager,
    links: Vec<Link>,
}

struct Link {
    name: String,
    id: String,
    owner: String,
    owner_ip: Ipv4Addr,
    target: Ipv4Addr,
    launch: Mutex<u64>,
}

fn denied() -> AppError {
    AppError::unavailable("The isolated Docker proxy link is unavailable. Check its network, owner and firewall configuration.")
}

fn eligible(spec: &ContainerSpec) -> bool {
    spec.game_kind == GameKind::Jeopardy
        && spec.network_mode == NetworkMode::Isolated
        && spec.publish_port
        && spec.proxy_only
        && !spec.allow_egress
        && spec.ad_network.is_none()
        && spec.runtime_profile.is_none()
        && spec.control_plane_callback_ports.is_empty()
        && spec
            .operation_id
            .as_ref()
            .is_some_and(|value| !value.is_empty())
}

pub(super) fn selected(spec: &ContainerSpec) -> bool {
    POOL.get().is_some() && eligible(spec)
}

fn has_link_labels(labels: &HashMap<String, String>) -> bool {
    [LINK_LABEL, PORT_LABEL, deployment::LABEL]
        .iter()
        .any(|key| labels.contains_key(*key))
}

// Placement is operator configuration, not part of the caller's launch
// fingerprint. A retry must not cross the proxy link rollout boundary.
pub(super) fn placement_matches(existing: &ContainerInspectResponse, spec: &ContainerSpec) -> bool {
    let Some(labels) = existing.config.as_ref().and_then(|c| c.labels.as_ref()) else {
        return false;
    };
    if !selected(spec) {
        return !has_link_labels(labels);
    }
    // Discovery may retire a terminal holder before a slot is reserved.
    // Apply the same checks here as before start and on a proxy connection.
    let Some(id) = existing.id.as_deref() else {
        return false;
    };
    let running = existing.state.as_ref().and_then(|s| s.running) == Some(true);
    POOL.get()
        .and_then(|pool| {
            pool.links
                .iter()
                .find(|link| labels.get(LINK_LABEL) == Some(&link.id))
        })
        .is_some_and(|link| {
            link.check_runtime(existing, id, spec.expose_port, running)
                .is_ok()
        })
}

pub(super) fn validate_image(
    spec: &ContainerSpec,
    image: &bollard::models::ImageInspect,
) -> AppResult<()> {
    if image
        .config
        .as_ref()
        .and_then(|c| c.labels.as_ref())
        .is_some_and(has_link_labels)
    {
        return Err(AppError::bad_request(
            "Challenge images cannot define Docker proxy link labels",
        ));
    }
    if eligible(spec)
        && image
            .config
            .as_ref()
            .is_none_or(|c| c.volumes.as_ref().is_some_and(|v| !v.is_empty()))
    {
        return Err(AppError::bad_request(
            "Isolated Docker proxy links require a volume-free image",
        ));
    }
    Ok(())
}

/// The application must own both placement and proxy connections. Inspection
/// occurs before listeners start. This never joins or edits a Docker network.
pub async fn initialize_proxy_links(config: &AppConfig, backend: &str) -> anyhow::Result<()> {
    let Some(names) = std::env::var_os(SETTING) else {
        return Ok(());
    };
    let supported_role = config.runtime_role == RuntimeRole::All
        || (config.runtime_role == RuntimeRole::Control
            && config.runtime_routing == RuntimeRouting::Control);
    anyhow::ensure!(
        cfg!(target_os = "linux")
            && supported_role
            && backend == "docker"
            && std::env::var_os("DOCKER_HOST").is_none()
            && !ad_vpn::enabled()
            && super::super::profiles::config::from_env()?.is_empty(),
        "{SETTING} requires a local Linux Docker singleton without VPN or runtime profiles"
    );
    let names = names
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("Invalid {SETTING}"))?;
    let pool = Pool::load(names)
        .await
        .map_err(|error| anyhow::anyhow!("{SETTING}: {error}"))?;
    POOL.set(pool)
        .map_err(|_| anyhow::anyhow!("proxy links already initialized"))
}

impl Pool {
    async fn load(value: &str) -> AppResult<Self> {
        let names = guard::names(value)?;
        let manager = DockerContainerManager::connect()?;
        let info = docker_admission()
            .read("info", manager.client()?.info())
            .await?
            .map_err(|_| denied())?;
        if info
            .server_version
            .as_deref()
            .and_then(|v| v.split('.').next())
            .and_then(|v| v.parse::<u32>().ok())
            .is_none_or(|v| v < 28)
        {
            return Err(AppError::unavailable(
                "Isolated proxy links require Docker 28 or newer",
            ));
        }
        guard::firewall().await?;
        let mut links: Vec<Link> = Vec::with_capacity(names.len());
        for (index, name) in names.into_iter().enumerate() {
            let network = manager.inspect_network(name).await?.ok_or_else(denied)?;
            let (owner_ip, target) = guard::layout(&network, name)?;
            let mut link = Link {
                name: name.to_string(),
                id: network
                    .id
                    .clone()
                    .filter(|id| inspect::canonical(id))
                    .ok_or_else(denied)?,
                owner: String::new(),
                owner_ip,
                target,
                launch: Mutex::new(0),
            };
            link.owner = guard::owner(index, &network, &link).await?;
            if !inspect::canonical(&link.owner)
                || links.iter().any(|other| {
                    other.target == target || other.id == link.id || other.owner != link.owner
                })
            {
                return Err(denied());
            }
            // A running instance can outlive the proxy process. Do not accept
            // unexplained peers after an owner restart.
            if let Some(id) = link.peer(&network)? {
                let current = manager
                    .inspect_scoped_container(manager.client()?, id)
                    .await?
                    .ok_or_else(denied)?;
                let port = inspect::declared_port(&current)?;
                link.check_runtime(&current, id, port, true)?;
            }
            links.push(link);
        }
        Ok(Self { manager, links })
    }

    fn available(&self, manager: &DockerContainerManager) -> AppResult<()> {
        if !ad_vpn::owns_instance_lease()
            || self.manager.scope != manager.scope
            || manager.endpoint.is_some()
        {
            return Err(denied());
        }
        Ok(())
    }

    // Include CREATED and stopped containers. An exact retry retains its
    // original slot even if Docker has not allocated the endpoint yet.
    async fn reserve(&self, adopted: Option<&str>) -> AppResult<Reservation<'_>> {
        // A concurrent launch can enter CREATED while the inventory request
        // is in flight. Do not reuse that slot from the stale response.
        let generations: Vec<_> = self
            .links
            .iter()
            .map(|link| link.launch.try_lock().ok().map(|value| *value))
            .collect();
        let mut filters = super::super::managed_container_filters(&self.manager.scope);
        filters
            .entry("label".into())
            .or_default()
            .push(LINK_LABEL.into());
        let entries = docker_admission()
            .read(
                "list_containers",
                self.manager
                    .client()?
                    .list_containers(Some(ListContainersOptions::<String> {
                        all: true,
                        filters,
                        limit: Some((self.links.len() + 1) as isize),
                        ..Default::default()
                    })),
            )
            .await?
            .map_err(|_| denied())?;
        let mut taken = HashSet::new();
        let mut existing = None;
        for entry in &entries {
            let slot = entry
                .labels
                .as_ref()
                .and_then(|labels| labels.get(LINK_LABEL))
                .ok_or_else(denied)?;
            if !taken.insert(slot.as_str()) || !self.links.iter().any(|link| link.id == *slot) {
                return Err(denied());
            }
            if adopted.is_some() && entry.id.as_deref() == adopted {
                existing = Some(slot.as_str());
            }
        }
        if adopted.is_some() && existing.is_none() {
            return Err(denied());
        }
        for (link, version) in self.links.iter().zip(generations) {
            if existing.map_or_else(|| taken.contains(link.id.as_str()), |id| id != link.id) {
                continue;
            }
            let Ok(mut guard) = link.launch.try_lock() else {
                continue;
            };
            if Some(*guard) != version {
                continue;
            }
            *guard = guard.wrapping_add(1);
            let network = self
                .manager
                .inspect_network(&link.name)
                .await?
                .ok_or_else(denied)?;
            if link.peer(&network)?.is_some_and(|id| Some(id) != adopted) {
                continue;
            }
            return Ok(Reservation {
                link,
                _guard: guard,
            });
        }
        Err(AppError::unavailable(
            "All isolated Docker proxy links are busy. Retry after an instance stops.",
        ))
    }
}

pub(super) struct Reservation<'a> {
    link: &'a Link,
    _guard: MutexGuard<'a, u64>,
}

pub(super) async fn prepare(
    manager: &DockerContainerManager,
    spec: &ContainerSpec,
    adopted: Option<&str>,
) -> AppResult<Option<Reservation<'static>>> {
    if !selected(spec) {
        return Ok(None);
    }
    let pool = POOL.get().ok_or_else(denied)?;
    pool.available(manager)?;
    guard::firewall().await?;
    let reservation = pool.reserve(adopted).await?;
    pool.available(manager)?;
    Ok(Some(reservation))
}

impl Reservation<'_> {
    pub(super) fn configure(
        &self,
        host: &mut HostConfig,
        labels: &mut HashMap<String, String>,
        spec: &ContainerSpec,
        image: &bollard::models::ImageInspect,
    ) -> AppResult<NetworkingConfig<String>> {
        let link = self.link;
        // The link owns only network placement. Keep the deployment's host policy.
        host.network_mode = Some(link.name.clone());
        host.publish_all_ports = Some(false);
        host.port_bindings = None;
        labels.insert(LINK_LABEL.into(), link.id.clone());
        labels.insert(PORT_LABEL.into(), spec.expose_port.to_string());
        deployment::record(host, labels, image, &spec.image)?;
        Ok(NetworkingConfig {
            endpoints_config: HashMap::from([(
                link.name.clone(),
                EndpointSettings {
                    network_id: Some(link.id.clone()),
                    ipam_config: Some(EndpointIpamConfig {
                        ipv4_address: Some(link.target.to_string()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )]),
        })
    }

    pub(super) fn check(
        &self,
        info: &ContainerInspectResponse,
        id: &str,
        port: i32,
        running: bool,
    ) -> AppResult<String> {
        if !ad_vpn::owns_instance_lease() {
            return Err(denied());
        }
        self.link.check_runtime(info, id, port, running)?;
        Ok(format!("{LINK_PREFIX}{}", self.link.name))
    }
}

pub(crate) async fn open_proxy_link(id: &str, name: &str, port: i32) -> AppResult<TcpStream> {
    let pool = POOL.get().ok_or_else(denied)?;
    pool.available(&pool.manager)?;
    let link = pool
        .links
        .iter()
        .find(|link| link.name == name)
        .ok_or_else(denied)?;
    if !inspect::canonical(id) || !(1..=65535).contains(&port) {
        return Err(denied());
    }
    let before = link.endpoint(&pool.manager, id, port).await?;
    let stream = TcpStream::connect((link.target, port as u16))
        .await
        .map_err(|_| denied())?;
    // No caller bytes pass until the endpoint generation is rechecked. The
    // TCP stream itself cannot follow a later address reassignment.
    if stream.local_addr().map_err(|_| denied())?.ip() != link.owner_ip
        || before != link.endpoint(&pool.manager, id, port).await?
    {
        return Err(denied());
    }
    pool.available(&pool.manager)?;
    Ok(stream)
}
