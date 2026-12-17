pub mod class_diagram;
pub mod er_diagram;
pub mod flowchart;
pub mod pie;
pub mod sequence;
pub mod xychart;

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::text_metrics::{
    LINE_HEIGHT_RATIO, MultilineMetrics, TEXT_BASELINE_SHIFT, escape_xml, measure_multiline_text,
};
use crate::theme::{Num, sanitize_css_value};
use crate::types::{CurveStyle, Point};

pub(crate) const STROKE_BOX: f64 = 1.25;
pub(crate) const STROKE_DIVIDER: f64 = 1.0;
pub(crate) const STROKE_EDGE: f64 = 1.25;
pub(crate) const STROKE_EDGE_THICK: f64 = 2.25;
pub(crate) const CORNER_RADIUS: f64 = 6.0;

/// Harmonious data-viz palette that works across light, dark, and CSS-variable themes.
/// Series 0 respects the theme's `--accent` token with a clean blue fallback.
pub(crate) const SERIES_PALETTE: [&str; 10] = [
    "var(--accent, #3b82f6)",
    "#e07a5f",
    "#2a9d8f",
    "#c48618",
    "#9b72cf",
    "#d6688a",
    "#4ea8de",
    "#b0784e",
    "#c97b4b",
    "#5e81ac",
];

/// Return the default CSS color string for a chart/pie series index.
pub fn series_color(index: usize) -> &'static str {
    SERIES_PALETTE[index % SERIES_PALETTE.len()]
}

/// Resolve the CSS color expression for a chart/pie series index, honoring both explicit
/// `RenderOptions.palette` entries (`--series-1..k`) and CSS-level `--series-1..10` overrides.
pub(crate) fn series_color_with_palette(index: usize, palette: &[String]) -> String {
    if !palette.is_empty() {
        let slot = (index % palette.len()) + 1;
        format!("var(--series-{slot})")
    } else {
        let slot = (index % SERIES_PALETTE.len()) + 1;
        let fallback = series_color(index);
        format!("var(--series-{slot}, {fallback})")
    }
}

/// Push a non-empty string segment into an SVG parts vector.
pub(crate) fn push_non_empty(parts: &mut Vec<String>, item: String) {
    if !item.is_empty() {
        parts.push(item);
    }
}

/// Look up a CSS property in an optional inline style map, sanitize it safely
/// (preserving `var(...)`, `rgb(...)`, `color-mix(...)`, hex colors, etc.), and
/// return `None` if absent or empty after sanitization.
pub fn resolve_css_prop(style: Option<&BTreeMap<String, String>>, key: &str) -> Option<String> {
    let map = style?;
    let raw = map.get(key).or_else(|| {
        map.iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
    })?;
    let cleaned = sanitize_css_value(raw).trim().to_string();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// Encode an arbitrary color string (including `var(--diagram-success)`) into a
/// deterministic, collision-free XML ID suffix.
pub fn marker_color_suffix(color: &str) -> String {
    let mut out = String::with_capacity(color.len() + 8);
    for b in color.bytes() {
        if b.is_ascii_alphanumeric() {
            out.push(b as char);
        } else {
            let _ = write!(out, "_{b:02x}");
        }
    }
    out
}

/// True if `text` contains inline `<code>` formatting markup.
pub fn has_code_markup(text: &str) -> bool {
    if !text.contains('<') {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    lower.contains("<code>") || lower.contains("<code ")
}

/// Convert a polyline into an SVG `<path>` `d` string according to the selected `CurveStyle`.
pub fn polyline_to_path(points: &[Point], curve: CurveStyle, corner_radius: f64) -> String {
    match curve {
        CurveStyle::Rounded => polyline_to_rounded_path(points, corner_radius),
        CurveStyle::Linear => polyline_to_rounded_path(points, 0.0),
        CurveStyle::Basis => polyline_to_basis_path(points),
    }
}

/// Convert a polyline into a smooth quadratic B-spline SVG `<path>` that preserves exact
/// start and end tangent directions for crisp arrowhead alignment.
pub fn polyline_to_basis_path(points: &[Point]) -> String {
    let mut clean: Vec<Point> = Vec::with_capacity(points.len());
    for &p in points {
        if let Some(&last) = clean.last()
            && (p.x - last.x).hypot(p.y - last.y) < 1e-4
        {
            continue;
        }
        clean.push(p);
    }
    if clean.is_empty() {
        return String::new();
    }
    if clean.len() == 1 {
        return format!("M{},{}", Num(clean[0].x), Num(clean[0].y));
    }
    if clean.len() == 2 {
        return format!(
            "M{},{} L{},{}",
            Num(clean[0].x),
            Num(clean[0].y),
            Num(clean[1].x),
            Num(clean[1].y),
        );
    }

    let mut d = String::with_capacity(clean.len() * 24);
    let _ = write!(d, "M{},{}", Num(clean[0].x), Num(clean[0].y));
    let first_mid_x = (clean[0].x + clean[1].x) * 0.5;
    let first_mid_y = (clean[0].y + clean[1].y) * 0.5;
    let _ = write!(d, " L{},{}", Num(first_mid_x), Num(first_mid_y));
    for i in 1..clean.len() - 1 {
        let ctrl = clean[i];
        let next = clean[i + 1];
        let mid_x = (ctrl.x + next.x) * 0.5;
        let mid_y = (ctrl.y + next.y) * 0.5;
        let _ = write!(
            d,
            " Q{},{} {},{}",
            Num(ctrl.x),
            Num(ctrl.y),
            Num(mid_x),
            Num(mid_y),
        );
    }
    let last = *clean.last().unwrap();
    let _ = write!(d, " L{},{}", Num(last.x), Num(last.y));
    d
}

/// Convert an orthogonal (or arbitrary) polyline into an SVG `<path>` `d` attribute
/// with smooth quadratic Bézier (`Q`) corners of radius `corner_radius`, clamped to
/// half of each adjacent segment length so consecutive bends never overshoot.
pub fn polyline_to_rounded_path(points: &[Point], corner_radius: f64) -> String {
    if points.is_empty() {
        return String::new();
    }

    // Deduplicate consecutive near-coincident points.
    let mut dedup: Vec<Point> = Vec::with_capacity(points.len());
    for &p in points {
        if let Some(&last) = dedup.last()
            && (p.x - last.x).hypot(p.y - last.y) < 1e-4
        {
            continue;
        }
        dedup.push(p);
    }

    if dedup.len() == 1 {
        return format!("M{},{}", Num(dedup[0].x), Num(dedup[0].y));
    }

    // Simplify strictly collinear forward points to avoid degenerate zero-angle corners.
    let mut clean: Vec<Point> = Vec::with_capacity(dedup.len());
    clean.push(dedup[0]);
    for i in 1..dedup.len() - 1 {
        let prev = *clean.last().unwrap();
        let curr = dedup[i];
        let next = dedup[i + 1];
        let v1x = curr.x - prev.x;
        let v1y = curr.y - prev.y;
        let v2x = next.x - curr.x;
        let v2y = next.y - curr.y;
        let cross = (v1x * v2y - v1y * v2x).abs();
        let dot = v1x * v2x + v1y * v2y;
        let l1 = v1x.hypot(v1y);
        let l2 = v2x.hypot(v2y);
        if l1 > 1e-6 && l2 > 1e-6 && cross / (l1 * l2) < 1e-4 && dot > 0.0 {
            continue;
        }
        clean.push(curr);
    }
    clean.push(*dedup.last().unwrap());

    if clean.len() == 2 {
        return format!(
            "M{},{} L{},{}",
            Num(clean[0].x),
            Num(clean[0].y),
            Num(clean[1].x),
            Num(clean[1].y),
        );
    }

    let radius = corner_radius.max(0.0);
    let mut d = String::with_capacity(clean.len() * 32);
    let _ = write!(d, "M{},{}", Num(clean[0].x), Num(clean[0].y));

    for i in 1..clean.len() - 1 {
        let prev = clean[i - 1];
        let curr = clean[i];
        let next = clean[i + 1];

        let v1x = prev.x - curr.x;
        let v1y = prev.y - curr.y;
        let len1 = v1x.hypot(v1y);

        let v2x = next.x - curr.x;
        let v2y = next.y - curr.y;
        let len2 = v2x.hypot(v2y);

        let r = radius.min(len1 * 0.5).min(len2 * 0.5);
        if !r.is_finite() || r < 0.25 || len1 < 1e-6 || len2 < 1e-6 {
            let _ = write!(d, " L{},{}", Num(curr.x), Num(curr.y));
        } else {
            let in_x = curr.x + (v1x / len1) * r;
            let in_y = curr.y + (v1y / len1) * r;
            let out_x = curr.x + (v2x / len2) * r;
            let out_y = curr.y + (v2y / len2) * r;
            let _ = write!(
                d,
                " L{},{} Q{},{} {},{}",
                Num(in_x),
                Num(in_y),
                Num(curr.x),
                Num(curr.y),
                Num(out_x),
                Num(out_y),
            );
        }
    }

    let last = *clean.last().unwrap();
    let _ = write!(d, " L{},{}", Num(last.x), Num(last.y));
    d
}

/// Walk along a polyline to an arbitrary arc-length fraction `frac` in `[0.0, 1.0]`.
pub fn polyline_point_at_fraction(points: &[Point], frac: f64) -> Point {
    if points.is_empty() {
        return Point::new(0.0, 0.0);
    }
    if points.len() == 1 {
        return points[0];
    }

    let total_len: f64 = points
        .windows(2)
        .map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y))
        .sum();
    if total_len <= 1e-9 {
        return points[0];
    }

    let target = total_len * frac.clamp(0.0, 1.0);
    let mut walked = 0.0;
    for pair in points.windows(2) {
        let dx = pair[1].x - pair[0].x;
        let dy = pair[1].y - pair[0].y;
        let seg_len = dx.hypot(dy);
        if walked + seg_len >= target {
            let t = if seg_len > 1e-9 {
                (target - walked) / seg_len
            } else {
                0.0
            };
            return Point::new(pair[0].x + dx * t, pair[0].y + dy * t);
        }
        walked += seg_len;
    }

    *points.last().unwrap()
}

/// Compute the arc-length 50% midpoint of a polyline (always lies on the path).
pub fn polyline_midpoint(points: &[Point]) -> Point {
    polyline_point_at_fraction(points, 0.5)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BarSide {
    Top,
    Right,
    Bottom,
    Left,
}

fn rounded_bar_path(
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    radius: f64,
    side: BarSide,
    closed: bool,
) -> String {
    let w = w.max(0.0);
    let h = h.max(0.0);
    if !closed && (w <= 1e-4 || h <= 1e-4) {
        return String::new();
    }

    let (s0, c1, c2, s3, depth, span, dx, dy, sx, sy) = match side {
        BarSide::Top => (
            (x, y + h),
            (x, y),
            (x + w, y),
            (x + w, y + h),
            h,
            w,
            0.0,
            -1.0,
            1.0,
            0.0,
        ),
        BarSide::Right => (
            (x, y),
            (x + w, y),
            (x + w, y + h),
            (x, y + h),
            w,
            h,
            1.0,
            0.0,
            0.0,
            1.0,
        ),
        BarSide::Bottom => (
            (x, y),
            (x, y + h),
            (x + w, y + h),
            (x + w, y),
            h,
            w,
            0.0,
            1.0,
            1.0,
            0.0,
        ),
        BarSide::Left => (
            (x + w, y),
            (x, y),
            (x, y + h),
            (x + w, y + h),
            w,
            h,
            -1.0,
            0.0,
            0.0,
            1.0,
        ),
    };

    let rr = radius.max(0.0).min(span * 0.5).min(depth);
    let mut out = String::with_capacity(96);
    if rr < 0.1 {
        let _ = write!(
            out,
            "M{},{} L{},{} L{},{} L{},{}",
            Num(s0.0),
            Num(s0.1),
            Num(c1.0),
            Num(c1.1),
            Num(c2.0),
            Num(c2.1),
            Num(s3.0),
            Num(s3.1),
        );
    } else {
        let p1_out = (c1.0 + sx * rr, c1.1 + sy * rr);
        let p2_in = (c2.0 - sx * rr, c2.1 - sy * rr);
        if depth - rr <= 0.05 {
            let _ = write!(
                out,
                "M{},{} Q{},{} {},{} L{},{} Q{},{} {},{}",
                Num(s0.0),
                Num(s0.1),
                Num(c1.0),
                Num(c1.1),
                Num(p1_out.0),
                Num(p1_out.1),
                Num(p2_in.0),
                Num(p2_in.1),
                Num(c2.0),
                Num(c2.1),
                Num(s3.0),
                Num(s3.1),
            );
        } else {
            let p1_in = (c1.0 - dx * rr, c1.1 - dy * rr);
            let p2_out = (c2.0 - dx * rr, c2.1 - dy * rr);
            let _ = write!(
                out,
                "M{},{} L{},{} Q{},{} {},{} L{},{} Q{},{} {},{} L{},{}",
                Num(s0.0),
                Num(s0.1),
                Num(p1_in.0),
                Num(p1_in.1),
                Num(c1.0),
                Num(c1.1),
                Num(p1_out.0),
                Num(p1_out.1),
                Num(p2_in.0),
                Num(p2_in.1),
                Num(c2.0),
                Num(c2.1),
                Num(p2_out.0),
                Num(p2_out.1),
                Num(s3.0),
                Num(s3.1),
            );
        }
    }
    if closed {
        out.push_str(" Z");
    }
    out
}

/// SVG `<path>` for a rectangle with rounded top corners and a flat bottom edge.
pub fn rounded_top_rect_path(x: f64, y: f64, w: f64, h: f64, radius: f64) -> String {
    rounded_bar_path(x, y, w, h, radius, BarSide::Top, true)
}

/// SVG `<path>` for the open 3-sided stroke of a vertical bar (left, rounded top, right —
/// omitting the flat bottom edge so the bar sits razor-flush on the X-axis with no double stroke).
pub fn rounded_top_open_path(x: f64, y: f64, w: f64, h: f64, radius: f64) -> String {
    rounded_bar_path(x, y, w, h, radius, BarSide::Top, false)
}

/// SVG `<path>` for a rectangle with rounded right corners and a flat left edge.
pub fn rounded_right_rect_path(x: f64, y: f64, w: f64, h: f64, radius: f64) -> String {
    rounded_bar_path(x, y, w, h, radius, BarSide::Right, true)
}

/// SVG `<path>` for the open 3-sided stroke of a horizontal bar (top, rounded right, bottom —
/// omitting the flat left edge so the bar sits razor-flush on the Y-axis with no double stroke).
pub fn rounded_right_open_path(x: f64, y: f64, w: f64, h: f64, radius: f64) -> String {
    rounded_bar_path(x, y, w, h, radius, BarSide::Right, false)
}

/// SVG `<path>` for a rectangle with rounded bottom corners and a flat top edge.
pub fn rounded_bottom_rect_path(x: f64, y: f64, w: f64, h: f64, radius: f64) -> String {
    rounded_bar_path(x, y, w, h, radius, BarSide::Bottom, true)
}

/// SVG `<path>` for the open 3-sided stroke of a negative vertical bar (left, rounded bottom,
/// right — omitting the flat top edge so the bar sits razor-flush against the y = 0 axis line).
pub fn rounded_bottom_open_path(x: f64, y: f64, w: f64, h: f64, radius: f64) -> String {
    rounded_bar_path(x, y, w, h, radius, BarSide::Bottom, false)
}

/// SVG `<path>` for a rectangle with rounded left corners and a flat right edge.
pub fn rounded_left_rect_path(x: f64, y: f64, w: f64, h: f64, radius: f64) -> String {
    rounded_bar_path(x, y, w, h, radius, BarSide::Left, true)
}

/// SVG `<path>` for the open 3-sided stroke of a negative horizontal bar (top, rounded left,
/// bottom — omitting the flat right edge so the bar sits razor-flush against the x = 0 axis line).
pub fn rounded_left_open_path(x: f64, y: f64, w: f64, h: f64, radius: f64) -> String {
    rounded_bar_path(x, y, w, h, radius, BarSide::Left, false)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct InlineStyleState {
    bold: u16,
    italic: u16,
    underline: u16,
    strike: u16,
    code: u16,
}

impl InlineStyleState {
    fn is_plain(self) -> bool {
        self.bold == 0
            && self.italic == 0
            && self.underline == 0
            && self.strike == 0
            && self.code == 0
    }
}

/// Render a single text line with safe XML escaping and optional inline
/// `<b>`/`<strong>`, `<i>`/`<em>`, `<u>`, `<s>`/`<del>`, and `<code>` styling.
/// Unknown angle-bracket expressions (e.g. `Vec<T>`, `a < b`) are preserved and XML-escaped.
pub fn render_inline_content(line: &str) -> String {
    if !line.contains('<') {
        return escape_xml(line);
    }

    let mut state = InlineStyleState::default();
    let mut segments: Vec<(String, InlineStyleState)> = Vec::new();
    let mut buf = String::new();

    let mut i = 0;
    while i < line.len() {
        let rest = &line[i..];
        if rest.starts_with('<')
            && let Some(end) = rest.find('>')
        {
            let raw_tag = rest[1..end].trim();
            let (is_close, name_raw) = if let Some(stripped) = raw_tag.strip_prefix('/') {
                (true, stripped.trim())
            } else {
                (false, raw_tag)
            };
            let tag_lower = name_raw.to_ascii_lowercase();
            let matched = matches!(
                tag_lower.as_str(),
                "b" | "strong" | "i" | "em" | "u" | "s" | "del" | "code"
            );
            if matched {
                if !buf.is_empty() {
                    segments.push((std::mem::take(&mut buf), state));
                }
                match tag_lower.as_str() {
                    "b" | "strong" => {
                        if is_close {
                            state.bold = state.bold.saturating_sub(1);
                        } else {
                            state.bold = state.bold.saturating_add(1);
                        }
                    }
                    "i" | "em" => {
                        if is_close {
                            state.italic = state.italic.saturating_sub(1);
                        } else {
                            state.italic = state.italic.saturating_add(1);
                        }
                    }
                    "u" => {
                        if is_close {
                            state.underline = state.underline.saturating_sub(1);
                        } else {
                            state.underline = state.underline.saturating_add(1);
                        }
                    }
                    "s" | "del" => {
                        if is_close {
                            state.strike = state.strike.saturating_sub(1);
                        } else {
                            state.strike = state.strike.saturating_add(1);
                        }
                    }
                    "code" => {
                        if is_close {
                            state.code = state.code.saturating_sub(1);
                        } else {
                            state.code = state.code.saturating_add(1);
                        }
                    }
                    _ => {}
                }
                i += end + 1;
                continue;
            }
        }
        let ch = rest.chars().next().unwrap();
        buf.push(ch);
        i += ch.len_utf8();
    }

    if !buf.is_empty() {
        segments.push((buf, state));
    }

    let mut out = String::with_capacity(line.len() + 16);
    for (seg_text, st) in segments {
        let escaped = escape_xml(&seg_text);
        if st.is_plain() {
            out.push_str(&escaped);
        } else {
            out.push_str("<tspan");
            if st.code > 0 {
                out.push_str(r#" class="mono""#);
            }
            if st.bold > 0 {
                out.push_str(r#" font-weight="700""#);
            }
            if st.italic > 0 {
                out.push_str(r#" font-style="italic""#);
            }
            match (st.underline > 0, st.strike > 0) {
                (true, true) => out.push_str(r#" text-decoration="underline line-through""#),
                (true, false) => out.push_str(r#" text-decoration="underline""#),
                (false, true) => out.push_str(r#" text-decoration="line-through""#),
                (false, false) => {}
            }
            out.push('>');
            out.push_str(&escaped);
            out.push_str("</tspan>");
        }
    }
    out
}

/// Render single-line or `\n`-delimited multiline SVG `<text>` vertically centered at `(x, y)`.
/// Supports inline `<b>`/`<i>`/`<u>`/`<s>`/`<code>` span styling and safe XML escaping.
pub fn render_multiline_text(text: &str, x: f64, y: f64, font_size: f64, attrs: &str) -> String {
    let fx = Num(x);
    let fy = Num(y);
    let lines: Vec<&str> = text.split('\n').collect();

    if lines.len() <= 1 {
        let content = render_inline_content(lines.first().copied().unwrap_or(""));
        return format!(
            "<text x=\"{fx}\" y=\"{fy}\" {attrs} dy=\"{TEXT_BASELINE_SHIFT}\">{content}</text>"
        );
    }

    let line_height = font_size * LINE_HEIGHT_RATIO;
    let first_dy = -((lines.len() - 1) as f64 / 2.0) * line_height + font_size * 0.35;
    let mut tspans = String::with_capacity(text.len() + lines.len() * 32);
    for (idx, line) in lines.iter().enumerate() {
        let dy = if idx == 0 { first_dy } else { line_height };
        let content = if line.is_empty() {
            "&#160;".to_string()
        } else {
            render_inline_content(line)
        };
        let _ = write!(
            tspans,
            "<tspan x=\"{fx}\" dy=\"{}\">{content}</tspan>",
            Num(dy)
        );
    }

    format!("<text x=\"{fx}\" y=\"{fy}\" {attrs}>{tspans}</text>")
}

/// Render a centered pill-background edge/relationship label (`--bg` fill + subtle
/// `--_inner-stroke` border) using pre-computed `MultilineMetrics`.
pub(crate) fn render_pill_label_with_metrics(
    text: &str,
    cx: f64,
    cy: f64,
    font_size: f64,
    font_weight: u16,
    text_fill: &str,
    metrics: &MultilineMetrics,
) -> String {
    let pad_x = 7.0;
    let pad_y = 3.5;
    let bg_w = metrics.width + pad_x * 2.0;
    let bg_h = metrics.height + pad_y * 2.0;

    let rect = format!(
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"4\" ry=\"4\" fill=\"var(--bg)\" stroke=\"var(--_inner-stroke)\" stroke-width=\"1\" />",
        Num(cx - bg_w * 0.5),
        Num(cy - bg_h * 0.5),
        Num(bg_w),
        Num(bg_h),
    );
    let text_attrs = format!(
        "text-anchor=\"middle\" font-size=\"{}\" font-weight=\"{font_weight}\" fill=\"{text_fill}\"",
        Num(font_size),
    );
    let text_el = render_multiline_text(text, cx, cy, font_size, &text_attrs);
    format!("{rect}\n{text_el}")
}

/// Render a centered pill-background edge/relationship label (`--bg` fill + subtle
/// `--_inner-stroke` border) with multiline text centered at `(cx, cy)`.
pub fn render_pill_label(
    text: &str,
    cx: f64,
    cy: f64,
    font_size: f64,
    font_weight: u16,
    text_fill: &str,
) -> String {
    let metrics = measure_multiline_text(text, font_size, font_weight);
    render_pill_label_with_metrics(text, cx, cy, font_size, font_weight, text_fill, &metrics)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_path_handles_orthogonal_bends_and_clamping() {
        let pts = vec![
            Point::new(0.0, 0.0),
            Point::new(0.0, 40.0),
            Point::new(60.0, 40.0),
        ];
        assert_eq!(
            polyline_to_rounded_path(&pts, 6.0),
            "M0,0 L0,34 Q0,40 6,40 L60,40"
        );

        // Tight segment of length 4 clamps radius to 2 so segments never cross.
        let tight = vec![
            Point::new(0.0, 0.0),
            Point::new(0.0, 4.0),
            Point::new(4.0, 4.0),
            Point::new(4.0, 20.0),
        ];
        assert_eq!(
            polyline_to_rounded_path(&tight, 6.0),
            "M0,0 L0,2 Q0,4 2,4 L2,4 Q4,4 4,6 L4,20"
        );
    }

    #[test]
    fn rounded_path_collapses_collinear_points() {
        let pts = vec![
            Point::new(10.0, 20.0),
            Point::new(50.0, 20.0),
            Point::new(100.0, 20.0),
        ];
        assert_eq!(polyline_to_rounded_path(&pts, 6.0), "M10,20 L100,20");
    }

    #[test]
    fn inline_markup_styles_known_tags_and_escapes_generics() {
        assert_eq!(
            render_inline_content("<b>Bold</b> & <i>Italic</i> <code>fn()</code> Vec<T>"),
            r#"<tspan font-weight="700">Bold</tspan> &amp; <tspan font-style="italic">Italic</tspan> <tspan class="mono">fn()</tspan> Vec&lt;T&gt;"#
        );
    }

    #[test]
    fn multiline_text_centers_vertically_with_clean_coords() {
        let single = render_multiline_text(
            "开始编译",
            100.0000001,
            50.0,
            13.0,
            r#"text-anchor="middle""#,
        );
        assert!(single.contains(r#"x="100" y="50""#));
        assert!(single.contains(r#"dy="0.35em""#));
        assert!(single.contains("开始编译"));

        let multi = render_multiline_text(
            "Line 1\nLine 2\nLine 3",
            50.0,
            100.0,
            13.0,
            r#"text-anchor="middle""#,
        );
        assert!(multi.contains("<tspan x=\"50\" dy=\"-12.35\">Line 1</tspan>"));
        assert!(multi.contains("<tspan x=\"50\" dy=\"16.9\">Line 2</tspan>"));
        assert!(multi.contains("<tspan x=\"50\" dy=\"16.9\">Line 3</tspan>"));
    }

    #[test]
    fn css_prop_preserves_css_vars_and_blocks_injection() {
        let mut map = BTreeMap::new();
        map.insert("fill".to_string(), "var(--diagram-success)".to_string());
        map.insert("stroke".to_string(), "#ff0000; } <script>".to_string());
        assert_eq!(
            resolve_css_prop(Some(&map), "fill").as_deref(),
            Some("var(--diagram-success)")
        );
        assert_eq!(
            resolve_css_prop(Some(&map), "stroke").as_deref(),
            Some("#ff0000  script")
        );
    }

    #[test]
    fn polyline_midpoint_walks_arc_length_and_suffixes_do_not_collide() {
        let l_shape = vec![
            Point::new(0.0, 0.0),
            Point::new(0.0, 40.0),
            Point::new(60.0, 40.0),
        ];
        // Total length = 100 -> 50% is 10px along the horizontal leg -> (10, 40).
        let mid = polyline_midpoint(&l_shape);
        assert!((mid.x - 10.0).abs() < 1e-6);
        assert!((mid.y - 40.0).abs() < 1e-6);

        assert_ne!(
            marker_color_suffix("var(--line-1)"),
            marker_color_suffix("var(--line1)")
        );
    }

    #[test]
    fn curve_style_supports_rounded_linear_and_basis() {
        let pts = vec![
            Point::new(0.0, 0.0),
            Point::new(0.0, 40.0),
            Point::new(60.0, 40.0),
        ];
        assert_eq!(
            polyline_to_path(&pts, CurveStyle::Linear, 6.0),
            "M0,0 L0,40 L60,40"
        );
        assert_eq!(
            polyline_to_path(&pts, CurveStyle::Rounded, 6.0),
            "M0,0 L0,34 Q0,40 6,40 L60,40"
        );
        assert_eq!(
            polyline_to_path(&pts, CurveStyle::Basis, 6.0),
            "M0,0 L0,20 Q0,40 30,40 L60,40"
        );
    }

    #[test]
    fn open_bar_stroke_paths_omit_baseline_edge_with_sharp_axis_corners() {
        let v_open = rounded_top_open_path(10.0, 20.0, 40.0, 80.0, 5.0);
        assert!(!v_open.ends_with('Z'));
        assert!(v_open.starts_with("M10,100 L10,25 Q10,20 15,20"));
        assert!(v_open.ends_with("L50,100"));

        let v_short = rounded_top_open_path(10.0, 96.0, 40.0, 4.0, 5.0);
        assert!(!v_short.ends_with('Z'));
        assert!(v_short.starts_with("M10,100 Q10,96 14,96"));
        assert!(v_short.ends_with("50,100"));

        let h_open = rounded_right_open_path(80.0, 40.0, 120.0, 30.0, 5.0);
        assert!(!h_open.ends_with('Z'));
        assert!(h_open.starts_with("M80,40 L195,40 Q200,40 200,45"));
        assert!(h_open.ends_with("L80,70"));

        assert!(rounded_top_open_path(0.0, 0.0, 40.0, 0.0, 5.0).is_empty());
        assert!(rounded_right_open_path(0.0, 0.0, 0.0, 30.0, 5.0).is_empty());

        let v_neg_fill = rounded_bottom_rect_path(10.0, 200.0, 40.0, 80.0, 5.0);
        assert!(v_neg_fill.ends_with('Z'));
        assert!(v_neg_fill.contains("Q10,280 15,280"));
        assert!(v_neg_fill.contains("Q50,280 50,275"));

        let v_neg_open = rounded_bottom_open_path(10.0, 200.0, 40.0, 80.0, 5.0);
        assert!(!v_neg_open.ends_with('Z'));
        assert!(v_neg_open.starts_with("M10,200 L10,275 Q10,280 15,280"));
        assert!(v_neg_open.ends_with("L50,200"));

        let h_neg_fill = rounded_left_rect_path(80.0, 40.0, 120.0, 30.0, 5.0);
        assert!(h_neg_fill.ends_with('Z'));
        assert!(h_neg_fill.contains("Q80,40 80,45"));
        assert!(h_neg_fill.contains("Q80,70 85,70"));

        let h_neg_open = rounded_left_open_path(80.0, 40.0, 120.0, 30.0, 5.0);
        assert!(!h_neg_open.ends_with('Z'));
        assert!(h_neg_open.starts_with("M200,40 L85,40 Q80,40 80,45"));
        assert!(h_neg_open.ends_with("L200,70"));

        assert!(rounded_bottom_open_path(0.0, 0.0, 40.0, 0.0, 5.0).is_empty());
        assert!(rounded_left_open_path(0.0, 0.0, 0.0, 30.0, 5.0).is_empty());
        assert_eq!(series_color(3), "#c48618");
        assert_eq!(series_color(7), "#b0784e");
    }

    #[test]
    fn short_negative_and_left_bars_clamp_to_full_depth_without_degenerate_legs() {
        // Short negative vertical bar (h = 4 < radius = 5): rr clamps to 4 (not h/2 = 2)
        // and omits zero-length vertical legs.
        let v_neg_short_open = rounded_bottom_open_path(10.0, 200.0, 40.0, 4.0, 5.0);
        assert_eq!(
            v_neg_short_open,
            "M10,200 Q10,204 14,204 L46,204 Q50,204 50,200"
        );
        let v_neg_short_fill = rounded_bottom_rect_path(10.0, 200.0, 40.0, 4.0, 5.0);
        assert_eq!(
            v_neg_short_fill,
            "M10,200 Q10,204 14,204 L46,204 Q50,204 50,200 Z"
        );

        // Short negative horizontal bar (w = 4 < radius = 5): rr clamps to 4 (not w/2 = 2)
        // and omits zero-length horizontal legs.
        let h_neg_short_open = rounded_left_open_path(196.0, 40.0, 4.0, 30.0, 5.0);
        assert_eq!(
            h_neg_short_open,
            "M200,40 Q196,40 196,44 L196,66 Q196,70 200,70"
        );
        let h_neg_short_fill = rounded_left_rect_path(196.0, 40.0, 4.0, 30.0, 5.0);
        assert_eq!(
            h_neg_short_fill,
            "M200,40 Q196,40 196,44 L196,66 Q196,70 200,70 Z"
        );
    }
}
