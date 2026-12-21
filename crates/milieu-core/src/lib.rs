#![no_std]
#![forbid(unsafe_code)]

//! Pure `#![no_std]` + `alloc` HexCore-to-Milieu projection, Tau wire translation,
//! and bounded `.jsonl` framing.

extern crate alloc;

pub mod jsonl;
pub mod projection;
mod projection_apply;
mod projection_types;
pub mod tau;
mod tau_encode;
mod tau_snapshot;
#[cfg(test)]
mod tests;

pub use jsonl::{
    BoundedJsonlReader, DEFAULT_MAX_DECODED_BYTES, DEFAULT_MAX_REQUEST_BYTES, JsonlError,
};
pub use projection::{
    CommittedTurnSummary, ParkedApprovalState, ProjectionError, ProjectionStepOutcome,
    StreamProjection, classify_tool_scope,
};
pub use tau::{
    TauInbound, TauQueryKind, TranslatedTauRequest, encode_tau_error, encode_tau_messages_snapshot,
    encode_tau_ok, parse_tau_request, translate_hexcore_event_to_tau, translate_tau_request,
};
