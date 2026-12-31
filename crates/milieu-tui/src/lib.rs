#![forbid(unsafe_code)]

//! First-party Milieu Ratatui workbench over direct `hexcore-protocol` channels.

mod approval;
mod approval_render;
mod bridge_driver;
mod composer;
pub mod markdown;
mod memory_pane;
mod perf_pane;
mod runs;
mod stream_cache;
mod stream_cache_sig;
mod stream_pane;
pub mod theme;
mod title_clean;
mod ui_fixture;
mod ui_input;
mod ui_projection;
mod ui_projection_timeline;
mod ui_render;
mod ui_snapshot;
mod ui_state;
pub mod visual_render;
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
pub use ui_input::should_detach_on_event;
pub use ui_state::{
    ActiveView, ArchivedBlock, EvidenceItemView, FocusPane, InspectorTab, MilieuApp, MilieuUiState,
};

#[doc(hidden)]
pub fn fetch_work_items_from_daemon(
    socket_path: &std::path::Path,
) -> Result<Vec<WorkItemView>, String> {
    let cfg = milieu_bridge::BridgeConfig {
        socket_path: socket_path.to_path_buf(),
        state_dir: None,
        client_kind: String::from("milieu-tui-runs"),
    };
    smol::block_on(async move {
        let mut bridge = milieu_bridge::HexCoreBridge::connect(cfg)
            .await
            .map_err(|e| e.to_string())?;
        let items = bridge.list_sessions().await.map_err(|e| e.to_string())?;
        Ok(items
            .into_iter()
            .map(bridge_driver::session_info_to_view)
            .collect())
    })
}
