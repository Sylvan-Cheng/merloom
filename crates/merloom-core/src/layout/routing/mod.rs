//! Orthogonal edge routing, exact 14-shape boundary clipping, back-edge channel routing,
//! self-loop routing, parallel multi-edge separation, and collision-free edge label placement.

mod back_edge;
pub(crate) mod clip;
mod context;
mod corridor;
mod escape;
mod labels;
mod ports;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};

use crate::layout::sugiyama::{LaidOutEdgeMeta, LaidOutGroup};
use crate::types::{NodeShape, Point};

pub use clip::clip_point_to_shape;
pub use context::simplify_polyline;

use back_edge::{
    BackEdgePlan, ChannelLedger, build_outer_back_edge_polyline, plan_outer_back_edge,
    route_self_loop,
};
use context::{
    EdgeKind, EdgePlan, Face, ForwardEndpoints, Rect, RoutingScene, Stage4State,
    infer_face_from_point,
};
use corridor::{
    assign_corridor_buses, bow_parallel_bundles, declump_corridor_stems, route_direct_with_bus,
};
use escape::{
    WaypointRouteRequest, escape_obstacles, recenter_vacated_ports, route_via_waypoints_pruned,
};
use labels::{assign_fanout_swiss_grid_labels, place_edge_label};
use ports::{
    UnifiedPortState, choose_direct_faces, compute_unified_ports, face_anchor, snap_micro_jog,
    snap_multi_port_micro_jogs, try_diamond_side_exit, validate_diamond_side_exit_post_port,
};

/// Axis-aligned node bounding box with shape metadata for routing & boundary clipping.
#[derive(Debug, Clone)]
pub struct RoutedNodeBox {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub shape: NodeShape,
    pub layer: usize,
    pub component: usize,
    /// Optional top inset (e.g., ER entity header height + clearance) excluded from Left/Right
    /// face anchoring so connectors and crow's-foot markers never ride on the header divider.
    pub top_inset: f64,
}

impl RoutedNodeBox {
    pub fn cx(&self) -> f64 {
        self.x + self.width * 0.5
    }

    pub fn cy(&self) -> f64 {
        self.y + self.height * 0.5
    }

    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    /// Effective vertical top edge for Left/Right face anchoring (respecting `top_inset`).
    pub fn side_top(&self) -> f64 {
        if self.top_inset <= 0.0 {
            self.y
        } else {
            self.y + self.top_inset.min((self.height - 20.0).max(0.0))
        }
    }

    /// Effective vertical center for Left/Right face anchoring (respecting `top_inset`).
    pub fn side_cy(&self) -> f64 {
        if self.top_inset <= 0.0 {
            self.cy()
        } else {
            (self.side_top() + self.bottom()) * 0.5
        }
    }

    /// Effective vertical height for Left/Right face anchoring (respecting `top_inset`).
    pub fn side_height(&self) -> f64 {
        if self.top_inset <= 0.0 {
            self.height
        } else {
            (self.height - self.top_inset).max(20.0).min(self.height)
        }
    }
}

/// Routed edge polyline and optional collision-free label center position.
#[derive(Debug, Clone)]
pub struct RoutedEdgeResult {
    pub index: usize,
    pub points: Vec<Point>,
    pub label_position: Option<Point>,
}

/// Configurable routing clearance & port-distribution parameters.
///
/// Defaults match standard flowchart/state diagrams (`10px` marker stubs, `24px` min port step,
/// `6px` rounded elbow clearance). UML class diagrams and ER diagrams can pass wider marker stubs
/// (`20px` / `26px`) and wider port spacing (`30px`).
#[derive(Debug, Clone, Copy)]
pub struct RoutingOptions {
    pub src_stub: f64,
    pub dst_stub: f64,
    pub min_port_step: f64,
    pub corner_radius: f64,
}

impl Default for RoutingOptions {
    fn default() -> Self {
        Self {
            src_stub: 10.0,
            dst_stub: 10.0,
            min_port_step: 24.0,
            corner_radius: 6.0,
        }
    }
}

/// Route all edges for a Sugiyama-positioned graph with exact 14-shape boundary clipping,
/// 1D interval-graph shared bus & monotone river routing, scoped outside back-edge channels,
/// obstacle-aware orthogonal escape, self-loops, unified face port ledger, and collision-free labels.
pub fn route_edges(
    nodes: &[RoutedNodeBox],
    groups: &[LaidOutGroup],
    edges: &[LaidOutEdgeMeta],
) -> Vec<RoutedEdgeResult> {
    route_edges_with_stubs(nodes, groups, edges, RoutingOptions::default(), &[])
}

/// Route all edges using custom clearance and port spacing options.
pub fn route_edges_with_options(
    nodes: &[RoutedNodeBox],
    groups: &[LaidOutGroup],
    edges: &[LaidOutEdgeMeta],
    options: RoutingOptions,
) -> Vec<RoutedEdgeResult> {
    route_edges_with_stubs(nodes, groups, edges, options, &[])
}

/// Route all edges with custom options and optional per-edge `(src_stub, dst_stub)` overrides
/// (aligned by slice position with `edges`).
pub fn route_edges_with_stubs(
    nodes: &[RoutedNodeBox],
    groups: &[LaidOutGroup],
    edges: &[LaidOutEdgeMeta],
    options: RoutingOptions,
    edge_stubs: &[(f64, f64)],
) -> Vec<RoutedEdgeResult> {
    let scene = RoutingScene::new(nodes, groups, options);

    // Stage 1: Classify edges, claim diamond side exits, and plan scoped outer back-edge channels.
    let mut plan = classify_edges_and_plan_back_edges(&scene, edges);

    // Stage 2: Build unified face port ledger and validate diamond side exits post-port.
    let mut port_state = resolve_ports_and_validate_diamonds(&scene, &mut plan);

    // Stage 3: Micro-jog snapping, 1D interval-graph shared bus routing, and corridor stem de-clumping.
    let (mut endpoints, corridor_bus) =
        compute_forward_endpoints_and_corridors(&scene, &plan, &port_state, edge_stubs);

    // Stage 4: Generate polylines, prune dummy staircases, escape obstacles, clip to 14 shapes,
    // recenter vacated ports, bow tight parallel bundles, and align Swiss-grid fan-out labels.
    let mut stage4 = generate_and_refine_polylines(
        &scene,
        &plan,
        &mut port_state,
        &mut endpoints,
        &corridor_bus,
    );

    // Stage 5: Collision-free edge label placement (node, label, other-edge, border & corner aware).
    let label_positions =
        place_all_edge_labels(&scene, edges, &stage4.raw_paths, &stage4.preferred_labels);

    edges
        .iter()
        .enumerate()
        .map(|(ei, e)| RoutedEdgeResult {
            index: e.index,
            points: std::mem::take(&mut stage4.raw_paths[ei]),
            label_position: label_positions[ei],
        })
        .collect()
}

/// Stage 1: Classify edges, assign faces, claim diamond side exits, and plan outer back-edges.
fn classify_edges_and_plan_back_edges<'a>(
    scene: &RoutingScene,
    edges: &'a [LaidOutEdgeMeta],
) -> EdgePlan<'a> {
    // Count unordered pair multiplicities to detect parallel multi-edges (`A->B` x2 or `A->B` + `B->A`).
    let mut pair_edges: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    for (ei, e) in edges.iter().enumerate() {
        if e.is_self_loop || e.source == e.target {
            continue;
        }
        let key = if e.source <= e.target {
            (e.source.clone(), e.target.clone())
        } else {
            (e.target.clone(), e.source.clone())
        };
        pair_edges.entry(key).or_default().push(ei);
    }

    let mut kinds = vec![EdgeKind::Forward; edges.len()];
    let mut exit_face = vec![Face::Bottom; edges.len()];
    let mut entry_face = vec![Face::Top; edges.len()];
    // Track claimed diamond side vertices: `(diamond_id, side_face) -> (edge_idx, clearance)`.
    let mut diamond_side_claims: BTreeMap<(String, Face), (usize, f64)> = BTreeMap::new();

    for (ei, e) in edges.iter().enumerate() {
        let Some(src) = scene.node_map.get(&e.source) else {
            continue;
        };
        let Some(dst) = scene.node_map.get(&e.target) else {
            continue;
        };
        let dir = e.direction;

        if e.is_self_loop || e.source == e.target {
            kinds[ei] = EdgeKind::SelfLoop;
            let lf = if !dir.is_horizontal() {
                Face::Right
            } else {
                Face::Top
            };
            exit_face[ei] = lf;
            entry_face[ei] = lf;
            continue;
        }

        let key = if e.source <= e.target {
            (e.source.clone(), e.target.clone())
        } else {
            (e.target.clone(), e.source.clone())
        };
        let pair_count = pair_edges.get(&key).map(Vec::len).unwrap_or(1);

        let same_comp = src.component == dst.component;
        let layer_diff = src.layer.abs_diff(dst.layer);
        let is_outer_back = if e.is_reversed {
            // Adjacent-layer 2-cycles (A<->B) look cleanest as parallel direct lines;
            // multi-layer back-edges (span >= 2) or same-layer back-edges wrap around the outside!
            !(same_comp && layer_diff == 1 && pair_count >= 2)
        } else {
            false
        };

        if is_outer_back {
            kinds[ei] = EdgeKind::OuterBackEdge;
            continue;
        }

        let (ef, nf) = choose_direct_faces(src, dst, dir, e.is_reversed);
        exit_face[ei] = ef;
        entry_face[ei] = nf;

        // Diamond side-exit enhancement for crisp decision trees (`Check -->|Yes| Left`, `Check -->|No| Right`).
        if src.shape == NodeShape::Diamond
            && !e.is_reversed
            && e.waypoints.is_empty()
            && pair_count == 1
            && let Some((side, clearance)) = try_diamond_side_exit(scene, src, dst, dir)
        {
            let claim_key = (src.id.clone(), side);
            let should_claim = match diamond_side_claims.get(&claim_key) {
                None => true,
                Some(&(_, prev_clear)) => clearance > prev_clear,
            };
            if should_claim {
                if let Some(&(prev_ei, _)) = diamond_side_claims.get(&claim_key) {
                    // Restore previous claimant to Forward on its default primary face.
                    let prev_src = &scene.node_map[&edges[prev_ei].source];
                    let prev_dst = &scene.node_map[&edges[prev_ei].target];
                    let (pef, _) =
                        choose_direct_faces(prev_src, prev_dst, edges[prev_ei].direction, false);
                    kinds[prev_ei] = EdgeKind::Forward;
                    exit_face[prev_ei] = pef;
                }
                diamond_side_claims.insert(claim_key, (ei, clearance));
                kinds[ei] = EdgeKind::DiamondSideExit(side);
                exit_face[ei] = side;
            }
        }
    }

    let occupied_diamond_faces: BTreeSet<(String, Face)> =
        diamond_side_claims.keys().cloned().collect();

    // Plan scoped outer back-edge channels & faces BEFORE port distribution so back-edges
    // participate in the unified face port ledger (R2 + R4 + R5).
    let mut channels = ChannelLedger::default();
    let mut back_plans: Vec<Option<BackEdgePlan>> = vec![None; edges.len()];

    for (ei, e) in edges.iter().enumerate() {
        if kinds[ei] != EdgeKind::OuterBackEdge {
            continue;
        }
        let Some(src) = scene.node_map.get(&e.source) else {
            continue;
        };
        let Some(dst) = scene.node_map.get(&e.target) else {
            continue;
        };

        let plan = plan_outer_back_edge(scene, src, dst, e, &occupied_diamond_faces, &mut channels);
        exit_face[ei] = plan.exit_face;
        entry_face[ei] = plan.entry_face;
        back_plans[ei] = Some(plan);
    }

    EdgePlan {
        edges,
        kinds,
        exit_face,
        entry_face,
        back_plans,
    }
}

/// Stage 2: Compute unified face ports and downgrade any diamond side exits invalidated post-port.
fn resolve_ports_and_validate_diamonds(
    scene: &RoutingScene,
    plan: &mut EdgePlan,
) -> UnifiedPortState {
    let mut port_state = compute_unified_ports(scene, plan);

    // Post-port validation for DiamondSideExit: verify actual `end` (after port offsets!)
    // stays >= 14px past the diamond's side vertex and collides with zero obstacles.
    let mut downgraded_any = false;
    for (ei, e) in plan.edges.iter().enumerate() {
        let EdgeKind::DiamondSideExit(side) = plan.kinds[ei] else {
            continue;
        };
        let Some(src) = scene.node_map.get(&e.source) else {
            continue;
        };
        let Some(dst) = scene.node_map.get(&e.target) else {
            continue;
        };
        let end = face_anchor(dst, plan.entry_face[ei], port_state.in_offset[ei]);
        if !validate_diamond_side_exit_post_port(scene, src, dst, side, end, e.direction) {
            let (ef, nf) = choose_direct_faces(src, dst, e.direction, false);
            plan.kinds[ei] = EdgeKind::Forward;
            plan.exit_face[ei] = ef;
            plan.entry_face[ei] = nf;
            downgraded_any = true;
        }
    }

    if downgraded_any {
        port_state = compute_unified_ports(scene, plan);
    }

    port_state
}

/// Stage 3: Single-side & multi-port micro-jog snapping, shared corridor buses, and stem de-clumping.
fn compute_forward_endpoints_and_corridors(
    scene: &RoutingScene,
    plan: &EdgePlan,
    port_state: &UnifiedPortState,
    edge_stubs: &[(f64, f64)],
) -> (ForwardEndpoints, BTreeMap<usize, f64>) {
    let mut endpoints = ForwardEndpoints {
        start: vec![Point::default(); plan.edges.len()],
        end: vec![Point::default(); plan.edges.len()],
    };

    for (ei, e) in plan.edges.iter().enumerate() {
        if plan.kinds[ei] != EdgeKind::Forward {
            continue;
        }
        let Some(src) = scene.node_map.get(&e.source) else {
            continue;
        };
        let Some(dst) = scene.node_map.get(&e.target) else {
            continue;
        };

        let mut start = face_anchor(src, plan.exit_face[ei], port_state.out_offset[ei]);
        let mut end = face_anchor(dst, plan.entry_face[ei], port_state.in_offset[ei]);

        // Relaxed single-side micro-jog snapping (<= 20px) on direct edges (R3).
        if e.waypoints.is_empty() {
            let sole_out = port_state
                .face_count
                .get(&(e.source.clone(), plan.exit_face[ei]))
                .copied()
                .unwrap_or(0)
                == 1;
            let sole_in = port_state
                .face_count
                .get(&(e.target.clone(), plan.entry_face[ei]))
                .copied()
                .unwrap_or(0)
                == 1;
            if sole_out || sole_in {
                let mut cand_start = start;
                let mut cand_end = end;
                snap_micro_jog(
                    &mut cand_start,
                    &mut cand_end,
                    (src, plan.exit_face[ei], sole_out),
                    (dst, plan.entry_face[ei], sole_in),
                );
                if !scene.segment_pierces_any_obstacle(cand_start, cand_end, &src.id, &dst.id) {
                    start = cand_start;
                    end = cand_end;
                }
            }
        }

        endpoints.start[ei] = start;
        endpoints.end[ei] = end;
    }

    snap_multi_port_micro_jogs(scene, plan, port_state, &mut endpoints);
    let corridor_bus = assign_corridor_buses(scene, plan, &endpoints, edge_stubs);
    declump_corridor_stems(scene, plan, port_state, &corridor_bus, &mut endpoints);

    (endpoints, corridor_bus)
}

/// Stage 4: Build polylines, run obstacle escape, clip to 14 shapes, recenter vacated ports,
/// bow parallel bundles, and align Swiss-grid fan-out labels.
fn generate_and_refine_polylines(
    scene: &RoutingScene,
    plan: &EdgePlan,
    port_state: &mut UnifiedPortState,
    endpoints: &mut ForwardEndpoints,
    corridor_bus: &BTreeMap<usize, f64>,
) -> Stage4State {
    let mut self_loop_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut stage4 = Stage4State {
        raw_paths: vec![Vec::new(); plan.edges.len()],
        preferred_labels: vec![None; plan.edges.len()],
        actual_exit_face: plan.exit_face.clone(),
        actual_entry_face: plan.entry_face.clone(),
        escaped_edges: vec![false; plan.edges.len()],
        vacated_faces: BTreeSet::new(),
    };

    for (ei, e) in plan.edges.iter().enumerate() {
        let Some(src) = scene.node_map.get(&e.source) else {
            continue;
        };
        let Some(dst) = scene.node_map.get(&e.target) else {
            continue;
        };
        let dir = e.direction;

        let mut pts = match plan.kinds[ei] {
            EdgeKind::SelfLoop => {
                let k = *self_loop_counts.entry(e.source.clone()).or_insert(0);
                *self_loop_counts.get_mut(&e.source).unwrap() += 1;
                let offsets = port_state.self_loop_offsets.get(&ei).copied().unwrap_or((
                    -(src.height * 0.22).clamp(4.0, 10.0),
                    (src.height * 0.22).clamp(4.0, 10.0),
                ));
                let (loop_pts, lbl_pt) = route_self_loop(src, k, offsets, e, scene.options);
                if e.label_width > 0.0 {
                    stage4.preferred_labels[ei] = Some(lbl_pt);
                }
                loop_pts
            }
            EdgeKind::OuterBackEdge => {
                let bp = plan.back_plans[ei].unwrap();
                let start = face_anchor(src, bp.exit_face, port_state.out_offset[ei]);
                let end = face_anchor(dst, bp.entry_face, port_state.in_offset[ei]);
                let (back_pts, lbl_pt) = build_outer_back_edge_polyline(start, end, bp);
                if e.label_width > 0.0 {
                    stage4.preferred_labels[ei] = Some(lbl_pt);
                }
                back_pts
            }
            EdgeKind::DiamondSideExit(side) => {
                let start = face_anchor(src, side, 0.0);
                let end = face_anchor(dst, plan.entry_face[ei], port_state.in_offset[ei]);
                if dir.is_horizontal() {
                    vec![start, Point::new(start.x, end.y), end]
                } else {
                    vec![start, Point::new(end.x, start.y), end]
                }
            }
            EdgeKind::Forward => {
                let start = endpoints.start[ei];
                let end = endpoints.end[ei];
                if !e.waypoints.is_empty() {
                    let sole_out = port_state
                        .face_count
                        .get(&(e.source.clone(), plan.exit_face[ei]))
                        .copied()
                        .unwrap_or(0)
                        == 1;
                    let sole_in = port_state
                        .face_count
                        .get(&(e.target.clone(), plan.entry_face[ei]))
                        .copied()
                        .unwrap_or(0)
                        == 1;
                    route_via_waypoints_pruned(
                        scene,
                        &WaypointRouteRequest {
                            edge: e,
                            src,
                            dst,
                            start,
                            end,
                            exit_f: plan.exit_face[ei],
                            entry_f: plan.entry_face[ei],
                            sole_out,
                            sole_in,
                        },
                    )
                } else {
                    route_direct_with_bus(
                        start,
                        end,
                        plan.exit_face[ei],
                        plan.entry_face[ei],
                        corridor_bus.get(&ei).copied(),
                    )
                }
            }
        };

        pts = simplify_polyline(pts);

        // Mandatory Obstacle Escape (R2): guarantee ZERO forward edges ever pierce any third-party node!
        if matches!(
            plan.kinds[ei],
            EdgeKind::Forward | EdgeKind::DiamondSideExit(_)
        ) && scene.polyline_pierces_any_obstacle(&pts, &src.id, &dst.id)
        {
            pts = escape_obstacles(scene, src, dst, plan.entry_face[ei]);
            pts = simplify_polyline(pts);
            stage4.escaped_edges[ei] = true;
            if pts.len() >= 2 {
                let new_ef = infer_face_from_point(pts[0], src);
                let new_nf = infer_face_from_point(*pts.last().unwrap(), dst);
                if new_ef != plan.exit_face[ei] {
                    stage4
                        .vacated_faces
                        .insert((src.id.clone(), plan.exit_face[ei]));
                    stage4.actual_exit_face[ei] = new_ef;
                }
                if new_nf != plan.entry_face[ei] {
                    stage4
                        .vacated_faces
                        .insert((dst.id.clone(), plan.entry_face[ei]));
                    stage4.actual_entry_face[ei] = new_nf;
                }
            }
        }

        // Clip endpoints to exact 14-shape geometry!
        if pts.len() >= 2 {
            let clipped_start = clip_point_to_shape(pts[0], pts[1], src);
            pts[0] = clipped_start;
            let last = pts.len() - 1;
            let clipped_end = clip_point_to_shape(pts[last], pts[last - 1], dst);
            pts[last] = clipped_end;
        }

        stage4.raw_paths[ei] = simplify_polyline(pts);
    }

    recenter_vacated_ports(
        scene,
        plan,
        corridor_bus,
        port_state,
        endpoints,
        &mut stage4,
    );
    bow_parallel_bundles(scene, plan.edges, port_state, &mut stage4);
    assign_fanout_swiss_grid_labels(plan, &mut stage4);

    stage4
}

/// Stage 5: Place all edge labels without colliding with nodes, borders, edges, corners, or prior labels.
fn place_all_edge_labels(
    scene: &RoutingScene,
    edges: &[LaidOutEdgeMeta],
    raw_paths: &[Vec<Point>],
    preferred_labels: &[Option<Point>],
) -> Vec<Option<Point>> {
    let mut placed_labels: Vec<Rect> = Vec::new();
    let mut label_positions: Vec<Option<Point>> = vec![None; edges.len()];

    for (ei, e) in edges.iter().enumerate() {
        if e.label_width > 0.0 && e.label_height > 0.0 && raw_paths[ei].len() >= 2 {
            let pos = place_edge_label(
                scene,
                ei,
                raw_paths,
                preferred_labels[ei],
                (e.label_width, e.label_height),
                &placed_labels,
            );
            placed_labels.push(Rect::from_center(
                pos.x,
                pos.y,
                e.label_width + 10.0,
                e.label_height + 8.0,
            ));
            label_positions[ei] = Some(pos);
        }
    }

    label_positions
}
