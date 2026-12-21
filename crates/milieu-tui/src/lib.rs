#![forbid(unsafe_code)]

//! Milieu terminal UI crate: MIT `tau-agent-tui` fork in [`upstream`], clean-room
//! `milieu-core`/`milieu-bridge` compatibility surface in [`compat`], and frozen M3
//! [`MilieuApp`] surface.

mod approval;
mod approval_render;
mod bridge_driver;
pub mod compat;
mod runs;
mod tau_ingest;
mod ui_input;
mod ui_projection;
mod ui_render;
mod ui_state;
pub mod upstream;

#[cfg(test)]
mod milieu_tests;

// Expose upstream module aliases at crate root so forked `crate::` paths resolve unchanged.
pub(crate) use upstream::{app, events, markdown, message, render, settings, theme};

pub use approval::{ApprovalDecision, ApprovalOverlayState, ApprovalPrompt};
pub use bridge_driver::{
    InProcessBridgeHandle, resolve_config_dir, resolve_daemon_socket_path, spawn_in_process_bridge,
};
pub use runs::{RunsViewState, WorkItemView, WorkflowRunView, WorkflowStepView};
pub use ui_state::{ActiveView, ArchivedBlock, MilieuApp, MilieuUiState, SoftInterruptNotice};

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
