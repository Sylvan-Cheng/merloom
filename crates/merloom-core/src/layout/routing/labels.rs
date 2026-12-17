//! Swiss-grid fan-out baseline alignment and collision-free edge label placement.

use std::collections::BTreeMap;

use crate::layout::sugiyama::LaidOutEdgeMeta;
use crate::render::svg::polyline_midpoint;
use crate::types::Point;

use super::context::{
    EdgeKind, EdgePlan, Face, Rect, RoutingScene, Stage4State, seg_len, segment_rect_overlap_len,
};

/// Unified Swiss-grid baseline for `1 -> k` (`k >= 3`) labeled fan-out faces:
/// detects any source face with `>= 3` outgoing direct opposite-face labeled `Forward` edges
/// and assigns a single shared baseline coordinate across all branches whose final drop leg
/// has sufficient length (`>= label_h + 24px` vertical / `>= label_w + 24px` horizontal).
pub(super) fn assign_fanout_swiss_grid_labels(plan: &EdgePlan, stage4: &mut Stage4State) {
    let mut fanout_groups: BTreeMap<(String, Face), Vec<usize>> = BTreeMap::new();

    for (ei, e) in plan.edges.iter().enumerate() {
        if plan.kinds[ei] != EdgeKind::Forward
            || !e.waypoints.is_empty()
            || stage4.escaped_edges[ei]
            || e.label_width <= 0.0
            || e.label_height <= 0.0
            || stage4.raw_paths[ei].len() < 2
            || stage4.actual_exit_face[ei] != stage4.actual_entry_face[ei].opposite()
        {
            continue;
        }
        let pts = &stage4.raw_paths[ei];
        let p_prev = pts[pts.len() - 2];
        let p_end = pts[pts.len() - 1];
        let face = stage4.actual_exit_face[ei];
        let aligned = match face {
            Face::Bottom => (p_prev.x - p_end.x).abs() < 0.75 && p_end.y > p_prev.y,
            Face::Top => (p_prev.x - p_end.x).abs() < 0.75 && p_end.y < p_prev.y,
            Face::Right => (p_prev.y - p_end.y).abs() < 0.75 && p_end.x > p_prev.x,
            Face::Left => (p_prev.y - p_end.y).abs() < 0.75 && p_end.x < p_prev.x,
        };
        if aligned {
            fanout_groups
                .entry((e.source.clone(), face))
                .or_default()
                .push(ei);
        }
    }

    for ((_, face), group) in fanout_groups {
        if group.len() < 3 {
            continue;
        }
        apply_fanout_axis_baseline(
            face,
            &group,
            plan.edges,
            &stage4.raw_paths,
            &mut stage4.preferred_labels,
        );
    }
}

fn apply_fanout_axis_baseline(
    face: Face,
    group: &[usize],
    edges: &[LaidOutEdgeMeta],
    raw_paths: &[Vec<Point>],
    preferred_labels: &mut [Option<Point>],
) {
    let is_vert = face.is_vertical();
    let sign = match face {
        Face::Bottom | Face::Right => 1.0_f64,
        Face::Top | Face::Left => -1.0_f64,
    };
    let (ideal_extra, clear_extra) = if is_vert { (3.0, 4.5) } else { (4.0, 5.5) };
    let axis = |p: Point| if is_vert { p.y } else { p.x };
    let lbl_dim = |e: &LaidOutEdgeMeta| {
        if is_vert {
            e.label_height
        } else {
            e.label_width
        }
    };

    let max_lbl = group
        .iter()
        .map(|&ei| lbl_dim(&edges[ei]))
        .fold(0.0_f64, f64::max);
    let min_target_s = group
        .iter()
        .map(|&ei| sign * axis(*raw_paths[ei].last().unwrap()))
        .fold(f64::INFINITY, f64::min);
    let max_bus_s = group
        .iter()
        .map(|&ei| sign * axis(raw_paths[ei][raw_paths[ei].len() - 2]))
        .fold(f64::NEG_INFINITY, f64::max);

    let ideal_s = min_target_s - 12.0 - max_lbl * 0.5 - ideal_extra;
    let min_clear_s = max_bus_s + max_lbl * 0.5 + 10.0;
    let max_clear_s = min_target_s - 10.0 - max_lbl * 0.5 - clear_extra;
    let shared_s = if min_clear_s <= max_clear_s {
        ideal_s.clamp(min_clear_s, max_clear_s)
    } else {
        let tight_lo_s = max_bus_s + max_lbl * 0.5 + 4.0;
        if tight_lo_s <= max_clear_s {
            (tight_lo_s + max_clear_s) * 0.5
        } else {
            return;
        }
    };
    let shared_coord = sign * shared_s;

    for &ei in group {
        let pts = &raw_paths[ei];
        let p_prev = pts[pts.len() - 2];
        let p_end = pts[pts.len() - 1];
        let prev_s = sign * axis(p_prev);
        let end_s = sign * axis(p_end);
        let lbl = lbl_dim(&edges[ei]);
        let drop_len = end_s - prev_s;
        if drop_len >= lbl + 24.0
            && shared_s >= prev_s + lbl * 0.5 + 3.0
            && shared_s <= end_s - lbl * 0.5 - 10.0
        {
            preferred_labels[ei] = Some(if is_vert {
                Point::new(p_end.x, shared_coord)
            } else {
                Point::new(shared_coord, p_end.y)
            });
        }
    }
}

fn nearest_point_on_segment(pt: Point, a: Point, b: Point) -> Point {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len_sq = dx * dx + dy * dy;
    if len_sq < 1e-12 {
        return a;
    }
    let t = (((pt.x - a.x) * dx + (pt.y - a.y) * dy) / len_sq).clamp(0.0, 1.0);
    Point::new(a.x + dx * t, a.y + dy * t)
}

fn nearest_point_on_polyline(pt: Point, points: &[Point]) -> Point {
    if points.is_empty() {
        return pt;
    }
    if points.len() == 1 {
        return points[0];
    }
    let mut best = points[0];
    let mut best_d2 = f64::INFINITY;
    for seg in points.windows(2) {
        let cand = nearest_point_on_segment(pt, seg[0], seg[1]);
        let d2 = (cand.x - pt.x).powi(2) + (cand.y - pt.y).powi(2);
        if d2 < best_d2 {
            best_d2 = d2;
            best = cand;
        }
    }
    best
}

fn tether_crosses_segment(near: Point, pt: Point, b1: Point, b2: Point) -> bool {
    let dx = pt.x - near.x;
    let dy = pt.y - near.y;
    let sx = b2.x - b1.x;
    let sy = b2.y - b1.y;
    let denom = dx * sy - dy * sx;
    if denom.abs() < 1e-9 {
        return false;
    }
    let rx = b1.x - near.x;
    let ry = b1.y - near.y;
    let t = (rx * sy - ry * sx) / denom;
    let u = (rx * dy - ry * dx) / denom;
    t > 1e-3 && t <= 1.0 + 1e-3 && (-1e-4..=1.0 + 1e-4).contains(&u)
}

pub(super) fn place_edge_label(
    scene: &RoutingScene,
    edge_idx: usize,
    all_paths: &[Vec<Point>],
    preferred: Option<Point>,
    label_size: (f64, f64),
    placed_labels: &[Rect],
) -> Point {
    let (label_w, label_h) = label_size;
    let points = &all_paths[edge_idx];
    let box_w = label_w + 10.0;
    let box_h = label_h + 8.0;
    let seg_clear_w = label_w + 8.0;
    let seg_clear_h = label_h + 6.0;

    let mut candidates: Vec<Point> = Vec::new();
    if let Some(p) = preferred {
        candidates.push(p);
    }

    // Score segments (R1): strongly prefer straight segments whose clear length >= label_len + 10px
    // (preventing narrow pills like `超时` from burying 90-degree elbows), while still keeping
    // generous clearance away from arrowheads and corners.
    let num_segs = points.len().saturating_sub(1);
    let mut scored_segs: Vec<(f64, usize)> = Vec::new();
    for i in 0..num_segs {
        let a = points[i];
        let b = points[i + 1];
        let len = seg_len(a, b);
        if len < 4.0 {
            continue;
        }
        let is_horiz = (a.y - b.y).abs() < 1.0;
        let is_vert = (a.x - b.x).abs() < 1.0;
        let req_len = if is_horiz {
            label_w
        } else if is_vert {
            label_h
        } else {
            label_w.hypot(label_h) * 0.6
        };
        let is_interior = i > 0 && i + 1 < num_segs;
        let fits_cleanly = if is_interior {
            len >= req_len + 12.0
        } else {
            len >= req_len + 10.0
        };

        let mut score = len * 0.5;
        if fits_cleanly {
            score += 120.0;
        }
        if is_interior && fits_cleanly {
            score += 25.0;
        }
        scored_segs.push((score, i));
    }
    scored_segs.sort_by(|a, b| b.0.total_cmp(&a.0));

    let arc_mid = polyline_midpoint(points);
    if num_segs == 1 {
        let a = points[0];
        let b = points[1];
        // Slight bias (0.46) away from target arrowhead keeps pills balanced above arrowheads.
        candidates.push(Point::new(
            a.x + (b.x - a.x) * 0.46,
            a.y + (b.y - a.y) * 0.46,
        ));
        candidates.push(arc_mid);
        for t in [0.42, 0.58, 0.35, 0.65, 0.28, 0.72, 0.20, 0.80] {
            candidates.push(Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
        }
    } else {
        // First try the primary centered point on each scored segment (best segments first).
        for &(_, seg_idx) in &scored_segs {
            let a = points[seg_idx];
            let b = points[seg_idx + 1];
            let t0 = if seg_idx == num_segs - 1 {
                0.45
            } else if seg_idx == 0 {
                0.55
            } else {
                0.50
            };
            candidates.push(Point::new(a.x + (b.x - a.x) * t0, a.y + (b.y - a.y) * t0));
        }
        // Then try fine-grained fractions along top-ranked segments so pills smoothly slide into
        // open gaps away from sibling edges, corners, and subgraph/namespace borders!
        for &(_, seg_idx) in scored_segs.iter().take(4) {
            let a = points[seg_idx];
            let b = points[seg_idx + 1];
            for t in [0.50, 0.42, 0.58, 0.35, 0.65, 0.28, 0.72, 0.20, 0.80] {
                candidates.push(Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
            }
        }
        candidates.push(arc_mid);
    }

    let own_corners: &[Point] = if points.len() >= 3 {
        &points[1..points.len() - 1]
    } else {
        &[]
    };

    // Arrowhead clearance box around target endpoint (`points[last]` back 10px along final
    // segment, perpendicular half-width 7px) so labels never clip arrowhead tails!
    let arrow_box = if points.len() >= 2 {
        let tip = points[points.len() - 1];
        let prev = points[points.len() - 2];
        let len = seg_len(prev, tip);
        if len > 1e-6 {
            let ux = (prev.x - tip.x) / len;
            let uy = (prev.y - tip.y) / len;
            let px = -uy;
            let py = ux;
            let back_len = 10.0_f64.min(len);
            let tail = Point::new(tip.x + ux * back_len, tip.y + uy * back_len);
            let x_min = tip.x.min(tail.x) - 7.0 * px.abs();
            let x_max = tip.x.max(tail.x) + 7.0 * px.abs();
            let y_min = tip.y.min(tail.y) - 7.0 * py.abs();
            let y_max = tip.y.max(tail.y) + 7.0 * py.abs();
            Some(Rect {
                x: x_min,
                y: y_min,
                w: (x_max - x_min).max(1e-3),
                h: (y_max - y_min).max(1e-3),
            })
        } else {
            None
        }
    } else {
        None
    };

    // Returns `(penalty_cost, dist_to_own, total_cost)`.
    let eval_cost = |pt: Point| -> (f64, f64, f64) {
        let r = Rect::from_center(pt.x, pt.y, box_w, box_h);
        let seg_r = Rect::from_center(pt.x, pt.y, seg_clear_w, seg_clear_h);
        let corner_r = Rect::from_center(pt.x, pt.y, label_w + 4.0, label_h + 4.0);
        let mut penalty = 0.0_f64;

        for nr in &scene.real_node_rects {
            // Heavily penalize overlapping any node box.
            penalty += r.overlap_area(nr) * 6.0;
        }
        for lr in placed_labels {
            penalty += r.overlap_area(lr) * 4.0;
        }
        // Penalize overlapping subgraph / namespace container borders (e.g. `drives`, `放行`)!
        for &(b0, b1) in &scene.group_border_segs {
            if segment_rect_overlap_len(b0, b1, &r) > 0.0 {
                penalty += 180.0;
            }
        }
        // Penalize colliding with OTHER routed edges' segments (R1)!
        for (other_idx, other_pts) in all_paths.iter().enumerate() {
            if other_idx == edge_idx || other_pts.len() < 2 {
                continue;
            }
            for seg in other_pts.windows(2) {
                let hit_len = segment_rect_overlap_len(seg[0], seg[1], &seg_r);
                if hit_len > 0.0 {
                    penalty += 40.0 + hit_len * 18.0;
                }
            }
        }
        // Heavily penalize burying a 90-degree interior bend inside its own label pill!
        for &v in own_corners {
            if corner_r.contains_point(v) {
                penalty += 120.0;
            }
        }
        // Penalize clipping the target arrowhead tail!
        if let Some(ab) = arrow_box
            && r.overlaps(&ab)
        {
            penalty += 120.0;
        }

        let near = nearest_point_on_polyline(pt, points);
        let dist_to_own = seg_len(pt, near);
        // Forbid jumping across another parallel edge onto the wrong side!
        if dist_to_own > 2.0 {
            let mut crossed_other = false;
            'cross_check: for (other_idx, other_pts) in all_paths.iter().enumerate() {
                if other_idx == edge_idx || other_pts.len() < 2 {
                    continue;
                }
                for seg in other_pts.windows(2) {
                    if tether_crosses_segment(near, pt, seg[0], seg[1]) {
                        crossed_other = true;
                        break 'cross_check;
                    }
                }
            }
            if crossed_other {
                penalty += 500.0;
            }
        }

        let total = penalty + dist_to_own * 2.5;
        (penalty, dist_to_own, total)
    };

    // 1. Check direct on-path candidates first (accept explicit `preferred` immediately if
    //    collision-free so outside self-loop labels remain crisp).
    if let Some(pref) = preferred {
        let (pen, _, _) = eval_cost(pref);
        if pen < 1e-3 {
            return pref;
        }
    }

    let mut best_pt = candidates.first().copied().unwrap_or(arc_mid);
    let mut best_cost = f64::INFINITY;
    let mut best_penalty = f64::INFINITY;
    let mut best_dist = f64::INFINITY;
    for &c in &candidates {
        let (pen, dist, total) = eval_cost(c);
        if total < 1e-3 {
            return c;
        }
        if total < best_cost {
            best_cost = total;
            best_penalty = pen;
            best_dist = dist;
            best_pt = c;
        }
    }

    // 2. Nudge around the best candidate in expanding rings (ascending step), evaluating ALL
    //    offsets per ring and keeping the minimum-cost placement (only early-returning if
    //    collision-free AND tight to the owning edge `<= 16px`!).
    let anchor = best_pt;
    for step in [8.0_f64, 14.0, 22.0, 32.0, 44.0] {
        let offsets = [
            (0.0, -step),
            (0.0, step),
            (step, 0.0),
            (-step, 0.0),
            (step, -step * 0.7),
            (-step, -step * 0.7),
            (step, step * 0.7),
            (-step, step * 0.7),
        ];
        for (dx, dy) in offsets {
            let cand = Point::new(anchor.x + dx, anchor.y + dy);
            let (pen, dist, total) = eval_cost(cand);
            if total < best_cost {
                best_cost = total;
                best_penalty = pen;
                best_dist = dist;
                best_pt = cand;
            }
        }
        if best_penalty < 1e-3 && best_dist <= 16.0 {
            return best_pt;
        }
    }

    best_pt
}
