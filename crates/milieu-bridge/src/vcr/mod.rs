//! Clean-room offline VCR fixture store (`docs/specs/milieu-vcr.md`).

mod config;
mod error;
mod escaped;
mod fs_guard;
mod keys;
pub(crate) mod session;
mod store;

pub use config::{VcrConfig, VcrMode};
pub use error::{VcrError, request_mismatch};
pub use escaped::EscapedBytes;
pub use keys::{ArtifactKind, ByteLimit, CassetteKey, MAX_CASSETTE_BYTES};
pub use session::{VcrCassette, VcrExchange};
pub use store::VcrStore;
