//! Direct typed `hexcore-protocol` projection helpers for [`MilieuApp`].

use hexcore_protocol::{
    ControlCommand, EventPayload, SequencedEvent, TurnLifecycleStatus, WorkflowStepState,
};
use milieu_core::ProjectionStepOutcome;

use crate::bridge_driver::{BridgeCommand, BridgeEvent, InProcessBridgeHandle};
use crate::runs::{WorkflowRunView, WorkflowStepView};
use crate::ui_state::{ActiveView, MilieuApp, TimelineEntry, normalize_profile_slug};

impl MilieuApp {
    /// Attaches a typed [`InProcessBridgeHandle`] to receive events and send commands.
    pub fn attach_bridge(&mut self, handle: InProcessBridgeHandle) {
        self.bridge_handle = Some(handle);
    }

    /// Flushes queued [`BridgeCommand`]s and applies all ready [`BridgeEvent`]s.
    pub fn pump_bridge_once(&mut self) -> Result<usize, String> {
        let pending = std::mem::take(&mut self.pending_commands);
        if let Some(handle) = &self.bridge_handle {
            for cmd in pending {
                handle
                    .cmd_tx
                    .send(cmd)
                    .map_err(|err| format!("bridge command send failed: {err}"))?;
            }
        }
        let mut drained = Vec::new();
        if let Some(handle) = &self.bridge_handle {
            while let Ok(ev) = handle.evt_rx.try_recv() {
                drained.push(ev);
            }
        }
        let count = drained.len();
        for ev in drained {
            match ev {
                BridgeEvent::SnapshotSynced(proj) => self.apply_snapshot_projection(*proj),
                BridgeEvent::Events(events) => {
                    for seq_ev in &events {
                        self.apply_protocol_event(seq_ev);
                    }
                }
                BridgeEvent::Sessions(items) => self.set_work_items(items),
                BridgeEvent::ResolveError { code, detail } => {
                    self.handle_resolve_park_error(&code, &detail);
                }
                BridgeEvent::Notice(msg) => self.set_status_notice(msg),
            }
        }
        Ok(count)
    }

    /// Applies a raw JSON event line directly through `milieu-core` (including `"latent_memory"`
    /// envelopes projected from `hexcore_protocol::json::Json`), returning `true` when state changed.
    pub fn apply_raw_event_line(&mut self, line: &str) -> Result<bool, String> {
        let outcome = self
            .projection
            .apply_raw_event_line(line)
            .map_err(|err| err.detail)?;
        Ok(!matches!(
            outcome,
            ProjectionStepOutcome::IgnoredDuplicate { .. }
        ))
    }

    /// Applies one live [`SequencedEvent`] directly into `MilieuApp` (no JSON-lines).
    pub fn apply_protocol_event(&mut self, ev: &SequencedEvent) {
        let outcome = match self.projection.apply_event(ev) {
            Ok(out) => out,
            Err(err) => {
                self.set_status_notice(format!("Projection error: {err}"));
                return;
            }
        };
        if matches!(outcome, ProjectionStepOutcome::IgnoredDuplicate { .. }) {
            return;
        }
        self.ui_state.cost_label = self.projection.format_cost_label();
        match &ev.payload {
            EventPayload::TurnStarted { turn_id } => {
                self.ui_state.active_turn_id = Some(*turn_id);
                self.ui_state.is_provisional = true;
            }
            EventPayload::TextDelta { turn_id, delta } => {
                self.append_text_delta(*turn_id, delta, true);
            }
            EventPayload::ReasoningDelta { turn_id, delta } => {
                self.append_reasoning_delta(*turn_id, delta, true);
            }
            EventPayload::Retract { .. } => {
                self.apply_retract_from_projection();
            }
            EventPayload::TurnDone { .. } => {
                self.seal_provisional();
                self.ui_state.active_turn_id = None;
            }
            EventPayload::TurnStopped { reason, .. } => {
                self.seal_provisional();
                self.ui_state.active_turn_id = None;
                self.set_status_notice(format!("Turn stopped: {}", reason.as_str()));
            }
            EventPayload::TurnParked { .. } => {
                if let Some(parked) = self.projection.parked().cloned() {
                    self.apply_parked_approval(&parked);
                }
            }
            EventPayload::SoftInterrupt {
                source,
                client_id,
                note,
            } => {
                self.timeline.push(TimelineEntry::SoftInterrupt {
                    source: String::from(source.as_str()),
                    client_id: client_id.clone(),
                    note: note.clone(),
                });
            }
            EventPayload::RuntimeTelemetry {
                total_tokens,
                kv_total_pct,
                ..
            } => {
                self.ui_state.tokens_label = format!("{total_tokens} tok");
                self.ui_state.kv_label = format!("{kv_total_pct}%");
            }
            EventPayload::WorkflowProgress {
                turn_id,
                workflow,
                label,
                completed_steps,
                total_steps,
                steps,
            } => {
                self.runs_view.active_workflow = Some(WorkflowRunView {
                    turn_id: *turn_id,
                    workflow: workflow.clone(),
                    label: label.clone(),
                    completed_steps: *completed_steps,
                    total_steps: *total_steps,
                    steps: steps
                        .iter()
                        .map(|s| WorkflowStepView {
                            name: s.label.clone(),
                            status: String::from(match s.state {
                                WorkflowStepState::Done => "done",
                                WorkflowStepState::Active => "active",
                                WorkflowStepState::Queued => "queued",
                            }),
                        })
                        .collect(),
                });
            }
            EventPayload::EvidencePublished {
                turn_id,
                title,
                summary,
                artifact_ref,
                admission,
                exit,
            } => self.push_evidence_item(
                *turn_id,
                title,
                summary,
                artifact_ref.as_deref(),
                admission.as_str(),
                *exit,
            ),
            EventPayload::ToolCallCard {
                call_id,
                tool_name,
                args_preview,
                running,
                duration_ms,
                output_preview,
                truncated,
                ..
            } => {
                let trunc = truncated
                    .as_ref()
                    .map(|t| (t.spilled_ref.clone(), t.omitted_bytes));
                if let Some(ms) = duration_ms {
                    self.ui_state.latency_label = format!("{ms} ms");
                }
                self.upsert_tool_call(
                    call_id,
                    tool_name,
                    args_preview,
                    *running,
                    *duration_ms,
                    output_preview,
                    trunc,
                );
            }
            EventPayload::ControlApplied {
                ok: true,
                command: ControlCommand::SwitchModel { model_id },
                ..
            } => {
                self.ui_state.profile_label = String::from(normalize_profile_slug(model_id));
            }
            _ => {}
        }
        if self.projection.turn_status() == TurnLifecycleStatus::Idle {
            self.ui_state.is_provisional = false;
        }
    }

    /// Surfaces stale/expired park errors cleanly and queues a snapshot resync.
    pub fn handle_resolve_park_error(&mut self, code: &str, detail: &str) {
        self.approval_overlay = None;
        self.last_approval_scroll = None;
        if self.ui_state.active_view == ActiveView::Approval {
            self.ui_state.active_view = ActiveView::Chat;
        }
        self.set_status_notice(format!("Approval {code}: {detail}"));
        self.pending_commands.push(BridgeCommand::SyncSnapshot);
    }

    fn apply_retract_from_projection(&mut self) {
        self.timeline.retain(|e| {
            !matches!(
                e,
                TimelineEntry::Assistant {
                    provisional: true,
                    ..
                } | TimelineEntry::Reasoning {
                    provisional: true,
                    ..
                }
            )
        });
        let mut tid = 0u64;
        if let Some(active) = self.projection.active_turn_id() {
            tid = active;
        }
        if !self.projection.provisional_reasoning().is_empty() {
            let txt = self.projection.provisional_reasoning().to_owned();
            self.append_reasoning_delta(tid, &txt, true);
        }
        if !self.projection.provisional_text().is_empty() {
            let txt = self.projection.provisional_text().to_owned();
            self.append_text_delta(tid, &txt, true);
        }
    }

    pub(crate) fn append_reasoning_delta(&mut self, turn_id: u64, delta: &str, provisional: bool) {
        if provisional {
            self.ui_state.is_provisional = true;
        }
        if let Some(TimelineEntry::Reasoning {
            turn_id: tid,
            text,
            provisional: prev,
        }) = self.timeline.last_mut()
            && *tid == turn_id
            && *prev == provisional
        {
            text.push_str(delta);
            return;
        }
        self.timeline.push(TimelineEntry::Reasoning {
            turn_id,
            text: String::from(delta),
            provisional,
        });
    }

    pub(crate) fn append_text_delta(&mut self, turn_id: u64, delta: &str, provisional: bool) {
        if provisional {
            self.ui_state.is_provisional = true;
        }
        if let Some(TimelineEntry::Assistant {
            turn_id: tid,
            text,
            provisional: prev,
        }) = self.timeline.last_mut()
            && *tid == turn_id
            && *prev == provisional
        {
            text.push_str(delta);
            return;
        }
        self.timeline.push(TimelineEntry::Assistant {
            turn_id,
            text: String::from(delta),
            provisional,
        });
    }

    fn seal_provisional(&mut self) {
        self.ui_state.is_provisional = false;
        for entry in &mut self.timeline {
            if let TimelineEntry::Reasoning { provisional, .. }
            | TimelineEntry::Assistant { provisional, .. } = entry
            {
                *provisional = false;
            }
        }
    }

    pub(crate) fn push_compaction_from_snapshot(&mut self, content: &str) {
        if self
            .ui_state
            .archived_blocks
            .iter()
            .any(|b| b.details == content)
        {
            return;
        }
        let summary = if let Some((first, rest)) = content.split_once('\n')
            && !rest.trim().is_empty()
            && !first.trim().is_empty()
        {
            first.trim().to_owned()
        } else {
            String::from("Compacted context summary")
        };
        self.push_archived_compaction(summary, content);
    }

    #[allow(clippy::too_many_arguments)]
    fn upsert_tool_call(
        &mut self,
        call_id: &str,
        tool_name: &str,
        args_preview: &str,
        running: bool,
        duration_ms: Option<u64>,
        output_preview: &str,
        truncated: Option<(String, u64)>,
    ) {
        if !call_id.is_empty()
            && let Some(TimelineEntry::ToolCall {
                running: pr,
                duration_ms: pd,
                output_preview: po,
                truncated: pt,
                ..
            }) = self.timeline.iter_mut().rev().find(
                |e| matches!(e, TimelineEntry::ToolCall { call_id: cid, .. } if cid == call_id),
            )
        {
            *pr = running;
            *pd = duration_ms;
            *po = String::from(output_preview);
            *pt = truncated;
            return;
        }
        self.timeline.push(TimelineEntry::ToolCall {
            call_id: String::from(call_id),
            tool_name: String::from(tool_name),
            args_preview: String::from(args_preview),
            running,
            duration_ms,
            output_preview: String::from(output_preview),
            truncated,
            expanded: false,
        });
    }
}
