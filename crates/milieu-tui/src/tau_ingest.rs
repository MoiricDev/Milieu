//! Tau JSON-lines ingestion for [`MilieuApp`].

use serde_json::Value;

use crate::runs::{WorkItemView, WorkflowRunView, WorkflowStepView};
use crate::ui_state::{ActiveView, MilieuApp, SoftInterruptNotice, TimelineEntry};

const MAX_SOFT_INTERRUPTS: usize = 32;

impl MilieuApp {
    /// Applies one Tau JSON-lines frame to the UI state.
    pub fn apply_tau_line(&mut self, line: &str) -> Result<(), String> {
        let val: Value =
            serde_json::from_str(line).map_err(|e| format!("invalid tau JSON line: {e}"))?;
        let obj = val
            .as_object()
            .ok_or_else(|| String::from("tau line must be a JSON object"))?;
        let kind = obj
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| String::from("tau line missing string `type`"))?;
        match kind {
            "turn_started" => {
                let turn_id = req_u64(obj, "turn_id")?;
                self.ui_state.active_turn_id = Some(turn_id);
                self.ui_state.is_provisional = true;
            }
            "reasoning_delta" => {
                let turn_id = req_u64(obj, "turn_id")?;
                let delta = req_str(obj, "delta")?;
                let prov = opt_bool(obj, "provisional", true);
                self.append_reasoning_delta(turn_id, delta, prov);
            }
            "text_delta" => {
                let turn_id = req_u64(obj, "turn_id")?;
                let delta = req_str(obj, "delta")?;
                let prov = opt_bool(obj, "provisional", true);
                self.append_text_delta(turn_id, delta, prov);
            }
            "turn_done" => {
                let turn_id = req_u64(obj, "turn_id")?;
                self.seal_provisional();
                if let Some(cost) = obj.get("cost_label").and_then(Value::as_str)
                    && !cost.is_empty()
                {
                    self.ui_state.cost_label = String::from(cost);
                }
                self.ui_state.active_turn_id = None;
                self.clear_approval_if_turn(turn_id);
            }
            "turn_stopped" => {
                let turn_id = req_u64(obj, "turn_id")?;
                let reason = req_str(obj, "reason")?;
                self.ui_state.status_notice = Some(format!("Turn {turn_id} stopped ({reason})"));
                self.clear_approval_if_turn(turn_id);
            }
            "messages" => {
                let arr = obj
                    .get("messages")
                    .and_then(Value::as_array)
                    .ok_or_else(|| String::from("messages frame missing `messages` array"))?;
                self.restore_messages_snapshot(arr);
            }
            "approval_required" => self.apply_approval_frame(obj)?,
            "telemetry" => {
                if let Some(cost) = obj.get("cost_label").and_then(Value::as_str)
                    && !cost.is_empty()
                {
                    self.ui_state.cost_label = String::from(cost);
                }
            }
            "workflow_progress" => {
                let steps =
                    obj.get("steps")
                        .and_then(Value::as_array)
                        .map_or_else(Vec::new, |arr| {
                            arr.iter()
                                .filter_map(|v| v.as_object())
                                .map(|s| WorkflowStepView {
                                    name: opt_str_or_empty(s, "name"),
                                    status: match opt_str(s, "status") {
                                        Some(st) => st,
                                        None => String::from("queued"),
                                    },
                                })
                                .collect()
                        });
                self.runs_view.active_workflow = Some(WorkflowRunView {
                    turn_id: req_u64(obj, "turn_id")?,
                    workflow: req_str(obj, "workflow")?.to_owned(),
                    label: req_str(obj, "label")?.to_owned(),
                    completed_steps: req_u64(obj, "completed_steps")? as u32,
                    total_steps: req_u64(obj, "total_steps")? as u32,
                    steps,
                });
            }
            "soft_interrupt" => {
                let source = req_str(obj, "source")?.to_owned();
                let client_id = opt_str(obj, "client_id");
                let note = req_str(obj, "note")?.to_owned();
                if self.ui_state.soft_interrupts.len() >= MAX_SOFT_INTERRUPTS {
                    self.ui_state.soft_interrupts.remove(0);
                }
                self.ui_state.soft_interrupts.push(SoftInterruptNotice {
                    source: source.clone(),
                    client_id: client_id.clone(),
                    note: note.clone(),
                });
                self.timeline.push(TimelineEntry::SoftInterrupt {
                    source,
                    client_id,
                    note,
                });
            }
            "tool_call" => self.apply_tool_call_frame(obj)?,
            "status" => {
                let msg = req_str(obj, "message")?;
                self.ui_state.status_notice = Some(msg.to_owned());
                self.timeline.push(TimelineEntry::Status {
                    text: msg.to_owned(),
                });
            }
            "error" => {
                let msg = req_str(obj, "message")?;
                self.ui_state.status_notice = Some(format!("error: {msg}"));
                self.timeline.push(TimelineEntry::Status {
                    text: format!("error: {msg}"),
                });
            }
            "sessions" => self.apply_sessions_frame(obj),
            "ok" | "tool_progress" | "evidence" | "control_applied" | "session_info" | "models" => {
            }
            other => return Err(format!("unsupported tau frame type `{other}`")),
        }
        Ok(())
    }

    pub(crate) fn apply_sessions_frame(&mut self, obj: &serde_json::Map<String, Value>) {
        let Some(arr) = obj.get("sessions").and_then(Value::as_array) else {
            return;
        };
        let items = arr
            .iter()
            .filter_map(|v| v.as_object())
            .map(|s| WorkItemView {
                work_item_id: opt_str_or_empty(s, "work_item_id"),
                name: opt_str_or_empty(s, "name"),
                model_id: opt_str_or_empty(s, "model_id"),
                active: opt_bool(s, "active", false),
                turn_status: match opt_str(s, "turn_status") {
                    Some(v) => v,
                    None => String::from("idle"),
                },
            })
            .collect();
        self.set_work_items(items);
    }

    /// Clears stale/expired approval overlays cleanly, queues `get_messages` resync, and displays a notice.
    pub fn handle_resolve_park_error(&mut self, error_code: &str, detail: &str) {
        self.approval_overlay = None;
        self.last_approval_scroll = None;
        if self.ui_state.active_view == ActiveView::Approval {
            self.ui_state.active_view = ActiveView::Chat;
        }
        self.ui_state.status_notice = Some(format!("Stale approval ({error_code}): {detail}"));
        self.outbound_tau_lines.push(String::from(
            r#"{"type":"get_messages","session_id":"active"}"#,
        ));
    }

    fn clear_approval_if_turn(&mut self, turn_id: u64) {
        if let Some(overlay) = &self.approval_overlay
            && overlay.prompt.turn_id == turn_id
        {
            self.approval_overlay = None;
            self.last_approval_scroll = None;
            if self.ui_state.active_view == ActiveView::Approval {
                self.ui_state.active_view = ActiveView::Chat;
            }
        }
    }
}

fn req_u64(obj: &serde_json::Map<String, Value>, key: &str) -> Result<u64, String> {
    obj.get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("missing integer `{key}`"))
}

fn req_str<'a>(obj: &'a serde_json::Map<String, Value>, key: &str) -> Result<&'a str, String> {
    obj.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing string `{key}`"))
}

fn opt_str(obj: &serde_json::Map<String, Value>, key: &str) -> Option<String> {
    obj.get(key).and_then(Value::as_str).map(String::from)
}

fn opt_str_or_empty(obj: &serde_json::Map<String, Value>, key: &str) -> String {
    match obj.get(key).and_then(Value::as_str) {
        Some(v) => String::from(v),
        None => String::new(),
    }
}

fn opt_bool(obj: &serde_json::Map<String, Value>, key: &str, default: bool) -> bool {
    obj.get(key).and_then(Value::as_bool).unwrap_or(default)
}
