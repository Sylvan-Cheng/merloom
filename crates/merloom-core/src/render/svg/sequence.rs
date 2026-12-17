use crate::layout::sequence::{
    BlockLabelPlacement, measure_block_tab_width, resolve_block_label_x,
};
use crate::text_metrics::{
    FONT_SIZE_EDGE, FONT_SIZE_NODE, FONT_WEIGHT_EDGE, FONT_WEIGHT_GROUP, FONT_WEIGHT_NODE,
    LINE_HEIGHT_RATIO, TEXT_BASELINE_SHIFT, escape_xml, measure_multiline_text,
};
use crate::theme::{build_style_block, format_num, svg_open_tag_with_vars};
use crate::types::{
    Activation, ActorType, ArrowHead, BlockType, Lifeline, LineStyle, NotePosition, Point,
    PositionedActor, PositionedBlock, PositionedMessage, PositionedNote, PositionedSequenceDiagram,
    RenderOptions,
};

use super::{
    STROKE_BOX, STROKE_EDGE, has_code_markup, polyline_to_rounded_path, push_non_empty,
    render_multiline_text,
};

/// Render a positioned sequence diagram as a standalone, zero-leak scoped SVG.
pub fn render_sequence_svg(
    diagram: &PositionedSequenceDiagram,
    scope_id: &str,
    options: &RenderOptions,
) -> String {
    let colors = options.colors();
    let has_mono = sequence_has_code_markup(diagram);

    let mut parts: Vec<String> = Vec::with_capacity(
        8 + diagram.blocks.len()
            + diagram.lifelines.len()
            + diagram.activations.len()
            + diagram.messages.len()
            + diagram.notes.len()
            + diagram.actors.len(),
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
            has_mono,
            options.style_mode(),
            options.embed_font_imports(),
        ),
    );

    parts.push("<defs>".to_string());
    parts.push(sequence_marker_defs(scope_id));
    parts.push("</defs>".to_string());

    // 1. Control block frames & dashed dividers (behind lifelines/activations)
    for block in &diagram.blocks {
        parts.push(render_block_frame(block));
    }

    // 2. Lifelines (dashed vertical lines)
    for lifeline in &diagram.lifelines {
        parts.push(render_lifeline(lifeline));
    }

    // 3. Activation bars
    for activation in &diagram.activations {
        parts.push(render_activation(activation));
    }

    // 4. Control block header tabs & opaque-backed condition/divider labels
    //    Rendered above lifelines/activations; labels auto-shift strictly right of
    //    left-edge lifelines & activation bars so nothing slices activation bars.
    for block in &diagram.blocks {
        parts.push(render_block_header(
            block,
            &diagram.lifelines,
            &diagram.activations,
        ));
    }

    // 5. Messages (straight + self-loops + optional sequence number badge)
    for msg in &diagram.messages {
        parts.push(render_message(msg, &diagram.lifelines, scope_id));
    }

    // 6. Folded-corner notes
    for note in &diagram.notes {
        parts.push(render_note(note));
    }

    // 7. Actor boxes on top of lifeline heads
    for actor in &diagram.actors {
        parts.push(render_actor(actor));
    }

    parts.push("</svg>".to_string());
    parts.join("\n")
}

fn sequence_has_code_markup(diagram: &PositionedSequenceDiagram) -> bool {
    diagram.actors.iter().any(|a| has_code_markup(&a.label))
        || diagram.messages.iter().any(|m| has_code_markup(&m.label))
        || diagram.notes.iter().any(|n| has_code_markup(&n.text))
        || diagram.blocks.iter().any(|b| {
            has_code_markup(&b.label) || b.dividers.iter().any(|d| has_code_markup(&d.label))
        })
}

fn sequence_marker_defs(scope_id: &str) -> String {
    format!(
        "  <marker id=\"{scope_id}-seq-arrow\" markerWidth=\"9\" markerHeight=\"7\" refX=\"8.5\" refY=\"3.5\" orient=\"auto-start-reverse\" markerUnits=\"userSpaceOnUse\">\n    <polygon points=\"0 0.5, 8.5 3.5, 0 6.5\" fill=\"var(--_arrow)\" />\n  </marker>\n  <marker id=\"{scope_id}-seq-arrow-open\" markerWidth=\"9\" markerHeight=\"7\" refX=\"8.5\" refY=\"3.5\" orient=\"auto-start-reverse\" markerUnits=\"userSpaceOnUse\">\n    <polyline points=\"0.5 0.75, 8 3.5, 0.5 6.25\" fill=\"none\" stroke=\"var(--_arrow)\" stroke-width=\"1.4\" stroke-linecap=\"round\" stroke-linejoin=\"round\" />\n  </marker>\n  <marker id=\"{scope_id}-seq-cross\" markerWidth=\"10\" markerHeight=\"10\" refX=\"5\" refY=\"5\" orient=\"auto-start-reverse\" markerUnits=\"userSpaceOnUse\">\n    <path d=\"M1.5,1.5 L8.5,8.5 M8.5,1.5 L1.5,8.5\" fill=\"none\" stroke=\"var(--_arrow)\" stroke-width=\"1.6\" stroke-linecap=\"round\" />\n  </marker>"
    )
}

fn render_block_frame(block: &PositionedBlock) -> String {
    let kw = block.block_type.as_str();
    let label_attr = if block.label.is_empty() {
        String::new()
    } else {
        format!(" data-label=\"{}\"", escape_xml(&block.label))
    };

    let bg_fill = match block.block_type {
        BlockType::Rect => "color-mix(in srgb, var(--fg) 4%, transparent)",
        _ => "color-mix(in srgb, var(--fg) 1.5%, transparent)",
    };

    let mut parts = Vec::with_capacity(3 + block.dividers.len());
    parts.push(format!(
        "<g class=\"block\" data-type=\"{kw}\"{label_attr}>"
    ));

    // Outer frame
    parts.push(format!(
        "  <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"4\" ry=\"4\" fill=\"{bg_fill}\" stroke=\"var(--_node-stroke)\" stroke-width=\"{}\" />",
        format_num(block.x),
        format_num(block.y),
        format_num(block.width),
        format_num(block.height),
        format_num(STROKE_BOX),
    ));

    // Dashed else / and / option divider lines
    for div in &block.dividers {
        parts.push(format!(
            "  <line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"var(--_line)\" stroke-width=\"1\" stroke-dasharray=\"5 4\" />",
            format_num(block.x),
            format_num(div.y),
            format_num(block.x + block.width),
            format_num(div.y),
        ));
    }

    parts.push("</g>".to_string());
    parts.join("\n")
}

/// Render opaque-backed condition/divider label text so lifelines or dividers never strike through.
fn render_backed_block_label(text: &str, x: f64, cy: f64, font_weight: u16, fill: &str) -> String {
    let metrics = measure_multiline_text(text, FONT_SIZE_EDGE, font_weight);
    let pad_x = 5.0;
    let pad_y = 2.5;
    let bg_w = metrics.width + pad_x * 2.0;
    let bg_h = metrics.height + pad_y * 2.0;
    let rect = format!(
        "<rect class=\"block-label-bg\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"3.5\" ry=\"3.5\" fill=\"var(--bg)\" stroke=\"none\" />",
        format_num(x - pad_x),
        format_num(cy - bg_h * 0.5),
        format_num(bg_w),
        format_num(bg_h),
    );
    let lbl_attrs = format!(
        "text-anchor=\"start\" font-size=\"{}\" font-weight=\"{font_weight}\" fill=\"{fill}\"",
        format_num(FONT_SIZE_EDGE),
    );
    let text_el = render_multiline_text(text, x, cy, FONT_SIZE_EDGE, &lbl_attrs);
    format!("{rect}\n  {text_el}")
}

fn render_block_header(
    block: &PositionedBlock,
    lifelines: &[Lifeline],
    activations: &[Activation],
) -> String {
    let kw = block.block_type.as_str();
    let label_attr = if block.label.is_empty() {
        String::new()
    } else {
        format!(" data-label=\"{}\"", escape_xml(&block.label))
    };

    let mut parts = Vec::with_capacity(5 + block.dividers.len());
    parts.push(format!(
        "<g class=\"block-header\" data-type=\"{kw}\"{label_attr}>"
    ));

    // Opaque cut-corner UML pentagon badge at top-left
    let tab_h = 20.0_f64.min(block.height);
    let cut = 6.0_f64.min(tab_h * 0.4);
    let tab_w = measure_block_tab_width(block.block_type).min(block.width);
    let badge_pts = format!(
        "{},{} {},{} {},{} {},{} {},{}",
        format_num(block.x),
        format_num(block.y),
        format_num(block.x + tab_w),
        format_num(block.y),
        format_num(block.x + tab_w),
        format_num(block.y + tab_h - cut),
        format_num(block.x + tab_w - cut),
        format_num(block.y + tab_h),
        format_num(block.x),
        format_num(block.y + tab_h),
    );
    parts.push(format!(
        "  <polygon points=\"{badge_pts}\" fill=\"var(--_group-hdr)\" stroke=\"var(--_node-stroke)\" stroke-width=\"{}\" stroke-linejoin=\"round\" />",
        format_num(STROKE_BOX),
    ));

    let kw_attrs = format!(
        "text-anchor=\"start\" font-size=\"{}\" font-weight=\"{FONT_WEIGHT_GROUP}\" fill=\"var(--_text)\"",
        format_num(FONT_SIZE_EDGE),
    );
    parts.push(format!(
        "  {}",
        render_multiline_text(
            kw,
            block.x + 8.0,
            block.y + tab_h * 0.5,
            FONT_SIZE_EDGE,
            &kw_attrs,
        )
    ));

    if !block.label.is_empty() {
        let cond_text = format!("[{}]", block.label);
        let cond_metrics = measure_multiline_text(&cond_text, FONT_SIZE_EDGE, 500);
        let cond_cy = block.y + tab_h * 0.5 + 0.5;
        let cond_x = resolve_block_label_x(
            &BlockLabelPlacement {
                block_x: block.x,
                block_width: block.width,
                default_x: block.x + tab_w + 8.0,
                label_cy: cond_cy,
                label_h: cond_metrics.height,
                text_w: cond_metrics.width,
                tab_w,
            },
            lifelines,
            activations,
        );
        parts.push(format!(
            "  {}",
            render_backed_block_label(&cond_text, cond_x, cond_cy, 500, "var(--_text-sec)",)
        ));
    }

    // Opaque-backed divider condition labels
    for div in &block.dividers {
        if !div.label.is_empty() {
            let div_text = format!("[{}]", div.label);
            let div_metrics = measure_multiline_text(&div_text, FONT_SIZE_EDGE, 500);
            let div_cy = div.y + 13.0;
            let div_x = resolve_block_label_x(
                &BlockLabelPlacement {
                    block_x: block.x,
                    block_width: block.width,
                    default_x: block.x + 10.0,
                    label_cy: div_cy,
                    label_h: div_metrics.height,
                    text_w: div_metrics.width,
                    tab_w,
                },
                lifelines,
                activations,
            );
            parts.push(format!(
                "  {}",
                render_backed_block_label(&div_text, div_x, div_cy, 500, "var(--_text-sec)",)
            ));
        }
    }

    parts.push("</g>".to_string());
    parts.join("\n")
}

fn render_lifeline(lifeline: &Lifeline) -> String {
    let fx = format_num(lifeline.x);
    format!(
        "<line class=\"lifeline\" data-actor=\"{}\" x1=\"{fx}\" y1=\"{}\" x2=\"{fx}\" y2=\"{}\" stroke=\"var(--_line)\" stroke-width=\"1\" stroke-dasharray=\"6 4\" />",
        escape_xml(&lifeline.actor_id),
        format_num(lifeline.top_y),
        format_num(lifeline.bottom_y),
    )
}

fn render_activation(act: &Activation) -> String {
    let height = (act.bottom_y - act.top_y).max(2.0);
    format!(
        "<rect class=\"activation\" data-actor=\"{}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"2\" ry=\"2\" fill=\"var(--_node-fill)\" stroke=\"var(--_node-stroke)\" stroke-width=\"1.1\" />",
        escape_xml(&act.actor_id),
        format_num(act.x),
        format_num(act.top_y),
        format_num(act.width),
        format_num(height),
    )
}

fn line_style_str(s: LineStyle) -> &'static str {
    match s {
        LineStyle::Solid => "solid",
        LineStyle::Dashed => "dashed",
    }
}

fn arrow_head_str(a: ArrowHead) -> &'static str {
    match a {
        ArrowHead::Filled => "filled",
        ArrowHead::Open => "open",
        ArrowHead::Cross => "cross",
    }
}

fn render_seq_number_badge(num: usize, cx: f64, cy: f64) -> String {
    let text = num.to_string();
    let r = if text.len() > 1 { 8.5 } else { 7.5 };
    format!(
        "<circle class=\"seq-num-bg\" cx=\"{fcx}\" cy=\"{fcy}\" r=\"{}\" fill=\"var(--bg)\" stroke=\"var(--_arrow)\" stroke-opacity=\"0.7\" stroke-width=\"1.2\" />\n  <text class=\"seq-num\" x=\"{fcx}\" y=\"{fcy}\" text-anchor=\"middle\" dy=\"{TEXT_BASELINE_SHIFT}\" font-size=\"9\" font-weight=\"600\" fill=\"var(--_text)\">{text}</text>",
        format_num(r),
        fcx = format_num(cx),
        fcy = format_num(cy),
    )
}

fn label_crosses_lifeline(
    msg: &PositionedMessage,
    lifelines: &[Lifeline],
    label_left: f64,
    label_right: f64,
) -> bool {
    let lo = msg.x1.min(msg.x2) + 8.0;
    let hi = msg.x1.max(msg.x2) - 8.0;
    if lo >= hi {
        return false;
    }
    lifelines
        .iter()
        .any(|l| l.x > lo && l.x < hi && l.x >= label_left - 4.0 && l.x <= label_right + 4.0)
}

fn render_msg_label_halo(x: f64, cy: f64, width: f64, text_height: f64, msg_y: f64) -> String {
    let pad_y = 1.0;
    let top = cy - text_height * 0.5 - pad_y;
    let bottom = (cy + text_height * 0.5 + pad_y).min(msg_y - 1.5);
    let height = (bottom - top).max(2.0);
    format!(
        "<rect class=\"msg-label-bg\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"3\" ry=\"3\" fill=\"var(--bg)\" fill-opacity=\"0.92\" />",
        format_num(x),
        format_num(top),
        format_num(width),
        format_num(height),
    )
}

fn render_message(msg: &PositionedMessage, lifelines: &[Lifeline], scope_id: &str) -> String {
    let dash_attr = match msg.line_style {
        LineStyle::Dashed => " stroke-dasharray=\"6 4\"",
        LineStyle::Solid => "",
    };
    let marker_id = match msg.arrow_head {
        ArrowHead::Filled => format!("{scope_id}-seq-arrow"),
        ArrowHead::Open => format!("{scope_id}-seq-arrow-open"),
        ArrowHead::Cross => format!("{scope_id}-seq-cross"),
    };
    let sw = format_num(STROKE_EDGE);

    let mut parts = Vec::with_capacity(5);
    parts.push(format!(
        "<g class=\"message\" data-from=\"{}\" data-to=\"{}\" data-label=\"{}\" data-line-style=\"{}\" data-arrow-head=\"{}\" data-self=\"{}\">",
        escape_xml(&msg.from),
        escape_xml(&msg.to),
        escape_xml(&msg.label),
        line_style_str(msg.line_style),
        arrow_head_str(msg.arrow_head),
        msg.is_self,
    ));

    if msg.is_self {
        let loop_w = 32.0;
        let loop_h = 22.0;
        let pts = [
            Point::new(msg.x1, msg.y),
            Point::new(msg.x1 + loop_w, msg.y),
            Point::new(msg.x1 + loop_w, msg.y + loop_h),
            Point::new(msg.x2, msg.y + loop_h),
        ];
        let d = polyline_to_rounded_path(&pts, 5.0);
        parts.push(format!(
            "  <path d=\"{d}\" fill=\"none\" stroke=\"var(--_line)\" stroke-width=\"{sw}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"{dash_attr} marker-end=\"url(#{marker_id})\" />"
        ));

        let label_cy = msg.y + loop_h * 0.5;
        let mut label_x = msg.x1 + loop_w + 8.0;
        if let Some(num) = msg.sequence_number {
            let badge_r = if num >= 10 { 8.5 } else { 7.5 };
            parts.push(format!(
                "  {}",
                render_seq_number_badge(num, label_x + badge_r, label_cy)
            ));
            label_x += badge_r * 2.0 + 6.0;
        }
        if !msg.label.is_empty() {
            let attrs = format!(
                "text-anchor=\"start\" font-size=\"{}\" font-weight=\"{FONT_WEIGHT_EDGE}\" fill=\"var(--_text-sec)\"",
                format_num(FONT_SIZE_EDGE),
            );
            parts.push(format!(
                "  {}",
                render_multiline_text(&msg.label, label_x, label_cy, FONT_SIZE_EDGE, &attrs)
            ));
        }
    } else {
        parts.push(format!(
            "  <line x1=\"{}\" y1=\"{fy}\" x2=\"{}\" y2=\"{fy}\" stroke=\"var(--_line)\" stroke-width=\"{sw}\"{dash_attr} marker-end=\"url(#{marker_id})\" />",
            format_num(msg.x1),
            format_num(msg.x2),
            fy = format_num(msg.y),
        ));

        let mid_x = (msg.x1 + msg.x2) * 0.5;
        let metrics = measure_multiline_text(&msg.label, FONT_SIZE_EDGE, FONT_WEIGHT_EDGE);
        let extra_lines = metrics.lines.len().saturating_sub(1) as f64;
        let label_cy = msg.y - 10.0 - extra_lines * (FONT_SIZE_EDGE * LINE_HEIGHT_RATIO) * 0.5;

        if let Some(num) = msg.sequence_number {
            let badge_d = if num >= 10 { 17.0 } else { 15.0 };
            if msg.label.is_empty() {
                parts.push(format!(
                    "  {}",
                    render_seq_number_badge(num, mid_x, label_cy)
                ));
            } else {
                let gap = 6.0;
                let total_w = badge_d + gap + metrics.width;
                let left_x = mid_x - total_w * 0.5;
                let badge_cx = left_x + badge_d * 0.5;
                let text_x = left_x + badge_d + gap;
                parts.push(format!(
                    "  {}",
                    render_seq_number_badge(num, badge_cx, label_cy)
                ));
                if label_crosses_lifeline(msg, lifelines, text_x, text_x + metrics.width) {
                    parts.push(format!(
                        "  {}",
                        render_msg_label_halo(
                            text_x - 3.0,
                            label_cy,
                            metrics.width + 7.0,
                            metrics.height,
                            msg.y,
                        )
                    ));
                }
                let attrs = format!(
                    "text-anchor=\"start\" font-size=\"{}\" font-weight=\"{FONT_WEIGHT_EDGE}\" fill=\"var(--_text-sec)\"",
                    format_num(FONT_SIZE_EDGE),
                );
                parts.push(format!(
                    "  {}",
                    render_multiline_text(&msg.label, text_x, label_cy, FONT_SIZE_EDGE, &attrs)
                ));
            }
        } else if !msg.label.is_empty() {
            let label_left = mid_x - metrics.width * 0.5;
            let label_right = mid_x + metrics.width * 0.5;
            if label_crosses_lifeline(msg, lifelines, label_left, label_right) {
                parts.push(format!(
                    "  {}",
                    render_msg_label_halo(
                        label_left - 4.0,
                        label_cy,
                        metrics.width + 8.0,
                        metrics.height,
                        msg.y,
                    )
                ));
            }
            let attrs = format!(
                "text-anchor=\"middle\" font-size=\"{}\" font-weight=\"{FONT_WEIGHT_EDGE}\" fill=\"var(--_text-sec)\"",
                format_num(FONT_SIZE_EDGE),
            );
            parts.push(format!(
                "  {}",
                render_multiline_text(&msg.label, mid_x, label_cy, FONT_SIZE_EDGE, &attrs)
            ));
        }
    }

    parts.push("</g>".to_string());
    parts.join("\n")
}

fn note_pos_str(pos: NotePosition) -> &'static str {
    match pos {
        NotePosition::Left => "left",
        NotePosition::Right => "right",
        NotePosition::Over => "over",
    }
}

fn render_note(note: &PositionedNote) -> String {
    let (x, y, w, h) = (note.x, note.y, note.width, note.height);
    let fold = 7.0_f64.min(w * 0.25).min(h * 0.4);
    let actors_attr = if note.actors.is_empty() {
        String::new()
    } else {
        format!(" data-actors=\"{}\"", escape_xml(&note.actors.join(",")))
    };

    let body_pts = format!(
        "{},{} {},{} {},{} {},{} {},{}",
        format_num(x),
        format_num(y),
        format_num(x + w - fold),
        format_num(y),
        format_num(x + w),
        format_num(y + fold),
        format_num(x + w),
        format_num(y + h),
        format_num(x),
        format_num(y + h),
    );
    let fold_pts = format!(
        "{},{} {},{} {},{}",
        format_num(x + w - fold),
        format_num(y),
        format_num(x + w),
        format_num(y + fold),
        format_num(x + w - fold),
        format_num(y + fold),
    );
    let text_attrs = format!(
        "text-anchor=\"middle\" font-size=\"{}\" font-weight=\"{FONT_WEIGHT_EDGE}\" fill=\"var(--_text-sec)\"",
        format_num(FONT_SIZE_EDGE),
    );

    format!(
        "<g class=\"note\" data-position=\"{}\"{actors_attr}>\n  <polygon points=\"{body_pts}\" fill=\"var(--bg)\" stroke=\"var(--_node-stroke)\" stroke-width=\"1.1\" stroke-linejoin=\"round\" />\n  <polygon points=\"{fold_pts}\" fill=\"var(--_group-hdr)\" stroke=\"var(--_node-stroke)\" stroke-width=\"1.1\" stroke-linejoin=\"round\" />\n  {}\n</g>",
        note_pos_str(note.position),
        render_multiline_text(
            &note.text,
            x + w * 0.5,
            y + h * 0.5,
            FONT_SIZE_EDGE,
            &text_attrs,
        ),
    )
}

fn actor_type_str(t: ActorType) -> &'static str {
    match t {
        ActorType::Participant => "participant",
        ActorType::Actor => "actor",
    }
}

fn render_actor(actor: &PositionedActor) -> String {
    let mut parts = Vec::with_capacity(6);
    parts.push(format!(
        "<g class=\"actor\" data-id=\"{}\" data-label=\"{}\" data-type=\"{}\">",
        escape_xml(&actor.id),
        escape_xml(&actor.label),
        actor_type_str(actor.actor_type),
    ));

    let text_attrs = format!(
        "text-anchor=\"middle\" font-size=\"{}\" font-weight=\"{FONT_WEIGHT_NODE}\" fill=\"var(--_text)\"",
        format_num(FONT_SIZE_NODE),
    );

    match actor.actor_type {
        ActorType::Participant => {
            let box_x = actor.x - actor.width * 0.5;
            parts.push(format!(
                "  <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"6\" ry=\"6\" fill=\"var(--_node-fill)\" stroke=\"var(--_node-stroke)\" stroke-width=\"{}\" />",
                format_num(box_x),
                format_num(actor.y),
                format_num(actor.width),
                format_num(actor.height),
                format_num(STROKE_BOX),
            ));
            parts.push(format!(
                "  {}",
                render_multiline_text(
                    &actor.label,
                    actor.x,
                    actor.y + actor.height * 0.5,
                    FONT_SIZE_NODE,
                    &text_attrs,
                )
            ));
        }
        ActorType::Actor => {
            // Minimalist stick figure occupying upper portion + clean label at bottom of actor slot.
            // Balanced head/torso/arms/legs proportions centered cleanly above the bottom label.
            let metrics = measure_multiline_text(&actor.label, FONT_SIZE_NODE, FONT_WEIGHT_NODE);
            let label_h = metrics.height.min(actor.height * 0.45);
            let fig_h = (actor.height - label_h - 4.0).max(20.0);
            let head_r = (fig_h * 0.16).clamp(4.0, 6.2);
            let head_cy = actor.y + head_r + 1.5;
            let neck_y = head_cy + head_r;
            let body_h = (actor.y + fig_h - 2.0 - neck_y).max(14.0);
            let arm_y = neck_y + body_h * 0.22;
            let hip_y = neck_y + body_h * 0.54;
            let foot_y = neck_y + body_h;
            let arm_half = (head_r * 1.65).clamp(6.5, 10.5);
            let leg_half = (head_r * 1.35).clamp(5.5, 8.5);
            let cx = format_num(actor.x);
            let sw = format_num(1.5);

            parts.push(format!(
                "  <circle cx=\"{cx}\" cy=\"{}\" r=\"{}\" fill=\"var(--_node-fill)\" stroke=\"var(--_line)\" stroke-width=\"{sw}\" />",
                format_num(head_cy),
                format_num(head_r),
            ));
            parts.push(format!(
                "  <path d=\"M{cx},{neck} L{cx},{hip} M{al},{arm} L{ar},{arm} M{cx},{hip} L{ll},{foot} M{cx},{hip} L{lr},{foot}\" fill=\"none\" stroke=\"var(--_line)\" stroke-width=\"{sw}\" stroke-linecap=\"round\" stroke-linejoin=\"round\" />",
                neck = format_num(neck_y),
                hip = format_num(hip_y),
                arm = format_num(arm_y),
                al = format_num(actor.x - arm_half),
                ar = format_num(actor.x + arm_half),
                ll = format_num(actor.x - leg_half),
                lr = format_num(actor.x + leg_half),
                foot = format_num(foot_y),
            ));
            parts.push(format!(
                "  {}",
                render_multiline_text(
                    &actor.label,
                    actor.x,
                    actor.y + actor.height - label_h * 0.5 - 2.0,
                    FONT_SIZE_NODE,
                    &text_attrs,
                )
            ));
        }
    }

    parts.push("</g>".to_string());
    parts.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{PositionedBlockDivider, StyleMode};

    fn sample_sequence() -> PositionedSequenceDiagram {
        PositionedSequenceDiagram {
            width: 480.0,
            height: 320.0,
            actors: vec![
                PositionedActor {
                    id: "user".to_string(),
                    label: "用户".to_string(),
                    actor_type: ActorType::Actor,
                    x: 90.0,
                    y: 24.0,
                    width: 80.0,
                    height: 52.0,
                },
                PositionedActor {
                    id: "api".to_string(),
                    label: "API <Gateway>".to_string(),
                    actor_type: ActorType::Participant,
                    x: 290.0,
                    y: 24.0,
                    width: 120.0,
                    height: 40.0,
                },
            ],
            lifelines: vec![
                Lifeline {
                    actor_id: "user".to_string(),
                    x: 90.0,
                    top_y: 76.0,
                    bottom_y: 290.0,
                },
                Lifeline {
                    actor_id: "api".to_string(),
                    x: 290.0,
                    top_y: 64.0,
                    bottom_y: 290.0,
                },
            ],
            messages: vec![
                PositionedMessage {
                    from: "user".to_string(),
                    to: "api".to_string(),
                    label: "POST /login".to_string(),
                    line_style: LineStyle::Solid,
                    arrow_head: ArrowHead::Filled,
                    x1: 90.0,
                    x2: 290.0,
                    y: 110.0,
                    is_self: false,
                    sequence_number: Some(1),
                },
                PositionedMessage {
                    from: "api".to_string(),
                    to: "api".to_string(),
                    label: "Verify token".to_string(),
                    line_style: LineStyle::Solid,
                    arrow_head: ArrowHead::Open,
                    x1: 290.0,
                    x2: 290.0,
                    y: 150.0,
                    is_self: true,
                    sequence_number: Some(2),
                },
                PositionedMessage {
                    from: "api".to_string(),
                    to: "user".to_string(),
                    label: "Timeout".to_string(),
                    line_style: LineStyle::Dashed,
                    arrow_head: ArrowHead::Cross,
                    x1: 290.0,
                    x2: 90.0,
                    y: 230.0,
                    is_self: false,
                    sequence_number: Some(3),
                },
            ],
            activations: vec![Activation {
                actor_id: "api".to_string(),
                x: 285.0,
                top_y: 110.0,
                bottom_y: 230.0,
                width: 10.0,
            }],
            blocks: vec![PositionedBlock {
                block_type: BlockType::Alt,
                label: "Valid".to_string(),
                x: 40.0,
                y: 86.0,
                width: 340.0,
                height: 170.0,
                dividers: vec![PositionedBlockDivider {
                    y: 198.0,
                    label: "Expired".to_string(),
                }],
            }],
            notes: vec![PositionedNote {
                text: "Note & <check>".to_string(),
                x: 130.0,
                y: 256.0,
                width: 120.0,
                height: 28.0,
                actors: vec!["user".to_string(), "api".to_string()],
                position: NotePosition::Over,
            }],
        }
    }

    #[test]
    fn renders_sequence_blocks_markers_autonumber_stick_figure_and_notes() {
        let diagram = sample_sequence();
        let svg = render_sequence_svg(&diagram, "mmd-seq01", &RenderOptions::default());

        assert!(svg.starts_with("<svg "));
        assert!(svg.ends_with("</svg>"));
        assert!(svg.contains(".mmd-seq01 {"));
        assert!(!svg.contains("\n  svg {"));
        assert!(!svg.contains("fonts.googleapis.com"));

        // Scoped markers for all 3 arrowheads
        assert!(svg.contains(r#"id="mmd-seq01-seq-arrow""#));
        assert!(svg.contains(r#"id="mmd-seq01-seq-arrow-open""#));
        assert!(svg.contains(r#"id="mmd-seq01-seq-cross""#));
        assert!(svg.contains(r#"marker-end="url(#mmd-seq01-seq-arrow)""#));
        assert!(svg.contains(r#"marker-end="url(#mmd-seq01-seq-arrow-open)""#));
        assert!(svg.contains(r#"marker-end="url(#mmd-seq01-seq-cross)""#));

        // Cut-corner block tab, divider, autonumber badges, note, escaped XML
        assert!(svg.contains(r#"data-type="alt""#));
        assert!(svg.contains("[Valid]"));
        assert!(svg.contains("[Expired]"));
        assert!(svg.contains(r#"class="block-label-bg""#));
        // Header [Valid] & divider [Expired] auto-shift strictly right of User's lifeline (x=90 + 5 + 10 = 105)
        // with pad_x = 5.0 halo (x = 100), vertically aligned with each other.
        assert!(svg.contains(r#"x="100" y="201.35""#));
        assert!(svg.contains(r#"x="105" y="211""#));
        assert!(svg.contains(r#"x="105" y="96.5""#));
        // Refined editorial autonumber badge & modern stick-figure stroke width
        assert!(svg.contains(r#"fill="var(--bg)" stroke="var(--_arrow)" stroke-opacity="0.7""#));
        assert!(svg.contains(r#"class="seq-num""#));
        assert!(svg.contains(r#"fill="var(--_text)">1</text>"#));
        assert!(svg.contains(r#"stroke="var(--_line)" stroke-width="1.5""#));
        assert!(svg.contains("API &lt;Gateway&gt;"));
        assert!(svg.contains("Note &amp; &lt;check&gt;"));
        assert!(svg.contains(r#"data-type="actor""#));
        assert!(svg.contains(r#"data-type="participant""#));

        // Block header tabs & opaque-backed labels render AFTER lifelines and activations
        let lifeline_pos = svg.find(r#"class="lifeline""#).unwrap();
        let activation_pos = svg.find(r#"class="activation""#).unwrap();
        let header_pos = svg.find(r#"class="block-header""#).unwrap();
        assert!(header_pos > lifeline_pos);
        assert!(header_pos > activation_pos);
    }

    #[test]
    fn external_style_mode_omits_style_block() {
        let diagram = sample_sequence();
        let opts = RenderOptions {
            style_mode: Some(StyleMode::External),
            ..Default::default()
        };
        let svg = render_sequence_svg(&diagram, "mmd-seqext", &opts);
        assert!(!svg.contains("<style>"));

        let font_opts = RenderOptions {
            embed_font_imports: Some(true),
            ..Default::default()
        };
        let svg_fonts = render_sequence_svg(&diagram, "mmd-seqfnt", &font_opts);
        assert!(svg_fonts.contains("fonts.googleapis.com"));
    }

    #[test]
    fn renders_all_block_types_and_note_positions() {
        let block_types = [
            BlockType::Loop,
            BlockType::Alt,
            BlockType::Opt,
            BlockType::Par,
            BlockType::Critical,
            BlockType::Break,
            BlockType::Rect,
        ];
        let blocks = block_types
            .iter()
            .enumerate()
            .map(|(i, &bt)| PositionedBlock {
                block_type: bt,
                label: format!("cond-{i}"),
                x: 20.0,
                y: 20.0 + (i as f64) * 30.0,
                width: 200.0,
                height: 24.0,
                dividers: Vec::new(),
            })
            .collect();
        let notes = vec![
            PositionedNote {
                text: "L".to_string(),
                x: 10.0,
                y: 10.0,
                width: 40.0,
                height: 22.0,
                actors: vec!["a".to_string()],
                position: NotePosition::Left,
            },
            PositionedNote {
                text: "R".to_string(),
                x: 100.0,
                y: 10.0,
                width: 40.0,
                height: 22.0,
                actors: vec!["a".to_string()],
                position: NotePosition::Right,
            },
        ];
        let diagram = PositionedSequenceDiagram {
            width: 300.0,
            height: 260.0,
            actors: Vec::new(),
            lifelines: Vec::new(),
            messages: Vec::new(),
            activations: Vec::new(),
            blocks,
            notes,
        };
        let svg = render_sequence_svg(&diagram, "mmd-seqblk", &RenderOptions::default());
        for kw in ["loop", "alt", "opt", "par", "critical", "break", "rect"] {
            assert!(svg.contains(&format!(r#"data-type="{kw}""#)));
        }
        assert!(svg.contains(r#"data-position="left""#));
        assert!(svg.contains(r#"data-position="right""#));
    }

    fn extract_attr_f64(fragment: &str, attr: &str) -> f64 {
        let needle = format!(r#"{attr}=""#);
        let start = fragment.find(&needle).expect("attribute not found") + needle.len();
        let end = fragment[start..].find('"').expect("closing quote") + start;
        fragment[start..end].parse::<f64>().expect("valid float")
    }

    #[test]
    fn double_digit_autonumber_uses_start_anchor_with_safe_badge_gap() {
        let diagram = PositionedSequenceDiagram {
            width: 420.0,
            height: 160.0,
            actors: Vec::new(),
            lifelines: vec![
                Lifeline {
                    actor_id: "a".to_string(),
                    x: 80.0,
                    top_y: 40.0,
                    bottom_y: 140.0,
                },
                Lifeline {
                    actor_id: "b".to_string(),
                    x: 320.0,
                    top_y: 40.0,
                    bottom_y: 140.0,
                },
            ],
            messages: vec![PositionedMessage {
                from: "b".to_string(),
                to: "a".to_string(),
                label: "409 Conflict".to_string(),
                line_style: LineStyle::Dashed,
                arrow_head: ArrowHead::Filled,
                x1: 320.0,
                x2: 80.0,
                y: 100.0,
                is_self: false,
                sequence_number: Some(10),
            }],
            activations: Vec::new(),
            blocks: Vec::new(),
            notes: Vec::new(),
        };

        let svg = render_sequence_svg(&diagram, "mmd-seq10", &RenderOptions::default());
        let circle_pos = svg.find(r#"<circle class="seq-num-bg""#).unwrap();
        let circle_frag = &svg[circle_pos..];
        let badge_cx = extract_attr_f64(circle_frag, "cx");

        let label_marker = r#"text-anchor="start""#;
        assert!(
            svg.contains(label_marker),
            "autonumbered message text must use text-anchor=\"start\""
        );
        // Locate the `<text` element containing `409 Conflict`
        let msg_text_end = svg.find(">409 Conflict</text>").unwrap();
        let msg_text_start = svg[..msg_text_end].rfind("<text ").unwrap();
        let msg_text_frag = &svg[msg_text_start..msg_text_end];
        assert!(msg_text_frag.contains(label_marker));
        let text_x = extract_attr_f64(msg_text_frag, "x");

        assert!(
            text_x >= badge_cx + 8.5 + 5.0,
            "text_x ({text_x:.2}) must clear 2-digit badge right ({:.2}) by >=5px",
            badge_cx + 8.5
        );
        // Adjacent lifelines only -> no cross-lifeline halo should be emitted.
        assert!(!svg.contains(r#"class="msg-label-bg""#));
    }

    #[test]
    fn cross_lifeline_message_emits_label_halo_behind_text() {
        let diagram = PositionedSequenceDiagram {
            width: 560.0,
            height: 220.0,
            actors: Vec::new(),
            lifelines: vec![
                Lifeline {
                    actor_id: "svc".to_string(),
                    x: 80.0,
                    top_y: 40.0,
                    bottom_y: 200.0,
                },
                Lifeline {
                    actor_id: "cache".to_string(),
                    x: 280.0,
                    top_y: 40.0,
                    bottom_y: 200.0,
                },
                Lifeline {
                    actor_id: "db".to_string(),
                    x: 480.0,
                    top_y: 40.0,
                    bottom_y: 200.0,
                },
            ],
            messages: vec![
                PositionedMessage {
                    from: "svc".to_string(),
                    to: "db".to_string(),
                    label: "SELECT risk_score".to_string(),
                    line_style: LineStyle::Solid,
                    arrow_head: ArrowHead::Filled,
                    x1: 80.0,
                    x2: 480.0,
                    y: 100.0,
                    is_self: false,
                    sequence_number: Some(7),
                },
                PositionedMessage {
                    from: "db".to_string(),
                    to: "svc".to_string(),
                    label: "order_id=9527".to_string(),
                    line_style: LineStyle::Dashed,
                    arrow_head: ArrowHead::Filled,
                    x1: 480.0,
                    x2: 80.0,
                    y: 150.0,
                    is_self: false,
                    sequence_number: None,
                },
            ],
            activations: Vec::new(),
            blocks: Vec::new(),
            notes: Vec::new(),
        };

        let svg = render_sequence_svg(&diagram, "mmd-seqhalo", &RenderOptions::default());
        assert_eq!(svg.matches(r#"class="msg-label-bg""#).count(), 2);
        assert!(svg.contains(r#"fill="var(--bg)" fill-opacity="0.92""#));

        // Halo must appear right BEFORE its message text and stay strictly above arrow line y=100
        // and strictly right of the autonumber badge.
        let halo_pos = svg.find(r#"<rect class="msg-label-bg""#).unwrap();
        let text_pos = svg.find(">SELECT risk_score</text>").unwrap();
        assert!(halo_pos < text_pos);

        let halo_frag = &svg[halo_pos..text_pos];
        let halo_x = extract_attr_f64(halo_frag, "x");
        let halo_y = extract_attr_f64(halo_frag, "y");
        let halo_h = extract_attr_f64(halo_frag, "height");
        assert!(
            halo_y + halo_h <= 100.0 - 1.2,
            "halo bottom ({:.2}) must not cover arrow line y=100",
            halo_y + halo_h
        );

        let circle_pos = svg.find(r#"<circle class="seq-num-bg""#).unwrap();
        let badge_cx = extract_attr_f64(&svg[circle_pos..], "cx");
        let badge_r = extract_attr_f64(&svg[circle_pos..], "r");
        assert!(
            halo_x >= badge_cx + badge_r + 1.0,
            "halo_x ({halo_x:.2}) must not collide with autonumber badge right ({:.2})",
            badge_cx + badge_r
        );
    }

    #[test]
    fn block_tabs_and_labels_clear_activation_bars_without_truncation() {
        let input = r#"
sequenceDiagram
    autonumber
    participant U as 用户
    participant F as 前端
    participant G as 网关
    participant R as 风控
    participant D as 数据库
    U->>+F: 提交下单请求
    F->>+G: POST /orders
    par 并行检查
        G->>+R: 校验风险评分
        R-->>-G: score=12
    and 查黑名单
        G->>+D: SELECT blacklist
        D-->>-G: clean
    end
    alt 库存充足
        G->>+D: INSERT order
        D-->>-G: order_id=9527
        G-->>F: 201 Created
    else 库存不足
        G-->>-F: 409 Conflict
    end
    F-->>-U: 展示结果
"#;
        let (crate::types::Diagram::Sequence(diag), _) =
            crate::parser::parse_diagram(input).unwrap()
        else {
            panic!("expected sequence diagram");
        };
        let pos =
            crate::layout::sequence::layout_sequence(&diag, &RenderOptions::default()).unwrap();
        let svg = render_sequence_svg(&pos, "mmd-seq7", &RenderOptions::default());

        let gw_act = pos
            .activations
            .iter()
            .find(|a| a.actor_id == "G")
            .expect("gateway activation");
        let fe_act = pos
            .activations
            .iter()
            .find(|a| a.actor_id == "F")
            .expect("frontend activation");
        let par = pos
            .blocks
            .iter()
            .find(|b| b.block_type == BlockType::Par)
            .expect("par block");
        let alt = pos
            .blocks
            .iter()
            .find(|b| b.block_type == BlockType::Alt)
            .expect("alt block");

        // Pentagon tabs stay strictly left of activation bars!
        assert!(
            par.x + 40.0 <= gw_act.x - 2.0,
            "par tab right ({:.1}) must clear gateway activation left ({:.1})",
            par.x + 40.0,
            gw_act.x
        );
        assert!(
            alt.x + 40.0 <= fe_act.x - 2.0,
            "alt tab right ({:.1}) must clear frontend activation left ({:.1})",
            alt.x + 40.0,
            fe_act.x
        );

        let text_xy_for = |needle: &str| -> (f64, f64) {
            let end = svg
                .find(&format!(">{needle}</text>"))
                .unwrap_or_else(|| panic!("missing {needle} in svg"));
            let start = svg[..end].rfind("<text ").unwrap();
            let frag = &svg[start..end];
            (extract_attr_f64(frag, "x"), extract_attr_f64(frag, "y"))
        };

        let (par_hdr_x, par_hdr_y) = text_xy_for("[并行检查]");
        let (par_div_x, par_div_y) = text_xy_for("[查黑名单]");
        assert!(
            par_hdr_x >= gw_act.x + gw_act.width + 9.5,
            "par header x ({par_hdr_x:.1}) must sit right of gateway activation ({:.1})",
            gw_act.x + gw_act.width
        );
        assert!(
            (par_hdr_x - par_div_x).abs() < 1e-6,
            "par header ({par_hdr_x:.1}) and divider ({par_div_x:.1}) must align vertically"
        );

        let (alt_hdr_x, alt_hdr_y) = text_xy_for("[库存充足]");
        let (alt_div_x, alt_div_y) = text_xy_for("[库存不足]");
        assert!(
            alt_hdr_x >= fe_act.x + fe_act.width + 9.5,
            "alt header x ({alt_hdr_x:.1}) must sit right of frontend activation ({:.1})",
            fe_act.x + fe_act.width
        );
        assert!(
            (alt_hdr_x - alt_div_x).abs() < 1e-6,
            "alt header ({alt_hdr_x:.1}) and divider ({alt_div_x:.1}) must align vertically"
        );

        // Generous vertical clearance (>= 10px center-to-top, >= 24px center-to-arrow)
        // below all 4 header/divider labels above their following messages.
        assert!(pos.messages[2].y - par_hdr_y >= 34.0);
        assert!(pos.messages[4].y - par_div_y >= 34.0);
        assert!(pos.messages[6].y - alt_hdr_y >= 34.0);
        assert!(pos.messages[9].y - alt_div_y >= 34.0);
    }
}
