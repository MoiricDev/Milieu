//! Populated high-cardinality fixture builder for `MilieuApp` layout tests.

use crate::runs::WorkItemView;
use crate::ui_state::{MilieuApp, TimelineEntry};

impl MilieuApp {
    /// Creates a populated high-cardinality fixture for layout/snapshot tests.
    #[must_use]
    pub fn fixture_populated() -> Self {
        let mut app = Self::new();
        app.ui_state.tokens_label = String::from("14,208 tok");
        app.ui_state.kv_label = String::from("38%");
        app.ui_state.latency_label = String::from("42 ms");
        app.ui_state.cost_label = String::from("$0.04");
        app.set_work_items(vec![
            WorkItemView {
                work_item_id: String::from("101"),
                name: String::from("ui-overhaul"),
                model_id: String::from("local"),
                active: true,
                turn_status: String::from("parked"),
            },
            WorkItemView {
                work_item_id: String::from("102"),
                name: String::from("protocol-sync"),
                model_id: String::from("local"),
                active: false,
                turn_status: String::from("live"),
            },
            WorkItemView {
                work_item_id: String::from("103"),
                name: String::from("o11y-ingest"),
                model_id: String::from("local"),
                active: false,
                turn_status: String::from("idle"),
            },
            WorkItemView {
                work_item_id: String::from("104"),
                name: String::from("kernel-bench"),
                model_id: String::from("local"),
                active: false,
                turn_status: String::from("idle"),
            },
        ]);
        app.timeline.push(TimelineEntry::User {
            text: String::from("Audit why QR scans return invalid_ticket before Chrome opens."),
            steer: false,
        });
        for i in 1..=24 {
            let dur = u64::try_from(i).map_or(1, |n| n.saturating_mul(3));
            app.timeline.push(TimelineEntry::ToolCall {
                call_id: format!("c{i}"),
                tool_name: String::from(if i % 2 == 0 {
                    "search_code"
                } else {
                    "read_file"
                }),
                args_preview: format!("crates/milieu-gateway/src/pair_routes.rs#{i}"),
                running: false,
                duration_ms: Some(dur),
                output_preview: String::from("sha abc1…9f02 · ok"),
                truncated: None,
                expanded: false,
            });
        }
        app.timeline.push(TimelineEntry::Assistant {
            turn_id: 9,
            text: String::from(
                "Camera prefetch burns single-use GET /pair tickets before Chrome opens. Switch QR URL to /?code=ABCD-EFGH.",
            ),
            provisional: false,
        });
        app
    }
}
