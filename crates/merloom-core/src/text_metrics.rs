//! Font-agnostic proportional & monospace text metrics with first-class CJK / Unicode support.
//!
//! Mirrors and extends `beautiful-mermaid`'s calibrated Inter/JetBrains Mono ratios, plus exact
//! East Asian terminal cell width for CJK-aligned ASCII/Unicode rendering.

use std::borrow::Cow;

pub const LINE_HEIGHT_RATIO: f64 = 1.3;
pub const FONT_SIZE_NODE: f64 = 13.0;
pub const FONT_SIZE_EDGE: f64 = 11.0;
pub const FONT_SIZE_GROUP: f64 = 12.0;
pub const FONT_WEIGHT_NODE: u16 = 500;
pub const FONT_WEIGHT_EDGE: u16 = 400;
pub const FONT_WEIGHT_GROUP: u16 = 600;
pub const TEXT_BASELINE_SHIFT: &str = "0.35em";

pub const NODE_PAD_X: f64 = 20.0;
pub const NODE_PAD_Y: f64 = 10.0;
pub const GROUP_HEADER_HEIGHT: f64 = 28.0;
pub const GROUP_HEADER_CONTENT_PAD: f64 = 12.0;

#[derive(Debug, Clone, PartialEq)]
pub struct MultilineMetrics {
    pub width: f64,
    pub height: f64,
    pub lines: Vec<String>,
    pub line_height: f64,
}

/// Zero-width combining diacritical marks and variation selectors.
pub fn is_zero_width(c: char) -> bool {
    let u = c as u32;
    matches!(
        u,
        0x0300..=0x036F
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x200B..=0x200F
            | 0x20D0..=0x20FF
            | 0xFE00..=0xFE0F
            | 0xFE20..=0xFE2F
    )
}

/// East Asian Fullwidth / Wide code points (CJK Ideographs, Hiragana, Katakana, Hangul, fullwidth).
pub fn is_fullwidth(c: char) -> bool {
    let u = c as u32;
    matches!(
        u,
        0x1100..=0x115F
            | 0x2329..=0x232A
            | 0x2E80..=0x2EFF
            | 0x2F00..=0x2FDF
            | 0x2FF0..=0x2FFF
            | 0x3000..=0x303F
            | 0x3040..=0x309F
            | 0x30A0..=0x30FF
            | 0x3100..=0x312F
            | 0x3130..=0x318F
            | 0x3190..=0x31FF
            | 0x3200..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA000..=0xA4CF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x20000..=0x3FFFD
    )
}

/// Emoji presentation blocks (disjoint from `is_fullwidth`).
pub fn is_emoji(c: char) -> bool {
    let u = c as u32;
    matches!(u, 0x2600..=0x27BF | 0x1F000..=0x1FAFF)
}

/// Terminal display cell width (0, 1, or 2) — used by the ASCII/Unicode grid canvas.
pub fn char_display_width(c: char) -> usize {
    if c.is_control() || is_zero_width(c) {
        0
    } else if is_fullwidth(c) || is_emoji(c) {
        2
    } else {
        1
    }
}

/// Total terminal display column width of a string (CJK = 2 columns, ASCII/Cyrillic = 1 column).
pub fn str_display_width(s: &str) -> usize {
    s.chars().map(char_display_width).sum()
}

/// Normalized proportional character width for SVG layout (1.0 = average Latin lowercase).
pub fn char_proportional_width(c: char) -> f64 {
    if is_zero_width(c) {
        return 0.0;
    }
    if is_fullwidth(c) || is_emoji(c) {
        return 2.0;
    }
    match c {
        ' ' => 0.3,
        'W' | 'M' => 1.5,
        'w' | 'm' | '@' | '%' => 1.2,
        'i' | 'l' | 't' | 'f' | 'j' | 'I' | '1' | '!' | '|' | '.' | ',' | ':' | ';' | '\'' => 0.4,
        '(' | ')' | '[' | ']' | '{' | '}' | '/' | '\\' | '-' | '"' | '`' => 0.5,
        'r' => 0.8,
        'A'..='Z' => 1.2,
        '0'..='9' => 1.0,
        // Cyrillic uppercase is slightly wider than Latin lowercase
        '\u{0410}'..='\u{042F}' => 1.2,
        _ => 1.0,
    }
}

/// Estimate pixel width of a single line in a proportional sans-serif font.
pub fn measure_text_width(text: &str, font_size: f64, font_weight: u16) -> f64 {
    let base_ratio = if font_weight >= 600 {
        0.60
    } else if font_weight >= 500 {
        0.57
    } else {
        0.54
    };
    let total: f64 = text.chars().map(char_proportional_width).sum();
    let min_padding = font_size * 0.15;
    total * font_size * base_ratio + min_padding
}

/// Estimate pixel width of monospace text (accounts for CJK double-width glyphs).
pub fn measure_mono_text_width(text: &str, font_size: f64) -> f64 {
    let cells = str_display_width(text) as f64;
    cells * font_size * 0.60
}

/// Strip simple inline HTML formatting tags (`<b>`, `<i>`, `<em>`, `<strong>`, `<u>`, `<s>`, `<del>`)
/// when measuring label width.
pub fn strip_inline_format_tags(line: &str) -> Cow<'_, str> {
    if !line.contains('<') {
        return Cow::Borrowed(line);
    }
    let mut out = String::with_capacity(line.len());
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<'
            && let Some(end) = line[i..].find('>')
        {
            let tag = line[i + 1..i + end].trim();
            let tag_name = tag.trim_start_matches('/').trim().to_ascii_lowercase();
            if matches!(
                tag_name.as_str(),
                "b" | "strong" | "i" | "em" | "u" | "s" | "del" | "code"
            ) {
                i += end + 1;
                continue;
            }
        }
        let ch = line[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    Cow::Owned(out)
}

/// Normalize `<br>`, `<br/>`, `<br />`, and literal `\n` escape sequences to real newlines.
pub fn normalize_br_tags(text: &str) -> Cow<'_, str> {
    if !text.contains('<') && !text.contains('\\') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        if rest.starts_with("\\n") {
            out.push('\n');
            i += 2;
            continue;
        }
        if rest.starts_with('<')
            && let Some(end) = rest.find('>')
        {
            let inner = rest[1..end].trim();
            let normalized = inner.trim_end_matches('/').trim();
            if normalized.eq_ignore_ascii_case("br") {
                out.push('\n');
                i += end + 1;
                continue;
            }
        }
        let ch = rest.chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    Cow::Owned(out)
}

/// Measure a potentially multiline label (`\n`-delimited) for SVG rendering.
pub fn measure_multiline_text(text: &str, font_size: f64, font_weight: u16) -> MultilineMetrics {
    let lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let line_height = font_size * LINE_HEIGHT_RATIO;
    let max_width = lines
        .iter()
        .map(|l| measure_text_width(&strip_inline_format_tags(l), font_size, font_weight))
        .fold(0.0_f64, f64::max);
    MultilineMetrics {
        width: max_width,
        height: (lines.len().max(1) as f64) * line_height,
        lines,
        line_height,
    }
}

/// Decode common XML/HTML entities that may leak from Markdown pipelines (e.g. `rehype-raw`),
/// preventing double-encoding when SVG renderer runs `escape_xml`.
pub fn decode_xml_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        let rest = &input[i..];
        if rest.starts_with('&')
            && let Some(semi) = rest.find(';')
            && semi <= 12
        {
            let entity = &rest[1..semi];
            let decoded: Option<char> = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                }
                _ if entity.starts_with('#') => {
                    entity[1..].parse::<u32>().ok().and_then(char::from_u32)
                }
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                i += semi + 1;
                continue;
            }
        }
        let ch = rest.chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Escape XML special characters for safe SVG text and attribute output.
pub fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// True if `c` is valid inside a Unicode Mermaid identifier (ASCII/CJK/Cyrillic letters, digits, `_`, `-`).
pub fn is_ident_char(c: char) -> bool {
    c.is_alphabetic() || c.is_numeric() || matches!(c, '_' | '-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cjk_display_width_and_svg_metrics() {
        assert_eq!(str_display_width("hello"), 5);
        assert_eq!(str_display_width("开始编译"), 8);
        assert_eq!(str_display_width("A测试1"), 6);
        assert_eq!(str_display_width("待機中"), 6);
        assert_eq!(str_display_width("Сервер"), 6);
        assert!(measure_text_width("开始编译", 13.0, 500) > measure_text_width("test", 13.0, 500));
    }

    #[test]
    fn br_and_entities_normalized() {
        assert_eq!(
            normalize_br_tags("Line 1<br/>Line 2<BR />Line 3\\nLine 4"),
            "Line 1\nLine 2\nLine 3\nLine 4"
        );
        assert_eq!(
            decode_xml_entities("A &lt; B &amp;&amp; C &gt; &#48; &#x41;"),
            "A < B && C > 0 A"
        );
        assert_eq!(escape_xml("<script>&\"'"), "&lt;script&gt;&amp;&quot;&#39;");
        assert!(matches!(
            strip_inline_format_tags("plain label"),
            Cow::Borrowed("plain label")
        ));
        assert!(matches!(
            normalize_br_tags("plain label"),
            Cow::Borrowed("plain label")
        ));
        assert!(!is_fullwidth('🚀'));
        assert!(is_emoji('🚀'));
        assert_eq!(char_display_width('🚀'), 2);
    }
}
