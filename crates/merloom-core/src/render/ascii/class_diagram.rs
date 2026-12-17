//! UML Class Diagram Unicode/ASCII renderer.
//!
//! Renders 3-compartment class boxes (annotation + name | attributes | methods) with
//! exact CJK column alignment, optional namespace frames, cycle-safe layered placement
//! honoring `TD`/`TB`/`LR`/`BT`/`RL`, and all 6 UML relationship connectors with
//! labels and cardinalities.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::error::Result;
use crate::text_metrics::str_display_width;
use crate::types::{
    AsciiRenderOptions, ClassDiagram, ClassMember, ClassNode, ClassRelationship, MarkerEnd,
    RelationshipType,
};

use super::{BoxCorners, Canvas, CellRole};

#[derive(Debug, Clone)]
struct PlacedClass {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    sections: Vec<Vec<String>>,
}

impl PlacedClass {
    fn right(&self) -> usize {
        self.x + self.w.saturating_sub(1)
    }

    fn bottom(&self) -> usize {
        self.y + self.h.saturating_sub(1)
    }

    fn cx(&self) -> usize {
        self.x + self.w / 2
    }

    fn cy(&self) -> usize {
        self.y + self.h / 2
    }

    fn overlaps(&self, x: usize, y: usize, w: usize, h: usize) -> bool {
        let r = x + w.saturating_sub(1);
        let b = y + h.saturating_sub(1);
        self.x <= r && x <= self.right() && self.y <= b && y <= self.bottom()
    }
}

/// Render a `ClassDiagram` into Unicode/ASCII text.
pub fn render_class_ascii(diagram: &ClassDiagram, options: &AsciiRenderOptions) -> Result<String> {
    if diagram.classes.is_empty() {
        return Ok(String::new());
    }

    let use_ascii = options.use_ascii();
    let pad = options.box_border_padding().max(1);
    let horizontal = diagram.direction.is_horizontal();
    let reversed = diagram.direction.is_reversed();
    let n = diagram.classes.len();

    let mut id_to_idx: BTreeMap<&str, usize> = BTreeMap::new();
    for (idx, cls) in diagram.classes.iter().enumerate() {
        id_to_idx.insert(cls.id.as_str(), idx);
    }

    // 1. Build 3-compartment sections and exact CJK box dimensions.
    let mut sections_list: Vec<Vec<Vec<String>>> = Vec::with_capacity(n);
    let mut sizes: Vec<(usize, usize)> = Vec::with_capacity(n);
    for cls in &diagram.classes {
        let secs = build_class_sections(cls, use_ascii);
        let (w, h) = Canvas::multi_box_dimensions(&secs, pad);
        sections_list.push(secs);
        sizes.push((w, h));
    }

    // 2. Cycle-safe hierarchical level assignment.
    let mut raw_edges: Vec<(usize, usize)> = Vec::new();
    for rel in &diagram.relationships {
        let (Some(&fi), Some(&ti)) = (
            id_to_idx.get(rel.from.as_str()),
            id_to_idx.get(rel.to.as_str()),
        ) else {
            continue;
        };
        if fi == ti {
            continue;
        }
        let is_hier = matches!(
            rel.rel_type,
            RelationshipType::Inheritance | RelationshipType::Realization
        );
        let (parent, child) = if is_hier && rel.marker_at == MarkerEnd::To {
            (ti, fi)
        } else {
            (fi, ti)
        };
        raw_edges.push((parent, child));
    }

    let raw_ranks = assign_acyclic_ranks(n, &raw_edges);
    let max_rank = raw_ranks.iter().copied().max().unwrap_or(0);
    let layers: Vec<usize> = if reversed {
        raw_ranks.iter().map(|&r| max_rank - r).collect()
    } else {
        raw_ranks
    };
    let num_layers = max_rank + 1;

    // Namespace membership for grouping.
    let mut ns_of: Vec<Option<usize>> = vec![None; n];
    for (ns_idx, ns) in diagram.namespaces.iter().enumerate() {
        for cid in &ns.class_ids {
            if let Some(&idx) = id_to_idx.get(cid.as_str()) {
                ns_of[idx] = Some(ns_idx);
            }
        }
    }

    let mut layer_groups: Vec<Vec<usize>> = vec![Vec::new(); num_layers];
    for i in 0..n {
        layer_groups[layers[i]].push(i);
    }
    for group in &mut layer_groups {
        group.sort_by_key(|&i| (ns_of[i].unwrap_or(usize::MAX), i));
    }

    // 3. Position class boxes in grid coordinates.
    let h_gap = options.padding_x().max(5);
    let v_gap = options.padding_y().max(4);
    let mut placed: Vec<PlacedClass> = sections_list
        .into_iter()
        .zip(&sizes)
        .map(|(sections, &(w, h))| PlacedClass {
            x: 0,
            y: 0,
            w,
            h,
            sections,
        })
        .collect();

    if horizontal {
        // Columns per layer, vertically stacked within each column.
        let mut col_w = vec![0usize; num_layers];
        let mut col_h = vec![0usize; num_layers];
        for (l, group) in layer_groups.iter().enumerate() {
            for (pos, &u) in group.iter().enumerate() {
                if pos > 0 {
                    col_h[l] += v_gap;
                }
                col_w[l] = col_w[l].max(sizes[u].0);
                col_h[l] += sizes[u].1;
            }
        }
        let max_col_h = col_h.iter().copied().max().unwrap_or(0);
        let mut gap_after = vec![h_gap.max(8); num_layers];
        for rel in &diagram.relationships {
            if let (Some(&fi), Some(&ti), Some(lbl)) = (
                id_to_idx.get(rel.from.as_str()),
                id_to_idx.get(rel.to.as_str()),
                rel.label.as_deref(),
            ) {
                let lo = layers[fi].min(layers[ti]);
                let hi = layers[fi].max(layers[ti]);
                if hi == lo + 1 {
                    let lw = lbl.split('\n').map(str_display_width).max().unwrap_or(0);
                    gap_after[lo] = gap_after[lo].max(lw + 6);
                }
            }
        }

        let mut cur_x = 0usize;
        for (l, group) in layer_groups.iter().enumerate() {
            let mut cur_y = max_col_h.saturating_sub(col_h[l]) / 2;
            for (pos, &u) in group.iter().enumerate() {
                if pos > 0 {
                    cur_y += v_gap;
                }
                placed[u].x = cur_x + col_w[l].saturating_sub(sizes[u].0) / 2;
                placed[u].y = cur_y;
                cur_y += sizes[u].1;
            }
            cur_x += col_w[l] + gap_after[l];
        }
    } else {
        // Rows per layer, horizontally spaced within each row.
        let mut row_w = vec![0usize; num_layers];
        let mut row_h = vec![0usize; num_layers];
        for (l, group) in layer_groups.iter().enumerate() {
            for (pos, &u) in group.iter().enumerate() {
                if pos > 0 {
                    row_w[l] += h_gap;
                }
                row_w[l] += sizes[u].0;
                row_h[l] = row_h[l].max(sizes[u].1);
            }
        }
        let max_row_w = row_w.iter().copied().max().unwrap_or(0);
        let mut cur_y = 0usize;
        for (l, group) in layer_groups.iter().enumerate() {
            let mut cur_x = max_row_w.saturating_sub(row_w[l]) / 2;
            for (pos, &u) in group.iter().enumerate() {
                if pos > 0 {
                    cur_x += h_gap;
                }
                placed[u].x = cur_x;
                placed[u].y = cur_y;
                cur_x += sizes[u].0;
            }
            cur_y += row_h[l] + v_gap;
        }
    }

    // Shift right/down if namespaces are present so frames never underflow 0.
    let has_ns = diagram.namespaces.iter().any(|ns| {
        ns.class_ids
            .iter()
            .any(|c| id_to_idx.contains_key(c.as_str()))
    });
    if has_ns {
        for p in &mut placed {
            p.x += 3;
            p.y += 3;
        }
    }

    let mut total_w = 1usize;
    let mut total_h = 1usize;
    for p in &placed {
        total_w = total_w.max(p.x + p.w + 3);
        total_h = total_h.max(p.y + p.h + 2);
    }

    let mut canvas = Canvas::new(total_w, total_h);

    // 4. Draw namespace frames first (behind class boxes).
    for ns in &diagram.namespaces {
        let members: Vec<usize> = ns
            .class_ids
            .iter()
            .filter_map(|cid| id_to_idx.get(cid.as_str()).copied())
            .collect();
        if members.is_empty() {
            continue;
        }
        let min_x = members.iter().map(|&i| placed[i].x).min().unwrap();
        let min_y = members.iter().map(|&i| placed[i].y).min().unwrap();
        let max_r = members
            .iter()
            .map(|&i| placed[i].x + placed[i].w)
            .max()
            .unwrap();
        let max_b = members
            .iter()
            .map(|&i| placed[i].y + placed[i].h)
            .max()
            .unwrap();
        let fx = min_x.saturating_sub(2);
        let fy = min_y.saturating_sub(3);
        let fw = ((max_r + 2).saturating_sub(fx)).max(str_display_width(&ns.name) + 4);
        let fh = (max_b + 1).saturating_sub(fy);
        canvas.draw_box(
            fx,
            fy,
            fw,
            fh,
            BoxCorners::dashed(use_ascii),
            CellRole::Border,
        );
        canvas.draw_text(fx + 2, fy + 1, &ns.name, CellRole::Accent);
    }

    // 5. Draw 3-compartment class boxes.
    for p in &placed {
        canvas.draw_multi_box(p.x, p.y, &p.sections, pad, use_ascii, true);
    }

    // 6. Draw all UML relationship connectors, markers, cardinalities, and labels.
    let mut rel_ctx = ClassRelCtx {
        canvas: &mut canvas,
        placed: &placed,
        horizontal,
        use_ascii,
        base_w: total_w,
        base_h: total_h,
        detour_track: 0,
        label_rects: Vec::new(),
    };
    for rel in &diagram.relationships {
        let (Some(&fi), Some(&ti)) = (
            id_to_idx.get(rel.from.as_str()),
            id_to_idx.get(rel.to.as_str()),
        ) else {
            continue;
        };
        rel_ctx.draw_relationship(rel, fi, ti);
    }

    Ok(canvas.render(options))
}

fn format_member(m: &ClassMember) -> String {
    let vis = m.visibility.as_str();
    let base = if m.is_method {
        if m.name.contains('(') {
            format!("{vis}{}", m.name)
        } else {
            format!("{vis}{}({})", m.name, m.params.as_deref().unwrap_or(""))
        }
    } else {
        format!("{vis}{}", m.name)
    };

    let with_type = match m.member_type.as_deref() {
        Some(t) if !t.trim().is_empty() => format!("{base}: {}", t.trim()),
        _ => base,
    };

    if m.is_static {
        format!("{with_type}$")
    } else if m.is_abstract {
        format!("{with_type}*")
    } else {
        with_type
    }
}

fn build_class_sections(cls: &ClassNode, use_ascii: bool) -> Vec<Vec<String>> {
    let mut header = Vec::new();
    if let Some(ann) = &cls.annotation
        && !ann.trim().is_empty()
    {
        if use_ascii {
            header.push(format!("<<{}>>", ann.trim()));
        } else {
            header.push(format!("«{}»", ann.trim()));
        }
    }
    for line in cls.label.split('\n') {
        header.push(line.to_string());
    }

    let attrs: Vec<String> = cls.attributes.iter().map(format_member).collect();
    let methods: Vec<String> = cls.methods.iter().map(format_member).collect();

    if attrs.is_empty() && methods.is_empty() {
        vec![header]
    } else if methods.is_empty() {
        vec![header, attrs]
    } else {
        vec![header, attrs, methods]
    }
}

fn assign_acyclic_ranks(n: usize, raw_edges: &[(usize, usize)]) -> Vec<usize> {
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut in_deg = vec![0usize; n];
    for &(u, v) in raw_edges {
        adj[u].push(v);
        in_deg[v] += 1;
    }

    // DFS back-edge detection.
    let mut state = vec![0u8; n];
    let mut back: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut order: Vec<usize> = (0..n).filter(|&i| in_deg[i] == 0).collect();
    for (i, &deg) in in_deg.iter().enumerate() {
        if deg > 0 {
            order.push(i);
        }
    }
    for start in order {
        if state[start] != 0 {
            continue;
        }
        let mut stack = vec![(start, 0usize)];
        state[start] = 1;
        while let Some((u, pos)) = stack.last_mut() {
            let uv = *u;
            if *pos < adj[uv].len() {
                let v = adj[uv][*pos];
                *pos += 1;
                match state[v] {
                    0 => {
                        state[v] = 1;
                        stack.push((v, 0));
                    }
                    1 => {
                        back.insert((uv, v));
                    }
                    _ => {}
                }
            } else {
                state[uv] = 2;
                stack.pop();
            }
        }
    }

    let mut dag_adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut dag_in = vec![0usize; n];
    for &(u, v) in raw_edges {
        if !back.contains(&(u, v)) {
            dag_adj[u].push(v);
            dag_in[v] += 1;
        }
    }

    let mut q: VecDeque<usize> = VecDeque::new();
    for (i, &deg) in dag_in.iter().enumerate() {
        if deg == 0 {
            q.push_back(i);
        }
    }
    let mut rank = vec![0usize; n];
    while let Some(u) = q.pop_front() {
        for &v in &dag_adj[u] {
            if rank[v] < rank[u] + 1 {
                rank[v] = rank[u] + 1;
            }
            dag_in[v] = dag_in[v].saturating_sub(1);
            if dag_in[v] == 0 {
                q.push_back(v);
            }
        }
    }
    rank
}

/// Choose UML marker glyph pointing in direction `(dx, dy)` (toward the attached box).
fn uml_marker_char(rel_type: RelationshipType, dx: isize, dy: isize, use_ascii: bool) -> char {
    match rel_type {
        RelationshipType::Inheritance | RelationshipType::Realization => {
            if use_ascii {
                match (dx.signum(), dy.signum()) {
                    (0, -1) => '^',
                    (0, 1) => 'v',
                    (-1, 0) => '<',
                    _ => '>',
                }
            } else {
                match (dx.signum(), dy.signum()) {
                    (0, -1) => '△',
                    (0, 1) => '▽',
                    (-1, 0) => '◁',
                    _ => '▷',
                }
            }
        }
        RelationshipType::Composition => {
            if use_ascii {
                '*'
            } else {
                '◆'
            }
        }
        RelationshipType::Aggregation => {
            if use_ascii {
                'o'
            } else {
                '◇'
            }
        }
        RelationshipType::Association | RelationshipType::Dependency => {
            if use_ascii {
                match (dx.signum(), dy.signum()) {
                    (0, -1) => '^',
                    (0, 1) => 'v',
                    (-1, 0) => '<',
                    _ => '>',
                }
            } else {
                match (dx.signum(), dy.signum()) {
                    (0, -1) => '▲',
                    (0, 1) => '▼',
                    (-1, 0) => '◄',
                    _ => '►',
                }
            }
        }
    }
}

struct ClassRelCtx<'a> {
    canvas: &'a mut Canvas,
    placed: &'a [PlacedClass],
    horizontal: bool,
    use_ascii: bool,
    base_w: usize,
    base_h: usize,
    detour_track: usize,
    label_rects: Vec<(usize, usize, usize, usize)>,
}

impl ClassRelCtx<'_> {
    fn draw_relationship(&mut self, rel: &ClassRelationship, fi: usize, ti: usize) {
        let from = &self.placed[fi];
        let to = &self.placed[ti];
        let dashed = matches!(
            rel.rel_type,
            RelationshipType::Dependency | RelationshipType::Realization
        );
        let h_ch = if dashed {
            if self.use_ascii { '.' } else { '┄' }
        } else if self.use_ascii {
            '-'
        } else {
            '─'
        };
        let v_ch = if dashed {
            if self.use_ascii { ':' } else { '┆' }
        } else if self.use_ascii {
            '|'
        } else {
            '│'
        };

        // Self-relationship loop.
        if fi == ti {
            let lx = from.right() + 4;
            let y1 = from.y + 1;
            let y2 = (y1 + 2).min(from.bottom());
            let pts = vec![(from.right(), y1), (lx, y1), (lx, y2), (from.right(), y2)];
            draw_rel_polyline(self.canvas, &pts, rel, h_ch, v_ch, self.use_ascii);
            if let Some(lbl) = &rel.label {
                place_class_label(
                    self.canvas,
                    lx + 2,
                    (y1 + y2) / 2,
                    lbl,
                    true,
                    self.placed,
                    &mut self.label_rects,
                );
            }
            return;
        }

        let (pts, label_pos, from_card_pos, to_card_pos) = if self.horizontal && from.right() < to.x
        {
            let sy = from.cy();
            let dy = to.cy();
            let mid_x = (from.right() + 1 + to.x.saturating_sub(1)) / 2;
            let pts = if sy == dy {
                vec![(from.right(), sy), (to.x, dy)]
            } else {
                vec![(from.right(), sy), (mid_x, sy), (mid_x, dy), (to.x, dy)]
            };
            (
                pts,
                (mid_x, sy.saturating_sub(1)),
                (from.right() + 2, sy + 1),
                (to.x.saturating_sub(3), dy + 1),
            )
        } else if self.horizontal && to.right() < from.x {
            let sy = from.cy();
            let dy = to.cy();
            let mid_x = (to.right() + 1 + from.x.saturating_sub(1)) / 2;
            let pts = if sy == dy {
                vec![(from.x, sy), (to.right(), dy)]
            } else {
                vec![(from.x, sy), (mid_x, sy), (mid_x, dy), (to.right(), dy)]
            };
            (
                pts,
                (mid_x, sy.saturating_sub(1)),
                (from.x.saturating_sub(3), sy + 1),
                (to.right() + 2, dy + 1),
            )
        } else if from.bottom() < to.y {
            let sx = from.cx();
            let dx = to.cx();
            let y_lo = from.bottom() + 1;
            let y_hi = to.y.saturating_sub(1);
            let clear = is_col_clear(sx, y_lo, y_hi, fi, ti, self.placed)
                && is_col_clear(dx, y_lo, y_hi, fi, ti, self.placed);
            if clear {
                let mid_y = (y_lo + y_hi) / 2;
                let pts = if sx == dx {
                    vec![(sx, from.bottom()), (dx, to.y)]
                } else {
                    vec![(sx, from.bottom()), (sx, mid_y), (dx, mid_y), (dx, to.y)]
                };
                (
                    pts,
                    ((sx + dx) / 2 + 2, mid_y),
                    (sx + 2, from.bottom() + 1),
                    (dx + 2, to.y.saturating_sub(1)),
                )
            } else {
                let rx = self.base_w + 1 + self.detour_track * 3;
                self.detour_track += 1;
                let pts = vec![
                    (sx, from.bottom()),
                    (sx, y_lo),
                    (rx, y_lo),
                    (rx, y_hi),
                    (dx, y_hi),
                    (dx, to.y),
                ];
                (
                    pts,
                    (rx + 2, (y_lo + y_hi) / 2),
                    (sx + 2, y_lo),
                    (dx + 2, y_hi),
                )
            }
        } else if to.bottom() < from.y {
            let sx = from.cx();
            let dx = to.cx();
            let y_lo = to.bottom() + 1;
            let y_hi = from.y.saturating_sub(1);
            let clear = is_col_clear(sx, y_lo, y_hi, fi, ti, self.placed)
                && is_col_clear(dx, y_lo, y_hi, fi, ti, self.placed);
            if clear {
                let mid_y = (y_lo + y_hi) / 2;
                let pts = if sx == dx {
                    vec![(sx, from.y), (dx, to.bottom())]
                } else {
                    vec![(sx, from.y), (sx, mid_y), (dx, mid_y), (dx, to.bottom())]
                };
                (
                    pts,
                    ((sx + dx) / 2 + 2, mid_y),
                    (sx + 2, from.y.saturating_sub(1)),
                    (dx + 2, to.bottom() + 1),
                )
            } else {
                let rx = self.base_w + 1 + self.detour_track * 3;
                self.detour_track += 1;
                let pts = vec![
                    (sx, from.y),
                    (sx, y_hi),
                    (rx, y_hi),
                    (rx, y_lo),
                    (dx, y_lo),
                    (dx, to.bottom()),
                ];
                (
                    pts,
                    (rx + 2, (y_lo + y_hi) / 2),
                    (sx + 2, y_hi),
                    (dx + 2, y_lo),
                )
            }
        } else {
            // Same level: detour neatly below both boxes.
            let detour_y = from
                .bottom()
                .max(to.bottom())
                .max(self.base_h.saturating_sub(2))
                + 2
                + self.detour_track * 2;
            self.detour_track += 1;
            let sx = from.cx();
            let dx = to.cx();
            let pts = vec![
                (sx, from.bottom()),
                (sx, detour_y),
                (dx, detour_y),
                (dx, to.bottom()),
            ];
            (
                pts,
                ((sx + dx) / 2, detour_y + 1),
                (sx + 2, from.bottom() + 1),
                (dx + 2, to.bottom() + 1),
            )
        };

        draw_rel_polyline(self.canvas, &pts, rel, h_ch, v_ch, self.use_ascii);

        if let Some(card) = &rel.from_cardinality
            && !card.trim().is_empty()
        {
            place_class_label(
                self.canvas,
                from_card_pos.0,
                from_card_pos.1,
                card.trim(),
                true,
                self.placed,
                &mut self.label_rects,
            );
        }
        if let Some(card) = &rel.to_cardinality
            && !card.trim().is_empty()
        {
            place_class_label(
                self.canvas,
                to_card_pos.0,
                to_card_pos.1,
                card.trim(),
                true,
                self.placed,
                &mut self.label_rects,
            );
        }
        if let Some(lbl) = &rel.label
            && !lbl.trim().is_empty()
        {
            place_class_label(
                self.canvas,
                label_pos.0,
                label_pos.1,
                lbl.trim(),
                !self.horizontal,
                self.placed,
                &mut self.label_rects,
            );
        }
    }
}

fn is_col_clear(
    x: usize,
    y_lo: usize,
    y_hi: usize,
    fi: usize,
    ti: usize,
    placed: &[PlacedClass],
) -> bool {
    if y_lo > y_hi {
        return true;
    }
    for (idx, p) in placed.iter().enumerate() {
        if idx == fi || idx == ti {
            continue;
        }
        if x >= p.x && x <= p.right() && !(y_hi < p.y || y_lo > p.bottom()) {
            return false;
        }
    }
    true
}

fn draw_rel_polyline(
    canvas: &mut Canvas,
    raw_pts: &[(usize, usize)],
    rel: &ClassRelationship,
    h_ch: char,
    v_ch: char,
    use_ascii: bool,
) {
    let mut pts: Vec<(usize, usize)> = Vec::with_capacity(raw_pts.len());
    for &p in raw_pts {
        if pts.last() != Some(&p) {
            pts.push(p);
        }
    }
    if pts.len() < 2 {
        return;
    }

    let mut walk: Vec<(usize, usize)> = Vec::new();
    for seg in pts.windows(2) {
        let (x0, y0) = seg[0];
        let (x1, y1) = seg[1];
        if x0 == x1 {
            if y1 > y0 {
                for y in (y0 + 1)..=y1 {
                    walk.push((x0, y));
                }
            } else {
                for y in (y1..y0).rev() {
                    walk.push((x0, y));
                }
            }
        } else if y0 == y1 {
            if x1 > x0 {
                for x in (x0 + 1)..=x1 {
                    walk.push((x, y0));
                }
            } else {
                for x in (x1..x0).rev() {
                    walk.push((x, y0));
                }
            }
        }
    }
    if walk.last() == pts.last() {
        walk.pop();
    }
    if walk.is_empty() {
        return;
    }

    for i in 0..walk.len() {
        let (x, y) = walk[i];
        let prev = if i == 0 { pts[0] } else { walk[i - 1] };
        let next = if i + 1 < walk.len() {
            walk[i + 1]
        } else {
            *pts.last().unwrap()
        };
        let in_dx = x as isize - prev.0 as isize;
        let in_dy = y as isize - prev.1 as isize;
        let out_dx = next.0 as isize - x as isize;
        let out_dy = next.1 as isize - y as isize;

        let is_turn = (in_dx != 0 && out_dy != 0) || (in_dy != 0 && out_dx != 0);
        if is_turn {
            let corner = if use_ascii {
                '+'
            } else {
                match (
                    (in_dx.signum(), in_dy.signum()),
                    (out_dx.signum(), out_dy.signum()),
                ) {
                    ((1, 0), (0, 1)) | ((0, -1), (-1, 0)) => '┐',
                    ((1, 0), (0, -1)) | ((0, 1), (-1, 0)) => '┘',
                    ((-1, 0), (0, 1)) | ((0, -1), (1, 0)) => '┌',
                    ((-1, 0), (0, -1)) | ((0, 1), (1, 0)) => '└',
                    _ => '┼',
                }
            };
            canvas.set_line(x, y, corner, CellRole::Corner, use_ascii);
        } else if in_dx != 0 || out_dx != 0 {
            canvas.set_line(x, y, h_ch, CellRole::Line, use_ascii);
        } else {
            canvas.set_line(x, y, v_ch, CellRole::Line, use_ascii);
        }
    }

    // Place UML marker at the configured endpoint pointing toward its attached class box.
    match rel.marker_at {
        MarkerEnd::From => {
            let (mx, my) = walk[0];
            let (bx, by) = pts[0];
            let ch = uml_marker_char(
                rel.rel_type,
                bx as isize - mx as isize,
                by as isize - my as isize,
                use_ascii,
            );
            canvas.set(mx, my, ch, CellRole::Arrow);
        }
        MarkerEnd::To => {
            let (mx, my) = *walk.last().unwrap();
            let (bx, by) = *pts.last().unwrap();
            let ch = uml_marker_char(
                rel.rel_type,
                bx as isize - mx as isize,
                by as isize - my as isize,
                use_ascii,
            );
            canvas.set(mx, my, ch, CellRole::Arrow);
        }
    }
}

fn place_class_label(
    canvas: &mut Canvas,
    anchor_x: usize,
    anchor_y: usize,
    label: &str,
    left_aligned: bool,
    placed: &[PlacedClass],
    label_rects: &mut Vec<(usize, usize, usize, usize)>,
) {
    let lines: Vec<&str> = label.split('\n').collect();
    let w = lines
        .iter()
        .map(|l| str_display_width(l))
        .max()
        .unwrap_or(0);
    if w == 0 {
        return;
    }
    let h = lines.len();
    let mut x = if left_aligned {
        anchor_x
    } else {
        anchor_x.saturating_sub(w / 2)
    };
    let y = anchor_y.saturating_sub(h / 2);

    let collides = |cx: usize, cy: usize| -> bool {
        placed.iter().any(|p| p.overlaps(cx, cy, w, h))
            || label_rects
                .iter()
                .any(|&(rx, ry, rw, rh)| cx < rx + rw && rx < cx + w && cy < ry + rh && ry < cy + h)
    };

    let mut guard = 0;
    while collides(x, y) && guard < 80 {
        x += 1;
        guard += 1;
    }

    for (i, line) in lines.iter().enumerate() {
        canvas.draw_text(x, y + i, line, CellRole::Text);
    }
    label_rects.push((x, y, w, h));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ClassNamespace, Direction, Visibility};

    fn sample_class_diagram() -> ClassDiagram {
        ClassDiagram {
            direction: Direction::TD,
            classes: vec![
                ClassNode {
                    id: "Animal".into(),
                    label: "动物基类".into(),
                    annotation: Some("abstract".into()),
                    attributes: vec![ClassMember {
                        visibility: Visibility::Public,
                        name: "age".into(),
                        member_type: Some("int".into()),
                        is_static: false,
                        is_abstract: false,
                        is_method: false,
                        params: None,
                    }],
                    methods: vec![ClassMember {
                        visibility: Visibility::Public,
                        name: "发声".into(),
                        member_type: Some("String".into()),
                        is_static: false,
                        is_abstract: true,
                        is_method: true,
                        params: Some(String::new()),
                    }],
                },
                ClassNode {
                    id: "Duck".into(),
                    label: "Duck".into(),
                    annotation: None,
                    attributes: vec![ClassMember {
                        visibility: Visibility::Private,
                        name: "beakColor".into(),
                        member_type: Some("String".into()),
                        is_static: false,
                        is_abstract: false,
                        is_method: false,
                        params: None,
                    }],
                    methods: vec![ClassMember {
                        visibility: Visibility::Public,
                        name: "swim".into(),
                        member_type: None,
                        is_static: false,
                        is_abstract: false,
                        is_method: true,
                        params: Some(String::new()),
                    }],
                },
            ],
            relationships: vec![ClassRelationship {
                from: "Animal".into(),
                to: "Duck".into(),
                rel_type: RelationshipType::Inheritance,
                marker_at: MarkerEnd::From,
                label: Some("继承".into()),
                from_cardinality: Some("1".into()),
                to_cardinality: Some("*".into()),
            }],
            namespaces: vec![ClassNamespace {
                name: "生物".into(),
                class_ids: vec!["Animal".into(), "Duck".into()],
            }],
        }
    }

    #[test]
    fn class_box_cjk_exact_width_and_markers() {
        let mut diag = sample_class_diagram();
        diag.namespaces.clear();
        diag.relationships.clear();
        diag.classes.truncate(1);

        let out = render_class_ascii(&diag, &AsciiRenderOptions::default()).unwrap();
        let lines: Vec<&str> = out.lines().collect();
        let expected_w = str_display_width(lines[0]);
        for (i, l) in lines.iter().enumerate() {
            assert_eq!(
                str_display_width(l),
                expected_w,
                "class box row {i} misaligned:\n{out}"
            );
        }
        assert!(out.contains("«abstract»"));
        assert!(out.contains("动物基类"));
        assert!(out.contains("+age: int"));
        assert!(out.contains("+发声(): String*"));
    }

    #[test]
    fn renders_all_uml_relationships_and_pure_ascii() {
        let diag = sample_class_diagram();
        let uni = render_class_ascii(&diag, &AsciiRenderOptions::default()).unwrap();
        assert!(uni.contains("△"));
        assert!(uni.contains("继承"));
        assert!(uni.contains("生物"));

        let mut ascii_diag = ClassDiagram {
            direction: Direction::LR,
            classes: vec![
                ClassNode {
                    id: "A".into(),
                    label: "Service".into(),
                    annotation: Some("interface".into()),
                    attributes: vec![],
                    methods: vec![ClassMember {
                        visibility: Visibility::Public,
                        name: "run".into(),
                        member_type: Some("void".into()),
                        is_static: false,
                        is_abstract: false,
                        is_method: true,
                        params: None,
                    }],
                },
                ClassNode {
                    id: "B".into(),
                    label: "Impl".into(),
                    annotation: None,
                    attributes: vec![],
                    methods: vec![],
                },
            ],
            relationships: vec![ClassRelationship {
                from: "A".into(),
                to: "B".into(),
                rel_type: RelationshipType::Realization,
                marker_at: MarkerEnd::From,
                label: Some("implements".into()),
                from_cardinality: None,
                to_cardinality: None,
            }],
            namespaces: vec![],
        };
        let out = render_class_ascii(
            &ascii_diag,
            &AsciiRenderOptions {
                use_ascii: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(out.is_ascii(), "non-ASCII found:\n{out}");
        assert!(out.contains("<<interface>>"));
        assert!(out.contains("implements"));

        // Verify cyclic class diagrams terminate cleanly.
        ascii_diag.relationships.push(ClassRelationship {
            from: "B".into(),
            to: "A".into(),
            rel_type: RelationshipType::Dependency,
            marker_at: MarkerEnd::To,
            label: Some("uses".into()),
            from_cardinality: None,
            to_cardinality: None,
        });
        let cyclic = render_class_ascii(&ascii_diag, &AsciiRenderOptions::default()).unwrap();
        assert!(cyclic.contains("Service"));
        assert!(cyclic.contains("Impl"));
    }
}
