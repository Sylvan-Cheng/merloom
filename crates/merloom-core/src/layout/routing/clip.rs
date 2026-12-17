//! Exact 14-shape boundary clipping and shared shape geometry helpers.

use crate::types::{NodeShape, Point};

use super::RoutedNodeBox;

/// Vertical cap radius (`ry`) for `NodeShape::Cylinder`.
pub(crate) fn cylinder_ry(h: f64) -> f64 {
    (h * 0.15).clamp(5.0, 9.0).min(h * 0.35)
}

/// Left notch indent for `NodeShape::Asymmetric`.
pub(crate) fn asymmetric_indent(w: f64) -> f64 {
    12.0_f64.min(w * 0.25)
}

/// Horizontal top/bottom bevel inset for `NodeShape::Trapezoid` and `NodeShape::TrapezoidAlt`.
pub(crate) fn trapezoid_inset(w: f64) -> f64 {
    (w * 0.14).min(18.0)
}

/// Horizontal corner inset for `NodeShape::Hexagon`.
pub(crate) fn hexagon_inset(w: f64, h: f64) -> f64 {
    (h * 0.25).min(w * 0.25)
}

/// Polygon vertices for the 5 polygon `NodeShape`s (`Diamond`, `Hexagon`, `Asymmetric`,
/// `Trapezoid`, `TrapezoidAlt`), matching SVG flowchart node geometry exactly.
pub(crate) fn shape_polygon_vertices(
    shape: NodeShape,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) -> Option<Vec<Point>> {
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    match shape {
        NodeShape::Diamond => Some(vec![
            Point::new(cx, y),
            Point::new(x + w, cy),
            Point::new(cx, y + h),
            Point::new(x, cy),
        ]),
        NodeShape::Hexagon => {
            let inset = hexagon_inset(w, h);
            Some(vec![
                Point::new(x + inset, y),
                Point::new(x + w - inset, y),
                Point::new(x + w, cy),
                Point::new(x + w - inset, y + h),
                Point::new(x + inset, y + h),
                Point::new(x, cy),
            ])
        }
        NodeShape::Asymmetric => {
            let indent = asymmetric_indent(w);
            Some(vec![
                Point::new(x, y),
                Point::new(x + w, y),
                Point::new(x + w, y + h),
                Point::new(x, y + h),
                Point::new(x + indent, cy),
            ])
        }
        NodeShape::Trapezoid => {
            let inset = trapezoid_inset(w);
            Some(vec![
                Point::new(x + inset, y),
                Point::new(x + w - inset, y),
                Point::new(x + w, y + h),
                Point::new(x, y + h),
            ])
        }
        NodeShape::TrapezoidAlt => {
            let inset = trapezoid_inset(w);
            Some(vec![
                Point::new(x, y),
                Point::new(x + w, y),
                Point::new(x + w - inset, y + h),
                Point::new(x + inset, y + h),
            ])
        }
        _ => None,
    }
}

/// Clip an edge endpoint onto the exact geometric boundary of any of the 14 `NodeShape`s,
/// preserving orthogonality along the incoming/outgoing segment ray `adjacent -> endpoint`.
pub fn clip_point_to_shape(endpoint: Point, adjacent: Point, node: &RoutedNodeBox) -> Point {
    let dx = endpoint.x - adjacent.x;
    let dy = endpoint.y - adjacent.y;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1e-6 {
        return endpoint;
    }
    let dir = Point::new(dx / len, dy / len);

    let cx = node.cx();
    let cy = node.cy();
    let center = Point::new(cx, cy);
    let x = node.x;
    let y = node.y;
    let w = node.width;
    let h = node.height;

    match node.shape {
        NodeShape::Rectangle | NodeShape::Subroutine => {
            intersect_ray_with_rect(adjacent, dir, x, y, w, h).unwrap_or(endpoint)
        }
        NodeShape::Rounded => {
            let r = 10.0_f64.min(w * 0.5).min(h * 0.5);
            intersect_ray_with_rounded_rect(adjacent, dir, x, y, w, h, r).unwrap_or(endpoint)
        }
        NodeShape::Stadium => {
            let r = (h * 0.5).min(w * 0.5);
            intersect_ray_with_rounded_rect(adjacent, dir, x, y, w, h, r).unwrap_or(endpoint)
        }
        NodeShape::Circle
        | NodeShape::Doublecircle
        | NodeShape::StateStart
        | NodeShape::StateEnd => {
            let r = w.min(h) * 0.5;
            intersect_ray_with_circle(adjacent, dir, cx, cy, r)
                .or_else(|| {
                    let fallback_dir = unit_dir(adjacent, center);
                    intersect_ray_with_circle(adjacent, fallback_dir, cx, cy, r)
                })
                .unwrap_or(endpoint)
        }
        NodeShape::Diamond
        | NodeShape::Hexagon
        | NodeShape::Asymmetric
        | NodeShape::Trapezoid
        | NodeShape::TrapezoidAlt => {
            let verts = shape_polygon_vertices(node.shape, x, y, w, h).unwrap_or_default();
            clip_polygon_with_fallback(adjacent, dir, center, &verts, endpoint)
        }
        NodeShape::Cylinder => {
            let ry = cylinder_ry(h);
            intersect_ray_with_cylinder(adjacent, dir, x, y, w, h, ry)
                .or_else(|| {
                    let fallback_dir = unit_dir(adjacent, center);
                    intersect_ray_with_cylinder(adjacent, fallback_dir, x, y, w, h, ry)
                })
                .unwrap_or(endpoint)
        }
    }
}

fn clip_polygon_with_fallback(
    adjacent: Point,
    dir: Point,
    center: Point,
    verts: &[Point],
    endpoint: Point,
) -> Point {
    intersect_ray_with_polygon(adjacent, dir, verts)
        .or_else(|| {
            let fallback_dir = unit_dir(adjacent, center);
            intersect_ray_with_polygon(adjacent, fallback_dir, verts)
        })
        .unwrap_or(endpoint)
}

fn unit_dir(from: Point, to: Point) -> Point {
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let len = (dx * dx + dy * dy).sqrt().max(1e-9);
    Point::new(dx / len, dy / len)
}

fn intersect_ray_with_segment(origin: Point, dir: Point, a: Point, b: Point) -> Option<f64> {
    let sx = b.x - a.x;
    let sy = b.y - a.y;
    let denom = dir.x * sy - dir.y * sx;
    if denom.abs() < 1e-9 {
        return None;
    }
    let rx = a.x - origin.x;
    let ry = a.y - origin.y;
    let t = (rx * sy - ry * sx) / denom;
    let u = (rx * dir.y - ry * dir.x) / denom;
    if t >= -1e-6 && (-1e-6..=1.0 + 1e-6).contains(&u) {
        Some(t.max(0.0))
    } else {
        None
    }
}

fn intersect_ray_with_polygon(origin: Point, dir: Point, verts: &[Point]) -> Option<Point> {
    let mut best_t = f64::INFINITY;
    for i in 0..verts.len() {
        let a = verts[i];
        let b = verts[(i + 1) % verts.len()];
        if let Some(t) = intersect_ray_with_segment(origin, dir, a, b)
            && t < best_t
        {
            best_t = t;
        }
    }
    if best_t.is_finite() {
        Some(Point::new(
            origin.x + dir.x * best_t,
            origin.y + dir.y * best_t,
        ))
    } else {
        None
    }
}

fn intersect_ray_with_rect(
    origin: Point,
    dir: Point,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) -> Option<Point> {
    let verts = [
        Point::new(x, y),
        Point::new(x + w, y),
        Point::new(x + w, y + h),
        Point::new(x, y + h),
    ];
    intersect_ray_with_polygon(origin, dir, &verts)
}

fn intersect_ray_with_circle_roots(
    origin: Point,
    dir: Point,
    cx: f64,
    cy: f64,
    r: f64,
) -> Option<[f64; 2]> {
    let fx = origin.x - cx;
    let fy = origin.y - cy;
    let a = dir.x * dir.x + dir.y * dir.y;
    let b = 2.0 * (fx * dir.x + fy * dir.y);
    let c = fx * fx + fy * fy - r * r;
    let disc = b * b - 4.0 * a * c;
    if disc < 0.0 || a < 1e-12 {
        return None;
    }
    let sqrt_d = disc.sqrt();
    Some([(-b - sqrt_d) / (2.0 * a), (-b + sqrt_d) / (2.0 * a)])
}

fn intersect_ray_with_circle_t(origin: Point, dir: Point, cx: f64, cy: f64, r: f64) -> Option<f64> {
    let [t1, t2] = intersect_ray_with_circle_roots(origin, dir, cx, cy, r)?;
    if t1 >= -1e-6 {
        Some(t1.max(0.0))
    } else if t2 >= -1e-6 {
        Some(t2.max(0.0))
    } else {
        None
    }
}

fn intersect_ray_with_circle(origin: Point, dir: Point, cx: f64, cy: f64, r: f64) -> Option<Point> {
    intersect_ray_with_circle_t(origin, dir, cx, cy, r)
        .map(|t| Point::new(origin.x + dir.x * t, origin.y + dir.y * t))
}

fn intersect_ray_with_ellipse_t(
    origin: Point,
    dir: Point,
    cx: f64,
    cy: f64,
    rx: f64,
    ry: f64,
    y_filter: impl Fn(f64) -> bool,
) -> Option<f64> {
    if rx <= 1e-6 || ry <= 1e-6 {
        return None;
    }
    let ox = (origin.x - cx) / rx;
    let oy = (origin.y - cy) / ry;
    let dx = dir.x / rx;
    let dy = dir.y / ry;
    let a = dx * dx + dy * dy;
    let b = 2.0 * (ox * dx + oy * dy);
    let c = ox * ox + oy * oy - 1.0;
    let disc = b * b - 4.0 * a * c;
    if disc < 0.0 || a < 1e-12 {
        return None;
    }
    let sqrt_d = disc.sqrt();
    let mut best = f64::INFINITY;
    for t in [(-b - sqrt_d) / (2.0 * a), (-b + sqrt_d) / (2.0 * a)] {
        if t >= -1e-6 {
            let hit_y = origin.y + dir.y * t.max(0.0);
            if y_filter(hit_y) && t.max(0.0) < best {
                best = t.max(0.0);
            }
        }
    }
    if best.is_finite() { Some(best) } else { None }
}

fn intersect_ray_with_rounded_rect(
    origin: Point,
    dir: Point,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    r: f64,
) -> Option<Point> {
    if r <= 0.1 {
        return intersect_ray_with_rect(origin, dir, x, y, w, h);
    }
    let mut best_t = f64::INFINITY;

    // 4 straight edge segments
    let segs = [
        (Point::new(x + r, y), Point::new(x + w - r, y)),
        (Point::new(x + w, y + r), Point::new(x + w, y + h - r)),
        (Point::new(x + w - r, y + h), Point::new(x + r, y + h)),
        (Point::new(x, y + h - r), Point::new(x, y + r)),
    ];
    for (a, b) in segs {
        if let Some(t) = intersect_ray_with_segment(origin, dir, a, b) {
            best_t = best_t.min(t);
        }
    }

    // 4 quarter-circle corner arcs
    let corners = [
        (x + r, y + r, -1.0, -1.0),
        (x + w - r, y + r, 1.0, -1.0),
        (x + w - r, y + h - r, 1.0, 1.0),
        (x + r, y + h - r, -1.0, 1.0),
    ];
    for (ccx, ccy, sx, sy) in corners {
        let Some(roots) = intersect_ray_with_circle_roots(origin, dir, ccx, ccy, r) else {
            continue;
        };
        for t in roots {
            if t >= -1e-6 {
                let tc = t.max(0.0);
                let hx = origin.x + dir.x * tc;
                let hy = origin.y + dir.y * tc;
                if (hx - ccx) * sx >= -1e-4 && (hy - ccy) * sy >= -1e-4 {
                    best_t = best_t.min(tc);
                }
            }
        }
    }

    if best_t.is_finite() {
        Some(Point::new(
            origin.x + dir.x * best_t,
            origin.y + dir.y * best_t,
        ))
    } else {
        None
    }
}

fn intersect_ray_with_cylinder(
    origin: Point,
    dir: Point,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    ry: f64,
) -> Option<Point> {
    let cx = x + w * 0.5;
    let rx = w * 0.5;
    let top_cy = y + ry;
    let bot_cy = y + h - ry;
    let mut best_t = f64::INFINITY;

    // Left and right vertical body walls
    if let Some(t) =
        intersect_ray_with_segment(origin, dir, Point::new(x, top_cy), Point::new(x, bot_cy))
    {
        best_t = best_t.min(t);
    }
    if let Some(t) = intersect_ray_with_segment(
        origin,
        dir,
        Point::new(x + w, top_cy),
        Point::new(x + w, bot_cy),
    ) {
        best_t = best_t.min(t);
    }
    // Top cap upper half-ellipse
    if let Some(t) =
        intersect_ray_with_ellipse_t(origin, dir, cx, top_cy, rx, ry, |hy| hy <= top_cy + 1e-4)
    {
        best_t = best_t.min(t);
    }
    // Bottom cap lower half-ellipse
    if let Some(t) =
        intersect_ray_with_ellipse_t(origin, dir, cx, bot_cy, rx, ry, |hy| hy >= bot_cy - 1e-4)
    {
        best_t = best_t.min(t);
    }

    if best_t.is_finite() {
        Some(Point::new(
            origin.x + dir.x * best_t,
            origin.y + dir.y * best_t,
        ))
    } else {
        None
    }
}
