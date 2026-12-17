//! Sequence diagram Unicode/ASCII renderer.
//!
//! Features:
//! - Participant boxes & stick-figure Actor headers/footers with exact CJK alignment
//! - Vertical lifelines, activation bars, solid/dashed/open/cross arrows, autonumbering
//! - Self-message loops (multiline-safe), Notes (`left`/`right`/`over`, including before msg 0)
//! - Nested control blocks (`loop`/`alt`/`opt`/`par`/`critical`/`break`/`rect` + dividers)

use std::collections::BTreeMap;

use crate::error::Result;
use crate::text_metrics::str_display_width;
use crate::types::{
    Actor, ActorType, ArrowHead, AsciiRenderOptions, BlockType, LineStyle, NotePosition,
    SequenceDiagram, SequenceNote,
};

use super::{BoxCorners, Canvas, CellRole};

struct PlacedNote {
    x_signed: isize,
    y: usize,
    width: usize,
    lines: Vec<String>,
}

struct BlockLayout {
    block_idx: usize,
    top_y: usize,
    bot_y: usize,
    left_signed: isize,
    right_signed: isize,
    divider_ys: Vec<(usize, String)>,
}

/// Render a `SequenceDiagram` into Unicode/ASCII art.
pub fn render_sequence_ascii(
    diagram: &SequenceDiagram,
    options: &AsciiRenderOptions,
) -> Result<String> {
    if diagram.actors.is_empty() {
        return Ok(String::new());
    }

    let use_ascii = options.use_ascii();
    let pad = options.box_border_padding().max(1);
    let n_actors = diagram.actors.len();

    let mut actor_idx: BTreeMap<&str, usize> = BTreeMap::new();
    for (i, a) in diagram.actors.iter().enumerate() {
        actor_idx.insert(a.id.as_str(), i);
    }

    // 1. Measure actor headers (boxes for Participant, stick-figure + label for Actor).
    let actor_widths: Vec<usize> = diagram
        .actors
        .iter()
        .map(|a| actor_header_width(a, pad))
        .collect();
    let half_w: Vec<usize> = actor_widths.iter().map(|&w| w.div_ceil(2)).collect();
    let header_h = diagram
        .actors
        .iter()
        .map(actor_header_height)
        .max()
        .unwrap_or(3)
        .max(3);
    let footer_h = diagram
        .actors
        .iter()
        .map(|a| a.label.split('\n').count().max(1) + 2)
        .max()
        .unwrap_or(3);

    // Pre-format message labels (honoring autonumber).
    let formatted_labels: Vec<String> = diagram
        .messages
        .iter()
        .enumerate()
        .map(|(idx, m)| {
            if diagram.autonumber {
                if m.label.is_empty() {
                    format!("{}.", idx + 1)
                } else {
                    format!("{}. {}", idx + 1, m.label)
                }
            } else {
                m.label.clone()
            }
        })
        .collect();

    // 2. Compute dynamic minimum gaps between adjacent lifelines.
    let mut adj_gap = vec![0usize; n_actors.saturating_sub(1)];
    const SELF_LOOP_W: usize = 4;

    for (m_idx, msg) in diagram.messages.iter().enumerate() {
        let Some(&fi) = actor_idx.get(msg.from.as_str()) else {
            continue;
        };
        let Some(&ti) = actor_idx.get(msg.to.as_str()) else {
            continue;
        };
        let label_w = max_line_display_width(&formatted_labels[m_idx]);
        if fi == ti {
            // Leave enough room to the right of a self-message before the next lifeline.
            if fi + 1 < n_actors {
                let needed = SELF_LOOP_W + 2 + label_w + 3;
                adj_gap[fi] = adj_gap[fi].max(needed);
            }
        } else {
            let lo = fi.min(ti);
            let hi = fi.max(ti);
            let num_gaps = hi - lo;
            let needed = label_w + 4;
            let per_gap = needed.div_ceil(num_gaps);
            for slot in &mut adj_gap[lo..hi] {
                *slot = (*slot).max(per_gap);
            }
        }
    }

    // Also widen gaps slightly for notes placed between adjacent actors.
    for note in &diagram.notes {
        if note.actor_ids.len() >= 2
            && let (Some(&a1), Some(&a2)) = (
                actor_idx.get(note.actor_ids[0].as_str()),
                actor_idx.get(note.actor_ids[1].as_str()),
            )
        {
            let lo = a1.min(a2);
            let hi = a1.max(a2);
            if hi > lo {
                let note_w = max_line_display_width(&note.text) + 4;
                let per_gap = note_w.div_ceil(hi - lo);
                for slot in &mut adj_gap[lo..hi] {
                    *slot = (*slot).max(per_gap);
                }
            }
        }
    }

    // 3. Initial lifeline X positions (in signed coords before left-margin normalization).
    let mut ll_x_signed: Vec<isize> = Vec::with_capacity(n_actors);
    ll_x_signed.push(half_w[0] as isize);
    for i in 1..n_actors {
        let min_box_gap = half_w[i - 1] + half_w[i] + 3;
        let gap = min_box_gap.max(adj_gap[i - 1] + 2).max(10);
        ll_x_signed.push(ll_x_signed[i - 1] + gap as isize);
    }

    // 4. Vertical layout: blocks, dividers, messages, notes (including after_index < 0).
    let mut msg_label_y = vec![0usize; diagram.messages.len()];
    let mut msg_arrow_y = vec![0usize; diagram.messages.len()];
    let mut block_start_y: BTreeMap<usize, usize> = BTreeMap::new();
    let mut block_end_y: BTreeMap<usize, usize> = BTreeMap::new();
    let mut div_y: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let mut placed_notes: Vec<PlacedNote> = Vec::new();

    let mut cur_y = header_h;

    // Leading notes (after_index < 0) placed before the first message.
    for note in diagram.notes.iter().filter(|n| n.after_index < 0) {
        cur_y += 1;
        let pn = layout_note(note, cur_y, &actor_idx, &ll_x_signed);
        cur_y += pn.lines.len() + 2;
        placed_notes.push(pn);
    }

    for m in 0..diagram.messages.len() {
        // Open blocks starting at message `m`.
        for (b_idx, block) in diagram.blocks.iter().enumerate() {
            if block.start_index == m && block.start_index <= block.end_index {
                cur_y += 1;
                block_start_y.insert(b_idx, cur_y);
                cur_y += 2; // top border + header breathing room
            }
        }

        // Dividers at message `m`.
        for (b_idx, block) in diagram.blocks.iter().enumerate() {
            for (d_idx, div) in block.dividers.iter().enumerate() {
                if div.index == m {
                    cur_y += 1;
                    div_y.insert((b_idx, d_idx), cur_y);
                    cur_y += 1;
                }
            }
        }

        cur_y += 1; // blank row before message

        let msg = &diagram.messages[m];
        let is_self = msg.from == msg.to;
        let label_lines = formatted_labels[m].split('\n').count().max(1);

        if is_self {
            msg_arrow_y[m] = cur_y;
            msg_label_y[m] = cur_y + 1;
            cur_y += label_lines + 2; // top-arm + label row(s) + bottom-arm
        } else {
            msg_label_y[m] = cur_y;
            msg_arrow_y[m] = cur_y + label_lines;
            cur_y += label_lines + 1;
        }

        // Notes after message `m`.
        for note in diagram.notes.iter().filter(|n| n.after_index == m as isize) {
            cur_y += 1;
            let pn = layout_note(note, cur_y, &actor_idx, &ll_x_signed);
            cur_y += pn.lines.len() + 2;
            placed_notes.push(pn);
        }

        // Close blocks ending at message `m` (innermost first).
        for (b_idx, block) in diagram.blocks.iter().enumerate().rev() {
            if block.end_index == m && block_start_y.contains_key(&b_idx) {
                cur_y += 1;
                block_end_y.insert(b_idx, cur_y);
                cur_y += 1;
            }
        }
    }

    // Trailing notes (after_index >= messages.len()).
    let msg_len_i = diagram.messages.len() as isize;
    for note in diagram.notes.iter().filter(|n| n.after_index >= msg_len_i) {
        cur_y += 1;
        let pn = layout_note(note, cur_y, &actor_idx, &ll_x_signed);
        cur_y += pn.lines.len() + 2;
        placed_notes.push(pn);
    }

    cur_y += 1;
    let footer_y = cur_y;
    let total_h = footer_y + footer_h;

    // 5. Compute control block horizontal bounds (nested blocks get extra outer margin).
    let mut block_layouts: Vec<BlockLayout> = Vec::new();
    for (b_idx, block) in diagram.blocks.iter().enumerate() {
        let (Some(&top_y), Some(&bot_y)) = (block_start_y.get(&b_idx), block_end_y.get(&b_idx))
        else {
            continue;
        };
        // Count how many other active blocks this block strictly contains (for nesting margin).
        let nesting_children = diagram
            .blocks
            .iter()
            .enumerate()
            .filter(|&(other_idx, other)| {
                other_idx != b_idx
                    && other.start_index >= block.start_index
                    && other.end_index <= block.end_index
                    && (other.start_index > block.start_index
                        || other.end_index < block.end_index
                        || other_idx > b_idx)
            })
            .count();

        let mut min_lx = isize::MAX;
        let mut max_lx = isize::MIN;
        let end_m = block
            .end_index
            .min(diagram.messages.len().saturating_sub(1));
        for msg in &diagram.messages[block.start_index..=end_m] {
            if let Some(&fi) = actor_idx.get(msg.from.as_str()) {
                min_lx = min_lx.min(ll_x_signed[fi]);
                max_lx = max_lx.max(ll_x_signed[fi]);
            }
            if let Some(&ti) = actor_idx.get(msg.to.as_str()) {
                min_lx = min_lx.min(ll_x_signed[ti]);
                max_lx = max_lx.max(ll_x_signed[ti]);
            }
        }
        if min_lx == isize::MAX {
            min_lx = ll_x_signed[0];
            max_lx = *ll_x_signed.last().unwrap();
        }

        let margin = (4 + nesting_children * 2) as isize;
        let left_signed = min_lx - margin;
        let mut right_signed = max_lx + margin;

        // Ensure block frame is wide enough for header & every divider label (no CJK truncation!).
        let hdr = format_block_header(block.block_type, &block.label);
        let mut min_inner_w = str_display_width(&hdr) + 4;
        let mut divider_ys = Vec::new();
        for (d_idx, div) in block.dividers.iter().enumerate() {
            if let Some(&dy) = div_y.get(&(b_idx, d_idx)) {
                let d_hdr = if div.label.is_empty() {
                    "else".to_string()
                } else {
                    format!("[{}]", div.label)
                };
                min_inner_w = min_inner_w.max(str_display_width(&d_hdr) + 4);
                divider_ys.push((dy, d_hdr));
            }
        }
        let min_right = left_signed + min_inner_w as isize + 1;
        if right_signed < min_right {
            right_signed = min_right;
        }

        block_layouts.push(BlockLayout {
            block_idx: b_idx,
            top_y,
            bot_y,
            left_signed,
            right_signed,
            divider_ys,
        });
    }

    // 6. Compute left shift so every actor box, note, and block has x >= 0.
    let mut min_x: isize = 0;
    for (i, &lx) in ll_x_signed.iter().enumerate() {
        min_x = min_x.min(lx - (actor_widths[i] / 2) as isize);
    }
    for np in &placed_notes {
        min_x = min_x.min(np.x_signed);
    }
    for bl in &block_layouts {
        min_x = min_x.min(bl.left_signed);
    }
    let shift_x: isize = if min_x < 0 { -min_x } else { 0 };
    let ll_x: Vec<usize> = ll_x_signed
        .iter()
        .map(|&x| (x + shift_x) as usize)
        .collect();

    // 7. Compute total canvas width and allocate canvas.
    let mut total_w = 1usize;
    for (i, &lx) in ll_x.iter().enumerate() {
        total_w = total_w.max(lx + half_w[i] + 2);
    }
    for (m_idx, msg) in diagram.messages.iter().enumerate() {
        if msg.from == msg.to
            && let Some(&fi) = actor_idx.get(msg.from.as_str())
        {
            let lw = max_line_display_width(&formatted_labels[m_idx]);
            total_w = total_w.max(ll_x[fi] + SELF_LOOP_W + 2 + lw + 2);
        }
    }
    for np in &placed_notes {
        let nx = (np.x_signed + shift_x) as usize;
        total_w = total_w.max(nx + np.width + 1);
    }
    for bl in &block_layouts {
        let rx = (bl.right_signed + shift_x) as usize;
        total_w = total_w.max(rx + 2);
    }

    let mut canvas = Canvas::new(total_w, total_h);

    let h_ch = if use_ascii { '-' } else { '─' };
    let v_ch = if use_ascii { '|' } else { '│' };
    let dash_h = if use_ascii { '.' } else { '┄' };

    // 8. Draw vertical lifelines.
    for &lx in &ll_x {
        for y in header_h..=footer_y {
            canvas.set(lx, y, v_ch, CellRole::Line);
        }
    }

    // 9. Draw activation spans on lifelines.
    let activations = compute_activations(diagram, &actor_idx, &msg_arrow_y, footer_y);
    let act_ch = if use_ascii { '#' } else { '┃' };
    for (a_idx, start_y, end_y) in activations {
        let lx = ll_x[a_idx];
        for y in start_y..=end_y.min(footer_y.saturating_sub(1)) {
            canvas.set(lx, y, act_ch, CellRole::Accent);
        }
    }

    // 10. Draw control blocks (frames + headers + dashed dividers).
    let corners = BoxCorners::single(use_ascii);
    let div_l = if use_ascii { '+' } else { '├' };
    let div_r = if use_ascii { '+' } else { '┤' };
    for bl in &block_layouts {
        let b_left = (bl.left_signed + shift_x) as usize;
        let b_right = (bl.right_signed + shift_x) as usize;
        let bw = b_right.saturating_sub(b_left) + 1;
        let bh = bl.bot_y.saturating_sub(bl.top_y) + 1;
        canvas.draw_box(b_left, bl.top_y, bw, bh, corners, CellRole::Border);

        let block = &diagram.blocks[bl.block_idx];
        let hdr = format_block_header(block.block_type, &block.label);
        canvas.draw_text(b_left + 2, bl.top_y, &format!(" {hdr} "), CellRole::Accent);

        for (dy, d_hdr) in &bl.divider_ys {
            canvas.set(b_left, *dy, div_l, CellRole::Junction);
            for x in (b_left + 1)..b_right {
                canvas.set(x, *dy, dash_h, CellRole::Line);
            }
            canvas.set(b_right, *dy, div_r, CellRole::Junction);
            canvas.draw_text(b_left + 2, *dy, &format!(" {d_hdr} "), CellRole::Accent);
        }
    }

    // 11. Draw actor headers and footers (over lifelines).
    for (i, actor) in diagram.actors.iter().enumerate() {
        draw_actor_header(&mut canvas, ll_x[i], header_h, actor, pad, use_ascii);
        draw_participant_box(&mut canvas, ll_x[i], footer_y, &actor.label, pad, use_ascii);
        if !use_ascii {
            if actor.actor_type == ActorType::Participant {
                canvas.set(ll_x[i], header_h - 1, '┬', CellRole::Junction);
            }
            canvas.set(ll_x[i], footer_y, '┴', CellRole::Junction);
        }
    }

    // 12. Draw messages (normal arrows & self-loops).
    for (m_idx, msg) in diagram.messages.iter().enumerate() {
        let (Some(&fi), Some(&ti)) = (
            actor_idx.get(msg.from.as_str()),
            actor_idx.get(msg.to.as_str()),
        ) else {
            continue;
        };
        let from_x = ll_x[fi];
        let to_x = ll_x[ti];
        let line_ch = match msg.line_style {
            LineStyle::Solid => h_ch,
            LineStyle::Dashed => dash_h,
        };
        let label_lines: Vec<&str> = formatted_labels[m_idx].split('\n').collect();

        if fi == ti {
            let y0 = msg_arrow_y[m_idx];
            let loop_h = label_lines.len() + 1;
            let y_bot = y0 + loop_h;

            canvas.set(
                from_x,
                y0,
                if use_ascii { '+' } else { '├' },
                CellRole::Junction,
            );
            for x in (from_x + 1)..(from_x + SELF_LOOP_W) {
                canvas.set(x, y0, line_ch, CellRole::Line);
            }
            canvas.set(
                from_x + SELF_LOOP_W,
                y0,
                if use_ascii { '+' } else { '┐' },
                CellRole::Corner,
            );

            for (li, line) in label_lines.iter().enumerate() {
                let row = y0 + 1 + li;
                canvas.set(from_x + SELF_LOOP_W, row, v_ch, CellRole::Line);
                if !line.is_empty() {
                    canvas.draw_text(from_x + SELF_LOOP_W + 2, row, line, CellRole::Text);
                }
            }

            let ah = arrow_head_char(msg.arrow_head, false, use_ascii);
            canvas.set(from_x, y_bot, ah, CellRole::Arrow);
            for x in (from_x + 1)..(from_x + SELF_LOOP_W) {
                canvas.set(x, y_bot, line_ch, CellRole::Line);
            }
            canvas.set(
                from_x + SELF_LOOP_W,
                y_bot,
                if use_ascii { '+' } else { '┘' },
                CellRole::Corner,
            );
        } else {
            let label_y = msg_label_y[m_idx];
            let arrow_y = msg_arrow_y[m_idx];
            let ltr = from_x < to_x;
            let mid_x = (from_x + to_x) / 2;

            for (li, line) in label_lines.iter().enumerate() {
                if !line.is_empty() {
                    canvas.draw_text_centered(mid_x, label_y + li, line, CellRole::Text);
                }
            }

            if ltr {
                if !use_ascii {
                    canvas.set(from_x, arrow_y, '├', CellRole::Junction);
                }
                for x in (from_x + 1)..to_x {
                    canvas.set(x, arrow_y, line_ch, CellRole::Line);
                }
                let ah = arrow_head_char(msg.arrow_head, true, use_ascii);
                canvas.set(
                    to_x.saturating_sub(1).max(from_x + 1),
                    arrow_y,
                    ah,
                    CellRole::Arrow,
                );
            } else {
                if !use_ascii {
                    canvas.set(from_x, arrow_y, '┤', CellRole::Junction);
                }
                for x in (to_x + 1)..from_x {
                    canvas.set(x, arrow_y, line_ch, CellRole::Line);
                }
                let ah = arrow_head_char(msg.arrow_head, false, use_ascii);
                canvas.set(to_x + 1, arrow_y, ah, CellRole::Arrow);
            }
        }
    }

    // 13. Draw Note boxes on top so they are always clean and readable.
    for np in &placed_notes {
        let nx = (np.x_signed + shift_x) as usize;
        canvas.draw_multi_box(
            nx,
            np.y,
            std::slice::from_ref(&np.lines),
            1,
            use_ascii,
            false,
        );
    }

    Ok(canvas.render(options))
}

fn max_line_display_width(s: &str) -> usize {
    s.split('\n').map(str_display_width).max().unwrap_or(0)
}

fn actor_header_width(actor: &Actor, pad: usize) -> usize {
    let label_w = max_line_display_width(&actor.label).max(1);
    match actor.actor_type {
        ActorType::Participant => label_w + 2 * pad + 2,
        ActorType::Actor => label_w.max(3) + 2,
    }
}

fn actor_header_height(actor: &Actor) -> usize {
    let lines = actor.label.split('\n').count().max(1);
    match actor.actor_type {
        ActorType::Participant => lines + 2,
        ActorType::Actor => 3 + lines,
    }
}

fn draw_actor_header(
    canvas: &mut Canvas,
    cx: usize,
    header_h: usize,
    actor: &Actor,
    pad: usize,
    use_ascii: bool,
) {
    match actor.actor_type {
        ActorType::Participant => {
            let h = actor.label.split('\n').count().max(1) + 2;
            let top_y = header_h.saturating_sub(h);
            draw_participant_box(canvas, cx, top_y, &actor.label, pad, use_ascii);
        }
        ActorType::Actor => {
            let lines: Vec<&str> = actor.label.split('\n').collect();
            let h = 3 + lines.len().max(1);
            let top_y = header_h.saturating_sub(h);
            let head = if use_ascii { " o " } else { " ○ " };
            canvas.draw_text_centered(cx, top_y, head, CellRole::Border);
            canvas.draw_text_centered(cx, top_y + 1, "/|\\", CellRole::Border);
            canvas.draw_text_centered(cx, top_y + 2, "/ \\", CellRole::Border);
            for (i, line) in lines.iter().enumerate() {
                canvas.draw_text_centered(cx, top_y + 3 + i, line, CellRole::Text);
            }
        }
    }
}

fn draw_participant_box(
    canvas: &mut Canvas,
    cx: usize,
    top_y: usize,
    label: &str,
    pad: usize,
    use_ascii: bool,
) {
    let lines: Vec<String> = label.split('\n').map(str::to_string).collect();
    let max_w = lines
        .iter()
        .map(|l| str_display_width(l))
        .max()
        .unwrap_or(0)
        .max(1);
    let box_w = max_w + 2 * pad + 2;
    let left = cx.saturating_sub(box_w / 2);
    canvas.draw_multi_box(left, top_y, &[lines], pad, use_ascii, true);
}

fn layout_note(
    note: &SequenceNote,
    y: usize,
    actor_idx: &BTreeMap<&str, usize>,
    ll_x: &[isize],
) -> PlacedNote {
    let lines: Vec<String> = note.text.split('\n').map(str::to_string).collect();
    let max_w = lines
        .iter()
        .map(|l| str_display_width(l))
        .max()
        .unwrap_or(0)
        .max(1);
    let width = max_w + 4;

    let first_idx = note
        .actor_ids
        .first()
        .and_then(|id| actor_idx.get(id.as_str()).copied())
        .unwrap_or(0);
    let a1_x = ll_x[first_idx];

    let x_signed = match note.position {
        NotePosition::Left => a1_x - width as isize - 2,
        NotePosition::Right => a1_x + 2,
        NotePosition::Over => {
            if note.actor_ids.len() >= 2
                && let Some(&second_idx) = actor_idx.get(note.actor_ids[1].as_str())
            {
                let mid = (a1_x + ll_x[second_idx]) / 2;
                mid - (width / 2) as isize
            } else {
                a1_x - (width / 2) as isize
            }
        }
    };

    PlacedNote {
        x_signed,
        y,
        width,
        lines,
    }
}

fn format_block_header(bt: BlockType, label: &str) -> String {
    let kw = bt.as_str();
    if label.trim().is_empty() {
        kw.to_string()
    } else {
        format!("{kw} [{}]", label.trim())
    }
}

fn arrow_head_char(head: ArrowHead, ltr: bool, use_ascii: bool) -> char {
    if use_ascii {
        match head {
            ArrowHead::Filled | ArrowHead::Open => {
                if ltr {
                    '>'
                } else {
                    '<'
                }
            }
            ArrowHead::Cross => 'x',
        }
    } else {
        match head {
            ArrowHead::Filled => {
                if ltr {
                    '►'
                } else {
                    '◄'
                }
            }
            ArrowHead::Open => {
                if ltr {
                    '▷'
                } else {
                    '◁'
                }
            }
            ArrowHead::Cross => '×',
        }
    }
}

fn compute_activations(
    diagram: &SequenceDiagram,
    actor_idx: &BTreeMap<&str, usize>,
    msg_arrow_y: &[usize],
    footer_y: usize,
) -> Vec<(usize, usize, usize)> {
    let mut stacks: Vec<Vec<usize>> = vec![Vec::new(); diagram.actors.len()];
    let mut spans: Vec<(usize, usize, usize)> = Vec::new();

    for (m_idx, msg) in diagram.messages.iter().enumerate() {
        let y = msg_arrow_y[m_idx];
        if msg.activate
            && let Some(&ti) = actor_idx.get(msg.to.as_str())
        {
            stacks[ti].push(y);
        }
        if msg.deactivate
            && let Some(&fi) = actor_idx.get(msg.from.as_str())
            && let Some(start_y) = stacks[fi].pop()
        {
            spans.push((fi, start_y, y));
        }
    }

    for (a_idx, st) in stacks.into_iter().enumerate() {
        for start_y in st {
            spans.push((a_idx, start_y, footer_y.saturating_sub(1)));
        }
    }

    spans
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{BlockDivider, ColorMode, SequenceBlock, SequenceMessage};

    fn make_cjk_sequence() -> SequenceDiagram {
        SequenceDiagram {
            actors: vec![
                Actor {
                    id: "client".into(),
                    label: "客户端".into(),
                    actor_type: ActorType::Actor,
                },
                Actor {
                    id: "server".into(),
                    label: "服务器".into(),
                    actor_type: ActorType::Participant,
                },
                Actor {
                    id: "db".into(),
                    label: "データベース".into(),
                    actor_type: ActorType::Participant,
                },
            ],
            messages: vec![
                SequenceMessage {
                    from: "client".into(),
                    to: "server".into(),
                    label: "发送认证请求".into(),
                    line_style: LineStyle::Solid,
                    arrow_head: ArrowHead::Filled,
                    activate: true,
                    deactivate: false,
                },
                SequenceMessage {
                    from: "server".into(),
                    to: "db".into(),
                    label: "查询用户数据".into(),
                    line_style: LineStyle::Solid,
                    arrow_head: ArrowHead::Filled,
                    activate: false,
                    deactivate: false,
                },
                SequenceMessage {
                    from: "db".into(),
                    to: "server".into(),
                    label: "返回结果".into(),
                    line_style: LineStyle::Dashed,
                    arrow_head: ArrowHead::Filled,
                    activate: false,
                    deactivate: false,
                },
                SequenceMessage {
                    from: "server".into(),
                    to: "server".into(),
                    label: "刷新缓存".into(),
                    line_style: LineStyle::Solid,
                    arrow_head: ArrowHead::Open,
                    activate: false,
                    deactivate: false,
                },
                SequenceMessage {
                    from: "server".into(),
                    to: "client".into(),
                    label: "响应数据".into(),
                    line_style: LineStyle::Dashed,
                    arrow_head: ArrowHead::Cross,
                    activate: false,
                    deactivate: true,
                },
            ],
            blocks: vec![SequenceBlock {
                block_type: BlockType::Alt,
                label: "缓存未命中".into(),
                start_index: 1,
                end_index: 2,
                dividers: vec![BlockDivider {
                    index: 2,
                    label: "成功返回".into(),
                }],
                note_indices: Vec::new(),
            }],
            notes: vec![
                SequenceNote {
                    actor_ids: vec!["client".into()],
                    text: "前置注释".into(),
                    position: NotePosition::Left,
                    after_index: -1,
                },
                SequenceNote {
                    actor_ids: vec!["server".into(), "db".into()],
                    text: "事务完成".into(),
                    position: NotePosition::Over,
                    after_index: 2,
                },
            ],
            autonumber: true,
        }
    }

    #[test]
    fn renders_cjk_sequence_with_blocks_notes_self_loop_and_activations() {
        let diag = make_cjk_sequence();
        let out = render_sequence_ascii(&diag, &AsciiRenderOptions::default()).unwrap();
        for expected in [
            "客户端",
            "服务器",
            "データベース",
            "1. 发送认证请求",
            "2. 查询用户数据",
            "4. 刷新缓存",
            "alt [缓存未命中]",
            "[成功返回]",
            "前置注释",
            "事务完成",
            "┃",
            "×",
        ] {
            assert!(out.contains(expected), "missing '{expected}' in:\n{out}");
        }
    }

    #[test]
    fn participant_box_rows_have_exact_equal_width_for_cjk_ja_ru() {
        let diag = SequenceDiagram {
            actors: vec![
                Actor {
                    id: "a".into(),
                    label: "开始编译".into(),
                    actor_type: ActorType::Participant,
                },
                Actor {
                    id: "b".into(),
                    label: "待機中".into(),
                    actor_type: ActorType::Participant,
                },
                Actor {
                    id: "c".into(),
                    label: "Сервер".into(),
                    actor_type: ActorType::Participant,
                },
            ],
            messages: vec![SequenceMessage {
                from: "a".into(),
                to: "b".into(),
                label: "测试".into(),
                line_style: LineStyle::Solid,
                arrow_head: ArrowHead::Filled,
                activate: false,
                deactivate: false,
            }],
            ..Default::default()
        };
        let out = render_sequence_ascii(&diag, &AsciiRenderOptions::default()).unwrap();
        let lines: Vec<&str> = out.lines().collect();
        // Top 3 rows are the 3 aligned participant header boxes.
        let w0 = str_display_width(lines[0]);
        assert_eq!(
            str_display_width(lines[1]),
            w0,
            "header row 1 misaligned:\n{out}"
        );
        assert_eq!(
            str_display_width(lines[2]),
            w0,
            "header row 2 misaligned:\n{out}"
        );
    }

    #[test]
    fn pure_ascii_and_ansi_modes_work() {
        let diag = SequenceDiagram {
            actors: vec![
                Actor {
                    id: "a".into(),
                    label: "Alice".into(),
                    actor_type: ActorType::Actor,
                },
                Actor {
                    id: "b".into(),
                    label: "Bob".into(),
                    actor_type: ActorType::Participant,
                },
            ],
            messages: vec![SequenceMessage {
                from: "a".into(),
                to: "b".into(),
                label: "Ping".into(),
                line_style: LineStyle::Dashed,
                arrow_head: ArrowHead::Cross,
                activate: true,
                deactivate: false,
            }],
            ..Default::default()
        };
        let ascii = render_sequence_ascii(
            &diag,
            &AsciiRenderOptions {
                use_ascii: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(ascii.is_ascii(), "non-ASCII found:\n{ascii}");
        assert!(ascii.contains("Ping"));

        let colored = render_sequence_ascii(
            &diag,
            &AsciiRenderOptions {
                color_mode: Some(ColorMode::Truecolor),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(colored.contains("\x1b[38;2;"));
    }
}
