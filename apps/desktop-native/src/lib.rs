//! Nocturne native desktop client.
//!
//! `engine` owns the network: relay discovery, the local SOCKS front end and
//! the relay this machine hosts while idle. `profile` owns what is remembered
//! between launches. The window in `main.rs` is a thin view over both, so the
//! tunnel path can be exercised without a display.

pub mod engine;
pub mod profile;
