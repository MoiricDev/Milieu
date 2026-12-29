//! Shared projection types, error type, cost formatting, and tool-class scope classifier.

use alloc::format;
use alloc::string::String;
use core::fmt;

use hexcore_protocol::{
    ApprovalPayload, ApprovalScope, SoftInterruptSource, TurnDoneStatus, TurnStopReason,
};

use crate::latent_memory::LatentMemorySnapshot;

/// Active confirmation park state projected from `EventPayload::TurnParked` or `snapshot.parked`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParkedApprovalState {
    pub seq: u64,
    pub turn_id: u64,
    pub reason_summary: String,
    pub expires_ms: Option<u64>,
    pub approval: ApprovalPayload,
    pub digest_verified: bool,
    pub valid_session_scope: Option<ApprovalScope>,
}

/// Sealed or interrupted turn summary committed on `EventPayload::TurnDone`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommittedTurnSummary {
    pub turn_id: u64,
    pub text: String,
    pub reasoning: String,
    pub stop_reason: TurnStopReason,
    pub status: TurnDoneStatus,
    pub pending_soft_interrupts: u32,
    pub turn_cost_uusd: Option<u64>,
}

/// Error returned when a protocol frame cannot be projected onto [`crate::StreamProjection`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectionError {
    pub detail: String,
}

impl fmt::Display for ProjectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.detail)
    }
}

/// Outcome of applying one [`hexcore_protocol::SequencedEvent`] to [`crate::StreamProjection`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectionStepOutcome {
    IgnoredDuplicate {
        seq: u64,
    },
    Applied,
    Retracted {
        turn_id: u64,
        to_seq: u64,
    },
    TurnDone(CommittedTurnSummary),
    TurnParked(ParkedApprovalState),
    SoftInterrupt {
        source: SoftInterruptSource,
        client_id: Option<String>,
        note: String,
    },
    LatentMemory(LatentMemorySnapshot),
}

/// Maps `approval.tool_name` to its valid session-approval scope (`None` disables `[a]` / `--session`).
#[must_use]
pub fn classify_tool_scope(tool_name: &str) -> Option<ApprovalScope> {
    match tool_name {
        "web_verify_fact" | "web_fetch_external" => Some(ApprovalScope::SessionNet),
        "patch_apply" | "edit_file" | "write_file" | "exec_command" | "profile_probe"
        | "shell_exec" => Some(ApprovalScope::SessionWrites),
        _ => None,
    }
}

/// Formats optional micro-USD turn cost (`None` renders `"—"`, never `"$0.00"`).
#[must_use]
pub(crate) fn format_uusd_cost_label(turn_cost_uusd: Option<u64>) -> String {
    match turn_cost_uusd {
        None => String::from("—"),
        Some(0) => String::from("$0.00"),
        Some(uusd) if uusd < 10_000 => {
            let dollars = uusd / 1_000_000;
            let ten_thousandths = (uusd % 1_000_000) / 100;
            format!("${dollars}.{ten_thousandths:04}")
        }
        Some(uusd) => {
            let dollars = uusd / 1_000_000;
            let cents = (uusd % 1_000_000) / 10_000;
            format!("${dollars}.{cents:02}")
        }
    }
}
