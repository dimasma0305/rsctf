//! Verify the owner namespace and the administrator-provisioned network.
//! This code never creates bridges or changes the host firewall.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use super::{denied, Link};
use crate::utils::error::AppResult;
use bollard::models::Network;
use ipnet::Ipv4Net;
use std::net::Ipv4Addr;
use std::time::Duration;

const MAX_LINKS: usize = 64;

pub(super) fn names(value: &str) -> AppResult<Vec<&str>> {
    if value.len() > 4096 {
        return Err(denied());
    }
    let names: Vec<_> = value.split(',').collect();
    if names.len() > MAX_LINKS
        || names.iter().enumerate().any(|(index, name)| {
            name.is_empty()
                || name.len() > 63
                || !name.as_bytes()[0].is_ascii_alphanumeric()
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                || names[..index].contains(name)
        })
    {
        return Err(denied());
    }
    Ok(names)
}

async fn output(executable: &str, args: &[&str]) -> AppResult<String> {
    let mut command = tokio::process::Command::new(executable);
    command
        .args(args)
        .env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .kill_on_drop(true)
        .stdin(std::process::Stdio::null());
    let output = tokio::time::timeout(Duration::from_secs(3), command.output())
        .await
        .map_err(|_| denied())?
        .map_err(|_| denied())?;
    if !output.status.success() || output.stdout.len() > 256 * 1024 {
        return Err(denied());
    }
    String::from_utf8(output.stdout).map_err(|_| denied())
}

fn leading_rules(table: &str, expected: &[&str]) -> bool {
    table
        .lines()
        .filter(|line| line.starts_with("-A "))
        .take(expected.len())
        .eq(expected.iter().copied())
}

pub(super) async fn firewall() -> AppResult<()> {
    let input = output("/usr/sbin/iptables", &["-w", "1", "-S", "INPUT"]).await?;
    let forward = output("/usr/sbin/iptables", &["-w", "1", "-S", "FORWARD"]).await?;
    if !leading_rules(
        &input,
        &[
            "-A INPUT -i rspx+ -m conntrack --ctstate ESTABLISHED --ctdir REPLY -j ACCEPT",
            "-A INPUT -i rspx+ -j DROP",
        ],
    ) || !leading_rules(
        &forward,
        &["-A FORWARD -i rspx+ -j DROP", "-A FORWARD -o rspx+ -j DROP"],
    ) {
        return Err(denied());
    }
    Ok(())
}

pub(super) fn layout(network: &Network, name: &str) -> AppResult<(Ipv4Addr, Ipv4Addr)> {
    let isolated = network
        .options
        .as_ref()
        .and_then(|o| o.get("com.docker.network.bridge.gateway_mode_ipv4"));
    let label = network
        .labels
        .as_ref()
        .and_then(|l| l.get("rsctf.proxy-link"));
    let subnets = network
        .ipam
        .as_ref()
        .and_then(|ipam| ipam.config.as_deref());
    let Some([config]) = subnets else {
        return Err(denied());
    };
    let cidr: Ipv4Net = config
        .subnet
        .as_deref()
        .ok_or_else(denied)?
        .parse()
        .map_err(|_| denied())?;
    if network.name.as_deref() != Some(name)
        || network.scope.as_deref() != Some("local")
        || network.driver.as_deref() != Some("bridge")
        || network.internal != Some(true)
        || network.enable_ipv6 != Some(false)
        || network.ingress == Some(true)
        || isolated.map(String::as_str) != Some("isolated")
        || label.map(String::as_str) != Some("v1")
        || !cidr.addr().is_private()
        || cidr.prefix_len() != 29
        || cidr != cidr.trunc()
    {
        return Err(denied());
    }
    let base = u32::from(cidr.addr());
    Ok(((base + 2).into(), (base + 3).into()))
}

#[derive(serde::Deserialize)]
struct Interface {
    address: String,
    ifname: String,
    addr_info: Vec<Address>,
}

#[derive(serde::Deserialize)]
struct Address {
    local: Option<Ipv4Addr>,
    prefixlen: u8,
}

pub(super) async fn owner(index: usize, network: &Network, link: &Link) -> AppResult<String> {
    let interface = format!("rspx{index}");
    // A family filter can suppress the link-layer address. Require both
    // Docker's MAC and the single assigned IPv4 address on this interface.
    let addresses = output("/usr/sbin/ip", &["-j", "addr", "show", "dev", &interface]).await?;
    let data: Vec<Interface> = serde_json::from_str(&addresses).map_err(|_| denied())?;
    let [device] = data.as_slice() else {
        return Err(denied());
    };
    let [addr] = device.addr_info.as_slice() else {
        return Err(denied());
    };
    let ipv6 =
        tokio::fs::read_to_string(format!("/proc/sys/net/ipv6/conf/{interface}/disable_ipv6"))
            .await
            .map_err(|_| denied())?;
    if device.ifname != interface
        || ipv6.trim() != "1"
        || addr.local != Some(link.owner_ip)
        || addr.prefixlen != 29
    {
        return Err(denied());
    }
    let entries = network.containers.as_ref().ok_or_else(denied)?;
    entries
        .iter()
        .find_map(|(id, entry)| {
            (entry.ipv4_address == Some(format!("{}/29", link.owner_ip))
                && entry.mac_address.as_deref() == Some(device.address.as_str()))
            .then(|| id.clone())
        })
        .ok_or_else(denied)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_names_and_first_rules_are_mandatory() {
        for value in ["", "x,x", "x,", "a,b c", "-x", "../x", "a:b", "a\n"] {
            assert!(names(value).is_err());
        }
        let many = (0..=MAX_LINKS)
            .map(|x| x.to_string())
            .collect::<Vec<_>>()
            .join(",");
        assert!(names(&many).is_err());
        assert!(names("a-0,b_1").is_ok());
        let drop = "-A INPUT -i rspx+ -j DROP";
        assert!(leading_rules(
            &format!("-P INPUT ACCEPT\n{drop}\n"),
            &[drop]
        ));
        assert!(!leading_rules(
            &format!("-A INPUT -j ACCEPT\n{drop}"),
            &[drop]
        ));
        assert!(!leading_rules("-P INPUT DROP", &[drop]));
    }
}
