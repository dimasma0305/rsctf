//! Match the network membership, host policy and exact endpoint generation.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use super::{
    denied, ContainerInspectResponse, DockerContainerManager, Link, Network, LINK_LABEL, PORT_LABEL,
};
use crate::services::container::OPERATION_LABEL;
use crate::utils::error::AppResult;

pub(super) fn canonical(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

pub(super) fn declared_port(info: &ContainerInspectResponse) -> AppResult<i32> {
    info.config
        .as_ref()
        .and_then(|config| config.labels.as_ref())
        .and_then(|labels| labels.get(PORT_LABEL))
        .and_then(|port| port.parse::<i32>().ok())
        .filter(|port| (1..=65535).contains(port))
        .ok_or_else(denied)
}

impl Link {
    pub(super) fn peer<'a>(&self, network: &'a Network) -> AppResult<Option<&'a str>> {
        if network.id.as_ref() != Some(&self.id)
            || super::guard::layout(network, &self.name)? != (self.owner_ip, self.target)
        {
            return Err(denied());
        }
        let entries = network.containers.as_ref().ok_or_else(denied)?;
        let owner = entries.get(&self.owner).ok_or_else(denied)?;
        if entries.len() > 2 || owner.ipv4_address != Some(format!("{}/29", self.owner_ip)) {
            return Err(denied());
        }
        let Some((id, peer)) = entries.iter().find(|(id, _)| **id != self.owner) else {
            return Ok(None);
        };
        if !canonical(id)
            || peer.ipv4_address != Some(format!("{}/29", self.target))
            || peer.ipv6_address.as_ref().is_some_and(|s| !s.is_empty())
        {
            return Err(denied());
        }
        Ok(Some(id))
    }

    pub(super) fn check_runtime(
        &self,
        info: &ContainerInspectResponse,
        id: &str,
        port: i32,
        running: bool,
    ) -> AppResult<()> {
        let host = info.host_config.as_ref().ok_or_else(denied)?;
        let labels = info
            .config
            .as_ref()
            .and_then(|c| c.labels.as_ref())
            .ok_or_else(denied)?;
        let settings = info.network_settings.as_ref().ok_or_else(denied)?;
        let networks = settings.networks.as_ref().ok_or_else(denied)?;
        let ep = networks.get(&self.name).ok_or_else(denied)?;
        if !canonical(id)
            || info.id.as_deref() != Some(id)
            || labels.get(LINK_LABEL) != Some(&self.id)
            || labels
                .get(OPERATION_LABEL)
                .is_none_or(|op| op.trim().is_empty())
            || declared_port(info)? != port
            || !super::deployment::matches(info)
            || host.network_mode.as_ref() != Some(&self.name)
            || host.publish_all_ports != Some(false)
            || host.port_bindings.as_ref().is_some_and(|b| !b.is_empty())
            || settings
                .ports
                .iter()
                .flat_map(|ports| ports.values())
                .flatten()
                .any(|v| !v.is_empty())
            || networks.len() != 1
            || ep.ipam_config.as_ref().and_then(|c| c.ipv4_address.clone())
                != Some(self.target.to_string())
            || ep
                .network_id
                .as_ref()
                .is_some_and(|value| !value.is_empty() && value != &self.id)
            || ep
                .global_ipv6_address
                .as_ref()
                .is_some_and(|ip| !ip.is_empty())
            || ep.ipam_config.as_ref().is_some_and(|ipam| {
                ipam.ipv6_address.as_ref().is_some_and(|ip| !ip.is_empty())
                    || ipam
                        .link_local_ips
                        .as_ref()
                        .is_some_and(|ips| !ips.is_empty())
            })
        {
            return Err(denied());
        }
        if running
            && (info.state.as_ref().and_then(|state| state.running) != Some(true)
                || ep.network_id.as_ref() != Some(&self.id)
                || ep.ip_address != Some(self.target.to_string())
                || ep
                    .endpoint_id
                    .as_deref()
                    .is_none_or(|value| !canonical(value)))
        {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) async fn endpoint(
        &self,
        manager: &DockerContainerManager,
        id: &str,
        port: i32,
    ) -> AppResult<String> {
        let info = manager
            .inspect_scoped_container(manager.client()?, id)
            .await?
            .ok_or_else(denied)?;
        self.check_runtime(&info, id, port, true)?;
        let network = manager
            .inspect_network(&self.id)
            .await?
            .ok_or_else(denied)?;
        if self.peer(&network)? != Some(id) {
            return Err(denied());
        }
        let generation = network
            .containers
            .as_ref()
            .and_then(|peers| peers.get(id))
            .and_then(|entry| entry.endpoint_id.as_ref())
            .ok_or_else(denied)?;
        let actual = info
            .network_settings
            .as_ref()
            .and_then(|settings| settings.networks.as_ref())
            .and_then(|networks| networks.get(&self.name))
            .and_then(|ep| ep.endpoint_id.as_ref());
        if actual != Some(generation) {
            return Err(denied());
        }
        Ok(generation.clone())
    }
}
