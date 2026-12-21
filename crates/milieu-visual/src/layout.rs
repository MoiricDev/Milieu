//! Pluggable layout trait and positioned geometry types for Tier-2 `Graph` rendering.

use alloc::string::String;
use alloc::vec::Vec;

use graph_ir::{Direction, GraphEdge, GraphGroup, GraphNode, NodeStatus};

/// 2D point in layout output space (`x` right, `y` down).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PositionedPoint {
    pub x: f64,
    pub y: f64,
}

/// Laid-out node rectangle with carried semantic metadata.
#[derive(Debug, Clone, PartialEq)]
pub struct PositionedNode {
    pub id: String,
    pub label: String,
    pub subtitle: Option<String>,
    pub status: NodeStatus,
    pub detail: Option<String>,
    pub file_ref: Option<String>,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Laid-out directed edge polyline with optional label anchor.
#[derive(Debug, Clone, PartialEq)]
pub struct PositionedEdge {
    pub from: String,
    pub to: String,
    pub label: Option<String>,
    pub dashed: bool,
    pub status: NodeStatus,
    pub reversed: bool,
    pub points: Vec<PositionedPoint>,
    pub label_anchor: Option<PositionedPoint>,
}

/// Padded bounding hull enclosing all member nodes of a logical `GraphGroup`.
#[derive(Debug, Clone, PartialEq)]
pub struct PositionedGroup {
    pub id: String,
    pub label: String,
    pub status: NodeStatus,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Complete deterministic layout output for one orientation (`LR` or `TB`).
#[derive(Debug, Clone, PartialEq)]
pub struct PositionedGraph {
    pub direction: Direction,
    pub width: f64,
    pub height: f64,
    pub nodes: Vec<PositionedNode>,
    pub edges: Vec<PositionedEdge>,
    pub groups: Vec<PositionedGroup>,
}

/// Swappable Tier-2 graph layout port (default: [`crate::GraphlayEngine`]).
pub trait GraphLayoutEngine {
    /// Computes deterministic positions for nodes, edges, and group hulls.
    fn layout(
        &self,
        nodes: &[GraphNode],
        edges: &[GraphEdge],
        groups: &[GraphGroup],
        direction: Direction,
    ) -> Result<PositionedGraph, String>;
}

/// Computes minimum readable box dimensions (`char_count * 7.5 + 36 <= width`).
#[must_use]
pub(crate) fn measure_node_box(label: &str, subtitle: Option<&str>) -> (f64, f64) {
    let label_chars = label.chars().count();
    let sub_chars = subtitle.map_or(0, |s| s.chars().count());
    let max_chars = label_chars.max(sub_chars) as f64;
    let w = (max_chars * 7.5 + 36.0).clamp(140.0, 260.0);
    let h = if subtitle.is_some() { 58.0 } else { 44.0 };
    (w, h)
}

/// Escapes HTML/SVG attribute and text content safely.
pub(crate) fn push_escaped(out: &mut String, input: &str) {
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
}

/// Computes a deterministic 64-bit FNV-1a hash for collision-free SVG marker IDs.
pub(crate) fn fnv1a_hex(seed: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in seed.bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    alloc::format!("{hash:012x}")
}

/// Returns the CSS semantic token suffix for a [`NodeStatus`].
pub(crate) const fn status_slug(status: NodeStatus) -> &'static str {
    match status {
        NodeStatus::Neutral => "neutral",
        NodeStatus::Ok => "ok",
        NodeStatus::Warn => "warn",
        NodeStatus::Err => "err",
        NodeStatus::Planned => "planned",
        NodeStatus::Active => "active",
    }
}
