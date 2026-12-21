//! Timeline delta/snapshot projection helpers for [`MilieuApp`].

use serde_json::Value;

use crate::approval::{ApprovalOverlayState, ApprovalPrompt};
use crate::ui_state::{ActiveView, MilieuApp, TimelineEntry};

impl MilieuApp {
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

    pub(crate) fn append_reasoning_delta(&mut self, turn_id: u64, delta: &str, provisional: bool) {
        if provisional {
            self.ui_state.is_provisional = true;
        }
        if let Some(TimelineEntry::Reasoning {
            turn_id: tid,
            text,
            provisional: prev_prov,
        }) = self.timeline.last_mut()
            && *tid == turn_id
            && *prev_prov == provisional
        {
            text.push_str(delta);
            return;
        }
        self.timeline.push(TimelineEntry::Reasoning {
            turn_id,
            text: String::from(delta),
            provisional,
        });
    }

    pub(crate) fn append_text_delta(&mut self, turn_id: u64, delta: &str, provisional: bool) {
        if provisional {
            self.ui_state.is_provisional = true;
        }
        if let Some(TimelineEntry::Assistant {
            turn_id: tid,
            text,
            provisional: prev_prov,
        }) = self.timeline.last_mut()
            && *tid == turn_id
            && *prev_prov == provisional
        {
            text.push_str(delta);
            return;
        }
        self.timeline.push(TimelineEntry::Assistant {
            turn_id,
            text: String::from(delta),
            provisional,
        });
    }

    pub(crate) fn seal_provisional(&mut self) {
        self.ui_state.is_provisional = false;
        for entry in &mut self.timeline {
            match entry {
                TimelineEntry::Reasoning { provisional, .. }
                | TimelineEntry::Assistant { provisional, .. } => {
                    *provisional = false;
                }
                _ => {}
            }
        }
    }

    pub(crate) fn restore_messages_snapshot(&mut self, messages: &[Value]) {
        self.timeline.clear();
        self.ui_state.active_turn_id = None;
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
        let mut any_provisional = false;
        for item in messages {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let role = obj.get("role").and_then(Value::as_str).unwrap_or("");
            let prov = obj
                .get("provisional")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if prov {
                any_provisional = true;
            }
            match role {
                "user" => {
                    let content = obj.get("content").and_then(Value::as_str).unwrap_or("");
                    let steer = obj.get("steer").and_then(Value::as_bool).unwrap_or(false);
                    self.timeline.push(TimelineEntry::User {
                        text: String::from(content),
                        steer,
                    });
                }
                "assistant" => {
                    let content = obj.get("content").and_then(Value::as_str).unwrap_or("");
                    let reasoning = obj.get("reasoning").and_then(Value::as_str).unwrap_or("");
                    let mut turn_id = 0;
                    if let Some(tid) = obj.get("turn_id").and_then(Value::as_u64) {
                        turn_id = tid;
                    }
                    if prov && turn_id > 0 {
                        self.ui_state.active_turn_id = Some(turn_id);
                    }
                    if !reasoning.is_empty() {
                        self.timeline.push(TimelineEntry::Reasoning {
                            turn_id,
                            text: String::from(reasoning),
                            provisional: prov,
                        });
                    }
                    if !content.is_empty() || reasoning.is_empty() {
                        self.timeline.push(TimelineEntry::Assistant {
                            turn_id,
                            text: String::from(content),
                            provisional: prov,
                        });
                    }
                }
                "tool_call" => {
                    let call_id = obj
                        .get("tool_call_id")
                        .and_then(Value::as_u64)
                        .map_or_else(String::new, |id| id.to_string());
                    let tool_name = obj.get("tool_name").and_then(Value::as_str).unwrap_or("");
                    let args = obj.get("arguments").and_then(Value::as_str).unwrap_or("");
                    self.timeline.push(TimelineEntry::ToolCall {
                        call_id,
                        tool_name: String::from(tool_name),
                        args_preview: String::from(args),
                        running: false,
                        output_preview: String::new(),
                        truncated: None,
                    });
                }
                "tool_result" => {
                    let content = obj.get("content").and_then(Value::as_str).unwrap_or("");
                    self.timeline.push(TimelineEntry::Status {
                        text: String::from(content),
                    });
                }
                "system" => {
                    let content = obj.get("content").and_then(Value::as_str).unwrap_or("");
                    if !content.is_empty() {
                        self.push_compaction_from_snapshot(content);
                    }
                }
                _ => {}
            }
        }
        self.ui_state.is_provisional = any_provisional;
    }

    fn push_compaction_from_snapshot(&mut self, content: &str) {
        if self
            .ui_state
            .archived_blocks
            .iter()
            .any(|b| b.details == content)
        {
            return;
        }
        let summary = if let Some((first, rest)) = content.split_once('\n')
            && !rest.trim().is_empty()
            && !first.trim().is_empty()
        {
            first.trim().to_owned()
        } else {
            let char_count = content.chars().count();
            if char_count > 48 {
                let prefix: String = content.chars().take(45).collect();
                format!("{prefix}...")
            } else {
                String::from("Compacted context summary")
            }
        };
        self.push_archived_compaction(summary, content);
    }

    pub(crate) fn apply_approval_frame(
        &mut self,
        obj: &serde_json::Map<String, Value>,
    ) -> Result<(), String> {
        let prompt = ApprovalPrompt {
            seq: obj
                .get("seq")
                .and_then(Value::as_u64)
                .ok_or_else(|| String::from("approval_required missing `seq`"))?,
            turn_id: obj
                .get("turn_id")
                .and_then(Value::as_u64)
                .ok_or_else(|| String::from("approval_required missing `turn_id`"))?,
            reason: obj
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("Approval required")
                .to_owned(),
            expires_ms: obj.get("expires_ms").and_then(Value::as_u64),
            tool_name: obj
                .get("tool_name")
                .and_then(Value::as_str)
                .ok_or_else(|| String::from("approval_required missing `tool_name`"))?
                .to_owned(),
            rule_id: obj
                .get("rule_id")
                .and_then(Value::as_str)
                .ok_or_else(|| String::from("approval_required missing `rule_id`"))?
                .to_owned(),
            confirm_prompt: obj
                .get("confirm_prompt")
                .and_then(Value::as_str)
                .ok_or_else(|| String::from("approval_required missing `confirm_prompt`"))?
                .to_owned(),
            canonical_args_json: obj
                .get("canonical_args_json")
                .and_then(Value::as_str)
                .map(String::from),
            target_path: obj
                .get("target_path")
                .and_then(Value::as_str)
                .map(String::from),
            unified_diff: obj
                .get("unified_diff")
                .and_then(Value::as_str)
                .map(String::from),
            command_preview: obj
                .get("command_preview")
                .and_then(Value::as_str)
                .map(String::from),
            digest_hex: obj
                .get("digest")
                .and_then(Value::as_str)
                .ok_or_else(|| String::from("approval_required missing `digest`"))?
                .to_owned(),
        };
        let preserved_scroll = self.preserved_approval_scroll(prompt.turn_id, prompt.seq);
        let mut overlay = ApprovalOverlayState::from_prompt(prompt);
        overlay.diff_scroll = preserved_scroll;
        self.last_approval_scroll = None;
        self.approval_overlay = Some(overlay);
        self.ui_state.active_view = ActiveView::Approval;
        Ok(())
    }

    pub(crate) fn apply_tool_call_frame(
        &mut self,
        obj: &serde_json::Map<String, Value>,
    ) -> Result<(), String> {
        let call_id = obj
            .get("call_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let tool_name = obj
            .get("tool_name")
            .and_then(Value::as_str)
            .ok_or_else(|| String::from("tool_call missing `tool_name`"))?
            .to_owned();
        let args_preview = obj
            .get("args_preview")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let running = obj.get("running").and_then(Value::as_bool).unwrap_or(false);
        let output_preview = obj
            .get("output_preview")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let truncated = obj
            .get("truncated")
            .and_then(Value::as_object)
            .and_then(|tr| {
                let spilled_ref = tr.get("spilled_ref")?.as_str()?.to_owned();
                let omitted_bytes = tr.get("omitted_bytes")?.as_u64()?;
                Some((spilled_ref, omitted_bytes))
            });
        if !call_id.is_empty()
            && let Some(TimelineEntry::ToolCall {
                running: prev_run,
                output_preview: prev_out,
                truncated: prev_trunc,
                ..
            }) = self.timeline.iter_mut().rev().find(
                |e| matches!(e, TimelineEntry::ToolCall { call_id: cid, .. } if cid == &call_id),
            )
        {
            *prev_run = running;
            *prev_out = output_preview;
            *prev_trunc = truncated;
            return Ok(());
        }
        self.timeline.push(TimelineEntry::ToolCall {
            call_id,
            tool_name,
            args_preview,
            running,
            output_preview,
            truncated,
        });
        Ok(())
    }
}
