use std::f64::consts::{PI, TAU};

use crate::layout::pie::format_pie_percentage;
use crate::text_metrics::{TEXT_BASELINE_SHIFT, escape_xml};
use crate::theme::{build_style_block, format_num, sanitize_palette, svg_open_tag_with_vars};
use crate::types::{
    PositionedPieChart, PositionedPieLegendItem, PositionedPieSlice, RenderOptions,
};

use super::{push_non_empty, series_color_with_palette};

const PIE_TITLE_SIZE: f64 = 16.0;
const PIE_SLICE_LABEL_SIZE: f64 = 12.0;
const PIE_LEGEND_FONT_SIZE: f64 = 12.0;
const PIE_SWATCH_SIZE: f64 = 12.0;
const MIN_LABEL_PERCENTAGE: f64 = 5.0;

/// Render a positioned pie chart as a standalone, zero-leak scoped SVG.
pub fn render_pie_svg(
    chart: &PositionedPieChart,
    scope_id: &str,
    options: &RenderOptions,
) -> String {
    let colors = options.colors();
    let palette = sanitize_palette(options.palette.as_deref());

    let mut parts: Vec<String> =
        Vec::with_capacity(8 + chart.slices.len() * 2 + chart.legend.len());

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
            options.style_mode(),
            options.embed_font_imports(),
        ),
    );

    // 1. Centered bold title
    if let Some(ref title) = chart.title {
        parts.push(format!(
            "<text class=\"pie-title\" x=\"{}\" y=\"{}\" text-anchor=\"middle\" dy=\"{TEXT_BASELINE_SHIFT}\" font-size=\"{}\" font-weight=\"600\" fill=\"var(--_text)\">{}</text>",
            format_num(title.x),
            format_num(title.y),
            format_num(PIE_TITLE_SIZE),
            escape_xml(&title.text),
        ));
    }

    // 2. Pie slices (arc paths, with 100% single-slice circle fallback and adaptive
    //    divider stroke width so narrow wedges stay crisp all the way to the center)
    let min_pct = chart
        .slices
        .iter()
        .map(|s| s.percentage)
        .fold(100.0_f64, f64::min);
    let slice_stroke_w = if min_pct < 5.0 {
        1.15
    } else if min_pct < 10.0 {
        1.5
    } else {
        2.0
    };
    let is_single_full = chart.slices.len() == 1;
    for slice in &chart.slices {
        parts.push(render_slice(
            chart,
            slice,
            is_single_full,
            slice_stroke_w,
            &palette,
        ));
    }

    // 3. Slice percentage labels rendered above slice dividers (for slices >= 5%)
    for slice in &chart.slices {
        if slice.percentage >= MIN_LABEL_PERCENTAGE {
            parts.push(render_slice_label(chart, slice, is_single_full));
        }
    }

    // 4. Right-hand legend with color swatches + label + percentage (and raw value if show_data)
    for item in &chart.legend {
        parts.push(render_legend_item(item, chart.show_data, &palette));
    }

    parts.push("</svg>".to_string());
    parts.join("\n")
}

/// Mix series color slightly toward `--fg` so slice fills stay rich on light themes
/// and luminous on dark themes, guaranteeing strong contrast for `var(--bg)` slice labels.
fn slice_fill_css(color_index: usize, palette: &[String]) -> String {
    let base = series_color_with_palette(color_index, palette);
    format!("color-mix(in srgb, {base} 82%, var(--fg) 18%)")
}

fn render_slice(
    chart: &PositionedPieChart,
    slice: &PositionedPieSlice,
    is_single_full: bool,
    slice_stroke_w: f64,
    palette: &[String],
) -> String {
    let sweep = (slice.end_angle - slice.start_angle).abs();
    let fill = slice_fill_css(slice.color_index, palette);
    let pct_str = format_pie_percentage(slice.percentage);
    let val_str = format_num(slice.value);
    let tooltip = if chart.show_data {
        escape_xml(&format!("{}: {} ({})", slice.label, val_str, pct_str))
    } else {
        escape_xml(&format!("{}: {}", slice.label, pct_str))
    };

    let shape = if is_single_full || sweep >= TAU - 1e-4 {
        format!(
            "<circle class=\"pie-slice\" cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{fill}\" stroke=\"none\" data-label=\"{}\" data-value=\"{val_str}\" data-percentage=\"{pct_str}\" />",
            format_num(chart.cx),
            format_num(chart.cy),
            format_num(chart.radius),
            escape_xml(&slice.label),
        )
    } else {
        let r = chart.radius;
        let x1 = chart.cx + r * slice.start_angle.cos();
        let y1 = chart.cy + r * slice.start_angle.sin();
        let x2 = chart.cx + r * slice.end_angle.cos();
        let y2 = chart.cy + r * slice.end_angle.sin();
        let large_arc = if sweep > PI { 1 } else { 0 };
        let fr = format_num(r);
        let d = format!(
            "M{},{} L{},{} A{fr},{fr} 0 {large_arc} 1 {},{} Z",
            format_num(chart.cx),
            format_num(chart.cy),
            format_num(x1),
            format_num(y1),
            format_num(x2),
            format_num(y2),
        );
        format!(
            "<path class=\"pie-slice\" d=\"{d}\" fill=\"{fill}\" stroke=\"var(--bg)\" stroke-width=\"{}\" stroke-linejoin=\"round\" data-label=\"{}\" data-value=\"{val_str}\" data-percentage=\"{pct_str}\" />",
            format_num(slice_stroke_w),
            escape_xml(&slice.label),
        )
    };

    format!("<g class=\"pie-slice-group\"><title>{tooltip}</title>{shape}</g>")
}

fn render_slice_label(
    chart: &PositionedPieChart,
    slice: &PositionedPieSlice,
    is_single_full: bool,
) -> String {
    let sweep = (slice.end_angle - slice.start_angle).abs();
    let (lx, ly) = if is_single_full || sweep >= TAU - 1e-4 {
        (chart.cx, chart.cy)
    } else {
        (slice.label_x, slice.label_y)
    };
    format!(
        "<text class=\"pie-slice-label\" x=\"{}\" y=\"{}\" text-anchor=\"middle\" dy=\"{TEXT_BASELINE_SHIFT}\" font-size=\"{}\" font-weight=\"600\" fill=\"var(--bg)\">{}</text>",
        format_num(lx),
        format_num(ly),
        format_num(PIE_SLICE_LABEL_SIZE),
        format_pie_percentage(slice.percentage),
    )
}

fn render_legend_item(
    item: &PositionedPieLegendItem,
    show_data: bool,
    palette: &[String],
) -> String {
    let fill = slice_fill_css(item.color_index, palette);
    let pct_str = format_pie_percentage(item.percentage);
    let meta = if show_data {
        format!(" {} ({})", format_num(item.value), pct_str)
    } else {
        format!(" ({pct_str})")
    };

    let swatch = format!(
        "<rect class=\"pie-legend-swatch\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"3\" ry=\"3\" fill=\"{fill}\" />",
        format_num(item.x),
        format_num(item.y - PIE_SWATCH_SIZE * 0.5),
        format_num(PIE_SWATCH_SIZE),
        format_num(PIE_SWATCH_SIZE),
    );
    let text = format!(
        "<text class=\"pie-legend-label\" x=\"{}\" y=\"{}\" text-anchor=\"start\" dy=\"{TEXT_BASELINE_SHIFT}\" font-size=\"{}\" font-weight=\"500\" fill=\"var(--_text)\">{}<tspan font-weight=\"400\" fill=\"var(--_text-sec)\">{}</tspan></text>",
        format_num(item.x + PIE_SWATCH_SIZE + 8.0),
        format_num(item.y),
        format_num(PIE_LEGEND_FONT_SIZE),
        escape_xml(&item.label),
        escape_xml(&meta),
    );
    format!("<g class=\"pie-legend-item\">{swatch}{text}</g>")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{PositionedTitle, StyleMode};
    use std::f64::consts::FRAC_PI_2;

    fn sample_pie(show_data: bool) -> PositionedPieChart {
        let start0 = -FRAC_PI_2;
        let end0 = start0 + 0.60 * TAU; // > 180 deg -> large_arc = 1
        let end1 = end0 + 0.37 * TAU;
        let end2 = start0 + TAU; // 3% -> < 5%, no interior label
        PositionedPieChart {
            width: 520.0,
            height: 340.0,
            title: Some(PositionedTitle {
                text: "Languages & Share".to_string(),
                x: 260.0,
                y: 28.0,
            }),
            cx: 160.0,
            cy: 190.0,
            radius: 110.0,
            show_data,
            slices: vec![
                PositionedPieSlice {
                    label: "Rust".to_string(),
                    value: 60.0,
                    percentage: 60.0,
                    start_angle: start0,
                    end_angle: end0,
                    label_x: 200.0,
                    label_y: 210.0,
                    color_index: 0,
                },
                PositionedPieSlice {
                    label: "TypeScript".to_string(),
                    value: 37.0,
                    percentage: 37.0,
                    start_angle: end0,
                    end_angle: end1,
                    label_x: 110.0,
                    label_y: 170.0,
                    color_index: 1,
                },
                PositionedPieSlice {
                    label: "Other <misc>".to_string(),
                    value: 3.0,
                    percentage: 3.0,
                    start_angle: end1,
                    end_angle: end2,
                    label_x: 150.0,
                    label_y: 120.0,
                    color_index: 2,
                },
            ],
            legend: vec![
                PositionedPieLegendItem {
                    label: "Rust".to_string(),
                    value: 60.0,
                    percentage: 60.0,
                    x: 310.0,
                    y: 150.0,
                    color_index: 0,
                },
                PositionedPieLegendItem {
                    label: "TypeScript".to_string(),
                    value: 37.0,
                    percentage: 37.0,
                    x: 310.0,
                    y: 176.0,
                    color_index: 1,
                },
                PositionedPieLegendItem {
                    label: "Other <misc>".to_string(),
                    value: 3.0,
                    percentage: 3.0,
                    x: 310.0,
                    y: 202.0,
                    color_index: 2,
                },
            ],
        }
    }

    #[test]
    fn renders_pie_arcs_large_arc_flag_percentage_threshold_and_show_data() {
        let pie = sample_pie(true);
        let svg = render_pie_svg(&pie, "mmd-pie01", &RenderOptions::default());

        assert!(svg.starts_with("<svg "));
        assert!(svg.ends_with("</svg>"));
        assert!(svg.contains(".mmd-pie01 {"));
        assert!(!svg.contains("\n  svg {"));
        assert!(!svg.contains("fonts.googleapis.com"));

        // Large arc flag = 1 for 60% slice, 0 for 37% slice; 3% narrow wedge uses 1.15px divider stroke
        assert!(svg.contains("A110,110 0 1 1 "));
        assert!(svg.contains("A110,110 0 0 1 "));
        assert!(svg.contains(r#"stroke="var(--bg)" stroke-width="1.15""#));

        // 60% and 37% labels inside slices; 3% omitted inside slice (< 5%)
        assert!(svg.contains(">60%</text>"));
        assert!(svg.contains(">37%</text>"));
        assert!(!svg.contains(">3%</text>"));

        // Title, legend raw values (show_data = true), and XML escaping
        assert!(svg.contains("Languages &amp; Share"));
        assert!(svg.contains("Other &lt;misc&gt;"));
        assert!(svg.contains("60 (60%)"));
    }

    #[test]
    fn single_100_percent_slice_renders_full_circle() {
        let pie = PositionedPieChart {
            width: 400.0,
            height: 300.0,
            title: None,
            cx: 140.0,
            cy: 150.0,
            radius: 100.0,
            show_data: false,
            slices: vec![PositionedPieSlice {
                label: "Only".to_string(),
                value: 100.0,
                percentage: 100.0,
                start_angle: -FRAC_PI_2,
                end_angle: -FRAC_PI_2 + TAU,
                label_x: 140.0,
                label_y: 150.0,
                color_index: 0,
            }],
            legend: vec![PositionedPieLegendItem {
                label: "Only".to_string(),
                value: 100.0,
                percentage: 100.0,
                x: 280.0,
                y: 150.0,
                color_index: 0,
            }],
        };

        let opts = RenderOptions {
            style_mode: Some(StyleMode::External),
            ..Default::default()
        };
        let svg = render_pie_svg(&pie, "mmd-pie100", &opts);
        assert!(!svg.contains("<style>"));
        assert!(svg.contains(r#"<circle class="pie-slice" cx="140" cy="150" r="100""#));
        assert!(svg.contains(r#"stroke="none" data-label="Only""#));
        assert!(
            svg.contains(r#"<tspan font-weight="400" fill="var(--_text-sec)"> (100%)</tspan>"#)
        );
        assert!(svg.contains(">100%</text>"));
        assert!(svg.contains("(100%)"));

        let font_opts = RenderOptions {
            embed_font_imports: Some(true),
            ..Default::default()
        };
        let svg_fonts = render_pie_svg(&pie, "mmd-piefnt", &font_opts);
        assert!(svg_fonts.contains("fonts.googleapis.com"));
    }

    #[test]
    fn pie_hides_raw_values_when_show_data_false_and_formats_fractional_percent() {
        let pie = PositionedPieChart {
            width: 480.0,
            height: 300.0,
            title: Some(PositionedTitle {
                text: "份额分布".to_string(),
                x: 240.0,
                y: 26.0,
            }),
            cx: 150.0,
            cy: 170.0,
            radius: 100.0,
            show_data: false,
            slices: vec![
                PositionedPieSlice {
                    label: "后端".to_string(),
                    value: 1.0,
                    percentage: 33.33,
                    start_angle: -FRAC_PI_2,
                    end_angle: -FRAC_PI_2 + TAU / 3.0,
                    label_x: 180.0,
                    label_y: 140.0,
                    color_index: 0,
                },
                PositionedPieSlice {
                    label: "前端".to_string(),
                    value: 2.0,
                    percentage: 66.67,
                    start_angle: -FRAC_PI_2 + TAU / 3.0,
                    end_angle: -FRAC_PI_2 + TAU,
                    label_x: 110.0,
                    label_y: 190.0,
                    color_index: 1,
                },
            ],
            legend: vec![
                PositionedPieLegendItem {
                    label: "后端".to_string(),
                    value: 1.0,
                    percentage: 33.33,
                    x: 290.0,
                    y: 150.0,
                    color_index: 0,
                },
                PositionedPieLegendItem {
                    label: "前端".to_string(),
                    value: 2.0,
                    percentage: 66.67,
                    x: 290.0,
                    y: 176.0,
                    color_index: 1,
                },
            ],
        };
        let svg = render_pie_svg(&pie, "mmd-piecjk", &RenderOptions::default());
        assert!(svg.contains("份额分布"));
        assert!(svg.contains(">33.3%</text>"));
        assert!(svg.contains(">66.7%</text>"));
        assert!(svg.contains(" (33.3%)"));
        assert!(!svg.contains(" 1 (33.3%)"));
        // All slices >= 10% use full 2px divider stroke
        assert!(svg.contains(r#"stroke="var(--bg)" stroke-width="2""#));

        // Mid-narrow slice (5% <= min_pct < 10%) uses 1.5px divider stroke
        let mut mid_pie = sample_pie(false);
        mid_pie.slices[2].percentage = 7.0;
        let mid_svg = render_pie_svg(&mid_pie, "mmd-piemid", &RenderOptions::default());
        assert!(mid_svg.contains(r#"stroke="var(--bg)" stroke-width="1.5""#));
    }
}
