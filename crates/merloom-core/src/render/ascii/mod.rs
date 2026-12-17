pub mod class_diagram;
pub mod color;
pub mod er_diagram;
pub mod flowchart;
pub mod pie;
pub mod sequence;
pub mod xychart;

use std::collections::BTreeMap;

use crate::error::Result;
use crate::text_metrics::{char_display_width, str_display_width};
use crate::types::{AsciiRenderOptions, Diagram};

/// Top-level dispatcher rendering any parsed `Diagram` to Unicode box-drawing or pure ASCII text.
pub fn render_diagram_ascii(diagram: &Diagram, options: &AsciiRenderOptions) -> Result<String> {
    match diagram {
        Diagram::Flowchart(g) => flowchart::render_flowchart_ascii(g, options),
        Diagram::Sequence(s) => sequence::render_sequence_ascii(s, options),
        Diagram::Class(c) => class_diagram::render_class_ascii(c, options),
        Diagram::Er(e) => er_diagram::render_er_ascii(e, options),
        Diagram::XYChart(x) => xychart::render_xychart_ascii(x, options),
        Diagram::Pie(p) => pie::render_pie_ascii(p, options),
    }
}

/// Semantic role of a terminal grid cell (used for ANSI/HTML theme coloring).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellRole {
    Empty,
    Text,
    Border,
    Line,
    Arrow,
    Corner,
    Junction,
    Accent,
}

/// A single terminal column cell on the CJK-aware 2D grid canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cell {
    Char(char, CellRole),
    /// Trailing placeholder for the 2nd terminal column of a double-width (CJK/emoji) char.
    WideContinuation,
}

/// Box border styling for `Canvas::draw_box`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoxCorners {
    pub tl: char,
    pub tr: char,
    pub bl: char,
    pub br: char,
    pub h: char,
    pub v: char,
}

impl BoxCorners {
    pub const fn single(use_ascii: bool) -> Self {
        if use_ascii {
            Self {
                tl: '+',
                tr: '+',
                bl: '+',
                br: '+',
                h: '-',
                v: '|',
            }
        } else {
            Self {
                tl: '┌',
                tr: '┐',
                bl: '└',
                br: '┘',
                h: '─',
                v: '│',
            }
        }
    }

    pub const fn rounded(use_ascii: bool) -> Self {
        if use_ascii {
            Self {
                tl: '.',
                tr: '.',
                bl: '\'',
                br: '\'',
                h: '-',
                v: '|',
            }
        } else {
            Self {
                tl: '╭',
                tr: '╮',
                bl: '╰',
                br: '╯',
                h: '─',
                v: '│',
            }
        }
    }

    pub const fn double(use_ascii: bool) -> Self {
        if use_ascii {
            Self {
                tl: '#',
                tr: '#',
                bl: '#',
                br: '#',
                h: '=',
                v: '|',
            }
        } else {
            Self {
                tl: '╔',
                tr: '╗',
                bl: '╚',
                br: '╝',
                h: '═',
                v: '║',
            }
        }
    }

    pub const fn dashed(use_ascii: bool) -> Self {
        if use_ascii {
            Self {
                tl: '+',
                tr: '+',
                bl: '+',
                br: '+',
                h: '.',
                v: ':',
            }
        } else {
            Self {
                tl: '┌',
                tr: '┐',
                bl: '└',
                br: '┘',
                h: '┄',
                v: '┆',
            }
        }
    }
}

/// CJK-first 2D terminal grid canvas.
///
/// Every column index corresponds to exactly **1 terminal display column**. Double-width
/// characters (CJK, Hiragana, Katakana, Hangul, fullwidth, emoji) occupy 2 consecutive slots:
/// `Cell::Char(ch, role)` at `x` and `Cell::WideContinuation` at `x + 1`.
#[derive(Debug, Clone)]
pub struct Canvas {
    width: usize,
    height: usize,
    rows: Vec<Vec<Cell>>,
    color_overrides: BTreeMap<(usize, usize), String>,
}

impl Canvas {
    pub fn new(width: usize, height: usize) -> Self {
        let rows = vec![vec![Cell::Char(' ', CellRole::Empty); width]; height];
        Self {
            width,
            height,
            rows,
            color_overrides: BTreeMap::new(),
        }
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub(crate) fn row_cells(&self, y: usize) -> &[Cell] {
        &self.rows[y]
    }

    pub(crate) fn color_override(&self, x: usize, y: usize) -> Option<&str> {
        self.color_overrides.get(&(x, y)).map(String::as_str)
    }

    /// Grow the canvas in-place so it has at least `(min_w, min_h)` dimensions.
    pub fn ensure_size(&mut self, min_w: usize, min_h: usize) {
        if min_w > self.width {
            for row in &mut self.rows {
                row.resize(min_w, Cell::Char(' ', CellRole::Empty));
            }
            self.width = min_w;
        }
        if min_h > self.height {
            self.rows
                .resize(min_h, vec![Cell::Char(' ', CellRole::Empty); self.width]);
            self.height = min_h;
        }
    }

    pub fn get(&self, x: usize, y: usize) -> Option<Cell> {
        self.rows.get(y).and_then(|r| r.get(x)).copied()
    }

    /// True if cell `(x, y)` is empty whitespace (or out of bounds).
    pub fn is_empty_at(&self, x: usize, y: usize) -> bool {
        match self.get(x, y) {
            None | Some(Cell::Char(' ', CellRole::Empty)) => true,
            Some(_) => false,
        }
    }

    /// Clean up wide-character invariants before overwriting column `x` on row `y`.
    fn clear_wide_collision(&mut self, x: usize, y: usize) {
        if y >= self.height || x >= self.width {
            return;
        }
        match self.rows[y][x] {
            Cell::WideContinuation => {
                // Overwriting the trailing half of a wide char: blank its leading half.
                if x > 0 {
                    self.rows[y][x - 1] = Cell::Char(' ', CellRole::Empty);
                    self.color_overrides.remove(&(x - 1, y));
                }
            }
            Cell::Char(old, _) if char_display_width(old) == 2 => {
                // Overwriting the leading half of a wide char: blank its trailing continuation.
                if x + 1 < self.width && self.rows[y][x + 1] == Cell::WideContinuation {
                    self.rows[y][x + 1] = Cell::Char(' ', CellRole::Empty);
                    self.color_overrides.remove(&(x + 1, y));
                }
            }
            Cell::Char(_, _) => {}
        }
    }

    /// Place a single character at `(x, y)` with `role`, maintaining wide-char invariants.
    pub fn set(&mut self, x: usize, y: usize, ch: char, role: CellRole) {
        let w = char_display_width(ch);
        if w == 0 {
            return;
        }
        self.ensure_size(x + w, y + 1);
        self.clear_wide_collision(x, y);
        if w == 2 {
            self.clear_wide_collision(x + 1, y);
        }
        self.rows[y][x] = Cell::Char(ch, role);
        self.color_overrides.remove(&(x, y));
        if w == 2 {
            self.rows[y][x + 1] = Cell::WideContinuation;
            self.color_overrides.remove(&(x + 1, y));
        }
    }

    /// Place a character with an explicit hex color override (used by multi-series charts).
    pub fn set_colored(&mut self, x: usize, y: usize, ch: char, role: CellRole, hex: &str) {
        let w = char_display_width(ch);
        if w == 0 {
            return;
        }
        self.set(x, y, ch, role);
        self.color_overrides.insert((x, y), hex.to_string());
    }

    /// Place a line/corner/junction character, merging cleanly with existing box-drawing chars
    /// without clobbering text labels or arrowheads.
    pub fn set_line(&mut self, x: usize, y: usize, ch: char, role: CellRole, use_ascii: bool) {
        self.ensure_size(x + 1, y + 1);
        match self.rows[y][x] {
            Cell::WideContinuation => {}
            Cell::Char(_, CellRole::Text | CellRole::Arrow) => {}
            Cell::Char(' ', CellRole::Empty) => {
                self.set(x, y, ch, role);
            }
            Cell::Char(existing, existing_role) => {
                if let Some(merged) = merge_line_char(existing, ch, use_ascii) {
                    let next_role = if existing_role == CellRole::Border {
                        if merged == existing {
                            CellRole::Border
                        } else {
                            CellRole::Junction
                        }
                    } else if existing_role == CellRole::Junction {
                        CellRole::Junction
                    } else if merged != existing && merged != ch {
                        CellRole::Line
                    } else if merged == existing {
                        existing_role
                    } else {
                        role
                    };
                    self.set(x, y, merged, next_role);
                } else if existing_role == CellRole::Empty {
                    self.set(x, y, ch, role);
                }
            }
        }
    }

    /// Draw a horizontal line from `x1` to `x2` (inclusive, either order) using smart merging.
    pub fn draw_hline(
        &mut self,
        x1: usize,
        x2: usize,
        y: usize,
        ch: char,
        role: CellRole,
        use_ascii: bool,
    ) {
        let lo = x1.min(x2);
        let hi = x1.max(x2);
        for x in lo..=hi {
            self.set_line(x, y, ch, role, use_ascii);
        }
    }

    /// Draw a vertical line from `y1` to `y2` (inclusive, either order) using smart merging.
    pub fn draw_vline(
        &mut self,
        x: usize,
        y1: usize,
        y2: usize,
        ch: char,
        role: CellRole,
        use_ascii: bool,
    ) {
        let lo = y1.min(y2);
        let hi = y1.max(y2);
        for y in lo..=hi {
            self.set_line(x, y, ch, role, use_ascii);
        }
    }

    /// Draw UTF-8 / CJK text starting at `(x, y)` advancing by `char_display_width`.
    /// Returns the column immediately after the last written glyph.
    pub fn draw_text(&mut self, x: usize, y: usize, text: &str, role: CellRole) -> usize {
        let w = str_display_width(text);
        if w == 0 {
            return x;
        }
        self.ensure_size(x + w, y + 1);
        let mut col = x;
        for ch in text.chars() {
            let cw = char_display_width(ch);
            if cw == 0 {
                continue;
            }
            self.set(col, y, ch, role);
            col += cw;
        }
        col
    }

    /// Draw text centered around `center_x` on row `y`.
    pub fn draw_text_centered(&mut self, center_x: usize, y: usize, text: &str, role: CellRole) {
        let w = str_display_width(text);
        let start_x = center_x.saturating_sub(w / 2);
        self.draw_text(start_x, y, text, role);
    }

    /// Draw a rectangular box with custom corners and border characters at `(x, y)` of size `(w, h)`.
    pub fn draw_box(
        &mut self,
        x: usize,
        y: usize,
        w: usize,
        h: usize,
        corners: BoxCorners,
        role: CellRole,
    ) {
        if w < 2 || h < 2 {
            return;
        }
        self.ensure_size(x + w, y + h);
        let right = x + w - 1;
        let bottom = y + h - 1;

        self.set(x, y, corners.tl, role);
        self.set(right, y, corners.tr, role);
        self.set(x, bottom, corners.bl, role);
        self.set(right, bottom, corners.br, role);

        for cx in (x + 1)..right {
            self.set(cx, y, corners.h, role);
            self.set(cx, bottom, corners.h, role);
        }
        for cy in (y + 1)..bottom {
            self.set(x, cy, corners.v, role);
            self.set(right, cy, corners.v, role);
        }
    }

    /// Compute the exact `(width, height)` of a multi-compartment box for `sections`.
    pub fn multi_box_dimensions(sections: &[Vec<String>], padding: usize) -> (usize, usize) {
        let max_text_w = sections
            .iter()
            .flat_map(|s| s.iter())
            .map(|l| str_display_width(l))
            .max()
            .unwrap_or(0)
            .max(1);
        let width = max_text_w + 2 * padding + 2;
        let total_lines: usize = sections.iter().map(|s| s.len().max(1)).sum();
        let dividers = sections.len().saturating_sub(1);
        let height = total_lines + dividers + 2;
        (width, height)
    }

    /// Draw a multi-compartment box (used by Class, ER, and Pie cards) with exact CJK alignment.
    /// Returns `(width, height)` of the drawn box.
    pub fn draw_multi_box(
        &mut self,
        x: usize,
        y: usize,
        sections: &[Vec<String>],
        padding: usize,
        use_ascii: bool,
        center_header: bool,
    ) -> (usize, usize) {
        let (w, h) = Self::multi_box_dimensions(sections, padding);
        if sections.is_empty() {
            return (0, 0);
        }
        let corners = BoxCorners::single(use_ascii);
        self.draw_box(x, y, w, h, corners, CellRole::Border);

        let div_l = if use_ascii { '+' } else { '├' };
        let div_r = if use_ascii { '+' } else { '┤' };
        let inner_w = w - 2;
        let right = x + w - 1;

        let mut row = y + 1;
        for (s_idx, section) in sections.iter().enumerate() {
            if section.is_empty() {
                row += 1;
            } else {
                for line in section {
                    let lw = str_display_width(line);
                    let col = if s_idx == 0 && center_header {
                        x + 1 + inner_w.saturating_sub(lw) / 2
                    } else {
                        x + 1 + padding
                    };
                    self.draw_text(col, row, line, CellRole::Text);
                    row += 1;
                }
            }

            if s_idx + 1 < sections.len() {
                self.set(x, row, div_l, CellRole::Border);
                for cx in (x + 1)..right {
                    self.set(cx, row, corners.h, CellRole::Border);
                }
                self.set(right, row, div_r, CellRole::Border);
                row += 1;
            }
        }

        (w, h)
    }

    /// Serialize this canvas to a multi-line string applying `options.color_mode()` and `theme`.
    pub fn render(&self, options: &AsciiRenderOptions) -> String {
        color::render_canvas(self, options)
    }
}

// ============================================================================
// Smart Box-Drawing Junction Merging (4-bit Cardinal Connectivity Mask)
// ============================================================================

const DIR_N: u8 = 0b0001;
const DIR_E: u8 = 0b0010;
const DIR_S: u8 = 0b0100;
const DIR_W: u8 = 0b1000;

fn box_char_mask(ch: char) -> Option<u8> {
    let m = match ch {
        '─' | '┄' | '╌' | '━' => DIR_E | DIR_W,
        '│' | '┆' | '┊' | '┃' => DIR_N | DIR_S,
        '┌' | '╭' | '┏' => DIR_E | DIR_S,
        '┐' | '╮' | '┓' => DIR_W | DIR_S,
        '└' | '╰' | '┗' => DIR_N | DIR_E,
        '┘' | '╯' | '┛' => DIR_N | DIR_W,
        '├' | '┣' => DIR_N | DIR_E | DIR_S,
        '┤' | '┫' => DIR_N | DIR_W | DIR_S,
        '┬' | '┳' => DIR_E | DIR_W | DIR_S,
        '┴' | '┻' => DIR_N | DIR_E | DIR_W,
        '┼' | '╋' => DIR_N | DIR_E | DIR_S | DIR_W,
        '╵' => DIR_N,
        '╶' => DIR_E,
        '╷' => DIR_S,
        '╴' => DIR_W,
        _ => return None,
    };
    Some(m)
}

fn is_thick_box_char(ch: char) -> bool {
    matches!(
        ch,
        '━' | '┃' | '┏' | '┓' | '┗' | '┛' | '┣' | '┫' | '┳' | '┻' | '╋'
    )
}

fn is_dotted_box_char(ch: char) -> bool {
    matches!(ch, '┄' | '┆' | '╌' | '┊')
}

fn mask_to_light_char(mask: u8) -> char {
    match mask {
        DIR_N => '╵',
        DIR_E => '╶',
        DIR_S => '╷',
        DIR_W => '╴',
        m if m == (DIR_E | DIR_W) => '─',
        m if m == (DIR_N | DIR_S) => '│',
        m if m == (DIR_E | DIR_S) => '┌',
        m if m == (DIR_W | DIR_S) => '┐',
        m if m == (DIR_N | DIR_E) => '└',
        m if m == (DIR_N | DIR_W) => '┘',
        m if m == (DIR_N | DIR_E | DIR_S) => '├',
        m if m == (DIR_N | DIR_W | DIR_S) => '┤',
        m if m == (DIR_E | DIR_W | DIR_S) => '┬',
        m if m == (DIR_N | DIR_E | DIR_W) => '┴',
        _ => '┼',
    }
}

fn mask_to_thick_char(mask: u8) -> char {
    match mask {
        m if m == (DIR_E | DIR_W) => '━',
        m if m == (DIR_N | DIR_S) => '┃',
        m if m == (DIR_E | DIR_S) => '┏',
        m if m == (DIR_W | DIR_S) => '┓',
        m if m == (DIR_N | DIR_E) => '┗',
        m if m == (DIR_N | DIR_W) => '┛',
        m if m == (DIR_N | DIR_E | DIR_S) => '┣',
        m if m == (DIR_N | DIR_W | DIR_S) => '┫',
        m if m == (DIR_E | DIR_W | DIR_S) => '┳',
        m if m == (DIR_N | DIR_E | DIR_W) => '┻',
        _ => '╋',
    }
}

/// Merge two overlapping line/box-drawing characters cleanly.
///
/// Examples:
/// - `merge_line_char('─', '│', false)` -> `Some('┼')`
/// - `merge_line_char('─', '┘', false)` -> `Some('┴')`
/// - `merge_line_char('─', '╷', false)` -> `Some('┬')`
/// - `merge_line_char('-', '|', true)`  -> `Some('+')`
pub fn merge_line_char(existing: char, incoming: char, use_ascii: bool) -> Option<char> {
    if use_ascii {
        let is_h = |c: char| matches!(c, '-' | '=' | '.');
        let is_v = |c: char| matches!(c, '|' | ':');
        if existing == '+' || incoming == '+' {
            return Some('+');
        }
        if (is_h(existing) && is_v(incoming)) || (is_v(existing) && is_h(incoming)) {
            return Some('+');
        }
        if is_h(existing) && is_h(incoming) {
            // Prefer stronger stroke: '=' > '-' > '.'
            return Some(if existing == '=' || incoming == '=' {
                '='
            } else if existing == '-' || incoming == '-' {
                '-'
            } else {
                '.'
            });
        }
        if is_v(existing) && is_v(incoming) {
            return Some(if existing == '|' || incoming == '|' {
                '|'
            } else {
                ':'
            });
        }
        return None;
    }

    let m1 = box_char_mask(existing)?;
    let m2 = box_char_mask(incoming)?;
    let merged = m1 | m2;

    // Preserve dotted style when identical straight dotted lines overlap.
    if m1 == m2 && is_dotted_box_char(existing) && is_dotted_box_char(incoming) {
        return Some(existing);
    }
    // Preserve thick style when both strokes are thick.
    if is_thick_box_char(existing) && is_thick_box_char(incoming) {
        return Some(mask_to_thick_char(merged));
    }
    // Keep solid straight stroke if dotted crosses/overlaps collinear solid stroke.
    if m1 == m2 && (is_dotted_box_char(existing) || is_dotted_box_char(incoming)) {
        return Some(if is_dotted_box_char(existing) {
            incoming
        } else {
            existing
        });
    }

    Some(mask_to_light_char(merged))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cjk_box_rows_have_exact_equal_display_width() {
        let labels = [
            "Start",
            "开始编译",
            "待機中",
            "Сервер",
            "A测试1",
            "hello世界!",
        ];
        let opts = AsciiRenderOptions::default();

        for label in labels {
            let mut canvas = Canvas::new(0, 0);
            let (w, h) = canvas.draw_multi_box(0, 0, &[vec![label.to_string()]], 1, false, true);
            let out = canvas.render(&opts);
            let lines: Vec<&str> = out.lines().collect();
            assert_eq!(lines.len(), h, "unexpected height for {label}");
            for (idx, line) in lines.iter().enumerate() {
                assert_eq!(
                    str_display_width(line),
                    w,
                    "row {idx} misaligned for '{label}':\n{out}"
                );
            }
            assert!(out.contains(label));
        }
    }

    #[test]
    fn wide_char_overwrite_hygiene_preserves_column_width() {
        let mut canvas = Canvas::new(10, 1);
        canvas.draw_text(0, 0, "开始编译", CellRole::Text);
        // Overwrite trailing half of '开' (col 1) with 'X' -> col 0 becomes space, col 1 becomes 'X'.
        canvas.set(1, 0, 'X', CellRole::Text);
        // Overwrite leading half of '编' (col 4) with 'Y' -> col 4 becomes 'Y', col 5 becomes space.
        canvas.set(4, 0, 'Y', CellRole::Text);
        canvas.set(8, 0, '│', CellRole::Border);

        let out = canvas.render(&AsciiRenderOptions::default());
        assert_eq!(str_display_width(&out), 9);
        assert!(out.ends_with('│'));
    }

    #[test]
    fn smart_junction_merging_unicode_and_ascii() {
        assert_eq!(merge_line_char('─', '│', false), Some('┼'));
        assert_eq!(merge_line_char('─', '┘', false), Some('┴'));
        assert_eq!(merge_line_char('─', '┌', false), Some('┬'));
        assert_eq!(merge_line_char('─', '╷', false), Some('┬'));
        assert_eq!(merge_line_char('─', '╵', false), Some('┴'));
        assert_eq!(merge_line_char('│', '╶', false), Some('├'));
        assert_eq!(merge_line_char('│', '╴', false), Some('┤'));
        assert_eq!(merge_line_char('┌', '┘', false), Some('┼'));
        assert_eq!(merge_line_char('━', '┃', false), Some('╋'));

        assert_eq!(merge_line_char('-', '|', true), Some('+'));
        assert_eq!(merge_line_char('=', ':', true), Some('+'));
        assert_eq!(merge_line_char('-', '.', true), Some('-'));
    }

    #[test]
    fn set_line_keeps_edge_merges_in_line_role_and_only_upgrades_borders_to_junction() {
        let mut canvas = Canvas::new(4, 1);
        // Box border merged with outgoing stub upgrades to Junction.
        canvas.set(0, 0, '─', CellRole::Border);
        canvas.set_line(0, 0, '╷', CellRole::Junction, false);
        assert_eq!(canvas.get(0, 0), Some(Cell::Char('┬', CellRole::Junction)));

        // Two edge corners merging into fork `┴` keep CellRole::Line (not dark Border/Junction).
        canvas.set_line(1, 0, '┘', CellRole::Corner, false);
        canvas.set_line(1, 0, '└', CellRole::Corner, false);
        assert_eq!(canvas.get(1, 0), Some(Cell::Char('┴', CellRole::Line)));

        // Two perpendicular edge lines merging into `┼` also keep CellRole::Line.
        canvas.set_line(2, 0, '─', CellRole::Line, false);
        canvas.set_line(2, 0, '│', CellRole::Line, false);
        assert_eq!(canvas.get(2, 0), Some(Cell::Char('┼', CellRole::Line)));
    }

    #[test]
    fn dispatcher_renders_all_six_diagram_variants_and_all_color_modes() {
        use crate::types::{
            Actor, ActorType, ArrowHead, Cardinality, ClassDiagram, ClassMember, ClassNode,
            ClassRelationship, ColorMode, Direction, EdgeStyle, ErAttribute, ErDiagram, ErEntity,
            ErKey, ErRelationship, LineStyle, MarkerEnd, MermaidEdge, MermaidGraph, NodeShape,
            NumericRange, PieChart, PieSlice, RelationshipType, SequenceDiagram, SequenceMessage,
            Visibility, XYAxis, XYChart, XYChartSeries, XYSeriesType,
        };

        let mut g = MermaidGraph {
            direction: Direction::TD,
            is_state_diagram: true,
            ..Default::default()
        };
        g.ensure_node("_start", Some(String::new()), Some(NodeShape::StateStart));
        g.ensure_node("空闲", Some("空闲".into()), Some(NodeShape::Rounded));
        g.ensure_node("处理中", Some("处理中".into()), Some(NodeShape::Rounded));
        g.ensure_node("完成", Some("完成".into()), Some(NodeShape::Rounded));
        g.ensure_node("失败", Some("失败".into()), Some(NodeShape::Rounded));
        g.ensure_node("_end", Some(String::new()), Some(NodeShape::StateEnd));
        for (s, t, lbl) in [
            ("_start", "空闲", None),
            ("空闲", "处理中", Some("开始")),
            ("处理中", "完成", Some("成功")),
            ("处理中", "失败", Some("出错")),
            ("失败", "空闲", Some("重试")),
            ("完成", "_end", None),
        ] {
            g.edges.push(MermaidEdge {
                source: s.into(),
                target: t.into(),
                label: lbl.map(str::to_string),
                style: EdgeStyle::Solid,
                has_arrow_start: false,
                has_arrow_end: true,
            });
        }

        let seq = SequenceDiagram {
            actors: vec![
                Actor {
                    id: "c".into(),
                    label: "客户端".into(),
                    actor_type: ActorType::Participant,
                },
                Actor {
                    id: "s".into(),
                    label: "服务器".into(),
                    actor_type: ActorType::Participant,
                },
            ],
            messages: vec![
                SequenceMessage {
                    from: "c".into(),
                    to: "s".into(),
                    label: "发送请求".into(),
                    line_style: LineStyle::Solid,
                    arrow_head: ArrowHead::Filled,
                    activate: true,
                    deactivate: false,
                },
                SequenceMessage {
                    from: "s".into(),
                    to: "c".into(),
                    label: "返回数据".into(),
                    line_style: LineStyle::Dashed,
                    arrow_head: ArrowHead::Filled,
                    activate: false,
                    deactivate: true,
                },
            ],
            ..Default::default()
        };

        let cls = ClassDiagram {
            direction: Direction::TD,
            classes: vec![
                ClassNode {
                    id: "A".into(),
                    label: "动物".into(),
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
                    methods: vec![],
                },
                ClassNode {
                    id: "B".into(),
                    label: "鸭子".into(),
                    annotation: None,
                    attributes: vec![],
                    methods: vec![ClassMember {
                        visibility: Visibility::Public,
                        name: "swim".into(),
                        member_type: None,
                        is_static: false,
                        is_abstract: false,
                        is_method: true,
                        params: None,
                    }],
                },
            ],
            relationships: vec![ClassRelationship {
                from: "A".into(),
                to: "B".into(),
                rel_type: RelationshipType::Inheritance,
                marker_at: MarkerEnd::From,
                label: None,
                from_cardinality: None,
                to_cardinality: None,
            }],
            namespaces: vec![],
        };

        let er = ErDiagram {
            entities: vec![
                ErEntity {
                    id: "U".into(),
                    label: "用户".into(),
                    attributes: vec![ErAttribute {
                        attr_type: "int".into(),
                        name: "id".into(),
                        keys: vec![ErKey::PK],
                        comment: None,
                    }],
                },
                ErEntity {
                    id: "O".into(),
                    label: "订单".into(),
                    attributes: vec![ErAttribute {
                        attr_type: "int".into(),
                        name: "uid".into(),
                        keys: vec![ErKey::FK],
                        comment: None,
                    }],
                },
            ],
            relationships: vec![ErRelationship {
                entity1: "U".into(),
                entity2: "O".into(),
                cardinality1: Cardinality::One,
                cardinality2: Cardinality::ZeroMany,
                label: "下单".into(),
                identifying: true,
            }],
        };

        let xy = XYChart {
            title: Some("月度指标".into()),
            horizontal: false,
            x_axis: XYAxis {
                title: None,
                categories: Some(vec!["一月".into(), "二月".into(), "三月".into()]),
                range: None,
            },
            y_axis: XYAxis {
                title: None,
                categories: None,
                range: Some(NumericRange {
                    min: 0.0,
                    max: 100.0,
                }),
            },
            series: vec![XYChartSeries {
                series_type: XYSeriesType::Bar,
                label: Some("访问量".into()),
                data: vec![30.0, 75.0, 95.0],
            }],
        };

        let pie = PieChart {
            title: Some("代码占比".into()),
            show_data: true,
            slices: vec![
                PieSlice {
                    label: "Rust".into(),
                    value: 70.0,
                },
                PieSlice {
                    label: "日本語".into(),
                    value: 30.0,
                },
            ],
        };

        let diagrams = [
            ("state", Diagram::Flowchart(g)),
            ("sequence", Diagram::Sequence(seq)),
            ("class", Diagram::Class(cls)),
            ("er", Diagram::Er(er)),
            ("xychart", Diagram::XYChart(xy)),
            ("pie", Diagram::Pie(pie)),
        ];

        for (name, diagram) in &diagrams {
            let plain = render_diagram_ascii(diagram, &AsciiRenderOptions::default()).unwrap();
            assert!(!plain.is_empty(), "{name} produced empty output");

            for mode in [
                ColorMode::Ansi16,
                ColorMode::Ansi256,
                ColorMode::Truecolor,
                ColorMode::Html,
            ] {
                let opts = AsciiRenderOptions {
                    color_mode: Some(mode),
                    ..Default::default()
                };
                let colored = render_diagram_ascii(diagram, &opts).unwrap();
                assert!(!colored.is_empty());
                match mode {
                    ColorMode::Html => assert!(colored.contains("<span style=\"color:")),
                    _ => assert!(colored.contains('\x1b')),
                }
            }
        }
    }

    #[test]
    fn end_to_end_parse_and_render_blog_multilingual_diagrams() {
        let samples = [
            (
                "zh_flowchart",
                "graph TD\n    Start[开始编译] --> Check{检查语法}\n    Check -->|通过| Build[构建产物]\n    Check -->|失败| Err[编译错误]\n    Build --> Test{运行测试}\n    Test -->|通过| Deploy[部署上线]\n    Test -->|失败| Fix[修复代码]\n    Err --> Fix\n    Fix --> Check",
                &["开始编译", "检查语法", "构建产物", "部署上线", "修复代码"][..],
            ),
            (
                "ja_state",
                "stateDiagram-v2\n    [*] --> 待機中\n    待機中 --> 処理中: 開始\n    処理中 --> 完了: 成功\n    処理中 --> エラー: 失敗\n    エラー --> 待機中: リトライ\n    完了 --> [*]",
                &["待機中", "処理中", "完了", "エラー", "リトライ"][..],
            ),
            (
                "ru_sequence",
                "sequenceDiagram\n    participant Клиент\n    participant Сервер\n    participant База данных\n    Клиент->>Сервер: Отправить запрос\n    Сервер->>База данных: Запросить данные\n    База данных-->>Сервер: Вернуть результат\n    Сервер-->>Клиент: Ответ",
                &["Клиент", "Сервер", "База данных", "Отправить запрос"][..],
            ),
            (
                "pie_cjk",
                "pie showData\n    title 编程语言分布\n    \"Rust\" : 55\n    \"TypeScript\" : 30\n    \"日本語DSL\" : 15",
                &["编程语言分布", "Rust", "日本語DSL", "55.0%", "(55)"][..],
            ),
        ];

        for (name, src, expected_tokens) in samples {
            let out = crate::render_ascii(src, &AsciiRenderOptions::default())
                .unwrap_or_else(|e| panic!("{name} failed: {e}"));
            for tok in expected_tokens {
                assert!(out.contains(tok), "{name} missing '{tok}':\n{out}");
            }
        }
    }
}
