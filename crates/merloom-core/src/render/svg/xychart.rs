use std::fmt::Write as _;

use crate::text_metrics::{TEXT_BASELINE_SHIFT, escape_xml, measure_text_width};
use crate::theme::{Num, build_style_block, format_num, sanitize_palette, svg_open_tag_with_vars};
use crate::types::{
    AxisLine, AxisTick, AxisTitle, LegendItem, PositionedBar, PositionedLine, PositionedLinePoint,
    PositionedXYChart, RenderOptions, StyleMode, XYSeriesType,
};

use super::{
    push_non_empty, rounded_bottom_open_path, rounded_bottom_rect_path, rounded_left_open_path,
    rounded_left_rect_path, rounded_right_open_path, rounded_right_rect_path,
    rounded_top_open_path, rounded_top_rect_path, series_color_with_palette,
};

const CHART_TITLE_SIZE: f64 = 16.0;
const AXIS_TITLE_SIZE: f64 = 13.0;
const AXIS_LABEL_SIZE: f64 = 12.0;
const LEGEND_FONT_SIZE: f64 = 12.0;
const BAR_RADIUS: f64 = 5.0;
const LINE_WIDTH: f64 = 2.5;
const DOT_RADIUS: f64 = 4.0;

const TIP_FONT_SIZE: f64 = 12.0;
const TIP_HEIGHT: f64 = 26.0;
const TIP_PAD_X: f64 = 10.0;
const TIP_POINTER: f64 = 5.0;

/// Render a positioned XYChart (vertical or horizontal, bar/line/mixed) as a
/// zero-leak scoped SVG with optional pure-CSS hover tooltips.
pub fn render_xychart_svg(
    chart: &PositionedXYChart,
    scope_id: &str,
    options: &RenderOptions,
) -> String {
    let colors = options.colors();
    let palette = sanitize_palette(options.palette.as_deref());
    let interactive = options.interactive();
    let style_mode = options.style_mode();

    let mut parts: Vec<String> = Vec::with_capacity(
        24 + chart.grid_lines.len()
            + chart.x_axis.ticks.len()
            + chart.y_axis.ticks.len()
            + chart.bars.len() * 2
            + chart.lines.len() * 4
            + chart.legend.len() * 2,
    );

    parts.push(svg_open_tag_with_vars(
        scope_id,
        chart.width,
        chart.height,
        &colors,
        options.extended_color_vars(&palette),
        options.transparent(),
        options.aria_label.as_deref(),
    ));
    push_non_empty(
        &mut parts,
        build_style_block(
            scope_id,
            options.font(),
            false,
            style_mode,
            options.embed_font_imports(),
        ),
    );

    // Interactive hover tooltip CSS strictly scoped under `.{scope_id}`; omitted when static or External.
    if style_mode == StyleMode::Scoped && interactive {
        parts.push(build_xychart_interactive_style_block(scope_id));
    }

    // 1. Subtle dashed grid lines
    for grid in &chart.grid_lines {
        push_non_empty(&mut parts, render_grid_line(grid));
    }

    // 2. Bars (flat-bottom fill + open 3-sided stroke, rendered before axes so axis sits razor-flush)
    let mut overlays: Vec<String> = Vec::new();
    for bar in &chart.bars {
        parts.push(render_bar(bar, chart.horizontal, &palette));
        if interactive {
            overlays.push(render_bar_overlay(bar, chart.horizontal, chart.width));
        }
    }

    // 3. Axis lines, optional interior zero baseline, & tick marks
    push_non_empty(&mut parts, render_zero_axis_line(chart));
    push_non_empty(&mut parts, render_axis_line(&chart.x_axis.line, "x"));
    push_non_empty(&mut parts, render_axis_line(&chart.y_axis.line, "y"));
    for tick in &chart.x_axis.ticks {
        parts.push(render_axis_tick(tick));
    }
    for tick in &chart.y_axis.ticks {
        parts.push(render_axis_tick(tick));
    }

    // 4. Lines (subtle shadow + crisp smooth curve) & circular point markers
    for line in &chart.lines {
        if line.points.is_empty() {
            continue;
        }
        parts.push(render_line(line, chart.horizontal, &palette));
        for pt in &line.points {
            if interactive {
                overlays.push(render_dot_overlay(
                    pt,
                    line.color_index,
                    chart.width,
                    &palette,
                ));
            } else {
                parts.push(render_line_dot(pt, line.color_index, &palette));
            }
        }
    }

    // 5. Axis titles
    if let Some(ref title) = chart.x_axis.title {
        parts.push(render_axis_title(title));
    }
    if let Some(ref title) = chart.y_axis.title {
        parts.push(render_axis_title(title));
    }

    // 6. Chart title
    if let Some(ref title) = chart.title {
        parts.push(format!(
            "<text class=\"xychart-title\" x=\"{}\" y=\"{}\" text-anchor=\"middle\" dy=\"{TEXT_BASELINE_SHIFT}\" font-size=\"{}\" font-weight=\"600\" fill=\"var(--_text)\">{}</text>",
            format_num(title.x),
            format_num(title.y),
            format_num(CHART_TITLE_SIZE),
            escape_xml(&title.text),
        ));
    }

    // 7. Compact legend
    for item in &chart.legend {
        parts.push(render_legend_item(item, &palette));
    }

    // 8. Pure-CSS interactive tooltip overlays rendered last so they float above all data
    for overlay in overlays {
        parts.push(overlay);
    }

    parts.push("</svg>".to_string());
    parts.join("\n")
}

fn build_xychart_interactive_style_block(scope_id: &str) -> String {
    format!(
        "<style>\n  \
         .{scope_id} .xychart-tip {{ opacity: 0; pointer-events: none; transition: opacity 0.12s ease; }}\n  \
         .{scope_id} .xychart-tip-bg {{ fill: var(--_text); }}\n  \
         .{scope_id} .xychart-tip-ptr {{ fill: var(--_text); }}\n  \
         .{scope_id} .xychart-tip-text {{ fill: var(--bg); font-size: {}px; font-weight: 500; }}\n  \
         .{scope_id} .xychart-bar-group:hover .xychart-tip,\n  \
         .{scope_id} .xychart-dot-group:hover .xychart-tip {{ opacity: 1; }}\n\
         </style>",
        Num(TIP_FONT_SIZE),
    )
}

fn bar_fill_css(color_index: usize, palette: &[String]) -> String {
    let base = series_color_with_palette(color_index, palette);
    format!("color-mix(in srgb, var(--bg) 72%, {base} 28%)")
}

fn render_grid_line(grid: &AxisLine) -> String {
    if (grid.x2 - grid.x1).hypot(grid.y2 - grid.y1) < 1e-4 {
        return String::new();
    }
    format!(
        "<line class=\"xychart-grid\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"color-mix(in srgb, var(--fg) 15%, transparent)\" stroke-width=\"1\" stroke-dasharray=\"4 4\" opacity=\"0.9\" />",
        format_num(grid.x1),
        format_num(grid.y1),
        format_num(grid.x2),
        format_num(grid.y2),
    )
}

fn find_zero_coord(ticks: &[AxisTick], horizontal: bool) -> Option<f64> {
    let mut best_neg: Option<(f64, f64)> = None;
    let mut best_pos: Option<(f64, f64)> = None;
    for tick in ticks {
        let Ok(v) = tick.label.trim().parse::<f64>() else {
            continue;
        };
        if !v.is_finite() {
            continue;
        }
        let coord = if horizontal { tick.x } else { tick.y };
        if !coord.is_finite() {
            continue;
        }
        if v.abs() < 1e-6 {
            return Some(coord);
        }
        if v < 0.0 {
            if best_neg.is_none_or(|(prev_v, _)| v > prev_v) {
                best_neg = Some((v, coord));
            }
        } else if best_pos.is_none_or(|(prev_v, _)| v < prev_v) {
            best_pos = Some((v, coord));
        }
    }
    if let (Some((v1, c1)), Some((v2, c2))) = (best_neg, best_pos) {
        let t = (0.0 - v1) / (v2 - v1);
        return Some(c1 + t * (c2 - c1));
    }
    None
}

fn render_zero_axis_line(chart: &PositionedXYChart) -> String {
    let plot = &chart.plot_area;
    if chart.horizontal {
        let Some(zero_x) = find_zero_coord(&chart.x_axis.ticks, true) else {
            return String::new();
        };
        if zero_x > plot.x + 1.0 && zero_x < plot.x + plot.width - 1.0 {
            format!(
                "<line class=\"xychart-axis xychart-zero-axis\" x1=\"{fx}\" y1=\"{}\" x2=\"{fx}\" y2=\"{}\" stroke=\"var(--_line)\" stroke-width=\"1.25\" />",
                format_num(plot.y),
                format_num(plot.y + plot.height),
                fx = format_num(zero_x),
            )
        } else {
            String::new()
        }
    } else {
        let Some(zero_y) = find_zero_coord(&chart.y_axis.ticks, false) else {
            return String::new();
        };
        if zero_y > plot.y + 1.0 && zero_y < plot.y + plot.height - 1.0 {
            format!(
                "<line class=\"xychart-axis xychart-zero-axis\" x1=\"{}\" y1=\"{fy}\" x2=\"{}\" y2=\"{fy}\" stroke=\"var(--_line)\" stroke-width=\"1.25\" />",
                format_num(plot.x),
                format_num(plot.x + plot.width),
                fy = format_num(zero_y),
            )
        } else {
            String::new()
        }
    }
}

fn render_axis_line(line: &AxisLine, axis_name: &str) -> String {
    if (line.x2 - line.x1).hypot(line.y2 - line.y1) < 1e-4 {
        return String::new();
    }
    format!(
        "<line class=\"xychart-axis xychart-axis-{axis_name}\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"var(--_node-stroke)\" stroke-width=\"1.25\" />",
        format_num(line.x1),
        format_num(line.y1),
        format_num(line.x2),
        format_num(line.y2),
    )
}

fn render_axis_tick(tick: &AxisTick) -> String {
    let mut parts = Vec::with_capacity(2);
    if (tick.tx - tick.x).hypot(tick.ty - tick.y) > 0.1 {
        parts.push(format!(
            "<line class=\"xychart-tick\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"var(--_node-stroke)\" stroke-width=\"1\" />",
            format_num(tick.x),
            format_num(tick.y),
            format_num(tick.tx),
            format_num(tick.ty),
        ));
    }
    parts.push(format!(
        "<text class=\"xychart-label\" x=\"{}\" y=\"{}\" text-anchor=\"{}\" dy=\"{TEXT_BASELINE_SHIFT}\" font-size=\"{}\" font-weight=\"400\" fill=\"var(--_text-muted)\">{}</text>",
        format_num(tick.label_x),
        format_num(tick.label_y),
        tick.text_anchor.as_str(),
        format_num(AXIS_LABEL_SIZE),
        escape_xml(&tick.label),
    ));
    parts.join("\n")
}

fn render_axis_title(title: &AxisTitle) -> String {
    let transform = match title.rotate {
        Some(deg) if deg.abs() > 1e-6 => format!(
            " transform=\"rotate({},{},{})\"",
            format_num(deg),
            format_num(title.x),
            format_num(title.y),
        ),
        _ => String::new(),
    };
    format!(
        "<text class=\"xychart-axis-title\" x=\"{}\" y=\"{}\" text-anchor=\"middle\"{transform} dy=\"{TEXT_BASELINE_SHIFT}\" font-size=\"{}\" font-weight=\"500\" fill=\"var(--_text-sec)\">{}</text>",
        format_num(title.x),
        format_num(title.y),
        format_num(AXIS_TITLE_SIZE),
        escape_xml(&title.text),
    )
}

fn render_bar(bar: &PositionedBar, horizontal: bool, palette: &[String]) -> String {
    let (fill_d, stroke_d) = match (horizontal, bar.value < 0.0) {
        (false, false) => (
            rounded_top_rect_path(bar.x, bar.y, bar.width, bar.height, BAR_RADIUS),
            rounded_top_open_path(bar.x, bar.y, bar.width, bar.height, BAR_RADIUS),
        ),
        (false, true) => (
            rounded_bottom_rect_path(bar.x, bar.y, bar.width, bar.height, BAR_RADIUS),
            rounded_bottom_open_path(bar.x, bar.y, bar.width, bar.height, BAR_RADIUS),
        ),
        (true, false) => (
            rounded_right_rect_path(bar.x, bar.y, bar.width, bar.height, BAR_RADIUS),
            rounded_right_open_path(bar.x, bar.y, bar.width, bar.height, BAR_RADIUS),
        ),
        (true, true) => (
            rounded_left_rect_path(bar.x, bar.y, bar.width, bar.height, BAR_RADIUS),
            rounded_left_open_path(bar.x, bar.y, bar.width, bar.height, BAR_RADIUS),
        ),
    };
    let has_extent = bar.width > 0.25 && bar.height > 0.25;
    let color = series_color_with_palette(bar.color_index, palette);
    let fill = bar_fill_css(bar.color_index, palette);
    let label_attr = match bar.label.as_deref().filter(|s| !s.is_empty()) {
        Some(l) => format!(" data-label=\"{}\"", escape_xml(l)),
        None => String::new(),
    };
    let fill_el = format!(
        "<path class=\"xychart-bar xychart-color-{}\" d=\"{fill_d}\" fill=\"{fill}\" stroke=\"none\" data-value=\"{}\"{label_attr} />",
        bar.color_index,
        format_num(bar.value),
    );
    if has_extent && !stroke_d.is_empty() {
        format!(
            "{fill_el}\n<path class=\"xychart-bar-stroke xychart-color-{}\" d=\"{stroke_d}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"1.5\" stroke-linejoin=\"round\" />",
            bar.color_index,
        )
    } else {
        fill_el
    }
}

fn render_bar_overlay(bar: &PositionedBar, horizontal: bool, chart_width: f64) -> String {
    let val_str = format_num(bar.value);
    let tip_text = match bar.label.as_deref().filter(|s| !s.is_empty()) {
        Some(l) => format!("{l}: {val_str}"),
        None => val_str,
    };
    let (anchor_x, anchor_y) = match (horizontal, bar.value < 0.0) {
        (true, true) => (bar.x, bar.y),
        (true, false) => (bar.x + bar.width, bar.y),
        (false, true) => (bar.x + bar.width * 0.5, bar.y + bar.height),
        (false, false) => (bar.x + bar.width * 0.5, bar.y),
    };
    let tip = render_tooltip(anchor_x, anchor_y, &tip_text, chart_width);
    format!(
        "<g class=\"xychart-bar-group\"><rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"transparent\" /><title>{}</title>{tip}</g>",
        format_num(bar.x),
        format_num(bar.y),
        format_num(bar.width.max(4.0)),
        format_num(bar.height.max(4.0)),
        escape_xml(&tip_text),
    )
}

fn render_line(line: &PositionedLine, horizontal: bool, palette: &[String]) -> String {
    let d = smooth_spline_path(&line.points, horizontal);
    if d.is_empty() {
        return String::new();
    }
    let color = series_color_with_palette(line.color_index, palette);
    format!(
        "<path class=\"xychart-line-shadow xychart-color-{idx}\" d=\"{d}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"5\" stroke-linecap=\"round\" stroke-linejoin=\"round\" opacity=\"0.12\" transform=\"translate(0,2)\" />\n<path class=\"xychart-line xychart-color-{idx}\" d=\"{d}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"{}\" stroke-linecap=\"round\" stroke-linejoin=\"round\" />",
        format_num(LINE_WIDTH),
        idx = line.color_index,
    )
}

fn render_line_dot(pt: &PositionedLinePoint, color_index: usize, palette: &[String]) -> String {
    let color = series_color_with_palette(color_index, palette);
    let label_attr = match pt.label.as_deref().filter(|s| !s.is_empty()) {
        Some(l) => format!(" data-label=\"{}\"", escape_xml(l)),
        None => String::new(),
    };
    format!(
        "<circle class=\"xychart-dot xychart-color-{color_index}\" cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{color}\" stroke=\"var(--bg)\" stroke-width=\"1.75\" data-value=\"{}\"{label_attr} />",
        format_num(pt.x),
        format_num(pt.y),
        format_num(DOT_RADIUS),
        format_num(pt.value),
    )
}

fn render_dot_overlay(
    pt: &PositionedLinePoint,
    color_index: usize,
    chart_width: f64,
    palette: &[String],
) -> String {
    let val_str = format_num(pt.value);
    let tip_text = match pt.label.as_deref().filter(|s| !s.is_empty()) {
        Some(l) => format!("{l}: {val_str}"),
        None => val_str,
    };
    let label_attr = match pt.label.as_deref().filter(|s| !s.is_empty()) {
        Some(l) => format!(" data-label=\"{}\"", escape_xml(l)),
        None => String::new(),
    };
    let tip = render_tooltip(pt.x, pt.y - DOT_RADIUS, &tip_text, chart_width);
    let color = series_color_with_palette(color_index, palette);
    format!(
        "<g class=\"xychart-dot-group\"><circle cx=\"{fx}\" cy=\"{fy}\" r=\"12\" fill=\"transparent\" /><circle class=\"xychart-dot xychart-color-{color_index}\" cx=\"{fx}\" cy=\"{fy}\" r=\"{}\" fill=\"{color}\" stroke=\"var(--bg)\" stroke-width=\"1.75\" data-value=\"{}\"{label_attr} /><title>{}</title>{tip}</g>",
        format_num(DOT_RADIUS),
        format_num(pt.value),
        escape_xml(&tip_text),
        fx = format_num(pt.x),
        fy = format_num(pt.y),
    )
}

fn render_tooltip(anchor_x: f64, anchor_y: f64, text: &str, chart_width: f64) -> String {
    let text_w = measure_text_width(text, TIP_FONT_SIZE, 500);
    let bg_w = text_w + TIP_PAD_X * 2.0;
    let bg_h = TIP_HEIGHT;
    let tip_y = (anchor_y - 8.0 - bg_h - TIP_POINTER).max(4.0);
    let max_x = (chart_width - bg_w - 4.0).max(4.0);
    let bg_x = (anchor_x - bg_w * 0.5).clamp(4.0, max_x);
    let ptr_x = anchor_x.clamp(bg_x + TIP_POINTER + 2.0, bg_x + bg_w - TIP_POINTER - 2.0);
    let ptr_y = tip_y + bg_h;

    format!(
        "<rect class=\"xychart-tip xychart-tip-bg\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"6\" ry=\"6\" fill=\"var(--_text)\" /><polygon class=\"xychart-tip xychart-tip-ptr\" points=\"{},{} {},{} {},{}\" fill=\"var(--_text)\" /><text class=\"xychart-tip xychart-tip-text\" x=\"{}\" y=\"{}\" text-anchor=\"middle\" dy=\"{TEXT_BASELINE_SHIFT}\" font-size=\"{}\" font-weight=\"500\" fill=\"var(--bg)\">{}</text>",
        format_num(bg_x),
        format_num(tip_y),
        format_num(bg_w),
        format_num(bg_h),
        format_num(ptr_x - TIP_POINTER),
        format_num(ptr_y),
        format_num(ptr_x + TIP_POINTER),
        format_num(ptr_y),
        format_num(ptr_x),
        format_num(ptr_y + TIP_POINTER),
        format_num(bg_x + bg_w * 0.5),
        format_num(tip_y + bg_h * 0.5),
        format_num(TIP_FONT_SIZE),
        escape_xml(text),
    )
}

fn render_legend_item(item: &LegendItem, palette: &[String]) -> String {
    let swatch_w = match item.series_type {
        XYSeriesType::Bar => 14.0,
        XYSeriesType::Line => 18.0,
    };
    let swatch_h = 12.0;
    let gap = 6.0;
    let color = series_color_with_palette(item.color_index, palette);

    let swatch = match item.series_type {
        XYSeriesType::Bar => format!(
            "<rect class=\"xychart-bar xychart-color-{}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"3\" ry=\"3\" fill=\"{}\" stroke=\"{color}\" stroke-width=\"1.5\" />",
            item.color_index,
            format_num(item.x),
            format_num(item.y - swatch_h * 0.5),
            format_num(swatch_w),
            format_num(swatch_h),
            bar_fill_css(item.color_index, palette),
        ),
        XYSeriesType::Line => format!(
            "<line class=\"xychart-legend-line xychart-color-{idx}\" x1=\"{}\" y1=\"{fy}\" x2=\"{}\" y2=\"{fy}\" stroke=\"{color}\" stroke-width=\"{}\" stroke-linecap=\"round\" /><circle cx=\"{}\" cy=\"{fy}\" r=\"3\" fill=\"{color}\" stroke=\"var(--bg)\" stroke-width=\"1.25\" />",
            format_num(item.x),
            format_num(item.x + swatch_w),
            format_num(LINE_WIDTH),
            format_num(item.x + swatch_w * 0.5),
            fy = format_num(item.y),
            idx = item.color_index,
        ),
    };

    format!(
        "<g class=\"xychart-legend-item\">{swatch}<text class=\"xychart-label\" x=\"{}\" y=\"{}\" text-anchor=\"start\" dy=\"{TEXT_BASELINE_SHIFT}\" font-size=\"{}\" font-weight=\"400\" fill=\"var(--_text-sec)\">{}</text></g>",
        format_num(item.x + swatch_w + gap),
        format_num(item.y),
        format_num(LEGEND_FONT_SIZE),
        escape_xml(&item.label),
    )
}

/// Monotone cubic Hermite spline (Fritsch-Carlson) for smooth, overshoot-free
/// curves across both vertical (`y(x)`) and horizontal (`x(y)`) line series.
fn smooth_spline_path(points: &[PositionedLinePoint], horizontal: bool) -> String {
    let n = points.len();
    if n == 0 {
        return String::new();
    }
    if n == 1 {
        return format!("M{},{}", format_num(points[0].x), format_num(points[0].y));
    }
    if n == 2 {
        return format!(
            "M{},{} L{},{}",
            format_num(points[0].x),
            format_num(points[0].y),
            format_num(points[1].x),
            format_num(points[1].y),
        );
    }

    // Extract independent coordinate `t` and dependent value `v`.
    let t: Vec<f64> = points
        .iter()
        .map(|p| if horizontal { p.y } else { p.x })
        .collect();
    let v: Vec<f64> = points
        .iter()
        .map(|p| if horizontal { p.x } else { p.y })
        .collect();

    // Verify strictly increasing independent axis; otherwise fall back to clean polyline.
    let monotonic = t.windows(2).all(|w| w[1] - w[0] > 1e-6);
    if !monotonic {
        let mut d = String::with_capacity(points.len() * 16);
        let _ = write!(d, "M{},{}", Num(points[0].x), Num(points[0].y));
        for p in &points[1..] {
            let _ = write!(d, " L{},{}", Num(p.x), Num(p.y));
        }
        return d;
    }

    let mut h = Vec::with_capacity(n - 1);
    let mut delta = Vec::with_capacity(n - 1);
    for i in 0..n - 1 {
        let hi = t[i + 1] - t[i];
        h.push(hi);
        delta.push((v[i + 1] - v[i]) / hi);
    }

    let mut m = vec![0.0; n];
    m[0] = delta[0];
    m[n - 1] = delta[n - 2];
    for i in 1..n - 1 {
        if delta[i - 1] * delta[i] <= 0.0 {
            m[i] = 0.0;
        } else {
            let w1 = 2.0 * h[i] + h[i - 1];
            let w2 = h[i] + 2.0 * h[i - 1];
            m[i] = (w1 + w2) / (w1 / delta[i - 1] + w2 / delta[i]);
        }
    }

    // Clamp endpoint tangents to prevent overshoot.
    for i in 0..n - 1 {
        if delta[i].abs() < 1e-12 {
            m[i] = 0.0;
            m[i + 1] = 0.0;
        } else {
            let alpha = m[i] / delta[i];
            let beta = m[i + 1] / delta[i];
            let sq = alpha * alpha + beta * beta;
            if sq > 9.0 {
                let scale = 3.0 / sq.sqrt();
                m[i] = scale * alpha * delta[i];
                m[i + 1] = scale * beta * delta[i];
            }
        }
    }

    let mut d = String::with_capacity(n * 42);
    let _ = write!(d, "M{},{}", Num(points[0].x), Num(points[0].y));
    for i in 0..n - 1 {
        let seg = h[i] / 3.0;
        let t1 = t[i] + seg;
        let v1 = v[i] + m[i] * seg;
        let t2 = t[i + 1] - seg;
        let v2 = v[i + 1] - m[i + 1] * seg;
        let (cp1x, cp1y, cp2x, cp2y) = if horizontal {
            (v1, t1, v2, t2)
        } else {
            (t1, v1, t2, v2)
        };
        let _ = write!(
            d,
            " C{},{} {},{} {},{}",
            Num(cp1x),
            Num(cp1y),
            Num(cp2x),
            Num(cp2y),
            Num(points[i + 1].x),
            Num(points[i + 1].y),
        );
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{PlotArea, PositionedAxis, PositionedTitle, TextAnchor};

    fn sample_xychart(horizontal: bool) -> PositionedXYChart {
        PositionedXYChart {
            width: 680.0,
            height: 420.0,
            horizontal,
            title: Some(PositionedTitle {
                text: "Latency & Throughput".to_string(),
                x: 340.0,
                y: 28.0,
            }),
            x_axis: PositionedAxis {
                title: Some(AxisTitle {
                    text: "Quarter".to_string(),
                    x: 360.0,
                    y: 400.0,
                    rotate: None,
                }),
                ticks: vec![
                    AxisTick {
                        label: "Q1".to_string(),
                        x: 160.0,
                        y: 350.0,
                        tx: 160.0,
                        ty: 354.0,
                        label_x: 160.0,
                        label_y: 368.0,
                        text_anchor: TextAnchor::Middle,
                    },
                    AxisTick {
                        label: "Q2".to_string(),
                        x: 320.0,
                        y: 350.0,
                        tx: 320.0,
                        ty: 354.0,
                        label_x: 320.0,
                        label_y: 368.0,
                        text_anchor: TextAnchor::Middle,
                    },
                    AxisTick {
                        label: "Q3".to_string(),
                        x: 480.0,
                        y: 350.0,
                        tx: 480.0,
                        ty: 354.0,
                        label_x: 480.0,
                        label_y: 368.0,
                        text_anchor: TextAnchor::Middle,
                    },
                ],
                line: AxisLine {
                    x1: 80.0,
                    y1: 350.0,
                    x2: 640.0,
                    y2: 350.0,
                },
            },
            y_axis: PositionedAxis {
                title: Some(AxisTitle {
                    text: "Requests (k)".to_string(),
                    x: 24.0,
                    y: 210.0,
                    rotate: Some(-90.0),
                }),
                ticks: vec![AxisTick {
                    label: "100".to_string(),
                    x: 80.0,
                    y: 100.0,
                    tx: 76.0,
                    ty: 100.0,
                    label_x: 68.0,
                    label_y: 100.0,
                    text_anchor: TextAnchor::End,
                }],
                line: AxisLine {
                    x1: 80.0,
                    y1: 80.0,
                    x2: 80.0,
                    y2: 350.0,
                },
            },
            plot_area: PlotArea {
                x: 80.0,
                y: 80.0,
                width: 560.0,
                height: 270.0,
            },
            bars: vec![
                PositionedBar {
                    x: 140.0,
                    y: 200.0,
                    width: 40.0,
                    height: 150.0,
                    value: 60.0,
                    label: Some("Q1".to_string()),
                    series_index: 0,
                    color_index: 0,
                },
                PositionedBar {
                    x: 300.0,
                    y: 140.0,
                    width: 40.0,
                    height: 210.0,
                    value: 85.0,
                    label: Some("Q2".to_string()),
                    series_index: 0,
                    color_index: 0,
                },
            ],
            lines: vec![PositionedLine {
                points: vec![
                    PositionedLinePoint {
                        x: 160.0,
                        y: 220.0,
                        value: 52.0,
                        label: Some("Q1".to_string()),
                    },
                    PositionedLinePoint {
                        x: 320.0,
                        y: 160.0,
                        value: 78.0,
                        label: Some("Q2".to_string()),
                    },
                    PositionedLinePoint {
                        x: 480.0,
                        y: 110.0,
                        value: 96.0,
                        label: Some("Q3".to_string()),
                    },
                ],
                series_index: 0,
                color_index: 1,
            }],
            grid_lines: vec![AxisLine {
                x1: 80.0,
                y1: 100.0,
                x2: 640.0,
                y2: 100.0,
            }],
            legend: vec![
                LegendItem {
                    label: "Bar 1".to_string(),
                    x: 240.0,
                    y: 54.0,
                    series_type: XYSeriesType::Bar,
                    series_index: 0,
                    color_index: 0,
                },
                LegendItem {
                    label: "Line 1".to_string(),
                    x: 340.0,
                    y: 54.0,
                    series_type: XYSeriesType::Line,
                    series_index: 0,
                    color_index: 1,
                },
            ],
        }
    }

    #[test]
    fn renders_xychart_scoped_css_interactive_tooltips_and_no_script() {
        let chart = sample_xychart(false);
        let opts = RenderOptions {
            interactive: Some(true),
            ..Default::default()
        };
        let svg = render_xychart_svg(&chart, "mmd-xy01", &opts);

        assert!(svg.starts_with("<svg "));
        assert!(svg.ends_with("</svg>"));
        assert!(svg.contains(".mmd-xy01 {"));
        assert!(svg.contains(".mmd-xy01 .xychart-tip"));
        assert!(!svg.contains("\n  svg {"));
        assert!(!svg.contains("<script"));
        assert!(!svg.contains("fonts.googleapis.com"));
        assert!(svg.contains("Latency &amp; Throughput"));
        assert!(svg.contains(r#"transform="rotate(-90,24,210)""#));
        assert!(svg.contains(" C")); // smooth cubic spline
        assert!(svg.contains("xychart-bar-group"));
        assert!(svg.contains("xychart-dot-group"));

        // Verify every selector line inside <style> blocks is strictly scoped under `.mmd-xy01`.
        for block in svg.split("<style>").skip(1) {
            let css = block.split("</style>").next().unwrap_or("");
            for line in css.lines() {
                let trimmed = line.trim();
                if trimmed.contains('{') && !trimmed.starts_with("@import") {
                    assert!(
                        trimmed.starts_with(".mmd-xy01"),
                        "unscoped CSS selector in xychart: {trimmed}"
                    );
                }
            }
        }
    }

    #[test]
    fn external_mode_omits_all_style_blocks_but_keeps_inline_colors() {
        let chart = sample_xychart(true);
        let opts = RenderOptions {
            style_mode: Some(StyleMode::External),
            interactive: Some(true),
            ..Default::default()
        };
        let svg = render_xychart_svg(&chart, "mmd-xyext", &opts);
        assert!(!svg.contains("<style>"));
        assert!(svg.contains("var(--accent, #3b82f6)"));
        assert!(svg.contains("#e07a5f"));

        let non_interactive = render_xychart_svg(&chart, "mmd-xystatic", &RenderOptions::default());
        assert!(non_interactive.contains(".mmd-xystatic {"));
        assert_eq!(non_interactive.matches("<style>").count(), 1);
        assert!(!non_interactive.contains("xychart-tip"));
        assert!(!non_interactive.contains("--xychart-color-"));

        let font_opts = RenderOptions {
            embed_font_imports: Some(true),
            ..Default::default()
        };
        let svg_fonts = render_xychart_svg(&chart, "mmd-xyfnt", &font_opts);
        assert!(svg_fonts.contains("fonts.googleapis.com"));
    }

    #[test]
    fn bars_use_unstroked_fill_plus_open_three_sided_stroke_and_crisp_grid_and_dots() {
        for horizontal in [false, true] {
            let chart = sample_xychart(horizontal);
            let svg = render_xychart_svg(&chart, "mmd-xybar", &RenderOptions::default());

            // Filled bar path has stroke="none"
            assert!(svg.contains(r#"class="xychart-bar xychart-color-0""#));
            assert!(svg.contains(r#"stroke="none" data-value="60""#));

            // Open 3-sided stroke path omits closing Z so baseline has zero double stroke
            let stroke_line = svg
                .lines()
                .find(|l| l.contains(r#"class="xychart-bar-stroke xychart-color-0""#))
                .expect("missing open bar stroke path");
            assert!(stroke_line.contains(r#"fill="none""#));
            let d_start = stroke_line.find("d=\"").unwrap() + 3;
            let d_end = stroke_line[d_start..].find('"').unwrap() + d_start;
            let stroke_d = &stroke_line[d_start..d_end];
            assert!(
                !stroke_d.ends_with('Z'),
                "bar stroke path must remain open on axis baseline: {stroke_d}"
            );

            // Grid line clarity & gem-like line dots
            assert!(svg.contains(r#"stroke="color-mix(in srgb, var(--fg) 15%, transparent)""#));
            assert!(svg.contains(r#"opacity="0.9""#));
            assert!(svg.contains(r#"r="4" fill="#));
            assert!(svg.contains(r#"stroke="var(--bg)" stroke-width="1.75""#));
        }
    }

    #[test]
    fn negative_bars_round_free_value_end_and_emit_zero_axis_baseline() {
        // 1. Vertical chart spanning -50 to +50 (with explicit 0 tick at y = 215)
        let mut v_chart = sample_xychart(false);
        v_chart.y_axis.ticks = vec![
            AxisTick {
                label: "-50".to_string(),
                x: 80.0,
                y: 350.0,
                tx: 76.0,
                ty: 350.0,
                label_x: 68.0,
                label_y: 350.0,
                text_anchor: TextAnchor::End,
            },
            AxisTick {
                label: "0".to_string(),
                x: 80.0,
                y: 215.0,
                tx: 76.0,
                ty: 215.0,
                label_x: 68.0,
                label_y: 215.0,
                text_anchor: TextAnchor::End,
            },
            AxisTick {
                label: "50".to_string(),
                x: 80.0,
                y: 80.0,
                tx: 76.0,
                ty: 80.0,
                label_x: 68.0,
                label_y: 80.0,
                text_anchor: TextAnchor::End,
            },
        ];
        v_chart.bars = vec![PositionedBar {
            x: 140.0,
            y: 215.0,
            width: 40.0,
            height: 85.0,
            value: -31.5,
            label: Some("Q1".to_string()),
            series_index: 0,
            color_index: 0,
        }];
        let opts_interactive = RenderOptions {
            interactive: Some(true),
            ..Default::default()
        };
        let v_svg = render_xychart_svg(&v_chart, "mmd-xynegv", &opts_interactive);

        // Vertical negative bar: Q control points at bar.y + bar.height = 300, open stroke endpoints at bar.y = 215
        let v_stroke_line = v_svg
            .lines()
            .find(|l| l.contains(r#"class="xychart-bar-stroke xychart-color-0""#))
            .expect("missing vertical negative bar stroke path");
        assert!(
            v_stroke_line.contains("Q140,300 ") && v_stroke_line.contains("Q180,300 "),
            "expected Q control points at y + height (300): {v_stroke_line}"
        );
        assert!(
            v_stroke_line.contains(r#"d="M140,215 "#) && v_stroke_line.contains(r#" L180,215""#),
            "expected open stroke endpoints at bar.y (215): {v_stroke_line}"
        );
        // Tooltip anchored at free bottom end (160, 300) -> pointer tip at (160, 292)
        assert!(
            v_svg.contains("155,287 165,287 160,292"),
            "expected vertical negative bar tooltip pointer anchored at bottom free end: {v_svg}"
        );
        assert!(
            v_svg.contains(
                r#"<line class="xychart-axis xychart-zero-axis" x1="80" y1="215" x2="640" y2="215" stroke="var(--_line)" stroke-width="1.25" />"#
            ),
            "expected vertical zero baseline axis: {v_svg}"
        );

        // Interpolated zero axis when no explicit "0" tick exists (-30 at y=350, +30 at y=80 -> zero at y=215)
        v_chart.y_axis.ticks.remove(1);
        v_chart.y_axis.ticks[0].label = "-30".to_string();
        v_chart.y_axis.ticks[1].label = "30".to_string();
        let v_interp_svg = render_xychart_svg(&v_chart, "mmd-xynegi", &RenderOptions::default());
        assert!(v_interp_svg.contains(
            r#"<line class="xychart-axis xychart-zero-axis" x1="80" y1="215" x2="640" y2="215""#
        ));

        // Zero tick right on the bottom boundary (y=350 == plot.y + plot.height) must NOT emit xychart-zero-axis
        let mut boundary_chart = sample_xychart(false);
        boundary_chart.y_axis.ticks.push(AxisTick {
            label: "0".to_string(),
            x: 80.0,
            y: 350.0,
            tx: 76.0,
            ty: 350.0,
            label_x: 68.0,
            label_y: 350.0,
            text_anchor: TextAnchor::End,
        });
        let boundary_svg =
            render_xychart_svg(&boundary_chart, "mmd-xybnd", &RenderOptions::default());
        assert!(!boundary_svg.contains("xychart-zero-axis"));

        // 2. Horizontal chart spanning -50 to +50 (zero at x = 360)
        let mut h_chart = sample_xychart(true);
        h_chart.x_axis.ticks = vec![
            AxisTick {
                label: "-50".to_string(),
                x: 80.0,
                y: 350.0,
                tx: 80.0,
                ty: 354.0,
                label_x: 80.0,
                label_y: 368.0,
                text_anchor: TextAnchor::Middle,
            },
            AxisTick {
                label: "50".to_string(),
                x: 640.0,
                y: 350.0,
                tx: 640.0,
                ty: 354.0,
                label_x: 640.0,
                label_y: 368.0,
                text_anchor: TextAnchor::Middle,
            },
        ];
        h_chart.bars = vec![PositionedBar {
            x: 240.0,
            y: 120.0,
            width: 120.0,
            height: 30.0,
            value: -21.0,
            label: Some("Q1".to_string()),
            series_index: 0,
            color_index: 0,
        }];
        let h_svg = render_xychart_svg(&h_chart, "mmd-xynegh", &opts_interactive);

        // Horizontal negative bar: Q control points at bar.x = 240, open stroke endpoints at bar.x + bar.width = 360
        let h_stroke_line = h_svg
            .lines()
            .find(|l| l.contains(r#"class="xychart-bar-stroke xychart-color-0""#))
            .expect("missing horizontal negative bar stroke path");
        assert!(
            h_stroke_line.contains("Q240,120 ") && h_stroke_line.contains("Q240,150 "),
            "expected Q control points at bar.x (240): {h_stroke_line}"
        );
        assert!(
            h_stroke_line.contains(r#"d="M360,120 "#) && h_stroke_line.contains(r#" L360,150""#),
            "expected open stroke endpoints at bar.x + bar.width (360): {h_stroke_line}"
        );
        // Tooltip anchored at free left end (240, 120) -> pointer tip at (240, 112)
        assert!(
            h_svg.contains("235,107 245,107 240,112"),
            "expected horizontal negative bar tooltip pointer anchored at left free end: {h_svg}"
        );
        assert!(
            h_svg.contains(
                r#"<line class="xychart-axis xychart-zero-axis" x1="360" y1="80" x2="360" y2="350" stroke="var(--_line)" stroke-width="1.25" />"#
            ),
            "expected horizontal zero baseline axis: {h_svg}"
        );

        // Line legend swatch renders at 18px wide (340..358, dot centered at 349, text at 364)
        assert!(h_svg.contains(r#"x1="340" y1="54" x2="358" y2="54""#));
        assert!(h_svg.contains(r#"cx="349" cy="54" r="3""#));
    }
}
