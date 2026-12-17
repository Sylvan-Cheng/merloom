pub mod class_diagram;
pub mod er_diagram;
pub mod flowchart;
pub mod pie;
pub mod sequence;
pub mod xychart;

use crate::error::{Diagnostic, MermaidError, Result};
use crate::text_metrics::{decode_xml_entities, normalize_br_tags};
use crate::types::{Diagram, Direction};

/// A single preprocessed Mermaid statement paired with its original 1-based source line number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceLine {
    pub line_number: usize,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiagramKind {
    Flowchart,
    State,
    Sequence,
    Class,
    Er,
    XYChart,
    Pie,
}

/// Preprocess raw Mermaid source into cleaned statements and dispatch to the matching diagram parser.
pub fn parse_diagram(input: &str) -> Result<(Diagram, Vec<Diagnostic>)> {
    let mut warnings = Vec::new();
    let (kind, lines) = preprocess(input, &mut warnings)?;

    let diagram = match kind {
        DiagramKind::Flowchart => {
            Diagram::Flowchart(flowchart::parse_flowchart_lines(&lines, &mut warnings)?)
        }
        DiagramKind::State => {
            Diagram::Flowchart(flowchart::parse_state_diagram_lines(&lines, &mut warnings)?)
        }
        DiagramKind::Sequence => Diagram::Sequence(sequence::parse_sequence_diagram_lines(
            &lines,
            &mut warnings,
        )?),
        DiagramKind::Class => Diagram::Class(class_diagram::parse_class_diagram_lines(
            &lines,
            &mut warnings,
        )?),
        DiagramKind::Er => Diagram::Er(er_diagram::parse_er_diagram_lines(&lines, &mut warnings)?),
        DiagramKind::XYChart => {
            Diagram::XYChart(xychart::parse_xychart_lines(&lines, &mut warnings)?)
        }
        DiagramKind::Pie => Diagram::Pie(pie::parse_pie_chart_lines(&lines, &mut warnings)?),
    };

    Ok((diagram, warnings))
}

/// Normalize a user-facing Mermaid label: convert `<br/>` / `\n` to newlines and decode HTML/XML entities.
pub(crate) fn clean_label(raw: &str) -> String {
    decode_xml_entities(&normalize_br_tags(raw))
}

/// Strip matching surrounding double quotes and unescape `\"`, leaving `\n` intact for `normalize_br_tags`.
pub(crate) fn unquote(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        unescape_double_quoted(&trimmed[1..trimmed.len() - 1])
    } else {
        trimmed.to_string()
    }
}

/// Unescape `\"` inside a double-quoted Mermaid string without touching `\n` escape sequences.
pub(crate) fn unescape_double_quoted(inner: &str) -> String {
    if !inner.contains('\\') {
        return inner.to_string();
    }
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(&next) = chars.peek()
            && (next == '"' || next == '\\')
        {
            out.push(next);
            chars.next();
            continue;
        }
        out.push(c);
    }
    out
}

/// Parse a double-quoted string at the beginning of `s`, returning `(unescaped_content, rest)`.
pub(crate) fn parse_quoted_prefix(s: &str) -> Option<(String, &str)> {
    if !s.starts_with('"') {
        return None;
    }
    let mut out = String::new();
    let mut chars = s[1..].char_indices().peekable();
    while let Some((idx, c)) = chars.next() {
        if c == '\\'
            && let Some(&(_, next)) = chars.peek()
            && (next == '"' || next == '\\')
        {
            out.push(next);
            chars.next();
            continue;
        }
        if c == '"' {
            let rest = &s[1 + idx + 1..];
            return Some((out, rest));
        }
        out.push(c);
    }
    None
}

/// Parse a Mermaid graph direction keyword (`TD`, `TB`, `LR`, `BT`, `RL`), case-insensitively.
pub(crate) fn parse_direction(s: &str) -> Option<Direction> {
    match s.trim().to_ascii_uppercase().as_str() {
        "TD" => Some(Direction::TD),
        "TB" => Some(Direction::TB),
        "LR" => Some(Direction::LR),
        "BT" => Some(Direction::BT),
        "RL" => Some(Direction::RL),
        _ => None,
    }
}

/// Match an ASCII keyword prefix case-insensitively on a word boundary and return the trimmed remainder.
pub(crate) fn strip_keyword_ci<'a>(s: &'a str, keyword: &str) -> Option<&'a str> {
    if s.len() < keyword.len() {
        return None;
    }
    let (head, tail) = s.split_at_checked(keyword.len())?;
    if !head.eq_ignore_ascii_case(keyword) {
        return None;
    }
    if tail.is_empty() {
        Some("")
    } else if tail.starts_with(char::is_whitespace) {
        Some(tail.trim())
    } else {
        None
    }
}

/// True if `line` is a Mermaid accessibility directive (`accTitle` or `accDescr`).
fn is_accessibility_directive(line: &str) -> bool {
    for kw in ["accTitle", "accDescr"] {
        if line.len() >= kw.len()
            && let Some((head, tail)) = line.split_at_checked(kw.len())
            && head.eq_ignore_ascii_case(kw)
            && (tail.is_empty()
                || tail.starts_with(char::is_whitespace)
                || tail.starts_with(':')
                || tail.starts_with('{'))
        {
            return true;
        }
    }
    false
}

/// Stateful filter that skips single-line and multi-line Mermaid accessibility directives
/// (`accTitle` / `accDescr { ... }`).
#[derive(Debug, Default)]
pub(crate) struct AccBlockFilter {
    in_block: bool,
}

impl AccBlockFilter {
    /// Consume `line` if it is part of an accessibility directive or multi-line `accDescr { ... }` block.
    /// When `warn` is `Some((line_no, warnings))`, emits `ACCESSIBILITY_DIRECTIVE_IGNORED` on the
    /// opening directive line.
    pub(crate) fn consume(
        &mut self,
        line: &str,
        warn: Option<(usize, &mut Vec<Diagnostic>)>,
    ) -> bool {
        if self.in_block {
            if line.ends_with('}') {
                self.in_block = false;
            }
            return true;
        }

        if is_accessibility_directive(line) {
            if line.contains('{') && !line.contains('}') {
                self.in_block = true;
            }
            if let Some((line_no, warnings)) = warn {
                warnings.push(
                    Diagnostic::warning(
                        "ACCESSIBILITY_DIRECTIVE_IGNORED",
                        format!("Accessibility directive ignored: {line}"),
                    )
                    .at_line(line_no),
                );
            }
            return true;
        }

        false
    }
}

/// Find the first byte offset of `target` outside double-quoted strings and `[...]` brackets.
pub(crate) fn find_top_level_char(s: &str, target: char) -> Option<usize> {
    let mut in_quote = false;
    let mut prev_escape = false;
    let mut bracket_depth = 0usize;
    for (idx, ch) in s.char_indices() {
        if in_quote {
            if prev_escape {
                prev_escape = false;
            } else if ch == '\\' {
                prev_escape = true;
            } else if ch == '"' {
                in_quote = false;
            }
            continue;
        }
        match ch {
            '"' => in_quote = true,
            '[' => bracket_depth += 1,
            ']' => bracket_depth = bracket_depth.saturating_sub(1),
            c if c == target && bracket_depth == 0 => return Some(idx),
            _ => {}
        }
    }
    None
}

fn preprocess(
    input: &str,
    warnings: &mut Vec<Diagnostic>,
) -> Result<(DiagramKind, Vec<SourceLine>)> {
    let input = input.strip_prefix('\u{FEFF}').unwrap_or(input);
    let raw_lines: Vec<&str> = input.lines().collect();

    // Detect optional leading YAML frontmatter (`---\n...\n---`) only if a matching closing `---` exists.
    let mut start_idx = 0usize;
    let first_non_empty = raw_lines.iter().position(|l| !l.trim().is_empty());
    if let Some(first_idx) = first_non_empty
        && raw_lines[first_idx].trim() == "---"
        && let Some(rel_end) = raw_lines[first_idx + 1..]
            .iter()
            .position(|l| l.trim() == "---")
    {
        warnings.push(
            Diagnostic::warning(
                "FRONTMATTER_IGNORED",
                "Leading YAML frontmatter block was ignored",
            )
            .at_line(first_idx + 1),
        );
        start_idx = first_idx + 1 + rel_end + 1;
    }

    // Strip %% comments and %%{...}%% directives while preserving 1-based line numbers.
    let mut cleaned_lines: Vec<SourceLine> = Vec::new();
    let mut in_init_directive = false;

    for (idx, raw) in raw_lines.iter().enumerate().skip(start_idx) {
        let line_number = idx + 1;
        let cleaned =
            strip_comments_and_directives(raw, line_number, &mut in_init_directive, warnings);
        let trimmed = cleaned.trim();
        if !trimmed.is_empty() {
            cleaned_lines.push(SourceLine {
                line_number,
                text: trimmed.to_string(),
            });
        }
    }

    if cleaned_lines.is_empty() {
        return Err(MermaidError::EmptyInput);
    }

    // Detect diagram kind from the first statement on the first non-empty line.
    let first_line = &cleaned_lines[0].text;
    let first_stmt = split_first_statement_preview(first_line);
    let kind = detect_diagram_kind(first_stmt)?;

    // Split semicolon-separated statements cleanly while respecting quotes, entities, and brackets.
    let mut statements = Vec::with_capacity(cleaned_lines.len());
    for line in cleaned_lines {
        for part in split_semicolon_statements(&line.text, kind) {
            let trimmed = part.trim();
            if !trimmed.is_empty() {
                statements.push(SourceLine {
                    line_number: line.line_number,
                    text: trimmed.to_string(),
                });
            }
        }
    }

    if statements.is_empty() {
        return Err(MermaidError::EmptyInput);
    }

    Ok((kind, statements))
}

fn strip_comments_and_directives(
    raw: &str,
    line_number: usize,
    in_init_directive: &mut bool,
    warnings: &mut Vec<Diagnostic>,
) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    let mut in_quote = false;

    while i < raw.len() {
        let rest = &raw[i..];

        if *in_init_directive {
            if let Some(end_pos) = rest.find("}%%") {
                *in_init_directive = false;
                i += end_pos + 3;
                continue;
            }
            return out;
        }

        if in_quote {
            if rest.starts_with("\\\"") || rest.starts_with("\\\\") {
                out.push_str(&rest[..2]);
                i += 2;
                continue;
            }
            let ch = rest.chars().next().unwrap();
            if ch == '"' {
                in_quote = false;
            }
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }

        if let Some(after_open) = rest.strip_prefix("%%{") {
            warnings.push(
                Diagnostic::warning(
                    "INIT_DIRECTIVE_IGNORED",
                    "Mermaid %%{...}%% directive was ignored; pass RenderOptions instead",
                )
                .at_line(line_number),
            );
            if let Some(end_pos) = after_open.find("}%%") {
                i += 3 + end_pos + 3;
                continue;
            }
            *in_init_directive = true;
            return out;
        }

        if rest.starts_with("%%") {
            break;
        }

        let ch = rest.chars().next().unwrap();
        if ch == '"' {
            in_quote = true;
        }
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn split_first_statement_preview(line: &str) -> &str {
    let mut in_quote = false;
    let mut prev_escape = false;
    for (idx, ch) in line.char_indices() {
        if in_quote {
            if prev_escape {
                prev_escape = false;
            } else if ch == '\\' {
                prev_escape = true;
            } else if ch == '"' {
                in_quote = false;
            }
        } else if ch == '"' {
            in_quote = true;
        } else if ch == ';' && !is_xml_entity_semicolon(line, idx) {
            return line[..idx].trim();
        }
    }
    line.trim()
}

fn detect_diagram_kind(header: &str) -> Result<DiagramKind> {
    let first_token = header
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();

    match first_token.as_str() {
        "sequencediagram" => Ok(DiagramKind::Sequence),
        "classdiagram" | "classdiagram-v2" => Ok(DiagramKind::Class),
        "erdiagram" => Ok(DiagramKind::Er),
        "xychart" | "xychart-beta" => Ok(DiagramKind::XYChart),
        "pie" => Ok(DiagramKind::Pie),
        "statediagram" | "statediagram-v2" => Ok(DiagramKind::State),
        "graph" | "flowchart" | "flowchart-v2" | "flowchart-elk" => Ok(DiagramKind::Flowchart),
        _ => Err(MermaidError::UnsupportedDiagram {
            header: header.to_string(),
        }),
    }
}

fn split_semicolon_statements(line: &str, kind: DiagramKind) -> Vec<&str> {
    if !line.contains(';') {
        return vec![line];
    }

    let track_squares = matches!(
        kind,
        DiagramKind::Flowchart | DiagramKind::Class | DiagramKind::XYChart | DiagramKind::Er
    );
    let track_parens = matches!(kind, DiagramKind::Flowchart | DiagramKind::Class);
    let track_braces = matches!(
        kind,
        DiagramKind::Flowchart | DiagramKind::Class | DiagramKind::Er
    );

    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut in_quote = false;
    let mut prev_escape = false;
    let mut square_depth = 0usize;
    let mut paren_depth = 0usize;
    let mut brace_depth = 0usize;

    let bytes = line.as_bytes();
    for (idx, ch) in line.char_indices() {
        if in_quote {
            if prev_escape {
                prev_escape = false;
            } else if ch == '\\' {
                prev_escape = true;
            } else if ch == '"' {
                in_quote = false;
            }
            continue;
        }

        match ch {
            '"' => in_quote = true,
            '[' if track_squares => square_depth += 1,
            ']' if track_squares => square_depth = square_depth.saturating_sub(1),
            '(' if track_parens => paren_depth += 1,
            ')' if track_parens => paren_depth = paren_depth.saturating_sub(1),
            '{' if track_braces && !is_er_cardinality_brace(kind, bytes, idx) => brace_depth += 1,
            '}' if track_braces && !is_er_cardinality_brace(kind, bytes, idx) => {
                brace_depth = brace_depth.saturating_sub(1);
            }
            ';' if square_depth == 0
                && paren_depth == 0
                && brace_depth == 0
                && !is_xml_entity_semicolon(line, idx) =>
            {
                parts.push(&line[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }

    parts.push(&line[start..]);
    parts
}

/// In ER diagrams, `{` and `}` appear inside crow's-foot tokens (`o{`, `|{`, `}|`, `}o`).
/// Do not treat those as block braces when splitting semicolons.
fn is_er_cardinality_brace(kind: DiagramKind, bytes: &[u8], idx: usize) -> bool {
    if kind != DiagramKind::Er {
        return false;
    }
    let prev = idx.checked_sub(1).map(|p| bytes[p]);
    let next = bytes.get(idx + 1).copied();
    let is_er_neighbor = |b: Option<u8>| matches!(b, Some(b'|' | b'o' | b'-' | b'.' | b'{' | b'}'));
    is_er_neighbor(prev) || is_er_neighbor(next)
}

/// True if the `;` at `semi_idx` terminates an XML/HTML entity such as `&amp;`, `&lt;`, `&#39;`, `&#x41;`.
fn is_xml_entity_semicolon(s: &str, semi_idx: usize) -> bool {
    let prefix = &s[..semi_idx];
    let mut lookback_start = semi_idx.saturating_sub(12);
    while lookback_start > 0 && !prefix.is_char_boundary(lookback_start) {
        lookback_start -= 1;
    }
    let window = &prefix[lookback_start..];
    let Some(rel_amp) = window.rfind('&') else {
        return false;
    };
    let entity = &window[rel_amp + 1..];
    if entity.is_empty() {
        return false;
    }
    if let Some(hex) = entity
        .strip_prefix("#x")
        .or_else(|| entity.strip_prefix("#X"))
    {
        !hex.is_empty() && hex.len() <= 6 && hex.bytes().all(|b| b.is_ascii_hexdigit())
    } else if let Some(dec) = entity.strip_prefix('#') {
        !dec.is_empty() && dec.len() <= 7 && dec.bytes().all(|b| b.is_ascii_digit())
    } else {
        entity.len() <= 10 && entity.bytes().all(|b| b.is_ascii_alphabetic())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::DiagramType;

    #[test]
    fn rejects_empty_and_comment_only_input() {
        assert_eq!(parse_diagram(""), Err(MermaidError::EmptyInput));
        assert_eq!(
            parse_diagram("   \n%% just a comment\n  %% another\n"),
            Err(MermaidError::EmptyInput)
        );
    }

    #[test]
    fn rejects_unsupported_header() {
        let err = parse_diagram("gantt\n    title Plan").unwrap_err();
        assert_eq!(
            err,
            MermaidError::UnsupportedDiagram {
                header: "gantt".to_string()
            }
        );
    }

    #[test]
    fn strips_init_directive_multiline_and_emits_warning() {
        let input = "%%{init: {\n  'theme': 'dark'\n}}%%\ngraph TD\n    A --> B\n";
        let (diagram, warnings) = parse_diagram(input).unwrap();
        assert_eq!(diagram.diagram_type(), DiagramType::Flowchart);
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].code, "INIT_DIRECTIVE_IGNORED");
        assert_eq!(warnings[0].line, Some(1));
    }

    #[test]
    fn preserves_semicolons_in_quotes_brackets_and_xml_entities() {
        let input = "graph TD; A[\"a; b\"] --> B[x &lt; y &amp; z]; C(foo; bar) --> D";
        let mut warnings = Vec::new();
        let (kind, lines) = preprocess(input, &mut warnings).unwrap();
        assert_eq!(kind, DiagramKind::Flowchart);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].text, "graph TD");
        assert_eq!(lines[1].text, "A[\"a; b\"] --> B[x &lt; y &amp; z]");
        assert_eq!(lines[2].text, "C(foo; bar) --> D");
    }

    #[test]
    fn preserves_inline_percent_inside_quotes_and_strips_inline_comments() {
        let input = "graph TD\n    A[\"100%% ready\"] --> B %% trailing comment\n";
        let mut warnings = Vec::new();
        let (_, lines) = preprocess(input, &mut warnings).unwrap();
        assert_eq!(lines[1].line_number, 2);
        assert_eq!(lines[1].text, "A[\"100%% ready\"] --> B");
    }

    #[test]
    fn er_cardinality_braces_do_not_break_semicolon_splitting() {
        let input = "erDiagram; CUSTOMER ||--o{ ORDER : places; ORDER }|--|| ITEM : has";
        let mut warnings = Vec::new();
        let (kind, lines) = preprocess(input, &mut warnings).unwrap();
        assert_eq!(kind, DiagramKind::Er);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[1].text, "CUSTOMER ||--o{ ORDER : places");
        assert_eq!(lines[2].text, "ORDER }|--|| ITEM : has");
    }

    #[test]
    fn xml_entity_and_br_normalization() {
        assert_eq!(
            clean_label("A &lt; B<br/>C &amp; D\\nE &gt; &#48;"),
            "A < B\nC & D\nE > 0"
        );
    }

    #[test]
    fn dispatches_all_seven_diagram_types() {
        assert_eq!(
            detect_diagram_kind("flowchart LR").unwrap(),
            DiagramKind::Flowchart
        );
        assert_eq!(
            detect_diagram_kind("graph").unwrap(),
            DiagramKind::Flowchart
        );
        assert_eq!(
            detect_diagram_kind("stateDiagram-v2").unwrap(),
            DiagramKind::State
        );
        assert_eq!(
            detect_diagram_kind("sequenceDiagram").unwrap(),
            DiagramKind::Sequence
        );
        assert_eq!(
            detect_diagram_kind("classDiagram").unwrap(),
            DiagramKind::Class
        );
        assert_eq!(detect_diagram_kind("erDiagram").unwrap(), DiagramKind::Er);
        assert_eq!(
            detect_diagram_kind("xychart-beta horizontal").unwrap(),
            DiagramKind::XYChart
        );
        assert_eq!(
            detect_diagram_kind("pie showData").unwrap(),
            DiagramKind::Pie
        );
        assert!(detect_diagram_kind("graphics TD").is_err());
        assert!(detect_diagram_kind("piece of cake").is_err());
    }

    #[test]
    fn handles_utf8_bom_frontmatter_and_inline_init_before_header() {
        let with_bom = "\u{FEFF}%%{init: {'theme': 'base'}}%% graph LR; A --> B";
        let (diag, warnings) = parse_diagram(with_bom).unwrap();
        assert_eq!(diag.diagram_type(), DiagramType::Flowchart);
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].code, "INIT_DIRECTIVE_IGNORED");

        let with_fm = "---\ntitle: Ignored\n---\n%% comment\npie\n    \"A\" : 10\n";
        let (diag2, warnings2) = parse_diagram(with_fm).unwrap();
        assert_eq!(diag2.diagram_type(), DiagramType::Pie);
        assert_eq!(warnings2.len(), 1);
        assert_eq!(warnings2[0].code, "FRONTMATTER_IGNORED");
    }
}
