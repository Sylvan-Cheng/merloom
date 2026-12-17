//! Sequence diagram timeline layout engine with CJK-aware dynamic column spacing,
//! stack-aware nested activations, nested control blocks & dividers, and symmetric padding.

use std::collections::{BTreeMap, BTreeSet};

use crate::error::Result;
use crate::layout::bounds::Bounds2D;
use crate::text_metrics::{
    FONT_SIZE_EDGE, FONT_SIZE_NODE, FONT_WEIGHT_EDGE, FONT_WEIGHT_GROUP, FONT_WEIGHT_NODE,
    measure_multiline_text, measure_text_width,
};
use crate::types::{
    Activation, ActorType, BlockType, Lifeline, NotePosition, PositionedActor, PositionedBlock,
    PositionedBlockDivider, PositionedMessage, PositionedNote, PositionedSequenceDiagram,
    RenderOptions, SequenceDiagram, SequenceNote,
};

const ACTOR_MIN_WIDTH: f64 = 80.0;
const ACTOR_PAD_X: f64 = 16.0;
const ACTOR_BOX_MIN_HEIGHT: f64 = 40.0;
const STICK_FIGURE_ICON_H: f64 = 38.0;
const MIN_ACTOR_GAP: f64 = 140.0;
const HEADER_GAP: f64 = 24.0;
const MESSAGE_ROW_HEIGHT: f64 = 42.0;
const SELF_MESSAGE_HEIGHT: f64 = 28.0;
const SELF_LOOP_WIDTH: f64 = 32.0;
const ACTIVATION_WIDTH: f64 = 10.0;
const ACTIVATION_NEST_OFFSET: f64 = 4.0;
const BLOCK_PAD_X: f64 = 14.0;
const BLOCK_LEFT_MARGIN: f64 = 48.0;
const BLOCK_RIGHT_MARGIN: f64 = BLOCK_PAD_X + ACTIVATION_WIDTH * 0.5 + 7.0;
const BLOCK_PAD_TOP: f64 = 46.0;
const BLOCK_PAD_BOTTOM: f64 = 14.0;
const BLOCK_NEST_X: f64 = 14.0;
const BLOCK_NEST_TOP: f64 = 28.0;
const BLOCK_NEST_BOTTOM: f64 = 12.0;
const BLOCK_HEADER_EXTRA: f64 = 38.0;
const DIVIDER_EXTRA: f64 = 46.0;
const BLOCK_END_AFTER_EXTRA: f64 = 16.0;
const NOTE_MIN_WIDTH: f64 = 64.0;
const NOTE_PAD_X: f64 = 12.0;
const NOTE_PAD_Y: f64 = 7.0;
const NOTE_LIFELINE_GAP: f64 = 16.0;

/// Exact width of the top-left UML cut-corner keyword tab badge.
pub(crate) fn measure_block_tab_width(bt: BlockType) -> f64 {
    let kw = bt.as_str();
    (measure_text_width(kw, FONT_SIZE_EDGE, FONT_WEIGHT_GROUP) + 18.0).max(40.0)
}

/// Geometry query for shifting a block condition or divider label past left-edge
/// lifelines and activation bars.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BlockLabelPlacement {
    pub(crate) block_x: f64,
    pub(crate) block_width: f64,
    pub(crate) default_x: f64,
    pub(crate) label_cy: f64,
    pub(crate) label_h: f64,
    pub(crate) text_w: f64,
    pub(crate) tab_w: f64,
}

/// Shift a block condition or divider label strictly right of any left-edge lifeline or
/// activation bar covering its vertical band so labels never slice through activation bars.
pub(crate) fn resolve_block_label_x(
    placement: &BlockLabelPlacement,
    lifelines: &[Lifeline],
    activations: &[Activation],
) -> f64 {
    let left_zone_limit =
        (placement.block_x + placement.tab_w + 30.0).max(placement.block_x + 80.0);
    let label_left = placement.default_x - 4.0;
    let label_right = placement.default_x + placement.text_w + 6.0;
    let label_top = placement.label_cy - placement.label_h * 0.5 - 2.5;
    let label_bot = placement.label_cy + placement.label_h * 0.5 + 2.5;

    let mut shift_right_of: Option<f64> = None;

    for l in lifelines {
        if l.x < left_zone_limit
            && l.top_y <= label_bot
            && l.bottom_y >= label_top
            && l.x >= label_left
            && l.x <= label_right
        {
            let edge = l.x + ACTIVATION_WIDTH * 0.5;
            shift_right_of = Some(shift_right_of.map_or(edge, |cur| cur.max(edge)));
        }
    }

    for act in activations {
        let act_right = act.x + act.width;
        if act.x < left_zone_limit
            && act.top_y <= label_bot
            && act.bottom_y >= label_top
            && act_right >= label_left
            && act.x <= label_right
        {
            shift_right_of = Some(shift_right_of.map_or(act_right, |cur| cur.max(act_right)));
        }
    }

    if let Some(edge) = shift_right_of {
        let shifted = placement.default_x.max(edge + 10.0);
        if shifted + placement.text_w + 4.0 <= placement.block_x + placement.block_width {
            return shifted;
        }
    }
    placement.default_x
}

/// Exact horizontal width occupied by the SVG block tab badge + `[label]` condition text.
fn measure_block_header_width(bt: BlockType, label: &str) -> f64 {
    let tab_w = measure_block_tab_width(bt);
    if label.is_empty() {
        tab_w
    } else {
        let cond = format!("[{label}]");
        let cond_w = measure_text_width(&cond, FONT_SIZE_EDGE, 500);
        tab_w + 8.0 + cond_w
    }
}

/// Returns `(left_edge, right_edge)` spanning all activation bars for `actor_id` covering `msg_y`.
fn active_bar_x_bounds(
    activations: &[Activation],
    actor_id: &str,
    msg_y: f64,
) -> Option<(f64, f64)> {
    let mut left = f64::INFINITY;
    let mut right = f64::NEG_INFINITY;
    for act in activations {
        if act.actor_id == actor_id && act.top_y - 1.0 <= msg_y && msg_y <= act.bottom_y + 1.0 {
            left = left.min(act.x);
            right = right.max(act.x + act.width);
        }
    }
    if left.is_finite() {
        Some((left, right))
    } else {
        None
    }
}

/// Lay out a parsed sequence diagram into exact positioned geometry.
pub fn layout_sequence(
    diagram: &SequenceDiagram,
    options: &RenderOptions,
) -> Result<PositionedSequenceDiagram> {
    let padding = options.padding().clamp(20.0, 36.0);

    if diagram.actors.is_empty() {
        return Ok(PositionedSequenceDiagram {
            width: (padding * 2.0).max(100.0),
            height: (padding * 2.0).max(80.0),
            actors: Vec::new(),
            lifelines: Vec::new(),
            messages: Vec::new(),
            activations: Vec::new(),
            blocks: Vec::new(),
            notes: Vec::new(),
        });
    }

    // 1. Measure actor boxes (Participant boxes & Actor stick-figure + bottom label).
    let actor_metrics = measure_actors(diagram);

    // 2. Precompute block actor spans & nesting hierarchy and compute dynamic actor X positions.
    let hierarchy = build_block_hierarchy(diagram, &actor_metrics.actor_index);
    let actor_cx = compute_actor_x_positions(
        diagram,
        &actor_metrics.actor_index,
        &actor_metrics.widths,
        &hierarchy,
        padding,
    );

    let actor_y = padding;
    let max_actor_height = actor_metrics
        .heights
        .iter()
        .copied()
        .fold(ACTOR_BOX_MIN_HEIGHT, f64::max);

    // Align all actor headers along a shared bottom baseline (`actor_y + max_actor_height`)
    // so stick-figure Actor labels align visually with Participant boxes and all lifelines
    // begin at the exact same `top_y`.
    let actors: Vec<PositionedActor> = diagram
        .actors
        .iter()
        .enumerate()
        .map(|(i, a)| PositionedActor {
            id: a.id.clone(),
            label: a.label.clone(),
            actor_type: a.actor_type,
            x: actor_cx[i],
            y: actor_y + (max_actor_height - actor_metrics.heights[i]),
            width: actor_metrics.widths[i],
            height: actor_metrics.heights[i],
        })
        .collect();

    // 3. Pre-scan vertical headroom before each message index.
    let headroom = precompute_vertical_headroom(diagram);

    // 4. Walk timeline vertically: pre-notes (-1), messages, inline notes, activations,
    //    and trim message endpoints to active activation-bar outer edges.
    let actor_baseline_y = actor_y + max_actor_height;
    let timeline = walk_timeline(
        diagram,
        &actor_metrics.actor_index,
        &actor_cx,
        &headroom,
        actor_baseline_y,
    );

    // 5. Position control blocks bottom-up (innermost first, then enclosing parents).
    let blocks = layout_control_blocks(
        diagram,
        &actor_metrics.actor_index,
        &actor_cx,
        &hierarchy,
        &timeline,
    );

    // 6. Compute exact timeline bottom & build lifelines extending cleanly past all elements.
    let lifelines = build_lifelines(
        diagram,
        &actors,
        &actor_cx,
        actor_baseline_y,
        &timeline,
        &blocks,
    );

    let mut positioned = PositionedSequenceDiagram {
        width: 0.0,
        height: 0.0,
        actors,
        lifelines,
        messages: timeline.messages,
        activations: timeline.activations,
        blocks,
        notes: timeline.notes,
    };

    // 7. Symmetric Bounding-Box Normalization across ALL actors, blocks, notes, and message labels.
    let autonumber_extra = if diagram.autonumber { 24.0 } else { 0.0 };
    normalize_sequence_bounds(&mut positioned, autonumber_extra, padding);

    Ok(positioned)
}

struct ActorMeasurements {
    actor_index: BTreeMap<String, usize>,
    widths: Vec<f64>,
    heights: Vec<f64>,
}

fn measure_actors(diagram: &SequenceDiagram) -> ActorMeasurements {
    let n = diagram.actors.len();
    let mut actor_index: BTreeMap<String, usize> = BTreeMap::new();
    let mut widths = Vec::with_capacity(n);
    let mut heights = Vec::with_capacity(n);

    for (i, a) in diagram.actors.iter().enumerate() {
        actor_index.insert(a.id.clone(), i);
        let m = measure_multiline_text(&a.label, FONT_SIZE_NODE, FONT_WEIGHT_NODE);
        match a.actor_type {
            ActorType::Participant => {
                widths.push((m.width + ACTOR_PAD_X * 2.0).max(ACTOR_MIN_WIDTH));
                heights.push((m.height + 20.0).max(ACTOR_BOX_MIN_HEIGHT));
            }
            ActorType::Actor => {
                widths.push((m.width + 24.0).max(72.0));
                // Upper ~38px holds stick-figure icon; lower portion holds the label cleanly inside [y, y+height].
                heights.push((STICK_FIGURE_ICON_H + m.height + 8.0).max(58.0));
            }
        }
    }

    ActorMeasurements {
        actor_index,
        widths,
        heights,
    }
}

struct BlockHierarchy {
    nest_depth: Vec<usize>,
    encloses: Vec<Vec<usize>>,
    min_actor: Vec<usize>,
    max_actor: Vec<usize>,
    enclosed_depth: Vec<usize>,
}

fn build_block_hierarchy(
    diagram: &SequenceDiagram,
    actor_index: &BTreeMap<String, usize>,
) -> BlockHierarchy {
    let n = diagram.actors.len();
    let num_blocks = diagram.blocks.len();
    let mut nest_depth = vec![0usize; num_blocks];
    let mut encloses: Vec<Vec<usize>> = vec![Vec::new(); num_blocks];
    for (bi, b) in diagram.blocks.iter().enumerate() {
        let mut depth = 0usize;
        for (oi, o) in diagram.blocks.iter().enumerate() {
            if oi == bi {
                continue;
            }
            let encloses_b = o.start_index <= b.start_index
                && o.end_index >= b.end_index
                && (o.start_index < b.start_index || o.end_index > b.end_index || oi < bi);
            if encloses_b {
                depth += 1;
                encloses[oi].push(bi);
            }
        }
        nest_depth[bi] = depth;
    }

    let mut min_actor = vec![0usize; num_blocks];
    let mut max_actor = vec![n.saturating_sub(1); num_blocks];
    for (bi, b) in diagram.blocks.iter().enumerate() {
        let mut involved: BTreeSet<usize> = BTreeSet::new();
        if b.start_index <= b.end_index {
            for mi in b.start_index..=b.end_index {
                if let Some(m) = diagram.messages.get(mi) {
                    if let Some(&fi) = actor_index.get(&m.from) {
                        involved.insert(fi);
                    }
                    if let Some(&ti) = actor_index.get(&m.to) {
                        involved.insert(ti);
                    }
                }
            }
        }
        if let (Some(&lo), Some(&hi)) = (involved.first(), involved.last()) {
            min_actor[bi] = lo;
            max_actor[bi] = hi;
        }
    }

    // Max enclosed nesting depth below each block (0 for innermost/leaf blocks).
    let mut enclosed_depth = vec![0usize; num_blocks];
    for (bi, children) in encloses.iter().enumerate() {
        let mut max_rel = 0usize;
        for &ci in children {
            let rel = nest_depth[ci].saturating_sub(nest_depth[bi]);
            max_rel = max_rel.max(rel);
        }
        enclosed_depth[bi] = max_rel;
    }

    BlockHierarchy {
        nest_depth,
        encloses,
        min_actor,
        max_actor,
        enclosed_depth,
    }
}

fn compute_actor_x_positions(
    diagram: &SequenceDiagram,
    actor_index: &BTreeMap<String, usize>,
    actor_widths: &[f64],
    hierarchy: &BlockHierarchy,
    padding: f64,
) -> Vec<f64> {
    let n = diagram.actors.len();

    // Track which actors have any activation bar across the diagram.
    let mut actors_with_activation: BTreeSet<usize> = BTreeSet::new();
    for m in &diagram.messages {
        if m.activate
            && let Some(&idx) = actor_index.get(&m.to)
        {
            actors_with_activation.insert(idx);
        }
        if m.deactivate
            && let Some(&idx) = actor_index.get(&m.from)
        {
            actors_with_activation.insert(idx);
        }
    }

    // Compute dynamic actor center X positions honoring:
    // - adjacent actor box widths
    // - message label widths (including autonumber badge, activation offsets, & CJK text)
    // - self-message loop + label widths
    // - interior left/right note widths
    // - participant-scoped block header widths (expanding ONLY participating lanes)
    let mut gaps = vec![0.0_f64; n.saturating_sub(1)];
    for i in 0..gaps.len() {
        gaps[i] = MIN_ACTOR_GAP.max((actor_widths[i] + actor_widths[i + 1]) * 0.5 + 36.0);
    }

    let autonumber_extra = if diagram.autonumber { 24.0 } else { 0.0 };

    for msg in &diagram.messages {
        let from_idx = actor_index.get(&msg.from).copied().unwrap_or(0);
        let to_idx = actor_index.get(&msg.to).copied().unwrap_or(0);
        let label_m = measure_multiline_text(&msg.label, FONT_SIZE_EDGE, FONT_WEIGHT_EDGE);
        let lbl_w = label_m.width + autonumber_extra;

        if from_idx == to_idx {
            if from_idx < gaps.len() {
                let act_extra = if actors_with_activation.contains(&from_idx) {
                    ACTIVATION_WIDTH * 0.5
                } else {
                    0.0
                };
                let needed = act_extra + SELF_LOOP_WIDTH + 8.0 + lbl_w + 24.0;
                gaps[from_idx] = gaps[from_idx].max(needed);
            }
        } else {
            let lo = from_idx.min(to_idx);
            let hi = from_idx.max(to_idx);
            let act_extra = if actors_with_activation.contains(&from_idx) {
                ACTIVATION_WIDTH * 0.5
            } else {
                0.0
            } + if actors_with_activation.contains(&to_idx) {
                ACTIVATION_WIDTH * 0.5
            } else {
                0.0
            };
            let required = lbl_w + 42.0 + act_extra;
            let current: f64 = gaps[lo..hi].iter().sum();
            if required > current {
                let extra_each = (required - current) / ((hi - lo) as f64);
                for g in &mut gaps[lo..hi] {
                    *g += extra_each;
                }
            }
        }
    }

    // Reserve clean span strictly between each block's participating actors (`min_a..max_a`)
    // so long block headers fit inside the block without stealing space from unrelated lanes,
    // and reserve asymmetric left/right margins so top-left pentagon tabs sit strictly LEFT
    // of activation bars without getting clipped inward by midpoint clamps.
    for (bi, b) in diagram.blocks.iter().enumerate() {
        let min_a = hierarchy.min_actor[bi];
        let max_a = hierarchy.max_actor[bi];
        let tab_w = measure_block_tab_width(b.block_type);
        let left_margin = BLOCK_LEFT_MARGIN.max(tab_w + 8.0);
        let hdr_w = measure_block_header_width(b.block_type, &b.label);
        let cond_w = if b.label.is_empty() {
            0.0
        } else {
            measure_text_width(&format!("[{}]", b.label), FONT_SIZE_EDGE, 500)
        };
        let max_div_w = b
            .dividers
            .iter()
            .filter(|d| !d.label.is_empty())
            .map(|d| measure_text_width(&format!("[{}]", d.label), FONT_SIZE_EDGE, 500))
            .fold(0.0_f64, f64::max);
        let max_label_w = cond_w.max(max_div_w);
        let shifted_right_from_min = if max_label_w > 0.0 {
            ACTIVATION_WIDTH * 0.5 + 10.0 + max_label_w + 16.0
        } else {
            0.0
        };
        let needed_block_w = (hdr_w + 20.0).max(left_margin + shifted_right_from_min);

        if min_a < max_a {
            let span_for_width = (needed_block_w - (left_margin + BLOCK_RIGHT_MARGIN)).max(0.0);
            let span_for_header_clear = if max_label_w > 0.0 {
                ACTIVATION_WIDTH * 0.5 + 10.0 + max_label_w + ACTIVATION_WIDTH * 0.5 + 12.0
            } else {
                0.0
            };
            let required_span = span_for_width.max(span_for_header_clear);
            let current_span: f64 = gaps[min_a..max_a].iter().sum();
            if required_span > current_span {
                let extra_each = (required_span - current_span) / ((max_a - min_a) as f64);
                for g in &mut gaps[min_a..max_a] {
                    *g += extra_each;
                }
            }
        } else if min_a < gaps.len() {
            let right_extent = (needed_block_w - left_margin).max(BLOCK_RIGHT_MARGIN);
            gaps[min_a] = gaps[min_a].max(right_extent + BLOCK_LEFT_MARGIN + 12.0);
        }

        // Prevent blocks & nested frames from encroaching past the midpoint into adjacent lanes.
        let left_nest_margin = left_margin + (hierarchy.enclosed_depth[bi] as f64) * BLOCK_NEST_X;
        let right_nest_margin =
            BLOCK_RIGHT_MARGIN + (hierarchy.enclosed_depth[bi] as f64) * BLOCK_NEST_X;
        if min_a > 0 {
            gaps[min_a - 1] = gaps[min_a - 1]
                .max(left_nest_margin * 2.0 + 16.0)
                .max(left_nest_margin + BLOCK_RIGHT_MARGIN + 18.0);
        }
        if max_a < gaps.len() {
            gaps[max_a] = gaps[max_a]
                .max(right_nest_margin * 2.0 + 16.0)
                .max(right_nest_margin + BLOCK_LEFT_MARGIN + 18.0);
        }
    }

    // Track how many enclosing control blocks wrap each note so interior Left/Right notes
    // reserve clean clearance for both the note itself and the enclosing block border(s).
    let mut note_block_depth = vec![0usize; diagram.notes.len()];
    for b in &diagram.blocks {
        for &ni in &b.note_indices {
            if let Some(d) = note_block_depth.get_mut(ni) {
                *d += 1;
            }
        }
    }

    // Expand adjacent gaps if interior Left/Right notes sit between two lifelines.
    for (ni, note) in diagram.notes.iter().enumerate() {
        let note_w = measure_note_size(&note.text).0;
        let first_idx = note
            .actor_ids
            .first()
            .and_then(|id| actor_index.get(id).copied())
            .unwrap_or(0);
        let block_extra = if note_block_depth[ni] > 0 {
            10.0 + ((note_block_depth[ni] - 1) as f64) * BLOCK_NEST_X
        } else {
            0.0
        };
        match note.position {
            NotePosition::Right if first_idx < gaps.len() => {
                gaps[first_idx] =
                    gaps[first_idx].max(note_w + NOTE_LIFELINE_GAP * 2.0 + 12.0 + block_extra);
            }
            NotePosition::Left if first_idx > 0 => {
                gaps[first_idx - 1] =
                    gaps[first_idx - 1].max(note_w + NOTE_LIFELINE_GAP * 2.0 + 12.0 + block_extra);
            }
            _ => {}
        }
    }

    let mut actor_cx = Vec::with_capacity(n);
    let mut cur_x = padding + actor_widths[0] * 0.5;
    actor_cx.push(cur_x);
    for &gap in &gaps {
        cur_x += gap;
        actor_cx.push(cur_x);
    }
    actor_cx
}

struct VerticalHeadroom {
    ending_blocks_at_msg: BTreeMap<usize, Vec<usize>>,
    extra_before_msg: BTreeMap<usize, f64>,
}

fn precompute_vertical_headroom(diagram: &SequenceDiagram) -> VerticalHeadroom {
    // Sum divider space AND nested block header space when both occur at the same index,
    // and add post-block bottom clearance when a child block ends right before `msg_idx`.
    let mut starts_at_msg: BTreeMap<usize, usize> = BTreeMap::new();
    let mut dividers_at_msg: BTreeMap<usize, usize> = BTreeMap::new();
    let mut ending_blocks_at_msg: BTreeMap<usize, Vec<usize>> = BTreeMap::new();

    for (bi, b) in diagram.blocks.iter().enumerate() {
        *starts_at_msg.entry(b.start_index).or_insert(0) += 1;
        ending_blocks_at_msg
            .entry(b.end_index)
            .or_default()
            .push(bi);
        for div in &b.dividers {
            *dividers_at_msg.entry(div.index).or_insert(0) += 1;
        }
    }

    let mut extra_before_msg: BTreeMap<usize, f64> = BTreeMap::new();
    for msg_idx in 0..diagram.messages.len() {
        let mut extra = 0.0_f64;
        // Clearance below any inner block closing on the preceding message.
        if msg_idx > 0
            && let Some(ending) = ending_blocks_at_msg.get(&(msg_idx - 1))
            && !ending.is_empty()
        {
            extra += BLOCK_END_AFTER_EXTRA + ((ending.len() - 1) as f64) * 10.0;
        }
        // Clearance for dividers (`else` / `and` / `option`) landing at `msg_idx`.
        let div_cnt = dividers_at_msg.get(&msg_idx).copied().unwrap_or(0);
        if div_cnt > 0 {
            extra += (div_cnt as f64) * DIVIDER_EXTRA;
        }
        // Clearance for blocks starting at `msg_idx` (ADDITIVE with dividers so parent `else`
        // and nested `loop` header NEVER collide!).
        let start_cnt = starts_at_msg.get(&msg_idx).copied().unwrap_or(0);
        if start_cnt > 0 {
            extra += BLOCK_HEADER_EXTRA + ((start_cnt - 1) as f64) * BLOCK_NEST_TOP;
        }
        if extra > 0.0 {
            extra_before_msg.insert(msg_idx, extra);
        }
    }

    VerticalHeadroom {
        ending_blocks_at_msg,
        extra_before_msg,
    }
}

struct TimelineLayout {
    messages: Vec<PositionedMessage>,
    activations: Vec<Activation>,
    notes: Vec<PositionedNote>,
    note_pos_index: Vec<Option<usize>>,
    cursor_y: f64,
}

fn walk_timeline(
    diagram: &SequenceDiagram,
    actor_index: &BTreeMap<String, usize>,
    actor_cx: &[f64],
    headroom: &VerticalHeadroom,
    actor_baseline_y: f64,
) -> TimelineLayout {
    let mut notes_by_after: BTreeMap<isize, Vec<(usize, &SequenceNote)>> = BTreeMap::new();
    for (note_idx, note) in diagram.notes.iter().enumerate() {
        notes_by_after
            .entry(note.after_index)
            .or_default()
            .push((note_idx, note));
    }

    let mut cursor_y = actor_baseline_y + HEADER_GAP;
    let mut positioned_notes: Vec<PositionedNote> = Vec::with_capacity(diagram.notes.len());
    let mut note_pos_index: Vec<Option<usize>> = vec![None; diagram.notes.len()];
    let mut messages: Vec<PositionedMessage> = Vec::with_capacity(diagram.messages.len());
    let mut activation_stacks: BTreeMap<String, Vec<(f64, usize)>> = BTreeMap::new();
    let mut activations: Vec<Activation> = Vec::new();

    if let Some(pre_notes) = notes_by_after.get(&-1) {
        let mut note_y = cursor_y - 6.0;
        for &(note_idx, note) in pre_notes {
            let pn = build_positioned_note(note, note_y, actor_index, actor_cx);
            note_y += pn.height + 8.0;
            note_pos_index[note_idx] = Some(positioned_notes.len());
            positioned_notes.push(pn);
        }
        cursor_y = cursor_y.max(note_y + 22.0);
    }

    for (msg_idx, msg) in diagram.messages.iter().enumerate() {
        let from_idx = actor_index.get(&msg.from).copied().unwrap_or(0);
        let to_idx = actor_index.get(&msg.to).copied().unwrap_or(0);
        let is_self = msg.from == msg.to;

        if let Some(&extra) = headroom.extra_before_msg.get(&msg_idx) {
            cursor_y += extra;
        }

        let msg_metrics = measure_multiline_text(&msg.label, FONT_SIZE_EDGE, FONT_WEIGHT_EDGE);
        if !is_self && msg_metrics.lines.len() > 1 {
            cursor_y += (msg_metrics.lines.len() as f64 - 1.0) * msg_metrics.line_height;
        }

        let x1 = actor_cx[from_idx];
        let x2 = actor_cx[to_idx];
        let msg_y = cursor_y;

        messages.push(PositionedMessage {
            from: msg.from.clone(),
            to: msg.to.clone(),
            label: msg.label.clone(),
            line_style: msg.line_style,
            arrow_head: msg.arrow_head,
            x1,
            x2,
            y: msg_y,
            is_self,
            sequence_number: if diagram.autonumber {
                Some(msg_idx + 1)
            } else {
                None
            },
        });

        if msg.activate {
            let stack = activation_stacks.entry(msg.to.clone()).or_default();
            let depth = stack.len();
            stack.push((msg_y, depth));
        }

        if msg.deactivate
            && let Some(stack) = activation_stacks.get_mut(&msg.from)
            && let Some((start_y, depth)) = stack.pop()
        {
            let idx = actor_index.get(&msg.from).copied().unwrap_or(0);
            let x_off = (depth as f64) * ACTIVATION_NEST_OFFSET;
            activations.push(Activation {
                actor_id: msg.from.clone(),
                x: actor_cx[idx] - ACTIVATION_WIDTH * 0.5 + x_off,
                top_y: start_y,
                bottom_y: msg_y.max(start_y + 12.0),
                width: ACTIVATION_WIDTH,
            });
        }

        let self_extra = if is_self {
            SELF_MESSAGE_HEIGHT.max(msg_metrics.height + 10.0)
        } else {
            0.0
        };
        cursor_y += MESSAGE_ROW_HEIGHT + self_extra;

        if let Some(notes_for_msg) = notes_by_after.get(&(msg_idx as isize)) {
            if let Some(ending_blocks) = headroom.ending_blocks_at_msg.get(&msg_idx)
                && !ending_blocks.is_empty()
            {
                let k = ending_blocks.len();
                let mut by_level: Vec<Vec<(usize, &SequenceNote)>> = vec![Vec::new(); k + 1];
                for &(note_idx, note) in notes_for_msg {
                    let owners = ending_blocks
                        .iter()
                        .filter(|&&bi| diagram.blocks[bi].note_indices.contains(&note_idx))
                        .count();
                    by_level[owners].push((note_idx, note));
                }

                let mut note_y = msg_y + self_extra + 10.0;
                let mut running_block_bottom = msg_y + self_extra + BLOCK_PAD_BOTTOM + 6.0;
                let mut laid_out_outside_all = false;

                for level in (0..=k).rev() {
                    let level_notes = &by_level[level];
                    if !level_notes.is_empty() {
                        if level < k {
                            note_y = note_y.max(running_block_bottom + BLOCK_END_AFTER_EXTRA);
                        }
                        let mut level_max_bottom: Option<f64> = None;
                        for &(note_idx, note) in level_notes {
                            let pn = build_positioned_note(note, note_y, actor_index, actor_cx);
                            let nb = pn.y + pn.height;
                            level_max_bottom = Some(match level_max_bottom {
                                Some(cur) => cur.max(nb),
                                None => nb,
                            });
                            note_y += pn.height + 6.0;
                            note_pos_index[note_idx] = Some(positioned_notes.len());
                            positioned_notes.push(pn);
                        }
                        if level > 0 {
                            if let Some(nb) = level_max_bottom {
                                let base = if level == k {
                                    running_block_bottom
                                } else {
                                    running_block_bottom + BLOCK_NEST_BOTTOM
                                };
                                running_block_bottom = base.max(nb + 10.0);
                            }
                        } else {
                            laid_out_outside_all = true;
                        }
                    } else if level > 0 && level < k {
                        running_block_bottom += BLOCK_NEST_BOTTOM;
                    }
                }

                if laid_out_outside_all {
                    cursor_y = cursor_y.max(note_y + MESSAGE_ROW_HEIGHT * 0.55);
                } else {
                    cursor_y = cursor_y.max(running_block_bottom + MESSAGE_ROW_HEIGHT * 0.55);
                }
            } else {
                let mut note_y = msg_y + self_extra + 10.0;
                for &(note_idx, note) in notes_for_msg {
                    let pn = build_positioned_note(note, note_y, actor_index, actor_cx);
                    note_y += pn.height + 6.0;
                    note_pos_index[note_idx] = Some(positioned_notes.len());
                    positioned_notes.push(pn);
                }
                cursor_y = cursor_y.max(note_y + MESSAGE_ROW_HEIGHT * 0.55);
            }
        }
    }

    for (&after_idx, notes_list) in &notes_by_after {
        if after_idx >= diagram.messages.len() as isize {
            let mut note_y = cursor_y - 12.0;
            for &(note_idx, note) in notes_list {
                let pn = build_positioned_note(note, note_y, actor_index, actor_cx);
                note_y += pn.height + 6.0;
                note_pos_index[note_idx] = Some(positioned_notes.len());
                positioned_notes.push(pn);
            }
            cursor_y = cursor_y.max(note_y + 20.0);
        }
    }

    let activation_close_y = (cursor_y - MESSAGE_ROW_HEIGHT * 0.45).max(actor_baseline_y + 24.0);
    for (actor_id, stack) in activation_stacks {
        let idx = actor_index.get(&actor_id).copied().unwrap_or(0);
        for (start_y, depth) in stack {
            let x_off = (depth as f64) * ACTIVATION_NEST_OFFSET;
            activations.push(Activation {
                actor_id: actor_id.clone(),
                x: actor_cx[idx] - ACTIVATION_WIDTH * 0.5 + x_off,
                top_y: start_y,
                bottom_y: activation_close_y.max(start_y + 16.0),
                width: ACTIVATION_WIDTH,
            });
        }
    }

    // Trim message endpoints to active activation-bar outer edges so arrowheads and
    // dashed tails terminate cleanly at bar borders instead of piercing inside them.
    for msg in &mut messages {
        if msg.is_self {
            if let Some((_, right)) = active_bar_x_bounds(&activations, &msg.from, msg.y) {
                msg.x1 = right;
                msg.x2 = right;
            }
        } else {
            let going_right = msg.x2 > msg.x1;
            if let Some((left, right)) = active_bar_x_bounds(&activations, &msg.from, msg.y) {
                msg.x1 = if going_right { right } else { left };
            }
            if let Some((left, right)) = active_bar_x_bounds(&activations, &msg.to, msg.y) {
                msg.x2 = if going_right { left } else { right };
            }
        }
    }

    TimelineLayout {
        messages,
        activations,
        notes: positioned_notes,
        note_pos_index,
        cursor_y,
    }
}

fn layout_control_blocks(
    diagram: &SequenceDiagram,
    actor_index: &BTreeMap<String, usize>,
    actor_cx: &[f64],
    hierarchy: &BlockHierarchy,
    timeline: &TimelineLayout,
) -> Vec<PositionedBlock> {
    let num_blocks = diagram.blocks.len();
    let autonumber_extra = if diagram.autonumber { 24.0 } else { 0.0 };
    let messages = &timeline.messages;
    let activations = &timeline.activations;
    let positioned_notes = &timeline.notes;
    let note_pos_index = &timeline.note_pos_index;
    let cursor_y = timeline.cursor_y;

    let mut order_bottom_up: Vec<usize> = (0..num_blocks).collect();
    order_bottom_up.sort_by(|&a, &b| {
        hierarchy.nest_depth[b]
            .cmp(&hierarchy.nest_depth[a])
            .then_with(|| b.cmp(&a))
    });

    let mut built_blocks: Vec<Option<PositionedBlock>> = vec![None; num_blocks];
    let mut block_has_left_note_expansion: Vec<bool> = vec![false; num_blocks];

    for bi in order_bottom_up {
        let block = &diagram.blocks[bi];
        let start_msg = messages.get(block.start_index);
        let end_msg = messages.get(block.end_index);

        let mut block_top = start_msg
            .map(|m| m.y - BLOCK_PAD_TOP)
            .unwrap_or(cursor_y - BLOCK_PAD_TOP);
        let end_self_extra = end_msg
            .filter(|m| m.is_self)
            .map(|_| SELF_MESSAGE_HEIGHT)
            .unwrap_or(0.0);
        let mut block_bottom = end_msg
            .map(|m| m.y + end_self_extra + BLOCK_PAD_BOTTOM + 6.0)
            .unwrap_or(cursor_y);

        let min_idx = hierarchy.min_actor[bi];
        let max_idx = hierarchy.max_actor[bi];

        let tab_w = measure_block_tab_width(block.block_type);
        let left_margin = BLOCK_LEFT_MARGIN.max(tab_w + 8.0);
        let mut block_left = actor_cx[min_idx] - left_margin;
        let mut block_right = actor_cx[max_idx] + BLOCK_RIGHT_MARGIN;

        // Expand block bounds in BOTH Y and X for lexically enclosed notes (exact `note_indices` lookup).
        let mut has_left_note_expansion = false;
        for &ni in &block.note_indices {
            if let Some(pos_idx) = note_pos_index.get(ni).and_then(|&idx| idx)
                && let Some(pn) = positioned_notes.get(pos_idx)
            {
                if pn.y < block_top + 26.0 {
                    block_top = block_top.min(pn.y - 26.0);
                }
                block_bottom = block_bottom.max(pn.y + pn.height + 10.0);
                if pn.x - 10.0 < block_left {
                    block_left = pn.x - 10.0;
                    has_left_note_expansion = true;
                }
                block_right = block_right.max(pn.x + pn.width + 10.0);
            }
        }

        // Ensure self-messages on `max_idx` inside the block stay cleanly framed inside `block_right`.
        if block.start_index <= block.end_index {
            for mi in block.start_index..=block.end_index {
                if let Some(m) = messages.get(mi)
                    && m.is_self
                    && actor_index.get(&m.from).copied() == Some(max_idx)
                {
                    block_right = block_right.max(m.x1 + SELF_LOOP_WIDTH + 12.0);
                }
            }
        }

        let hdr_w = measure_block_header_width(block.block_type, &block.label);

        // Expand parent block cleanly around ALL enclosed nested child blocks!
        for &ci in &hierarchy.encloses[bi] {
            if let Some(child) = &built_blocks[ci] {
                let child_block = &diagram.blocks[ci];
                if child_block.start_index == block.start_index {
                    block_top = block_top.min(child.y - BLOCK_NEST_TOP);
                } else {
                    block_top = block_top.min(child.y - 12.0);
                }
                block_bottom = block_bottom.max(child.y + child.height + BLOCK_NEST_BOTTOM);
                if block_has_left_note_expansion[ci] {
                    has_left_note_expansion = true;
                }
                block_left = block_left.min(child.x - BLOCK_NEST_X);
                block_right = block_right.max(child.x + child.width + BLOCK_NEST_X);
            }
        }

        // Never allow a block to encroach past the midpoint into an unrelated left actor's lane
        // unless an enclosed left note explicitly expanded `block_left`.
        if min_idx > 0 && !has_left_note_expansion {
            let midpoint = (actor_cx[min_idx - 1] + actor_cx[min_idx]) * 0.5;
            block_left = block_left.max(midpoint + 4.0);
        }
        block_has_left_note_expansion[bi] = has_left_note_expansion;

        // Guarantee block is at least wide enough for its own top-left header badge + label
        // as well as condition/divider labels shifted strictly right of `min_idx`'s activation bar.
        let shifted_label_x = actor_cx[min_idx] + ACTIVATION_WIDTH * 0.5 + 10.0;
        let mut min_right = block_left + hdr_w + 20.0;
        if !block.label.is_empty() {
            let cond_w = measure_text_width(&format!("[{}]", block.label), FONT_SIZE_EDGE, 500);
            min_right = min_right.max(shifted_label_x + cond_w + 16.0);
        }
        for d in &block.dividers {
            if !d.label.is_empty() {
                let div_w = measure_text_width(&format!("[{}]", d.label), FONT_SIZE_EDGE, 500);
                min_right = min_right.max(shifted_label_x + div_w + 16.0);
            }
        }
        if block_right < min_right {
            block_right = min_right;
        }

        // Place dividers (`else` / `and` / `option`):
        // If any enclosed child block starts at `d.index`, place the divider & its `[label]`
        // cleanly ABOVE the child block's top border (~28px clearance)!
        let dividers: Vec<PositionedBlockDivider> = block
            .dividers
            .iter()
            .map(|d| {
                let mut child_top_at_div: Option<f64> = None;
                for &ci in &hierarchy.encloses[bi] {
                    if diagram.blocks[ci].start_index == d.index
                        && let Some(child) = &built_blocks[ci]
                    {
                        child_top_at_div = Some(match child_top_at_div {
                            Some(cur) => cur.min(child.y),
                            None => child.y,
                        });
                    }
                }

                let div_y = if let Some(ctop) = child_top_at_div {
                    let clearance = if d.label.is_empty() { 18.0 } else { 28.0 };
                    ctop - clearance
                } else {
                    let msg = messages.get(d.index);
                    let msg_y = msg.map(|m| m.y).unwrap_or(cursor_y);
                    let mut offset = if d.label.is_empty() {
                        40.0_f64
                    } else {
                        48.0_f64
                    };

                    // Only multiline non-self messages add extra clearance above `msg_y` when the
                    // divider label horizontally overlaps the message label span.
                    if !d.label.is_empty()
                        && let Some(m) = msg
                        && !m.is_self
                    {
                        let msg_metrics =
                            measure_multiline_text(&m.label, FONT_SIZE_EDGE, FONT_WEIGHT_EDGE);
                        if msg_metrics.lines.len() > 1 {
                            let div_lbl = format!("[{}]", d.label);
                            let div_w = measure_text_width(&div_lbl, FONT_SIZE_EDGE, 500);
                            let default_div_x = block_left + 10.0;
                            let est_div_cy = msg_y - 48.0 + 13.0;
                            let synthetic_lifelines: Vec<Lifeline> = actor_cx
                                .iter()
                                .map(|&lx| Lifeline {
                                    actor_id: String::new(),
                                    x: lx,
                                    top_y: f64::NEG_INFINITY,
                                    bottom_y: f64::INFINITY,
                                })
                                .collect();
                            let div_x = resolve_block_label_x(
                                &BlockLabelPlacement {
                                    block_x: block_left,
                                    block_width: f64::INFINITY,
                                    default_x: default_div_x,
                                    label_cy: est_div_cy,
                                    label_h: 19.0,
                                    text_w: div_w,
                                    tab_w,
                                },
                                &synthetic_lifelines,
                                activations,
                            );
                            let div_left = div_x - 5.0;
                            let div_right = div_x + div_w + 6.0;

                            let msg_w = msg_metrics.width + autonumber_extra;
                            let mid = (m.x1 + m.x2) * 0.5;
                            let msg_left = mid - msg_w * 0.5;
                            let msg_right = mid + msg_w * 0.5;

                            if div_right > msg_left - 8.0 && div_left < msg_right + 8.0 {
                                offset = 48.0
                                    + (msg_metrics.lines.len() as f64 - 1.0)
                                        * msg_metrics.line_height;
                            }
                        }
                    }

                    msg_y - offset
                };

                PositionedBlockDivider {
                    y: div_y,
                    label: d.label.clone(),
                }
            })
            .collect();

        // Ensure block_top also stays cleanly above its own first divider if any.
        for d in &dividers {
            block_top = block_top.min(d.y - 24.0);
        }

        built_blocks[bi] = Some(PositionedBlock {
            block_type: block.block_type,
            label: block.label.clone(),
            x: block_left,
            y: block_top,
            width: block_right - block_left,
            height: (block_bottom - block_top).max(32.0),
            dividers,
        });
    }

    built_blocks.into_iter().flatten().collect()
}

fn build_lifelines(
    diagram: &SequenceDiagram,
    actors: &[PositionedActor],
    actor_cx: &[f64],
    actor_baseline_y: f64,
    timeline: &TimelineLayout,
    blocks: &[PositionedBlock],
) -> Vec<Lifeline> {
    // Trimmed bottom tail: +8px below lowest block/note/activation, >=24px below lowest message.
    let mut content_bottom = actor_baseline_y + 40.0;
    for m in &timeline.messages {
        let mb = m.y + if m.is_self { SELF_MESSAGE_HEIGHT } else { 0.0 };
        content_bottom = content_bottom.max(mb + 24.0);
    }
    for b in blocks {
        content_bottom = content_bottom.max(b.y + b.height + 8.0);
    }
    for pn in &timeline.notes {
        content_bottom = content_bottom.max(pn.y + pn.height + 8.0);
    }
    for act in &timeline.activations {
        content_bottom = content_bottom.max(act.bottom_y + 8.0);
    }

    diagram
        .actors
        .iter()
        .enumerate()
        .map(|(i, a)| Lifeline {
            actor_id: a.id.clone(),
            x: actor_cx[i],
            top_y: actors[i].y + actors[i].height,
            bottom_y: content_bottom,
        })
        .collect()
}

fn normalize_sequence_bounds(
    diagram: &mut PositionedSequenceDiagram,
    autonumber_extra: f64,
    padding: f64,
) {
    let mut bounds = Bounds2D::new();

    for a in &diagram.actors {
        bounds.include_point(a.x - a.width * 0.5, a.y);
        bounds.include_point(a.x + a.width * 0.5, a.y + a.height);
    }
    for l in &diagram.lifelines {
        bounds.include_point(l.x - 1.0, l.top_y);
        bounds.include_point(l.x + 1.0, l.bottom_y);
    }
    for b in &diagram.blocks {
        bounds.include_rect(b.x, b.y, b.width, b.height);
    }
    for pn in &diagram.notes {
        bounds.include_rect(pn.x, pn.y, pn.width, pn.height);
    }
    for act in &diagram.activations {
        bounds.include_point(act.x, act.top_y);
        bounds.include_point(act.x + act.width, act.bottom_y);
    }
    for m in &diagram.messages {
        let lbl_w = measure_multiline_text(&m.label, FONT_SIZE_EDGE, FONT_WEIGHT_EDGE).width
            + autonumber_extra;
        if m.is_self {
            let right_ext = m.x1 + SELF_LOOP_WIDTH + 8.0 + lbl_w + 8.0;
            bounds.include_x_span(m.x1, right_ext);
        } else {
            let mid = (m.x1 + m.x2) * 0.5;
            bounds.include_x_span(mid - lbl_w * 0.5 - 4.0, mid + lbl_w * 0.5 + 4.0);
        }
    }

    let Some((dx, dy, width, height)) = bounds.offset_and_size(padding) else {
        diagram.width = (padding * 2.0).max(100.0);
        diagram.height = (padding * 2.0).max(80.0);
        return;
    };

    for a in &mut diagram.actors {
        a.x += dx;
        a.y += dy;
    }
    for l in &mut diagram.lifelines {
        l.x += dx;
        l.top_y += dy;
        l.bottom_y += dy;
    }
    for m in &mut diagram.messages {
        m.x1 += dx;
        m.x2 += dx;
        m.y += dy;
    }
    for act in &mut diagram.activations {
        act.x += dx;
        act.top_y += dy;
        act.bottom_y += dy;
    }
    for b in &mut diagram.blocks {
        b.x += dx;
        b.y += dy;
        for d in &mut b.dividers {
            d.y += dy;
        }
    }
    for pn in &mut diagram.notes {
        pn.x += dx;
        pn.y += dy;
    }

    diagram.width = width;
    diagram.height = height;
}

fn measure_note_size(text: &str) -> (f64, f64) {
    let m = measure_multiline_text(text, FONT_SIZE_EDGE, FONT_WEIGHT_EDGE);
    let w = (m.width + NOTE_PAD_X * 2.0).max(NOTE_MIN_WIDTH);
    let h = (m.height + NOTE_PAD_Y * 2.0).max(26.0);
    (w, h)
}

fn build_positioned_note(
    note: &SequenceNote,
    y: f64,
    actor_index: &BTreeMap<String, usize>,
    actor_cx: &[f64],
) -> PositionedNote {
    let (mut note_w, note_h) = measure_note_size(&note.text);
    let first_idx = note
        .actor_ids
        .first()
        .and_then(|id| actor_index.get(id).copied())
        .unwrap_or(0);

    let note_x = match note.position {
        NotePosition::Left => actor_cx[first_idx] - NOTE_LIFELINE_GAP - note_w,
        NotePosition::Right => actor_cx[first_idx] + NOTE_LIFELINE_GAP,
        NotePosition::Over => {
            if note.actor_ids.len() > 1 {
                let last_idx = note
                    .actor_ids
                    .last()
                    .and_then(|id| actor_index.get(id).copied())
                    .unwrap_or(first_idx);
                let lo = first_idx.min(last_idx);
                let hi = first_idx.max(last_idx);
                let span_w = (actor_cx[hi] - actor_cx[lo]) + 44.0;
                note_w = note_w.max(span_w);
                (actor_cx[lo] + actor_cx[hi]) * 0.5 - note_w * 0.5
            } else {
                actor_cx[first_idx] - note_w * 0.5
            }
        }
    };

    PositionedNote {
        text: note.text.clone(),
        x: note_x,
        y,
        width: note_w,
        height: note_h,
        actors: note.actor_ids.clone(),
        position: note.position,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{
        Actor, ArrowHead, BlockDivider, BlockType, LineStyle, SequenceBlock, SequenceMessage,
    };

    #[test]
    fn cjk_sequence_expands_columns_and_is_symmetric() {
        let diag = SequenceDiagram {
            actors: vec![
                Actor {
                    id: "c".into(),
                    label: "客户端".into(),
                    actor_type: ActorType::Actor,
                },
                Actor {
                    id: "s".into(),
                    label: "服务器".into(),
                    actor_type: ActorType::Participant,
                },
                Actor {
                    id: "d".into(),
                    label: "数据库".into(),
                    actor_type: ActorType::Participant,
                },
            ],
            messages: vec![
                SequenceMessage {
                    from: "c".into(),
                    to: "s".into(),
                    label: "发送超长中文认证请求报文以测试动态列宽".into(),
                    line_style: LineStyle::Solid,
                    arrow_head: ArrowHead::Filled,
                    activate: true,
                    deactivate: false,
                },
                SequenceMessage {
                    from: "s".into(),
                    to: "d".into(),
                    label: "查询数据".into(),
                    line_style: LineStyle::Solid,
                    arrow_head: ArrowHead::Filled,
                    activate: true,
                    deactivate: false,
                },
                SequenceMessage {
                    from: "d".into(),
                    to: "s".into(),
                    label: "返回结果".into(),
                    line_style: LineStyle::Dashed,
                    arrow_head: ArrowHead::Filled,
                    activate: false,
                    deactivate: true,
                },
                SequenceMessage {
                    from: "s".into(),
                    to: "c".into(),
                    label: "响应数据".into(),
                    line_style: LineStyle::Dashed,
                    arrow_head: ArrowHead::Filled,
                    activate: false,
                    deactivate: true,
                },
            ],
            blocks: vec![SequenceBlock {
                block_type: BlockType::Alt,
                label: "认证通过".into(),
                start_index: 1,
                end_index: 3,
                dividers: vec![BlockDivider {
                    index: 2,
                    label: "命中缓存".into(),
                }],
                note_indices: Vec::new(),
            }],
            notes: vec![
                SequenceNote {
                    actor_ids: vec!["c".into()],
                    text: "左侧说明注释".into(),
                    position: NotePosition::Left,
                    after_index: -1,
                },
                SequenceNote {
                    actor_ids: vec!["c".into(), "d".into()],
                    text: "跨越全链路".into(),
                    position: NotePosition::Over,
                    after_index: 3,
                },
            ],
            autonumber: true,
        };

        let pos = layout_sequence(&diag, &RenderOptions::default()).unwrap();
        assert!(pos.width.is_finite() && pos.height.is_finite());
        assert_eq!(pos.actors.len(), 3);
        assert_eq!(pos.messages.len(), 4);
        assert_eq!(pos.messages[0].sequence_number, Some(1));
        assert_eq!(pos.notes.len(), 2);
        assert_eq!(pos.activations.len(), 2);
        assert_eq!(pos.blocks.len(), 1);

        let gap_cs = pos.actors[1].x - pos.actors[0].x;
        let lbl_w = measure_text_width(
            "发送超长中文认证请求报文以测试动态列宽",
            FONT_SIZE_EDGE,
            FONT_WEIGHT_EDGE,
        );
        assert!(
            gap_cs > lbl_w + 20.0,
            "Dynamic gap {gap_cs} too narrow for CJK label {lbl_w}"
        );
        assert!(pos.notes[0].x >= 20.0 - 1e-3);
        assert!((pos.lifelines[0].top_y - (pos.actors[0].y + pos.actors[0].height)).abs() < 1e-6);
    }

    #[test]
    fn nested_loop_under_alt_else_clears_divider_and_activation_bar() {
        // Exact repro of visual-showcase `sec-sequence`!
        let diag = SequenceDiagram {
            actors: vec![
                Actor {
                    id: "用户".into(),
                    label: "User".into(),
                    actor_type: ActorType::Actor,
                },
                Actor {
                    id: "API".into(),
                    label: "Gateway".into(),
                    actor_type: ActorType::Participant,
                },
                Actor {
                    id: "DB".into(),
                    label: "Postgres".into(),
                    actor_type: ActorType::Participant,
                },
            ],
            messages: vec![
                SequenceMessage {
                    from: "用户".into(),
                    to: "API".into(),
                    label: "GET /posts".into(),
                    line_style: LineStyle::Solid,
                    arrow_head: ArrowHead::Filled,
                    activate: true,
                    deactivate: false,
                },
                SequenceMessage {
                    from: "API".into(),
                    to: "用户".into(),
                    label: "200 OK (Cache)".into(),
                    line_style: LineStyle::Dashed,
                    arrow_head: ArrowHead::Filled,
                    activate: false,
                    deactivate: false,
                },
                SequenceMessage {
                    from: "API".into(),
                    to: "DB".into(),
                    label: "SELECT posts".into(),
                    line_style: LineStyle::Solid,
                    arrow_head: ArrowHead::Filled,
                    activate: true,
                    deactivate: false,
                },
                SequenceMessage {
                    from: "DB".into(),
                    to: "API".into(),
                    label: "Rows".into(),
                    line_style: LineStyle::Dashed,
                    arrow_head: ArrowHead::Filled,
                    activate: false,
                    deactivate: true,
                },
                SequenceMessage {
                    from: "API".into(),
                    to: "用户".into(),
                    label: "200 OK".into(),
                    line_style: LineStyle::Dashed,
                    arrow_head: ArrowHead::Filled,
                    activate: false,
                    deactivate: true,
                },
            ],
            blocks: vec![
                SequenceBlock {
                    block_type: BlockType::Alt,
                    label: "命中缓存".into(),
                    start_index: 1,
                    end_index: 4,
                    dividers: vec![BlockDivider {
                        index: 2,
                        label: "未命中".into(),
                    }],
                    note_indices: Vec::new(),
                },
                SequenceBlock {
                    block_type: BlockType::Loop,
                    label: "重试策略".into(),
                    start_index: 2,
                    end_index: 3,
                    dividers: Vec::new(),
                    note_indices: Vec::new(),
                },
            ],
            notes: vec![SequenceNote {
                actor_ids: vec!["用户".into(), "API".into()],
                text: "认证与查询流".into(),
                position: NotePosition::Over,
                after_index: -1,
            }],
            autonumber: true,
        };

        let pos = layout_sequence(&diag, &RenderOptions::default()).unwrap();
        let alt = pos
            .blocks
            .iter()
            .find(|b| b.block_type == BlockType::Alt)
            .unwrap();
        let lp = pos
            .blocks
            .iter()
            .find(|b| b.block_type == BlockType::Loop)
            .unwrap();
        let else_div = &alt.dividers[0];

        // 1. Parent `else` divider + `[未命中]` label must sit cleanly ABOVE `loop.y` (~28px clearance)!
        assert!(
            else_div.y <= lp.y - 24.0,
            "alt else divider (y={:.1}) must sit >=24px above nested loop top (y={:.1})",
            else_div.y,
            lp.y
        );
        // 2. Parent `else` divider must also sit cleanly below previous message (`200 OK (Cache)`)!
        assert!(
            else_div.y >= pos.messages[1].y + 12.0,
            "alt else divider (y={:.1}) collides with previous msg (y={:.1})",
            else_div.y,
            pos.messages[1].y
        );
        // 3. Outer `alt` frame strictly wraps inner `loop` with clean >=12px horizontal margins!
        assert!(alt.x <= lp.x - 12.0);
        assert!(alt.x + alt.width >= lp.x + lp.width + 12.0);
        assert!(alt.y + alt.height >= lp.y + lp.height + 10.0);

        // 4. `loop [重试策略]` must stay strictly participant-scoped right of the User..Gateway midpoint!
        let user_actor = pos.actors.iter().find(|a| a.id == "用户").unwrap();
        let gw_actor = pos.actors.iter().find(|a| a.id == "API").unwrap();
        let db_actor = pos.actors.iter().find(|a| a.id == "DB").unwrap();
        let user_gw_mid = (user_actor.x + gw_actor.x) * 0.5;
        assert!(
            lp.x > user_gw_mid,
            "nested loop left ({:.1}) must stay strictly right of User..Gateway midpoint ({:.1})",
            lp.x,
            user_gw_mid
        );

        // 5. `alt` and `loop` top-left pentagon tabs sit strictly LEFT of User's lifeline
        //    and Gateway's activation bar (never slicing through activation bars)!
        let gw_act = pos
            .activations
            .iter()
            .find(|a| a.actor_id == "API")
            .unwrap();
        let db_act = pos.activations.iter().find(|a| a.actor_id == "DB").unwrap();
        let alt_tab_w =
            (measure_text_width("alt", FONT_SIZE_EDGE, FONT_WEIGHT_GROUP) + 18.0).max(40.0);
        let alt_tab_right = alt.x + alt_tab_w;
        assert!(
            alt_tab_right <= user_actor.x - 5.0,
            "alt tab right ({:.1}) must sit strictly left of User lifeline ({:.1})",
            alt_tab_right,
            user_actor.x
        );
        let loop_tab_w =
            (measure_text_width("loop", FONT_SIZE_EDGE, FONT_WEIGHT_GROUP) + 18.0).max(40.0);
        let loop_tab_right = lp.x + loop_tab_w;
        assert!(
            loop_tab_right <= gw_act.x - 2.0,
            "loop tab right ({:.1}) must sit strictly left of Gateway activation bar ({:.1})",
            loop_tab_right,
            gw_act.x
        );

        // 6. All actors share the exact same bottom baseline & identical lifeline top_y!
        let expected_bottom = user_actor.y + user_actor.height;
        assert!(
            ((gw_actor.y + gw_actor.height) - expected_bottom).abs() < 1e-6,
            "Gateway bottom ({:.2}) != User bottom ({:.2})",
            gw_actor.y + gw_actor.height,
            expected_bottom
        );
        assert!(
            ((db_actor.y + db_actor.height) - expected_bottom).abs() < 1e-6,
            "Postgres bottom ({:.2}) != User bottom ({:.2})",
            db_actor.y + db_actor.height,
            expected_bottom
        );
        for l in &pos.lifelines {
            assert!(
                (l.top_y - expected_bottom).abs() < 1e-6,
                "lifeline {} top_y ({:.2}) != baseline ({:.2})",
                l.actor_id,
                l.top_y,
                expected_bottom
            );
        }

        // 7. Message endpoints trim cleanly to activation bar edges (never piercing inside bar)!
        // msg 0: User -> API (rightward into API activation left edge)
        assert!((pos.messages[0].x1 - user_actor.x).abs() < 1e-6);
        assert!((pos.messages[0].x2 - gw_act.x).abs() < 1e-6);
        // msg 1: API -> User (leftward from API activation left edge)
        assert!((pos.messages[1].x1 - gw_act.x).abs() < 1e-6);
        assert!((pos.messages[1].x2 - user_actor.x).abs() < 1e-6);
        // msg 2: API -> DB (rightward from API right edge to DB left edge)
        assert!((pos.messages[2].x1 - (gw_act.x + gw_act.width)).abs() < 1e-6);
        assert!((pos.messages[2].x2 - db_act.x).abs() < 1e-6);
        // msg 3: DB -> API (leftward from DB left edge to API right edge)
        assert!((pos.messages[3].x1 - db_act.x).abs() < 1e-6);
        assert!((pos.messages[3].x2 - (gw_act.x + gw_act.width)).abs() < 1e-6);
        // msg 4: API -> User (leftward from API left edge)
        assert!((pos.messages[4].x1 - gw_act.x).abs() < 1e-6);
        assert!((pos.messages[4].x2 - user_actor.x).abs() < 1e-6);
    }

    #[test]
    fn self_message_on_activation_trims_to_bar_right_edge_and_long_block_expands_own_lane() {
        let diag = SequenceDiagram {
            actors: vec![
                Actor {
                    id: "U".into(),
                    label: "User".into(),
                    actor_type: ActorType::Actor,
                },
                Actor {
                    id: "A".into(),
                    label: "Service".into(),
                    actor_type: ActorType::Participant,
                },
                Actor {
                    id: "B".into(),
                    label: "Store".into(),
                    actor_type: ActorType::Participant,
                },
            ],
            messages: vec![
                SequenceMessage {
                    from: "U".into(),
                    to: "A".into(),
                    label: "call".into(),
                    line_style: LineStyle::Solid,
                    arrow_head: ArrowHead::Filled,
                    activate: true,
                    deactivate: false,
                },
                SequenceMessage {
                    from: "A".into(),
                    to: "A".into(),
                    label: "validate".into(),
                    line_style: LineStyle::Solid,
                    arrow_head: ArrowHead::Open,
                    activate: false,
                    deactivate: false,
                },
                SequenceMessage {
                    from: "A".into(),
                    to: "B".into(),
                    label: "write".into(),
                    line_style: LineStyle::Solid,
                    arrow_head: ArrowHead::Filled,
                    activate: false,
                    deactivate: false,
                },
                SequenceMessage {
                    from: "A".into(),
                    to: "U".into(),
                    label: "ok".into(),
                    line_style: LineStyle::Dashed,
                    arrow_head: ArrowHead::Filled,
                    activate: false,
                    deactivate: true,
                },
            ],
            blocks: vec![SequenceBlock {
                block_type: BlockType::Loop,
                label: "Retry With Exponential Backoff Strategy".into(),
                start_index: 2,
                end_index: 2,
                dividers: Vec::new(),
                note_indices: Vec::new(),
            }],
            notes: Vec::new(),
            autonumber: false,
        };

        let pos = layout_sequence(&diag, &RenderOptions::default()).unwrap();
        let u = &pos.actors[0];
        let a = &pos.actors[1];
        let b = &pos.actors[2];
        let a_act = pos
            .activations
            .iter()
            .find(|act| act.actor_id == "A")
            .unwrap();
        let self_msg = &pos.messages[1];
        assert!(self_msg.is_self);
        assert!((self_msg.x1 - (a_act.x + a_act.width)).abs() < 1e-6);
        assert!((self_msg.x2 - (a_act.x + a_act.width)).abs() < 1e-6);

        // Long loop header expands A..B instead of stealing U..A space.
        let lp = &pos.blocks[0];
        let hdr_w = measure_block_header_width(BlockType::Loop, &lp.label);
        assert!(lp.x > (u.x + a.x) * 0.5);
        assert!(lp.width >= hdr_w + 20.0 - 1e-6);
        assert!(
            (b.x - a.x) > (a.x - u.x),
            "long block header should expand participating gap A..B ({:.1}) rather than U..A ({:.1})",
            b.x - a.x,
            a.x - u.x
        );
    }

    #[test]
    fn block_wraps_enclosed_right_note_and_separates_post_end_over_note() {
        let input = r#"
sequenceDiagram
    autonumber
    participant A as 用户
    participant B as 服务
    participant C as 缓存
    participant D as 数据库
    A->>B: 提交订单
    alt 库存充足
        B->>D: INSERT order
        D-->>B: order_id=9527
        Note right of D: 写入订单与扣减库存
    else 库存不足
        B-->>A: 409 Conflict
    end
    Note over A,D: 全链路事务结束
"#;
        let (crate::types::Diagram::Sequence(diag), _) =
            crate::parser::parse_diagram(input).unwrap()
        else {
            panic!("expected sequence diagram");
        };
        let pos = layout_sequence(&diag, &RenderOptions::default()).unwrap();

        let alt = &pos.blocks[0];
        let right_note = pos
            .notes
            .iter()
            .find(|n| n.text == "写入订单与扣减库存")
            .unwrap();
        let over_note = pos
            .notes
            .iter()
            .find(|n| n.text == "全链路事务结束")
            .unwrap();

        // Enclosed right note must stay strictly inside `alt` horizontally & vertically.
        assert!(
            alt.x + alt.width >= right_note.x + right_note.width + 8.0,
            "alt right ({:.1}) must wrap right_note right ({:.1}) with >=8px margin",
            alt.x + alt.width,
            right_note.x + right_note.width
        );
        assert!(
            alt.y + alt.height >= right_note.y + right_note.height + 8.0,
            "alt bottom ({:.1}) must enclose right_note bottom ({:.1})",
            alt.y + alt.height,
            right_note.y + right_note.height
        );

        // Post-`end` `Note over A,D` must sit strictly BELOW `alt`'s bottom border.
        assert!(
            over_note.y >= alt.y + alt.height + 6.0,
            "post-block over_note.y ({:.1}) must clear alt bottom ({:.1}) by >=6px",
            over_note.y,
            alt.y + alt.height
        );
    }

    #[test]
    fn enclosed_left_note_not_clipped_by_midpoint_and_clears_adjacent_lifeline() {
        let input = r#"
sequenceDiagram
    participant A as Client
    participant B as Service
    participant C as Store
    A->>B: request
    opt Local validation
        B->>C: check
        Note left of B: Internal guard check
    end
    B-->>A: response
"#;
        let (crate::types::Diagram::Sequence(diag), _) =
            crate::parser::parse_diagram(input).unwrap()
        else {
            panic!("expected sequence diagram");
        };
        let pos = layout_sequence(&diag, &RenderOptions::default()).unwrap();

        let actor_a = pos.actors.iter().find(|a| a.id == "A").unwrap();
        let opt = &pos.blocks[0];
        let left_note = &pos.notes[0];

        assert!(
            opt.x <= left_note.x - 8.0,
            "opt left ({:.1}) must wrap enclosed left_note.x ({:.1}) with >=8px margin",
            opt.x,
            left_note.x
        );
        assert!(
            opt.x > actor_a.x + 8.0,
            "expanded opt left ({:.1}) must not collide with unrelated actor A lifeline ({:.1})",
            opt.x,
            actor_a.x
        );
    }

    #[test]
    fn autonumber_alt_else_short_message_divider_clears_badge_and_label() {
        let input = r#"
sequenceDiagram
    autonumber
    participant A as 用户
    participant B as 服务
    alt 库存充足
        A->>B: 下单
    else 库存不足
        B-->>A: 409 Conflict
    end
"#;
        let (crate::types::Diagram::Sequence(diag), _) =
            crate::parser::parse_diagram(input).unwrap()
        else {
            panic!("expected sequence diagram");
        };
        let pos = layout_sequence(&diag, &RenderOptions::default()).unwrap();

        let alt = &pos.blocks[0];
        let div = &alt.dividers[0];
        let prev_msg = &pos.messages[0];
        let else_msg = &pos.messages[1];

        // Divider backed pill bottom = div.y + 13.0 + (11.0 * 1.3 + 5.0) * 0.5 = div.y + 22.65
        let div_pill_bottom = div.y + 13.0 + (FONT_SIZE_EDGE * 1.3 + 5.0) * 0.5;
        // Message autonumber badge outer top (max 2-digit radius 8.5 + 0.6 stroke) = msg.y - 10.0 - 9.1
        let msg_badge_top = else_msg.y - 10.0 - 9.1;

        assert!(
            div_pill_bottom <= msg_badge_top,
            "divider pill bottom ({div_pill_bottom:.2}) must clear autonumber badge top ({msg_badge_top:.2})"
        );
        assert!(
            div.y >= prev_msg.y + 14.0,
            "divider y ({:.1}) must clear preceding message y ({:.1})",
            div.y,
            prev_msg.y
        );
    }
}
