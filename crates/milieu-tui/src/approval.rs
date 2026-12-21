//! `AppMode::Approval` overlay state, local SHA-256 verification, and rendering.

use crossterm::event::{KeyCode, KeyEvent};
use hexcore_protocol::{ApprovalScope, confirm_prompt_digest_hex};
use milieu_core::{ParkedApprovalState, classify_tool_scope};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};

use crate::upstream::theme::Theme;

/// Prompt metadata displayed inside the confirmation approval overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalPrompt {
    pub seq: u64,
    pub turn_id: u64,
    pub reason: String,
    pub expires_ms: Option<u64>,
    pub tool_name: String,
    pub rule_id: String,
    pub confirm_prompt: String,
    pub canonical_args_json: Option<String>,
    pub target_path: Option<String>,
    pub unified_diff: Option<String>,
    pub command_preview: Option<String>,
    pub digest_hex: String,
}

impl ApprovalPrompt {
    /// Builds an [`ApprovalPrompt`] from a projected [`ParkedApprovalState`].
    #[must_use]
    pub fn from_parked(parked: &ParkedApprovalState) -> Self {
        Self {
            seq: parked.seq,
            turn_id: parked.turn_id,
            reason: parked.reason_summary.clone(),
            expires_ms: parked.expires_ms,
            tool_name: parked.approval.tool_name.clone(),
            rule_id: parked.approval.rule_id.clone(),
            confirm_prompt: parked.approval.confirm_prompt.clone(),
            canonical_args_json: Some(parked.approval.canonical_args_json.clone()),
            target_path: parked.approval.target_path.clone(),
            unified_diff: parked.approval.unified_diff.clone(),
            command_preview: parked.approval.command_preview.clone(),
            digest_hex: parked.approval.digest.clone(),
        }
    }
}

/// Fail-closed approval overlay state derived from [`ApprovalPrompt`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalOverlayState {
    pub prompt: ApprovalPrompt,
    pub digest_verified: bool,
    pub valid_session_scope: Option<ApprovalScope>,
    pub mismatch_warning: Option<String>,
}

/// Operator confirmation decision emitted by the approval overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalDecision {
    pub turn_id: u64,
    pub expected_seq: u64,
    pub approved: bool,
    pub approved_digest: Option<[u8; 32]>,
    pub scope: Option<ApprovalScope>,
    pub note: Option<String>,
}

impl ApprovalOverlayState {
    /// Verifies the prompt digest locally and computes the allowed session scope.
    #[must_use]
    pub fn from_prompt(prompt: ApprovalPrompt) -> Self {
        let parsed = decode_digest_hex(&prompt.digest_hex);
        let digest_verified = match (&prompt.canonical_args_json, parsed) {
            (Some(args), Some(_)) => {
                confirm_prompt_digest_hex(
                    &prompt.rule_id,
                    &prompt.tool_name,
                    args,
                    &prompt.confirm_prompt,
                ) == prompt.digest_hex
            }
            _ => false,
        };
        let valid_session_scope = classify_tool_scope(&prompt.tool_name);
        let mismatch_warning = if digest_verified {
            None
        } else {
            Some(String::from(
                "Digest mismatch: local SHA-256 verification failed; [y]/[a] blocked (fail-closed)",
            ))
        };
        Self {
            prompt,
            digest_verified,
            valid_session_scope,
            mismatch_warning,
        }
    }

    /// Processes a keypress in `ActiveView::Approval`, returning `(close_overlay, Option<ApprovalDecision>)`.
    #[must_use]
    pub fn handle_key(&self, key: KeyEvent) -> (bool, Option<ApprovalDecision>) {
        let parsed = decode_digest_hex(&self.prompt.digest_hex);
        match key.code {
            KeyCode::Char('y' | 'Y') => {
                if !self.digest_verified {
                    return (false, None);
                }
                let Some(digest_bytes) = parsed else {
                    return (false, None);
                };
                (
                    true,
                    Some(ApprovalDecision {
                        turn_id: self.prompt.turn_id,
                        expected_seq: self.prompt.seq,
                        approved: true,
                        approved_digest: Some(digest_bytes),
                        scope: Some(ApprovalScope::Once),
                        note: None,
                    }),
                )
            }
            KeyCode::Char('a' | 'A') => {
                if !self.digest_verified {
                    return (false, None);
                }
                let Some(scope) = self.valid_session_scope else {
                    return (false, None);
                };
                let Some(digest_bytes) = parsed else {
                    return (false, None);
                };
                (
                    true,
                    Some(ApprovalDecision {
                        turn_id: self.prompt.turn_id,
                        expected_seq: self.prompt.seq,
                        approved: true,
                        approved_digest: Some(digest_bytes),
                        scope: Some(scope),
                        note: None,
                    }),
                )
            }
            KeyCode::Char('n' | 'N') | KeyCode::Esc => (
                true,
                Some(ApprovalDecision {
                    turn_id: self.prompt.turn_id,
                    expected_seq: self.prompt.seq,
                    approved: false,
                    approved_digest: None,
                    scope: None,
                    note: None,
                }),
            ),
            _ => (false, None),
        }
    }
}

/// Decodes a 64-character lowercase hex SHA-256 digest string.
#[must_use]
pub fn decode_digest_hex(hex: &str) -> Option<[u8; 32]> {
    let bytes = hex.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (idx, pair) in bytes.as_chunks::<2>().0.iter().enumerate() {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        out[idx] = (hi << 4) | lo;
    }
    Some(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    }
}

/// Renders the confirmation approval overlay centered over the active terminal frame.
pub fn render_approval_overlay(
    frame: &mut Frame<'_>,
    area: Rect,
    overlay: &ApprovalOverlayState,
    theme: &Theme,
) {
    let box_area = centered_rect(area, 92, 86);
    frame.render_widget(Clear, box_area);

    let border_style = if overlay.digest_verified {
        theme.fg(theme.warning)
    } else {
        theme.fg(theme.error)
    };
    let block = Block::default()
        .title(" Approval Required ")
        .borders(Borders::ALL)
        .border_style(border_style);
    let inner = block.inner(box_area);
    frame.render_widget(block, box_area);

    let mut lines = Vec::new();
    let p = &overlay.prompt;
    lines.push(Line::from(vec![
        Span::styled("Tool: ", theme.bold_fg(theme.accent)),
        Span::styled(p.tool_name.clone(), theme.fg(theme.text)),
        Span::styled("  Rule: ", theme.bold_fg(theme.accent)),
        Span::styled(p.rule_id.clone(), theme.fg(theme.text)),
        Span::styled(format!("  Seq: {}", p.seq), theme.fg(theme.muted)),
    ]));
    if let Some(exp) = p.expires_ms {
        lines.push(Line::from(vec![
            Span::styled("Expires (ms): ", theme.bold_fg(theme.muted)),
            Span::styled(exp.to_string(), theme.fg(theme.warning)),
        ]));
    }
    if let Some(path) = &p.target_path {
        lines.push(Line::from(vec![
            Span::styled("Target: ", theme.bold_fg(theme.accent)),
            Span::styled(path.clone(), theme.fg(theme.text)),
        ]));
    }
    if let Some(cmd) = &p.command_preview {
        lines.push(Line::from(vec![
            Span::styled("Command: ", theme.bold_fg(theme.accent)),
            Span::styled(cmd.clone(), theme.fg(theme.markdown_code_fg)),
        ]));
    }
    lines.push(Line::from(vec![
        Span::styled("Prompt: ", theme.bold_fg(theme.text)),
        Span::styled(p.confirm_prompt.clone(), theme.fg(theme.text)),
    ]));
    if let Some(warn) = &overlay.mismatch_warning {
        lines.push(Line::from(Span::styled(
            warn.clone(),
            Style::default()
                .fg(theme.error.to_ratatui())
                .add_modifier(Modifier::BOLD),
        )));
    } else {
        lines.push(Line::from(vec![
            Span::styled("Digest: ", theme.bold_fg(theme.success)),
            Span::styled(
                format!("SHA-256 verified ({})", p.digest_hex),
                theme.fg(theme.success),
            ),
        ]));
    }
    if let Some(diff) = &p.unified_diff {
        lines.push(Line::from(Span::styled(
            "--- Diff ---",
            theme.fg(theme.muted),
        )));
        for diff_line in diff.lines() {
            let style = if diff_line.starts_with('+') && !diff_line.starts_with("+++") {
                theme.fg(theme.success)
            } else if diff_line.starts_with('-') && !diff_line.starts_with("---") {
                theme.fg(theme.error)
            } else if diff_line.starts_with("@@") {
                theme.fg(theme.accent)
            } else {
                theme.fg(theme.text)
            };
            lines.push(Line::from(Span::styled(diff_line.to_string(), style)));
        }
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(2)])
        .split(inner);
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), chunks[0]);

    let mut action_spans = Vec::new();
    if overlay.digest_verified {
        action_spans.push(Span::styled(
            "[y] Approve once  ",
            theme.bold_fg(theme.success),
        ));
        if let Some(scope) = overlay.valid_session_scope {
            action_spans.push(Span::styled(
                format!("[a] Approve ({})  ", scope.as_str()),
                theme.bold_fg(theme.accent),
            ));
        }
    }
    action_spans.push(Span::styled("[n]/Esc Deny", theme.bold_fg(theme.error)));
    frame.render_widget(Paragraph::new(Line::from(action_spans)), chunks[1]);
}

fn centered_rect(area: Rect, width_pct: u16, height_pct: u16) -> Rect {
    let vert = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - height_pct) / 2),
            Constraint::Percentage(height_pct),
            Constraint::Percentage((100 - height_pct) / 2),
        ])
        .split(area);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - width_pct) / 2),
            Constraint::Percentage(width_pct),
            Constraint::Percentage((100 - width_pct) / 2),
        ])
        .split(vert[1])[1]
}
