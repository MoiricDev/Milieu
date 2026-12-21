//! Clean-room `tau_agent_lib` compatibility surface over `milieu-core` + `milieu-bridge`.

pub mod client;
pub mod helpers;
pub mod protocol;
pub mod protocol_types;
pub mod stream_types;
pub mod types;

pub use helpers::{auth, chat_attachments, paths, project, shutdown, usage_totals};
pub use types::{
    AgentPhase, AssistantContent, AssistantMessage, CompactionSummaryMessage, Cost, ImageContent,
    InfoMessage, Message, StopReason, StreamEvent, TextContent, ThinkingContent, ThinkingStyle,
    ToolCall, ToolResultContent, ToolResultMessage, Usage, UserContent, UserMessage, timestamp_ms,
};

use core::fmt;

/// Error type compatible with upstream `tau-agent-tui` calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Io(String),
    Parse(String),
    Protocol(String),
    ChannelClosed,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(msg) => write!(f, "IO error: {msg}"),
            Self::Parse(msg) => write!(f, "parse error: {msg}"),
            Self::Protocol(msg) => write!(f, "protocol error: {msg}"),
            Self::ChannelClosed => f.write_str("channel closed"),
        }
    }
}

impl std::error::Error for Error {}

/// Result alias for the `compat` layer.
pub type Result<T> = std::result::Result<T, Error>;

/// Truncates `s` to at most `max_bytes` bytes on a UTF-8 char boundary.
#[must_use]
pub fn truncate_str(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}
