//! Terminal key and paste input routing for [`MilieuApp`].

use crossterm::event::{Event as TerminalEvent, KeyCode, KeyEvent, KeyModifiers};

use crate::bridge_driver::BridgeCommand;
use crate::runs::RunsKeyOutcome;
use crate::ui_state::{
    ActiveView, ComposerLane, FocusPane, InspectorTab, MilieuApp, TimelineEntry,
};

impl MilieuApp {
    /// Processes a crossterm terminal event (key or bracketed paste) for the active view.
    pub fn handle_terminal_event(&mut self, ev: TerminalEvent) {
        match ev {
            TerminalEvent::Paste(text) => {
                if self.show_palette {
                    self.palette_query.push_str(&text);
                } else if self.ui_state.active_view == ActiveView::Chat {
                    self.composer.push_str(&text);
                }
            }
            TerminalEvent::Key(key) => {
                if self.show_palette {
                    self.handle_palette_key(key);
                    return;
                }
                match self.ui_state.active_view {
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
                        RunsKeyOutcome::Close => self.ui_state.active_view = ActiveView::Chat,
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
                }
            }
            _ => {}
        }
    }

    fn handle_palette_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.show_palette = false;
                self.palette_query.clear();
            }
            KeyCode::Enter => {
                let q = self.palette_query.trim().to_ascii_lowercase();
                self.show_palette = false;
                self.palette_query.clear();
                self.run_palette_command(&q);
            }
            KeyCode::Backspace => {
                self.palette_query.pop();
            }
            KeyCode::Char(ch) => self.palette_query.push(ch),
            _ => {}
        }
    }

    fn run_palette_command(&mut self, q: &str) {
        if q.contains("theme") || q.contains("paper") || q.contains("obsidian") {
            let next = self.theme.mode.toggle();
            self.set_theme_mode(next);
            self.ui_state.status_notice = Some(format!("Theme: {}", next.label()));
        } else if q.contains("runs") || q.contains("sess") {
            self.open_runs_view();
            self.pending_commands.push(BridgeCommand::ListSessions);
        } else if q.contains("steer") {
            self.lane = ComposerLane::Steer;
        } else if q.contains("immediate") {
            self.lane = ComposerLane::Immediate;
        } else if !q.is_empty() {
            self.composer.push_str(q);
        }
    }

    fn handle_chat_key(&mut self, key: KeyEvent) {
        let turn_in_flight = self.ui_state.is_provisional || self.ui_state.active_turn_id.is_some();
        match (key.code, key.modifiers) {
            (KeyCode::Char('k'), KeyModifiers::CONTROL) => {
                self.show_palette = true;
                self.palette_query.clear();
            }
            (KeyCode::Char('t'), KeyModifiers::CONTROL) => {
                let next = self.theme.mode.toggle();
                self.set_theme_mode(next);
                self.ui_state.status_notice = Some(format!("Theme: {}", next.label()));
            }
            (KeyCode::Char('b'), KeyModifiers::CONTROL) => {
                self.show_sessions_drawer = !self.show_sessions_drawer;
            }
            (KeyCode::Char('i'), KeyModifiers::NONE) if self.composer.is_empty() => {
                self.show_inspector_drawer = !self.show_inspector_drawer;
            }
            (KeyCode::Tab, _) => {
                self.focus_pane = match self.focus_pane {
                    FocusPane::Sessions => FocusPane::Stream,
                    FocusPane::Stream => FocusPane::Inspector,
                    FocusPane::Inspector => {
                        self.inspector_tab = match self.inspector_tab {
                            InspectorTab::Trace => InspectorTab::Evidence,
                            InspectorTab::Evidence => InspectorTab::Runs,
                            InspectorTab::Runs => InspectorTab::Trace,
                        };
                        FocusPane::Sessions
                    }
                };
            }
            (KeyCode::Esc, _) | (KeyCode::Char('c'), KeyModifiers::CONTROL) if turn_in_flight => {
                if let Some(tid) = self.ui_state.active_turn_id {
                    self.pending_commands
                        .push(BridgeCommand::AbortTurn { turn_id: tid });
                }
                self.ui_state.status_notice = Some(String::from("Abort requested for active turn"));
            }
            (KeyCode::Esc, _) => {
                self.show_sessions_drawer = false;
                self.show_inspector_drawer = false;
            }
            (KeyCode::F(2), _) => {
                self.open_runs_view();
                if self.bridge_handle.is_some() {
                    self.pending_commands.push(BridgeCommand::ListSessions);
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
            (KeyCode::Enter, KeyModifiers::ALT) => self.submit_composer(true),
            (KeyCode::Enter, KeyModifiers::SHIFT) => self.composer.push('\n'),
            (KeyCode::Enter, KeyModifiers::NONE) => {
                let steer = self.ui_state.is_provisional || self.lane == ComposerLane::Steer;
                self.submit_composer(steer);
            }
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

    fn submit_composer(&mut self, steer: bool) {
        let trimmed = self.composer.trim().to_owned();
        if trimmed.is_empty() {
            return;
        }
        self.composer.clear();
        self.timeline.push(TimelineEntry::User {
            text: trimmed.clone(),
            steer,
        });
        self.pending_commands.push(BridgeCommand::SubmitTurn {
            text: trimmed,
            steer,
        });
    }
}
