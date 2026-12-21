#![forbid(unsafe_code)]

//! Layer 4 async UDS bridge (`smol` 2) between `hexcore-protocol` v1 and Tau JSON-lines,
//! plus clean-room `pub mod vcr` offline fixture storage.

mod client;
mod error;
mod path;
mod state_store;
mod tau_server;
mod transport;
pub mod vcr;

#[cfg(test)]
mod tests;

pub use client::{BridgeConfig, HexCoreBridge};
pub use error::{BridgeError, MAX_SUN_PATH_BYTES};
pub use path::{bind_tau_listener, default_daemon_socket_path, validate_sun_path};
pub use state_store::{CursorState, XdgStateStore};
