//! Account evidence is independent of the network. Never retain cookie material.
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

use std::net::IpAddr;
use std::sync::LazyLock;

use axum::http::{header, HeaderMap};
use uuid::Uuid;

use super::HoneypotAdmission;
use crate::middlewares::privilege_authentication::session_cookie_from_headers;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(super) struct Evidence {
    pub(super) kind: &'static str,
    pub(super) session_owner: Option<Uuid>,
}

impl Evidence {
    fn new(kind: &'static str) -> Self {
        Self {
            kind,
            session_owner: None,
        }
    }

    pub(super) fn protocol() -> Self {
        Self::new("protocol")
    }
}

impl HoneypotAdmission {
    pub(crate) fn classify(
        &mut self,
        headers: &HeaderMap,
        user: Option<Uuid>,
        same_origin: bool,
    ) -> bool {
        self.evidence = classify(headers, user, same_origin, self.sampled_hits > 0);
        self.evidence.kind == "verified"
    }
}

fn classify(headers: &HeaderMap, user: Option<Uuid>, same_origin: bool, sampled: bool) -> Evidence {
    // A sampled weight represents other requests that did not undergo authentication.
    if sampled {
        return Evidence::new("sampled");
    }
    let cookie = session_cookie_from_headers(headers).is_some();
    let bearer = headers.contains_key(header::AUTHORIZATION);
    let Some(id) = user else {
        return Evidence::new(if cookie || bearer {
            "invalid"
        } else {
            "anonymous"
        });
    };
    let site = headers.get("sec-fetch-site");
    if site.is_some_and(|s| s != "same-origin" && s != "none") {
        return Evidence::new("unverified");
    }
    if same_origin || (bearer && !cookie) {
        return Evidence::new("verified");
    }
    // A direct navigation may carry a valid cookie with no Origin or Referer.
    // Its session is contextual evidence only, never an actor or a team.
    if cookie
        && !bearer
        && !headers.contains_key(header::ORIGIN)
        && !headers.contains_key(header::REFERER)
    {
        return Evidence {
            kind: "sessionOnly",
            session_owner: Some(id),
        };
    }
    Evidence::new("unverified")
}

static DEV_RELAY: LazyLock<Option<String>> =
    LazyLock::new(|| std::env::var("RSCTF_DEV_HONEYPOT_PROXY_IP").ok());

pub(crate) fn client_address(headers: &HeaderMap, peer: Option<IpAddr>) -> Option<String> {
    let relay = DEV_RELAY.as_deref().and_then(|ip| ip.parse().ok());
    resolve(headers, peer, relay)
}

impl HoneypotAdmission {
    pub(crate) fn hide_unconfirmed_proxy(&mut self, peer: Option<IpAddr>) {
        if let Some(value) = DEV_RELAY.as_deref() {
            if value.is_empty() || value.parse::<IpAddr>().ok() != peer {
                self.ip_hint = None;
            }
        }
    }
}

// Only the explicitly configured private relay overwrites this single address.
// Do not extend global proxy trust to login, admission or other API routes.
fn resolve(headers: &HeaderMap, peer: Option<IpAddr>, relay: Option<IpAddr>) -> Option<String> {
    if relay.is_some() && peer == relay {
        let mut values = headers.get_all("x-rsctf-client-ip").iter();
        let ip = values.next()?.to_str().ok()?.parse::<IpAddr>().ok()?;
        return values.next().is_none().then(|| ip.to_string());
    }
    crate::services::anti_cheat::client_ip(headers, peer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::middlewares::privilege_authentication::set_session_cookie;

    #[test]
    fn provenance_separates_direct_verified_cross_site_and_unknown_visits() {
        let id = Some(Uuid::new_v4());
        let mut h = HeaderMap::new();
        assert_eq!(classify(&h, None, false, false).kind, "anonymous");
        h.insert(
            header::COOKIE,
            set_session_cookie("fixture", 60, false).parse().unwrap(),
        );
        assert_eq!(classify(&h, None, true, false).kind, "invalid");
        let direct = classify(&h, id, false, false);
        assert_eq!(direct.kind, "sessionOnly");
        assert_eq!(direct.session_owner, id);
        assert_eq!(classify(&h, id, true, false).kind, "verified");
        assert_eq!(classify(&h, id, true, true).kind, "sampled");
        h.insert(header::REFERER, "https://other.invalid/".parse().unwrap());
        assert_eq!(classify(&h, id, false, false), Evidence::new("unverified"));
        h.insert("sec-fetch-site", "cross-site".parse().unwrap());
        assert_eq!(classify(&h, id, true, false), Evidence::new("unverified"));
    }

    #[test]
    fn only_exact_relay_can_report_one_valid_address() {
        let relay = Some("192.0.2.1".parse().unwrap());
        let peer = Some("192.0.2.2".parse().unwrap());
        let mut h = HeaderMap::new();
        h.insert("x-rsctf-client-ip", "192.0.2.3".parse().unwrap());
        assert_eq!(resolve(&h, peer, relay).as_deref(), Some("192.0.2.2"));
        assert_eq!(resolve(&h, relay, relay).as_deref(), Some("192.0.2.3"));
        h.append("x-rsctf-client-ip", "192.0.2.4".parse().unwrap());
        assert!(resolve(&h, relay, relay).is_none());
    }
}
