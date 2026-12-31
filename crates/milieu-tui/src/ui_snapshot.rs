//! Snapshot projection mapping from `StreamProjection` into [`MilieuApp`].

use hexcore_protocol::{EvidenceExit, VisibleRecordKind};
use milieu_core::{ParkedApprovalState, StreamProjection};

use crate::approval::{ApprovalOverlayState, ApprovalPrompt};
use crate::bridge_driver::BridgeCommand;
use crate::runs::WorkItemView;
use crate::title_clean::{
    derive_snapshot_title, has_preamble_prefix, is_generic_session_name, sanitize_session_title,
};
use crate::ui_state::{
    ActiveView, ArchivedBlock, EvidenceItemView, MAX_EVIDENCE_ITEMS, MilieuApp, TimelineEntry,
    normalize_profile_slug,
};

impl MilieuApp {
    pub(crate) fn push_evidence_item(
        &mut self,
        turn_id: u64,
        title: &str,
        summary: &str,
        artifact_ref: Option<&str>,
        admission: &str,
        exit: Option<EvidenceExit>,
    ) {
        if title == "perf · turn" {
            self.perf_report.ingest_perf_evidence(turn_id, summary);
            return;
        }
        let exit_label = exit.map(|e| match e {
            EvidenceExit::Code(code) => format!("exit {code}"),
            EvidenceExit::Signal(sig) => format!("sig {sig}"),
        });
        if self.evidence_items.len() >= MAX_EVIDENCE_ITEMS {
            self.evidence_items.remove(0);
        }
        self.evidence_items.push(EvidenceItemView {
            turn_id,
            title: title.to_owned(),
            summary: summary.to_owned(),
            artifact_ref: artifact_ref.map(str::to_owned),
            admission: admission.to_owned(),
            exit_label,
        });
    }

    /// Applies a full [`StreamProjection`] snapshot into `MilieuApp` state.
    pub fn apply_snapshot_projection(&mut self, proj: StreamProjection) {
        if proj.active_work_item_id() != self.projection.active_work_item_id() {
            self.evidence_items.clear();
            self.perf_report.clear();
            self.scroll_from_bottom = 0;
        }
        self.timeline.clear();
        self.stream_cache.borrow_mut().invalidate_all();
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
            self.append_reasoning_delta(active_tid, proj.provisional_reasoning());
        }
        if !proj.provisional_text().is_empty() {
            self.append_text_delta(active_tid, proj.provisional_text());
        }
        if let Some(parked) = proj.parked() {
            self.apply_parked_approval(parked);
        }
        self.perf_report
            .derive_from_snapshot(proj.visible_records());
        self.projection = proj;
        self.sync_active_session_title_from_projection();
    }

    fn sync_active_session_title_from_projection(&mut self) {
        let Some(wid) = self.projection.active_work_item_id() else {
            return;
        };
        let Some(derived) = derive_snapshot_title(self.projection.visible_records()) else {
            return;
        };
        let wid_str = wid.to_string();
        if let Some(item) = self
            .runs_view
            .work_items
            .iter_mut()
            .find(|w| w.work_item_id == wid_str)
            && (is_generic_session_name(&item.name) || has_preamble_prefix(&item.name))
        {
            item.name = derived;
        }
    }

    pub(crate) fn preserved_approval_scroll(&self, turn_id: u64, seq: u64) -> usize {
        if let Some(existing) = &self.approval_overlay
            && existing.prompt.turn_id == turn_id
            && existing.prompt.seq == seq
        {
            return existing.diff_scroll;
        }
        if let Some((prev_tid, prev_seq, scroll)) = self.last_approval_scroll
            && prev_tid == turn_id
            && prev_seq == seq
        {
            return scroll;
        }
        0
    }

    /// Expands or collapses the most recent tool call that carries a non-empty `output_preview`.
    pub fn toggle_latest_tool_output(&mut self) -> bool {
        for (idx, entry) in self.timeline.iter_mut().enumerate().rev() {
            if let TimelineEntry::ToolCall {
                output_preview,
                expanded,
                ..
            } = entry
                && !output_preview.is_empty()
            {
                *expanded = !*expanded;
                self.stream_cache.borrow_mut().invalidate_from(idx);
                return true;
            }
        }
        false
    }

    pub fn set_work_items(&mut self, mut items: Vec<WorkItemView>) {
        for item in &mut items {
            if has_preamble_prefix(&item.name) {
                let cleaned = sanitize_session_title(&item.name);
                if !cleaned.is_empty() {
                    item.name = cleaned;
                }
            }
        }
        let active_idx = items.iter().position(|w| w.active);
        if let Some(idx) = active_idx {
            self.ui_state.profile_label =
                String::from(normalize_profile_slug(&items[idx].model_id));
        }
        self.runs_view.work_items = items;
        if let Some(idx) = active_idx {
            self.runs_view.selected_work_item = idx;
        } else {
            let max_idx = self.runs_view.work_items.len().saturating_sub(1);
            self.runs_view.selected_work_item = self.runs_view.selected_work_item.min(max_idx);
        }
        self.sync_active_session_title_from_projection();
    }

    pub fn push_archived_compaction(
        &mut self,
        summary: impl Into<String>,
        details: impl Into<String>,
    ) {
        let id = self.next_archive_id;
        self.next_archive_id = self.next_archive_id.saturating_add(1);
        self.ui_state.archived_blocks.push(ArchivedBlock {
            id,
            summary: summary.into(),
            details: details.into(),
            expanded: false,
        });
        self.archived_focus = Some(self.ui_state.archived_blocks.len() - 1);
    }

    pub fn toggle_archived_fold(&mut self, index: usize) -> bool {
        if let Some(block) = self.ui_state.archived_blocks.get_mut(index) {
            block.expanded = !block.expanded;
            self.archived_focus = Some(index);
            true
        } else {
            false
        }
    }

    pub fn open_runs_view(&mut self) {
        if let Some(idx) = self.runs_view.work_items.iter().position(|w| w.active) {
            self.runs_view.selected_work_item = idx;
        }
        self.ui_state.active_view = ActiveView::Runs;
    }

    pub fn select_work_item(&mut self, work_item_id: &str) {
        self.pending_commands.push(BridgeCommand::SwitchSession {
            target: String::from(work_item_id),
        });
        for item in &mut self.runs_view.work_items {
            item.active = item.work_item_id == work_item_id;
        }
    }

    pub fn apply_parked_approval(&mut self, parked: &ParkedApprovalState) {
        let prompt = ApprovalPrompt::from_parked(parked);
        let preserved_scroll = self.preserved_approval_scroll(prompt.turn_id, prompt.seq);
        let mut overlay = ApprovalOverlayState::from_prompt(prompt);
        overlay.diff_scroll = preserved_scroll;
        self.approval_overlay = Some(overlay);
        self.ui_state.active_view = ActiveView::Approval;
    }
}
