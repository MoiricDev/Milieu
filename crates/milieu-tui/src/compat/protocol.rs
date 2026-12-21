//! Wire protocol `Request` and `Response` compatibility enums.

use serde::{Deserialize, Serialize};

use crate::compat::helpers::auth::SubscriptionUsage;
pub use crate::compat::protocol_types::{
    AliasInfo, ChatAttachment, ModelInfo, ProjectStatsInfo, SHUTTING_DOWN_ERROR, SessionInfo,
    SessionStats, TaskHistoryInfo, TaskInfo, TaskMessageInfo, TaskRelationInfo, TaskSessionInfo,
    TaskWaitReason, TaskWaitReasons, TokenStats, format_stats, format_subscription_usage,
    format_tokens, is_shutting_down_error, is_subscription_usage_error,
};
use crate::compat::types::{Message, StreamEvent};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    Chat {
        session_id: String,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<ChatAttachment>,
    },
    CreateSession {
        #[serde(skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        provider: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        system_prompt: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        parent_id: Option<String>,
        #[serde(default)]
        child_budget: u32,
        #[serde(skip_serializing_if = "Option::is_none")]
        tagline: Option<String>,
        #[serde(default)]
        auto_archive: bool,
        #[serde(default)]
        notify_parent: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        project_name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        sandbox_profile: Option<String>,
    },
    GetSessionInfo {
        session_id: String,
    },
    ListSessions {
        #[serde(default)]
        include_archived: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        project_name: Option<String>,
    },
    ArchiveSession {
        session_id: String,
        #[serde(default)]
        require_ancestor: Option<String>,
    },
    RestoreSession {
        session_id: String,
    },
    DeleteSession {
        session_id: String,
    },
    ListModels,
    SetModel {
        session_id: String,
        model_id: String,
        #[serde(default)]
        caller_session_id: Option<String>,
    },
    SetCwd {
        session_id: String,
        cwd: String,
        #[serde(default)]
        caller_session_id: Option<String>,
    },
    SucceedSession {
        session_id: String,
        #[serde(default)]
        tagline: Option<String>,
        #[serde(default)]
        caller_session_id: Option<String>,
    },
    GetSubscriptionUsage,
    GetMessages {
        session_id: String,
    },
    Subscribe {
        session_id: String,
    },
    CancelChat {
        session_id: String,
        #[serde(default)]
        caller_session_id: Option<String>,
    },
    Steer {
        session_id: String,
        text: String,
    },
    Compact {
        session_id: String,
        #[serde(default)]
        keep_hint: Option<String>,
    },
    QueueMessage {
        target_session_id: String,
        content: String,
        sender_info: String,
        #[serde(default)]
        await_reply: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        reply_to: Option<String>,
    },
    ReloadPlugins {
        session_id: String,
    },
    ReloadConfig,
    FireHook {
        name: String,
        data: serde_json::Value,
    },
    ExecuteTool {
        session_id: String,
        tool_name: String,
        arguments: serde_json::Value,
    },
    SetTagline {
        session_id: String,
        tagline: String,
    },
    TaskList {
        project: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        state: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        parent_id: Option<i64>,
    },
    TaskGet {
        id: i64,
    },
    TaskCreate {
        project: String,
        title: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        parent_id: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        priority: Option<i32>,
        #[serde(default)]
        tags: Vec<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        sandbox_profile: Option<String>,
    },
    TaskUpdate {
        id: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        state: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        priority: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        tags: Option<serde_json::Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        affected_files: Option<serde_json::Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        skip_review: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        require_approval: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        sandbox_profile: Option<String>,
    },
    TaskSearch {
        project: String,
        query: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        state: Option<String>,
    },
    TaskAssign {
        id: i64,
        session_id: String,
    },
    TaskStatus {
        project: String,
    },
    TaskOverview {
        project: String,
        #[serde(default)]
        recent_limit: usize,
    },
    TaskMergeQueue {
        project: String,
    },
    ProjectStats {
        project_name: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    SessionCreated {
        session_id: String,
    },
    SessionInfo {
        info: SessionInfo,
    },
    SessionAncestors {
        sessions: Vec<SessionInfo>,
    },
    Sessions {
        sessions: Vec<SessionInfo>,
    },
    SessionDeleted,
    SessionArchived,
    SessionRestored,
    Models {
        models: Vec<ModelInfo>,
    },
    Aliases {
        #[serde(default)]
        global: Vec<AliasInfo>,
        #[serde(default)]
        project: Vec<AliasInfo>,
    },
    ModelChanged {
        model: ModelInfo,
    },
    Stream {
        event: Box<StreamEvent>,
    },
    LoginSuccess {
        provider: String,
    },
    AuthStatus {
        providers: Vec<String>,
    },
    SubscriptionUsage {
        usage: SubscriptionUsage,
    },
    ServerShutdown {
        restart: bool,
    },
    Cancelled,
    Messages {
        messages: Vec<Message>,
    },
    UserMessage {
        text: String,
    },
    AgentDone,
    Ok,
    OkWithNote {
        note: String,
    },
    ToolExecuted {
        content: String,
        is_error: bool,
    },
    TaskList {
        tasks: Vec<TaskInfo>,
    },
    TaskDetail {
        task: TaskInfo,
        messages: Vec<TaskMessageInfo>,
        relations: Vec<TaskRelationInfo>,
        subtasks: Vec<TaskInfo>,
        #[serde(default)]
        sessions: Vec<TaskSessionInfo>,
        #[serde(default)]
        history: Vec<TaskHistoryInfo>,
    },
    TaskUpdated {
        task: TaskInfo,
    },
    TaskStatus {
        text: String,
    },
    TaskOverview {
        active: Vec<TaskInfo>,
        queued_ready: Vec<TaskInfo>,
        queued_planning: Vec<TaskInfo>,
        blocked: Vec<TaskInfo>,
        held: Vec<TaskInfo>,
        recently_merged: Vec<TaskInfo>,
        #[serde(default)]
        recently_done: Vec<TaskInfo>,
        recently_closed: Vec<TaskInfo>,
        inflight_count: usize,
        max_concurrent: usize,
        #[serde(default)]
        wait_reasons: Vec<TaskWaitReasons>,
    },
    TaskTree {
        tasks: Vec<(usize, TaskInfo)>,
    },
    TaskMergeQueue {
        tasks: Vec<TaskInfo>,
    },
    ProjectStats {
        stats: ProjectStatsInfo,
    },
    SessionSucceeded {
        successor_id: String,
    },
    Error {
        message: String,
    },
}
