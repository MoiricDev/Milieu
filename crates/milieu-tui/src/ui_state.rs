//! Core `MilieuApp` UI state machine and terminal event handling.

use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use crossterm::event::{Event as TerminalEvent, KeyCode, KeyModifiers};
use milieu_core::{BoundedJsonlReader, DEFAULT_MAX_DECODED_BYTES, ParkedApprovalState};
use ratatui::Frame;

use crate::approval::{ApprovalDecision, ApprovalOverlayState, ApprovalPrompt};
use crate::bridge_driver::InProcessBridgeHandle;
use crate::runs::{RunsViewState, WorkItemView};
use crate::upstream::theme::{Theme, dark};

/// Active top-level UI view or modal overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveView {
    Chat,
    Approval,
    Runs,
}

/// Collapsed-by-default archived compaction entry in the timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivedBlock {
    pub id: u64,
    pub summary: String,
    pub details: String,
    pub expanded: bool,
}

/// Out-of-band soft-interrupt notice injected by another client or gateway.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoftInterruptNotice {
    pub source: String,
    pub client_id: Option<String>,
    pub note: String,
}

/// High-level observable UI state for `MilieuApp`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MilieuUiState {
    pub active_view: ActiveView,
    pub active_turn_id: Option<u64>,
    pub is_provisional: bool,
    pub cost_label: String,
    pub status_notice: Option<String>,
    pub archived_blocks: Vec<ArchivedBlock>,
    pub soft_interrupts: Vec<SoftInterruptNotice>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TimelineEntry {
    User {
        text: String,
        steer: bool,
    },
    Reasoning {
        turn_id: u64,
        text: String,
        provisional: bool,
    },
    Assistant {
        turn_id: u64,
        text: String,
        provisional: bool,
    },
    ToolCall {
        tool_name: String,
        args_preview: String,
        running: bool,
        output_preview: String,
    },
    Status {
        text: String,
    },
    SoftInterrupt {
        source: String,
        client_id: Option<String>,
        note: String,
    },
}

/// Stateful Milieu terminal UI model bridging `upstream` rendering and `milieu-bridge`.
pub struct MilieuApp {
    pub(crate) theme: Theme,
    pub(crate) ui_state: MilieuUiState,
    pub(crate) approval_overlay: Option<ApprovalOverlayState>,
    pub(crate) runs_view: RunsViewState,
    pub(crate) timeline: Vec<TimelineEntry>,
    pub(crate) composer: String,
    pub(crate) pending_approval_decision: Option<ApprovalDecision>,
    pub(crate) outbound_tau_lines: Vec<String>,
    pub(crate) bridge_stream: Option<UnixStream>,
    pub(crate) bridge_reader: BoundedJsonlReader,
    pub(crate) bridge_handle: Option<InProcessBridgeHandle>,
    pub(crate) next_archive_id: u64,
    pub(crate) scroll_from_bottom: usize,
    pub(crate) daemon_socket_path: Option<PathBuf>,
}

impl Default for MilieuApp {
    fn default() -> Self {
        Self::new()
    }
}

impl MilieuApp {
    /// Creates an idle [`MilieuApp`] with `"—"` unknown cost and dark theme.
    #[must_use]
    pub fn new() -> Self {
        Self {
            theme: dark(),
            ui_state: MilieuUiState {
                active_view: ActiveView::Chat,
                active_turn_id: None,
                is_provisional: false,
                cost_label: String::from("—"),
                status_notice: None,
                archived_blocks: Vec::new(),
                soft_interrupts: Vec::new(),
            },
            approval_overlay: None,
            runs_view: RunsViewState::default(),
            timeline: Vec::new(),
            composer: String::new(),
            pending_approval_decision: None,
            outbound_tau_lines: Vec::new(),
            bridge_stream: None,
            bridge_reader: BoundedJsonlReader::new(DEFAULT_MAX_DECODED_BYTES, false),
            bridge_handle: None,
            next_archive_id: 1,
            scroll_from_bottom: 0,
            daemon_socket_path: None,
        }
    }

    #[must_use]
    pub fn active_view(&self) -> ActiveView {
        self.ui_state.active_view
    }

    #[must_use]
    pub fn ui_state(&self) -> &MilieuUiState {
        &self.ui_state
    }

    #[must_use]
    pub fn approval_overlay(&self) -> Option<&ApprovalOverlayState> {
        self.approval_overlay.as_ref()
    }

    #[must_use]
    pub fn runs_view(&self) -> &RunsViewState {
        &self.runs_view
    }

    #[must_use]
    pub fn status_notice(&self) -> Option<&str> {
        self.ui_state.status_notice.as_deref()
    }

    #[must_use]
    pub fn cost_label(&self) -> &str {
        &self.ui_state.cost_label
    }

    #[must_use]
    pub fn composer_text(&self) -> &str {
        &self.composer
    }

    pub fn set_work_items(&mut self, items: Vec<WorkItemView>) {
        self.runs_view.work_items = items;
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
    }

    pub fn toggle_archived_fold(&mut self, index: usize) -> bool {
        if let Some(block) = self.ui_state.archived_blocks.get_mut(index) {
            block.expanded = !block.expanded;
            true
        } else {
            false
        }
    }

    pub fn open_runs_view(&mut self) {
        self.ui_state.active_view = ActiveView::Runs;
    }

    pub fn close_runs_view(&mut self) {
        if self.ui_state.active_view == ActiveView::Runs {
            self.ui_state.active_view = ActiveView::Chat;
        }
    }

    pub fn take_pending_approval_decision(&mut self) -> Option<ApprovalDecision> {
        self.pending_approval_decision.take()
    }

    pub fn take_outbound_tau_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.outbound_tau_lines)
    }

    /// Applies a projected [`ParkedApprovalState`] directly into `ActiveView::Approval`.
    pub fn apply_parked_approval(&mut self, parked: &ParkedApprovalState) {
        let prompt = ApprovalPrompt::from_parked(parked);
        self.approval_overlay = Some(ApprovalOverlayState::from_prompt(prompt));
        self.ui_state.active_view = ActiveView::Approval;
    }

    /// Processes a crossterm terminal event (key or bracketed paste) for the active view.
    pub fn handle_terminal_event(&mut self, ev: TerminalEvent) {
        match ev {
            TerminalEvent::Paste(text) => {
                if self.ui_state.active_view == ActiveView::Chat {
                    self.composer.push_str(&text);
                }
            }
            TerminalEvent::Key(key) => match self.ui_state.active_view {
                ActiveView::Approval => {
                    if let Some(overlay) = &self.approval_overlay {
                        let (close, decision) = overlay.handle_key(key);
                        if let Some(d) = decision {
                            self.pending_approval_decision = Some(d);
                        }
                        if close {
                            self.approval_overlay = None;
                            self.ui_state.active_view = ActiveView::Chat;
                        }
                    }
                }
                ActiveView::Runs => {
                    if self.runs_view.handle_key(key) {
                        self.ui_state.active_view = ActiveView::Chat;
                    }
                }
                ActiveView::Chat => self.handle_chat_key(key),
            },
            _ => {}
        }
    }

    /// Draws the active view and any open overlay onto `frame`.
    pub fn draw(&self, frame: &mut Frame<'_>) {
        crate::ui_render::draw_app(self, frame);
    }

    fn handle_chat_key(&mut self, key: crossterm::event::KeyEvent) {
        match (key.code, key.modifiers) {
            (KeyCode::F(2), _) => self.open_runs_view(),
            (KeyCode::F(3), _) => {
                self.toggle_archived_fold(0);
            }
            (KeyCode::PageUp, _) => {
                self.scroll_from_bottom = self.scroll_from_bottom.saturating_add(5);
            }
            (KeyCode::PageDown, _) => {
                self.scroll_from_bottom = self.scroll_from_bottom.saturating_sub(5);
            }
            (KeyCode::Char('z'), KeyModifiers::NONE)
                if self.composer.is_empty() && !self.ui_state.archived_blocks.is_empty() =>
            {
                self.toggle_archived_fold(0);
            }
            (KeyCode::Enter, KeyModifiers::NONE) => self.submit_composer(),
            (KeyCode::Backspace, _) => {
                self.composer.pop();
            }
            (KeyCode::Char(ch), KeyModifiers::NONE | KeyModifiers::SHIFT) => {
                self.composer.push(ch);
            }
            _ => {}
        }
    }

    fn submit_composer(&mut self) {
        let trimmed = self.composer.trim().to_owned();
        if trimmed.is_empty() {
            return;
        }
        self.composer.clear();
        let req_type = if self.ui_state.is_provisional {
            "steer"
        } else {
            "chat"
        };
        let steer = req_type == "steer";
        self.timeline.push(TimelineEntry::User {
            text: trimmed.clone(),
            steer,
        });
        let frame = serde_json::json!({
            "type": req_type,
            "session_id": "active",
            "text": trimmed,
        })
        .to_string();
        self.outbound_tau_lines.push(frame);
    }
}
