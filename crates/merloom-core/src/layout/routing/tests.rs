use crate::layout::sugiyama::{LaidOutEdgeMeta, LaidOutGroup};
use crate::text_metrics::{
    FONT_SIZE_GROUP, FONT_WEIGHT_GROUP, GROUP_HEADER_HEIGHT, measure_text_width,
};
use crate::types::{Direction, NodeShape, Point};

use super::context::{Rect, segment_rect_overlap_len, segments_properly_cross};
use super::{
    RoutedNodeBox, RoutingOptions, clip_point_to_shape, route_edges, route_edges_with_options,
};

#[test]
fn diamond_clip_lands_on_exact_slanted_edge() {
    let node = RoutedNodeBox {
        id: "D".into(),
        x: 100.0,
        y: 100.0,
        width: 80.0,
        height: 80.0,
        shape: NodeShape::Diamond,
        layer: 0,
        component: 0,
        top_inset: 0.0,
    };
    // Vertical ray coming from above at x = 160 (20px right of center cx=140):
    // Diamond top=(140,100), right=(180,140) -> edge is y = 100 + (x - 140) = 120!
    let clipped = clip_point_to_shape(Point::new(160.0, 100.0), Point::new(160.0, 60.0), &node);
    assert!((clipped.x - 160.0).abs() < 1e-4);
    assert!((clipped.y - 120.0).abs() < 1e-4);
}

#[test]
fn circle_clip_lands_on_exact_circumference() {
    let node = RoutedNodeBox {
        id: "C".into(),
        x: 100.0,
        y: 100.0,
        width: 60.0,
        height: 60.0,
        shape: NodeShape::Circle,
        layer: 0,
        component: 0,
        top_inset: 0.0,
    };
    // Center = (130, 130), r = 30. Vertical ray at x = 148 (dx = 18) -> dy = -24 -> y = 106!
    let clipped = clip_point_to_shape(Point::new(148.0, 100.0), Point::new(148.0, 50.0), &node);
    let dist = ((clipped.x - 130.0).powi(2) + (clipped.y - 130.0).powi(2)).sqrt();
    assert!((dist - 30.0).abs() < 1e-4);
    assert!((clipped.x - 148.0).abs() < 1e-4);
    assert!((clipped.y - 106.0).abs() < 1e-4);
}

#[test]
fn all_14_shapes_clip_finitely_inside_bbox() {
    let all_shapes = [
        NodeShape::Rectangle,
        NodeShape::Rounded,
        NodeShape::Diamond,
        NodeShape::Stadium,
        NodeShape::Circle,
        NodeShape::Subroutine,
        NodeShape::Doublecircle,
        NodeShape::Hexagon,
        NodeShape::Cylinder,
        NodeShape::Asymmetric,
        NodeShape::Trapezoid,
        NodeShape::TrapezoidAlt,
        NodeShape::StateStart,
        NodeShape::StateEnd,
    ];
    for shape in all_shapes {
        let node = RoutedNodeBox {
            id: "N".into(),
            x: 50.0,
            y: 50.0,
            width: 80.0,
            height: 60.0,
            shape,
            layer: 0,
            component: 0,
            top_inset: 0.0,
        };
        // Approach from top, bottom, left, right
        let rays = [
            (Point::new(90.0, 50.0), Point::new(90.0, 10.0)),
            (Point::new(90.0, 110.0), Point::new(90.0, 150.0)),
            (Point::new(50.0, 80.0), Point::new(10.0, 80.0)),
            (Point::new(130.0, 80.0), Point::new(170.0, 80.0)),
        ];
        for (end, adj) in rays {
            let p = clip_point_to_shape(end, adj, &node);
            assert!(p.x.is_finite() && p.y.is_finite(), "NaN for {shape:?}");
            assert!(
                p.x >= node.x - 1e-3 && p.x <= node.right() + 1e-3,
                "x out of bbox for {shape:?}: {}",
                p.x
            );
            assert!(
                p.y >= node.y - 1e-3 && p.y <= node.bottom() + 1e-3,
                "y out of bbox for {shape:?}: {}",
                p.y
            );
        }
    }
}

#[test]
fn self_loop_and_back_edge_route_outside_nodes() {
    let nodes = vec![
        RoutedNodeBox {
            id: "A".into(),
            x: 100.0,
            y: 40.0,
            width: 80.0,
            height: 36.0,
            shape: NodeShape::Rounded,
            layer: 0,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "B".into(),
            x: 100.0,
            y: 120.0,
            width: 80.0,
            height: 36.0,
            shape: NodeShape::Rounded,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "C".into(),
            x: 100.0,
            y: 200.0,
            width: 80.0,
            height: 36.0,
            shape: NodeShape::Rounded,
            layer: 2,
            component: 0,
            top_inset: 0.0,
        },
    ];
    let edges = vec![
        LaidOutEdgeMeta {
            index: 0,
            source: "A".into(),
            target: "A".into(),
            is_self_loop: true,
            is_reversed: false,
            waypoints: Vec::new(),
            label_width: 30.0,
            label_height: 16.0,
            direction: Direction::TD,
        },
        LaidOutEdgeMeta {
            index: 1,
            source: "C".into(),
            target: "A".into(),
            is_self_loop: false,
            is_reversed: true,
            waypoints: Vec::new(),
            label_width: 36.0,
            label_height: 16.0,
            direction: Direction::TD,
        },
    ];
    let routed = route_edges(&nodes, &[], &edges);
    assert_eq!(routed.len(), 2);
    // Self-loop must extend past node A's right edge (180.0)
    assert!(routed[0].points.len() >= 4);
    assert!(routed[0].points.iter().any(|p| p.x > 195.0));
    // Back-edge C -> A must route cleanly around outside node B (past 180.0 or left of 100.0)
    assert!(routed[1].points.len() >= 4);
    assert!(
        routed[1].points.iter().any(|p| p.x > 195.0 || p.x < 85.0),
        "Back edge must route outside intermediate node B: {:?}",
        routed[1].points
    );
}

#[test]
fn parallel_multi_edges_separate_paths_and_labels() {
    let nodes = vec![
        RoutedNodeBox {
            id: "A".into(),
            x: 100.0,
            y: 40.0,
            width: 100.0,
            height: 40.0,
            shape: NodeShape::Rectangle,
            layer: 0,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "B".into(),
            x: 100.0,
            y: 150.0,
            width: 100.0,
            height: 40.0,
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
    ];
    let edges = vec![
        LaidOutEdgeMeta {
            index: 0,
            source: "A".into(),
            target: "B".into(),
            is_self_loop: false,
            is_reversed: false,
            waypoints: Vec::new(),
            label_width: 40.0,
            label_height: 16.0,
            direction: Direction::TD,
        },
        LaidOutEdgeMeta {
            index: 1,
            source: "B".into(),
            target: "A".into(),
            is_self_loop: false,
            is_reversed: true,
            waypoints: Vec::new(),
            label_width: 40.0,
            label_height: 16.0,
            direction: Direction::TD,
        },
    ];
    let routed = route_edges(&nodes, &[], &edges);
    assert_eq!(routed.len(), 2);
    // Parallel edges A->B and B->A must have distinct X coordinates!
    assert!((routed[0].points[0].x - routed[1].points[0].x).abs() > 8.0);
    // Labels must not overlap each other!
    let l0 = routed[0].label_position.unwrap();
    let l1 = routed[1].label_position.unwrap();
    assert!((l0.x - l1.x).abs() > 10.0 || (l0.y - l1.y).abs() > 10.0);
}

fn count_polyline_crossings(paths: &[Vec<Point>]) -> usize {
    let mut crossings = 0usize;
    for i in 0..paths.len() {
        for j in (i + 1)..paths.len() {
            for sa in paths[i].windows(2) {
                for sb in paths[j].windows(2) {
                    if segments_properly_cross(sa[0], sa[1], sb[0], sb[1]) {
                        crossings += 1;
                    }
                }
            }
        }
    }
    crossings
}

#[test]
fn monotone_river_routing_1_to_4_same_side_has_zero_crossings() {
    // 1 -> 4 all fanning out to the RIGHT from a single source node.
    let nodes = vec![
        RoutedNodeBox {
            id: "S".into(),
            x: 20.0,
            y: 40.0,
            width: 120.0,
            height: 40.0,
            shape: NodeShape::Rectangle,
            layer: 0,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "T0".into(),
            x: 140.0,
            y: 160.0,
            width: 80.0,
            height: 40.0,
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "T1".into(),
            x: 260.0,
            y: 160.0,
            width: 80.0,
            height: 40.0,
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "T2".into(),
            x: 380.0,
            y: 160.0,
            width: 80.0,
            height: 40.0,
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "T3".into(),
            x: 500.0,
            y: 160.0,
            width: 80.0,
            height: 40.0,
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
    ];
    let edges: Vec<LaidOutEdgeMeta> = ["T0", "T1", "T2", "T3"]
        .iter()
        .enumerate()
        .map(|(i, dst)| LaidOutEdgeMeta {
            index: i,
            source: "S".into(),
            target: (*dst).into(),
            is_self_loop: false,
            is_reversed: false,
            waypoints: Vec::new(),
            label_width: 0.0,
            label_height: 0.0,
            direction: Direction::TD,
        })
        .collect();

    let routed = route_edges(&nodes, &[], &edges);
    assert_eq!(routed.len(), 4);
    let paths: Vec<Vec<Point>> = routed.iter().map(|r| r.points.clone()).collect();
    let crossings = count_polyline_crossings(&paths);
    assert_eq!(
        crossings, 0,
        "1->4 same-side monotone river routing must have 0 crossings, paths={paths:?}"
    );

    // Outer branch T3 must turn closer to source S (smaller bus_y) than inner branch T0!
    let bus_y = |pts: &[Point]| pts[1].y;
    assert!(
        bus_y(&paths[3]) < bus_y(&paths[2])
            && bus_y(&paths[2]) < bus_y(&paths[1])
            && bus_y(&paths[1]) < bus_y(&paths[0]),
        "Outer branches must turn closer to source face: {:?}",
        paths.iter().map(|p| bus_y(p)).collect::<Vec<_>>()
    );
}

#[test]
fn opposite_direction_fan_out_shares_exact_bus_coord_despite_unequal_heights() {
    let nodes = vec![
        RoutedNodeBox {
            id: "Root".into(),
            x: 200.0,
            y: 40.0,
            width: 120.0,
            height: 40.0,
            shape: NodeShape::Rectangle,
            layer: 0,
            component: 0,
            top_inset: 0.0,
        },
        // Unequal heights centered in layer 1 (L.y = 160, R.y = 140)
        RoutedNodeBox {
            id: "L".into(),
            x: 40.0,
            y: 160.0,
            width: 100.0,
            height: 40.0,
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "R".into(),
            x: 380.0,
            y: 140.0,
            width: 100.0,
            height: 80.0,
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
    ];
    let edges = vec![
        LaidOutEdgeMeta {
            index: 0,
            source: "Root".into(),
            target: "L".into(),
            is_self_loop: false,
            is_reversed: false,
            waypoints: Vec::new(),
            label_width: 0.0,
            label_height: 0.0,
            direction: Direction::TD,
        },
        LaidOutEdgeMeta {
            index: 1,
            source: "Root".into(),
            target: "R".into(),
            is_self_loop: false,
            is_reversed: false,
            waypoints: Vec::new(),
            label_width: 0.0,
            label_height: 0.0,
            direction: Direction::TD,
        },
    ];

    let routed = route_edges(&nodes, &[], &edges);
    assert_eq!(routed[0].points.len(), 4);
    assert_eq!(routed[1].points.len(), 4);
    let bus_l = routed[0].points[1].y;
    let bus_r = routed[1].points[1].y;
    assert!(
        (bus_l - bus_r).abs() < 1e-6,
        "Opposite-direction branches must share exact bus_y even with unequal sibling heights: L={bus_l}, R={bus_r}"
    );
}

#[test]
fn forward_edge_obstacle_escape_guarantees_zero_pierced_nodes() {
    let nodes = vec![
        RoutedNodeBox {
            id: "A".into(),
            x: 100.0,
            y: 40.0,
            width: 80.0,
            height: 40.0,
            shape: NodeShape::Rectangle,
            layer: 0,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "Blocker".into(),
            x: 90.0,
            y: 130.0,
            width: 100.0,
            height: 40.0,
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "B".into(),
            x: 100.0,
            y: 220.0,
            width: 80.0,
            height: 40.0,
            shape: NodeShape::Rectangle,
            layer: 2,
            component: 0,
            top_inset: 0.0,
        },
    ];
    let edges = vec![LaidOutEdgeMeta {
        index: 0,
        source: "A".into(),
        target: "B".into(),
        is_self_loop: false,
        is_reversed: false,
        waypoints: Vec::new(),
        label_width: 0.0,
        label_height: 0.0,
        direction: Direction::TD,
    }];
    let routed = route_edges(&nodes, &[], &edges);
    let blocker_inset = Rect::from_node(&nodes[1], -1.0);
    for seg in routed[0].points.windows(2) {
        assert_eq!(
            segment_rect_overlap_len(seg[0], seg[1], &blocker_inset),
            0.0,
            "Escaped forward edge must not pierce Blocker! pts={:?}",
            routed[0].points
        );
    }
}

#[test]
fn three_level_nested_subgraph_edge_clears_outer_border_and_title_rect() {
    // Case 3: `Ext` above 3-level nested `Cloud > VPC > Subnet` containing `In1`.
    // Part A: `Ext` directly above Cloud, `In1` at layer 0 of Subnet -> bus sits >= 6px above Cloud.y.
    let nodes_a = vec![
        RoutedNodeBox {
            id: "Ext".into(),
            x: 240.0,
            y: 40.0,
            width: 90.0,
            height: 36.9,
            shape: NodeShape::Rectangle,
            layer: 0,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "In1".into(),
            x: 110.0,
            y: 236.9,
            width: 90.0,
            height: 36.9,
            shape: NodeShape::Rectangle,
            layer: 0,
            component: 0,
            top_inset: 0.0,
        },
    ];
    let groups_a = vec![LaidOutGroup {
        id: "Cloud".into(),
        label: "Cloud".into(),
        x: 60.0,
        y: 116.9,
        width: 300.0,
        height: 200.0,
        layer: 1,
        component: 0,
        node_ids: Vec::new(),
        children: vec![LaidOutGroup {
            id: "VPC".into(),
            label: "VPC".into(),
            x: 76.0,
            y: 156.9,
            width: 268.0,
            height: 144.0,
            layer: 0,
            component: 0,
            node_ids: Vec::new(),
            children: vec![LaidOutGroup {
                id: "Subnet".into(),
                label: "Subnet".into(),
                x: 92.0,
                y: 196.9,
                width: 236.0,
                height: 88.0,
                layer: 0,
                component: 0,
                node_ids: vec!["In1".into()],
                children: Vec::new(),
            }],
        }],
    }];
    let edges = vec![LaidOutEdgeMeta {
        index: 0,
        source: "Ext".into(),
        target: "In1".into(),
        is_self_loop: false,
        is_reversed: false,
        waypoints: Vec::new(),
        label_width: 0.0,
        label_height: 0.0,
        direction: Direction::TD,
    }];
    let routed_a = route_edges(&nodes_a, &groups_a, &edges);
    let pts_a = &routed_a[0].points;
    assert_eq!(pts_a.len(), 4, "expected 4-point orthogonal bus: {pts_a:?}");
    let bus_y_a = pts_a[1].y;
    assert!(
        (bus_y_a - 116.9).abs() >= 6.0 && bus_y_a < 116.9,
        "bus_y={bus_y_a} must sit cleanly >= 6px above Cloud.y=116.9"
    );

    // Part B: `In1` sits below VPC's header with >= 16px stem room AND `In1.cx` falls inside
    // VPC's title rect, while `Ext.cx` clears all title rects -> drops at `Ext.cx` and turns
    // inside VPC below the title bar, clearing VPC's title rect completely!
    let nodes_b = vec![
        RoutedNodeBox {
            id: "Ext".into(),
            x: 240.0,
            y: 40.0,
            width: 90.0,
            height: 36.9,
            shape: NodeShape::Rectangle,
            layer: 0,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "In1".into(),
            x: 84.0,
            y: 230.0,
            width: 60.0,
            height: 36.9,
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
    ];
    let groups_b = vec![LaidOutGroup {
        id: "Cloud".into(),
        label: "Cloud Region".into(),
        x: 60.0,
        y: 116.9,
        width: 300.0,
        height: 200.0,
        layer: 1,
        component: 0,
        node_ids: Vec::new(),
        children: vec![LaidOutGroup {
            id: "VPC".into(),
            label: "VPC Network".into(),
            x: 76.0,
            y: 156.9,
            width: 268.0,
            height: 144.0,
            layer: 0,
            component: 0,
            node_ids: vec!["In1".into()],
            children: Vec::new(),
        }],
    }];
    let routed_b = route_edges(&nodes_b, &groups_b, &edges);
    let pts_b = &routed_b[0].points;
    assert_eq!(
        pts_b.len(),
        4,
        "expected 4-point orthogonal path: {pts_b:?}"
    );
    let vpc_title = Rect {
        x: 76.0 + 10.0,
        y: 156.9,
        w: 8.0 + measure_text_width("VPC Network", FONT_SIZE_GROUP, FONT_WEIGHT_GROUP),
        h: GROUP_HEADER_HEIGHT,
    };
    for seg in pts_b.windows(2) {
        assert_eq!(
            segment_rect_overlap_len(seg[0], seg[1], &vpc_title),
            0.0,
            "Ext -> In1 must clear VPC title rect! pts={pts_b:?}, title={vpc_title:?}"
        );
    }
    assert!(
        (pts_b[1].y - 116.9).abs() >= 6.0 && (pts_b[1].y - 156.9).abs() >= 6.0,
        "bus_y={} must stay >= 6px away from Cloud.y and VPC.y",
        pts_b[1].y
    );
}

#[test]
fn er_self_loop_honors_routing_options() {
    let nodes = vec![RoutedNodeBox {
        id: "EMPLOYEE".into(),
        x: 100.0,
        y: 100.0,
        width: 160.0,
        height: 96.0,
        shape: NodeShape::Rectangle,
        layer: 0,
        component: 0,
        top_inset: 0.0,
    }];
    let edges = vec![LaidOutEdgeMeta {
        index: 0,
        source: "EMPLOYEE".into(),
        target: "EMPLOYEE".into(),
        is_self_loop: true,
        is_reversed: false,
        waypoints: Vec::new(),
        label_width: 48.0,
        label_height: 16.0,
        direction: Direction::LR,
    }];
    let er_opts = RoutingOptions {
        src_stub: 26.0,
        dst_stub: 26.0,
        min_port_step: 32.0,
        corner_radius: 6.0,
    };
    let routed = route_edges_with_options(&nodes, &[], &edges, er_opts);
    let pts = &routed[0].points;
    assert_eq!(pts.len(), 4);
    let loop_h = pts[0].y - pts[1].y;
    let leg_gap = (pts[3].x - pts[0].x).abs();
    assert!(
        loop_h >= 38.0,
        "ER self-loop height must honor RoutingOptions (>= 38px), got {loop_h}"
    );
    assert!(
        leg_gap >= 30.0,
        "ER self-loop leg gap must honor min_port_step (>= 30px), got {leg_gap}"
    );
}

#[test]
fn unequal_height_parallel_pair_produces_two_straight_lines() {
    let nodes = vec![
        RoutedNodeBox {
            id: "USER".into(),
            x: 40.0,
            y: 57.0,
            width: 140.0,
            height: 86.0, // cy = 100.0
            shape: NodeShape::Rectangle,
            layer: 0,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "ORDER".into(),
            x: 280.0,
            y: 45.0,
            width: 140.0,
            height: 110.0, // cy = 100.0
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
    ];
    let edges = vec![
        LaidOutEdgeMeta {
            index: 0,
            source: "USER".into(),
            target: "ORDER".into(),
            is_self_loop: false,
            is_reversed: false,
            waypoints: Vec::new(),
            label_width: 40.0,
            label_height: 14.0,
            direction: Direction::LR,
        },
        LaidOutEdgeMeta {
            index: 1,
            source: "ORDER".into(),
            target: "USER".into(),
            is_self_loop: false,
            is_reversed: true,
            waypoints: Vec::new(),
            label_width: 40.0,
            label_height: 14.0,
            direction: Direction::LR,
        },
    ];
    let er_opts = RoutingOptions {
        src_stub: 26.0,
        dst_stub: 26.0,
        min_port_step: 30.0,
        corner_radius: 6.0,
    };
    let routed = route_edges_with_options(&nodes, &[], &edges, er_opts);
    assert_eq!(routed.len(), 2);
    for (i, r) in routed.iter().enumerate() {
        assert_eq!(
            r.points.len(),
            2,
            "Edge {i} should be ruler-straight 2-point line without micro-jog: {:?}",
            r.points
        );
        assert!(
            (r.points[0].y - r.points[1].y).abs() < 1e-6,
            "Edge {i} must be strictly horizontal: {:?}",
            r.points
        );
    }
    assert!((routed[0].points[0].y - routed[1].points[0].y).abs() >= 28.0);
}

#[test]
fn three_edge_lr_parallel_bundle_separates_endpoints_and_preserves_monotonic_labels() {
    let nodes = vec![
        RoutedNodeBox {
            id: "A".into(),
            x: 40.0,
            y: 80.0,
            width: 100.0,
            height: 36.9,
            shape: NodeShape::Rectangle,
            layer: 0,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "B".into(),
            x: 280.0,
            y: 80.0,
            width: 100.0,
            height: 36.9,
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
    ];
    let edges = vec![
        LaidOutEdgeMeta {
            index: 0,
            source: "A".into(),
            target: "B".into(),
            is_self_loop: false,
            is_reversed: false,
            waypoints: Vec::new(),
            label_width: 62.0,
            label_height: 14.3,
            direction: Direction::LR,
        },
        LaidOutEdgeMeta {
            index: 1,
            source: "B".into(),
            target: "A".into(),
            is_self_loop: false,
            is_reversed: true,
            waypoints: Vec::new(),
            label_width: 78.0,
            label_height: 14.3,
            direction: Direction::LR,
        },
        LaidOutEdgeMeta {
            index: 2,
            source: "A".into(),
            target: "B".into(),
            is_self_loop: false,
            is_reversed: false,
            waypoints: Vec::new(),
            label_width: 58.0,
            label_height: 14.3,
            direction: Direction::LR,
        },
    ];
    let routed = route_edges(&nodes, &[], &edges);
    assert_eq!(routed.len(), 3);

    // Endpoint Y spacing on 36.9px horizontal face must be >= 8px apart (no arrowhead overlap!)
    let mut a_ys: Vec<f64> = routed
        .iter()
        .enumerate()
        .map(|(i, r)| {
            if edges[i].source == "A" {
                r.points[0].y
            } else {
                r.points.last().unwrap().y
            }
        })
        .collect();
    a_ys.sort_by(|a, b| a.total_cmp(b));
    assert!(
        a_ys[1] - a_ys[0] >= 8.0 && a_ys[2] - a_ys[1] >= 8.0,
        "Endpoints must be >= 8px apart on 36.9px face: {a_ys:?}"
    );

    // Labels must stay in strict monotonic order matching their rails (y0 < y1 < y2)!
    let l0 = routed[0].label_position.unwrap();
    let l1 = routed[1].label_position.unwrap();
    let l2 = routed[2].label_position.unwrap();
    assert!(
        l0.y < l1.y && l1.y < l2.y,
        "Parallel bundle labels must preserve monotonic top-to-bottom order: l0={l0:?}, l1={l1:?}, l2={l2:?}"
    );
    assert!(
        (l1.y - l0.y) >= 22.0 && (l2.y - l1.y) >= 22.0,
        "Bowed parallel labels must be clearly separated: l0={l0:?}, l1={l1:?}, l2={l2:?}"
    );
}

#[test]
fn wide_trapezoid_alt_and_asymmetric_clip_exact_svg_boundaries() {
    // Wide TrapezoidAlt (w=160): inset = (160 * 0.14).min(18.0) = 18.0 (NOT 160 * 0.15 = 24.0!).
    let trap = RoutedNodeBox {
        id: "T".into(),
        x: 100.0,
        y: 100.0,
        width: 160.0,
        height: 40.0,
        shape: NodeShape::TrapezoidAlt,
        layer: 0,
        component: 0,
        top_inset: 0.0,
    };
    // Horizontal ray approaching left slanted wall at mid-height cy = 120:
    // Left edge connects (100, 100) to (118, 140) -> at y = 120, x = 100 + 18 * 0.5 = 109.0!
    let clipped_trap =
        clip_point_to_shape(Point::new(100.0, 120.0), Point::new(60.0, 120.0), &trap);
    assert!(
        (clipped_trap.x - 109.0).abs() < 1e-3 && (clipped_trap.y - 120.0).abs() < 1e-3,
        "Wide TrapezoidAlt must clip at inset=18 wall (x=109.0), got {clipped_trap:?}"
    );

    // Asymmetric inward swallowtail flag: notch vertex at (x + indent, cy) where indent = 12.0.
    let asym = RoutedNodeBox {
        id: "F".into(),
        x: 100.0,
        y: 100.0,
        width: 100.0,
        height: 40.0,
        shape: NodeShape::Asymmetric,
        layer: 0,
        component: 0,
        top_inset: 0.0,
    };
    // Horizontal ray from left at cy = 120 must hit the inward notch apex (112.0, 120.0)!
    let clipped_asym =
        clip_point_to_shape(Point::new(100.0, 120.0), Point::new(50.0, 120.0), &asym);
    assert!(
        (clipped_asym.x - 112.0).abs() < 1e-3 && (clipped_asym.y - 120.0).abs() < 1e-3,
        "Asymmetric must clip at inward V-notch apex (112.0, 120.0), got {clipped_asym:?}"
    );
}

#[test]
fn ghost_port_cleanup_straightens_sole_remaining_edge_after_obstacle_escape() {
    // Case 8 pattern: GraphEngine -> SugiyamaEngine (layer 0->1) and GraphEngine -> Renderer
    // (layer 0->2 blocked by SugiyamaEngine). When GraphEngine -> Renderer escapes out Right,
    // GraphEngine -> SugiyamaEngine must snap back to center x=210 (ruler-straight 2-point)!
    let nodes = vec![
        RoutedNodeBox {
            id: "GraphEngine".into(),
            x: 130.0,
            y: 40.0,
            width: 160.0, // cx = 210
            height: 60.0,
            shape: NodeShape::Rectangle,
            layer: 0,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "SugiyamaEngine".into(),
            x: 130.0,
            y: 160.0,
            width: 160.0, // cx = 210
            height: 60.0,
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "Renderer".into(),
            x: 130.0,
            y: 280.0,
            width: 160.0, // cx = 210
            height: 60.0,
            shape: NodeShape::Rectangle,
            layer: 2,
            component: 0,
            top_inset: 0.0,
        },
    ];
    let edges = vec![
        LaidOutEdgeMeta {
            index: 0,
            source: "GraphEngine".into(),
            target: "SugiyamaEngine".into(),
            is_self_loop: false,
            is_reversed: false,
            waypoints: Vec::new(),
            label_width: 44.0,
            label_height: 14.0,
            direction: Direction::TD,
        },
        LaidOutEdgeMeta {
            index: 1,
            source: "GraphEngine".into(),
            target: "Renderer".into(),
            is_self_loop: false,
            is_reversed: false,
            waypoints: Vec::new(),
            label_width: 36.0,
            label_height: 14.0,
            direction: Direction::TD,
        },
    ];
    let uml_opts = RoutingOptions {
        src_stub: 20.0,
        dst_stub: 20.0,
        min_port_step: 30.0,
        corner_radius: 6.0,
    };
    let routed = route_edges_with_options(&nodes, &[], &edges, uml_opts);
    // Edge 0 (`GraphEngine -> SugiyamaEngine`) must be ruler-straight at x = 210!
    assert_eq!(
        routed[0].points.len(),
        2,
        "Remaining edge after ghost port cleanup should be straight 2-point line: {:?}",
        routed[0].points
    );
    assert!(
        (routed[0].points[0].x - 210.0).abs() < 1e-3
            && (routed[0].points[1].x - 210.0).abs() < 1e-3,
        "Remaining edge should be centered at x=210: {:?}",
        routed[0].points
    );
    // Edge 1 (`GraphEngine -> Renderer`) escaped via side gutter with >= 32px clearance!
    assert!(
        routed[1]
            .points
            .iter()
            .any(|p| p.x >= 290.0 + 31.0 || p.x <= 130.0 - 31.0),
        "UML obstacle escape must clear >= 32px stub gutter: {:?}",
        routed[1].points
    );
}

#[test]
fn one_to_five_labeled_fanout_aligns_pills_on_single_swiss_grid_row() {
    // Case 1: 1->5 labeled TD fan-out with 84.3px gap -> all 5 pills snap onto ONE exact
    // horizontal row centered 0.00px on their vertical drop legs!
    let nodes = vec![
        RoutedNodeBox {
            id: "GW".into(),
            x: 240.0,
            y: 40.0,
            width: 120.0, // cx = 300
            height: 36.0, // bottom = 76
            shape: NodeShape::Rectangle,
            layer: 0,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "Auth".into(),
            x: 20.0,
            y: 160.3,
            width: 80.0,
            height: 36.0,
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "Quota".into(),
            x: 140.0,
            y: 160.3,
            width: 80.0,
            height: 36.0,
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "Pay".into(),
            x: 260.0,
            y: 160.3,
            width: 80.0,
            height: 36.0,
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "Query".into(),
            x: 380.0,
            y: 160.3,
            width: 80.0,
            height: 36.0,
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "Track".into(),
            x: 500.0,
            y: 160.3,
            width: 80.0,
            height: 36.0,
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
    ];
    let edges: Vec<LaidOutEdgeMeta> = ["Auth", "Quota", "Pay", "Query", "Track"]
        .iter()
        .enumerate()
        .map(|(i, dst)| LaidOutEdgeMeta {
            index: i,
            source: "GW".into(),
            target: (*dst).into(),
            is_self_loop: false,
            is_reversed: false,
            waypoints: Vec::new(),
            label_width: 36.0,
            label_height: 20.3,
            direction: Direction::TD,
        })
        .collect();

    let routed = route_edges(&nodes, &[], &edges);
    assert_eq!(routed.len(), 5);
    let ys: Vec<f64> = routed.iter().map(|r| r.label_position.unwrap().y).collect();
    let min_y = ys.iter().copied().fold(f64::INFINITY, f64::min);
    let max_y = ys.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    assert!(
        max_y - min_y < 1e-6,
        "All 5 fan-out pills must align on ONE exact horizontal row: ys={ys:?}"
    );
    for (i, r) in routed.iter().enumerate() {
        let lp = r.label_position.unwrap();
        let drop_x = r.points.last().unwrap().x;
        assert!(
            (lp.x - drop_x).abs() < 1e-6,
            "Fan-out pill {i} must be centered 0.00px on its vertical drop leg: lp={lp:?}, drop_x={drop_x}"
        );
    }
}

#[test]
fn edge_label_avoids_group_and_namespace_borders() {
    // Case 8 pattern: vertical edge from Core (y=100..380) down to Render (y=448..620)
    // whose midpoint (y=380) sits directly on Core's bottom border -> label `drives`
    // must slide cleanly into the open gap (380..448) avoiding all group borders!
    let nodes = vec![
        RoutedNodeBox {
            id: "Engine".into(),
            x: 120.0,
            y: 220.0,
            width: 120.0,
            height: 40.0,
            shape: NodeShape::Rectangle,
            layer: 0,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "Renderer".into(),
            x: 120.0,
            y: 500.0,
            width: 120.0,
            height: 40.0,
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
    ];
    let groups = vec![
        LaidOutGroup {
            id: "Core".into(),
            label: "Core".into(),
            x: 80.0,
            y: 100.0,
            width: 200.0,
            height: 280.0, // bottom = 380.0
            layer: 0,
            component: 0,
            node_ids: vec!["Engine".into()],
            children: Vec::new(),
        },
        LaidOutGroup {
            id: "Render".into(),
            label: "Render".into(),
            x: 80.0,
            y: 448.0, // top = 448.0
            width: 200.0,
            height: 172.0,
            layer: 1,
            component: 0,
            node_ids: vec!["Renderer".into()],
            children: Vec::new(),
        },
    ];
    let edges = vec![LaidOutEdgeMeta {
        index: 0,
        source: "Engine".into(),
        target: "Renderer".into(),
        is_self_loop: false,
        is_reversed: false,
        waypoints: Vec::new(),
        label_width: 44.0,
        label_height: 20.0,
        direction: Direction::TD,
    }];

    let routed = route_edges(&nodes, &groups, &edges);
    let lp = routed[0].label_position.unwrap();
    let pill = Rect::from_center(lp.x, lp.y, 54.0, 28.0);
    for g in &groups {
        let borders = [
            (Point::new(g.x, g.y), Point::new(g.x + g.width, g.y)),
            (
                Point::new(g.x, g.y + g.height),
                Point::new(g.x + g.width, g.y + g.height),
            ),
            (Point::new(g.x, g.y), Point::new(g.x, g.y + g.height)),
            (
                Point::new(g.x + g.width, g.y),
                Point::new(g.x + g.width, g.y + g.height),
            ),
        ];
        for (b0, b1) in borders {
            assert_eq!(
                segment_rect_overlap_len(b0, b1, &pill),
                0.0,
                "Label at {lp:?} overlaps border of group '{}': ({b0:?}->{b1:?})",
                g.id
            );
        }
    }
}

#[test]
fn multi_port_micro_jog_snaps_and_overlapping_stems_declump() {
    // Case 4 Part A: Multi-port faces where edge N1->M1 has a ~2px horizontal micro-jog
    // while sibling ports stay well separated -> snaps straight to 2 points!
    let nodes_a = vec![
        RoutedNodeBox {
            id: "N1".into(),
            x: 100.0,
            y: 40.0,
            width: 120.0, // cx = 160; 2 ports at ~137 and ~183
            height: 36.0,
            shape: NodeShape::Rectangle,
            layer: 0,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "M1".into(),
            x: 82.0,
            y: 160.0,
            width: 112.0, // cx = 138; 2 ports so right/left lands ~2px from N1's left port
            height: 36.0,
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "M2".into(),
            x: 240.0,
            y: 160.0,
            width: 100.0,
            height: 36.0,
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "N0".into(),
            x: 0.0,
            y: 40.0,
            width: 80.0,
            height: 36.0,
            shape: NodeShape::Rectangle,
            layer: 0,
            component: 0,
            top_inset: 0.0,
        },
    ];
    // Compute exact x so N1->M1 has a ~2px offset between multi-port faces!
    // N1.Bottom (w=120, 2 ports): usable=79.2, desired=45.936, ports at 160 +/- 22.968 = 137.032 and 182.968.
    // M1.Top (w=112, 2 ports): usable=73.92, desired=42.874, ports at cx +/- 21.437.
    // With M1.cx = 117.6 (x = 61.6), right port of M1 = 117.6 + 21.437 = 139.037 (2.005px from 137.032!).
    let mut nodes_a = nodes_a;
    nodes_a[1].x = 61.6;
    let edges_a = vec![
        LaidOutEdgeMeta {
            index: 0,
            source: "N0".into(),
            target: "M1".into(),
            is_self_loop: false,
            is_reversed: false,
            waypoints: Vec::new(),
            label_width: 0.0,
            label_height: 0.0,
            direction: Direction::TD,
        },
        LaidOutEdgeMeta {
            index: 1,
            source: "N1".into(),
            target: "M1".into(),
            is_self_loop: false,
            is_reversed: false,
            waypoints: Vec::new(),
            label_width: 0.0,
            label_height: 0.0,
            direction: Direction::TD,
        },
        LaidOutEdgeMeta {
            index: 2,
            source: "N1".into(),
            target: "M2".into(),
            is_self_loop: false,
            is_reversed: false,
            waypoints: Vec::new(),
            label_width: 0.0,
            label_height: 0.0,
            direction: Direction::TD,
        },
    ];
    let routed_a = route_edges(&nodes_a, &[], &edges_a);
    assert_eq!(
        routed_a[1].points.len(),
        2,
        "Multi-port 2px micro-jog N1->M1 must snap straight to 2 points: {:?}",
        routed_a[1].points
    );
    assert!((routed_a[1].points[0].x - routed_a[1].points[1].x).abs() < 1e-6);

    // Case 4 Part B: Overlapping vertical stems from two different edges in the same corridor
    // initially ~1px apart (`N3->M3` end stem vs `N3->M4` start stem) -> declump >= 5px apart!
    let nodes_b = vec![
        RoutedNodeBox {
            id: "N3".into(),
            x: 100.0,
            y: 40.0,
            width: 100.0, // cx=150; 2 ports at 150 +/- 22.0 = 128.0 and 172.0!
            height: 36.0,
            shape: NodeShape::Rectangle,
            layer: 0,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "M3".into(),
            x: 131.02,
            y: 160.0,
            width: 80.0, // cx=171.02 (0.98px from N3's right port 172.0!)
            height: 36.0,
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "M4".into(),
            x: 260.0,
            y: 160.0,
            width: 80.0,
            height: 36.0,
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
    ];
    let edges_b = vec![
        LaidOutEdgeMeta {
            index: 0,
            source: "N3".into(),
            target: "M3".into(),
            is_self_loop: false,
            is_reversed: false,
            waypoints: Vec::new(),
            label_width: 0.0,
            label_height: 0.0,
            direction: Direction::TD,
        },
        LaidOutEdgeMeta {
            index: 1,
            source: "N3".into(),
            target: "M4".into(),
            is_self_loop: false,
            is_reversed: false,
            waypoints: Vec::new(),
            label_width: 0.0,
            label_height: 0.0,
            direction: Direction::TD,
        },
    ];
    let routed_b = route_edges(&nodes_b, &[], &edges_b);
    let p_m3 = &routed_b[0].points;
    let p_m4 = &routed_b[1].points;
    // Collect all vertical stem segments `(x, y0, y1)` for each edge and verify no pair overlaps with |dx| < 5.0!
    for s1 in p_m3.windows(2) {
        if (s1[0].x - s1[1].x).abs() > 0.5 {
            continue;
        }
        for s2 in p_m4.windows(2) {
            if (s2[0].x - s2[1].x).abs() > 0.5 {
                continue;
            }
            let ov = s1[0].y.max(s1[1].y).min(s2[0].y.max(s2[1].y))
                - s1[0].y.min(s1[1].y).max(s2[0].y.min(s2[1].y));
            if ov > 4.0 {
                assert!(
                    (s1[0].x - s2[0].x).abs() >= 5.0 - 1e-3,
                    "Overlapping corridor stems must be >= 5px apart! s1={s1:?}, s2={s2:?}"
                );
            }
        }
    }
}

#[test]
fn bidirectional_labeled_two_cycle_uses_14px_channel_and_avoids_corners() {
    // Case 6b: RL diamond `Check` with labeled 2-cycle `Check -> Fix` (`报错`) & `Fix -> Check` (`重跑`).
    let nodes = vec![
        RoutedNodeBox {
            id: "Check".into(),
            x: 240.0,
            y: 60.0,
            width: 84.0,
            height: 76.0, // cy = 98
            shape: NodeShape::Diamond,
            layer: 0,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "Fix".into(),
            x: 40.0,
            y: 140.0,
            width: 96.0,  // right = 136 -> gap = 104px
            height: 36.0, // cy = 158
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
    ];
    let edges = vec![
        LaidOutEdgeMeta {
            index: 0,
            source: "Check".into(),
            target: "Fix".into(),
            is_self_loop: false,
            is_reversed: false,
            waypoints: Vec::new(),
            label_width: 34.0,
            label_height: 20.0,
            direction: Direction::RL,
        },
        LaidOutEdgeMeta {
            index: 1,
            source: "Fix".into(),
            target: "Check".into(),
            is_self_loop: false,
            is_reversed: true,
            waypoints: Vec::new(),
            label_width: 34.0,
            label_height: 20.0,
            direction: Direction::RL,
        },
    ];

    let routed = route_edges(&nodes, &[], &edges);
    assert_eq!(routed[0].points.len(), 4);
    assert_eq!(routed[1].points.len(), 4);
    let ch0 = routed[0].points[1].x;
    let ch1 = routed[1].points[1].x;
    assert!(
        (ch0 - ch1).abs() >= 13.5,
        "Labeled 2-cycle overlapping channels must separate by ~14px: ch0={ch0:.2}, ch1={ch1:.2}"
    );
    for (i, r) in routed.iter().enumerate() {
        let lp = r.label_position.unwrap();
        let corner_r = Rect::from_center(lp.x, lp.y, 38.0, 24.0);
        for &v in &r.points[1..r.points.len() - 1] {
            assert!(
                !corner_r.contains_point(v),
                "Label {i} at {lp:?} must not bury 90-degree corner {v:?}! pts={:?}",
                r.points
            );
        }
    }
}

#[test]
fn bowed_parallel_bundle_preserves_at_least_16px_stubs() {
    // Case 2: Bowed 3-edge LR parallel bundle keeps straight entry/exit stubs >= 16px
    // (and 22px polyline / 16px uncurved before 6px rounded corner when span allows!).
    let nodes = vec![
        RoutedNodeBox {
            id: "A".into(),
            x: 40.0,
            y: 80.0,
            width: 100.0,
            height: 36.9,
            shape: NodeShape::Rectangle,
            layer: 0,
            component: 0,
            top_inset: 0.0,
        },
        RoutedNodeBox {
            id: "B".into(),
            x: 280.0,
            y: 80.0,
            width: 100.0,
            height: 36.9,
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 0.0,
        },
    ];
    let edges = vec![
        LaidOutEdgeMeta {
            index: 0,
            source: "A".into(),
            target: "B".into(),
            is_self_loop: false,
            is_reversed: false,
            waypoints: Vec::new(),
            label_width: 62.0,
            label_height: 14.3,
            direction: Direction::LR,
        },
        LaidOutEdgeMeta {
            index: 1,
            source: "B".into(),
            target: "A".into(),
            is_self_loop: false,
            is_reversed: true,
            waypoints: Vec::new(),
            label_width: 78.0,
            label_height: 14.3,
            direction: Direction::LR,
        },
        LaidOutEdgeMeta {
            index: 2,
            source: "A".into(),
            target: "B".into(),
            is_self_loop: false,
            is_reversed: false,
            waypoints: Vec::new(),
            label_width: 58.0,
            label_height: 14.3,
            direction: Direction::LR,
        },
    ];
    let routed = route_edges(&nodes, &[], &edges);
    for (i, r) in routed.iter().enumerate() {
        if r.points.len() == 6 {
            let start_stub = (r.points[1].x - r.points[0].x).abs();
            let end_stub = (r.points[5].x - r.points[4].x).abs();
            assert!(
                start_stub >= 16.0 && end_stub >= 16.0,
                "Bowed edge {i} stubs must be >= 16px (got start={start_stub:.2}, end={end_stub:.2}): {:?}",
                r.points
            );
        }
    }
}

#[test]
fn er_top_inset_keeps_side_ports_strictly_below_header_band() {
    // Case 9: Attributed ER entities set `top_inset = header_h + 6.0` (40px), ensuring
    // Left/Right crow's-foot anchors NEVER sit in the header band or on the 34px divider!
    let nodes = vec![
        RoutedNodeBox {
            id: "USER".into(),
            x: 40.0,
            y: 50.0,
            width: 160.0,
            height: 110.0,
            shape: NodeShape::Rectangle,
            layer: 0,
            component: 0,
            top_inset: 40.0,
        },
        RoutedNodeBox {
            id: "ORDER".into(),
            x: 300.0,
            y: 50.0,
            width: 160.0,
            height: 110.0,
            shape: NodeShape::Rectangle,
            layer: 1,
            component: 0,
            top_inset: 40.0,
        },
    ];
    let edges = vec![
        LaidOutEdgeMeta {
            index: 0,
            source: "USER".into(),
            target: "ORDER".into(),
            is_self_loop: false,
            is_reversed: false,
            waypoints: Vec::new(),
            label_width: 44.0,
            label_height: 16.0,
            direction: Direction::LR,
        },
        LaidOutEdgeMeta {
            index: 1,
            source: "ORDER".into(),
            target: "USER".into(),
            is_self_loop: false,
            is_reversed: true,
            waypoints: Vec::new(),
            label_width: 44.0,
            label_height: 16.0,
            direction: Direction::LR,
        },
    ];
    let er_opts = RoutingOptions {
        src_stub: 26.0,
        dst_stub: 26.0,
        min_port_step: 32.0,
        corner_radius: 6.0,
    };
    let routed = route_edges_with_options(&nodes, &[], &edges, er_opts);
    let min_body_y = 50.0 + 40.0; // y + header_h(34) + 6.0
    for (i, r) in routed.iter().enumerate() {
        let p0 = r.points[0];
        let p1 = *r.points.last().unwrap();
        assert!(
            p0.y >= min_body_y && p1.y >= min_body_y,
            "ER edge {i} ports ({p0:?}, {p1:?}) must sit strictly below header band (y >= {min_body_y})"
        );
    }
}

#[test]
fn case4_four_by_four_mesh_has_zero_welded_stems_and_compact_tracks() {
    use crate::layout::flowchart::layout_flowchart;
    use crate::parser::parse_diagram;
    use crate::types::{Diagram, RenderOptions};

    let src = r#"flowchart TD
  A1[N1] --> B1[M1] & B3[M3]
  A2[N2] --> B2[M2] & B4[M4] & B1
  A3[N3] --> B1 & B3 & B4
  A4[N4] --> B2 & B3
  B1 --> C2[K2] & C4[K4]
  B2 --> C1[K1] & C3[K3]
  B3 --> C1 & C4
  B4 --> C2 & C3
  C1 --> D1[Out1] & D3[Out3]
  C2 --> D2[Out2] & D4[Out4]
  C3 --> D1 & D4
  C4 --> D2 & D3"#;

    let (Diagram::Flowchart(graph), _) = parse_diagram(src).expect("parse Case 4") else {
        panic!("expected Flowchart");
    };
    let laid = layout_flowchart(&graph, &RenderOptions::default()).expect("layout Case 4");

    // 1. Collect EVERY vertical segment across all routed edges and verify ZERO welded/fuzzy stems!
    let mut vsegs: Vec<(usize, &str, &str, f64, f64, f64)> = Vec::new();
    for (ei, e) in laid.edges.iter().enumerate() {
        for seg in e.points.windows(2) {
            if (seg[0].x - seg[1].x).abs() < 0.5 && (seg[0].y - seg[1].y).abs() > 0.5 {
                vsegs.push((
                    ei,
                    e.source.as_str(),
                    e.target.as_str(),
                    seg[0].x,
                    seg[0].y.min(seg[1].y),
                    seg[0].y.max(seg[1].y),
                ));
            }
        }
    }
    for i in 0..vsegs.len() {
        for j in (i + 1)..vsegs.len() {
            let a = vsegs[i];
            let b = vsegs[j];
            if a.0 == b.0 {
                continue;
            }
            let y_overlap = a.5.min(b.5) - a.4.max(b.4);
            if y_overlap > 1.0 {
                let dx = (a.3 - b.3).abs();
                assert!(
                    dx >= 5.5 - 1e-3,
                    "Welded/clumped vertical stems: [{0}] {1}->{2} (x={3:.2}, y={4:.1}..{5:.1}) \
                     vs [{6}] {7}->{8} (x={9:.2}, y={10:.1}..{11:.1}) | dx={dx:.2}, ov={y_overlap:.1}",
                    a.0,
                    a.1,
                    a.2,
                    a.3,
                    a.4,
                    a.5,
                    b.0,
                    b.1,
                    b.2,
                    b.3,
                    b.4,
                    b.5
                );
            }
        }
    }

    // 2. Verify Layer 1 uses <= 4 distinct horizontal bus Y coordinates AND zero same-bus pinches!
    let l0_bottom = laid
        .nodes
        .iter()
        .filter(|n| n.id.starts_with('A'))
        .map(|n| n.y + n.height)
        .fold(f64::NEG_INFINITY, f64::max);
    let l1_top = laid
        .nodes
        .iter()
        .filter(|n| n.id.starts_with('B'))
        .map(|n| n.y)
        .fold(f64::INFINITY, f64::min);

    let mut layer1_bus_ys: Vec<f64> = Vec::new();
    let mut hsegs: Vec<(usize, f64, f64, f64)> = Vec::new();
    for (ei, e) in laid.edges.iter().enumerate() {
        for seg in e.points.windows(2) {
            if (seg[0].y - seg[1].y).abs() < 0.5 && (seg[0].x - seg[1].x).abs() > 0.5 {
                let y = seg[0].y;
                hsegs.push((ei, y, seg[0].x.min(seg[1].x), seg[0].x.max(seg[1].x)));
                if y > l0_bottom
                    && y < l1_top
                    && !layer1_bus_ys.iter().any(|&py| (py - y).abs() < 0.5)
                {
                    layer1_bus_ys.push(y);
                }
            }
        }
    }
    assert!(
        layer1_bus_ys.len() <= 4,
        "Layer 1 should compact into <= 4 bus tracks, got {}: {layer1_bus_ys:?}",
        layer1_bus_ys.len()
    );
    for i in 0..hsegs.len() {
        for j in (i + 1)..hsegs.len() {
            if (hsegs[i].1 - hsegs[j].1).abs() < 2.0 {
                let gap = hsegs[i].2.max(hsegs[j].2) - hsegs[i].3.min(hsegs[j].3);
                assert!(
                    gap >= 5.0 - 1e-3,
                    "Same-bus horizontal overlap/pinch at y={:.2}: edge {} vs edge {} (gap={gap:.2})",
                    hsegs[i].1,
                    hsegs[i].0,
                    hsegs[j].0
                );
            }
        }
    }

    // 3. Verify 2-port face M4 (B4) stays balanced (not crushed onto one half by a 12px snap).
    let b4 = laid.nodes.iter().find(|n| n.id == "B4").unwrap();
    let mut b4_top_ports: Vec<f64> = laid
        .edges
        .iter()
        .filter(|e| e.target == "B4")
        .map(|e| e.points.last().unwrap().x - b4.x)
        .collect();
    b4_top_ports.sort_by(|a, b| a.total_cmp(b));
    assert_eq!(b4_top_ports.len(), 2);
    assert!(
        b4_top_ports[1] - b4_top_ports[0] >= 16.0,
        "M4 2-port top face must remain balanced (>= 16px apart), got {b4_top_ports:?}"
    );

    // 4. Also verify horizontal-corridor (`LR`) parity has zero welded horizontal stems!
    let src_lr = src.replacen("flowchart TD", "flowchart LR", 1);
    let (Diagram::Flowchart(graph_lr), _) = parse_diagram(&src_lr).expect("parse Case 4 LR") else {
        panic!("expected Flowchart");
    };
    let laid_lr = layout_flowchart(&graph_lr, &RenderOptions::default()).expect("layout Case 4 LR");
    let mut lr_stems: Vec<(usize, f64, f64, f64)> = Vec::new();
    for (ei, e) in laid_lr.edges.iter().enumerate() {
        for seg in e.points.windows(2) {
            if (seg[0].y - seg[1].y).abs() < 0.5 && (seg[0].x - seg[1].x).abs() > 0.5 {
                lr_stems.push((ei, seg[0].y, seg[0].x.min(seg[1].x), seg[0].x.max(seg[1].x)));
            }
        }
    }
    for i in 0..lr_stems.len() {
        for j in (i + 1)..lr_stems.len() {
            let a = lr_stems[i];
            let b = lr_stems[j];
            if a.0 == b.0 {
                continue;
            }
            let x_overlap = a.3.min(b.3) - a.2.max(b.2);
            if x_overlap > 1.0 {
                let dy = (a.1 - b.1).abs();
                assert!(
                    dy >= 5.5 - 1e-3,
                    "LR welded/clumped horizontal stems: edge {} vs edge {} | dy={dy:.2}, ov={x_overlap:.1}",
                    a.0,
                    b.0
                );
            }
        }
    }
}

#[test]
fn multi_column_vertical_subgraph_left_labeled_back_edge_stays_inside_walls() {
    use crate::layout::flowchart::layout_flowchart;
    use crate::parser::parse_diagram;
    use crate::text_metrics::{FONT_SIZE_EDGE, FONT_WEIGHT_EDGE, measure_multiline_text};
    use crate::types::{Diagram, RenderOptions};

    let src = r#"flowchart TD
  subgraph SG["Service Cluster"]
direction TD
A[Step 1] --> B[Step 2]
B --> C[Step 3]
C -.->|retry loop| A
D[Side 1] --> E[Side 2]
E --> F[Side 3]
  end"#;

    let (Diagram::Flowchart(graph), _) = parse_diagram(src).expect("parse multi-column subgraph")
    else {
        panic!("expected Flowchart");
    };
    let laid = layout_flowchart(&graph, &RenderOptions::default()).expect("layout subgraph");

    let sg = &laid.groups[0];
    let sg_left = sg.x;
    let sg_right = sg.x + sg.width;
    let sg_top = sg.y;
    let sg_bottom = sg.y + sg.height;

    let max_node_right = laid
        .nodes
        .iter()
        .map(|n| n.x + n.width)
        .fold(f64::NEG_INFINITY, f64::max);

    let back = laid
        .edges
        .iter()
        .find(|e| e.source == "C" && e.target == "A")
        .expect("back-edge C->A present");

    // Every point of the back-edge must stay strictly inside the enclosing subgraph walls!
    for &pt in &back.points {
        assert!(
            pt.x >= sg_left + 1.0
                && pt.x <= sg_right - 1.0
                && pt.y >= sg_top + 1.0
                && pt.y <= sg_bottom - 1.0,
            "Back-edge point {pt:?} escaped subgraph bounds x={sg_left:.2}..{sg_right:.2}, y={sg_top:.2}..{sg_bottom:.2}"
        );
    }

    // Must automatically route down the wider reserved RIGHT channel rather than overflowing left!
    assert!(
        back.points.iter().any(|p| p.x > max_node_right + 10.0),
        "Labeled left-column back-edge should route via wider right channel (> {max_node_right:.2}), got {:?}",
        back.points
    );

    // Label pill must sit completely inside the subgraph walls!
    let lp = back.label_position.expect("back-edge label positioned");
    let lbl_w = measure_multiline_text("retry loop", FONT_SIZE_EDGE, FONT_WEIGHT_EDGE).width + 8.0;
    assert!(
        lp.x - lbl_w * 0.5 >= sg_left + 2.0 && lp.x + lbl_w * 0.5 <= sg_right - 2.0,
        "Back-edge label pill [{:.2}..{:.2}] escaped subgraph walls [{sg_left:.2}..{sg_right:.2}]",
        lp.x - lbl_w * 0.5,
        lp.x + lbl_w * 0.5
    );
}
