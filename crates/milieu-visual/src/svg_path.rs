//! Polyline simplification, arrowhead endpoint trimming, and rounded orthogonal SVG paths.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::layout::PositionedPoint;

/// Deduplicates near-identical vertices and removes collinear forward-only points.
#[must_use]
pub(crate) fn clean_polyline(points: &[PositionedPoint]) -> Vec<PositionedPoint> {
    let mut dedup: Vec<PositionedPoint> = Vec::with_capacity(points.len());
    for &pt in points {
        let keep = dedup.last().is_none_or(|prev| {
            let dx = pt.x - prev.x;
            let dy = pt.y - prev.y;
            (dx * dx + dy * dy).sqrt() >= 0.5
        });
        if keep {
            dedup.push(pt);
        }
    }
    if dedup.len() < 3 {
        return dedup;
    }

    let mut out: Vec<PositionedPoint> = Vec::with_capacity(dedup.len());
    out.push(dedup[0]);
    for i in 1..dedup.len() - 1 {
        let prev = *out.last().unwrap_or(&dedup[i - 1]);
        let cur = dedup[i];
        let next = dedup[i + 1];
        let same_h = (prev.y - cur.y).abs() < 0.25 && (cur.y - next.y).abs() < 0.25;
        let same_v = (prev.x - cur.x).abs() < 0.25 && (cur.x - next.x).abs() < 0.25;
        let fwd_h = same_h && (cur.x - prev.x) * (next.x - cur.x) > 0.0;
        let fwd_v = same_v && (cur.y - prev.y) * (next.y - cur.y) > 0.0;
        if !(fwd_h || fwd_v) {
            out.push(cur);
        }
    }
    out.push(dedup[dedup.len() - 1]);
    out
}

/// Shortens the final segment by `end_trim` (clamped so short stubs never invert).
pub(crate) fn trim_polyline_end(points: &mut [PositionedPoint], end_trim: f64) {
    let len = points.len();
    if len < 2 || end_trim <= 0.0 {
        return;
    }
    let p_prev = points[len - 2];
    let p_end = points[len - 1];
    let dx = p_end.x - p_prev.x;
    let dy = p_end.y - p_prev.y;
    let seg_len = (dx * dx + dy * dy).sqrt();
    if seg_len <= 2.0 {
        return;
    }
    let trim = end_trim.min(seg_len * 0.45);
    let ux = dx / seg_len;
    let uy = dy / seg_len;
    points[len - 1] = PositionedPoint {
        x: p_end.x - ux * trim,
        y: p_end.y - uy * trim,
    };
}

/// Emits an SVG path `d` attribute with smooth quadratic `Q` corners at bends.
#[must_use]
pub(crate) fn rounded_orthogonal_path_d(points: &[PositionedPoint], radius: f64) -> String {
    if points.is_empty() {
        return String::new();
    }
    let mut d = format!("M {:.1} {:.1}", points[0].x, points[0].y);
    if points.len() == 1 {
        return d;
    }
    for i in 1..points.len() - 1 {
        let prev = points[i - 1];
        let cur = points[i];
        let next = points[i + 1];
        let dx1 = cur.x - prev.x;
        let dy1 = cur.y - prev.y;
        let len1 = (dx1 * dx1 + dy1 * dy1).sqrt();
        let dx2 = next.x - cur.x;
        let dy2 = next.y - cur.y;
        let len2 = (dx2 * dx2 + dy2 * dy2).sqrt();
        let r = radius.min(len1 * 0.45).min(len2 * 0.45);
        if r >= 0.75 && len1 > 0.0 && len2 > 0.0 {
            let ax = cur.x - (dx1 / len1) * r;
            let ay = cur.y - (dy1 / len1) * r;
            let bx = cur.x + (dx2 / len2) * r;
            let by = cur.y + (dy2 / len2) * r;
            d.push_str(&format!(
                " L {ax:.1} {ay:.1} Q {:.1} {:.1} {bx:.1} {by:.1}",
                cur.x, cur.y
            ));
        } else {
            d.push_str(&format!(" L {:.1} {:.1}", cur.x, cur.y));
        }
    }
    let last = points[points.len() - 1];
    d.push_str(&format!(" L {:.1} {:.1}", last.x, last.y));
    d
}
