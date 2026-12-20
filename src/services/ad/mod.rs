//! Attack-Defense service domain.

pub(crate) const AD_FLAG_LIFETIME_TICKS_DEFAULT: i32 = 5;

pub mod api_token;
pub(crate) mod desired_state;
pub mod engine;
pub(crate) mod forensics;
pub(crate) mod inspector_lifecycle;
pub(crate) mod koth_api_capability;
pub(crate) mod koth_capability_cache;
pub(crate) mod koth_provisioning;
pub(crate) mod koth_reporter;
pub(crate) mod koth_scoring;
pub(crate) mod late_roster;
pub(crate) mod maintenance;
pub mod patches;
pub(crate) mod provision;
pub(crate) mod provision_recovery;
pub(crate) mod reset;
#[cfg(test)]
pub(crate) mod reset_fixture;
pub(crate) mod review;
pub(crate) mod roster;
pub(crate) mod runtime_readiness;
pub mod scoring;
pub(crate) mod service_lifecycle;
pub(crate) mod snapshots;
pub mod ssh;
#[cfg(test)]
mod stateless_tests;
pub mod vpn;
