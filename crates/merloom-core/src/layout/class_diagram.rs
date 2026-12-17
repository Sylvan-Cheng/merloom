//! UML Class diagram layout engine powered by the pure-Rust Sugiyama + orthogonal routing engine.

use std::collections::BTreeMap;

use crate::error::Result;
use crate::layout::bounds::{Bounds2D, convert_laid_out_group, translate_positioned_groups};
use crate::layout::routing::{RoutedNodeBox, RoutingOptions, route_edges_with_stubs};
use crate::layout::sugiyama::{
    LayoutConfig, LayoutEdgeInput, LayoutGroupInput, LayoutNodeInput, layout_graph,
};
use crate::text_metrics::{
    FONT_SIZE_EDGE, FONT_SIZE_NODE, FONT_WEIGHT_EDGE, measure_mono_text_width,
    measure_multiline_text, measure_text_width,
};
use crate::types::{
    ClassDiagram, ClassMember, ClassNode, MarkerEnd, NodeShape, PositionedClassDiagram,
    PositionedClassNode, PositionedClassRelationship, PositionedGroup, RelationshipType,
    RenderOptions, Visibility,
};

const BOX_PAD_X: f64 = 12.0;
const HEADER_BASE_HEIGHT: f64 = 34.0;
const ANNOTATION_HEIGHT: f64 = 16.0;
const MEMBER_ROW_HEIGHT: f64 = 20.0;
const SECTION_PAD_Y: f64 = 8.0;
const EMPTY_SECTION_HEIGHT: f64 = 8.0;
const MIN_WIDTH: f64 = 130.0;
const MEMBER_FONT_SIZE: f64 = 11.0;
const ANNOTATION_FONT_SIZE: f64 = 10.0;

#[derive(Debug, Clone, Copy)]
struct ClassBoxMetrics {
    width: f64,
    height: f64,
    header_height: f64,
    attr_height: f64,
    method_height: f64,
}

/// Format a class member into its display string for accurate monospace measurement.
pub fn format_class_member(m: &ClassMember) -> String {
    let mut out = String::new();
    if m.visibility != Visibility::None {
        out.push_str(m.visibility.as_str());
        out.push(' ');
    }
    out.push_str(&m.name);
    if m.is_method {
        out.push('(');
        if let Some(params) = &m.params {
            out.push_str(params);
        }
        out.push(')');
    }
    if let Some(ty) = &m.member_type
        && !ty.is_empty()
    {
        out.push_str(": ");
        out.push_str(ty);
    }
    out
}

fn measure_class_box(cls: &ClassNode) -> ClassBoxMetrics {
    let header_m = measure_multiline_text(&cls.label, FONT_SIZE_NODE, 700);
    let base_header = (header_m.height + 16.0).max(HEADER_BASE_HEIGHT);
    let (header_height, annot_w) = match cls.annotation.as_deref().filter(|s| !s.is_empty()) {
        Some(ann) => {
            let text = format!("<<{ann}>>");
            let aw = measure_text_width(&text, ANNOTATION_FONT_SIZE, 500);
            (base_header + ANNOTATION_HEIGHT, aw)
        }
        None => (base_header, 0.0),
    };

    let (attr_height, method_height) = if cls.attributes.is_empty() && cls.methods.is_empty() {
        (0.0, 0.0)
    } else {
        let ah = if !cls.attributes.is_empty() {
            (cls.attributes.len() as f64) * MEMBER_ROW_HEIGHT + SECTION_PAD_Y
        } else {
            EMPTY_SECTION_HEIGHT
        };
        let mh = if !cls.methods.is_empty() {
            (cls.methods.len() as f64) * MEMBER_ROW_HEIGHT + SECTION_PAD_Y
        } else {
            EMPTY_SECTION_HEIGHT
        };
        (ah, mh)
    };

    let max_member_w = |members: &[ClassMember]| -> f64 {
        members
            .iter()
            .map(|m| {
                let s = format_class_member(m);
                measure_mono_text_width(&s, MEMBER_FONT_SIZE) + 6.0
            })
            .fold(0.0_f64, f64::max)
    };

    let max_attr_w = max_member_w(&cls.attributes);
    let max_method_w = max_member_w(&cls.methods);

    let width = MIN_WIDTH
        .max(header_m.width + BOX_PAD_X * 2.0)
        .max(annot_w + BOX_PAD_X * 2.0)
        .max(max_attr_w + BOX_PAD_X * 2.0)
        .max(max_method_w + BOX_PAD_X * 2.0);
    let height = header_height + attr_height + method_height;

    ClassBoxMetrics {
        width,
        height,
        header_height,
        attr_height,
        method_height,
    }
}

/// Lay out a parsed UML class diagram into exact positioned geometry.
pub fn layout_class_diagram(
    diagram: &ClassDiagram,
    options: &RenderOptions,
) -> Result<PositionedClassDiagram> {
    let padding = options.padding();

    if diagram.classes.is_empty() {
        return Ok(PositionedClassDiagram {
            width: (padding * 2.0).max(100.0),
            height: (padding * 2.0).max(100.0),
            classes: Vec::new(),
            relationships: Vec::new(),
            namespaces: Vec::new(),
        });
    }

    let mut class_lookup: BTreeMap<String, (&ClassNode, ClassBoxMetrics)> = BTreeMap::new();
    let mut node_inputs = Vec::with_capacity(diagram.classes.len());

    for (order, cls) in diagram.classes.iter().enumerate() {
        let metrics = measure_class_box(cls);
        class_lookup.insert(cls.id.clone(), (cls, metrics));
        node_inputs.push(LayoutNodeInput {
            id: cls.id.clone(),
            width: metrics.width,
            height: metrics.height,
            order,
        });
    }

    let mut edge_inputs = Vec::with_capacity(diagram.relationships.len());
    let mut rel_label_dims: Vec<(f64, f64)> = Vec::with_capacity(diagram.relationships.len());
    let mut flipped_for_layout = vec![false; diagram.relationships.len()];
    let mut rel_stubs: Vec<(f64, f64)> = Vec::with_capacity(diagram.relationships.len());

    for (idx, rel) in diagram.relationships.iter().enumerate() {
        let (lw, lh) = match rel.label.as_deref().filter(|s| !s.is_empty()) {
            Some(lbl) => {
                let m = measure_multiline_text(lbl, FONT_SIZE_EDGE, FONT_WEIGHT_EDGE);
                (m.width + 10.0, m.height + 6.0)
            }
            None => (0.0, 0.0),
        };
        rel_label_dims.push((lw, lh));

        // R6: Normalize Inheritance/Realization when `marker_at == MarkerEnd::To` (`Sub --|> Base`)
        // so `Base` ranks above `Sub`, then reverse the routed polyline afterward!
        let flip = matches!(
            rel.rel_type,
            RelationshipType::Inheritance | RelationshipType::Realization
        ) && rel.marker_at == MarkerEnd::To
            && rel.from != rel.to;
        flipped_for_layout[idx] = flip;

        let (src_id, dst_id) = if flip {
            (rel.to.clone(), rel.from.clone())
        } else {
            (rel.from.clone(), rel.to.clone())
        };

        let marker_stub = match rel.rel_type {
            RelationshipType::Inheritance
            | RelationshipType::Realization
            | RelationshipType::Composition
            | RelationshipType::Aggregation => 20.0,
            RelationshipType::Association | RelationshipType::Dependency => 14.0,
        };
        let stubs = if flip || rel.marker_at == MarkerEnd::From {
            (marker_stub, 10.0)
        } else {
            (10.0, marker_stub)
        };
        rel_stubs.push(stubs);

        edge_inputs.push(LayoutEdgeInput {
            index: idx,
            source: src_id,
            target: dst_id,
            label_width: lw,
            label_height: lh,
        });
    }

    let group_inputs: Vec<LayoutGroupInput> = diagram
        .namespaces
        .iter()
        .enumerate()
        .map(|(i, ns)| LayoutGroupInput {
            id: format!("ns_{i}_{}", ns.name),
            label: ns.name.clone(),
            node_ids: ns.class_ids.clone(),
            children: Vec::new(),
            direction: None,
        })
        .collect();

    let has_labels = diagram
        .relationships
        .iter()
        .any(|r| r.label.as_deref().is_some_and(|s| !s.is_empty()));
    let min_layer_spacing = if has_labels { 68.0 } else { 56.0 };

    let cfg = LayoutConfig {
        direction: diagram.direction,
        node_spacing: options.node_spacing().max(48.0),
        layer_spacing: options.layer_spacing().max(min_layer_spacing),
        component_spacing: options.component_spacing().max(44.0),
        padding,
    };

    let sug = layout_graph(&node_inputs, &edge_inputs, &group_inputs, &cfg);

    let routed_boxes: Vec<RoutedNodeBox> = sug
        .nodes
        .iter()
        .map(|n| RoutedNodeBox {
            id: n.id.clone(),
            x: n.x,
            y: n.y,
            width: n.width,
            height: n.height,
            shape: NodeShape::Rectangle,
            layer: n.layer,
            component: n.component,
            top_inset: 0.0,
        })
        .collect();

    let edge_stubs: Vec<(f64, f64)> = sug
        .edges
        .iter()
        .map(|e| rel_stubs.get(e.index).copied().unwrap_or((20.0, 20.0)))
        .collect();
    let routing_opts = RoutingOptions {
        src_stub: 20.0,
        dst_stub: 20.0,
        min_port_step: 30.0,
        corner_radius: 6.0,
    };
    let routed_edges = route_edges_with_stubs(
        &routed_boxes,
        &sug.groups,
        &sug.edges,
        routing_opts,
        &edge_stubs,
    );
    let routed_by_idx: BTreeMap<usize, _> =
        routed_edges.into_iter().map(|r| (r.index, r)).collect();

    let mut classes: Vec<PositionedClassNode> = Vec::with_capacity(sug.nodes.len());
    for n in &sug.nodes {
        if let Some(&(cls, m)) = class_lookup.get(&n.id) {
            classes.push(PositionedClassNode {
                id: cls.id.clone(),
                label: cls.label.clone(),
                annotation: cls.annotation.clone(),
                attributes: cls.attributes.clone(),
                methods: cls.methods.clone(),
                x: n.x,
                y: n.y,
                width: n.width,
                height: n.height,
                header_height: m.header_height,
                attr_height: m.attr_height,
                method_height: m.method_height,
            });
        }
    }

    let mut relationships: Vec<PositionedClassRelationship> =
        Vec::with_capacity(diagram.relationships.len());
    for (idx, rel) in diagram.relationships.iter().enumerate() {
        let (mut points, label_position) = match routed_by_idx.get(&idx) {
            Some(r) => (r.points.clone(), r.label_position),
            None => (Vec::new(), None),
        };
        if flipped_for_layout[idx] {
            points.reverse();
        }
        relationships.push(PositionedClassRelationship {
            from: rel.from.clone(),
            to: rel.to.clone(),
            rel_type: rel.rel_type,
            marker_at: rel.marker_at,
            label: rel.label.clone(),
            from_cardinality: rel.from_cardinality.clone(),
            to_cardinality: rel.to_cardinality.clone(),
            points,
            label_position,
        });
    }

    let mut namespaces: Vec<PositionedGroup> =
        sug.groups.iter().map(convert_laid_out_group).collect();

    // Symmetric bounding-box normalization including UML markers, cardinalities, & labels!
    let (width, height) = normalize_class_bounds(
        &mut classes,
        &mut relationships,
        &mut namespaces,
        &rel_label_dims,
        padding,
    );

    Ok(PositionedClassDiagram {
        width,
        height,
        classes,
        relationships,
        namespaces,
    })
}

fn normalize_class_bounds(
    classes: &mut [PositionedClassNode],
    relationships: &mut [PositionedClassRelationship],
    namespaces: &mut [PositionedGroup],
    rel_label_dims: &[(f64, f64)],
    padding: f64,
) -> (f64, f64) {
    let mut bounds = Bounds2D::new();

    for c in classes.iter() {
        bounds.include_rect(c.x, c.y, c.width, c.height);
    }
    bounds.include_positioned_groups(namespaces);

    for (idx, rel) in relationships.iter().enumerate() {
        let margin = if rel.from_cardinality.is_some() || rel.to_cardinality.is_some() {
            18.0
        } else {
            8.0
        };
        bounds.include_polyline(&rel.points, margin);
        if let Some(lp) = rel.label_position {
            let (lw, lh) = rel_label_dims.get(idx).copied().unwrap_or((0.0, 0.0));
            bounds.include_point(lp.x - lw * 0.5 - 4.0, lp.y - lh * 0.5 - 4.0);
            bounds.include_point(lp.x + lw * 0.5 + 4.0, lp.y + lh * 0.5 + 4.0);
        }
    }

    let Some((dx, dy, width, height)) = bounds.offset_and_size(padding) else {
        return ((padding * 2.0).max(100.0), (padding * 2.0).max(100.0));
    };

    for c in classes.iter_mut() {
        c.x += dx;
        c.y += dy;
    }
    translate_positioned_groups(namespaces, dx, dy);
    for rel in relationships.iter_mut() {
        for p in &mut rel.points {
            p.x += dx;
            p.y += dy;
        }
        if let Some(lp) = &mut rel.label_position {
            lp.x += dx;
            lp.y += dy;
        }
    }

    (width, height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ClassNamespace, ClassRelationship, Direction, MarkerEnd, RelationshipType};

    #[test]
    fn class_diagram_with_namespaces_and_inheritance_has_zero_overlaps() {
        let diag = ClassDiagram {
            direction: Direction::TD,
            classes: vec![
                ClassNode {
                    id: "Animal".into(),
                    label: "Animal".into(),
                    annotation: Some("abstract".into()),
                    attributes: vec![ClassMember {
                        visibility: Visibility::Public,
                        name: "age".into(),
                        member_type: Some("int".into()),
                        is_static: false,
                        is_abstract: false,
                        is_method: false,
                        params: None,
                    }],
                    methods: vec![ClassMember {
                        visibility: Visibility::Public,
                        name: "isMammal".into(),
                        member_type: Some("bool".into()),
                        is_static: false,
                        is_abstract: true,
                        is_method: true,
                        params: Some(String::new()),
                    }],
                },
                ClassNode {
                    id: "Duck".into(),
                    label: "鸭子 Duck".into(),
                    annotation: None,
                    attributes: vec![ClassMember {
                        visibility: Visibility::Public,
                        name: "beakColor".into(),
                        member_type: Some("String".into()),
                        is_static: false,
                        is_abstract: false,
                        is_method: false,
                        params: None,
                    }],
                    methods: vec![],
                },
                ClassNode {
                    id: "Fish".into(),
                    label: "鱼类 Fish".into(),
                    annotation: None,
                    attributes: vec![],
                    methods: vec![ClassMember {
                        visibility: Visibility::Private,
                        name: "canEat".into(),
                        member_type: None,
                        is_static: false,
                        is_abstract: false,
                        is_method: true,
                        params: None,
                    }],
                },
            ],
            relationships: vec![
                ClassRelationship {
                    from: "Animal".into(),
                    to: "Duck".into(),
                    rel_type: RelationshipType::Inheritance,
                    marker_at: MarkerEnd::From,
                    label: Some("继承".into()),
                    from_cardinality: Some("1".into()),
                    to_cardinality: Some("*".into()),
                },
                ClassRelationship {
                    from: "Animal".into(),
                    to: "Fish".into(),
                    rel_type: RelationshipType::Inheritance,
                    marker_at: MarkerEnd::From,
                    label: None,
                    from_cardinality: None,
                    to_cardinality: None,
                },
            ],
            namespaces: vec![ClassNamespace {
                name: "Fauna".into(),
                class_ids: vec!["Duck".into(), "Fish".into()],
            }],
        };

        let pos = layout_class_diagram(&diag, &RenderOptions::default()).unwrap();
        assert!(pos.width.is_finite() && pos.height.is_finite());
        assert_eq!(pos.classes.len(), 3);
        assert_eq!(pos.namespaces.len(), 1);
        assert!(pos.relationships[0].label_position.is_some());

        // Verify zero overlaps between class cards
        let boxes: Vec<(&str, f64, f64, f64, f64)> = pos
            .classes
            .iter()
            .map(|c| (c.id.as_str(), c.x, c.y, c.width, c.height))
            .collect();
        crate::layout::assert_boxes_overlap_free(&boxes);
    }

    #[test]
    fn empty_class_collapses_to_single_compartment_card() {
        let diag = ClassDiagram {
            direction: Direction::TD,
            classes: vec![
                ClassNode {
                    id: "SvgRenderer".into(),
                    label: "SvgRenderer".into(),
                    annotation: None,
                    attributes: vec![],
                    methods: vec![],
                },
                ClassNode {
                    id: "Theme".into(),
                    label: "Theme".into(),
                    annotation: Some("struct".into()),
                    attributes: vec![],
                    methods: vec![],
                },
                ClassNode {
                    id: "Engine".into(),
                    label: "Engine".into(),
                    annotation: None,
                    attributes: vec![ClassMember {
                        visibility: Visibility::Private,
                        name: "theme".into(),
                        member_type: Some("Theme".into()),
                        is_static: false,
                        is_abstract: false,
                        is_method: false,
                        params: None,
                    }],
                    methods: vec![],
                },
            ],
            relationships: vec![],
            namespaces: vec![],
        };

        let pos = layout_class_diagram(&diag, &RenderOptions::default()).unwrap();
        let svg = pos.classes.iter().find(|c| c.id == "SvgRenderer").unwrap();
        assert_eq!(svg.attr_height, 0.0);
        assert_eq!(svg.method_height, 0.0);
        assert!((svg.height - svg.header_height).abs() < 1e-6);

        let theme = pos.classes.iter().find(|c| c.id == "Theme").unwrap();
        assert_eq!(theme.attr_height, 0.0);
        assert_eq!(theme.method_height, 0.0);
        assert!((theme.height - theme.header_height).abs() < 1e-6);

        let engine = pos.classes.iter().find(|c| c.id == "Engine").unwrap();
        assert!(engine.attr_height > 0.0);
        assert_eq!(engine.method_height, EMPTY_SECTION_HEIGHT);
    }
}
