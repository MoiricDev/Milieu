#![forbid(unsafe_code)]

//! First-party Milieu Ratatui workbench over direct `hexcore-protocol` channels.

mod approval;
mod approval_render;
mod bridge_driver;
mod markdown;
mod runs;
pub mod theme;
mod ui_fixture;
mod ui_input;
mod ui_projection;
mod ui_render;
mod ui_snapshot;
mod ui_state;
mod workbench_panes;

#[cfg(test)]
mod milieu_tests;

pub use approval::{ApprovalDecision, ApprovalOverlayState, ApprovalPrompt};
pub use bridge_driver::{
    BridgeCommand, BridgeEvent, InProcessBridgeHandle, resolve_config_dir,
    resolve_daemon_socket_path, spawn_in_process_bridge,
};
pub use runs::{RunsViewState, WorkItemView, WorkflowRunView, WorkflowStepView};
pub use theme::{ThemeMode, TuiTheme};
pub use ui_state::{
    ActiveView, ArchivedBlock, ComposerLane, FocusPane, InspectorTab, MilieuApp, MilieuUiState,
    SoftInterruptNotice,
};

#[doc(hidden)]
pub fn fetch_work_items_from_daemon(
    socket_path: &std::path::Path,
) -> Result<Vec<WorkItemView>, String> {
    bridge_driver::fetch_work_items_from_daemon(socket_path)
}

#[doc(hidden)]
pub fn submit_approval_to_daemon(
    socket_path: &std::path::Path,
    decision: &ApprovalDecision,
) -> Result<(), (String, String)> {
    bridge_driver::submit_approval_to_daemon(socket_path, decision)
}
