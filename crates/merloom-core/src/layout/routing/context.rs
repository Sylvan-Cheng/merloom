//! Shared read-only routing context, group hierarchy indexing, and 2D geometry/collision helpers.

use std::collections::{BTreeMap, BTreeSet};

use crate::layout::sugiyama::{LaidOutEdgeMeta, LaidOutGroup};
use crate::text_metrics::{
    FONT_SIZE_GROUP, FONT_WEIGHT_GROUP, GROUP_HEADER_HEIGHT, measure_text_width,
};
use crate::types::{NodeShape, Point};

use super::back_edge::BackEdgePlan;
use super::{RoutedNodeBox, RoutingOptions};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Face {
    Top,
    Bottom,
    Left,
    Right,
}

impl Face {
    pub(super) fn is_vertical(self) -> bool {
        matches!(self, Face::Top | Face::Bottom)
    }

    pub(super) fn is_horizontal(self) -> bool {
        matches!(self, Face::Left | Face::Right)
    }

    pub(super) fn opposite(self) -> Self {
        match self {
            Face::Top => Face::Bottom,
            Face::Bottom => Face::Top,
            Face::Left => Face::Right,
            Face::Right => Face::Left,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Rect {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) w: f64,
    pub(super) h: f64,
}

impl Rect {
    pub(super) fn from_center(cx: f64, cy: f64, w: f64, h: f64) -> Self {
        Self {
            x: cx - w * 0.5,
            y: cy - h * 0.5,
            w,
            h,
        }
    }

    pub(super) fn from_node(n: &RoutedNodeBox, pad: f64) -> Self {
        Self {
            x: n.x - pad,
            y: n.y - pad,
            w: (n.width + pad * 2.0).max(0.0),
            h: (n.height + pad * 2.0).max(0.0),
        }
    }

    pub(super) fn overlaps(&self, other: &Rect) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }

    pub(super) fn overlap_area(&self, other: &Rect) -> f64 {
        let ox = (self.x + self.w).min(other.x + other.w) - self.x.max(other.x);
        let oy = (self.y + self.h).min(other.y + other.h) - self.y.max(other.y);
        if ox > 0.0 && oy > 0.0 { ox * oy } else { 0.0 }
    }

    pub(super) fn contains_point(&self, p: Point) -> bool {
        p.x >= self.x && p.x <= self.x + self.w && p.y >= self.y && p.y <= self.y + self.h
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum EdgeKind {
    SelfLoop,
    OuterBackEdge,
    DiamondSideExit(Face),
    Forward,
}

/// Edge classification, assigned faces, and planned outer back-edge channels from Stage 1.
pub(super) struct EdgePlan<'a> {
    pub(super) edges: &'a [LaidOutEdgeMeta],
    pub(super) kinds: Vec<EdgeKind>,
    pub(super) exit_face: Vec<Face>,
    pub(super) entry_face: Vec<Face>,
    pub(super) back_plans: Vec<Option<BackEdgePlan>>,
}

/// Live start/end anchors for `Forward` edges refined across Stage 3 and vacated-port recentering.
pub(super) struct ForwardEndpoints {
    pub(super) start: Vec<Point>,
    pub(super) end: Vec<Point>,
}

/// Mutable Stage 4 routing results shared across polyline generation, recentering, bowing, and Swiss-grid labels.
pub(super) struct Stage4State {
    pub(super) raw_paths: Vec<Vec<Point>>,
    pub(super) preferred_labels: Vec<Option<Point>>,
    pub(super) actual_exit_face: Vec<Face>,
    pub(super) actual_entry_face: Vec<Face>,
    pub(super) escaped_edges: Vec<bool>,
    pub(super) vacated_faces: BTreeSet<(String, Face)>,
}

/// Shared read-only topology, group hierarchy, and precomputed obstacle geometry for a routing pass.
pub(super) struct RoutingScene<'a> {
    pub(super) nodes: &'a [RoutedNodeBox],
    pub(super) groups: &'a [LaidOutGroup],
    pub(super) node_map: BTreeMap<String, RoutedNodeBox>,
    pub(super) group_boxes: BTreeMap<String, RoutedNodeBox>,
    pub(super) group_labels: BTreeMap<String, String>,
    pub(super) node_ancestors: BTreeMap<String, Vec<String>>,
    pub(super) group_descendants: BTreeMap<String, BTreeSet<String>>,
    pub(super) obstacle_nodes: Vec<(&'a RoutedNodeBox, Rect)>,
    pub(super) real_node_rects: Vec<Rect>,
    pub(super) group_border_segs: Vec<(Point, Point)>,
    pub(super) options: RoutingOptions,
}

impl<'a> RoutingScene<'a> {
    pub(super) fn new(
        nodes: &'a [RoutedNodeBox],
        groups: &'a [LaidOutGroup],
        options: RoutingOptions,
    ) -> Self {
        let mut node_map = BTreeMap::new();
        for n in nodes {
            node_map.insert(n.id.clone(), n.clone());
        }

        let real_node_rects: Vec<Rect> = nodes.iter().map(|n| Rect::from_node(n, 3.0)).collect();
        // Obstacle rects inset by 1px for strict interior penetration detection (R2).
        let obstacle_nodes: Vec<(&'a RoutedNodeBox, Rect)> = nodes
            .iter()
            .map(|n| (n, Rect::from_node(n, -1.0)))
            .collect();

        let mut scene = Self {
            nodes,
            groups,
            node_map,
            group_boxes: BTreeMap::new(),
            group_labels: BTreeMap::new(),
            node_ancestors: BTreeMap::new(),
            group_descendants: BTreeMap::new(),
            obstacle_nodes,
            real_node_rects,
            group_border_segs: Vec::new(),
            options,
        };

        // Single-pass group box registration & hierarchy indexing.
        scene.index_group_level(groups, &[]);

        // Precompute deterministic border segments for all group containers (used in label placement).
        scene.group_border_segs.reserve(scene.group_boxes.len() * 4);
        for gb in scene.group_boxes.values() {
            let tl = Point::new(gb.x, gb.y);
            let tr = Point::new(gb.right(), gb.y);
            let br = Point::new(gb.right(), gb.bottom());
            let bl = Point::new(gb.x, gb.bottom());
            scene.group_border_segs.push((tl, tr));
            scene.group_border_segs.push((bl, br));
            scene.group_border_segs.push((tl, bl));
            scene.group_border_segs.push((tr, br));
        }

        scene
    }

    fn index_group_level(
        &mut self,
        groups: &[LaidOutGroup],
        parent_chain: &[String],
    ) -> BTreeSet<String> {
        let mut all_in_level = BTreeSet::new();
        for g in groups {
            let group_box = RoutedNodeBox {
                id: g.id.clone(),
                x: g.x,
                y: g.y,
                width: g.width,
                height: g.height,
                shape: NodeShape::Rectangle,
                layer: g.layer,
                component: g.component,
                top_inset: 0.0,
            };
            // Register subgraph bounding boxes as fallback endpoints (preserving real layer & component!).
            self.node_map
                .entry(g.id.clone())
                .or_insert_with(|| group_box.clone());
            self.group_boxes.insert(g.id.clone(), group_box);
            self.group_labels.insert(g.id.clone(), g.label.clone());
            // The group itself resides inside `parent_chain` (empty for top-level groups).
            self.node_ancestors
                .insert(g.id.clone(), parent_chain.to_vec());

            // Inner members have `[g.id, ...parent_chain]` (innermost first!).
            let mut child_chain = Vec::with_capacity(parent_chain.len() + 1);
            child_chain.push(g.id.clone());
            child_chain.extend(parent_chain.iter().cloned());

            let mut desc = BTreeSet::new();
            for nid in &g.node_ids {
                self.node_ancestors.insert(nid.clone(), child_chain.clone());
                desc.insert(nid.clone());
            }
            let child_desc = self.index_group_level(&g.children, &child_chain);
            desc.extend(child_desc);
            all_in_level.extend(desc.iter().cloned());
            self.group_descendants.insert(g.id.clone(), desc);
        }
        all_in_level
    }

    pub(super) fn enclosing_group(&self, id: &str) -> Option<&str> {
        self.node_ancestors
            .get(id)
            .and_then(|v| v.first())
            .map(String::as_str)
    }

    /// Iterate `node_ancestors[id]` outermost-first and return the FIRST ancestor group
    /// that is NOT shared with `other_id` (and not equal to `other_id`).
    pub(super) fn outermost_unshared_group(&self, id: &str, other_id: &str) -> Option<&str> {
        let anc = self.node_ancestors.get(id)?;
        let other_anc = self.node_ancestors.get(other_id);
        for gid in anc.iter().rev() {
            let shared =
                gid == other_id || other_anc.is_some_and(|oa| oa.iter().any(|og| og == gid));
            if !shared {
                return Some(gid.as_str());
            }
        }
        None
    }

    pub(super) fn common_enclosing_group(&self, a: &str, b: &str) -> Option<&str> {
        let anc_a = self.node_ancestors.get(a)?;
        let anc_b = self.node_ancestors.get(b)?;
        for ga in anc_a {
            if anc_b.iter().any(|gb| gb == ga) {
                return Some(ga.as_str());
            }
        }
        None
    }

    pub(super) fn group_title_rect(&self, gid: &str) -> Option<Rect> {
        let gb = self.group_boxes.get(gid)?;
        let lbl = self.group_labels.get(gid)?;
        if lbl.is_empty() {
            return None;
        }
        let tw = measure_text_width(lbl, FONT_SIZE_GROUP, FONT_WEIGHT_GROUP);
        Some(Rect {
            x: gb.x + 10.0,
            y: gb.y,
            w: 8.0 + tw,
            h: GROUP_HEADER_HEIGHT,
        })
    }

    pub(super) fn is_excluded_obstacle(&self, obs_id: &str, src_id: &str, dst_id: &str) -> bool {
        if obs_id == src_id || obs_id == dst_id {
            return true;
        }
        if let Some(desc) = self.group_descendants.get(src_id)
            && desc.contains(obs_id)
        {
            return true;
        }
        if let Some(desc) = self.group_descendants.get(dst_id)
            && desc.contains(obs_id)
        {
            return true;
        }
        false
    }

    pub(super) fn segment_pierces_any_obstacle(
        &self,
        a: Point,
        b: Point,
        src_id: &str,
        dst_id: &str,
    ) -> bool {
        for &(node, ref rect) in &self.obstacle_nodes {
            if self.is_excluded_obstacle(&node.id, src_id, dst_id) {
                continue;
            }
            if segment_rect_overlap_len(a, b, rect) > 0.0 {
                return true;
            }
        }
        false
    }

    pub(super) fn polyline_pierces_any_obstacle(
        &self,
        pts: &[Point],
        src_id: &str,
        dst_id: &str,
    ) -> bool {
        for seg in pts.windows(2) {
            if self.segment_pierces_any_obstacle(seg[0], seg[1], src_id, dst_id) {
                return true;
            }
        }
        false
    }

    pub(super) fn count_polyline_obstacle_hits(
        &self,
        pts: &[Point],
        src_id: &str,
        dst_id: &str,
    ) -> usize {
        let mut hits = 0usize;
        for &(node, ref rect) in &self.obstacle_nodes {
            if self.is_excluded_obstacle(&node.id, src_id, dst_id) {
                continue;
            }
            if pts
                .windows(2)
                .any(|seg| segment_rect_overlap_len(seg[0], seg[1], rect) > 0.0)
            {
                hits += 1;
            }
        }
        hits
    }
}

pub(super) fn infer_face_from_point(pt: Point, node: &RoutedNodeBox) -> Face {
    let d_top = (pt.y - node.y).abs();
    let d_bot = (pt.y - node.bottom()).abs();
    let d_left = (pt.x - node.x).abs();
    let d_right = (pt.x - node.right()).abs();
    let mut best = (d_top, Face::Top);
    if d_bot < best.0 {
        best = (d_bot, Face::Bottom);
    }
    if d_left < best.0 {
        best = (d_left, Face::Left);
    }
    if d_right < best.0 {
        best = (d_right, Face::Right);
    }
    best.1
}

/// Exact Liang-Barsky segment-vs-AABB overlap length (`> 0.0` iff segment penetrates rect).
pub(super) fn segment_rect_overlap_len(a: Point, b: Point, r: &Rect) -> f64 {
    if r.w <= 0.0 || r.h <= 0.0 {
        return 0.0;
    }
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let seg_l = dx.hypot(dy);
    if seg_l < 1e-6 {
        return 0.0;
    }
    let mut t0 = 0.0_f64;
    let mut t1 = 1.0_f64;
    let checks = [
        (-dx, a.x - r.x),
        (dx, r.x + r.w - a.x),
        (-dy, a.y - r.y),
        (dy, r.y + r.h - a.y),
    ];
    for (p, q) in checks {
        if p.abs() < 1e-12 {
            if q < 0.0 {
                return 0.0;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                if t > t1 {
                    return 0.0;
                }
                if t > t0 {
                    t0 = t;
                }
            } else {
                if t < t0 {
                    return 0.0;
                }
                if t < t1 {
                    t1 = t;
                }
            }
        }
    }
    if t1 > t0 + 1e-6 {
        (t1 - t0) * seg_l
    } else {
        0.0
    }
}

/// Proper orthogonal segment intersection test (excludes shared endpoints and collinear overlaps).
pub(super) fn segments_properly_cross(a1: Point, a2: Point, b1: Point, b2: Point) -> bool {
    let eps = 0.5;
    let a_horiz = (a1.y - a2.y).abs() < 1e-3;
    let a_vert = (a1.x - a2.x).abs() < 1e-3;
    let b_horiz = (b1.y - b2.y).abs() < 1e-3;
    let b_vert = (b1.x - b2.x).abs() < 1e-3;

    if a_horiz && b_vert {
        let ax_lo = a1.x.min(a2.x);
        let ax_hi = a1.x.max(a2.x);
        let by_lo = b1.y.min(b2.y);
        let by_hi = b1.y.max(b2.y);
        b1.x > ax_lo + eps && b1.x < ax_hi - eps && a1.y > by_lo + eps && a1.y < by_hi - eps
    } else if a_vert && b_horiz {
        let bx_lo = b1.x.min(b2.x);
        let bx_hi = b1.x.max(b2.x);
        let ay_lo = a1.y.min(a2.y);
        let ay_hi = a1.y.max(a2.y);
        a1.x > bx_lo + eps && a1.x < bx_hi - eps && b1.y > ay_lo + eps && b1.y < ay_hi - eps
    } else {
        false
    }
}

pub(super) fn seg_len(a: Point, b: Point) -> f64 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    (dx * dx + dy * dy).sqrt()
}

pub(super) fn polyline_length(pts: &[Point]) -> f64 {
    pts.windows(2).map(|w| seg_len(w[0], w[1])).sum()
}

/// Remove consecutive duplicate points and redundant collinear interior points.
pub fn simplify_polyline(points: Vec<Point>) -> Vec<Point> {
    if points.len() <= 2 {
        return points;
    }

    // 1. Deduplicate near-identical consecutive points.
    let mut dedup: Vec<Point> = Vec::with_capacity(points.len());
    for p in points {
        if let Some(&last) = dedup.last()
            && (p.x - last.x).abs() < 0.05
            && (p.y - last.y).abs() < 0.05
        {
            continue;
        }
        dedup.push(p);
    }
    if dedup.len() <= 2 {
        return dedup;
    }

    // 2. Drop strictly collinear interior vertices.
    let mut out: Vec<Point> = Vec::with_capacity(dedup.len());
    out.push(dedup[0]);
    for i in 1..dedup.len() - 1 {
        let a = *out.last().unwrap();
        let b = dedup[i];
        let c = dedup[i + 1];
        let same_x = (a.x - b.x).abs() < 0.05 && (b.x - c.x).abs() < 0.05;
        let same_y = (a.y - b.y).abs() < 0.05 && (b.y - c.y).abs() < 0.05;
        if !(same_x || same_y) {
            out.push(b);
        }
    }
    out.push(*dedup.last().unwrap());
    out
}
