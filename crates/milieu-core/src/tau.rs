//! Tau JSON-lines inbound parsing and HexCore request translation.

use alloc::format;
use alloc::string::String;

use hexcore_protocol::json::Json;
use hexcore_protocol::{ControlCommand, SubmissionKind};

pub use crate::tau_encode::translate_hexcore_event_to_tau;
pub use crate::tau_snapshot::{encode_tau_error, encode_tau_messages_snapshot, encode_tau_ok};

/// Parsed inbound Tau JSON-lines request frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TauInbound {
    Chat {
        session_id: String,
        text: String,
    },
    Steer {
        session_id: String,
        text: String,
    },
    CancelChat {
        session_id: String,
    },
    Compact {
        session_id: String,
    },
    CreateSession,
    GetSessionInfo {
        session_id: String,
    },
    ListSessions,
    ListModels,
    SetModel {
        session_id: String,
        model_id: String,
    },
    GetMessages {
        session_id: String,
    },
    Subscribe {
        session_id: String,
    },
    Unsupported {
        op: String,
        reason: String,
    },
}

/// Read-only Tau query operations serviced from bridge state or daemon queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TauQueryKind {
    GetSessionInfo,
    ListSessions,
    ListModels,
    GetMessages,
    Subscribe,
}

/// Result of translating one [`TauInbound`] request against HexCore protocol semantics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TranslatedTauRequest {
    Submit(SubmissionKind),
    Query(TauQueryKind),
    Reject { message: String },
}

/// Parses one Tau JSON-lines request line into [`TauInbound`].
pub fn parse_tau_request(line: &str) -> Result<TauInbound, String> {
    let doc = Json::parse(line)?;
    if doc.as_object().is_none() {
        return Err(String::from("tau request must be a JSON object"));
    }
    let op = req_str(&doc, "type")?;
    match op.as_str() {
        "chat" => {
            let session_id = req_str(&doc, "session_id")?;
            let text = match doc.field("text") {
                Some(_) => req_str(&doc, "text")?,
                None => req_str(&doc, "message")?,
            };
            Ok(TauInbound::Chat { session_id, text })
        }
        "steer" => Ok(TauInbound::Steer {
            session_id: req_str(&doc, "session_id")?,
            text: req_str(&doc, "text")?,
        }),
        "cancel_chat" => Ok(TauInbound::CancelChat {
            session_id: req_str(&doc, "session_id")?,
        }),
        "abort" => Ok(TauInbound::CancelChat {
            session_id: match doc.field("session_id") {
                Some(_) => req_str(&doc, "session_id")?,
                None => String::from("active"),
            },
        }),
        "compact" => Ok(TauInbound::Compact {
            session_id: req_str(&doc, "session_id")?,
        }),
        "create_session" => Ok(TauInbound::CreateSession),
        "get_session_info" => Ok(TauInbound::GetSessionInfo {
            session_id: req_str(&doc, "session_id")?,
        }),
        "list_sessions" => Ok(TauInbound::ListSessions),
        "list_models" => Ok(TauInbound::ListModels),
        "set_model" => Ok(TauInbound::SetModel {
            session_id: req_str(&doc, "session_id")?,
            model_id: req_str(&doc, "model_id")?,
        }),
        "get_messages" => Ok(TauInbound::GetMessages {
            session_id: req_str(&doc, "session_id")?,
        }),
        "subscribe" => Ok(TauInbound::Subscribe {
            session_id: req_str(&doc, "session_id")?,
        }),
        "login" | "execute_tool" | "fire_hook" | "reload_plugins" => Ok(TauInbound::Unsupported {
            op: op.clone(),
            reason: format!("`{op}` is owned exclusively by HexCore custody"),
        }),
        other if other.starts_with("task_") => Ok(TauInbound::Unsupported {
            op: op.clone(),
            reason: format!("task mutation `{op}` is owned by HexCore custody"),
        }),
        other => Ok(TauInbound::Unsupported {
            op: String::from(other),
            reason: format!("operation `{other}` is not permitted under HexCore custody"),
        }),
    }
}

/// Translates one [`TauInbound`] request into a HexCore submission, local query, or deterministic rejection.
#[must_use]
pub fn translate_tau_request(
    req: &TauInbound,
    active_turn_id: Option<u64>,
    next_session_name: &str,
) -> TranslatedTauRequest {
    match req {
        TauInbound::Chat { text, .. } => TranslatedTauRequest::Submit(SubmissionKind::NewTurn {
            text: text.clone(),
            workflow: None,
        }),
        TauInbound::Steer { text, .. } => {
            TranslatedTauRequest::Submit(SubmissionKind::Steer { text: text.clone() })
        }
        TauInbound::CancelChat { .. } => match active_turn_id {
            Some(turn_id) => TranslatedTauRequest::Submit(SubmissionKind::AbortTurn { turn_id }),
            None => TranslatedTauRequest::Reject {
                message: String::from("cannot cancel chat: no active turn in HexCore session"),
            },
        },
        TauInbound::Compact { .. } => TranslatedTauRequest::Submit(SubmissionKind::Control {
            command: ControlCommand::CompactZone2 { target_pct: 50 },
        }),
        TauInbound::CreateSession => TranslatedTauRequest::Submit(SubmissionKind::Control {
            command: ControlCommand::SessionNew {
                name: String::from(next_session_name),
            },
        }),
        TauInbound::SetModel { model_id, .. } => {
            if model_id.is_empty() {
                TranslatedTauRequest::Reject {
                    message: String::from("set_model requires a non-empty model_id in HexCore"),
                }
            } else {
                TranslatedTauRequest::Submit(SubmissionKind::Control {
                    command: ControlCommand::SwitchModel {
                        model_id: model_id.clone(),
                    },
                })
            }
        }
        TauInbound::GetSessionInfo { .. } => {
            TranslatedTauRequest::Query(TauQueryKind::GetSessionInfo)
        }
        TauInbound::ListSessions => TranslatedTauRequest::Query(TauQueryKind::ListSessions),
        TauInbound::ListModels => TranslatedTauRequest::Query(TauQueryKind::ListModels),
        TauInbound::GetMessages { .. } => TranslatedTauRequest::Query(TauQueryKind::GetMessages),
        TauInbound::Subscribe { .. } => TranslatedTauRequest::Query(TauQueryKind::Subscribe),
        TauInbound::Unsupported { op, reason } => TranslatedTauRequest::Reject {
            message: format!("rejected `{op}`: {reason} (HexCore custody)"),
        },
    }
}

fn req_str(doc: &Json, key: &str) -> Result<String, String> {
    match doc.field(key).and_then(Json::as_str) {
        Some(val) => Ok(String::from(val)),
        None => Err(format!("missing required string field `{key}`")),
    }
}
