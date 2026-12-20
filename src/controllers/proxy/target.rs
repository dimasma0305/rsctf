//! Exact backend target resolution shared by player and administrator tunnels.

use sea_orm::EntityTrait;
use uuid::Uuid;

use super::authorization::GameProxyTargetIdentity;
use super::LEGACY_EXERCISE_OWNER_SQL;
use crate::app_state::SharedState;
use crate::models::data::container;
use crate::services::worker::{parse_worker_handle, WorkerHandle};

/// Resolve the reachable `ip:port` for an admin test container. The caller has
/// already established a live admin identity; only detached throwaway test
/// containers are eligible.
pub(super) async fn resolve_noinstance_target(st: &SharedState, id: Uuid) -> Option<ProxyTarget> {
    let container = container::Entity::find_by_id(id).one(&st.db).await.ok()??;
    if !container.is_proxy
        || container.game_instance_id.is_some()
        || container.exercise_instance_id.is_some()
    {
        return None;
    }
    let legacy_exercise_owner = sqlx::query_scalar::<_, bool>(LEGACY_EXERCISE_OWNER_SQL)
        .bind(container.id)
        .fetch_one(st.pg())
        .await
        .ok()?;
    if legacy_exercise_owner {
        return None;
    }
    proxy_target(&container)
}

#[derive(Clone)]
pub(super) enum ProxyTarget {
    Tcp(String),
    DockerLink { id: String, name: String, port: i32 },
    Worker(WorkerHandle),
}

impl ProxyTarget {
    pub(super) async fn open_tcp(self) -> Option<tokio::net::TcpStream> {
        match self {
            Self::Tcp(target) => tokio::net::TcpStream::connect(target).await.ok(),
            Self::DockerLink { id, name, port } => {
                crate::services::container::open_proxy_link(&id, &name, port)
                    .await
                    .ok()
            }
            Self::Worker(_) => None,
        }
    }
}

pub(super) fn proxy_target(container: &container::Model) -> Option<ProxyTarget> {
    if let Some(name) = container
        .ip
        .strip_prefix(crate::services::container::LINK_PREFIX)
    {
        return (container.is_proxy && !name.is_empty() && (1..=65535).contains(&container.port))
            .then(|| ProxyTarget::DockerLink {
                id: container.container_id.clone(),
                name: name.into(),
                port: container.port,
            });
    }
    if let Some(handle) = parse_worker_handle(&container.container_id) {
        return Some(ProxyTarget::Worker(handle));
    }
    target_endpoint(container).map(ProxyTarget::Tcp)
}

pub(super) fn game_proxy_target_identity(
    container: &container::Model,
    game_instance_id: Option<i32>,
) -> GameProxyTargetIdentity {
    GameProxyTargetIdentity {
        container_id: container.id,
        runtime_id: container.container_id.clone(),
        ip: container.ip.clone(),
        port: container.port,
        game_instance_id,
    }
}

/// Only ordinary endpoints may take the DNS/TCP path. Private Docker link
/// markers require a live owner and exact endpoint verification.
pub(super) fn target_endpoint(container: &container::Model) -> Option<String> {
    if container.ip.trim().is_empty() || container.ip.contains('@') || container.port <= 0 {
        return None;
    }
    Some(format!("{}:{}", container.ip, container.port))
}
