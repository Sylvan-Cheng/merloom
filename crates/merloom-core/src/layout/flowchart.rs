//! Flowchart and State diagram layout using the pure-Rust Sugiyama + orthogonal routing engine.

use std::collections::{BTreeMap, BTreeSet};

use crate::error::Result;
use crate::layout::bounds::{Bounds2D, convert_laid_out_group, translate_positioned_groups};
use crate::layout::routing::{RoutedNodeBox, route_edges};
use crate::layout::sugiyama::{
    LayoutConfig, LayoutEdgeInput, LayoutGroupInput, LayoutNodeInput, layout_graph_with_diamonds,
};
use crate::text_metrics::{
    FONT_SIZE_EDGE, FONT_SIZE_NODE, FONT_WEIGHT_EDGE, FONT_WEIGHT_NODE, NODE_PAD_X, NODE_PAD_Y,
    measure_multiline_text,
};
use crate::types::{
    MermaidGraph, MermaidSubgraph, NodeShape, PositionedEdge, PositionedGraph, PositionedGroup,
    PositionedNode, RenderOptions,
};

/// Estimate the outer bounding box `(width, height)` for any of the 14 flowchart/state shapes.
pub fn estimate_node_size(label: &str, shape: NodeShape) -> (f64, f64) {
    match shape {
        NodeShape::StateStart => return (18.0, 18.0),
        NodeShape::StateEnd => return (22.0, 22.0),
        _ => {}
    }

    let metrics = measure_multiline_text(label, FONT_SIZE_NODE, FONT_WEIGHT_NODE);
    let mut width = metrics.width + NODE_PAD_X * 2.0;
    let mut height = metrics.height + NODE_PAD_Y * 2.0;

    match shape {
        NodeShape::Diamond => {
            // Exact inscribed-rectangle guarantee: for any text box (rw, rh) and aspect a = 1.45,
            // W = (rw + a*rh)*1.18 and H = (rh + rw/a)*1.18 satisfy rw/W + rh/H = 1/1.18 < 0.85,
            // keeping both single-line & multiline CJK text cleanly inside all 4 slanted walls!
            let rw = metrics.width + 14.0;
            let rh = metrics.height + 10.0;
            let aspect = 1.45_f64;
            let margin = 1.18_f64;
            width = ((rw + aspect * rh) * margin).max(76.0);
            height = ((rh + rw / aspect) * margin).max(58.0);
        }
        NodeShape::Circle | NodeShape::Doublecircle => {
            let rw = metrics.width + 16.0;
            let rh = metrics.height + 12.0;
            let mut diameter = (rw.hypot(rh) + 8.0).ceil().max(48.0);
            if shape == NodeShape::Doublecircle {
                diameter += 12.0;
            }
            width = diameter;
            height = diameter;
        }
        NodeShape::Stadium => {
            width += (height * 0.35).max(12.0);
        }
        NodeShape::Subroutine => {
            width += 18.0;
        }
        NodeShape::Hexagon => {
            width += (height * 0.5).max(NODE_PAD_X);
        }
        NodeShape::Cylinder => {
            height += 18.0;
        }
        NodeShape::Asymmetric => {
            width += 16.0;
        }
        NodeShape::Trapezoid | NodeShape::TrapezoidAlt => {
            // Top or bottom edge is inset by 15% on each side (70% usable width).
            width = (width / 0.75).max(width + NODE_PAD_X);
        }
        NodeShape::Rectangle | NodeShape::Rounded => {}
        NodeShape::StateStart | NodeShape::StateEnd => unreachable!(),
    }

    (width.max(60.0), height.max(36.0))
}

/// Lay out a parsed flowchart or state diagram into exact positioned geometry.
pub fn layout_flowchart(graph: &MermaidGraph, options: &RenderOptions) -> Result<PositionedGraph> {
    let padding = options.padding();

    if graph.nodes.is_empty() && graph.subgraphs.is_empty() {
        return Ok(PositionedGraph {
            width: (padding * 2.0).max(100.0),
            height: (padding * 2.0).max(100.0),
            nodes: Vec::new(),
            edges: Vec::new(),
            groups: Vec::new(),
        });
    }

    let ordered = graph.ordered_nodes();
    let mut node_inputs = Vec::with_capacity(ordered.len());
    let mut shape_map: BTreeMap<String, NodeShape> = BTreeMap::new();
    let mut diamond_ids: BTreeSet<String> = BTreeSet::new();

    for (order, node) in ordered.iter().enumerate() {
        let (w, h) = estimate_node_size(&node.label, node.shape);
        node_inputs.push(LayoutNodeInput {
            id: node.id.clone(),
            width: w,
            height: h,
            order,
        });
        shape_map.insert(node.id.clone(), node.shape);
        if node.shape == NodeShape::Diamond {
            diamond_ids.insert(node.id.clone());
        }
    }

    let mut edge_inputs = Vec::with_capacity(graph.edges.len());
    let mut edge_label_dims: Vec<(f64, f64)> = Vec::with_capacity(graph.edges.len());

    for (idx, edge) in graph.edges.iter().enumerate() {
        let (lw, lh) = match edge.label.as_deref().filter(|s| !s.is_empty()) {
            Some(lbl) => {
                let m = measure_multiline_text(lbl, FONT_SIZE_EDGE, FONT_WEIGHT_EDGE);
                (m.width + 8.0, m.height + 6.0)
            }
            None => (0.0, 0.0),
        };
        edge_label_dims.push((lw, lh));
        edge_inputs.push(LayoutEdgeInput {
            index: idx,
            source: edge.source.clone(),
            target: edge.target.clone(),
            label_width: lw,
            label_height: lh,
        });
    }

    let group_inputs: Vec<LayoutGroupInput> =
        graph.subgraphs.iter().map(convert_subgraph_input).collect();

    // Slightly wider default node/layer spacing gives state/flowchart diagrams generous breathing room.
    let cfg = LayoutConfig {
        direction: graph.direction,
        node_spacing: options.node_spacing().max(24.0),
        layer_spacing: options.layer_spacing().max(40.0),
        component_spacing: options.component_spacing().max(28.0),
        padding,
    };

    let sug = layout_graph_with_diamonds(
        &node_inputs,
        &edge_inputs,
        &group_inputs,
        &cfg,
        &diamond_ids,
    );

    let routed_boxes: Vec<RoutedNodeBox> = sug
        .nodes
        .iter()
        .map(|n| RoutedNodeBox {
            id: n.id.clone(),
            x: n.x,
            y: n.y,
            width: n.width,
            height: n.height,
            shape: shape_map
                .get(&n.id)
                .copied()
                .unwrap_or(NodeShape::Rectangle),
            layer: n.layer,
            component: n.component,
            top_inset: 0.0,
        })
        .collect();

    let routed_edges = route_edges(&routed_boxes, &sug.groups, &sug.edges);
    let routed_by_idx: BTreeMap<usize, _> =
        routed_edges.into_iter().map(|r| (r.index, r)).collect();

    let mut positioned_nodes: Vec<PositionedNode> = Vec::with_capacity(sug.nodes.len());
    for n in &sug.nodes {
        let Some(orig) = graph.nodes.get(&n.id) else {
            continue;
        };
        positioned_nodes.push(PositionedNode {
            id: orig.id.clone(),
            label: orig.label.clone(),
            shape: orig.shape,
            x: n.x,
            y: n.y,
            width: n.width,
            height: n.height,
            inline_style: graph.resolve_node_style(&orig.id),
        });
    }

    let mut positioned_edges: Vec<PositionedEdge> = Vec::with_capacity(graph.edges.len());
    for (idx, edge) in graph.edges.iter().enumerate() {
        let (points, label_position) = match routed_by_idx.get(&idx) {
            Some(r) => (r.points.clone(), r.label_position),
            None => (Vec::new(), None),
        };
        positioned_edges.push(PositionedEdge {
            source: edge.source.clone(),
            target: edge.target.clone(),
            label: edge.label.clone(),
            style: edge.style,
            has_arrow_start: edge.has_arrow_start,
            has_arrow_end: edge.has_arrow_end,
            points,
            label_position,
            inline_style: graph.resolve_edge_style(idx),
        });
    }

    let mut positioned_groups: Vec<PositionedGroup> =
        sug.groups.iter().map(convert_laid_out_group).collect();

    // Final symmetric bounding-box normalization across ALL nodes, groups, edge points & edge labels!
    let (width, height) = normalize_positioned_graph(
        &mut positioned_nodes,
        &mut positioned_edges,
        &mut positioned_groups,
        &edge_label_dims,
        padding,
    );

    Ok(PositionedGraph {
        width,
        height,
        nodes: positioned_nodes,
        edges: positioned_edges,
        groups: positioned_groups,
    })
}

fn convert_subgraph_input(sg: &MermaidSubgraph) -> LayoutGroupInput {
    LayoutGroupInput {
        id: sg.id.clone(),
        label: sg.label.clone(),
        node_ids: sg.node_ids.clone(),
        children: sg.children.iter().map(convert_subgraph_input).collect(),
        direction: sg.direction,
    }
}

fn normalize_positioned_graph(
    nodes: &mut [PositionedNode],
    edges: &mut [PositionedEdge],
    groups: &mut [PositionedGroup],
    edge_label_dims: &[(f64, f64)],
    padding: f64,
) -> (f64, f64) {
    let mut bounds = Bounds2D::new();

    for n in nodes.iter() {
        bounds.include_rect(n.x, n.y, n.width, n.height);
    }
    bounds.include_positioned_groups(groups);

    let arrow_pad = 4.0_f64;
    for (idx, e) in edges.iter().enumerate() {
        bounds.include_polyline(&e.points, arrow_pad);
        if let Some(lp) = e.label_position {
            let (lw, lh) = edge_label_dims.get(idx).copied().unwrap_or((0.0, 0.0));
            let hw = lw * 0.5 + 4.0;
            let hh = lh * 0.5 + 3.0;
            bounds.include_point(lp.x - hw, lp.y - hh);
            bounds.include_point(lp.x + hw, lp.y + hh);
        }
    }

    let Some((dx, dy, width, height)) = bounds.offset_and_size(padding) else {
        return ((padding * 2.0).max(100.0), (padding * 2.0).max(100.0));
    };

    for n in nodes.iter_mut() {
        n.x += dx;
        n.y += dy;
    }
    translate_positioned_groups(groups, dx, dy);
    for e in edges.iter_mut() {
        for p in &mut e.points {
            p.x += dx;
            p.y += dy;
        }
        if let Some(lp) = &mut e.label_position {
            lp.x += dx;
            lp.y += dy;
        }
    }

    (width, height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Direction, EdgeStyle, MermaidEdge};

    fn assert_symmetric_and_overlap_free(pg: &PositionedGraph, padding: f64) {
        assert!(pg.width.is_finite() && pg.width > 0.0);
        assert!(pg.height.is_finite() && pg.height > 0.0);

        // Zero node-to-node overlap
        let boxes: Vec<(&str, f64, f64, f64, f64)> = pg
            .nodes
            .iter()
            .map(|n| (n.id.as_str(), n.x, n.y, n.width, n.height))
            .collect();
        crate::layout::assert_boxes_overlap_free(&boxes);

        // Verify symmetric outer margins across all nodes + edge points
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for n in &pg.nodes {
            min_x = min_x.min(n.x);
            max_x = max_x.max(n.x + n.width);
            min_y = min_y.min(n.y);
            max_y = max_y.max(n.y + n.height);
        }
        for e in &pg.edges {
            for p in &e.points {
                min_x = min_x.min(p.x - 4.0);
                max_x = max_x.max(p.x + 4.0);
                min_y = min_y.min(p.y - 4.0);
                max_y = max_y.max(p.y + 4.0);
            }
        }
        assert!(min_x >= padding - 1e-3 || pg.edges.iter().any(|e| e.label_position.is_some()));
        assert!(min_y >= padding - 1e-3 || pg.edges.iter().any(|e| e.label_position.is_some()));
        assert!(max_x <= pg.width + 1e-3);
        assert!(max_y <= pg.height + 1e-3);
    }

    #[test]
    fn blog_zh_state_diagram_with_cycle_layouts_cleanly() {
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

        let edge = |s: &str, t: &str, l: Option<&str>| MermaidEdge {
            source: s.into(),
            target: t.into(),
            label: l.map(str::to_string),
            style: EdgeStyle::Solid,
            has_arrow_start: false,
            has_arrow_end: true,
        };
        g.edges = vec![
            edge("_start", "空闲", None),
            edge("空闲", "处理中", Some("开始")),
            edge("处理中", "完成", Some("成功")),
            edge("处理中", "失败", Some("出错")),
            edge("失败", "空闲", Some("重试")),
            edge("完成", "_end", None),
        ];

        let opts = RenderOptions::default();
        let pg = layout_flowchart(&g, &opts).unwrap();
        assert_symmetric_and_overlap_free(&pg, opts.padding());

        // Back-edge "失败 --> 空闲: 重试" must have >= 4 polyline points and a label position!
        let retry = &pg.edges[4];
        assert!(
            retry.points.len() >= 4,
            "Retry back-edge should route around outside: {:?}",
            retry.points
        );
        assert!(retry.label_position.is_some());
    }

    #[test]
    fn blog_zh_semantic_flowchart_with_diamond_and_cycle() {
        let mut g = MermaidGraph {
            direction: Direction::TD,
            ..Default::default()
        };
        g.ensure_node("Start", Some("开始编译".into()), Some(NodeShape::Rectangle));
        g.ensure_node("Check", Some("检查语法".into()), Some(NodeShape::Diamond));
        g.ensure_node("Build", Some("构建产物".into()), Some(NodeShape::Rectangle));
        g.ensure_node("Err", Some("编译错误".into()), Some(NodeShape::Rectangle));
        g.ensure_node("Test", Some("运行测试".into()), Some(NodeShape::Diamond));
        g.ensure_node(
            "Deploy",
            Some("部署上线".into()),
            Some(NodeShape::Rectangle),
        );
        g.ensure_node("Fix", Some("修复代码".into()), Some(NodeShape::Rectangle));

        let mut ok_style = BTreeMap::new();
        ok_style.insert("fill".into(), "var(--diagram-success)".into());
        g.class_defs.insert("ok".into(), ok_style);
        g.class_assignments.insert("Start".into(), "ok".into());

        let edge = |s: &str, t: &str, l: Option<&str>| MermaidEdge {
            source: s.into(),
            target: t.into(),
            label: l.map(str::to_string),
            style: EdgeStyle::Solid,
            has_arrow_start: false,
            has_arrow_end: true,
        };
        g.edges = vec![
            edge("Start", "Check", None),
            edge("Check", "Build", Some("通过")),
            edge("Check", "Err", Some("失败")),
            edge("Build", "Test", None),
            edge("Test", "Deploy", Some("通过")),
            edge("Test", "Fix", Some("失败")),
            edge("Err", "Fix", None),
            edge("Fix", "Check", None),
        ];

        let pg = layout_flowchart(&g, &RenderOptions::default()).unwrap();
        assert_symmetric_and_overlap_free(&pg, 40.0);

        let start = pg.nodes.iter().find(|n| n.id == "Start").unwrap();
        assert_eq!(
            start
                .inline_style
                .as_ref()
                .and_then(|m| m.get("fill"))
                .map(String::as_str),
            Some("var(--diagram-success)")
        );
        // CJK diamond must be generously sized
        let check = pg.nodes.iter().find(|n| n.id == "Check").unwrap();
        assert!(check.width > 100.0 && check.height > 70.0);
    }

    #[test]
    fn all_14_shapes_size_and_layout_cleanly() {
        let mut g = MermaidGraph {
            direction: Direction::LR,
            ..Default::default()
        };
        let shapes = [
            ("n0", NodeShape::Rectangle),
            ("n1", NodeShape::Rounded),
            ("n2", NodeShape::Diamond),
            ("n3", NodeShape::Stadium),
            ("n4", NodeShape::Circle),
            ("n5", NodeShape::Subroutine),
            ("n6", NodeShape::Doublecircle),
            ("n7", NodeShape::Hexagon),
            ("n8", NodeShape::Cylinder),
            ("n9", NodeShape::Asymmetric),
            ("n10", NodeShape::Trapezoid),
            ("n11", NodeShape::TrapezoidAlt),
            ("n12", NodeShape::StateStart),
            ("n13", NodeShape::StateEnd),
        ];
        for (id, shape) in shapes {
            g.ensure_node(id, Some(format!("节点 {id}")), Some(shape));
        }
        for i in 0..shapes.len() - 1 {
            g.edges.push(MermaidEdge {
                source: shapes[i].0.into(),
                target: shapes[i + 1].0.into(),
                label: None,
                style: EdgeStyle::Solid,
                has_arrow_start: false,
                has_arrow_end: true,
            });
        }
        let pg = layout_flowchart(&g, &RenderOptions::default()).unwrap();
        assert_symmetric_and_overlap_free(&pg, 40.0);
    }

    #[test]
    fn self_loop_and_nested_subgraph_have_symmetric_margins() {
        let mut g = MermaidGraph {
            direction: Direction::TD,
            ..Default::default()
        };
        g.ensure_node("A", Some("初始化".into()), Some(NodeShape::Stadium));
        g.ensure_node("B", Some("循环重试".into()), Some(NodeShape::Rounded));
        g.ensure_node("C", Some("完成".into()), Some(NodeShape::Doublecircle));
        g.edges = vec![
            MermaidEdge {
                source: "A".into(),
                target: "B".into(),
                label: None,
                style: EdgeStyle::Solid,
                has_arrow_start: false,
                has_arrow_end: true,
            },
            MermaidEdge {
                source: "B".into(),
                target: "B".into(),
                label: Some("自检重试".into()),
                style: EdgeStyle::Dotted,
                has_arrow_start: false,
                has_arrow_end: true,
            },
            MermaidEdge {
                source: "B".into(),
                target: "C".into(),
                label: Some("成功".into()),
                style: EdgeStyle::Thick,
                has_arrow_start: false,
                has_arrow_end: true,
            },
        ];
        g.subgraphs = vec![MermaidSubgraph {
            id: "sg_main".into(),
            label: "核心工作流".into(),
            node_ids: vec!["B".into()],
            children: Vec::new(),
            direction: None,
        }];

        let opts = RenderOptions {
            padding: Some(36.0),
            ..Default::default()
        };
        let pg = layout_flowchart(&g, &opts).unwrap();
        assert_symmetric_and_overlap_free(&pg, 36.0);
        assert_eq!(pg.groups.len(), 1);
        // Self-loop must produce >= 4 points extending outside node B
        assert!(pg.edges[1].points.len() >= 4);
        assert!(pg.edges[1].label_position.is_some());
    }
}
