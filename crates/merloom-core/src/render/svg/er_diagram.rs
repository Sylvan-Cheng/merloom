use crate::layout::er_diagram::{
    ER_ATTR_FONT_SIZE, ER_BADGE_GAP, ER_COMMENT_FONT_SIZE, ER_KEY_FONT_SIZE, ER_KEY_FONT_WEIGHT,
    ER_PAD_X, ErColumnMetrics, er_key_badge_width, er_total_key_badges_width,
};
use crate::text_metrics::{
    FONT_SIZE_EDGE, FONT_SIZE_NODE, FONT_WEIGHT_EDGE, TEXT_BASELINE_SHIFT, escape_xml,
    measure_text_width,
};
use crate::theme::{build_style_block, format_num, svg_open_tag_with_vars};
use crate::types::{
    Cardinality, CurveStyle, ErAttribute, PositionedErDiagram, PositionedErEntity,
    PositionedErRelationship, RenderOptions,
};

use super::{
    CORNER_RADIUS, STROKE_BOX, STROKE_DIVIDER, STROKE_EDGE, polyline_midpoint, polyline_to_path,
    push_non_empty, render_multiline_text, render_pill_label, rounded_top_rect_path,
};

/// Render a positioned ER diagram as a standalone, zero-leak scoped SVG with
/// scoped crow's-foot cardinality markers.
pub fn render_er_svg(
    diagram: &PositionedErDiagram,
    scope_id: &str,
    options: &RenderOptions,
) -> String {
    let colors = options.colors();

    let mut parts: Vec<String> =
        Vec::with_capacity(8 + diagram.relationships.len() * 2 + diagram.entities.len());

    parts.push(svg_open_tag_with_vars(
        scope_id,
        diagram.width,
        diagram.height,
        &colors,
        options.extended_color_vars(&[]),
        options.transparent(),
        options.aria_label.as_deref(),
    ));
    push_non_empty(
        &mut parts,
        build_style_block(
            scope_id,
            options.font(),
            true,
            options.style_mode(),
            options.embed_font_imports(),
        ),
    );

    parts.push("<defs>".to_string());
    parts.push(er_marker_defs(scope_id));
    parts.push("</defs>".to_string());

    // 1. Relationship lines with scoped crow's-foot start/end markers
    let curve = options.curve_style();
    for rel in &diagram.relationships {
        push_non_empty(&mut parts, render_relationship(rel, scope_id, curve));
    }

    // 2. Entity cards (header + tabular attribute rows)
    for entity in &diagram.entities {
        parts.push(render_entity_card(entity));
    }

    // 3. Relationship pill labels
    for rel in &diagram.relationships {
        if !rel.label.is_empty() && rel.points.len() >= 2 {
            parts.push(render_relationship_label(rel));
        }
    }

    parts.push("</svg>".to_string());
    parts.join("\n")
}

/// Emit all 8 scoped crow's-foot markers (`one`, `zero-one`, `many`, `zero-many` × `start`/`end`).
/// Local x=24 touches the entity border; local x<24 extends back along the relationship line.
/// `-start` uses `orient="auto-start-reverse"`, `-end` uses `orient="auto"`.
fn er_marker_defs(scope_id: &str) -> String {
    let kinds: [(&str, &str); 4] = [
        (
            "one",
            "<line x1=\"19\" y1=\"2\" x2=\"19\" y2=\"14\" stroke=\"var(--_line)\" stroke-width=\"1.35\" stroke-linecap=\"round\" />\n    <line x1=\"14\" y1=\"2\" x2=\"14\" y2=\"14\" stroke=\"var(--_line)\" stroke-width=\"1.35\" stroke-linecap=\"round\" />",
        ),
        (
            "zero-one",
            "<line x1=\"19\" y1=\"2\" x2=\"19\" y2=\"14\" stroke=\"var(--_line)\" stroke-width=\"1.35\" stroke-linecap=\"round\" />\n    <circle cx=\"10\" cy=\"8\" r=\"4\" fill=\"var(--bg)\" stroke=\"var(--_line)\" stroke-width=\"1.35\" />",
        ),
        (
            "many",
            "<path d=\"M14,8 L23,2 M14,8 L24,8 M14,8 L23,14\" fill=\"none\" stroke=\"var(--_line)\" stroke-width=\"1.35\" stroke-linecap=\"round\" stroke-linejoin=\"round\" />\n    <line x1=\"12\" y1=\"2\" x2=\"12\" y2=\"14\" stroke=\"var(--_line)\" stroke-width=\"1.35\" stroke-linecap=\"round\" />",
        ),
        (
            "zero-many",
            "<path d=\"M15,8 L23,2 M15,8 L24,8 M15,8 L23,14\" fill=\"none\" stroke=\"var(--_line)\" stroke-width=\"1.35\" stroke-linecap=\"round\" stroke-linejoin=\"round\" />\n    <circle cx=\"9\" cy=\"8\" r=\"4\" fill=\"var(--bg)\" stroke=\"var(--_line)\" stroke-width=\"1.35\" />",
        ),
    ];

    let mut defs = Vec::with_capacity(8);
    for (name, body) in kinds {
        defs.push(format!(
            "  <marker id=\"{scope_id}-er-{name}-start\" markerWidth=\"24\" markerHeight=\"16\" refX=\"24\" refY=\"8\" orient=\"auto-start-reverse\" markerUnits=\"userSpaceOnUse\">\n    {body}\n  </marker>"
        ));
        defs.push(format!(
            "  <marker id=\"{scope_id}-er-{name}-end\" markerWidth=\"24\" markerHeight=\"16\" refX=\"24\" refY=\"8\" orient=\"auto\" markerUnits=\"userSpaceOnUse\">\n    {body}\n  </marker>"
        ));
    }
    defs.join("\n")
}

fn cardinality_str(c: Cardinality) -> &'static str {
    match c {
        Cardinality::One => "one",
        Cardinality::ZeroOne => "zero-one",
        Cardinality::Many => "many",
        Cardinality::ZeroMany => "zero-many",
    }
}

fn render_relationship(
    rel: &PositionedErRelationship,
    scope_id: &str,
    curve: CurveStyle,
) -> String {
    if rel.points.len() < 2 {
        return String::new();
    }

    let d = polyline_to_path(&rel.points, curve, CORNER_RADIUS);
    let dash_attr = if !rel.identifying {
        " stroke-dasharray=\"6 4\""
    } else {
        ""
    };
    let c1 = cardinality_str(rel.cardinality1);
    let c2 = cardinality_str(rel.cardinality2);
    let label_attr = if rel.label.is_empty() {
        String::new()
    } else {
        format!(" data-label=\"{}\"", escape_xml(&rel.label))
    };

    format!(
        "<path class=\"er-relationship\" data-entity1=\"{}\" data-entity2=\"{}\" data-cardinality1=\"{c1}\" data-cardinality2=\"{c2}\" data-identifying=\"{}\"{label_attr} d=\"{d}\" fill=\"none\" stroke=\"var(--_line)\" stroke-width=\"{}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"{dash_attr} marker-start=\"url(#{scope_id}-er-{c1}-start)\" marker-end=\"url(#{scope_id}-er-{c2}-end)\" />",
        escape_xml(&rel.entity1),
        escape_xml(&rel.entity2),
        rel.identifying,
        format_num(STROKE_EDGE),
    )
}

fn render_relationship_label(rel: &PositionedErRelationship) -> String {
    let pos = rel
        .label_position
        .unwrap_or_else(|| polyline_midpoint(&rel.points));
    let pill = render_pill_label(
        &rel.label,
        pos.x,
        pos.y,
        FONT_SIZE_EDGE,
        FONT_WEIGHT_EDGE,
        "var(--_text-sec)",
    );
    format!(
        "<g class=\"er-rel-label\" data-entity1=\"{}\" data-entity2=\"{}\" data-label=\"{}\">\n  {}\n</g>",
        escape_xml(&rel.entity1),
        escape_xml(&rel.entity2),
        escape_xml(&rel.label),
        pill.replace('\n', "\n  "),
    )
}

fn render_entity_card(entity: &PositionedErEntity) -> String {
    let (x, y, w, h) = (entity.x, entity.y, entity.width, entity.height);
    let fx = format_num(x);
    let fy = format_num(y);
    let fw = format_num(w);
    let fh = format_num(h);
    let x2 = format_num(x + w);

    let mut parts = Vec::with_capacity(8 + entity.attributes.len() * 2);
    parts.push(format!(
        "<g class=\"entity\" data-id=\"{}\" data-label=\"{}\">",
        escape_xml(&entity.id),
        escape_xml(&entity.label),
    ));

    // Card fill + rounded-top tinted header
    parts.push(format!(
        "  <rect x=\"{fx}\" y=\"{fy}\" width=\"{fw}\" height=\"{fh}\" rx=\"5\" ry=\"5\" fill=\"var(--_node-fill)\" stroke=\"none\" />"
    ));
    let hdr_h = entity.header_height.min(h);
    let hdr_path = rounded_top_rect_path(x, y, w, hdr_h, 5.0);
    parts.push(format!(
        "  <path d=\"{hdr_path}\" fill=\"var(--_group-hdr)\" stroke=\"none\" />"
    ));

    // Entity title
    let title_attrs = format!(
        "text-anchor=\"middle\" font-size=\"{}\" font-weight=\"700\" fill=\"var(--_text)\"",
        format_num(FONT_SIZE_NODE),
    );
    parts.push(format!(
        "  {}",
        render_multiline_text(
            &entity.label,
            x + w * 0.5,
            y + hdr_h * 0.5,
            FONT_SIZE_NODE,
            &title_attrs,
        )
    ));

    // Header divider
    let attr_top = y + entity.header_height;
    parts.push(format!(
        "  <line x1=\"{fx}\" y1=\"{ay}\" x2=\"{x2}\" y2=\"{ay}\" stroke=\"var(--_inner-stroke)\" stroke-width=\"{}\" />",
        format_num(STROKE_DIVIDER),
        ay = format_num(attr_top),
    ));

    if entity.attributes.is_empty() {
        let row_h = entity.row_height.max(20.0);
        parts.push(format!(
            "  <text x=\"{}\" y=\"{}\" text-anchor=\"middle\" dy=\"{TEXT_BASELINE_SHIFT}\" font-size=\"{}\" font-style=\"italic\" fill=\"var(--_text-muted)\">(no attributes)</text>",
            format_num(x + w * 0.5),
            format_num(attr_top + row_h * 0.5),
            format_num(ER_ATTR_FONT_SIZE),
        ));
    } else {
        // Compute tabular column widths across rows using the single-source-of-truth metrics.
        let ErColumnMetrics {
            max_type_w,
            max_name_w,
            max_badges_w,
            max_comment_w,
        } = ErColumnMetrics::measure(&entity.attributes);

        // Compute inner column geometry so right-aligned badges NEVER overflow the card border
        // and never crowd the attribute name column even on tight composite-key cards.
        let inner_w = (w - ER_PAD_X * 2.0).max(0.0);
        let comment_reserve = if max_comment_w > 0.0 {
            max_comment_w + 8.0
        } else {
            0.0
        };
        let content_sum = max_type_w + max_name_w + max_badges_w + comment_reserve;
        let slack = (inner_w - content_sum).max(0.0);
        let type_gap = if max_badges_w > 0.0 || max_comment_w > 0.0 {
            (slack - 6.0).clamp(6.0, 10.0)
        } else {
            10.0
        };
        let type_x = x + ER_PAD_X;
        let name_x = type_x + max_type_w + type_gap;
        let right_edge = x + w - ER_PAD_X;
        let badge_right_edge = if max_comment_w > 0.0 {
            let preferred = right_edge - comment_reserve;
            preferred
                .max(name_x + max_name_w + 6.0 + max_badges_w)
                .min(right_edge)
        } else {
            right_edge
        };
        let badge_col_left = (badge_right_edge - max_badges_w)
            .max(name_x + max_name_w + 6.0)
            .min(right_edge - max_badges_w);

        let row_h = if entity.row_height > 0.0 {
            entity.row_height
        } else {
            ((h - entity.header_height) / entity.attributes.len() as f64).max(20.0)
        };

        for (i, attr) in entity.attributes.iter().enumerate() {
            let row_top = attr_top + (i as f64) * row_h;
            let row_cy = row_top + row_h * 0.5;
            if i > 0 {
                parts.push(format!(
                    "  <line x1=\"{fx}\" y1=\"{ry}\" x2=\"{x2}\" y2=\"{ry}\" stroke=\"var(--_inner-stroke)\" stroke-width=\"0.6\" opacity=\"0.65\" />",
                    ry = format_num(row_top),
                ));
            }
            let row_svg = render_attribute_row(
                attr,
                type_x,
                name_x,
                row_cy,
                right_edge,
                badge_col_left,
                max_name_w,
            );
            parts.push(format!("  {}", row_svg.replace('\n', "\n  ")));
        }
    }

    // Crisp outer border
    parts.push(format!(
        "  <rect x=\"{fx}\" y=\"{fy}\" width=\"{fw}\" height=\"{fh}\" rx=\"5\" ry=\"5\" fill=\"none\" stroke=\"var(--_node-stroke)\" stroke-width=\"{}\" />",
        format_num(STROKE_BOX),
    ));

    parts.push("</g>".to_string());
    parts.join("\n")
}

fn render_attribute_row(
    attr: &ErAttribute,
    type_x: f64,
    name_x: f64,
    cy: f64,
    right_edge: f64,
    badge_col_left: f64,
    max_name_w: f64,
) -> String {
    let mut parts = Vec::with_capacity(8);
    let comment = attr.comment.as_deref().filter(|s| !s.is_empty());

    if let Some(c) = comment {
        parts.push(format!(
            "<g class=\"er-attr\"><title>{}</title>",
            escape_xml(c)
        ));
    }

    let fcy = format_num(cy);

    // Column 1: monospace type (clear secondary contrast on light & dark themes)
    parts.push(format!(
        "<text x=\"{}\" y=\"{fcy}\" class=\"mono\" dy=\"{TEXT_BASELINE_SHIFT}\" font-size=\"{}\" font-weight=\"400\" fill=\"var(--_text-sec)\">{}</text>",
        format_num(type_x),
        format_num(ER_ATTR_FONT_SIZE),
        escape_xml(&attr.attr_type),
    ));

    // Column 2: monospace attribute name (full primary contrast)
    parts.push(format!(
        "<text x=\"{}\" y=\"{fcy}\" class=\"mono\" dy=\"{TEXT_BASELINE_SHIFT}\" font-size=\"{}\" font-weight=\"500\" fill=\"var(--_text)\">{}</text>",
        format_num(name_x),
        format_num(ER_ATTR_FONT_SIZE),
        escape_xml(&attr.name),
    ));

    // Column 3: left-aligned PK / FK / UK pill badges starting from `badge_col_left`
    // so PK always aligns vertically under PK and FK under FK across rows.
    let mut cur_x = badge_col_left;
    for key in &attr.keys {
        let kstr = key.as_str();
        let bw = er_key_badge_width(kstr);
        parts.push(format!(
            "<rect class=\"er-key-badge\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"15\" rx=\"3\" ry=\"3\" fill=\"var(--_key-badge)\" stroke=\"color-mix(in srgb, var(--fg) 22%, transparent)\" stroke-width=\"0.75\" />",
            format_num(cur_x),
            format_num(cy - 7.5),
            format_num(bw),
        ));
        parts.push(format!(
            "<text x=\"{}\" y=\"{fcy}\" text-anchor=\"middle\" dy=\"{TEXT_BASELINE_SHIFT}\" font-size=\"{}\" font-weight=\"{ER_KEY_FONT_WEIGHT}\" fill=\"var(--_text)\">{kstr}</text>",
            format_num(cur_x + bw * 0.5),
            format_num(ER_KEY_FONT_SIZE),
        ));
        cur_x += bw + ER_BADGE_GAP;
    }

    // Column 4: optional upright muted comment (sharp readability for Latin and CJK)
    if let Some(c) = comment {
        let comment_w = measure_text_width(c, ER_COMMENT_FONT_SIZE, 400);
        let badges_end = if attr.keys.is_empty() {
            name_x + max_name_w + 8.0
        } else {
            badge_col_left + er_total_key_badges_width(attr) + 6.0
        };
        if right_edge - comment_w >= badges_end {
            parts.push(format!(
                "<text x=\"{}\" y=\"{fcy}\" text-anchor=\"end\" dy=\"{TEXT_BASELINE_SHIFT}\" font-size=\"{}\" fill=\"var(--_text-muted)\">{}</text>",
                format_num(right_edge),
                format_num(ER_COMMENT_FONT_SIZE),
                escape_xml(c),
            ));
        } else {
            parts.push(format!(
                "<text x=\"{}\" y=\"{fcy}\" text-anchor=\"start\" dy=\"{TEXT_BASELINE_SHIFT}\" font-size=\"{}\" fill=\"var(--_text-muted)\">{}</text>",
                format_num(badges_end),
                format_num(ER_COMMENT_FONT_SIZE),
                escape_xml(c),
            ));
        }
        parts.push("</g>".to_string());
    }

    parts.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ErKey, Point, StyleMode};

    fn sample_er() -> PositionedErDiagram {
        PositionedErDiagram {
            width: 560.0,
            height: 220.0,
            entities: vec![
                PositionedErEntity {
                    id: "USER".to_string(),
                    label: "USER".to_string(),
                    attributes: vec![
                        ErAttribute {
                            attr_type: "uuid".to_string(),
                            name: "id".to_string(),
                            keys: vec![ErKey::PK],
                            comment: Some("primary key".to_string()),
                        },
                        ErAttribute {
                            attr_type: "varchar".to_string(),
                            name: "email".to_string(),
                            keys: vec![ErKey::UK],
                            comment: None,
                        },
                    ],
                    x: 24.0,
                    y: 40.0,
                    width: 240.0,
                    height: 82.0,
                    header_height: 34.0,
                    row_height: 24.0,
                },
                PositionedErEntity {
                    id: "ORDER".to_string(),
                    label: "ORDER".to_string(),
                    attributes: vec![ErAttribute {
                        attr_type: "uuid".to_string(),
                        name: "user_id".to_string(),
                        keys: vec![ErKey::FK],
                        comment: None,
                    }],
                    x: 350.0,
                    y: 40.0,
                    width: 180.0,
                    height: 58.0,
                    header_height: 34.0,
                    row_height: 24.0,
                },
            ],
            relationships: vec![PositionedErRelationship {
                entity1: "USER".to_string(),
                entity2: "ORDER".to_string(),
                cardinality1: Cardinality::One,
                cardinality2: Cardinality::ZeroMany,
                label: "places <orders>".to_string(),
                identifying: false,
                points: vec![Point::new(264.0, 80.0), Point::new(350.0, 80.0)],
                label_position: Some(Point::new(307.0, 80.0)),
            }],
        }
    }

    #[test]
    fn renders_crows_foot_scoped_markers_badges_comments_and_dashed_non_identifying() {
        let er = sample_er();
        let svg = render_er_svg(&er, "mmd-er01", &RenderOptions::default());

        assert!(svg.starts_with("<svg "));
        assert!(svg.ends_with("</svg>"));
        assert!(svg.contains(".mmd-er01 {"));
        assert!(svg.contains(".mmd-er01 .mono {"));
        assert!(!svg.contains("\n  svg {"));
        assert!(!svg.contains("fonts.googleapis.com"));

        // Scoped crow's-foot markers (all 4 kinds × start & end)
        for kind in ["one", "zero-one", "many", "zero-many"] {
            assert!(svg.contains(&format!(r#"id="mmd-er01-er-{kind}-start""#)));
            assert!(svg.contains(&format!(r#"id="mmd-er01-er-{kind}-end""#)));
        }
        assert!(svg.contains(r#"marker-start="url(#mmd-er01-er-one-start)""#));
        assert!(svg.contains(r#"marker-end="url(#mmd-er01-er-zero-many-end)""#));
        assert!(svg.contains(r#"stroke-dasharray="6 4""#));

        // Key badges (Light/Dark contrast fill + border), upright comment, XML escaping
        assert!(svg.contains("PK"));
        assert!(svg.contains("UK"));
        assert!(svg.contains("FK"));
        assert!(svg.contains(r#"fill="var(--_key-badge)""#));
        assert!(svg.contains(
            r#"stroke="color-mix(in srgb, var(--fg) 22%, transparent)" stroke-width="0.75""#
        ));
        assert!(svg.contains("primary key"));
        assert!(svg.contains("places &lt;orders&gt;"));
        assert!(svg.contains(r#"fill="var(--_text-sec)">uuid</text>"#));
        assert!(svg.contains(r#"fill="var(--_text)">id</text>"#));
        assert!(svg.contains(r#"fill="var(--_text-muted)">primary key</text>"#));
        let comment_line = svg
            .lines()
            .find(|l| l.contains(">primary key</text>"))
            .unwrap();
        assert!(
            !comment_line.contains("font-style=\"italic\""),
            "ER attribute comments must be upright (no italic): {comment_line}"
        );
    }

    #[test]
    fn external_mode_omits_style_block() {
        let er = sample_er();
        let opts = RenderOptions {
            style_mode: Some(StyleMode::External),
            ..Default::default()
        };
        let svg = render_er_svg(&er, "mmd-erext", &opts);
        assert!(!svg.contains("<style>"));

        let font_opts = RenderOptions {
            embed_font_imports: Some(true),
            ..Default::default()
        };
        let svg_fonts = render_er_svg(&er, "mmd-erfnt", &font_opts);
        assert!(svg_fonts.contains("fonts.googleapis.com"));
    }

    #[test]
    fn renders_empty_entity_and_identifying_solid_relationship() {
        let er = PositionedErDiagram {
            width: 400.0,
            height: 160.0,
            entities: vec![PositionedErEntity {
                id: "EMPTY".to_string(),
                label: "EMPTY".to_string(),
                attributes: Vec::new(),
                x: 20.0,
                y: 20.0,
                width: 140.0,
                height: 56.0,
                header_height: 34.0,
                row_height: 22.0,
            }],
            relationships: vec![PositionedErRelationship {
                entity1: "EMPTY".to_string(),
                entity2: "EMPTY".to_string(),
                cardinality1: Cardinality::ZeroOne,
                cardinality2: Cardinality::Many,
                label: "owns".to_string(),
                identifying: true,
                points: vec![Point::new(160.0, 48.0), Point::new(260.0, 48.0)],
                label_position: None,
            }],
        };
        let svg = render_er_svg(&er, "mmd-erid", &RenderOptions::default());
        assert!(svg.contains("(no attributes)"));
        assert!(svg.contains(r#"marker-start="url(#mmd-erid-er-zero-one-start)""#));
        assert!(svg.contains(r#"marker-end="url(#mmd-erid-er-many-end)""#));
        assert!(!svg.contains("stroke-dasharray"));
    }

    #[test]
    fn composite_key_badges_left_align_columns_with_guaranteed_padding_and_zero_overflow() {
        let entity = PositionedErEntity {
            id: "TRANSLATION".to_string(),
            label: "TRANSLATION".to_string(),
            attributes: vec![
                ErAttribute {
                    attr_type: "uuid".to_string(),
                    name: "post_id".to_string(),
                    keys: vec![ErKey::PK, ErKey::FK, ErKey::UK],
                    comment: None,
                },
                ErAttribute {
                    attr_type: "string".to_string(),
                    name: "locale".to_string(),
                    keys: vec![ErKey::PK, ErKey::FK],
                    comment: None,
                },
                ErAttribute {
                    attr_type: "string".to_string(),
                    name: "slug".to_string(),
                    keys: vec![ErKey::PK],
                    comment: None,
                },
                ErAttribute {
                    attr_type: "string".to_string(),
                    name: "title".to_string(),
                    keys: Vec::new(),
                    comment: None,
                },
            ],
            x: 554.29,
            y: 119.0,
            width: 200.0,
            height: 134.0,
            header_height: 34.0,
            row_height: 24.0,
        };
        let expected_right_edge = entity.x + entity.width - ER_PAD_X;
        let svg = render_entity_card(&entity);

        let parse_attr = |line: &str, name: &str| -> f64 {
            let needle = format!("{name}=\"");
            let start = line.find(&needle).unwrap() + needle.len();
            let end = line[start..].find('"').unwrap() + start;
            line[start..end].parse::<f64>().unwrap()
        };

        let badges: Vec<(f64, f64, f64)> = svg
            .lines()
            .filter(|l| l.contains(r#"class="er-key-badge""#))
            .map(|l| {
                (
                    parse_attr(l, "x"),
                    parse_attr(l, "y"),
                    parse_attr(l, "width"),
                )
            })
            .collect();

        assert_eq!(
            badges.len(),
            6,
            "expected PK,FK,UK + PK,FK + PK badges:\n{svg}"
        );
        // Row 1 (indices 0,1,2): PK < FK < UK strictly left-to-right
        assert!(badges[0].0 + badges[0].2 < badges[1].0);
        assert!(badges[1].0 + badges[1].2 < badges[2].0);
        // Left-aligned column alignment: PK aligns vertically across all 3 rows, FK across rows 1 & 2
        assert!(
            (badges[0].0 - badges[3].0).abs() < 0.05,
            "Row 1 PK x={} != Row 2 PK x={}",
            badges[0].0,
            badges[3].0
        );
        assert!(
            (badges[0].0 - badges[5].0).abs() < 0.05,
            "Row 1 PK x={} != Row 3 PK x={}",
            badges[0].0,
            badges[5].0
        );
        assert!(
            (badges[1].0 - badges[4].0).abs() < 0.05,
            "Row 1 FK x={} != Row 2 FK x={}",
            badges[1].0,
            badges[4].0
        );
        // Zero overflow past card right margin
        for &(bx, _, bw) in &badges {
            assert!(
                bx + bw <= expected_right_edge + 0.05,
                "badge right edge {} overflows card right margin {expected_right_edge}",
                bx + bw
            );
        }
    }
}
