use crate::text_metrics::{
    FONT_SIZE_EDGE, FONT_SIZE_GROUP, FONT_SIZE_NODE, FONT_WEIGHT_EDGE, FONT_WEIGHT_GROUP,
    MultilineMetrics, TEXT_BASELINE_SHIFT, escape_xml, measure_multiline_text,
};
use crate::theme::{build_style_block, format_num, svg_open_tag_with_vars};
use crate::types::{
    ClassMember, CurveStyle, MarkerEnd, Point, PositionedClassDiagram, PositionedClassNode,
    PositionedClassRelationship, PositionedGroup, RelationshipType, RenderOptions, Visibility,
};

use super::{
    CORNER_RADIUS, STROKE_BOX, STROKE_DIVIDER, STROKE_EDGE, polyline_midpoint,
    polyline_point_at_fraction, polyline_to_path, push_non_empty, render_multiline_text,
    render_pill_label_with_metrics, rounded_top_rect_path,
};

const MEMBER_FONT_SIZE: f64 = 11.0;
const ANNOTATION_FONT_SIZE: f64 = 10.0;
const CLASS_PAD_X: f64 = 10.0;

/// Render a positioned UML class diagram as a standalone, zero-leak scoped SVG.
pub fn render_class_svg(
    diagram: &PositionedClassDiagram,
    scope_id: &str,
    options: &RenderOptions,
) -> String {
    let colors = options.colors();

    let mut parts: Vec<String> = Vec::with_capacity(
        8 + diagram.namespaces.len() + diagram.relationships.len() * 2 + diagram.classes.len(),
    );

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
    parts.push(class_marker_defs(scope_id));
    parts.push("</defs>".to_string());

    // 1. Namespaces (subtle dashed container boxes behind everything)
    for ns in &diagram.namespaces {
        parts.push(render_namespace(ns));
    }

    // 2. Relationship paths (behind class cards)
    let curve = options.curve_style();
    for rel in &diagram.relationships {
        push_non_empty(&mut parts, render_relationship(rel, scope_id, curve));
    }

    // 3. Three-compartment class cards
    for cls in &diagram.classes {
        parts.push(render_class_card(cls));
    }

    // 4. Pill relationship labels & cardinality texts (avoiding UML marker zones)
    let marker_zones = collect_marker_zones(&diagram.relationships);
    let card_zones: Vec<BBox> = diagram
        .classes
        .iter()
        .map(|c| BBox {
            x1: c.x - 2.0,
            y1: c.y - 2.0,
            x2: c.x + c.width + 2.0,
            y2: c.y + c.height + 2.0,
        })
        .collect();
    for rel in &diagram.relationships {
        push_non_empty(
            &mut parts,
            render_relationship_labels(rel, &marker_zones, &card_zones, &diagram.namespaces),
        );
    }

    parts.push("</svg>".to_string());
    parts.join("\n")
}

fn class_marker_defs(scope_id: &str) -> String {
    format!(
        "  <marker id=\"{scope_id}-cls-inherit\" markerWidth=\"14\" markerHeight=\"12\" refX=\"13.5\" refY=\"6\" orient=\"auto-start-reverse\" markerUnits=\"userSpaceOnUse\" overflow=\"visible\">\n    <polygon points=\"1.5 1.5, 12.5 6, 1.5 10.5\" fill=\"var(--bg)\" stroke=\"var(--_arrow)\" stroke-width=\"1.4\" stroke-linejoin=\"round\" />\n  </marker>\n  <marker id=\"{scope_id}-cls-composition\" markerWidth=\"16\" markerHeight=\"12\" refX=\"15.5\" refY=\"6\" orient=\"auto-start-reverse\" markerUnits=\"userSpaceOnUse\" overflow=\"visible\">\n    <polygon points=\"8.5 1.5, 14.5 6, 8.5 10.5, 2.5 6\" fill=\"var(--_arrow)\" stroke=\"var(--_arrow)\" stroke-width=\"1.25\" stroke-linejoin=\"round\" />\n  </marker>\n  <marker id=\"{scope_id}-cls-aggregation\" markerWidth=\"16\" markerHeight=\"12\" refX=\"15.5\" refY=\"6\" orient=\"auto-start-reverse\" markerUnits=\"userSpaceOnUse\" overflow=\"visible\">\n    <polygon points=\"8.5 1.5, 14.5 6, 8.5 10.5, 2.5 6\" fill=\"var(--bg)\" stroke=\"var(--_arrow)\" stroke-width=\"1.4\" stroke-linejoin=\"round\" />\n  </marker>\n  <marker id=\"{scope_id}-cls-arrow\" markerWidth=\"12\" markerHeight=\"10\" refX=\"11\" refY=\"5\" orient=\"auto-start-reverse\" markerUnits=\"userSpaceOnUse\" overflow=\"visible\">\n    <polyline points=\"1.5 1.5, 10 5, 1.5 8.5\" fill=\"none\" stroke=\"var(--_arrow)\" stroke-width=\"1.4\" stroke-linecap=\"round\" stroke-linejoin=\"round\" />\n  </marker>"
    )
}

fn render_namespace(ns: &PositionedGroup) -> String {
    let mut parts = Vec::with_capacity(4 + ns.children.len());
    parts.push(format!(
        "<g class=\"namespace\" data-id=\"{}\" data-label=\"{}\">",
        escape_xml(&ns.id),
        escape_xml(&ns.label),
    ));
    parts.push(format!(
        "  <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"6\" ry=\"6\" fill=\"color-mix(in srgb, var(--fg) 2%, transparent)\" stroke=\"var(--_node-stroke)\" stroke-width=\"{}\" stroke-dasharray=\"5 4\" />",
        format_num(ns.x),
        format_num(ns.y),
        format_num(ns.width),
        format_num(ns.height),
        format_num(STROKE_BOX),
    ));
    if !ns.label.is_empty() {
        let title_attrs = format!(
            "text-anchor=\"start\" font-size=\"{}\" font-weight=\"{FONT_WEIGHT_GROUP}\" fill=\"var(--_text-sec)\"",
            format_num(FONT_SIZE_GROUP),
        );
        parts.push(format!(
            "  {}",
            render_multiline_text(
                &ns.label,
                ns.x + 12.0,
                ns.y + 15.0,
                FONT_SIZE_GROUP,
                &title_attrs,
            )
        ));
    }
    for child in &ns.children {
        parts.push(render_namespace(child));
    }
    parts.push("</g>".to_string());
    parts.join("\n")
}

fn render_class_card(cls: &PositionedClassNode) -> String {
    let (x, y, w, h) = (cls.x, cls.y, cls.width, cls.height);
    let annot_attr = match cls.annotation.as_deref() {
        Some(a) if !a.is_empty() => format!(" data-annotation=\"{}\"", escape_xml(a)),
        _ => String::new(),
    };

    let mut parts = Vec::with_capacity(10 + cls.attributes.len() + cls.methods.len());
    parts.push(format!(
        "<g class=\"class-node\" data-id=\"{}\" data-label=\"{}\"{annot_attr}>",
        escape_xml(&cls.id),
        escape_xml(&cls.label),
    ));

    // Card fill + rounded-top header band + crisp border
    let fx = format_num(x);
    let fy = format_num(y);
    let fw = format_num(w);
    let fh = format_num(h);
    parts.push(format!(
        "  <rect x=\"{fx}\" y=\"{fy}\" width=\"{fw}\" height=\"{fh}\" rx=\"5\" ry=\"5\" fill=\"var(--_node-fill)\" stroke=\"none\" />"
    ));

    let hdr_h = cls.header_height.min(h);
    let header_fills_card = hdr_h >= h - 0.5;
    if header_fills_card {
        parts.push(format!(
            "  <rect x=\"{fx}\" y=\"{fy}\" width=\"{fw}\" height=\"{fh}\" rx=\"5\" ry=\"5\" fill=\"var(--_group-hdr)\" stroke=\"none\" />"
        ));
    } else {
        let hdr_path = rounded_top_rect_path(x, y, w, hdr_h, 5.0);
        parts.push(format!(
            "  <path d=\"{hdr_path}\" fill=\"var(--_group-hdr)\" stroke=\"none\" />"
        ));
    }

    // Optional stereotype annotation + bold class title with comfortable top padding
    let cx = x + w * 0.5;
    let name_y = if let Some(annot) = cls.annotation.as_deref().filter(|s| !s.is_empty()) {
        let label_m = measure_multiline_text(&cls.label, FONT_SIZE_NODE, 700);
        let annot_h = ANNOTATION_FONT_SIZE * 1.2;
        let gap = 3.0;
        let content_h = annot_h + gap + label_m.height;
        let top_margin = ((hdr_h - content_h) * 0.5).max(8.0);
        let annot_y = y + top_margin + annot_h * 0.5;
        parts.push(format!(
            "  <text x=\"{}\" y=\"{}\" text-anchor=\"middle\" dy=\"{TEXT_BASELINE_SHIFT}\" font-size=\"{}\" font-weight=\"500\" font-style=\"italic\" fill=\"var(--_text-sec)\">&lt;&lt;{}&gt;&gt;</text>",
            format_num(cx),
            format_num(annot_y),
            format_num(ANNOTATION_FONT_SIZE),
            escape_xml(annot),
        ));
        let ideal_name_y = y + top_margin + annot_h + gap + label_m.height * 0.5;
        ideal_name_y.min(y + hdr_h - label_m.height * 0.5 - 3.0)
    } else {
        y + hdr_h * 0.5
    };

    let italic_attr = if cls
        .annotation
        .as_deref()
        .is_some_and(|a| a.eq_ignore_ascii_case("abstract"))
    {
        " font-style=\"italic\""
    } else {
        ""
    };
    let title_attrs = format!(
        "text-anchor=\"middle\" font-size=\"{}\" font-weight=\"700\"{italic_attr} fill=\"var(--_text)\"",
        format_num(FONT_SIZE_NODE),
    );
    parts.push(format!(
        "  {}",
        render_multiline_text(&cls.label, cx, name_y, FONT_SIZE_NODE, &title_attrs)
    ));

    // Divider 1: header -> body (only drawn when body compartments exist below header)
    let attr_top = (y + hdr_h).min(y + h);
    let method_top = (attr_top + cls.attr_height).min(y + h);
    let x2 = format_num(x + w);
    let div_sw = format_num(STROKE_DIVIDER);
    if !header_fills_card && attr_top < y + h - 0.5 {
        parts.push(format!(
            "  <line x1=\"{fx}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y1}\" stroke=\"var(--_inner-stroke)\" stroke-width=\"{div_sw}\" />",
            y1 = format_num(attr_top),
        ));
    }

    // Attributes compartment
    let attr_span = (method_top - attr_top).max(0.0);
    if !cls.attributes.is_empty() && attr_span > 1.0 {
        let count = cls.attributes.len() as f64;
        let row_h = ((attr_span - 8.0) / count).clamp(16.0, 24.0);
        let pad_top = ((attr_span - row_h * count) * 0.5).max(2.0);
        for (i, member) in cls.attributes.iter().enumerate() {
            let my = attr_top + pad_top + (i as f64 + 0.5) * row_h;
            parts.push(format!("  {}", render_member(member, x + CLASS_PAD_X, my)));
        }
    }

    // Divider 2: attributes -> methods (omitted when collapsed into Divider 1 or card bottom)
    if method_top > attr_top + 0.5 && method_top < y + h - 0.5 {
        parts.push(format!(
            "  <line x1=\"{fx}\" y1=\"{y2}\" x2=\"{x2}\" y2=\"{y2}\" stroke=\"var(--_inner-stroke)\" stroke-width=\"{div_sw}\" />",
            y2 = format_num(method_top),
        ));
    }

    // Methods compartment
    let method_span = ((y + h) - method_top).max(0.0);
    if !cls.methods.is_empty() && method_span > 1.0 {
        let count = cls.methods.len() as f64;
        let row_h = ((method_span - 8.0) / count).clamp(16.0, 24.0);
        let pad_top = ((method_span - row_h * count) * 0.5).max(2.0);
        for (i, member) in cls.methods.iter().enumerate() {
            let my = method_top + pad_top + (i as f64 + 0.5) * row_h;
            parts.push(format!("  {}", render_member(member, x + CLASS_PAD_X, my)));
        }
    }

    // Crisp outer card stroke
    parts.push(format!(
        "  <rect x=\"{fx}\" y=\"{fy}\" width=\"{fw}\" height=\"{fh}\" rx=\"5\" ry=\"5\" fill=\"none\" stroke=\"var(--_node-stroke)\" stroke-width=\"{}\" />",
        format_num(STROKE_BOX),
    ));

    parts.push("</g>".to_string());
    parts.join("\n")
}

fn render_member(member: &ClassMember, x: f64, y: f64) -> String {
    let font_style = if member.is_abstract {
        " font-style=\"italic\""
    } else {
        ""
    };
    let decoration = if member.is_static {
        " text-decoration=\"underline\""
    } else {
        ""
    };

    let mut spans = String::new();
    if member.visibility != Visibility::None {
        spans.push_str(&format!(
            "<tspan fill=\"var(--_text-sec)\">{} </tspan>",
            escape_xml(member.visibility.as_str()),
        ));
    }

    let display_name = if member.is_method {
        format!(
            "{}({})",
            member.name,
            member.params.as_deref().unwrap_or("")
        )
    } else {
        member.name.clone()
    };
    spans.push_str(&format!(
        "<tspan fill=\"var(--_text)\">{}</tspan>",
        escape_xml(&display_name),
    ));

    if let Some(ty) = member.member_type.as_deref().filter(|s| !s.is_empty()) {
        spans.push_str("<tspan fill=\"var(--_text-muted)\">: </tspan>");
        spans.push_str(&format!(
            "<tspan fill=\"var(--_text-sec)\">{}</tspan>",
            escape_xml(ty),
        ));
    }

    format!(
        "<text x=\"{}\" y=\"{}\" class=\"mono\" dy=\"{TEXT_BASELINE_SHIFT}\" font-size=\"{}\" font-weight=\"400\"{font_style}{decoration}>{spans}</text>",
        format_num(x),
        format_num(y),
        format_num(MEMBER_FONT_SIZE),
    )
}

fn rel_type_str(t: RelationshipType) -> &'static str {
    match t {
        RelationshipType::Inheritance => "inheritance",
        RelationshipType::Composition => "composition",
        RelationshipType::Aggregation => "aggregation",
        RelationshipType::Association => "association",
        RelationshipType::Dependency => "dependency",
        RelationshipType::Realization => "realization",
    }
}

fn marker_end_str(end: MarkerEnd) -> &'static str {
    match end {
        MarkerEnd::From => "from",
        MarkerEnd::To => "to",
    }
}

fn marker_suffix_for_rel(t: RelationshipType) -> &'static str {
    match t {
        RelationshipType::Inheritance | RelationshipType::Realization => "cls-inherit",
        RelationshipType::Composition => "cls-composition",
        RelationshipType::Aggregation => "cls-aggregation",
        RelationshipType::Association | RelationshipType::Dependency => "cls-arrow",
    }
}

fn render_relationship(
    rel: &PositionedClassRelationship,
    scope_id: &str,
    curve: CurveStyle,
) -> String {
    if rel.points.len() < 2 {
        return String::new();
    }

    let d = polyline_to_path(&rel.points, curve, CORNER_RADIUS);
    let is_dashed = matches!(
        rel.rel_type,
        RelationshipType::Dependency | RelationshipType::Realization
    );
    let dash_attr = if is_dashed {
        " stroke-dasharray=\"6 4\""
    } else {
        ""
    };

    let marker_id = format!("{scope_id}-{}", marker_suffix_for_rel(rel.rel_type));
    let marker_attr = match rel.marker_at {
        MarkerEnd::From => format!(" marker-start=\"url(#{marker_id})\""),
        MarkerEnd::To => format!(" marker-end=\"url(#{marker_id})\""),
    };

    let mut extra = String::new();
    if let Some(l) = rel.label.as_deref().filter(|s| !s.is_empty()) {
        extra.push_str(&format!(" data-label=\"{}\"", escape_xml(l)));
    }
    if let Some(fc) = rel.from_cardinality.as_deref().filter(|s| !s.is_empty()) {
        extra.push_str(&format!(" data-from-cardinality=\"{}\"", escape_xml(fc)));
    }
    if let Some(tc) = rel.to_cardinality.as_deref().filter(|s| !s.is_empty()) {
        extra.push_str(&format!(" data-to-cardinality=\"{}\"", escape_xml(tc)));
    }

    format!(
        "<path class=\"class-relationship\" data-from=\"{}\" data-to=\"{}\" data-type=\"{}\" data-marker-at=\"{}\"{extra} d=\"{d}\" fill=\"none\" stroke=\"var(--_line)\" stroke-width=\"{}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"{dash_attr}{marker_attr} />",
        escape_xml(&rel.from),
        escape_xml(&rel.to),
        rel_type_str(rel.rel_type),
        marker_end_str(rel.marker_at),
        format_num(STROKE_EDGE),
    )
}

#[derive(Debug, Clone, Copy)]
struct BBox {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}

impl BBox {
    fn intersects(self, other: Self) -> bool {
        self.x1 < other.x2 && self.x2 > other.x1 && self.y1 < other.y2 && self.y2 > other.y1
    }
}

/// Compute axis-aligned exclusion boxes covering every UML endpoint marker
/// (diamond/triangle/arrow) so opaque label pills never cover or half-clip markers.
fn collect_marker_zones(relationships: &[PositionedClassRelationship]) -> Vec<BBox> {
    let mut zones = Vec::with_capacity(relationships.len());
    for rel in relationships {
        if rel.points.len() < 2 {
            continue;
        }
        let (ep, nbr) = match rel.marker_at {
            MarkerEnd::From => (rel.points[0], rel.points[1]),
            MarkerEnd::To => (
                rel.points[rel.points.len() - 1],
                rel.points[rel.points.len() - 2],
            ),
        };
        let dx = nbr.x - ep.x;
        let dy = nbr.y - ep.y;
        let len = dx.hypot(dy);
        if len < 1e-6 {
            continue;
        }
        let ux = dx / len;
        let uy = dy / len;
        let tail = Point::new(ep.x + ux * 17.0, ep.y + uy * 17.0);
        let pad = 7.0;
        zones.push(BBox {
            x1: ep.x.min(tail.x) - pad,
            y1: ep.y.min(tail.y) - pad,
            x2: ep.x.max(tail.x) + pad,
            y2: ep.y.max(tail.y) + pad,
        });
    }
    zones
}

fn pick_clear_label_pos(
    rel: &PositionedClassRelationship,
    hw: f64,
    hh: f64,
    marker_zones: &[BBox],
    card_zones: &[BBox],
) -> Point {
    let pill_box = |p: Point| BBox {
        x1: p.x - hw,
        y1: p.y - hh,
        x2: p.x + hw,
        y2: p.y + hh,
    };

    let initial = rel
        .label_position
        .unwrap_or_else(|| polyline_midpoint(&rel.points));
    if !marker_zones
        .iter()
        .any(|z| pill_box(initial).intersects(*z))
    {
        return initial;
    }

    let mut best = initial;
    let mut best_score = (usize::MAX, usize::MAX);
    for frac in [0.50, 0.58, 0.42, 0.66, 0.34, 0.74, 0.26] {
        let cand = polyline_point_at_fraction(&rel.points, frac);
        let b = pill_box(cand);
        let m_hits = marker_zones.iter().filter(|z| b.intersects(**z)).count();
        let c_hits = card_zones.iter().filter(|z| b.intersects(**z)).count();
        let score = (m_hits, c_hits);
        if score < best_score {
            best_score = score;
            best = cand;
            if score == (0, 0) {
                break;
            }
        }
    }
    best
}

fn render_relationship_labels(
    rel: &PositionedClassRelationship,
    marker_zones: &[BBox],
    card_zones: &[BBox],
    namespaces: &[PositionedGroup],
) -> String {
    if rel.points.len() < 2 {
        return String::new();
    }
    let mut parts = Vec::with_capacity(3);

    let mut pill_box: Option<BBox> = None;
    if let Some(label) = rel.label.as_deref().filter(|s| !s.is_empty()) {
        let lm = measure_multiline_text(label, FONT_SIZE_EDGE, FONT_WEIGHT_EDGE);
        let hw = lm.width * 0.5 + 8.0;
        let hh = lm.height * 0.5 + 4.5;
        let pos = pick_clear_label_pos(rel, hw, hh, marker_zones, card_zones);
        pill_box = Some(BBox {
            x1: pos.x - hw,
            y1: pos.y - hh,
            x2: pos.x + hw,
            y2: pos.y + hh,
        });
        let pill = render_pill_label_with_metrics(
            label,
            pos.x,
            pos.y,
            FONT_SIZE_EDGE,
            FONT_WEIGHT_EDGE,
            "var(--_text-sec)",
            &lm,
        );
        parts.push(format!(
            "<g class=\"class-rel-label\" data-from=\"{}\" data-to=\"{}\">\n  {}\n</g>",
            escape_xml(&rel.from),
            escape_xml(&rel.to),
            pill.replace('\n', "\n  "),
        ));
    }

    let card_attrs = format!(
        "text-anchor=\"middle\" font-size=\"{}\" font-weight=\"500\" fill=\"var(--_text-muted)\"",
        format_num(FONT_SIZE_EDGE),
    );

    if let Some(fc) = rel.from_cardinality.as_deref().filter(|s| !s.is_empty()) {
        let p = rel.points[0];
        let next = rel.points[1];
        let has_marker = rel.marker_at == MarkerEnd::From;
        let metrics = measure_multiline_text(fc, FONT_SIZE_EDGE, 500);
        let (card_hw, card_hh) = cardinality_box_half_extents(&metrics);
        let off = cardinality_offset(p, next, has_marker, &metrics, namespaces, pill_box);
        parts.push(render_cardinality_with_bg(
            fc,
            p.x + off.x,
            p.y + off.y,
            card_hw,
            card_hh,
            &card_attrs,
        ));
    }

    if let Some(tc) = rel.to_cardinality.as_deref().filter(|s| !s.is_empty()) {
        let n = rel.points.len();
        let p = rel.points[n - 1];
        let prev = rel.points[n - 2];
        let has_marker = rel.marker_at == MarkerEnd::To;
        let metrics = measure_multiline_text(tc, FONT_SIZE_EDGE, 500);
        let (card_hw, card_hh) = cardinality_box_half_extents(&metrics);
        let off = cardinality_offset(p, prev, has_marker, &metrics, namespaces, pill_box);
        parts.push(render_cardinality_with_bg(
            tc,
            p.x + off.x,
            p.y + off.y,
            card_hw,
            card_hh,
            &card_attrs,
        ));
    }

    parts.join("\n")
}

fn cardinality_box_half_extents(metrics: &MultilineMetrics) -> (f64, f64) {
    let pad_x = 3.0;
    let w = metrics.width + pad_x * 2.0;
    let h = if metrics.lines.len() <= 1 {
        FONT_SIZE_EDGE + 2.0
    } else {
        metrics.height + 2.0
    };
    (w * 0.5, h * 0.5)
}

fn render_cardinality_with_bg(
    text: &str,
    cx: f64,
    cy: f64,
    hw: f64,
    hh: f64,
    card_attrs: &str,
) -> String {
    let w = hw * 2.0;
    let h = hh * 2.0;
    let bg = format!(
        "<rect class=\"class-card-bg\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"2.5\" ry=\"2.5\" fill=\"var(--bg)\" fill-opacity=\"0.92\" />",
        format_num(cx - hw),
        format_num(cy - hh),
        format_num(w),
        format_num(h),
    );
    let txt = render_multiline_text(text, cx, cy, FONT_SIZE_EDGE, card_attrs);
    format!("{bg}\n{txt}")
}

fn hits_namespace_border(card_box: BBox, namespaces: &[PositionedGroup]) -> bool {
    const CLEAR: f64 = 1.5;
    const EPS: f64 = 1e-6;
    let eff = CLEAR - EPS;
    for ns in namespaces {
        let x1 = ns.x;
        let x2 = ns.x + ns.width;
        let y1 = ns.y;
        let y2 = ns.y + ns.height;
        let overlaps_x = card_box.x2 > x1 - eff && card_box.x1 < x2 + eff;
        let overlaps_y = card_box.y2 > y1 - eff && card_box.y1 < y2 + eff;
        if overlaps_x
            && ((card_box.y2 > y1 - eff && card_box.y1 < y1 + eff)
                || (card_box.y2 > y2 - eff && card_box.y1 < y2 + eff))
        {
            return true;
        }
        if overlaps_y
            && ((card_box.x2 > x1 - eff && card_box.x1 < x1 + eff)
                || (card_box.x2 > x2 - eff && card_box.x1 < x2 + eff))
        {
            return true;
        }
        if hits_namespace_border(card_box, &ns.children) {
            return true;
        }
    }
    false
}

/// Place cardinality text slightly along the edge away from the box border and offset
/// perpendicularly so it clears UML markers (`24px` with marker, `16px` without),
/// relationship label pills, and namespace border lines!
fn cardinality_offset(
    endpoint: Point,
    neighbor: Point,
    has_marker: bool,
    metrics: &MultilineMetrics,
    namespaces: &[PositionedGroup],
    pill_box: Option<BBox>,
) -> Point {
    let dx = neighbor.x - endpoint.x;
    let dy = neighbor.y - endpoint.y;
    let len = dx.hypot(dy);
    if len < 1e-6 {
        return Point::new(14.0, -10.0);
    }
    let ux = dx / len;
    let uy = dy / len;
    let is_horiz = ux.abs() > uy.abs();
    let (card_hw, card_hh) = cardinality_box_half_extents(metrics);
    let base_along = if has_marker { 24.0 } else { 16.0 };
    let base_perp = if is_horiz {
        -11.0
    } else {
        -(metrics.width * 0.5 + 8.0).max(15.0)
    };
    let tight_perp = if has_marker {
        if is_horiz {
            -(card_hh + 7.5).max(base_perp.abs())
        } else {
            -(card_hw + 7.5).max(base_perp.abs())
        }
    } else {
        base_perp
    };
    let min_along = if is_horiz {
        (card_hw + 1.5).max(8.0)
    } else {
        (card_hh + 1.5).max(8.0)
    };

    let make_off = |along: f64, perp: f64| -> Point {
        if is_horiz {
            Point::new(ux * along, perp)
        } else {
            Point::new(perp, uy * along)
        }
    };

    let is_clear = |off: Point| -> bool {
        let px = endpoint.x + off.x;
        let py = endpoint.y + off.y;
        let cb = BBox {
            x1: px - card_hw,
            y1: py - card_hh,
            x2: px + card_hw,
            y2: py + card_hh,
        };
        if hits_namespace_border(cb, namespaces) {
            return false;
        }
        if let Some(pb) = pill_box
            && cb.intersects(pb)
        {
            return false;
        }
        true
    };

    let default_off = make_off(base_along, base_perp);
    if is_clear(default_off) {
        return default_off;
    }

    let mut cands: Vec<(f64, f64)> = Vec::with_capacity(16);
    // Try tight placement right beside the endpoint / UML diamond BEFORE drifting far laterally
    // (a hollow diamond/triangle has half-width ~6px, so `tight_perp` stays cleanly outside it).
    if 10.0 >= min_along {
        cands.push((10.0, tight_perp));
    }
    cands.push((min_along, tight_perp));
    cands.push((base_along, -base_perp));
    if 10.0 >= min_along {
        cands.push((10.0, -tight_perp));
    }
    cands.push((min_along, -tight_perp));
    cands.push((32.0, base_perp));
    cands.push((32.0, -base_perp));
    // Also allow stepping slightly past a nearby label pill's lateral edge if vertical/horizontal
    // space between a namespace border and the pill is tight (e.g. `SvgRenderer "1" o-- Theme : uses`).
    if let Some(pb) = pill_box {
        let clear_perp = if is_horiz {
            ((pb.y2 - pb.y1) * 0.5 + card_hh + 4.0).max(base_perp.abs() + 6.0)
        } else {
            ((pb.x2 - pb.x1) * 0.5 + card_hw + 4.0).max(base_perp.abs() + 6.0)
        };
        cands.push((base_along, -clear_perp));
        cands.push((30.0, -clear_perp));
        cands.push((base_along, clear_perp));
        cands.push((30.0, clear_perp));
    }
    if len >= 48.0 {
        cands.push((38.0, base_perp));
        cands.push((38.0, -base_perp));
    }

    for (along, perp) in cands {
        if along > base_along && len > base_along + 8.0 && along > len - 8.0 {
            continue;
        }
        let off = make_off(along, perp);
        if is_clear(off) {
            return off;
        }
    }

    default_off
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::StyleMode;

    fn sample_class_diagram() -> PositionedClassDiagram {
        PositionedClassDiagram {
            width: 460.0,
            height: 360.0,
            classes: vec![
                PositionedClassNode {
                    id: "Animal".to_string(),
                    label: "Animal".to_string(),
                    annotation: Some("abstract".to_string()),
                    attributes: vec![ClassMember {
                        visibility: Visibility::Protected,
                        name: "age".to_string(),
                        member_type: Some("int".to_string()),
                        is_static: true,
                        is_abstract: false,
                        is_method: false,
                        params: None,
                    }],
                    methods: vec![ClassMember {
                        visibility: Visibility::Public,
                        name: "speak".to_string(),
                        member_type: Some("Vec<String>".to_string()),
                        is_static: false,
                        is_abstract: true,
                        is_method: true,
                        params: Some("n: usize".to_string()),
                    }],
                    x: 40.0,
                    y: 44.0,
                    width: 190.0,
                    height: 112.0,
                    header_height: 48.0,
                    attr_height: 32.0,
                    method_height: 32.0,
                },
                PositionedClassNode {
                    id: "Dog".to_string(),
                    label: "Dog".to_string(),
                    annotation: None,
                    attributes: Vec::new(),
                    methods: Vec::new(),
                    x: 260.0,
                    y: 190.0,
                    width: 140.0,
                    height: 60.0,
                    header_height: 32.0,
                    attr_height: 14.0,
                    method_height: 14.0,
                },
            ],
            relationships: vec![
                PositionedClassRelationship {
                    from: "Animal".to_string(),
                    to: "Dog".to_string(),
                    rel_type: RelationshipType::Inheritance,
                    marker_at: MarkerEnd::From,
                    label: Some("extends".to_string()),
                    from_cardinality: Some("1".to_string()),
                    to_cardinality: Some("0..*".to_string()),
                    points: vec![
                        Point::new(135.0, 156.0),
                        Point::new(135.0, 220.0),
                        Point::new(260.0, 220.0),
                    ],
                    label_position: Some(Point::new(190.0, 220.0)),
                },
                PositionedClassRelationship {
                    from: "Dog".to_string(),
                    to: "Animal".to_string(),
                    rel_type: RelationshipType::Dependency,
                    marker_at: MarkerEnd::To,
                    label: None,
                    from_cardinality: None,
                    to_cardinality: None,
                    points: vec![Point::new(330.0, 190.0), Point::new(230.0, 100.0)],
                    label_position: None,
                },
            ],
            namespaces: vec![PositionedGroup {
                id: "core".to_string(),
                label: "core::fauna".to_string(),
                x: 20.0,
                y: 16.0,
                width: 410.0,
                height: 260.0,
                children: Vec::new(),
            }],
        }
    }

    #[test]
    fn renders_class_markers_compartments_modifiers_and_namespaces() {
        let diagram = sample_class_diagram();
        let svg = render_class_svg(&diagram, "mmd-cls01", &RenderOptions::default());

        assert!(svg.starts_with("<svg "));
        assert!(svg.ends_with("</svg>"));
        assert!(svg.contains(".mmd-cls01 {"));
        assert!(svg.contains(".mmd-cls01 .mono {"));
        assert!(!svg.contains("\n  svg {"));
        assert!(!svg.contains("fonts.googleapis.com"));

        // Scoped UML markers
        for m in [
            "cls-inherit",
            "cls-composition",
            "cls-aggregation",
            "cls-arrow",
        ] {
            assert!(svg.contains(&format!(r#"id="mmd-cls01-{m}""#)));
        }
        assert!(svg.contains(r#"marker-start="url(#mmd-cls01-cls-inherit)""#));
        assert!(svg.contains(r#"marker-end="url(#mmd-cls01-cls-arrow)""#));

        // Annotation, static underline, abstract italic, generic escaping, namespace, cardinalities
        assert!(svg.contains("&lt;&lt;abstract&gt;&gt;"));
        assert!(svg.contains(r#"text-decoration="underline""#));
        assert!(svg.contains(r#"font-style="italic""#));
        assert!(svg.contains("Vec&lt;String&gt;"));
        assert!(svg.contains("core::fauna"));
        assert!(svg.contains("0..*"));
        assert!(svg.contains("extends"));
        assert!(svg.contains(r#"stroke-dasharray="6 4""#));

        // High-contrast dark-mode member tokens: names in --_text, visibility & types in --_text-sec
        assert!(svg.contains(r#"<tspan fill="var(--_text)">age</tspan>"#));
        assert!(svg.contains(r#"<tspan fill="var(--_text-sec)"># </tspan>"#));
        assert!(svg.contains(r#"<tspan fill="var(--_text-sec)">int</tspan>"#));

        // Standard UML: <<abstract>> class title is italic, concrete class title is upright
        assert!(svg.contains(
            r#"font-weight="700" font-style="italic" fill="var(--_text)" dy="0.35em">Animal</text>"#
        ));
        assert!(svg.contains(r#"font-weight="700" fill="var(--_text)" dy="0.35em">Dog</text>"#));
    }

    #[test]
    fn label_pill_avoids_overlapping_uml_diamond_markers() {
        let diagram = PositionedClassDiagram {
            width: 500.0,
            height: 260.0,
            classes: vec![
                PositionedClassNode {
                    id: "Engine".to_string(),
                    label: "Engine".to_string(),
                    annotation: None,
                    attributes: Vec::new(),
                    methods: Vec::new(),
                    x: 150.0,
                    y: 40.0,
                    width: 130.0,
                    height: 50.0,
                    header_height: 34.0,
                    attr_height: 8.0,
                    method_height: 8.0,
                },
                PositionedClassNode {
                    id: "Parser".to_string(),
                    label: "Parser".to_string(),
                    annotation: None,
                    attributes: Vec::new(),
                    methods: Vec::new(),
                    x: 150.0,
                    y: 164.0,
                    width: 130.0,
                    height: 50.0,
                    header_height: 34.0,
                    attr_height: 8.0,
                    method_height: 8.0,
                },
            ],
            relationships: vec![PositionedClassRelationship {
                from: "Engine".to_string(),
                to: "Parser".to_string(),
                rel_type: RelationshipType::Composition,
                marker_at: MarkerEnd::From,
                label: Some("owns".to_string()),
                from_cardinality: None,
                to_cardinality: None,
                points: vec![
                    Point::new(215.0, 90.0),
                    Point::new(215.0, 127.0),
                    Point::new(221.0, 127.0),
                    Point::new(221.0, 164.0),
                ],
                // Deliberately placed too close to Engine's start diamond (y=90..105).
                label_position: Some(Point::new(215.0, 104.0)),
            }],
            namespaces: Vec::new(),
        };
        let zones = collect_marker_zones(&diagram.relationships);
        let cards: Vec<BBox> = diagram
            .classes
            .iter()
            .map(|c| BBox {
                x1: c.x - 2.0,
                y1: c.y - 2.0,
                x2: c.x + c.width + 2.0,
                y2: c.y + c.height + 2.0,
            })
            .collect();
        let lm = measure_multiline_text("owns", FONT_SIZE_EDGE, FONT_WEIGHT_EDGE);
        let pos = pick_clear_label_pos(
            &diagram.relationships[0],
            lm.width * 0.5 + 8.0,
            lm.height * 0.5 + 4.5,
            &zones,
            &cards,
        );
        // Should be nudged down to the clear midpoint (~127) well past the diamond (y <= 107).
        assert!(
            pos.y >= 120.0,
            "expected label nudged past diamond, got y={}",
            pos.y
        );
    }

    #[test]
    fn external_mode_omits_style_block() {
        let diagram = sample_class_diagram();
        let opts = RenderOptions {
            style_mode: Some(StyleMode::External),
            ..Default::default()
        };
        let svg = render_class_svg(&diagram, "mmd-clsext", &opts);
        assert!(!svg.contains("<style>"));

        let font_opts = RenderOptions {
            embed_font_imports: Some(true),
            ..Default::default()
        };
        let svg_fonts = render_class_svg(&diagram, "mmd-clsfnt", &font_opts);
        assert!(svg_fonts.contains("fonts.googleapis.com"));
        assert!(svg_fonts.contains("JetBrains+Mono"));
    }

    #[test]
    fn renders_all_six_uml_relationship_types() {
        let rels = [
            (
                RelationshipType::Inheritance,
                MarkerEnd::From,
                "cls-inherit",
            ),
            (
                RelationshipType::Composition,
                MarkerEnd::From,
                "cls-composition",
            ),
            (
                RelationshipType::Aggregation,
                MarkerEnd::To,
                "cls-aggregation",
            ),
            (RelationshipType::Association, MarkerEnd::To, "cls-arrow"),
            (RelationshipType::Dependency, MarkerEnd::To, "cls-arrow"),
            (RelationshipType::Realization, MarkerEnd::To, "cls-inherit"),
        ];
        let diagram = PositionedClassDiagram {
            width: 300.0,
            height: 200.0,
            classes: Vec::new(),
            relationships: rels
                .iter()
                .enumerate()
                .map(|(i, &(rt, end, _))| PositionedClassRelationship {
                    from: "A".to_string(),
                    to: "B".to_string(),
                    rel_type: rt,
                    marker_at: end,
                    label: None,
                    from_cardinality: None,
                    to_cardinality: None,
                    points: vec![
                        Point::new(10.0, 20.0 + (i as f64) * 20.0),
                        Point::new(200.0, 20.0 + (i as f64) * 20.0),
                    ],
                    label_position: None,
                })
                .collect(),
            namespaces: Vec::new(),
        };
        let svg = render_class_svg(&diagram, "mmd-cls6", &RenderOptions::default());
        for (_, end, marker) in rels {
            let attr = match end {
                MarkerEnd::From => format!(r#"marker-start="url(#mmd-cls6-{marker})""#),
                MarkerEnd::To => format!(r#"marker-end="url(#mmd-cls6-{marker})""#),
            };
            assert!(svg.contains(&attr), "missing {attr}");
        }
    }

    #[test]
    fn annotation_has_comfortable_top_padding_and_collapsed_sections_avoid_stray_dividers() {
        // 1. Annotated interface with methods only (collapsed attr_height = 0)
        let iface = PositionedClassNode {
            id: "Renderer".to_string(),
            label: "Renderer".to_string(),
            annotation: Some("interface".to_string()),
            attributes: Vec::new(),
            methods: vec![ClassMember {
                visibility: Visibility::Public,
                name: "render".to_string(),
                member_type: Some("String".to_string()),
                is_static: false,
                is_abstract: false,
                is_method: true,
                params: Some("ast".to_string()),
            }],
            x: 100.0,
            y: 100.0,
            width: 170.0,
            height: 78.0,
            header_height: 50.0,
            attr_height: 0.0,
            method_height: 28.0,
        };
        let iface_svg = render_class_card(&iface);
        // Annotation y should have comfortable top clearance (at least y + 14)
        let annot_line = iface_svg
            .lines()
            .find(|l| l.contains("&lt;&lt;interface&gt;&gt;"))
            .unwrap();
        let y_start = annot_line.find("y=\"").unwrap() + 3;
        let y_end = annot_line[y_start..].find('"').unwrap() + y_start;
        let annot_y: f64 = annot_line[y_start..y_end].parse().unwrap();
        assert!(
            annot_y >= iface.y + 14.0,
            "annotation too close to top border: annot_y={annot_y}, card_y={}",
            iface.y
        );
        // Only ONE divider line (between header and methods; no duplicate on attr_height == 0)
        assert_eq!(iface_svg.matches("<line ").count(), 1);

        // 2. Empty header-only card (attr_height = 0, method_height = 0): zero dividers
        let empty = PositionedClassNode {
            id: "Engine".to_string(),
            label: "Engine".to_string(),
            annotation: None,
            attributes: Vec::new(),
            methods: Vec::new(),
            x: 10.0,
            y: 10.0,
            width: 130.0,
            height: 34.0,
            header_height: 34.0,
            attr_height: 0.0,
            method_height: 0.0,
        };
        let empty_svg = render_class_card(&empty);
        assert_eq!(empty_svg.matches("<line ").count(), 0);
    }

    #[test]
    fn cardinality_renders_backing_halo_and_clears_namespace_bottom_border() {
        // Case 8 pattern: class inside `Render` namespace whose bottom border is at y = 708.
        // Relationship exits downward from y = 692 (`endpoint.y + 16 = 708` right on the border!).
        let render_ns = PositionedGroup {
            id: "Render".to_string(),
            label: "Render".to_string(),
            x: 100.0,
            y: 580.0,
            width: 240.0,
            height: 128.0, // bottom border = 708.0
            children: Vec::new(),
        };
        let diagram = PositionedClassDiagram {
            width: 440.0,
            height: 820.0,
            classes: vec![
                PositionedClassNode {
                    id: "SvgRenderer".to_string(),
                    label: "SvgRenderer".to_string(),
                    annotation: None,
                    attributes: Vec::new(),
                    methods: Vec::new(),
                    x: 150.0,
                    y: 632.0,
                    width: 140.0,
                    height: 60.0, // bottom = 692.0
                    header_height: 34.0,
                    attr_height: 13.0,
                    method_height: 13.0,
                },
                PositionedClassNode {
                    id: "Theme".to_string(),
                    label: "Theme".to_string(),
                    annotation: None,
                    attributes: Vec::new(),
                    methods: Vec::new(),
                    x: 150.0,
                    y: 760.0,
                    width: 140.0,
                    height: 44.0,
                    header_height: 34.0,
                    attr_height: 5.0,
                    method_height: 5.0,
                },
            ],
            relationships: vec![PositionedClassRelationship {
                from: "SvgRenderer".to_string(),
                to: "Theme".to_string(),
                rel_type: RelationshipType::Composition,
                marker_at: MarkerEnd::To,
                label: None,
                from_cardinality: Some("1".to_string()),
                to_cardinality: Some("0..1".to_string()),
                points: vec![Point::new(220.0, 692.0), Point::new(220.0, 760.0)],
                label_position: None,
            }],
            namespaces: vec![render_ns.clone()],
        };

        // 1. Verify cardinality_offset places `"1"` tightly beside SvgRenderer's UML diamond
        //    strictly inside `[692, 708]` (1.5px clear of BOTH SvgRenderer and Render.bottom,
        //    strictly outside the diamond, aligned near the edge line, and clear of `'uses'` pill).
        let uses_pill = BBox {
            x1: 200.0,
            y1: 720.0,
            x2: 240.0,
            y2: 741.0,
        };
        let from_metrics = measure_multiline_text("1", FONT_SIZE_EDGE, 500);
        let off_from = cardinality_offset(
            Point::new(220.0, 692.0),
            Point::new(220.0, 760.0),
            true,
            &from_metrics,
            std::slice::from_ref(&render_ns),
            Some(uses_pill),
        );
        let card_x = 220.0 + off_from.x;
        let card_y = 692.0 + off_from.y;
        let (card_hw, card_hh) = cardinality_box_half_extents(&from_metrics);
        assert!(
            card_y - card_hh >= 692.0 + 1.5 - 1e-6,
            "Cardinality '1' must clear SvgRenderer bottom y=692 by >= 1.5px, got top={}",
            card_y - card_hh
        );
        assert!(
            card_y + card_hh <= 708.0 - 1.5 + 1e-6,
            "Cardinality '1' must clear Render bottom border y=708 by >= 1.5px, got bottom={}",
            card_y + card_hh
        );
        assert!(
            off_from.x.abs() <= 16.0 && card_x + card_hw <= 220.0 - 6.0 - 3.5,
            "Cardinality '1' should stay tightly aligned beside the diamond without drifting far laterally: x={card_x}, hw={card_hw}"
        );
        let card_box = BBox {
            x1: card_x - card_hw,
            y1: card_y - card_hh,
            x2: card_x + card_hw,
            y2: card_y + card_hh,
        };
        assert!(
            !card_box.intersects(uses_pill),
            "Cardinality '1' must not overlap 'uses' pill: card=({card_x},{card_y})"
        );

        // 2. Verify marker-bearing endpoint (`to_cardinality = "0..1"`) clears marker by >= 24px.
        let to_metrics = measure_multiline_text("0..1", FONT_SIZE_EDGE, 500);
        let off_to = cardinality_offset(
            Point::new(220.0, 760.0),
            Point::new(220.0, 692.0),
            true,
            &to_metrics,
            std::slice::from_ref(&render_ns),
            None,
        );
        assert!(
            off_to.y.abs() >= 24.0,
            "Marker-side cardinality must sit >= 24px along edge, got dy={}",
            off_to.y
        );

        // 3. Verify SVG emits `<rect class="class-card-bg" ...>` behind both cardinalities!
        let svg = render_class_svg(&diagram, "mmd-cardbg", &RenderOptions::default());
        assert_eq!(
            svg.matches(r#"class="class-card-bg""#).count(),
            2,
            "Expected 2 opaque cardinality backing rects in SVG"
        );
        assert!(svg.contains(r#"fill="var(--bg)" fill-opacity="0.92""#));
    }
}
