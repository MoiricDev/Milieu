//! `AppMode::Approval` overlay state, local SHA-256 verification, and scroll handling.

use crossterm::event::{KeyCode, KeyEvent};
use hexcore_protocol::{ApprovalScope, confirm_prompt_digest_hex};
use milieu_core::{ParkedApprovalState, classify_tool_scope};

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
    pub(crate) diff_scroll: usize,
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
            diff_scroll: 0,
        }
    }

    /// Returns the current line scroll offset for tall `unified_diff` payloads.
    #[must_use]
    pub fn diff_scroll(&self) -> usize {
        self.diff_scroll
    }

    /// Processes a keypress in `ActiveView::Approval`, returning `(close_overlay, Option<ApprovalDecision>)`.
    pub fn handle_key(&mut self, key: KeyEvent) -> (bool, Option<ApprovalDecision>) {
        let parsed = decode_digest_hex(&self.prompt.digest_hex);
        match key.code {
            KeyCode::Down | KeyCode::Char('j' | 'J') => {
                let max_scroll = self.max_diff_scroll();
                self.diff_scroll = self.diff_scroll.saturating_add(1).min(max_scroll);
                (false, None)
            }
            KeyCode::Up | KeyCode::Char('k' | 'K') => {
                self.diff_scroll = self.diff_scroll.saturating_sub(1);
                (false, None)
            }
            KeyCode::PageDown => {
                let max_scroll = self.max_diff_scroll();
                self.diff_scroll = self.diff_scroll.saturating_add(10).min(max_scroll);
                (false, None)
            }
            KeyCode::PageUp => {
                self.diff_scroll = self.diff_scroll.saturating_sub(10);
                (false, None)
            }
            KeyCode::Home => {
                self.diff_scroll = 0;
                (false, None)
            }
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

    fn max_diff_scroll(&self) -> usize {
        self.prompt
            .unified_diff
            .as_deref()
            .map_or(0, |d| d.lines().count().saturating_sub(1))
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
