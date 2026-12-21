//! Snapshot projection mapping from `StreamProjection` into [`MilieuApp`].

use hexcore_protocol::VisibleRecordKind;
use milieu_core::StreamProjection;

use crate::ui_state::{ActiveView, MilieuApp, TimelineEntry};

impl MilieuApp {
    /// Applies a full [`StreamProjection`] snapshot into `MilieuApp` state.
    pub fn apply_snapshot_projection(&mut self, proj: StreamProjection) {
        self.timeline.clear();
        self.ui_state.active_turn_id = proj.active_turn_id();
        self.ui_state.cost_label = proj.format_cost_label();
        self.ui_state.is_provisional = proj.is_provisional();
        if let Some(overlay) = self.approval_overlay.take() {
            self.last_approval_scroll = Some((
                overlay.prompt.turn_id,
                overlay.prompt.seq,
                overlay.diff_scroll,
            ));
            if self.ui_state.active_view == ActiveView::Approval {
                self.ui_state.active_view = ActiveView::Chat;
            }
        }
        for rec in proj.visible_records() {
            match &rec.payload {
                VisibleRecordKind::UserMessage { content } => {
                    self.timeline.push(TimelineEntry::User {
                        text: content.clone(),
                        steer: false,
                    });
                }
                VisibleRecordKind::SteerInjected { content, .. } => {
                    self.timeline.push(TimelineEntry::User {
                        text: content.clone(),
                        steer: true,
                    });
                }
                VisibleRecordKind::AssistantMessage {
                    visible_text,
                    reasoning_content,
                    ..
                } => {
                    let mut tid = 0u64;
                    if let Some(t) = rec.turn_id {
                        tid = t;
                    }
                    if let Some(reasoning) = reasoning_content
                        && !reasoning.is_empty()
                    {
                        self.timeline.push(TimelineEntry::Reasoning {
                            turn_id: tid,
                            text: reasoning.clone(),
                            provisional: false,
                        });
                    }
                    self.timeline.push(TimelineEntry::Assistant {
                        turn_id: tid,
                        text: visible_text.clone(),
                        provisional: false,
                    });
                }
                VisibleRecordKind::ToolCallProposed {
                    tool_call_id,
                    tool_name,
                    concrete_args_json,
                } => {
                    self.timeline.push(TimelineEntry::ToolCall {
                        call_id: tool_call_id.to_string(),
                        tool_name: tool_name.clone(),
                        args_preview: concrete_args_json.clone(),
                        running: false,
                        duration_ms: None,
                        output_preview: String::new(),
                        truncated: None,
                        expanded: false,
                    });
                }
                VisibleRecordKind::ToolCallSettled {
                    tool_call_id,
                    inline_preview,
                    ..
                } => {
                    let cid = tool_call_id.to_string();
                    if let Some(TimelineEntry::ToolCall {
                        output_preview,
                        running,
                        ..
                    }) = self.timeline.iter_mut().rev().find(
                        |e| matches!(e, TimelineEntry::ToolCall { call_id, .. } if call_id == &cid),
                    ) {
                        *output_preview = inline_preview.clone();
                        *running = false;
                    } else {
                        self.timeline.push(TimelineEntry::Status {
                            text: inline_preview.clone(),
                        });
                    }
                }
                VisibleRecordKind::CompactionSummary { summary_text, .. } => {
                    self.push_compaction_from_snapshot(summary_text);
                }
            }
        }
        let mut active_tid = 0u64;
        if let Some(t) = proj.active_turn_id() {
            active_tid = t;
        }
        if !proj.provisional_reasoning().is_empty() {
            self.append_reasoning_delta(active_tid, proj.provisional_reasoning(), true);
        }
        if !proj.provisional_text().is_empty() {
            self.append_text_delta(active_tid, proj.provisional_text(), true);
        }
        if let Some(parked) = proj.parked() {
            self.apply_parked_approval(parked);
        }
        self.projection = proj;
    }
}
