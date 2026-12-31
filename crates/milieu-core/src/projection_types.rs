//! Shared projection types, error type, cost formatting, and tool-class scope classifier.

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

pub(crate) fn push_u128_ascii(out: &mut String, mut val: u128) {
    if val == 0 {
        out.push('0');
        return;
    }
    let mut buf = [0u8; 39];
    let mut len = 0usize;
    while val > 0 {
        buf[len] = b'0' + (val % 10) as u8;
        len += 1;
        val /= 10;
    }
    while len > 0 {
        len -= 1;
        out.push(buf[len] as char);
    }
}

fn write_u64_ascii(buf: &mut [u8; 24], mut pos: usize, mut val: u64) -> usize {
    if val == 0 {
        buf[pos] = b'0';
        return pos + 1;
    }
    let mut tmp = [0u8; 20];
    let mut len = 0usize;
    while val > 0 {
        tmp[len] = b'0' + (val % 10) as u8;
        len += 1;
        val /= 10;
    }
    while len > 0 {
        len -= 1;
        buf[pos] = tmp[len];
        pos += 1;
    }
    pos
}

fn write_fixed_digits(buf: &mut [u8; 24], mut pos: usize, mut val: u64, width: usize) -> usize {
    let mut tmp = [b'0'; 4];
    let mut i = width;
    while i > 0 {
        i -= 1;
        tmp[i] = b'0' + (val % 10) as u8;
        val /= 10;
    }
    let mut j = 0usize;
    while j < width {
        buf[pos] = tmp[j];
        pos += 1;
        j += 1;
    }
    pos
}

#[must_use]
pub(crate) fn format_uusd_cost_ascii(uusd: u64) -> ([u8; 24], usize) {
    let mut buf = [0u8; 24];
    if uusd == 0 {
        buf[..5].copy_from_slice(b"$0.00");
        return (buf, 5);
    }
    buf[0] = b'$';
    let dollars = uusd / 1_000_000;
    let mut pos = write_u64_ascii(&mut buf, 1, dollars);
    buf[pos] = b'.';
    pos += 1;
    if uusd < 10_000 {
        let ten_thousandths = uusd / 100;
        pos = write_fixed_digits(&mut buf, pos, ten_thousandths, 4);
    } else {
        let cents = (uusd % 1_000_000) / 10_000;
        pos = write_fixed_digits(&mut buf, pos, cents, 2);
    }
    (buf, pos)
}

/// Formats optional micro-USD turn cost (`None` renders `"—"`, never `"$0.00"`).
#[must_use]
pub(crate) fn format_uusd_cost_label(turn_cost_uusd: Option<u64>) -> String {
    let Some(uusd) = turn_cost_uusd else {
        return String::from("—");
    };
    let (buf, len) = format_uusd_cost_ascii(uusd);
    let mut out = String::with_capacity(len);
    let mut i = 0usize;
    while i < len {
        out.push(buf[i] as char);
        i += 1;
    }
    out
}
