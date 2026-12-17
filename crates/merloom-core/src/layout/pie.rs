//! Pie chart layout engine (Upgrade #7): 12-o'clock clockwise radian arcs,
//! interior percentage labels, CJK-aware right-hand vertical legend, and symmetric padding.

use std::f64::consts::{FRAC_PI_2, TAU};

use crate::error::Result;
use crate::text_metrics::measure_text_width;
use crate::types::{
    PieChart, PositionedPieChart, PositionedPieLegendItem, PositionedPieSlice, PositionedTitle,
    RenderOptions,
};

const PIE_RADIUS: f64 = 120.0;
const TITLE_FONT_SIZE: f64 = 18.0;
const TITLE_FONT_WEIGHT: u16 = 600;
const TITLE_HEIGHT: f64 = 38.0;
const TITLE_PIE_GAP: f64 = 8.0;
const LEGEND_FONT_SIZE: f64 = 12.0;
const LEGEND_FONT_WEIGHT: u16 = 500;
const LEGEND_META_FONT_WEIGHT: u16 = 400;
const LEGEND_SWATCH_SIZE: f64 = 12.0;
const LEGEND_SWATCH_GAP: f64 = 8.0;
const LEGEND_ROW_HEIGHT: f64 = 26.0;
const PIE_LEGEND_GAP: f64 = 36.0;

/// Lay out a parsed pie chart into exact SVG geometry (angles in radians, `-PI/2` clockwise).
pub fn layout_pie_chart(chart: &PieChart, options: &RenderOptions) -> Result<PositionedPieChart> {
    let padding = options.padding().clamp(20.0, 36.0);
    let title_str = chart.title.as_deref().filter(|t| !t.trim().is_empty());

    let valid_slices: Vec<(usize, &str, f64)> = chart
        .slices
        .iter()
        .enumerate()
        .filter(|(_, s)| s.value.is_finite() && s.value > 0.0)
        .map(|(i, s)| (i, s.label.as_str(), s.value))
        .collect();

    let total: f64 = valid_slices.iter().map(|&(_, _, v)| v).sum();

    if valid_slices.is_empty() || total <= 0.0 {
        let width = (PIE_RADIUS * 2.0 + padding * 2.0).max(280.0);
        let top_title = if title_str.is_some() {
            TITLE_HEIGHT + TITLE_PIE_GAP
        } else {
            0.0
        };
        let height = PIE_RADIUS * 2.0 + top_title + padding * 2.0;
        let title = title_str.map(|t| PositionedTitle {
            text: t.to_string(),
            x: width * 0.5,
            y: padding + TITLE_FONT_SIZE * 0.85,
        });
        return Ok(PositionedPieChart {
            width,
            height,
            title,
            cx: width * 0.5,
            cy: padding + top_title + PIE_RADIUS,
            radius: PIE_RADIUS,
            show_data: chart.show_data,
            slices: Vec::new(),
            legend: Vec::new(),
        });
    }

    // Measure CJK-aware vertical legend width matching `render/svg/pie.rs` typography exactly.
    let mut max_legend_text_w = 0.0_f64;
    for &(_, label, value) in &valid_slices {
        let pct = (value / total) * 100.0;
        let pct_str = format_pie_percentage(pct);
        let meta = if chart.show_data {
            format!(" {} ({pct_str})", format_pie_value(value))
        } else {
            format!(" ({pct_str})")
        };
        let w = measure_text_width(label, LEGEND_FONT_SIZE, LEGEND_FONT_WEIGHT)
            + measure_text_width(&meta, LEGEND_FONT_SIZE, LEGEND_META_FONT_WEIGHT);
        max_legend_text_w = max_legend_text_w.max(w);
    }
    let legend_w = LEGEND_SWATCH_SIZE + LEGEND_SWATCH_GAP + max_legend_text_w;
    let legend_h = (valid_slices.len() as f64) * LEGEND_ROW_HEIGHT;

    let title_w = title_str
        .map(|t| measure_text_width(t, TITLE_FONT_SIZE, TITLE_FONT_WEIGHT))
        .unwrap_or(0.0);

    let title_block_h = if title_str.is_some() {
        TITLE_HEIGHT + TITLE_PIE_GAP
    } else {
        0.0
    };
    let pair_w = PIE_RADIUS * 2.0 + PIE_LEGEND_GAP + legend_w;
    let content_w = pair_w.max(title_w);
    let content_h = (PIE_RADIUS * 2.0).max(legend_h);

    let width = content_w + padding * 2.0;
    let height = padding + title_block_h + content_h + padding;

    // Center the (pie + legend) pair symmetrically inside `content_w` if the title widened the canvas.
    let pair_left = padding + (content_w - pair_w) * 0.5;
    let cx = pair_left + PIE_RADIUS;
    let cy = padding + title_block_h + content_h * 0.5;

    let legend_x = pair_left + PIE_RADIUS * 2.0 + PIE_LEGEND_GAP;
    let legend_top = cy - legend_h * 0.5;

    let mut slices = Vec::with_capacity(valid_slices.len());
    let mut legend = Vec::with_capacity(valid_slices.len());

    // Start at -90° (-PI/2 = 12 o'clock) and sweep clockwise!
    let mut angle = -FRAC_PI_2;
    for (color_idx, (_, label, value)) in valid_slices.into_iter().enumerate() {
        let fraction = value / total;
        let percentage = fraction * 100.0;
        let sweep = fraction * TAU;
        let start_angle = angle;
        let end_angle = angle + sweep;
        let mid_angle = (start_angle + end_angle) * 0.5;

        let (label_x, label_y) = if fraction >= 0.9999 {
            (cx, cy)
        } else {
            let label_r_factor = if percentage < 8.0 {
                0.75
            } else if percentage < 15.0 {
                0.70
            } else {
                0.62
            };
            let label_r = PIE_RADIUS * label_r_factor;
            (
                cx + label_r * mid_angle.cos(),
                cy + label_r * mid_angle.sin(),
            )
        };

        slices.push(PositionedPieSlice {
            label: label.to_string(),
            value,
            percentage,
            start_angle,
            end_angle,
            label_x,
            label_y,
            color_index: color_idx,
        });

        legend.push(PositionedPieLegendItem {
            label: label.to_string(),
            value,
            percentage,
            x: legend_x,
            y: legend_top + (color_idx as f64 + 0.5) * LEGEND_ROW_HEIGHT,
            color_index: color_idx,
        });

        angle = end_angle;
    }

    let title = title_str.map(|t| PositionedTitle {
        text: t.to_string(),
        x: width * 0.5,
        y: padding + TITLE_FONT_SIZE * 0.85,
    });

    Ok(PositionedPieChart {
        width,
        height,
        title,
        cx,
        cy,
        radius: PIE_RADIUS,
        show_data: chart.show_data,
        slices,
        legend,
    })
}

pub(crate) fn format_pie_percentage(pct: f64) -> String {
    if !pct.is_finite() {
        return "0%".to_string();
    }
    let rounded_int = pct.round();
    if (pct - rounded_int).abs() < 0.05 {
        format!("{}%", rounded_int as i64)
    } else {
        format!("{pct:.1}%")
    }
}

pub(crate) fn format_pie_value(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_string();
    }
    if (v - v.round()).abs() < 1e-9 {
        format!("{}", v.round() as i64)
    } else {
        crate::theme::format_num(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::PieSlice;

    #[test]
    fn pie_chart_angles_percentages_and_cjk_legend_are_accurate() {
        let chart = PieChart {
            title: Some("技术栈占比统计".into()),
            show_data: true,
            slices: vec![
                PieSlice {
                    label: "Rust 核心引擎".into(),
                    value: 50.0,
                },
                PieSlice {
                    label: "TypeScript 封装".into(),
                    value: 30.0,
                },
                PieSlice {
                    label: "WebAssembly 胶水".into(),
                    value: 20.0,
                },
            ],
        };

        let pos = layout_pie_chart(&chart, &RenderOptions::default()).unwrap();
        assert!(pos.width.is_finite() && pos.height.is_finite());
        assert_eq!(pos.slices.len(), 3);
        assert_eq!(pos.legend.len(), 3);
        assert!(pos.title.is_some());

        // Starts at -PI/2 (12 o'clock) and sweeps full TAU clockwise!
        assert!((pos.slices[0].start_angle - (-FRAC_PI_2)).abs() < 1e-9);
        assert!((pos.slices[0].percentage - 50.0).abs() < 1e-6);
        assert!((pos.slices[2].end_angle - (-FRAC_PI_2 + TAU)).abs() < 1e-9);

        // Legend starts cleanly to the right of the pie circle
        assert!(pos.legend[0].x > pos.cx + pos.radius + 20.0);
        // Symmetric left/right padding check: pie left margin matches expected padding
        let left_margin = pos.cx - pos.radius;
        assert!(left_margin >= 20.0 - 1e-6);
    }

    #[test]
    fn single_slice_pie_centers_label() {
        let chart = PieChart {
            title: None,
            show_data: false,
            slices: vec![PieSlice {
                label: "Only".into(),
                value: 100.0,
            }],
        };
        let pos = layout_pie_chart(&chart, &RenderOptions::default()).unwrap();
        assert!((pos.slices[0].label_x - pos.cx).abs() < 1e-6);
        assert!((pos.slices[0].label_y - pos.cy).abs() < 1e-6);
    }

    #[test]
    fn empty_pie_returns_finite_positive_bounds() {
        let chart = PieChart::default();
        let pos = layout_pie_chart(&chart, &RenderOptions::default()).unwrap();
        assert!(pos.width > 0.0 && pos.height > 0.0);
        assert!(pos.slices.is_empty());
    }

    #[test]
    fn narrow_slice_labels_sit_further_from_center_and_title_clears_pie() {
        let chart = PieChart {
            title: Some("站点内容语言分布".into()),
            show_data: true,
            slices: vec![
                PieSlice {
                    label: "中文 (zh)".into(),
                    value: 42.0,
                },
                PieSlice {
                    label: "English (en)".into(),
                    value: 31.0,
                },
                PieSlice {
                    label: "日本語 (ja)".into(),
                    value: 16.0,
                },
                PieSlice {
                    label: "Русский (ru)".into(),
                    value: 11.0,
                },
            ],
        };

        let pos = layout_pie_chart(&chart, &RenderOptions::default()).unwrap();
        let wide_dist = (pos.slices[0].label_x - pos.cx).hypot(pos.slices[0].label_y - pos.cy);
        let narrow_dist = (pos.slices[3].label_x - pos.cx).hypot(pos.slices[3].label_y - pos.cy);
        assert!(
            narrow_dist > wide_dist + 6.0,
            "narrow 11% slice label radius ({narrow_dist:.2}) must sit further out than wide 42% slice ({wide_dist:.2})"
        );
        assert!((narrow_dist - pos.radius * 0.70).abs() < 1e-6);
        assert!((wide_dist - pos.radius * 0.62).abs() < 1e-6);

        // Verify +8px vertical breathing room between title and top of pie circle.
        let title = pos.title.as_ref().unwrap();
        let pie_top = pos.cy - pos.radius;
        let expected_gap = (TITLE_HEIGHT + TITLE_PIE_GAP) - TITLE_FONT_SIZE * 0.85;
        assert!(
            (pie_top - title.y) >= expected_gap - 1e-6,
            "title-to-pie-top gap ({:.2}) must be >= {:.2}",
            pie_top - title.y,
            expected_gap
        );

        // Very tiny slice (< 8%) pushes label out further to radius * 0.75.
        let tiny_chart = PieChart {
            title: None,
            show_data: false,
            slices: vec![
                PieSlice {
                    label: "Major".into(),
                    value: 94.0,
                },
                PieSlice {
                    label: "Tiny".into(),
                    value: 6.0,
                },
            ],
        };
        let tpos = layout_pie_chart(&tiny_chart, &RenderOptions::default()).unwrap();
        let tiny_dist = (tpos.slices[1].label_x - tpos.cx).hypot(tpos.slices[1].label_y - tpos.cy);
        assert!((tiny_dist - tpos.radius * 0.75).abs() < 1e-6);

        // Calibrated legend width gives exact symmetric left/right padding (no ~30px right bloat).
        let left_margin = pos.cx - pos.radius;
        let max_legend_end = pos
            .legend
            .iter()
            .map(|item| {
                let meta = format!(
                    " {} ({})",
                    format_pie_value(item.value),
                    format_pie_percentage(item.percentage)
                );
                let text_w = measure_text_width(&item.label, LEGEND_FONT_SIZE, LEGEND_FONT_WEIGHT)
                    + measure_text_width(&meta, LEGEND_FONT_SIZE, LEGEND_META_FONT_WEIGHT);
                item.x + LEGEND_SWATCH_SIZE + LEGEND_SWATCH_GAP + text_w
            })
            .fold(0.0_f64, f64::max);
        let right_margin = pos.width - max_legend_end;
        assert!(
            (right_margin - left_margin).abs() < 1e-6,
            "pie right margin ({right_margin:.2}) must match left margin ({left_margin:.2})"
        );
    }

    #[test]
    fn two_decimal_pie_values_match_svg_formatter_and_legend_width() {
        assert_eq!(format_pie_value(12.35), "12.35");
        assert_eq!(format_pie_value(12.30), "12.3");
        assert_eq!(format_pie_value(42.0), "42");

        let chart = PieChart {
            title: None,
            show_data: true,
            slices: vec![
                PieSlice {
                    label: "Alpha".into(),
                    value: 12.35,
                },
                PieSlice {
                    label: "Beta".into(),
                    value: 87.65,
                },
            ],
        };
        let pos = layout_pie_chart(&chart, &RenderOptions::default()).unwrap();
        let meta_alpha = format!(
            " {} ({})",
            crate::theme::format_num(12.35),
            format_pie_percentage(pos.legend[0].percentage)
        );
        let expected_text_w = measure_text_width("Alpha", LEGEND_FONT_SIZE, LEGEND_FONT_WEIGHT)
            + measure_text_width(&meta_alpha, LEGEND_FONT_SIZE, LEGEND_META_FONT_WEIGHT);
        let alpha_end = pos.legend[0].x + LEGEND_SWATCH_SIZE + LEGEND_SWATCH_GAP + expected_text_w;
        let left_margin = pos.cx - pos.radius;
        assert!(
            pos.width - alpha_end >= left_margin - 1e-6,
            "2-decimal value '12.35' must fit cleanly within symmetric right margin"
        );
    }
}
