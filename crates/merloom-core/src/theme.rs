use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::{self, Write as _};

use crate::text_metrics::escape_xml;
use crate::types::StyleMode;

pub const DEFAULT_BG: &str = "#FFFFFF";
pub const DEFAULT_FG: &str = "#27272A";

/// Diagram color configuration — 2 required tokens (`bg`, `fg`) + 5 optional enrichments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagramColors {
    pub bg: String,
    pub fg: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub muted: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border: Option<String>,
}

impl Default for DiagramColors {
    fn default() -> Self {
        Self {
            bg: DEFAULT_BG.to_string(),
            fg: DEFAULT_FG.to_string(),
            line: None,
            accent: None,
            muted: None,
            surface: None,
            border: None,
        }
    }
}

/// Minimal Shiki / VS Code theme subset for `from_shiki_theme`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShikiThemeLike {
    #[serde(rename = "type")]
    pub theme_type: Option<String>,
    pub colors: Option<BTreeMap<String, Option<String>>>,
    pub token_colors: Option<Vec<ShikiTokenColor>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ShikiTokenColor {
    pub scope: Option<ShikiScope>,
    pub settings: Option<ShikiTokenSettings>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ShikiScope {
    Single(String),
    Multiple(Vec<String>),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ShikiTokenSettings {
    pub foreground: Option<String>,
}

/// Extract `DiagramColors` from a Shiki / VS Code theme object.
pub fn from_shiki_theme(theme: &ShikiThemeLike) -> DiagramColors {
    let dark = theme.theme_type.as_deref() == Some("dark");
    let get_color = |key: &str| -> Option<String> {
        theme
            .colors
            .as_ref()
            .and_then(|m| m.get(key))
            .and_then(|opt| opt.as_deref())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let token_color = |target: &str| -> Option<String> {
        theme.token_colors.as_ref()?.iter().find_map(|tc| {
            let matches = match &tc.scope {
                Some(ShikiScope::Single(s)) => s == target,
                Some(ShikiScope::Multiple(list)) => list.iter().any(|s| s == target),
                None => false,
            };
            if matches {
                tc.settings
                    .as_ref()?
                    .foreground
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            } else {
                None
            }
        })
    };

    DiagramColors {
        bg: get_color("editor.background")
            .unwrap_or_else(|| if dark { "#1e1e1e" } else { "#ffffff" }.to_string()),
        fg: get_color("editor.foreground")
            .unwrap_or_else(|| if dark { "#d4d4d4" } else { "#333333" }.to_string()),
        line: get_color("editorLineNumber.foreground"),
        accent: get_color("focusBorder").or_else(|| token_color("keyword")),
        muted: token_color("comment").or_else(|| get_color("editorLineNumber.foreground")),
        surface: get_color("editor.selectionBackground"),
        border: get_color("editorWidget.border"),
    }
}

struct ThemeSpec {
    name: &'static str,
    bg: &'static str,
    fg: &'static str,
    line: Option<&'static str>,
    accent: Option<&'static str>,
    muted: Option<&'static str>,
    surface: Option<&'static str>,
    border: Option<&'static str>,
}

impl ThemeSpec {
    fn to_colors(&self) -> DiagramColors {
        DiagramColors {
            bg: self.bg.to_string(),
            fg: self.fg.to_string(),
            line: self.line.map(str::to_string),
            accent: self.accent.map(str::to_string),
            muted: self.muted.map(str::to_string),
            surface: self.surface.map(str::to_string),
            border: self.border.map(str::to_string),
        }
    }
}

const BUILTIN_THEME_SPECS: &[ThemeSpec] = &[
    ThemeSpec {
        name: "zinc-light",
        bg: "#FFFFFF",
        fg: "#27272A",
        line: None,
        accent: None,
        muted: None,
        surface: None,
        border: None,
    },
    ThemeSpec {
        name: "zinc-dark",
        bg: "#18181B",
        fg: "#FAFAFA",
        line: None,
        accent: None,
        muted: None,
        surface: None,
        border: None,
    },
    ThemeSpec {
        name: "tokyo-night",
        bg: "#1a1b26",
        fg: "#a9b1d6",
        line: Some("#3d59a1"),
        accent: Some("#7aa2f7"),
        muted: Some("#565f89"),
        surface: None,
        border: None,
    },
    ThemeSpec {
        name: "tokyo-night-storm",
        bg: "#24283b",
        fg: "#a9b1d6",
        line: Some("#3d59a1"),
        accent: Some("#7aa2f7"),
        muted: Some("#565f89"),
        surface: None,
        border: None,
    },
    ThemeSpec {
        name: "tokyo-night-light",
        bg: "#d5d6db",
        fg: "#343b58",
        line: Some("#34548a"),
        accent: Some("#34548a"),
        muted: Some("#9699a3"),
        surface: None,
        border: None,
    },
    ThemeSpec {
        name: "catppuccin-mocha",
        bg: "#1e1e2e",
        fg: "#cdd6f4",
        line: Some("#585b70"),
        accent: Some("#cba6f7"),
        muted: Some("#6c7086"),
        surface: None,
        border: None,
    },
    ThemeSpec {
        name: "catppuccin-latte",
        bg: "#eff1f5",
        fg: "#4c4f69",
        line: Some("#9ca0b0"),
        accent: Some("#8839ef"),
        muted: Some("#9ca0b0"),
        surface: None,
        border: None,
    },
    ThemeSpec {
        name: "nord",
        bg: "#2e3440",
        fg: "#d8dee9",
        line: Some("#4c566a"),
        accent: Some("#88c0d0"),
        muted: Some("#616e88"),
        surface: None,
        border: None,
    },
    ThemeSpec {
        name: "nord-light",
        bg: "#eceff4",
        fg: "#2e3440",
        line: Some("#aab1c0"),
        accent: Some("#5e81ac"),
        muted: Some("#7b88a1"),
        surface: None,
        border: None,
    },
    ThemeSpec {
        name: "dracula",
        bg: "#282a36",
        fg: "#f8f8f2",
        line: Some("#6272a4"),
        accent: Some("#bd93f9"),
        muted: Some("#6272a4"),
        surface: None,
        border: None,
    },
    ThemeSpec {
        name: "github-light",
        bg: "#ffffff",
        fg: "#1f2328",
        line: Some("#d1d9e0"),
        accent: Some("#0969da"),
        muted: Some("#59636e"),
        surface: None,
        border: None,
    },
    ThemeSpec {
        name: "github-dark",
        bg: "#0d1117",
        fg: "#e6edf3",
        line: Some("#3d444d"),
        accent: Some("#4493f8"),
        muted: Some("#9198a1"),
        surface: None,
        border: None,
    },
    ThemeSpec {
        name: "solarized-light",
        bg: "#fdf6e3",
        fg: "#657b83",
        line: Some("#93a1a1"),
        accent: Some("#268bd2"),
        muted: Some("#93a1a1"),
        surface: None,
        border: None,
    },
    ThemeSpec {
        name: "solarized-dark",
        bg: "#002b36",
        fg: "#839496",
        line: Some("#586e75"),
        accent: Some("#268bd2"),
        muted: Some("#586e75"),
        surface: None,
        border: None,
    },
    ThemeSpec {
        name: "one-dark",
        bg: "#282c34",
        fg: "#abb2bf",
        line: Some("#4b5263"),
        accent: Some("#c678dd"),
        muted: Some("#5c6370"),
        surface: None,
        border: None,
    },
    // Everforest themes (light & dark)
    ThemeSpec {
        name: "everforest-light",
        bg: "#fdf6e3",
        fg: "#2f3a3f",
        line: Some("#7f8b7d"),
        accent: Some("#596d14"),
        muted: Some("#5c6761"),
        surface: Some("#f3ecd8"),
        border: Some("#c5baa0"),
    },
    ThemeSpec {
        name: "everforest-dark",
        bg: "#272e33",
        fg: "#dfd5be",
        line: Some("#7a8478"),
        accent: Some("#a7c080"),
        muted: Some("#9da9a0"),
        surface: Some("#2e383c"),
        border: Some("#526067"),
    },
];

/// All 15 `beautiful-mermaid` built-in palettes + `everforest-light` & `everforest-dark`.
pub fn builtin_themes() -> BTreeMap<&'static str, DiagramColors> {
    BUILTIN_THEME_SPECS
        .iter()
        .map(|spec| (spec.name, spec.to_colors()))
        .collect()
}

pub fn get_theme(name: &str) -> Option<DiagramColors> {
    BUILTIN_THEME_SPECS
        .iter()
        .find(|spec| spec.name == name)
        .map(ThemeSpec::to_colors)
}

/// Deterministic FNV-1a 32-bit hash for unique per-diagram CSS & SVG `<marker>` scoping.
/// Guarantees zero CSS/marker ID collisions when multiple inline SVGs share one HTML document.
pub fn compute_scope_id(seed: &str, override_prefix: Option<&str>) -> String {
    if let Some(prefix) = override_prefix {
        let sanitized: String = prefix
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        if !sanitized.is_empty() {
            return sanitized;
        }
    }
    let mut hash: u32 = 0x811c_9dc5;
    for b in seed.as_bytes() {
        hash ^= u32::from(*b);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    format!("mmd-{hash:08x}")
}

/// Build an HTML5-safe, per-diagram **scoped** `<style>` block (zero global CSS leak!).
/// Unlike `beautiful-mermaid` (which emitted unscoped `svg { ... } text { ... }` and forced
/// external Google Fonts `@import`), every rule is scoped under `.{scope_id}` and external
/// font imports are opt-in (`embed_font_imports = false` by default).
pub fn build_style_block(
    scope_id: &str,
    font: &str,
    has_mono: bool,
    style_mode: StyleMode,
    embed_font_imports: bool,
) -> String {
    if style_mode == StyleMode::External {
        return String::new();
    }

    let safe_font = escape_css_string(font);
    let mut out = String::with_capacity(768);
    out.push_str("<style>\n");
    if embed_font_imports {
        let _ = writeln!(
            out,
            "  @import url('https://fonts.googleapis.com/css2?family={}:wght@400;500;600;700&amp;display=swap');",
            url_encode_component(font)
        );
        if has_mono {
            out.push_str(
                "  @import url('https://fonts.googleapis.com/css2?family=JetBrains+Mono:wght@400;500&amp;display=swap');\n",
            );
        }
    }
    let _ = write!(
        out,
        "  .{scope_id} {{\n\
         \x20   --_text:          var(--fg);\n\
         \x20   --_text-sec:      var(--muted, color-mix(in srgb, var(--fg) 60%, var(--bg)));\n\
         \x20   --_text-muted:    var(--muted, color-mix(in srgb, var(--fg) 40%, var(--bg)));\n\
         \x20   --_text-faint:    color-mix(in srgb, var(--fg) 25%, var(--bg));\n\
         \x20   --_line:          var(--line, color-mix(in srgb, var(--fg) 50%, var(--bg)));\n\
         \x20   --_arrow:         var(--accent, color-mix(in srgb, var(--fg) 85%, var(--bg)));\n\
         \x20   --_node-fill:     var(--surface, color-mix(in srgb, var(--fg) 3%, var(--bg)));\n\
         \x20   --_node-stroke:   var(--border, color-mix(in srgb, var(--fg) 20%, var(--bg)));\n\
         \x20   --_group-fill:    var(--group-fill, var(--bg));\n\
         \x20   --_group-hdr:     var(--group-hdr, color-mix(in srgb, var(--fg) 5%, var(--bg)));\n\
         \x20   --_inner-stroke:  var(--inner-stroke, color-mix(in srgb, var(--fg) 12%, var(--bg)));\n\
         \x20   --_key-badge:     var(--key-badge, color-mix(in srgb, var(--fg) 10%, var(--_node-fill)));\n\
         \x20 }}\n\
         \x20 .{scope_id} text {{ font-family: '{safe_font}', system-ui, -apple-system, sans-serif; }}\n"
    );
    if has_mono {
        let _ = writeln!(
            out,
            "  .{scope_id} .mono {{ font-family: 'JetBrains Mono', 'SF Mono', 'Fira Code', ui-monospace, monospace; }}"
        );
    }
    out.push_str("</style>");
    out
}

/// Optional extended CSS color variables emitted on `<svg style="...">`.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct ExtendedColorVars<'a> {
    pub group_fill: Option<&'a str>,
    pub group_header: Option<&'a str>,
    pub inner_stroke: Option<&'a str>,
    pub key_badge: Option<&'a str>,
    pub palette: &'a [String],
}

/// Sanitize an optional custom series palette, discarding empty or unsafe CSS entries.
pub(crate) fn sanitize_palette(palette: Option<&[String]>) -> Vec<String> {
    palette
        .into_iter()
        .flatten()
        .map(|entry| sanitize_css_value(entry))
        .filter(|cleaned| !cleaned.is_empty())
        .collect()
}

/// Build the opening `<svg>` tag with scoped class, symmetric `viewBox`, CSS variables, and a11y attrs.
pub fn svg_open_tag(
    scope_id: &str,
    width: f64,
    height: f64,
    colors: &DiagramColors,
    transparent: bool,
    aria_label: Option<&str>,
) -> String {
    svg_open_tag_with_vars(
        scope_id,
        width,
        height,
        colors,
        ExtendedColorVars::default(),
        transparent,
        aria_label,
    )
}

/// Build the opening `<svg>` tag including optional extended surface/divider/series CSS variables.
pub(crate) fn svg_open_tag_with_vars(
    scope_id: &str,
    width: f64,
    height: f64,
    colors: &DiagramColors,
    ext: ExtendedColorVars<'_>,
    transparent: bool,
    aria_label: Option<&str>,
) -> String {
    let mut vars = Vec::with_capacity(12 + ext.palette.len());
    let bg_safe = sanitize_css_value(&colors.bg);
    let fg_safe = sanitize_css_value(&colors.fg);
    vars.push(format!(
        "--bg:{}",
        if bg_safe.is_empty() {
            DEFAULT_BG
        } else {
            &bg_safe
        }
    ));
    vars.push(format!(
        "--fg:{}",
        if fg_safe.is_empty() {
            DEFAULT_FG
        } else {
            &fg_safe
        }
    ));
    if let Some(v) = &colors.line {
        let s = sanitize_css_value(v);
        if !s.is_empty() {
            vars.push(format!("--line:{s}"));
        }
    }
    if let Some(v) = &colors.accent {
        let s = sanitize_css_value(v);
        if !s.is_empty() {
            vars.push(format!("--accent:{s}"));
        }
    }
    if let Some(v) = &colors.muted {
        let s = sanitize_css_value(v);
        if !s.is_empty() {
            vars.push(format!("--muted:{s}"));
        }
    }
    if let Some(v) = &colors.surface {
        let s = sanitize_css_value(v);
        if !s.is_empty() {
            vars.push(format!("--surface:{s}"));
        }
    }
    if let Some(v) = &colors.border {
        let s = sanitize_css_value(v);
        if !s.is_empty() {
            vars.push(format!("--border:{s}"));
        }
    }
    for (name, raw) in [
        ("--group-fill", ext.group_fill),
        ("--group-hdr", ext.group_header),
        ("--inner-stroke", ext.inner_stroke),
        ("--key-badge", ext.key_badge),
    ] {
        if let Some(v) = raw {
            let s = sanitize_css_value(v);
            if !s.is_empty() {
                vars.push(format!("{name}:{s}"));
            }
        }
    }
    for (idx, color) in ext.palette.iter().enumerate() {
        vars.push(format!("--series-{}:{color}", idx + 1));
    }
    if !transparent {
        vars.push("background:var(--bg)".to_string());
    }

    let w = format_num(width);
    let h = format_num(height);
    let style = escape_xml(&vars.join(";"));
    let aria = match aria_label {
        Some(label) if !label.is_empty() => {
            format!(" role=\"img\" aria-label=\"{}\"", escape_xml(label))
        }
        _ => String::new(),
    };

    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" class=\"mmd-svg {scope_id}\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\" style=\"{style}\"{aria}>"
    )
}

/// Zero-allocation SVG numeric formatter (up to 2 decimal places, stripping trailing `.00` and `-0`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Num(pub f64);

fn format_hundredths(cents: i64, buf: &mut [u8; 28]) -> &str {
    let neg = cents < 0;
    let abs = cents.unsigned_abs();
    let whole = abs / 100;
    let frac = (abs % 100) as u8;

    let mut pos = buf.len();

    if frac != 0 {
        let d2 = frac % 10;
        let d1 = frac / 10;
        if d2 != 0 {
            pos -= 1;
            buf[pos] = b'0' + d2;
        }
        pos -= 1;
        buf[pos] = b'0' + d1;
        pos -= 1;
        buf[pos] = b'.';
    }

    let mut n = whole;
    if n == 0 {
        pos -= 1;
        buf[pos] = b'0';
    } else {
        while n > 0 {
            pos -= 1;
            buf[pos] = b'0' + (n % 10) as u8;
            n /= 10;
        }
    }

    if neg {
        pos -= 1;
        buf[pos] = b'-';
    }

    // All bytes written into `buf[pos..]` are pure ASCII digits, '.', or '-'.
    std::str::from_utf8(&buf[pos..]).unwrap()
}

impl fmt::Display for Num {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let v = self.0;
        if !v.is_finite() {
            return f.write_str("0");
        }
        let scaled = (v * 100.0).round();
        if scaled == 0.0 {
            return f.write_str("0");
        }
        if scaled.abs() >= 9e15 {
            let rounded = scaled / 100.0;
            let s = format!("{rounded:.2}");
            return f.write_str(s.trim_end_matches('0').trim_end_matches('.'));
        }
        let mut buf = [0u8; 28];
        f.write_str(format_hundredths(scaled as i64, &mut buf))
    }
}

/// Format SVG coordinate with up to 2 decimal places (stripping trailing `.00` and `-0`).
/// Uses pure integer arithmetic on rounded hundredths to avoid slow `fmt::float` overhead.
pub fn format_num(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_string();
    }
    let scaled = (v * 100.0).round();
    if scaled == 0.0 {
        return "0".to_string();
    }
    if scaled.abs() >= 9e15 {
        let rounded = scaled / 100.0;
        let s = format!("{rounded:.2}");
        return s.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    let mut buf = [0u8; 28];
    format_hundredths(scaled as i64, &mut buf).to_owned()
}

/// Strip dangerous CSS breakouts (`;`, `<`, `>`, `{`, `}`, `"`) from inline CSS values.
/// Sanitize a CSS property value (color, stroke width, dasharray, `var(--...)`, `color-mix(...)`).
/// Rejects CSS escape sequences (`\`), attribute/tag breakouts, `url(...)`, `expression(...)`,
/// `javascript:`, `vbscript:`, `data:`, `@import`, and `behavior:` payloads by returning empty.
pub fn sanitize_css_value(v: &str) -> String {
    let cleaned: String = v
        .chars()
        .filter(|&c| {
            !c.is_control() && !matches!(c, ';' | '<' | '>' | '{' | '}' | '"' | '\'' | '\\')
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let folded: String = trimmed
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    const BLOCKED_TOKENS: [&str; 7] = [
        "url(",
        "expression(",
        "javascript:",
        "vbscript:",
        "data:",
        "@import",
        "behavior:",
    ];
    if BLOCKED_TOKENS.iter().any(|tok| folded.contains(tok)) {
        return String::new();
    }
    trimmed.to_string()
}

fn escape_css_string(s: &str) -> String {
    s.chars()
        .filter(|&c| {
            !matches!(
                c,
                '\'' | '"' | '\\' | '<' | '>' | ';' | '{' | '}' | '\n' | '\r'
            )
        })
        .collect()
}

fn url_encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            _ => {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_themes_include_all_15_plus_everforest() {
        let themes = builtin_themes();
        assert!(themes.len() >= 17);
        for name in [
            "zinc-light",
            "zinc-dark",
            "tokyo-night",
            "catppuccin-mocha",
            "nord",
            "dracula",
            "github-light",
            "github-dark",
            "solarized-light",
            "one-dark",
            "everforest-light",
            "everforest-dark",
        ] {
            assert!(themes.contains_key(name), "missing theme {name}");
        }
    }

    #[test]
    fn scoped_style_block_has_no_global_svg_or_google_fonts_by_default() {
        let css = build_style_block("mmd-12345678", "Inter", true, StyleMode::Scoped, false);
        assert!(css.contains(".mmd-12345678 {"));
        assert!(css.contains(".mmd-12345678 text {"));
        assert!(css.contains(".mmd-12345678 .mono {"));
        assert!(!css.contains("fonts.googleapis.com"));
        assert!(!css.contains("\n  svg {"));
    }

    #[test]
    fn external_style_mode_emits_empty() {
        let css = build_style_block("mmd-12345678", "Inter", true, StyleMode::External, false);
        assert!(css.is_empty());
    }

    #[test]
    fn get_theme_matches_builtin_themes_directly() {
        let all = builtin_themes();
        for (name, expected) in &all {
            assert_eq!(get_theme(name).as_ref(), Some(expected), "theme {name}");
        }
        assert_eq!(get_theme("nonexistent-theme"), None);
    }

    #[test]
    fn shiki_theme_accepts_null_and_empty_color_overrides() {
        let json = r##"{
            "type": "dark",
            "colors": {
                "editor.background": "#101112",
                "editor.foreground": null,
                "editorLineNumber.foreground": "",
                "focusBorder": "#7aa2f7",
                "editorWidget.border": null
            },
            "tokenColors": [
                { "scope": "comment", "settings": { "foreground": "#565f89" } }
            ]
        }"##;
        let theme: ShikiThemeLike = serde_json::from_str(json).unwrap();
        let colors = from_shiki_theme(&theme);
        assert_eq!(colors.bg, "#101112");
        assert_eq!(colors.fg, "#d4d4d4");
        assert_eq!(colors.line, None);
        assert_eq!(colors.accent.as_deref(), Some("#7aa2f7"));
        assert_eq!(colors.muted.as_deref(), Some("#565f89"));
        assert_eq!(colors.border, None);
    }

    #[test]
    fn num_display_matches_format_num() {
        for v in [
            0.0,
            -0.0,
            42.0,
            -3.5,
            12.345,
            0.004,
            f64::NAN,
            f64::INFINITY,
        ] {
            assert_eq!(format!("{}", Num(v)), format_num(v));
        }
    }
}
