use std::collections::HashMap;

use crate::error::{Diagnostic, MermaidError, Result};
use crate::parser::{
    AccBlockFilter, SourceLine, clean_label, find_top_level_char, parse_quoted_prefix,
    strip_keyword_ci, unquote,
};
use crate::types::{Cardinality, ErAttribute, ErDiagram, ErEntity, ErKey, ErRelationship};

pub(crate) fn parse_er_diagram_lines(
    lines: &[SourceLine],
    warnings: &mut Vec<Diagnostic>,
) -> Result<ErDiagram> {
    let header = lines.first().ok_or(MermaidError::EmptyInput)?;
    if !header.text.eq_ignore_ascii_case("erdiagram") {
        return Err(MermaidError::parse_with_snippet(
            header.line_number,
            format!("Invalid ER diagram header '{}'", header.text),
            &header.text,
        ));
    }

    let mut diagram = ErDiagram::default();
    let mut entity_indices: HashMap<String, usize> = HashMap::new();
    let mut current_entity_idx: Option<usize> = None;
    let mut acc_filter = AccBlockFilter::default();

    for src in &lines[1..] {
        let line = src.text.as_str();
        let line_no = src.line_number;

        if acc_filter.consume(line, None) {
            continue;
        }

        // --- Inside entity attribute block ---
        if let Some(ent_idx) = current_entity_idx {
            if line == "}" {
                current_entity_idx = None;
                continue;
            }
            if let Some(attr) = parse_attribute(line) {
                diagram.entities[ent_idx].attributes.push(attr);
            } else {
                warnings.push(
                    Diagnostic::warning(
                        "ER_INVALID_ATTRIBUTE",
                        format!("Could not parse ER attribute line: `{line}`"),
                    )
                    .at_line(line_no),
                );
            }
            continue;
        }

        // Ignore optional non-structural directives cleanly
        if strip_keyword_ci(line, "direction").is_some()
            || strip_keyword_ci(line, "style").is_some()
            || strip_keyword_ci(line, "classDef").is_some()
            || strip_keyword_ci(line, "class").is_some()
            || strip_keyword_ci(line, "title").is_some()
        {
            continue;
        }

        // --- Relationship line (checked BEFORE entity blocks since crow's foot uses `{` / `}`) ---
        if let Some(rel) = parse_relationship_line(line) {
            ensure_entity(
                &mut diagram.entities,
                &mut entity_indices,
                &rel.entity1,
                None,
            );
            ensure_entity(
                &mut diagram.entities,
                &mut entity_indices,
                &rel.entity2,
                None,
            );
            diagram.relationships.push(rel);
            continue;
        }

        // --- Entity declaration (block start, single-line block, alias, or standalone) ---
        if let Some(decl) = parse_entity_declaration(line) {
            let idx = ensure_entity(
                &mut diagram.entities,
                &mut entity_indices,
                &decl.id,
                decl.label,
            );
            if let Some(inline_body) = decl.inline_body {
                for entry in inline_body.split(';') {
                    let trimmed = entry.trim();
                    if !trimmed.is_empty()
                        && let Some(attr) = parse_attribute(trimmed)
                    {
                        diagram.entities[idx].attributes.push(attr);
                    }
                }
            } else if decl.opens_block {
                current_entity_idx = Some(idx);
            }
            continue;
        }

        warnings.push(
            Diagnostic::warning(
                "ER_UNRECOGNIZED_LINE",
                format!("Unrecognized ER diagram statement skipped: `{line}`"),
            )
            .at_line(line_no),
        );
    }

    if current_entity_idx.is_some() {
        warnings.push(Diagnostic::warning(
            "UNCLOSED_ENTITY_BLOCK",
            "Entity attribute block was not closed with `}`",
        ));
    }

    Ok(diagram)
}

fn ensure_entity(
    entities: &mut Vec<ErEntity>,
    indices: &mut HashMap<String, usize>,
    id: &str,
    label: Option<String>,
) -> usize {
    if let Some(&idx) = indices.get(id) {
        if let Some(new_label) = label {
            entities[idx].label = new_label;
        }
        idx
    } else {
        let idx = entities.len();
        indices.insert(id.to_string(), idx);
        entities.push(ErEntity {
            id: id.to_string(),
            label: label.unwrap_or_else(|| clean_label(id)),
            attributes: Vec::new(),
        });
        idx
    }
}

struct EntityDecl<'a> {
    id: String,
    label: Option<String>,
    opens_block: bool,
    inline_body: Option<&'a str>,
}

fn parse_entity_declaration(line: &str) -> Option<EntityDecl<'_>> {
    let mut s = line.trim();
    if s.is_empty() || s == "}" {
        return None;
    }

    let mut opens_block = false;
    let mut inline_body: Option<&str> = None;

    if let Some(open_brace) = find_top_level_char(s, '{') {
        let after = s[open_brace + 1..].trim();
        s = s[..open_brace].trim();
        if let Some(body) = after.strip_suffix('}') {
            inline_body = Some(body.trim());
        } else if after.is_empty() {
            opens_block = true;
        } else {
            return None;
        }
    }

    if s.is_empty() {
        return None;
    }

    // Parse entity ID (either double-quoted or identifier up to whitespace / `[`)
    let (id, rest) = if s.starts_with('"') {
        let (quoted, after) = parse_quoted_prefix(s)?;
        (quoted, after.trim_start())
    } else {
        let end = s
            .find(|c: char| c.is_whitespace() || c == '[')
            .unwrap_or(s.len());
        (s[..end].to_string(), s[end..].trim_start())
    };

    if id.is_empty() {
        return None;
    }

    // Optional entity alias: `ENTITY["Display Label"]` or `ENTITY ["Display Label"]`
    let label = if rest.is_empty() {
        None
    } else if let Some(after_open) = rest.strip_prefix('[')
        && let Some(inner) = after_open.strip_suffix(']')
    {
        Some(clean_label(&unquote(inner)))
    } else {
        // Trailing unexpected tokens: not a valid standalone entity declaration.
        return None;
    };

    Some(EntityDecl {
        id,
        label,
        opens_block,
        inline_body,
    })
}

/// Parse an ER attribute line: `type name [PK,FK|UK] ["comment"]`.
fn parse_attribute(line: &str) -> Option<ErAttribute> {
    let trimmed = line.trim().trim_end_matches(';').trim();
    if trimmed.is_empty() {
        return None;
    }

    // First token: type (e.g. `string`, `varchar(255)`, `decimal(10,2)`)
    let (attr_type, after_type) = split_first_token(trimmed)?;
    // Second token: attribute name
    let (name, rest) = split_first_token(after_type.trim_start())?;
    let rest = rest.trim();

    let mut comment: Option<String> = None;
    let mut keys_region = String::new();

    if !rest.is_empty() {
        if let Some(quote_pos) = rest.find('"') {
            keys_region.push_str(&rest[..quote_pos]);
            if let Some((quoted, after_quote)) = parse_quoted_prefix(&rest[quote_pos..]) {
                comment = Some(clean_label(&quoted));
                keys_region.push(' ');
                keys_region.push_str(after_quote);
            } else {
                keys_region.push_str(&rest[quote_pos..]);
            }
        } else {
            keys_region.push_str(rest);
        }
    }

    let mut keys = Vec::new();
    for part in keys_region
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
    {
        let key = match part.to_ascii_uppercase().as_str() {
            "PK" => Some(ErKey::PK),
            "FK" => Some(ErKey::FK),
            "UK" => Some(ErKey::UK),
            _ => None,
        };
        if let Some(k) = key
            && !keys.contains(&k)
        {
            keys.push(k);
        }
    }

    Some(ErAttribute {
        attr_type: attr_type.to_string(),
        name: name.to_string(),
        keys,
        comment,
    })
}

fn split_first_token(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start();
    if s.is_empty() {
        return None;
    }
    let mut paren_depth = 0usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '(' => paren_depth += 1,
            ')' => paren_depth = paren_depth.saturating_sub(1),
            c if c.is_whitespace() && paren_depth == 0 => {
                return Some((&s[..idx], &s[idx..]));
            }
            _ => {}
        }
    }
    Some((s, ""))
}

/// Parse an ER relationship line:
/// `ENTITY1 <card1><-- or ..><card2> ENTITY2 [: label]`
fn parse_relationship_line(line: &str) -> Option<ErRelationship> {
    let s = line.trim();
    let (entity1, after_e1) = scan_er_entity_ref(s)?;
    let rest = after_e1.trim_start();

    let (cardinality1, after_c1) = parse_cardinality_prefix(rest)?;
    let (identifying, after_line) = if let Some(r) = after_c1.strip_prefix("--") {
        (true, r)
    } else {
        let r = after_c1.strip_prefix("..")?;
        (false, r)
    };
    let (cardinality2, after_c2) = parse_cardinality_prefix(after_line)?;

    let rest = after_c2.trim_start();
    let (entity2, after_e2) = scan_er_entity_ref(rest)?;
    let tail = after_e2.trim_start();

    let label = if tail.is_empty() {
        String::new()
    } else {
        let after_colon = tail.strip_prefix(':')?;
        let raw = after_colon.trim();
        let unquoted = strip_single_or_double_quotes(raw);
        clean_label(&unquoted)
    };

    Some(ErRelationship {
        entity1,
        entity2,
        cardinality1,
        cardinality2,
        label,
        identifying,
    })
}

fn scan_er_entity_ref(s: &str) -> Option<(String, &str)> {
    if s.starts_with('"') {
        let (quoted, rest) = parse_quoted_prefix(s)?;
        if quoted.is_empty() {
            return None;
        }
        return Some((quoted, rest));
    }

    let mut end = 0usize;
    for (idx, ch) in s.char_indices() {
        if ch.is_whitespace() || matches!(ch, '|' | '{' | '}' | ':') {
            break;
        }
        // Stop before `o|` / `o{` / `o}` cardinality sequences only after whitespace;
        // inside an entity token, whitespace separates entity from cardinality.
        end = idx + ch.len_utf8();
    }

    if end == 0 {
        None
    } else {
        Some((s[..end].to_string(), &s[end..]))
    }
}

fn parse_cardinality_prefix(s: &str) -> Option<(Cardinality, &str)> {
    let prefix = s.get(..2)?;
    let card = match prefix {
        "||" => Cardinality::One,
        "|o" | "o|" => Cardinality::ZeroOne,
        "}|" | "|{" => Cardinality::Many,
        "}o" | "o}" | "o{" | "{o" => Cardinality::ZeroMany,
        _ => return None,
    };
    Some((card, &s[2..]))
}

fn strip_single_or_double_quotes(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        unquote(trimmed)
    } else if trimmed.len() >= 2 && trimmed.starts_with('\'') && trimmed.ends_with('\'') {
        trimmed[1..trimmed.len() - 1].to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_diagram;
    use crate::types::Diagram;

    fn parse_er(input: &str) -> ErDiagram {
        let (diagram, _) = parse_diagram(input).expect("ER diagram should parse");
        match diagram {
            Diagram::Er(d) => d,
            other => panic!("expected Er, got {other:?}"),
        }
    }

    #[test]
    fn parses_all_cardinalities_and_identifying_vs_non_identifying() {
        let input = r#"
erDiagram
    CUSTOMER ||--o{ ORDER : places
    ORDER }o..|| CUSTOMER : "belongs to"
    PERSON |o--|{ ADDRESS : lives_at
    TAG }|..o| POST : 'tags &amp; links'
    ITEM ||..|| DETAIL : has<br/>info
"#;
        let d = parse_er(input);
        assert_eq!(d.relationships.len(), 5);

        assert_eq!(
            (
                d.relationships[0].cardinality1,
                d.relationships[0].cardinality2,
                d.relationships[0].identifying,
                d.relationships[0].label.as_str()
            ),
            (Cardinality::One, Cardinality::ZeroMany, true, "places")
        );
        assert_eq!(
            (
                d.relationships[1].cardinality1,
                d.relationships[1].cardinality2,
                d.relationships[1].identifying,
                d.relationships[1].label.as_str()
            ),
            (Cardinality::ZeroMany, Cardinality::One, false, "belongs to")
        );
        assert_eq!(
            (
                d.relationships[2].cardinality1,
                d.relationships[2].cardinality2,
                d.relationships[2].identifying
            ),
            (Cardinality::ZeroOne, Cardinality::Many, true)
        );
        assert_eq!(
            (
                d.relationships[3].cardinality1,
                d.relationships[3].cardinality2,
                d.relationships[3].identifying,
                d.relationships[3].label.as_str()
            ),
            (
                Cardinality::Many,
                Cardinality::ZeroOne,
                false,
                "tags & links"
            )
        );
        assert_eq!(d.relationships[4].label, "has\ninfo");
    }

    #[test]
    fn parses_entity_blocks_composite_keys_aliases_standalone_and_unicode() {
        let input = r#"
erDiagram
    CUSTOMER["客户信息<br/>主表"] {
        int id PK "Primary &amp; Key"
        varchar(255) email UK "User email"
    }
    ORDER_ITEM {
        int order_id PK,FK
        int product_id PK, FK "Item ref"
        decimal(10,2) price
    }
    STANDALONE_ENTITY
    ALIAS_ONLY["别名实体"]
    用户 ||--o{ 订单 : 下单
"#;
        let d = parse_er(input);
        assert_eq!(d.entities.len(), 6);

        let customer = &d.entities[0];
        assert_eq!(customer.id, "CUSTOMER");
        assert_eq!(customer.label, "客户信息\n主表");
        assert_eq!(customer.attributes.len(), 2);
        assert_eq!(customer.attributes[0].keys, vec![ErKey::PK]);
        assert_eq!(
            customer.attributes[0].comment.as_deref(),
            Some("Primary & Key")
        );
        assert_eq!(customer.attributes[1].attr_type, "varchar(255)");
        assert_eq!(customer.attributes[1].keys, vec![ErKey::UK]);

        let order_item = &d.entities[1];
        assert_eq!(order_item.attributes[0].keys, vec![ErKey::PK, ErKey::FK]);
        assert_eq!(order_item.attributes[1].keys, vec![ErKey::PK, ErKey::FK]);
        assert_eq!(
            order_item.attributes[1].comment.as_deref(),
            Some("Item ref")
        );
        assert_eq!(order_item.attributes[2].attr_type, "decimal(10,2)");

        assert_eq!(d.entities[2].id, "STANDALONE_ENTITY");
        assert_eq!(d.entities[3].id, "ALIAS_ONLY");
        assert_eq!(d.entities[3].label, "别名实体");
        assert_eq!(d.entities[4].id, "用户");
        assert_eq!(d.entities[5].id, "订单");
        assert_eq!(d.relationships[0].label, "下单");
    }

    #[test]
    fn parses_single_line_entity_block_and_semicolons() {
        let input = "erDiagram; USER { int id PK; string name }; USER ||--|| PROFILE : owns";
        let d = parse_er(input);
        assert_eq!(d.entities.len(), 2);
        assert_eq!(d.entities[0].attributes.len(), 2);
        assert_eq!(d.relationships.len(), 1);
    }

    #[test]
    fn parses_quoted_entities_and_empty_blocks() {
        let input = r#"
erDiagram
    "ORDER ITEM" }|--|| ORDER : contains
    EMPTY { }
"#;
        let d = parse_er(input);
        assert_eq!(d.relationships[0].entity1, "ORDER ITEM");
        assert_eq!(d.relationships[0].entity2, "ORDER");
        assert!(
            d.entities
                .iter()
                .any(|e| e.id == "EMPTY" && e.attributes.is_empty())
        );
    }
}
