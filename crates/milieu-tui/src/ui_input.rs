//! Terminal key, detach, focus, and composer cursor input routing for [`MilieuApp`].

use std::time::{Duration, Instant};

use crossterm::event::{Event as TerminalEvent, KeyCode, KeyEvent, KeyModifiers};

use crate::bridge_driver::BridgeCommand;
use crate::runs::RunsKeyOutcome;
use crate::stream_pane::stream_max_scroll;
use crate::ui_state::{ActiveView, ComposerLane, FocusPane, InspectorTab, MilieuApp};

/// Returns `true` when `ev` should detach/quit `milieu tui` cleanly without aborting turns.
///
/// - `Ctrl+D` detaches immediately in `ActiveView::Chat` when the composer is empty (even mid-turn).
/// - Single `Ctrl+C` detaches when idle in `ActiveView::Chat`; double `Ctrl+C` within 800 ms
///   detaches even during an active turn or overlay without ever emitting `AbortTurn`.
pub fn should_detach_on_event(
    ev: &TerminalEvent,
    app: &MilieuApp,
    last_ctrl_c: &mut Option<Instant>,
) -> bool {
    let TerminalEvent::Key(key) = ev else {
        return false;
    };
    let ui = app.ui_state();
    let in_flight = ui.is_provisional || ui.active_turn_id.is_some();
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('d') {
        return app.active_view() == ActiveView::Chat && app.composer_text().is_empty();
    }
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        if !in_flight && app.active_view() == ActiveView::Chat {
            return true;
        }
        let now = Instant::now();
        if let Some(prev) = *last_ctrl_c
            && now.saturating_duration_since(prev) <= Duration::from_millis(800)
        {
            return true;
        }
        *last_ctrl_c = Some(now);
    }
    false
}

impl MilieuApp {
    /// Processes a crossterm terminal event (key or bracketed paste) for the active view.
    pub fn handle_terminal_event(&mut self, ev: TerminalEvent) {
        match ev {
            TerminalEvent::Paste(text) => {
                if self.show_palette {
                    self.palette_query.push_str(&text);
                } else if self.ui_state.active_view == ActiveView::Chat {
                    self.insert_composer_str(&text);
                }
            }
            TerminalEvent::Key(key) => {
                self.clear_status_notice();
                if self.show_palette {
                    self.handle_palette_key(key);
                    return;
                }
                match self.ui_state.active_view {
                    ActiveView::Approval => {
                        if let Some(overlay) = &mut self.approval_overlay {
                            let (close, decision) = overlay.handle_key(key);
                            if let Some(d) = decision {
                                if self.bridge_handle.is_some() {
                                    self.pending_commands
                                        .push(BridgeCommand::ResolvePark { decision: d });
                                } else {
                                    self.pending_approval_decision = Some(d);
                                }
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
                            self.switch_to_work_item(&work_item_id);
                            self.ui_state.active_view = ActiveView::Chat;
                        }
                    },
                    ActiveView::Chat => self.handle_chat_key(key),
                }
            }
            _ => {}
        }
    }

    fn handle_chat_key(&mut self, key: KeyEvent) {
        let turn_in_flight = self.ui_state.is_provisional || self.ui_state.active_turn_id.is_some();
        let sessions_nav = self.show_sessions_drawer || self.focus_pane == FocusPane::Sessions;

        if sessions_nav && self.handle_sessions_nav_key(key) {
            return;
        }
        if self.focus_pane == FocusPane::Inspector
            && self.composer.is_empty()
            && self.handle_inspector_nav_key(key)
        {
            return;
        }

        match (key.code, key.modifiers) {
            (KeyCode::Char('k'), KeyModifiers::CONTROL) => {
                self.show_palette = true;
                self.palette_query.clear();
            }
            (KeyCode::Char('t'), KeyModifiers::CONTROL) => {
                let next = self.theme.mode.toggle();
                self.set_theme_mode(next);
                self.set_status_notice(format!("Theme: {}", next.label()));
            }
            (KeyCode::Char('b'), KeyModifiers::CONTROL) => {
                self.show_sessions_drawer = !self.show_sessions_drawer;
                if self.show_sessions_drawer {
                    self.sync_selected_work_item();
                    if self.bridge_handle.is_some() {
                        self.pending_commands.push(BridgeCommand::ListSessions);
                    }
                }
            }
            (KeyCode::Char('o'), KeyModifiers::CONTROL) => {
                self.toggle_latest_tool_output();
            }
            (KeyCode::Char('o'), KeyModifiers::NONE)
                if self.composer.is_empty() && self.focus_pane == FocusPane::Stream =>
            {
                self.toggle_latest_tool_output();
            }
            (KeyCode::Char('i'), KeyModifiers::NONE) if self.composer.is_empty() => {
                self.show_inspector_drawer = !self.show_inspector_drawer;
            }
            (KeyCode::Tab, _) => self.cycle_focus_pane(),
            (KeyCode::Char('x'), KeyModifiers::CONTROL) if turn_in_flight => {
                self.request_explicit_abort();
            }
            (KeyCode::Char('c'), KeyModifiers::CONTROL) if turn_in_flight => {
                self.set_status_notice("Press Ctrl+C again or Ctrl+D to detach; Ctrl+X to abort");
            }
            (KeyCode::Esc, _) => {
                self.show_sessions_drawer = false;
                self.show_inspector_drawer = false;
                self.focus_pane = FocusPane::Stream;
            }
            (KeyCode::F(2), _) => {
                self.open_runs_view();
                if self.bridge_handle.is_some() {
                    self.pending_commands.push(BridgeCommand::ListSessions);
                }
            }
            (KeyCode::F(3), _) => self.toggle_focused_archived_fold(),
            (KeyCode::PageUp, _) => {
                let max_scroll = stream_max_scroll(self);
                self.scroll_from_bottom = self.scroll_from_bottom.saturating_add(5).min(max_scroll);
            }
            (KeyCode::PageDown, _) => {
                let max_scroll = stream_max_scroll(self);
                self.scroll_from_bottom = self.scroll_from_bottom.min(max_scroll).saturating_sub(5);
            }
            (KeyCode::Char('z'), KeyModifiers::NONE)
                if self.composer.is_empty() && !self.ui_state.archived_blocks.is_empty() =>
            {
                self.toggle_focused_archived_fold();
            }
            (KeyCode::Left, KeyModifiers::NONE) => self.move_cursor_left(),
            (KeyCode::Right, KeyModifiers::NONE) => self.move_cursor_right(),
            (KeyCode::Home, _) | (KeyCode::Char('a'), KeyModifiers::CONTROL) => {
                self.composer_cursor = 0;
            }
            (KeyCode::End, _) | (KeyCode::Char('e'), KeyModifiers::CONTROL) => {
                self.composer_cursor = self.composer.len();
            }
            (KeyCode::Char('u'), KeyModifiers::CONTROL) => self.delete_to_line_start(),
            (KeyCode::Char('w'), KeyModifiers::CONTROL) => self.delete_prev_word(),
            (KeyCode::Enter, KeyModifiers::ALT) => self.submit_composer(true),
            (KeyCode::Enter, KeyModifiers::SHIFT) => self.insert_composer_char('\n'),
            (KeyCode::Enter, KeyModifiers::NONE) => {
                let steer = self.ui_state.is_provisional || self.lane == ComposerLane::Steer;
                self.submit_composer(steer);
            }
            (KeyCode::Backspace, _) => self.backspace_composer(),
            (KeyCode::Delete, _) => self.delete_at_cursor(),
            (KeyCode::Char(ch), KeyModifiers::NONE | KeyModifiers::SHIFT) => {
                self.insert_composer_char(ch);
            }
            _ => {}
        }
    }

    fn handle_sessions_nav_key(&mut self, key: KeyEvent) -> bool {
        match (key.code, key.modifiers) {
            (KeyCode::Up, KeyModifiers::NONE) => {
                self.runs_view.selected_work_item =
                    self.runs_view.selected_work_item.saturating_sub(1);
                true
            }
            (KeyCode::Down, KeyModifiers::NONE) => {
                let max_idx = self.runs_view.work_items.len().saturating_sub(1);
                self.runs_view.selected_work_item = self
                    .runs_view
                    .selected_work_item
                    .saturating_add(1)
                    .min(max_idx);
                true
            }
            (KeyCode::Char('k' | 'K'), KeyModifiers::NONE | KeyModifiers::SHIFT)
                if self.composer.is_empty() =>
            {
                self.runs_view.selected_work_item =
                    self.runs_view.selected_work_item.saturating_sub(1);
                true
            }
            (KeyCode::Char('j' | 'J'), KeyModifiers::NONE | KeyModifiers::SHIFT)
                if self.composer.is_empty() =>
            {
                let max_idx = self.runs_view.work_items.len().saturating_sub(1);
                self.runs_view.selected_work_item = self
                    .runs_view
                    .selected_work_item
                    .saturating_add(1)
                    .min(max_idx);
                true
            }
            (KeyCode::Enter, KeyModifiers::NONE)
                if self.composer.is_empty() && !self.runs_view.work_items.is_empty() =>
            {
                let idx = self
                    .runs_view
                    .selected_work_item
                    .min(self.runs_view.work_items.len().saturating_sub(1));
                let wid = self.runs_view.work_items[idx].work_item_id.clone();
                self.switch_to_work_item(&wid);
                self.show_sessions_drawer = false;
                self.focus_pane = FocusPane::Stream;
                true
            }
            _ => false,
        }
    }

    fn handle_inspector_nav_key(&mut self, key: KeyEvent) -> bool {
        match (key.code, key.modifiers) {
            (KeyCode::Left, KeyModifiers::NONE) | (KeyCode::Char('h'), KeyModifiers::NONE) => {
                self.inspector_tab = match self.inspector_tab {
                    InspectorTab::Trace => InspectorTab::Runs,
                    InspectorTab::Evidence => InspectorTab::Trace,
                    InspectorTab::Runs => InspectorTab::Evidence,
                };
                true
            }
            (KeyCode::Right, KeyModifiers::NONE) | (KeyCode::Char('l'), KeyModifiers::NONE) => {
                self.inspector_tab = match self.inspector_tab {
                    InspectorTab::Trace => InspectorTab::Evidence,
                    InspectorTab::Evidence => InspectorTab::Runs,
                    InspectorTab::Runs => InspectorTab::Trace,
                };
                true
            }
            _ => false,
        }
    }

    fn cycle_focus_pane(&mut self) {
        self.focus_pane = match self.focus_pane {
            FocusPane::Sessions => FocusPane::Stream,
            FocusPane::Stream => FocusPane::Inspector,
            FocusPane::Inspector => {
                self.inspector_tab = match self.inspector_tab {
                    InspectorTab::Trace => InspectorTab::Evidence,
                    InspectorTab::Evidence => InspectorTab::Runs,
                    InspectorTab::Runs => InspectorTab::Trace,
                };
                self.sync_selected_work_item();
                FocusPane::Sessions
            }
        };
    }

    fn sync_selected_work_item(&mut self) {
        if let Some(idx) = self.runs_view.work_items.iter().position(|w| w.active) {
            self.runs_view.selected_work_item = idx;
        }
    }

    fn switch_to_work_item(&mut self, work_item_id: &str) {
        self.ui_state.archived_blocks.clear();
        self.archived_focus = None;
        self.evidence_items.clear();
        self.scroll_from_bottom = 0;
        self.select_work_item(work_item_id);
        self.set_status_notice(format!("Switched to work item {work_item_id}"));
    }

    pub(crate) fn request_explicit_abort(&mut self) {
        if let Some(tid) = self.ui_state.active_turn_id {
            self.pending_commands
                .push(BridgeCommand::AbortTurn { turn_id: tid });
            self.set_status_notice("Abort requested for active turn");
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
}
