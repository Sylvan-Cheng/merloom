use std::collections::{BTreeMap, HashSet};

use crate::error::{Diagnostic, MermaidError, Result};
use crate::parser::{
    AccBlockFilter, SourceLine, clean_label, parse_direction, parse_quoted_prefix,
    strip_keyword_ci, unquote,
};
use crate::text_metrics::is_ident_char;
use crate::types::{Direction, EdgeStyle, MermaidEdge, MermaidGraph, MermaidSubgraph, NodeShape};

pub(crate) fn parse_flowchart_lines(
    lines: &[SourceLine],
    warnings: &mut Vec<Diagnostic>,
) -> Result<MermaidGraph> {
    let header = lines.first().ok_or(MermaidError::EmptyInput)?;
    let direction = parse_flowchart_header(header)?;

    let mut graph = MermaidGraph {
        direction,
        ..MermaidGraph::default()
    };

    let mut subgraph_stack: Vec<MermaidSubgraph> = Vec::new();
    let mut assigned_to_subgraph: HashSet<String> = HashSet::new();
    let mut subgraph_counter = 0usize;
    let mut acc_filter = AccBlockFilter::default();

    for src in &lines[1..] {
        let line = src.text.as_str();
        let line_no = src.line_number;

        if acc_filter.consume(line, Some((line_no, warnings))) {
            continue;
        }

        if strip_keyword_ci(line, "click").is_some() {
            warnings.push(
                Diagnostic::warning(
                    "CLICK_DIRECTIVE_IGNORED",
                    "Interactive `click` directive was ignored",
                )
                .at_line(line_no),
            );
            continue;
        }

        if handle_shared_style_directive(line, &mut graph) {
            continue;
        }

        // Direction override inside a subgraph (or top-level if specified)
        if let Some(rest) = strip_keyword_ci(line, "direction") {
            let Some(dir) = parse_direction(rest) else {
                return Err(MermaidError::parse_with_snippet(
                    line_no,
                    format!("Invalid direction '{rest}'"),
                    line,
                ));
            };
            if let Some(current) = subgraph_stack.last_mut() {
                current.direction = Some(dir);
            } else {
                graph.direction = dir;
            }
            continue;
        }

        // Subgraph start
        if let Some(rest) = strip_keyword_ci(line, "subgraph") {
            subgraph_counter += 1;
            let (id, label) = parse_subgraph_header(rest, subgraph_counter);
            subgraph_stack.push(MermaidSubgraph {
                id,
                label,
                node_ids: Vec::new(),
                children: Vec::new(),
                direction: None,
            });
            continue;
        }

        // Subgraph end
        if line.eq_ignore_ascii_case("end") {
            if let Some(completed) = subgraph_stack.pop() {
                if let Some(parent) = subgraph_stack.last_mut() {
                    parent.children.push(completed);
                } else {
                    graph.subgraphs.push(completed);
                }
            } else {
                warnings.push(
                    Diagnostic::warning(
                        "UNMATCHED_END",
                        "Encountered `end` without an open `subgraph`",
                    )
                    .at_line(line_no),
                );
            }
            continue;
        }

        // Edge and node statements
        parse_edge_line(
            line,
            &mut graph,
            &mut subgraph_stack,
            &mut assigned_to_subgraph,
        );
    }

    // Gracefully close any unclosed subgraphs instead of discarding them.
    while let Some(completed) = subgraph_stack.pop() {
        warnings.push(Diagnostic::warning(
            "UNCLOSED_SUBGRAPH",
            format!("Subgraph '{}' was not closed with `end`", completed.id),
        ));
        if let Some(parent) = subgraph_stack.last_mut() {
            parent.children.push(completed);
        } else {
            graph.subgraphs.push(completed);
        }
    }

    Ok(graph)
}

pub(crate) fn parse_state_diagram_lines(
    lines: &[SourceLine],
    warnings: &mut Vec<Diagnostic>,
) -> Result<MermaidGraph> {
    let header = lines.first().ok_or(MermaidError::EmptyInput)?;
    let lower_header = header.text.to_ascii_lowercase();
    if lower_header != "statediagram" && lower_header != "statediagram-v2" {
        return Err(MermaidError::parse_with_snippet(
            header.line_number,
            format!("Invalid state diagram header '{}'", header.text),
            &header.text,
        ));
    }

    let mut graph = MermaidGraph {
        direction: Direction::TD,
        is_state_diagram: true,
        ..MermaidGraph::default()
    };

    let mut composite_stack: Vec<MermaidSubgraph> = Vec::new();
    let mut composite_state_ids: HashSet<String> = HashSet::new();
    let mut start_count = 0usize;
    let mut end_count = 0usize;
    let mut in_note_block = false;
    let mut acc_filter = AccBlockFilter::default();

    for src in &lines[1..] {
        let line = src.text.as_str();
        let line_no = src.line_number;

        if in_note_block {
            if line.eq_ignore_ascii_case("end note") {
                in_note_block = false;
            }
            continue;
        }

        if acc_filter.consume(line, Some((line_no, warnings))) {
            continue;
        }

        // Concurrency separator inside composite state
        if line == "--" {
            continue;
        }

        // `note left of X : text` / `note right of X : text` or multi-line `note ... end note`
        if let Some(rest) = strip_keyword_ci(line, "note") {
            let is_single_line = rest.contains(':');
            if !is_single_line {
                in_note_block = true;
            }
            warnings.push(
                Diagnostic::warning(
                    "STATE_NOTE_IGNORED",
                    "State diagram `note` block was parsed and skipped by graph layout",
                )
                .at_line(line_no),
            );
            continue;
        }

        if handle_shared_style_directive(line, &mut graph) {
            continue;
        }

        // Direction override
        if let Some(rest) = strip_keyword_ci(line, "direction") {
            let Some(dir) = parse_direction(rest) else {
                return Err(MermaidError::parse_with_snippet(
                    line_no,
                    format!("Invalid state diagram direction '{rest}'"),
                    line,
                ));
            };
            if let Some(current) = composite_stack.last_mut() {
                current.direction = Some(dir);
            } else {
                graph.direction = dir;
            }
            continue;
        }

        // Composite state end
        if line == "}" {
            if let Some(completed) = composite_stack.pop() {
                if let Some(parent) = composite_stack.last_mut() {
                    parent.children.push(completed);
                } else {
                    graph.subgraphs.push(completed);
                }
            } else {
                warnings.push(
                    Diagnostic::warning(
                        "UNMATCHED_BRACE",
                        "Encountered `}` without an open composite state",
                    )
                    .at_line(line_no),
                );
            }
            continue;
        }

        // `state ...` declarations (composite state block or alias or standalone)
        if let Some(rest) = strip_keyword_ci(line, "state") {
            if let Some((id, label, self_closed)) = parse_state_composite_header(rest) {
                promote_to_composite_state(&mut graph, &id);
                composite_state_ids.insert(id.clone());
                let sg = MermaidSubgraph {
                    id,
                    label: clean_label(&label),
                    node_ids: Vec::new(),
                    children: Vec::new(),
                    direction: None,
                };
                if self_closed {
                    if let Some(parent) = composite_stack.last_mut() {
                        parent.children.push(sg);
                    } else {
                        graph.subgraphs.push(sg);
                    }
                } else {
                    composite_stack.push(sg);
                }
                continue;
            }

            if let Some((id, label, class_opt)) = parse_state_alias(rest) {
                graph.ensure_node(&id, Some(clean_label(&label)), Some(NodeShape::Rounded));
                track_in_subgraph(&mut composite_stack, &id);
                if let Some(cls) = class_opt {
                    assign_class(&mut graph, &id, &cls);
                }
                continue;
            }

            // Standalone `state id` or `state id:::cls`
            let (id_part, class_opt) = split_inline_class(rest.trim());
            if !id_part.is_empty() && !id_part.contains(char::is_whitespace) {
                graph.ensure_node(id_part, None, Some(NodeShape::Rounded));
                track_in_subgraph(&mut composite_stack, id_part);
                if let Some(cls) = class_opt {
                    assign_class(&mut graph, id_part, cls);
                }
                continue;
            }
        }

        // Transition: `s1 --> s2` or `s1 --> s2 : label` (also `[*] --> s1`, `s1 --> [*]`)
        if let Some((raw_src, raw_dst, raw_label)) = parse_state_transition(line) {
            let (src_token, src_cls) = split_inline_class(raw_src);
            let (dst_token, dst_cls) = split_inline_class(raw_dst);

            let source_id = if src_token == "[*]" {
                start_count += 1;
                let id = if start_count == 1 {
                    "_start".to_string()
                } else {
                    format!("_start_{start_count}")
                };
                graph.ensure_node(&id, Some(String::new()), Some(NodeShape::StateStart));
                track_in_subgraph(&mut composite_stack, &id);
                id
            } else {
                let id = src_token.to_string();
                if !composite_state_ids.contains(&id) {
                    ensure_state_node(&mut graph, &mut composite_stack, &id);
                }
                if let Some(cls) = src_cls {
                    assign_class(&mut graph, &id, cls);
                }
                id
            };

            let target_id = if dst_token == "[*]" {
                end_count += 1;
                let id = if end_count == 1 {
                    "_end".to_string()
                } else {
                    format!("_end_{end_count}")
                };
                graph.ensure_node(&id, Some(String::new()), Some(NodeShape::StateEnd));
                track_in_subgraph(&mut composite_stack, &id);
                id
            } else {
                let id = dst_token.to_string();
                if !composite_state_ids.contains(&id) {
                    ensure_state_node(&mut graph, &mut composite_stack, &id);
                }
                if let Some(cls) = dst_cls {
                    assign_class(&mut graph, &id, cls);
                }
                id
            };

            let edge_label = raw_label
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(clean_label);

            graph.edges.push(MermaidEdge {
                source: source_id,
                target: target_id,
                label: edge_label,
                style: EdgeStyle::Solid,
                has_arrow_start: false,
                has_arrow_end: true,
            });
            continue;
        }

        // State description: `s1 : Description`
        if let Some((left, right)) = line.split_once(':') {
            let id = left.trim();
            let desc = right.trim();
            if !id.is_empty() && !id.contains(char::is_whitespace) && !desc.is_empty() {
                let (clean_id, cls_opt) = split_inline_class(id);
                if !clean_id.is_empty() {
                    graph.ensure_node(clean_id, Some(clean_label(desc)), Some(NodeShape::Rounded));
                    track_in_subgraph(&mut composite_stack, clean_id);
                    if let Some(cls) = cls_opt {
                        assign_class(&mut graph, clean_id, cls);
                    }
                    continue;
                }
            }
        }

        // Bare state reference (possibly with `:::class`)
        let (bare_id, cls_opt) = split_inline_class(line);
        if !bare_id.is_empty()
            && !bare_id.contains(char::is_whitespace)
            && bare_id.chars().all(is_ident_char)
        {
            if !composite_state_ids.contains(bare_id) {
                ensure_state_node(&mut graph, &mut composite_stack, bare_id);
            }
            if let Some(cls) = cls_opt {
                assign_class(&mut graph, bare_id, cls);
            }
        }
    }

    while let Some(completed) = composite_stack.pop() {
        warnings.push(Diagnostic::warning(
            "UNCLOSED_COMPOSITE_STATE",
            format!(
                "Composite state '{}' was not closed with `}}`",
                completed.id
            ),
        ));
        if let Some(parent) = composite_stack.last_mut() {
            parent.children.push(completed);
        } else {
            graph.subgraphs.push(completed);
        }
    }

    Ok(graph)
}

// ============================================================================
// Header & Directive Helpers
// ============================================================================

fn parse_flowchart_header(header: &SourceLine) -> Result<Direction> {
    let mut parts = header.text.split_whitespace();
    let kw = parts.next().unwrap_or("").to_ascii_lowercase();
    if !matches!(
        kw.as_str(),
        "graph" | "flowchart" | "flowchart-v2" | "flowchart-elk"
    ) {
        return Err(MermaidError::parse_with_snippet(
            header.line_number,
            format!(
                "Expected `graph` or `flowchart` header, found '{}'",
                header.text
            ),
            &header.text,
        ));
    }

    let Some(dir_token) = parts.next() else {
        return Ok(Direction::TD);
    };

    if parts.next().is_some() {
        return Err(MermaidError::parse_with_snippet(
            header.line_number,
            format!(
                "Unexpected extra tokens in flowchart header '{}'",
                header.text
            ),
            &header.text,
        ));
    }

    parse_direction(dir_token).ok_or_else(|| {
        MermaidError::parse_with_snippet(
            header.line_number,
            format!("Invalid flowchart direction '{dir_token}'; expected TD, TB, LR, BT, or RL"),
            &header.text,
        )
    })
}

fn handle_shared_style_directive(line: &str, graph: &mut MermaidGraph) -> bool {
    // `classDef name prop:val,prop2:val2`
    if let Some(rest) = strip_keyword_ci(line, "classDef") {
        if let Some((names_part, props_part)) = split_targets_and_props(rest) {
            let props = parse_style_props(props_part);
            if !props.is_empty() {
                for name in names_part
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let entry = graph.class_defs.entry(name.to_string()).or_default();
                    for (k, v) in &props {
                        entry.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        return true;
    }

    // `class A,B,C className`
    if let Some(rest) = strip_keyword_ci(line, "class") {
        if let Some((nodes_part, class_name)) = rest.rsplit_once(char::is_whitespace) {
            let class_name = class_name.trim();
            if !class_name.is_empty() {
                for node_id in nodes_part
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    assign_class(graph, node_id, class_name);
                }
            }
        }
        return true;
    }

    // `style A,B fill:#f00,stroke:#333`
    if let Some(rest) = strip_keyword_ci(line, "style") {
        if let Some((nodes_part, props_part)) = split_targets_and_props(rest) {
            let props = parse_style_props(props_part);
            if !props.is_empty() {
                for node_id in nodes_part
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let entry = graph.node_styles.entry(node_id.to_string()).or_default();
                    for (k, v) in &props {
                        entry.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        return true;
    }

    // `linkStyle 0,1 stroke:#f00` or `linkStyle default stroke:#333`
    if let Some(rest) = strip_keyword_ci(line, "linkStyle") {
        if let Some((targets_part, props_part)) = split_targets_and_props(rest) {
            let props = parse_style_props(props_part);
            if !props.is_empty() {
                for target in targets_part
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let key = if target.eq_ignore_ascii_case("default") {
                        "default".to_string()
                    } else if let Ok(idx) = target.parse::<usize>() {
                        idx.to_string()
                    } else {
                        continue;
                    };
                    let entry = graph.link_styles.entry(key).or_default();
                    for (k, v) in &props {
                        entry.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        return true;
    }

    false
}

/// Split `<comma-separated targets> <css props>` while supporting spaces after commas in targets.
fn split_targets_and_props(rest: &str) -> Option<(&str, &str)> {
    let trimmed = rest.trim();
    let mut i = 0usize;
    let bytes = trimmed.as_bytes();

    while i < bytes.len() {
        // Consume one non-whitespace token.
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let target_end = i;
        // Skip whitespace after the token.
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        // Continue consuming targets if previous token ended with `,` or next starts with `,`.
        if trimmed[..target_end].ends_with(',') || trimmed[i..].starts_with(',') {
            continue;
        }
        return Some((trimmed[..target_end].trim(), trimmed[i..].trim()));
    }
    None
}

/// Parse CSS-like `prop:val,prop2:val2` strings while respecting nested parentheses (`var(...)`, `rgba(...)`)
/// and quoted values.
pub(crate) fn parse_style_props(props_str: &str) -> BTreeMap<String, String> {
    let cleaned = props_str.trim().trim_end_matches(';').trim();
    let mut props = BTreeMap::new();

    for pair in split_css_pairs(cleaned) {
        let pair = pair.trim().trim_end_matches(';').trim();
        if let Some((raw_k, raw_v)) = pair.split_once(':') {
            let key = raw_k.trim();
            let val = raw_v.trim().trim_end_matches(';').trim();
            if !key.is_empty() && !val.is_empty() {
                props.insert(key.to_string(), val.to_string());
            }
        }
    }
    props
}

fn split_css_pairs(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut paren_depth = 0usize;
    let mut quote: Option<char> = None;

    for (idx, ch) in s.char_indices() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '(' => paren_depth += 1,
            ')' => paren_depth = paren_depth.saturating_sub(1),
            ',' if paren_depth == 0 => {
                parts.push(&s[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
}

fn assign_class(graph: &mut MermaidGraph, node_id: &str, class_name: &str) {
    match graph.class_assignments.get_mut(node_id) {
        Some(existing) => {
            for cls in class_name
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if !existing.split(',').any(|e| e.trim() == cls) {
                    if !existing.is_empty() {
                        existing.push(',');
                    }
                    existing.push_str(cls);
                }
            }
        }
        None => {
            graph
                .class_assignments
                .insert(node_id.to_string(), class_name.to_string());
        }
    }
}

fn parse_subgraph_header(rest: &str, counter: usize) -> (String, String) {
    let trimmed = rest.trim();
    if trimmed.is_empty() {
        let id = format!("subgraph_{counter}");
        return (id.clone(), id);
    }

    // Check `subgraph id [Title]` or `subgraph id["Title"]`
    if !trimmed.starts_with('"')
        && let Some((id, after_id)) = scan_subgraph_id(trimmed)
    {
        let after_ws = after_id.trim_start();
        if after_ws.starts_with('[') && after_ws.ends_with(']') && after_ws.len() >= 2 {
            let inner = &after_ws[1..after_ws.len() - 1];
            let label = clean_label(&unquote(inner));
            return (id.to_string(), label);
        }
    }

    // `subgraph "Title"` or `subgraph Title`
    let label = clean_label(&unquote(trimmed));
    let slug = slugify_subgraph_id(&label, counter);
    (slug, label)
}

fn scan_subgraph_id(s: &str) -> Option<(&str, &str)> {
    let mut end = 0usize;
    for (idx, ch) in s.char_indices() {
        if is_ident_char(ch) {
            end = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    if end == 0 {
        None
    } else {
        Some((&s[..end], &s[end..]))
    }
}

fn slugify_subgraph_id(label: &str, counter: usize) -> String {
    let mut out = String::with_capacity(label.len());
    let mut last_was_sep = false;
    for ch in label.chars() {
        if ch.is_whitespace() {
            if !out.is_empty() && !last_was_sep {
                out.push('_');
                last_was_sep = true;
            }
        } else if is_ident_char(ch) {
            out.push(ch);
            last_was_sep = false;
        }
    }
    let trimmed = out.trim_end_matches('_');
    if trimmed.is_empty() {
        format!("subgraph_{counter}")
    } else {
        trimmed.to_string()
    }
}

// ============================================================================
// Flowchart Edge & Node Scanner
// ============================================================================

struct ParsedArrow<'a> {
    style: EdgeStyle,
    has_arrow_start: bool,
    has_arrow_end: bool,
    label: Option<String>,
    rest: &'a str,
}

fn parse_edge_line(
    line: &str,
    graph: &mut MermaidGraph,
    subgraph_stack: &mut [MermaidSubgraph],
    assigned_to_subgraph: &mut HashSet<String>,
) {
    let remaining_init = line.trim();
    if remaining_init.is_empty() {
        return;
    }

    let Some((first_ids, mut remaining)) =
        consume_node_group(remaining_init, graph, subgraph_stack, assigned_to_subgraph)
    else {
        return;
    };

    remaining = remaining.trim_start();

    // If this line is a standalone bare node declaration inside a subgraph (no arrow follows),
    // ensure existing top-level nodes explicitly listed in a subgraph join that subgraph.
    if remaining.is_empty() && !subgraph_stack.is_empty() {
        for id in &first_ids {
            if !assigned_to_subgraph.contains(id) {
                track_in_subgraph(subgraph_stack, id);
                assigned_to_subgraph.insert(id.clone());
            }
        }
        return;
    }

    let mut prev_ids = first_ids;

    while !remaining.is_empty() {
        let Some(arrow) = consume_arrow(remaining) else {
            break;
        };
        remaining = arrow.rest.trim_start();

        let Some((next_ids, after_next)) =
            consume_node_group(remaining, graph, subgraph_stack, assigned_to_subgraph)
        else {
            break;
        };
        remaining = after_next.trim_start();

        for src in &prev_ids {
            for dst in &next_ids {
                graph.edges.push(MermaidEdge {
                    source: src.clone(),
                    target: dst.clone(),
                    label: arrow.label.clone(),
                    style: arrow.style,
                    has_arrow_start: arrow.has_arrow_start,
                    has_arrow_end: arrow.has_arrow_end,
                });
            }
        }

        prev_ids = next_ids;
    }
}

fn consume_node_group<'a>(
    text: &'a str,
    graph: &mut MermaidGraph,
    subgraph_stack: &mut [MermaidSubgraph],
    assigned_to_subgraph: &mut HashSet<String>,
) -> Option<(Vec<String>, &'a str)> {
    let (first_id, mut remaining) =
        consume_node(text, graph, subgraph_stack, assigned_to_subgraph)?;
    let mut ids = vec![first_id];

    loop {
        let trimmed = remaining.trim_start();
        let Some(after_amp) = trimmed.strip_prefix('&') else {
            remaining = trimmed;
            break;
        };
        let after_amp = after_amp.trim_start();
        let Some((next_id, next_rem)) =
            consume_node(after_amp, graph, subgraph_stack, assigned_to_subgraph)
        else {
            remaining = trimmed;
            break;
        };
        ids.push(next_id);
        remaining = next_rem;
    }

    Some((ids, remaining))
}

fn consume_node<'a>(
    text: &'a str,
    graph: &mut MermaidGraph,
    subgraph_stack: &mut [MermaidSubgraph],
    assigned_to_subgraph: &mut HashSet<String>,
) -> Option<(String, &'a str)> {
    let text = text.trim_start();
    let (id, after_id) = scan_node_id(text)?;
    let mut remaining = after_id;

    let mut had_explicit_shape = false;
    if let Some((label, shape, after_shape)) = parse_node_shape(after_id) {
        had_explicit_shape = true;
        graph.ensure_node(id, Some(label), Some(shape));
        remaining = after_shape;
    } else if !graph.nodes.contains_key(id) {
        graph.ensure_node(id, None, None);
        if !subgraph_stack.is_empty() && !assigned_to_subgraph.contains(id) {
            track_in_subgraph(subgraph_stack, id);
            assigned_to_subgraph.insert(id.to_string());
        }
    }

    if had_explicit_shape && !subgraph_stack.is_empty() && !assigned_to_subgraph.contains(id) {
        track_in_subgraph(subgraph_stack, id);
        assigned_to_subgraph.insert(id.to_string());
    }

    // Optional `:::className` inline class shorthand
    if let Some(after_colons) = remaining.strip_prefix(":::") {
        let class_end = after_colons
            .char_indices()
            .take_while(|&(_, c)| is_ident_char(c) || c == ',')
            .map(|(i, c)| i + c.len_utf8())
            .last()
            .unwrap_or(0);
        if class_end > 0 {
            let class_name = after_colons[..class_end].trim_end_matches(',');
            if !class_name.is_empty() {
                assign_class(graph, id, class_name);
                remaining = &after_colons[class_name.len()..];
            }
        }
    }

    Some((id.to_string(), remaining))
}

/// Scan a flowchart node identifier at the start of `s`, stopping before any arrow operator
/// such as `-->`, `---`, `-.->`, `-.-`, `-- text -->`, etc.
fn scan_node_id(s: &str) -> Option<(&str, &str)> {
    let first = s.chars().next()?;
    if !(first.is_alphabetic() || first.is_numeric() || first == '_') {
        return None;
    }

    let start = first.len_utf8();
    let mut end = start;
    for (rel_idx, ch) in s[start..].char_indices() {
        let abs_idx = start + rel_idx;
        if ch == '-' {
            let tail = &s[abs_idx..];
            // Stop if `-` initiates an arrow (`--`, `-.`, `->`, or trailing `-` before space/EOL).
            if tail.starts_with("--")
                || tail.starts_with("-.")
                || tail.starts_with("->")
                || tail.len() == 1
                || tail[1..].starts_with(char::is_whitespace)
            {
                break;
            }
            end = abs_idx + 1;
            continue;
        }
        if is_ident_char(ch) {
            end = abs_idx + ch.len_utf8();
        } else {
            break;
        }
    }

    Some((&s[..end], &s[end..]))
}

/// All 12 flowchart node shapes in longest-delimiter-first order.
const SHAPE_DELIMITERS: &[(&str, &str, NodeShape)] = &[
    ("(((", ")))", NodeShape::Doublecircle),
    ("([", "])", NodeShape::Stadium),
    ("((", "))", NodeShape::Circle),
    ("[[", "]]", NodeShape::Subroutine),
    ("[(", ")]", NodeShape::Cylinder),
    ("{{", "}}", NodeShape::Hexagon),
    ("[/", "\\]", NodeShape::Trapezoid),
    ("[\\", "/]", NodeShape::TrapezoidAlt),
    (">", "]", NodeShape::Asymmetric),
    ("[", "]", NodeShape::Rectangle),
    ("(", ")", NodeShape::Rounded),
    ("{", "}", NodeShape::Diamond),
];

fn parse_node_shape(s: &str) -> Option<(String, NodeShape, &str)> {
    for &(open, close, shape) in SHAPE_DELIMITERS {
        let Some(after_open) = s.strip_prefix(open) else {
            continue;
        };

        // 1. Try double-quoted label first: `A["foo (bar)"]`, `A(["a<br/>b"])`
        if after_open.starts_with('"')
            && let Some((quoted, after_quote)) = parse_quoted_prefix(after_open)
            && let Some(rest) = after_quote.strip_prefix(close)
        {
            return Some((clean_label(&quoted), shape, rest));
        }

        // 2. For single-char symmetric brackets, track nested pairs so `A(foo (bar))` works.
        if open.len() == 1 && close.len() == 1 && open != ">" {
            let open_ch = open.chars().next().unwrap();
            let close_ch = close.chars().next().unwrap();
            if let Some((inner, rest)) = scan_balanced_delimiter(after_open, open_ch, close_ch) {
                return Some((clean_label(inner.trim()), shape, rest));
            }
            continue;
        }

        // 3. Multi-char (or asymmetric `>...]`) delimiters: scan to first `close` outside quotes.
        if let Some((inner, rest)) = scan_until_delimiter(after_open, close)
            && !inner.is_empty()
        {
            return Some((clean_label(&unquote(inner.trim())), shape, rest));
        }
    }
    None
}

fn scan_balanced_delimiter(s: &str, open_ch: char, close_ch: char) -> Option<(&str, &str)> {
    let mut depth = 1usize;
    let mut in_quote = false;
    let mut prev_escape = false;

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
        if ch == '"' {
            in_quote = true;
        } else if ch == open_ch {
            depth += 1;
        } else if ch == close_ch {
            depth -= 1;
            if depth == 0 {
                return Some((&s[..idx], &s[idx + close_ch.len_utf8()..]));
            }
        }
    }
    None
}

fn scan_until_delimiter<'a>(s: &'a str, close: &str) -> Option<(&'a str, &'a str)> {
    let mut i = 0usize;
    let mut in_quote = false;
    let mut prev_escape = false;

    while i < s.len() {
        let rest = &s[i..];
        if in_quote {
            let ch = rest.chars().next().unwrap();
            if prev_escape {
                prev_escape = false;
            } else if ch == '\\' {
                prev_escape = true;
            } else if ch == '"' {
                in_quote = false;
            }
            i += ch.len_utf8();
            continue;
        }

        if let Some(after_close) = rest.strip_prefix(close) {
            return Some((&s[..i], after_close));
        }

        let ch = rest.chars().next().unwrap();
        if ch == '"' {
            in_quote = true;
        }
        i += ch.len_utf8();
    }
    None
}

fn consume_arrow(s: &str) -> Option<ParsedArrow<'_>> {
    let s = s.trim_start();
    let (has_arrow_start, body) = match s.strip_prefix('<') {
        Some(b) => (true, b),
        None => (false, s),
    };

    // (A) Standard arrow operators (with optional |label| suffix)
    if let Some((style, has_arrow_end, after_op)) = consume_standard_arrow_op(body) {
        let (label, rest) = consume_pipe_label(after_op);
        return Some(ParsedArrow {
            style,
            has_arrow_start,
            has_arrow_end,
            label,
            rest,
        });
    }

    // (B) Inline text label arrows: `-- Yes -->`, `-- text ---`, `-. text .->`, `== text ==>`
    consume_inline_text_arrow(body, has_arrow_start)
}

fn consume_standard_arrow_op(body: &str) -> Option<(EdgeStyle, bool, &str)> {
    // Dotted standard: `-.->`, `-..->`, `-.-->`, `-.-`, `-..-`
    if body.starts_with("-.") {
        let mut idx = 1usize; // after leading '-'
        let mut saw_dot = false;
        let mut saw_dash_after_dot = false;
        let bytes = body.as_bytes();
        while idx < bytes.len() {
            match bytes[idx] {
                b'.' => {
                    saw_dot = true;
                    idx += 1;
                }
                b'-' if saw_dot => {
                    saw_dash_after_dot = true;
                    idx += 1;
                }
                _ => break,
            }
        }
        if saw_dot && saw_dash_after_dot {
            let after = &body[idx..];
            if let Some(rest) = after.strip_prefix('>') {
                return Some((EdgeStyle::Dotted, true, rest));
            }
            return Some((EdgeStyle::Dotted, false, after));
        }
    }

    // Solid standard: `-->`, `--->`, `---->`, `---`, `----`
    if body.starts_with("--") {
        let dashes = body.bytes().take_while(|&b| b == b'-').count();
        let after = &body[dashes..];
        if let Some(rest) = after.strip_prefix('>') {
            return Some((EdgeStyle::Solid, true, rest));
        }
        if dashes >= 3 {
            return Some((EdgeStyle::Solid, false, after));
        }
    }

    // Thick standard: `==>`, `===>`, `====>`, `===`, `====`
    if body.starts_with("==") {
        let eqs = body.bytes().take_while(|&b| b == b'=').count();
        let after = &body[eqs..];
        if let Some(rest) = after.strip_prefix('>') {
            return Some((EdgeStyle::Thick, true, rest));
        }
        if eqs >= 3 {
            return Some((EdgeStyle::Thick, false, after));
        }
    }

    None
}

fn consume_pipe_label(after_op: &str) -> (Option<String>, &str) {
    let trimmed = after_op.trim_start();
    let Some(after_pipe) = trimmed.strip_prefix('|') else {
        return (None, after_op);
    };

    // Support quoted pipe labels `-->|"a | b"|`
    if after_pipe.starts_with('"')
        && let Some((quoted, after_quote)) = parse_quoted_prefix(after_pipe)
        && let Some(rest) = after_quote.strip_prefix('|')
    {
        let cleaned = clean_label(quoted.trim());
        return (
            if cleaned.is_empty() {
                None
            } else {
                Some(cleaned)
            },
            rest,
        );
    }

    if let Some(end_pipe) = after_pipe.find('|') {
        let raw = after_pipe[..end_pipe].trim();
        let cleaned = clean_label(&unquote(raw));
        let rest = &after_pipe[end_pipe + 1..];
        (
            if cleaned.is_empty() {
                None
            } else {
                Some(cleaned)
            },
            rest,
        )
    } else {
        (None, after_op)
    }
}

fn consume_inline_text_arrow(body: &str, has_arrow_start: bool) -> Option<ParsedArrow<'_>> {
    // Solid inline text: `-- text -->` or `-- text ---`
    if let Some(after_open) = body.strip_prefix("--")
        && after_open.starts_with(char::is_whitespace)
        && let Some((raw_label, has_end, rest)) = find_inline_label_close(after_open, b'-')
    {
        let label = format_inline_label(raw_label);
        return Some(ParsedArrow {
            style: EdgeStyle::Solid,
            has_arrow_start,
            has_arrow_end: has_end,
            label,
            rest,
        });
    }

    // Dotted inline text: `-. text .->` or `-. text -.-` or `-. text .-`
    if let Some(after_open) = body.strip_prefix("-.")
        && let Some((raw_label, has_end, rest)) = find_dotted_inline_close(after_open)
    {
        let label = format_inline_label(raw_label);
        return Some(ParsedArrow {
            style: EdgeStyle::Dotted,
            has_arrow_start,
            has_arrow_end: has_end,
            label,
            rest,
        });
    }

    // Thick inline text: `== text ==>` or `== text ===`
    if let Some(after_open) = body.strip_prefix("==")
        && after_open.starts_with(char::is_whitespace)
        && let Some((raw_label, has_end, rest)) = find_inline_label_close(after_open, b'=')
    {
        let label = format_inline_label(raw_label);
        return Some(ParsedArrow {
            style: EdgeStyle::Thick,
            has_arrow_start,
            has_arrow_end: has_end,
            label,
            rest,
        });
    }

    None
}

fn format_inline_label(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        let cleaned = clean_label(&unquote(trimmed));
        if cleaned.is_empty() {
            None
        } else {
            Some(cleaned)
        }
    }
}

fn find_inline_label_close(s: &str, delim: u8) -> Option<(&str, bool, &str)> {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            let label_end = i;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i + 1 < bytes.len() && bytes[i] == delim && bytes[i + 1] == delim {
                let count = bytes[i..].iter().take_while(|&&b| b == delim).count();
                let after = &s[i + count..];
                if let Some(rest) = after.strip_prefix('>') {
                    if !s[..label_end].trim().is_empty() {
                        return Some((&s[..label_end], true, rest));
                    }
                } else if count >= 3 && !s[..label_end].trim().is_empty() {
                    return Some((&s[..label_end], false, after));
                }
            }
        } else {
            i += 1;
        }
    }
    None
}

fn find_dotted_inline_close(s: &str) -> Option<(&str, bool, &str)> {
    let bytes = s.as_bytes();
    for (i, _) in s.char_indices() {
        let tail = &s[i..];
        let prev_is_ws = i > 0 && bytes[i - 1].is_ascii_whitespace();

        // `.->`, `..->`, `.-->`
        if tail.starts_with('.') {
            let dots = tail.bytes().take_while(|&b| b == b'.').count();
            let after_dots = &tail[dots..];
            let dashes = after_dots.bytes().take_while(|&b| b == b'-').count();
            if dashes >= 1 {
                let after_dashes = &after_dots[dashes..];
                if let Some(rest) = after_dashes.strip_prefix('>') {
                    if !s[..i].trim().is_empty() {
                        return Some((&s[..i], true, rest));
                    }
                } else if (prev_is_ws
                    || after_dashes.is_empty()
                    || after_dashes.starts_with(char::is_whitespace))
                    && !s[..i].trim().is_empty()
                {
                    return Some((&s[..i], false, after_dashes));
                }
            }
        }

        // `-.-` or `-.->` preceded by whitespace
        if prev_is_ws
            && tail.starts_with("-.")
            && let Some((EdgeStyle::Dotted, has_end, rest)) = consume_standard_arrow_op(tail)
            && !s[..i].trim().is_empty()
        {
            return Some((&s[..i], has_end, rest));
        }
    }
    None
}

fn track_in_subgraph(subgraph_stack: &mut [MermaidSubgraph], node_id: &str) {
    if let Some(current) = subgraph_stack.last_mut()
        && !current.node_ids.iter().any(|existing| existing == node_id)
    {
        current.node_ids.push(node_id.to_string());
    }
}

// ============================================================================
// State Diagram Helpers
// ============================================================================

fn promote_to_composite_state(graph: &mut MermaidGraph, id: &str) {
    graph.nodes.remove(id);
    graph.node_order.retain(|existing| existing != id);
}

fn ensure_state_node(graph: &mut MermaidGraph, composite_stack: &mut [MermaidSubgraph], id: &str) {
    if !graph.nodes.contains_key(id) {
        graph.ensure_node(id, Some(id.to_string()), Some(NodeShape::Rounded));
    }
    track_in_subgraph(composite_stack, id);
}

fn split_inline_class(token: &str) -> (&str, Option<&str>) {
    if let Some((left, right)) = token.split_once(":::") {
        let cls = right.trim();
        (left.trim(), if cls.is_empty() { None } else { Some(cls) })
    } else {
        (token.trim(), None)
    }
}

/// Parse `state Composite {`, `state "Display Label" as id {`, or empty `state id { }`.
fn parse_state_composite_header(rest: &str) -> Option<(String, String, bool)> {
    let trimmed = rest.trim();
    let (before_brace, self_closed) = if let Some(inner) = trimmed.strip_suffix('}') {
        let open_pos = inner.rfind('{')?;
        if !inner[open_pos + 1..].trim().is_empty() {
            return None;
        }
        (inner[..open_pos].trim(), true)
    } else {
        let before = trimmed.strip_suffix('{')?;
        (before.trim(), false)
    };

    if before_brace.is_empty() {
        return None;
    }

    if before_brace.starts_with('"')
        && let Some((label, after_quote)) = parse_quoted_prefix(before_brace)
        && let Some(id_rest) = strip_keyword_ci(after_quote.trim_start(), "as")
    {
        let id = id_rest.trim();
        if !id.is_empty() && !id.contains(char::is_whitespace) {
            return Some((id.to_string(), label, self_closed));
        }
    }

    if !before_brace.contains(char::is_whitespace) {
        return Some((
            before_brace.to_string(),
            before_brace.to_string(),
            self_closed,
        ));
    }

    None
}

/// Parse `state "Display Label" as id` (with optional `:::className`).
fn parse_state_alias(rest: &str) -> Option<(String, String, Option<String>)> {
    let trimmed = rest.trim();
    let (label, after_quote) = parse_quoted_prefix(trimmed)?;
    let id_rest = strip_keyword_ci(after_quote.trim_start(), "as")?;
    let (id, cls) = split_inline_class(id_rest.trim());
    if id.is_empty() || id.contains(char::is_whitespace) {
        return None;
    }
    Some((id.to_string(), label, cls.map(str::to_string)))
}

/// Parse `s1 --> s2` or `s1 --> s2 : label` (supporting Unicode IDs, `[*]`, and optional spacing).
fn parse_state_transition(line: &str) -> Option<(&str, &str, Option<&str>)> {
    let arrow_pos = line.find("-->")?;
    let src = line[..arrow_pos].trim();
    let after_arrow = line[arrow_pos + 3..].trim();
    if src.is_empty() || after_arrow.is_empty() || src.contains(char::is_whitespace) {
        return None;
    }

    // Split optional `: label` (taking care not to confuse `:::class` with `: label`).
    let (dst, label) = split_state_target_and_label(after_arrow);
    if dst.is_empty() || dst.contains(char::is_whitespace) {
        return None;
    }

    Some((src, dst, label))
}

fn split_state_target_and_label(after_arrow: &str) -> (&str, Option<&str>) {
    let mut i = 0usize;
    while i < after_arrow.len() {
        let rest = &after_arrow[i..];
        if rest.starts_with(":::") {
            i += 3;
            continue;
        }
        if rest.starts_with(':') {
            return (after_arrow[..i].trim(), Some(after_arrow[i + 1..].trim()));
        }
        let ch = rest.chars().next().unwrap();
        i += ch.len_utf8();
    }
    (after_arrow.trim(), None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_diagram;
    use crate::types::{Diagram, DiagramType};

    fn parse_fc(input: &str) -> MermaidGraph {
        let (diagram, _) = parse_diagram(input).expect("flowchart should parse");
        match diagram {
            Diagram::Flowchart(g) => g,
            other => panic!("expected Flowchart, got {other:?}"),
        }
    }

    #[test]
    fn parses_all_12_flowchart_shapes_and_quoted_labels() {
        let input = r#"
flowchart LR
    n1(((Double))) --> n2((Circle))
    n2 --> n3([Stadium])
    n3 --> n4[[Subroutine]]
    n4 --> n5[(Cylinder)]
    n5 --> n6{{Hexagon}}
    n6 --> n7[/Trapezoid\]
    n7 --> n8[\TrapezoidAlt/]
    n8 --> n9>Asymmetric]
    n9 --> n10["foo (bar)<br/>line &amp; 2"]
    n10 --> n11(Rounded (nested))
    n11 --> n12{Diamond?}
"#;
        let g = parse_fc(input);
        assert_eq!(g.direction, Direction::LR);
        assert_eq!(g.nodes["n1"].shape, NodeShape::Doublecircle);
        assert_eq!(g.nodes["n2"].shape, NodeShape::Circle);
        assert_eq!(g.nodes["n3"].shape, NodeShape::Stadium);
        assert_eq!(g.nodes["n4"].shape, NodeShape::Subroutine);
        assert_eq!(g.nodes["n5"].shape, NodeShape::Cylinder);
        assert_eq!(g.nodes["n6"].shape, NodeShape::Hexagon);
        assert_eq!(g.nodes["n7"].shape, NodeShape::Trapezoid);
        assert_eq!(g.nodes["n8"].shape, NodeShape::TrapezoidAlt);
        assert_eq!(g.nodes["n9"].shape, NodeShape::Asymmetric);
        assert_eq!(g.nodes["n10"].shape, NodeShape::Rectangle);
        assert_eq!(g.nodes["n10"].label, "foo (bar)\nline & 2");
        assert_eq!(g.nodes["n11"].shape, NodeShape::Rounded);
        assert_eq!(g.nodes["n11"].label, "Rounded (nested)");
        assert_eq!(g.nodes["n12"].shape, NodeShape::Diamond);
        assert_eq!(g.edges.len(), 11);
    }

    #[test]
    fn parses_all_arrow_styles_labels_chains_and_parallel_links() {
        let input = r#"
graph TD
    A & B --> C & D
    A -->|Yes| B -.->|Maybe| C ==>|Strong| D
    A --- B -.- C === D
    A <--> B <-.-> C <==> D
    A ----> B ====> C
    A -- Yes --> B -. text .-> C == bold ==> D -- plain --- E
    my-node-->other-node
"#;
        let g = parse_fc(input);
        // 4 + 3 + 3 + 3 + 2 + 4 + 1 = 20 edges
        assert_eq!(g.edges.len(), 20);

        // Parallel A & B --> C & D
        assert_eq!(
            (g.edges[0].source.as_str(), g.edges[0].target.as_str()),
            ("A", "C")
        );
        assert_eq!(
            (g.edges[1].source.as_str(), g.edges[1].target.as_str()),
            ("A", "D")
        );
        assert_eq!(
            (g.edges[2].source.as_str(), g.edges[2].target.as_str()),
            ("B", "C")
        );
        assert_eq!(
            (g.edges[3].source.as_str(), g.edges[3].target.as_str()),
            ("B", "D")
        );

        // Pipe labels
        assert_eq!(g.edges[4].label.as_deref(), Some("Yes"));
        assert_eq!(g.edges[4].style, EdgeStyle::Solid);
        assert_eq!(g.edges[5].label.as_deref(), Some("Maybe"));
        assert_eq!(g.edges[5].style, EdgeStyle::Dotted);
        assert_eq!(g.edges[6].label.as_deref(), Some("Strong"));
        assert_eq!(g.edges[6].style, EdgeStyle::Thick);

        // Undirected lines
        assert!(!g.edges[7].has_arrow_end && g.edges[7].style == EdgeStyle::Solid);
        assert!(!g.edges[8].has_arrow_end && g.edges[8].style == EdgeStyle::Dotted);
        assert!(!g.edges[9].has_arrow_end && g.edges[9].style == EdgeStyle::Thick);

        // Bidirectional
        assert!(g.edges[10].has_arrow_start && g.edges[10].has_arrow_end);
        assert!(g.edges[11].has_arrow_start && g.edges[11].style == EdgeStyle::Dotted);
        assert!(g.edges[12].has_arrow_start && g.edges[12].style == EdgeStyle::Thick);

        // Longer dashes
        assert!(g.edges[13].has_arrow_end && g.edges[13].style == EdgeStyle::Solid);
        assert!(g.edges[14].has_arrow_end && g.edges[14].style == EdgeStyle::Thick);

        // Inline text labels
        assert_eq!(g.edges[15].label.as_deref(), Some("Yes"));
        assert_eq!(g.edges[15].style, EdgeStyle::Solid);
        assert!(g.edges[15].has_arrow_end);
        assert_eq!(g.edges[16].label.as_deref(), Some("text"));
        assert_eq!(g.edges[16].style, EdgeStyle::Dotted);
        assert!(g.edges[16].has_arrow_end);
        assert_eq!(g.edges[17].label.as_deref(), Some("bold"));
        assert_eq!(g.edges[17].style, EdgeStyle::Thick);
        assert!(g.edges[17].has_arrow_end);
        assert_eq!(g.edges[18].label.as_deref(), Some("plain"));
        assert_eq!(g.edges[18].style, EdgeStyle::Solid);
        assert!(!g.edges[18].has_arrow_end);

        // Hyphenated IDs without spaces around arrow
        assert_eq!(g.edges[19].source, "my-node");
        assert_eq!(g.edges[19].target, "other-node");
    }

    #[test]
    fn parses_nested_subgraphs_and_directions_and_styles() {
        let input = r#"
flowchart TD
    subgraph outer [Outer Cluster]
        direction LR
        subgraph inner [Inner Group]
            A[Start]:::ok --> B[Process]
        end
        B --> C[Done]
    end
    classDef ok fill:var(--diagram-success),color:var(--diagram-bg),border:rgba(0, 0, 0, 0.2)
    style B stroke:#333,stroke-width:2px
    linkStyle 0,1 stroke:#f00
    linkStyle default stroke:#999
    click A "https://example.com"
    accTitle: My Flowchart
"#;
        let (diagram, warnings) = parse_diagram(input).unwrap();
        let Diagram::Flowchart(g) = diagram else {
            panic!("expected flowchart");
        };
        assert_eq!(g.subgraphs.len(), 1);
        let outer = &g.subgraphs[0];
        assert_eq!(outer.id, "outer");
        assert_eq!(outer.label, "Outer Cluster");
        assert_eq!(outer.direction, Some(Direction::LR));
        assert_eq!(outer.node_ids, vec!["C"]);
        assert_eq!(outer.children.len(), 1);
        assert_eq!(outer.children[0].id, "inner");
        assert_eq!(outer.children[0].node_ids, vec!["A", "B"]);

        // CSS var() and rgba() with commas preserved intact
        let ok = &g.class_defs["ok"];
        assert_eq!(ok["fill"], "var(--diagram-success)");
        assert_eq!(ok["color"], "var(--diagram-bg)");
        assert_eq!(ok["border"], "rgba(0, 0, 0, 0.2)");
        assert_eq!(g.class_assignments["A"], "ok");

        let b_style = g.resolve_node_style("B").unwrap();
        assert_eq!(b_style["stroke"], "#333");
        assert_eq!(b_style["stroke-width"], "2px");

        let e0 = g.resolve_edge_style(0).unwrap();
        assert_eq!(e0["stroke"], "#f00");
        let e2 = g.resolve_edge_style(2).unwrap();
        assert_eq!(e2["stroke"], "#999");

        // click + accTitle emitted non-fatal warnings
        assert_eq!(warnings.len(), 2);
    }

    #[test]
    fn parses_blog_multilingual_flowcharts_with_semantic_colors() {
        // Real blog sample from hello-world/zh.md
        let zh = r#"
graph TD
    Start[开始编译] --> Check{检查语法}
    Check -->|通过| Build[构建产物]
    Check -->|失败| Err[编译错误]
    Build --> Test{运行测试}
    Test -->|通过| Deploy[部署上线]
    Test -->|失败| Fix[修复代码]
    Err --> Fix
    Fix --> Check

    classDef ok fill:var(--diagram-success),color:var(--diagram-bg)
    classDef err fill:var(--diagram-danger),color:var(--diagram-bg)
    classDef warn fill:var(--diagram-warning),color:var(--diagram-bg)
    classDef info fill:var(--diagram-info),color:var(--diagram-bg)
    class Start,Build,Deploy ok
    class Err err
    class Fix warn
    class Check,Test info
"#;
        let g = parse_fc(zh);
        assert_eq!(g.nodes.len(), 7);
        assert_eq!(g.edges.len(), 8);
        assert_eq!(g.nodes["Start"].label, "开始编译");
        assert_eq!(
            g.resolve_node_style("Deploy").unwrap()["fill"],
            "var(--diagram-success)"
        );
        assert_eq!(
            g.resolve_node_style("Err").unwrap()["fill"],
            "var(--diagram-danger)"
        );

        // Unicode node IDs (CJK, Japanese, Cyrillic)
        let unicode = "graph LR\n    开始 --> 待機中 --> Сервер";
        let ug = parse_fc(unicode);
        assert_eq!(ug.node_order, vec!["开始", "待機中", "Сервер"]);
        assert_eq!(ug.edges.len(), 2);
    }

    #[test]
    fn parses_blog_state_diagrams_zh_ja_ru_and_composite() {
        let zh_state = r#"
stateDiagram-v2
    [*] --> 空闲
    空闲 --> 处理中: 开始
    处理中 --> 完成: 成功
    处理中 --> 失败: 出错
    失败 --> 空闲: 重试
    完成 --> [*]
"#;
        let (diagram, _) = parse_diagram(zh_state).unwrap();
        assert_eq!(diagram.diagram_type(), DiagramType::State);
        let Diagram::Flowchart(g) = diagram else {
            panic!("expected state diagram");
        };
        assert!(g.is_state_diagram);
        assert_eq!(g.nodes["_start"].shape, NodeShape::StateStart);
        assert_eq!(g.nodes["_end"].shape, NodeShape::StateEnd);
        assert_eq!(g.nodes["空闲"].shape, NodeShape::Rounded);
        assert_eq!(g.edges.len(), 6);
        assert_eq!(g.edges[4].source, "失败");
        assert_eq!(g.edges[4].target, "空闲");
        assert_eq!(g.edges[4].label.as_deref(), Some("重试"));

        // Japanese & Russian state diagrams with Unicode identifiers
        let ja_state = "stateDiagram-v2\n    [*] --> 待機中\n    待機中 --> 処理中: 開始\n    処理中 --> エラー: 失敗\n    完了 --> [*]";
        let jg = parse_fc(ja_state);
        assert!(jg.nodes.contains_key("待機中"));
        assert!(jg.nodes.contains_key("エラー"));

        let ru_state = "stateDiagram-v2\n    [*] --> Ожидание\n    Ожидание --> Обработка: старт\n    Готово --> [*]";
        let rg = parse_fc(ru_state);
        assert!(rg.nodes.contains_key("Ожидание"));
        assert!(rg.nodes.contains_key("Обработка"));

        // Composite state + multiple [*] + alias + description + note
        let composite = r#"
stateDiagram-v2
    direction LR
    state "Active Session" as Active {
        direction TD
        [*] --> Running
        Running --> Paused : pause
        Paused --> [*]
    }
    [*] --> Active
    Active --> Idle : timeout
    Idle : Waiting for user<br/>input
    note right of Idle : Graceful note
    note left of Idle
        Multi-line note
    end note
"#;
        let (diag, warnings) = parse_diagram(composite).unwrap();
        let Diagram::Flowchart(cg) = diag else {
            panic!("expected state diagram");
        };
        assert_eq!(cg.direction, Direction::LR);
        assert_eq!(cg.subgraphs.len(), 1);
        assert_eq!(cg.subgraphs[0].id, "Active");
        assert_eq!(cg.subgraphs[0].label, "Active Session");
        assert_eq!(cg.subgraphs[0].direction, Some(Direction::TD));
        assert!(!cg.nodes.contains_key("Active"));
        assert!(cg.nodes.contains_key("_start"));
        assert!(cg.nodes.contains_key("_start_2"));
        assert!(cg.nodes.contains_key("_end"));
        assert_eq!(cg.nodes["Idle"].label, "Waiting for user\ninput");
        assert_eq!(warnings.len(), 2);
    }

    #[test]
    fn reports_accurate_line_number_on_invalid_direction() {
        let input = "%% comment\n\ngraph DIAGONAL\n    A --> B";
        let err = parse_diagram(input).unwrap_err();
        match err {
            MermaidError::Parse { line, .. } => assert_eq!(line, 3),
            other => panic!("expected Parse error at line 3, got {other:?}"),
        }
    }

    #[test]
    fn handles_unicode_inline_arrows_bare_header_node_upgrades_and_deep_subgraphs() {
        let input = r#"
flowchart
    A --> B
    A((Upgraded)) -. 中文 .-> C -- 日本語 --> D == Кириллица ==> E
    subgraph L1
        subgraph L2 [Level 2]
            subgraph L3 ["Level 3"]
                X[Leaf] --> A
            end
        end
    end
"#;
        let g = parse_fc(input);
        assert_eq!(g.direction, Direction::TD);
        assert_eq!(g.node_order[0], "A");
        assert_eq!(g.nodes["A"].shape, NodeShape::Circle);
        assert_eq!(g.nodes["A"].label, "Upgraded");
        assert_eq!(g.edges[1].label.as_deref(), Some("中文"));
        assert_eq!(g.edges[1].style, EdgeStyle::Dotted);
        assert_eq!(g.edges[2].label.as_deref(), Some("日本語"));
        assert_eq!(g.edges[3].label.as_deref(), Some("Кириллица"));
        assert_eq!(g.edges[3].style, EdgeStyle::Thick);

        // 3-level nested subgraph, and pre-existing `A` stays outside L3
        assert_eq!(g.subgraphs[0].children[0].children[0].id, "L3");
        assert_eq!(g.subgraphs[0].children[0].children[0].node_ids, vec!["X"]);

        // Single-line semicolon-separated flowchart
        let one_line = "graph RL; A[1;2] --> B[\"3;4\"]; classDef ok fill:#0f0; class A ok";
        let og = parse_fc(one_line);
        assert_eq!(og.direction, Direction::RL);
        assert_eq!(og.nodes["A"].label, "1;2");
        assert_eq!(og.nodes["B"].label, "3;4");
        assert_eq!(og.class_assignments["A"], "ok");
    }

    #[test]
    fn promotes_pre_referenced_state_to_composite_and_supports_v1_header() {
        let input = r#"
stateDiagram
    [*] --> Processing
    state Processing {
        state Nested {
            s1 --> s2 : step
        }
        [*] --> Nested
    }
    Processing --> [*]
"#;
        let g = parse_fc(input);
        assert!(g.is_state_diagram);
        assert!(!g.nodes.contains_key("Processing"));
        assert!(!g.node_order.iter().any(|id| id == "Processing"));
        assert_eq!(g.subgraphs.len(), 1);
        assert_eq!(g.subgraphs[0].id, "Processing");
        assert_eq!(g.subgraphs[0].children.len(), 1);
        assert_eq!(g.subgraphs[0].children[0].id, "Nested");
    }
}
