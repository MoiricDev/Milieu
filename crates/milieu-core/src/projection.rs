//! Deterministic HexCore event stream projection state (`StreamProjection`).

use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use hexcore_protocol::json::Json;
use hexcore_protocol::{
    ApprovalPayload, ResponseResult, SequencedEvent, TurnLifecycleStatus, VisibleRecord,
    confirm_prompt_digest_hex, decode_event,
};

use crate::latent_memory::{LatentMemorySnapshot, parse_latent_memory_json};
use crate::projection_apply::{apply_event_inner, apply_snapshot_inner};
use crate::projection_types::format_uusd_cost_label;
pub use crate::projection_types::{
    CommittedTurnSummary, ParkedApprovalState, ProjectionError, ProjectionStepOutcome,
    classify_tool_scope,
};

pub(crate) const MAX_DELTA_UNDO_LOG: usize = 4096;
pub(crate) const MAX_COMMITTED_TURNS: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeltaKind {
    Text,
    Reasoning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeltaUndoEntry {
    pub(crate) turn_id: u64,
    pub(crate) seq: u64,
    pub(crate) kind: DeltaKind,
    pub(crate) byte_len: usize,
}

/// Deterministic client projection over one active HexCore work item stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamProjection {
    pub(crate) stream_epoch: Option<String>,
    pub(crate) head_seq: u64,
    pub(crate) snapshot_seq: u64,
    pub(crate) active_work_item_id: Option<u128>,
    pub(crate) turn_status: TurnLifecycleStatus,
    pub(crate) active_turn_id: Option<u64>,
    pub(crate) provisional_text: String,
    pub(crate) provisional_reasoning: String,
    pub(crate) delta_log: VecDeque<DeltaUndoEntry>,
    pub(crate) parked: Option<ParkedApprovalState>,
    pub(crate) turn_cost_uusd: Option<u64>,
    pub(crate) visible_records: Vec<VisibleRecord>,
    pub(crate) committed_turns: Vec<CommittedTurnSummary>,
    pub(crate) latent_memory: Option<LatentMemorySnapshot>,
}

impl Default for StreamProjection {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamProjection {
    /// Creates an empty projection in `Idle` state.
    #[must_use]
    pub fn new() -> Self {
        Self {
            stream_epoch: None,
            head_seq: 0,
            snapshot_seq: 0,
            active_work_item_id: None,
            turn_status: TurnLifecycleStatus::Idle,
            active_turn_id: None,
            provisional_text: String::new(),
            provisional_reasoning: String::new(),
            delta_log: VecDeque::new(),
            parked: None,
            turn_cost_uusd: None,
            visible_records: Vec::new(),
            committed_turns: Vec::new(),
            latent_memory: None,
        }
    }

    #[must_use]
    pub fn stream_epoch(&self) -> Option<&str> {
        self.stream_epoch.as_deref()
    }

    #[must_use]
    pub fn head_seq(&self) -> u64 {
        self.head_seq
    }

    #[must_use]
    pub fn snapshot_seq(&self) -> u64 {
        self.snapshot_seq
    }

    #[must_use]
    pub fn active_work_item_id(&self) -> Option<u128> {
        self.active_work_item_id
    }

    #[must_use]
    pub fn turn_status(&self) -> TurnLifecycleStatus {
        self.turn_status
    }

    #[must_use]
    pub fn active_turn_id(&self) -> Option<u64> {
        self.active_turn_id
    }

    #[must_use]
    pub fn provisional_text(&self) -> &str {
        &self.provisional_text
    }

    #[must_use]
    pub fn provisional_reasoning(&self) -> &str {
        &self.provisional_reasoning
    }

    #[must_use]
    pub fn is_provisional(&self) -> bool {
        matches!(
            self.turn_status,
            TurnLifecycleStatus::Active | TurnLifecycleStatus::Parked
        )
    }

    #[must_use]
    pub fn parked(&self) -> Option<&ParkedApprovalState> {
        self.parked.as_ref()
    }

    #[must_use]
    pub fn turn_cost_uusd(&self) -> Option<u64> {
        self.turn_cost_uusd
    }

    /// Returns `"—"` when `turn_cost_uusd` is `None`, never `"$0.00"`.
    #[must_use]
    pub fn format_cost_label(&self) -> String {
        format_uusd_cost_label(self.turn_cost_uusd)
    }

    #[must_use]
    pub fn visible_records(&self) -> &[VisibleRecord] {
        &self.visible_records
    }

    #[must_use]
    pub fn committed_turns(&self) -> &[CommittedTurnSummary] {
        &self.committed_turns
    }

    #[must_use]
    pub fn latent_memory(&self) -> Option<&LatentMemorySnapshot> {
        self.latent_memory.as_ref()
    }

    /// Returns `true` if `stream_epoch` changed or was previously unset (volatile state reset; caller must call `snapshot`).
    pub fn on_hello(&mut self, stream_epoch: &str, active_work_item_id: u128) -> bool {
        let changed = self.stream_epoch.as_deref() != Some(stream_epoch);
        if changed {
            self.reset_volatile();
            self.stream_epoch = Some(String::from(stream_epoch));
            self.active_work_item_id = Some(active_work_item_id);
            return true;
        }
        false
    }

    /// Advances `head_seq` monotonically from a validated persisted resume cursor.
    pub fn restore_head_seq(&mut self, seq: u64) {
        if seq > self.head_seq {
            self.head_seq = seq;
        }
    }

    /// Resets volatile projection state from a `ResponseResult::Snapshot` frame.
    pub fn apply_snapshot_response(
        &mut self,
        resp: &ResponseResult,
    ) -> Result<(), ProjectionError> {
        apply_snapshot_inner(self, resp)
    }

    /// Applies one sequenced event idempotently, maintaining provisional buffers and park state.
    pub fn apply_event(
        &mut self,
        ev: &SequencedEvent,
    ) -> Result<ProjectionStepOutcome, ProjectionError> {
        apply_event_inner(self, ev)
    }

    /// Applies one projected [`LatentMemorySnapshot`] idempotently with monotonic `seq` checks.
    pub fn apply_latent_memory(
        &mut self,
        snap: LatentMemorySnapshot,
    ) -> Result<ProjectionStepOutcome, ProjectionError> {
        if snap.seq == 0 {
            return Err(ProjectionError {
                detail: String::from("latent_memory seq must be >= 1"),
            });
        }
        if snap.seq <= self.head_seq {
            return Ok(ProjectionStepOutcome::IgnoredDuplicate { seq: snap.seq });
        }
        if let Some(active_id) = self.active_work_item_id {
            if snap.work_item_id != active_id {
                return Err(ProjectionError {
                    detail: format!(
                        "latent_memory work_item_id {} does not match active work_item_id {}",
                        snap.work_item_id, active_id
                    ),
                });
            }
        } else {
            self.active_work_item_id = Some(snap.work_item_id);
        }
        self.head_seq = snap.seq;
        self.latent_memory = Some(snap);
        Ok(ProjectionStepOutcome::LatentMemory(snap))
    }

    /// Projects a raw `hexcore_protocol::json::Json` `"latent_memory"` envelope directly.
    /// Returns `Err` if the envelope is not a valid `"latent_memory"` object.
    pub fn apply_raw_event_json(
        &mut self,
        doc: &Json,
    ) -> Result<ProjectionStepOutcome, ProjectionError> {
        match parse_latent_memory_json(doc)? {
            Some(snap) => self.apply_latent_memory(snap),
            None => Err(ProjectionError {
                detail: String::from("expected latent_memory JSON event envelope"),
            }),
        }
    }

    /// Projects a raw JSON event line: handles `"latent_memory"` directly via `Json` without
    /// requiring a protocol crate bump, and falls back to `hexcore_protocol::decode_event` for
    /// all standard v1 sequenced events.
    pub fn apply_raw_event_line(
        &mut self,
        line: &str,
    ) -> Result<ProjectionStepOutcome, ProjectionError> {
        let doc = Json::parse_strict(line).map_err(|e| ProjectionError {
            detail: format!("invalid JSON event line: {e}"),
        })?;
        if let Some(snap) = parse_latent_memory_json(&doc)? {
            return self.apply_latent_memory(snap);
        }
        let ev = decode_event(line).map_err(|e| ProjectionError {
            detail: format!("protocol decode error: {e}"),
        })?;
        self.apply_event(&ev)
    }

    /// Clears the active parked confirmation state after local/remote resolution.
    pub fn clear_park(&mut self) {
        self.parked = None;
        if self.turn_status == TurnLifecycleStatus::Parked {
            self.turn_status = TurnLifecycleStatus::Active;
        }
    }

    fn reset_volatile(&mut self) {
        self.head_seq = 0;
        self.snapshot_seq = 0;
        self.turn_status = TurnLifecycleStatus::Idle;
        self.active_turn_id = None;
        self.provisional_text.clear();
        self.provisional_reasoning.clear();
        self.delta_log.clear();
        self.parked = None;
        self.turn_cost_uusd = None;
        self.visible_records.clear();
        self.committed_turns.clear();
        self.latent_memory = None;
    }

    pub(crate) fn ensure_turn_active(&mut self, turn_id: u64) {
        if self.active_turn_id != Some(turn_id) {
            self.active_turn_id = Some(turn_id);
        }
        if !matches!(
            self.turn_status,
            TurnLifecycleStatus::Active | TurnLifecycleStatus::Parked
        ) {
            self.turn_status = TurnLifecycleStatus::Active;
        }
    }

    pub(crate) fn push_delta_entry(
        &mut self,
        turn_id: u64,
        seq: u64,
        kind: DeltaKind,
        byte_len: usize,
    ) {
        if self.delta_log.len() >= MAX_DELTA_UNDO_LOG {
            self.delta_log.pop_front();
        }
        self.delta_log.push_back(DeltaUndoEntry {
            turn_id,
            seq,
            kind,
            byte_len,
        });
    }

    pub(crate) fn retract_deltas(&mut self, turn_id: u64, to_seq: u64) {
        let mut text_trim = 0usize;
        let mut reasoning_trim = 0usize;
        self.delta_log.retain(|entry| {
            if entry.turn_id == turn_id && entry.seq > to_seq {
                match entry.kind {
                    DeltaKind::Text => text_trim = text_trim.saturating_add(entry.byte_len),
                    DeltaKind::Reasoning => {
                        reasoning_trim = reasoning_trim.saturating_add(entry.byte_len);
                    }
                }
                false
            } else {
                true
            }
        });
        if text_trim > 0 {
            let new_len = self.provisional_text.len().saturating_sub(text_trim);
            self.provisional_text.truncate(new_len);
        }
        if reasoning_trim > 0 {
            let new_len = self
                .provisional_reasoning
                .len()
                .saturating_sub(reasoning_trim);
            self.provisional_reasoning.truncate(new_len);
        }
        if self
            .parked
            .as_ref()
            .is_some_and(|p| p.turn_id == turn_id && p.seq > to_seq)
        {
            self.clear_park();
        }
    }
}

pub(crate) fn build_parked_state(
    seq: u64,
    turn_id: u64,
    reason_summary: &str,
    expires_ms: Option<u64>,
    approval: &ApprovalPayload,
) -> ParkedApprovalState {
    let expected = confirm_prompt_digest_hex(
        &approval.rule_id,
        &approval.tool_name,
        &approval.canonical_args_json,
        &approval.confirm_prompt,
    );
    ParkedApprovalState {
        seq,
        turn_id,
        reason_summary: String::from(reason_summary),
        expires_ms,
        approval: approval.clone(),
        digest_verified: expected == approval.digest,
        valid_session_scope: classify_tool_scope(&approval.tool_name),
    }
}
