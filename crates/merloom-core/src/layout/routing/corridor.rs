//! 1D interval-graph shared bus & monotone river routing, corridor stem de-clumping,
//! and parallel labeled bundle bowing.

use std::collections::{BTreeMap, BTreeSet};

use crate::layout::sugiyama::LaidOutEdgeMeta;
use crate::text_metrics::GROUP_HEADER_HEIGHT;
use crate::types::Point;

use super::context::{
    EdgeKind, EdgePlan, Face, ForwardEndpoints, Rect, RoutingScene, Stage4State,
    segment_rect_overlap_len, segments_properly_cross,
};
use super::ports::{
    PortQuery, UnifiedPortState, collect_other_face_ports, flat_face_safe_range_with_inset,
};
use crate::render::svg::polyline_midpoint;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum CorridorKey {
    Shared {
        enclosing_group: Option<String>,
        component: usize,
        is_vertical: bool,
        min_layer: usize,
        max_layer: usize,
    },
    Single(usize),
}

struct CorridorEdgeItem {
    edge_idx: usize,
    low_rank: f64,
    high_rank: f64,
    orig_low_rank: f64,
    orig_high_rank: f64,
    low_stub: f64,
    high_stub: f64,
    lo_cross: f64,
    hi_cross: f64,
    low_cross: f64,
    high_cross: f64,
    span_len: f64,
    is_vertical: bool,
    is_cross_group: bool,
}

struct SolvedComp {
    tracks: BTreeMap<usize, usize>,
    num_tracks: usize,
    step: f64,
}

struct CorridorSolveCtx<'a> {
    edges: &'a [LaidOutEdgeMeta],
    items: &'a [CorridorEdgeItem],
    conflicts: &'a [Vec<bool>],
    prec: &'a [Vec<bool>],
    is_labeled_fanout: bool,
    all_low_to_high: bool,
    all_high_to_low: bool,
    max_corridor_lbl_rank: f64,
    gap_low: f64,
    gap_high: f64,
    safe_low: f64,
    safe_high: f64,
}

fn bus_hits_group_border(
    scene: &RoutingScene,
    coord: f64,
    lo_cross: f64,
    hi_cross: f64,
    is_vertical: bool,
) -> Option<f64> {
    for gb in scene.group_boxes.values() {
        if is_vertical {
            if hi_cross >= gb.x - 4.0 && lo_cross <= gb.right() + 4.0 {
                if (coord - gb.y).abs() < 6.0 {
                    return Some(gb.y);
                }
                if (coord - gb.bottom()).abs() < 6.0 {
                    return Some(gb.bottom());
                }
            }
        } else if hi_cross >= gb.y - 4.0 && lo_cross <= gb.bottom() + 4.0 {
            if (coord - gb.x).abs() < 6.0 {
                return Some(gb.x);
            }
            if (coord - gb.right()).abs() < 6.0 {
                return Some(gb.right());
            }
        }
    }
    None
}

/// R1 — 1D Interval-Graph Shared Bus & Monotone River Routing:
/// Groups direct opposite-face edges by inter-layer corridor, derives one shared gap baseline
/// `bus_coord` clamped for marker stub + corner clearance, and only assigns distinct parallel
/// tracks (`±8px`) when cross-axis intervals actually overlap (with `6px` margin), using
/// monotone river ordering so outer fan-out branches turn closer to the source face and NEVER
/// cross inner stems!
pub(super) fn assign_corridor_buses(
    scene: &RoutingScene,
    plan: &EdgePlan,
    endpoints: &ForwardEndpoints,
    edge_stubs: &[(f64, f64)],
) -> BTreeMap<usize, f64> {
    let mut fanout_labeled_counts: BTreeMap<(String, Face), usize> = BTreeMap::new();
    for (ei, e) in plan.edges.iter().enumerate() {
        if plan.kinds[ei] == EdgeKind::Forward
            && e.waypoints.is_empty()
            && e.label_width > 0.0
            && e.label_height > 0.0
            && plan.exit_face[ei] == plan.entry_face[ei].opposite()
        {
            *fanout_labeled_counts
                .entry((e.source.clone(), plan.exit_face[ei]))
                .or_insert(0) += 1;
        }
    }

    let all_title_rects: Vec<Rect> = scene
        .group_boxes
        .keys()
        .filter_map(|gid| scene.group_title_rect(gid))
        .collect();

    let corridors = collect_corridors(scene, plan, endpoints, edge_stubs);
    let mut bus_map: BTreeMap<usize, f64> = BTreeMap::new();
    let corner_r = scene.options.corner_radius;

    for items in corridors.values() {
        let m = items.len();
        if m == 0 {
            continue;
        }

        let gap_low = items
            .iter()
            .map(|it| it.low_rank)
            .fold(f64::NEG_INFINITY, f64::max);
        let gap_high = items
            .iter()
            .map(|it| it.high_rank)
            .fold(f64::INFINITY, f64::min);

        // Defensive fallback if edges don't share a positive open rank gap.
        if gap_low >= gap_high - 2.0 {
            for it in items {
                bus_map.insert(it.edge_idx, fallback_bus_coord(it, corner_r));
            }
            continue;
        }

        let max_low_stub = items.iter().map(|it| it.low_stub).fold(0.0_f64, f64::max);
        let max_high_stub = items.iter().map(|it| it.high_stub).fold(0.0_f64, f64::max);

        let safe_low = gap_low + max_low_stub + corner_r;
        let safe_high = gap_high - max_high_stub - corner_r;
        let mut bus_coord = if safe_low <= safe_high {
            (safe_low + safe_high) * 0.5
        } else {
            let denom = (max_low_stub + max_high_stub + 2.0 * corner_r).max(1.0);
            gap_low + (gap_high - gap_low) * ((max_low_stub + corner_r) / denom)
        };

        if m == 1 {
            let adjusted = adjust_single_cross_group_bus(
                scene,
                plan,
                endpoints,
                &items[0],
                bus_coord,
                &all_title_rects,
            );
            bus_map.insert(items[0].edge_idx, adjusted);
            continue;
        }

        let (conflicts, prec) = build_corridor_conflict_and_precedence(items);

        // Detect `1 -> k` (`k >= 3`) labeled fan-out corridors so monotone river buses hug the
        // source face, leaving a wide unified Swiss-grid runway on the target drop legs!
        let is_labeled_fanout = {
            let first_ei = items[0].edge_idx;
            let src_id = &plan.edges[first_ei].source;
            let src_f = plan.exit_face[first_ei];
            fanout_labeled_counts
                .get(&(src_id.clone(), src_f))
                .copied()
                .unwrap_or(0)
                >= 3
                && items.iter().all(|it| {
                    let e = &plan.edges[it.edge_idx];
                    e.source == *src_id
                        && plan.exit_face[it.edge_idx] == src_f
                        && e.label_width > 0.0
                        && e.label_height > 0.0
                })
        };
        let all_low_to_high = items.iter().all(|it| {
            let s = endpoints.start[it.edge_idx];
            let e = endpoints.end[it.edge_idx];
            if it.is_vertical { s.y < e.y } else { s.x < e.x }
        });
        let all_high_to_low = items.iter().all(|it| {
            let s = endpoints.start[it.edge_idx];
            let e = endpoints.end[it.edge_idx];
            if it.is_vertical { s.y > e.y } else { s.x > e.x }
        });
        let max_corridor_lbl_rank = items
            .iter()
            .map(|it| {
                let e = &plan.edges[it.edge_idx];
                if it.is_vertical {
                    e.label_height
                } else {
                    e.label_width
                }
            })
            .fold(0.0_f64, f64::max);

        let solve_ctx = CorridorSolveCtx {
            edges: plan.edges,
            items,
            conflicts: &conflicts,
            prec: &prec,
            is_labeled_fanout,
            all_low_to_high,
            all_high_to_low,
            max_corridor_lbl_rank,
            gap_low,
            gap_high,
            safe_low,
            safe_high,
        };

        // Partition into connected conflict components so disjoint opposite-side branches
        // (e.g., left fan-out vs right fan-out) NEVER shift off the shared `bus_coord`!
        let mut solved_comps: Vec<SolvedComp> = Vec::new();
        let mut visited = vec![false; m];
        for start_i in 0..m {
            if visited[start_i] {
                continue;
            }
            let mut comp = Vec::new();
            let mut stack = vec![start_i];
            visited[start_i] = true;
            while let Some(u) = stack.pop() {
                comp.push(u);
                for v in 0..m {
                    if conflicts[u][v] && !visited[v] {
                        visited[v] = true;
                        stack.push(v);
                    }
                }
            }
            solved_comps.push(solve_conflict_component(&solve_ctx, &comp));
        }

        if is_labeled_fanout && safe_low <= safe_high {
            let max_comp_span = solved_comps
                .iter()
                .map(|sc| ((sc.num_tracks.saturating_sub(1)) as f64) * sc.step)
                .fold(0.0_f64, f64::max);
            if all_low_to_high {
                bus_coord = (safe_low + max_comp_span * 0.5).min(bus_coord);
            } else if all_high_to_low {
                bus_coord = (safe_high - max_comp_span * 0.5).max(bus_coord);
            }
        }

        let min_bound = gap_low + 4.0;
        let max_bound = gap_high - 4.0;
        for sc in solved_comps {
            for (u, t) in sc.tracks {
                let offset = (t as f64 - (sc.num_tracks as f64 - 1.0) * 0.5) * sc.step;
                let y = (bus_coord + offset).clamp(min_bound, max_bound);
                bus_map.insert(items[u].edge_idx, y);
            }
        }
    }

    bus_map
}

fn collect_corridors(
    scene: &RoutingScene,
    plan: &EdgePlan,
    endpoints: &ForwardEndpoints,
    edge_stubs: &[(f64, f64)],
) -> BTreeMap<CorridorKey, Vec<CorridorEdgeItem>> {
    let mut corridors: BTreeMap<CorridorKey, Vec<CorridorEdgeItem>> = BTreeMap::new();

    for (ei, e) in plan.edges.iter().enumerate() {
        if plan.kinds[ei] != EdgeKind::Forward || !e.waypoints.is_empty() {
            continue;
        }
        let vertical_faces = plan.exit_face[ei].is_vertical() && plan.entry_face[ei].is_vertical();
        let horizontal_faces =
            plan.exit_face[ei].is_horizontal() && plan.entry_face[ei].is_horizontal();
        if !vertical_faces && !horizontal_faces {
            continue;
        }
        let Some(src) = scene.node_map.get(&e.source) else {
            continue;
        };
        let Some(dst) = scene.node_map.get(&e.target) else {
            continue;
        };

        let start = endpoints.start[ei];
        let end = endpoints.end[ei];
        let (start_rank, end_rank, start_cross, end_cross) = if vertical_faces {
            (start.y, end.y, start.x, end.x)
        } else {
            (start.x, end.x, start.y, end.y)
        };

        // Straight edges drop directly with 2 points — no horizontal/vertical bus needed.
        if (start_cross - end_cross).abs() < 0.75 {
            continue;
        }

        let (src_stub, dst_stub) = edge_stubs
            .get(ei)
            .copied()
            .unwrap_or((scene.options.src_stub, scene.options.dst_stub));

        let (mut low_rank, mut high_rank, low_stub, high_stub, low_cross, high_cross) =
            if start_rank <= end_rank {
                (
                    start_rank,
                    end_rank,
                    src_stub,
                    dst_stub,
                    start_cross,
                    end_cross,
                )
            } else {
                (
                    end_rank,
                    start_rank,
                    dst_stub,
                    src_stub,
                    end_cross,
                    start_cross,
                )
            };
        let orig_low_rank = low_rank;
        let orig_high_rank = high_rank;

        let src_grp = scene.enclosing_group(&e.source);
        let dst_grp = scene.enclosing_group(&e.target);
        let is_cross_group = src_grp != dst_grp;
        let key = if !is_cross_group
            && src.component == dst.component
            && src.layer.abs_diff(dst.layer) == 1
        {
            CorridorKey::Shared {
                enclosing_group: src_grp.map(str::to_string),
                component: src.component,
                is_vertical: vertical_faces,
                min_layer: src.layer.min(dst.layer),
                max_layer: src.layer.max(dst.layer),
            }
        } else {
            // For edges crossing nested subgraph boundaries (e.g. `Ext -> In1` entering `VPC`
            // inside `Cloud`), clamp the bus span outside the OUTERMOST unshared ancestor border
            // when a clean open gap exists so the bus never rides on the outer subgraph border!
            if is_cross_group {
                let low_id = if start_rank <= end_rank {
                    &e.source
                } else {
                    &e.target
                };
                let high_id = if start_rank <= end_rank {
                    &e.target
                } else {
                    &e.source
                };
                if let Some(gid) = scene.outermost_unshared_group(low_id, high_id)
                    && let Some(gb) = scene.group_boxes.get(gid)
                {
                    let border = if vertical_faces {
                        gb.bottom()
                    } else {
                        gb.right()
                    };
                    if border > low_rank && border + 16.0 < high_rank {
                        low_rank = border;
                    }
                }
                if let Some(gid) = scene.outermost_unshared_group(high_id, low_id)
                    && let Some(gb) = scene.group_boxes.get(gid)
                {
                    let border = if vertical_faces { gb.y } else { gb.x };
                    if border < high_rank && low_rank + 16.0 < border {
                        high_rank = border;
                    }
                }
            }
            CorridorKey::Single(ei)
        };

        let lo_cross = start_cross.min(end_cross);
        let hi_cross = start_cross.max(end_cross);
        corridors.entry(key).or_default().push(CorridorEdgeItem {
            edge_idx: ei,
            low_rank,
            high_rank,
            orig_low_rank,
            orig_high_rank,
            low_stub,
            high_stub,
            lo_cross,
            hi_cross,
            low_cross,
            high_cross,
            span_len: hi_cross - lo_cross,
            is_vertical: vertical_faces,
            is_cross_group,
        });
    }

    corridors
}

fn fallback_bus_coord(it: &CorridorEdgeItem, corner_r: f64) -> f64 {
    let s_lo = it.low_rank + it.low_stub + corner_r;
    let s_hi = it.high_rank - it.high_stub - corner_r;
    if s_lo <= s_hi {
        (s_lo + s_hi) * 0.5
    } else {
        let denom = (it.low_stub + it.high_stub + 2.0 * corner_r).max(1.0);
        it.low_rank + (it.high_rank - it.low_rank) * ((it.low_stub + corner_r) / denom)
    }
}

fn adjust_single_cross_group_bus(
    scene: &RoutingScene,
    plan: &EdgePlan,
    endpoints: &ForwardEndpoints,
    it: &CorridorEdgeItem,
    mut bus_coord: f64,
    all_title_rects: &[Rect],
) -> f64 {
    let ei = it.edge_idx;
    let e = &plan.edges[ei];
    let start = endpoints.start[ei];
    let end = endpoints.end[ei];

    // P0-3 Title-text avoidance for cross-subgraph vertical Forward edges:
    // If the vertical drop at `x = end.x` intersects any target unshared ancestor group's
    // title rect, check whether dropping vertically at `x = start.x` down to
    // `inner_y = inner_group.y + GROUP_HEADER_HEIGHT + 14.0` clears ALL title rects and
    // pierces zero obstacles (with `inner_y < end.y - 16.0`)!
    if it.is_cross_group && it.is_vertical && start.y < end.y {
        let src_anc = scene.node_ancestors.get(&e.source);
        let target_unshared: Vec<&str> = scene
            .node_ancestors
            .get(&e.target)
            .map(|anc| {
                anc.iter()
                    .filter(|gid| {
                        gid.as_str() != e.source.as_str()
                            && !src_anc.is_some_and(|sa| sa.iter().any(|s| s == *gid))
                    })
                    .map(String::as_str)
                    .collect()
            })
            .unwrap_or_default();

        let target_title_rects: Vec<Rect> = target_unshared
            .iter()
            .filter_map(|gid| scene.group_title_rect(gid))
            .collect();

        let drop_hits_any = |x: f64, y0: f64, y1: f64, rects: &[Rect]| -> bool {
            if y1 <= y0 + 1e-3 {
                return false;
            }
            let a = Point::new(x, y0);
            let b = Point::new(x, y1);
            rects
                .iter()
                .any(|r| segment_rect_overlap_len(a, b, r) > 0.0)
        };

        if !target_title_rects.is_empty()
            && drop_hits_any(end.x, bus_coord, end.y, &target_title_rects)
        {
            for gid in &target_unshared {
                let Some(gb) = scene.group_boxes.get(*gid) else {
                    continue;
                };
                let inner_y = gb.y + GROUP_HEADER_HEIGHT + 14.0;
                if inner_y <= start.y + 16.0 || inner_y >= end.y - 16.0 {
                    continue;
                }
                if drop_hits_any(start.x, start.y, inner_y, all_title_rects)
                    || drop_hits_any(end.x, inner_y, end.y, all_title_rects)
                {
                    continue;
                }
                if bus_hits_group_border(scene, inner_y, it.lo_cross, it.hi_cross, true).is_some() {
                    continue;
                }
                let cand_pts = [
                    start,
                    Point::new(start.x, inner_y),
                    Point::new(end.x, inner_y),
                    end,
                ];
                if !scene.polyline_pierces_any_obstacle(&cand_pts, &e.source, &e.target) {
                    bus_coord = inner_y;
                    break;
                }
            }
        }
    }

    // Guarantee no single-edge cross-subgraph `bus_coord` ever lands within ±6px of any
    // group's top/bottom/left/right border line!
    if it.is_cross_group
        && let Some(border) =
            bus_hits_group_border(scene, bus_coord, it.lo_cross, it.hi_cross, it.is_vertical)
    {
        let cands = [
            border - 8.0,
            border + 8.0,
            border - 12.0,
            border + 12.0,
            border + GROUP_HEADER_HEIGHT + 8.0,
        ];
        let mut best_c: Option<(f64, f64)> = None;
        for cand in cands {
            if cand <= it.orig_low_rank + 6.0 || cand >= it.orig_high_rank - 6.0 {
                continue;
            }
            if bus_hits_group_border(scene, cand, it.lo_cross, it.hi_cross, it.is_vertical)
                .is_some()
            {
                continue;
            }
            let cand_pts = if it.is_vertical {
                [
                    start,
                    Point::new(start.x, cand),
                    Point::new(end.x, cand),
                    end,
                ]
            } else {
                [
                    start,
                    Point::new(cand, start.y),
                    Point::new(cand, end.y),
                    end,
                ]
            };
            if scene.polyline_pierces_any_obstacle(&cand_pts, &e.source, &e.target) {
                continue;
            }
            let dist = (cand - bus_coord).abs();
            if best_c.is_none_or(|(_, bd)| dist < bd) {
                best_c = Some((cand, dist));
            }
        }
        if let Some((nudged, _)) = best_c {
            bus_coord = nudged;
        }
    }

    bus_coord
}

fn can_reach(graph: &[Vec<bool>], start: usize, target: usize) -> bool {
    let mut seen = vec![false; graph.len()];
    let mut stack = vec![start];
    seen[start] = true;
    while let Some(cur) = stack.pop() {
        if cur == target {
            return true;
        }
        for (nxt, &has_edge) in graph[cur].iter().enumerate() {
            if has_edge && !seen[nxt] {
                seen[nxt] = true;
                stack.push(nxt);
            }
        }
    }
    false
}

/// Build 1D interval-overlap conflict graph + stem-overlap & Monotone River precedence DAG.
fn build_corridor_conflict_and_precedence(
    items: &[CorridorEdgeItem],
) -> (Vec<Vec<bool>>, Vec<Vec<bool>>) {
    const INTERVAL_MARGIN: f64 = 6.0;
    const STEM_WELD_DIST: f64 = 5.95;

    let m = items.len();
    let mut conflicts = vec![vec![false; m]; m];
    let mut prec = vec![vec![false; m]; m]; // prec[a][b] => bus[a] < bus[b] (closer to gap_low)

    for a in 0..m {
        for b in (a + 1)..m {
            let overlaps = items[a].lo_cross < items[b].hi_cross + INTERVAL_MARGIN
                && items[b].lo_cross < items[a].hi_cross + INTERVAL_MARGIN;
            if overlaps {
                conflicts[a][b] = true;
                conflicts[b][a] = true;
            }
        }
    }

    // Rule A (Pass 1a — one-sided stem-overlap precedence):
    // If `a`'s low-rank exit stem lands at nearly the exact same cross-coord as `b`'s high-rank
    // entry stem (`|low_cross_a - high_cross_b| < 6.0`), `a` MUST turn before `b` (`bus_a < bus_b`)
    // so `[low_rank..bus_a]` and `[bus_b..high_rank]` leave an open gap instead of welding!
    // Process one-sided welds before symmetric X-swaps so they are never blocked by tie-breaks.
    for a in 0..m {
        for b in 0..m {
            if a == b || !conflicts[a][b] {
                continue;
            }
            let a_weld_b = (items[a].low_cross - items[b].high_cross).abs() < STEM_WELD_DIST;
            let b_weld_a = (items[b].low_cross - items[a].high_cross).abs() < STEM_WELD_DIST;
            if a_weld_b && !b_weld_a && !prec[a][b] && !can_reach(&prec, b, a) {
                prec[a][b] = true;
            }
        }
    }

    // Rule A (Pass 1b — symmetric two-sided X-swap precedence):
    // Orient one direction without creating a cycle; the opposite stem pair is separated by
    // post-bus `declump_corridor_stems`.
    for a in 0..m {
        for b in (a + 1)..m {
            if !conflicts[a][b] {
                continue;
            }
            let a_weld_b = (items[a].low_cross - items[b].high_cross).abs() < STEM_WELD_DIST;
            let b_weld_a = (items[b].low_cross - items[a].high_cross).abs() < STEM_WELD_DIST;
            if a_weld_b && b_weld_a {
                if !prec[a][b] && !can_reach(&prec, b, a) {
                    prec[a][b] = true;
                } else if !prec[b][a] && !can_reach(&prec, a, b) {
                    prec[b][a] = true;
                }
            }
        }
    }

    // Pass 2 — General Monotone River Routing constraints (strictly cycle-free and never
    // overriding Rule A stem-weld avoidance, and ONLY between 1D-conflicting items!).
    for a in 0..m {
        for b in (a + 1)..m {
            if !conflicts[a][b] {
                continue;
            }

            // - If `a`'s low-side stem sits inside `b`'s cross span, `a` MUST turn before `b` (`a < b`).
            // - If `b`'s high-side stem sits inside `a`'s cross span, `a` MUST turn before `b` (`a < b`).
            let a_before_b = (items[b].lo_cross + 0.5 < items[a].low_cross
                && items[a].low_cross < items[b].hi_cross - 0.5)
                || (items[a].lo_cross + 0.5 < items[b].high_cross
                    && items[b].high_cross < items[a].hi_cross - 0.5);
            let b_before_a = (items[a].lo_cross + 0.5 < items[b].low_cross
                && items[b].low_cross < items[a].hi_cross - 0.5)
                || (items[b].lo_cross + 0.5 < items[a].high_cross
                    && items[a].high_cross < items[b].hi_cross - 0.5);

            if a_before_b && !b_before_a && !prec[a][b] && !can_reach(&prec, b, a) {
                prec[a][b] = true;
            } else if b_before_a && !a_before_b && !prec[b][a] && !can_reach(&prec, a, b) {
                prec[b][a] = true;
            }
        }
    }

    (conflicts, prec)
}

fn solve_conflict_component(ctx: &CorridorSolveCtx, comp: &[usize]) -> SolvedComp {
    const TRACK_STEP: f64 = 8.0;
    const LABELED_TRACK_STEP: f64 = 14.0;

    if comp.len() == 1 {
        let mut tracks = BTreeMap::new();
        tracks.insert(comp[0], 0);
        return SolvedComp {
            tracks,
            num_tracks: 1,
            step: 0.0,
        };
    }

    // Deterministic Kahn-like ordering respecting `prec` (outer branches first on ties).
    let mut remaining: Vec<usize> = comp.to_vec();
    let mut ordered: Vec<usize> = Vec::with_capacity(comp.len());
    while !remaining.is_empty() {
        let mut best_pos = 0usize;
        let mut best_key = (usize::MAX, f64::INFINITY, usize::MAX);
        for (pos, &u) in remaining.iter().enumerate() {
            let in_deg = remaining.iter().filter(|&&p| ctx.prec[p][u]).count();
            let key = (in_deg, -ctx.items[u].span_len, ctx.items[u].edge_idx);
            if key.0 < best_key.0
                || (key.0 == best_key.0
                    && (key.1 < best_key.1 - 1e-6
                        || ((key.1 - best_key.1).abs() <= 1e-6 && key.2 < best_key.2)))
            {
                best_key = key;
                best_pos = pos;
            }
        }
        let chosen = remaining.remove(best_pos);
        ordered.push(chosen);
    }

    // Assign monotone non-colliding integer tracks.
    let mut track: BTreeMap<usize, usize> = BTreeMap::new();
    let mut max_track = 0usize;
    for &u in &ordered {
        let mut min_t = 0usize;
        for (&p, &pt) in &track {
            if ctx.prec[p][u] {
                min_t = min_t.max(pt + 1);
            }
        }
        let mut t = min_t;
        while track.iter().any(|(&q, &qt)| ctx.conflicts[u][q] && qt == t) {
            t += 1;
        }
        track.insert(u, t);
        max_track = max_track.max(t);
    }

    // Bump parallel channel spacing from 8px to 14px whenever two overlapping corridor
    // edges BOTH carry labels (e.g. `报错` / `重跑` bidirectional 2-cycles)!
    let has_labeled_conflict = comp.iter().any(|&a| {
        ctx.edges[ctx.items[a].edge_idx].label_width > 0.0
            && comp.iter().any(|&b| {
                a < b && ctx.conflicts[a][b] && ctx.edges[ctx.items[b].edge_idx].label_width > 0.0
            })
    });
    let mut desired_step = if has_labeled_conflict {
        LABELED_TRACK_STEP
    } else {
        TRACK_STEP
    };

    let num_tracks = max_track + 1;
    let step = if num_tracks <= 1 {
        0.0
    } else {
        let gaps = (num_tracks - 1) as f64;
        if ctx.is_labeled_fanout && (ctx.all_low_to_high || ctx.all_high_to_low) {
            let runway_budget = if ctx.all_low_to_high {
                (ctx.gap_high - ctx.safe_low) - (ctx.max_corridor_lbl_rank + 24.0)
            } else {
                (ctx.safe_high - ctx.gap_low) - (ctx.max_corridor_lbl_rank + 24.0)
            };
            if runway_budget >= gaps * 4.0 {
                desired_step = desired_step.min(runway_budget / gaps);
            }
        }
        let safe_avail = (ctx.safe_high - ctx.safe_low).max(0.0);
        if safe_avail >= gaps * 4.0 {
            desired_step.min(safe_avail / gaps)
        } else {
            let raw_avail = (ctx.gap_high - ctx.gap_low - 12.0).max(0.0);
            desired_step.min(raw_avail / gaps).max(2.0)
        }
    };

    SolvedComp {
        tracks: track,
        num_tracks,
        step,
    }
}

pub(super) fn route_direct_with_bus(
    start: Point,
    end: Point,
    exit_f: Face,
    entry_f: Face,
    bus_coord: Option<f64>,
) -> Vec<Point> {
    let vertical_faces = exit_f.is_vertical() && entry_f.is_vertical();
    let horizontal_faces = exit_f.is_horizontal() && entry_f.is_horizontal();

    if vertical_faces {
        if (start.x - end.x).abs() < 0.75 {
            return vec![start, Point::new(start.x, end.y)];
        }
        let mid_y = bus_coord.unwrap_or((start.y + end.y) * 0.5);
        vec![
            start,
            Point::new(start.x, mid_y),
            Point::new(end.x, mid_y),
            end,
        ]
    } else if horizontal_faces {
        if (start.y - end.y).abs() < 0.75 {
            return vec![start, Point::new(end.x, start.y)];
        }
        let mid_x = bus_coord.unwrap_or((start.x + end.x) * 0.5);
        vec![
            start,
            Point::new(mid_x, start.y),
            Point::new(mid_x, end.y),
            end,
        ]
    } else if exit_f.is_horizontal() {
        vec![start, Point::new(end.x, start.y), end]
    } else {
        vec![start, Point::new(start.x, end.y), end]
    }
}

// ============================================================================
// Corridor Stem De-Clumping (Rule B)
// ============================================================================

const STEM_OVERLAP_MIN: f64 = 1.0;
const CLUMP_DIST: f64 = 5.95;
const MIN_DECLUMP_CLEAR: f64 = 5.5;
const IDEAL_DECLUMP_CLEAR: f64 = 6.0;
const MIN_DECLUMP_SIBLING_SEP: f64 = 9.0;
const MIN_SAME_BUS_GAP: f64 = 5.0;
const DECLUMP_FACE_INSET: f64 = 8.0;
const STD_FACE_INSET: f64 = 10.0;

#[derive(Clone, Copy)]
struct StemRef {
    edge_idx: usize,
    is_start: bool,
    movable: bool,
    cross: f64,
    r0: f64,
    r1: f64,
}

#[derive(Clone, Copy)]
struct CandidateMove {
    score: (usize, usize, usize, usize, i64),
    updates: [(usize, bool, f64); 2],
    count: usize,
    tight_result: bool,
}

struct StemMeta {
    stem: StemRef,
    safe: Option<(f64, f64)>,
    std_range: Option<(f64, f64)>,
    siblings: Vec<f64>,
    fixed_siblings: Vec<f64>,
    orig_span: f64,
    base_pts: Vec<Point>,
    base_third: usize,
}

struct CorridorDeclumpCtx<'a> {
    scene: &'a RoutingScene<'a>,
    plan: &'a EdgePlan<'a>,
    corridor_bus: &'a BTreeMap<usize, f64>,
    endpoints: &'a ForwardEndpoints,
    e_list: &'a [usize],
    stems: &'a [StemRef],
    is_vert: bool,
}

struct PairDeclumpCtx {
    idx_a: usize,
    idx_b: usize,
    meta_a: StemMeta,
    meta_b: StemMeta,
    same_face: bool,
    dist: f64,
}

fn get_cross(p: Point, is_vert: bool) -> f64 {
    if is_vert { p.x } else { p.y }
}

fn set_cross(mut p: Point, c: f64, is_vert: bool) -> Point {
    if is_vert {
        p.x = c;
    } else {
        p.y = c;
    }
    p
}

fn order_and_sep_ok(others: &[f64], old_c: f64, new_c: f64) -> bool {
    for &c in others {
        if c < old_c - 1e-4 && c > new_c - MIN_DECLUMP_SIBLING_SEP + 1e-4 {
            return false;
        }
        if c > old_c + 1e-4 && c < new_c + MIN_DECLUMP_SIBLING_SEP - 1e-4 {
            return false;
        }
        if (c - new_c).abs() < MIN_DECLUMP_SIBLING_SEP - 1e-4 {
            return false;
        }
    }
    true
}

fn count_poly_crossings(p1: &[Point], p2: &[Point]) -> usize {
    let mut c = 0usize;
    for s1 in p1.windows(2) {
        for s2 in p2.windows(2) {
            if segments_properly_cross(s1[0], s1[1], s2[0], s2[1]) {
                c += 1;
            }
        }
    }
    c
}

/// Corridor stem de-clumping pass (Rule B):
/// Whenever two distinct direct Forward edges in the same adjacent-layer corridor have parallel
/// stems (`start -> bus`, `bus -> end`, or full straight segment) whose rank-axis intervals
/// overlap by `> 1.0px` AND `|cross_a - cross_b| < 6.0px` (including symmetric X-swap `0.00px`
/// welds and `~1px` fuzzy bars), apply a symmetric opposite nudge (`±3.5..4.5px`) or single-port
/// nudge (`<= 5.5px`) inside safe flat-face ranges (`±8px` corner inset), preserving strict port
/// ordering, `>= 9px` sibling port clearance, `>= 5.5px` stem separation, `>= 5px` same-bus
/// cross-axis clearance, and zero obstacle piercings.
pub(super) fn declump_corridor_stems(
    scene: &RoutingScene,
    plan: &EdgePlan,
    port_state: &UnifiedPortState,
    corridor_bus: &BTreeMap<usize, f64>,
    endpoints: &mut ForwardEndpoints,
) {
    let mut bundle_edges: BTreeSet<usize> = BTreeSet::new();
    for b in &port_state.parallel_bundles {
        for &ei in &b.edges {
            bundle_edges.insert(ei);
        }
    }

    type SharedCorridorId = (Option<String>, usize, bool, usize, usize);
    let mut corridor_edges: BTreeMap<SharedCorridorId, Vec<usize>> = BTreeMap::new();

    for (ei, e) in plan.edges.iter().enumerate() {
        if plan.kinds[ei] != EdgeKind::Forward
            || !e.waypoints.is_empty()
            || plan.exit_face[ei] != plan.entry_face[ei].opposite()
        {
            continue;
        }
        let (Some(src), Some(dst)) = (scene.node_map.get(&e.source), scene.node_map.get(&e.target))
        else {
            continue;
        };
        let src_grp = scene.enclosing_group(&e.source);
        let dst_grp = scene.enclosing_group(&e.target);
        if src_grp != dst_grp
            || src.component != dst.component
            || src.layer.abs_diff(dst.layer) != 1
        {
            continue;
        }
        let key = (
            src_grp.map(str::to_string),
            src.component,
            plan.exit_face[ei].is_vertical(),
            src.layer.min(dst.layer),
            src.layer.max(dst.layer),
        );
        corridor_edges.entry(key).or_default().push(ei);
    }

    for ((_, _, is_vert, _, _), e_list) in corridor_edges {
        if e_list.len() < 2 {
            continue;
        }

        let max_passes = (e_list.len() * 2).clamp(8, 32);
        let mut tightly_resolved: BTreeSet<(usize, bool, usize, bool)> = BTreeSet::new();

        for _pass in 0..max_passes {
            let stems =
                build_corridor_stems(&e_list, endpoints, corridor_bus, &bundle_edges, is_vert);
            let ctx = CorridorDeclumpCtx {
                scene,
                plan,
                corridor_bus,
                endpoints,
                e_list: &e_list,
                stems: &stems,
                is_vert,
            };

            let mut chosen_move: Option<((usize, bool, usize, bool), CandidateMove)> = None;

            // Scan ALL clumped pairs in this pass; NEVER abort the loop if an earlier pair is unmovable!
            'scan_pairs: for i in 0..stems.len() {
                for j in (i + 1)..stems.len() {
                    let sa = stems[i];
                    let sb = stems[j];
                    if sa.edge_idx == sb.edge_idx {
                        continue;
                    }
                    let overlap = sa.r1.min(sb.r1) - sa.r0.max(sb.r0);
                    let dist = (sa.cross - sb.cross).abs();
                    if overlap <= STEM_OVERLAP_MIN || dist >= CLUMP_DIST {
                        continue;
                    }
                    let pair_key = (sa.edge_idx, sa.is_start, sb.edge_idx, sb.is_start);
                    if dist >= MIN_DECLUMP_CLEAR - 1e-4 && tightly_resolved.contains(&pair_key) {
                        continue;
                    }
                    if !sa.movable && !sb.movable {
                        continue;
                    }

                    let pair_ctx = build_pair_declump_ctx(&ctx, port_state, i, j, dist);
                    if let Some(best) = find_best_declump_move(&ctx, &pair_ctx) {
                        chosen_move = Some((pair_key, best));
                        break 'scan_pairs;
                    }
                }
            }

            let Some((pair_key, chosen)) = chosen_move else {
                break;
            };
            for &(ei, is_start, new_c) in &chosen.updates[..chosen.count] {
                if is_start {
                    endpoints.start[ei] = set_cross(endpoints.start[ei], new_c, is_vert);
                } else {
                    endpoints.end[ei] = set_cross(endpoints.end[ei], new_c, is_vert);
                }
            }
            if chosen.tight_result {
                tightly_resolved.insert(pair_key);
            }
        }
    }
}

fn build_corridor_stems(
    e_list: &[usize],
    endpoints: &ForwardEndpoints,
    corridor_bus: &BTreeMap<usize, f64>,
    bundle_edges: &BTreeSet<usize>,
    is_vert: bool,
) -> Vec<StemRef> {
    let mut stems = Vec::with_capacity(e_list.len() * 2);
    for &ei in e_list {
        let s = endpoints.start[ei];
        let e = endpoints.end[ei];
        let (sr, er, sc, ec) = if is_vert {
            (s.y, e.y, s.x, e.x)
        } else {
            (s.x, e.x, s.y, e.y)
        };
        if (sc - ec).abs() >= 0.75 {
            let bus = corridor_bus.get(&ei).copied().unwrap_or((sr + er) * 0.5);
            let movable = !bundle_edges.contains(&ei);
            stems.push(StemRef {
                edge_idx: ei,
                is_start: true,
                movable,
                cross: sc,
                r0: sr.min(bus),
                r1: sr.max(bus),
            });
            stems.push(StemRef {
                edge_idx: ei,
                is_start: false,
                movable,
                cross: ec,
                r0: er.min(bus),
                r1: er.max(bus),
            });
        } else {
            stems.push(StemRef {
                edge_idx: ei,
                is_start: true,
                movable: false,
                cross: sc,
                r0: sr.min(er),
                r1: sr.max(er),
            });
        }
    }
    stems
}

fn corridor_edge_poly(ctx: &CorridorDeclumpCtx, ei: usize, start: Point, end: Point) -> Vec<Point> {
    route_direct_with_bus(
        start,
        end,
        ctx.plan.exit_face[ei],
        ctx.plan.entry_face[ei],
        ctx.corridor_bus.get(&ei).copied(),
    )
}

fn build_pair_declump_ctx(
    ctx: &CorridorDeclumpCtx,
    port_state: &UnifiedPortState,
    idx_a: usize,
    idx_b: usize,
    dist: f64,
) -> PairDeclumpCtx {
    let sa = ctx.stems[idx_a];
    let sb = ctx.stems[idx_b];
    let ei_a = sa.edge_idx;
    let ei_b = sb.edge_idx;

    // Precompute base third-party crossings for both edges.
    let base_pts_a = corridor_edge_poly(
        ctx,
        ei_a,
        ctx.endpoints.start[ei_a],
        ctx.endpoints.end[ei_a],
    );
    let base_pts_b = corridor_edge_poly(
        ctx,
        ei_b,
        ctx.endpoints.start[ei_b],
        ctx.endpoints.end[ei_b],
    );
    let mut base_third_a = 0usize;
    let mut base_third_b = 0usize;
    for &oj in ctx.e_list {
        if oj == ei_a || oj == ei_b {
            continue;
        }
        let opts = corridor_edge_poly(ctx, oj, ctx.endpoints.start[oj], ctx.endpoints.end[oj]);
        base_third_a += count_poly_crossings(&base_pts_a, &opts);
        base_third_b += count_poly_crossings(&base_pts_b, &opts);
    }

    let stem_node_face = |stem: StemRef| -> (&str, Face) {
        if stem.is_start {
            (
                &ctx.plan.edges[stem.edge_idx].source,
                ctx.plan.exit_face[stem.edge_idx],
            )
        } else {
            (
                &ctx.plan.edges[stem.edge_idx].target,
                ctx.plan.entry_face[stem.edge_idx],
            )
        }
    };
    let (node_id_a, face_a) = stem_node_face(sa);
    let (node_id_b, face_b) = stem_node_face(sb);
    let same_face = node_id_a == node_id_b && face_a == face_b;

    let build_meta = |stem: StemRef,
                      node_id: &str,
                      face: Face,
                      partner_cross: f64,
                      base_pts: Vec<Point>,
                      base_third: usize|
     -> StemMeta {
        let safe = ctx
            .scene
            .node_map
            .get(node_id)
            .and_then(|n| flat_face_safe_range_with_inset(n, face, DECLUMP_FACE_INSET));
        let std_range = ctx
            .scene
            .node_map
            .get(node_id)
            .and_then(|n| flat_face_safe_range_with_inset(n, face, STD_FACE_INSET));
        let siblings = if stem.movable {
            collect_other_face_ports(
                ctx.scene,
                ctx.plan,
                port_state,
                ctx.endpoints,
                PortQuery {
                    node_id,
                    face,
                    skip_ei: stem.edge_idx,
                    skip_is_out: stem.is_start,
                },
            )
        } else {
            Vec::new()
        };
        // When both stems sit on the same face, exclude the partner's pre-move slot
        // from the fixed sibling list and validate the pair against each other directly.
        let mut fixed_siblings = siblings.clone();
        if same_face
            && let Some(pos) = fixed_siblings
                .iter()
                .position(|&c| (c - partner_cross).abs() < 1e-4)
        {
            fixed_siblings.remove(pos);
        }
        let ei = stem.edge_idx;
        let orig_span = (get_cross(ctx.endpoints.start[ei], ctx.is_vert)
            - get_cross(ctx.endpoints.end[ei], ctx.is_vert))
        .abs();
        StemMeta {
            stem,
            safe,
            std_range,
            siblings,
            fixed_siblings,
            orig_span,
            base_pts,
            base_third,
        }
    };

    let meta_a = build_meta(sa, node_id_a, face_a, sb.cross, base_pts_a, base_third_a);
    let meta_b = build_meta(sb, node_id_b, face_b, sa.cross, base_pts_b, base_third_b);

    PairDeclumpCtx {
        idx_a,
        idx_b,
        meta_a,
        meta_b,
        same_face,
        dist,
    }
}

fn validate_moved_stem(
    meta: &StemMeta,
    new_c: f64,
    same_face_partner_moves: bool,
) -> Option<usize> {
    let (lo, hi) = meta.safe?;
    if new_c < lo || new_c > hi {
        return None;
    }
    let outside_std = usize::from(
        meta.std_range
            .is_some_and(|(slo, shi)| new_c < slo || new_c > shi),
    );
    let sibs = if same_face_partner_moves {
        &meta.fixed_siblings
    } else {
        &meta.siblings
    };
    if !order_and_sep_ok(sibs, meta.stem.cross, new_c) {
        return None;
    }
    Some(outside_std)
}

fn min_clearance_to_other_stems(
    stems: &[StemRef],
    skip_pair: (usize, usize),
    stem: StemRef,
    new_c: f64,
) -> Option<f64> {
    let mut min_clear = f64::INFINITY;
    for (idx, st) in stems.iter().enumerate() {
        if idx == skip_pair.0 || idx == skip_pair.1 || st.edge_idx == stem.edge_idx {
            continue;
        }
        if (stem.r1.min(st.r1) - stem.r0.max(st.r0)) > STEM_OVERLAP_MIN {
            let d = (st.cross - new_c).abs();
            if d < MIN_DECLUMP_CLEAR - 1e-4 {
                return None;
            }
            min_clear = min_clear.min(d);
        }
    }
    Some(min_clear)
}

fn build_shifted_endpoints(
    ctx: &CorridorDeclumpCtx,
    meta: &StemMeta,
    new_c: f64,
    moved: bool,
) -> Option<(Point, Point)> {
    let ei = meta.stem.edge_idx;
    let mut cand_s = ctx.endpoints.start[ei];
    let mut cand_e = ctx.endpoints.end[ei];
    if moved {
        if meta.stem.is_start {
            cand_s = set_cross(cand_s, new_c, ctx.is_vert);
        } else {
            cand_e = set_cross(cand_e, new_c, ctx.is_vert);
        }
        let new_span = (get_cross(cand_s, ctx.is_vert) - get_cross(cand_e, ctx.is_vert)).abs();
        let min_span = if meta.orig_span >= 4.5 { 4.5 } else { 1.0 };
        if new_span < min_span {
            return None;
        }
    }
    Some((cand_s, cand_e))
}

fn check_same_bus_gap(
    ctx: &CorridorDeclumpCtx,
    moved_ei: usize,
    cand_a: (usize, Point, Point),
    cand_b: (usize, Point, Point),
) -> bool {
    let Some(&bus_m) = ctx.corridor_bus.get(&moved_ei) else {
        return true;
    };
    let (ms, me) = if moved_ei == cand_a.0 {
        (cand_a.1, cand_a.2)
    } else {
        (cand_b.1, cand_b.2)
    };
    let sc_m = get_cross(ms, ctx.is_vert);
    let ec_m = get_cross(me, ctx.is_vert);
    if (sc_m - ec_m).abs() < 0.75 {
        return true;
    }
    let lo_m = sc_m.min(ec_m);
    let hi_m = sc_m.max(ec_m);
    for &oj in ctx.e_list {
        if oj == moved_ei {
            continue;
        }
        let Some(&bus_o) = ctx.corridor_bus.get(&oj) else {
            continue;
        };
        if (bus_m - bus_o).abs() >= 2.0 {
            continue;
        }
        let (os, oe) = if oj == cand_a.0 {
            (cand_a.1, cand_a.2)
        } else if oj == cand_b.0 {
            (cand_b.1, cand_b.2)
        } else {
            (ctx.endpoints.start[oj], ctx.endpoints.end[oj])
        };
        let sc_o = get_cross(os, ctx.is_vert);
        let ec_o = get_cross(oe, ctx.is_vert);
        if (sc_o - ec_o).abs() < 0.75 {
            continue;
        }
        let lo_o = sc_o.min(ec_o);
        let hi_o = sc_o.max(ec_o);
        let separated =
            hi_m + MIN_SAME_BUS_GAP - 1e-4 <= lo_o || hi_o + MIN_SAME_BUS_GAP - 1e-4 <= lo_m;
        if !separated {
            return false;
        }
    }
    true
}

fn build_candidate_polyline(
    ctx: &CorridorDeclumpCtx,
    meta: &StemMeta,
    cand_s: Point,
    cand_e: Point,
    moved: bool,
) -> Option<Vec<Point>> {
    if !moved {
        return Some(meta.base_pts.clone());
    }
    let ei = meta.stem.edge_idx;
    let pts = corridor_edge_poly(ctx, ei, cand_s, cand_e);
    if ctx.scene.polyline_pierces_any_obstacle(
        &pts,
        &ctx.plan.edges[ei].source,
        &ctx.plan.edges[ei].target,
    ) {
        return None;
    }
    Some(pts)
}

fn evaluate_declump_candidate(
    ctx: &CorridorDeclumpCtx,
    pair: &PairDeclumpCtx,
    delta_a: Option<f64>,
    delta_b: Option<f64>,
) -> Option<CandidateMove> {
    let sa = pair.meta_a.stem;
    let sb = pair.meta_b.stem;
    let ei_a = sa.edge_idx;
    let ei_b = sb.edge_idx;

    let new_ca = delta_a.map_or(sa.cross, |d| sa.cross + d);
    let new_cb = delta_b.map_or(sb.cross, |d| sb.cross + d);
    let new_pair_sep = (new_ca - new_cb).abs();
    if new_pair_sep < MIN_DECLUMP_CLEAR - 1e-4 || new_pair_sep <= pair.dist + 0.5 {
        return None;
    }

    // 1. Validate safe face bounds & sibling ordering/clearance.
    let mut outside_std_count = 0usize;
    if delta_a.is_some() {
        outside_std_count +=
            validate_moved_stem(&pair.meta_a, new_ca, pair.same_face && delta_b.is_some())?;
    }
    if delta_b.is_some() {
        outside_std_count +=
            validate_moved_stem(&pair.meta_b, new_cb, pair.same_face && delta_a.is_some())?;
    }
    if pair.same_face && delta_a.is_some() && delta_b.is_some() {
        if new_pair_sep < MIN_DECLUMP_SIBLING_SEP - 1e-4 {
            return None;
        }
        if (sa.cross - sb.cross).abs() > 1e-4 && (sa.cross - sb.cross) * (new_ca - new_cb) <= 0.0 {
            return None;
        }
    }

    // 2. Check clearance against ALL other stems in this corridor.
    let mut min_clear_all = new_pair_sep;
    let skip_pair = (pair.idx_a, pair.idx_b);
    if delta_a.is_some() {
        min_clear_all = min_clear_all.min(min_clearance_to_other_stems(
            ctx.stems, skip_pair, sa, new_ca,
        )?);
    }
    if delta_b.is_some() {
        min_clear_all = min_clear_all.min(min_clearance_to_other_stems(
            ctx.stems, skip_pair, sb, new_cb,
        )?);
    }

    // 3. Build candidate endpoints and verify non-degeneracy, bus gap, obstacles.
    let (cand_sa, cand_ea) = build_shifted_endpoints(ctx, &pair.meta_a, new_ca, delta_a.is_some())?;
    let (cand_sb, cand_eb) = build_shifted_endpoints(ctx, &pair.meta_b, new_cb, delta_b.is_some())?;

    let cand_a_tuple = (ei_a, cand_sa, cand_ea);
    let cand_b_tuple = (ei_b, cand_sb, cand_eb);
    if delta_a.is_some() && !check_same_bus_gap(ctx, ei_a, cand_a_tuple, cand_b_tuple) {
        return None;
    }
    if delta_b.is_some() && !check_same_bus_gap(ctx, ei_b, cand_a_tuple, cand_b_tuple) {
        return None;
    }

    let cand_pts_a =
        build_candidate_polyline(ctx, &pair.meta_a, cand_sa, cand_ea, delta_a.is_some())?;
    let cand_pts_b =
        build_candidate_polyline(ctx, &pair.meta_b, cand_sb, cand_eb, delta_b.is_some())?;

    // 4. Score candidate: avoid third-party crossings first, prefer fewer pair
    //    crossings, prefer >= 6px clearance & ±10px inset, minimize max shift.
    let mut third_extra = 0usize;
    if delta_a.is_some() || delta_b.is_some() {
        let mut new_third_a = 0usize;
        let mut new_third_b = 0usize;
        for &oj in ctx.e_list {
            if oj == ei_a || oj == ei_b {
                continue;
            }
            let opts = corridor_edge_poly(ctx, oj, ctx.endpoints.start[oj], ctx.endpoints.end[oj]);
            if delta_a.is_some() {
                new_third_a += count_poly_crossings(&cand_pts_a, &opts);
            }
            if delta_b.is_some() {
                new_third_b += count_poly_crossings(&cand_pts_b, &opts);
            }
        }
        if delta_a.is_some() {
            third_extra += new_third_a.saturating_sub(pair.meta_a.base_third);
        }
        if delta_b.is_some() {
            third_extra += new_third_b.saturating_sub(pair.meta_b.base_third);
        }
    }

    let pair_crossings = count_poly_crossings(&cand_pts_a, &cand_pts_b);
    let clear_penalty = usize::from(min_clear_all < IDEAL_DECLUMP_CLEAR - 1e-4);
    let max_shift = delta_a
        .map_or(0.0, f64::abs)
        .max(delta_b.map_or(0.0, f64::abs));
    let score = (
        third_extra,
        pair_crossings,
        clear_penalty,
        outside_std_count,
        (max_shift * 1000.0).round() as i64,
    );

    let mut updates = [(0, false, 0.0); 2];
    let mut count = 0usize;
    if delta_a.is_some() {
        updates[count] = (ei_a, sa.is_start, new_ca);
        count += 1;
    }
    if delta_b.is_some() {
        updates[count] = (ei_b, sb.is_start, new_cb);
        count += 1;
    }

    Some(CandidateMove {
        score,
        updates,
        count,
        tight_result: new_pair_sep < CLUMP_DIST,
    })
}

fn single_port_deltas(cross: f64, other_cross: f64, dist: f64) -> [f64; 10] {
    let pref = if cross < other_cross { -1.0 } else { 1.0 };
    let needed = (6.0 - dist).clamp(4.0, 5.5);
    [
        pref * needed,
        pref * 5.5,
        pref * 5.0,
        pref * 4.5,
        pref * 4.0,
        -pref * needed,
        -pref * 5.5,
        -pref * 5.0,
        -pref * 4.5,
        -pref * 4.0,
    ]
}

fn find_best_declump_move(
    ctx: &CorridorDeclumpCtx,
    pair: &PairDeclumpCtx,
) -> Option<CandidateMove> {
    let sa = pair.meta_a.stem;
    let sb = pair.meta_b.stem;
    let mut best: Option<CandidateMove> = None;

    let mut consider = |delta_a: Option<f64>, delta_b: Option<f64>| {
        if let Some(cand) = evaluate_declump_candidate(ctx, pair, delta_a, delta_b)
            && best.is_none_or(|b| cand.score < b.score)
        {
            best = Some(cand);
        }
    };

    // Strategy 1: Symmetric opposite nudges (both stems movable -> instant ~7px
    // separation with minimal <= 4.5px per-port shift!).
    if sa.movable && sb.movable {
        let pref_a = if sa.cross < sb.cross { -1.0 } else { 1.0 };
        let half_target = ((7.0 - pair.dist) * 0.5).clamp(2.5, 4.5);
        for h in [3.5, half_target, 4.0, 4.5] {
            consider(Some(pref_a * h), Some(-pref_a * h));
            consider(Some(-pref_a * h), Some(pref_a * h));
        }
    }

    // Strategy 2: Single-port nudges (capped at <= 5.5px).
    if sa.movable {
        for d in single_port_deltas(sa.cross, sb.cross, pair.dist) {
            consider(Some(d), None);
        }
    }
    if sb.movable {
        for d in single_port_deltas(sb.cross, sa.cross, pair.dist) {
            consider(None, Some(d));
        }
    }

    best
}

// ============================================================================
// Parallel Labeled Bundle Bowing (P0-6 / Case 2)
// ============================================================================

/// When `k >= 2` straight opposite-face parallel edges have rail spacing `< 26px` and at least one
/// carries a label, gently bow the outer rails outward in the central span so every rail gets
/// `>= 28px` separation in the label zone and every label sits cleanly on its own rail with zero
/// drift or overlap!
pub(super) fn bow_parallel_bundles(
    scene: &RoutingScene,
    edges: &[LaidOutEdgeMeta],
    port_state: &UnifiedPortState,
    stage4: &mut Stage4State,
) {
    let options = scene.options;

    for bundle in &port_state.parallel_bundles {
        let is_horiz = bundle.is_horiz_bundle;
        let along = |p: Point| if is_horiz { p.x } else { p.y };
        let cross = |p: Point| if is_horiz { p.y } else { p.x };
        let make_pt = |a: f64, c: f64| {
            if is_horiz {
                Point::new(a, c)
            } else {
                Point::new(c, a)
            }
        };

        let mut straight_items: Vec<(f64, usize)> = Vec::new();
        let mut any_labeled = false;
        let mut max_lbl_cross = 0.0_f64;

        for &ei in &bundle.edges {
            if stage4.escaped_edges[ei] || stage4.raw_paths[ei].len() != 2 {
                continue;
            }
            let p0 = stage4.raw_paths[ei][0];
            let p1 = stage4.raw_paths[ei][1];
            if (cross(p0) - cross(p1)).abs() >= 0.75 {
                continue;
            }
            straight_items.push((cross(p0), ei));
            if edges[ei].label_width > 0.0 && edges[ei].label_height > 0.0 {
                any_labeled = true;
                let lbl_cross = if is_horiz {
                    edges[ei].label_height
                } else {
                    edges[ei].label_width
                };
                max_lbl_cross = max_lbl_cross.max(lbl_cross);
            }
        }

        let k = straight_items.len();
        if k < 2 || !any_labeled {
            continue;
        }
        straight_items.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let min_adj_gap = straight_items
            .windows(2)
            .map(|w| w[1].0 - w[0].0)
            .fold(f64::INFINITY, f64::min);
        if min_adj_gap >= 26.0 {
            continue;
        }

        let target_sep = if is_horiz {
            (max_lbl_cross + 14.0).max(28.2)
        } else {
            (max_lbl_cross + 14.0).clamp(28.2, 68.0)
        };
        let c_mid = (straight_items[0].0 + straight_items[k - 1].0) * 0.5;
        let min_shoulder =
            16.0_f64.max(options.src_stub.max(options.dst_stub) + options.corner_radius);
        let ideal_shoulder = (options.src_stub.max(options.dst_stub) + options.corner_radius + 6.0)
            .max(16.0 + options.corner_radius);

        for (idx, &(cross_c, ei)) in straight_items.iter().enumerate() {
            let desired_c = c_mid + (idx as f64 - (k as f64 - 1.0) * 0.5) * target_sep;
            let bow = desired_c - cross_c;
            let p0 = stage4.raw_paths[ei][0];
            let p1 = stage4.raw_paths[ei][1];
            if bow.abs() < 4.0 {
                if edges[ei].label_width > 0.0 {
                    stage4.preferred_labels[ei] = Some(polyline_midpoint(&stage4.raw_paths[ei]));
                }
                continue;
            }

            let depth = idx.min(k - 1 - idx);
            let depth_extra = (depth as f64) * 8.0;
            let span = (along(p1) - along(p0)).abs();
            let min_s = min_shoulder + depth_extra;
            if span < min_s * 2.0 + 20.0 {
                continue;
            }
            let lbl_along = if is_horiz {
                edges[ei].label_width
            } else {
                edges[ei].label_height
            };
            let max_for_lbl = ((span - lbl_along - 12.0) * 0.5).max(min_s);
            let shoulder = (ideal_shoulder + depth_extra)
                .min(max_for_lbl)
                .min((span - 20.0) * 0.5)
                .max(min_s);
            let sgn = if along(p1) >= along(p0) { 1.0 } else { -1.0 };
            let a1 = along(p0) + sgn * shoulder;
            let a2 = along(p1) - sgn * shoulder;
            let bc = cross(p0) + bow;
            let cand = vec![
                p0,
                make_pt(a1, cross(p0)),
                make_pt(a1, bc),
                make_pt(a2, bc),
                make_pt(a2, cross(p1)),
                p1,
            ];
            if !scene.polyline_pierces_any_obstacle(&cand, &edges[ei].source, &edges[ei].target) {
                stage4.raw_paths[ei] = cand;
                if edges[ei].label_width > 0.0 {
                    stage4.preferred_labels[ei] = Some(make_pt((a1 + a2) * 0.5, bc));
                }
            }
        }
    }
}
