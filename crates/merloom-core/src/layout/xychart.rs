//! XYChart layout engine supporting vertical & horizontal orientations, grouped multi-bar
//! series, line series, auto nice-ticks, dynamic CJK-aware margins, and centered legends.

use crate::error::Result;
use crate::text_metrics::measure_text_width;
use crate::types::{
    AxisLine, AxisTick, AxisTitle, LegendItem, NumericRange, PlotArea, PositionedAxis,
    PositionedBar, PositionedLine, PositionedLinePoint, PositionedTitle, PositionedXYChart,
    RenderOptions, TextAnchor, XYChart, XYChartSeries, XYSeriesType,
};

const BASE_PLOT_WIDTH: f64 = 600.0;
const BASE_PLOT_HEIGHT: f64 = 340.0;
const TITLE_FONT_SIZE: f64 = 18.0;
const TITLE_FONT_WEIGHT: u16 = 600;
const TITLE_HEIGHT: f64 = 42.0;
const TITLE_NO_LEGEND_GAP: f64 = 10.0;
const AXIS_LABEL_FONT_SIZE: f64 = 14.0;
const AXIS_LABEL_FONT_WEIGHT: u16 = 400;
const AXIS_TITLE_PAD: f64 = 26.0;
const BOTTOM_AXIS_TITLE_PAD: f64 = 24.0;
const X_LABEL_HEIGHT: f64 = 38.0;
const Y_LABEL_MIN_WIDTH: f64 = 24.0;
const Y_LABEL_GAP: f64 = 16.0;
const TICK_LENGTH: f64 = 5.0;
const BAR_PAD_RATIO: f64 = 0.22;
const BAR_GROUP_GAP: f64 = 3.0;
const MAX_BAR_WIDTH: f64 = 42.0;
const LEGEND_FONT_SIZE: f64 = 12.0;
const LEGEND_FONT_WEIGHT: u16 = 400;
const LEGEND_HEIGHT: f64 = 30.0;
const LEGEND_PLOT_GAP: f64 = 8.0;
const LEGEND_SWATCH_W: f64 = 14.0;
const LEGEND_LINE_SWATCH_W: f64 = 18.0;
const LEGEND_GAP: f64 = 6.0;
const LEGEND_ITEM_GAP: f64 = 18.0;

fn legend_swatch_width(series_type: XYSeriesType) -> f64 {
    match series_type {
        XYSeriesType::Bar => LEGEND_SWATCH_W,
        XYSeriesType::Line => LEGEND_LINE_SWATCH_W,
    }
}

/// Lay out a parsed XYChart into exact pixel coordinates.
pub fn layout_xychart(chart: &XYChart, options: &RenderOptions) -> Result<PositionedXYChart> {
    let padding = options.padding().clamp(20.0, 32.0);
    if chart.horizontal {
        Ok(layout_horizontal(chart, padding))
    } else {
        Ok(layout_vertical(chart, padding))
    }
}

fn clean_float(v: f64) -> f64 {
    if !v.is_finite() {
        return v;
    }
    let r = if v.abs() > 1e10 {
        v
    } else {
        (v * 1e10).round() / 1e10
    };
    if r == 0.0 { 0.0 } else { r }
}

/// Compute a clean, nice-interval-snapped automatic Y-axis range from series data.
/// Shared as the single source of truth between the XYChart parser and layout engine.
pub(crate) fn compute_auto_y_range(series: &[XYChartSeries]) -> NumericRange {
    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    for s in series {
        for &v in &s.data {
            if v.is_finite() {
                min_v = min_v.min(v);
                max_v = max_v.max(v);
            }
        }
    }

    if !min_v.is_finite() || !max_v.is_finite() {
        return NumericRange {
            min: 0.0,
            max: 100.0,
        };
    }

    if min_v == 0.0 && max_v == 0.0 {
        return NumericRange {
            min: 0.0,
            max: 10.0,
        };
    }

    let scale_mul = |v: f64, factor: f64| {
        let scaled = v * factor;
        if scaled.is_finite() { scaled } else { v }
    };

    let (raw_lo, raw_hi) = if (max_v - min_v).abs() <= 1e-9 * max_v.abs().max(min_v.abs()).max(1.0)
    {
        if min_v >= 0.0 && max_v > 0.0 {
            (0.0, scale_mul(max_v, 1.2))
        } else if max_v <= 0.0 && min_v < 0.0 {
            (scale_mul(min_v, 1.2), 0.0)
        } else {
            let lo = scale_mul(min_v, 1.2);
            let hi = scale_mul(max_v, 1.2);
            if hi > lo { (lo, hi) } else { (0.0, 10.0) }
        }
    } else {
        let lo = if min_v >= 0.0 {
            0.0
        } else {
            scale_mul(min_v, 1.1)
        };
        let hi = if max_v <= 0.0 {
            0.0
        } else {
            scale_mul(max_v, 1.1)
        };
        (lo, if hi > lo { hi } else { lo + 1.0 })
    };

    // Snap auto-computed bounds outward to exact multiples of `nice_interval` so
    // auto-scaled charts (especially mixed +/- ranges) never leave bars hanging in tick-less margins.
    let mut interval = compute_nice_interval(raw_hi - raw_lo);
    let mut snapped_lo = raw_lo;
    let mut snapped_hi = raw_hi;
    for _ in 0..3 {
        snapped_lo = if raw_lo >= 0.0 {
            0.0
        } else {
            let cand = clean_float(((raw_lo / interval) + 1e-12).floor() * interval);
            if cand.is_finite() { cand } else { raw_lo }
        };
        snapped_hi = if raw_hi <= 0.0 {
            0.0
        } else {
            let cand = clean_float(((raw_hi / interval) - 1e-12).ceil() * interval);
            if cand.is_finite() { cand } else { raw_hi }
        };
        if snapped_hi <= snapped_lo {
            let cand = clean_float(snapped_lo + interval);
            snapped_hi = if cand.is_finite() { cand } else { raw_hi };
        }
        let span = snapped_hi - snapped_lo;
        if !span.is_finite() || span <= 0.0 {
            break;
        }
        let next_interval = compute_nice_interval(span);
        if (next_interval - interval).abs() <= interval.abs() * 1e-12 {
            break;
        }
        interval = next_interval;
    }

    NumericRange {
        min: snapped_lo,
        max: snapped_hi,
    }
}

pub(crate) fn resolve_y_range(chart: &XYChart) -> NumericRange {
    if let Some(r) = chart.y_axis.range
        && r.min.is_finite()
        && r.max.is_finite()
        && r.max > r.min
    {
        return r;
    }

    compute_auto_y_range(&chart.series)
}

fn should_show_legend(chart: &XYChart) -> bool {
    chart.series.len() > 1
        || chart
            .series
            .iter()
            .any(|s| s.label.as_deref().is_some_and(|l| !l.trim().is_empty()))
}

fn layout_vertical(chart: &XYChart, padding: f64) -> PositionedXYChart {
    let has_title = chart.title.as_deref().is_some_and(|t| !t.is_empty());
    let has_x_title = chart.x_axis.title.as_deref().is_some_and(|t| !t.is_empty());
    let has_y_title = chart.y_axis.title.as_deref().is_some_and(|t| !t.is_empty());
    let has_legend = should_show_legend(chart);

    let y_range = resolve_y_range(chart);
    let y_ticks = nice_tick_values(y_range.min, y_range.max);
    let actual_y_label_w = y_ticks
        .iter()
        .map(|&v| {
            measure_text_width(
                &format_tick_value(v),
                AXIS_LABEL_FONT_SIZE,
                AXIS_LABEL_FONT_WEIGHT,
            )
        })
        .fold(0.0_f64, f64::max);
    let max_y_label_w = actual_y_label_w.max(Y_LABEL_MIN_WIDTH);

    let data_count = get_data_count(chart).max(1);
    let cat_labels = get_category_labels(chart, data_count);
    let max_x_label_w = cat_labels
        .iter()
        .map(|l| measure_text_width(l, AXIS_LABEL_FONT_SIZE, AXIS_LABEL_FONT_WEIGHT))
        .fold(0.0_f64, f64::max);

    let plot_w = BASE_PLOT_WIDTH.max((data_count as f64) * (max_x_label_w + 18.0));
    let plot_h = BASE_PLOT_HEIGHT;

    let top = padding
        + if has_title {
            TITLE_HEIGHT
                + if !has_legend {
                    TITLE_NO_LEGEND_GAP
                } else {
                    0.0
                }
        } else {
            0.0
        }
        + if has_legend {
            LEGEND_HEIGHT + LEGEND_PLOT_GAP
        } else {
            0.0
        };
    let bottom = padding
        + X_LABEL_HEIGHT
        + if has_x_title {
            BOTTOM_AXIS_TITLE_PAD
        } else {
            0.0
        };
    let title_w = chart
        .title
        .as_deref()
        .filter(|t| !t.is_empty())
        .map(|t| measure_text_width(t, TITLE_FONT_SIZE, TITLE_FONT_WEIGHT))
        .unwrap_or(0.0);
    let legend_entries = if has_legend {
        resolve_legend_entries(chart)
    } else {
        Vec::new()
    };
    let legend_w = legend_total_width(&legend_entries);
    let header_half = (title_w * 0.5).max(legend_w * 0.5);

    let base_left =
        padding + max_y_label_w + Y_LABEL_GAP + if has_y_title { AXIS_TITLE_PAD } else { 0.0 };
    let left = base_left.max(padding + header_half - plot_w * 0.5);
    let plot_cx = left + plot_w * 0.5;

    // Ensure the rightmost X tick label never clips on the right edge!
    let band_width = plot_w / (data_count as f64);
    let last_x_lbl_w = cat_labels
        .last()
        .map(|l| measure_text_width(l, AXIS_LABEL_FONT_SIZE, AXIS_LABEL_FONT_WEIGHT))
        .unwrap_or(0.0);
    let overhang_right = (last_x_lbl_w * 0.5 - band_width * 0.5).max(0.0);
    let right = padding + overhang_right + 4.0;

    let total_w = (left + plot_w + right).max(plot_cx + header_half + padding);
    let total_h = top + plot_h + bottom;

    let plot_area = PlotArea {
        x: left,
        y: top,
        width: plot_w,
        height: plot_h,
    };

    let x_scale = |i: usize| left + (i as f64 + 0.5) * band_width;
    let y_span = (y_range.max - y_range.min).max(1e-9);
    let y_scale = |v: f64| {
        let t = (v - y_range.min) / y_span;
        top + plot_h - t * plot_h
    };

    let x_ticks: Vec<AxisTick> = cat_labels
        .iter()
        .enumerate()
        .map(|(i, label)| {
            let x = x_scale(i);
            AxisTick {
                label: label.clone(),
                x,
                y: top + plot_h,
                tx: x,
                ty: top + plot_h + TICK_LENGTH,
                label_x: x,
                label_y: top + plot_h + 18.0,
                text_anchor: TextAnchor::Middle,
            }
        })
        .collect();

    let y_axis_ticks: Vec<AxisTick> = y_ticks
        .iter()
        .map(|&v| {
            let y = y_scale(v);
            AxisTick {
                label: format_tick_value(v),
                x: left,
                y,
                tx: left - TICK_LENGTH,
                ty: y,
                label_x: left - Y_LABEL_GAP,
                label_y: y,
                text_anchor: TextAnchor::End,
            }
        })
        .collect();

    let grid_lines: Vec<AxisLine> = y_ticks
        .iter()
        .map(|&v| {
            let y = y_scale(v);
            AxisLine {
                x1: left,
                y1: y,
                x2: left + plot_w,
                y2: y,
            }
        })
        .collect();

    let bars = layout_vertical_bars(chart, x_scale, y_scale, band_width, y_range, &cat_labels);
    let lines = layout_vertical_lines(chart, x_scale, y_scale, &cat_labels);

    let legend_y = padding + if has_title { TITLE_HEIGHT } else { 0.0 } + LEGEND_HEIGHT * 0.5;
    let legend = if has_legend {
        build_legend_items(legend_entries, plot_cx, legend_y)
    } else {
        Vec::new()
    };

    let x_axis = PositionedAxis {
        title: chart
            .x_axis
            .title
            .as_deref()
            .filter(|t| !t.is_empty())
            .map(|t| AxisTitle {
                text: t.to_string(),
                x: left + plot_w * 0.5,
                y: top + plot_h + X_LABEL_HEIGHT + 16.0,
                rotate: None,
            }),
        ticks: x_ticks,
        line: AxisLine {
            x1: left,
            y1: top + plot_h,
            x2: left + plot_w,
            y2: top + plot_h,
        },
    };

    let y_axis = PositionedAxis {
        title: chart
            .y_axis
            .title
            .as_deref()
            .filter(|t| !t.is_empty())
            .map(|t| AxisTitle {
                text: t.to_string(),
                x: (left - actual_y_label_w - Y_LABEL_GAP - 16.0).max(padding + 8.0),
                y: top + plot_h * 0.5,
                rotate: Some(-90.0),
            }),
        ticks: y_axis_ticks,
        line: AxisLine {
            x1: left,
            y1: top,
            x2: left,
            y2: top + plot_h,
        },
    };

    let title = chart
        .title
        .as_deref()
        .filter(|t| !t.is_empty())
        .map(|t| PositionedTitle {
            text: t.to_string(),
            x: plot_cx,
            y: padding + TITLE_FONT_SIZE,
        });

    PositionedXYChart {
        width: total_w,
        height: total_h,
        horizontal: false,
        title,
        x_axis,
        y_axis,
        plot_area,
        bars,
        lines,
        grid_lines,
        legend,
    }
}

fn layout_horizontal(chart: &XYChart, padding: f64) -> PositionedXYChart {
    let has_title = chart.title.as_deref().is_some_and(|t| !t.is_empty());
    let has_x_title = chart.x_axis.title.as_deref().is_some_and(|t| !t.is_empty());
    let has_y_title = chart.y_axis.title.as_deref().is_some_and(|t| !t.is_empty());
    let has_legend = should_show_legend(chart);

    let y_range = resolve_y_range(chart);
    let value_ticks = nice_tick_values(y_range.min, y_range.max);

    let data_count = get_data_count(chart).max(1);
    let cat_labels = get_category_labels(chart, data_count);
    let actual_cat_w = cat_labels
        .iter()
        .map(|l| measure_text_width(l, AXIS_LABEL_FONT_SIZE, AXIS_LABEL_FONT_WEIGHT))
        .fold(0.0_f64, f64::max);
    let max_cat_w = actual_cat_w.max(48.0);

    let last_val_w = value_ticks
        .last()
        .map(|&v| {
            measure_text_width(
                &format_tick_value(v),
                AXIS_LABEL_FONT_SIZE,
                AXIS_LABEL_FONT_WEIGHT,
            )
        })
        .unwrap_or(0.0);

    let plot_w = BASE_PLOT_WIDTH;
    let plot_h = BASE_PLOT_HEIGHT.max((data_count as f64) * 36.0);

    let top = padding
        + if has_title {
            TITLE_HEIGHT
                + if !has_legend {
                    TITLE_NO_LEGEND_GAP
                } else {
                    0.0
                }
        } else {
            0.0
        }
        + if has_legend {
            LEGEND_HEIGHT + LEGEND_PLOT_GAP
        } else {
            0.0
        };
    let bottom = padding
        + X_LABEL_HEIGHT
        + if has_y_title {
            BOTTOM_AXIS_TITLE_PAD
        } else {
            0.0
        };
    let title_w = chart
        .title
        .as_deref()
        .filter(|t| !t.is_empty())
        .map(|t| measure_text_width(t, TITLE_FONT_SIZE, TITLE_FONT_WEIGHT))
        .unwrap_or(0.0);
    let legend_entries = if has_legend {
        resolve_legend_entries(chart)
    } else {
        Vec::new()
    };
    let legend_w = legend_total_width(&legend_entries);
    let header_half = (title_w * 0.5).max(legend_w * 0.5);

    let base_left =
        padding + max_cat_w + Y_LABEL_GAP + if has_x_title { AXIS_TITLE_PAD } else { 0.0 };
    let left = base_left.max(padding + header_half - plot_w * 0.5);
    let plot_cx = left + plot_w * 0.5;
    let right = padding + last_val_w * 0.5 + 8.0;

    let total_w = (left + plot_w + right).max(plot_cx + header_half + padding);
    let total_h = top + plot_h + bottom;

    let plot_area = PlotArea {
        x: left,
        y: top,
        width: plot_w,
        height: plot_h,
    };

    let val_span = (y_range.max - y_range.min).max(1e-9);
    let value_scale = |v: f64| {
        let t = (v - y_range.min) / val_span;
        left + t * plot_w
    };
    let band_height = plot_h / (data_count as f64);
    let cat_scale = |i: usize| top + (i as f64 + 0.5) * band_height;

    let x_ticks: Vec<AxisTick> = value_ticks
        .iter()
        .map(|&v| {
            let x = value_scale(v);
            AxisTick {
                label: format_tick_value(v),
                x,
                y: top + plot_h,
                tx: x,
                ty: top + plot_h + TICK_LENGTH,
                label_x: x,
                label_y: top + plot_h + 18.0,
                text_anchor: TextAnchor::Middle,
            }
        })
        .collect();

    let y_ticks: Vec<AxisTick> = cat_labels
        .iter()
        .enumerate()
        .map(|(i, label)| {
            let y = cat_scale(i);
            AxisTick {
                label: label.clone(),
                x: left,
                y,
                tx: left - TICK_LENGTH,
                ty: y,
                label_x: left - Y_LABEL_GAP,
                label_y: y,
                text_anchor: TextAnchor::End,
            }
        })
        .collect();

    let grid_lines: Vec<AxisLine> = value_ticks
        .iter()
        .map(|&v| {
            let x = value_scale(v);
            AxisLine {
                x1: x,
                y1: top,
                x2: x,
                y2: top + plot_h,
            }
        })
        .collect();

    let bars = layout_horizontal_bars(
        chart,
        value_scale,
        cat_scale,
        band_height,
        y_range,
        &cat_labels,
    );
    let lines = layout_horizontal_lines(chart, value_scale, cat_scale, &cat_labels);

    let legend_y = padding + if has_title { TITLE_HEIGHT } else { 0.0 } + LEGEND_HEIGHT * 0.5;
    let legend = if has_legend {
        build_legend_items(legend_entries, plot_cx, legend_y)
    } else {
        Vec::new()
    };

    // In horizontal mode, `y_axis.title` labels values (bottom) and `x_axis.title` labels categories (left).
    let x_axis = PositionedAxis {
        title: chart
            .y_axis
            .title
            .as_deref()
            .filter(|t| !t.is_empty())
            .map(|t| AxisTitle {
                text: t.to_string(),
                x: left + plot_w * 0.5,
                y: top + plot_h + X_LABEL_HEIGHT + 16.0,
                rotate: None,
            }),
        ticks: x_ticks,
        line: AxisLine {
            x1: left,
            y1: top + plot_h,
            x2: left + plot_w,
            y2: top + plot_h,
        },
    };

    let y_axis = PositionedAxis {
        title: chart
            .x_axis
            .title
            .as_deref()
            .filter(|t| !t.is_empty())
            .map(|t| AxisTitle {
                text: t.to_string(),
                x: (left - actual_cat_w - Y_LABEL_GAP - 16.0).max(padding + 8.0),
                y: top + plot_h * 0.5,
                rotate: Some(-90.0),
            }),
        ticks: y_ticks,
        line: AxisLine {
            x1: left,
            y1: top,
            x2: left,
            y2: top + plot_h,
        },
    };

    let title = chart
        .title
        .as_deref()
        .filter(|t| !t.is_empty())
        .map(|t| PositionedTitle {
            text: t.to_string(),
            x: plot_cx,
            y: padding + TITLE_FONT_SIZE,
        });

    PositionedXYChart {
        width: total_w,
        height: total_h,
        horizontal: true,
        title,
        x_axis,
        y_axis,
        plot_area,
        bars,
        lines,
        grid_lines,
        legend,
    }
}

pub(crate) fn get_data_count(chart: &XYChart) -> usize {
    if let Some(cats) = &chart.x_axis.categories
        && !cats.is_empty()
    {
        return cats.len();
    }
    chart
        .series
        .iter()
        .map(|s| s.data.len())
        .max()
        .unwrap_or(1)
        .max(1)
}

pub(crate) fn get_category_labels(chart: &XYChart, count: usize) -> Vec<String> {
    if let Some(cats) = &chart.x_axis.categories
        && !cats.is_empty()
    {
        return cats.clone();
    }
    if let Some(r) = chart.x_axis.range {
        let step = if count > 1 {
            (r.max - r.min) / (count as f64 - 1.0)
        } else {
            0.0
        };
        return (0..count)
            .map(|i| format_tick_value(r.min + step * (i as f64)))
            .collect();
    }
    (0..count).map(|i| (i + 1).to_string()).collect()
}

fn layout_vertical_bars(
    chart: &XYChart,
    x_scale: impl Fn(usize) -> f64,
    y_scale: impl Fn(f64) -> f64,
    band_width: f64,
    y_range: NumericRange,
    cat_labels: &[String],
) -> Vec<PositionedBar> {
    let bar_count = chart
        .series
        .iter()
        .filter(|s| s.series_type == XYSeriesType::Bar)
        .count();
    if bar_count == 0 {
        return Vec::new();
    }

    let usable = band_width * (1.0 - BAR_PAD_RATIO);
    let group_gap = if bar_count > 1 && usable > (bar_count as f64) * 10.0 {
        BAR_GROUP_GAP
    } else {
        0.0
    };
    let raw_w = if bar_count > 1 {
        (usable - (bar_count as f64 - 1.0) * group_gap) / (bar_count as f64)
    } else {
        usable
    };
    let single_w = raw_w.clamp(2.0, MAX_BAR_WIDTH);
    let group_w = single_w * (bar_count as f64) + group_gap * (bar_count.saturating_sub(1) as f64);

    let baseline_v = 0.0_f64.clamp(y_range.min, y_range.max);
    let base_y = y_scale(baseline_v);

    let mut bars = Vec::new();
    let mut b_idx = 0usize;
    for (si, s) in chart.series.iter().enumerate() {
        if s.series_type != XYSeriesType::Bar {
            continue;
        }
        for (i, &val) in s.data.iter().enumerate() {
            if i >= cat_labels.len() {
                break;
            }
            let cx = x_scale(i);
            let bx = cx - group_w * 0.5 + (b_idx as f64) * (single_w + group_gap);
            let val_y = y_scale(val.clamp(y_range.min, y_range.max));
            bars.push(PositionedBar {
                x: bx,
                y: val_y.min(base_y),
                width: single_w,
                height: (base_y - val_y).abs(),
                value: val,
                label: cat_labels.get(i).cloned(),
                series_index: b_idx,
                color_index: si,
            });
        }
        b_idx += 1;
    }
    bars
}

fn layout_vertical_lines(
    chart: &XYChart,
    x_scale: impl Fn(usize) -> f64,
    y_scale: impl Fn(f64) -> f64,
    cat_labels: &[String],
) -> Vec<PositionedLine> {
    let mut lines = Vec::new();
    let mut line_idx = 0usize;
    for (si, s) in chart.series.iter().enumerate() {
        if s.series_type != XYSeriesType::Line {
            continue;
        }
        let points: Vec<PositionedLinePoint> = s
            .data
            .iter()
            .enumerate()
            .take(cat_labels.len())
            .map(|(i, &val)| PositionedLinePoint {
                x: x_scale(i),
                y: y_scale(val),
                value: val,
                label: cat_labels.get(i).cloned(),
            })
            .collect();
        lines.push(PositionedLine {
            points,
            series_index: line_idx,
            color_index: si,
        });
        line_idx += 1;
    }
    lines
}

fn layout_horizontal_bars(
    chart: &XYChart,
    value_scale: impl Fn(f64) -> f64,
    cat_scale: impl Fn(usize) -> f64,
    band_height: f64,
    y_range: NumericRange,
    cat_labels: &[String],
) -> Vec<PositionedBar> {
    let bar_count = chart
        .series
        .iter()
        .filter(|s| s.series_type == XYSeriesType::Bar)
        .count();
    if bar_count == 0 {
        return Vec::new();
    }

    let usable = band_height * (1.0 - BAR_PAD_RATIO);
    let group_gap = if bar_count > 1 && usable > (bar_count as f64) * 10.0 {
        BAR_GROUP_GAP
    } else {
        0.0
    };
    let raw_h = if bar_count > 1 {
        (usable - (bar_count as f64 - 1.0) * group_gap) / (bar_count as f64)
    } else {
        usable
    };
    let single_h = raw_h.clamp(2.0, MAX_BAR_WIDTH);
    let group_h = single_h * (bar_count as f64) + group_gap * (bar_count.saturating_sub(1) as f64);

    let baseline_v = 0.0_f64.clamp(y_range.min, y_range.max);
    let base_x = value_scale(baseline_v);

    let mut bars = Vec::new();
    let mut b_idx = 0usize;
    for (si, s) in chart.series.iter().enumerate() {
        if s.series_type != XYSeriesType::Bar {
            continue;
        }
        for (i, &val) in s.data.iter().enumerate() {
            if i >= cat_labels.len() {
                break;
            }
            let cy = cat_scale(i);
            let by = cy - group_h * 0.5 + (b_idx as f64) * (single_h + group_gap);
            let val_x = value_scale(val.clamp(y_range.min, y_range.max));
            bars.push(PositionedBar {
                x: base_x.min(val_x),
                y: by,
                width: (val_x - base_x).abs(),
                height: single_h,
                value: val,
                label: cat_labels.get(i).cloned(),
                series_index: b_idx,
                color_index: si,
            });
        }
        b_idx += 1;
    }
    bars
}

fn layout_horizontal_lines(
    chart: &XYChart,
    value_scale: impl Fn(f64) -> f64,
    cat_scale: impl Fn(usize) -> f64,
    cat_labels: &[String],
) -> Vec<PositionedLine> {
    let mut lines = Vec::new();
    let mut line_idx = 0usize;
    for (si, s) in chart.series.iter().enumerate() {
        if s.series_type != XYSeriesType::Line {
            continue;
        }
        let points: Vec<PositionedLinePoint> = s
            .data
            .iter()
            .enumerate()
            .take(cat_labels.len())
            .map(|(i, &val)| PositionedLinePoint {
                x: value_scale(val),
                y: cat_scale(i),
                value: val,
                label: cat_labels.get(i).cloned(),
            })
            .collect();
        lines.push(PositionedLine {
            points,
            series_index: line_idx,
            color_index: si,
        });
        line_idx += 1;
    }
    lines
}

fn compute_nice_interval(range: f64) -> f64 {
    compute_nice_interval_with_target(range, 6)
}

fn compute_nice_interval_with_target(range: f64, target_ticks: usize) -> f64 {
    if !range.is_finite() || range <= 0.0 {
        return 1.0;
    }
    let raw_interval = range / (target_ticks.max(1) as f64);
    let magnitude = 10.0_f64.powf(raw_interval.log10().floor());
    let residual = raw_interval / magnitude;
    if residual <= 1.5 {
        magnitude
    } else if residual <= 3.0 {
        2.0 * magnitude
    } else if residual <= 7.0 {
        5.0 * magnitude
    } else {
        10.0 * magnitude
    }
}

/// Generate clean human-friendly numeric tick values covering `[min, max]`,
/// aiming for approximately `target_ticks` intervals.
pub(crate) fn nice_tick_values_with_target(min: f64, max: f64, target_ticks: usize) -> Vec<f64> {
    let range = max - min;
    if !range.is_finite() || range <= 1e-12 {
        return vec![if min.is_finite() { min } else { 0.0 }];
    }

    let nice_interval = compute_nice_interval_with_target(range, target_ticks);

    let start = ((min / nice_interval) - 1e-9).ceil() * nice_interval;
    let mut ticks = Vec::new();
    // Cap loop defensively at 64 ticks.
    for i in 0..64 {
        let v = start + (i as f64) * nice_interval;
        if !v.is_finite() || v > max + nice_interval * 0.001 {
            break;
        }
        ticks.push(clean_float(v));
    }
    if ticks.is_empty() {
        ticks.push(min);
        ticks.push(max);
    }
    ticks
}

/// Generate clean human-friendly numeric tick values covering `[min, max]`.
pub fn nice_tick_values(min: f64, max: f64) -> Vec<f64> {
    nice_tick_values_with_target(min, max, 6)
}

pub(crate) fn format_tick_value(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_string();
    }
    let clean = if v.abs() < 1e-12 { 0.0 } else { clean_float(v) };
    if clean == 0.0 {
        return "0".to_string();
    }
    let abs = clean.abs();
    if abs >= 1e15 || abs < 1e-4 {
        return format!("{clean:e}");
    }
    if (clean - clean.round()).abs() < 1e-9 {
        return format!("{}", clean.round() as i64);
    }
    let s = if abs < 0.1 {
        format!("{clean:.4}")
    } else if abs < 100.0 {
        format!("{clean:.2}")
    } else {
        format!("{clean:.1}")
    };
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

struct ResolvedLegendEntry {
    label: String,
    series_type: XYSeriesType,
    series_index: usize,
    color_index: usize,
    width: f64,
}

fn resolve_legend_entries(chart: &XYChart) -> Vec<ResolvedLegendEntry> {
    let mut entries = Vec::with_capacity(chart.series.len());
    let mut bar_idx = 0usize;
    let mut line_idx = 0usize;

    for (si, s) in chart.series.iter().enumerate() {
        let (series_index, default_label) = match s.series_type {
            XYSeriesType::Bar => {
                let i = bar_idx;
                bar_idx += 1;
                (i, format!("Bar {}", i + 1))
            }
            XYSeriesType::Line => {
                let i = line_idx;
                line_idx += 1;
                (i, format!("Line {}", i + 1))
            }
        };
        let label = s
            .label
            .as_deref()
            .filter(|l| !l.trim().is_empty())
            .map(str::to_string)
            .unwrap_or(default_label);
        let tw = measure_text_width(&label, LEGEND_FONT_SIZE, LEGEND_FONT_WEIGHT);
        let width = legend_swatch_width(s.series_type) + LEGEND_GAP + tw;
        entries.push(ResolvedLegendEntry {
            label,
            series_type: s.series_type,
            series_index,
            color_index: si,
            width,
        });
    }
    entries
}

fn legend_total_width(entries: &[ResolvedLegendEntry]) -> f64 {
    if entries.is_empty() {
        return 0.0;
    }
    entries.iter().map(|e| e.width).sum::<f64>()
        + (entries.len().saturating_sub(1) as f64) * LEGEND_ITEM_GAP
}

fn build_legend_items(entries: Vec<ResolvedLegendEntry>, center_x: f64, y: f64) -> Vec<LegendItem> {
    let total_w = legend_total_width(&entries);
    let mut x = center_x - total_w * 0.5;
    let mut items = Vec::with_capacity(entries.len());
    for e in entries {
        items.push(LegendItem {
            label: e.label,
            x,
            y,
            series_type: e.series_type,
            series_index: e.series_index,
            color_index: e.color_index,
        });
        x += e.width + LEGEND_ITEM_GAP;
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::XYAxis;

    #[test]
    fn vertical_and_horizontal_cjk_xychart_layouts_cleanly() {
        let base = XYChart {
            title: Some("季度营收与增长趋势".into()),
            horizontal: false,
            x_axis: XYAxis {
                title: Some("季度".into()),
                categories: Some(vec![
                    "第一季度".into(),
                    "第二季度".into(),
                    "第三季度".into(),
                    "第四季度".into(),
                ]),
                range: None,
            },
            y_axis: XYAxis {
                title: Some("万元".into()),
                categories: None,
                range: Some(NumericRange {
                    min: 0.0,
                    max: 1200.0,
                }),
            },
            series: vec![
                XYChartSeries {
                    series_type: XYSeriesType::Bar,
                    label: Some("营收".into()),
                    data: vec![400.0, 620.0, 880.0, 1100.0],
                },
                XYChartSeries {
                    series_type: XYSeriesType::Line,
                    label: Some("目标".into()),
                    data: vec![450.0, 600.0, 800.0, 1000.0],
                },
            ],
        };

        let v = layout_xychart(&base, &RenderOptions::default()).unwrap();
        assert!(v.width.is_finite() && v.height.is_finite());
        assert!(!v.horizontal);
        assert_eq!(v.bars.len(), 4);
        assert_eq!(v.lines.len(), 1);
        assert_eq!(v.legend.len(), 2);
        assert_eq!(v.legend[0].label, "营收");
        assert!(v.plot_area.x > 60.0);

        let mut h_chart = base;
        h_chart.horizontal = true;
        let h = layout_xychart(&h_chart, &RenderOptions::default()).unwrap();
        assert!(h.horizontal);
        assert_eq!(h.bars.len(), 4);
        // Horizontal left margin must accommodate CJK category labels ("第一季度") cleanly!
        let cjk_w = measure_text_width("第一季度", AXIS_LABEL_FONT_SIZE, AXIS_LABEL_FONT_WEIGHT);
        assert!(h.plot_area.x > cjk_w + 20.0);
    }

    #[test]
    fn auto_range_negative_values_and_grouped_bars_work() {
        let chart = XYChart {
            title: None,
            horizontal: false,
            x_axis: XYAxis {
                title: None,
                categories: None,
                range: Some(NumericRange { min: 1.0, max: 3.0 }),
            },
            y_axis: XYAxis {
                title: None,
                categories: None,
                range: None,
            },
            series: vec![
                XYChartSeries {
                    series_type: XYSeriesType::Bar,
                    label: None,
                    data: vec![-25.0, 10.0, 45.0],
                },
                XYChartSeries {
                    series_type: XYSeriesType::Bar,
                    label: None,
                    data: vec![-10.0, 20.0, 30.0],
                },
            ],
        };
        let pos = layout_xychart(&chart, &RenderOptions::default()).unwrap();
        assert_eq!(pos.bars.len(), 6);
        for b in &pos.bars {
            assert!(b.x.is_finite() && b.y.is_finite() && b.width > 0.0 && b.height >= 0.0);
        }
    }

    #[test]
    fn title_and_legend_center_on_plot_area_with_vertical_breathing_room() {
        let vertical = XYChart {
            title: Some("Render Latency Trend (ms)".into()),
            horizontal: false,
            x_axis: XYAxis {
                title: None,
                categories: Some(
                    ["v0.1", "v0.2", "v0.3", "v0.4", "v0.5", "v0.6"]
                        .into_iter()
                        .map(str::to_string)
                        .collect(),
                ),
                range: None,
            },
            y_axis: XYAxis {
                title: Some("Latency (ms)".into()),
                categories: None,
                range: Some(NumericRange {
                    min: 0.0,
                    max: 50.0,
                }),
            },
            series: vec![
                XYChartSeries {
                    series_type: XYSeriesType::Bar,
                    label: None,
                    data: vec![42.0, 31.0, 22.0, 14.0, 7.0, 3.0],
                },
                XYChartSeries {
                    series_type: XYSeriesType::Line,
                    label: None,
                    data: vec![45.0, 34.0, 24.0, 15.0, 8.0, 3.5],
                },
            ],
        };

        let pos = layout_xychart(&vertical, &RenderOptions::default()).unwrap();
        let plot_cx = pos.plot_area.x + pos.plot_area.width * 0.5;
        let title = pos.title.as_ref().unwrap();
        assert!(
            (title.x - plot_cx).abs() < 1e-6,
            "vertical title.x ({:.2}) must equal plot_cx ({:.2})",
            title.x,
            plot_cx
        );
        assert!(
            title.x > pos.width * 0.5 + 20.0,
            "title.x should compensate for Y-axis left margin instead of centering on SVG width"
        );

        assert_eq!(pos.legend.len(), 2);
        let first_x = pos.legend.first().unwrap().x;
        let last = pos.legend.last().unwrap();
        let last_w = legend_swatch_width(last.series_type)
            + LEGEND_GAP
            + measure_text_width(&last.label, LEGEND_FONT_SIZE, LEGEND_FONT_WEIGHT);
        let legend_cx = (first_x + (last.x + last_w)) * 0.5;
        assert!(
            (legend_cx - plot_cx).abs() < 1e-6,
            "legend center ({legend_cx:.2}) must equal plot_cx ({plot_cx:.2})"
        );

        // Y-axis title hugs tick labels cleanly instead of floating far to the left.
        let y_title = pos.y_axis.title.as_ref().unwrap();
        let max_tick_w = pos
            .y_axis
            .ticks
            .iter()
            .map(|t| measure_text_width(&t.label, AXIS_LABEL_FONT_SIZE, AXIS_LABEL_FONT_WEIGHT))
            .fold(0.0_f64, f64::max);
        let tick_left = pos.plot_area.x - Y_LABEL_GAP - max_tick_w;
        let title_gap = tick_left - y_title.x;
        assert!(
            (14.0..=26.0).contains(&title_gap),
            "Y-axis title gap ({title_gap:.1}) should hug tick labels cleanly"
        );

        // +8px vertical breathing room between legend row and top of plot_area.
        let legend_to_plot = pos.plot_area.y - pos.legend[0].y;
        assert!(
            legend_to_plot >= LEGEND_HEIGHT * 0.5 + LEGEND_PLOT_GAP - 1e-6,
            "legend-to-plot gap ({legend_to_plot:.1}) must include +8px breathing room"
        );

        // Also verify horizontal bar chart centers title on `plot_cx`.
        let horizontal = XYChart {
            title: Some("Throughput (diagrams / sec)".into()),
            horizontal: true,
            x_axis: XYAxis {
                title: None,
                categories: Some(vec![
                    "merloom".into(),
                    "beautiful-mermaid".into(),
                    "mermaid.js".into(),
                ]),
                range: None,
            },
            y_axis: XYAxis {
                title: None,
                categories: None,
                range: Some(NumericRange {
                    min: 0.0,
                    max: 2000.0,
                }),
            },
            series: vec![XYChartSeries {
                series_type: XYSeriesType::Bar,
                label: None,
                data: vec![1850.0, 420.0, 95.0],
            }],
        };
        let hpos = layout_xychart(&horizontal, &RenderOptions::default()).unwrap();
        let h_plot_cx = hpos.plot_area.x + hpos.plot_area.width * 0.5;
        let h_title = hpos.title.as_ref().unwrap();
        assert!(
            (h_title.x - h_plot_cx).abs() < 1e-6,
            "horizontal title.x ({:.2}) must equal plot_cx ({:.2})",
            h_title.x,
            h_plot_cx
        );
        // When no legend is present, title-to-plot gap includes +10px breathing room (~34px center-to-top).
        assert!(
            hpos.plot_area.y - h_title.y
                >= (TITLE_HEIGHT + TITLE_NO_LEGEND_GAP) - TITLE_FONT_SIZE - 1e-6
        );
    }

    #[test]
    fn auto_range_snaps_to_exact_nice_ticks_while_explicit_range_is_preserved() {
        let auto_neg = XYChart {
            title: Some("Delta".into()),
            horizontal: true,
            x_axis: XYAxis {
                title: None,
                categories: Some(vec!["A".into(), "B".into(), "C".into()]),
                range: None,
            },
            y_axis: XYAxis {
                title: Some("Score".into()),
                categories: None,
                range: None,
            },
            series: vec![XYChartSeries {
                series_type: XYSeriesType::Bar,
                label: None,
                data: vec![-25.0, 12.0, 56.0],
            }],
        };
        let pos = layout_xychart(&auto_neg, &RenderOptions::default()).unwrap();
        let first_tick = pos.x_axis.ticks.first().unwrap();
        let last_tick = pos.x_axis.ticks.last().unwrap();
        assert!(
            (first_tick.x - pos.plot_area.x).abs() < 1e-6,
            "first auto tick ({:.2}) must align exactly with plot left ({:.2})",
            first_tick.x,
            pos.plot_area.x
        );
        assert!(
            (last_tick.x - (pos.plot_area.x + pos.plot_area.width)).abs() < 1e-6,
            "last auto tick ({:.2}) must align exactly with plot right ({:.2})",
            last_tick.x,
            pos.plot_area.x + pos.plot_area.width
        );
        // Bottom axis title sits snugly below tick labels (not stranded at total_h - padding).
        let x_title = pos.x_axis.title.as_ref().unwrap();
        assert!(
            (x_title.y - (pos.plot_area.y + pos.plot_area.height + X_LABEL_HEIGHT + 16.0)).abs()
                < 1e-6
        );

        // Explicit user range must remain completely untouched.
        let mut explicit = auto_neg;
        explicit.y_axis.range = Some(NumericRange {
            min: -17.0,
            max: 63.0,
        });
        let r = resolve_y_range(&explicit);
        assert!((r.min - (-17.0)).abs() < 1e-9);
        assert!((r.max - 63.0).abs() < 1e-9);
    }

    #[test]
    fn end_to_end_auto_range_and_explicit_range_cases() {
        use std::collections::BTreeSet;

        use crate::parser::parse_diagram;
        use crate::render::svg::xychart::render_xychart_svg;
        use crate::types::Diagram;

        let run_e2e = |src: &str, scope: &str| -> (XYChart, PositionedXYChart, String) {
            let (diagram, _) = parse_diagram(src).expect("xychart should parse");
            let Diagram::XYChart(chart) = diagram else {
                panic!("expected XYChart");
            };
            let opts = RenderOptions::default();
            let pos = layout_xychart(&chart, &opts).expect("xychart should lay out");
            let svg = render_xychart_svg(&pos, scope, &opts);

            assert!(pos.width.is_finite() && pos.width > 0.0);
            assert!(pos.height.is_finite() && pos.height > 0.0);
            assert!(pos.plot_area.x.is_finite() && pos.plot_area.y.is_finite());
            assert!(pos.plot_area.width.is_finite() && pos.plot_area.height.is_finite());
            for bar in &pos.bars {
                assert!(
                    bar.x.is_finite()
                        && bar.y.is_finite()
                        && bar.width.is_finite()
                        && bar.height.is_finite(),
                    "non-finite bar geometry in {scope}: {bar:?}"
                );
            }
            for line in &pos.lines {
                for pt in &line.points {
                    assert!(
                        pt.x.is_finite() && pt.y.is_finite(),
                        "non-finite line point in {scope}: {pt:?}"
                    );
                }
            }
            for tick in pos.x_axis.ticks.iter().chain(pos.y_axis.ticks.iter()) {
                assert!(
                    tick.x.is_finite()
                        && tick.y.is_finite()
                        && tick.tx.is_finite()
                        && tick.ty.is_finite()
                        && tick.label_x.is_finite()
                        && tick.label_y.is_finite(),
                    "non-finite tick in {scope}: {tick:?}"
                );
            }
            assert!(
                !svg.contains("NaN") && !svg.contains("Infinity") && !svg.contains("inf"),
                "SVG for {scope} leaked non-finite value:\n{svg}"
            );

            // Value axis tick labels must be strictly distinct.
            let val_ticks = if pos.horizontal {
                &pos.x_axis.ticks
            } else {
                &pos.y_axis.ticks
            };
            assert!(
                val_ticks.len() >= 2,
                "expected >= 2 value ticks in {scope}, got {val_ticks:?}"
            );
            let unique_labels: BTreeSet<&str> =
                val_ticks.iter().map(|t| t.label.as_str()).collect();
            assert_eq!(
                unique_labels.len(),
                val_ticks.len(),
                "duplicate tick labels in {scope}: {:?}",
                val_ticks.iter().map(|t| &t.label).collect::<Vec<_>>()
            );

            (chart, pos, svg)
        };

        let tick_labels = |pos: &PositionedXYChart| -> Vec<String> {
            let ticks = if pos.horizontal {
                &pos.x_axis.ticks
            } else {
                &pos.y_axis.ticks
            };
            ticks.iter().map(|t| t.label.clone()).collect()
        };

        // 1. Empty / no series data -> [0, 100]
        let (c, pos, _) = run_e2e(
            "xychart-beta\n    x-axis [A, B]\n    y-axis \"Empty\"\n",
            "mmd-xy-empty",
        );
        assert_eq!(
            c.y_axis.range,
            Some(NumericRange {
                min: 0.0,
                max: 100.0
            })
        );
        assert_eq!(tick_labels(&pos), vec!["0", "20", "40", "60", "80", "100"]);

        // 2. All-zero data -> [0, 10] with ticks 0, 2, 4, 6, 8, 10 (never [0, 0.1])
        let (c, pos, _) = run_e2e(
            "xychart-beta\n    x-axis [A, B, C]\n    bar [0, 0, 0]\n",
            "mmd-xy-zero",
        );
        assert_eq!(
            c.y_axis.range,
            Some(NumericRange {
                min: 0.0,
                max: 10.0
            })
        );
        assert_eq!(tick_labels(&pos), vec!["0", "2", "4", "6", "8", "10"]);

        // 3. Constant positive single-point & repeated series -> [0, 60]
        for (src, scope) in [
            (
                "xychart-beta\n    x-axis [A]\n    bar [50]\n",
                "mmd-xy-cpos1",
            ),
            (
                "xychart-beta\n    x-axis [A, B]\n    bar [50, 50]\n",
                "mmd-xy-cpos2",
            ),
        ] {
            let (c, pos, _) = run_e2e(src, scope);
            assert_eq!(
                c.y_axis.range,
                Some(NumericRange {
                    min: 0.0,
                    max: 60.0
                })
            );
            assert_eq!(
                tick_labels(&pos),
                vec!["0", "10", "20", "30", "40", "50", "60"]
            );
        }

        // 4. Constant negative single-point series -> [-60, 0]
        let (c, pos, _) = run_e2e(
            "xychart-beta\n    x-axis [A]\n    bar [-50]\n",
            "mmd-xy-cneg",
        );
        assert_eq!(
            c.y_axis.range,
            Some(NumericRange {
                min: -60.0,
                max: 0.0
            })
        );
        assert_eq!(
            tick_labels(&pos),
            vec!["-60", "-50", "-40", "-30", "-20", "-10", "0"]
        );

        // 5. All-positive series -> [0, 50]
        let (c, pos, _) = run_e2e(
            "xychart-beta\n    x-axis [A, B]\n    bar [10, 45]\n",
            "mmd-xy-pos",
        );
        assert_eq!(
            c.y_axis.range,
            Some(NumericRange {
                min: 0.0,
                max: 50.0
            })
        );
        assert_eq!(tick_labels(&pos), vec!["0", "10", "20", "30", "40", "50"]);

        // 6. All-negative series -> [-30, 0]
        let (c, pos, _) = run_e2e(
            "xychart-beta\n    x-axis [A, B, C]\n    bar [-10, -25, -5]\n",
            "mmd-xy-neg",
        );
        assert_eq!(
            c.y_axis.range,
            Some(NumericRange {
                min: -30.0,
                max: 0.0
            })
        );
        assert_eq!(
            tick_labels(&pos),
            vec!["-30", "-25", "-20", "-15", "-10", "-5", "0"]
        );

        // 7. Mixed negative + positive -> [-40, 80], flush ticks spanning both plot ends
        let (c, pos, _) = run_e2e(
            "xychart-beta\n    x-axis [A, B, C]\n    bar [-25, 12, 56]\n",
            "mmd-xy-mixed",
        );
        assert_eq!(
            c.y_axis.range,
            Some(NumericRange {
                min: -40.0,
                max: 80.0
            })
        );
        assert_eq!(
            tick_labels(&pos),
            vec!["-40", "-20", "0", "20", "40", "60", "80"]
        );
        let first_y = pos.y_axis.ticks.first().unwrap().y;
        let last_y = pos.y_axis.ticks.last().unwrap().y;
        assert!((first_y - (pos.plot_area.y + pos.plot_area.height)).abs() < 1e-6);
        assert!((last_y - pos.plot_area.y).abs() < 1e-6);

        // 8. Huge values -> finite bounds, crisp distinct ticks, zero overflow in clean_float
        let (c, pos, _) = run_e2e(
            "xychart-beta\n    x-axis [A, B]\n    bar [1e12, 2e12]\n",
            "mmd-xy-huge",
        );
        assert_eq!(
            c.y_axis.range,
            Some(NumericRange {
                min: 0.0,
                max: 2.5e12
            })
        );
        assert_eq!(
            tick_labels(&pos),
            vec![
                "0",
                "500000000000",
                "1000000000000",
                "1500000000000",
                "2000000000000",
                "2500000000000"
            ]
        );

        // Also guard near-f64::MAX scale where `v * 1e10` would overflow to infinity.
        let (c_extreme, _, _) = run_e2e(
            "xychart-beta\n    x-axis [A, B]\n    bar [1e300, 2e300]\n",
            "mmd-xy-extreme",
        );
        let r_ext = c_extreme.y_axis.range.unwrap();
        assert!(r_ext.min.is_finite() && r_ext.max.is_finite() && r_ext.max > r_ext.min);

        // 9. Explicit user range preserved verbatim (`-95 --> 20`)
        let (c, pos, _) = run_e2e(
            "xychart-beta\n    x-axis [A, B, C]\n    y-axis \"变化 (%)\" -95 --> 20\n    bar [-80, -15, 12]\n",
            "mmd-xy-explicit",
        );
        assert_eq!(
            c.y_axis.range,
            Some(NumericRange {
                min: -95.0,
                max: 20.0
            })
        );
        assert_eq!(c.y_axis.title.as_deref(), Some("变化 (%)"));
        assert_eq!(
            tick_labels(&pos),
            vec!["-80", "-60", "-40", "-20", "0", "20"]
        );
    }
}
