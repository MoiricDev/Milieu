//! Conceptual semantic HTML/CSS renderers (`Pipeline`, `Layers`, `Matrix`, `Sequence`).

use alloc::format;
use alloc::string::String;

use graph_ir::{Direction, LayerBand, MatrixCell, NodeStatus, SeqActor, SeqEvent, StepNode};

use crate::layout::{push_escaped, status_slug};

fn push_node_attrs(
    out: &mut String,
    label: &str,
    status: NodeStatus,
    detail: Option<&str>,
    file_ref: Option<&str>,
) {
    out.push_str(" tabindex=\"0\" role=\"button\" data-vg-label=\"");
    push_escaped(out, label);
    out.push_str("\" data-vg-status=\"");
    out.push_str(status_slug(status));
    out.push_str("\" data-vg-detail=\"");
    match (detail, file_ref) {
        (Some(d), Some(f)) => {
            push_escaped(out, d);
            out.push_str(" · ");
            push_escaped(out, f);
        }
        (Some(d), None) => push_escaped(out, d),
        (None, Some(f)) => push_escaped(out, f),
        (None, None) => push_escaped(out, label),
    }
    out.push('"');
}

pub(crate) fn push_pipeline_html(out: &mut String, steps: &[StepNode], dir: Option<Direction>) {
    let dir_cls = match dir {
        Some(Direction::TopToBottom) => " vg-pipeline-tb",
        _ => " vg-pipeline-lr",
    };
    out.push_str("<div class=\"vg-pipeline");
    out.push_str(dir_cls);
    out.push_str("\" role=\"list\">");
    for (idx, step) in steps.iter().enumerate() {
        if idx > 0 {
            out.push_str("<span class=\"vg-pipe-arrow mono\" aria-hidden=\"true\">→</span>");
        }
        let st = status_slug(step.status);
        out.push_str("<div class=\"vg-node vg-st-");
        out.push_str(st);
        out.push('"');
        push_node_attrs(
            out,
            &step.label,
            step.status,
            step.detail.as_deref(),
            step.file_ref.as_deref(),
        );
        out.push_str(&format!(
            "><div class=\"vg-node-hdr\"><span class=\"vg-step-idx meta mono num\">{:02}</span><span class=\"vg-dot vg-dot-{st}\"></span><span class=\"vg-node-title\">",
            idx + 1
        ));
        push_escaped(out, &step.label);
        out.push_str("</span></div>");
        if let Some(sub) = &step.subtitle {
            out.push_str("<div class=\"vg-node-sub meta mono\">");
            push_escaped(out, sub);
            out.push_str("</div>");
        }
        out.push_str("</div>");
    }
    out.push_str("</div>");
}

pub(crate) fn push_layers_html(out: &mut String, bands: &[LayerBand]) {
    out.push_str("<div class=\"vg-layers\">");
    for band in bands {
        let bst = status_slug(band.status);
        out.push_str("<div class=\"vg-band vg-st-");
        out.push_str(bst);
        out.push_str("\"><div class=\"vg-band-hdr\"><span class=\"vg-band-title mono\">");
        push_escaped(out, &band.label);
        out.push_str("</span>");
        if let Some(sub) = &band.subtitle {
            out.push_str("<span class=\"meta mono\">");
            push_escaped(out, sub);
            out.push_str("</span>");
        }
        out.push_str("</div><div class=\"vg-band-items\">");
        for item in &band.items {
            let ist = status_slug(item.status);
            out.push_str("<div class=\"vg-node vg-st-");
            out.push_str(ist);
            out.push('"');
            push_node_attrs(
                out,
                &item.label,
                item.status,
                item.detail.as_deref(),
                item.file_ref.as_deref(),
            );
            out.push_str("><div class=\"vg-node-hdr\"><span class=\"vg-dot vg-dot-");
            out.push_str(ist);
            out.push_str("\"></span><span class=\"vg-node-title\">");
            push_escaped(out, &item.label);
            out.push_str("</span></div>");
            if let Some(sub) = &item.subtitle {
                out.push_str("<div class=\"vg-node-sub meta mono\">");
                push_escaped(out, sub);
                out.push_str("</div>");
            }
            out.push_str("</div>");
        }
        out.push_str("</div></div>");
    }
    out.push_str("</div>");
}

pub(crate) fn push_matrix_html(
    out: &mut String,
    rows: &[String],
    cols: &[String],
    cells: &[MatrixCell],
) {
    out.push_str("<div class=\"md-table-wrap vg-matrix-wrap\"><table class=\"md-table vg-matrix\"><thead><tr><th></th>");
    for col in cols {
        out.push_str("<th>");
        push_escaped(out, col);
        out.push_str("</th>");
    }
    out.push_str("</tr></thead><tbody>");
    for (r_idx, r_label) in rows.iter().enumerate() {
        out.push_str("<tr><th scope=\"row\" data-label=\"Item\">");
        push_escaped(out, r_label);
        out.push_str("</th>");
        for (c_idx, c_label) in cols.iter().enumerate() {
            let found = cells.iter().find(|c| c.row == r_idx && c.col == c_idx);
            let st = found.map_or("neutral", |c| status_slug(c.status));
            out.push_str("<td class=\"vg-cell vg-st-");
            out.push_str(st);
            out.push_str("\" data-label=\"");
            push_escaped(out, c_label);
            out.push('"');
            if let Some(cell) = found {
                push_node_attrs(out, &cell.text, cell.status, cell.detail.as_deref(), None);
                out.push('>');
                push_escaped(out, &cell.text);
            } else {
                out.push_str(">—");
            }
            out.push_str("</td>");
        }
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table></div>");
}

pub(crate) fn push_sequence_html(out: &mut String, actors: &[SeqActor], events: &[SeqEvent]) {
    out.push_str("<div class=\"vg-seq\"><div class=\"vg-seq-actors\">");
    for actor in actors {
        let st = status_slug(actor.status);
        out.push_str("<div class=\"vg-seq-actor vg-st-");
        out.push_str(st);
        out.push_str("\"><span class=\"vg-node-title mono\">");
        push_escaped(out, &actor.label);
        out.push_str("</span>");
        if let Some(sub) = &actor.subtitle {
            out.push_str("<span class=\"meta mono\">");
            push_escaped(out, sub);
            out.push_str("</span>");
        }
        out.push_str("</div>");
    }
    out.push_str("</div><ol class=\"vg-seq-events\">");
    for (idx, ev) in events.iter().enumerate() {
        let st = status_slug(ev.status);
        out.push_str("<li class=\"vg-seq-event vg-st-");
        out.push_str(st);
        out.push('"');
        push_node_attrs(out, &ev.label, ev.status, ev.note.as_deref(), None);
        out.push_str("><span class=\"meta mono num vg-seq-step\">");
        out.push_str(&format!("{:02}", idx + 1));
        out.push_str("</span><span class=\"mono vg-seq-route\">");
        let from_lbl = actors
            .iter()
            .find(|a| a.id == ev.from)
            .map_or(ev.from.as_str(), |a| a.label.as_str());
        let to_lbl = actors
            .iter()
            .find(|a| a.id == ev.to)
            .map_or(ev.to.as_str(), |a| a.label.as_str());
        push_escaped(out, from_lbl);
        out.push_str(" → ");
        push_escaped(out, to_lbl);
        out.push_str("</span><span class=\"vg-seq-label\">");
        push_escaped(out, &ev.label);
        out.push_str("</span></li>");
    }
    out.push_str("</ol></div>");
}
