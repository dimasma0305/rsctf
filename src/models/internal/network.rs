//! The operator owns the web origins. Administrators can only select which
//! of those addresses to advertise in new VPN profiles and worker receipts.
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

use axum::http::{header::HOST, HeaderMap};
use std::net::Ipv4Addr;

#[derive(Clone, Debug, Default)]
pub(crate) struct Network(Vec<Alias>);

#[derive(Clone, Debug)]
struct Alias {
    ip: Ipv4Addr,
    authority: String,
    explicit_port: String,
    origin: String,
}

impl Network {
    pub(crate) fn parse(raw: &str, public_url: Option<&str>) -> anyhow::Result<Self> {
        if raw.trim().is_empty() {
            return Ok(Self::default());
        }
        let mut url = url::Url::parse(
            public_url
                .ok_or_else(|| anyhow::anyhow!("RSCTF_NETWORK_IPS requires RSCTF_PUBLIC_URL"))?,
        )?;
        let port = url
            .port_or_known_default()
            .ok_or_else(|| anyhow::anyhow!("Invalid public port"))?;
        let primary = url.host_str().and_then(|s| s.parse::<Ipv4Addr>().ok());
        let mut entries = Vec::<Alias>::new();
        for item in raw.split(',') {
            let ip = item.trim().parse::<Ipv4Addr>().map_err(|_| {
                anyhow::anyhow!("RSCTF_NETWORK_IPS requires comma-separated IPv4 addresses")
            })?;
            let [first, second, ..] = ip.octets();
            let private = ip.is_private() || (first == 100 && (64..=127).contains(&second));
            anyhow::ensure!(
                entries.len() < 16 && first != 0 && first < 224 && !ip.is_loopback()
                    && !ip.is_link_local() && (url.scheme() == "https" || private)
                    && Some(ip) != primary && !entries.iter().any(|entry| entry.ip == ip),
                "RSCTF_NETWORK_IPS accepts up to 16 unique additional unicast IPv4 addresses. HTTP requires private addresses"
            );
            url.set_ip_host(ip.into())
                .map_err(|_| anyhow::anyhow!("Invalid network origin"))?;
            entries.push(Alias {
                ip,
                authority: url[url::Position::BeforeHost..url::Position::AfterPort].to_owned(),
                explicit_port: format!("{ip}:{port}"),
                origin: url.origin().ascii_serialization(),
            });
        }
        Ok(Self(entries))
    }

    pub(crate) fn ips(&self) -> Vec<Ipv4Addr> {
        self.0.iter().map(|entry| entry.ip).collect()
    }

    fn matching(&self, headers: &HeaderMap) -> Option<&Alias> {
        let mut hosts = headers.get_all(HOST).iter();
        let host = hosts.next()?.to_str().ok()?;
        if hosts.next().is_some() {
            return None;
        }
        self.0
            .iter()
            .find(|entry| host == entry.authority || host == entry.explicit_port)
    }

    pub(crate) fn ip(&self, headers: &HeaderMap) -> Option<Ipv4Addr> {
        self.matching(headers).map(|entry| entry.ip)
    }

    pub(crate) fn origin(&self, headers: &HeaderMap) -> Option<&str> {
        self.matching(headers).map(|entry| entry.origin.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_ips_match_only_configured_authorities() {
        let network = Network::parse("192.168.70.5, 10.4.0.2", Some("http://100.85.0.1")).unwrap();
        let mut headers = HeaderMap::new();
        for name in ["192.168.70.5", "192.168.70.5:80", "10.4.0.2"] {
            headers.insert(HOST, name.parse().unwrap());
            assert_eq!(
                network.ip(&headers),
                name.split(':').next().unwrap().parse().ok()
            );
        }
        for bad in ["192.168.70.5:8080", "192.168.70.5.example", "10.0.0.1", ""] {
            headers.insert(HOST, bad.parse().unwrap());
            assert_eq!(network.ip(&headers), None);
        }
        let network = Network::parse("10.4.0.2", Some("https://ctf.example:8080")).unwrap();
        headers.insert(HOST, "10.4.0.2:8080".parse().unwrap());
        assert_eq!(network.origin(&headers), Some("https://10.4.0.2:8080"));
        headers.append(HOST, "10.4.0.2:8080".parse().unwrap());
        assert_eq!(network.ip(&headers), None);
    }

    #[test]
    fn network_ips_reject_unsafe_or_ambiguous_lists() {
        for raw in [
            "8.8.8.8",
            "127.0.0.1",
            "0.0.0.0",
            "10.0.0.1",
            "10.0.0.2,10.0.0.2",
            "10.0.0.2,",
            "10.1.2.3:80",
            "10.0.0.0/8",
            "224.0.0.1",
            "169.254.1.1",
        ] {
            assert!(Network::parse(raw, Some("http://10.0.0.1")).is_err());
        }
        assert!(Network::parse("10.0.0.2", None).is_err());
        assert!(Network::parse("", None).unwrap().ips().is_empty());
    }
}
