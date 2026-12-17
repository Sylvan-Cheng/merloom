//! Pure-Rust Sugiyama layered graph layout engine.
//!
//! Deterministic, zero-dependency hierarchical layout supporting:
//! - Cycle breaking via deterministic DFS back-edge reversal
//! - Longest-path rank assignment with source rank tightening
//! - Virtual (dummy) nodes for multi-layer forward edges (with label width reservation)
//! - Multi-sweep barycenter crossing minimization + adjacent pairwise swap refinement
//! - Exact O(k) Pool-Adjacent-Violators (PAV) constrained barycenter coordinate assignment
//!   (mathematically guaranteeing zero node overlaps!)
//! - Recursive compound subgraph layout with per-subgraph `Direction` overrides
//! - Disconnected component packing and symmetric bounding-box normalization

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::text_metrics::{
    FONT_SIZE_GROUP, FONT_WEIGHT_GROUP, GROUP_HEADER_CONTENT_PAD, GROUP_HEADER_HEIGHT,
    measure_multiline_text,
};
use crate::types::{Direction, Point};

/// Internal horizontal/bottom margin inside a subgraph container box.
pub const SUBGRAPH_PAD_SIDE: f64 = 16.0;
pub const SUBGRAPH_PAD_BOTTOM: f64 = 16.0;
/// Top padding inside a subgraph box = header band + clearance before first child.
pub const SUBGRAPH_PAD_TOP: f64 = GROUP_HEADER_HEIGHT + GROUP_HEADER_CONTENT_PAD;

/// Input specification for a leaf node in the Sugiyama layout engine.
#[derive(Debug, Clone)]
pub struct LayoutNodeInput {
    pub id: String,
    pub width: f64,
    pub height: f64,
    pub order: usize,
}

/// Input specification for a directed edge.
#[derive(Debug, Clone)]
pub struct LayoutEdgeInput {
    pub index: usize,
    pub source: String,
    pub target: String,
    pub label_width: f64,
    pub label_height: f64,
}

/// Input specification for a hierarchical subgraph / namespace container.
#[derive(Debug, Clone)]
pub struct LayoutGroupInput {
    pub id: String,
    pub label: String,
    pub node_ids: Vec<String>,
    pub children: Vec<LayoutGroupInput>,
    pub direction: Option<Direction>,
}

/// Tunable spacing & direction configuration.
#[derive(Debug, Clone, Copy)]
pub struct LayoutConfig {
    pub direction: Direction,
    pub node_spacing: f64,
    pub layer_spacing: f64,
    pub component_spacing: f64,
    pub padding: f64,
}

impl Default for LayoutConfig {
    fn default() -> Self {
        Self {
            direction: Direction::TD,
            node_spacing: 28.0,
            layer_spacing: 48.0,
            component_spacing: 32.0,
            padding: 40.0,
        }
    }
}

/// Positioned node emitted by the Sugiyama layout engine.
#[derive(Debug, Clone)]
pub struct LaidOutNode {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub layer: usize,
    pub component: usize,
}

/// Edge layout metadata emitted by the Sugiyama layout engine.
#[derive(Debug, Clone)]
pub struct LaidOutEdgeMeta {
    pub index: usize,
    pub source: String,
    pub target: String,
    pub is_self_loop: bool,
    pub is_reversed: bool,
    /// Intermediate dummy node center coordinates in original `source -> target` order.
    pub waypoints: Vec<Point>,
    pub label_width: f64,
    pub label_height: f64,
    /// Effective flow direction of the scope containing this edge.
    pub direction: Direction,
}

/// Positioned subgraph / group container.
#[derive(Debug, Clone)]
pub struct LaidOutGroup {
    pub id: String,
    pub label: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub layer: usize,
    pub component: usize,
    /// Direct leaf node IDs owned by this group (used by routing for scoped back-edges).
    pub node_ids: Vec<String>,
    pub children: Vec<LaidOutGroup>,
}

/// Complete Sugiyama layout output (prior to final edge polyline routing).
#[derive(Debug, Clone)]
pub struct SugiyamaLayout {
    pub nodes: Vec<LaidOutNode>,
    pub edges: Vec<LaidOutEdgeMeta>,
    pub groups: Vec<LaidOutGroup>,
}

/// Run the full deterministic Sugiyama layered layout on a (possibly hierarchical) graph.
pub fn layout_graph(
    nodes: &[LayoutNodeInput],
    edges: &[LayoutEdgeInput],
    groups: &[LayoutGroupInput],
    config: &LayoutConfig,
) -> SugiyamaLayout {
    layout_graph_with_diamonds(nodes, edges, groups, config, &BTreeSet::new())
}

/// Run the full deterministic Sugiyama layered layout with diamond-shape awareness so diamond
/// decision fan-outs reserve clean horizontal/vertical clearance past their side vertices.
pub fn layout_graph_with_diamonds(
    nodes: &[LayoutNodeInput],
    edges: &[LayoutEdgeInput],
    groups: &[LayoutGroupInput],
    config: &LayoutConfig,
    diamond_ids: &BTreeSet<String>,
) -> SugiyamaLayout {
    if nodes.is_empty() && groups.is_empty() {
        return SugiyamaLayout {
            nodes: Vec::new(),
            edges: Vec::new(),
            groups: Vec::new(),
        };
    }

    let node_map: BTreeMap<String, &LayoutNodeInput> =
        nodes.iter().map(|n| (n.id.clone(), n)).collect();

    // Assign each leaf node to its innermost containing subgraph (deduplicated).
    let mut node_owner: BTreeMap<String, String> = BTreeMap::new();
    let mut all_group_ids: BTreeSet<String> = BTreeSet::new();
    for g in groups {
        assign_node_owners(g, &mut node_owner, &mut all_group_ids);
    }

    let top_node_ids: Vec<String> = nodes
        .iter()
        .filter(|n| !node_owner.contains_key(&n.id) && !all_group_ids.contains(&n.id))
        .map(|n| n.id.clone())
        .collect();

    let scope_ctx = ScopeCtx {
        all_edges: edges,
        node_map: &node_map,
        node_owner: &node_owner,
        diamond_ids,
        config,
    };
    let empty_affinity: BTreeMap<String, f64> = BTreeMap::new();
    let scope_result = layout_scope(
        &scope_ctx,
        &top_node_ids,
        groups,
        edges,
        &empty_affinity,
        config.direction,
    );

    let mut out_nodes = scope_result.nodes;
    let mut out_edges = scope_result.edges;
    let mut out_groups = scope_result.groups;

    // Sort edges back into original declaration order for determinism.
    out_edges.sort_by_key(|e| e.index);

    // Apply symmetric padding normalization across all nodes, groups, and dummy waypoints.
    normalize_layout_bounds(
        &mut out_nodes,
        &mut out_groups,
        &mut out_edges,
        config.padding,
    );

    SugiyamaLayout {
        nodes: out_nodes,
        edges: out_edges,
        groups: out_groups,
    }
}

fn assign_node_owners(
    group: &LayoutGroupInput,
    owner: &mut BTreeMap<String, String>,
    group_ids: &mut BTreeSet<String>,
) {
    group_ids.insert(group.id.clone());
    for nid in &group.node_ids {
        owner.insert(nid.clone(), group.id.clone());
    }
    for child in &group.children {
        assign_node_owners(child, owner, group_ids);
    }
}

fn collect_subtree_ids(
    group: &LayoutGroupInput,
    node_owner: &BTreeMap<String, String>,
    out_ids: &mut BTreeSet<String>,
) {
    out_ids.insert(group.id.clone());
    for nid in &group.node_ids {
        if node_owner.get(nid).map(String::as_str) == Some(group.id.as_str()) {
            out_ids.insert(nid.clone());
        }
    }
    for child in &group.children {
        collect_subtree_ids(child, node_owner, out_ids);
    }
}

struct ScopeResult {
    nodes: Vec<LaidOutNode>,
    edges: Vec<LaidOutEdgeMeta>,
    groups: Vec<LaidOutGroup>,
    /// True iff this scope's OWN direct edges (`flat_result.edges`) contain a reversed back-edge
    /// or self-loop (strictly excluding grandchild edges nested inside child groups).
    direct_has_return: bool,
    direct_return_lbl_w: f64,
    direct_return_lbl_h: f64,
}

struct ScopeCtx<'a> {
    all_edges: &'a [LayoutEdgeInput],
    node_map: &'a BTreeMap<String, &'a LayoutNodeInput>,
    node_owner: &'a BTreeMap<String, String>,
    diamond_ids: &'a BTreeSet<String>,
    config: &'a LayoutConfig,
}

fn layout_scope(
    ctx: &ScopeCtx<'_>,
    direct_node_ids: &[String],
    child_groups: &[LayoutGroupInput],
    scope_edges: &[LayoutEdgeInput],
    scope_affinity: &BTreeMap<String, f64>,
    direction: Direction,
) -> ScopeResult {
    // 1. Recursively lay out each child group so it becomes a single non-overlapping super-node.
    let mut group_member_sets: Vec<BTreeSet<String>> = Vec::with_capacity(child_groups.len());
    let mut member_to_group_idx: BTreeMap<String, usize> = BTreeMap::new();

    for (gi, g) in child_groups.iter().enumerate() {
        let mut set = BTreeSet::new();
        collect_subtree_ids(g, ctx.node_owner, &mut set);
        for id in &set {
            member_to_group_idx.insert(id.clone(), gi);
        }
        group_member_sets.push(set);
    }

    let mut group_internal_edges: Vec<Vec<LayoutEdgeInput>> = vec![Vec::new(); child_groups.len()];
    let mut parent_edges: Vec<LayoutEdgeInput> = Vec::new();

    for e in scope_edges {
        let sg = member_to_group_idx.get(&e.source).copied();
        let tg = member_to_group_idx.get(&e.target).copied();
        match (sg, tg) {
            (Some(s), Some(t)) if s == t => {
                group_internal_edges[s].push(e.clone());
            }
            _ => {
                parent_edges.push(e.clone());
            }
        }
    }

    struct BuiltChildGroup {
        group_id: String,
        label: String,
        width: f64,
        height: f64,
        order: usize,
        direct_node_ids: Vec<String>,
        cross_affinity: f64,
        nodes: Vec<LaidOutNode>,
        edges: Vec<LaidOutEdgeMeta>,
        children: Vec<LaidOutGroup>,
    }

    let mut built_groups: Vec<BuiltChildGroup> = Vec::with_capacity(child_groups.len());
    for (gi, g) in child_groups.iter().enumerate() {
        let child_dir = g.direction.unwrap_or(direction);
        let child_direct_nodes: Vec<String> = g
            .node_ids
            .iter()
            .filter(|nid| {
                ctx.node_owner.get(*nid).map(String::as_str) == Some(g.id.as_str())
                    && ctx.node_map.contains_key(*nid)
            })
            .cloned()
            .collect();

        // Preserve minimum declaration order among members for deterministic placement.
        let min_order = group_member_sets[gi]
            .iter()
            .filter_map(|id| ctx.node_map.get(id).map(|n| n.order))
            .min()
            .unwrap_or(usize::MAX / 2 + gi);

        let child_affinity = compute_child_affinity(
            ctx.all_edges,
            &group_member_sets[gi],
            scope_affinity,
            direction,
            child_dir,
        );

        let mut sub = layout_scope(
            ctx,
            &child_direct_nodes,
            &g.children,
            &group_internal_edges[gi],
            &child_affinity,
            child_dir,
        );

        let (box_w, box_h) = wrap_child_group_box(&g.label, child_dir, &mut sub);

        let group_aff_sum: f64 = group_member_sets[gi]
            .iter()
            .filter_map(|id| scope_affinity.get(id).copied())
            .sum();

        built_groups.push(BuiltChildGroup {
            group_id: g.id.clone(),
            label: g.label.clone(),
            width: box_w,
            height: box_h,
            order: min_order,
            direct_node_ids: child_direct_nodes,
            cross_affinity: group_aff_sum,
            nodes: sub.nodes,
            edges: sub.edges,
            children: sub.groups,
        });
    }

    // 2. Build flat layout items for the current scope (direct leaf nodes + super-nodes).
    let mut flat_items: Vec<FlatItem> = Vec::new();
    let mut item_id_to_idx: BTreeMap<String, usize> = BTreeMap::new();

    for nid in direct_node_ids {
        if let Some(n) = ctx.node_map.get(nid) {
            let idx = flat_items.len();
            item_id_to_idx.insert(n.id.clone(), idx);
            flat_items.push(FlatItem {
                id: n.id.clone(),
                width: n.width.max(1.0),
                height: n.height.max(1.0),
                order: n.order,
                is_diamond: ctx.diamond_ids.contains(&n.id),
                cross_affinity: scope_affinity.get(&n.id).copied().unwrap_or(0.0),
                group_slot: None,
            });
        }
    }

    for (gi, bg) in built_groups.iter().enumerate() {
        let idx = flat_items.len();
        item_id_to_idx.insert(bg.group_id.clone(), idx);
        flat_items.push(FlatItem {
            id: bg.group_id.clone(),
            width: bg.width.max(1.0),
            height: bg.height.max(1.0),
            order: bg.order,
            is_diamond: false,
            cross_affinity: bg.cross_affinity,
            group_slot: Some(gi),
        });
    }

    // Map any node/subgraph ID in this scope to its flat item index.
    let resolve_item = |id: &str| -> Option<usize> {
        if let Some(&idx) = item_id_to_idx.get(id) {
            return Some(idx);
        }
        if let Some(&gi) = member_to_group_idx.get(id) {
            return item_id_to_idx.get(&built_groups[gi].group_id).copied();
        }
        None
    };

    let mut flat_edges: Vec<FlatEdge> = Vec::new();
    for e in &parent_edges {
        if let (Some(src), Some(dst)) = (resolve_item(&e.source), resolve_item(&e.target)) {
            flat_edges.push(FlatEdge {
                orig_index: e.index,
                orig_source: e.source.clone(),
                orig_target: e.target.clone(),
                src_item: src,
                dst_item: dst,
                label_width: e.label_width,
                label_height: e.label_height,
            });
        }
    }

    let flat_result = layout_flat_graph(&flat_items, &flat_edges, direction, ctx.config);

    // 3. Reconstruct global nodes, groups, and edges by translating child groups to their placed positions.
    let mut out_nodes: Vec<LaidOutNode> = Vec::new();
    let mut out_edges: Vec<LaidOutEdgeMeta> = Vec::new();
    let mut out_groups: Vec<LaidOutGroup> = Vec::new();

    for (idx, item) in flat_items.iter().enumerate() {
        let placed = &flat_result.items[idx];
        if let Some(gi) = item.group_slot {
            let bg = &mut built_groups[gi];
            translate_all(
                &mut bg.nodes,
                &mut bg.children,
                &mut bg.edges,
                placed.x,
                placed.y,
            );
            out_nodes.extend(std::mem::take(&mut bg.nodes));
            out_edges.extend(std::mem::take(&mut bg.edges));
            out_groups.push(LaidOutGroup {
                id: bg.group_id.clone(),
                label: bg.label.clone(),
                x: placed.x,
                y: placed.y,
                width: bg.width,
                height: bg.height,
                layer: placed.layer,
                component: placed.component,
                node_ids: std::mem::take(&mut bg.direct_node_ids),
                children: std::mem::take(&mut bg.children),
            });
        } else {
            out_nodes.push(LaidOutNode {
                id: item.id.clone(),
                x: placed.x,
                y: placed.y,
                width: item.width,
                height: item.height,
                layer: placed.layer,
                component: placed.component,
            });
        }
    }

    let mut direct_has_return = false;
    let mut direct_return_lbl_w = 0.0_f64;
    let mut direct_return_lbl_h = 0.0_f64;
    for e in &flat_result.edges {
        if e.is_reversed || e.is_self_loop {
            direct_has_return = true;
            direct_return_lbl_w = direct_return_lbl_w.max(e.label_width);
            direct_return_lbl_h = direct_return_lbl_h.max(e.label_height);
        }
    }

    out_edges.extend(flat_result.edges);

    ScopeResult {
        nodes: out_nodes,
        edges: out_edges,
        groups: out_groups,
        direct_has_return,
        direct_return_lbl_w,
        direct_return_lbl_h,
    }
}

/// Compute cross-axis boundary affinity for child subgraphs whose flow axis is orthogonal
/// to the parent scope (e.g., an `LR` subgraph inside a `TD` graph) so exiting edges do not
/// pierce sibling nodes inside the subgraph.
fn compute_child_affinity(
    all_edges: &[LayoutEdgeInput],
    member_set: &BTreeSet<String>,
    scope_affinity: &BTreeMap<String, f64>,
    parent_dir: Direction,
    child_dir: Direction,
) -> BTreeMap<String, f64> {
    let mut child_affinity: BTreeMap<String, f64> = BTreeMap::new();
    if child_dir.is_horizontal() != parent_dir.is_horizontal() {
        let parent_sign = if parent_dir.is_reversed() { -1.0 } else { 1.0 };
        for e in all_edges {
            let s_in = member_set.contains(&e.source);
            let t_in = member_set.contains(&e.target);
            if s_in && !t_in {
                *child_affinity.entry(e.source.clone()).or_insert(0.0) += parent_sign;
            } else if t_in && !s_in {
                *child_affinity.entry(e.target.clone()).or_insert(0.0) -= parent_sign;
            }
        }
    } else {
        // Same primary axis: inherit any parent cross-axis affinity for members of this group.
        for id in member_set {
            if let Some(&aff) = scope_affinity.get(id) {
                child_affinity.insert(id.clone(), aff);
            }
        }
    }
    child_affinity
}

fn wrap_child_group_box(label: &str, child_dir: Direction, sub: &mut ScopeResult) -> (f64, f64) {
    let header_metrics = if label.is_empty() {
        None
    } else {
        Some(measure_multiline_text(
            label,
            FONT_SIZE_GROUP,
            FONT_WEIGHT_GROUP,
        ))
    };
    let min_header_w = header_metrics
        .as_ref()
        .map(|m| m.width + 28.0)
        .unwrap_or(80.0);

    if sub.nodes.is_empty() && sub.groups.is_empty() {
        return (min_header_w.max(100.0), SUBGRAPH_PAD_TOP + 28.0);
    }

    let (min_x, min_y, max_x, max_y) = compute_raw_bounds(&sub.nodes, &sub.groups, &sub.edges);
    let content_w = (max_x - min_x).max(0.0);
    let content_h = (max_y - min_y).max(0.0);

    // Reserve extra internal margin ONLY when this subgraph's OWN direct scope contains
    // internal back-edges or self-loops (preventing cascading margin bloat across nested
    // ancestor containers). Vertical subgraphs default return channels to the right side,
    // so reserve side padding asymmetrically.
    let (extra_left, extra_right, extra_top, extra_bottom) = if sub.direct_has_return {
        if child_dir.is_horizontal() {
            (
                0.0,
                0.0,
                34.0 + sub.direct_return_lbl_h,
                34.0 + sub.direct_return_lbl_h,
            )
        } else {
            (10.0, 26.0 + sub.direct_return_lbl_w, 10.0, 14.0)
        }
    } else {
        (0.0, 0.0, 0.0, 0.0)
    };

    let pad_left = SUBGRAPH_PAD_SIDE + extra_left;
    let pad_right = SUBGRAPH_PAD_SIDE + extra_right;
    let pad_top = SUBGRAPH_PAD_TOP + extra_top;
    let pad_bottom = SUBGRAPH_PAD_BOTTOM + extra_bottom;

    let total_w = (content_w + pad_left + pad_right).max(min_header_w);
    let total_h = content_h + pad_top + pad_bottom;

    // Center content horizontally inside remaining slack if the header widened the box.
    let extra_x = (total_w - pad_left - pad_right - content_w).max(0.0) / 2.0;
    let dx = pad_left + extra_x - min_x;
    let dy = pad_top - min_y;
    translate_all(&mut sub.nodes, &mut sub.groups, &mut sub.edges, dx, dy);
    (total_w, total_h)
}

// ============================================================================
// Flat Sugiyama Engine (connected components + 7 steps)
// ============================================================================

#[derive(Debug, Clone)]
struct FlatItem {
    id: String,
    width: f64,
    height: f64,
    order: usize,
    is_diamond: bool,
    cross_affinity: f64,
    group_slot: Option<usize>,
}

#[derive(Debug, Clone)]
struct FlatEdge {
    orig_index: usize,
    orig_source: String,
    orig_target: String,
    src_item: usize,
    dst_item: usize,
    label_width: f64,
    label_height: f64,
}

#[derive(Debug, Clone, Copy, Default)]
struct PlacedFlatItem {
    x: f64,
    y: f64,
    layer: usize,
    component: usize,
}

struct FlatLayoutResult {
    items: Vec<PlacedFlatItem>,
    edges: Vec<LaidOutEdgeMeta>,
}

fn layout_flat_graph(
    items: &[FlatItem],
    edges: &[FlatEdge],
    direction: Direction,
    config: &LayoutConfig,
) -> FlatLayoutResult {
    let n = items.len();
    if n == 0 {
        return FlatLayoutResult {
            items: Vec::new(),
            edges: Vec::new(),
        };
    }

    // Partition into connected components (undirected connectivity).
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for e in edges {
        if e.src_item != e.dst_item {
            adj[e.src_item].push(e.dst_item);
            adj[e.dst_item].push(e.src_item);
        }
    }

    // Visit components in ascending item.order for strict determinism.
    let mut order_indices: Vec<usize> = (0..n).collect();
    order_indices.sort_by_key(|&i| (items[i].order, i));

    let mut visited = vec![false; n];
    let mut components: Vec<Vec<usize>> = Vec::new();
    for &start in &order_indices {
        if visited[start] {
            continue;
        }
        let mut comp = Vec::new();
        let mut queue = VecDeque::new();
        visited[start] = true;
        queue.push_back(start);
        while let Some(u) = queue.pop_front() {
            comp.push(u);
            for &v in &adj[u] {
                if !visited[v] {
                    visited[v] = true;
                    queue.push_back(v);
                }
            }
        }
        comp.sort_by_key(|&i| (items[i].order, i));
        components.push(comp);
    }

    let mut placed_items = vec![PlacedFlatItem::default(); n];
    let mut all_edges: Vec<LaidOutEdgeMeta> = Vec::with_capacity(edges.len());

    // Lay out each connected component in canonical (cross, rank) space and pack along cross axis.
    let mut cross_cursor = 0.0_f64;
    let mut max_rank_extent = 0.0_f64;

    // Store canonical positions so we can apply direction transform globally at the end.
    let mut canon_cross = vec![0.0_f64; n];
    let mut canon_rank = vec![0.0_f64; n];
    let mut edge_canon_waypoints: Vec<(LaidOutEdgeMeta, Vec<(f64, f64)>)> =
        Vec::with_capacity(edges.len());

    let is_horiz = direction.is_horizontal();
    let rank_size_of = |i: usize| -> f64 {
        if is_horiz {
            items[i].width
        } else {
            items[i].height
        }
    };

    for (comp_id, comp) in components.iter().enumerate() {
        let mut global_to_local: BTreeMap<usize, usize> = BTreeMap::new();
        for (li, &gi) in comp.iter().enumerate() {
            global_to_local.insert(gi, li);
        }

        let comp_edges: Vec<&FlatEdge> = edges
            .iter()
            .filter(|e| global_to_local.contains_key(&e.src_item))
            .collect();

        let comp_layout = layout_single_component(
            comp,
            &comp_edges,
            &global_to_local,
            items,
            direction,
            config,
        );

        // Shift component so its min_cross starts at cross_cursor and min_rank starts at 0.
        let shift_cross = cross_cursor - comp_layout.min_cross;
        let shift_rank = -comp_layout.min_rank;

        for (li, &gi) in comp.iter().enumerate() {
            canon_cross[gi] = comp_layout.node_cross[li] + shift_cross;
            canon_rank[gi] = comp_layout.node_rank[li] + shift_rank;
            placed_items[gi].layer = comp_layout.node_layer[li];
            placed_items[gi].component = comp_id;
        }

        for (meta, wps) in comp_layout.edges {
            let shifted_wps = wps
                .into_iter()
                .map(|(c, r)| (c + shift_cross, r + shift_rank))
                .collect();
            edge_canon_waypoints.push((meta, shifted_wps));
        }

        let comp_cross_span = (comp_layout.max_cross - comp_layout.min_cross).max(0.0);
        let comp_rank_span = (comp_layout.max_rank - comp_layout.min_rank).max(0.0);
        cross_cursor += comp_cross_span + config.component_spacing;
        max_rank_extent = max_rank_extent.max(comp_rank_span);
    }

    let total_rank = max_rank_extent;

    // Step 6: Direction transform from canonical (cross, rank) to (x, y).
    for i in 0..n {
        let c = canon_cross[i];
        let r = canon_rank[i];
        let rh = rank_size_of(i);
        let (x, y) = match direction {
            Direction::TD | Direction::TB => (c, r),
            Direction::BT => (c, total_rank - r - rh),
            Direction::LR => (r, c),
            Direction::RL => (total_rank - r - rh, c),
        };
        placed_items[i].x = x;
        placed_items[i].y = y;
    }

    for (mut meta, wps) in edge_canon_waypoints {
        meta.waypoints = wps
            .into_iter()
            .map(|(c, r)| match direction {
                Direction::TD | Direction::TB => Point::new(c, r),
                Direction::BT => Point::new(c, total_rank - r),
                Direction::LR => Point::new(r, c),
                Direction::RL => Point::new(total_rank - r, c),
            })
            .collect();
        all_edges.push(meta);
    }

    FlatLayoutResult {
        items: placed_items,
        edges: all_edges,
    }
}

struct ComponentLayout {
    /// Top-left cross coordinate for each local node.
    node_cross: Vec<f64>,
    /// Top-left rank coordinate for each local node.
    node_rank: Vec<f64>,
    node_layer: Vec<usize>,
    /// Edge metadata paired with canonical `(center_cross, center_rank)` dummy waypoints.
    edges: Vec<(LaidOutEdgeMeta, Vec<(f64, f64)>)>,
    min_cross: f64,
    max_cross: f64,
    min_rank: f64,
    max_rank: f64,
}

#[derive(Debug, Clone)]
struct DagEdge {
    edge_pos: usize,
    dag_src: usize,
    dag_dst: usize,
    is_reversed: bool,
    label_cross: f64,
    label_rank: f64,
}

#[derive(Debug, Clone)]
struct LayeredNode {
    /// `Some(local_idx)` for real nodes, `None` for dummy waypoints.
    real_node: Option<usize>,
    cross_size: f64,
    rank_size: f64,
    order_hint: usize,
    layer: usize,
    is_diamond: bool,
    cross_affinity: f64,
}

struct CycleBreakResult {
    dag_edges: Vec<DagEdge>,
    is_self_loop: Vec<bool>,
    edge_reversed: Vec<bool>,
}

struct RankAssignment {
    rank: Vec<usize>,
    num_layers: usize,
}

struct LayeredGraph {
    lnodes: Vec<LayeredNode>,
    edge_dummies: Vec<Vec<usize>>,
    adj_down: Vec<Vec<(usize, f64)>>,
    adj_up: Vec<Vec<(usize, f64)>>,
}

struct AssignedCoords {
    center_cross: Vec<f64>,
    layer_thickness: Vec<f64>,
    layer_rank_start: Vec<f64>,
}

fn layout_single_component(
    comp: &[usize],
    comp_edges: &[&FlatEdge],
    global_to_local: &BTreeMap<usize, usize>,
    items: &[FlatItem],
    direction: Direction,
    config: &LayoutConfig,
) -> ComponentLayout {
    let n = comp.len();
    let is_horiz = direction.is_horizontal();

    // Single-node fast path.
    if n == 1 {
        let it = &items[comp[0]];
        let (cw, rh) = if is_horiz {
            (it.height, it.width)
        } else {
            (it.width, it.height)
        };
        let edges_out = comp_edges
            .iter()
            .map(|e| {
                (
                    LaidOutEdgeMeta {
                        index: e.orig_index,
                        source: e.orig_source.clone(),
                        target: e.orig_target.clone(),
                        is_self_loop: e.src_item == e.dst_item,
                        is_reversed: false,
                        waypoints: Vec::new(),
                        label_width: e.label_width,
                        label_height: e.label_height,
                        direction,
                    },
                    Vec::new(),
                )
            })
            .collect();
        return ComponentLayout {
            node_cross: vec![0.0],
            node_rank: vec![0.0],
            node_layer: vec![0],
            edges: edges_out,
            min_cross: 0.0,
            max_cross: cw,
            min_rank: 0.0,
            max_rank: rh,
        };
    }

    // Step 1: Cycle breaking via deterministic DFS back-edge reversal.
    let cycles = break_cycles_dfs(comp, comp_edges, global_to_local, items, is_horiz);

    // Step 2: Longest-path rank assignment + source rank tightening.
    let ranks = assign_ranks(comp, &cycles.dag_edges, items);

    // Step 3: Dummy / virtual nodes for multi-layer forward edges.
    let graph = insert_dummy_nodes(
        comp,
        items,
        &cycles.dag_edges,
        comp_edges.len(),
        &ranks.rank,
        is_horiz,
    );

    // Step 4: Crossing minimization (barycenter sweeps + pairwise swap).
    let layers = minimize_crossings(
        &graph.lnodes,
        &graph.adj_down,
        &graph.adj_up,
        ranks.num_layers,
    );

    // Step 5: Coordinate assignment (constrained barycenter with exact O(k) PAV + rank spacing).
    let coords = assign_coordinates(
        &graph,
        &layers,
        &cycles.dag_edges,
        &ranks.rank,
        is_horiz,
        config,
    );

    let mut node_cross = vec![0.0_f64; n];
    let mut node_rank = vec![0.0_f64; n];
    let mut node_layer = vec![0usize; n];

    let mut min_cross = f64::INFINITY;
    let mut max_cross = f64::NEG_INFINITY;
    let mut min_rank = f64::INFINITY;
    let mut max_rank = f64::NEG_INFINITY;

    for (l, layer) in layers.iter().enumerate() {
        for &u in layer {
            let ln = &graph.lnodes[u];
            let c_top_left = coords.center_cross[u] - ln.cross_size * 0.5;
            let r_top_left =
                coords.layer_rank_start[l] + (coords.layer_thickness[l] - ln.rank_size) * 0.5;

            min_cross = min_cross.min(c_top_left);
            max_cross = max_cross.max(c_top_left + ln.cross_size);
            min_rank = min_rank.min(r_top_left);
            max_rank = max_rank.max(r_top_left + ln.rank_size);

            if let Some(real_idx) = ln.real_node {
                node_cross[real_idx] = c_top_left;
                node_rank[real_idx] = r_top_left;
                node_layer[real_idx] = l;
            }
        }
    }

    if !min_cross.is_finite() {
        min_cross = 0.0;
        max_cross = 0.0;
        min_rank = 0.0;
        max_rank = 0.0;
    }

    // Build edge metadata & canonical dummy waypoint centers.
    let mut edges_out = Vec::with_capacity(comp_edges.len());
    for (ei, e) in comp_edges.iter().enumerate() {
        let mut wps: Vec<(f64, f64)> = graph.edge_dummies[ei]
            .iter()
            .map(|&d_idx| {
                let dl = graph.lnodes[d_idx].layer;
                let rc = coords.layer_rank_start[dl] + coords.layer_thickness[dl] * 0.5;
                (coords.center_cross[d_idx], rc)
            })
            .collect();
        if cycles.edge_reversed[ei] {
            wps.reverse();
        }
        edges_out.push((
            LaidOutEdgeMeta {
                index: e.orig_index,
                source: e.orig_source.clone(),
                target: e.orig_target.clone(),
                is_self_loop: cycles.is_self_loop[ei],
                is_reversed: cycles.edge_reversed[ei],
                waypoints: Vec::new(),
                label_width: e.label_width,
                label_height: e.label_height,
                direction,
            },
            wps,
        ));
    }

    ComponentLayout {
        node_cross,
        node_rank,
        node_layer,
        edges: edges_out,
        min_cross,
        max_cross,
        min_rank,
        max_rank,
    }
}

/// Step 1: Cycle breaking via deterministic iterative DFS back-edge reversal.
fn break_cycles_dfs(
    comp: &[usize],
    comp_edges: &[&FlatEdge],
    global_to_local: &BTreeMap<usize, usize>,
    items: &[FlatItem],
    is_horiz: bool,
) -> CycleBreakResult {
    let n = comp.len();
    let mut out_adj: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n]; // (dst, comp_edge_pos)
    let mut in_deg = vec![0usize; n];
    let mut out_deg = vec![0usize; n];
    let mut is_self_loop = vec![false; comp_edges.len()];

    for (ei, e) in comp_edges.iter().enumerate() {
        let u = global_to_local[&e.src_item];
        let v = global_to_local[&e.dst_item];
        if u == v {
            is_self_loop[ei] = true;
            continue;
        }
        out_adj[u].push((v, ei));
        out_deg[u] += 1;
        in_deg[v] += 1;
    }

    // Prefer zero-indegree sources first, then nodes with outgoing edges in declaration order
    // so pure cycles (`A -> B -> {C, D}; D -.-> A`) root at entry node `A` rather than a
    // higher-outdegree downstream diamond `B`.
    let mut dfs_roots: Vec<usize> = (0..n).collect();
    dfs_roots.sort_by_key(|&u| {
        let is_source = if in_deg[u] == 0 { 0usize } else { 1usize };
        let has_out = if out_deg[u] > 0 { 0usize } else { 1usize };
        (is_source, has_out, items[comp[u]].order, u)
    });

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum VisitState {
        Unvisited,
        Visiting,
        Visited,
    }

    let mut state = vec![VisitState::Unvisited; n];
    let mut edge_reversed = vec![false; comp_edges.len()];

    // Iterative DFS to guarantee zero stack overflow even on deep graphs.
    for root in dfs_roots {
        if state[root] != VisitState::Unvisited {
            continue;
        }
        state[root] = VisitState::Visiting;
        let mut stack: Vec<(usize, usize)> = vec![(root, 0)];
        while let Some((u, next_idx)) = stack.last_mut() {
            let u_val = *u;
            if *next_idx < out_adj[u_val].len() {
                let (v, ei) = out_adj[u_val][*next_idx];
                *next_idx += 1;
                match state[v] {
                    VisitState::Unvisited => {
                        state[v] = VisitState::Visiting;
                        stack.push((v, 0));
                    }
                    VisitState::Visiting => {
                        // Back-edge to ancestor -> reverse in DAG!
                        edge_reversed[ei] = true;
                    }
                    VisitState::Visited => {}
                }
            } else {
                state[u_val] = VisitState::Visited;
                stack.pop();
            }
        }
    }

    let mut dag_edges: Vec<DagEdge> = Vec::new();
    for (ei, e) in comp_edges.iter().enumerate() {
        if is_self_loop[ei] {
            continue;
        }
        let u = global_to_local[&e.src_item];
        let v = global_to_local[&e.dst_item];
        let (dag_src, dag_dst) = if edge_reversed[ei] { (v, u) } else { (u, v) };
        let (label_cross, label_rank) = if is_horiz {
            (e.label_height, e.label_width)
        } else {
            (e.label_width, e.label_height)
        };
        dag_edges.push(DagEdge {
            edge_pos: ei,
            dag_src,
            dag_dst,
            is_reversed: edge_reversed[ei],
            label_cross,
            label_rank,
        });
    }

    CycleBreakResult {
        dag_edges,
        is_self_loop,
        edge_reversed,
    }
}

/// Step 2: Longest-path rank assignment with deterministic Kahn order and source rank tightening.
fn assign_ranks(comp: &[usize], dag_edges: &[DagEdge], items: &[FlatItem]) -> RankAssignment {
    let n = comp.len();
    let mut dag_out: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut dag_in_count = vec![0usize; n];
    for de in dag_edges {
        dag_out[de.dag_src].push(de.dag_dst);
        dag_in_count[de.dag_dst] += 1;
    }

    // Deterministic Kahn topological order using BTreeSet keyed by (order, local_idx).
    let mut ready: BTreeSet<(usize, usize)> = BTreeSet::new();
    for u in 0..n {
        if dag_in_count[u] == 0 {
            ready.insert((items[comp[u]].order, u));
        }
    }
    let mut topo: Vec<usize> = Vec::with_capacity(n);
    let mut rem_in = dag_in_count.clone();
    while let Some((_, u)) = ready.pop_first() {
        topo.push(u);
        for &v in &dag_out[u] {
            rem_in[v] -= 1;
            if rem_in[v] == 0 {
                ready.insert((items[comp[v]].order, v));
            }
        }
    }
    // Defensive fallback if anything wasn't pushed (should be impossible on a DAG).
    if topo.len() < n {
        let in_topo: BTreeSet<usize> = topo.iter().copied().collect();
        for u in 0..n {
            if !in_topo.contains(&u) {
                topo.push(u);
            }
        }
    }

    let mut rank = vec![0usize; n];
    for &u in &topo {
        for &v in &dag_out[u] {
            if rank[v] < rank[u] + 1 {
                rank[v] = rank[u] + 1;
            }
        }
    }

    // Pull pure-source nodes (zero incoming DAG edges) down to `min_out_rank - 1`
    // so side entry nodes sit cleanly beside the layer just before their target.
    for &u in topo.iter().rev() {
        if dag_in_count[u] == 0 && !dag_out[u].is_empty() {
            let min_dst = dag_out[u].iter().map(|&v| rank[v]).min().unwrap_or(1);
            if min_dst > 1 {
                rank[u] = min_dst - 1;
            }
        }
    }

    // Normalize ranks to start at 0.
    let min_r = rank.iter().copied().min().unwrap_or(0);
    if min_r > 0 {
        for r in &mut rank {
            *r -= min_r;
        }
    }
    let num_layers = rank.iter().copied().max().unwrap_or(0) + 1;

    RankAssignment { rank, num_layers }
}

/// Step 3: Insert dummy / virtual nodes for multi-layer forward edges and build layered adjacency.
fn insert_dummy_nodes(
    comp: &[usize],
    items: &[FlatItem],
    dag_edges: &[DagEdge],
    num_comp_edges: usize,
    rank: &[usize],
    is_horiz: bool,
) -> LayeredGraph {
    let n = comp.len();
    let mut lnodes: Vec<LayeredNode> = Vec::with_capacity(n + dag_edges.len());
    for li in 0..n {
        let it = &items[comp[li]];
        let (cross_size, rank_size) = if is_horiz {
            (it.height, it.width)
        } else {
            (it.width, it.height)
        };
        lnodes.push(LayeredNode {
            real_node: Some(li),
            cross_size,
            rank_size,
            order_hint: it.order,
            layer: rank[li],
            is_diamond: it.is_diamond,
            cross_affinity: it.cross_affinity,
        });
    }

    // Track per-edge dummy chains (in source -> target order) and layered adjacency for crossing minimization.
    let mut edge_dummies: Vec<Vec<usize>> = vec![Vec::new(); num_comp_edges];
    // Directed edges between adjacent layers `(u_lnode, v_lnode, weight)`.
    let mut adj_down: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
    let mut adj_up: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];

    let add_layer_edge = |u: usize,
                          v: usize,
                          w: f64,
                          adj_down: &mut Vec<Vec<(usize, f64)>>,
                          adj_up: &mut Vec<Vec<(usize, f64)>>| {
        adj_down[u].push((v, w));
        adj_up[v].push((u, w));
    };

    for de in dag_edges {
        // Reversed back-edges spanning >= 2 layers are routed cleanly around the outside channel
        // by `routing.rs`, so we don't pollute internal layers with dummy nodes for them!
        let span = rank[de.dag_dst].saturating_sub(rank[de.dag_src]);
        if de.is_reversed && span >= 2 {
            continue;
        }
        if span == 0 {
            continue;
        }
        if span == 1 {
            add_layer_edge(de.dag_src, de.dag_dst, 1.0, &mut adj_down, &mut adj_up);
        } else {
            // Forward long edge: insert `span - 1` dummy nodes at intermediate layers.
            let num_dummies = span - 1;
            let label_dummy_idx = num_dummies / 2;
            let mut prev = de.dag_src;
            let src_hint = items[comp[de.dag_src]].order;

            for step in 0..num_dummies {
                let d_layer = rank[de.dag_src] + 1 + step;
                let d_idx = lnodes.len();
                // Reserve clean lane width on the middle dummy node if this edge has a label!
                let d_cross = if step == label_dummy_idx && de.label_cross > 0.0 {
                    (de.label_cross + 16.0).max(20.0)
                } else {
                    16.0
                };
                let d_rank = if step == label_dummy_idx && de.label_rank > 0.0 {
                    (de.label_rank + 10.0).max(8.0)
                } else {
                    8.0
                };

                lnodes.push(LayeredNode {
                    real_node: None,
                    cross_size: d_cross,
                    rank_size: d_rank,
                    order_hint: src_hint,
                    layer: d_layer,
                    is_diamond: false,
                    cross_affinity: 0.0,
                });
                adj_down.push(Vec::new());
                adj_up.push(Vec::new());

                // Give dummy-to-dummy segments higher weight so multi-layer edges stay straight!
                let seg_weight = if step == 0 { 1.2 } else { 2.5 };
                add_layer_edge(prev, d_idx, seg_weight, &mut adj_down, &mut adj_up);
                edge_dummies[de.edge_pos].push(d_idx);
                prev = d_idx;
            }
            add_layer_edge(prev, de.dag_dst, 1.2, &mut adj_down, &mut adj_up);
        }
    }

    // Boost 1-to-1 chain edges (out_deg == 1 && in_deg == 1) from 1.0 to 2.2 so main vertical /
    // horizontal spines (e.g. `Build -> Test`) align straight without drift.
    for down in adj_down.iter_mut().take(n) {
        if down.len() == 1 {
            let (v, w) = down[0];
            if v < n && adj_up[v].len() == 1 && (w - 1.0).abs() < 1e-6 {
                down[0].1 = 2.2;
                adj_up[v][0].1 = 2.2;
            }
        }
    }

    LayeredGraph {
        lnodes,
        edge_dummies,
        adj_down,
        adj_up,
    }
}

/// Step 4: Crossing minimization via alternating barycenter sweeps and pairwise swap refinement.
fn minimize_crossings(
    lnodes: &[LayeredNode],
    adj_down: &[Vec<(usize, f64)>],
    adj_up: &[Vec<(usize, f64)>],
    num_layers: usize,
) -> Vec<Vec<usize>> {
    let mut layers: Vec<Vec<usize>> = vec![Vec::new(); num_layers];
    for (idx, ln) in lnodes.iter().enumerate() {
        layers[ln.layer].push(idx);
    }
    let affinities: Vec<f64> = lnodes.iter().map(|ln| ln.cross_affinity).collect();
    for layer in &mut layers {
        layer.sort_by(|&a, &b| {
            affinities[a]
                .total_cmp(&affinities[b])
                .then_with(|| lnodes[a].order_hint.cmp(&lnodes[b].order_hint))
                .then_with(|| a.cmp(&b))
        });
    }

    let mut pos_in_layer = vec![0usize; lnodes.len()];
    refresh_positions(&layers, &mut pos_in_layer);

    let mut best_layers = layers.clone();
    let mut best_crossings = count_total_crossings(&layers, adj_down, &pos_in_layer);

    if num_layers >= 2 {
        for sweep in 0..8 {
            if sweep % 2 == 0 {
                // Forward sweep: top -> bottom
                for layer in layers.iter_mut().skip(1) {
                    barycenter_sort_layer(layer, adj_up, &pos_in_layer, &affinities);
                    refresh_layer_positions(layer, &mut pos_in_layer);
                }
            } else {
                // Backward sweep: bottom -> top
                for layer in layers.iter_mut().rev().skip(1) {
                    barycenter_sort_layer(layer, adj_down, &pos_in_layer, &affinities);
                    refresh_layer_positions(layer, &mut pos_in_layer);
                }
            }

            // Adjacent pairwise transpose pass across all layers (also breaks 0-crossing ties by affinity).
            transpose_refine(
                &mut layers,
                adj_down,
                adj_up,
                &affinities,
                &mut pos_in_layer,
            );

            let c = count_total_crossings(&layers, adj_down, &pos_in_layer);
            if c < best_crossings {
                best_crossings = c;
                best_layers = layers.clone();
                if best_crossings == 0 {
                    break;
                }
            }
        }
    }

    best_layers
}

/// Step 5: Assign cross-axis and rank-axis coordinates for all layered nodes.
fn assign_coordinates(
    graph: &LayeredGraph,
    layers: &[Vec<usize>],
    dag_edges: &[DagEdge],
    rank: &[usize],
    is_horiz: bool,
    config: &LayoutConfig,
) -> AssignedCoords {
    let center_cross = assign_cross_coordinates(graph, layers, dag_edges, rank, is_horiz, config);
    let (layer_thickness, layer_rank_start) = assign_rank_coordinates(
        &graph.lnodes,
        layers,
        dag_edges,
        rank,
        &center_cross,
        is_horiz,
        config.layer_spacing,
    );
    AssignedCoords {
        center_cross,
        layer_thickness,
        layer_rank_start,
    }
}

fn assign_cross_coordinates(
    graph: &LayeredGraph,
    layers: &[Vec<usize>],
    dag_edges: &[DagEdge],
    rank: &[usize],
    is_horiz: bool,
    config: &LayoutConfig,
) -> Vec<f64> {
    let num_layers = layers.len();
    let total_lnodes = graph.lnodes.len();
    let mut center_cross = vec![0.0_f64; total_lnodes];

    // Identify pure dangling tails (single-parent leaves / isolated 1-node hanging chains)
    // so leaf-asymmetry never ratchets sibling branches off-center (e.g. `完成 -> [*]` vs `失败`).
    let mut is_pure_dangling_tail = vec![false; total_lnodes];
    for l in (0..num_layers).rev() {
        let single_in_layer = layers[l].len() == 1;
        for &u in &layers[l] {
            if graph.adj_up[u].len() == 1
                && (graph.adj_down[u].is_empty()
                    || (single_in_layer
                        && graph.adj_down[u].len() == 1
                        && is_pure_dangling_tail[graph.adj_down[u][0].0]))
            {
                is_pure_dangling_tail[u] = true;
            }
        }
    }

    // Precompute incoming label width per real node (to give sibling labeled edges breathing room).
    let mut max_in_label_cross = vec![0.0_f64; total_lnodes];
    for de in dag_edges {
        if !de.is_reversed && rank[de.dag_dst] == rank[de.dag_src] + 1 && de.label_cross > 0.0 {
            let cur = max_in_label_cross[de.dag_dst];
            if de.label_cross > cur {
                max_in_label_cross[de.dag_dst] = de.label_cross;
            }
        }
    }

    let layer_min_dists = compute_layer_min_dists(
        graph,
        layers,
        &max_in_label_cross,
        is_horiz,
        config.node_spacing,
    );

    // Initial placement: pack each layer tightly and center around x = 0.
    for (l_idx, layer) in layers.iter().enumerate() {
        if layer.is_empty() {
            continue;
        }
        let mut cursor = 0.0_f64;
        center_cross[layer[0]] = 0.0;
        for i in 1..layer.len() {
            cursor += layer_min_dists[l_idx][i - 1];
            center_cross[layer[i]] = cursor;
        }
        let left_edge = center_cross[layer[0]] - graph.lnodes[layer[0]].cross_size * 0.5;
        let last = *layer.last().unwrap();
        let right_edge = center_cross[last] + graph.lnodes[last].cross_size * 0.5;
        let mid = (left_edge + right_edge) * 0.5;
        for &u in layer {
            center_cross[u] -= mid;
        }
    }

    if num_layers >= 2 {
        relax_cross_pav(
            graph,
            layers,
            &layer_min_dists,
            &is_pure_dangling_tail,
            &mut center_cross,
        );
        polish_linear_chains(
            graph,
            layers,
            &layer_min_dists,
            &is_pure_dangling_tail,
            &mut center_cross,
        );
        align_uniform_column_grids(
            &graph.lnodes,
            &graph.adj_down,
            layers,
            &layer_min_dists,
            &max_in_label_cross,
            &mut center_cross,
        );
    }

    center_cross
}

fn compute_layer_min_dists(
    graph: &LayeredGraph,
    layers: &[Vec<usize>],
    max_in_label_cross: &[f64],
    is_horiz: bool,
    node_spacing: f64,
) -> Vec<Vec<f64>> {
    let lnodes = &graph.lnodes;
    let adj_up = &graph.adj_up;
    let adj_down = &graph.adj_down;

    layers
        .iter()
        .map(|layer| {
            let mut dists = Vec::with_capacity(layer.len().saturating_sub(1));
            for pair in layer.windows(2) {
                let a = pair[0];
                let b = pair[1];
                let both_dummy = lnodes[a].real_node.is_none() && lnodes[b].real_node.is_none();
                let mut sep = if both_dummy {
                    (node_spacing * 0.75).max(16.0)
                } else {
                    node_spacing
                };
                // If adjacent nodes in the same layer both receive labeled edges from above in TD,
                // add a modest extra gap so their edge labels don't squeeze against each other.
                if !is_horiz && max_in_label_cross[a] > 0.0 && max_in_label_cross[b] > 0.0 {
                    let avg_lbl = (max_in_label_cross[a] + max_in_label_cross[b]) * 0.5;
                    let avg_box = (lnodes[a].cross_size + lnodes[b].cross_size) * 0.5;
                    let needed = (avg_lbl - avg_box + 20.0).clamp(0.0, 48.0);
                    sep = sep.max(node_spacing + needed * 0.5);
                }
                let mut d = (lnodes[a].cross_size + lnodes[b].cross_size) * 0.5 + sep + 1e-4;

                // R5: When a diamond decision node fans out to adjacent children in the next layer,
                // widen their separation so both children sit cleanly outside the diamond's side vertices
                // (>= 18px past vertex, accounting for multi-inport shifts like `Test -> Fix` + `Err -> Fix`).
                for &(p, _) in &adj_up[a] {
                    if lnodes[p].is_diamond && adj_up[b].iter().any(|&(pb, _)| pb == p) {
                        let distinct_fanout = adj_down[p]
                            .iter()
                            .map(|&(dst, _)| dst)
                            .collect::<BTreeSet<_>>()
                            .len();
                        let diamond_needed = if distinct_fanout == 2 {
                            let multi_a = if adj_up[a].len() >= 2 { 18.0 } else { 0.0 };
                            let multi_b = if adj_up[b].len() >= 2 { 18.0 } else { 0.0 };
                            lnodes[p].cross_size + 40.0 + multi_a + multi_b
                        } else {
                            lnodes[p].cross_size * 0.5 + 32.0
                        };
                        d = d.max(diamond_needed + 1e-4);
                    }
                }
                dists.push(d);
            }
            dists
        })
        .collect()
}

/// Iterative top-down / bottom-up PAV relaxation for crisp balanced symmetry.
fn relax_cross_pav(
    graph: &LayeredGraph,
    layers: &[Vec<usize>],
    layer_min_dists: &[Vec<f64>],
    is_pure_dangling_tail: &[bool],
    center_cross: &mut [f64],
) {
    let num_layers = layers.len();
    let lnodes = &graph.lnodes;
    let adj_up = &graph.adj_up;
    let adj_down = &graph.adj_down;

    let mut targets = Vec::new();
    let mut weights = Vec::new();

    for iter in 0..24 {
        let blend_both = iter >= 10;

        // Top-down pass
        for l in 1..num_layers {
            let layer = &layers[l];
            if layer.is_empty() {
                continue;
            }
            targets.clear();
            weights.clear();
            for &u in layer {
                let eff_down: &[(usize, f64)] = if !blend_both
                    || (!adj_up[u].is_empty()
                        && adj_down[u].len() == 1
                        && is_pure_dangling_tail[adj_down[u][0].0])
                {
                    &[]
                } else {
                    &adj_down[u]
                };
                let (t, w) = desired_cross_target(
                    u,
                    &adj_up[u],
                    eff_down,
                    center_cross,
                    lnodes[u].real_node.is_none(),
                );
                targets.push(t);
                weights.push(w);
            }
            let solved = pav_project(&targets, &weights, &layer_min_dists[l]);
            for (i, &u) in layer.iter().enumerate() {
                center_cross[u] = solved[i];
            }
        }

        // Bottom-up pass
        for l in (0..num_layers - 1).rev() {
            let layer = &layers[l];
            if layer.is_empty() {
                continue;
            }
            targets.clear();
            weights.clear();
            for &u in layer {
                let ignore_down = !adj_up[u].is_empty()
                    && adj_down[u].len() == 1
                    && is_pure_dangling_tail[adj_down[u][0].0];
                let eff_down: &[(usize, f64)] = if ignore_down { &[] } else { &adj_down[u] };
                let (t, w) = desired_cross_target(
                    u,
                    eff_down,
                    if blend_both { &adj_up[u] } else { &[] },
                    center_cross,
                    lnodes[u].real_node.is_none(),
                );
                targets.push(t);
                weights.push(w);
            }
            let solved = pav_project(&targets, &weights, &layer_min_dists[l]);
            for (i, &u) in layer.iter().enumerate() {
                center_cross[u] = solved[i];
            }
        }
    }
}

/// Straighten single-node and multi-branch 1->1 linear chains along shared rails whenever
/// minimum inter-node separation against adjacent neighbors is preserved.
fn polish_linear_chains(
    graph: &LayeredGraph,
    layers: &[Vec<usize>],
    layer_min_dists: &[Vec<f64>],
    is_pure_dangling_tail: &[bool],
    center_cross: &mut [f64],
) {
    let num_layers = layers.len();
    let lnodes = &graph.lnodes;
    let adj_up = &graph.adj_up;
    let adj_down = &graph.adj_down;

    // Single-node chain alignment polish: eliminate residual sub-pixel / few-pixel lag
    // on linear chains (e.g. `[*] -> 空闲 -> 处理中`) so vertical connectors drop ruler-straight!
    for layer in layers.iter().rev().skip(1) {
        if layer.len() == 1 {
            let u = layer[0];
            if adj_down[u].len() == 1 && adj_up[u].len() <= 1 {
                let child = adj_down[u][0].0;
                center_cross[u] = center_cross[child];
            }
        }
    }
    for layer in layers.iter().skip(1) {
        if layer.len() == 1 {
            let u = layer[0];
            if adj_up[u].len() == 1 && adj_down[u].is_empty() {
                let parent = adj_up[u][0].0;
                center_cross[u] = center_cross[parent];
            }
        }
    }

    // Multi-branch 1->1 linear chain alignment pass (bottom-up then top-down):
    // Straighten pure 1->1 chain links (`adj_up[c].len() == 1` and `adj_down[p].len() == 1`)
    // in both directions so wider/taller mid-chain nodes (e.g. a `PostgreSQL` cylinder)
    // propagate their required cross-axis rail cleanly both upstream and downstream whenever
    // `layer_min_dists[l]` is satisfied against adjacent neighbors.
    for l in (0..num_layers - 1).rev() {
        let layer = &layers[l];
        let len = layer.len();
        if len == 0 {
            continue;
        }
        for pass in 0..2 {
            let mut changed = false;
            for step in 0..len {
                let ord = if pass == 0 { step } else { len - 1 - step };
                let p = layer[ord];
                if adj_down[p].len() != 1 || adj_up[p].len() > 1 {
                    continue;
                }
                let c = adj_down[p][0].0;
                if adj_up[c].len() != 1 || is_pure_dangling_tail[c] {
                    continue;
                }
                let desired = center_cross[c];
                let ok_left = ord == 0
                    || desired - center_cross[layer[ord - 1]] >= layer_min_dists[l][ord - 1] - 1e-6;
                let ok_right = ord + 1 == len
                    || center_cross[layer[ord + 1]] - desired >= layer_min_dists[l][ord] - 1e-6;
                if ok_left && ok_right && (center_cross[p] - desired).abs() > 1e-6 {
                    center_cross[p] = desired;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }
    for l in 1..num_layers {
        let layer = &layers[l];
        let len = layer.len();
        if len == 0 {
            continue;
        }
        for pass in 0..2 {
            let mut changed = false;
            for step in 0..len {
                let ord = if pass == 0 { step } else { len - 1 - step };
                let u = layer[ord];
                if adj_up[u].len() != 1 {
                    continue;
                }
                // Keep branching decision diamonds centered over their children's side exits.
                if lnodes[u].is_diamond && adj_down[u].len() >= 2 {
                    continue;
                }
                let p = adj_up[u][0].0;
                if adj_down[p].len() != 1 {
                    continue;
                }
                let desired = center_cross[p];
                let ok_left = ord == 0
                    || desired - center_cross[layer[ord - 1]] >= layer_min_dists[l][ord - 1] - 1e-6;
                let ok_right = ord + 1 == len
                    || center_cross[layer[ord + 1]] - desired >= layer_min_dists[l][ord] - 1e-6;
                if ok_left && ok_right && (center_cross[u] - desired).abs() > 1e-6 {
                    center_cross[u] = desired;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }
}

/// Align consecutive uniform-count densely connected real layers onto a shared k-column grid
/// so layered meshes form crisp columns and same-column edges drop straight.
fn align_uniform_column_grids(
    lnodes: &[LayeredNode],
    adj_down: &[Vec<(usize, f64)>],
    layers: &[Vec<usize>],
    layer_min_dists: &[Vec<f64>],
    max_in_label_cross: &[f64],
    center_cross: &mut [f64],
) {
    let num_layers = layers.len();
    let mut run_start = 0usize;
    while run_start < num_layers {
        let k = layers[run_start].len();
        let layer_eligible = |l: usize| -> bool {
            layers[l].len() == k
                && k >= 2
                && layers[l].iter().all(|&u| {
                    lnodes[u].real_node.is_some()
                        && !lnodes[u].is_diamond
                        && max_in_label_cross[u] == 0.0
                })
        };
        if !layer_eligible(run_start) {
            run_start += 1;
            continue;
        }
        let mut run_end = run_start;
        while run_end + 1 < num_layers && layer_eligible(run_end + 1) {
            let edge_count: usize = layers[run_end].iter().map(|&u| adj_down[u].len()).sum();
            // Strictly require cross-connections (`> k`) so pure 1->1 parallel chains
            // remain governed by the 1->1 chain alignment pass above.
            if edge_count <= k {
                break;
            }
            run_end += 1;
        }
        if run_end > run_start {
            let mut col_steps = vec![0.0_f64; k - 1];
            for min_dists in &layer_min_dists[run_start..=run_end] {
                for (step, &d) in col_steps.iter_mut().zip(min_dists.iter()) {
                    *step = step.max(d);
                }
            }
            let mut col_x = vec![0.0_f64; k];
            for c in 0..k - 1 {
                col_x[c + 1] = col_x[c] + col_steps[c];
            }
            // Preserve the run's existing visual midpoint so it stays balanced with any
            // upstream/downstream layers outside this run.
            let mut old_mid_sum = 0.0_f64;
            let mut max_left_half = 0.0_f64;
            let mut max_right_half = 0.0_f64;
            for layer in &layers[run_start..=run_end] {
                let first = layer[0];
                let last = layer[k - 1];
                let l_edge = center_cross[first] - lnodes[first].cross_size * 0.5;
                let r_edge = center_cross[last] + lnodes[last].cross_size * 0.5;
                old_mid_sum += (l_edge + r_edge) * 0.5;
                max_left_half = max_left_half.max(lnodes[first].cross_size * 0.5);
                max_right_half = max_right_half.max(lnodes[last].cross_size * 0.5);
            }
            let target_mid = old_mid_sum / ((run_end - run_start + 1) as f64);
            let new_mid = ((col_x[0] - max_left_half) + (col_x[k - 1] + max_right_half)) * 0.5;
            let shift = target_mid - new_mid;
            for x in &mut col_x {
                *x += shift;
            }
            for layer in &layers[run_start..=run_end] {
                for (&u, &cx) in layer.iter().zip(col_x.iter()) {
                    center_cross[u] = cx;
                }
            }
        }
        run_start = run_end + 1;
    }
}

/// Compute rank-axis (Y in TD, X in LR) layer thicknesses and start offsets with label-,
/// congestion-, fan-out-, and parallel-edge-aware inter-layer gaps.
fn assign_rank_coordinates(
    lnodes: &[LayeredNode],
    layers: &[Vec<usize>],
    dag_edges: &[DagEdge],
    rank: &[usize],
    center_cross: &[f64],
    is_horiz: bool,
    layer_spacing: f64,
) -> (Vec<f64>, Vec<f64>) {
    let num_layers = layers.len();
    let mut layer_thickness = vec![0.0_f64; num_layers];
    for (l, layer) in layers.iter().enumerate() {
        for &u in layer {
            layer_thickness[l] = layer_thickness[l].max(lnodes[u].rank_size);
        }
    }

    let num_gaps = num_layers.saturating_sub(1);
    let mut layer_gap = vec![layer_spacing; num_gaps];
    let mut gap_events: Vec<Vec<(f64, i32)>> = vec![Vec::new(); num_gaps];
    #[derive(Default)]
    struct FanoutStats {
        targets: BTreeSet<usize>,
        labeled_targets: BTreeSet<usize>,
        max_lbl_rank: f64,
    }
    #[derive(Default)]
    struct ParallelLabelStats {
        count: usize,
        has_fwd_lbl: bool,
        has_rev_lbl: bool,
        max_lbl_rank: f64,
    }
    let mut src_fanout: BTreeMap<(usize, usize), FanoutStats> = BTreeMap::new();
    let mut parallel_labeled: BTreeMap<(usize, usize, usize), ParallelLabelStats> = BTreeMap::new();

    for de in dag_edges {
        let r_src = rank[de.dag_src];
        let r_dst = rank[de.dag_dst];
        if r_dst != r_src + 1 {
            continue;
        }
        if de.label_rank > 0.0 {
            // Guarantee edge label pills + arrowheads have crisp breathing room on both sides!
            let pad = if is_horiz { 28.0 } else { 36.0 };
            let needed = de.label_rank + pad;
            if needed > layer_gap[r_src] {
                layer_gap[r_src] = needed;
            }
            let par = parallel_labeled
                .entry((r_src, de.dag_src, de.dag_dst))
                .or_default();
            par.count += 1;
            if de.is_reversed {
                par.has_rev_lbl = true;
            } else {
                par.has_fwd_lbl = true;
            }
            par.max_lbl_rank = par.max_lbl_rank.max(de.label_rank);
        }

        let fan = src_fanout.entry((r_src, de.dag_src)).or_default();
        fan.targets.insert(de.dag_dst);
        if de.label_rank > 0.0 {
            fan.labeled_targets.insert(de.dag_dst);
            fan.max_lbl_rank = fan.max_lbl_rank.max(de.label_rank);
        }

        let cu = center_cross[de.dag_src];
        let cv = center_cross[de.dag_dst];
        if (cu - cv).abs() > 4.0 {
            let c_min = cu.min(cv);
            let c_max = cu.max(cv);
            gap_events[r_src].push((c_min - 3.0, 1));
            gap_events[r_src].push((c_max + 3.0, -1));
        }
    }

    // 1. Congestion-aware corridor expansion: 1D sweep-line finds maximum concurrent
    //    cross-axis tracks between `(l, l+1)` and expands `layer_gap[l]` to fit all tracks
    //    cleanly without crushing arrowheads or slicing neighboring stems.
    for (l, events) in gap_events.iter_mut().enumerate() {
        if events.is_empty() {
            continue;
        }
        events.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
        let mut cur = 0i32;
        let mut max_concurrent = 0usize;
        for &(_, delta) in events.iter() {
            cur += delta;
            if cur > 0 {
                max_concurrent = max_concurrent.max(cur as usize);
            }
        }
        if max_concurrent >= 2 {
            let needed = 2.0 * (10.0 + 6.0) + ((max_concurrent - 1) as f64) * 9.0 + 8.0;
            layer_gap[l] = layer_gap[l].max(needed);
        }
    }

    // 2. Fan-out labeled headroom: when a source fans out to >= 3 distinct labeled targets,
    //    reserve extra headroom (~84px in TD) so monotone river buses sit cleanly above a single
    //    unified Swiss-grid row of label pills + arrowheads.
    for (&(l, _), fan) in &src_fanout {
        if fan.labeled_targets.len() >= 3 && fan.max_lbl_rank > 0.0 {
            layer_gap[l] = layer_gap[l].max(fan.max_lbl_rank + 64.0);
        } else if fan.targets.len() >= 3 && fan.max_lbl_rank > 0.0 {
            layer_gap[l] = layer_gap[l].max(fan.max_lbl_rank + 54.0);
        }
    }

    // 3. Parallel labeled multi-edges & 2-cycles: ensure generous rank-axis room for bowed rails
    //    and bidirectional labeled 2-cycle legs (e.g. `Check <-> Fix` in RL).
    for (&(l, _, _), par) in &parallel_labeled {
        if par.has_fwd_lbl && par.has_rev_lbl {
            layer_gap[l] = layer_gap[l].max(par.max_lbl_rank + 62.0);
        } else if par.count >= 2 {
            layer_gap[l] = layer_gap[l].max(par.max_lbl_rank + 48.0);
        }
    }

    let mut layer_rank_start = vec![0.0_f64; num_layers];
    for l in 1..num_layers {
        layer_rank_start[l] = layer_rank_start[l - 1] + layer_thickness[l - 1] + layer_gap[l - 1];
    }

    (layer_thickness, layer_rank_start)
}

fn desired_cross_target(
    u: usize,
    primary_neighbors: &[(usize, f64)],
    secondary_neighbors: &[(usize, f64)],
    center_cross: &[f64],
    is_dummy: bool,
) -> (f64, f64) {
    let mut weighted_pos = 0.0_f64;
    let mut total_w = 0.0_f64;

    for &(nb, w) in primary_neighbors {
        weighted_pos += center_cross[nb] * w;
        total_w += w;
    }
    for &(nb, w) in secondary_neighbors {
        weighted_pos += center_cross[nb] * (w * 0.85);
        total_w += w * 0.85;
    }

    if total_w > 0.0 {
        let node_priority = if is_dummy { 1.5 } else { 1.0 };
        (weighted_pos / total_w, node_priority + total_w * 0.25)
    } else {
        (center_cross[u], 0.5)
    }
}

/// Exact O(k) Pool-Adjacent-Violators (isotonic regression) projection onto
/// `x[i+1] - x[i] >= min_dist[i]` minimizing weighted L2 distance to `targets`.
fn pav_project(targets: &[f64], weights: &[f64], min_dists: &[f64]) -> Vec<f64> {
    let k = targets.len();
    if k == 0 {
        return Vec::new();
    }
    if k == 1 {
        return vec![targets[0]];
    }

    let mut prefix = vec![0.0_f64; k];
    for i in 1..k {
        prefix[i] = prefix[i - 1] + min_dists[i - 1];
    }

    struct Block {
        start: usize,
        end: usize,
        weighted_sum: f64,
        total_weight: f64,
    }
    impl Block {
        fn value(&self) -> f64 {
            self.weighted_sum / self.total_weight
        }
    }

    let mut stack: Vec<Block> = Vec::with_capacity(k);
    for i in 0..k {
        let shifted = targets[i] - prefix[i];
        let w = weights[i].max(1e-6);
        stack.push(Block {
            start: i,
            end: i,
            weighted_sum: shifted * w,
            total_weight: w,
        });
        while stack.len() >= 2 {
            let len = stack.len();
            if stack[len - 2].value() > stack[len - 1].value() {
                let last = stack.pop().unwrap();
                let prev = stack.last_mut().unwrap();
                prev.end = last.end;
                prev.weighted_sum += last.weighted_sum;
                prev.total_weight += last.total_weight;
            } else {
                break;
            }
        }
    }

    let mut out = vec![0.0_f64; k];
    for b in stack {
        let v = b.value();
        for i in b.start..=b.end {
            out[i] = v + prefix[i];
        }
    }
    out
}

// ============================================================================
// Crossing Minimization Helpers
// ============================================================================

fn refresh_positions(layers: &[Vec<usize>], pos: &mut [usize]) {
    for layer in layers {
        refresh_layer_positions(layer, pos);
    }
}

fn refresh_layer_positions(layer: &[usize], pos: &mut [usize]) {
    for (i, &u) in layer.iter().enumerate() {
        pos[u] = i;
    }
}

fn barycenter_sort_layer(
    layer: &mut [usize],
    ref_adj: &[Vec<(usize, f64)>],
    pos_in_layer: &[usize],
    affinities: &[f64],
) {
    if layer.len() <= 1 {
        return;
    }
    let mut keyed: Vec<(f64, f64, usize, usize)> = layer
        .iter()
        .enumerate()
        .map(|(cur_idx, &u)| {
            let neighbors = &ref_adj[u];
            let bc = if neighbors.is_empty() {
                cur_idx as f64
            } else {
                let sum: f64 = neighbors
                    .iter()
                    .map(|&(nb, _)| pos_in_layer[nb] as f64)
                    .sum();
                sum / (neighbors.len() as f64)
            };
            (bc, affinities[u], cur_idx, u)
        })
        .collect();

    keyed.sort_by(|a, b| {
        a.0.total_cmp(&b.0)
            .then_with(|| a.1.total_cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    for (slot, (_, _, _, u)) in layer.iter_mut().zip(keyed) {
        *slot = u;
    }
}

fn count_pair_crossings(
    upper_layer: &[usize],
    adj_down: &[Vec<(usize, f64)>],
    pos_in_layer: &[usize],
) -> usize {
    // Collect edges ordered by (upper_pos, lower_pos) and count inversions in lower_pos.
    let mut lower_positions: Vec<usize> = Vec::new();
    for &u in upper_layer {
        let mut targets: Vec<usize> = adj_down[u].iter().map(|&(v, _)| pos_in_layer[v]).collect();
        targets.sort_unstable();
        lower_positions.extend(targets);
    }

    let mut crossings = 0usize;
    for i in 0..lower_positions.len() {
        for j in (i + 1)..lower_positions.len() {
            if lower_positions[i] > lower_positions[j] {
                crossings += 1;
            }
        }
    }
    crossings
}

fn count_total_crossings(
    layers: &[Vec<usize>],
    adj_down: &[Vec<(usize, f64)>],
    pos_in_layer: &[usize],
) -> usize {
    if layers.len() < 2 {
        return 0;
    }
    (0..layers.len() - 1)
        .map(|l| count_pair_crossings(&layers[l], adj_down, pos_in_layer))
        .sum()
}

fn pair_local_crossings(
    u: usize,
    v: usize,
    adj_a: &[Vec<(usize, f64)>],
    adj_b: &[Vec<(usize, f64)>],
    pos_in_layer: &[usize],
) -> usize {
    let mut count = 0usize;
    for &(nu, _) in &adj_a[u] {
        let pu = pos_in_layer[nu];
        for &(nv, _) in &adj_a[v] {
            if pu > pos_in_layer[nv] {
                count += 1;
            }
        }
    }
    for &(nu, _) in &adj_b[u] {
        let pu = pos_in_layer[nu];
        for &(nv, _) in &adj_b[v] {
            if pu > pos_in_layer[nv] {
                count += 1;
            }
        }
    }
    count
}

fn transpose_refine(
    layers: &mut [Vec<usize>],
    adj_down: &[Vec<(usize, f64)>],
    adj_up: &[Vec<(usize, f64)>],
    affinities: &[f64],
    pos_in_layer: &mut [usize],
) {
    for _pass in 0..2 {
        let mut improved = false;
        for layer in layers.iter_mut() {
            if layer.len() < 2 {
                continue;
            }
            for i in 0..layer.len() - 1 {
                let u = layer[i];
                let v = layer[i + 1];
                let before = pair_local_crossings(u, v, adj_up, adj_down, pos_in_layer);
                let after = pair_local_crossings(v, u, adj_up, adj_down, pos_in_layer);
                let better_affinity = after == before && affinities[v] < affinities[u] - 1e-6;
                if after < before || better_affinity {
                    layer.swap(i, i + 1);
                    pos_in_layer[v] = i;
                    pos_in_layer[u] = i + 1;
                    improved = true;
                }
            }
        }
        if !improved {
            break;
        }
    }
}

// ============================================================================
// Bounds & Translation Utilities
// ============================================================================

fn compute_raw_bounds(
    nodes: &[LaidOutNode],
    groups: &[LaidOutGroup],
    edges: &[LaidOutEdgeMeta],
) -> (f64, f64, f64, f64) {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;

    for n in nodes {
        min_x = min_x.min(n.x);
        min_y = min_y.min(n.y);
        max_x = max_x.max(n.x + n.width);
        max_y = max_y.max(n.y + n.height);
    }
    accumulate_group_bounds(groups, &mut min_x, &mut min_y, &mut max_x, &mut max_y);
    for e in edges {
        for p in &e.waypoints {
            min_x = min_x.min(p.x);
            min_y = min_y.min(p.y);
            max_x = max_x.max(p.x);
            max_y = max_y.max(p.y);
        }
    }

    if !min_x.is_finite() {
        (0.0, 0.0, 0.0, 0.0)
    } else {
        (min_x, min_y, max_x, max_y)
    }
}

fn accumulate_group_bounds(
    groups: &[LaidOutGroup],
    min_x: &mut f64,
    min_y: &mut f64,
    max_x: &mut f64,
    max_y: &mut f64,
) {
    for g in groups {
        *min_x = min_x.min(g.x);
        *min_y = min_y.min(g.y);
        *max_x = max_x.max(g.x + g.width);
        *max_y = max_y.max(g.y + g.height);
        accumulate_group_bounds(&g.children, min_x, min_y, max_x, max_y);
    }
}

fn translate_groups(groups: &mut [LaidOutGroup], dx: f64, dy: f64) {
    for g in groups {
        g.x += dx;
        g.y += dy;
        translate_groups(&mut g.children, dx, dy);
    }
}

fn translate_all(
    nodes: &mut [LaidOutNode],
    groups: &mut [LaidOutGroup],
    edges: &mut [LaidOutEdgeMeta],
    dx: f64,
    dy: f64,
) {
    for n in nodes {
        n.x += dx;
        n.y += dy;
    }
    translate_groups(groups, dx, dy);
    for e in edges {
        for p in &mut e.waypoints {
            p.x += dx;
            p.y += dy;
        }
    }
}

fn normalize_layout_bounds(
    nodes: &mut [LaidOutNode],
    groups: &mut [LaidOutGroup],
    edges: &mut [LaidOutEdgeMeta],
    padding: f64,
) {
    let (min_x, min_y, _, _) = compute_raw_bounds(nodes, groups, edges);
    let dx = padding - min_x;
    let dy = padding - min_y;
    translate_all(nodes, groups, edges, dx, dy);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_no_node_overlaps(nodes: &[LaidOutNode]) {
        let boxes: Vec<(&str, f64, f64, f64, f64)> = nodes
            .iter()
            .map(|n| (n.id.as_str(), n.x, n.y, n.width, n.height))
            .collect();
        crate::layout::assert_boxes_overlap_free(&boxes);
    }

    #[test]
    fn diamond_dag_is_symmetric_and_overlap_free() {
        let nodes = vec![
            LayoutNodeInput {
                id: "A".into(),
                width: 80.0,
                height: 40.0,
                order: 0,
            },
            LayoutNodeInput {
                id: "B".into(),
                width: 90.0,
                height: 40.0,
                order: 1,
            },
            LayoutNodeInput {
                id: "C".into(),
                width: 90.0,
                height: 40.0,
                order: 2,
            },
            LayoutNodeInput {
                id: "D".into(),
                width: 80.0,
                height: 40.0,
                order: 3,
            },
        ];
        let edges = vec![
            LayoutEdgeInput {
                index: 0,
                source: "A".into(),
                target: "B".into(),
                label_width: 0.0,
                label_height: 0.0,
            },
            LayoutEdgeInput {
                index: 1,
                source: "A".into(),
                target: "C".into(),
                label_width: 0.0,
                label_height: 0.0,
            },
            LayoutEdgeInput {
                index: 2,
                source: "B".into(),
                target: "D".into(),
                label_width: 0.0,
                label_height: 0.0,
            },
            LayoutEdgeInput {
                index: 3,
                source: "C".into(),
                target: "D".into(),
                label_width: 0.0,
                label_height: 0.0,
            },
        ];
        let layout = layout_graph(&nodes, &edges, &[], &LayoutConfig::default());
        assert_no_node_overlaps(&layout.nodes);

        let a = layout.nodes.iter().find(|n| n.id == "A").unwrap();
        let b = layout.nodes.iter().find(|n| n.id == "B").unwrap();
        let c = layout.nodes.iter().find(|n| n.id == "C").unwrap();
        let d = layout.nodes.iter().find(|n| n.id == "D").unwrap();

        assert!(a.y < b.y && b.y == c.y && c.y < d.y);
        // A and D should be centered horizontally between B and C!
        let mid_bc = ((b.x + b.width * 0.5) + (c.x + c.width * 0.5)) * 0.5;
        assert!(((a.x + a.width * 0.5) - mid_bc).abs() < 1.0);
        assert!(((d.x + d.width * 0.5) - mid_bc).abs() < 1.0);
    }

    #[test]
    fn cycle_reverses_back_edge_and_all_directions_work() {
        let nodes = vec![
            LayoutNodeInput {
                id: "Start".into(),
                width: 80.0,
                height: 36.0,
                order: 0,
            },
            LayoutNodeInput {
                id: "Idle".into(),
                width: 80.0,
                height: 36.0,
                order: 1,
            },
            LayoutNodeInput {
                id: "Run".into(),
                width: 90.0,
                height: 36.0,
                order: 2,
            },
            LayoutNodeInput {
                id: "Fail".into(),
                width: 80.0,
                height: 36.0,
                order: 3,
            },
        ];
        let edges = vec![
            LayoutEdgeInput {
                index: 0,
                source: "Start".into(),
                target: "Idle".into(),
                label_width: 0.0,
                label_height: 0.0,
            },
            LayoutEdgeInput {
                index: 1,
                source: "Idle".into(),
                target: "Run".into(),
                label_width: 30.0,
                label_height: 16.0,
            },
            LayoutEdgeInput {
                index: 2,
                source: "Run".into(),
                target: "Fail".into(),
                label_width: 30.0,
                label_height: 16.0,
            },
            LayoutEdgeInput {
                index: 3,
                source: "Fail".into(),
                target: "Idle".into(),
                label_width: 40.0,
                label_height: 16.0,
            },
        ];

        for dir in [
            Direction::TD,
            Direction::TB,
            Direction::LR,
            Direction::BT,
            Direction::RL,
        ] {
            let cfg = LayoutConfig {
                direction: dir,
                ..Default::default()
            };
            let layout = layout_graph(&nodes, &edges, &[], &cfg);
            assert_no_node_overlaps(&layout.nodes);
            assert!(
                layout.edges[3].is_reversed,
                "Fail -> Idle must be marked reversed in {dir:?}"
            );
            assert!(!layout.edges[0].is_reversed);
            assert!(!layout.edges[1].is_reversed);
            assert!(!layout.edges[2].is_reversed);

            let start = layout.nodes.iter().find(|n| n.id == "Start").unwrap();
            let fail = layout.nodes.iter().find(|n| n.id == "Fail").unwrap();
            match dir {
                Direction::TD | Direction::TB => assert!(start.y < fail.y),
                Direction::BT => assert!(start.y > fail.y),
                Direction::LR => assert!(start.x < fail.x),
                Direction::RL => assert!(start.x > fail.x),
            }
        }
    }

    #[test]
    fn nested_subgraphs_and_direction_override_never_overlap() {
        let nodes = vec![
            LayoutNodeInput {
                id: "Ext".into(),
                width: 80.0,
                height: 36.0,
                order: 0,
            },
            LayoutNodeInput {
                id: "A".into(),
                width: 80.0,
                height: 36.0,
                order: 1,
            },
            LayoutNodeInput {
                id: "B".into(),
                width: 80.0,
                height: 36.0,
                order: 2,
            },
            LayoutNodeInput {
                id: "C".into(),
                width: 80.0,
                height: 36.0,
                order: 3,
            },
            LayoutNodeInput {
                id: "D".into(),
                width: 80.0,
                height: 36.0,
                order: 4,
            },
        ];
        let edges = vec![
            LayoutEdgeInput {
                index: 0,
                source: "Ext".into(),
                target: "A".into(),
                label_width: 0.0,
                label_height: 0.0,
            },
            LayoutEdgeInput {
                index: 1,
                source: "A".into(),
                target: "B".into(),
                label_width: 0.0,
                label_height: 0.0,
            },
            LayoutEdgeInput {
                index: 2,
                source: "B".into(),
                target: "C".into(),
                label_width: 0.0,
                label_height: 0.0,
            },
            LayoutEdgeInput {
                index: 3,
                source: "C".into(),
                target: "D".into(),
                label_width: 0.0,
                label_height: 0.0,
            },
        ];
        let groups = vec![
            LayoutGroupInput {
                id: "sg1".into(),
                label: "Horizontal Group".into(),
                node_ids: vec!["A".into(), "B".into()],
                children: Vec::new(),
                direction: Some(Direction::LR),
            },
            LayoutGroupInput {
                id: "sg2".into(),
                label: "Nested Outer".into(),
                node_ids: vec!["C".into()],
                children: vec![LayoutGroupInput {
                    id: "sg2_inner".into(),
                    label: "Inner".into(),
                    node_ids: vec!["D".into()],
                    children: Vec::new(),
                    direction: None,
                }],
                direction: None,
            },
        ];

        let layout = layout_graph(&nodes, &edges, &groups, &LayoutConfig::default());
        assert_no_node_overlaps(&layout.nodes);
        assert_eq!(layout.groups.len(), 2);

        // Inside sg1 (LR override), A must be strictly left of B!
        let a = layout.nodes.iter().find(|n| n.id == "A").unwrap();
        let b = layout.nodes.iter().find(|n| n.id == "B").unwrap();
        assert!(
            a.x + a.width < b.x,
            "LR subgraph override must place A left of B"
        );

        // Sibling groups sg1 and sg2 must not overlap!
        let g1 = &layout.groups[0];
        let g2 = &layout.groups[1];
        let ox = g1.x < g2.x + g2.width && g2.x < g1.x + g1.width;
        let oy = g1.y < g2.y + g2.height && g2.y < g1.y + g1.height;
        assert!(!(ox && oy), "Sibling subgraphs must not overlap!");
    }

    #[test]
    fn disconnected_components_pack_cleanly() {
        let nodes = vec![
            LayoutNodeInput {
                id: "A".into(),
                width: 80.0,
                height: 40.0,
                order: 0,
            },
            LayoutNodeInput {
                id: "B".into(),
                width: 80.0,
                height: 40.0,
                order: 1,
            },
            LayoutNodeInput {
                id: "X".into(),
                width: 80.0,
                height: 40.0,
                order: 2,
            },
            LayoutNodeInput {
                id: "Y".into(),
                width: 80.0,
                height: 40.0,
                order: 3,
            },
        ];
        let edges = vec![
            LayoutEdgeInput {
                index: 0,
                source: "A".into(),
                target: "B".into(),
                label_width: 0.0,
                label_height: 0.0,
            },
            LayoutEdgeInput {
                index: 1,
                source: "X".into(),
                target: "Y".into(),
                label_width: 0.0,
                label_height: 0.0,
            },
        ];
        let layout = layout_graph(&nodes, &edges, &[], &LayoutConfig::default());
        assert_no_node_overlaps(&layout.nodes);
    }

    #[test]
    fn pav_project_guarantees_separation() {
        let targets = [10.0, 5.0, 2.0, 50.0, 48.0];
        let weights = [1.0, 1.0, 1.0, 1.0, 1.0];
        let min_dists = [20.0, 20.0, 20.0, 20.0];
        let solved = pav_project(&targets, &weights, &min_dists);
        for i in 0..min_dists.len() {
            assert!(
                solved[i + 1] - solved[i] >= min_dists[i] - 1e-9,
                "Separation violated at {i}: {} vs {}",
                solved[i],
                solved[i + 1]
            );
        }
    }

    #[test]
    fn crossing_minimization_untangles_crossed_bipartite_edges() {
        // Declared order on layer 1 is C then D, while A->D and B->C cross unless untangled!
        let nodes = vec![
            LayoutNodeInput {
                id: "A".into(),
                width: 80.0,
                height: 36.0,
                order: 0,
            },
            LayoutNodeInput {
                id: "B".into(),
                width: 80.0,
                height: 36.0,
                order: 1,
            },
            LayoutNodeInput {
                id: "C".into(),
                width: 80.0,
                height: 36.0,
                order: 2,
            },
            LayoutNodeInput {
                id: "D".into(),
                width: 80.0,
                height: 36.0,
                order: 3,
            },
        ];
        let edges = vec![
            LayoutEdgeInput {
                index: 0,
                source: "A".into(),
                target: "D".into(),
                label_width: 0.0,
                label_height: 0.0,
            },
            LayoutEdgeInput {
                index: 1,
                source: "B".into(),
                target: "C".into(),
                label_width: 0.0,
                label_height: 0.0,
            },
            // Connect A and B via root R so all 4 are one connected component
            LayoutEdgeInput {
                index: 2,
                source: "A".into(),
                target: "C".into(),
                label_width: 0.0,
                label_height: 0.0,
            },
        ];
        let layout = layout_graph(&nodes, &edges, &[], &LayoutConfig::default());
        assert_no_node_overlaps(&layout.nodes);
        let a = layout.nodes.iter().find(|n| n.id == "A").unwrap();
        let b = layout.nodes.iter().find(|n| n.id == "B").unwrap();
        let c = layout.nodes.iter().find(|n| n.id == "C").unwrap();
        let d = layout.nodes.iter().find(|n| n.id == "D").unwrap();
        // Either (A left of B AND D left of C) or (B left of A AND C left of D) eliminates crossing!
        assert_eq!(
            a.x < b.x,
            d.x < c.x,
            "Crossing minimization should untangle A->D / B->C"
        );
    }

    #[test]
    fn bt_cycle_inside_subgraph_ranks_entry_at_bottom_and_reverses_back_edge() {
        let nodes = vec![
            LayoutNodeInput {
                id: "A".into(),
                width: 80.0,
                height: 36.0,
                order: 0,
            },
            LayoutNodeInput {
                id: "B".into(),
                width: 76.0,
                height: 76.0,
                order: 1,
            },
            LayoutNodeInput {
                id: "C".into(),
                width: 80.0,
                height: 36.0,
                order: 2,
            },
            LayoutNodeInput {
                id: "D".into(),
                width: 80.0,
                height: 36.0,
                order: 3,
            },
        ];
        let edges = vec![
            LayoutEdgeInput {
                index: 0,
                source: "A".into(),
                target: "B".into(),
                label_width: 0.0,
                label_height: 0.0,
            },
            LayoutEdgeInput {
                index: 1,
                source: "B".into(),
                target: "C".into(),
                label_width: 24.0,
                label_height: 16.0,
            },
            LayoutEdgeInput {
                index: 2,
                source: "B".into(),
                target: "D".into(),
                label_width: 24.0,
                label_height: 16.0,
            },
            LayoutEdgeInput {
                index: 3,
                source: "D".into(),
                target: "A".into(),
                label_width: 36.0,
                label_height: 16.0,
            },
        ];
        let groups = vec![LayoutGroupInput {
            id: "Loop".into(),
            label: "BT Loop".into(),
            node_ids: vec!["A".into(), "B".into(), "C".into(), "D".into()],
            children: Vec::new(),
            direction: Some(Direction::BT),
        }];
        let mut diamonds = BTreeSet::new();
        diamonds.insert("B".to_string());

        let layout = layout_graph_with_diamonds(
            &nodes,
            &edges,
            &groups,
            &LayoutConfig::default(),
            &diamonds,
        );
        assert_no_node_overlaps(&layout.nodes);

        // Entry node `A` must be DFS root so `D -> A` is reversed, NOT `A -> B`!
        assert!(!layout.edges[0].is_reversed, "A -> B must remain forward");
        assert!(
            layout.edges[3].is_reversed,
            "D -> A must be the reversed back-edge"
        );

        let a = layout.nodes.iter().find(|n| n.id == "A").unwrap();
        let b = layout.nodes.iter().find(|n| n.id == "B").unwrap();
        let c = layout.nodes.iter().find(|n| n.id == "C").unwrap();
        let d = layout.nodes.iter().find(|n| n.id == "D").unwrap();
        // In BT direction, rank 0 (`A`) is at the bottom (largest Y), `B` above `A`, `C`/`D` at top!
        assert!(
            a.y > b.y && b.y > c.y && b.y > d.y,
            "A={a:?}, B={b:?}, C={c:?}, D={d:?}"
        );

        // Vertical subgraph with internal back-edge must reserve bottom clearance (pad_bottom = 30px).
        let grp = &layout.groups[0];
        let bottom_clearance = (grp.y + grp.height) - (a.y + a.height);
        assert!(
            bottom_clearance >= 29.0,
            "expected >= 30px bottom clearance in vertical BT cycle subgraph, got {bottom_clearance}"
        );
    }

    #[test]
    fn rl_diamond_with_two_cycle_deduplicates_fanout_spacing() {
        let nodes = vec![
            LayoutNodeInput {
                id: "Check".into(),
                width: 80.0,
                height: 80.0,
                order: 0,
            },
            LayoutNodeInput {
                id: "Emit".into(),
                width: 90.0,
                height: 36.0,
                order: 1,
            },
            LayoutNodeInput {
                id: "Fix".into(),
                width: 90.0,
                height: 36.0,
                order: 2,
            },
        ];
        let edges = vec![
            LayoutEdgeInput {
                index: 0,
                source: "Check".into(),
                target: "Emit".into(),
                label_width: 24.0,
                label_height: 16.0,
            },
            LayoutEdgeInput {
                index: 1,
                source: "Check".into(),
                target: "Fix".into(),
                label_width: 24.0,
                label_height: 16.0,
            },
            // 2-cycle back-edge reverses into a duplicate `Check -> Fix` DAG edge!
            LayoutEdgeInput {
                index: 2,
                source: "Fix".into(),
                target: "Check".into(),
                label_width: 30.0,
                label_height: 16.0,
            },
        ];
        let mut diamonds = BTreeSet::new();
        diamonds.insert("Check".to_string());
        let cfg = LayoutConfig {
            direction: Direction::RL,
            ..Default::default()
        };
        let layout = layout_graph_with_diamonds(&nodes, &edges, &[], &cfg, &diamonds);
        assert_no_node_overlaps(&layout.nodes);

        let check = layout.nodes.iter().find(|n| n.id == "Check").unwrap();
        let emit = layout.nodes.iter().find(|n| n.id == "Emit").unwrap();
        let fix = layout.nodes.iter().find(|n| n.id == "Fix").unwrap();
        let center_sep = ((emit.y + emit.height * 0.5) - (fix.y + fix.height * 0.5)).abs();
        assert!(
            center_sep >= check.height + 36.0,
            "RL diamond with 2-cycle must deduplicate distinct_fanout == 2 (got sep={center_sep}, check.h={})",
            check.height
        );
    }

    #[test]
    fn dense_five_track_corridor_expands_layer_gap() {
        // 3 sources -> 4 targets creating >= 5 overlapping cross-axis intervals in corridor (0, 1).
        let mut nodes = Vec::new();
        for (i, id) in ["S1", "S2", "S3"].iter().enumerate() {
            nodes.push(LayoutNodeInput {
                id: (*id).into(),
                width: 80.0,
                height: 36.0,
                order: i,
            });
        }
        for (i, id) in ["M1", "M2", "M3", "M4"].iter().enumerate() {
            nodes.push(LayoutNodeInput {
                id: (*id).into(),
                width: 80.0,
                height: 36.0,
                order: 3 + i,
            });
        }
        let pairs = [
            ("S1", "M1"),
            ("S1", "M3"),
            ("S1", "M4"),
            ("S2", "M1"),
            ("S2", "M2"),
            ("S2", "M4"),
            ("S3", "M1"),
            ("S3", "M2"),
            ("S3", "M3"),
            ("S3", "M4"),
        ];
        let edges: Vec<LayoutEdgeInput> = pairs
            .iter()
            .enumerate()
            .map(|(i, &(s, t))| LayoutEdgeInput {
                index: i,
                source: s.into(),
                target: t.into(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect();
        let cfg = LayoutConfig {
            direction: Direction::TD,
            layer_spacing: 40.0,
            ..Default::default()
        };
        let layout = layout_graph(&nodes, &edges, &[], &cfg);
        assert_no_node_overlaps(&layout.nodes);

        let s1 = layout.nodes.iter().find(|n| n.id == "S1").unwrap();
        let m1 = layout.nodes.iter().find(|n| n.id == "M1").unwrap();
        let actual_gap = m1.y - (s1.y + s1.height);
        assert!(
            actual_gap >= 75.0,
            "Expected >= 5 concurrent tracks to expand layer_gap from 40px to >= 76px, got {actual_gap}"
        );
    }

    #[test]
    fn nested_subgraph_return_padding_does_not_cascade_to_ancestors() {
        // Case 3: 3-level nested vertical subgraphs (`Cloud` > `VPC` > `Pod`) where ONLY
        // `Pod` contains a self-loop. Ancestors `VPC` and `Cloud` must NOT add cascading
        // return-channel side padding, and `Pod` must pad asymmetrically (tight left, wide right).
        let nodes = vec![LayoutNodeInput {
            id: "P1".into(),
            width: 90.0,
            height: 36.0,
            order: 0,
        }];
        let edges = vec![LayoutEdgeInput {
            index: 0,
            source: "P1".into(),
            target: "P1".into(),
            label_width: 36.0,
            label_height: 16.0,
        }];
        let groups = vec![LayoutGroupInput {
            id: "Cloud".into(),
            label: "Cloud".into(),
            node_ids: Vec::new(),
            direction: None,
            children: vec![LayoutGroupInput {
                id: "VPC".into(),
                label: "VPC".into(),
                node_ids: Vec::new(),
                direction: None,
                children: vec![LayoutGroupInput {
                    id: "Pod".into(),
                    label: "Pod".into(),
                    node_ids: vec!["P1".into()],
                    direction: None,
                    children: Vec::new(),
                }],
            }],
        }];

        let layout = layout_graph(&nodes, &edges, &groups, &LayoutConfig::default());
        let cloud = &layout.groups[0];
        let vpc = &cloud.children[0];
        let pod = &vpc.children[0];
        let p1 = layout.nodes.iter().find(|n| n.id == "P1").unwrap();

        // Pod: asymmetric padding (`left = 16 + 10 = 26`, `right = 16 + 26 + 36 = 78`).
        let pod_left = p1.x - pod.x;
        let pod_right = (pod.x + pod.width) - (p1.x + p1.width);
        assert!(
            (pod_left - 26.0).abs() < 1.0,
            "Expected Pod left padding ~26px, got {pod_left:.2}"
        );
        assert!(
            pod_right >= 76.0,
            "Expected Pod right padding >= 76px for return channel + label, got {pod_right:.2}"
        );

        // Ancestors VPC and Cloud: tight standard `SUBGRAPH_PAD_SIDE` (16px) — zero cascading bloat!
        let vpc_left = pod.x - vpc.x;
        let vpc_right = (vpc.x + vpc.width) - (pod.x + pod.width);
        let cloud_left = vpc.x - cloud.x;
        let cloud_right = (cloud.x + cloud.width) - (vpc.x + vpc.width);
        for (name, margin) in [
            ("vpc_left", vpc_left),
            ("vpc_right", vpc_right),
            ("cloud_left", cloud_left),
            ("cloud_right", cloud_right),
        ] {
            assert!(
                (margin - SUBGRAPH_PAD_SIDE).abs() < 1.0,
                "Expected {name} to stay tightly at SUBGRAPH_PAD_SIDE ({SUBGRAPH_PAD_SIDE}px), got {margin:.2}"
            );
        }
    }

    #[test]
    fn multi_branch_linear_chains_align_perfectly_straight() {
        // Case 5: LR multi-branch graph with two parallel 1->1 linear chains (`S4->S6->S8->S10`
        // and `S5->S7->S9->S11`, including a taller cylinder node `S8` = PostgreSQL) merging into `S12`.
        let mut nodes = vec![
            LayoutNodeInput {
                id: "S3".into(),
                width: 90.0,
                height: 36.0,
                order: 0,
            },
            LayoutNodeInput {
                id: "S4".into(),
                width: 90.0,
                height: 36.0,
                order: 1,
            },
            LayoutNodeInput {
                id: "S5".into(),
                width: 90.0,
                height: 36.0,
                order: 2,
            },
            LayoutNodeInput {
                id: "S6".into(),
                width: 90.0,
                height: 36.0,
                order: 3,
            },
            LayoutNodeInput {
                id: "S7".into(),
                width: 90.0,
                height: 36.0,
                order: 4,
            },
            LayoutNodeInput {
                id: "S8".into(),
                width: 110.0,
                height: 54.0, // PostgreSQL cylinder
                order: 5,
            },
            LayoutNodeInput {
                id: "S9".into(),
                width: 90.0,
                height: 36.0,
                order: 6,
            },
            LayoutNodeInput {
                id: "S10".into(),
                width: 90.0,
                height: 36.0,
                order: 7,
            },
            LayoutNodeInput {
                id: "S11".into(),
                width: 90.0,
                height: 36.0,
                order: 8,
            },
            LayoutNodeInput {
                id: "S12".into(),
                width: 100.0,
                height: 40.0,
                order: 9,
            },
        ];
        let pairs = [
            ("S3", "S4"),
            ("S3", "S5"),
            ("S4", "S6"),
            ("S6", "S8"),
            ("S8", "S10"),
            ("S5", "S7"),
            ("S7", "S9"),
            ("S9", "S11"),
            ("S10", "S12"),
            ("S11", "S12"),
        ];
        let edges: Vec<LayoutEdgeInput> = pairs
            .iter()
            .enumerate()
            .map(|(i, &(s, t))| LayoutEdgeInput {
                index: i,
                source: s.into(),
                target: t.into(),
                label_width: 0.0,
                label_height: 0.0,
            })
            .collect();
        let cfg = LayoutConfig {
            direction: Direction::LR,
            ..Default::default()
        };
        let layout = layout_graph(&nodes, &edges, &[], &cfg);
        assert_no_node_overlaps(&layout.nodes);

        let cy = |id: &str| {
            let n = layout.nodes.iter().find(|n| n.id == id).unwrap();
            n.y + n.height * 0.5
        };
        let top_rail = cy("S4");
        for id in ["S6", "S8", "S10"] {
            assert!(
                (cy(id) - top_rail).abs() < 1e-4,
                "Chain A node {id} drifted from S4 ({top_rail:.2}): got {:.2}",
                cy(id)
            );
        }
        let bot_rail = cy("S5");
        for id in ["S7", "S9", "S11"] {
            assert!(
                (cy(id) - bot_rail).abs() < 1e-4,
                "Chain B node {id} drifted from S5 ({bot_rail:.2}): got {:.2}",
                cy(id)
            );
        }
        // Keep `nodes` mutable warning-free
        nodes.clear();
    }

    #[test]
    fn labeled_fanout_and_two_cycle_reserve_generous_layer_gaps() {
        // Case 1: 1->5 labeled fan-out in TD gets `>= max_lbl_h + 64px` (~84px) gap.
        let mut fan_nodes = vec![LayoutNodeInput {
            id: "GW".into(),
            width: 110.0,
            height: 36.0,
            order: 0,
        }];
        let mut fan_edges = Vec::new();
        for (i, id) in ["T1", "T2", "T3", "T4", "T5"].iter().enumerate() {
            fan_nodes.push(LayoutNodeInput {
                id: (*id).into(),
                width: 80.0,
                height: 36.0,
                order: i + 1,
            });
            fan_edges.push(LayoutEdgeInput {
                index: i,
                source: "GW".into(),
                target: (*id).into(),
                label_width: 42.0,
                label_height: 20.3,
            });
        }
        let fan_layout = layout_graph(&fan_nodes, &fan_edges, &[], &LayoutConfig::default());
        let gw = fan_layout.nodes.iter().find(|n| n.id == "GW").unwrap();
        let t1 = fan_layout.nodes.iter().find(|n| n.id == "T1").unwrap();
        let fan_gap = t1.y - (gw.y + gw.height);
        assert!(
            fan_gap >= 84.0,
            "1->5 labeled fan-out must reserve >= 84px gap, got {fan_gap:.2}"
        );

        // Case 6b: RL bidirectional labeled 2-cycle (`Check <-> Fix`) gets `>= max_lbl_w + 62px`.
        let cyc_nodes = vec![
            LayoutNodeInput {
                id: "Check".into(),
                width: 84.0,
                height: 64.0,
                order: 0,
            },
            LayoutNodeInput {
                id: "Fix".into(),
                width: 90.0,
                height: 36.0,
                order: 1,
            },
        ];
        let cyc_edges = vec![
            LayoutEdgeInput {
                index: 0,
                source: "Check".into(),
                target: "Fix".into(),
                label_width: 38.0,
                label_height: 20.3,
            },
            LayoutEdgeInput {
                index: 1,
                source: "Fix".into(),
                target: "Check".into(),
                label_width: 38.0,
                label_height: 20.3,
            },
        ];
        let cfg_rl = LayoutConfig {
            direction: Direction::RL,
            ..Default::default()
        };
        let cyc_layout = layout_graph(&cyc_nodes, &cyc_edges, &[], &cfg_rl);
        let check = cyc_layout.nodes.iter().find(|n| n.id == "Check").unwrap();
        let fix = cyc_layout.nodes.iter().find(|n| n.id == "Fix").unwrap();
        let cyc_gap = check.x - (fix.x + fix.width);
        assert!(
            cyc_gap >= 100.0 - 1e-6,
            "RL labeled 2-cycle must reserve >= 100px horizontal gap, got {cyc_gap:.2}"
        );
    }
}
