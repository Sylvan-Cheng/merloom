use std::collections::BTreeSet;

use crate::layout::routing::clip::{
    asymmetric_indent, cylinder_ry, hexagon_inset, trapezoid_inset,
};
use crate::text_metrics::{
    FONT_SIZE_EDGE, FONT_SIZE_GROUP, FONT_SIZE_NODE, FONT_WEIGHT_EDGE, FONT_WEIGHT_GROUP,
    FONT_WEIGHT_NODE, GROUP_HEADER_HEIGHT, escape_xml, measure_multiline_text,
};
use crate::theme::{build_style_block, format_num, svg_open_tag_with_vars};
use crate::types::{
    CurveStyle, EdgeStyle, NodeShape, PositionedEdge, PositionedGraph, PositionedGroup,
    PositionedNode, RenderOptions,
};

use super::{
    CORNER_RADIUS, STROKE_BOX, STROKE_DIVIDER, STROKE_EDGE, STROKE_EDGE_THICK, has_code_markup,
    marker_color_suffix, polyline_midpoint, polyline_to_path, push_non_empty,
    render_multiline_text, render_pill_label, resolve_css_prop, rounded_top_rect_path,
};

/// Render a positioned flowchart or state diagram as a standalone, zero-leak scoped SVG.
pub fn render_flowchart_svg(
    graph: &PositionedGraph,
    scope_id: &str,
    options: &RenderOptions,
) -> String {
    let colors = options.colors();
    let has_mono = graph_has_code_markup(graph);

    let mut parts: Vec<String> =
        Vec::with_capacity(8 + graph.groups.len() + graph.edges.len() * 2 + graph.nodes.len());

    parts.push(svg_open_tag_with_vars(
        scope_id,
        graph.width,
        graph.height,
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
            has_mono,
            options.style_mode(),
            options.embed_font_imports(),
        ),
    );

    // Scoped marker definitions (default + any custom edge stroke colors, plus thick arrowheads).
    let mut custom_strokes = BTreeSet::new();
    let mut has_thick_default = false;
    let mut custom_thick_strokes = BTreeSet::new();
    for edge in &graph.edges {
        let is_thick_arrow =
            edge.style == EdgeStyle::Thick && (edge.has_arrow_start || edge.has_arrow_end);
        if let Some(stroke) = resolve_css_prop(edge.inline_style.as_ref(), "stroke") {
            if is_thick_arrow {
                custom_thick_strokes.insert(stroke.clone());
            }
            custom_strokes.insert(stroke);
        } else if is_thick_arrow {
            has_thick_default = true;
        }
    }

    parts.push("<defs>".to_string());
    parts.push(arrow_marker_defs(scope_id, None, "var(--_arrow)"));
    if has_thick_default {
        parts.push(thick_arrow_marker_defs(scope_id, None, "var(--_arrow)"));
    }
    for stroke in &custom_strokes {
        let suffix = marker_color_suffix(stroke);
        parts.push(arrow_marker_defs(scope_id, Some(&suffix), stroke));
        if custom_thick_strokes.contains(stroke) {
            parts.push(thick_arrow_marker_defs(scope_id, Some(&suffix), stroke));
        }
    }
    parts.push("</defs>".to_string());

    // 1. Nested subgraph containers (backmost layer)
    for group in &graph.groups {
        parts.push(render_group(group, 0));
    }

    // 2. Edges (orthogonal/curved paths behind nodes)
    let curve = options.curve_style();
    for edge in &graph.edges {
        push_non_empty(&mut parts, render_edge(edge, scope_id, curve));
    }

    // 3. Edge labels (pill backgrounds above edges)
    for edge in &graph.edges {
        if let Some(label) = edge.label.as_deref()
            && !label.is_empty()
            && !edge.points.is_empty()
        {
            parts.push(render_edge_label(edge, label));
        }
    }

    // 4. Nodes (all 14 shapes + centered labels)
    for node in &graph.nodes {
        parts.push(render_node(node));
    }

    parts.push("</svg>".to_string());
    parts.join("\n")
}

fn graph_has_code_markup(graph: &PositionedGraph) -> bool {
    fn group_has_code(group: &PositionedGroup) -> bool {
        has_code_markup(&group.label) || group.children.iter().any(group_has_code)
    }
    graph.nodes.iter().any(|n| has_code_markup(&n.label))
        || graph
            .edges
            .iter()
            .any(|e| e.label.as_deref().is_some_and(has_code_markup))
        || graph.groups.iter().any(group_has_code)
}

fn arrow_marker_defs(scope_id: &str, color_suffix: Option<&str>, color: &str) -> String {
    let escaped_color = escape_xml(color);
    let suffix = match color_suffix {
        Some(s) => format!("-{s}"),
        None => String::new(),
    };
    let end_id = format!("{scope_id}-arrow{suffix}");
    let start_id = format!("{scope_id}-arrow-start{suffix}");
    let poly = format!(
        "<polygon points=\"0 0.5, 8.5 3.5, 0 6.5\" fill=\"{escaped_color}\" stroke=\"{escaped_color}\" stroke-width=\"0.6\" stroke-linejoin=\"round\" />"
    );
    format!(
        "  <marker id=\"{end_id}\" markerWidth=\"9\" markerHeight=\"7\" refX=\"8\" refY=\"3.5\" orient=\"auto\" markerUnits=\"userSpaceOnUse\">\n    {poly}\n  </marker>\n  <marker id=\"{start_id}\" markerWidth=\"9\" markerHeight=\"7\" refX=\"8\" refY=\"3.5\" orient=\"auto-start-reverse\" markerUnits=\"userSpaceOnUse\">\n    {poly}\n  </marker>"
    )
}

fn thick_arrow_marker_defs(scope_id: &str, color_suffix: Option<&str>, color: &str) -> String {
    let escaped_color = escape_xml(color);
    let suffix = match color_suffix {
        Some(s) => format!("-{s}"),
        None => String::new(),
    };
    let end_id = format!("{scope_id}-arrow-thick{suffix}");
    let start_id = format!("{scope_id}-arrow-thick-start{suffix}");
    let poly = format!(
        "<polygon points=\"0.5 0.8, 9.8 4, 0.5 7.2\" fill=\"{escaped_color}\" stroke=\"{escaped_color}\" stroke-width=\"0.6\" stroke-linejoin=\"round\" />"
    );
    format!(
        "  <marker id=\"{end_id}\" markerWidth=\"10.5\" markerHeight=\"8\" refX=\"9.5\" refY=\"4\" orient=\"auto\" markerUnits=\"userSpaceOnUse\">\n    {poly}\n  </marker>\n  <marker id=\"{start_id}\" markerWidth=\"10.5\" markerHeight=\"8\" refX=\"9.5\" refY=\"4\" orient=\"auto-start-reverse\" markerUnits=\"userSpaceOnUse\">\n    {poly}\n  </marker>"
    )
}

fn render_group(group: &PositionedGroup, depth: usize) -> String {
    let x = format_num(group.x);
    let y = format_num(group.y);
    let w = format_num(group.width);
    let h = format_num(group.height);
    let sw = format_num(STROKE_BOX);
    let group_fill = match depth {
        0 => "var(--_group-fill)",
        1 => "color-mix(in srgb, var(--fg) 2.2%, var(--bg))",
        _ => "color-mix(in srgb, var(--fg) 4.4%, var(--bg))",
    };

    let mut parts = Vec::with_capacity(6 + group.children.len());
    parts.push(format!(
        "<g class=\"subgraph\" data-id=\"{}\" data-label=\"{}\">",
        escape_xml(&group.id),
        escape_xml(&group.label),
    ));

    // Subtle group container fill with architectural depth tinting for nested subgraphs
    parts.push(format!(
        "  <rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" rx=\"6\" ry=\"6\" fill=\"{group_fill}\" stroke=\"none\" />"
    ));

    // Header band with rounded top corners when group has a label
    if !group.label.is_empty() {
        let metrics = measure_multiline_text(&group.label, FONT_SIZE_GROUP, FONT_WEIGHT_GROUP);
        let header_h = GROUP_HEADER_HEIGHT
            .max(metrics.height + 10.0)
            .min(group.height);
        let hdr_path = rounded_top_rect_path(group.x, group.y, group.width, header_h, 6.0);
        parts.push(format!(
            "  <path d=\"{hdr_path}\" fill=\"var(--_group-hdr)\" stroke=\"none\" />"
        ));
        let div_y = format_num(group.y + header_h);
        let x2 = format_num(group.x + group.width);
        parts.push(format!(
            "  <line x1=\"{x}\" y1=\"{div_y}\" x2=\"{x2}\" y2=\"{div_y}\" stroke=\"var(--_inner-stroke)\" stroke-width=\"{}\" />",
            format_num(STROKE_DIVIDER),
        ));
        let title_attrs = format!(
            "text-anchor=\"start\" font-size=\"{}\" font-weight=\"{FONT_WEIGHT_GROUP}\" fill=\"var(--_text-sec)\"",
            format_num(FONT_SIZE_GROUP),
        );
        parts.push(format!(
            "  {}",
            render_multiline_text(
                &group.label,
                group.x + 12.0,
                group.y + header_h * 0.5,
                FONT_SIZE_GROUP,
                &title_attrs,
            )
        ));
    }

    // Crisp outer border on top of header band
    parts.push(format!(
        "  <rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" rx=\"6\" ry=\"6\" fill=\"none\" stroke=\"var(--_node-stroke)\" stroke-width=\"{sw}\" />"
    ));

    // Nested child subgraphs
    for child in &group.children {
        parts.push(render_group(child, depth + 1));
    }

    parts.push("</g>".to_string());
    parts.join("\n")
}

fn edge_style_str(style: EdgeStyle) -> &'static str {
    match style {
        EdgeStyle::Solid => "solid",
        EdgeStyle::Dotted => "dotted",
        EdgeStyle::Thick => "thick",
    }
}

fn render_edge(edge: &PositionedEdge, scope_id: &str, curve: CurveStyle) -> String {
    if edge.points.len() < 2 {
        return String::new();
    }

    let path_d = polyline_to_path(&edge.points, curve, CORNER_RADIUS);
    let custom_stroke = resolve_css_prop(edge.inline_style.as_ref(), "stroke");
    let stroke_color = custom_stroke.as_deref().unwrap_or("var(--_line)");
    let base_sw = match edge.style {
        EdgeStyle::Thick => STROKE_EDGE_THICK,
        EdgeStyle::Solid | EdgeStyle::Dotted => STROKE_EDGE,
    };
    let stroke_width = resolve_css_prop(edge.inline_style.as_ref(), "stroke-width")
        .unwrap_or_else(|| format_num(base_sw));
    let dash_attr = match resolve_css_prop(edge.inline_style.as_ref(), "stroke-dasharray") {
        Some(custom_dash) => format!(" stroke-dasharray=\"{}\"", escape_xml(&custom_dash)),
        None if edge.style == EdgeStyle::Dotted => " stroke-dasharray=\"4 4\"".to_string(),
        None => String::new(),
    };

    let color_suffix = custom_stroke
        .as_deref()
        .map(|s| format!("-{}", marker_color_suffix(s)))
        .unwrap_or_default();

    let is_thick = edge.style == EdgeStyle::Thick;
    let thick_tag = if is_thick { "-thick" } else { "" };
    let mut markers = String::new();
    if edge.has_arrow_start {
        markers.push_str(&format!(
            " marker-start=\"url(#{scope_id}-arrow{thick_tag}-start{color_suffix})\""
        ));
    }
    if edge.has_arrow_end {
        markers.push_str(&format!(
            " marker-end=\"url(#{scope_id}-arrow{thick_tag}{color_suffix})\""
        ));
    }

    let linecap = if is_thick && (edge.has_arrow_start || edge.has_arrow_end) {
        "butt"
    } else {
        "round"
    };

    let label_attr = match edge.label.as_deref() {
        Some(l) if !l.is_empty() => format!(" data-label=\"{}\"", escape_xml(l)),
        _ => String::new(),
    };

    format!(
        "<path class=\"edge\" data-from=\"{}\" data-to=\"{}\" data-style=\"{}\" data-arrow-start=\"{}\" data-arrow-end=\"{}\"{label_attr} d=\"{path_d}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{}\" stroke-linecap=\"{linecap}\" stroke-linejoin=\"round\"{dash_attr}{markers} />",
        escape_xml(&edge.source),
        escape_xml(&edge.target),
        edge_style_str(edge.style),
        edge.has_arrow_start,
        edge.has_arrow_end,
        escape_xml(stroke_color),
        escape_xml(&stroke_width),
    )
}

fn render_edge_label(edge: &PositionedEdge, label: &str) -> String {
    let pos = edge
        .label_position
        .unwrap_or_else(|| polyline_midpoint(&edge.points));
    let pill = render_pill_label(
        label,
        pos.x,
        pos.y,
        FONT_SIZE_EDGE,
        FONT_WEIGHT_EDGE,
        "var(--_text-sec)",
    );
    let indented = pill.replace('\n', "\n  ");
    format!(
        "<g class=\"edge-label\" data-from=\"{}\" data-to=\"{}\" data-label=\"{}\">\n  {indented}\n</g>",
        escape_xml(&edge.source),
        escape_xml(&edge.target),
        escape_xml(label),
    )
}

fn node_shape_str(shape: NodeShape) -> &'static str {
    match shape {
        NodeShape::Rectangle => "rectangle",
        NodeShape::Rounded => "rounded",
        NodeShape::Diamond => "diamond",
        NodeShape::Stadium => "stadium",
        NodeShape::Circle => "circle",
        NodeShape::Subroutine => "subroutine",
        NodeShape::Doublecircle => "doublecircle",
        NodeShape::Hexagon => "hexagon",
        NodeShape::Cylinder => "cylinder",
        NodeShape::Asymmetric => "asymmetric",
        NodeShape::Trapezoid => "trapezoid",
        NodeShape::TrapezoidAlt => "trapezoid-alt",
        NodeShape::StateStart => "state-start",
        NodeShape::StateEnd => "state-end",
    }
}

fn render_node(node: &PositionedNode) -> String {
    let shape_svg = render_node_shape(node);
    let label_svg = render_node_label(node);

    let mut parts = Vec::with_capacity(4);
    parts.push(format!(
        "<g class=\"node\" data-id=\"{}\" data-label=\"{}\" data-shape=\"{}\">",
        escape_xml(&node.id),
        escape_xml(&node.label),
        node_shape_str(node.shape),
    ));
    parts.push(format!("  {}", shape_svg.replace('\n', "\n  ")));
    if !label_svg.is_empty() {
        parts.push(format!("  {label_svg}"));
    }
    parts.push("</g>".to_string());
    parts.join("\n")
}

fn render_node_shape(node: &PositionedNode) -> String {
    let style = node.inline_style.as_ref();
    let fill = escape_xml(
        &resolve_css_prop(style, "fill").unwrap_or_else(|| "var(--_node-fill)".to_string()),
    );
    let stroke = escape_xml(
        &resolve_css_prop(style, "stroke").unwrap_or_else(|| "var(--_node-stroke)".to_string()),
    );
    let sw = escape_xml(
        &resolve_css_prop(style, "stroke-width").unwrap_or_else(|| format_num(STROKE_BOX)),
    );
    let dash = resolve_css_prop(style, "stroke-dasharray")
        .map(|d| format!(" stroke-dasharray=\"{}\"", escape_xml(&d)))
        .unwrap_or_default();

    let (x, y, w, h) = (node.x, node.y, node.width, node.height);
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;

    match node.shape {
        NodeShape::Rectangle => format!(
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"4\" ry=\"4\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"{sw}\"{dash} />",
            format_num(x),
            format_num(y),
            format_num(w),
            format_num(h),
        ),
        NodeShape::Rounded => format!(
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"10\" ry=\"10\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"{sw}\"{dash} />",
            format_num(x),
            format_num(y),
            format_num(w),
            format_num(h),
        ),
        NodeShape::Stadium => {
            let r = format_num(h * 0.5);
            format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{r}\" ry=\"{r}\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"{sw}\"{dash} />",
                format_num(x),
                format_num(y),
                format_num(w),
                format_num(h),
            )
        }
        NodeShape::Diamond => {
            let pts = format!(
                "{},{} {},{} {},{} {},{}",
                format_num(cx),
                format_num(y),
                format_num(x + w),
                format_num(cy),
                format_num(cx),
                format_num(y + h),
                format_num(x),
                format_num(cy),
            );
            format!(
                "<polygon points=\"{pts}\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"{sw}\" stroke-linejoin=\"round\"{dash} />"
            )
        }
        NodeShape::Circle => {
            let r = w.min(h) * 0.5;
            format!(
                "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"{sw}\"{dash} />",
                format_num(cx),
                format_num(cy),
                format_num(r),
            )
        }
        NodeShape::Doublecircle => {
            let outer_r = w.min(h) * 0.5;
            let inner_r = (outer_r - 4.5).max(2.0);
            format!(
                "<circle cx=\"{fcx}\" cy=\"{fcy}\" r=\"{}\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"{sw}\"{dash} />\n<circle cx=\"{fcx}\" cy=\"{fcy}\" r=\"{}\" fill=\"none\" stroke=\"{stroke}\" stroke-width=\"{sw}\"{dash} />",
                format_num(outer_r),
                format_num(inner_r),
                fcx = format_num(cx),
                fcy = format_num(cy),
            )
        }
        NodeShape::Subroutine => {
            let inset = 8.0_f64.min(w * 0.2);
            let y1 = format_num(y);
            let y2 = format_num(y + h);
            let lx = format_num(x + inset);
            let rx = format_num(x + w - inset);
            format!(
                "<rect x=\"{}\" y=\"{y1}\" width=\"{}\" height=\"{}\" rx=\"4\" ry=\"4\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"{sw}\"{dash} />\n<line x1=\"{lx}\" y1=\"{y1}\" x2=\"{lx}\" y2=\"{y2}\" stroke=\"{stroke}\" stroke-width=\"{sw}\" />\n<line x1=\"{rx}\" y1=\"{y1}\" x2=\"{rx}\" y2=\"{y2}\" stroke=\"{stroke}\" stroke-width=\"{sw}\" />",
                format_num(x),
                format_num(w),
                format_num(h),
            )
        }
        NodeShape::Hexagon => {
            let inset = hexagon_inset(w, h);
            let pts = format!(
                "{},{} {},{} {},{} {},{} {},{} {},{}",
                format_num(x + inset),
                format_num(y),
                format_num(x + w - inset),
                format_num(y),
                format_num(x + w),
                format_num(cy),
                format_num(x + w - inset),
                format_num(y + h),
                format_num(x + inset),
                format_num(y + h),
                format_num(x),
                format_num(cy),
            );
            format!(
                "<polygon points=\"{pts}\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"{sw}\" stroke-linejoin=\"round\"{dash} />"
            )
        }
        NodeShape::Cylinder => {
            let ry = cylinder_ry(h);
            let rx = w * 0.5;
            let top_cy = y + ry;
            let bot_cy = y + h - ry;
            let fx = format_num(x);
            let fx2 = format_num(x + w);
            let ftop = format_num(top_cy);
            let fbot = format_num(bot_cy);
            let frx = format_num(rx);
            let fry = format_num(ry);

            // Single non-overlapping cylinder silhouette + front rim arc of top ellipse cap.
            let body_d = format!(
                "M{fx},{ftop} A{frx},{fry} 0 0 1 {fx2},{ftop} L{fx2},{fbot} A{frx},{fry} 0 0 1 {fx},{fbot} Z"
            );
            let rim_d = format!("M{fx},{ftop} A{frx},{fry} 0 0 0 {fx2},{ftop}");
            format!(
                "<path d=\"{body_d}\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"{sw}\"{dash} />\n<path d=\"{rim_d}\" fill=\"none\" stroke=\"{stroke}\" stroke-width=\"{sw}\"{dash} />"
            )
        }
        NodeShape::Asymmetric => {
            let indent = asymmetric_indent(w);
            let pts = format!(
                "{},{} {},{} {},{} {},{} {},{}",
                format_num(x),
                format_num(y),
                format_num(x + w),
                format_num(y),
                format_num(x + w),
                format_num(y + h),
                format_num(x),
                format_num(y + h),
                format_num(x + indent),
                format_num(cy),
            );
            format!(
                "<polygon points=\"{pts}\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"{sw}\" stroke-linejoin=\"round\"{dash} />"
            )
        }
        NodeShape::Trapezoid => {
            let inset = trapezoid_inset(w);
            let pts = format!(
                "{},{} {},{} {},{} {},{}",
                format_num(x + inset),
                format_num(y),
                format_num(x + w - inset),
                format_num(y),
                format_num(x + w),
                format_num(y + h),
                format_num(x),
                format_num(y + h),
            );
            format!(
                "<polygon points=\"{pts}\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"{sw}\" stroke-linejoin=\"round\"{dash} />"
            )
        }
        NodeShape::TrapezoidAlt => {
            let inset = trapezoid_inset(w);
            let pts = format!(
                "{},{} {},{} {},{} {},{}",
                format_num(x),
                format_num(y),
                format_num(x + w),
                format_num(y),
                format_num(x + w - inset),
                format_num(y + h),
                format_num(x + inset),
                format_num(y + h),
            );
            format!(
                "<polygon points=\"{pts}\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"{sw}\" stroke-linejoin=\"round\"{dash} />"
            )
        }
        NodeShape::StateStart => {
            let state_fill = escape_xml(
                &resolve_css_prop(style, "fill").unwrap_or_else(|| "var(--_text)".to_string()),
            );
            let r = (w.min(h) * 0.5).max(4.0);
            format!(
                "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{state_fill}\" stroke=\"none\" />",
                format_num(cx),
                format_num(cy),
                format_num(r),
            )
        }
        NodeShape::StateEnd => {
            let state_fill = escape_xml(
                &resolve_css_prop(style, "fill").unwrap_or_else(|| "var(--_text)".to_string()),
            );
            let state_stroke = escape_xml(
                &resolve_css_prop(style, "stroke").unwrap_or_else(|| "var(--_text)".to_string()),
            );
            let outer_r = (w.min(h) * 0.5 - STROKE_BOX * 0.5).max(5.0);
            let inner_r = (outer_r - 3.5).max(2.5);
            format!(
                "<circle cx=\"{fcx}\" cy=\"{fcy}\" r=\"{}\" fill=\"none\" stroke=\"{state_stroke}\" stroke-width=\"1.5\" />\n<circle cx=\"{fcx}\" cy=\"{fcy}\" r=\"{}\" fill=\"{state_fill}\" stroke=\"none\" />",
                format_num(outer_r),
                format_num(inner_r),
                fcx = format_num(cx),
                fcy = format_num(cy),
            )
        }
    }
}

fn render_node_label(node: &PositionedNode) -> String {
    if matches!(node.shape, NodeShape::StateStart | NodeShape::StateEnd)
        && (node.label.is_empty() || node.label == "[*]")
    {
        return String::new();
    }
    if node.label.is_empty() {
        return String::new();
    }

    let mut cx = node.x + node.width * 0.5;
    let mut cy = node.y + node.height * 0.5;

    // Optical adjustments for cylinder cap and asymmetric left notch
    if node.shape == NodeShape::Cylinder {
        let ry = cylinder_ry(node.height);
        cy = node.y + ry + (node.height - ry) * 0.5;
    } else if node.shape == NodeShape::Asymmetric {
        let indent = asymmetric_indent(node.width);
        cx += indent * 0.35;
    }

    let text_color = escape_xml(
        &resolve_css_prop(node.inline_style.as_ref(), "color")
            .unwrap_or_else(|| "var(--_text)".to_string()),
    );
    let attrs = format!(
        "text-anchor=\"middle\" font-size=\"{}\" font-weight=\"{FONT_WEIGHT_NODE}\" fill=\"{text_color}\"",
        format_num(FONT_SIZE_NODE),
    );
    render_multiline_text(&node.label, cx, cy, FONT_SIZE_NODE, &attrs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Point, StyleMode};
    use std::collections::BTreeMap;

    fn sample_all_shapes_graph() -> PositionedGraph {
        let shapes = [
            NodeShape::Rectangle,
            NodeShape::Rounded,
            NodeShape::Stadium,
            NodeShape::Diamond,
            NodeShape::Circle,
            NodeShape::Doublecircle,
            NodeShape::Subroutine,
            NodeShape::Hexagon,
            NodeShape::Cylinder,
            NodeShape::Asymmetric,
            NodeShape::Trapezoid,
            NodeShape::TrapezoidAlt,
            NodeShape::StateStart,
            NodeShape::StateEnd,
        ];
        let mut nodes = Vec::new();
        for (i, &shape) in shapes.iter().enumerate() {
            let mut style = BTreeMap::new();
            if i == 0 {
                style.insert("fill".to_string(), "var(--diagram-success)".to_string());
                style.insert("color".to_string(), "var(--diagram-bg)".to_string());
                style.insert("stroke".to_string(), "var(--diagram-border)".to_string());
                style.insert("stroke-width".to_string(), "2px".to_string());
                style.insert("stroke-dasharray".to_string(), "5 3".to_string());
            }
            nodes.push(PositionedNode {
                id: format!("n{i}"),
                label: if matches!(shape, NodeShape::StateStart | NodeShape::StateEnd) {
                    String::new()
                } else {
                    format!("Shape <{i}> & \"ok\"\nLine 2")
                },
                shape,
                x: (i as f64) * 120.0 + 20.0,
                y: 60.0,
                width: if matches!(shape, NodeShape::StateStart | NodeShape::StateEnd) {
                    18.0
                } else {
                    90.0
                },
                height: if matches!(shape, NodeShape::StateStart | NodeShape::StateEnd) {
                    18.0
                } else {
                    44.0
                },
                inline_style: if style.is_empty() { None } else { Some(style) },
            });
        }

        let mut custom_edge_style = BTreeMap::new();
        custom_edge_style.insert("stroke".to_string(), "var(--diagram-success)".to_string());

        PositionedGraph {
            width: 1800.0,
            height: 240.0,
            nodes,
            edges: vec![
                PositionedEdge {
                    source: "n0".to_string(),
                    target: "n1".to_string(),
                    label: Some("Yes <1> & '2'".to_string()),
                    style: EdgeStyle::Solid,
                    has_arrow_start: false,
                    has_arrow_end: true,
                    points: vec![
                        Point::new(110.0, 82.0),
                        Point::new(125.0, 82.0),
                        Point::new(125.0, 100.0),
                        Point::new(140.0, 100.0),
                    ],
                    label_position: Some(Point::new(125.0, 90.0)),
                    inline_style: Some(custom_edge_style),
                },
                PositionedEdge {
                    source: "n1".to_string(),
                    target: "n2".to_string(),
                    label: None,
                    style: EdgeStyle::Dotted,
                    has_arrow_start: true,
                    has_arrow_end: true,
                    points: vec![Point::new(230.0, 82.0), Point::new(260.0, 82.0)],
                    label_position: None,
                    inline_style: None,
                },
                PositionedEdge {
                    source: "n2".to_string(),
                    target: "n3".to_string(),
                    label: None,
                    style: EdgeStyle::Thick,
                    has_arrow_start: false,
                    has_arrow_end: true,
                    points: vec![Point::new(350.0, 82.0), Point::new(380.0, 82.0)],
                    label_position: None,
                    inline_style: None,
                },
            ],
            groups: vec![PositionedGroup {
                id: "sg1".to_string(),
                label: "Outer Group".to_string(),
                x: 10.0,
                y: 10.0,
                width: 300.0,
                height: 150.0,
                children: vec![PositionedGroup {
                    id: "sg2".to_string(),
                    label: "Inner".to_string(),
                    x: 16.0,
                    y: 44.0,
                    width: 240.0,
                    height: 100.0,
                    children: Vec::new(),
                }],
            }],
        }
    }

    #[test]
    fn renders_all_14_shapes_css_vars_scoped_markers_and_escaping() {
        let graph = sample_all_shapes_graph();
        let opts = RenderOptions::default();
        let svg = render_flowchart_svg(&graph, "mmd-flow01", &opts);

        assert!(svg.starts_with("<svg "));
        assert!(svg.ends_with("</svg>"));
        assert!(svg.contains(".mmd-flow01 {"));
        assert!(!svg.contains("\n  svg {"));
        assert!(!svg.contains("fonts.googleapis.com"));

        // Scoped marker IDs (default + custom stroke color)
        assert!(svg.contains(r#"id="mmd-flow01-arrow""#));
        assert!(svg.contains(r#"id="mmd-flow01-arrow-start""#));
        assert!(
            svg.contains(r#"marker-end="url(#mmd-flow01-arrow""#)
                || svg.contains("url(#mmd-flow01-arrow-")
        );
        assert!(svg.contains(r#"marker-start="url(#mmd-flow01-arrow-start)""#));

        // CSS variable preservation
        assert!(svg.contains(r#"fill="var(--diagram-success)""#));
        assert!(svg.contains(r#"fill="var(--diagram-bg)""#));
        assert!(svg.contains(r#"stroke="var(--diagram-border)""#));
        assert!(svg.contains(r#"stroke-dasharray="5 3""#));

        // XML escaping
        assert!(svg.contains("Shape &lt;0&gt; &amp; &quot;ok&quot;"));
        assert!(svg.contains("Yes &lt;1&gt; &amp; &#39;2&#39;"));

        // All 14 shapes present
        for shape in [
            "rectangle",
            "rounded",
            "stadium",
            "diamond",
            "circle",
            "doublecircle",
            "subroutine",
            "hexagon",
            "cylinder",
            "asymmetric",
            "trapezoid",
            "trapezoid-alt",
            "state-start",
            "state-end",
        ] {
            assert!(
                svg.contains(&format!(r#"data-shape="{shape}""#)),
                "missing shape {shape}"
            );
        }

        // Rounded corners on orthogonal edge and stroke widths
        assert!(svg.contains(" Q125,82 "));
        assert!(svg.contains(r#"stroke-dasharray="4 4""#));
        assert!(svg.contains(r#"stroke-width="2.25""#));
    }

    #[test]
    fn style_mode_external_and_opt_in_fonts() {
        let graph = sample_all_shapes_graph();

        let ext = RenderOptions {
            style_mode: Some(StyleMode::External),
            ..Default::default()
        };
        let svg_ext = render_flowchart_svg(&graph, "mmd-ext01", &ext);
        assert!(!svg_ext.contains("<style>"));

        let fonts = RenderOptions {
            embed_font_imports: Some(true),
            ..Default::default()
        };
        let svg_fonts = render_flowchart_svg(&graph, "mmd-fnt01", &fonts);
        assert!(svg_fonts.contains("fonts.googleapis.com"));

        // Distinct scope IDs produce completely disjoint marker IDs and CSS scopes.
        let svg_a = render_flowchart_svg(&graph, "mmd-aaaa1111", &RenderOptions::default());
        let svg_b = render_flowchart_svg(&graph, "mmd-bbbb2222", &RenderOptions::default());
        assert!(svg_a.contains(r#"id="mmd-aaaa1111-arrow""#));
        assert!(!svg_a.contains("mmd-bbbb2222"));
        assert!(svg_b.contains(r#"id="mmd-bbbb2222-arrow""#));
        assert!(!svg_b.contains("mmd-aaaa1111"));

        // Transparent mode, aria-label, and inline <code> enabling .mono CSS.
        let code_graph = PositionedGraph {
            width: 200.0,
            height: 100.0,
            nodes: vec![PositionedNode {
                id: "c1".to_string(),
                label: "Run <code>cargo test</code>".to_string(),
                shape: NodeShape::Rounded,
                x: 20.0,
                y: 20.0,
                width: 160.0,
                height: 44.0,
                inline_style: None,
            }],
            edges: Vec::new(),
            groups: Vec::new(),
        };
        let opts = RenderOptions {
            transparent: Some(true),
            aria_label: Some("Build & Test".to_string()),
            ..Default::default()
        };
        let svg_code = render_flowchart_svg(&code_graph, "mmd-code01", &opts);
        assert!(svg_code.contains(r#"role="img" aria-label="Build &amp; Test""#));
        assert!(!svg_code.contains("background:var(--bg)"));
        assert!(svg_code.contains(".mmd-code01 .mono {"));
        assert!(svg_code.contains(r#"<tspan class="mono">cargo test</tspan>"#));
    }

    #[test]
    fn state_start_and_end_radii_sync_with_routing_boundaries() {
        let start = PositionedNode {
            id: "_start".to_string(),
            label: String::new(),
            shape: NodeShape::StateStart,
            x: 10.0,
            y: 10.0,
            width: 18.0,
            height: 18.0,
            inline_style: None,
        };
        let end = PositionedNode {
            id: "_end".to_string(),
            label: String::new(),
            shape: NodeShape::StateEnd,
            x: 10.0,
            y: 60.0,
            width: 22.0,
            height: 22.0,
            inline_style: None,
        };
        let start_svg = render_node_shape(&start);
        let end_svg = render_node_shape(&end);
        assert!(
            start_svg.contains(r#"r="9""#),
            "expected exact 9px radius for 18x18 StateStart: {start_svg}"
        );
        assert!(
            end_svg.contains(r#"r="10.38""#),
            "expected exact 10.38px outer radius for 22x22 StateEnd: {end_svg}"
        );
    }

    #[test]
    fn asymmetric_shape_renders_inward_swallowtail_flag_and_shifted_label() {
        let node = PositionedNode {
            id: "flag".to_string(),
            label: "Signal".to_string(),
            shape: NodeShape::Asymmetric,
            x: 20.0,
            y: 40.0,
            width: 100.0,
            height: 40.0,
            inline_style: None,
        };
        let shape_svg = render_node_shape(&node);
        // indent = min(12, 100 * 0.25) = 12; cy = 60
        // Vertices: (20,40), (120,40), (120,80), (20,80), (32,60)
        assert!(
            shape_svg.contains(r#"points="20,40 120,40 120,80 20,80 32,60""#),
            "expected inward swallowtail flag polygon: {shape_svg}"
        );

        let label_svg = render_node_label(&node);
        // cx = 20 + 50 + 12 * 0.35 = 74.2
        assert!(
            label_svg.contains(r#"x="74.2""#),
            "expected optically shifted text x=74.2: {label_svg}"
        );
    }

    #[test]
    fn thick_arrows_use_scaled_marker_and_butt_cap_and_nested_subgraphs_tint_by_depth() {
        let mut custom_thick = BTreeMap::new();
        custom_thick.insert("stroke".to_string(), "#e07a5f".to_string());

        let graph = PositionedGraph {
            width: 420.0,
            height: 260.0,
            nodes: vec![
                PositionedNode {
                    id: "a".to_string(),
                    label: "A".to_string(),
                    shape: NodeShape::Rectangle,
                    x: 40.0,
                    y: 90.0,
                    width: 80.0,
                    height: 40.0,
                    inline_style: None,
                },
                PositionedNode {
                    id: "b".to_string(),
                    label: "B".to_string(),
                    shape: NodeShape::Rectangle,
                    x: 240.0,
                    y: 90.0,
                    width: 80.0,
                    height: 40.0,
                    inline_style: None,
                },
            ],
            edges: vec![
                PositionedEdge {
                    source: "a".to_string(),
                    target: "b".to_string(),
                    label: None,
                    style: EdgeStyle::Thick,
                    has_arrow_start: false,
                    has_arrow_end: true,
                    points: vec![Point::new(120.0, 110.0), Point::new(240.0, 110.0)],
                    label_position: None,
                    inline_style: None,
                },
                PositionedEdge {
                    source: "b".to_string(),
                    target: "a".to_string(),
                    label: None,
                    style: EdgeStyle::Thick,
                    has_arrow_start: true,
                    has_arrow_end: true,
                    points: vec![Point::new(240.0, 120.0), Point::new(120.0, 120.0)],
                    label_position: None,
                    inline_style: Some(custom_thick),
                },
                PositionedEdge {
                    source: "a".to_string(),
                    target: "b".to_string(),
                    label: None,
                    style: EdgeStyle::Thick,
                    has_arrow_start: false,
                    has_arrow_end: false,
                    points: vec![Point::new(120.0, 100.0), Point::new(240.0, 100.0)],
                    label_position: None,
                    inline_style: None,
                },
            ],
            groups: vec![PositionedGroup {
                id: "cloud".to_string(),
                label: "Cloud".to_string(),
                x: 10.0,
                y: 10.0,
                width: 400.0,
                height: 240.0,
                children: vec![PositionedGroup {
                    id: "vpc".to_string(),
                    label: "VPC".to_string(),
                    x: 20.0,
                    y: 44.0,
                    width: 380.0,
                    height: 196.0,
                    children: vec![PositionedGroup {
                        id: "pod".to_string(),
                        label: "Worker Pod".to_string(),
                        x: 30.0,
                        y: 78.0,
                        width: 360.0,
                        height: 152.0,
                        children: Vec::new(),
                    }],
                }],
            }],
        };

        let svg = render_flowchart_svg(&graph, "mmd-craft", &RenderOptions::default());

        // Dedicated thick arrow markers (default + custom stroke color)
        assert!(svg.contains(
            r#"<marker id="mmd-craft-arrow-thick" markerWidth="10.5" markerHeight="8" refX="9.5" refY="4" orient="auto" markerUnits="userSpaceOnUse">"#
        ));
        assert!(svg.contains(r#"points="0.5 0.8, 9.8 4, 0.5 7.2""#));
        assert!(svg.contains(r#"marker-end="url(#mmd-craft-arrow-thick)""#));

        let suffix = marker_color_suffix("#e07a5f");
        assert!(svg.contains(&format!(r#"id="mmd-craft-arrow-thick-{suffix}""#)));
        assert!(svg.contains(&format!(r#"id="mmd-craft-arrow-thick-start-{suffix}""#)));
        assert!(svg.contains(&format!(
            r#"marker-start="url(#mmd-craft-arrow-thick-start-{suffix})""#
        )));
        assert!(svg.contains(&format!(
            r#"marker-end="url(#mmd-craft-arrow-thick-{suffix})""#
        )));

        // Thick arrowed edges use stroke-linecap="butt"; arrowless thick edges keep "round".
        assert_eq!(svg.matches(r#"stroke-linecap="butt""#).count(), 2);
        assert_eq!(svg.matches(r#"stroke-linecap="round""#).count(), 1);

        // 3-level nested subgraph depth tinting (depth 0 -> 1 -> 2)
        assert!(svg.contains(r#"fill="var(--_group-fill)""#));
        assert!(svg.contains(r#"fill="color-mix(in srgb, var(--fg) 2.2%, var(--bg))""#));
        assert!(svg.contains(r#"fill="color-mix(in srgb, var(--fg) 4.4%, var(--bg))""#));
    }
}
