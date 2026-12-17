//! ANSI16 / ANSI256 / Truecolor / HTML terminal colorizer for ASCII/Unicode diagrams.

use std::fmt::Write as _;

use crate::text_metrics::escape_xml;
use crate::theme::sanitize_css_value;
use crate::types::{AsciiRenderOptions, AsciiTheme, ColorMode};

use super::{Canvas, Cell, CellRole};

const ANSI_RESET: &str = "\x1b[0m";

/// Standard 16-color ANSI palette as `(sgr_code, r, g, b)`.
const ANSI16_PALETTE: [(u8, u8, u8, u8); 16] = [
    (30, 0, 0, 0),       // black
    (31, 128, 0, 0),     // red
    (32, 0, 128, 0),     // green
    (33, 128, 128, 0),   // yellow
    (34, 0, 0, 128),     // blue
    (35, 128, 0, 128),   // magenta
    (36, 0, 128, 128),   // cyan
    (37, 192, 192, 192), // white (light gray)
    (90, 128, 128, 128), // bright black (dark gray)
    (91, 255, 0, 0),     // bright red
    (92, 0, 255, 0),     // bright green
    (93, 255, 255, 0),   // bright yellow
    (94, 0, 0, 255),     // bright blue
    (95, 255, 0, 255),   // bright magenta
    (96, 0, 255, 255),   // bright cyan
    (97, 255, 255, 255), // bright white
];

/// Harmonious neutral fallback series palette for XYChart and Pie charts (aligned with SVG defaults).
const SERIES_PALETTE: [&str; 8] = [
    "#3b82f6", // blue
    "#e07a5f", // terracotta
    "#2a9d8f", // teal
    "#c48618", // amber
    "#9b72cf", // purple
    "#d6688a", // rose
    "#4ea8de", // sky
    "#b0784e", // copper
];

/// Returns a color string for series/slice index `idx`, honoring `theme.palette`,
/// `theme.accent` for index 0, and the built-in fallback series palette.
pub fn series_color(idx: usize, theme: &AsciiTheme) -> String {
    if let Some(palette) = &theme.palette {
        let valid: Vec<String> = palette
            .iter()
            .map(|c| sanitize_css_value(c))
            .filter(|c| !c.is_empty())
            .collect();
        if !valid.is_empty() {
            return valid[idx % valid.len()].clone();
        }
    }
    if idx == 0
        && let Some(accent) = &theme.accent
    {
        let cleaned = sanitize_css_value(accent);
        if !cleaned.is_empty() {
            return cleaned;
        }
    }
    SERIES_PALETTE[idx % SERIES_PALETTE.len()].to_string()
}

/// Parse `#RGB`, `#RRGGBB`, or `#RRGGBBAA` (with or without leading `#`) into `(r, g, b)`.
pub fn parse_hex(hex: &str) -> Option<(u8, u8, u8)> {
    let h = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
    let bytes = h.as_bytes();
    match bytes.len() {
        3 => {
            let r = hex_nibble(bytes[0])?;
            let g = hex_nibble(bytes[1])?;
            let b = hex_nibble(bytes[2])?;
            Some((r * 17, g * 17, b * 17))
        }
        6 | 8 => {
            let r = u8::from_str_radix(&h[0..2], 16).ok()?;
            let g = u8::from_str_radix(&h[2..4], 16).ok()?;
            let b = u8::from_str_radix(&h[4..6], 16).ok()?;
            Some((r, g, b))
        }
        _ => None,
    }
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Resolve the hex color string for a `CellRole` using the active `AsciiTheme`.
pub fn role_color(role: CellRole, theme: &AsciiTheme) -> Option<&str> {
    match role {
        CellRole::Empty => None,
        CellRole::Text => Some(&theme.fg),
        CellRole::Border => Some(&theme.border),
        CellRole::Line => Some(&theme.line),
        CellRole::Arrow => Some(&theme.arrow),
        CellRole::Accent => Some(theme.accent.as_deref().unwrap_or(&theme.arrow)),
        CellRole::Corner => Some(theme.corner.as_deref().unwrap_or(&theme.line)),
        CellRole::Junction => Some(theme.junction.as_deref().unwrap_or(&theme.border)),
    }
}

/// Map an RGB triple to the closest standard 16-color ANSI foreground SGR code (30..37, 90..97).
pub fn rgb_to_ansi16(r: u8, g: u8, b: u8) -> u8 {
    let mut best_code = 37;
    let mut best_dist = i64::MAX;
    for &(code, pr, pg, pb) in &ANSI16_PALETTE {
        let dr = i64::from(r) - i64::from(pr);
        let dg = i64::from(g) - i64::from(pg);
        let db = i64::from(b) - i64::from(pb);
        let dist = dr * dr + dg * dg + db * db;
        if dist < best_dist {
            best_dist = dist;
            best_code = code;
        }
    }
    best_code
}

/// Map an RGB triple to the closest xterm 256-color palette index (16..=255).
pub fn rgb_to_ansi256(r: u8, g: u8, b: u8) -> u8 {
    let avg = (f64::from(r) + f64::from(g) + f64::from(b)) / 3.0;
    let max_diff = (f64::from(r) - avg)
        .abs()
        .max((f64::from(g) - avg).abs())
        .max((f64::from(b) - avg).abs());

    if max_diff < 10.0 {
        let gray = ((avg / 255.0) * 23.0).round().clamp(0.0, 23.0) as u8;
        return 232 + gray;
    }

    let to_cube = |v: u8| -> u8 {
        if v < 48 {
            0
        } else if v < 115 {
            1
        } else {
            ((u16::from(v) - 35) / 40).min(5) as u8
        }
    };

    16 + 36 * to_cube(r) + 6 * to_cube(g) + to_cube(b)
}

/// Render an entire `Canvas` to a string, honoring `ColorMode`, `AsciiTheme`, CJK continuations,
/// and per-line trailing whitespace trimming.
pub fn render_canvas(canvas: &Canvas, options: &AsciiRenderOptions) -> String {
    let mode = options.color_mode();
    let theme = options.resolved_theme();

    let mut lines: Vec<String> = Vec::with_capacity(canvas.height());

    for y in 0..canvas.height() {
        let row = canvas.row_cells(y);
        // Find last non-empty/non-space cell index (trimming trailing spaces).
        let mut last_non_space: Option<usize> = None;
        for (x, cell) in row.iter().enumerate() {
            match *cell {
                Cell::Char(' ', _) => {}
                Cell::Char(_, _) | Cell::WideContinuation => {
                    last_non_space = Some(x);
                }
            }
        }

        let Some(end_x) = last_non_space else {
            lines.push(String::new());
            continue;
        };

        let rendered = match mode {
            ColorMode::None | ColorMode::Auto => render_row_plain(&row[..=end_x]),
            ColorMode::Ansi16 | ColorMode::Ansi256 | ColorMode::Truecolor => {
                render_row_ansi(canvas, y, &row[..=end_x], &theme, mode)
            }
            ColorMode::Html => render_row_html(canvas, y, &row[..=end_x], &theme),
        };
        lines.push(rendered);
    }

    // Trim trailing completely blank lines while preserving internal spacing.
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }

    lines.join("\n")
}

fn render_row_plain(row: &[Cell]) -> String {
    let mut out = String::with_capacity(row.len());
    for cell in row {
        if let Cell::Char(ch, _) = *cell {
            out.push(ch);
        }
    }
    out
}

fn effective_color<'a>(
    canvas: &'a Canvas,
    x: usize,
    y: usize,
    ch: char,
    role: CellRole,
    theme: &'a AsciiTheme,
) -> Option<&'a str> {
    if ch == ' ' && role == CellRole::Empty {
        return None;
    }
    if let Some(hex) = canvas.color_override(x, y) {
        return Some(hex);
    }
    if ch == ' ' && !matches!(role, CellRole::Text) {
        return None;
    }
    role_color(role, theme)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnsiCode {
    Truecolor(u8, u8, u8),
    Ansi256(u8),
    Ansi16(u8),
}

fn resolve_ansi_code(hex: &str, mode: ColorMode) -> Option<AnsiCode> {
    let (r, g, b) = parse_hex(hex)?;
    match mode {
        ColorMode::Truecolor => Some(AnsiCode::Truecolor(r, g, b)),
        ColorMode::Ansi256 => Some(AnsiCode::Ansi256(rgb_to_ansi256(r, g, b))),
        ColorMode::Ansi16 => Some(AnsiCode::Ansi16(rgb_to_ansi16(r, g, b))),
        ColorMode::None | ColorMode::Auto | ColorMode::Html => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum HtmlColor {
    Rgb(u8, u8, u8),
    Css(String),
}

impl HtmlColor {
    fn write_css(&self, out: &mut String) {
        match self {
            Self::Rgb(r, g, b) => {
                let _ = write!(out, "#{r:02x}{g:02x}{b:02x}");
            }
            Self::Css(val) => out.push_str(&escape_xml(val)),
        }
    }
}

fn resolve_html_color(raw: &str) -> HtmlColor {
    if let Some((r, g, b)) = parse_hex(raw) {
        return HtmlColor::Rgb(r, g, b);
    }
    let safe = sanitize_css_value(raw);
    if !safe.is_empty() {
        HtmlColor::Css(safe)
    } else {
        HtmlColor::Rgb(0xe4, 0xe4, 0xe7)
    }
}

fn render_row_ansi(
    canvas: &Canvas,
    y: usize,
    row: &[Cell],
    theme: &AsciiTheme,
    mode: ColorMode,
) -> String {
    let mut out = String::with_capacity(row.len() * 2);
    let mut active_raw: Option<&str> = None;
    let mut active_code: Option<AnsiCode> = None;
    let mut buf = String::new();

    let flush = |out: &mut String,
                 active_raw: &mut Option<&str>,
                 active_code: &mut Option<AnsiCode>,
                 buf: &mut String| {
        if buf.is_empty() {
            return;
        }
        match *active_code {
            Some(AnsiCode::Truecolor(r, g, b)) => {
                let _ = write!(out, "\x1b[38;2;{r};{g};{b}m{buf}{ANSI_RESET}");
            }
            Some(AnsiCode::Ansi256(idx)) => {
                let _ = write!(out, "\x1b[38;5;{idx}m{buf}{ANSI_RESET}");
            }
            Some(AnsiCode::Ansi16(code)) => {
                let _ = write!(out, "\x1b[{code}m{buf}{ANSI_RESET}");
            }
            None => out.push_str(buf),
        }
        buf.clear();
        *active_raw = None;
        *active_code = None;
    };

    for (x, cell) in row.iter().enumerate() {
        let Cell::Char(ch, role) = *cell else {
            continue;
        };

        let next_raw = effective_color(canvas, x, y, ch, role, theme);
        if next_raw == active_raw {
            buf.push(ch);
            continue;
        }

        let next_code = next_raw.and_then(|hex| resolve_ansi_code(hex, mode));
        if next_code == active_code {
            active_raw = next_raw;
            buf.push(ch);
        } else {
            flush(&mut out, &mut active_raw, &mut active_code, &mut buf);
            active_raw = next_raw;
            active_code = next_code;
            buf.push(ch);
        }
    }
    flush(&mut out, &mut active_raw, &mut active_code, &mut buf);
    out
}

fn render_row_html(canvas: &Canvas, y: usize, row: &[Cell], theme: &AsciiTheme) -> String {
    let mut out = String::with_capacity(row.len() * 3);
    let mut active_raw: Option<&str> = None;
    let mut active_color: Option<HtmlColor> = None;
    let mut buf = String::new();

    let flush = |out: &mut String,
                 active_raw: &mut Option<&str>,
                 active_color: &mut Option<HtmlColor>,
                 buf: &mut String| {
        if buf.is_empty() {
            return;
        }
        let escaped = escape_xml(buf);
        if let Some(color) = active_color.as_ref() {
            out.push_str("<span style=\"color:");
            color.write_css(out);
            out.push_str("\">");
            out.push_str(&escaped);
            out.push_str("</span>");
        } else {
            out.push_str(&escaped);
        }
        buf.clear();
        *active_raw = None;
        *active_color = None;
    };

    for (x, cell) in row.iter().enumerate() {
        let Cell::Char(ch, role) = *cell else {
            continue;
        };

        let next_raw = effective_color(canvas, x, y, ch, role, theme);
        let is_wide = x + 1 < row.len() && row[x + 1] == Cell::WideContinuation;

        if is_wide {
            let next_color = if next_raw == active_raw {
                active_color.clone()
            } else {
                next_raw.map(resolve_html_color)
            };
            flush(&mut out, &mut active_raw, &mut active_color, &mut buf);
            let mut ch_buf = [0u8; 4];
            let escaped = escape_xml(ch.encode_utf8(&mut ch_buf));
            if let Some(color) = next_color.as_ref() {
                out.push_str("<span style=\"color:");
                color.write_css(&mut out);
                out.push_str(";display:inline-block;width:2ch;text-align:center\">");
                out.push_str(&escaped);
                out.push_str("</span>");
            } else {
                out.push_str("<span style=\"display:inline-block;width:2ch;text-align:center\">");
                out.push_str(&escaped);
                out.push_str("</span>");
            }
            continue;
        }

        if next_raw == active_raw {
            buf.push(ch);
            continue;
        }

        let next_color = next_raw.map(resolve_html_color);
        if next_color == active_color {
            active_raw = next_raw;
            buf.push(ch);
        } else {
            flush(&mut out, &mut active_raw, &mut active_color, &mut buf);
            active_raw = next_raw;
            active_color = next_color;
            buf.push(ch);
        }
    }
    flush(&mut out, &mut active_raw, &mut active_color, &mut buf);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::PartialAsciiTheme;

    #[test]
    fn parse_hex_rgb_and_rrggbb() {
        assert_eq!(parse_hex("#f0a"), Some((255, 0, 170)));
        assert_eq!(parse_hex("0f8"), Some((0, 255, 136)));
        assert_eq!(parse_hex("#1e293b"), Some((30, 41, 59)));
        assert_eq!(parse_hex("#a7c080ff"), Some((167, 192, 128)));
        assert_eq!(parse_hex("var(--fg)"), None);
        assert_eq!(parse_hex("zzzzzz"), None);
    }

    #[test]
    fn all_five_color_modes_and_html_escaping() {
        let mut canvas = Canvas::new(14, 1);
        canvas.set(0, 0, '┌', CellRole::Border);
        canvas.draw_text(1, 0, "A<B>&C", CellRole::Text);
        canvas.set(7, 0, '►', CellRole::Arrow);

        let base_theme = PartialAsciiTheme {
            fg: Some("#f00".to_string()),
            border: Some("#00ff00".to_string()),
            arrow: Some("#0000ff".to_string()),
            ..Default::default()
        };

        // 1. None
        let plain = render_canvas(
            &canvas,
            &AsciiRenderOptions {
                color_mode: Some(ColorMode::None),
                theme: Some(base_theme.clone()),
                ..Default::default()
            },
        );
        assert_eq!(plain, "┌A<B>&C►");
        assert!(!plain.contains('\x1b'));
        assert!(!plain.contains("<span"));

        // 2. Ansi16
        let ansi16 = render_canvas(
            &canvas,
            &AsciiRenderOptions {
                color_mode: Some(ColorMode::Ansi16),
                theme: Some(base_theme.clone()),
                ..Default::default()
            },
        );
        assert!(ansi16.contains("\x1b[92m┌\x1b[0m"));
        assert!(ansi16.contains("\x1b[91mA<B>&C\x1b[0m"));
        assert!(ansi16.contains("\x1b[94m►\x1b[0m"));

        // 3. Ansi256
        let ansi256 = render_canvas(
            &canvas,
            &AsciiRenderOptions {
                color_mode: Some(ColorMode::Ansi256),
                theme: Some(base_theme.clone()),
                ..Default::default()
            },
        );
        assert!(ansi256.contains("\x1b[38;5;"));
        assert!(ansi256.contains("A<B>&C\x1b[0m"));

        // 4. Truecolor
        let tc = render_canvas(
            &canvas,
            &AsciiRenderOptions {
                color_mode: Some(ColorMode::Truecolor),
                theme: Some(base_theme.clone()),
                ..Default::default()
            },
        );
        assert!(tc.contains("\x1b[38;2;0;255;0m┌\x1b[0m"));
        assert!(tc.contains("\x1b[38;2;255;0;0mA<B>&C\x1b[0m"));
        assert!(tc.contains("\x1b[38;2;0;0;255m►\x1b[0m"));

        // 5. Html (coalesced spans + XML-escaped `<>&`)
        let html = render_canvas(
            &canvas,
            &AsciiRenderOptions {
                color_mode: Some(ColorMode::Html),
                theme: Some(base_theme),
                ..Default::default()
            },
        );
        assert_eq!(
            html,
            "<span style=\"color:#00ff00\">┌</span><span style=\"color:#ff0000\">A&lt;B&gt;&amp;C</span><span style=\"color:#0000ff\">►</span>"
        );
    }

    #[test]
    fn coalesces_consecutive_same_role_cells() {
        let mut canvas = Canvas::new(10, 1);
        canvas.draw_text(0, 0, "hello", CellRole::Text);
        let opts = AsciiRenderOptions {
            color_mode: Some(ColorMode::Truecolor),
            ..Default::default()
        };
        let out = render_canvas(&canvas, &opts);
        // Exactly one ANSI open and one reset for all 5 characters.
        assert_eq!(out.matches("\x1b[38;2;").count(), 1);
        assert_eq!(out.matches("\x1b[0m").count(), 1);
    }

    #[test]
    fn html_mode_keeps_ascii_coalesced_and_wraps_cjk_wide_cells_in_2ch_spans() {
        let theme = PartialAsciiTheme {
            fg: Some("#d3c6aa".to_string()),
            border: Some("#7a8478".to_string()),
            ..Default::default()
        };
        let opts = AsciiRenderOptions {
            color_mode: Some(ColorMode::Html),
            theme: Some(theme),
            ..Default::default()
        };

        // Pure ASCII remains coalesced without inline-block 2ch wrappers.
        let mut ascii_canvas = Canvas::new(10, 1);
        ascii_canvas.set(0, 0, '│', CellRole::Border);
        ascii_canvas.draw_text(1, 0, "hello", CellRole::Text);
        ascii_canvas.set(6, 0, '│', CellRole::Border);
        let ascii_html = render_canvas(&ascii_canvas, &opts);
        assert_eq!(
            ascii_html,
            "<span style=\"color:#7a8478\">│</span><span style=\"color:#d3c6aa\">hello</span><span style=\"color:#7a8478\">│</span>"
        );
        assert!(!ascii_html.contains("width:2ch"));

        // CJK double-width glyphs are wrapped in fixed 2ch inline-block spans (with and without color).
        let mut cjk_canvas = Canvas::new(12, 1);
        cjk_canvas.set(0, 0, '│', CellRole::Border);
        cjk_canvas.draw_text(1, 0, "A中文B", CellRole::Text);
        cjk_canvas.set(7, 0, '字', CellRole::Empty);
        cjk_canvas.set(9, 0, '│', CellRole::Border);
        let cjk_html = render_canvas(&cjk_canvas, &opts);
        assert_eq!(
            cjk_html,
            "<span style=\"color:#7a8478\">│</span>\
             <span style=\"color:#d3c6aa\">A</span>\
             <span style=\"color:#d3c6aa;display:inline-block;width:2ch;text-align:center\">中</span>\
             <span style=\"color:#d3c6aa;display:inline-block;width:2ch;text-align:center\">文</span>\
             <span style=\"color:#d3c6aa\">B</span>\
             <span style=\"display:inline-block;width:2ch;text-align:center\">字</span>\
             <span style=\"color:#7a8478\">│</span>"
        );
    }
}
