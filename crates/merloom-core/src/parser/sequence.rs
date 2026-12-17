use std::collections::HashMap;

use crate::error::{Diagnostic, MermaidError, Result};
use crate::parser::{AccBlockFilter, SourceLine, clean_label, strip_keyword_ci};
use crate::types::{
    Actor, ActorType, ArrowHead, BlockDivider, BlockType, LineStyle, NotePosition, SequenceBlock,
    SequenceDiagram, SequenceMessage, SequenceNote,
};

enum OpenFrame {
    Block {
        block_type: BlockType,
        label: String,
        start_index: usize,
        dividers: Vec<BlockDivider>,
        note_indices: Vec<usize>,
    },
    Box,
}

pub(crate) fn parse_sequence_diagram_lines(
    lines: &[SourceLine],
    warnings: &mut Vec<Diagnostic>,
) -> Result<SequenceDiagram> {
    let header = lines.first().ok_or(MermaidError::EmptyInput)?;
    if !header.text.eq_ignore_ascii_case("sequencediagram") {
        return Err(MermaidError::parse_with_snippet(
            header.line_number,
            format!("Invalid sequence diagram header '{}'", header.text),
            &header.text,
        ));
    }

    let mut diagram = SequenceDiagram::default();
    let mut actor_indices: HashMap<String, usize> = HashMap::new();
    let mut frame_stack: Vec<OpenFrame> = Vec::new();
    let mut pending_activate: Option<String> = None;
    let mut acc_filter = AccBlockFilter::default();

    for src in &lines[1..] {
        let line = src.text.as_str();
        let line_no = src.line_number;

        if acc_filter.consume(line, None) {
            continue;
        }

        // `autonumber`
        if line.eq_ignore_ascii_case("autonumber") {
            diagram.autonumber = true;
            continue;
        }

        // Ignore optional metadata directives cleanly
        if strip_keyword_ci(line, "title").is_some()
            || strip_keyword_ci(line, "destroy").is_some()
            || strip_keyword_ci(line, "link").is_some()
            || strip_keyword_ci(line, "links").is_some()
            || strip_keyword_ci(line, "properties").is_some()
        {
            continue;
        }

        // `box ...` participant group frame (matched by `end`)
        if strip_keyword_ci(line, "box").is_some() {
            frame_stack.push(OpenFrame::Box);
            continue;
        }

        // Participant / Actor declarations (with optional leading `create`)
        let decl_line = strip_keyword_ci(line, "create").unwrap_or(line);
        if let Some((actor_type, rest)) = parse_actor_decl_prefix(decl_line) {
            if !rest.is_empty() {
                let (id, label) = split_actor_id_and_alias(rest);
                if !id.is_empty() {
                    declare_actor(
                        &mut diagram,
                        &mut actor_indices,
                        id,
                        clean_label(label),
                        actor_type,
                    );
                }
            }
            continue;
        }

        // Explicit `activate <actor>`
        if let Some(rest) = strip_keyword_ci(line, "activate") {
            let actor_id = rest.trim();
            if !actor_id.is_empty() {
                ensure_actor(&mut diagram, &mut actor_indices, actor_id);
                if let Some(last) = diagram.messages.last_mut()
                    && last.to == actor_id
                {
                    last.activate = true;
                } else {
                    pending_activate = Some(actor_id.to_string());
                }
            }
            continue;
        }

        // Explicit `deactivate <actor>`
        if let Some(rest) = strip_keyword_ci(line, "deactivate") {
            let actor_id = rest.trim();
            if !actor_id.is_empty() {
                ensure_actor(&mut diagram, &mut actor_indices, actor_id);
                if let Some(last) = diagram.messages.last_mut()
                    && last.from == actor_id
                {
                    last.deactivate = true;
                }
            }
            continue;
        }

        // Notes: `Note left of A: text`, `Note right of A: text`, `Note over A,B: text`
        if let Some(note_rest) = strip_keyword_ci(line, "note")
            && let Some(note) = parse_note(note_rest, diagram.messages.len())
        {
            for aid in &note.actor_ids {
                ensure_actor(&mut diagram, &mut actor_indices, aid);
            }
            let note_idx = diagram.notes.len();
            diagram.notes.push(note);
            for frame in &mut frame_stack {
                if let OpenFrame::Block { note_indices, .. } = frame {
                    note_indices.push(note_idx);
                }
            }
            continue;
        }

        // Control block start: loop, alt, opt, par, critical, break, rect
        if let Some((block_type, label)) = parse_block_start(line) {
            frame_stack.push(OpenFrame::Block {
                block_type,
                label: clean_label(label),
                start_index: diagram.messages.len(),
                dividers: Vec::new(),
                note_indices: Vec::new(),
            });
            continue;
        }

        // Block divider: else, and, option
        if let Some(divider_label) = parse_block_divider(line) {
            if let Some(OpenFrame::Block { dividers, .. }) = frame_stack.last_mut() {
                dividers.push(BlockDivider {
                    index: diagram.messages.len(),
                    label: clean_label(divider_label),
                });
            } else {
                warnings.push(
                    Diagnostic::warning(
                        "UNMATCHED_DIVIDER",
                        format!("Block divider outside of control block: `{line}`"),
                    )
                    .at_line(line_no),
                );
            }
            continue;
        }

        // Block / box end
        if line.eq_ignore_ascii_case("end") {
            match frame_stack.pop() {
                Some(OpenFrame::Block {
                    block_type,
                    label,
                    start_index,
                    dividers,
                    note_indices,
                }) => {
                    let end_index = diagram.messages.len().saturating_sub(1).max(start_index);
                    diagram.blocks.push(SequenceBlock {
                        block_type,
                        label,
                        start_index,
                        end_index,
                        dividers,
                        note_indices,
                    });
                }
                Some(OpenFrame::Box) => {}
                None => {
                    warnings.push(
                        Diagnostic::warning(
                            "UNMATCHED_END",
                            "Encountered `end` without an open sequence block",
                        )
                        .at_line(line_no),
                    );
                }
            }
            continue;
        }

        // Message: `FROM <arrow>[+|-] TO : LABEL`
        if let Some(mut msg) = parse_message(line) {
            ensure_actor(&mut diagram, &mut actor_indices, &msg.from);
            ensure_actor(&mut diagram, &mut actor_indices, &msg.to);
            if let Some(pending) = pending_activate.take()
                && pending == msg.to
            {
                msg.activate = true;
            }
            diagram.messages.push(msg);
            continue;
        }

        warnings.push(
            Diagnostic::warning(
                "SEQUENCE_UNRECOGNIZED_LINE",
                format!("Unrecognized sequence diagram statement skipped: `{line}`"),
            )
            .at_line(line_no),
        );
    }

    // Close any unclosed control blocks gracefully.
    while let Some(frame) = frame_stack.pop() {
        if let OpenFrame::Block {
            block_type,
            label,
            start_index,
            dividers,
            note_indices,
        } = frame
        {
            warnings.push(Diagnostic::warning(
                "UNCLOSED_BLOCK",
                format!("Sequence block `{block_type:?}` was not closed with `end`"),
            ));
            let end_index = diagram.messages.len().saturating_sub(1).max(start_index);
            diagram.blocks.push(SequenceBlock {
                block_type,
                label,
                start_index,
                end_index,
                dividers,
                note_indices,
            });
        }
    }

    Ok(diagram)
}

fn parse_actor_decl_prefix(line: &str) -> Option<(ActorType, &str)> {
    if let Some(rest) = strip_keyword_ci(line, "participant") {
        Some((ActorType::Participant, rest))
    } else if let Some(rest) = strip_keyword_ci(line, "actor") {
        Some((ActorType::Actor, rest))
    } else {
        None
    }
}

/// Split `id as Label` on the first whitespace-bounded `as`; otherwise keep the entire trimmed
/// text (which may include spaces, e.g. `participant База данных`) as both `id` and `label`.
fn split_actor_id_and_alias(rest: &str) -> (&str, &str) {
    let trimmed = rest.trim();
    if let Some((id, label)) = split_on_as_keyword(trimmed) {
        (id, label)
    } else {
        (trimmed, trimmed)
    }
}

fn split_on_as_keyword(s: &str) -> Option<(&str, &str)> {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i + 4 <= bytes.len() {
        if bytes[i].is_ascii_whitespace()
            && bytes[i + 1] == b'a'
            && bytes[i + 2] == b's'
            && bytes[i + 3].is_ascii_whitespace()
        {
            let id = s[..i].trim();
            let label = s[i + 3..].trim();
            if !id.is_empty() && !label.is_empty() {
                return Some((id, label));
            }
        }
        i += 1;
    }
    None
}

fn declare_actor(
    diagram: &mut SequenceDiagram,
    actor_indices: &mut HashMap<String, usize>,
    id: &str,
    label: String,
    actor_type: ActorType,
) {
    if let Some(&idx) = actor_indices.get(id) {
        let existing = &mut diagram.actors[idx];
        existing.label = label;
        existing.actor_type = actor_type;
    } else {
        let idx = diagram.actors.len();
        actor_indices.insert(id.to_string(), idx);
        diagram.actors.push(Actor {
            id: id.to_string(),
            label,
            actor_type,
        });
    }
}

fn ensure_actor(
    diagram: &mut SequenceDiagram,
    actor_indices: &mut HashMap<String, usize>,
    id: &str,
) {
    if !actor_indices.contains_key(id) {
        let idx = diagram.actors.len();
        actor_indices.insert(id.to_string(), idx);
        diagram.actors.push(Actor {
            id: id.to_string(),
            label: clean_label(id),
            actor_type: ActorType::Participant,
        });
    }
}

fn parse_note(rest: &str, message_count: usize) -> Option<SequenceNote> {
    let (position, after_pos) = if let Some(after) = strip_two_word_ci(rest, "left", "of") {
        (NotePosition::Left, after)
    } else if let Some(after) = strip_two_word_ci(rest, "right", "of") {
        (NotePosition::Right, after)
    } else {
        let after = strip_keyword_ci(rest, "over")?;
        (NotePosition::Over, after)
    };

    let (actors_part, text_part) = after_pos.split_once(':')?;
    let actor_ids: Vec<String> = actors_part
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if actor_ids.is_empty() {
        return None;
    }

    Some(SequenceNote {
        actor_ids,
        text: clean_label(text_part.trim()),
        position,
        after_index: message_count as isize - 1,
    })
}

fn strip_two_word_ci<'a>(s: &'a str, first: &str, second: &str) -> Option<&'a str> {
    let after_first = strip_keyword_ci(s, first)?;
    strip_keyword_ci(after_first, second)
}

fn parse_block_start(line: &str) -> Option<(BlockType, &str)> {
    const KEYWORDS: &[(&str, BlockType)] = &[
        ("loop", BlockType::Loop),
        ("alt", BlockType::Alt),
        ("opt", BlockType::Opt),
        ("par", BlockType::Par),
        ("critical", BlockType::Critical),
        ("break", BlockType::Break),
        ("rect", BlockType::Rect),
    ];
    for &(kw, block_type) in KEYWORDS {
        if let Some(rest) = strip_keyword_ci(line, kw) {
            return Some((block_type, rest));
        }
    }
    None
}

fn parse_block_divider(line: &str) -> Option<&str> {
    for kw in ["else", "and", "option"] {
        if let Some(rest) = strip_keyword_ci(line, kw) {
            return Some(rest);
        }
    }
    None
}

const UNAMBIGUOUS_ARROWS: &[(&str, LineStyle, ArrowHead)] = &[
    ("<<-->>", LineStyle::Dashed, ArrowHead::Filled),
    ("<<->>", LineStyle::Solid, ArrowHead::Filled),
    ("-->>", LineStyle::Dashed, ArrowHead::Filled),
    ("->>", LineStyle::Solid, ArrowHead::Filled),
    ("-->", LineStyle::Dashed, ArrowHead::Open),
    ("->", LineStyle::Solid, ArrowHead::Open),
    ("--)", LineStyle::Dashed, ArrowHead::Open),
    ("-)", LineStyle::Solid, ArrowHead::Open),
];

const CROSS_ARROWS: &[(&str, LineStyle, ArrowHead)] = &[
    ("--x", LineStyle::Dashed, ArrowHead::Cross),
    ("-x", LineStyle::Solid, ArrowHead::Cross),
];

fn parse_message(line: &str) -> Option<SequenceMessage> {
    let (header, raw_label) = line.split_once(':')?;
    let header = header.trim();
    if header.is_empty() {
        return None;
    }

    let (arrow_pos, arrow_len, line_style, arrow_head) =
        find_arrow_in_header(header, UNAMBIGUOUS_ARROWS)
            .or_else(|| find_arrow_in_header(header, CROSS_ARROWS))?;

    let from = header[..arrow_pos].trim();
    let after_arrow = header[arrow_pos + arrow_len..].trim_start();
    if from.is_empty() || after_arrow.is_empty() {
        return None;
    }

    let (activate, deactivate, to_raw) = if let Some(rest) = after_arrow.strip_prefix('+') {
        (true, false, rest.trim())
    } else if let Some(rest) = after_arrow.strip_prefix('-') {
        (false, true, rest.trim())
    } else {
        (false, false, after_arrow.trim())
    };

    if to_raw.is_empty() {
        return None;
    }

    Some(SequenceMessage {
        from: from.to_string(),
        to: to_raw.to_string(),
        label: clean_label(raw_label.trim()),
        line_style,
        arrow_head,
        activate,
        deactivate,
    })
}

fn find_arrow_in_header(
    header: &str,
    candidates: &[(&str, LineStyle, ArrowHead)],
) -> Option<(usize, usize, LineStyle, ArrowHead)> {
    let mut best: Option<(usize, usize, LineStyle, ArrowHead)> = None;
    for (idx, _) in header.char_indices() {
        if idx == 0 {
            continue;
        }
        let tail = &header[idx..];
        for &(op, style, head) in candidates {
            if let Some(after) = tail.strip_prefix(op)
                && !header[..idx].trim().is_empty()
                && !after.trim().is_empty()
            {
                // For `-x`, avoid matching inside a hyphenated identifier like `my-x-svc -x B`
                // when a cleaner match exists later.
                let is_cross_inside_ident = op == "-x"
                    && after.starts_with('-')
                    && after.len() > 1
                    && !after[1..].starts_with(char::is_whitespace);
                if !is_cross_inside_ident {
                    return Some((idx, op.len(), style, head));
                }
                if best.is_none() {
                    best = Some((idx, op.len(), style, head));
                }
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_diagram;
    use crate::types::Diagram;

    fn parse_seq(input: &str) -> SequenceDiagram {
        let (diagram, _) = parse_diagram(input).expect("sequence diagram should parse");
        match diagram {
            Diagram::Sequence(d) => d,
            other => panic!("expected Sequence, got {other:?}"),
        }
    }

    #[test]
    fn parses_all_arrow_types_and_activations() {
        let input = r#"
sequenceDiagram
    autonumber
    participant A as Alice<br/>Smith
    actor B as Bob &amp; Co
    A->>+B: Solid filled activate
    B-->>-A: Dashed filled deactivate
    A->B: Solid open
    B-->A: Dashed open
    A-xB: Solid cross
    B--xA: Dashed cross
    A-)B: Solid async
    B--)A: Dashed async
    A->>B: Explicit activate
    activate B
    B-->>A: Explicit deactivate
    deactivate B
"#;
        let d = parse_seq(input);
        assert!(d.autonumber);
        assert_eq!(d.actors.len(), 2);
        assert_eq!(d.actors[0].label, "Alice\nSmith");
        assert_eq!(d.actors[0].actor_type, ActorType::Participant);
        assert_eq!(d.actors[1].label, "Bob & Co");
        assert_eq!(d.actors[1].actor_type, ActorType::Actor);

        assert_eq!(d.messages.len(), 10);
        assert_eq!(
            (
                d.messages[0].line_style,
                d.messages[0].arrow_head,
                d.messages[0].activate
            ),
            (LineStyle::Solid, ArrowHead::Filled, true)
        );
        assert_eq!(
            (
                d.messages[1].line_style,
                d.messages[1].arrow_head,
                d.messages[1].deactivate
            ),
            (LineStyle::Dashed, ArrowHead::Filled, true)
        );
        assert_eq!(
            (d.messages[2].line_style, d.messages[2].arrow_head),
            (LineStyle::Solid, ArrowHead::Open)
        );
        assert_eq!(
            (d.messages[3].line_style, d.messages[3].arrow_head),
            (LineStyle::Dashed, ArrowHead::Open)
        );
        assert_eq!(
            (d.messages[4].line_style, d.messages[4].arrow_head),
            (LineStyle::Solid, ArrowHead::Cross)
        );
        assert_eq!(
            (d.messages[5].line_style, d.messages[5].arrow_head),
            (LineStyle::Dashed, ArrowHead::Cross)
        );
        assert_eq!(
            (d.messages[6].line_style, d.messages[6].arrow_head),
            (LineStyle::Solid, ArrowHead::Open)
        );
        assert_eq!(
            (d.messages[7].line_style, d.messages[7].arrow_head),
            (LineStyle::Dashed, ArrowHead::Open)
        );
        assert!(d.messages[8].activate);
        assert!(d.messages[9].deactivate);
    }

    #[test]
    fn parses_blocks_dividers_nested_and_notes() {
        let input = r#"
sequenceDiagram
    note left of A: Before first
    alt Success
        A->>B: Try
        critical Connect
            B->>C: Dial
        option Timeout
            B-->>A: Retry
        end
    else Failure
        A->>B: Fallback
    end
    par Branch 1
        A->>B: Task 1
    and Branch 2
        A->>C: Task 2
    end
    Note over A,C: All done<br/>cleanly
    note right of C: Final note
"#;
        let d = parse_seq(input);
        assert_eq!(d.notes.len(), 3);
        assert_eq!(d.notes[0].position, NotePosition::Left);
        assert_eq!(d.notes[0].after_index, -1);
        assert_eq!(d.notes[1].position, NotePosition::Over);
        assert_eq!(d.notes[1].actor_ids, vec!["A", "C"]);
        assert_eq!(d.notes[1].text, "All done\ncleanly");
        assert_eq!(d.notes[2].position, NotePosition::Right);

        assert_eq!(d.blocks.len(), 3);
        // Inner `critical` closes first
        assert_eq!(d.blocks[0].block_type, BlockType::Critical);
        assert_eq!(d.blocks[0].dividers.len(), 1);
        assert_eq!(d.blocks[0].dividers[0].label, "Timeout");
        // Outer `alt` closes second
        assert_eq!(d.blocks[1].block_type, BlockType::Alt);
        assert_eq!(d.blocks[1].dividers.len(), 1);
        assert_eq!(d.blocks[1].dividers[0].label, "Failure");
        // `par` closes third
        assert_eq!(d.blocks[2].block_type, BlockType::Par);
        assert_eq!(d.blocks[2].dividers[0].label, "Branch 2");
    }

    #[test]
    fn parses_blog_multilingual_sequence_diagrams_including_spaced_cyrillic() {
        // Real zh.md sample
        let zh = r#"
sequenceDiagram
    participant 客户端
    participant 服务器
    participant 数据库
    客户端->>服务器: 发送请求
    服务器->>数据库: 查询数据
    数据库-->>服务器: 返回结果
    服务器-->>客户端: 响应数据
"#;
        let dz = parse_seq(zh);
        assert_eq!(dz.actors.len(), 3);
        assert_eq!(dz.actors[0].id, "客户端");
        assert_eq!(dz.messages.len(), 4);
        assert_eq!(dz.messages[0].label, "发送请求");

        // Real ja.md sample
        let ja = r#"
sequenceDiagram
    participant クライアント
    participant サーバー
    participant データベース
    クライアント->>サーバー: リクエスト送信
    サーバー->>データベース: データ照会
"#;
        let dj = parse_seq(ja);
        assert_eq!(dj.actors.len(), 3);
        assert_eq!(dj.messages[1].to, "データベース");

        // Real ru.md sample with SPACE in participant name (`База данных`)!
        let ru = r#"
sequenceDiagram
    participant Клиент
    participant Сервер
    participant База данных
    Клиент->>Сервер: Отправить запрос
    Сервер->>База данных: Запросить данные
    База данных-->>Сервер: Вернуть результат
    Сервер-->>Клиент: Ответ
"#;
        let dr = parse_seq(ru);
        assert_eq!(dr.actors.len(), 3);
        assert_eq!(dr.actors[2].id, "База данных");
        assert_eq!(dr.actors[2].label, "База данных");
        assert_eq!(dr.messages.len(), 4);
        assert_eq!(dr.messages[1].to, "База данных");
        assert_eq!(dr.messages[2].from, "База данных");
        assert_eq!(dr.messages[2].line_style, LineStyle::Dashed);
    }

    #[test]
    fn handles_all_block_types_boxes_colons_entities_and_hyphenated_actors() {
        let input = r#"
sequenceDiagram
    box Internal Services
        participant svc-x-1
        participant svc-x-2
    end
    loop Every 5s
        svc-x-1->>svc-x-2: GET https://api.local:8443/v1?a=1&amp;b=2
    end
    opt Cache hit
        svc-x-2-->>svc-x-1: 200 OK
    end
    break On fatal
        svc-x-1-xsvc-x-2: Abort
    end
    rect rgb(200, 220, 255)
        svc-x-1->svc-x-2: Highlighted
    end
"#;
        let (diag, warnings) = parse_diagram(input).unwrap();
        assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
        let Diagram::Sequence(d) = diag else {
            panic!("expected sequence");
        };
        assert_eq!(d.blocks.len(), 4);
        assert_eq!(d.blocks[0].block_type, BlockType::Loop);
        assert_eq!(d.blocks[1].block_type, BlockType::Opt);
        assert_eq!(d.blocks[2].block_type, BlockType::Break);
        assert_eq!(d.blocks[3].block_type, BlockType::Rect);
        assert_eq!(d.messages[0].label, "GET https://api.local:8443/v1?a=1&b=2");
        assert_eq!(d.messages[2].from, "svc-x-1");
        assert_eq!(d.messages[2].to, "svc-x-2");
        assert_eq!(d.messages[2].arrow_head, ArrowHead::Cross);
    }

    #[test]
    fn tracks_lexical_block_note_indices_and_excludes_post_end_notes() {
        let input = r#"
sequenceDiagram
    participant A as 用户
    participant B as 网关
    participant C as 缓存
    participant D as 数据库
    alt 库存充足
        B->>D: INSERT order
        loop 同步落盘
            D-->>B: order_id=9527
            Note right of D: 写入订单与扣减库存
        end
        Note over B,D: 仍在 alt 内
    else 库存不足
        B-->>A: 409 Conflict
    end
    Note over A,D: 全链路事务结束
    Note right of D: 写入订单与扣减库存
"#;
        let d = parse_seq(input);
        assert_eq!(d.notes.len(), 4);
        assert_eq!(d.blocks.len(), 2);

        // Inner `loop` closes first and owns only note 0.
        let lp = &d.blocks[0];
        assert_eq!(lp.block_type, BlockType::Loop);
        assert_eq!(lp.note_indices, vec![0]);

        // Outer `alt` closes second and owns notes 0 & 1, but NOT post-`end` notes 2 & 3
        // (even though note 3 has identical text to note 0!).
        let alt = &d.blocks[1];
        assert_eq!(alt.block_type, BlockType::Alt);
        assert_eq!(alt.note_indices, vec![0, 1]);
    }
}
