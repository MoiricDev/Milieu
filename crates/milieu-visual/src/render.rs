//! Top-level visual card assembly (`render_visual_html` & `render_visual_html_with`).

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use graph_ir::{Direction, VisualDocument, VisualSpec, encode_document, validate_document};

use crate::graphlay_engine::GraphlayEngine;
use crate::html_tier1::{
    push_layers_html, push_matrix_html, push_pipeline_html, push_sequence_html,
};
use crate::layout::{GraphLayoutEngine, fnv1a_hex, push_escaped, status_slug};
use crate::svg_tier2::push_dual_graph_svg;

/// Errors returned when validating or laying out a [`VisualDocument`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VisualRenderError {
    Validation(Vec<String>),
    Layout(String),
}

impl fmt::Display for VisualRenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Validation(errs) => f.write_str(&errs.join("; ")),
            Self::Layout(msg) => f.write_str(msg),
        }
    }
}

/// Validates and renders a [`VisualDocument`] using the default [`GraphlayEngine`].
pub fn render_visual_html(doc: &VisualDocument) -> Result<String, VisualRenderError> {
    render_visual_html_with(doc, &GraphlayEngine)
}

/// Validates and renders a [`VisualDocument`] with a caller-provided [`GraphLayoutEngine`].
pub fn render_visual_html_with(
    doc: &VisualDocument,
    engine: &dyn GraphLayoutEngine,
) -> Result<String, VisualRenderError> {
    if let Err(errs) = validate_document(doc) {
        return Err(VisualRenderError::Validation(
            errs.into_iter().map(|e| e.to_string()).collect(),
        ));
    }
    let kind = doc.spec.kind_str();
    let is_graph = matches!(doc.spec, VisualSpec::Graph { .. });
    let seed = fnv1a_hex(&encode_document(doc));
    let mut out = String::with_capacity(2048);

    out.push_str("<section class=\"visual-card\" data-vg-kind=\"");
    out.push_str(kind);
    out.push_str("\" data-vg-seed=\"");
    out.push_str(&seed);
    out.push_str(
        "\"><header class=\"vg-hdr\"><div class=\"vg-hdr-left\"><span class=\"vg-title\">",
    );
    push_escaped(&mut out, &doc.title);
    out.push_str("</span><span class=\"badge mono\">");
    out.push_str(kind);
    out.push_str("</span></div><div class=\"vg-hdr-actions\">");
    if is_graph {
        out.push_str(
            "<button type=\"button\" class=\"btn-ghost meta mono\" data-vg-toggle-view=\"1\" aria-pressed=\"false\">Outline</button>",
        );
        out.push_str(
            "<button type=\"button\" class=\"btn-ghost meta mono\" data-vg-export-svg=\"1\" aria-label=\"Export SVG\">SVG</button>",
        );
    }
    out.push_str(
        "<button type=\"button\" class=\"btn-ghost meta mono\" data-vg-expand=\"1\" aria-label=\"Expand visual\">Expand</button></div></header>",
    );
    if !doc.metrics.is_empty() {
        out.push_str("<div class=\"vg-metrics\">");
        for chip in &doc.metrics {
            let cst = status_slug(chip.status);
            out.push_str("<span class=\"vg-metric mono num vg-st-");
            out.push_str(cst);
            out.push_str("\"><span class=\"vg-metric-k\">");
            push_escaped(&mut out, &chip.label);
            out.push_str("</span><span class=\"vg-metric-v\">");
            push_escaped(&mut out, &chip.value);
            out.push_str("</span></span>");
        }
        out.push_str("</div>");
    }
    out.push_str("<div class=\"vg-body\">");

    match &doc.spec {
        VisualSpec::Pipeline { steps, direction } => {
            push_pipeline_html(&mut out, steps, *direction)
        }
        VisualSpec::Layers { bands } => push_layers_html(&mut out, bands),
        VisualSpec::Matrix { rows, cols, cells } => push_matrix_html(&mut out, rows, cols, cells),
        VisualSpec::Sequence { actors, events } => push_sequence_html(&mut out, actors, events),
        VisualSpec::Graph {
            nodes,
            edges,
            groups,
            ..
        } => {
            let lr = engine
                .layout(nodes, edges, groups, Direction::LeftToRight)
                .map_err(VisualRenderError::Layout)?;
            let tb = engine
                .layout(nodes, edges, groups, Direction::TopToBottom)
                .map_err(VisualRenderError::Layout)?;
            push_dual_graph_svg(&mut out, &seed, &lr, &tb, nodes, edges, groups);
        }
    }

    out.push_str(
        "</div><div class=\"vg-detail-bar meta mono\" data-vg-detail-bar=\"1\" hidden></div>",
    );
    if let Some(cap) = &doc.caption {
        out.push_str("<footer class=\"vg-caption meta\">");
        push_escaped(&mut out, cap);
        out.push_str("</footer>");
    }
    out.push_str("</section>");
    Ok(out)
}
