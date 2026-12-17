//! Shared 2D bounding-box accumulation, normalization, and hierarchical group helpers.

use crate::layout::sugiyama::LaidOutGroup;
use crate::types::{Point, PositionedGroup};

/// Axis-aligned 2D bounding box accumulator for final symmetric padding normalization.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Bounds2D {
    pub(crate) min_x: f64,
    pub(crate) min_y: f64,
    pub(crate) max_x: f64,
    pub(crate) max_y: f64,
}

impl Bounds2D {
    pub(crate) fn new() -> Self {
        Self {
            min_x: f64::INFINITY,
            min_y: f64::INFINITY,
            max_x: f64::NEG_INFINITY,
            max_y: f64::NEG_INFINITY,
        }
    }

    pub(crate) fn include_point(&mut self, x: f64, y: f64) {
        self.min_x = self.min_x.min(x);
        self.min_y = self.min_y.min(y);
        self.max_x = self.max_x.max(x);
        self.max_y = self.max_y.max(y);
    }

    pub(crate) fn include_x_span(&mut self, lo: f64, hi: f64) {
        self.min_x = self.min_x.min(lo);
        self.max_x = self.max_x.max(hi);
    }

    pub(crate) fn include_rect(&mut self, x: f64, y: f64, width: f64, height: f64) {
        self.min_x = self.min_x.min(x);
        self.min_y = self.min_y.min(y);
        self.max_x = self.max_x.max(x + width);
        self.max_y = self.max_y.max(y + height);
    }

    pub(crate) fn include_polyline(&mut self, points: &[Point], pad: f64) {
        for p in points {
            self.min_x = self.min_x.min(p.x - pad);
            self.min_y = self.min_y.min(p.y - pad);
            self.max_x = self.max_x.max(p.x + pad);
            self.max_y = self.max_y.max(p.y + pad);
        }
    }

    pub(crate) fn include_positioned_groups(&mut self, groups: &[PositionedGroup]) {
        for g in groups {
            self.include_rect(g.x, g.y, g.width, g.height);
            self.include_positioned_groups(&g.children);
        }
    }

    /// Compute `(dx, dy, width, height)` translating `min` to `(padding, padding)` with
    /// symmetric outer padding, or `None` when no finite coordinates were recorded.
    pub(crate) fn offset_and_size(&self, padding: f64) -> Option<(f64, f64, f64, f64)> {
        if !self.min_x.is_finite() || !self.min_y.is_finite() {
            return None;
        }
        let dx = padding - self.min_x;
        let dy = padding - self.min_y;
        let width = ((self.max_x - self.min_x) + padding * 2.0).max(padding * 2.0);
        let height = ((self.max_y - self.min_y) + padding * 2.0).max(padding * 2.0);
        Some((dx, dy, width, height))
    }
}

/// Convert a recursive Sugiyama `LaidOutGroup` tree into positioned output groups.
pub(crate) fn convert_laid_out_group(g: &LaidOutGroup) -> PositionedGroup {
    PositionedGroup {
        id: g.id.clone(),
        label: g.label.clone(),
        x: g.x,
        y: g.y,
        width: g.width,
        height: g.height,
        children: g.children.iter().map(convert_laid_out_group).collect(),
    }
}

/// Translate a recursive slice of positioned groups in-place by `(dx, dy)`.
pub(crate) fn translate_positioned_groups(groups: &mut [PositionedGroup], dx: f64, dy: f64) {
    for g in groups {
        g.x += dx;
        g.y += dy;
        translate_positioned_groups(&mut g.children, dx, dy);
    }
}
