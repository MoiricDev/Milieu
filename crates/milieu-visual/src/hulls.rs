//! Group activation, extent calculation, and coordinate normalization for `GraphlayEngine`.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;

use graph_ir::{GraphGroup, GraphNode};

use crate::layout::{PositionedEdge, PositionedGroup, PositionedNode};

pub(crate) fn active_group_ids<'a>(
    nodes: &'a [GraphNode],
    groups: &'a [GraphGroup],
) -> BTreeSet<&'a str> {
    let mut active: BTreeSet<&'a str> = BTreeSet::new();
    for n in nodes {
        if let Some(gid) = n.group.as_deref()
            && groups.iter().any(|g| g.id == gid)
        {
            active.insert(gid);
        }
    }
    let parent_of: BTreeMap<&str, &str> = groups
        .iter()
        .filter_map(|g| g.parent.as_deref().map(|p| (g.id.as_str(), p)))
        .collect();
    for _ in 0..groups.len() {
        let mut added = false;
        let snapshot: Vec<&str> = active.iter().copied().collect();
        for gid in snapshot {
            if let Some(&pid) = parent_of.get(gid)
                && groups.iter().any(|g| g.id == pid)
                && active.insert(pid)
            {
                added = true;
            }
        }
        if !added {
            break;
        }
    }
    active
}

pub(crate) fn normalize_positions(
    nodes: &mut [PositionedNode],
    groups: &mut [PositionedGroup],
    edges: &mut [PositionedEdge],
    canvas_pad: f64,
) -> (f64, f64) {
    let (min_x, min_y, max_x, max_y) = compute_extents(nodes, groups, edges);
    let dx = canvas_pad - min_x;
    let dy = canvas_pad - min_y;
    for n in nodes.iter_mut() {
        n.x += dx;
        n.y += dy;
    }
    for g in groups.iter_mut() {
        g.x += dx;
        g.y += dy;
    }
    for e in edges.iter_mut() {
        for p in &mut e.points {
            p.x += dx;
            p.y += dy;
        }
        if let Some(a) = &mut e.label_anchor {
            a.x += dx;
            a.y += dy;
        }
    }
    (
        (max_x - min_x + canvas_pad * 2.0).max(160.0),
        (max_y - min_y + canvas_pad * 2.0).max(96.0),
    )
}

pub(crate) fn compute_extents(
    nodes: &[PositionedNode],
    groups: &[PositionedGroup],
    edges: &[PositionedEdge],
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
        if !e.label_lines.is_empty()
            && let Some(anchor) = e.label_anchor.or_else(|| {
                if e.points.is_empty() {
                    None
                } else {
                    Some(e.points[e.points.len() / 2])
                }
            })
        {
            expand(
                anchor.x - e.label_w / 2.0,
                anchor.y - e.label_h / 2.0,
                anchor.x + e.label_w / 2.0,
                anchor.y + e.label_h / 2.0,
            );
        }
    }
    acc.unwrap_or((0.0, 0.0, 120.0, 60.0))
}
