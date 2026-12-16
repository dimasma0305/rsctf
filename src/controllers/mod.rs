pub mod account;
pub mod admin;
pub mod api_contract;
pub mod api_token;
pub mod assets;
pub mod donations;
pub mod edit;
pub mod event_security;
pub mod exercise;
pub mod game;
pub mod honeypot;
pub mod info;
pub(crate) mod metrics;
pub mod oauth;
pub mod proxy;
pub mod team;
pub mod workers;

pub mod error_reports;
#[cfg(test)]
mod public_image_tests;

/// Give each in-process HTTP client a stable peer. Without ConnectInfo,
/// independent routers charge the same process-wide "unknown" rate bucket.
#[cfg(test)]
pub(crate) fn fixture_peer() -> axum::extract::ConnectInfo<std::net::SocketAddr> {
    use std::sync::atomic::{AtomicU16, Ordering};
    static NEXT_CLIENT: AtomicU16 = AtomicU16::new(1);
    let [hi, lo] = NEXT_CLIENT.fetch_add(1, Ordering::Relaxed).to_be_bytes();
    axum::extract::ConnectInfo(([10, 200, hi, lo], 4000).into())
}
