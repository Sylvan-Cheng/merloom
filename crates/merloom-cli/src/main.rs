#![forbid(unsafe_code)]

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use merloom_core::{
    AsciiRenderOptions, ColorMode, CurveStyle, DiagramColors, PartialAsciiTheme, RenderOptions,
    StyleMode, builtin_themes, get_theme, layout_diagram, render_ascii, render_svg,
    render_svg_detailed,
};

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum OutputFormat {
    #[default]
    Svg,
    Unicode,
    Ascii,
    Json,
}

#[derive(Debug, Clone, PartialEq, Default)]
struct CliConfig {
    input: Option<PathBuf>,
    output: Option<PathBuf>,
    format: OutputFormat,
    theme: Option<String>,
    bg: Option<String>,
    fg: Option<String>,
    line: Option<String>,
    accent: Option<String>,
    muted: Option<String>,
    surface: Option<String>,
    border: Option<String>,
    group_fill: Option<String>,
    group_header: Option<String>,
    inner_stroke: Option<String>,
    key_badge: Option<String>,
    palette: Option<Vec<String>>,
    font: Option<String>,
    padding: Option<f64>,
    node_spacing: Option<f64>,
    layer_spacing: Option<f64>,
    component_spacing: Option<f64>,
    transparent: bool,
    interactive: bool,
    embed_font_imports: bool,
    style_mode: StyleMode,
    curve: CurveStyle,
    aria_label: Option<String>,
    id_prefix: Option<String>,
    color_mode: ColorMode,
    padding_x: Option<usize>,
    padding_y: Option<usize>,
    box_border_padding: Option<usize>,
    detailed: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum CliAction {
    Help,
    Version,
    ListThemes,
    Render(Box<CliConfig>),
}

fn help_text() -> &'static str {
    "merloom - Fast, zero-dependency Rust Mermaid renderer (SVG / Unicode / ASCII / Layout JSON)\n\n\
USAGE:\n\
  merloom [input.mmd] [OPTIONS]\n\n\
ARGS:\n\
  [input.mmd]                   Input Mermaid file path (reads piped stdin if omitted, or '-' for stdin)\n\n\
OPTIONS:\n\
  -o, --output <FILE>           Write output to FILE instead of stdout ('-' for stdout)\n\
  -f, --format <FORMAT>         Output format: svg | unicode | ascii | json [default: svg]\n\
  -t, --theme <NAME>            Built-in theme (e.g. zinc-light, zinc-dark, tokyo-night)\n\
      --bg <COLOR>              Background color (hex or CSS var(...))\n\
      --fg <COLOR>              Foreground/text color (hex or CSS var(...))\n\
      --line <COLOR>            Edge/connector line color\n\
      --accent <COLOR>          Arrow/highlight accent color\n\
      --muted <COLOR>           Muted/secondary label color\n\
      --surface <COLOR>         Node surface fill color\n\
      --border <COLOR>          Node/group border color\n\
      --group-fill <COLOR>      Subgraph/group container background color\n\
      --group-header <COLOR>    Subgraph/class/ER/sequence header tint color\n\
      --inner-stroke <COLOR>    Interior divider stroke color\n\
      --key-badge <COLOR>       ER key badge (PK/FK/UK) fill color\n\
      --palette <COLORS>        Comma-separated series colors for XYChart/Pie (hex or CSS var(...))\n\
      --font <FAMILY>           SVG font family [default: Inter]\n\
      --padding <PX>            SVG canvas padding in px [default: 40]\n\
      --node-spacing <PX>       SVG sibling node spacing in px [default: 24]\n\
      --layer-spacing <PX>      SVG layer spacing in px [default: 40]\n\
      --component-spacing <PX>  SVG disconnected component spacing in px [default: node-spacing]\n\
      --transparent             Render SVG with transparent background\n\
      --interactive             Enable hover tooltips for XYChart SVG output\n\
      --style-mode <MODE>       SVG CSS mode: scoped | external [default: scoped]\n\
      --curve <STYLE>           SVG edge curve style: rounded | linear | basis [default: rounded]\n\
      --embed-font-imports      Include Google Fonts @import inside SVG <style>\n\
      --aria-label <TEXT>       Accessible aria-label for <svg role=\"img\">\n\
      --id-prefix <PREFIX>      Explicit CSS/marker scope ID prefix\n\
      --color <MODE>            ASCII/Unicode color: none | auto | ansi16 | ansi256 | truecolor | html [default: none]\n\
      --padding-x <COLS>        ASCII/Unicode horizontal node spacing [default: 5]\n\
      --padding-y <ROWS>        ASCII/Unicode vertical node spacing [default: 5]\n\
      --box-padding <COLS>      ASCII/Unicode padding inside node boxes [default: 1]\n\
      --detailed                Output JSON { svg, width, height, diagramType, warnings } (SVG only)\n\
      --list-themes             Print all built-in theme names and palettes\n\
  -V, --version                 Print version information\n\
  -h, --help                    Print this help message\n"
}

fn next_os_value<I>(flag: &str, inline: Option<&str>, iter: &mut I) -> Result<OsString, String>
where
    I: Iterator<Item = OsString>,
{
    if let Some(val) = inline {
        return Ok(OsString::from(val));
    }
    iter.next()
        .ok_or_else(|| format!("missing value for option '{flag}'"))
}

fn next_value<I>(flag: &str, inline: Option<&str>, iter: &mut I) -> Result<String, String>
where
    I: Iterator<Item = OsString>,
{
    let raw = next_os_value(flag, inline, iter)?;
    raw.into_string().map_err(|bad| {
        format!(
            "value for '{flag}' must be valid UTF-8: '{}'",
            Path::new(&bad).display()
        )
    })
}

fn parse_f64_opt(flag: &str, raw: &str) -> Result<f64, String> {
    let v = raw
        .parse::<f64>()
        .map_err(|_| format!("invalid number for '{flag}': '{raw}'"))?;
    if !v.is_finite() || v < 0.0 {
        return Err(format!(
            "value for '{flag}' must be a non-negative finite number"
        ));
    }
    Ok(v)
}

fn parse_usize_opt(flag: &str, raw: &str) -> Result<usize, String> {
    raw.parse::<usize>()
        .map_err(|_| format!("invalid non-negative integer for '{flag}': '{raw}'"))
}

/// Split a comma-separated palette list while respecting nested parentheses
/// (e.g. `var(--chart-1, #3b82f6), rgb(1, 2, 3)`).
fn parse_palette_list(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth: usize = 0;
    let mut start = 0;
    for (idx, ch) in raw.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                let item = raw[start..idx].trim();
                if !item.is_empty() {
                    out.push(item.to_string());
                }
                start = idx + 1;
            }
            _ => {}
        }
    }
    let tail = raw[start..].trim();
    if !tail.is_empty() {
        out.push(tail.to_string());
    }
    out
}

fn parse_args<I, S>(args: I) -> Result<CliAction, String>
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    let mut iter = args.into_iter().map(Into::into);
    let mut cfg = CliConfig::default();
    let mut positional_only = false;

    while let Some(arg) = iter.next() {
        if positional_only {
            if cfg.input.is_some() {
                return Err(format!(
                    "unexpected extra argument: '{}'",
                    Path::new(&arg).display()
                ));
            }
            cfg.input = Some(PathBuf::from(arg));
            continue;
        }

        if arg == "--" {
            positional_only = true;
            continue;
        }

        if arg == "-" {
            if cfg.input.is_some() {
                return Err("unexpected extra positional argument '-'".to_string());
            }
            cfg.input = Some(PathBuf::from(arg));
            continue;
        }

        if !arg.as_encoded_bytes().starts_with(b"-") {
            if cfg.input.is_some() {
                return Err(format!(
                    "unexpected extra positional argument: '{}'",
                    Path::new(&arg).display()
                ));
            }
            cfg.input = Some(PathBuf::from(arg));
            continue;
        }

        let Some(arg_str) = arg.to_str() else {
            return Err(format!(
                "invalid non-UTF-8 option argument '{}' (pass non-UTF-8 paths separately, e.g. '-o <PATH>' or '-- <PATH>')",
                Path::new(&arg).display()
            ));
        };

        let (flag, inline) = match arg_str.split_once('=') {
            Some((f, v)) if f.len() > 1 && f != "--" => (f, Some(v)),
            _ => (arg_str, None),
        };

        let reject_inline = |f: &str, v: Option<&str>| -> Result<(), String> {
            if v.is_some() {
                Err(format!("flag '{f}' does not accept a value"))
            } else {
                Ok(())
            }
        };

        match flag {
            "-h" | "--help" => {
                reject_inline(flag, inline)?;
                return Ok(CliAction::Help);
            }
            "-V" | "--version" => {
                reject_inline(flag, inline)?;
                return Ok(CliAction::Version);
            }
            "--list-themes" => {
                reject_inline(flag, inline)?;
                return Ok(CliAction::ListThemes);
            }
            "-o" | "--output" => {
                cfg.output = Some(PathBuf::from(next_os_value(flag, inline, &mut iter)?));
            }
            "-f" | "--format" => {
                let val = next_value(flag, inline, &mut iter)?;
                cfg.format = match val.to_ascii_lowercase().as_str() {
                    "svg" => OutputFormat::Svg,
                    "unicode" | "utf8" => OutputFormat::Unicode,
                    "ascii" => OutputFormat::Ascii,
                    "json" | "layout" => OutputFormat::Json,
                    _ => {
                        return Err(format!(
                            "invalid format '{val}': expected one of svg, unicode, ascii, json"
                        ));
                    }
                };
            }
            "-t" | "--theme" => {
                let val = next_value(flag, inline, &mut iter)?;
                let normalized = val.to_ascii_lowercase();
                if get_theme(&normalized).is_none() {
                    let names: Vec<&str> = builtin_themes().keys().copied().collect();
                    return Err(format!(
                        "unknown theme '{val}'. Available themes: {}",
                        names.join(", ")
                    ));
                }
                cfg.theme = Some(normalized);
            }
            "--bg" => cfg.bg = Some(next_value(flag, inline, &mut iter)?),
            "--fg" => cfg.fg = Some(next_value(flag, inline, &mut iter)?),
            "--line" => cfg.line = Some(next_value(flag, inline, &mut iter)?),
            "--accent" => cfg.accent = Some(next_value(flag, inline, &mut iter)?),
            "--muted" => cfg.muted = Some(next_value(flag, inline, &mut iter)?),
            "--surface" => cfg.surface = Some(next_value(flag, inline, &mut iter)?),
            "--border" => cfg.border = Some(next_value(flag, inline, &mut iter)?),
            "--group-fill" => cfg.group_fill = Some(next_value(flag, inline, &mut iter)?),
            "--group-header" => cfg.group_header = Some(next_value(flag, inline, &mut iter)?),
            "--inner-stroke" => cfg.inner_stroke = Some(next_value(flag, inline, &mut iter)?),
            "--key-badge" => cfg.key_badge = Some(next_value(flag, inline, &mut iter)?),
            "--palette" => {
                let raw = next_value(flag, inline, &mut iter)?;
                let list = parse_palette_list(&raw);
                if list.is_empty() {
                    return Err("value for '--palette' must contain at least one color".to_string());
                }
                cfg.palette = Some(list);
            }
            "--font" => cfg.font = Some(next_value(flag, inline, &mut iter)?),
            "--padding" => {
                let raw = next_value(flag, inline, &mut iter)?;
                cfg.padding = Some(parse_f64_opt(flag, &raw)?);
            }
            "--node-spacing" => {
                let raw = next_value(flag, inline, &mut iter)?;
                cfg.node_spacing = Some(parse_f64_opt(flag, &raw)?);
            }
            "--layer-spacing" => {
                let raw = next_value(flag, inline, &mut iter)?;
                cfg.layer_spacing = Some(parse_f64_opt(flag, &raw)?);
            }
            "--component-spacing" => {
                let raw = next_value(flag, inline, &mut iter)?;
                cfg.component_spacing = Some(parse_f64_opt(flag, &raw)?);
            }
            "--transparent" => {
                reject_inline(flag, inline)?;
                cfg.transparent = true;
            }
            "--interactive" => {
                reject_inline(flag, inline)?;
                cfg.interactive = true;
            }
            "--embed-font-imports" => {
                reject_inline(flag, inline)?;
                cfg.embed_font_imports = true;
            }
            "--style-mode" => {
                let val = next_value(flag, inline, &mut iter)?;
                cfg.style_mode = match val.to_ascii_lowercase().as_str() {
                    "scoped" => StyleMode::Scoped,
                    "external" => StyleMode::External,
                    _ => {
                        return Err(format!(
                            "invalid style mode '{val}': expected 'scoped' or 'external'"
                        ));
                    }
                };
            }
            "--curve" => {
                let val = next_value(flag, inline, &mut iter)?;
                cfg.curve = match val.to_ascii_lowercase().as_str() {
                    "rounded" => CurveStyle::Rounded,
                    "linear" => CurveStyle::Linear,
                    "basis" => CurveStyle::Basis,
                    _ => {
                        return Err(format!(
                            "invalid curve style '{val}': expected 'rounded', 'linear', or 'basis'"
                        ));
                    }
                };
            }
            "--aria-label" => cfg.aria_label = Some(next_value(flag, inline, &mut iter)?),
            "--id-prefix" => cfg.id_prefix = Some(next_value(flag, inline, &mut iter)?),
            "--color" => {
                let val = next_value(flag, inline, &mut iter)?;
                cfg.color_mode = match val.to_ascii_lowercase().as_str() {
                    "none" => ColorMode::None,
                    "auto" => ColorMode::Auto,
                    "ansi16" => ColorMode::Ansi16,
                    "ansi256" => ColorMode::Ansi256,
                    "truecolor" => ColorMode::Truecolor,
                    "html" => ColorMode::Html,
                    _ => {
                        return Err(format!(
                            "invalid color mode '{val}': expected none, auto, ansi16, ansi256, truecolor, or html"
                        ));
                    }
                };
            }
            "--padding-x" => {
                let raw = next_value(flag, inline, &mut iter)?;
                cfg.padding_x = Some(parse_usize_opt(flag, &raw)?);
            }
            "--padding-y" => {
                let raw = next_value(flag, inline, &mut iter)?;
                cfg.padding_y = Some(parse_usize_opt(flag, &raw)?);
            }
            "--box-padding" => {
                let raw = next_value(flag, inline, &mut iter)?;
                cfg.box_border_padding = Some(parse_usize_opt(flag, &raw)?);
            }
            "--detailed" => {
                reject_inline(flag, inline)?;
                cfg.detailed = true;
            }
            _ => {
                return Err(format!(
                    "unknown option '{flag}' (run with --help for usage)"
                ));
            }
        }
    }

    if cfg.detailed && cfg.format != OutputFormat::Svg {
        return Err("--detailed is only supported when --format is 'svg'".to_string());
    }

    Ok(CliAction::Render(Box::new(cfg)))
}

impl CliConfig {
    fn resolve_theme_colors(&self) -> Option<DiagramColors> {
        self.theme.as_deref().and_then(get_theme)
    }

    fn to_render_options(&self) -> RenderOptions {
        let base = self.resolve_theme_colors();
        RenderOptions {
            bg: self
                .bg
                .clone()
                .or_else(|| base.as_ref().map(|c| c.bg.clone())),
            fg: self
                .fg
                .clone()
                .or_else(|| base.as_ref().map(|c| c.fg.clone())),
            line: self
                .line
                .clone()
                .or_else(|| base.as_ref().and_then(|c| c.line.clone())),
            accent: self
                .accent
                .clone()
                .or_else(|| base.as_ref().and_then(|c| c.accent.clone())),
            muted: self
                .muted
                .clone()
                .or_else(|| base.as_ref().and_then(|c| c.muted.clone())),
            surface: self
                .surface
                .clone()
                .or_else(|| base.as_ref().and_then(|c| c.surface.clone())),
            border: self
                .border
                .clone()
                .or_else(|| base.as_ref().and_then(|c| c.border.clone())),
            group_fill: self.group_fill.clone(),
            group_header: self.group_header.clone(),
            inner_stroke: self.inner_stroke.clone(),
            key_badge: self.key_badge.clone(),
            palette: self.palette.clone(),
            font: self.font.clone(),
            padding: self.padding,
            node_spacing: self.node_spacing,
            layer_spacing: self.layer_spacing,
            component_spacing: self.component_spacing,
            transparent: self.transparent.then_some(true),
            interactive: self.interactive.then_some(true),
            style_mode: Some(self.style_mode),
            curve: Some(self.curve),
            embed_font_imports: self.embed_font_imports.then_some(true),
            aria_label: self.aria_label.clone(),
            id_prefix: self.id_prefix.clone(),
        }
    }

    fn to_ascii_options(&self, resolved_color_mode: ColorMode) -> AsciiRenderOptions {
        let base = self.resolve_theme_colors();
        let has_any_color = base.is_some()
            || self.fg.is_some()
            || self.bg.is_some()
            || self.border.is_some()
            || self.line.is_some()
            || self.accent.is_some()
            || self.palette.is_some();

        let theme = if has_any_color {
            let fg = self
                .fg
                .clone()
                .or_else(|| base.as_ref().map(|c| c.fg.clone()));
            let bg = self
                .bg
                .clone()
                .or_else(|| base.as_ref().map(|c| c.bg.clone()));
            let line = self
                .line
                .clone()
                .or_else(|| base.as_ref().and_then(|c| c.line.clone()));
            let border = self
                .border
                .clone()
                .or_else(|| base.as_ref().and_then(|c| c.border.clone()))
                .or_else(|| line.clone());
            let accent = self
                .accent
                .clone()
                .or_else(|| base.as_ref().and_then(|c| c.accent.clone()));
            let arrow = accent.clone().or_else(|| fg.clone());
            Some(PartialAsciiTheme {
                fg,
                border,
                line,
                arrow,
                accent,
                bg,
                corner: None,
                junction: None,
                palette: self.palette.clone(),
            })
        } else {
            None
        };

        AsciiRenderOptions {
            use_ascii: Some(self.format == OutputFormat::Ascii),
            padding_x: self.padding_x,
            padding_y: self.padding_y,
            box_border_padding: self.box_border_padding,
            color_mode: Some(resolved_color_mode),
            theme,
        }
    }
}

fn detect_color_mode_from_env(
    is_tty: bool,
    has_no_color: bool,
    colorterm: Option<&str>,
    has_wt_session: bool,
    term: Option<&str>,
) -> ColorMode {
    if !is_tty || has_no_color {
        return ColorMode::None;
    }
    if colorterm
        .is_some_and(|ct| ct.eq_ignore_ascii_case("truecolor") || ct.eq_ignore_ascii_case("24bit"))
    {
        return ColorMode::Truecolor;
    }
    if has_wt_session {
        return ColorMode::Truecolor;
    }
    if term.is_some_and(|t| t.contains("256color")) {
        return ColorMode::Ansi256;
    }
    ColorMode::Ansi16
}

fn resolve_auto_color_mode(writing_to_file: bool) -> ColorMode {
    let is_tty = !writing_to_file && io::stdout().is_terminal();
    let has_no_color = env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
    let colorterm = env::var("COLORTERM").ok();
    let has_wt_session = env::var_os("WT_SESSION").is_some_and(|v| !v.is_empty());
    let term = env::var("TERM").ok();
    detect_color_mode_from_env(
        is_tty,
        has_no_color,
        colorterm.as_deref(),
        has_wt_session,
        term.as_deref(),
    )
}

fn format_theme_list() -> String {
    let themes = builtin_themes();
    let mut out = String::new();
    for (name, colors) in themes {
        out.push_str(&format!("{name:<20} bg={:<9} fg={}", colors.bg, colors.fg));
        if let Some(accent) = colors.accent {
            out.push_str(&format!("  accent={accent}"));
        }
        out.push('\n');
    }
    out
}

fn read_source(input: Option<&Path>) -> Result<String, String> {
    match input {
        None => {
            if io::stdin().is_terminal() {
                return Err(
                    "no input provided (stdin is a terminal). Pass a file path, pipe input via stdin, pass '-' to read from stdin, or run with --help."
                        .to_string(),
                );
            }
            let mut buf = String::new();
            io::stdin()
                .read_to_string(&mut buf)
                .map_err(|e| format!("failed to read stdin: {e}"))?;
            Ok(buf)
        }
        Some(path) if path == Path::new("-") => {
            let mut buf = String::new();
            io::stdin()
                .read_to_string(&mut buf)
                .map_err(|e| format!("failed to read stdin: {e}"))?;
            Ok(buf)
        }
        Some(path) => fs::read_to_string(path)
            .map_err(|e| format!("failed to read input file '{}': {e}", path.display())),
    }
}

fn write_stdout(content: &str) -> Result<(), String> {
    let mut stdout = io::stdout().lock();
    if let Err(e) = stdout.write_all(content.as_bytes()) {
        if e.kind() == io::ErrorKind::BrokenPipe {
            return Ok(());
        }
        return Err(format!("failed to write stdout: {e}"));
    }
    if !content.ends_with('\n')
        && let Err(e) = stdout.write_all(b"\n")
    {
        if e.kind() == io::ErrorKind::BrokenPipe {
            return Ok(());
        }
        return Err(format!("failed to write stdout: {e}"));
    }
    if let Err(e) = stdout.flush() {
        if e.kind() == io::ErrorKind::BrokenPipe {
            return Ok(());
        }
        return Err(format!("failed to flush stdout: {e}"));
    }
    Ok(())
}

fn write_output(output: Option<&Path>, content: &str) -> Result<(), String> {
    match output {
        None => write_stdout(content),
        Some(path) if path == Path::new("-") => write_stdout(content),
        Some(path) => fs::write(path, content)
            .map_err(|e| format!("failed to write '{}': {e}", path.display())),
    }
}

fn emit_stdout(content: &str) -> ExitCode {
    match write_stdout(content) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("merloom: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(cfg: &CliConfig) -> Result<String, String> {
    let source = read_source(cfg.input.as_deref())?;
    match cfg.format {
        OutputFormat::Svg => {
            let opts = cfg.to_render_options();
            if cfg.detailed {
                let detailed = render_svg_detailed(&source, &opts).map_err(|e| e.to_string())?;
                serde_json::to_string_pretty(&detailed)
                    .map_err(|e| format!("failed to serialize detailed output: {e}"))
            } else {
                render_svg(&source, &opts).map_err(|e| e.to_string())
            }
        }
        OutputFormat::Unicode | OutputFormat::Ascii => {
            let writing_to_file = cfg.output.as_deref().is_some_and(|p| p != Path::new("-"));
            let color_mode = match cfg.color_mode {
                ColorMode::Auto => resolve_auto_color_mode(writing_to_file),
                other => other,
            };
            let opts = cfg.to_ascii_options(color_mode);
            render_ascii(&source, &opts).map_err(|e| e.to_string())
        }
        OutputFormat::Json => {
            let opts = cfg.to_render_options();
            let positioned = layout_diagram(&source, &opts).map_err(|e| e.to_string())?;
            serde_json::to_string_pretty(&positioned)
                .map_err(|e| format!("failed to serialize layout JSON: {e}"))
        }
    }
}

fn main() -> ExitCode {
    let args = env::args_os().skip(1);
    match parse_args(args) {
        Ok(CliAction::Help) => emit_stdout(help_text()),
        Ok(CliAction::Version) => emit_stdout(&format!("merloom {VERSION}\n")),
        Ok(CliAction::ListThemes) => emit_stdout(&format_theme_list()),
        Ok(CliAction::Render(cfg)) => match run(&cfg) {
            Ok(rendered) => match write_output(cfg.output.as_deref(), &rendered) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("merloom: {e}");
                    ExitCode::FAILURE
                }
            },
            Err(e) => {
                eprintln!("merloom: {e}");
                ExitCode::FAILURE
            }
        },
        Err(e) => {
            eprintln!("merloom: {e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_defaults_use_stdin_stdout_svg_scoped() {
        let action = parse_args(Vec::<&str>::new()).expect("parse defaults");
        let CliAction::Render(cfg) = action else {
            panic!("expected Render action");
        };
        assert_eq!(cfg.input, None);
        assert_eq!(cfg.output, None);
        assert_eq!(cfg.format, OutputFormat::Svg);
        assert_eq!(cfg.style_mode, StyleMode::Scoped);
        assert_eq!(cfg.curve, CurveStyle::Rounded);
        assert_eq!(cfg.color_mode, ColorMode::None);
        assert!(!cfg.transparent);
        assert!(!cfg.detailed);
    }

    #[test]
    fn parse_full_svg_flags_and_equals_syntax() {
        let action = parse_args([
            "diagram.mmd",
            "-o",
            "out.svg",
            "--format=svg",
            "--theme",
            "everforest-dark",
            "--bg=#112233",
            "--fg",
            "#ddeeff",
            "--transparent",
            "--style-mode=external",
            "--curve=basis",
            "--detailed",
            "--font",
            "Noto Sans SC",
            "--padding=32",
            "--component-spacing=48",
            "--aria-label=System Architecture",
            "--id-prefix=arch-1",
        ])
        .expect("parse full svg flags");

        let CliAction::Render(cfg) = action else {
            panic!("expected Render action");
        };
        assert_eq!(cfg.input.as_deref(), Some(Path::new("diagram.mmd")));
        assert_eq!(cfg.output.as_deref(), Some(Path::new("out.svg")));
        assert_eq!(cfg.format, OutputFormat::Svg);
        assert_eq!(cfg.theme.as_deref(), Some("everforest-dark"));
        assert_eq!(cfg.bg.as_deref(), Some("#112233"));
        assert_eq!(cfg.fg.as_deref(), Some("#ddeeff"));
        assert!(cfg.transparent);
        assert_eq!(cfg.style_mode, StyleMode::External);
        assert!(cfg.detailed);

        // Explicit --bg/--fg override theme defaults, while theme accent/line remain preserved.
        let opts = cfg.to_render_options();
        assert_eq!(opts.bg.as_deref(), Some("#112233"));
        assert_eq!(opts.fg.as_deref(), Some("#ddeeff"));
        assert_eq!(opts.accent.as_deref(), Some("#a7c080"));
        assert_eq!(opts.style_mode, Some(StyleMode::External));
        assert_eq!(opts.curve, Some(CurveStyle::Basis));
        assert_eq!(opts.transparent, Some(true));
        assert_eq!(opts.padding, Some(32.0));
        assert_eq!(opts.component_spacing, Some(48.0));
        assert_eq!(opts.aria_label.as_deref(), Some("System Architecture"));
        assert_eq!(opts.id_prefix.as_deref(), Some("arch-1"));
    }

    #[test]
    fn parse_theme_is_case_insensitive() {
        let action = parse_args(["--theme", "Everforest-Dark"]).expect("case-insensitive theme");
        let CliAction::Render(cfg) = action else {
            panic!("expected Render");
        };
        assert_eq!(cfg.theme.as_deref(), Some("everforest-dark"));
        let opts = cfg.to_render_options();
        assert_eq!(opts.bg.as_deref(), Some("#272e33"));
        assert_eq!(opts.fg.as_deref(), Some("#dfd5be"));

        let short_action = parse_args(["-t", "TOKYO-NIGHT"]).expect("short case-insensitive theme");
        let CliAction::Render(short_cfg) = short_action else {
            panic!("expected Render");
        };
        assert_eq!(short_cfg.theme.as_deref(), Some("tokyo-night"));
        assert_eq!(short_cfg.to_render_options().bg.as_deref(), Some("#1a1b26"));
    }

    #[test]
    fn parse_unicode_and_ascii_with_color_modes() {
        for (fmt_arg, expected_fmt) in [
            ("unicode", OutputFormat::Unicode),
            ("ascii", OutputFormat::Ascii),
        ] {
            for (color_arg, expected_color) in [
                ("none", ColorMode::None),
                ("ansi16", ColorMode::Ansi16),
                ("ansi256", ColorMode::Ansi256),
                ("truecolor", ColorMode::Truecolor),
                ("html", ColorMode::Html),
                ("auto", ColorMode::Auto),
            ] {
                let action = parse_args([
                    "-",
                    "--format",
                    fmt_arg,
                    "--color",
                    color_arg,
                    "--theme",
                    "tokyo-night",
                ])
                .expect("parse ascii/unicode");
                let CliAction::Render(cfg) = action else {
                    panic!("expected Render");
                };
                assert_eq!(cfg.input.as_deref(), Some(Path::new("-")));
                assert_eq!(cfg.format, expected_fmt);
                assert_eq!(cfg.color_mode, expected_color);
                let ascii_opts = cfg.to_ascii_options(expected_color);
                assert_eq!(
                    ascii_opts.use_ascii,
                    Some(expected_fmt == OutputFormat::Ascii)
                );
                assert_eq!(
                    ascii_opts.theme.as_ref().and_then(|t| t.bg.as_deref()),
                    Some("#1a1b26")
                );
            }
        }
    }

    #[test]
    fn parse_meta_commands_and_help_documents_options() {
        assert_eq!(parse_args(["--help"]).unwrap(), CliAction::Help);
        assert_eq!(parse_args(["-h"]).unwrap(), CliAction::Help);
        assert_eq!(parse_args(["--version"]).unwrap(), CliAction::Version);
        assert_eq!(parse_args(["-V"]).unwrap(), CliAction::Version);
        assert_eq!(
            parse_args(["--list-themes"]).unwrap(),
            CliAction::ListThemes
        );
        assert!(format_theme_list().contains("everforest-dark"));
        assert!(format_theme_list().contains("zinc-light"));

        let help = help_text();
        assert!(help.contains("--component-spacing <PX>"));
        assert!(help.contains("--group-fill <COLOR>"));
        assert!(help.contains("--group-header <COLOR>"));
        assert!(help.contains("--inner-stroke <COLOR>"));
        assert!(help.contains("--key-badge <COLOR>"));
        assert!(help.contains("--palette <COLORS>"));
        assert!(help.contains("--color <MODE>"));
        assert!(help.contains("[default: none]"));
    }

    #[test]
    fn parse_extended_colors_and_paren_aware_palette() {
        let action = parse_args([
            "--group-fill",
            "var(--diagram-group-fill)",
            "--group-header",
            "var(--diagram-group-hdr)",
            "--inner-stroke",
            "var(--diagram-inner-stroke)",
            "--key-badge",
            "var(--diagram-key-badge)",
            "--palette",
            "var(--chart-1, #a7c080), rgb(12, 34, 56), #7fbbb3",
        ])
        .expect("parse extended color flags");
        let CliAction::Render(cfg) = action else {
            panic!("expected Render");
        };
        let render_opts = cfg.to_render_options();
        assert_eq!(
            render_opts.group_fill.as_deref(),
            Some("var(--diagram-group-fill)")
        );
        assert_eq!(
            render_opts.group_header.as_deref(),
            Some("var(--diagram-group-hdr)")
        );
        assert_eq!(
            render_opts.inner_stroke.as_deref(),
            Some("var(--diagram-inner-stroke)")
        );
        assert_eq!(
            render_opts.key_badge.as_deref(),
            Some("var(--diagram-key-badge)")
        );
        assert_eq!(
            render_opts.palette,
            Some(vec![
                "var(--chart-1, #a7c080)".to_string(),
                "rgb(12, 34, 56)".to_string(),
                "#7fbbb3".to_string(),
            ])
        );
        let ascii_opts = cfg.to_ascii_options(ColorMode::Html);
        assert_eq!(
            ascii_opts.theme.and_then(|t| t.palette),
            render_opts.palette
        );
    }

    #[test]
    fn parse_rejects_invalid_options_and_edge_cases() {
        assert!(parse_args(["--unknown-flag"]).is_err());
        assert!(parse_args(["--format", "png"]).is_err());
        assert!(parse_args(["--theme", "does-not-exist"]).is_err());
        assert!(parse_args(["--style-mode", "inline"]).is_err());
        assert!(parse_args(["--color", "rgb"]).is_err());
        assert!(parse_args(["-o"]).is_err());
        assert!(parse_args(["a.mmd", "b.mmd"]).is_err());
        assert!(parse_args(["--format", "ascii", "--detailed"]).is_err());
        assert!(parse_args(["--transparent=true"]).is_err());

        // `-=foo` must be rejected as an unknown option `-=foo`, not misleadingly as `-`.
        let dash_eq_err = parse_args(["-=foo"]).unwrap_err();
        assert!(
            dash_eq_err.contains("'-=foo'"),
            "expected error mentioning '-=foo', got: {dash_eq_err}"
        );
    }

    #[test]
    fn parse_double_dash_allows_dash_prefixed_filename() {
        let action = parse_args(["--", "-weird-name.mmd"]).expect("parse --");
        let CliAction::Render(cfg) = action else {
            panic!("expected Render");
        };
        assert_eq!(cfg.input.as_deref(), Some(Path::new("-weird-name.mmd")));
    }

    #[test]
    fn detect_auto_color_mode_supports_wt_session_and_precedence() {
        assert_eq!(
            detect_color_mode_from_env(
                false,
                false,
                Some("truecolor"),
                true,
                Some("xterm-256color")
            ),
            ColorMode::None
        );
        assert_eq!(
            detect_color_mode_from_env(true, true, Some("truecolor"), true, Some("xterm-256color")),
            ColorMode::None
        );
        assert_eq!(
            detect_color_mode_from_env(true, false, Some("truecolor"), false, None),
            ColorMode::Truecolor
        );
        assert_eq!(
            detect_color_mode_from_env(true, false, None, true, None),
            ColorMode::Truecolor
        );
        assert_eq!(
            detect_color_mode_from_env(true, false, None, false, Some("xterm-256color")),
            ColorMode::Ansi256
        );
        assert_eq!(
            detect_color_mode_from_env(true, false, None, false, Some("xterm")),
            ColorMode::Ansi16
        );
    }
}
