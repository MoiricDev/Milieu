#![no_std]
#![forbid(unsafe_code)]

//! Pure `#![no_std]` + `alloc` HexCore-to-Milieu stream projection, tool-class
//! scope classifier, and bounded `.jsonl` framing.

extern crate alloc;

pub mod jsonl;
#[cfg(kani)]
mod kani_projection_proofs;
#[cfg(kani)]
mod kani_proofs;
pub mod latent_memory;
pub mod projection;
mod projection_apply;
mod projection_types;
#[cfg(test)]
mod tests;

pub use jsonl::{BoundedJsonlReader, DEFAULT_MAX_DECODED_BYTES, JsonlError};
pub use latent_memory::{
    LatentMemorySnapshot, MAX_ENGRAM_HIT_BPS, format_bps_pct, format_bytes_compact,
    format_q16_factor, format_q16_metric, parse_latent_memory_json, parse_latent_memory_line,
};
pub use projection::{
    CommittedTurnSummary, ParkedApprovalState, ProjectionError, ProjectionStepOutcome,
    StreamProjection, classify_tool_scope,
};
