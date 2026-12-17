//! Self-loop routing and scoped, 0-collision outer back-edge channel planning.

use std::collections::BTreeSet;

use crate::layout::sugiyama::LaidOutEdgeMeta;
use crate::text_metrics::GROUP_HEADER_HEIGHT;
use crate::types::{Direction, NodeShape, Point};

use super::context::{Face, RoutingScene, polyline_length};
use super::ports::face_anchor;
use super::{RoutedNodeBox, RoutingOptions};

#[derive(Debug, Clone, Copy)]
pub(super) struct BackEdgePlan {
    pub(super) exit_face: Face,
    pub(super) entry_face: Face,
    pub(super) ch_coord: f64,
    pub(super) is_horiz_flow: bool,
    /// When takeoff exits via a primary face (e.g. blocked side or occupied diamond vertex),
    /// route out to this clear gap coordinate before heading to `ch_coord`.
    pub(super) takeoff_gap_coord: Option<f64>,
    /// When landing enters via a primary face (e.g. blocked side or occupied diamond vertex),
    /// route from `ch_coord` along this clear gap coordinate into the target face.
    pub(super) landing_gap_coord: Option<f64>,
}

/// Tracks outer back-edge channel occupancy `(span_min, span_max, outer_bound)` on all 4 sides.
#[derive(Default)]
pub(super) struct ChannelLedger {
    right: Vec<(f64, f64, f64)>,
    left: Vec<(f64, f64, f64)>,
    bottom: Vec<(f64, f64, f64)>,
    top: Vec<(f64, f64, f64)>,
}

pub(super) fn route_self_loop(
    node: &RoutedNodeBox,
    slot: usize,
    offsets: (f64, f64),
    edge: &LaidOutEdgeMeta,
    options: RoutingOptions,
) -> (Vec<Point>, Point) {
    let (off_a, off_b) = offsets;
    let stub_clear = options.src_stub.max(options.dst_stub) + options.corner_radius + 10.0;
    if !edge.direction.is_horizontal() {
        let loop_w = stub_clear.max(28.0) + (slot as f64) * 20.0;
        let y_top = node.side_cy() + off_a.min(off_b);
        let y_bot = node.side_cy() + off_a.max(off_b);
        let x_edge = node.right();
        let x_out = x_edge + loop_w;
        let pts = vec![
            Point::new(x_edge, y_top),
            Point::new(x_out, y_top),
            Point::new(x_out, y_bot),
            Point::new(x_edge, y_bot),
        ];
        let lbl = Point::new(x_out + edge.label_width * 0.5 + 10.0, (y_top + y_bot) * 0.5);
        (pts, lbl)
    } else {
        let loop_h = stub_clear.max(26.0) + (slot as f64) * 20.0;
        let x_left = node.cx() + off_a.min(off_b);
        let x_right = node.cx() + off_a.max(off_b);
        let y_edge = node.y;
        let y_out = y_edge - loop_h;
        let pts = vec![
            Point::new(x_left, y_edge),
            Point::new(x_left, y_out),
            Point::new(x_right, y_out),
            Point::new(x_right, y_edge),
        ];
        let lbl = Point::new(
            (x_left + x_right) * 0.5,
            y_out - edge.label_height * 0.5 - 8.0,
        );
        (pts, lbl)
    }
}

struct BackEdgeContext<'a> {
    scene: &'a RoutingScene<'a>,
    src: &'a RoutedNodeBox,
    dst: &'a RoutedNodeBox,
    grp_box: Option<&'a RoutedNodeBox>,
    scoped_boxes: Vec<RoutedNodeBox>,
    occupied_diamond_faces: &'a BTreeSet<(String, Face)>,
    edge: &'a LaidOutEdgeMeta,
}

/// Scoped, 0-collision outer back-edge channel planner (R2 + R5):
/// - Computes `band_min/band_max` ONLY over nodes sharing the common enclosing subgraph
///   (so external nodes outside `Build Pipeline` never pollute internal back-edges!).
/// - Tests both candidate sides against all non-endpoint `obstacle_nodes` and picks the 0-collision side!
/// - Redirects away from occupied diamond side vertices (`Fix -> Check`) and steps sideways around
///   blockers into inter-layer gaps whenever both sides are blocked!
pub(super) fn plan_outer_back_edge(
    scene: &RoutingScene,
    src: &RoutedNodeBox,
    dst: &RoutedNodeBox,
    edge: &LaidOutEdgeMeta,
    occupied_diamond_faces: &BTreeSet<(String, Face)>,
    channels: &mut ChannelLedger,
) -> BackEdgePlan {
    let common_grp = scene.common_enclosing_group(&src.id, &dst.id);
    let grp_box = common_grp.and_then(|gid| scene.group_boxes.get(gid));
    let scoped_boxes = collect_scoped_boxes(scene, src, dst, common_grp);

    let ctx = BackEdgeContext {
        scene,
        src,
        dst,
        grp_box,
        scoped_boxes,
        occupied_diamond_faces,
        edge,
    };

    if !edge.direction.is_horizontal() {
        plan_vertical_flow_back_edge(&ctx, channels)
    } else {
        plan_horizontal_flow_back_edge(&ctx, channels)
    }
}

fn collect_scoped_boxes(
    scene: &RoutingScene,
    src: &RoutedNodeBox,
    dst: &RoutedNodeBox,
    common_grp: Option<&str>,
) -> Vec<RoutedNodeBox> {
    let mut scoped_boxes = Vec::new();
    if let Some(gid) = common_grp {
        for n in scene.nodes {
            if scene
                .node_ancestors
                .get(&n.id)
                .is_some_and(|anc| anc.iter().any(|g| g == gid))
            {
                scoped_boxes.push(n.clone());
            }
        }
    } else {
        let same_comp = src.component == dst.component;
        for n in scene.nodes {
            if !same_comp || n.component == src.component {
                scoped_boxes.push(n.clone());
            }
        }
        // Include top-level group boxes (e.g. composite state `处理中`) so root-level back-edges
        // like `失败 -> 空闲` cleanly clear subgraph borders too!
        for g in scene.groups {
            let contains_endpoint = scene
                .group_descendants
                .get(&g.id)
                .is_some_and(|d| d.contains(&src.id) || d.contains(&dst.id));
            if !contains_endpoint
                && g.id != src.id
                && g.id != dst.id
                && (!same_comp || g.component == src.component)
                && let Some(gb) = scene.group_boxes.get(&g.id)
            {
                scoped_boxes.push(gb.clone());
            }
        }
    }
    scoped_boxes
}

fn plan_vertical_flow_back_edge(
    ctx: &BackEdgeContext,
    channels: &mut ChannelLedger,
) -> BackEdgePlan {
    let src = ctx.src;
    let dst = ctx.dst;
    let dir = ctx.edge.direction;
    let label_w = ctx.edge.label_width;

    let y_min = src.y.min(dst.y) - 8.0;
    let y_max = src.bottom().max(dst.bottom()) + 8.0;

    let mut band_min_x = src.x.min(dst.x);
    let mut band_max_x = src.right().max(dst.right());
    for n in &ctx.scoped_boxes {
        if n.bottom() >= y_min && n.y <= y_max {
            band_min_x = band_min_x.min(n.x);
            band_max_x = band_max_x.max(n.right());
        }
    }

    let band_mid_x = (band_min_x + band_max_x) * 0.5;
    let avg_x = (src.cx() + dst.cx()) * 0.5;
    let prefer_right = avg_x >= band_mid_x - 1.0;

    let half_lbl = if label_w > 0.0 {
        label_w * 0.5 + 8.0
    } else {
        0.0
    };
    let base_margin = 28.0 + half_lbl;

    let clamp_gap_y = |gy: f64| -> f64 {
        if let Some(gb) = ctx.grp_box {
            let lo = gb.y + GROUP_HEADER_HEIGHT + 8.0;
            let hi = gb.bottom() - 8.0;
            if lo <= hi { gy.clamp(lo, hi) } else { gy }
        } else {
            gy
        }
    };

    let eval_side = |go_right: bool| -> (BackEdgePlan, usize, f64, f64) {
        let side_face = if go_right { Face::Right } else { Face::Left };
        let lbl_half_box = if label_w > 0.0 { label_w * 0.5 } else { 0.0 };
        let (mut ch_x, min_clear_ch) = if go_right {
            let mut x = band_max_x + base_margin;
            let mut min_c = band_max_x + 12.0 + lbl_half_box;
            for &(cy_min, cy_max, prev_outer) in &channels.right {
                if cy_max >= y_min && cy_min <= y_max {
                    x = x.max(prev_outer + 20.0 + half_lbl);
                    min_c = min_c.max(prev_outer + 10.0 + lbl_half_box);
                }
            }
            (x, min_c)
        } else {
            let mut x = band_min_x - base_margin;
            let mut max_c = band_min_x - 12.0 - lbl_half_box;
            for &(cy_min, cy_max, prev_outer) in &channels.left {
                if cy_max >= y_min && cy_min <= y_max {
                    x = x.min(prev_outer - 20.0 - half_lbl);
                    max_c = max_c.min(prev_outer - 10.0 - lbl_half_box);
                }
            }
            (x, max_c)
        };

        // Keep inside enclosing subgraph walls (including edge label clearance!) if possible.
        let mut wall_penalty = 0.0_f64;
        if let Some(gb) = ctx.grp_box {
            if go_right {
                if label_w > 0.0 && ch_x + half_lbl > gb.right() - 2.0 {
                    let clamped = (gb.right() - 2.0 - half_lbl).max(min_clear_ch);
                    if clamped < ch_x {
                        ch_x = clamped;
                    }
                }
                if ch_x > gb.right() - 4.0 {
                    let clamped = (gb.right() - 6.0).max(band_max_x + 12.0);
                    if clamped < gb.right() - 2.0 {
                        ch_x = clamped;
                    } else {
                        wall_penalty += 50.0;
                    }
                }
                if label_w > 0.0 && ch_x + half_lbl > gb.right() - 2.0 + 1e-3 {
                    wall_penalty += 50.0;
                }
            } else {
                if label_w > 0.0 && ch_x - half_lbl < gb.x + 2.0 {
                    let clamped = (gb.x + 2.0 + half_lbl).min(min_clear_ch);
                    if clamped > ch_x {
                        ch_x = clamped;
                    }
                }
                if ch_x < gb.x + 4.0 {
                    let clamped = (gb.x + 6.0).min(band_min_x - 12.0);
                    if clamped > gb.x + 2.0 {
                        ch_x = clamped;
                    } else {
                        wall_penalty += 50.0;
                    }
                }
                if label_w > 0.0 && ch_x - half_lbl < gb.x + 2.0 - 1e-3 {
                    wall_penalty += 50.0;
                }
            }
        }

        let primary_entry = if matches!(dir, Direction::TD | Direction::TB) {
            Face::Top
        } else {
            Face::Bottom
        };
        let primary_exit = if matches!(dir, Direction::TD | Direction::TB) {
            Face::Bottom
        } else {
            Face::Top
        };

        let mut ef = side_face;
        let mut nf = side_face;
        let mut takeoff_gap: Option<f64> = None;
        let mut landing_gap: Option<f64> = None;

        // R5: If target (or source) is a Diamond whose side vertex is already occupied by a
        // DiamondSideExit (e.g. `Check -> Err` occupies `Check.Right`), route cleanly into the
        // diamond's primary top/bottom face via the clear inter-layer gap!
        if dst.shape == NodeShape::Diamond
            && ctx
                .occupied_diamond_faces
                .contains(&(dst.id.clone(), side_face))
        {
            nf = primary_entry;
            landing_gap = Some(clamp_gap_y(if primary_entry == Face::Top {
                dst.y - 16.0
            } else {
                dst.bottom() + 16.0
            }));
        }
        if src.shape == NodeShape::Diamond
            && ctx
                .occupied_diamond_faces
                .contains(&(src.id.clone(), side_face))
        {
            ef = primary_exit;
            takeoff_gap = Some(clamp_gap_y(if primary_exit == Face::Bottom {
                src.bottom() + 16.0
            } else {
                src.y - 16.0
            }));
        }

        let mut plan = BackEdgePlan {
            exit_face: ef,
            entry_face: nf,
            ch_coord: ch_x,
            is_horiz_flow: false,
            takeoff_gap_coord: takeoff_gap,
            landing_gap_coord: landing_gap,
        };

        let test_start = face_anchor(src, plan.exit_face, 0.0);
        let test_end = face_anchor(dst, plan.entry_face, 0.0);
        let (mut test_pts, _) = build_outer_back_edge_polyline(test_start, test_end, plan);
        let mut hits = ctx
            .scene
            .count_polyline_obstacle_hits(&test_pts, &src.id, &dst.id);

        try_gap_detours(
            ctx,
            &mut plan,
            &mut test_pts,
            &mut hits,
            true,
            [
                (Face::Bottom, clamp_gap_y(src.bottom() + 14.0)),
                (Face::Top, clamp_gap_y(src.y - 14.0)),
            ],
        );
        try_gap_detours(
            ctx,
            &mut plan,
            &mut test_pts,
            &mut hits,
            false,
            [
                (Face::Top, clamp_gap_y(dst.y - 14.0)),
                (Face::Bottom, clamp_gap_y(dst.bottom() + 14.0)),
            ],
        );

        let path_len = polyline_length(&test_pts);
        (plan, hits, wall_penalty, path_len)
    };

    let right_eval = eval_side(true);
    let left_eval = eval_side(false);

    if choose_positive_side(&right_eval, &left_eval, prefer_right) {
        channels
            .right
            .push((y_min, y_max, right_eval.0.ch_coord + half_lbl));
        right_eval.0
    } else {
        channels
            .left
            .push((y_min, y_max, left_eval.0.ch_coord - half_lbl));
        left_eval.0
    }
}

fn plan_horizontal_flow_back_edge(
    ctx: &BackEdgeContext,
    channels: &mut ChannelLedger,
) -> BackEdgePlan {
    let src = ctx.src;
    let dst = ctx.dst;
    let dir = ctx.edge.direction;
    let label_h = ctx.edge.label_height;

    // Horizontal primary flow -> route back-edge in top or bottom outside channel!
    let x_min = src.x.min(dst.x) - 8.0;
    let x_max = src.right().max(dst.right()) + 8.0;

    let mut band_min_y = src.y.min(dst.y);
    let mut band_max_y = src.bottom().max(dst.bottom());
    for n in &ctx.scoped_boxes {
        if n.right() >= x_min && n.x <= x_max {
            band_min_y = band_min_y.min(n.y);
            band_max_y = band_max_y.max(n.bottom());
        }
    }

    let band_mid_y = (band_min_y + band_max_y) * 0.5;
    let avg_y = (src.cy() + dst.cy()) * 0.5;
    // Slight preference for bottom channel when both sides are equally collision-free.
    let prefer_bottom = avg_y >= band_mid_y - 6.0;

    let half_lbl = if label_h > 0.0 {
        label_h * 0.5 + 8.0
    } else {
        0.0
    };
    let base_margin = 26.0 + half_lbl;

    let clamp_gap_x = |gx: f64| -> f64 {
        if let Some(gb) = ctx.grp_box {
            let lo = gb.x + 8.0;
            let hi = gb.right() - 8.0;
            if lo <= hi { gx.clamp(lo, hi) } else { gx }
        } else {
            gx
        }
    };

    let eval_side = |go_bottom: bool| -> (BackEdgePlan, usize, f64, f64) {
        let side_face = if go_bottom { Face::Bottom } else { Face::Top };
        let mut ch_y = if go_bottom {
            let mut y = band_max_y + base_margin;
            for &(cx_min, cx_max, prev_outer) in &channels.bottom {
                if cx_max >= x_min && cx_min <= x_max {
                    y = y.max(prev_outer + 18.0 + half_lbl);
                }
            }
            y
        } else {
            let mut y = band_min_y - base_margin;
            for &(cx_min, cx_max, prev_outer) in &channels.top {
                if cx_max >= x_min && cx_min <= x_max {
                    y = y.min(prev_outer - 18.0 - half_lbl);
                }
            }
            y
        };

        // Keep clear of enclosing subgraph header band & bottom wall!
        let mut wall_penalty = 0.0_f64;
        if let Some(gb) = ctx.grp_box {
            let header_clear = gb.y + GROUP_HEADER_HEIGHT + 10.0;
            if !go_bottom && ch_y < header_clear {
                if band_min_y - header_clear >= 12.0 {
                    ch_y = header_clear;
                } else {
                    wall_penalty += 100.0;
                }
            } else if go_bottom && ch_y > gb.bottom() - 4.0 {
                if (gb.bottom() - 6.0) - band_max_y >= 12.0 {
                    ch_y = gb.bottom() - 6.0;
                } else {
                    wall_penalty += 100.0;
                }
            }
        }

        let primary_entry = if dir == Direction::LR {
            Face::Left
        } else {
            Face::Right
        };
        let primary_exit = if dir == Direction::LR {
            Face::Right
        } else {
            Face::Left
        };

        let mut ef = side_face;
        let mut nf = side_face;
        let mut takeoff_gap: Option<f64> = None;
        let mut landing_gap: Option<f64> = None;

        if dst.shape == NodeShape::Diamond
            && ctx
                .occupied_diamond_faces
                .contains(&(dst.id.clone(), side_face))
        {
            nf = primary_entry;
            landing_gap = Some(clamp_gap_x(if primary_entry == Face::Left {
                dst.x - 16.0
            } else {
                dst.right() + 16.0
            }));
        }
        if src.shape == NodeShape::Diamond
            && ctx
                .occupied_diamond_faces
                .contains(&(src.id.clone(), side_face))
        {
            ef = primary_exit;
            takeoff_gap = Some(clamp_gap_x(if primary_exit == Face::Right {
                src.right() + 16.0
            } else {
                src.x - 16.0
            }));
        }

        let mut plan = BackEdgePlan {
            exit_face: ef,
            entry_face: nf,
            ch_coord: ch_y,
            is_horiz_flow: true,
            takeoff_gap_coord: takeoff_gap,
            landing_gap_coord: landing_gap,
        };

        let test_start = face_anchor(src, plan.exit_face, 0.0);
        let test_end = face_anchor(dst, plan.entry_face, 0.0);
        let (mut test_pts, _) = build_outer_back_edge_polyline(test_start, test_end, plan);
        let mut hits = ctx
            .scene
            .count_polyline_obstacle_hits(&test_pts, &src.id, &dst.id);

        try_gap_detours(
            ctx,
            &mut plan,
            &mut test_pts,
            &mut hits,
            true,
            [
                (Face::Right, clamp_gap_x(src.right() + 14.0)),
                (Face::Left, clamp_gap_x(src.x - 14.0)),
            ],
        );
        try_gap_detours(
            ctx,
            &mut plan,
            &mut test_pts,
            &mut hits,
            false,
            [
                (Face::Left, clamp_gap_x(dst.x - 14.0)),
                (Face::Right, clamp_gap_x(dst.right() + 14.0)),
            ],
        );

        let path_len = polyline_length(&test_pts);
        (plan, hits, wall_penalty, path_len)
    };

    let bottom_eval = eval_side(true);
    let top_eval = eval_side(false);

    if choose_positive_side(&bottom_eval, &top_eval, prefer_bottom) {
        channels
            .bottom
            .push((x_min, x_max, bottom_eval.0.ch_coord + half_lbl));
        bottom_eval.0
    } else {
        channels
            .top
            .push((x_min, x_max, top_eval.0.ch_coord - half_lbl));
        top_eval.0
    }
}

/// If side takeoff or landing is blocked by a same-layer sibling, try stepping through a clear
/// inter-layer gap before heading to / arriving from `plan.ch_coord`.
fn try_gap_detours(
    ctx: &BackEdgeContext,
    plan: &mut BackEdgePlan,
    test_pts: &mut Vec<Point>,
    hits: &mut usize,
    is_takeoff: bool,
    candidates: [(Face, f64); 2],
) {
    if *hits == 0 {
        return;
    }
    let already_detoured = if is_takeoff {
        plan.takeoff_gap_coord.is_some()
    } else {
        plan.landing_gap_coord.is_some()
    };
    if already_detoured {
        return;
    }

    let (seg_a, seg_b) = if is_takeoff {
        let s_anchor = face_anchor(ctx.src, plan.exit_face, 0.0);
        let ch_pt = if plan.is_horiz_flow {
            Point::new(s_anchor.x, plan.ch_coord)
        } else {
            Point::new(plan.ch_coord, s_anchor.y)
        };
        (s_anchor, ch_pt)
    } else {
        let d_anchor = face_anchor(ctx.dst, plan.entry_face, 0.0);
        let ch_pt = if plan.is_horiz_flow {
            Point::new(d_anchor.x, plan.ch_coord)
        } else {
            Point::new(plan.ch_coord, d_anchor.y)
        };
        (ch_pt, d_anchor)
    };

    if !ctx
        .scene
        .segment_pierces_any_obstacle(seg_a, seg_b, &ctx.src.id, &ctx.dst.id)
    {
        return;
    }

    for (cand_f, cand_gap) in candidates {
        let mut cand_plan = *plan;
        if is_takeoff {
            cand_plan.exit_face = cand_f;
            cand_plan.takeoff_gap_coord = Some(cand_gap);
        } else {
            cand_plan.entry_face = cand_f;
            cand_plan.landing_gap_coord = Some(cand_gap);
        }
        let cs = face_anchor(ctx.src, cand_plan.exit_face, 0.0);
        let ce = face_anchor(ctx.dst, cand_plan.entry_face, 0.0);
        let (cpts, _) = build_outer_back_edge_polyline(cs, ce, cand_plan);
        let ch = ctx
            .scene
            .count_polyline_obstacle_hits(&cpts, &ctx.src.id, &ctx.dst.id);
        if ch < *hits {
            *plan = cand_plan;
            *test_pts = cpts;
            *hits = ch;
            if *hits == 0 {
                break;
            }
        }
    }
}

fn choose_positive_side(
    pos: &(BackEdgePlan, usize, f64, f64),
    neg: &(BackEdgePlan, usize, f64, f64),
    prefer_pos: bool,
) -> bool {
    if pos.1 != neg.1 {
        pos.1 < neg.1
    } else if (pos.2 - neg.2).abs() > 1e-3 {
        pos.2 < neg.2
    } else if prefer_pos {
        true
    } else if (pos.3 - neg.3).abs() > 40.0 {
        pos.3 < neg.3
    } else {
        false
    }
}

pub(super) fn build_outer_back_edge_polyline(
    start: Point,
    end: Point,
    plan: BackEdgePlan,
) -> (Vec<Point>, Point) {
    let mut pts = Vec::with_capacity(6);
    pts.push(start);

    if !plan.is_horiz_flow {
        let ch_x = plan.ch_coord;
        let y_start = if let Some(gy) = plan.takeoff_gap_coord {
            pts.push(Point::new(start.x, gy));
            gy
        } else {
            start.y
        };
        pts.push(Point::new(ch_x, y_start));

        let y_end = if let Some(gy) = plan.landing_gap_coord {
            pts.push(Point::new(ch_x, gy));
            pts.push(Point::new(end.x, gy));
            gy
        } else {
            pts.push(Point::new(ch_x, end.y));
            end.y
        };
        pts.push(end);
        let lbl = Point::new(ch_x, (y_start + y_end) * 0.5);
        (pts, lbl)
    } else {
        let ch_y = plan.ch_coord;
        let x_start = if let Some(gx) = plan.takeoff_gap_coord {
            pts.push(Point::new(gx, start.y));
            gx
        } else {
            start.x
        };
        pts.push(Point::new(x_start, ch_y));

        let x_end = if let Some(gx) = plan.landing_gap_coord {
            pts.push(Point::new(gx, ch_y));
            pts.push(Point::new(gx, end.y));
            gx
        } else {
            pts.push(Point::new(end.x, ch_y));
            end.x
        };
        pts.push(end);
        let lbl = Point::new((x_start + x_end) * 0.5, ch_y);
        (pts, lbl)
    }
}
