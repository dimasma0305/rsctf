//! Shared, runtime-independent wire contract for RSCTF trusted workers.
//!
//! Protocol revisioning protects wire compatibility only. It has no relation to
//! Attack/Defense or King-of-the-Hill scoring, both of which remain constant.

mod control;
mod data;
mod enrollment;
mod flag_environment;
mod framing;
mod workload;

pub use control::*;
pub use data::*;
pub use enrollment::*;
pub use flag_environment::*;
pub use framing::*;
pub use workload::*;

/// Revision 3 removes persistent hosted A&D storage. Both peers require exact
/// agreement so an older worker cannot revive a mounted generation.
pub const PROTOCOL_REVISION: u16 = 3;

/// ALPN selected by the long-lived control connection.
pub const CONTROL_ALPN: &[u8] = b"rsctf-worker-control/1";

/// ALPN selected by the data connection carrying multiplexed streams.
pub const DATA_ALPN: &[u8] = b"rsctf-worker-data/1";
