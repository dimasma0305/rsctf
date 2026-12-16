//! Runtime-role ownership rules for startup and background reconciliation.

use rsctf::models::internal::configs::RuntimeRole;

/// Only the development role opts into HTTP enrollment. Keep its mTLS
/// listener on the same explicitly trusted private address as the HTTP proxy.
pub(super) fn development_workers(
    role: RuntimeRole,
    allow_http: Option<&str>,
    cidrs: Option<&str>,
    origin: Option<&str>,
    endpoint: Option<&str>,
    listen: Option<&str>,
) -> anyhow::Result<bool> {
    if role != RuntimeRole::Development || matches!(allow_http, None | Some("false")) {
        return Ok(false);
    }
    if allow_http != Some("true") {
        anyhow::bail!("RSCTF_WORKER_ALLOW_HTTP must be true or false");
    }
    let origin = url::Url::parse(origin.unwrap_or_default())?;
    let address = endpoint
        .unwrap_or_default()
        .parse::<std::net::SocketAddrV4>()?;
    let ip = *address.ip();
    if address.port() == 0
        || listen != endpoint
        || origin.scheme() != "http"
        || origin.port() == Some(0)
        || origin.port_or_known_default() == Some(address.port())
        || origin.host() != Some(url::Host::Ipv4(ip))
        || origin.as_str() != format!("{}/", origin.origin().ascii_serialization())
    {
        anyhow::bail!("worker listener and public endpoint must match the private HTTP host");
    }

    let mut trusted = false;
    for value in cidrs.unwrap_or_default().split(',') {
        let network = value.trim().parse::<ipnet::Ipv4Net>()?;
        let [a, b, _, _] = network.addr().octets();
        let min_prefix = match (a, b) {
            (10, _) => 8,
            (172, 16..=31) => 12,
            (192, 168) => 16,
            (100, 64..=127) => 10,
            _ => anyhow::bail!("worker CIDRs must be private or shared IPv4 networks"),
        };
        if network.addr() != network.network() || network.prefix_len() < min_prefix {
            anyhow::bail!("invalid worker network boundary");
        }
        trusted |= network.contains(&ip);
    }
    if !trusted {
        anyhow::bail!("worker endpoint is outside RSCTF_WORKER_TRUSTED_CIDRS");
    }
    Ok(true)
}

pub(super) fn owns_suspicion_reconciliation(role: RuntimeRole) -> bool {
    matches!(
        role,
        RuntimeRole::All | RuntimeRole::Development | RuntimeRole::Control | RuntimeRole::Engine
    )
}

pub(super) fn owns_feed_reconciliation(role: RuntimeRole) -> bool {
    matches!(
        role,
        RuntimeRole::All | RuntimeRole::Development | RuntimeRole::Control | RuntimeRole::Engine
    )
}

pub(super) fn should_run_migrations(role: RuntimeRole, combined_migrations_disabled: bool) -> bool {
    role == RuntimeRole::Migrate
        || role == RuntimeRole::Development
        || (role == RuntimeRole::All && !combined_migrations_disabled)
}
