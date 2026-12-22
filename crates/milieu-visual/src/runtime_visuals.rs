//! Runtime telemetry visual builders (live `Trace` pipeline card).

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use graph_ir::{Direction, NodeStatus, StepNode, VisualDocument, VisualSpec};

/// Builds a concise conceptual `Pipeline` visual summarizing live turn stages for `Trace`.
#[must_use]
pub fn build_turn_pipeline_visual(
    profile_slug: &str,
    stages: &[(&str, &str, NodeStatus)],
) -> VisualDocument {
    let steps: Vec<StepNode> = stages
        .iter()
        .enumerate()
        .map(|(idx, (label, subtitle, status))| StepNode {
            id: format!("s{idx}"),
            label: String::from(*label),
            subtitle: if subtitle.is_empty() {
                None
            } else {
                Some(String::from(*subtitle))
            },
            status: *status,
            detail: if subtitle.is_empty() {
                None
            } else {
                Some(String::from(*subtitle))
            },
            file_ref: None,
        })
        .collect();
    VisualDocument {
        title: format!("Turn · {profile_slug}"),
        caption: None,
        metrics: Vec::new(),
        spec: VisualSpec::Pipeline {
            steps,
            direction: Some(Direction::LeftToRight),
        },
    }
}
