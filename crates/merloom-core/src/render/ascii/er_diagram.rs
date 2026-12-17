//! Entity-Relationship (ER) Diagram Unicode/ASCII renderer.
//!
//! Renders tabular-aligned entity boxes (`PK`/`FK`/`UK`, type, name, comment) with exact
//! CJK column alignment, connected-component grid layout with dynamic label-aware gaps,
//! and crow's-foot relationship connectors (`||--o{`, `}o..||`, etc.).

use std::collections::{BTreeMap, BTreeSet};

use crate::error::Result;
use crate::text_metrics::str_display_width;
use crate::types::{AsciiRenderOptions, Cardinality, ErDiagram, ErEntity, ErRelationship};

use super::{Canvas, CellRole};

#[derive(Debug, Clone)]
struct PlacedEntity {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    sections: Vec<Vec<String>>,
    row_id: usize,
    col_id: usize,
}

impl PlacedEntity {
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
}

/// Render an `ErDiagram` into Unicode/ASCII text.
pub fn render_er_ascii(diagram: &ErDiagram, options: &AsciiRenderOptions) -> Result<String> {
    if diagram.entities.is_empty() {
        return Ok(String::new());
    }

    let use_ascii = options.use_ascii();
    let pad = options.box_border_padding().max(1);
    let n = diagram.entities.len();

    let mut id_to_idx: BTreeMap<&str, usize> = BTreeMap::new();
    for (idx, ent) in diagram.entities.iter().enumerate() {
        id_to_idx.insert(ent.id.as_str(), idx);
    }

    // 1. Build tabular-aligned sections and exact CJK box dimensions for each entity.
    let mut sections_list: Vec<Vec<Vec<String>>> = Vec::with_capacity(n);
    let mut sizes: Vec<(usize, usize)> = Vec::with_capacity(n);
    for ent in &diagram.entities {
        let secs = build_entity_sections(ent);
        let (w, h) = Canvas::multi_box_dimensions(&secs, pad);
        sections_list.push(secs);
        sizes.push((w, h));
    }

    // Map pair (min, max) -> max relationship label width so gaps fit crow's-foot + labels cleanly.
    let mut pair_label_w: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for rel in &diagram.relationships {
        if let (Some(&i1), Some(&i2)) = (
            id_to_idx.get(rel.entity1.as_str()),
            id_to_idx.get(rel.entity2.as_str()),
        ) {
            let key = (i1.min(i2), i1.max(i2));
            let lw = rel
                .label
                .split('\n')
                .map(str_display_width)
                .max()
                .unwrap_or(0);
            let entry = pair_label_w.entry(key).or_insert(0);
            *entry = (*entry).max(lw);
        }
    }

    // 2. Partition into connected components (preserving declaration order).
    let components = find_connected_components(n, diagram, &id_to_idx);

    let base_h_gap = options.padding_x().max(8);
    let v_gap = options.padding_y().max(4);
    let comp_gap = v_gap + 2;

    let mut placed: Vec<PlacedEntity> = sections_list
        .into_iter()
        .zip(&sizes)
        .map(|(sections, &(w, h))| PlacedEntity {
            x: 0,
            y: 0,
            w,
            h,
            sections,
            row_id: 0,
            col_id: 0,
        })
        .collect();

    let mut cur_y = 0usize;
    let mut global_row = 0usize;
    for comp in components {
        let max_per_row = ((comp.len() as f64).sqrt().ceil() as usize).max(2);
        let mut cur_x = 0usize;
        let mut max_row_h = 0usize;
        let mut col = 0usize;
        let mut prev_in_row: Option<usize> = None;

        for &idx in &comp {
            if col >= max_per_row {
                cur_y += max_row_h + v_gap;
                cur_x = 0;
                max_row_h = 0;
                col = 0;
                global_row += 1;
                prev_in_row = None;
            }
            if let Some(prev) = prev_in_row {
                let key = (prev.min(idx), prev.max(idx));
                let lw = pair_label_w.get(&key).copied().unwrap_or(0);
                let gap = base_h_gap.max(lw + 8);
                cur_x += gap;
            }

            placed[idx].x = cur_x;
            placed[idx].y = cur_y;
            placed[idx].row_id = global_row;
            placed[idx].col_id = col;

            cur_x += sizes[idx].0;
            max_row_h = max_row_h.max(sizes[idx].1);
            prev_in_row = Some(idx);
            col += 1;
        }

        cur_y += max_row_h + comp_gap;
        global_row += 1;
    }

    let mut total_w = 1usize;
    let mut total_h = 1usize;
    for p in &placed {
        total_w = total_w.max(p.x + p.w + 4);
        total_h = total_h.max(p.y + p.h + 2);
    }

    let mut canvas = Canvas::new(total_w, total_h);

    // 3. Draw entity boxes.
    for p in &placed {
        canvas.draw_multi_box(p.x, p.y, &p.sections, pad, use_ascii, true);
    }

    // 4. Draw crow's-foot relationships.
    let mut pair_counts: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let mut rel_ctx = ErRelCtx {
        canvas: &mut canvas,
        placed: &placed,
        use_ascii,
        detour_track: 0,
    };
    for rel in &diagram.relationships {
        let (Some(&i1), Some(&i2)) = (
            id_to_idx.get(rel.entity1.as_str()),
            id_to_idx.get(rel.entity2.as_str()),
        ) else {
            continue;
        };
        let key = (i1.min(i2), i1.max(i2));
        let occurrence = *pair_counts.get(&key).unwrap_or(&0);
        pair_counts.insert(key, occurrence + 1);

        rel_ctx.draw_relationship(rel, i1, i2, occurrence);
    }

    Ok(canvas.render(options))
}

fn pad_display_right(s: &str, target_w: usize) -> String {
    let w = str_display_width(s);
    let mut out = String::with_capacity(s.len() + target_w.saturating_sub(w));
    out.push_str(s);
    for _ in w..target_w {
        out.push(' ');
    }
    out
}

fn build_entity_sections(entity: &ErEntity) -> Vec<Vec<String>> {
    let header: Vec<String> = entity.label.split('\n').map(str::to_string).collect();
    if entity.attributes.is_empty() {
        return vec![header];
    }

    let key_strs: Vec<String> = entity
        .attributes
        .iter()
        .map(|a| {
            a.keys
                .iter()
                .map(|k| k.as_str())
                .collect::<Vec<_>>()
                .join(",")
        })
        .collect();

    let max_key_w = key_strs
        .iter()
        .map(|k| str_display_width(k))
        .max()
        .unwrap_or(0);
    let max_type_w = entity
        .attributes
        .iter()
        .map(|a| str_display_width(&a.attr_type))
        .max()
        .unwrap_or(0);
    let has_comment = entity
        .attributes
        .iter()
        .any(|a| a.comment.as_deref().is_some_and(|c| !c.trim().is_empty()));
    let max_name_w = entity
        .attributes
        .iter()
        .map(|a| str_display_width(&a.name))
        .max()
        .unwrap_or(0);

    let mut rows = Vec::with_capacity(entity.attributes.len());
    for (idx, attr) in entity.attributes.iter().enumerate() {
        let mut line = String::new();
        if max_key_w > 0 {
            line.push_str(&pad_display_right(&key_strs[idx], max_key_w));
            line.push_str("  ");
        }
        line.push_str(&pad_display_right(&attr.attr_type, max_type_w));
        line.push_str("  ");
        if has_comment {
            line.push_str(&pad_display_right(&attr.name, max_name_w));
            if let Some(c) = attr.comment.as_deref()
                && !c.trim().is_empty()
            {
                line.push_str("  \"");
                line.push_str(c.trim());
                line.push('"');
            }
        } else {
            line.push_str(&attr.name);
        }
        rows.push(line.trim_end().to_string());
    }

    vec![header, rows]
}

fn find_connected_components(
    n: usize,
    diagram: &ErDiagram,
    id_to_idx: &BTreeMap<&str, usize>,
) -> Vec<Vec<usize>> {
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for rel in &diagram.relationships {
        if let (Some(&a), Some(&b)) = (
            id_to_idx.get(rel.entity1.as_str()),
            id_to_idx.get(rel.entity2.as_str()),
        ) && a != b
        {
            adj[a].push(b);
            adj[b].push(a);
        }
    }

    let mut visited = vec![false; n];
    let mut components = Vec::new();
    for start in 0..n {
        if visited[start] {
            continue;
        }
        let mut stack = vec![start];
        let mut comp_set = BTreeSet::new();
        while let Some(u) = stack.pop() {
            if visited[u] {
                continue;
            }
            visited[u] = true;
            comp_set.insert(u);
            for &v in &adj[u] {
                if !visited[v] {
                    stack.push(v);
                }
            }
        }
        components.push(comp_set.into_iter().collect());
    }
    components
}

fn crows_foot_horizontal(card: Cardinality, is_right: bool, use_ascii: bool) -> &'static str {
    if use_ascii {
        match (card, is_right) {
            (Cardinality::One, _) => "||",
            (Cardinality::ZeroOne, false) => "|o",
            (Cardinality::ZeroOne, true) => "o|",
            (Cardinality::Many, false) => "}|",
            (Cardinality::Many, true) => "|{",
            (Cardinality::ZeroMany, false) => "}o",
            (Cardinality::ZeroMany, true) => "o{",
        }
    } else {
        match (card, is_right) {
            (Cardinality::One, _) => "║",
            (Cardinality::ZeroOne, false) => "│○",
            (Cardinality::ZeroOne, true) => "○│",
            (Cardinality::Many, false) => "╢",
            (Cardinality::Many, true) => "╟",
            (Cardinality::ZeroMany, false) => "╢○",
            (Cardinality::ZeroMany, true) => "○╟",
        }
    }
}

fn crows_foot_vertical(card: Cardinality, is_bottom: bool, use_ascii: bool) -> &'static str {
    if use_ascii {
        match (card, is_bottom) {
            (Cardinality::One, _) => "=",
            (Cardinality::ZeroOne, _) => "o",
            (Cardinality::Many, false) => "^",
            (Cardinality::Many, true) => "v",
            (Cardinality::ZeroMany, false) => "o^",
            (Cardinality::ZeroMany, true) => "ov",
        }
    } else {
        match (card, is_bottom) {
            (Cardinality::One, _) => "═",
            (Cardinality::ZeroOne, _) => "○",
            (Cardinality::Many, false) => "╧",
            (Cardinality::Many, true) => "╤",
            (Cardinality::ZeroMany, false) => "╧○",
            (Cardinality::ZeroMany, true) => "╤○",
        }
    }
}

struct ErRelCtx<'a> {
    canvas: &'a mut Canvas,
    placed: &'a [PlacedEntity],
    use_ascii: bool,
    detour_track: usize,
}

impl ErRelCtx<'_> {
    fn draw_relationship(&mut self, rel: &ErRelationship, i1: usize, i2: usize, occurrence: usize) {
        let e1 = &self.placed[i1];
        let e2 = &self.placed[i2];
        let use_ascii = self.use_ascii;

        let h_ch = if rel.identifying {
            if use_ascii { '-' } else { '─' }
        } else if use_ascii {
            '.'
        } else {
            '┄'
        };
        let v_ch = if rel.identifying {
            if use_ascii { '|' } else { '│' }
        } else if use_ascii {
            ':'
        } else {
            '┆'
        };

        // Self-relationship loop on right side of entity.
        if i1 == i2 {
            let loop_x = e1.right() + 5;
            let y1 = e1.y + 1;
            let y2 = (y1 + 2).min(e1.bottom());
            self.canvas
                .draw_hline(e1.right() + 1, loop_x, y1, h_ch, CellRole::Line, use_ascii);
            self.canvas
                .draw_vline(loop_x, y1, y2, v_ch, CellRole::Line, use_ascii);
            self.canvas
                .draw_hline(e1.right() + 1, loop_x, y2, h_ch, CellRole::Line, use_ascii);
            if !use_ascii {
                self.canvas.set(loop_x, y1, '┐', CellRole::Corner);
                self.canvas.set(loop_x, y2, '┘', CellRole::Corner);
            }
            let m1 = crows_foot_horizontal(rel.cardinality1, false, use_ascii);
            let m2 = crows_foot_horizontal(rel.cardinality2, false, use_ascii);
            self.canvas
                .draw_text(e1.right() + 1, y1, m1, CellRole::Arrow);
            self.canvas
                .draw_text(e1.right() + 1, y2, m2, CellRole::Arrow);
            if !rel.label.trim().is_empty() {
                self.canvas
                    .draw_text(loop_x + 2, (y1 + y2) / 2, rel.label.trim(), CellRole::Text);
            }
            return;
        }

        let same_row = e1.row_id == e2.row_id;
        let row_adjacent = same_row && e1.col_id.abs_diff(e2.col_id) == 1;

        if row_adjacent {
            let (left, right, left_card, right_card) = if e1.x < e2.x {
                (e1, e2, rel.cardinality1, rel.cardinality2)
            } else {
                (e2, e1, rel.cardinality2, rel.cardinality1)
            };
            let start_x = left.x + left.w;
            let end_x = right.x.saturating_sub(1);
            let base_y = left.cy().min(right.cy());
            let line_y = (base_y + occurrence * 2).min(left.bottom().min(right.bottom()));

            if start_x <= end_x {
                self.canvas
                    .draw_hline(start_x, end_x, line_y, h_ch, CellRole::Line, use_ascii);

                let lm = crows_foot_horizontal(left_card, false, use_ascii);
                self.canvas.draw_text(start_x, line_y, lm, CellRole::Arrow);

                let rm = crows_foot_horizontal(right_card, true, use_ascii);
                let rm_w = str_display_width(rm);
                let rm_x = end_x.saturating_sub(rm_w.saturating_sub(1)).max(start_x);
                self.canvas.draw_text(rm_x, line_y, rm, CellRole::Arrow);

                if !rel.label.trim().is_empty() {
                    let gap_mid = (start_x + end_x) / 2;
                    let lines: Vec<&str> = rel.label.trim().split('\n').collect();
                    for (li, line) in lines.iter().enumerate() {
                        let lw = str_display_width(line);
                        let lx = gap_mid.saturating_sub(lw / 2).max(start_x);
                        self.canvas
                            .draw_text(lx, line_y + 1 + li, line, CellRole::Text);
                    }
                }
            }
        } else if same_row {
            // Non-adjacent entities on the same row: detour cleanly below the row so intermediate
            // entity boxes are never overwritten.
            let (left, right, left_card, right_card) = if e1.x < e2.x {
                (e1, e2, rel.cardinality1, rel.cardinality2)
            } else {
                (e2, e1, rel.cardinality2, rel.cardinality1)
            };
            let row_bot = self
                .placed
                .iter()
                .filter(|p| p.row_id == left.row_id)
                .map(PlacedEntity::bottom)
                .max()
                .unwrap_or(left.bottom().max(right.bottom()));
            let detour_y = row_bot + 2 + self.detour_track * 2;
            self.detour_track += 1;

            let lx = left.cx();
            let rx = right.cx();
            self.canvas.draw_vline(
                lx,
                left.bottom() + 1,
                detour_y,
                v_ch,
                CellRole::Line,
                use_ascii,
            );
            self.canvas
                .draw_hline(lx, rx, detour_y, h_ch, CellRole::Line, use_ascii);
            self.canvas.draw_vline(
                rx,
                right.bottom() + 1,
                detour_y,
                v_ch,
                CellRole::Line,
                use_ascii,
            );
            if !use_ascii {
                self.canvas.set(lx, detour_y, '└', CellRole::Corner);
                self.canvas.set(rx, detour_y, '┘', CellRole::Corner);
            }
            let m1 = crows_foot_vertical(left_card, false, use_ascii);
            let m2 = crows_foot_vertical(right_card, false, use_ascii);
            self.canvas
                .draw_text(lx, left.bottom() + 1, m1, CellRole::Arrow);
            self.canvas
                .draw_text(rx, right.bottom() + 1, m2, CellRole::Arrow);
            if !rel.label.trim().is_empty() {
                self.canvas.draw_text_centered(
                    (lx + rx) / 2,
                    detour_y + 1,
                    rel.label.trim(),
                    CellRole::Text,
                );
            }
        } else {
            // Vertical connection between different rows.
            let (upper, lower, upper_card, lower_card) = if e1.cy() < e2.cy() {
                (e1, e2, rel.cardinality1, rel.cardinality2)
            } else {
                (e2, e1, rel.cardinality2, rel.cardinality1)
            };

            let start_y = upper.y + upper.h;
            let end_y = lower.y.saturating_sub(1);
            let ux = (upper.cx() + occurrence * 2).min(upper.right().saturating_sub(1));
            let lx = (lower.cx() + occurrence * 2).min(lower.right().saturating_sub(1));

            if start_y <= end_y {
                let mid_y = (start_y + end_y) / 2;
                if ux == lx {
                    self.canvas
                        .draw_vline(ux, start_y, end_y, v_ch, CellRole::Line, use_ascii);
                } else {
                    self.canvas
                        .draw_vline(ux, start_y, mid_y, v_ch, CellRole::Line, use_ascii);
                    self.canvas
                        .draw_hline(ux, lx, mid_y, h_ch, CellRole::Line, use_ascii);
                    self.canvas
                        .draw_vline(lx, mid_y, end_y, v_ch, CellRole::Line, use_ascii);
                    if !use_ascii {
                        self.canvas.set(
                            ux,
                            mid_y,
                            if ux < lx { '└' } else { '┘' },
                            CellRole::Corner,
                        );
                        self.canvas.set(
                            lx,
                            mid_y,
                            if ux < lx { '┐' } else { '┌' },
                            CellRole::Corner,
                        );
                    }
                }

                let um = crows_foot_vertical(upper_card, false, use_ascii);
                let lm = crows_foot_vertical(lower_card, true, use_ascii);
                self.canvas.draw_text(ux, start_y, um, CellRole::Arrow);
                self.canvas.draw_text(lx, end_y, lm, CellRole::Arrow);

                if !rel.label.trim().is_empty() {
                    let label_x = ux.max(lx) + 2;
                    let lines: Vec<&str> = rel.label.trim().split('\n').collect();
                    for (li, line) in lines.iter().enumerate() {
                        self.canvas
                            .draw_text(label_x, mid_y + li, line, CellRole::Text);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ErAttribute, ErKey};

    fn sample_er_diagram() -> ErDiagram {
        ErDiagram {
            entities: vec![
                ErEntity {
                    id: "USER".into(),
                    label: "用户表".into(),
                    attributes: vec![
                        ErAttribute {
                            attr_type: "int".into(),
                            name: "id".into(),
                            keys: vec![ErKey::PK],
                            comment: None,
                        },
                        ErAttribute {
                            attr_type: "varchar".into(),
                            name: "用户名".into(),
                            keys: vec![ErKey::UK],
                            comment: None,
                        },
                    ],
                },
                ErEntity {
                    id: "ORDER".into(),
                    label: "订单表".into(),
                    attributes: vec![
                        ErAttribute {
                            attr_type: "int".into(),
                            name: "order_id".into(),
                            keys: vec![ErKey::PK],
                            comment: None,
                        },
                        ErAttribute {
                            attr_type: "int".into(),
                            name: "user_id".into(),
                            keys: vec![ErKey::FK],
                            comment: None,
                        },
                    ],
                },
            ],
            relationships: vec![ErRelationship {
                entity1: "USER".into(),
                entity2: "ORDER".into(),
                cardinality1: Cardinality::One,
                cardinality2: Cardinality::ZeroMany,
                label: "下订单".into(),
                identifying: true,
            }],
        }
    }

    #[test]
    fn er_entity_box_cjk_rows_have_exact_equal_width() {
        let mut diag = sample_er_diagram();
        diag.entities.truncate(1);
        diag.relationships.clear();
        let out = render_er_ascii(&diag, &AsciiRenderOptions::default()).unwrap();
        let lines: Vec<&str> = out.lines().collect();
        let expected = str_display_width(lines[0]);
        for (i, l) in lines.iter().enumerate() {
            assert_eq!(
                str_display_width(l),
                expected,
                "ER entity row {i} misaligned:\n{out}"
            );
        }
        assert!(out.contains("用户表"));
        assert!(out.contains("PK"));
        assert!(out.contains("UK"));
        assert!(out.contains("用户名"));
    }

    #[test]
    fn er_crows_foot_unicode_and_pure_ascii() {
        let diag = sample_er_diagram();
        let uni = render_er_ascii(&diag, &AsciiRenderOptions::default()).unwrap();
        assert!(uni.contains("下订单"));
        assert!(uni.contains("║"));
        assert!(uni.contains("○╟"));

        let ascii_diag = ErDiagram {
            entities: vec![
                ErEntity {
                    id: "CUSTOMER".into(),
                    label: "CUSTOMER".into(),
                    attributes: vec![ErAttribute {
                        attr_type: "int".into(),
                        name: "id".into(),
                        keys: vec![ErKey::PK],
                        comment: None,
                    }],
                },
                ErEntity {
                    id: "INVOICE".into(),
                    label: "INVOICE".into(),
                    attributes: vec![ErAttribute {
                        attr_type: "int".into(),
                        name: "cust_id".into(),
                        keys: vec![ErKey::FK],
                        comment: None,
                    }],
                },
            ],
            relationships: vec![ErRelationship {
                entity1: "CUSTOMER".into(),
                entity2: "INVOICE".into(),
                cardinality1: Cardinality::One,
                cardinality2: Cardinality::ZeroMany,
                label: "places".into(),
                identifying: false,
            }],
        };
        let ascii = render_er_ascii(
            &ascii_diag,
            &AsciiRenderOptions {
                use_ascii: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(ascii.is_ascii(), "non-ASCII found:\n{ascii}");
        assert!(ascii.contains("||"));
        assert!(ascii.contains("o{"));
        assert!(ascii.contains("places"));
    }
}
