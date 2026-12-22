//! Pure-Rust visual renderer for `graph-ir` documents.
//!
//! Conceptual specs (`Pipeline`, `Layers`, `Matrix`, `Sequence`) emit semantic HTML/CSS
//! that reflows natively under `@container` queries. `Graph` specs delegate
//! coordinate placement and orthogonal edge routing to a swappable
//! [`GraphLayoutEngine`] (defaulting to [`ElkEngine`]) and emit dual
//! token-classed `LR`/`TB` SVGs with zero inline `style=` or raw hex colors.

#![forbid(unsafe_code)]

extern crate alloc;

mod elk_config;
mod elk_engine;
mod elk_extract;
mod graph_bounds;
mod graph_outline;
mod html_conceptual;
mod layout;
mod render;
mod runtime_visuals;
mod svg_graph;
mod svg_path;
mod text_wrap;

pub use elk_engine::ElkEngine;
pub use layout::{
    GraphLayoutEngine, PositionedEdge, PositionedGraph, PositionedGroup, PositionedNode,
    PositionedPoint,
};
pub use render::{VisualRenderError, render_visual_html, render_visual_html_with};
pub use runtime_visuals::build_turn_pipeline_visual;
