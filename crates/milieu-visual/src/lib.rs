//! Two-tier pure-Rust visual renderer for `graph-ir` documents.
//!
//! Tier 1 (`Pipeline`, `Layers`, `Matrix`, `Sequence`) emits semantic HTML/CSS
//! that reflows natively under `@container` queries. Tier 2 (`Graph`) delegates
//! coordinate placement and orthogonal edge routing to a swappable
//! [`GraphLayoutEngine`] (defaulting to [`GraphlayEngine`]) and emits dual
//! token-classed `LR`/`TB` SVGs with zero inline `style=` or raw hex colors.

#![forbid(unsafe_code)]

extern crate alloc;

mod graph_outline;
mod graphlay_engine;
mod html_tier1;
mod hulls;
mod layout;
mod render;
mod runtime_visuals;
mod svg_tier2;
mod text_wrap;

pub use graphlay_engine::GraphlayEngine;
pub use layout::{
    GraphLayoutEngine, PositionedEdge, PositionedGraph, PositionedGroup, PositionedNode,
    PositionedPoint,
};
pub use render::{VisualRenderError, render_visual_html, render_visual_html_with};
pub use runtime_visuals::build_turn_pipeline_visual;
