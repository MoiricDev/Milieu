#![no_std]
#![forbid(unsafe_code)]

//! Pure `#![no_std]` + `alloc` HexCore-to-Milieu stream projection, tool-class
//! scope classifier, and bounded `.jsonl` framing.

extern crate alloc;

pub mod jsonl;
pub mod projection;
mod projection_apply;
mod projection_types;
#[cfg(test)]
mod tests;

pub use jsonl::{
    BoundedJsonlReader, DEFAULT_MAX_DECODED_BYTES, DEFAULT_MAX_REQUEST_BYTES, JsonlError,
};
pub use projection::{
    CommittedTurnSummary, ParkedApprovalState, ProjectionError, ProjectionStepOutcome,
    StreamProjection, classify_tool_scope,
};
