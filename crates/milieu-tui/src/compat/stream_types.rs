//! Streaming phase and event variants for `upstream` compatibility.

use serde::{Deserialize, Serialize};

use crate::compat::types::{AssistantMessage, StopReason, ToolCall, UserMessage};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AgentPhase {
    #[default]
    Idle,
    Waiting,
    Preparing,
    Connecting,
    Thinking,
    Responding,
    ToolExec,
    Compacting,
    RateLimited,
}

impl AgentPhase {
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Waiting => "waiting...",
            Self::Preparing => "preparing...",
            Self::Connecting => "sending request...",
            Self::Thinking => "thinking...",
            Self::Responding => "working...",
            Self::ToolExec => "running tools...",
            Self::Compacting => "compacting...",
            Self::RateLimited => "rate limited...",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StreamEvent {
    Start {
        partial: AssistantMessage,
    },
    TextStart {
        content_index: usize,
        partial: AssistantMessage,
    },
    TextDelta {
        content_index: usize,
        delta: String,
        partial: AssistantMessage,
    },
    TextEnd {
        content_index: usize,
        content: String,
        partial: AssistantMessage,
    },
    ThinkingStart {
        content_index: usize,
        partial: AssistantMessage,
    },
    ThinkingDelta {
        content_index: usize,
        delta: String,
        partial: AssistantMessage,
    },
    ThinkingEnd {
        content_index: usize,
        content: String,
        partial: AssistantMessage,
    },
    ToolcallStart {
        content_index: usize,
        partial: AssistantMessage,
    },
    ToolcallDelta {
        content_index: usize,
        delta: String,
        partial: AssistantMessage,
    },
    ToolcallEnd {
        content_index: usize,
        tool_call: ToolCall,
        partial: AssistantMessage,
    },
    ToolOutputDelta {
        tool_call_id: String,
        delta: String,
    },
    ToolResult {
        tool_call_id: String,
        tool_name: String,
        is_error: bool,
        content: String,
        summary: Option<String>,
    },
    Done {
        reason: StopReason,
        message: AssistantMessage,
    },
    Error {
        reason: StopReason,
        error: AssistantMessage,
    },
    SteerMessage {
        message: UserMessage,
    },
    Phase {
        phase: AgentPhase,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn_started_at_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        phase_started_at_ms: Option<u64>,
    },
    Status {
        message: String,
    },
}
