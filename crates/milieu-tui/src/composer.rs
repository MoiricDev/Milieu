//! Composer text/cursor editing and submission helpers for [`MilieuApp`].

use crossterm::event::{KeyCode, KeyEvent};

use crate::bridge_driver::BridgeCommand;
use crate::ui_state::{ComposerLane, MilieuApp, TimelineEntry};

impl MilieuApp {
    pub(crate) fn handle_palette_key(&mut self, key: KeyEvent) {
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
            self.set_status_notice(format!("Theme: {}", next.label()));
        } else if q.contains("runs") || q.contains("sess") {
            self.open_runs_view();
            self.pending_commands.push(BridgeCommand::ListSessions);
        } else if q.contains("abort") {
            self.request_explicit_abort();
        } else if q.contains("steer") {
            self.lane = ComposerLane::Steer;
        } else if q.contains("immediate") {
            self.lane = ComposerLane::Immediate;
        } else if !q.is_empty() {
            self.insert_composer_str(q);
        }
    }

    pub(crate) fn insert_composer_char(&mut self, ch: char) {
        let pos = self.composer_cursor.min(self.composer.len());
        self.composer.insert(pos, ch);
        self.composer_cursor = pos + ch.len_utf8();
    }

    pub(crate) fn insert_composer_str(&mut self, text: &str) {
        let pos = self.composer_cursor.min(self.composer.len());
        self.composer.insert_str(pos, text);
        self.composer_cursor = pos + text.len();
    }

    pub(crate) fn move_cursor_left(&mut self) {
        let pos = self.composer_cursor.min(self.composer.len());
        if let Some((prev, _)) = self.composer[..pos].char_indices().next_back() {
            self.composer_cursor = prev;
        }
    }

    pub(crate) fn move_cursor_right(&mut self) {
        let pos = self.composer_cursor.min(self.composer.len());
        if let Some(ch) = self.composer[pos..].chars().next() {
            self.composer_cursor = pos + ch.len_utf8();
        }
    }

    pub(crate) fn backspace_composer(&mut self) {
        let pos = self.composer_cursor.min(self.composer.len());
        if let Some((prev, _)) = self.composer[..pos].char_indices().next_back() {
            self.composer.drain(prev..pos);
            self.composer_cursor = prev;
        }
    }

    pub(crate) fn delete_at_cursor(&mut self) {
        let pos = self.composer_cursor.min(self.composer.len());
        if let Some(ch) = self.composer[pos..].chars().next() {
            self.composer.drain(pos..pos + ch.len_utf8());
        }
    }

    pub(crate) fn delete_to_line_start(&mut self) {
        let pos = self.composer_cursor.min(self.composer.len());
        self.composer.drain(..pos);
        self.composer_cursor = 0;
    }

    pub(crate) fn delete_prev_word(&mut self) {
        let pos = self.composer_cursor.min(self.composer.len());
        let mut cut = pos;
        while let Some((prev, ch)) = self.composer[..cut].char_indices().next_back() {
            if !ch.is_whitespace() {
                break;
            }
            cut = prev;
        }
        while let Some((prev, ch)) = self.composer[..cut].char_indices().next_back() {
            if ch.is_whitespace() {
                break;
            }
            cut = prev;
        }
        self.composer.drain(cut..pos);
        self.composer_cursor = cut;
    }

    pub(crate) fn submit_composer(&mut self, steer: bool) {
        let trimmed = self.composer.trim().to_owned();
        if trimmed.is_empty() {
            return;
        }
        self.composer.clear();
        self.composer_cursor = 0;
        self.scroll_from_bottom = 0;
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
