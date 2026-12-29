//! Core `MilieuApp` UI state machine and direct typed `HexCoreBridge` handles.

use std::cell::Cell;
use std::time::{Duration, Instant};

use milieu_core::StreamProjection;
use ratatui::Frame;

use crate::approval::{ApprovalDecision, ApprovalOverlayState};
use crate::bridge_driver::{BridgeCommand, InProcessBridgeHandle};
use crate::runs::RunsViewState;
use crate::theme::{ThemeMode, TuiTheme};

pub(crate) const STATUS_NOTICE_TTL: Duration = Duration::from_secs(3);
pub(crate) const MAX_EVIDENCE_ITEMS: usize = 32;

/// Active top-level UI view or overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveView {
    Chat,
    Approval,
    Runs,
}

/// Active focus pane in the split workbench (`Tab` cycles).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FocusPane {
    Sessions,
    #[default]
    Stream,
    Inspector,
}

/// Right-hand inspector tab selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InspectorTab {
    #[default]
    Trace,
    Perf,
    Memory,
    Evidence,
    Runs,
}

/// Collapsed-by-default archived compaction entry in the timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivedBlock {
    pub id: u64,
    pub summary: String,
    pub details: String,
    pub expanded: bool,
}

/// Published evidence receipt displayed in the Inspector `Evid` pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceItemView {
    pub turn_id: u64,
    pub title: String,
    pub summary: String,
    pub artifact_ref: Option<String>,
    pub admission: String,
    pub exit_label: Option<String>,
}

#[inline]
fn is_safe_endpoint_slug_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':')
}

/// Normalizes a daemon custody or opaque endpoint slug (`local-only`, `egress-permitted`,
/// `sovereign`, or trimmed opaque slug) while stripping `accounts/.../` vendor prefixes and
/// failing closed to `"local-only"` on empty or unsafe strings.
#[must_use]
pub(crate) fn normalize_profile_slug(raw: &str) -> &str {
    let tail = raw.trim().rsplit('/').next().unwrap_or("").trim();
    if tail.is_empty()
        || !tail.bytes().all(is_safe_endpoint_slug_byte)
        || tail.eq_ignore_ascii_case("local-only")
    {
        "local-only"
    } else if tail.eq_ignore_ascii_case("egress-permitted") {
        "egress-permitted"
    } else if tail.eq_ignore_ascii_case("sovereign") {
        "sovereign"
    } else {
        tail
    }
}

/// High-level observable UI state for `MilieuApp`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MilieuUiState {
    pub active_view: ActiveView,
    pub active_turn_id: Option<u64>,
    pub is_provisional: bool,
    pub profile_label: String,
    pub cost_label: String,
    pub status_notice: Option<String>,
    pub archived_blocks: Vec<ArchivedBlock>,
    pub tokens_label: String,
    pub kv_label: String,
    pub latency_label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TimelineEntry {
    User {
        text: String,
        steer: bool,
    },
    Reasoning {
        turn_id: u64,
        text: String,
        provisional: bool,
    },
    Assistant {
        turn_id: u64,
        text: String,
        provisional: bool,
    },
    ToolCall {
        call_id: String,
        tool_name: String,
        args_preview: String,
        running: bool,
        duration_ms: Option<u64>,
        output_preview: String,
        truncated: Option<(String, u64)>,
        expanded: bool,
    },
    Status {
        text: String,
    },
    SoftInterrupt {
        source: String,
        client_id: Option<String>,
        note: String,
    },
}

/// Stateful first-party Milieu Ratatui workbench model.
pub struct MilieuApp {
    pub(crate) theme: TuiTheme,
    pub(crate) ui_state: MilieuUiState,
    pub(crate) status_notice_at: Option<Instant>,
    pub(crate) focus_pane: FocusPane,
    pub(crate) inspector_tab: InspectorTab,
    pub(crate) show_perf_tab: bool,
    pub(crate) show_trace_models: bool,
    pub(crate) perf_report: crate::perf_pane::TuiPerfReport,
    pub(crate) show_sessions_drawer: bool,
    pub(crate) show_inspector_drawer: bool,
    pub(crate) show_palette: bool,
    pub(crate) palette_query: String,
    pub(crate) approval_overlay: Option<ApprovalOverlayState>,
    pub(crate) runs_view: RunsViewState,
    pub(crate) evidence_items: Vec<EvidenceItemView>,
    pub(crate) timeline: Vec<TimelineEntry>,
    pub(crate) composer: String,
    pub(crate) composer_cursor: usize,
    pub(crate) pending_approval_decision: Option<ApprovalDecision>,
    pub(crate) pending_commands: Vec<BridgeCommand>,
    pub(crate) projection: StreamProjection,
    pub(crate) bridge_handle: Option<InProcessBridgeHandle>,
    pub(crate) next_archive_id: u64,
    pub(crate) archived_focus: Option<usize>,
    pub(crate) last_approval_scroll: Option<(u64, u64, usize)>,
    pub(crate) scroll_from_bottom: usize,
    pub(crate) last_stream_dims: Cell<(u16, u16)>,
}

impl Default for MilieuApp {
    fn default() -> Self {
        Self::new()
    }
}

impl MilieuApp {
    /// Creates an idle [`MilieuApp`] with `"—"` unknown cost and Obsidian dark theme.
    #[must_use]
    pub fn new() -> Self {
        Self {
            theme: TuiTheme::obsidian(),
            ui_state: MilieuUiState {
                active_view: ActiveView::Chat,
                active_turn_id: None,
                is_provisional: false,
                profile_label: String::from("local-only"),
                cost_label: String::from("—"),
                status_notice: None,
                archived_blocks: Vec::new(),
                tokens_label: String::from("—"),
                kv_label: String::from("—"),
                latency_label: String::from("—"),
            },
            status_notice_at: None,
            focus_pane: FocusPane::Stream,
            inspector_tab: InspectorTab::Trace,
            show_perf_tab: true,
            show_trace_models: true,
            perf_report: crate::perf_pane::TuiPerfReport::default(),
            show_sessions_drawer: false,
            show_inspector_drawer: false,
            show_palette: false,
            palette_query: String::new(),
            approval_overlay: None,
            runs_view: RunsViewState::default(),
            evidence_items: Vec::new(),
            timeline: Vec::new(),
            composer: String::new(),
            composer_cursor: 0,
            pending_approval_decision: None,
            pending_commands: Vec::new(),
            projection: StreamProjection::new(),
            bridge_handle: None,
            next_archive_id: 1,
            archived_focus: None,
            last_approval_scroll: None,
            scroll_from_bottom: 0,
            last_stream_dims: Cell::new((80, 20)),
        }
    }

    pub fn set_theme_mode(&mut self, mode: ThemeMode) {
        self.theme = TuiTheme::for_mode(mode);
    }

    #[must_use]
    pub fn theme_mode(&self) -> ThemeMode {
        self.theme.mode
    }
    #[must_use]
    pub fn active_view(&self) -> ActiveView {
        self.ui_state.active_view
    }
    #[must_use]
    pub fn focus_pane(&self) -> FocusPane {
        self.focus_pane
    }
    #[must_use]
    pub fn inspector_tab(&self) -> InspectorTab {
        self.inspector_tab
    }
    pub fn select_inspector_tab(&mut self, tab: InspectorTab) {
        if tab == InspectorTab::Perf && !self.show_perf_tab {
            self.inspector_tab = InspectorTab::Trace;
            return;
        }
        self.inspector_tab = tab;
    }
    pub fn set_show_perf_tab(&mut self, show: bool) {
        self.show_perf_tab = show;
        if !show && self.inspector_tab == InspectorTab::Perf {
            self.inspector_tab = InspectorTab::Trace;
        }
    }
    pub fn set_show_trace_models(&mut self, show: bool) {
        self.show_trace_models = show;
    }
    #[must_use]
    pub const fn show_trace_models(&self) -> bool {
        self.show_trace_models
    }
    pub(crate) fn step_inspector_tab(&mut self, forward: bool) {
        let p = self.show_perf_tab;
        self.inspector_tab = match (forward, self.inspector_tab) {
            (true, InspectorTab::Trace) if p => InspectorTab::Perf,
            (true, InspectorTab::Trace | InspectorTab::Perf) => InspectorTab::Memory,
            (true, InspectorTab::Memory) => InspectorTab::Evidence,
            (true, InspectorTab::Evidence) => InspectorTab::Runs,
            (true, InspectorTab::Runs) => InspectorTab::Trace,
            (false, InspectorTab::Trace) => InspectorTab::Runs,
            (false, InspectorTab::Perf) => InspectorTab::Trace,
            (false, InspectorTab::Memory) if p => InspectorTab::Perf,
            (false, InspectorTab::Memory) => InspectorTab::Trace,
            (false, InspectorTab::Evidence) => InspectorTab::Memory,
            (false, InspectorTab::Runs) => InspectorTab::Evidence,
        };
    }
    #[must_use]
    pub fn latent_memory(&self) -> Option<&milieu_core::LatentMemorySnapshot> {
        self.projection.latent_memory()
    }
    #[must_use]
    pub fn ui_state(&self) -> &MilieuUiState {
        &self.ui_state
    }
    #[must_use]
    pub fn approval_overlay(&self) -> Option<&ApprovalOverlayState> {
        self.approval_overlay.as_ref()
    }
    #[must_use]
    pub fn runs_view(&self) -> &RunsViewState {
        &self.runs_view
    }
    #[must_use]
    pub fn evidence_items(&self) -> &[EvidenceItemView] {
        &self.evidence_items
    }
    #[must_use]
    pub fn status_notice(&self) -> Option<&str> {
        self.ui_state.status_notice.as_deref()
    }
    #[must_use]
    pub fn cost_label(&self) -> &str {
        &self.ui_state.cost_label
    }
    #[must_use]
    pub fn composer_text(&self) -> &str {
        &self.composer
    }
    #[must_use]
    pub fn composer_cursor(&self) -> usize {
        self.composer_cursor
    }
    #[must_use]
    pub fn scroll_from_bottom(&self) -> usize {
        self.scroll_from_bottom
    }

    pub(crate) fn set_status_notice(&mut self, msg: impl Into<String>) {
        self.ui_state.status_notice = Some(msg.into());
        self.status_notice_at = Some(Instant::now());
    }

    pub(crate) fn clear_status_notice(&mut self) {
        self.ui_state.status_notice = None;
        self.status_notice_at = None;
    }

    /// Clears a transient `status_notice` once its TTL (~3s) elapses; returns `true` if cleared.
    pub fn expire_status_notice(&mut self, now: Instant) -> bool {
        if let Some(set_at) = self.status_notice_at
            && now.saturating_duration_since(set_at) >= STATUS_NOTICE_TTL
        {
            self.clear_status_notice();
            return true;
        }
        false
    }

    pub fn take_pending_approval_decision(&mut self) -> Option<ApprovalDecision> {
        self.pending_approval_decision.take()
    }

    pub fn draw(&self, frame: &mut Frame<'_>) {
        crate::ui_render::draw_app(self, frame);
    }
}
