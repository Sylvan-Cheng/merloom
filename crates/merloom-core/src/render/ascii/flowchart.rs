//! Flowchart and stateDiagram-v2 Unicode/ASCII renderer.
//!
//! Supports all 5 directions (`TD`/`TB`, `BT`, `LR`, `RL`), all 14 `NodeShape`s,
//! cycle-safe layered topological placement, nested bordered subgraphs, orthogonal
//! edge routing (including back-edge return channels & self-loops), solid/dotted/thick
//! line styles, arrowheads, and CJK-aligned multiline labels.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::error::Result;
use crate::text_metrics::str_display_width;
use crate::types::{
    AsciiRenderOptions, EdgeStyle, MermaidEdge, MermaidGraph, MermaidNode, MermaidSubgraph,
    NodeShape,
};

use super::{BoxCorners, Canvas, CellRole};

#[derive(Debug, Clone, Copy)]
struct Rect {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

impl Rect {
    fn right(&self) -> usize {
        self.x + self.w.saturating_sub(1)
    }

    fn bottom(&self) -> usize {
        self.y + self.h.saturating_sub(1)
    }

    fn cx(&self) -> usize {
        self.x + self.w / 2
    }

    fn cy(&self) -> usize {
        self.y + self.h / 2
    }

    fn overlaps(&self, other: &Rect) -> bool {
        self.x <= other.right()
            && other.x <= self.right()
            && self.y <= other.bottom()
            && other.y <= self.bottom()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EdgeKind {
    Forward,
    BackEdge,
    SelfLoop,
}

#[derive(Debug, Clone)]
struct IndexedEdge {
    src: usize,
    dst: usize,
    kind: EdgeKind,
    label: Option<String>,
    style: EdgeStyle,
    has_arrow_start: bool,
    has_arrow_end: bool,
}

#[derive(Debug, Clone)]
struct SubgraphInfo {
    label: String,
    depth: usize,
    node_indices: BTreeSet<usize>,
    children: Vec<SubgraphInfo>,
    rect: Option<Rect>,
}

/// Render a `MermaidGraph` (flowchart or stateDiagram-v2) into Unicode/ASCII text.
pub fn render_flowchart_ascii(
    graph: &MermaidGraph,
    options: &AsciiRenderOptions,
) -> Result<String> {
    let ordered = graph.ordered_nodes();
    if ordered.is_empty() {
        return Ok(String::new());
    }

    let use_ascii = options.use_ascii();
    let pad = options.box_border_padding();
    let horizontal = graph.direction.is_horizontal();
    let reversed = graph.direction.is_reversed();

    let n = ordered.len();
    let mut id_to_idx: BTreeMap<&str, usize> = BTreeMap::new();
    for (idx, node) in ordered.iter().enumerate() {
        id_to_idx.insert(node.id.as_str(), idx);
    }

    // 1. Collect valid edges and classify Forward / BackEdge / SelfLoop via cycle-safe DFS.
    let raw_edges: Vec<(usize, usize, &MermaidEdge)> = graph
        .edges
        .iter()
        .filter_map(|e| {
            let s = *id_to_idx.get(e.source.as_str())?;
            let t = *id_to_idx.get(e.target.as_str())?;
            Some((s, t, e))
        })
        .collect();

    let indexed_edges = classify_edges(n, &raw_edges);

    // 2. Topological longest-path rank assignment on DAG forward edges (guaranteed termination).
    let raw_ranks = assign_ranks(n, &indexed_edges);
    let max_rank = raw_ranks.iter().copied().max().unwrap_or(0);
    let layers: Vec<usize> = if reversed {
        raw_ranks.iter().map(|&r| max_rank - r).collect()
    } else {
        raw_ranks
    };
    let num_layers = max_rank + 1;

    // 3. Collect subgraph hierarchy and per-node top-level subgraph group key.
    let mut subgraphs: Vec<SubgraphInfo> = graph
        .subgraphs
        .iter()
        .map(|sg| build_subgraph_info(sg, 0, &id_to_idx))
        .filter(|sg| !sg.node_indices.is_empty())
        .collect();

    let mut top_sg_of: Vec<Option<usize>> = vec![None; n];
    for (sg_idx, sg) in subgraphs.iter().enumerate() {
        for &ni in &sg.node_indices {
            if top_sg_of[ni].is_none() {
                top_sg_of[ni] = Some(sg_idx);
            }
        }
    }

    // 4. Order nodes within each layer (subgraph-contiguous + barycenter crossing reduction).
    let layer_nodes = order_layers(n, num_layers, &layers, &indexed_edges, &top_sg_of);

    // 5. Compute box sizes for every node.
    let sizes: Vec<(usize, usize)> = ordered
        .iter()
        .map(|node| node_dimensions(node, pad, use_ascii))
        .collect();

    // 6. Compute per-layer subgraph start/end nesting depths for breathing room.
    let (sg_starts_at, sg_ends_at) = subgraph_layer_boundaries(&subgraphs, &layers, num_layers);

    // 7. Place all nodes in 2D grid coordinates (native TD/BT or LR/RL).
    let mut rects = if horizontal {
        place_horizontal(
            &layer_nodes,
            &sizes,
            &indexed_edges,
            &top_sg_of,
            &sg_starts_at,
            &sg_ends_at,
            options,
        )
    } else {
        place_vertical(
            &layer_nodes,
            &sizes,
            &indexed_edges,
            &top_sg_of,
            &sg_starts_at,
            &sg_ends_at,
            options,
        )
    };

    // 8. Compute nested subgraph bounding boxes and resolve any overlap with outside nodes.
    let has_subgraphs = !subgraphs.is_empty();
    if has_subgraphs {
        let max_depth = max_subgraph_depth(&subgraphs);
        let shift_x = (max_depth + 1) * 4;
        let shift_y = (max_depth + 1) * 4;
        for r in &mut rects {
            r.x += shift_x;
            r.y += shift_y;
        }
        compute_subgraph_rects(&mut subgraphs, &rects);
        separate_subgraphs_and_outsiders(&mut subgraphs, &mut rects, &top_sg_of, horizontal);
        compute_subgraph_rects(&mut subgraphs, &rects);
    }
    normalize_origin(&mut rects, &mut subgraphs);

    // 9. Determine initial canvas bounds.
    let mut max_x = 1usize;
    let mut max_y = 1usize;
    for r in &rects {
        max_x = max_x.max(r.x + r.w);
        max_y = max_y.max(r.y + r.h);
    }
    collect_subgraph_bounds(&subgraphs, &mut max_x, &mut max_y);

    let mut canvas = Canvas::new(max_x + 2, max_y + 2);

    // 10. Draw subgraph frames (outermost to innermost).
    draw_subgraphs(&mut canvas, &subgraphs, use_ascii);

    // 11. Draw all node boxes / pseudostates.
    for (idx, node) in ordered.iter().enumerate() {
        draw_node(&mut canvas, node, &rects[idx], pad, use_ascii);
    }

    // 12. Route and draw all edges + labels.
    FlowchartEdgeCtx {
        canvas: &mut canvas,
        nodes: &ordered,
        rects: &rects,
        horizontal,
        use_ascii,
        base_max_x: max_x,
        base_max_y: max_y,
        back_track: 0,
        corridor_track: 0,
        used_corridors: BTreeSet::new(),
        label_boxes: Vec::new(),
    }
    .draw_all(&indexed_edges);

    Ok(canvas.render(options))
}

// ============================================================================
// Graph Analysis: Cycle Detection, Ranking, Layer Ordering
// ============================================================================

fn classify_edges(n: usize, raw_edges: &[(usize, usize, &MermaidEdge)]) -> Vec<IndexedEdge> {
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut in_deg = vec![0usize; n];
    for &(s, t, _) in raw_edges {
        if s != t {
            adj[s].push(t);
            in_deg[t] += 1;
        }
    }

    // 0 = unvisited, 1 = on stack (visiting), 2 = finished
    let mut state = vec![0u8; n];
    let mut back_pairs: BTreeSet<(usize, usize)> = BTreeSet::new();

    // Visit zero in-degree roots first, then remaining nodes (handles pure cycles cleanly).
    let mut roots: Vec<usize> = (0..n).filter(|&i| in_deg[i] == 0).collect();
    for (i, &deg) in in_deg.iter().enumerate() {
        if deg > 0 {
            roots.push(i);
        }
    }

    for start in roots {
        if state[start] != 0 {
            continue;
        }
        // Iterative DFS to avoid stack overflow on very deep graphs.
        let mut stack: Vec<(usize, usize)> = vec![(start, 0)];
        state[start] = 1;
        while let Some((u, edge_pos)) = stack.last_mut() {
            let u_val = *u;
            if *edge_pos < adj[u_val].len() {
                let v = adj[u_val][*edge_pos];
                *edge_pos += 1;
                match state[v] {
                    0 => {
                        state[v] = 1;
                        stack.push((v, 0));
                    }
                    1 => {
                        back_pairs.insert((u_val, v));
                    }
                    _ => {}
                }
            } else {
                state[u_val] = 2;
                stack.pop();
            }
        }
    }

    raw_edges
        .iter()
        .map(|&(src, dst, e)| {
            let kind = if src == dst {
                EdgeKind::SelfLoop
            } else if back_pairs.contains(&(src, dst)) {
                EdgeKind::BackEdge
            } else {
                EdgeKind::Forward
            };
            IndexedEdge {
                src,
                dst,
                kind,
                label: e.label.clone(),
                style: e.style,
                has_arrow_start: e.has_arrow_start,
                has_arrow_end: e.has_arrow_end,
            }
        })
        .collect()
}

fn assign_ranks(n: usize, edges: &[IndexedEdge]) -> Vec<usize> {
    let mut dag_adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut in_deg = vec![0usize; n];
    for e in edges {
        if e.kind == EdgeKind::Forward {
            dag_adj[e.src].push(e.dst);
            in_deg[e.dst] += 1;
        }
    }

    let mut queue: VecDeque<usize> = VecDeque::new();
    for (i, &deg) in in_deg.iter().enumerate() {
        if deg == 0 {
            queue.push_back(i);
        }
    }

    let mut rank = vec![0usize; n];
    let mut processed = 0usize;
    while let Some(u) = queue.pop_front() {
        processed += 1;
        for &v in &dag_adj[u] {
            if rank[v] < rank[u] + 1 {
                rank[v] = rank[u] + 1;
            }
            in_deg[v] = in_deg[v].saturating_sub(1);
            if in_deg[v] == 0 {
                queue.push_back(v);
            }
        }
    }

    // Defensive cap in case a duplicate/unusual edge somehow survived.
    if processed < n {
        for r in &mut rank {
            *r = (*r).min(n.saturating_sub(1));
        }
    }

    rank
}

fn order_layers(
    n: usize,
    num_layers: usize,
    layers: &[usize],
    edges: &[IndexedEdge],
    top_sg_of: &[Option<usize>],
) -> Vec<Vec<usize>> {
    let mut layer_nodes: Vec<Vec<usize>> = vec![Vec::new(); num_layers];
    for i in 0..n {
        layer_nodes[layers[i]].push(i);
    }

    // Group each layer initially by subgraph membership (keeping subgraph members contiguous).
    for group in &mut layer_nodes {
        group.sort_by_key(|&i| (top_sg_of[i].unwrap_or(usize::MAX), i));
    }

    let mut neighbors_prev: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut neighbors_next: Vec<Vec<usize>> = vec![Vec::new(); n];
    for e in edges {
        if e.kind != EdgeKind::Forward {
            continue;
        }
        if layers[e.src] < layers[e.dst] {
            neighbors_prev[e.dst].push(e.src);
            neighbors_next[e.src].push(e.dst);
        } else if layers[e.dst] < layers[e.src] {
            neighbors_prev[e.src].push(e.dst);
            neighbors_next[e.dst].push(e.src);
        }
    }

    let mut pos_in_layer = vec![0usize; n];
    for _sweep in 0..4 {
        for layer in &layer_nodes {
            for (p, &u) in layer.iter().enumerate() {
                pos_in_layer[u] = p;
            }
        }
        // Forward sweep
        for layer in layer_nodes.iter_mut().take(num_layers).skip(1) {
            sort_layer_by_barycenter(layer, &neighbors_prev, &pos_in_layer, top_sg_of);
            for (p, &u) in layer.iter().enumerate() {
                pos_in_layer[u] = p;
            }
        }
        // Backward sweep
        for l in (0..num_layers.saturating_sub(1)).rev() {
            sort_layer_by_barycenter(
                &mut layer_nodes[l],
                &neighbors_next,
                &pos_in_layer,
                top_sg_of,
            );
            for (p, &u) in layer_nodes[l].iter().enumerate() {
                pos_in_layer[u] = p;
            }
        }
    }

    layer_nodes
}

fn sort_layer_by_barycenter(
    layer: &mut [usize],
    neighbors: &[Vec<usize>],
    pos_in_layer: &[usize],
    top_sg_of: &[Option<usize>],
) {
    layer.sort_by(|&a, &b| {
        let sg_a = top_sg_of[a].unwrap_or(usize::MAX);
        let sg_b = top_sg_of[b].unwrap_or(usize::MAX);
        if sg_a != sg_b {
            return sg_a.cmp(&sg_b);
        }
        let ba = barycenter(a, neighbors, pos_in_layer);
        let bb = barycenter(b, neighbors, pos_in_layer);
        ba.total_cmp(&bb).then_with(|| a.cmp(&b))
    });
}

fn barycenter(u: usize, neighbors: &[Vec<usize>], pos_in_layer: &[usize]) -> f64 {
    let nbrs = &neighbors[u];
    if nbrs.is_empty() {
        return pos_in_layer[u] as f64;
    }
    let sum: usize = nbrs.iter().map(|&v| pos_in_layer[v]).sum();
    sum as f64 / nbrs.len() as f64
}

// ============================================================================
// Subgraph Metadata & Geometry
// ============================================================================

fn build_subgraph_info(
    sg: &MermaidSubgraph,
    depth: usize,
    id_to_idx: &BTreeMap<&str, usize>,
) -> SubgraphInfo {
    let mut node_indices = BTreeSet::new();
    for nid in &sg.node_ids {
        if let Some(&idx) = id_to_idx.get(nid.as_str()) {
            node_indices.insert(idx);
        }
    }
    let children: Vec<SubgraphInfo> = sg
        .children
        .iter()
        .map(|c| build_subgraph_info(c, depth + 1, id_to_idx))
        .filter(|c| !c.node_indices.is_empty())
        .collect();
    for c in &children {
        node_indices.extend(c.node_indices.iter().copied());
    }
    SubgraphInfo {
        label: sg.label.clone(),
        depth,
        node_indices,
        children,
        rect: None,
    }
}

fn max_subgraph_depth(subgraphs: &[SubgraphInfo]) -> usize {
    let mut best = 0;
    for sg in subgraphs {
        best = best.max(sg.depth).max(max_subgraph_depth(&sg.children));
    }
    best
}

fn subgraph_layer_boundaries(
    subgraphs: &[SubgraphInfo],
    layers: &[usize],
    num_layers: usize,
) -> (Vec<usize>, Vec<usize>) {
    let mut starts = vec![0usize; num_layers];
    let mut ends = vec![0usize; num_layers];

    fn visit(sgs: &[SubgraphInfo], layers: &[usize], starts: &mut [usize], ends: &mut [usize]) {
        for sg in sgs {
            if let (Some(lo), Some(hi)) = (
                sg.node_indices.iter().map(|&i| layers[i]).min(),
                sg.node_indices.iter().map(|&i| layers[i]).max(),
            ) {
                starts[lo] += 1;
                ends[hi] += 1;
            }
            visit(&sg.children, layers, starts, ends);
        }
    }

    visit(subgraphs, layers, &mut starts, &mut ends);
    (starts, ends)
}

fn compute_subgraph_rects(subgraphs: &mut [SubgraphInfo], rects: &[Rect]) {
    for sg in subgraphs.iter_mut() {
        compute_subgraph_rects(&mut sg.children, rects);
        let mut min_x = usize::MAX;
        let mut min_y = usize::MAX;
        let mut max_r = 0usize;
        let mut max_b = 0usize;

        for &ni in &sg.node_indices {
            let r = &rects[ni];
            min_x = min_x.min(r.x);
            min_y = min_y.min(r.y);
            max_r = max_r.max(r.x + r.w);
            max_b = max_b.max(r.y + r.h);
        }
        for c in &sg.children {
            if let Some(cr) = &c.rect {
                min_x = min_x.min(cr.x);
                min_y = min_y.min(cr.y);
                max_r = max_r.max(cr.x + cr.w);
                max_b = max_b.max(cr.y + cr.h);
            }
        }

        if min_x == usize::MAX {
            sg.rect = None;
            continue;
        }

        let x = min_x.saturating_sub(2);
        // Reserve 3 rows above when titled: top border, title row, and 1 breathing/arrowhead row.
        let top_pad = if sg.label.trim().is_empty() { 2 } else { 3 };
        let y = min_y.saturating_sub(top_pad);
        let content_w = (max_r + 2).saturating_sub(x);
        let title_w = str_display_width(&sg.label) + 4;
        let w = content_w.max(title_w);
        let h = (max_b + 1).saturating_sub(y).max(top_pad + 2);
        sg.rect = Some(Rect { x, y, w, h });
    }
}

fn separate_subgraphs_and_outsiders(
    subgraphs: &mut [SubgraphInfo],
    rects: &mut [Rect],
    top_sg_of: &[Option<usize>],
    horizontal: bool,
) {
    // Push any node outside subgraph S that overlaps S's padded rect safely out of the way.
    for _pass in 0..4 {
        let mut moved = false;
        compute_subgraph_rects(subgraphs, rects);
        for (sg_idx, sg) in subgraphs.iter().enumerate() {
            let Some(sg_rect) = sg.rect else {
                continue;
            };
            let padded = Rect {
                x: sg_rect.x,
                y: sg_rect.y,
                w: sg_rect.w + 2,
                h: sg_rect.h + 2,
            };
            for (ni, nr) in rects.iter_mut().enumerate() {
                if top_sg_of[ni] == Some(sg_idx) {
                    continue;
                }
                if nr.overlaps(&padded) {
                    if horizontal {
                        nr.y = padded.bottom() + 2;
                    } else {
                        nr.x = padded.right() + 2;
                    }
                    moved = true;
                }
            }
        }
        if !moved {
            break;
        }
    }
}

fn normalize_origin(rects: &mut [Rect], subgraphs: &mut [SubgraphInfo]) {
    let mut min_x = usize::MAX;
    let mut min_y = usize::MAX;
    for r in rects.iter() {
        min_x = min_x.min(r.x);
        min_y = min_y.min(r.y);
    }
    fn scan(sgs: &[SubgraphInfo], min_x: &mut usize, min_y: &mut usize) {
        for sg in sgs {
            if let Some(r) = &sg.rect {
                *min_x = (*min_x).min(r.x);
                *min_y = (*min_y).min(r.y);
            }
            scan(&sg.children, min_x, min_y);
        }
    }
    scan(subgraphs, &mut min_x, &mut min_y);
    if min_x == usize::MAX {
        return;
    }
    for r in rects.iter_mut() {
        r.x -= min_x;
        r.y -= min_y;
    }
    fn shift(sgs: &mut [SubgraphInfo], dx: usize, dy: usize) {
        for sg in sgs {
            if let Some(r) = &mut sg.rect {
                r.x -= dx;
                r.y -= dy;
            }
            shift(&mut sg.children, dx, dy);
        }
    }
    shift(subgraphs, min_x, min_y);
}

fn collect_subgraph_bounds(subgraphs: &[SubgraphInfo], max_x: &mut usize, max_y: &mut usize) {
    for sg in subgraphs {
        if let Some(r) = &sg.rect {
            *max_x = (*max_x).max(r.x + r.w);
            *max_y = (*max_y).max(r.y + r.h);
        }
        collect_subgraph_bounds(&sg.children, max_x, max_y);
    }
}

fn draw_subgraphs(canvas: &mut Canvas, subgraphs: &[SubgraphInfo], use_ascii: bool) {
    for sg in subgraphs {
        if let Some(r) = &sg.rect {
            let corners = if sg.depth == 0 {
                BoxCorners::single(use_ascii)
            } else {
                BoxCorners::dashed(use_ascii)
            };
            canvas.draw_box(r.x, r.y, r.w, r.h, corners, CellRole::Border);
            if !sg.label.trim().is_empty() {
                canvas.draw_text(r.x + 2, r.y + 1, sg.label.trim(), CellRole::Accent);
            }
        }
        draw_subgraphs(canvas, &sg.children, use_ascii);
    }
}

// ============================================================================
// Node Sizing & Drawing
// ============================================================================

fn is_compact_state_marker(node: &MermaidNode) -> bool {
    matches!(node.shape, NodeShape::StateStart | NodeShape::StateEnd)
        && (node.label.trim().is_empty() || node.label.trim() == "[*]")
}

fn node_dimensions(node: &MermaidNode, pad: usize, use_ascii: bool) -> (usize, usize) {
    if is_compact_state_marker(node) {
        return match node.shape {
            NodeShape::StateStart => (3, 1), // (●) or (*)
            NodeShape::StateEnd => {
                if use_ascii {
                    (5, 1) // ((*))
                } else {
                    (3, 1) // (◎)
                }
            }
            _ => unreachable!(),
        };
    }

    let lines: Vec<&str> = node.label.split('\n').collect();
    let max_text_w = lines
        .iter()
        .map(|l| str_display_width(l))
        .max()
        .unwrap_or(0)
        .max(1);
    let extra_inner = match node.shape {
        NodeShape::Subroutine => 2,
        NodeShape::Diamond => 4, // "‹ " + " ›" (Unicode) or "< " + " >" (ASCII) side markers
        _ => 0,
    };
    let mut w = max_text_w + 2 * pad + 2 + extra_inner;
    // Keep diamond width odd so the bottom exit junction `┬` sits dead-center with exact symmetry.
    if node.shape == NodeShape::Diamond {
        w |= 1;
    }
    let h = lines.len().max(1) + 2;
    (w, h)
}

fn shape_corners(shape: NodeShape, use_ascii: bool) -> BoxCorners {
    if use_ascii {
        match shape {
            NodeShape::Rectangle | NodeShape::Subroutine => BoxCorners::single(true),
            NodeShape::Rounded => BoxCorners::rounded(true),
            NodeShape::Stadium => BoxCorners {
                tl: '(',
                tr: ')',
                bl: '(',
                br: ')',
                h: '-',
                v: '|',
            },
            NodeShape::Diamond => BoxCorners {
                tl: '<',
                tr: '>',
                bl: '<',
                br: '>',
                h: '-',
                v: '|',
            },
            NodeShape::Circle => BoxCorners {
                tl: 'o',
                tr: 'o',
                bl: 'o',
                br: 'o',
                h: '-',
                v: '|',
            },
            NodeShape::Doublecircle | NodeShape::StateEnd => BoxCorners::double(true),
            NodeShape::Hexagon => BoxCorners {
                tl: '*',
                tr: '*',
                bl: '*',
                br: '*',
                h: '-',
                v: '|',
            },
            NodeShape::Cylinder => BoxCorners {
                tl: '.',
                tr: '.',
                bl: '\'',
                br: '\'',
                h: '=',
                v: '|',
            },
            NodeShape::Asymmetric => BoxCorners {
                tl: '>',
                tr: '+',
                bl: '>',
                br: '+',
                h: '-',
                v: '|',
            },
            NodeShape::Trapezoid => BoxCorners {
                tl: '/',
                tr: '\\',
                bl: '+',
                br: '+',
                h: '-',
                v: '|',
            },
            NodeShape::TrapezoidAlt => BoxCorners {
                tl: '+',
                tr: '+',
                bl: '\\',
                br: '/',
                h: '-',
                v: '|',
            },
            NodeShape::StateStart => BoxCorners::rounded(true),
        }
    } else {
        match shape {
            NodeShape::Rectangle | NodeShape::Subroutine => BoxCorners::single(false),
            NodeShape::Rounded | NodeShape::Stadium | NodeShape::StateStart => {
                BoxCorners::rounded(false)
            }
            NodeShape::Diamond => BoxCorners {
                tl: '◇',
                tr: '◇',
                bl: '◇',
                br: '◇',
                h: '─',
                v: '│',
            },
            NodeShape::Circle => BoxCorners {
                tl: '◯',
                tr: '◯',
                bl: '◯',
                br: '◯',
                h: '─',
                v: '│',
            },
            NodeShape::Doublecircle | NodeShape::StateEnd => BoxCorners::double(false),
            NodeShape::Hexagon => BoxCorners {
                tl: '⌜',
                tr: '⌝',
                bl: '⌞',
                br: '⌟',
                h: '─',
                v: '│',
            },
            NodeShape::Cylinder => BoxCorners {
                tl: '╭',
                tr: '╮',
                bl: '╰',
                br: '╯',
                h: '═',
                v: '│',
            },
            NodeShape::Asymmetric => BoxCorners {
                tl: '▷',
                tr: '┐',
                bl: '▷',
                br: '┘',
                h: '─',
                v: '│',
            },
            NodeShape::Trapezoid => BoxCorners {
                tl: '/',
                tr: '\\',
                bl: '└',
                br: '┘',
                h: '─',
                v: '│',
            },
            NodeShape::TrapezoidAlt => BoxCorners {
                tl: '┌',
                tr: '┐',
                bl: '\\',
                br: '/',
                h: '─',
                v: '│',
            },
        }
    }
}

fn draw_node(canvas: &mut Canvas, node: &MermaidNode, rect: &Rect, pad: usize, use_ascii: bool) {
    if is_compact_state_marker(node) {
        match node.shape {
            NodeShape::StateStart => {
                canvas.set(rect.x, rect.y, '(', CellRole::Border);
                canvas.set(
                    rect.x + 1,
                    rect.y,
                    if use_ascii { '*' } else { '●' },
                    CellRole::Accent,
                );
                canvas.set(rect.x + 2, rect.y, ')', CellRole::Border);
            }
            NodeShape::StateEnd => {
                if use_ascii {
                    canvas.set(rect.x, rect.y, '(', CellRole::Border);
                    canvas.set(rect.x + 1, rect.y, '(', CellRole::Border);
                    canvas.set(rect.x + 2, rect.y, '*', CellRole::Accent);
                    canvas.set(rect.x + 3, rect.y, ')', CellRole::Border);
                    canvas.set(rect.x + 4, rect.y, ')', CellRole::Border);
                } else {
                    canvas.set(rect.x, rect.y, '(', CellRole::Border);
                    canvas.set(rect.x + 1, rect.y, '◎', CellRole::Accent);
                    canvas.set(rect.x + 2, rect.y, ')', CellRole::Border);
                }
            }
            _ => unreachable!(),
        }
        return;
    }

    let corners = shape_corners(node.shape, use_ascii);
    canvas.draw_box(rect.x, rect.y, rect.w, rect.h, corners, CellRole::Border);

    // Subroutine inner double-bar accents.
    if node.shape == NodeShape::Subroutine && rect.w >= 4 {
        let left_inner = rect.x + 1;
        let right_inner = rect.right() - 1;
        let top_j = if use_ascii { '+' } else { '┬' };
        let bot_j = if use_ascii { '+' } else { '┴' };
        canvas.set(left_inner, rect.y, top_j, CellRole::Border);
        canvas.set(right_inner, rect.y, top_j, CellRole::Border);
        canvas.set(left_inner, rect.bottom(), bot_j, CellRole::Border);
        canvas.set(right_inner, rect.bottom(), bot_j, CellRole::Border);
        for cy in (rect.y + 1)..rect.bottom() {
            canvas.set(left_inner, cy, corners.v, CellRole::Border);
            canvas.set(right_inner, cy, corners.v, CellRole::Border);
        }
    }

    let lines: Vec<&str> = node.label.split('\n').collect();
    let dpad = pad.min(rect.w.saturating_sub(6) / 2);

    // Diamond interior side markers (`‹ label ›` in Unicode, `< label >` in pure ASCII)
    // so decision nodes stand out unmistakably from plain rectangle boxes while keeping
    // 100% exact CJK `str_display_width` column alignment on every row.
    if node.shape == NodeShape::Diamond && rect.w >= 6 {
        let mid_row = rect.y + 1 + lines.len() / 2;
        let left_m = rect.x + 1 + dpad;
        let right_m = rect.right().saturating_sub(1 + dpad);
        let (lch, rch) = if use_ascii {
            ('<', '>')
        } else {
            ('‹', '›')
        };
        canvas.set(left_m, mid_row, lch, CellRole::Accent);
        canvas.set(right_m, mid_row, rch, CellRole::Accent);
    }

    let inner_inset = match node.shape {
        NodeShape::Subroutine => 2,
        NodeShape::Diamond if rect.w >= 6 => 1 + dpad + 2,
        _ => 1,
    };
    let inner_w = rect.w.saturating_sub(2 * inner_inset);
    for (i, line) in lines.iter().enumerate() {
        let lw = str_display_width(line);
        let col = rect.x + inner_inset + inner_w.saturating_sub(lw) / 2;
        canvas.draw_text(col, rect.y + 1 + i, line, CellRole::Text);
    }
}

// ============================================================================
// Layer Placement (Vertical TD/BT and Horizontal LR/RL)
// ============================================================================

fn place_vertical(
    layer_nodes: &[Vec<usize>],
    sizes: &[(usize, usize)],
    edges: &[IndexedEdge],
    top_sg_of: &[Option<usize>],
    sg_starts_at: &[usize],
    sg_ends_at: &[usize],
    options: &AsciiRenderOptions,
) -> Vec<Rect> {
    let n = sizes.len();
    let h_gap = options.padding_x().max(3);
    let base_v_gap = options.padding_y().max(3);

    // Compute each layer's row width and max height.
    let mut layer_widths = vec![0usize; layer_nodes.len()];
    let mut layer_heights = vec![0usize; layer_nodes.len()];
    for (l, group) in layer_nodes.iter().enumerate() {
        let mut w = 0usize;
        let mut h = 0usize;
        for (pos, &u) in group.iter().enumerate() {
            if pos > 0 {
                let prev_u = group[pos - 1];
                let sg_extra = if top_sg_of[prev_u] != top_sg_of[u] {
                    4
                } else {
                    0
                };
                w += h_gap + sg_extra;
            }
            w += sizes[u].0;
            h = h.max(sizes[u].1);
        }
        layer_widths[l] = w;
        layer_heights[l] = h;
    }

    let max_row_w = layer_widths.iter().copied().max().unwrap_or(0);
    let max_node_w = sizes.iter().map(|s| s.0).max().unwrap_or(0);
    // Work with a left safety offset (normalized back to 0 afterward) so aligning a
    // single-node layer under a left-column parent never clamps against x == 0.
    let base_margin = max_node_w;
    let axis_cx = base_margin + max_row_w / 2;

    // Track per-node layer and visual-order parents (in strictly earlier visual layers).
    let mut node_layer = vec![0usize; n];
    for (l, group) in layer_nodes.iter().enumerate() {
        for &u in group {
            node_layer[u] = l;
        }
    }
    let mut earlier_parents: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut gap_after = vec![base_v_gap; layer_nodes.len()];
    for e in edges {
        if e.kind != EdgeKind::Forward {
            continue;
        }
        let ls = node_layer[e.src];
        let lt = node_layer[e.dst];
        if ls < lt {
            earlier_parents[e.dst].push(e.src);
        } else if lt < ls {
            earlier_parents[e.src].push(e.dst);
        }
        let lo = ls.min(lt);
        let hi = ls.max(lt);
        if hi == lo + 1
            && let Some(lbl) = &e.label
        {
            let lines = lbl.split('\n').count();
            gap_after[lo] = gap_after[lo].max(lines + 2);
        }
    }

    let mut rects = vec![
        Rect {
            x: 0,
            y: 0,
            w: 0,
            h: 0,
        };
        n
    ];

    let mut cur_y = 0usize;
    for (l, group) in layer_nodes.iter().enumerate() {
        if l > 0 && sg_starts_at[l] > 0 {
            cur_y += sg_starts_at[l] * 3;
        }
        let lh = layer_heights[l];

        if group.len() == 1 {
            let u = group[0];
            let (w, h) = sizes[u];
            // Align single-node layers to a shared integer center column `axis_cx`
            // (or directly under a sole earlier parent when branching off a multi-node row)
            // so `(*) -> node` and `node -> ((*))` drop straight vertically with zero 1-col jog!
            let target_cx = if earlier_parents[u].len() == 1 {
                let p = earlier_parents[u][0];
                if top_sg_of[u] == top_sg_of[p] {
                    rects[p].cx()
                } else {
                    axis_cx
                }
            } else {
                axis_cx
            };
            let y_off = lh.saturating_sub(h) / 2;
            rects[u] = Rect {
                x: target_cx.saturating_sub(w / 2),
                y: cur_y + y_off,
                w,
                h,
            };
        } else {
            let start_x = axis_cx.saturating_sub(layer_widths[l] / 2);
            let mut cur_x = start_x;
            for (pos, &u) in group.iter().enumerate() {
                if pos > 0 {
                    let prev_u = group[pos - 1];
                    let sg_extra = if top_sg_of[prev_u] != top_sg_of[u] {
                        4
                    } else {
                        0
                    };
                    cur_x += h_gap + sg_extra;
                }
                let (w, h) = sizes[u];
                let y_off = lh.saturating_sub(h) / 2;
                rects[u] = Rect {
                    x: cur_x,
                    y: cur_y + y_off,
                    w,
                    h,
                };
                cur_x += w;
            }
        }

        cur_y += lh + gap_after[l];
        if sg_ends_at[l] > 0 {
            cur_y += sg_ends_at[l] * 2;
        }
    }

    rects
}

fn place_horizontal(
    layer_nodes: &[Vec<usize>],
    sizes: &[(usize, usize)],
    edges: &[IndexedEdge],
    top_sg_of: &[Option<usize>],
    sg_starts_at: &[usize],
    sg_ends_at: &[usize],
    options: &AsciiRenderOptions,
) -> Vec<Rect> {
    let n = sizes.len();
    let v_gap = options.padding_y().clamp(2, 4);
    let base_h_gap = options.padding_x().max(5);

    let mut node_layer = vec![0usize; n];
    for (l, group) in layer_nodes.iter().enumerate() {
        for &u in group {
            node_layer[u] = l;
        }
    }

    let mut earlier_parents: Vec<Vec<usize>> = vec![Vec::new(); n];
    // Expand horizontal gap between adjacent columns to accommodate edge labels cleanly.
    let mut gap_after = vec![base_h_gap; layer_nodes.len()];
    for e in edges {
        if e.kind != EdgeKind::Forward {
            continue;
        }
        let ls = node_layer[e.src];
        let lt = node_layer[e.dst];
        if ls < lt {
            earlier_parents[e.dst].push(e.src);
        } else if lt < ls {
            earlier_parents[e.src].push(e.dst);
        }
        let lo = ls.min(lt);
        let hi = ls.max(lt);
        if hi == lo + 1
            && let Some(lbl) = &e.label
        {
            let lw = lbl.split('\n').map(str_display_width).max().unwrap_or(0);
            gap_after[lo] = gap_after[lo].max(lw + 4);
        }
    }

    let mut col_widths = vec![0usize; layer_nodes.len()];
    let mut col_heights = vec![0usize; layer_nodes.len()];
    for (l, group) in layer_nodes.iter().enumerate() {
        let mut w = 0usize;
        let mut h = 0usize;
        for (pos, &u) in group.iter().enumerate() {
            if pos > 0 {
                let prev_u = group[pos - 1];
                let sg_extra = if top_sg_of[prev_u] != top_sg_of[u] {
                    3
                } else {
                    0
                };
                h += v_gap + sg_extra;
            }
            w = w.max(sizes[u].0);
            h += sizes[u].1;
        }
        col_widths[l] = w;
        col_heights[l] = h;
    }

    let max_col_h = col_heights.iter().copied().max().unwrap_or(0);
    let max_node_h = sizes.iter().map(|s| s.1).max().unwrap_or(0);
    let base_margin = max_node_h;
    let axis_cy = base_margin + max_col_h / 2;

    let mut rects = vec![
        Rect {
            x: 0,
            y: 0,
            w: 0,
            h: 0,
        };
        n
    ];

    let mut cur_x = 0usize;
    for (l, group) in layer_nodes.iter().enumerate() {
        if l > 0 && sg_starts_at[l] > 0 {
            cur_x += sg_starts_at[l] * 3;
        }
        let cw = col_widths[l];

        if group.len() == 1 {
            let u = group[0];
            let (w, h) = sizes[u];
            let target_cy = if earlier_parents[u].len() == 1 {
                let p = earlier_parents[u][0];
                if top_sg_of[u] == top_sg_of[p] {
                    rects[p].cy()
                } else {
                    axis_cy
                }
            } else {
                axis_cy
            };
            let x_off = cw.saturating_sub(w) / 2;
            rects[u] = Rect {
                x: cur_x + x_off,
                y: target_cy.saturating_sub(h / 2),
                w,
                h,
            };
        } else {
            let start_y = axis_cy.saturating_sub(col_heights[l] / 2);
            let mut cur_y = start_y;
            for (pos, &u) in group.iter().enumerate() {
                if pos > 0 {
                    let prev_u = group[pos - 1];
                    let sg_extra = if top_sg_of[prev_u] != top_sg_of[u] {
                        3
                    } else {
                        0
                    };
                    cur_y += v_gap + sg_extra;
                }
                let (w, h) = sizes[u];
                let x_off = cw.saturating_sub(w) / 2;
                rects[u] = Rect {
                    x: cur_x + x_off,
                    y: cur_y,
                    w,
                    h,
                };
                cur_y += h;
            }
        }

        cur_x += cw + gap_after[l];
        if sg_ends_at[l] > 0 {
            cur_x += sg_ends_at[l] * 3;
        }
    }

    rects
}

// ============================================================================
// Orthogonal Edge Routing & Label Placement
// ============================================================================

struct FlowchartEdgeCtx<'a> {
    canvas: &'a mut Canvas,
    nodes: &'a [&'a MermaidNode],
    rects: &'a [Rect],
    horizontal: bool,
    use_ascii: bool,
    base_max_x: usize,
    base_max_y: usize,
    back_track: usize,
    corridor_track: usize,
    used_corridors: BTreeSet<usize>,
    label_boxes: Vec<Rect>,
}

impl FlowchartEdgeCtx<'_> {
    fn draw_all(&mut self, edges: &[IndexedEdge]) {
        for edge in edges {
            let src_compact = is_compact_state_marker(self.nodes[edge.src]);

            match edge.kind {
                EdgeKind::SelfLoop => {
                    self.draw_self_loop(edge);
                }
                EdgeKind::BackEdge => {
                    self.draw_back_edge(edge);
                    self.back_track += 1;
                }
                EdgeKind::Forward => {
                    if self.horizontal {
                        self.draw_forward_horizontal(edge, src_compact);
                    } else {
                        self.draw_forward_vertical(edge, src_compact);
                    }
                }
            }
        }
    }

    fn draw_forward_vertical(&mut self, edge: &IndexedEdge, src_compact: bool) {
        let src = self.rects[edge.src];
        let dst = self.rects[edge.dst];
        // Use centered source & target ports so single-node chains drop dead-straight,
        // multi-branch fan-outs split cleanly via `┴`/`├`, and multi-edge fan-ins converge
        // cleanly at `dst.y - 2` (`┬`/`├`/`┤`/`+`) above a single centered arrowhead!
        let sx = src.cx();
        let dx = dst.cx();

        // Same row fallback (rare): route via short detour below.
        if src.bottom() >= dst.y && dst.bottom() >= src.y {
            let detour_y = src.bottom().max(dst.bottom()) + 2;
            let pts = vec![
                (sx, src.bottom()),
                (sx, detour_y),
                (dx, detour_y),
                (dx, dst.bottom()),
            ];
            draw_polyline(self.canvas, &pts, edge, src_compact, self.use_ascii);
            if let Some(lbl) = &edge.label {
                place_label_near(
                    self.canvas,
                    (sx + dx) / 2,
                    detour_y + 1,
                    lbl,
                    false,
                    self.rects,
                    &mut self.label_boxes,
                );
            }
            return;
        }

        let going_down = src.bottom() < dst.y;
        let (sy_border, dy_border, y_lo, y_hi) = if going_down {
            (
                src.bottom(),
                dst.y,
                src.bottom() + 1,
                dst.y.saturating_sub(1),
            )
        } else {
            (
                src.y,
                dst.bottom(),
                dst.bottom() + 1,
                src.y.saturating_sub(1),
            )
        };

        // Dedicated merge row strictly 1 row BEFORE the arrowhead row (`dst.y - 2` for TD,
        // `dst.bottom() + 2` for BT) so converging edges NEVER draw horizontally across arrowheads!
        let enter_y = if going_down {
            dst.y.saturating_sub(2).max(y_lo)
        } else {
            (dst.bottom() + 2).min(y_hi)
        };
        let exit_y = if going_down {
            (src.bottom() + 1).min(enter_y)
        } else {
            src.y.saturating_sub(1).max(enter_y)
        };

        let straight_clear = is_v_corridor_clear(sx, y_lo, y_hi, edge.src, edge.dst, self.rects, 0);
        let direct_clear = straight_clear
            && is_v_corridor_clear(dx, y_lo, y_hi, edge.src, edge.dst, self.rects, 0);

        let (pts, label_anchor, left_aligned) = if sx == dx && straight_clear {
            let mid_y = (y_lo + y_hi) / 2;
            (
                vec![(sx, sy_border), (dx, dy_border)],
                (sx + 2, mid_y),
                true,
            )
        } else if direct_clear && y_hi >= y_lo {
            // Fan-out / fan-in Z-bend on `enter_y` (strictly above arrowhead row `y_hi`), so
            // multiple edges entering `dst` merge into one crisp `┬`/`├`/`┤`/`+` junction!
            let pts = vec![
                (sx, sy_border),
                (sx, enter_y),
                (dx, enter_y),
                (dx, dy_border),
            ];
            // Center horizontal branch labels symmetrically relative to the vertical stem `sx`
            // so left and right fork labels (e.g. `通过` vs `拒绝`) sit mirrored with equal gaps.
            let max_w = edge
                .label
                .as_deref()
                .map(|l| l.split('\n').map(str_display_width).max().unwrap_or(0))
                .unwrap_or(0);
            let span = sx.abs_diff(dx);
            let inner = span.saturating_sub(1);
            let label_x = if max_w == 0 {
                (sx + dx) / 2
            } else if dx < sx {
                let gap_to_stem = inner.saturating_sub(max_w).div_ceil(2).max(1);
                sx.saturating_sub(gap_to_stem + max_w)
            } else {
                let gap_to_stem = inner.saturating_sub(max_w).div_ceil(2).max(1);
                sx + 1 + gap_to_stem
            };
            let anchor_y = if going_down {
                enter_y.saturating_sub(1).max(y_lo)
            } else {
                (enter_y + 1).min(y_hi)
            };
            (pts, (label_x, anchor_y), true)
        } else {
            // Multi-layer span obstructed by intermediate box: find a clear vertical corridor column
            // with >= 3-col breathing clearance from intermediate boxes & placed edge labels,
            // then merge cleanly at `(dx, enter_y)`.
            let fallback_x = self.base_max_x + 3 + self.corridor_track * 4;
            let corridor_x = self.find_clear_v_corridor(sx.max(dx), y_lo, y_hi, edge, fallback_x);
            self.used_corridors.insert(corridor_x);
            if corridor_x >= self.base_max_x {
                self.corridor_track += 1;
            }
            let pts = vec![
                (sx, sy_border),
                (sx, exit_y),
                (corridor_x, exit_y),
                (corridor_x, enter_y),
                (dx, enter_y),
                (dx, dy_border),
            ];
            (pts, (corridor_x + 2, (exit_y + enter_y) / 2), true)
        };

        draw_polyline(self.canvas, &pts, edge, src_compact, self.use_ascii);
        if let Some(lbl) = &edge.label {
            place_label_near(
                self.canvas,
                label_anchor.0,
                label_anchor.1,
                lbl,
                left_aligned,
                self.rects,
                &mut self.label_boxes,
            );
        }
    }

    fn draw_forward_horizontal(&mut self, edge: &IndexedEdge, src_compact: bool) {
        let src = self.rects[edge.src];
        let dst = self.rects[edge.dst];
        let sy = src.cy();
        let dy = dst.cy();

        // Same column fallback: detour to the right.
        if src.right() >= dst.x && dst.right() >= src.x {
            let detour_x = src.right().max(dst.right()) + 3;
            let pts = vec![
                (src.right(), sy),
                (detour_x, sy),
                (detour_x, dy),
                (dst.right(), dy),
            ];
            draw_polyline(self.canvas, &pts, edge, src_compact, self.use_ascii);
            if let Some(lbl) = &edge.label {
                place_label_near(
                    self.canvas,
                    detour_x + 2,
                    (sy + dy) / 2,
                    lbl,
                    true,
                    self.rects,
                    &mut self.label_boxes,
                );
            }
            return;
        }

        let going_right = src.right() < dst.x;
        let (sx_border, dx_border, x_lo, x_hi) = if going_right {
            (src.right(), dst.x, src.right() + 1, dst.x.saturating_sub(1))
        } else {
            (src.x, dst.right(), dst.right() + 1, src.x.saturating_sub(1))
        };

        let enter_x = if going_right {
            dst.x.saturating_sub(2).max(x_lo)
        } else {
            (dst.right() + 2).min(x_hi)
        };
        let exit_x = if going_right {
            (src.right() + 1).min(enter_x)
        } else {
            src.x.saturating_sub(1).max(enter_x)
        };

        let straight_clear = is_h_corridor_clear(sy, x_lo, x_hi, edge.src, edge.dst, self.rects, 0);
        let direct_clear = straight_clear
            && is_h_corridor_clear(dy, x_lo, x_hi, edge.src, edge.dst, self.rects, 0);

        let (pts, label_anchor) = if sy == dy && straight_clear {
            let mid_x = (x_lo + x_hi) / 2;
            (
                vec![(sx_border, sy), (dx_border, dy)],
                (mid_x, sy.saturating_sub(1)),
            )
        } else if direct_clear && x_hi >= x_lo {
            let pts = vec![
                (sx_border, sy),
                (enter_x, sy),
                (enter_x, dy),
                (dx_border, dy),
            ];
            let mid_x = (x_lo + x_hi) / 2;
            (pts, (mid_x, sy.saturating_sub(1)))
        } else {
            let fallback_y = self.base_max_y + 2 + self.corridor_track * 3;
            let corridor_y = self.find_clear_h_corridor(sy.max(dy), x_lo, x_hi, edge, fallback_y);
            self.used_corridors.insert(corridor_y);
            if corridor_y >= self.base_max_y {
                self.corridor_track += 1;
            }
            let pts = vec![
                (sx_border, sy),
                (exit_x, sy),
                (exit_x, corridor_y),
                (enter_x, corridor_y),
                (enter_x, dy),
                (dx_border, dy),
            ];
            (pts, ((exit_x + enter_x) / 2, corridor_y.saturating_sub(1)))
        };

        draw_polyline(self.canvas, &pts, edge, src_compact, self.use_ascii);
        if let Some(lbl) = &edge.label {
            place_label_near(
                self.canvas,
                label_anchor.0,
                label_anchor.1,
                lbl,
                false,
                self.rects,
                &mut self.label_boxes,
            );
        }
    }

    fn draw_back_edge(&mut self, edge: &IndexedEdge) {
        let src = self.rects[edge.src];
        let dst = self.rects[edge.dst];
        if self.horizontal {
            // Route via dedicated bottom return channel.
            let chan_y = self.base_max_y + 2 + self.back_track * 3;
            let sx = src.cx();
            let dx = if dst.cx() == sx {
                (dst.cx() + 1).min(dst.right())
            } else {
                dst.cx()
            };
            let pts = vec![
                (sx, src.bottom()),
                (sx, chan_y),
                (dx, chan_y),
                (dx, dst.bottom()),
            ];
            draw_polyline(self.canvas, &pts, edge, false, self.use_ascii);
            if let Some(lbl) = &edge.label {
                place_label_near(
                    self.canvas,
                    (sx + dx) / 2,
                    chan_y + 1,
                    lbl,
                    false,
                    self.rects,
                    &mut self.label_boxes,
                );
            }
        } else {
            // Route via dedicated right-side return channel so cycles never cross intermediate boxes!
            let chan_x = self.base_max_x + 3 + self.back_track * 4;
            let sy = src.cy();
            let dy = if dst.cy() == sy {
                (dst.cy() + 1).min(dst.bottom())
            } else {
                dst.cy()
            };
            let pts = vec![
                (src.right(), sy),
                (chan_x, sy),
                (chan_x, dy),
                (dst.right(), dy),
            ];
            draw_polyline(self.canvas, &pts, edge, false, self.use_ascii);
            if let Some(lbl) = &edge.label {
                place_label_near(
                    self.canvas,
                    chan_x + 2,
                    (sy + dy) / 2,
                    lbl,
                    true,
                    self.rects,
                    &mut self.label_boxes,
                );
            }
        }
    }

    fn draw_self_loop(&mut self, edge: &IndexedEdge) {
        let node_r = self.rects[edge.src];
        let loop_x = node_r.right() + 4;
        let y1 = node_r.y + (node_r.h > 2) as usize;
        let y2 = (y1 + 2).min(node_r.bottom());
        let (y_top, y_bot) = if y1 == y2 {
            (node_r.y, node_r.y + 2)
        } else {
            (y1, y2)
        };
        let pts = vec![
            (node_r.right(), y_top),
            (loop_x, y_top),
            (loop_x, y_bot),
            (node_r.right(), y_bot),
        ];
        draw_polyline(self.canvas, &pts, edge, false, self.use_ascii);
        if let Some(lbl) = &edge.label {
            place_label_near(
                self.canvas,
                loop_x + 2,
                (y_top + y_bot) / 2,
                lbl,
                true,
                self.rects,
                &mut self.label_boxes,
            );
        }
    }

    fn find_clear_v_corridor(
        &self,
        preferred_x: usize,
        y_lo: usize,
        y_hi: usize,
        edge: &IndexedEdge,
        fallback_x: usize,
    ) -> usize {
        const BYPASS_CLEARANCE: usize = 3;
        let search_limit = fallback_x.saturating_sub(preferred_x) + 24;
        for offset in 0..=search_limit {
            let rx = preferred_x + offset;
            if !self
                .used_corridors
                .iter()
                .any(|&u| u.abs_diff(rx) < BYPASS_CLEARANCE)
                && is_v_corridor_clear(
                    rx,
                    y_lo,
                    y_hi,
                    edge.src,
                    edge.dst,
                    self.rects,
                    BYPASS_CLEARANCE,
                )
                && is_v_labels_clear(rx, y_lo, y_hi, &self.label_boxes, BYPASS_CLEARANCE)
            {
                return rx;
            }
            if offset > 0 && offset <= preferred_x {
                let lx = preferred_x - offset;
                if !self
                    .used_corridors
                    .iter()
                    .any(|&u| u.abs_diff(lx) < BYPASS_CLEARANCE)
                    && is_v_corridor_clear(
                        lx,
                        y_lo,
                        y_hi,
                        edge.src,
                        edge.dst,
                        self.rects,
                        BYPASS_CLEARANCE,
                    )
                    && is_v_labels_clear(lx, y_lo, y_hi, &self.label_boxes, BYPASS_CLEARANCE)
                {
                    return lx;
                }
            }
        }
        fallback_x
    }

    fn find_clear_h_corridor(
        &self,
        preferred_y: usize,
        x_lo: usize,
        x_hi: usize,
        edge: &IndexedEdge,
        fallback_y: usize,
    ) -> usize {
        let search_limit = fallback_y.saturating_sub(preferred_y) + 16;
        for offset in 0..=search_limit {
            let by = preferred_y + offset;
            if !self.used_corridors.iter().any(|&u| u.abs_diff(by) < 2)
                && is_h_corridor_clear(by, x_lo, x_hi, edge.src, edge.dst, self.rects, 2)
                && is_h_labels_clear(by, x_lo, x_hi, &self.label_boxes, 1)
            {
                return by;
            }
            if offset > 0 && offset <= preferred_y {
                let ty = preferred_y - offset;
                if !self.used_corridors.iter().any(|&u| u.abs_diff(ty) < 2)
                    && is_h_corridor_clear(ty, x_lo, x_hi, edge.src, edge.dst, self.rects, 2)
                    && is_h_labels_clear(ty, x_lo, x_hi, &self.label_boxes, 1)
                {
                    return ty;
                }
            }
        }
        fallback_y
    }
}

fn is_v_corridor_clear(
    x: usize,
    y_lo: usize,
    y_hi: usize,
    src_idx: usize,
    dst_idx: usize,
    rects: &[Rect],
    margin: usize,
) -> bool {
    if y_lo > y_hi {
        return true;
    }
    for (idx, r) in rects.iter().enumerate() {
        if idx == src_idx || idx == dst_idx {
            continue;
        }
        let x_min = r.x.saturating_sub(margin);
        let x_max = r.right() + margin;
        if x >= x_min && x <= x_max && !(y_hi < r.y || y_lo > r.bottom()) {
            return false;
        }
    }
    true
}

fn is_h_corridor_clear(
    y: usize,
    x_lo: usize,
    x_hi: usize,
    src_idx: usize,
    dst_idx: usize,
    rects: &[Rect],
    margin: usize,
) -> bool {
    if x_lo > x_hi {
        return true;
    }
    for (idx, r) in rects.iter().enumerate() {
        if idx == src_idx || idx == dst_idx {
            continue;
        }
        let y_min = r.y.saturating_sub(margin);
        let y_max = r.bottom() + margin;
        if y >= y_min && y <= y_max && !(x_hi < r.x || x_lo > r.right()) {
            return false;
        }
    }
    true
}

fn is_v_labels_clear(
    x: usize,
    y_lo: usize,
    y_hi: usize,
    label_boxes: &[Rect],
    margin: usize,
) -> bool {
    if y_lo > y_hi {
        return true;
    }
    for lb in label_boxes {
        let x_min = lb.x.saturating_sub(margin);
        let x_max = lb.right() + margin;
        if x >= x_min && x <= x_max && !(y_hi < lb.y || y_lo > lb.bottom()) {
            return false;
        }
    }
    true
}

fn is_h_labels_clear(
    y: usize,
    x_lo: usize,
    x_hi: usize,
    label_boxes: &[Rect],
    margin: usize,
) -> bool {
    if x_lo > x_hi {
        return true;
    }
    for lb in label_boxes {
        let y_min = lb.y.saturating_sub(margin);
        let y_max = lb.bottom() + margin;
        if y >= y_min && y <= y_max && !(x_hi < lb.x || x_lo > lb.right()) {
            return false;
        }
    }
    true
}

fn edge_chars(style: EdgeStyle, use_ascii: bool) -> (char, char) {
    match (style, use_ascii) {
        (EdgeStyle::Solid, false) => ('─', '│'),
        (EdgeStyle::Solid, true) => ('-', '|'),
        (EdgeStyle::Dotted, false) => ('┄', '┆'),
        (EdgeStyle::Dotted, true) => ('.', ':'),
        (EdgeStyle::Thick, false) => ('━', '┃'),
        (EdgeStyle::Thick, true) => ('=', '|'),
    }
}

fn corner_char(
    in_dx: isize,
    in_dy: isize,
    out_dx: isize,
    out_dy: isize,
    style: EdgeStyle,
    use_ascii: bool,
) -> char {
    if use_ascii {
        return '+';
    }
    let thick = style == EdgeStyle::Thick;
    // Coming from left (in_dx > 0) / going down (out_dy > 0) => ┐, etc.
    match (
        (in_dx.signum(), in_dy.signum()),
        (out_dx.signum(), out_dy.signum()),
    ) {
        ((1, 0), (0, 1)) | ((0, -1), (-1, 0)) => {
            if thick {
                '┓'
            } else {
                '┐'
            }
        }
        ((1, 0), (0, -1)) | ((0, 1), (-1, 0)) => {
            if thick {
                '┛'
            } else {
                '┘'
            }
        }
        ((-1, 0), (0, 1)) | ((0, -1), (1, 0)) => {
            if thick {
                '┏'
            } else {
                '┌'
            }
        }
        ((-1, 0), (0, -1)) | ((0, 1), (1, 0)) => {
            if thick {
                '┗'
            } else {
                '└'
            }
        }
        _ => {
            if thick {
                '╋'
            } else {
                '┼'
            }
        }
    }
}

fn arrow_char(dx: isize, dy: isize, use_ascii: bool) -> char {
    if use_ascii {
        match (dx.signum(), dy.signum()) {
            (0, 1) => 'v',
            (0, -1) => '^',
            (1, 0) => '>',
            (-1, 0) => '<',
            _ => '*',
        }
    } else {
        match (dx.signum(), dy.signum()) {
            (0, 1) => '▼',
            (0, -1) => '▲',
            (1, 0) => '►',
            (-1, 0) => '◄',
            _ => '●',
        }
    }
}

fn draw_polyline(
    canvas: &mut Canvas,
    raw_pts: &[(usize, usize)],
    edge: &IndexedEdge,
    src_compact: bool,
    use_ascii: bool,
) {
    // Collapse consecutive duplicate points.
    let mut pts: Vec<(usize, usize)> = Vec::with_capacity(raw_pts.len());
    for &p in raw_pts {
        if pts.last() != Some(&p) {
            pts.push(p);
        }
    }
    if pts.len() < 2 {
        return;
    }

    let (h_ch, v_ch) = edge_chars(edge.style, use_ascii);

    // Build cell-by-cell walk excluding border endpoints pts[0] and pts[last].
    let mut walk: Vec<(usize, usize)> = Vec::new();
    for seg in pts.windows(2) {
        let (x0, y0) = seg[0];
        let (x1, y1) = seg[1];
        if x0 == x1 {
            if y1 > y0 {
                for y in (y0 + 1)..=y1 {
                    walk.push((x0, y));
                }
            } else {
                for y in (y1..y0).rev() {
                    walk.push((x0, y));
                }
            }
        } else if y0 == y1 {
            if x1 > x0 {
                for x in (x0 + 1)..=x1 {
                    walk.push((x, y0));
                }
            } else {
                for x in (x1..x0).rev() {
                    walk.push((x, y0));
                }
            }
        }
    }

    // Pop final cell (which is the target border itself).
    if walk.last() == pts.last() {
        walk.pop();
    }

    // Source border exit junction (Unicode only, skipped on compact markers & start-arrow edges).
    if !use_ascii && !src_compact && !edge.has_arrow_start && !walk.is_empty() {
        let (bx, by) = pts[0];
        let (nx, ny) = walk[0];
        let stub = if nx > bx {
            '╶'
        } else if nx < bx {
            '╴'
        } else if ny > by {
            '╷'
        } else {
            '╵'
        };
        canvas.set_line(bx, by, stub, CellRole::Junction, false);
    }

    if walk.is_empty() {
        return;
    }

    // Draw interior line segments.
    for i in 0..walk.len() {
        let (x, y) = walk[i];
        let prev = if i == 0 { pts[0] } else { walk[i - 1] };
        let next = if i + 1 < walk.len() {
            walk[i + 1]
        } else {
            *pts.last().unwrap()
        };

        let in_dx = x as isize - prev.0 as isize;
        let in_dy = y as isize - prev.1 as isize;
        let out_dx = next.0 as isize - x as isize;
        let out_dy = next.1 as isize - y as isize;

        let is_turn = (in_dx != 0 && out_dy != 0) || (in_dy != 0 && out_dx != 0);
        if is_turn {
            let c = corner_char(in_dx, in_dy, out_dx, out_dy, edge.style, use_ascii);
            canvas.set_line(x, y, c, CellRole::Corner, use_ascii);
        } else if in_dx != 0 || out_dx != 0 {
            canvas.set_line(x, y, h_ch, CellRole::Line, use_ascii);
        } else {
            canvas.set_line(x, y, v_ch, CellRole::Line, use_ascii);
        }
    }

    // End arrowhead at the last cell before target border.
    if edge.has_arrow_end {
        let (ax, ay) = *walk.last().unwrap();
        let (tx, ty) = *pts.last().unwrap();
        let dx = tx as isize - ax as isize;
        let dy = ty as isize - ay as isize;
        canvas.set(ax, ay, arrow_char(dx, dy, use_ascii), CellRole::Arrow);
    }

    // Start arrowhead (bidirectional edges) at the first cell leaving source border.
    if edge.has_arrow_start {
        let (ax, ay) = walk[0];
        let (sx, sy) = pts[0];
        let dx = sx as isize - ax as isize;
        let dy = sy as isize - ay as isize;
        canvas.set(ax, ay, arrow_char(dx, dy, use_ascii), CellRole::Arrow);
    }
}

fn place_label_near(
    canvas: &mut Canvas,
    anchor_x: usize,
    anchor_y: usize,
    label: &str,
    left_aligned: bool,
    node_rects: &[Rect],
    label_boxes: &mut Vec<Rect>,
) {
    let lines: Vec<&str> = label.split('\n').collect();
    let max_w = lines
        .iter()
        .map(|l| str_display_width(l))
        .max()
        .unwrap_or(0);
    if max_w == 0 {
        return;
    }
    let h = lines.len();
    let base_x = if left_aligned {
        anchor_x
    } else {
        anchor_x.saturating_sub(max_w / 2)
    };
    let base_y = anchor_y.saturating_sub(h / 2);

    // Try candidate offsets so label never overwrites a node box or another edge label.
    let candidates = [
        (base_x, base_y),
        (anchor_x + 1, base_y),
        (base_x, base_y + 1),
        (base_x, base_y.saturating_sub(1)),
        (anchor_x + 2, base_y),
        (base_x.saturating_sub(max_w + 1), base_y),
    ];

    let mut chosen = (base_x, base_y);
    'outer: for &(cx, cy) in &candidates {
        let cand = Rect {
            x: cx,
            y: cy,
            w: max_w,
            h,
        };
        if node_rects.iter().any(|r| r.overlaps(&cand)) {
            continue;
        }
        if label_boxes.iter().any(|r| r.overlaps(&cand)) {
            continue;
        }
        chosen = (cx, cy);
        break 'outer;
    }

    // If still overlapping a node box, push right until clear.
    let mut final_rect = Rect {
        x: chosen.0,
        y: chosen.1,
        w: max_w,
        h,
    };
    let mut guard = 0;
    while (node_rects.iter().any(|r| r.overlaps(&final_rect))
        || label_boxes.iter().any(|r| r.overlaps(&final_rect)))
        && guard < 60
    {
        final_rect.x += 1;
        guard += 1;
    }

    for (i, line) in lines.iter().enumerate() {
        let lw = str_display_width(line);
        let lx = final_rect.x + max_w.saturating_sub(lw) / 2;
        canvas.draw_text(lx, final_rect.y + i, line, CellRole::Text);
    }
    label_boxes.push(final_rect);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ColorMode, Direction};

    fn make_cjk_flowchart(dir: Direction) -> MermaidGraph {
        let mut g = MermaidGraph {
            direction: dir,
            ..Default::default()
        };
        g.ensure_node(
            "A",
            Some("开始编译".to_string()),
            Some(NodeShape::Rectangle),
        );
        g.ensure_node("B", Some("检查条件".to_string()), Some(NodeShape::Diamond));
        g.ensure_node("C", Some("执行操作".to_string()), Some(NodeShape::Rounded));
        g.ensure_node("D", Some("Сервер".to_string()), Some(NodeShape::Rectangle));
        g.edges.push(MermaidEdge {
            source: "A".into(),
            target: "B".into(),
            label: None,
            style: EdgeStyle::Solid,
            has_arrow_start: false,
            has_arrow_end: true,
        });
        g.edges.push(MermaidEdge {
            source: "B".into(),
            target: "C".into(),
            label: Some("满足".into()),
            style: EdgeStyle::Solid,
            has_arrow_start: false,
            has_arrow_end: true,
        });
        g.edges.push(MermaidEdge {
            source: "B".into(),
            target: "D".into(),
            label: Some("不满足".into()),
            style: EdgeStyle::Dotted,
            has_arrow_start: false,
            has_arrow_end: true,
        });
        g.edges.push(MermaidEdge {
            source: "C".into(),
            target: "D".into(),
            label: None,
            style: EdgeStyle::Thick,
            has_arrow_start: false,
            has_arrow_end: true,
        });
        g
    }

    #[test]
    fn renders_all_four_directions_cleanly() {
        for dir in [Direction::TD, Direction::LR, Direction::BT, Direction::RL] {
            let g = make_cjk_flowchart(dir);
            let out = render_flowchart_ascii(&g, &AsciiRenderOptions::default()).unwrap();
            assert!(
                out.contains("开始编译"),
                "dir={dir:?} missing node A:\n{out}"
            );
            assert!(
                out.contains("检查条件"),
                "dir={dir:?} missing node B:\n{out}"
            );
            assert!(
                out.contains("执行操作"),
                "dir={dir:?} missing node C:\n{out}"
            );
            assert!(out.contains("Сервер"), "dir={dir:?} missing node D:\n{out}");
            assert!(
                out.contains("满足"),
                "dir={dir:?} missing edge label:\n{out}"
            );
        }
    }

    #[test]
    fn cjk_single_box_rows_have_exact_equal_width() {
        for label in [
            "Start",
            "开始编译",
            "待機中",
            "Сервер",
            "A测试1",
            "第一行\nLine2",
        ] {
            let mut g = MermaidGraph::default();
            g.ensure_node("N", Some(label.to_string()), Some(NodeShape::Rectangle));
            let out = render_flowchart_ascii(&g, &AsciiRenderOptions::default()).unwrap();
            let lines: Vec<&str> = out.lines().collect();
            let expected = str_display_width(lines[0]);
            for (i, l) in lines.iter().enumerate() {
                assert_eq!(
                    str_display_width(l),
                    expected,
                    "row {i} width mismatch for '{label}':\n{out}"
                );
            }
        }
    }

    #[test]
    fn pure_ascii_mode_emits_only_ascii_chars() {
        let mut g = MermaidGraph {
            direction: Direction::LR,
            ..Default::default()
        };
        g.ensure_node("S", Some(String::new()), Some(NodeShape::StateStart));
        g.ensure_node("A", Some("Build".into()), Some(NodeShape::Rectangle));
        g.ensure_node("B", Some("Check".into()), Some(NodeShape::Diamond));
        g.ensure_node("C", Some("Sub".into()), Some(NodeShape::Subroutine));
        g.ensure_node("E", Some(String::new()), Some(NodeShape::StateEnd));
        g.edges.push(MermaidEdge {
            source: "S".into(),
            target: "A".into(),
            label: None,
            style: EdgeStyle::Solid,
            has_arrow_start: false,
            has_arrow_end: true,
        });
        g.edges.push(MermaidEdge {
            source: "A".into(),
            target: "B".into(),
            label: Some("ok".into()),
            style: EdgeStyle::Dotted,
            has_arrow_start: false,
            has_arrow_end: true,
        });
        g.edges.push(MermaidEdge {
            source: "B".into(),
            target: "C".into(),
            label: Some("thick".into()),
            style: EdgeStyle::Thick,
            has_arrow_start: true,
            has_arrow_end: true,
        });
        g.edges.push(MermaidEdge {
            source: "C".into(),
            target: "E".into(),
            label: None,
            style: EdgeStyle::Solid,
            has_arrow_start: false,
            has_arrow_end: true,
        });

        let opts = AsciiRenderOptions {
            use_ascii: Some(true),
            ..Default::default()
        };
        let out = render_flowchart_ascii(&g, &opts).unwrap();
        assert!(
            out.is_ascii(),
            "non-ASCII char found in pure ASCII output:\n{out}"
        );
        assert!(out.contains("(*)"));
        assert!(out.contains("((*))"));
    }

    #[test]
    fn state_diagram_with_cycle_terminates_and_renders_retry_edge() {
        let mut g = MermaidGraph {
            direction: Direction::TD,
            is_state_diagram: true,
            ..Default::default()
        };
        g.ensure_node("_start", Some(String::new()), Some(NodeShape::StateStart));
        g.ensure_node("空闲", Some("空闲".into()), Some(NodeShape::Rounded));
        g.ensure_node("处理中", Some("处理中".into()), Some(NodeShape::Rounded));
        g.ensure_node("完成", Some("完成".into()), Some(NodeShape::Rounded));
        g.ensure_node("失败", Some("失败".into()), Some(NodeShape::Rounded));
        g.ensure_node("_end", Some(String::new()), Some(NodeShape::StateEnd));

        for (s, t, lbl) in [
            ("_start", "空闲", None),
            ("空闲", "处理中", Some("开始")),
            ("处理中", "完成", Some("成功")),
            ("处理中", "失败", Some("出错")),
            ("失败", "空闲", Some("重试")),
            ("完成", "_end", None),
        ] {
            g.edges.push(MermaidEdge {
                source: s.into(),
                target: t.into(),
                label: lbl.map(str::to_string),
                style: EdgeStyle::Solid,
                has_arrow_start: false,
                has_arrow_end: true,
            });
        }

        let out = render_flowchart_ascii(&g, &AsciiRenderOptions::default()).unwrap();
        assert!(out.contains("(●)"));
        assert!(out.contains("(◎)"));
        assert!(out.contains("空闲"));
        assert!(out.contains("处理中"));
        assert!(out.contains("失败"));
        assert!(out.contains("重试"));
    }

    #[test]
    fn renders_subgraphs_and_html_color_mode() {
        let mut g = MermaidGraph::default();
        g.ensure_node("A", Some("前端".into()), Some(NodeShape::Rectangle));
        g.ensure_node("B", Some("网关".into()), Some(NodeShape::Rectangle));
        g.ensure_node("C", Some("数据库".into()), Some(NodeShape::Cylinder));
        g.edges.push(MermaidEdge {
            source: "A".into(),
            target: "B".into(),
            label: None,
            style: EdgeStyle::Solid,
            has_arrow_start: false,
            has_arrow_end: true,
        });
        g.edges.push(MermaidEdge {
            source: "B".into(),
            target: "C".into(),
            label: None,
            style: EdgeStyle::Solid,
            has_arrow_start: false,
            has_arrow_end: true,
        });
        g.subgraphs.push(MermaidSubgraph {
            id: "backend".into(),
            label: "后端服务".into(),
            node_ids: vec!["B".into(), "C".into()],
            children: vec![],
            direction: None,
        });

        let out = render_flowchart_ascii(&g, &AsciiRenderOptions::default()).unwrap();
        assert!(out.contains("后端服务"));
        assert!(out.contains("前端"));
        assert!(out.contains("网关"));
        assert!(out.contains("数据库"));

        let html = render_flowchart_ascii(
            &g,
            &AsciiRenderOptions {
                color_mode: Some(ColorMode::Html),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(html.contains("<span style=\"color:"));
    }

    #[test]
    fn single_node_layers_align_straight_with_zero_jog() {
        let src = "stateDiagram-v2\n    [*] --> 待機中\n    待機中 --> 処理中: 開始\n    処理中 --> 完了: 成功\n    処理中 --> エラー: 失敗\n    エラー --> 待機中: リトライ\n    完了 --> [*]";
        for use_ascii in [false, true] {
            let opts = AsciiRenderOptions {
                use_ascii: Some(use_ascii),
                ..Default::default()
            };
            let out = crate::render_ascii(src, &opts).unwrap();
            let lines: Vec<&str> = out.lines().collect();
            let start_row = lines
                .iter()
                .position(|l| l.contains(if use_ascii { "(*)" } else { "(●)" }))
                .expect("start marker missing");
            let wait_row = lines
                .iter()
                .position(|l| l.contains("待機中"))
                .expect("待機中 missing");
            // Every row strictly between start marker and top border of 待機中 must be a pure
            // straight drop (no horizontal segment `-`/`─` or corners `└`/`┌`/`+`).
            for line in &lines[(start_row + 1)..(wait_row - 1)] {
                assert!(
                    !line.contains('─') && !line.contains('-') && !line.contains('+'),
                    "unexpected jog between start and 待機中 (use_ascii={use_ascii}):\n{out}"
                );
            }
            if use_ascii {
                assert!(!out.contains("++"), "unexpected ++ jog:\n{out}");
            }
        }
    }

    #[test]
    fn converging_edges_merge_cleanly_above_single_centered_arrowhead() {
        let src = "graph TD\n    A[开始] --> B{检查条件}\n    B -->|满足| C[执行操作]\n    B -->|不满足| D[结束]\n    C --> D";
        for use_ascii in [false, true] {
            let opts = AsciiRenderOptions {
                use_ascii: Some(use_ascii),
                ..Default::default()
            };
            let out = crate::render_ascii(src, &opts).unwrap();
            let lines: Vec<&str> = out.lines().collect();
            let end_label_row = lines
                .iter()
                .position(|l| l.contains("结束"))
                .expect("结束 missing");
            // Arrowhead row immediately above `结束`'s top border.
            let arrow_row = lines[end_label_row - 2];
            let arrow_ch = if use_ascii { 'v' } else { '▼' };
            assert_eq!(
                arrow_row.chars().filter(|&c| c == arrow_ch).count(),
                1,
                "expected single centered arrowhead entering 结束 (use_ascii={use_ascii}):\n{out}"
            );
            assert!(
                !arrow_row.contains("v-v")
                    && !arrow_row.contains("vv")
                    && !arrow_row.contains("▼▼")
                    && !arrow_row.contains("─▼")
                    && !arrow_row.contains("▼─")
                    && !arrow_row.contains("-v")
                    && !arrow_row.contains("v-"),
                "horizontal line or double arrowhead on arrow row (use_ascii={use_ascii}):\n{out}"
            );
        }
    }

    #[test]
    fn diamond_markers_preserve_exact_cjk_width_and_bypass_keeps_wide_clearance() {
        // 1. Standalone CJK / multiline diamond rows have exact equal display width.
        for use_ascii in [false, true] {
            for label in ["Check", "检查条件", "A测试1", "第一行\nLine2"] {
                let mut g = MermaidGraph::default();
                g.ensure_node("D", Some(label.to_string()), Some(NodeShape::Diamond));
                let opts = AsciiRenderOptions {
                    use_ascii: Some(use_ascii),
                    ..Default::default()
                };
                let out = render_flowchart_ascii(&g, &opts).unwrap();
                let lines: Vec<&str> = out.lines().collect();
                let expected = str_display_width(lines[0]);
                for (i, l) in lines.iter().enumerate() {
                    assert_eq!(
                        str_display_width(l),
                        expected,
                        "diamond row {i} width mismatch (use_ascii={use_ascii}) for '{label}':\n{out}"
                    );
                }
                if use_ascii {
                    if label.is_ascii() {
                        assert!(out.is_ascii());
                    }
                    assert!(out.contains("< "));
                    assert!(out.contains(" >"));
                } else {
                    assert!(out.contains("‹ "));
                    assert!(out.contains(" ›"));
                }
            }
        }

        // 2. Bypass channel stays >= 3 columns clear of `满足` and intermediate box `执行操作`.
        let src = "graph TD\n    A[开始编译] --> B{检查条件}\n    B -->|满足| C[执行操作]\n    B -->|不满足| D[结束]\n    C --> D";
        for use_ascii in [false, true] {
            let opts = AsciiRenderOptions {
                use_ascii: Some(use_ascii),
                ..Default::default()
            };
            let out = crate::render_ascii(src, &opts).unwrap();
            let bar = if use_ascii { '|' } else { '│' };
            let yes_line = out
                .lines()
                .find(|l| l.contains("满足") && !l.contains("不满足"))
                .unwrap_or_else(|| panic!("missing 满足 line:\n{out}"));
            assert!(
                !yes_line.contains(&format!("{bar} 满足 {bar}")),
                "bypass line trapped 满足 like a table cell (use_ascii={use_ascii}):\n{out}"
            );
            // At least 3 spaces between 满足 and the bypass bar to its right.
            let after_yes = yes_line.split("满足").nth(1).unwrap();
            let leading_spaces = after_yes.chars().take_while(|&c| c == ' ').count();
            assert!(
                leading_spaces >= 3,
                "expected >= 3 spaces between 满足 and bypass channel, got {leading_spaces} (use_ascii={use_ascii}):\n{out}"
            );
        }
    }

    #[test]
    fn diamond_bottom_exit_and_fork_labels_are_symmetric_and_fork_uses_line_color() {
        let src = "graph TD\n    A[提交请求] --> B{风控校验}\n    B -->|通过| C[创建订单]\n    B -->|拒绝| D[返回错误]";
        let plain = crate::render_ascii(src, &AsciiRenderOptions::default()).unwrap();
        let lines: Vec<&str> = plain.lines().collect();

        // 1. Diamond bottom border has exact equal horizontal dashes left & right of `┬`.
        let diamond_bot = lines
            .iter()
            .find(|l| l.contains('◇') && l.contains('┬'))
            .unwrap_or_else(|| panic!("missing diamond bottom exit row:\n{plain}"));
        let trimmed = diamond_bot.trim();
        let inner = trimmed
            .strip_prefix('◇')
            .and_then(|s| s.strip_suffix('◇'))
            .expect("diamond bottom wrapped in ◇");
        let (left_bar, right_bar) = inner.split_once('┬').expect("diamond bottom exit ┬");
        assert_eq!(
            left_bar.chars().count(),
            right_bar.chars().count(),
            "diamond exit ┬ must sit dead-center: {trimmed}"
        );

        // 2. Fork labels `通过` and `拒绝` sit symmetrically spaced from center stem `│`.
        let lbl_row = lines
            .iter()
            .find(|l| l.contains("通过") && l.contains("拒绝"))
            .unwrap_or_else(|| panic!("missing fork label row:\n{plain}"));
        let (left_part, right_part) = lbl_row.split_once('│').expect("missing center stem │");
        let left_gap = left_part
            .split("通过")
            .nth(1)
            .unwrap()
            .chars()
            .take_while(|&c| c == ' ')
            .count();
        let right_gap = right_part.chars().take_while(|&c| c == ' ').count();
        assert_eq!(
            left_gap, right_gap,
            "fork labels must have equal gap to center stem │ (left={left_gap}, right={right_gap}):\n{plain}"
        );

        // 3. In HTML color mode, the edge fork `┴` uses theme.line color (not theme.border).
        let html = crate::render_ascii(
            src,
            &AsciiRenderOptions {
                color_mode: Some(ColorMode::Html),
                theme: Some(crate::types::PartialAsciiTheme {
                    border: Some("#445566".to_string()),
                    line: Some("#7a8478".to_string()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
        let fork_line = html
            .lines()
            .find(|l| l.contains('┴'))
            .unwrap_or_else(|| panic!("missing fork ┴ line:\n{html}"));
        assert!(
            fork_line.contains("<span style=\"color:#7a8478\">") && !fork_line.contains("#445566"),
            "fork ┴ must render in edge line color #7a8478 instead of border #445566:\n{fork_line}"
        );
    }
}
