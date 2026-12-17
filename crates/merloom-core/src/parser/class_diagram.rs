use std::collections::HashMap;

use crate::error::{Diagnostic, MermaidError, Result};
use crate::parser::{
    AccBlockFilter, SourceLine, clean_label, find_top_level_char, parse_direction,
    parse_quoted_prefix, strip_keyword_ci, unquote,
};
use crate::types::{
    ClassDiagram, ClassMember, ClassNamespace, ClassNode, ClassRelationship, Direction, MarkerEnd,
    RelationshipType, Visibility,
};

pub(crate) fn parse_class_diagram_lines(
    lines: &[SourceLine],
    warnings: &mut Vec<Diagnostic>,
) -> Result<ClassDiagram> {
    let header = lines.first().ok_or(MermaidError::EmptyInput)?;
    let lower_header = header.text.to_ascii_lowercase();
    if lower_header != "classdiagram" && lower_header != "classdiagram-v2" {
        return Err(MermaidError::parse_with_snippet(
            header.line_number,
            format!("Invalid class diagram header '{}'", header.text),
            &header.text,
        ));
    }

    let mut diagram = ClassDiagram {
        direction: Direction::TD,
        ..ClassDiagram::default()
    };
    let mut class_indices: HashMap<String, usize> = HashMap::new();
    let mut current_namespace: Option<ClassNamespace> = None;
    let mut current_class_idx: Option<usize> = None;
    let mut acc_filter = AccBlockFilter::default();

    for src in &lines[1..] {
        let line = src.text.as_str();
        let line_no = src.line_number;

        if acc_filter.consume(line, None) {
            continue;
        }

        // --- Inside a class body block ---
        if let Some(cls_idx) = current_class_idx {
            if line == "}" {
                current_class_idx = None;
                continue;
            }
            apply_class_body_entry(&mut diagram.classes[cls_idx], line);
            continue;
        }

        // --- Direction directive ---
        if let Some(rest) = strip_keyword_ci(line, "direction") {
            let Some(dir) = parse_direction(rest) else {
                return Err(MermaidError::parse_with_snippet(
                    line_no,
                    format!("Invalid class diagram direction '{rest}'"),
                    line,
                ));
            };
            diagram.direction = dir;
            continue;
        }

        // Ignore optional non-structural directives cleanly
        if strip_keyword_ci(line, "note").is_some()
            || strip_keyword_ci(line, "cssClass").is_some()
            || strip_keyword_ci(line, "style").is_some()
            || strip_keyword_ci(line, "classDef").is_some()
            || strip_keyword_ci(line, "click").is_some()
            || strip_keyword_ci(line, "link").is_some()
            || strip_keyword_ci(line, "callback").is_some()
        {
            continue;
        }

        // --- Namespace start: `namespace Name {` ---
        if let Some(rest) = strip_keyword_ci(line, "namespace")
            && let Some(ns_name) = rest.strip_suffix('{').map(str::trim)
            && !ns_name.is_empty()
        {
            if let Some(prev) = current_namespace.take() {
                diagram.namespaces.push(prev);
            }
            current_namespace = Some(ClassNamespace {
                name: clean_label(&unquote(ns_name)),
                class_ids: Vec::new(),
            });
            continue;
        }

        // --- Namespace end ---
        if line == "}" {
            if let Some(ns) = current_namespace.take() {
                diagram.namespaces.push(ns);
            } else {
                warnings.push(
                    Diagnostic::warning(
                        "UNMATCHED_BRACE",
                        "Encountered `}` without an open class or namespace block",
                    )
                    .at_line(line_no),
                );
            }
            continue;
        }

        // --- Standalone annotation: `<<interface>> Foo` ---
        if let Some((annot, class_id)) = parse_standalone_annotation(line) {
            let idx = ensure_class(&mut diagram.classes, &mut class_indices, &class_id, None);
            diagram.classes[idx].annotation = Some(clean_label(&annot));
            register_in_namespace(&mut current_namespace, &class_id);
            continue;
        }

        // --- Class declaration: `class Name[~Generic~]["Label"] [{ ... }]` ---
        if let Some(rest) = strip_keyword_ci(line, "class")
            && let Some(decl) = parse_class_declaration(rest)
        {
            let idx = ensure_class(
                &mut diagram.classes,
                &mut class_indices,
                &decl.id,
                decl.label,
            );
            register_in_namespace(&mut current_namespace, &decl.id);

            if let Some(inline_body) = decl.inline_body {
                for entry in inline_body.split(';') {
                    let trimmed = entry.trim();
                    if !trimmed.is_empty() {
                        apply_class_body_entry(&mut diagram.classes[idx], trimmed);
                    }
                }
            } else if decl.opens_block {
                current_class_idx = Some(idx);
            }
            continue;
        }

        // --- UML relationship ---
        if let Some(rel) = parse_relationship(line) {
            ensure_class(&mut diagram.classes, &mut class_indices, &rel.from, None);
            ensure_class(&mut diagram.classes, &mut class_indices, &rel.to, None);
            register_in_namespace(&mut current_namespace, &rel.from);
            register_in_namespace(&mut current_namespace, &rel.to);
            diagram.relationships.push(rel);
            continue;
        }

        // --- Colon member syntax: `Animal: +int age` / `Animal: +isMammal() bool` ---
        if let Some((raw_class, raw_member)) = line.split_once(':') {
            let class_id = strip_backticks(raw_class.trim());
            let member_str = raw_member.trim();
            if !class_id.is_empty()
                && !class_id.contains(char::is_whitespace)
                && !member_str.is_empty()
            {
                let idx = ensure_class(&mut diagram.classes, &mut class_indices, class_id, None);
                register_in_namespace(&mut current_namespace, class_id);
                apply_class_body_entry(&mut diagram.classes[idx], member_str);
                continue;
            }
        }

        warnings.push(
            Diagnostic::warning(
                "CLASS_UNRECOGNIZED_LINE",
                format!("Unrecognized class diagram statement skipped: `{line}`"),
            )
            .at_line(line_no),
        );
    }

    if let Some(ns) = current_namespace.take() {
        warnings.push(Diagnostic::warning(
            "UNCLOSED_NAMESPACE",
            format!("Namespace '{}' was not closed with `}}`", ns.name),
        ));
        diagram.namespaces.push(ns);
    }

    if current_class_idx.is_some() {
        warnings.push(Diagnostic::warning(
            "UNCLOSED_CLASS_BLOCK",
            "Class body block was not closed with `}`",
        ));
    }

    Ok(diagram)
}

fn ensure_class(
    classes: &mut Vec<ClassNode>,
    indices: &mut HashMap<String, usize>,
    id: &str,
    label: Option<String>,
) -> usize {
    if let Some(&idx) = indices.get(id) {
        if let Some(new_label) = label {
            classes[idx].label = new_label;
        }
        idx
    } else {
        let idx = classes.len();
        indices.insert(id.to_string(), idx);
        classes.push(ClassNode {
            id: id.to_string(),
            label: label.unwrap_or_else(|| id.to_string()),
            annotation: None,
            attributes: Vec::new(),
            methods: Vec::new(),
        });
        idx
    }
}

fn register_in_namespace(ns: &mut Option<ClassNamespace>, class_id: &str) {
    if let Some(namespace) = ns
        && !namespace
            .class_ids
            .iter()
            .any(|existing| existing == class_id)
    {
        namespace.class_ids.push(class_id.to_string());
    }
}

fn apply_class_body_entry(cls: &mut ClassNode, entry: &str) {
    let trimmed = entry.trim().trim_end_matches(';').trim();
    if trimmed.is_empty() {
        return;
    }

    if let Some(annot) = parse_annotation_token(trimmed) {
        cls.annotation = Some(clean_label(annot));
        return;
    }

    if let Some(member) = parse_member(trimmed) {
        if member.is_method {
            cls.methods.push(member);
        } else {
            cls.attributes.push(member);
        }
    }
}

fn parse_annotation_token(s: &str) -> Option<&str> {
    let inner = s.strip_prefix("<<")?.strip_suffix(">>")?.trim();
    if inner.is_empty() { None } else { Some(inner) }
}

/// Parse standalone `<<interface>> Foo` annotation line.
fn parse_standalone_annotation(line: &str) -> Option<(String, String)> {
    let after_open = line.strip_prefix("<<")?;
    let close_pos = after_open.find(">>")?;
    let annot = after_open[..close_pos].trim();
    let rest = after_open[close_pos + 2..].trim();
    if annot.is_empty() || rest.is_empty() || rest.contains(char::is_whitespace) {
        return None;
    }
    Some((annot.to_string(), strip_backticks(rest).to_string()))
}

struct ClassDecl<'a> {
    id: String,
    label: Option<String>,
    opens_block: bool,
    inline_body: Option<&'a str>,
}

fn parse_class_declaration(rest: &str) -> Option<ClassDecl<'_>> {
    let mut s = rest.trim();
    if s.is_empty() {
        return None;
    }

    let mut opens_block = false;
    let mut inline_body: Option<&str> = None;

    // Check single-line `{ ... }` or multi-line `{`
    if let Some(open_brace) = find_top_level_char(s, '{') {
        let after_brace = s[open_brace + 1..].trim();
        s = s[..open_brace].trim();
        if let Some(body) = after_brace.strip_suffix('}') {
            inline_body = Some(body.trim());
        } else if after_brace.is_empty() {
            opens_block = true;
        } else {
            return None;
        }
    }

    // Strip optional trailing `:::className`
    if let Some(pos) = s.rfind(":::") {
        s = s[..pos].trim();
    }

    if s.is_empty() {
        return None;
    }

    // Parse class ID (backtick-quoted or identifier up to whitespace / `~` / `[`)
    let (id, mut tail) = if let Some(after_tick) = s.strip_prefix('`') {
        let end_tick = after_tick.find('`')?;
        (&after_tick[..end_tick], &after_tick[end_tick + 1..])
    } else {
        let end = s
            .find(|c: char| c.is_whitespace() || matches!(c, '~' | '['))
            .unwrap_or(s.len());
        (&s[..end], &s[end..])
    };

    if id.is_empty() {
        return None;
    }

    let mut generic: Option<&str> = None;
    let mut explicit_label: Option<String> = None;

    tail = tail.trim_start();

    // Optional `~Generic~`
    if let Some(after_tilde) = tail.strip_prefix('~')
        && let Some(end_tilde) = after_tilde.find('~')
    {
        let g = after_tilde[..end_tilde].trim();
        if !g.is_empty() {
            generic = Some(g);
        }
        tail = after_tilde[end_tilde + 1..].trim_start();
    }

    // Optional `["Display Label"]` or `[Display Label]`
    if let Some(after_bracket) = tail.strip_prefix('[')
        && let Some(inner) = after_bracket.strip_suffix(']')
    {
        explicit_label = Some(clean_label(&unquote(inner)));
    }

    let label = match (explicit_label, generic) {
        (Some(lbl), _) => Some(lbl),
        (None, Some(g)) => Some(clean_label(&format!("{id}<{g}>"))),
        (None, None) => None,
    };

    Some(ClassDecl {
        id: id.to_string(),
        label,
        opens_block,
        inline_body,
    })
}

fn strip_backticks(s: &str) -> &str {
    s.strip_prefix('`')
        .and_then(|inner| inner.strip_suffix('`'))
        .unwrap_or(s)
}

/// Normalize Mermaid's `~...~` generic type syntax (e.g. `Map~String, List~Node~~`)
/// into standard `<...>` angle brackets while preserving unpaired literal `~` characters.
pub(crate) fn normalize_tilde_generics(s: &str) -> String {
    if !s.contains('~') {
        return s.to_string();
    }

    let chars: Vec<char> = s.chars().collect();
    let total_tildes = chars.iter().filter(|&&c| c == '~').count();
    let mut seen_tildes = 0usize;
    let mut out = String::with_capacity(s.len());
    let mut open_positions: Vec<usize> = Vec::new();

    let is_ident = |c: char| c.is_alphanumeric() || c == '_';

    for (i, &ch) in chars.iter().enumerate() {
        if ch != '~' {
            out.push(ch);
            continue;
        }
        seen_tildes += 1;
        let remaining_tildes = total_tildes - seen_tildes;
        let prev = i.checked_sub(1).and_then(|p| chars.get(p).copied());
        let next = chars.get(i + 1).copied();
        let next2 = chars.get(i + 2).copied();

        let can_open_nested = next.is_some_and(|c| {
            is_ident(c)
                || matches!(c, '\'' | '&')
                || (c == '?' && next2.is_some_and(|c2| c2.is_whitespace() || is_ident(c2)))
        });
        let can_open_top = next.is_some_and(|c| !c.is_whitespace() && c != '~');

        let should_open = prev.is_some_and(is_ident)
            && remaining_tildes > open_positions.len()
            && if open_positions.is_empty() {
                can_open_top
            } else {
                can_open_nested
            };

        if should_open {
            open_positions.push(out.len());
            out.push('<');
        } else if open_positions.pop().is_some() {
            out.push('>');
        } else {
            out.push('~');
        }
    }

    if !open_positions.is_empty() {
        let mut bytes = out.into_bytes();
        for pos in open_positions {
            bytes[pos] = b'~';
        }
        return String::from_utf8(bytes).expect("replaced ASCII '<' with ASCII '~'");
    }

    out
}

/// Parse a class attribute or method line into a `ClassMember`.
pub(crate) fn parse_member(line: &str) -> Option<ClassMember> {
    let trimmed = line.trim().trim_end_matches(';').trim();
    if trimmed.is_empty() {
        return None;
    }

    let mut chars = trimmed.chars();
    let (visibility, rest) = match chars.next()? {
        '+' => (Visibility::Public, trimmed[1..].trim()),
        '-' => (Visibility::Private, trimmed[1..].trim()),
        '#' => (Visibility::Protected, trimmed[1..].trim()),
        '~' => (Visibility::Package, trimmed[1..].trim()),
        _ => (Visibility::None, trimmed),
    };

    if rest.is_empty() {
        return None;
    }

    // Method: contains `(` and matching `)`
    if let Some(open_paren) = rest.find('(')
        && let Some(rel_close) = rest[open_paren + 1..].rfind(')')
    {
        let close_paren = open_paren + 1 + rel_close;
        let raw_name = rest[..open_paren].trim();
        let raw_params = rest[open_paren + 1..close_paren].trim();
        let raw_after = rest[close_paren + 1..].trim();

        let (name_clean, name_static, name_abstract) = strip_classifiers(raw_name);
        let (after_no_lead, lead_static, lead_abstract) = strip_leading_classifiers(raw_after);
        let after_colon = after_no_lead
            .strip_prefix(':')
            .map_or(after_no_lead, str::trim);
        let (ret_clean, ret_static, ret_abstract) = strip_classifiers(after_colon);

        let is_static = name_static || lead_static || ret_static;
        let is_abstract = name_abstract || lead_abstract || ret_abstract;

        if name_clean.is_empty() {
            return None;
        }

        let params = if raw_params.is_empty() {
            None
        } else {
            Some(normalize_tilde_generics(&clean_label(raw_params)))
        };
        let member_type = if ret_clean.is_empty() {
            None
        } else {
            Some(normalize_tilde_generics(&clean_label(ret_clean)))
        };

        return Some(ClassMember {
            visibility,
            name: clean_label(name_clean),
            member_type,
            is_static,
            is_abstract,
            is_method: true,
            params,
        });
    }

    // Attribute: either `name : Type` or `[Type] name`
    let (body, is_static, is_abstract) = strip_classifiers(rest);
    if body.is_empty() {
        return None;
    }

    let normalized = normalize_tilde_generics(body);
    let (name, member_type) = if let Some((left, right)) = normalized.split_once(':') {
        let n = left.trim();
        let t = right.trim();
        if !n.is_empty() && !t.is_empty() {
            (n, Some(t))
        } else {
            (normalized.as_str(), None)
        }
    } else if let Some(split_pos) = find_last_top_level_whitespace(&normalized) {
        let t = normalized[..split_pos].trim();
        let n = normalized[split_pos..].trim();
        if !t.is_empty() && !n.is_empty() {
            (n, Some(t))
        } else {
            (normalized.as_str(), None)
        }
    } else {
        (normalized.as_str(), None)
    };

    let (clean_name, extra_static, extra_abstract) = strip_classifiers(name);

    Some(ClassMember {
        visibility,
        name: clean_label(clean_name),
        member_type: member_type.map(clean_label),
        is_static: is_static || extra_static,
        is_abstract: is_abstract || extra_abstract,
        is_method: false,
        params: None,
    })
}

fn strip_classifiers(s: &str) -> (&str, bool, bool) {
    let mut cur = s.trim();
    let mut is_static = false;
    let mut is_abstract = false;
    loop {
        if let Some(stripped) = cur.strip_suffix('$') {
            is_static = true;
            cur = stripped.trim_end();
        } else if let Some(stripped) = cur.strip_suffix('*') {
            is_abstract = true;
            cur = stripped.trim_end();
        } else {
            break;
        }
    }
    (cur, is_static, is_abstract)
}

fn strip_leading_classifiers(s: &str) -> (&str, bool, bool) {
    let mut cur = s.trim();
    let mut is_static = false;
    let mut is_abstract = false;
    loop {
        if let Some(stripped) = cur.strip_prefix('$') {
            is_static = true;
            cur = stripped.trim_start();
        } else if let Some(stripped) = cur.strip_prefix('*') {
            is_abstract = true;
            cur = stripped.trim_start();
        } else {
            break;
        }
    }
    (cur, is_static, is_abstract)
}

fn find_last_top_level_whitespace(s: &str) -> Option<usize> {
    let mut angle_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut last_ws: Option<usize> = None;

    for (idx, ch) in s.char_indices() {
        match ch {
            '<' => angle_depth += 1,
            '>' => angle_depth = angle_depth.saturating_sub(1),
            '[' => bracket_depth += 1,
            ']' => bracket_depth = bracket_depth.saturating_sub(1),
            c if c.is_whitespace() && angle_depth == 0 && bracket_depth == 0 => {
                last_ws = Some(idx);
            }
            _ => {}
        }
    }
    last_ws
}

// ============================================================================
// UML Relationship Scanner
// ============================================================================

const CLASS_ARROWS: &[(&str, RelationshipType, MarkerEnd)] = &[
    ("<|--", RelationshipType::Inheritance, MarkerEnd::From),
    ("--|>", RelationshipType::Inheritance, MarkerEnd::To),
    ("<|..", RelationshipType::Realization, MarkerEnd::From),
    ("..|>", RelationshipType::Realization, MarkerEnd::To),
    ("*--", RelationshipType::Composition, MarkerEnd::From),
    ("--*", RelationshipType::Composition, MarkerEnd::To),
    ("o--", RelationshipType::Aggregation, MarkerEnd::From),
    ("--o", RelationshipType::Aggregation, MarkerEnd::To),
    ("-->", RelationshipType::Association, MarkerEnd::To),
    ("<--", RelationshipType::Association, MarkerEnd::From),
    ("..>", RelationshipType::Dependency, MarkerEnd::To),
    ("<..", RelationshipType::Dependency, MarkerEnd::From),
    ("--", RelationshipType::Association, MarkerEnd::To),
    ("..", RelationshipType::Dependency, MarkerEnd::To),
];

fn parse_relationship(line: &str) -> Option<ClassRelationship> {
    let s = line.trim();
    let (from, after_from) = scan_class_ref(s)?;
    let mut rest = after_from.trim_start();
    let had_ws_before_arrow = after_from.len() != rest.len();

    // Optional from-cardinality `"1"` / `"0..*"`
    let mut from_cardinality: Option<String> = None;
    let mut had_from_card = false;
    if rest.starts_with('"') {
        let (card, after_card) = parse_quoted_prefix(rest)?;
        let cleaned = clean_label(&card);
        if !cleaned.is_empty() {
            from_cardinality = Some(cleaned);
        }
        had_from_card = true;
        rest = after_card.trim_start();
    }

    // Match one of the 14 UML relationship operators (longest first)
    let (rel_type, marker_at, after_arrow) =
        match_class_arrow(rest, had_ws_before_arrow || had_from_card)?;
    rest = after_arrow.trim_start();

    // Optional to-cardinality `"*"` / `"1..*"`
    let mut to_cardinality: Option<String> = None;
    if rest.starts_with('"') {
        let (card, after_card) = parse_quoted_prefix(rest)?;
        let cleaned = clean_label(&card);
        if !cleaned.is_empty() {
            to_cardinality = Some(cleaned);
        }
        rest = after_card.trim_start();
    }

    let (to, after_to) = scan_class_ref(rest)?;
    let tail = after_to.trim_start();

    let label = if tail.is_empty() {
        None
    } else {
        let after_colon = tail.strip_prefix(':')?;
        let trimmed = after_colon.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(clean_label(trimmed))
        }
    };

    Some(ClassRelationship {
        from: from.to_string(),
        to: to.to_string(),
        rel_type,
        marker_at,
        label,
        from_cardinality,
        to_cardinality,
    })
}

fn scan_class_ref(s: &str) -> Option<(&str, &str)> {
    if let Some(after_tick) = s.strip_prefix('`') {
        let end_tick = after_tick.find('`')?;
        let name = &after_tick[..end_tick];
        if name.is_empty() {
            return None;
        }
        return Some((name, &after_tick[end_tick + 1..]));
    }

    let mut end = 0usize;
    for (idx, ch) in s.char_indices() {
        let tail = &s[idx..];
        if ch.is_whitespace() || matches!(ch, '"' | ':' | '<' | '*') {
            break;
        }
        if tail.starts_with("--") || tail.starts_with("..") {
            break;
        }
        end = idx + ch.len_utf8();
    }

    if end == 0 {
        None
    } else {
        Some((&s[..end], &s[end..]))
    }
}

fn match_class_arrow(
    s: &str,
    preceded_by_sep: bool,
) -> Option<(RelationshipType, MarkerEnd, &str)> {
    for &(op, rel_type, marker_at) in CLASS_ARROWS {
        if let Some(after) = s.strip_prefix(op) {
            if op == "o--" && !preceded_by_sep {
                continue;
            }
            if op == "--o"
                && !after.is_empty()
                && !after.starts_with(char::is_whitespace)
                && !after.starts_with('"')
            {
                continue;
            }
            return Some((rel_type, marker_at, after));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_diagram;
    use crate::types::Diagram;

    fn parse_cls(input: &str) -> ClassDiagram {
        let (diagram, _) = parse_diagram(input).expect("class diagram should parse");
        match diagram {
            Diagram::Class(d) => d,
            other => panic!("expected Class, got {other:?}"),
        }
    }

    #[test]
    fn parses_blog_animal_class_diagram() {
        let input = r#"
classDiagram
    Animal <|-- Duck
    Animal <|-- Fish
    Animal: +int age
    Animal: +String gender
    Animal: +isMammal() bool
    Duck: +String beakColor
    Duck: +swim()
    Duck: +quack()
    Fish: -int size
    Fish: -canEat()
"#;
        let d = parse_cls(input);
        assert_eq!(d.classes.len(), 3);
        assert_eq!(d.relationships.len(), 2);
        assert_eq!(d.relationships[0].rel_type, RelationshipType::Inheritance);
        assert_eq!(d.relationships[0].marker_at, MarkerEnd::From);

        let animal = &d.classes[0];
        assert_eq!(animal.id, "Animal");
        assert_eq!(animal.attributes.len(), 2);
        assert_eq!(animal.attributes[0].visibility, Visibility::Public);
        assert_eq!(animal.attributes[0].member_type.as_deref(), Some("int"));
        assert_eq!(animal.attributes[0].name, "age");
        assert_eq!(animal.methods.len(), 1);
        assert_eq!(animal.methods[0].name, "isMammal");
        assert_eq!(animal.methods[0].member_type.as_deref(), Some("bool"));

        let fish = &d.classes[2];
        assert_eq!(fish.attributes[0].visibility, Visibility::Private);
        assert_eq!(fish.methods[0].visibility, Visibility::Private);
        assert_eq!(fish.methods[0].name, "canEat");
    }

    #[test]
    fn parses_all_six_uml_relationships_both_directions_and_cardinalities() {
        let input = r#"
classDiagram
    direction LR
    A <|-- B : inherits
    C --|> D
    E *-- F
    G --* H
    I o-- J
    K --o L
    M "1" --> "0..*" N : owns &amp; uses
    O <-- P
    Q -- R
    S ..> T
    U <.. V
    W .. X
    Y <|.. Z
    AA ..|> BB
"#;
        let d = parse_cls(input);
        assert_eq!(d.direction, Direction::LR);
        assert_eq!(d.relationships.len(), 14);

        let expected = [
            (RelationshipType::Inheritance, MarkerEnd::From),
            (RelationshipType::Inheritance, MarkerEnd::To),
            (RelationshipType::Composition, MarkerEnd::From),
            (RelationshipType::Composition, MarkerEnd::To),
            (RelationshipType::Aggregation, MarkerEnd::From),
            (RelationshipType::Aggregation, MarkerEnd::To),
            (RelationshipType::Association, MarkerEnd::To),
            (RelationshipType::Association, MarkerEnd::From),
            (RelationshipType::Association, MarkerEnd::To),
            (RelationshipType::Dependency, MarkerEnd::To),
            (RelationshipType::Dependency, MarkerEnd::From),
            (RelationshipType::Dependency, MarkerEnd::To),
            (RelationshipType::Realization, MarkerEnd::From),
            (RelationshipType::Realization, MarkerEnd::To),
        ];

        for (rel, &(exp_type, exp_end)) in d.relationships.iter().zip(expected.iter()) {
            assert_eq!(rel.rel_type, exp_type);
            assert_eq!(rel.marker_at, exp_end);
        }

        assert_eq!(d.relationships[6].from_cardinality.as_deref(), Some("1"));
        assert_eq!(d.relationships[6].to_cardinality.as_deref(), Some("0..*"));
        assert_eq!(d.relationships[6].label.as_deref(), Some("owns & uses"));
    }

    #[test]
    fn parses_blocks_generics_labels_annotations_classifiers_and_namespaces() {
        let input = r#"
classDiagram
    namespace Core {
        class Repo~T~ {
            <<interface>>
            +find(id: String) T*
            +count()$ int
        }
        class UserRepo["User Repository<br/>Impl"] {
            -int cacheSize$
            #String prefix
            ~loadAll() List~User~
        }
    }
    <<service>> AuthService
    class InlineShape { <<abstract>> }
    class Compact { +String id; +run() void }
    Repo <|.. UserRepo
"#;
        let d = parse_cls(input);
        assert_eq!(d.namespaces.len(), 1);
        assert_eq!(d.namespaces[0].name, "Core");
        assert_eq!(d.namespaces[0].class_ids, vec!["Repo", "UserRepo"]);

        let repo = d.classes.iter().find(|c| c.id == "Repo").unwrap();
        assert_eq!(repo.label, "Repo<T>");
        assert_eq!(repo.annotation.as_deref(), Some("interface"));
        assert_eq!(repo.methods.len(), 2);
        assert!(repo.methods[0].is_abstract);
        assert_eq!(repo.methods[0].params.as_deref(), Some("id: String"));
        assert_eq!(repo.methods[0].member_type.as_deref(), Some("T"));
        assert!(repo.methods[1].is_static);
        assert_eq!(repo.methods[1].member_type.as_deref(), Some("int"));

        let user_repo = d.classes.iter().find(|c| c.id == "UserRepo").unwrap();
        assert_eq!(user_repo.label, "User Repository\nImpl");
        assert_eq!(user_repo.attributes.len(), 2);
        assert!(user_repo.attributes[0].is_static);
        assert_eq!(user_repo.attributes[1].visibility, Visibility::Protected);
        assert_eq!(user_repo.methods[0].visibility, Visibility::Package);

        let auth = d.classes.iter().find(|c| c.id == "AuthService").unwrap();
        assert_eq!(auth.annotation.as_deref(), Some("service"));

        let inline = d.classes.iter().find(|c| c.id == "InlineShape").unwrap();
        assert_eq!(inline.annotation.as_deref(), Some("abstract"));

        let compact = d.classes.iter().find(|c| c.id == "Compact").unwrap();
        assert_eq!(compact.attributes.len(), 1);
        assert_eq!(compact.methods.len(), 1);
    }

    #[test]
    fn reports_line_number_on_invalid_direction() {
        let input = "classDiagram\n    %% comment\n    direction UP\n";
        let err = parse_diagram(input).unwrap_err();
        match err {
            MermaidError::Parse { line, .. } => assert_eq!(line, 3),
            other => panic!("expected Parse error at line 3, got {other:?}"),
        }
    }

    #[test]
    fn avoids_stealing_o_from_class_names_and_supports_generics_and_unicode() {
        let input = r#"
classDiagram-v2
    Foo--Bar
    A--object
    <<enumeration>> 状态
    class 动物 {
        +Map~String, int~ metadata
        +age: int
    }
    class Empty { }
    动物 <|-- 鸭子 : 继承
"#;
        let d = parse_cls(input);
        assert_eq!(d.relationships[0].from, "Foo");
        assert_eq!(d.relationships[0].to, "Bar");
        assert_eq!(d.relationships[0].rel_type, RelationshipType::Association);
        assert_eq!(d.relationships[1].from, "A");
        assert_eq!(d.relationships[1].to, "object");
        assert_eq!(d.relationships[1].rel_type, RelationshipType::Association);

        let animal = d.classes.iter().find(|c| c.id == "动物").unwrap();
        assert_eq!(
            animal.attributes[0].member_type.as_deref(),
            Some("Map<String, int>")
        );
        assert_eq!(animal.attributes[0].name, "metadata");
        assert_eq!(animal.attributes[1].name, "age");
        assert_eq!(animal.attributes[1].member_type.as_deref(), Some("int"));

        let status = d.classes.iter().find(|c| c.id == "状态").unwrap();
        assert_eq!(status.annotation.as_deref(), Some("enumeration"));
        assert!(d.classes.iter().any(|c| c.id == "Empty"));
    }

    #[test]
    fn normalizes_tilde_generics_in_members_and_preserves_package_visibility() {
        assert_eq!(
            normalize_tilde_generics("Map~String, Node~"),
            "Map<String, Node>"
        );
        assert_eq!(
            normalize_tilde_generics("List~Map~String, Int~~"),
            "List<Map<String, Int>>"
        );
        assert_eq!(
            normalize_tilde_generics("a: List~T~, b: Vec~U~"),
            "a: List<T>, b: Vec<U>"
        );
        assert_eq!(normalize_tilde_generics("~approx"), "~approx");

        let attr = parse_member("+Map~String, Node~ nodes").expect("attribute should parse");
        assert_eq!(attr.visibility, Visibility::Public);
        assert!(!attr.is_method);
        assert_eq!(attr.name, "nodes");
        assert_eq!(attr.member_type.as_deref(), Some("Map<String, Node>"));

        let method = parse_member("+layout(g: Graph~Node~) Result~Layout, Error~")
            .expect("method should parse");
        assert_eq!(method.visibility, Visibility::Public);
        assert!(method.is_method);
        assert_eq!(method.name, "layout");
        assert_eq!(method.params.as_deref(), Some("g: Graph<Node>"));
        assert_eq!(method.member_type.as_deref(), Some("Result<Layout, Error>"));

        let pkg = parse_member("~int pkgField").expect("package field should parse");
        assert_eq!(pkg.visibility, Visibility::Package);
        assert!(!pkg.is_method);
        assert_eq!(pkg.name, "pkgField");
        assert_eq!(pkg.member_type.as_deref(), Some("int"));
    }
}
