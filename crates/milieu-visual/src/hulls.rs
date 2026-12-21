//! Group hull and drawing-extent geometry helpers for [`crate::GraphlayEngine`].

use alloc::vec::Vec;

use graph_ir::{GraphGroup, GraphNode};

use crate::layout::{PositionedGroup, PositionedNode};

const GROUP_PAD_X: f64 = 14.0;
const GROUP_PAD_TOP: f64 = 30.0;
const GROUP_PAD_BOTTOM: f64 = 16.0;

pub(crate) fn compute_group_hulls(
    specs: &[GraphNode],
    placed: &[PositionedNode],
    groups: &[GraphGroup],
) -> Vec<PositionedGroup> {
    let mut hulls = Vec::new();
    for g in groups {
        let mut bounds: Option<(f64, f64, f64, f64)> = None;
        for (spec, pn) in specs.iter().zip(placed.iter()) {
            if spec.group.as_deref() == Some(g.id.as_str()) {
                let (x0, y0, x1, y1) = (pn.x, pn.y, pn.x + pn.w, pn.y + pn.h);
                bounds = Some(match bounds {
                    Some((ax0, ay0, ax1, ay1)) => {
                        (ax0.min(x0), ay0.min(y0), ax1.max(x1), ay1.max(y1))
                    }
                    None => (x0, y0, x1, y1),
                });
            }
        }
        if let Some((x0, y0, x1, y1)) = bounds {
            hulls.push(PositionedGroup {
                id: g.id.clone(),
                label: g.label.clone(),
                status: g.status,
                x: x0 - GROUP_PAD_X,
                y: y0 - GROUP_PAD_TOP,
                w: (x1 - x0) + GROUP_PAD_X * 2.0,
                h: (y1 - y0) + GROUP_PAD_TOP + GROUP_PAD_BOTTOM,
            });
        }
    }
    hulls
}

pub(crate) fn compute_extents(
    nodes: &[PositionedNode],
    groups: &[PositionedGroup],
    edges: &[graphlay::EdgeRoute],
) -> (f64, f64, f64, f64) {
    let mut acc: Option<(f64, f64, f64, f64)> = None;
    let mut expand = |x0: f64, y0: f64, x1: f64, y1: f64| {
        acc = Some(match acc {
            Some((ax0, ay0, ax1, ay1)) => (ax0.min(x0), ay0.min(y0), ax1.max(x1), ay1.max(y1)),
            None => (x0, y0, x1, y1),
        });
    };
    for n in nodes {
        expand(n.x, n.y, n.x + n.w, n.y + n.h);
    }
    for g in groups {
        expand(g.x, g.y, g.x + g.w, g.y + g.h);
    }
    for e in edges {
        for p in &e.points {
            expand(p.x, p.y, p.x, p.y);
        }
    }
    acc.unwrap_or((0.0, 0.0, 120.0, 60.0))
}
