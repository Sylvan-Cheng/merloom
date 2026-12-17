//! Pie Chart Unicode/ASCII renderer (Upgrade #7).
//!
//! Renders a framed proportional horizontal bar breakdown with percentages,
//! Unicode `█`/`░` (or pure ASCII `#`/`-`) meters, exact CJK column alignment across
//! every row, optional raw values (`show_data`), and optional centered title.

use crate::error::Result;
use crate::text_metrics::str_display_width;
use crate::theme::format_num;
use crate::types::{AsciiRenderOptions, PieChart, PieSlice};

use super::color::series_color;
use super::{BoxCorners, Canvas, CellRole};

const METER_WIDTH: usize = 24;

/// Render a `PieChart` into a CJK-aligned Unicode/ASCII horizontal meter breakdown.
pub fn render_pie_ascii(chart: &PieChart, options: &AsciiRenderOptions) -> Result<String> {
    let valid_slices: Vec<&PieSlice> = chart
        .slices
        .iter()
        .filter(|s| s.value.is_finite() && s.value > 0.0)
        .collect();
    if valid_slices.is_empty() {
        return Ok(String::new());
    }

    let total: f64 = valid_slices.iter().map(|s| s.value).sum();
    if total <= 0.0 || !total.is_finite() {
        return Ok(String::new());
    }

    let use_ascii = options.use_ascii();
    let pad = options.box_border_padding().max(1);
    let theme = options.resolved_theme();

    let swatch_ch = if use_ascii { '*' } else { '■' };
    let fill_ch = if use_ascii { '#' } else { '█' };
    let empty_ch = if use_ascii { '-' } else { '░' };

    let title = chart
        .title
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty());

    let max_label_w = valid_slices
        .iter()
        .map(|s| str_display_width(&s.label))
        .max()
        .unwrap_or(1)
        .max(1);

    let raw_value_strs: Vec<String> = if chart.show_data {
        valid_slices
            .iter()
            .map(|s| format!("({})", format_num(s.value)))
            .collect()
    } else {
        Vec::new()
    };
    let max_val_w = raw_value_strs
        .iter()
        .map(|v| str_display_width(v))
        .max()
        .unwrap_or(0);

    // Row layout inside borders + padding:
    //   {swatch} {label (max_label_w)}  {meter (METER_WIDTH)}  {pct (6 chars: "100.0%")} [ {raw_val} ]
    let val_section_w = if max_val_w > 0 { 2 + max_val_w } else { 0 };
    let row_content_w = 2 + max_label_w + 2 + METER_WIDTH + 2 + 6 + val_section_w;
    let title_w = title.map_or(0, str_display_width);
    let inner_w = row_content_w.max(title_w);
    let box_w = inner_w + 2 * pad + 2;

    let header_rows = if title.is_some() { 2 } else { 0 }; // title row + divider row
    let box_h = 2 + header_rows + valid_slices.len();

    let mut canvas = Canvas::new(box_w, box_h);
    let corners = BoxCorners::single(use_ascii);
    canvas.draw_box(0, 0, box_w, box_h, corners, CellRole::Border);

    let mut cur_y = 1usize;
    if let Some(t) = title {
        let tw = str_display_width(t);
        let tx = 1 + pad + inner_w.saturating_sub(tw) / 2;
        canvas.draw_text(tx, cur_y, t, CellRole::Text);
        cur_y += 1;

        let div_l = if use_ascii { '+' } else { '├' };
        let div_r = if use_ascii { '+' } else { '┤' };
        canvas.set(0, cur_y, div_l, CellRole::Border);
        for x in 1..(box_w - 1) {
            canvas.set(x, cur_y, corners.h, CellRole::Border);
        }
        canvas.set(box_w - 1, cur_y, div_r, CellRole::Border);
        cur_y += 1;
    }

    let content_x = 1 + pad;
    let label_x = content_x + 2;
    let meter_x = label_x + max_label_w + 2;
    let pct_x = meter_x + METER_WIDTH + 2;
    let val_x = pct_x + 6 + 2;

    for (idx, slice) in valid_slices.iter().enumerate() {
        let pct = (slice.value / total) * 100.0;
        let filled = ((pct / 100.0) * METER_WIDTH as f64)
            .round()
            .clamp(0.0, METER_WIDTH as f64) as usize;
        let hex = series_color(idx, &theme);

        // Colored swatch
        canvas.set_colored(content_x, cur_y, swatch_ch, CellRole::Accent, &hex);

        // CJK-aligned slice label
        canvas.draw_text(label_x, cur_y, &slice.label, CellRole::Text);

        // Proportional horizontal meter
        for m in 0..METER_WIDTH {
            if m < filled {
                canvas.set_colored(meter_x + m, cur_y, fill_ch, CellRole::Accent, &hex);
            } else {
                canvas.set(meter_x + m, cur_y, empty_ch, CellRole::Line);
            }
        }

        // Right-aligned percentage (exact 6 columns: e.g. " 42.5%" or "100.0%")
        let pct_str = format!("{pct:5.1}%");
        canvas.draw_text(pct_x, cur_y, &pct_str, CellRole::Text);

        // Optional raw value when show_data == true
        if chart.show_data {
            canvas.draw_text(val_x, cur_y, &raw_value_strs[idx], CellRole::Text);
        }

        cur_y += 1;
    }

    Ok(canvas.render(options))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ColorMode;

    fn sample_multilingual_pie(show_data: bool) -> PieChart {
        PieChart {
            title: Some("语言占比统计 / Language Share".into()),
            show_data,
            slices: vec![
                PieSlice {
                    label: "Rust 语言".into(),
                    value: 60.0,
                },
                PieSlice {
                    label: "日本語".into(),
                    value: 25.0,
                },
                PieSlice {
                    label: "Сервер".into(),
                    value: 10.0,
                },
                PieSlice {
                    label: "A测试1".into(),
                    value: 5.0,
                },
            ],
        }
    }

    #[test]
    fn pie_cjk_ja_ru_en_rows_have_exact_equal_display_width() {
        for show_data in [false, true] {
            let chart = sample_multilingual_pie(show_data);
            let out = render_pie_ascii(&chart, &AsciiRenderOptions::default()).unwrap();
            let lines: Vec<&str> = out.lines().collect();
            assert!(!lines.is_empty());
            let expected = str_display_width(lines[0]);
            for (i, line) in lines.iter().enumerate() {
                assert_eq!(
                    str_display_width(line),
                    expected,
                    "pie row {i} misaligned (show_data={show_data}):\n{out}"
                );
            }
            assert!(out.contains("60.0%"));
            assert!(out.contains("25.0%"));
            assert!(out.contains('█'));
            assert!(out.contains('░'));
            if show_data {
                assert!(out.contains("(60)"));
                assert!(out.contains("(5)"));
            } else {
                assert!(!out.contains("(60)"));
            }
        }
    }

    #[test]
    fn pie_pure_ascii_and_color_modes() {
        let chart = PieChart {
            title: Some("Budget".into()),
            show_data: true,
            slices: vec![
                PieSlice {
                    label: "R&D".into(),
                    value: 75.5,
                },
                PieSlice {
                    label: "Ops".into(),
                    value: 24.5,
                },
            ],
        };

        let ascii = render_pie_ascii(
            &chart,
            &AsciiRenderOptions {
                use_ascii: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(ascii.is_ascii(), "non-ASCII found:\n{ascii}");
        assert!(ascii.contains('#'));
        assert!(ascii.contains('-'));
        assert!(ascii.contains("(75.5)"));

        let html = render_pie_ascii(
            &chart,
            &AsciiRenderOptions {
                color_mode: Some(ColorMode::Html),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(html.contains("<span style=\"color:"));
        assert!(html.contains("R&amp;D"));
    }
}
