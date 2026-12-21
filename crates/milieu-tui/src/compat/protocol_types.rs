//! Wire protocol structs and formatters for `upstream` compatibility.

use serde::{Deserialize, Serialize};

use crate::compat::helpers::auth::SubscriptionUsage;
use crate::compat::types::ThinkingStyle;

pub const SHUTTING_DOWN_ERROR: &str = "__tau_server_shutting_down__";

#[must_use]
pub fn is_shutting_down_error(err: &str) -> bool {
    err == SHUTTING_DOWN_ERROR || err.contains("server is shutting down")
}

#[must_use]
pub fn is_subscription_usage_error(err: &str) -> bool {
    err.contains("usage API")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChatAttachment {
    Image { data: String, mime_type: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: String,
    pub model: String,
    pub provider: String,
    pub cwd: Option<String>,
    pub message_count: usize,
    pub stats: SessionStats,
    pub last_activity: i64,
    pub parent_id: Option<String>,
    #[serde(default)]
    pub child_count: usize,
    #[serde(default)]
    pub child_budget: u32,
    pub tagline: Option<String>,
    #[serde(default)]
    pub state: String,
    pub context_pct: Option<f64>,
    #[serde(default)]
    pub archived: bool,
    pub project_name: Option<String>,
    #[serde(default)]
    pub successor_id: Option<String>,
    pub last_exit_status: Option<String>,
    #[serde(default)]
    pub is_live: bool,
    #[serde(default)]
    pub turn_started_at_ms: Option<u64>,
    #[serde(default)]
    pub phase_started_at_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub thinking: ThinkingStyle,
    pub context_window: u64,
    pub max_tokens: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AliasInfo {
    pub name: String,
    pub target: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskInfo {
    pub id: i64,
    pub project_name: String,
    pub title: String,
    pub state: String,
    pub priority: i64,
    pub parent_id: Option<i64>,
    pub tags: Option<serde_json::Value>,
    pub affected_files: Option<serde_json::Value>,
    pub branch: Option<String>,
    pub worktree_path: Option<String>,
    pub session_id: Option<String>,
    pub skip_review: bool,
    pub require_approval: bool,
    pub sandbox_profile: Option<String>,
    #[serde(default)]
    pub held: bool,
    #[serde(default)]
    pub has_live_session: bool,
    pub filed_by_project: Option<String>,
    pub filed_by_session_id: Option<String>,
    #[serde(default)]
    pub no_merge: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskMessageInfo {
    pub id: i64,
    pub task_id: i64,
    pub content: String,
    pub author: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskRelationInfo {
    pub from_task: i64,
    pub to_task: i64,
    pub relation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskSessionInfo {
    pub session_id: String,
    pub role: String,
    pub created_at: i64,
    pub message_count: Option<usize>,
    pub archived: Option<bool>,
    pub last_activity: Option<i64>,
    pub last_phase: Option<String>,
    pub last_exit_status: Option<String>,
    #[serde(default)]
    pub is_live: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskWaitReasons {
    pub task_id: i64,
    pub reasons: Vec<TaskWaitReason>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum TaskWaitReason {
    Dependency {
        task_id: i64,
        title: String,
        state: String,
        project_name: String,
    },
    FileConflict {
        files: Vec<String>,
        with_task_id: i64,
    },
    BudgetExhausted {
        used: usize,
        max: usize,
    },
    MergeTargetNotFound {
        branch: String,
    },
    NotScheduled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskHistoryInfo {
    pub field: String,
    pub old_value: Option<String>,
    pub new_value: Option<String>,
    pub session_id: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SessionStats {
    pub user_messages: usize,
    pub assistant_messages: usize,
    pub tool_calls: usize,
    pub tool_results: usize,
    pub tokens: TokenStats,
    pub cost: f64,
    pub is_subscription: bool,
    pub context_window: u64,
    pub context_tokens: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TokenStats {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl TokenStats {
    #[must_use]
    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectStatsInfo {
    pub project_name: String,
    pub session_count: usize,
    pub message_count: usize,
    pub tokens_input: u64,
    pub tokens_output: u64,
    pub tokens_cache_read: u64,
    pub tokens_cache_write: u64,
    pub cost_usd: f64,
    pub last_activity: Option<i64>,
}

#[must_use]
pub fn format_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

#[must_use]
pub fn format_stats(stats: &SessionStats) -> String {
    let mut parts = Vec::new();
    if stats.tokens.input > 0 {
        parts.push(format!("↑{}", format_tokens(stats.tokens.input)));
    }
    if stats.tokens.output > 0 {
        parts.push(format!("↓{}", format_tokens(stats.tokens.output)));
    }
    if stats.tokens.cache_read > 0 {
        parts.push(format!("R{}", format_tokens(stats.tokens.cache_read)));
    }
    if stats.tokens.cache_write > 0 {
        parts.push(format!("W{}", format_tokens(stats.tokens.cache_write)));
    }
    if stats.cost > 0.0 {
        parts.push(format!("${:.3}", stats.cost));
    }
    parts.join(" ")
}

#[must_use]
pub fn format_subscription_usage(usage: &SubscriptionUsage) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(b) = &usage.five_hour
        && let Some(u) = b.utilization
    {
        parts.push(format!("5h {u:.0}%"));
    }
    if let Some(b) = &usage.seven_day
        && let Some(u) = b.utilization
    {
        parts.push(format!("7d {u:.0}%"));
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" | "))
    }
}
