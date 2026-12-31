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
                self.append_text_delta(*turn_id, delta);
            }
            EventPayload::ReasoningDelta { turn_id, delta } => {
                self.append_reasoning_delta(*turn_id, delta);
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
}
