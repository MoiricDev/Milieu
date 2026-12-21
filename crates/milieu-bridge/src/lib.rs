#![forbid(unsafe_code)]

//! Layer 4 async UDS client (`smol` 2) speaking `hexcore-protocol` directly,
//! plus clean-room `pub mod vcr` offline fixture storage.

mod client;
mod error;
mod path;
mod state_store;
mod transport;
pub mod vcr;

#[cfg(test)]
mod tests;

pub use client::{BridgeConfig, HexCoreBridge, next_request_id};
pub use error::{BridgeError, MAX_SUN_PATH_BYTES};
pub use path::{default_daemon_socket_path, validate_sun_path};
pub use state_store::{CursorState, XdgStateStore};
