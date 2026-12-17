//! Face selection, diamond side-exit validation, unified face port ledger, and micro-jog snapping.

use std::collections::BTreeMap;

use crate::types::{Direction, NodeShape, Point};

use super::RoutedNodeBox;
use super::context::{EdgeKind, EdgePlan, Face, ForwardEndpoints, Rect, RoutingScene};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PortRole {
    EdgeOut(usize),
    EdgeIn(usize),
    SelfLoopOut(usize),
    SelfLoopIn(usize),
}

#[derive(Debug, Clone, Copy)]
struct FacePortRequest {
    role: PortRole,
    sort_key: f64,
    tie_key: (usize, u8),
}

pub(super) struct ParallelBundle {
    pub(super) edges: Vec<usize>,
    pub(super) is_horiz_bundle: bool,
}

pub(super) struct UnifiedPortState {
    pub(super) out_offset: Vec<f64>,
    pub(super) in_offset: Vec<f64>,
    pub(super) self_loop_offsets: BTreeMap<usize, (f64, f64)>,
    pub(super) face_count: BTreeMap<(String, Face), usize>,
    pub(super) parallel_bundles: Vec<ParallelBundle>,
}

pub(super) struct PortQuery<'a> {
    pub(super) node_id: &'a str,
    pub(super) face: Face,
    pub(super) skip_ei: usize,
    pub(super) skip_is_out: bool,
}

pub(super) fn choose_direct_faces(
    src: &RoutedNodeBox,
    dst: &RoutedNodeBox,
    dir: Direction,
    is_reversed: bool,
) -> (Face, Face) {
    let dx = dst.cx() - src.cx();
    let dy = dst.cy() - src.cy();

    match dir {
        Direction::TD | Direction::TB => {
            if !is_reversed && dst.y >= src.bottom() - 2.0 {
                (Face::Bottom, Face::Top)
            } else if dst.bottom() <= src.y + 2.0 {
                (Face::Top, Face::Bottom)
            } else if dx >= 0.0 {
                (Face::Right, Face::Left)
            } else {
                (Face::Left, Face::Right)
            }
        }
        Direction::BT => {
            if !is_reversed && dst.bottom() <= src.y + 2.0 {
                (Face::Top, Face::Bottom)
            } else if dst.y >= src.bottom() - 2.0 {
                (Face::Bottom, Face::Top)
            } else if dx >= 0.0 {
                (Face::Right, Face::Left)
            } else {
                (Face::Left, Face::Right)
            }
        }
        Direction::LR => {
            if !is_reversed && dst.x >= src.right() - 2.0 {
                (Face::Right, Face::Left)
            } else if dst.right() <= src.x + 2.0 {
                (Face::Left, Face::Right)
            } else if dy >= 0.0 {
                (Face::Bottom, Face::Top)
            } else {
                (Face::Top, Face::Bottom)
            }
        }
        Direction::RL => {
            if !is_reversed && dst.right() <= src.x + 2.0 {
                (Face::Left, Face::Right)
            } else if dst.x >= src.right() - 2.0 {
                (Face::Right, Face::Left)
            } else if dy >= 0.0 {
                (Face::Bottom, Face::Top)
            } else {
                (Face::Top, Face::Bottom)
            }
        }
    }
}

/// Check if an edge exiting a Diamond can take a clean L-bend from its side vertex without
/// colliding with any other node. Returns `(side_face, clearance_past_vertex)`.
pub(super) fn try_diamond_side_exit(
    scene: &RoutingScene,
    src: &RoutedNodeBox,
    dst: &RoutedNodeBox,
    dir: Direction,
) -> Option<(Face, f64)> {
    if !dir.is_horizontal() {
        let going_down = matches!(dir, Direction::TD | Direction::TB);
        let valid_progress = if going_down {
            dst.y > src.bottom() + 4.0
        } else {
            dst.bottom() < src.y - 4.0
        };
        if !valid_progress {
            return None;
        }
        let (side, seg_x_min, seg_x_max, clearance) = if dst.cx() <= src.x - 14.0 {
            (Face::Left, dst.cx(), src.x, src.x - dst.cx())
        } else if dst.cx() >= src.right() + 14.0 {
            (Face::Right, src.right(), dst.cx(), dst.cx() - src.right())
        } else {
            return None;
        };

        // Ensure horizontal leg at y = src.cy and vertical leg at x = dst.cx don't hit any node.
        let horiz_band = Rect {
            x: seg_x_min - 4.0,
            y: src.cy() - 6.0,
            w: (seg_x_max - seg_x_min) + 8.0,
            h: 12.0,
        };
        let (vy_min, vy_max) = if going_down {
            (src.cy(), dst.y - 2.0)
        } else {
            (dst.bottom() + 2.0, src.cy())
        };
        let vert_band = Rect {
            x: dst.cx() - 6.0,
            y: vy_min,
            w: 12.0,
            h: (vy_max - vy_min).max(0.0),
        };

        for &(other, _) in &scene.obstacle_nodes {
            if scene.is_excluded_obstacle(&other.id, &src.id, &dst.id) {
                continue;
            }
            let r = Rect::from_node(other, 2.0);
            if r.overlaps(&horiz_band) || r.overlaps(&vert_band) {
                return None;
            }
        }
        Some((side, clearance))
    } else {
        let going_right = dir == Direction::LR;
        let valid_progress = if going_right {
            dst.x > src.right() + 4.0
        } else {
            dst.right() < src.x - 4.0
        };
        if !valid_progress {
            return None;
        }
        let (side, seg_y_min, seg_y_max, clearance) = if dst.cy() <= src.y - 14.0 {
            (Face::Top, dst.cy(), src.y, src.y - dst.cy())
        } else if dst.cy() >= src.bottom() + 14.0 {
            (
                Face::Bottom,
                src.bottom(),
                dst.cy(),
                dst.cy() - src.bottom(),
            )
        } else {
            return None;
        };

        let vert_band = Rect {
            x: src.cx() - 6.0,
            y: seg_y_min - 4.0,
            w: 12.0,
            h: (seg_y_max - seg_y_min) + 8.0,
        };
        let (hx_min, hx_max) = if going_right {
            (src.cx(), dst.x - 2.0)
        } else {
            (dst.right() + 2.0, src.cx())
        };
        let horiz_band = Rect {
            x: hx_min,
            y: dst.cy() - 6.0,
            w: (hx_max - hx_min).max(0.0),
            h: 12.0,
        };

        for &(other, _) in &scene.obstacle_nodes {
            if scene.is_excluded_obstacle(&other.id, &src.id, &dst.id) {
                continue;
            }
            let r = Rect::from_node(other, 2.0);
            if r.overlaps(&vert_band) || r.overlaps(&horiz_band) {
                return None;
            }
        }
        Some((side, clearance))
    }
}

/// Post-port validation for `DiamondSideExit` (R5): using the ACTUAL target port anchor `end`,
/// guarantee the side leg extends `>= 14px` outward past the diamond vertex (preventing cramped
/// stubs or inward reversals like `Test -> Fix`) and hits zero non-endpoint obstacles.
pub(super) fn validate_diamond_side_exit_post_port(
    scene: &RoutingScene,
    src: &RoutedNodeBox,
    dst: &RoutedNodeBox,
    side: Face,
    end: Point,
    dir: Direction,
) -> bool {
    let outward_ok = match side {
        Face::Left => src.x - end.x >= 14.0,
        Face::Right => end.x - src.right() >= 14.0,
        Face::Top => src.y - end.y >= 14.0,
        Face::Bottom => end.y - src.bottom() >= 14.0,
    };
    if !outward_ok {
        return false;
    }
    let start = face_anchor(src, side, 0.0);
    let corner = if dir.is_horizontal() {
        Point::new(start.x, end.y)
    } else {
        Point::new(end.x, start.y)
    };
    let pts = [start, corner, end];
    !scene.polyline_pierces_any_obstacle(&pts, &src.id, &dst.id)
}

/// Unified Face Port Ledger (R4): merges `Forward`, `DiamondSideExit`, `OuterBackEdge`,
/// `SelfLoop`, and parallel edges onto a single per-`(node_id, Face)` ledger with
/// proportional marker-aware spreading and Target-Projected Direct-Drop ports on wide flat faces.
pub(super) fn compute_unified_ports(scene: &RoutingScene, plan: &EdgePlan) -> UnifiedPortState {
    let mut face_ledger = build_face_ledger(scene, plan);
    let face_count: BTreeMap<(String, Face), usize> = face_ledger
        .iter()
        .map(|(k, v)| (k.clone(), v.len()))
        .collect();

    let (mut out_offset, mut in_offset, self_loop_offsets) =
        distribute_ledger_offsets(scene, plan, &mut face_ledger, &face_count);

    let parallel_bundles =
        align_parallel_bundles(scene, plan, &face_ledger, &mut out_offset, &mut in_offset);

    UnifiedPortState {
        out_offset,
        in_offset,
        self_loop_offsets,
        face_count,
        parallel_bundles,
    }
}

fn build_face_ledger(
    scene: &RoutingScene,
    plan: &EdgePlan,
) -> BTreeMap<(String, Face), Vec<FacePortRequest>> {
    let mut face_ledger: BTreeMap<(String, Face), Vec<FacePortRequest>> = BTreeMap::new();

    for (ei, e) in plan.edges.iter().enumerate() {
        let Some(src) = scene.node_map.get(&e.source) else {
            continue;
        };
        let Some(dst) = scene.node_map.get(&e.target) else {
            continue;
        };

        match plan.kinds[ei] {
            EdgeKind::SelfLoop => {
                let lf = plan.exit_face[ei];
                let c = if lf.is_vertical() {
                    src.cx()
                } else {
                    src.side_cy()
                };
                face_ledger
                    .entry((e.source.clone(), lf))
                    .or_default()
                    .push(FacePortRequest {
                        role: PortRole::SelfLoopOut(ei),
                        sort_key: c - 1.0,
                        tie_key: (ei, 0),
                    });
                face_ledger
                    .entry((e.source.clone(), lf))
                    .or_default()
                    .push(FacePortRequest {
                        role: PortRole::SelfLoopIn(ei),
                        sort_key: c + 1.0,
                        tie_key: (ei, 1),
                    });
            }
            EdgeKind::OuterBackEdge => {
                let Some(bp) = plan.back_plans[ei] else {
                    continue;
                };
                let out_sort = if bp.exit_face.is_vertical() {
                    if !bp.is_horiz_flow {
                        bp.ch_coord
                    } else {
                        dst.cx()
                    }
                } else if bp.is_horiz_flow {
                    bp.ch_coord
                } else {
                    dst.cy()
                };
                let in_sort = if bp.entry_face.is_vertical() {
                    if !bp.is_horiz_flow {
                        bp.ch_coord
                    } else {
                        src.cx()
                    }
                } else if bp.is_horiz_flow {
                    bp.ch_coord
                } else {
                    src.cy()
                };
                face_ledger
                    .entry((e.source.clone(), bp.exit_face))
                    .or_default()
                    .push(FacePortRequest {
                        role: PortRole::EdgeOut(ei),
                        sort_key: out_sort,
                        tie_key: (ei, 0),
                    });
                face_ledger
                    .entry((e.target.clone(), bp.entry_face))
                    .or_default()
                    .push(FacePortRequest {
                        role: PortRole::EdgeIn(ei),
                        sort_key: in_sort,
                        tie_key: (ei, 1),
                    });
            }
            EdgeKind::Forward | EdgeKind::DiamondSideExit(_) => {
                let first_target = e
                    .waypoints
                    .first()
                    .copied()
                    .unwrap_or_else(|| Point::new(dst.cx(), dst.side_cy()));
                let last_source = e
                    .waypoints
                    .last()
                    .copied()
                    .unwrap_or_else(|| Point::new(src.cx(), src.side_cy()));

                let out_sort = if plan.exit_face[ei].is_vertical() {
                    first_target.x
                } else {
                    first_target.y
                };
                let in_sort = if plan.entry_face[ei].is_vertical() {
                    last_source.x
                } else {
                    last_source.y
                };

                // Consistent tie-breaking by `ei` ensures parallel multi-edges (`A->B` + `B->A`)
                // appear in identical left-to-right / top-to-bottom order on BOTH endpoint faces!
                face_ledger
                    .entry((e.source.clone(), plan.exit_face[ei]))
                    .or_default()
                    .push(FacePortRequest {
                        role: PortRole::EdgeOut(ei),
                        sort_key: out_sort,
                        tie_key: (ei, 0),
                    });
                face_ledger
                    .entry((e.target.clone(), plan.entry_face[ei]))
                    .or_default()
                    .push(FacePortRequest {
                        role: PortRole::EdgeIn(ei),
                        sort_key: in_sort,
                        tie_key: (ei, 0),
                    });
            }
        }
    }

    face_ledger
}

type DistributedOffsets = (Vec<f64>, Vec<f64>, BTreeMap<usize, (f64, f64)>);

fn distribute_ledger_offsets(
    scene: &RoutingScene,
    plan: &EdgePlan,
    face_ledger: &mut BTreeMap<(String, Face), Vec<FacePortRequest>>,
    face_count: &BTreeMap<(String, Face), usize>,
) -> DistributedOffsets {
    let min_port_step = scene.options.min_port_step;
    let mut out_offset = vec![0.0_f64; plan.edges.len()];
    let mut in_offset = vec![0.0_f64; plan.edges.len()];
    let mut loop_out_tmp: BTreeMap<usize, f64> = BTreeMap::new();
    let mut loop_in_tmp: BTreeMap<usize, f64> = BTreeMap::new();

    for ((nid, face), list) in face_ledger.iter_mut() {
        list.sort_by(|a, b| {
            a.sort_key
                .total_cmp(&b.sort_key)
                .then_with(|| a.tie_key.cmp(&b.tie_key))
        });

        let Some(node) = scene.node_map.get(nid) else {
            continue;
        };

        // Preserve compact symmetric attachment when a face hosts ONLY a single self-loop.
        let is_solo_self_loop = list.len() == 2
            && matches!(
                (list[0].role, list[1].role),
                (PortRole::SelfLoopOut(a), PortRole::SelfLoopIn(b)) if a == b
            );

        let mut offsets = if is_solo_self_loop {
            let dim = if face.is_vertical() {
                node.width
            } else {
                node.side_height()
            };
            let half_max = (min_port_step * 0.5).max(if face.is_vertical() { 12.0 } else { 10.0 });
            let delta = (dim * 0.22).clamp(4.0, half_max).min(dim * 0.35);
            vec![-delta, delta]
        } else {
            distribute_face_offsets(node, *face, list.len(), min_port_step)
        };

        if !is_solo_self_loop
            && let Some(projected) = try_project_direct_drop_offsets(
                scene,
                plan,
                face_count,
                (node, *face),
                list,
                &offsets,
            )
        {
            offsets = projected;
        }

        for (req, off) in list.iter().zip(offsets) {
            match req.role {
                PortRole::EdgeOut(ei) => out_offset[ei] = off,
                PortRole::EdgeIn(ei) => in_offset[ei] = off,
                PortRole::SelfLoopOut(ei) => {
                    loop_out_tmp.insert(ei, off);
                }
                PortRole::SelfLoopIn(ei) => {
                    loop_in_tmp.insert(ei, off);
                }
            }
        }
    }

    let mut self_loop_offsets = BTreeMap::new();
    for (ei, off_a) in loop_out_tmp {
        let off_b = loop_in_tmp.get(&ei).copied().unwrap_or(-off_a);
        self_loop_offsets.insert(ei, (off_a, off_b));
    }

    (out_offset, in_offset, self_loop_offsets)
}

/// Target-Projected Direct-Drop Ports (R4):
/// On wide flat faces (e.g. composite state `处理中`), if a directly connected child's
/// flat face overlaps this face on the cross axis while maintaining >= 22px separation
/// from adjacent ports, project the port directly onto the child's center / overlap center
/// so `处理中 -> 完成` and `处理中 -> 失败` drop as crisp straight vertical lines!
fn try_project_direct_drop_offsets(
    scene: &RoutingScene,
    plan: &EdgePlan,
    face_count: &BTreeMap<(String, Face), usize>,
    node_face: (&RoutedNodeBox, Face),
    list: &[FacePortRequest],
    base_offsets: &[f64],
) -> Option<Vec<f64>> {
    let (node, face) = node_face;
    let is_flat = if face.is_vertical() {
        has_flat_vertical_face(node.shape)
    } else {
        has_flat_horizontal_face(node.shape)
    };
    let face_dim = if face.is_vertical() {
        node.width
    } else {
        node.side_height()
    };
    if !is_flat || list.len() < 2 || face_dim < 100.0 {
        return None;
    }

    let safe_margin = 16.0_f64.min(face_dim * 0.16);
    let (node_start, node_end, node_center) = if face.is_vertical() {
        (node.x + safe_margin, node.right() - safe_margin, node.cx())
    } else {
        (
            node.side_top() + safe_margin,
            node.bottom() - safe_margin,
            node.side_cy(),
        )
    };

    let mut candidate = base_offsets.to_vec();
    let mut any_projected = false;

    for (idx, req) in list.iter().enumerate() {
        let projected_coord: Option<f64> = match req.role {
            PortRole::EdgeOut(ei)
                if plan.kinds[ei] == EdgeKind::Forward
                    && plan.edges[ei].waypoints.is_empty()
                    && ((plan.exit_face[ei].is_vertical()
                        && plan.entry_face[ei].is_vertical())
                        || (plan.exit_face[ei].is_horizontal()
                            && plan.entry_face[ei].is_horizontal())) =>
            {
                let dst_id = &plan.edges[ei].target;
                let dst_sole = face_count
                    .get(&(dst_id.clone(), plan.entry_face[ei]))
                    .copied()
                    .unwrap_or(0)
                    == 1;
                if dst_sole && let Some(dst) = scene.node_map.get(dst_id) {
                    let dst_c = if face.is_vertical() {
                        dst.cx()
                    } else {
                        dst.side_cy()
                    };
                    if dst_c >= node_start && dst_c <= node_end {
                        Some(dst_c)
                    } else if let Some((dst_lo, dst_hi)) =
                        flat_face_safe_range(dst, plan.entry_face[ei])
                    {
                        let ov_lo = node_start.max(dst_lo);
                        let ov_hi = node_end.min(dst_hi);
                        if ov_hi >= ov_lo {
                            let ov_c = (ov_lo + ov_hi) * 0.5;
                            if (ov_c - dst_c).abs() <= 20.0 {
                                Some(ov_c)
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            PortRole::EdgeIn(ei)
                if plan.kinds[ei] == EdgeKind::Forward
                    && plan.edges[ei].waypoints.is_empty()
                    && ((plan.exit_face[ei].is_vertical()
                        && plan.entry_face[ei].is_vertical())
                        || (plan.exit_face[ei].is_horizontal()
                            && plan.entry_face[ei].is_horizontal())) =>
            {
                let src_id = &plan.edges[ei].source;
                let src_sole = face_count
                    .get(&(src_id.clone(), plan.exit_face[ei]))
                    .copied()
                    .unwrap_or(0)
                    == 1;
                if src_sole && let Some(src) = scene.node_map.get(src_id) {
                    let src_c = if face.is_vertical() {
                        src.cx()
                    } else {
                        src.side_cy()
                    };
                    if src_c >= node_start && src_c <= node_end {
                        Some(src_c)
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            _ => None,
        };

        if let Some(coord) = projected_coord {
            candidate[idx] = coord - node_center;
            any_projected = true;
        }
    }

    if !any_projected {
        return None;
    }

    let min_off = node_start - node_center;
    let max_off = node_end - node_center;
    let in_bounds = candidate
        .iter()
        .all(|&o| o >= min_off - 1e-3 && o <= max_off + 1e-3);
    let well_separated = candidate.windows(2).all(|w| w[1] - w[0] >= 22.0);
    if in_bounds && well_separated {
        Some(candidate)
    } else {
        None
    }
}

/// Align pure opposite-face parallel bundles (`k >= 2` direct edges solely between A and B)
/// across their overlapping safe cross-axis interval so unequal-height/width pairs (e.g.
/// `USER (h=86) <-> ORDER (h=110)`) become ruler-straight 2-point parallel lines with zero jog!
fn align_parallel_bundles(
    scene: &RoutingScene,
    plan: &EdgePlan,
    face_ledger: &BTreeMap<(String, Face), Vec<FacePortRequest>>,
    out_offset: &mut [f64],
    in_offset: &mut [f64],
) -> Vec<ParallelBundle> {
    let min_port_step = scene.options.min_port_step;
    let mut parallel_bundles = Vec::new();

    for ((a_id, face_a), list_a) in face_ledger {
        let k = list_a.len();
        if k < 2 {
            continue;
        }
        let face_b = face_a.opposite();
        let mut target_b: Option<&str> = None;
        let mut bundle_edges: Vec<usize> = Vec::with_capacity(k);
        let mut pure = true;
        for req in list_a {
            let (ei, other_id, other_face) = match req.role {
                PortRole::EdgeOut(ei) => (ei, plan.edges[ei].target.as_str(), plan.entry_face[ei]),
                PortRole::EdgeIn(ei) => (ei, plan.edges[ei].source.as_str(), plan.exit_face[ei]),
                PortRole::SelfLoopOut(_) | PortRole::SelfLoopIn(_) => {
                    pure = false;
                    break;
                }
            };
            if plan.kinds[ei] != EdgeKind::Forward
                || !plan.edges[ei].waypoints.is_empty()
                || other_id == a_id.as_str()
                || other_face != face_b
            {
                pure = false;
                break;
            }
            if let Some(prev_b) = target_b {
                if prev_b != other_id {
                    pure = false;
                    break;
                }
            } else {
                target_b = Some(other_id);
            }
            bundle_edges.push(ei);
        }
        let Some(b_id) = target_b else {
            continue;
        };
        if !pure || a_id.as_str() >= b_id {
            continue;
        }
        let Some(list_b) = face_ledger.get(&(b_id.to_string(), face_b)) else {
            continue;
        };
        if list_b.len() != k {
            continue;
        }
        let b_matches = list_b.iter().all(|req| match req.role {
            PortRole::EdgeOut(ei) | PortRole::EdgeIn(ei) => bundle_edges.contains(&ei),
            _ => false,
        });
        if !b_matches {
            continue;
        }
        let (Some(node_a), Some(node_b)) = (scene.node_map.get(a_id), scene.node_map.get(b_id))
        else {
            continue;
        };
        let a_half = usable_face_half_span(node_a, *face_a);
        let b_half = usable_face_half_span(node_b, face_b);
        let (a_c, b_c) = if face_a.is_vertical() {
            (node_a.cx(), node_b.cx())
        } else {
            (node_a.side_cy(), node_b.side_cy())
        };
        let ov_lo = (a_c - a_half).max(b_c - b_half);
        let ov_hi = (a_c + a_half).min(b_c + b_half);
        let ov_usable = ov_hi - ov_lo;
        let gaps = (k - 1) as f64;
        if ov_usable >= gaps * 8.0 {
            let prop_fraction = match k {
                2 => 0.58,
                3 => 0.80,
                _ => 0.94,
            };
            let desired_total = (min_port_step * gaps)
                .max(ov_usable * prop_fraction)
                .min(ov_usable);
            let ov_mid = (ov_lo + ov_hi) * 0.5;
            let step = desired_total / gaps;
            for (i, &ei) in bundle_edges.iter().enumerate() {
                let world_c = ov_mid - desired_total * 0.5 + (i as f64) * step;
                if plan.edges[ei].source == *a_id {
                    out_offset[ei] = world_c - a_c;
                    in_offset[ei] = world_c - b_c;
                } else {
                    in_offset[ei] = world_c - a_c;
                    out_offset[ei] = world_c - b_c;
                }
            }
            parallel_bundles.push(ParallelBundle {
                edges: bundle_edges,
                is_horiz_bundle: face_a.is_horizontal(),
            });
        }
    }

    parallel_bundles
}

fn usable_face_half_span(node: &RoutedNodeBox, face: Face) -> f64 {
    let dim = match face {
        Face::Top | Face::Bottom => node.width,
        Face::Left | Face::Right => node.side_height(),
    };
    let ratio = match node.shape {
        NodeShape::StateStart | NodeShape::StateEnd => 0.0,
        NodeShape::Diamond => 0.26,
        NodeShape::Circle | NodeShape::Doublecircle => 0.30,
        NodeShape::Hexagon
        | NodeShape::Trapezoid
        | NodeShape::TrapezoidAlt
        | NodeShape::Asymmetric
        | NodeShape::Stadium => 0.46,
        NodeShape::Rectangle | NodeShape::Rounded | NodeShape::Subroutine | NodeShape::Cylinder => {
            0.66
        }
    };
    let raw = (dim * ratio * 0.5).max(0.0);
    if matches!(
        node.shape,
        NodeShape::Rectangle | NodeShape::Rounded | NodeShape::Subroutine | NodeShape::Cylinder
    ) {
        let edge_inset = if face.is_vertical() { 12.0 } else { 5.0 };
        raw.min((dim * 0.5 - edge_inset).max(0.0))
    } else {
        raw
    }
}

/// Proportional marker-aware port distribution (R4):
/// spreads ports across 55%–68% of usable face length while honoring `min_port_step`
/// (`24px` default, `30px` for UML/ER marker faces).
fn distribute_face_offsets(
    node: &RoutedNodeBox,
    face: Face,
    count: usize,
    min_port_step: f64,
) -> Vec<f64> {
    if count <= 1 {
        return vec![0.0; count];
    }
    let half_span = usable_face_half_span(node, face);
    if half_span <= 0.5 {
        return vec![0.0; count];
    }
    let usable = half_span * 2.0;
    let gaps = (count - 1) as f64;
    let prop_fraction = match count {
        2 => 0.58,
        3 => 0.80,
        _ => 0.94,
    };
    let desired_total = (min_port_step * gaps)
        .max(usable * prop_fraction)
        .min(usable);
    let step = desired_total / gaps;
    (0..count)
        .map(|i| -desired_total * 0.5 + (i as f64) * step)
        .collect()
}

pub(super) fn face_anchor(node: &RoutedNodeBox, face: Face, offset: f64) -> Point {
    match face {
        Face::Top => Point::new(node.cx() + offset, node.y),
        Face::Bottom => Point::new(node.cx() + offset, node.bottom()),
        Face::Left => Point::new(node.x, node.side_cy() + offset),
        Face::Right => Point::new(node.right(), node.side_cy() + offset),
    }
}

fn has_flat_vertical_face(shape: NodeShape) -> bool {
    matches!(
        shape,
        NodeShape::Rectangle
            | NodeShape::Rounded
            | NodeShape::Subroutine
            | NodeShape::Stadium
            | NodeShape::Cylinder
    )
}

fn has_flat_horizontal_face(shape: NodeShape) -> bool {
    matches!(
        shape,
        NodeShape::Rectangle | NodeShape::Rounded | NodeShape::Subroutine | NodeShape::Cylinder
    )
}

/// Safe flat-face `[min_cross, max_cross]` range for port snapping / de-clumping with a custom
/// corner inset (respecting ER `top_inset` on horizontal faces).
pub(super) fn flat_face_safe_range_with_inset(
    node: &RoutedNodeBox,
    face: Face,
    inset: f64,
) -> Option<(f64, f64)> {
    if face.is_vertical() {
        if !has_flat_vertical_face(node.shape) {
            return None;
        }
        let lo = node.x + inset;
        let hi = node.right() - inset;
        if lo <= hi { Some((lo, hi)) } else { None }
    } else {
        if !has_flat_horizontal_face(node.shape) {
            return None;
        }
        let lo = if node.top_inset > 0.0 {
            node.side_top() + 4.0
        } else {
            node.y + inset
        };
        let hi = node.bottom() - inset;
        if lo <= hi { Some((lo, hi)) } else { None }
    }
}

/// Safe flat-face `[min_cross, max_cross]` range for port snapping (`±10px` inset,
/// respecting ER `top_inset` on horizontal faces).
pub(super) fn flat_face_safe_range(node: &RoutedNodeBox, face: Face) -> Option<(f64, f64)> {
    flat_face_safe_range_with_inset(node, face, 10.0)
}

/// Relaxed single-side micro-jog snapping (R3, `<= 20px`):
/// - `sole_in`: snap `end` to `start` if `start` lies safely inside `dst`'s flat face (`Engine -> Renderer`).
/// - `sole_out`: snap `start` to `end` if `end` lies safely inside `src`'s flat face (`Build -> Test`).
/// - When both are sole & flat, prefer snapping onto the wider box so narrower nodes keep centered stems.
pub(super) fn snap_micro_jog(
    start: &mut Point,
    end: &mut Point,
    src_info: (&RoutedNodeBox, Face, bool),
    dst_info: (&RoutedNodeBox, Face, bool),
) {
    let (src, exit_f, sole_out) = src_info;
    let (dst, entry_f, sole_in) = dst_info;
    let vertical = exit_f.is_vertical() && entry_f.is_vertical();
    let horizontal = exit_f.is_horizontal() && entry_f.is_horizontal();
    let max_snap = if sole_out && sole_in { 28.0 } else { 20.0 };

    if vertical && (start.x - end.x).abs() <= max_snap {
        let can_snap_end = sole_in
            && flat_face_safe_range_with_inset(dst, entry_f, 12.0)
                .is_some_and(|(lo, hi)| start.x >= lo && start.x <= hi);
        let can_snap_start = sole_out
            && flat_face_safe_range_with_inset(src, exit_f, 12.0)
                .is_some_and(|(lo, hi)| end.x >= lo && end.x <= hi);

        if can_snap_end && can_snap_start {
            if dst.width >= src.width {
                end.x = start.x;
            } else {
                start.x = end.x;
            }
        } else if can_snap_end {
            end.x = start.x;
        } else if can_snap_start {
            start.x = end.x;
        }
    } else if horizontal && (start.y - end.y).abs() <= max_snap {
        let can_snap_end = sole_in
            && flat_face_safe_range_with_inset(dst, entry_f, 10.0)
                .is_some_and(|(lo, hi)| start.y >= lo && start.y <= hi);
        let can_snap_start = sole_out
            && flat_face_safe_range_with_inset(src, exit_f, 10.0)
                .is_some_and(|(lo, hi)| end.y >= lo && end.y <= hi);

        if can_snap_end && can_snap_start {
            if dst.side_height() >= src.side_height() {
                end.y = start.y;
            } else {
                start.y = end.y;
            }
        } else if can_snap_end {
            end.y = start.y;
        } else if can_snap_start {
            start.y = end.y;
        }
    }
}

/// Gather live cross-axis coordinates of ALL other ports sharing `(node_id, face)`,
/// skipping `(skip_ei, skip_is_out)` itself.
pub(super) fn collect_other_face_ports(
    scene: &RoutingScene,
    plan: &EdgePlan,
    port_state: &UnifiedPortState,
    endpoints: &ForwardEndpoints,
    query: PortQuery,
) -> Vec<f64> {
    let mut coords = Vec::new();
    let is_vert = query.face.is_vertical();
    let Some(node) = scene.node_map.get(query.node_id) else {
        return coords;
    };

    for (ej, e) in plan.edges.iter().enumerate() {
        match plan.kinds[ej] {
            EdgeKind::SelfLoop => {
                if e.source == query.node_id && plan.exit_face[ej] == query.face {
                    let (off_a, off_b) = port_state
                        .self_loop_offsets
                        .get(&ej)
                        .copied()
                        .unwrap_or((0.0, 0.0));
                    let pa = face_anchor(node, query.face, off_a);
                    let pb = face_anchor(node, query.face, off_b);
                    coords.push(if is_vert { pa.x } else { pa.y });
                    coords.push(if is_vert { pb.x } else { pb.y });
                }
            }
            EdgeKind::OuterBackEdge => {
                let Some(bp) = plan.back_plans[ej] else {
                    continue;
                };
                if e.source == query.node_id
                    && bp.exit_face == query.face
                    && !(ej == query.skip_ei && query.skip_is_out)
                {
                    let p = face_anchor(node, query.face, port_state.out_offset[ej]);
                    coords.push(if is_vert { p.x } else { p.y });
                }
                if e.target == query.node_id
                    && bp.entry_face == query.face
                    && !(ej == query.skip_ei && !query.skip_is_out)
                {
                    let p = face_anchor(node, query.face, port_state.in_offset[ej]);
                    coords.push(if is_vert { p.x } else { p.y });
                }
            }
            EdgeKind::DiamondSideExit(side) => {
                if e.source == query.node_id
                    && side == query.face
                    && !(ej == query.skip_ei && query.skip_is_out)
                {
                    let p = face_anchor(node, query.face, 0.0);
                    coords.push(if is_vert { p.x } else { p.y });
                }
                if e.target == query.node_id
                    && plan.entry_face[ej] == query.face
                    && !(ej == query.skip_ei && !query.skip_is_out)
                {
                    let p = face_anchor(node, query.face, port_state.in_offset[ej]);
                    coords.push(if is_vert { p.x } else { p.y });
                }
            }
            EdgeKind::Forward => {
                if e.source == query.node_id
                    && plan.exit_face[ej] == query.face
                    && !(ej == query.skip_ei && query.skip_is_out)
                {
                    let p = endpoints.start[ej];
                    coords.push(if is_vert { p.x } else { p.y });
                }
                if e.target == query.node_id
                    && plan.entry_face[ej] == query.face
                    && !(ej == query.skip_ei && !query.skip_is_out)
                {
                    let p = endpoints.end[ej];
                    coords.push(if is_vert { p.x } else { p.y });
                }
            }
        }
    }
    coords
}

/// Safe multi-port micro-jog snap (`0.5 < |start_cross - end_cross| <= 12.0`):
/// snaps near-straight opposite-face direct Forward edges onto a single straight line whenever
/// shifting `start` or `end` stays within the flat face (`±10px` inset), preserves strict port
/// ordering AND `>= 10px` clearance to every sibling port on that face, and pierces zero obstacles.
pub(super) fn snap_multi_port_micro_jogs(
    scene: &RoutingScene,
    plan: &EdgePlan,
    port_state: &UnifiedPortState,
    endpoints: &mut ForwardEndpoints,
) {
    const MIN_SIBLING_SEP: f64 = 10.0;
    const MIN_TWO_PORT_SEP: f64 = 16.0;
    const MIN_TWO_PORT_LARGE_SNAP_SEP: f64 = 20.0;

    let order_and_sep_ok = |others: &[f64], old_c: f64, new_c: f64| -> Option<f64> {
        // Prevent 2-port faces (e.g. narrow 60px boxes) from being crushed onto one half
        // by a large <= 12px snap while keeping crisp <= 6px or wide-box alignments intact.
        let required_sep = if others.len() == 1 {
            if (new_c - old_c).abs() > 6.0 {
                MIN_TWO_PORT_LARGE_SNAP_SEP
            } else {
                MIN_TWO_PORT_SEP
            }
        } else {
            MIN_SIBLING_SEP
        };
        let mut min_clear = f64::INFINITY;
        for &c in others {
            if c < old_c - 1e-4 && c > new_c - required_sep + 1e-4 {
                return None;
            }
            if c > old_c + 1e-4 && c < new_c + required_sep - 1e-4 {
                return None;
            }
            let d = (c - new_c).abs();
            if d < required_sep - 1e-4 {
                return None;
            }
            min_clear = min_clear.min(d);
        }
        Some(min_clear)
    };

    for (ei, e) in plan.edges.iter().enumerate() {
        if plan.kinds[ei] != EdgeKind::Forward || !e.waypoints.is_empty() {
            continue;
        }
        if plan.exit_face[ei] != plan.entry_face[ei].opposite() {
            continue;
        }
        let (Some(src), Some(dst)) = (scene.node_map.get(&e.source), scene.node_map.get(&e.target))
        else {
            continue;
        };

        let is_vert = plan.exit_face[ei].is_vertical();
        let start = endpoints.start[ei];
        let end = endpoints.end[ei];
        let (sc, ec) = if is_vert {
            (start.x, end.x)
        } else {
            (start.y, end.y)
        };
        let diff = (sc - ec).abs();
        if diff <= 0.5 || diff > 12.0 {
            continue;
        }

        // Candidate 1: shift `end` onto `sc`.
        let mut best: Option<(f64, Point, Point)> = None;
        if let Some((lo, hi)) = flat_face_safe_range(dst, plan.entry_face[ei])
            && sc >= lo
            && sc <= hi
        {
            let others = collect_other_face_ports(
                scene,
                plan,
                port_state,
                endpoints,
                PortQuery {
                    node_id: &dst.id,
                    face: plan.entry_face[ei],
                    skip_ei: ei,
                    skip_is_out: false,
                },
            );
            if let Some(min_clear) = order_and_sep_ok(&others, ec, sc) {
                let cand_end = if is_vert {
                    Point::new(sc, end.y)
                } else {
                    Point::new(end.x, sc)
                };
                if !scene.segment_pierces_any_obstacle(start, cand_end, &src.id, &dst.id) {
                    best = Some((min_clear, start, cand_end));
                }
            }
        }

        // Candidate 2: shift `start` onto `ec`.
        if let Some((lo, hi)) = flat_face_safe_range(src, plan.exit_face[ei])
            && ec >= lo
            && ec <= hi
        {
            let others = collect_other_face_ports(
                scene,
                plan,
                port_state,
                endpoints,
                PortQuery {
                    node_id: &src.id,
                    face: plan.exit_face[ei],
                    skip_ei: ei,
                    skip_is_out: true,
                },
            );
            if let Some(min_clear) = order_and_sep_ok(&others, sc, ec) {
                let cand_start = if is_vert {
                    Point::new(ec, start.y)
                } else {
                    Point::new(start.x, ec)
                };
                if !scene.segment_pierces_any_obstacle(cand_start, end, &src.id, &dst.id)
                    && best.is_none_or(|(prev_c, _, _)| min_clear > prev_c + 1e-3)
                {
                    best = Some((min_clear, cand_start, end));
                }
            }
        }

        if let Some((_, new_s, new_e)) = best {
            endpoints.start[ei] = new_s;
            endpoints.end[ei] = new_e;
        }
    }
}
