//! Entity-Relationship (ER) diagram layout engine powered by the pure-Rust Sugiyama + routing engine.

use std::collections::BTreeMap;

use crate::error::Result;
use crate::layout::bounds::Bounds2D;
use crate::layout::routing::{RoutedNodeBox, RoutingOptions, route_edges_with_options};
use crate::layout::sugiyama::{LayoutConfig, LayoutEdgeInput, LayoutNodeInput, layout_graph};
use crate::text_metrics::{
    FONT_SIZE_EDGE, FONT_SIZE_NODE, FONT_WEIGHT_EDGE, measure_mono_text_width,
    measure_multiline_text, measure_text_width,
};
use crate::types::{
    Direction, ErAttribute, ErDiagram, ErEntity, NodeShape, PositionedErDiagram,
    PositionedErEntity, PositionedErRelationship, RenderOptions,
};

const BOX_PAD_X: f64 = 14.0;
pub(crate) const ER_PAD_X: f64 = 10.0;
const ER_COL_GAP: f64 = 10.0;
pub(crate) const ER_BADGE_GAP: f64 = 4.0;
pub(crate) const ER_KEY_FONT_WEIGHT: u16 = 600;
const ROW_SAFETY_MARGIN: f64 = 12.0;
const HEADER_HEIGHT: f64 = 34.0;
const ROW_HEIGHT: f64 = 24.0;
const MIN_WIDTH: f64 = 150.0;
pub(crate) const ER_ATTR_FONT_SIZE: f64 = 11.0;
pub(crate) const ER_KEY_FONT_SIZE: f64 = 9.0;
pub(crate) const ER_COMMENT_FONT_SIZE: f64 = 10.0;
const ER_NODE_SPACING: f64 = 72.0;
const ER_LAYER_SPACING: f64 = 96.0;
const ER_CROWS_FOOT_LABEL_MARGIN: f64 = 76.0;

/// Single source of truth for ER key badge (`PK`/`FK`/`UK`) pill width.
pub(crate) fn er_key_badge_width(key: &str) -> f64 {
    (measure_text_width(key, ER_KEY_FONT_SIZE, ER_KEY_FONT_WEIGHT) + 9.0).max(20.0)
}

/// Total width occupied by all key badges on a single ER attribute row.
pub(crate) fn er_total_key_badges_width(attr: &ErAttribute) -> f64 {
    if attr.keys.is_empty() {
        0.0
    } else {
        attr.keys
            .iter()
            .map(|k| er_key_badge_width(k.as_str()))
            .sum::<f64>()
            + ER_BADGE_GAP * (attr.keys.len().saturating_sub(1) as f64)
    }
}

/// Measured tabular column widths shared between ER layout sizing and SVG rendering.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ErColumnMetrics {
    pub(crate) max_type_w: f64,
    pub(crate) max_name_w: f64,
    pub(crate) max_badges_w: f64,
    pub(crate) max_comment_w: f64,
}

impl ErColumnMetrics {
    pub(crate) fn measure(attributes: &[ErAttribute]) -> Self {
        let max_type_w = attributes
            .iter()
            .map(|a| measure_mono_text_width(&a.attr_type, ER_ATTR_FONT_SIZE))
            .fold(0.0_f64, f64::max);
        let max_name_w = attributes
            .iter()
            .map(|a| measure_mono_text_width(&a.name, ER_ATTR_FONT_SIZE))
            .fold(0.0_f64, f64::max);
        let max_badges_w = attributes
            .iter()
            .map(er_total_key_badges_width)
            .fold(0.0_f64, f64::max);
        let max_comment_w = attributes
            .iter()
            .filter_map(|a| a.comment.as_deref().filter(|s| !s.is_empty()))
            .map(|c| measure_text_width(c, ER_COMMENT_FONT_SIZE, 400))
            .fold(0.0_f64, f64::max);
        Self {
            max_type_w,
            max_name_w,
            max_badges_w,
            max_comment_w,
        }
    }
}

fn measure_entity_box(entity: &ErEntity) -> (f64, f64, f64) {
    let header_m = measure_multiline_text(&entity.label, FONT_SIZE_NODE, 700);
    let header_height = (header_m.height + 16.0).max(HEADER_HEIGHT);

    let attrs_width = if entity.attributes.is_empty() {
        0.0
    } else {
        // Mirror `render/svg/er_diagram.rs` tabular column layout exactly across all 4 columns:
        // `ER_PAD_X + max_type_w + ER_COL_GAP + max_name_w + [ER_COL_GAP + max_badges_w + (8 + max_comment_w)] + ER_PAD_X + ROW_SAFETY_MARGIN`
        let cols = ErColumnMetrics::measure(&entity.attributes);
        let tail_w = match (cols.max_badges_w > 0.0, cols.max_comment_w > 0.0) {
            (true, true) => ER_COL_GAP + cols.max_badges_w + 8.0 + cols.max_comment_w,
            (true, false) => ER_COL_GAP + cols.max_badges_w,
            (false, true) => ER_COL_GAP + cols.max_comment_w,
            (false, false) => 0.0,
        };
        let inner_w = cols.max_type_w + ER_COL_GAP + cols.max_name_w + tail_w;

        ER_PAD_X * 2.0 + inner_w + ROW_SAFETY_MARGIN
    };

    let width = MIN_WIDTH
        .max(header_m.width + BOX_PAD_X * 2.0)
        .max(attrs_width);
    let row_count = entity.attributes.len().max(1) as f64;
    let height = header_height + row_count * ROW_HEIGHT + 4.0;

    (width, height, header_height)
}

/// Lay out a parsed ER diagram into exact positioned geometry.
pub fn layout_er_diagram(
    diagram: &ErDiagram,
    options: &RenderOptions,
) -> Result<PositionedErDiagram> {
    let padding = options.padding();

    if diagram.entities.is_empty() {
        return Ok(PositionedErDiagram {
            width: (padding * 2.0).max(100.0),
            height: (padding * 2.0).max(100.0),
            entities: Vec::new(),
            relationships: Vec::new(),
        });
    }

    let mut entity_lookup: BTreeMap<String, (&ErEntity, f64)> = BTreeMap::new();
    let mut node_inputs = Vec::with_capacity(diagram.entities.len());

    for (order, entity) in diagram.entities.iter().enumerate() {
        let (w, h, header_h) = measure_entity_box(entity);
        entity_lookup.insert(entity.id.clone(), (entity, header_h));
        node_inputs.push(LayoutNodeInput {
            id: entity.id.clone(),
            width: w,
            height: h,
            order,
        });
    }

    let mut edge_inputs = Vec::with_capacity(diagram.relationships.len());
    let mut rel_label_dims: Vec<(f64, f64)> = Vec::with_capacity(diagram.relationships.len());

    for (idx, rel) in diagram.relationships.iter().enumerate() {
        let (lw, lh) = if !rel.label.is_empty() {
            let m = measure_multiline_text(&rel.label, FONT_SIZE_EDGE, FONT_WEIGHT_EDGE);
            (m.width + 10.0, m.height + 6.0)
        } else {
            (0.0, 0.0)
        };
        rel_label_dims.push((lw, lh));
        edge_inputs.push(LayoutEdgeInput {
            index: idx,
            source: rel.entity1.clone(),
            target: rel.entity2.clone(),
            label_width: lw,
            label_height: lh,
        });
    }

    // Default LR gives ER schemas crisp horizontal scanning; crow's-foot markers (24px each side)
    // plus relationship pill labels require dynamic label-aware horizontal spacing.
    let max_rel_label_w = diagram
        .relationships
        .iter()
        .filter(|r| !r.label.is_empty())
        .map(|r| measure_multiline_text(&r.label, FONT_SIZE_EDGE, FONT_WEIGHT_EDGE).width)
        .fold(0.0_f64, f64::max);
    let effective_layer_spacing = options
        .layer_spacing()
        .max(max_rel_label_w + ER_CROWS_FOOT_LABEL_MARGIN)
        .max(ER_LAYER_SPACING);
    let effective_node_spacing = options.node_spacing().max(ER_NODE_SPACING);

    let direction = Direction::LR;
    let cfg = LayoutConfig {
        direction,
        node_spacing: effective_node_spacing,
        layer_spacing: effective_layer_spacing,
        component_spacing: options.component_spacing().max(60.0),
        padding,
    };

    let sug = layout_graph(&node_inputs, &edge_inputs, &[], &cfg);

    let routed_boxes: Vec<RoutedNodeBox> = sug
        .nodes
        .iter()
        .map(|n| {
            let top_inset = entity_lookup
                .get(&n.id)
                .filter(|&&(entity, _)| !entity.attributes.is_empty())
                .map(|&(_, header_h)| header_h + 6.0)
                .unwrap_or(0.0);
            RoutedNodeBox {
                id: n.id.clone(),
                x: n.x,
                y: n.y,
                width: n.width,
                height: n.height,
                shape: NodeShape::Rectangle,
                layer: n.layer,
                component: n.component,
                top_inset,
            }
        })
        .collect();

    let er_routing_opts = RoutingOptions {
        src_stub: 26.0,
        dst_stub: 26.0,
        min_port_step: 32.0,
        corner_radius: 6.0,
    };
    let routed_edges =
        route_edges_with_options(&routed_boxes, &sug.groups, &sug.edges, er_routing_opts);
    let routed_by_idx: BTreeMap<usize, _> =
        routed_edges.into_iter().map(|r| (r.index, r)).collect();

    let mut entities: Vec<PositionedErEntity> = Vec::with_capacity(sug.nodes.len());
    for n in &sug.nodes {
        if let Some(&(entity, header_h)) = entity_lookup.get(&n.id) {
            entities.push(PositionedErEntity {
                id: entity.id.clone(),
                label: entity.label.clone(),
                attributes: entity.attributes.clone(),
                x: n.x,
                y: n.y,
                width: n.width,
                height: n.height,
                header_height: header_h,
                row_height: ROW_HEIGHT,
            });
        }
    }

    let mut relationships: Vec<PositionedErRelationship> =
        Vec::with_capacity(diagram.relationships.len());
    for (idx, rel) in diagram.relationships.iter().enumerate() {
        let (points, label_position) = match routed_by_idx.get(&idx) {
            Some(r) => (r.points.clone(), r.label_position),
            None => (Vec::new(), None),
        };
        relationships.push(PositionedErRelationship {
            entity1: rel.entity1.clone(),
            entity2: rel.entity2.clone(),
            cardinality1: rel.cardinality1,
            cardinality2: rel.cardinality2,
            label: rel.label.clone(),
            identifying: rel.identifying,
            points,
            label_position,
        });
    }

    // Symmetric bounding-box normalization including crow's-foot markers & labels.
    let (width, height) =
        normalize_er_bounds(&mut entities, &mut relationships, &rel_label_dims, padding);

    Ok(PositionedErDiagram {
        width,
        height,
        entities,
        relationships,
    })
}

fn normalize_er_bounds(
    entities: &mut [PositionedErEntity],
    relationships: &mut [PositionedErRelationship],
    rel_label_dims: &[(f64, f64)],
    padding: f64,
) -> (f64, f64) {
    let mut bounds = Bounds2D::new();

    for e in entities.iter() {
        bounds.include_rect(e.x, e.y, e.width, e.height);
    }

    let crows_foot_pad = 10.0_f64;
    for (idx, rel) in relationships.iter().enumerate() {
        bounds.include_polyline(&rel.points, crows_foot_pad);
        if let Some(lp) = rel.label_position {
            let (lw, lh) = rel_label_dims.get(idx).copied().unwrap_or((0.0, 0.0));
            bounds.include_point(lp.x - lw * 0.5 - 4.0, lp.y - lh * 0.5 - 4.0);
            bounds.include_point(lp.x + lw * 0.5 + 4.0, lp.y + lh * 0.5 + 4.0);
        }
    }

    let Some((dx, dy, width, height)) = bounds.offset_and_size(padding) else {
        return ((padding * 2.0).max(100.0), (padding * 2.0).max(100.0));
    };

    for e in entities.iter_mut() {
        e.x += dx;
        e.y += dy;
    }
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
    use crate::types::{Cardinality, ErAttribute, ErKey, ErRelationship};

    #[test]
    fn er_diagram_with_cjk_comments_and_keys_has_zero_overlaps() {
        let diag = ErDiagram {
            entities: vec![
                ErEntity {
                    id: "USER".into(),
                    label: "用户 USER".into(),
                    attributes: vec![
                        ErAttribute {
                            attr_type: "bigint".into(),
                            name: "id".into(),
                            keys: vec![ErKey::PK],
                            comment: Some("主键".into()),
                        },
                        ErAttribute {
                            attr_type: "varchar".into(),
                            name: "email".into(),
                            keys: vec![ErKey::UK],
                            comment: Some("登录邮箱".into()),
                        },
                    ],
                },
                ErEntity {
                    id: "ORDER".into(),
                    label: "订单 ORDER".into(),
                    attributes: vec![
                        ErAttribute {
                            attr_type: "bigint".into(),
                            name: "id".into(),
                            keys: vec![ErKey::PK],
                            comment: None,
                        },
                        ErAttribute {
                            attr_type: "bigint".into(),
                            name: "user_id".into(),
                            keys: vec![ErKey::FK],
                            comment: None,
                        },
                    ],
                },
                ErEntity {
                    id: "ITEM".into(),
                    label: "商品 ITEM".into(),
                    attributes: vec![],
                },
            ],
            relationships: vec![
                ErRelationship {
                    entity1: "USER".into(),
                    entity2: "ORDER".into(),
                    cardinality1: Cardinality::One,
                    cardinality2: Cardinality::ZeroMany,
                    label: "下单".into(),
                    identifying: true,
                },
                ErRelationship {
                    entity1: "ORDER".into(),
                    entity2: "ITEM".into(),
                    cardinality1: Cardinality::One,
                    cardinality2: Cardinality::Many,
                    label: "包含明细".into(),
                    identifying: false,
                },
            ],
        };

        let pos = layout_er_diagram(&diag, &RenderOptions::default()).unwrap();
        assert!(pos.width.is_finite() && pos.height.is_finite());
        assert_eq!(pos.entities.len(), 3);
        assert_eq!(pos.relationships.len(), 2);
        assert!(pos.relationships[0].label_position.is_some());

        let boxes: Vec<(&str, f64, f64, f64, f64)> = pos
            .entities
            .iter()
            .map(|e| (e.id.as_str(), e.x, e.y, e.width, e.height))
            .collect();
        crate::layout::assert_boxes_overlap_free(&boxes);
    }

    #[test]
    fn er_self_referencing_entity_routes_outside_box() {
        let diag = ErDiagram {
            entities: vec![ErEntity {
                id: "EMP".into(),
                label: "员工".into(),
                attributes: vec![ErAttribute {
                    attr_type: "int".into(),
                    name: "id".into(),
                    keys: vec![ErKey::PK],
                    comment: None,
                }],
            }],
            relationships: vec![ErRelationship {
                entity1: "EMP".into(),
                entity2: "EMP".into(),
                cardinality1: Cardinality::ZeroOne,
                cardinality2: Cardinality::ZeroMany,
                label: "管理".into(),
                identifying: false,
            }],
        };
        let pos = layout_er_diagram(&diag, &RenderOptions::default()).unwrap();
        assert_eq!(pos.relationships.len(), 1);
        assert!(pos.relationships[0].points.len() >= 4);
        assert!(pos.relationships[0].label_position.is_some());
    }

    #[test]
    fn composite_key_badges_fit_with_right_margin_and_crows_foot_labels_breathe() {
        let diag = ErDiagram {
            entities: vec![
                ErEntity {
                    id: "AUTHOR".into(),
                    label: "AUTHOR".into(),
                    attributes: vec![
                        ErAttribute {
                            attr_type: "uuid".into(),
                            name: "id".into(),
                            keys: vec![ErKey::PK],
                            comment: None,
                        },
                        ErAttribute {
                            attr_type: "string".into(),
                            name: "handle".into(),
                            keys: vec![ErKey::UK],
                            comment: None,
                        },
                        ErAttribute {
                            attr_type: "string".into(),
                            name: "name".into(),
                            keys: vec![],
                            comment: None,
                        },
                    ],
                },
                ErEntity {
                    id: "POST".into(),
                    label: "POST".into(),
                    attributes: vec![
                        ErAttribute {
                            attr_type: "uuid".into(),
                            name: "id".into(),
                            keys: vec![ErKey::PK],
                            comment: None,
                        },
                        ErAttribute {
                            attr_type: "uuid".into(),
                            name: "author_id".into(),
                            keys: vec![ErKey::FK],
                            comment: None,
                        },
                        ErAttribute {
                            attr_type: "string".into(),
                            name: "slug".into(),
                            keys: vec![ErKey::UK],
                            comment: None,
                        },
                    ],
                },
                ErEntity {
                    id: "TRANSLATION".into(),
                    label: "TRANSLATION".into(),
                    attributes: vec![
                        ErAttribute {
                            attr_type: "uuid".into(),
                            name: "post_id".into(),
                            keys: vec![ErKey::PK, ErKey::FK],
                            comment: None,
                        },
                        ErAttribute {
                            attr_type: "string".into(),
                            name: "locale".into(),
                            keys: vec![ErKey::PK],
                            comment: None,
                        },
                        ErAttribute {
                            attr_type: "string".into(),
                            name: "title".into(),
                            keys: vec![],
                            comment: None,
                        },
                    ],
                },
                ErEntity {
                    id: "TAG".into(),
                    label: "TAG".into(),
                    attributes: vec![],
                },
            ],
            relationships: vec![
                ErRelationship {
                    entity1: "AUTHOR".into(),
                    entity2: "POST".into(),
                    cardinality1: Cardinality::One,
                    cardinality2: Cardinality::ZeroMany,
                    label: "writes".into(),
                    identifying: true,
                },
                ErRelationship {
                    entity1: "POST".into(),
                    entity2: "TRANSLATION".into(),
                    cardinality1: Cardinality::One,
                    cardinality2: Cardinality::Many,
                    label: "has".into(),
                    identifying: true,
                },
                ErRelationship {
                    entity1: "TAG".into(),
                    entity2: "POST".into(),
                    cardinality1: Cardinality::ZeroMany,
                    cardinality2: Cardinality::ZeroMany,
                    label: "categorizes".into(),
                    identifying: true,
                },
            ],
        };

        let pos = layout_er_diagram(&diag, &RenderOptions::default()).unwrap();
        let author = pos.entities.iter().find(|e| e.id == "AUTHOR").unwrap();
        let tag = pos.entities.iter().find(|e| e.id == "TAG").unwrap();
        let post = pos.entities.iter().find(|e| e.id == "POST").unwrap();
        let translation = pos.entities.iter().find(|e| e.id == "TRANSLATION").unwrap();

        // 1. Verify exact SVG renderer badge geometry for `TRANSLATION { uuid post_id PK,FK }`:
        //    the `FK` badge right edge must have >= 10px right margin inside the entity box.
        let cols = ErColumnMetrics::measure(&translation.attributes);
        let pk_fk_w = er_key_badge_width("PK") + ER_BADGE_GAP + er_key_badge_width("FK");
        let after_name_x =
            translation.x + ER_PAD_X + cols.max_type_w + ER_COL_GAP + cols.max_name_w + ER_COL_GAP;
        let right_edge = translation.x + translation.width - ER_PAD_X;
        let badge_start_x = (right_edge - pk_fk_w).max(after_name_x);
        let fk_right_edge = badge_start_x + pk_fk_w;
        let right_margin = (translation.x + translation.width) - fk_right_edge;
        assert!(
            right_margin >= 10.0 - 1e-6,
            "TRANSLATION FK badge right margin ({right_margin:.2}) must be >= 10px"
        );
        assert!(
            after_name_x + pk_fk_w <= right_edge - 10.0,
            "TRANSLATION PK,FK badges must have generous breathing room inside box"
        );

        // Also verify triple-badge composite key `PK, FK, UK` never overflows `entity.x + entity.width - 10.0`.
        let triple_entity = ErEntity {
            id: "TRIPLE".into(),
            label: "TRIPLE".into(),
            attributes: vec![ErAttribute {
                attr_type: "string".into(),
                name: "composite_key_id".into(),
                keys: vec![ErKey::PK, ErKey::FK, ErKey::UK],
                comment: None,
            }],
        };
        let (tw, _, _) = measure_entity_box(&triple_entity);
        let t_type_w = measure_mono_text_width("string", ER_ATTR_FONT_SIZE);
        let t_name_w = measure_mono_text_width("composite_key_id", ER_ATTR_FONT_SIZE);
        let t_badges_w = er_key_badge_width("PK")
            + ER_BADGE_GAP
            + er_key_badge_width("FK")
            + ER_BADGE_GAP
            + er_key_badge_width("UK");
        let t_min_end = ER_PAD_X + t_type_w + ER_COL_GAP + t_name_w + ER_COL_GAP + t_badges_w;
        assert!(
            t_min_end <= tw - 10.0,
            "PK,FK,UK badge end ({t_min_end:.2}) overflows right margin ({:.2})",
            tw - 10.0
        );

        // 2. Verify `{AUTHOR, TAG} -> POST : categorizes` has >= 88px clear horizontal gap
        //    (and enough space for both 24px crow's-foot markers plus the `categorizes` label).
        let author_to_post_gap = post.x - (author.x + author.width);
        let tag_to_post_gap = post.x - (tag.x + tag.width);
        let cat_w = measure_text_width("categorizes", FONT_SIZE_EDGE, FONT_WEIGHT_EDGE);
        assert!(
            author_to_post_gap >= 88.0 && author_to_post_gap >= cat_w + 76.0 - 1e-6,
            "AUTHOR -> POST horizontal gap ({author_to_post_gap:.1}) too narrow for `categorizes` ({cat_w:.1})"
        );
        assert!(
            tag_to_post_gap >= 88.0 && tag_to_post_gap >= cat_w + 76.0 - 1e-6,
            "TAG -> POST horizontal gap ({tag_to_post_gap:.1}) too narrow for `categorizes` ({cat_w:.1})"
        );

        // 3. Verify Case 9 `top_inset`: every Left/Right relationship endpoint on an attributed
        //    ER entity attaches strictly below its header band (`entity.y + header_height + 6.0`).
        for rel in &pos.relationships {
            let p_start = rel.points.first().copied().unwrap();
            let p_end = rel.points.last().copied().unwrap();
            for (eid, pt) in [(&rel.entity1, p_start), (&rel.entity2, p_end)] {
                let ent = pos.entities.iter().find(|e| &e.id == eid).unwrap();
                if !ent.attributes.is_empty()
                    && ((pt.x - ent.x).abs() < 1.0 || (pt.x - (ent.x + ent.width)).abs() < 1.0)
                {
                    let min_y = ent.y + ent.header_height + 6.0;
                    assert!(
                        pt.y >= min_y - 1e-3,
                        "ER relationship '{}'->'{}' port y={:.2} rides on/above header band of '{}' (min_y={:.2})",
                        rel.entity1,
                        rel.entity2,
                        pt.y,
                        ent.id,
                        min_y
                    );
                }
            }
        }
    }
}
