//! Terminal key and paste input routing for [`MilieuApp`].

use crossterm::event::{Event as TerminalEvent, KeyCode, KeyEvent, KeyModifiers};

use crate::runs::RunsKeyOutcome;
use crate::ui_state::{ActiveView, MilieuApp, TimelineEntry};

impl MilieuApp {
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
                    if let Some(overlay) = &mut self.approval_overlay {
                        let (close, decision) = overlay.handle_key(key);
                        if let Some(d) = decision {
                            self.pending_approval_decision = Some(d);
                        }
                        if close {
                            self.approval_overlay = None;
                            self.last_approval_scroll = None;
                            self.ui_state.active_view = ActiveView::Chat;
                        }
                    }
                }
                ActiveView::Runs => match self.runs_view.handle_key_outcome(key) {
                    RunsKeyOutcome::Stay => {}
                    RunsKeyOutcome::Close => {
                        self.ui_state.active_view = ActiveView::Chat;
                    }
                    RunsKeyOutcome::SwitchWorkItem(work_item_id) => {
                        self.ui_state.archived_blocks.clear();
                        self.archived_focus = None;
                        self.select_work_item(&work_item_id);
                        self.ui_state.active_view = ActiveView::Chat;
                        self.ui_state.status_notice =
                            Some(format!("Switched to work item {work_item_id}"));
                    }
                },
                ActiveView::Chat => self.handle_chat_key(key),
            },
            _ => {}
        }
    }

    fn handle_chat_key(&mut self, key: KeyEvent) {
        let turn_in_flight = self.ui_state.is_provisional || self.ui_state.active_turn_id.is_some();
        match (key.code, key.modifiers) {
            (KeyCode::Esc, _) | (KeyCode::Char('c'), KeyModifiers::CONTROL) if turn_in_flight => {
                self.outbound_tau_lines
                    .push(String::from(r#"{"type":"abort","session_id":"active"}"#));
                self.ui_state.status_notice = Some(String::from("Abort requested for active turn"));
            }
            (KeyCode::F(2), _) => {
                self.open_runs_view();
                if self.bridge_stream.is_some() {
                    self.outbound_tau_lines
                        .push(String::from(r#"{"type":"list_sessions"}"#));
                }
            }
            (KeyCode::F(3), _) => self.toggle_focused_archived_fold(),
            (KeyCode::PageUp, _) => {
                self.scroll_from_bottom = self.scroll_from_bottom.saturating_add(5);
            }
            (KeyCode::PageDown, _) => {
                self.scroll_from_bottom = self.scroll_from_bottom.saturating_sub(5);
            }
            (KeyCode::Char('z'), KeyModifiers::NONE)
                if self.composer.is_empty() && !self.ui_state.archived_blocks.is_empty() =>
            {
                self.toggle_focused_archived_fold();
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

    fn toggle_focused_archived_fold(&mut self) {
        let len = self.ui_state.archived_blocks.len();
        if len == 0 {
            return;
        }
        let idx = self.archived_focus.map_or(len - 1, |f| f.min(len - 1));
        let was_expanded = self.ui_state.archived_blocks[idx].expanded;
        self.ui_state.archived_blocks[idx].expanded = !was_expanded;
        if was_expanded && len > 1 {
            let next = if idx == 0 { len - 1 } else { idx - 1 };
            self.archived_focus = Some(next);
        } else {
            self.archived_focus = Some(idx);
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
