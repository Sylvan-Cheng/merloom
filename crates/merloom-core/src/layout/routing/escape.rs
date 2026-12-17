//! Dummy-waypoint visibility pruning, obstacle-aware orthogonal escape, and vacated-port recentering.

use std::collections::{BTreeMap, BTreeSet};

use crate::layout::sugiyama::LaidOutEdgeMeta;
use crate::types::{Direction, Point};

use super::RoutedNodeBox;
use super::clip::clip_point_to_shape;
use super::context::{
    EdgeKind, EdgePlan, Face, ForwardEndpoints, Rect, RoutingScene, Stage4State, polyline_length,
    segment_rect_overlap_len, simplify_polyline,
};
use super::corridor::route_direct_with_bus;
use super::ports::{
    UnifiedPortState, face_anchor, flat_face_safe_range_with_inset, snap_micro_jog,
};

pub(super) struct WaypointRouteRequest<'a> {
    pub(super) edge: &'a LaidOutEdgeMeta,
    pub(super) src: &'a RoutedNodeBox,
    pub(super) dst: &'a RoutedNodeBox,
    pub(super) start: Point,
    pub(super) end: Point,
    pub(super) exit_f: Face,
    pub(super) entry_f: Face,
    pub(super) sole_out: bool,
    pub(super) sole_in: bool,
}

/// R3 — Dummy-Waypoint Straight-Line Visibility Pruning:
/// Before emitting a multi-layer dummy staircase (`Err -> Fix`), test if a clear `±6px` straight
/// corridor (with optional single-side flat-face snap `<= 24px`) or a clean single Z-bend exists
/// with zero real-node intersections!
pub(super) fn route_via_waypoints_pruned(
    scene: &RoutingScene,
    req: &WaypointRouteRequest,
) -> Vec<Point> {
    let start = req.start;
    let end = req.end;
    let src = req.src;
    let dst = req.dst;
    let exit_f = req.exit_f;
    let entry_f = req.entry_f;
    let sole_out = req.sole_out;
    let sole_in = req.sole_in;
    let waypoints = &req.edge.waypoints;
    let dir = req.edge.direction;

    let corridor_clear = |a: Point, b: Point| -> bool {
        let band = Rect {
            x: a.x.min(b.x) - 6.0,
            y: a.y.min(b.y) - 6.0,
            w: (a.x - b.x).abs() + 12.0,
            h: (a.y - b.y).abs() + 12.0,
        };
        for &(node, _) in &scene.obstacle_nodes {
            if scene.is_excluded_obstacle(&node.id, &src.id, &dst.id) {
                continue;
            }
            let r = Rect::from_node(node, 0.0);
            if r.overlaps(&band) {
                return false;
            }
        }
        true
    };

    let vertical = exit_f.is_vertical() && entry_f.is_vertical() && !dir.is_horizontal();
    let horizontal = exit_f.is_horizontal() && entry_f.is_horizontal() && dir.is_horizontal();

    if vertical {
        // 1. Try crisp 2-point straight vertical line (with optional flat-face snap).
        let mut cand_xs: Vec<f64> = Vec::new();
        if (start.x - end.x).abs() < 0.75 {
            cand_xs.push(start.x);
        } else {
            let dst_range = flat_face_safe_range_with_inset(dst, entry_f, 12.0);
            let src_range = flat_face_safe_range_with_inset(src, exit_f, 12.0);
            if sole_in
                && dst_range.is_some_and(|(lo, hi)| start.x >= lo && start.x <= hi)
                && (start.x - end.x).abs() <= 24.0
            {
                cand_xs.push(start.x);
            }
            if sole_out
                && src_range.is_some_and(|(lo, hi)| end.x >= lo && end.x <= hi)
                && (start.x - end.x).abs() <= 24.0
            {
                cand_xs.push(end.x);
            }
            if sole_out
                && sole_in
                && let (Some((s_lo, s_hi)), Some((d_lo, d_hi))) = (src_range, dst_range)
            {
                let ov_lo = s_lo.max(d_lo);
                let ov_hi = s_hi.min(d_hi);
                if ov_hi >= ov_lo {
                    cand_xs.push((ov_lo + ov_hi) * 0.5);
                }
            }
        }
        let y_lo = start.y.min(end.y) + 2.0;
        let y_hi = start.y.max(end.y) - 2.0;
        for x in cand_xs {
            if y_hi <= y_lo || corridor_clear(Point::new(x, y_lo), Point::new(x, y_hi)) {
                return vec![Point::new(x, start.y), Point::new(x, end.y)];
            }
        }

        // 2. Try collapsing dummy staircase into a single clean 4-point Z-bend.
        let mut turn_ys = vec![(start.y + end.y) * 0.5];
        for wp in waypoints {
            turn_ys.push(wp.y);
        }
        let going_down = end.y >= start.y;
        if going_down {
            turn_ys.push(start.y + 18.0);
            turn_ys.push(end.y - 18.0);
        } else {
            turn_ys.push(start.y - 18.0);
            turn_ys.push(end.y + 18.0);
        }
        let y_min_allowed = start.y.min(end.y) + 10.0;
        let y_max_allowed = start.y.max(end.y) - 10.0;
        for ty in turn_ys {
            if ty < y_min_allowed || ty > y_max_allowed {
                continue;
            }
            let p1 = Point::new(start.x, ty);
            let p2 = Point::new(end.x, ty);
            let s_trim = Point::new(start.x, start.y + if going_down { 2.0 } else { -2.0 });
            let e_trim = Point::new(end.x, end.y + if going_down { -2.0 } else { 2.0 });
            if corridor_clear(s_trim, p1) && corridor_clear(p1, p2) && corridor_clear(p2, e_trim) {
                return vec![start, p1, p2, end];
            }
        }
    } else if horizontal {
        let mut cand_ys: Vec<f64> = Vec::new();
        if (start.y - end.y).abs() < 0.75 {
            cand_ys.push(start.y);
        } else {
            let dst_range = flat_face_safe_range_with_inset(dst, entry_f, 10.0);
            let src_range = flat_face_safe_range_with_inset(src, exit_f, 10.0);
            if sole_in
                && dst_range.is_some_and(|(lo, hi)| start.y >= lo && start.y <= hi)
                && (start.y - end.y).abs() <= 24.0
            {
                cand_ys.push(start.y);
            }
            if sole_out
                && src_range.is_some_and(|(lo, hi)| end.y >= lo && end.y <= hi)
                && (start.y - end.y).abs() <= 24.0
            {
                cand_ys.push(end.y);
            }
            if sole_out
                && sole_in
                && let (Some((s_lo, s_hi)), Some((d_lo, d_hi))) = (src_range, dst_range)
            {
                let ov_lo = s_lo.max(d_lo);
                let ov_hi = s_hi.min(d_hi);
                if ov_hi >= ov_lo {
                    cand_ys.push((ov_lo + ov_hi) * 0.5);
                }
            }
        }
        let x_lo = start.x.min(end.x) + 2.0;
        let x_hi = start.x.max(end.x) - 2.0;
        for y in cand_ys {
            if x_hi <= x_lo || corridor_clear(Point::new(x_lo, y), Point::new(x_hi, y)) {
                return vec![Point::new(start.x, y), Point::new(end.x, y)];
            }
        }

        let mut turn_xs = vec![(start.x + end.x) * 0.5];
        for wp in waypoints {
            turn_xs.push(wp.x);
        }
        let going_right = end.x >= start.x;
        if going_right {
            turn_xs.push(start.x + 18.0);
            turn_xs.push(end.x - 18.0);
        } else {
            turn_xs.push(start.x - 18.0);
            turn_xs.push(end.x + 18.0);
        }
        let x_min_allowed = start.x.min(end.x) + 10.0;
        let x_max_allowed = start.x.max(end.x) - 10.0;
        for tx in turn_xs {
            if tx < x_min_allowed || tx > x_max_allowed {
                continue;
            }
            let p1 = Point::new(tx, start.y);
            let p2 = Point::new(tx, end.y);
            let s_trim = Point::new(start.x + if going_right { 2.0 } else { -2.0 }, start.y);
            let e_trim = Point::new(end.x + if going_right { -2.0 } else { 2.0 }, end.y);
            if corridor_clear(s_trim, p1) && corridor_clear(p1, p2) && corridor_clear(p2, e_trim) {
                return vec![start, p1, p2, end];
            }
        }
    }

    route_via_waypoints(start, end, waypoints, dir)
}

fn route_via_waypoints(
    start: Point,
    end: Point,
    waypoints: &[Point],
    dir: Direction,
) -> Vec<Point> {
    let mut pts = Vec::with_capacity(waypoints.len() * 3 + 4);
    pts.push(start);

    let mut prev = start;
    for &wp in waypoints {
        push_orthogonal_step(&mut pts, prev, wp, dir);
        prev = wp;
    }
    push_orthogonal_step(&mut pts, prev, end, dir);
    pts
}

fn push_orthogonal_step(pts: &mut Vec<Point>, a: Point, b: Point, dir: Direction) {
    if !dir.is_horizontal() {
        if (a.x - b.x).abs() < 0.75 {
            pts.push(Point::new(b.x, b.y));
        } else {
            let mid_y = (a.y + b.y) * 0.5;
            pts.push(Point::new(a.x, mid_y));
            pts.push(Point::new(b.x, mid_y));
            pts.push(b);
        }
    } else if (a.y - b.y).abs() < 0.75 {
        pts.push(Point::new(b.x, b.y));
    } else {
        let mid_x = (a.x + b.x) * 0.5;
        pts.push(Point::new(mid_x, a.y));
        pts.push(Point::new(mid_x, b.y));
        pts.push(b);
    }
}

/// R2 — Mandatory Obstacle-Aware Orthogonal Escape:
/// When a forward edge segment pierces a third-party node, reroute out an unblocked side face
/// around the blocking node(s) / subgraph gutter into the target's clear face, iteratively
/// pushing the gutter past any encountered blocker or group border until ZERO third-party nodes
/// are pierced and UML/ER marker stubs + namespace borders have full clearance.
pub(super) fn escape_obstacles(
    scene: &RoutingScene,
    src: &RoutedNodeBox,
    dst: &RoutedNodeBox,
    entry_f: Face,
) -> Vec<Point> {
    let options = scene.options;
    let pad = (options.src_stub.max(options.dst_stub) + options.corner_radius + 6.0).max(18.0);
    let dst_pre = (options.dst_stub + options.corner_radius).max(16.0);
    let reg_min_x = src.x.min(dst.x) - 24.0;
    let reg_max_x = src.right().max(dst.right()) + 24.0;
    let reg_min_y = src.y.min(dst.y) - 24.0;
    let reg_max_y = src.bottom().max(dst.bottom()) + 24.0;

    let mut obs_min_x = src.x.min(dst.x);
    let mut obs_max_x = src.right().max(dst.right());
    let mut obs_min_y = src.y.min(dst.y);
    let mut obs_max_y = src.bottom().max(dst.bottom());

    for &(node, _) in &scene.obstacle_nodes {
        if scene.is_excluded_obstacle(&node.id, &src.id, &dst.id) {
            continue;
        }
        if node.right() >= reg_min_x
            && node.x <= reg_max_x
            && node.bottom() >= reg_min_y
            && node.y <= reg_max_y
        {
            obs_min_x = obs_min_x.min(node.x);
            obs_max_x = obs_max_x.max(node.right());
            obs_min_y = obs_min_y.min(node.y);
            obs_max_y = obs_max_y.max(node.bottom());
        }
    }

    let mut candidates: Vec<(usize, f64, Vec<Point>)> = Vec::new();

    let mut eval_candidate = |pts: Vec<Point>, entry_bonus: f64| {
        let simp = simplify_polyline(pts);
        let hits = scene.count_polyline_obstacle_hits(&simp, &src.id, &dst.id);
        let score = polyline_length(&simp) - entry_bonus;
        candidates.push((hits, score, simp));
    };

    // Vertical gutter escapes (Right & Left around blockers).
    for go_right in [true, false] {
        let mut gx = if go_right {
            obs_max_x + pad
        } else {
            obs_min_x - pad
        };

        // Expand gutter outward if any obstacle or group border collides with vertical `x = gx`.
        let y_span_lo = src.y.min(dst.y) - pad;
        let y_span_hi = src.bottom().max(dst.bottom()) + pad;
        for _ in 0..8 {
            let mut expanded = false;
            for &(node, ref rect) in &scene.obstacle_nodes {
                if scene.is_excluded_obstacle(&node.id, &src.id, &dst.id) {
                    continue;
                }
                if segment_rect_overlap_len(
                    Point::new(gx, y_span_lo),
                    Point::new(gx, y_span_hi),
                    rect,
                ) > 0.0
                {
                    gx = if go_right {
                        node.right() + pad
                    } else {
                        node.x - pad
                    };
                    expanded = true;
                }
            }
            for gb in scene.group_boxes.values() {
                if y_span_hi >= gb.y
                    && y_span_lo <= gb.bottom()
                    && ((gx - gb.x).abs() < 12.0 || (gx - gb.right()).abs() < 12.0)
                {
                    let pushed = if go_right {
                        gb.right() + 14.0
                    } else {
                        gb.x - 14.0
                    };
                    if (pushed - gx).abs() > 1e-3 {
                        gx = pushed;
                        expanded = true;
                    }
                }
            }
            if !expanded {
                break;
            }
        }

        let side_f = if go_right { Face::Right } else { Face::Left };
        let s_side = face_anchor(src, side_f, 0.0);
        let d_side = face_anchor(dst, side_f, 0.0);

        // Option 1: Side-to-side through gutter.
        eval_candidate(
            vec![
                s_side,
                Point::new(gx, s_side.y),
                Point::new(gx, d_side.y),
                d_side,
            ],
            if entry_f == side_f { 15.0 } else { 0.0 },
        );

        // Option 2: Side exit -> gutter -> enter `dst` Top (for downward flow).
        for (pre_dist, bonus_adj) in [(dst_pre, 0.0), (16.0, -5.0)] {
            if bonus_adj < 0.0 && (dst_pre - 16.0).abs() < 0.5 {
                continue;
            }
            let pre_top_y = dst.y - pre_dist;
            eval_candidate(
                vec![
                    s_side,
                    Point::new(gx, s_side.y),
                    Point::new(gx, pre_top_y),
                    Point::new(dst.cx(), pre_top_y),
                    Point::new(dst.cx(), dst.y),
                ],
                (if entry_f == Face::Top { 20.0 } else { 0.0 }) + bonus_adj,
            );
        }

        // Option 3: Side exit -> gutter -> enter `dst` Bottom (for upward flow).
        for (pre_dist, bonus_adj) in [(dst_pre, 0.0), (16.0, -5.0)] {
            if bonus_adj < 0.0 && (dst_pre - 16.0).abs() < 0.5 {
                continue;
            }
            let pre_bot_y = dst.bottom() + pre_dist;
            eval_candidate(
                vec![
                    s_side,
                    Point::new(gx, s_side.y),
                    Point::new(gx, pre_bot_y),
                    Point::new(dst.cx(), pre_bot_y),
                    Point::new(dst.cx(), dst.bottom()),
                ],
                (if entry_f == Face::Bottom { 20.0 } else { 0.0 }) + bonus_adj,
            );
        }

        // Option 4: Exit `src` Bottom/Top via clear gap -> gutter -> enter `dst` Top/Side
        // (handles the case where `src`'s side face is also blocked by a sibling!).
        let pre_top_y = dst.y - dst_pre;
        for (s_f, gap_y) in [
            (Face::Bottom, src.bottom() + 14.0),
            (Face::Top, src.y - 14.0),
        ] {
            let s_pt = face_anchor(src, s_f, 0.0);
            eval_candidate(
                vec![
                    s_pt,
                    Point::new(s_pt.x, gap_y),
                    Point::new(gx, gap_y),
                    Point::new(gx, pre_top_y),
                    Point::new(dst.cx(), pre_top_y),
                    Point::new(dst.cx(), dst.y),
                ],
                if entry_f == Face::Top { 12.0 } else { 0.0 },
            );
            eval_candidate(
                vec![
                    s_pt,
                    Point::new(s_pt.x, gap_y),
                    Point::new(gx, gap_y),
                    Point::new(gx, d_side.y),
                    d_side,
                ],
                0.0,
            );
        }
    }

    // Horizontal gutter escapes (Bottom & Top around blockers).
    for go_bottom in [true, false] {
        let mut gy = if go_bottom {
            obs_max_y + pad
        } else {
            obs_min_y - pad
        };

        let x_span_lo = src.x.min(dst.x) - pad;
        let x_span_hi = src.right().max(dst.right()) + pad;
        for _ in 0..8 {
            let mut expanded = false;
            for &(node, ref rect) in &scene.obstacle_nodes {
                if scene.is_excluded_obstacle(&node.id, &src.id, &dst.id) {
                    continue;
                }
                if segment_rect_overlap_len(
                    Point::new(x_span_lo, gy),
                    Point::new(x_span_hi, gy),
                    rect,
                ) > 0.0
                {
                    gy = if go_bottom {
                        node.bottom() + pad
                    } else {
                        node.y - pad
                    };
                    expanded = true;
                }
            }
            for gb in scene.group_boxes.values() {
                if x_span_hi >= gb.x
                    && x_span_lo <= gb.right()
                    && ((gy - gb.y).abs() < 12.0 || (gy - gb.bottom()).abs() < 12.0)
                {
                    let pushed = if go_bottom {
                        gb.bottom() + 14.0
                    } else {
                        gb.y - 14.0
                    };
                    if (pushed - gy).abs() > 1e-3 {
                        gy = pushed;
                        expanded = true;
                    }
                }
            }
            if !expanded {
                break;
            }
        }

        let side_f = if go_bottom { Face::Bottom } else { Face::Top };
        let s_side = face_anchor(src, side_f, 0.0);
        let d_side = face_anchor(dst, side_f, 0.0);

        eval_candidate(
            vec![
                s_side,
                Point::new(s_side.x, gy),
                Point::new(d_side.x, gy),
                d_side,
            ],
            if entry_f == side_f { 15.0 } else { 0.0 },
        );

        for (pre_dist, bonus_adj) in [(dst_pre, 0.0), (16.0, -5.0)] {
            if bonus_adj < 0.0 && (dst_pre - 16.0).abs() < 0.5 {
                continue;
            }
            let pre_left_x = dst.x - pre_dist;
            eval_candidate(
                vec![
                    s_side,
                    Point::new(s_side.x, gy),
                    Point::new(pre_left_x, gy),
                    Point::new(pre_left_x, dst.side_cy()),
                    Point::new(dst.x, dst.side_cy()),
                ],
                (if entry_f == Face::Left { 20.0 } else { 0.0 }) + bonus_adj,
            );

            let pre_right_x = dst.right() + pre_dist;
            eval_candidate(
                vec![
                    s_side,
                    Point::new(s_side.x, gy),
                    Point::new(pre_right_x, gy),
                    Point::new(pre_right_x, dst.side_cy()),
                    Point::new(dst.right(), dst.side_cy()),
                ],
                (if entry_f == Face::Right { 20.0 } else { 0.0 }) + bonus_adj,
            );
        }
    }

    candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    candidates
        .into_iter()
        .next()
        .map(|(_, _, pts)| pts)
        .unwrap_or_else(|| {
            vec![
                Point::new(src.cx(), src.cy()),
                Point::new(dst.cx(), dst.cy()),
            ]
        })
}

/// Ghost port cleanup (P0-9): if obstacle escape moved an edge off `(node_id, old_face)` leaving
/// exactly 1 remaining direct Forward edge on that face, recenter that sole remaining edge to
/// offset 0.0 so no leftover Z-bend remains (e.g. `SugiyamaEngine --|> GraphEngine`).
pub(super) fn recenter_vacated_ports(
    scene: &RoutingScene,
    plan: &EdgePlan,
    corridor_bus: &BTreeMap<usize, f64>,
    port_state: &mut UnifiedPortState,
    endpoints: &mut ForwardEndpoints,
    stage4: &mut Stage4State,
) {
    if stage4.vacated_faces.is_empty() {
        return;
    }

    let mut live_face_counts: BTreeMap<(String, Face), usize> = BTreeMap::new();
    for (ei, e) in plan.edges.iter().enumerate() {
        if !scene.node_map.contains_key(&e.source) || !scene.node_map.contains_key(&e.target) {
            continue;
        }
        if plan.kinds[ei] == EdgeKind::SelfLoop {
            *live_face_counts
                .entry((e.source.clone(), stage4.actual_exit_face[ei]))
                .or_insert(0) += 2;
        } else {
            *live_face_counts
                .entry((e.source.clone(), stage4.actual_exit_face[ei]))
                .or_insert(0) += 1;
            *live_face_counts
                .entry((e.target.clone(), stage4.actual_entry_face[ei]))
                .or_insert(0) += 1;
        }
    }

    let mut recenter_edges: BTreeSet<usize> = BTreeSet::new();
    for (node_id, old_face) in &stage4.vacated_faces {
        if live_face_counts
            .get(&(node_id.clone(), *old_face))
            .copied()
            .unwrap_or(0)
            != 1
        {
            continue;
        }
        for (ei, e) in plan.edges.iter().enumerate() {
            if plan.kinds[ei] != EdgeKind::Forward
                || !e.waypoints.is_empty()
                || stage4.escaped_edges[ei]
            {
                continue;
            }
            let mut touched = false;
            if e.source == *node_id
                && stage4.actual_exit_face[ei] == *old_face
                && let Some(src) = scene.node_map.get(&e.source)
            {
                port_state.out_offset[ei] = 0.0;
                endpoints.start[ei] = face_anchor(src, stage4.actual_exit_face[ei], 0.0);
                touched = true;
            }
            if e.target == *node_id
                && stage4.actual_entry_face[ei] == *old_face
                && let Some(dst) = scene.node_map.get(&e.target)
            {
                port_state.in_offset[ei] = 0.0;
                endpoints.end[ei] = face_anchor(dst, stage4.actual_entry_face[ei], 0.0);
                touched = true;
            }
            if touched {
                recenter_edges.insert(ei);
            }
        }
    }

    for ei in recenter_edges {
        let e = &plan.edges[ei];
        let (Some(src), Some(dst)) = (scene.node_map.get(&e.source), scene.node_map.get(&e.target))
        else {
            continue;
        };
        let mut start = endpoints.start[ei];
        let mut end = endpoints.end[ei];
        let sole_out = live_face_counts
            .get(&(e.source.clone(), stage4.actual_exit_face[ei]))
            .copied()
            .unwrap_or(0)
            == 1;
        let sole_in = live_face_counts
            .get(&(e.target.clone(), stage4.actual_entry_face[ei]))
            .copied()
            .unwrap_or(0)
            == 1;
        if sole_out || sole_in {
            let mut cand_start = start;
            let mut cand_end = end;
            snap_micro_jog(
                &mut cand_start,
                &mut cand_end,
                (src, stage4.actual_exit_face[ei], sole_out),
                (dst, stage4.actual_entry_face[ei], sole_in),
            );
            if !scene.segment_pierces_any_obstacle(cand_start, cand_end, &src.id, &dst.id) {
                start = cand_start;
                end = cand_end;
            }
        }
        let mut pts = route_direct_with_bus(
            start,
            end,
            stage4.actual_exit_face[ei],
            stage4.actual_entry_face[ei],
            corridor_bus.get(&ei).copied(),
        );
        pts = simplify_polyline(pts);
        if !scene.polyline_pierces_any_obstacle(&pts, &src.id, &dst.id) {
            if pts.len() >= 2 {
                let clipped_start = clip_point_to_shape(pts[0], pts[1], src);
                pts[0] = clipped_start;
                let last = pts.len() - 1;
                let clipped_end = clip_point_to_shape(pts[last], pts[last - 1], dst);
                pts[last] = clipped_end;
            }
            stage4.raw_paths[ei] = simplify_polyline(pts);
        }
    }
}
