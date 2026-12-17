//! XYChart Unicode/ASCII renderer.
//!
//! Renders vertical and horizontal bar charts (with 8-level Unicode block elements
//! `▁▂▃▄▅▆▇█` / `▏▎▍▌▋▊▉█` or `#` in ASCII mode) and line charts (`●`/`*` markers +
//! staircase connecting strokes), Y-axis ticks, CJK-aligned X-axis category labels,
//! centered title, and per-series colored legend.

use crate::error::Result;
use crate::layout::xychart::{
    format_tick_value, get_category_labels, get_data_count, nice_tick_values_with_target,
    resolve_y_range,
};
use crate::text_metrics::str_display_width;
use crate::types::{AsciiRenderOptions, AsciiTheme, XYChart, XYSeriesType};

use super::color::series_color;
use super::{Canvas, CellRole};

const V_BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
const H_BLOCKS: [char; 8] = ['▏', '▎', '▍', '▌', '▋', '▊', '▉', '█'];

struct ChartGlyphs {
    h_line: char,
    v_line: char,
    origin: char,
    y_tick: char,
    x_tick: char,
    bar: char,
    point: char,
    grid: char,
    tl: char,
    tr: char,
    bl: char,
    br: char,
}

impl ChartGlyphs {
    const fn new(use_ascii: bool) -> Self {
        if use_ascii {
            Self {
                h_line: '-',
                v_line: '|',
                origin: '+',
                y_tick: '+',
                x_tick: '+',
                bar: '#',
                point: '*',
                grid: '.',
                tl: '+',
                tr: '+',
                bl: '+',
                br: '+',
            }
        } else {
            Self {
                h_line: '─',
                v_line: '│',
                origin: '┼',
                y_tick: '┤',
                x_tick: '┬',
                bar: '█',
                point: '●',
                grid: '·',
                tl: '╭',
                tr: '╮',
                bl: '╰',
                br: '╯',
            }
        }
    }
}

/// Render an `XYChart` into Unicode/ASCII text.
pub fn render_xychart_ascii(chart: &XYChart, options: &AsciiRenderOptions) -> Result<String> {
    let data_count = get_data_count(chart);
    if data_count == 0 {
        return Ok(String::new());
    }

    let use_ascii = options.use_ascii();
    let theme = options.resolved_theme();
    let g = ChartGlyphs::new(use_ascii);

    let canvas = if chart.horizontal {
        render_horizontal(chart, data_count, &g, use_ascii, &theme)
    } else {
        render_vertical(chart, data_count, &g, use_ascii, &theme)
    };

    Ok(canvas.render(options))
}

fn has_legend(chart: &XYChart) -> bool {
    chart.series.len() > 1 || chart.series.iter().any(|s| s.label.is_some())
}

fn draw_legend(
    canvas: &mut Canvas,
    chart: &XYChart,
    row: usize,
    total_w: usize,
    g: &ChartGlyphs,
    colors: &[String],
) {
    let mut items: Vec<(char, String, usize)> = Vec::new();
    let mut bar_i = 0usize;
    let mut line_i = 0usize;
    for (si, s) in chart.series.iter().enumerate() {
        let (sym, default_lbl) = match s.series_type {
            XYSeriesType::Bar => {
                bar_i += 1;
                (g.bar, format!("Bar {bar_i}"))
            }
            XYSeriesType::Line => {
                line_i += 1;
                (g.point, format!("Line {line_i}"))
            }
        };
        let label = s
            .label
            .as_deref()
            .filter(|l| !l.trim().is_empty())
            .map(str::to_string)
            .unwrap_or(default_lbl);
        items.push((sym, label, si));
    }

    let mut legend_w = 0usize;
    for (idx, (_, lbl, _)) in items.iter().enumerate() {
        if idx > 0 {
            legend_w += 3;
        }
        legend_w += 2 + str_display_width(lbl);
    }

    let mut col = total_w.saturating_sub(legend_w) / 2;
    for (idx, (sym, lbl, si)) in items.iter().enumerate() {
        if idx > 0 {
            col += 3;
        }
        canvas.set_colored(col, row, *sym, CellRole::Accent, &colors[*si]);
        col += 2;
        col = canvas.draw_text(col, row, lbl, CellRole::Text);
    }
}

// ============================================================================
// Vertical Bar + Line Chart
// ============================================================================

fn render_vertical(
    chart: &XYChart,
    data_count: usize,
    g: &ChartGlyphs,
    use_ascii: bool,
    theme: &AsciiTheme,
) -> Canvas {
    let y_range = resolve_y_range(chart);
    let (y_min, y_max) = (y_range.min, y_range.max);
    let y_ticks = nice_tick_values_with_target(y_min, y_max, 5);
    let y_labels: Vec<String> = y_ticks.iter().map(|&v| format_tick_value(v)).collect();
    let cat_labels = get_category_labels(chart, data_count);

    let y_gutter = y_labels
        .iter()
        .map(|l| str_display_width(l))
        .max()
        .unwrap_or(1)
        + 1;
    let max_cat_w = cat_labels
        .iter()
        .map(|l| str_display_width(l))
        .max()
        .unwrap_or(1);

    let bar_count = chart
        .series
        .iter()
        .filter(|s| s.series_type == XYSeriesType::Bar)
        .count();
    let min_band_for_bars = if bar_count > 1 { bar_count * 2 + 2 } else { 6 };
    let target_band = 56usize.checked_div(data_count).unwrap_or(6);
    let band_w = (max_cat_w + 2)
        .max(min_band_for_bars)
        .max(target_band.min(12));
    let plot_w = band_w * data_count;
    let plot_h = 16usize;

    let show_title = chart.title.as_deref().is_some_and(|t| !t.trim().is_empty());
    let show_legend = has_legend(chart);
    let show_y_title = chart
        .y_axis
        .title
        .as_deref()
        .is_some_and(|t| !t.trim().is_empty());
    let show_x_title = chart
        .x_axis
        .title
        .as_deref()
        .is_some_and(|t| !t.trim().is_empty());

    let mut cur_row = 0usize;
    let title_row = if show_title {
        let r = cur_row;
        cur_row += 1;
        Some(r)
    } else {
        None
    };
    let legend_row = if show_legend {
        let r = cur_row;
        cur_row += 1;
        Some(r)
    } else {
        None
    };
    if show_title || show_legend {
        cur_row += 1;
    }
    let y_title_row = if show_y_title {
        let r = cur_row;
        cur_row += 1;
        Some(r)
    } else {
        None
    };

    let plot_top = cur_row;
    let plot_left = y_gutter + 1;
    let x_axis_row = plot_top + plot_h;
    let x_label_row = x_axis_row + 1;
    let x_title_row = if show_x_title {
        Some(x_label_row + 1)
    } else {
        None
    };

    let min_title_w = chart
        .title
        .as_deref()
        .map_or(0, str_display_width)
        .max(chart.x_axis.title.as_deref().map_or(0, str_display_width));
    let total_w = (plot_left + plot_w + 2).max(min_title_w + 2);
    let total_h = x_label_row + 1 + usize::from(show_x_title);

    let mut canvas = Canvas::new(total_w, total_h);
    let colors: Vec<String> = (0..chart.series.len())
        .map(|i| series_color(i, theme))
        .collect();

    let value_to_row_f = |v: f64| -> f64 {
        let t = ((v - y_min) / (y_max - y_min)).clamp(0.0, 1.0);
        t * (plot_h as f64)
    };
    let value_to_display_y = |v: f64| -> usize {
        let t = ((v - y_min) / (y_max - y_min)).clamp(0.0, 1.0);
        let offset = (t * plot_h as f64).round() as usize;
        (plot_top + plot_h).saturating_sub(offset.min(plot_h))
    };
    let band_center = |i: usize| -> usize { plot_left + i * band_w + band_w / 2 };

    // 1. Title, legend, Y-axis title.
    if let (Some(r), Some(title)) = (title_row, chart.title.as_deref()) {
        canvas.draw_text_centered(total_w / 2, r, title.trim(), CellRole::Text);
    }
    if let Some(r) = legend_row {
        draw_legend(&mut canvas, chart, r, total_w, g, &colors);
    }
    if let (Some(r), Some(yt)) = (y_title_row, chart.y_axis.title.as_deref()) {
        canvas.draw_text(0, r, yt.trim(), CellRole::Text);
    }

    // 2. Y-axis vertical bar, ticks, labels, and subtle horizontal grid lines.
    for row in 0..plot_h {
        let dy = plot_top + (plot_h - 1 - row);
        canvas.set(plot_left - 1, dy, g.v_line, CellRole::Border);
    }
    canvas.set(plot_left - 1, x_axis_row, g.origin, CellRole::Border);

    for (tick_v, label) in y_ticks.iter().zip(y_labels.iter()) {
        let dy = value_to_display_y(*tick_v);
        if dy == x_axis_row {
            canvas.set(plot_left - 1, dy, g.origin, CellRole::Border);
        } else {
            canvas.set(plot_left - 1, dy, g.y_tick, CellRole::Border);
            for c in plot_left..(plot_left + plot_w) {
                if canvas.is_empty_at(c, dy) {
                    canvas.set(c, dy, g.grid, CellRole::Line);
                }
            }
        }
        let lw = str_display_width(label);
        let lx = y_gutter.saturating_sub(lw + 1);
        canvas.draw_text(lx, dy, label, CellRole::Text);
    }

    // 3. X-axis horizontal line, ticks, and CJK-centered category labels.
    for c in plot_left..(plot_left + plot_w) {
        canvas.set(c, x_axis_row, g.h_line, CellRole::Border);
    }
    for (i, label) in cat_labels.iter().enumerate() {
        let cx = band_center(i);
        canvas.set(cx, x_axis_row, g.x_tick, CellRole::Border);
        canvas.draw_text_centered(cx, x_label_row, label, CellRole::Text);
    }
    if let (Some(r), Some(xt)) = (x_title_row, chart.x_axis.title.as_deref()) {
        canvas.draw_text_centered(plot_left + plot_w / 2, r, xt.trim(), CellRole::Text);
    }

    // 4. Bar series (with 8-level Unicode fractional top blocks `▁..█`).
    let bar_entries: Vec<(usize, &[f64])> = chart
        .series
        .iter()
        .enumerate()
        .filter(|(_, s)| s.series_type == XYSeriesType::Bar)
        .map(|(i, s)| (i, s.data.as_slice()))
        .collect();

    if !bar_entries.is_empty() {
        let n_bars = bar_entries.len();
        let usable = band_w.saturating_sub(2).max(1);
        let single_w = (usable / n_bars).clamp(1, 6);
        let group_w = single_w * n_bars + n_bars.saturating_sub(1);
        let base_val = 0.0_f64.clamp(y_min, y_max);
        let base_f = value_to_row_f(base_val);
        let base_row = (base_f.floor() as usize).min(plot_h.saturating_sub(1));

        for (b_idx, &(si, data)) in bar_entries.iter().enumerate() {
            let hex = &colors[si];
            for (i, &val) in data.iter().enumerate().take(data_count) {
                if !val.is_finite() {
                    continue;
                }
                let cx = band_center(i);
                let group_left = cx.saturating_sub(group_w / 2);
                let bx = group_left + b_idx * (single_w + 1);
                let val_f = value_to_row_f(val);

                if val >= base_val {
                    let full_rows = val_f.floor() as usize;
                    let frac = val_f - full_rows as f64;
                    let fill_top = full_rows.min(plot_h);
                    for row in base_row..fill_top {
                        let dy = plot_top + (plot_h - 1 - row);
                        for c in bx..(bx + single_w) {
                            canvas.set_colored(c, dy, g.bar, CellRole::Accent, hex);
                        }
                    }
                    if fill_top < plot_h && frac >= 0.0625 {
                        let top_ch = if use_ascii {
                            if frac >= 0.5 { Some('#') } else { None }
                        } else {
                            let idx = ((frac * 8.0).round() as usize).clamp(1, 8) - 1;
                            Some(V_BLOCKS[idx])
                        };
                        if let Some(ch) = top_ch {
                            let dy = plot_top + (plot_h - 1 - fill_top);
                            for c in bx..(bx + single_w) {
                                canvas.set_colored(c, dy, ch, CellRole::Accent, hex);
                            }
                        }
                    }
                } else {
                    // Negative bar extending downward from base_row.
                    let val_row = (val_f.floor() as usize).min(plot_h.saturating_sub(1));
                    for row in val_row..=base_row {
                        let dy = plot_top + (plot_h - 1 - row);
                        for c in bx..(bx + single_w) {
                            canvas.set_colored(c, dy, g.bar, CellRole::Accent, hex);
                        }
                    }
                }
            }
        }
    }

    // 5. Line series (staircase strokes + crisp `●`/`*` data point markers).
    for (si, s) in chart.series.iter().enumerate() {
        if s.series_type != XYSeriesType::Line || s.data.is_empty() {
            continue;
        }
        let hex = &colors[si];
        let pts: Vec<(usize, usize)> = s
            .data
            .iter()
            .enumerate()
            .take(data_count)
            .filter(|(_, v)| v.is_finite())
            .map(|(i, &v)| {
                let col = band_center(i);
                let dy = value_to_display_y(v).min(x_axis_row.saturating_sub(1));
                (col, dy)
            })
            .collect();

        for seg in pts.windows(2) {
            let (c1, r1) = seg[0];
            let (c2, r2) = seg[1];
            if r1 == r2 {
                for c in c1..=c2 {
                    canvas.set_colored(c, r1, g.h_line, CellRole::Arrow, hex);
                }
            } else {
                let mid_c = (c1 + c2) / 2;
                let going_up = r2 < r1;
                for c in c1..mid_c {
                    canvas.set_colored(c, r1, g.h_line, CellRole::Arrow, hex);
                }
                canvas.set_colored(
                    mid_c,
                    r1,
                    if going_up { g.br } else { g.tr },
                    CellRole::Arrow,
                    hex,
                );
                let lo_r = r1.min(r2);
                let hi_r = r1.max(r2);
                for r in (lo_r + 1)..hi_r {
                    canvas.set_colored(mid_c, r, g.v_line, CellRole::Arrow, hex);
                }
                canvas.set_colored(
                    mid_c,
                    r2,
                    if going_up { g.tl } else { g.bl },
                    CellRole::Arrow,
                    hex,
                );
                for c in (mid_c + 1)..=c2 {
                    canvas.set_colored(c, r2, g.h_line, CellRole::Arrow, hex);
                }
            }
        }

        // Stamp data markers on top of connecting strokes.
        for &(c, r) in &pts {
            canvas.set_colored(c, r, g.point, CellRole::Arrow, hex);
        }
    }

    canvas
}

// ============================================================================
// Horizontal Bar + Line Chart
// ============================================================================

fn render_horizontal(
    chart: &XYChart,
    data_count: usize,
    g: &ChartGlyphs,
    use_ascii: bool,
    theme: &AsciiTheme,
) -> Canvas {
    let v_range = resolve_y_range(chart);
    let (v_min, v_max) = (v_range.min, v_range.max);
    let val_ticks = nice_tick_values_with_target(v_min, v_max, 5);
    let cat_labels = get_category_labels(chart, data_count);

    let cat_gutter = cat_labels
        .iter()
        .map(|l| str_display_width(l))
        .max()
        .unwrap_or(1)
        + 1;

    let bar_count = chart
        .series
        .iter()
        .filter(|s| s.series_type == XYSeriesType::Bar)
        .count();
    let band_h = (bar_count + 1).max(2);
    let plot_w = 44usize;
    let plot_h = band_h * data_count;

    let show_title = chart.title.as_deref().is_some_and(|t| !t.trim().is_empty());
    let show_legend = has_legend(chart);
    let show_val_title = chart
        .y_axis
        .title
        .as_deref()
        .is_some_and(|t| !t.trim().is_empty());

    let mut cur_row = 0usize;
    let title_row = if show_title {
        let r = cur_row;
        cur_row += 1;
        Some(r)
    } else {
        None
    };
    let legend_row = if show_legend {
        let r = cur_row;
        cur_row += 1;
        Some(r)
    } else {
        None
    };
    if show_title || show_legend {
        cur_row += 1;
    }

    let plot_top = cur_row;
    let plot_left = cat_gutter + 1;
    let x_axis_row = plot_top + plot_h;
    let x_label_row = x_axis_row + 1;
    let val_title_row = if show_val_title {
        Some(x_label_row + 1)
    } else {
        None
    };

    let total_w =
        (plot_left + plot_w + 4).max(chart.title.as_deref().map_or(0, str_display_width) + 2);
    let total_h = x_label_row + 1 + usize::from(show_val_title);

    let mut canvas = Canvas::new(total_w, total_h);
    let colors: Vec<String> = (0..chart.series.len())
        .map(|i| series_color(i, theme))
        .collect();

    let value_to_offset_f = |v: f64| -> f64 {
        let t = ((v - v_min) / (v_max - v_min)).clamp(0.0, 1.0);
        t * (plot_w as f64)
    };
    let value_to_col = |v: f64| -> usize {
        let t = ((v - v_min) / (v_max - v_min)).clamp(0.0, 1.0);
        plot_left + (t * (plot_w.saturating_sub(1)) as f64).round() as usize
    };
    let band_mid = |i: usize| -> usize { plot_top + i * band_h + band_h / 2 };

    // 1. Title & legend.
    if let (Some(r), Some(title)) = (title_row, chart.title.as_deref()) {
        canvas.draw_text_centered(total_w / 2, r, title.trim(), CellRole::Text);
    }
    if let Some(r) = legend_row {
        draw_legend(&mut canvas, chart, r, total_w, g, &colors);
    }

    // 2. Category Y-axis + CJK right-aligned category labels.
    for r in plot_top..(plot_top + plot_h) {
        canvas.set(plot_left - 1, r, g.v_line, CellRole::Border);
    }
    canvas.set(plot_left - 1, x_axis_row, g.origin, CellRole::Border);

    for (i, label) in cat_labels.iter().enumerate() {
        let my = band_mid(i);
        canvas.set(plot_left - 1, my, g.y_tick, CellRole::Border);
        let lw = str_display_width(label);
        let lx = cat_gutter.saturating_sub(lw + 1);
        canvas.draw_text(lx, my, label, CellRole::Text);
    }

    // 3. Value X-axis + ticks + subtle vertical grid dots.
    for c in plot_left..(plot_left + plot_w) {
        canvas.set(c, x_axis_row, g.h_line, CellRole::Border);
    }
    for &tick in &val_ticks {
        let cx = value_to_col(tick);
        canvas.set(cx, x_axis_row, g.x_tick, CellRole::Border);
        let lbl = format_tick_value(tick);
        canvas.draw_text_centered(cx, x_label_row, &lbl, CellRole::Text);
        for r in plot_top..(plot_top + plot_h) {
            if canvas.is_empty_at(cx, r) {
                canvas.set(cx, r, g.grid, CellRole::Line);
            }
        }
    }
    if let (Some(r), Some(vt)) = (val_title_row, chart.y_axis.title.as_deref()) {
        canvas.draw_text_centered(plot_left + plot_w / 2, r, vt.trim(), CellRole::Text);
    }

    // 4. Horizontal bars with 8-level sub-cell tip (`▏▎▍▌▋▊▉█` or `#`).
    let bar_entries: Vec<(usize, &[f64])> = chart
        .series
        .iter()
        .enumerate()
        .filter(|(_, s)| s.series_type == XYSeriesType::Bar)
        .map(|(i, s)| (i, s.data.as_slice()))
        .collect();

    if !bar_entries.is_empty() {
        let base_val = 0.0_f64.clamp(v_min, v_max);
        let base_off = value_to_offset_f(base_val).floor() as usize;

        for (b_idx, &(si, data)) in bar_entries.iter().enumerate() {
            let hex = &colors[si];
            for (i, &val) in data.iter().enumerate().take(data_count) {
                if !val.is_finite() {
                    continue;
                }
                let row = plot_top + i * band_h + b_idx;
                let val_off_f = value_to_offset_f(val);
                if val >= base_val {
                    let full = (val_off_f.floor() as usize).min(plot_w);
                    let frac = val_off_f - full as f64;
                    for off in base_off..full {
                        canvas.set_colored(plot_left + off, row, g.bar, CellRole::Accent, hex);
                    }
                    if full < plot_w && frac >= 0.0625 {
                        let tip = if use_ascii {
                            if frac >= 0.5 { Some('#') } else { None }
                        } else {
                            let idx = ((frac * 8.0).round() as usize).clamp(1, 8) - 1;
                            Some(H_BLOCKS[idx])
                        };
                        if let Some(ch) = tip {
                            canvas.set_colored(plot_left + full, row, ch, CellRole::Accent, hex);
                        }
                    }
                } else {
                    let lo = (val_off_f.floor() as usize).min(base_off);
                    for off in lo..=base_off.min(plot_w - 1) {
                        canvas.set_colored(plot_left + off, row, g.bar, CellRole::Accent, hex);
                    }
                }
            }
        }
    }

    // 5. Horizontal line series (`●`/`*` markers + staircase connectors).
    for (si, s) in chart.series.iter().enumerate() {
        if s.series_type != XYSeriesType::Line || s.data.is_empty() {
            continue;
        }
        let hex = &colors[si];
        let pts: Vec<(usize, usize)> = s
            .data
            .iter()
            .enumerate()
            .take(data_count)
            .filter(|(_, v)| v.is_finite())
            .map(|(i, &v)| (value_to_col(v), band_mid(i)))
            .collect();

        for seg in pts.windows(2) {
            let (c1, r1) = seg[0];
            let (c2, r2) = seg[1];
            if c1 == c2 {
                for r in r1..=r2 {
                    canvas.set_colored(c1, r, g.v_line, CellRole::Arrow, hex);
                }
            } else {
                let mid_r = (r1 + r2) / 2;
                let going_right = c2 > c1;
                for r in r1..mid_r {
                    canvas.set_colored(c1, r, g.v_line, CellRole::Arrow, hex);
                }
                canvas.set_colored(
                    c1,
                    mid_r,
                    if going_right { g.bl } else { g.br },
                    CellRole::Arrow,
                    hex,
                );
                let lo_c = c1.min(c2);
                let hi_c = c1.max(c2);
                for c in (lo_c + 1)..hi_c {
                    canvas.set_colored(c, mid_r, g.h_line, CellRole::Arrow, hex);
                }
                canvas.set_colored(
                    c2,
                    mid_r,
                    if going_right { g.tr } else { g.tl },
                    CellRole::Arrow,
                    hex,
                );
                for r in (mid_r + 1)..=r2 {
                    canvas.set_colored(c2, r, g.v_line, CellRole::Arrow, hex);
                }
            }
        }

        for &(c, r) in &pts {
            canvas.set_colored(c, r, g.point, CellRole::Arrow, hex);
        }
    }

    canvas
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ColorMode, NumericRange, XYAxis, XYChartSeries};

    fn sample_cjk_xychart(horizontal: bool) -> XYChart {
        XYChart {
            title: Some("季度营收与趋势".into()),
            horizontal,
            x_axis: XYAxis {
                title: Some("季度".into()),
                categories: Some(vec![
                    "第一季".into(),
                    "第二季".into(),
                    "第三季".into(),
                    "第四季".into(),
                ]),
                range: None,
            },
            y_axis: XYAxis {
                title: Some("万元".into()),
                categories: None,
                range: Some(NumericRange {
                    min: 0.0,
                    max: 100.0,
                }),
            },
            series: vec![
                XYChartSeries {
                    series_type: XYSeriesType::Bar,
                    label: Some("实际".into()),
                    data: vec![42.0, 68.0, 85.0, 96.0],
                },
                XYChartSeries {
                    series_type: XYSeriesType::Line,
                    label: Some("目标".into()),
                    data: vec![50.0, 65.0, 80.0, 90.0],
                },
            ],
        }
    }

    #[test]
    fn vertical_and_horizontal_cjk_xycharts_render_cleanly() {
        for horiz in [false, true] {
            let chart = sample_cjk_xychart(horiz);
            let out = render_xychart_ascii(&chart, &AsciiRenderOptions::default()).unwrap();
            for expected in [
                "季度营收与趋势",
                "第一季",
                "第四季",
                "实际",
                "目标",
                "█",
                "●",
            ] {
                assert!(
                    out.contains(expected),
                    "horizontal={horiz} missing '{expected}' in:\n{out}"
                );
            }
        }
    }

    #[test]
    fn horizontal_cjk_axis_column_aligns_identically() {
        let chart = sample_cjk_xychart(true);
        let out = render_xychart_ascii(&chart, &AsciiRenderOptions::default()).unwrap();
        // Every row that contains '┤' (y-axis tick) must have '┤' at the exact same display column!
        let mut tick_cols = Vec::new();
        for line in out.lines() {
            if let Some(byte_pos) = line.find('┤') {
                tick_cols.push(str_display_width(&line[..byte_pos]));
            }
        }
        assert_eq!(tick_cols.len(), 4);
        assert!(
            tick_cols.iter().all(|&c| c == tick_cols[0]),
            "horizontal CJK category gutter misaligned: {tick_cols:?}\n{out}"
        );
    }

    #[test]
    fn pure_ascii_and_html_color_xychart() {
        let chart = XYChart {
            title: Some("Sales".into()),
            horizontal: false,
            x_axis: XYAxis {
                title: None,
                categories: Some(vec!["Q1".into(), "Q2".into(), "Q3".into()]),
                range: None,
            },
            y_axis: XYAxis::default(),
            series: vec![
                XYChartSeries {
                    series_type: XYSeriesType::Bar,
                    label: Some("Rev".into()),
                    data: vec![10.0, 25.0, 40.0],
                },
                XYChartSeries {
                    series_type: XYSeriesType::Line,
                    label: Some("Goal".into()),
                    data: vec![15.0, 20.0, 35.0],
                },
            ],
        };

        let ascii = render_xychart_ascii(
            &chart,
            &AsciiRenderOptions {
                use_ascii: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(ascii.is_ascii(), "non-ASCII found:\n{ascii}");
        assert!(ascii.contains('#'));
        assert!(ascii.contains('*'));

        let html = render_xychart_ascii(
            &chart,
            &AsciiRenderOptions {
                color_mode: Some(ColorMode::Html),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(html.contains("<span style=\"color:"));
    }
}
