use crate::builder::band_ease;
use crate::record::{flag, kind, Record};
use crate::{Point, Rect, Transform};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Reach {
    pub pad: f32,
    pub at_least: f32,
}

fn length(px: f32) -> f32 {
    if px.is_finite() { px.max(0.0) } else { 0.0 }
}

impl Reach {
    pub const EXACT: Reach = Reach { pad: 0.0, at_least: 0.0 };

    pub fn pad(self, px: f32) -> Self {
        Self { pad: length(px), ..self }
    }

    pub fn at_least(self, px: f32) -> Self {
        Self { at_least: length(px), ..self }
    }

    pub(crate) fn bits(self) -> [u32; 2] {
        [self.pad.to_bits(), self.at_least.to_bits()]
    }
}

pub(crate) fn lerp(a: f32, b: f32, f: f32) -> f32 {
    a + (b - a) * f
}

fn posed(r: &Record, fraction: f32) -> [f32; 4] {
    if r.flags & flag::TWO_STATE != 0 { std::array::from_fn(|i| lerp(r.f[i], r.a[i], fraction)) } else { r.a }
}

fn grown(lo: f32, hi: f32, at_least: f32) -> (f32, f32) {
    let (lo, hi) = (lo.min(hi), lo.max(hi));
    let need = at_least - (hi - lo);
    if need > 0.0 { (lo - need * 0.5, hi + need * 0.5) } else { (lo, hi) }
}

fn rounded_box(p: Point, b: Rect, radius: f32, corners: u8) -> f32 {
    let (cx, cy) = ((b.x0 + b.x1) * 0.5, (b.y0 + b.y1) * 0.5);
    let (hx, hy) = ((b.x1 - b.x0) * 0.5, (b.y1 - b.y0) * 0.5);
    let r = radius.max(0.0).min(hx.min(hy)).max(0.0);
    let pick = |square: u8| if corners & square != 0 { 0.0 } else { r };
    let (dx, dy) = (p.x - cx, p.y - cy);
    let rad = match (dx < 0.0, dy < 0.0) {
        (true, true) => pick(flag::SQUARE_TOP_LEFT),
        (true, false) => pick(flag::SQUARE_BOTTOM_LEFT),
        (false, true) => pick(flag::SQUARE_TOP_RIGHT),
        (false, false) => pick(flag::SQUARE_BOTTOM_RIGHT),
    };
    let (qx, qy) = (dx.abs() - hx + rad, dy.abs() - hy + rad);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad
}

fn segment(p: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len = dx * dx + dy * dy;
    let t = if len > 0.0 { (((p.x - a.x) * dx + (p.y - a.y) * dy) / len).clamp(0.0, 1.0) } else { 0.0 };
    (p.x - a.x - t * dx).hypot(p.y - a.y - t * dy)
}

fn sorted(a: Point, b: Point) -> Rect {
    Rect::new(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y))
}

fn glyph_origin(t: &Transform, a: [f32; 4]) -> Point {
    let o = t.apply(Point::new(a[0], a[1]));
    Point::new(o.x.round(), o.y.round())
}

pub(crate) fn holds(r: &Record, t: &Transform, fraction: f32, text: Option<Rect>, reach: Reach, p: Point) -> bool {
    let a = posed(r, fraction);
    let xf = |x: f32, y: f32| t.apply(Point::new(x, y));
    let boxed = |b: Rect, radius: f32, corners: u8| {
        let (x0, x1) = grown(b.x0, b.x1, reach.at_least);
        let (y0, y1) = grown(b.y0, b.y1, reach.at_least);
        rounded_box(p, Rect::new(x0, y0, x1, y1), radius, corners) <= reach.pad
    };
    let inside = match r.kind {
        kind::RECT => boxed(sorted(xf(a[0], a[1]), xf(a[2], a[3])), r.b[0], r.flags),
        kind::ART | kind::GLASS => boxed(sorted(xf(a[0], a[1]), xf(a[2], a[3])), r.b[0], 0),
        kind::HATCH => boxed(sorted(xf(a[0], a[1]), xf(a[2], a[3])), r.b[2], 0),
        kind::GLYPH => text.is_some_and(|b| {
            let o = glyph_origin(t, a);
            boxed(Rect::new(o.x + b.x0, o.y + b.y0, o.x + b.x1, o.y + b.y1), 0.0, 0)
        }),
        kind::CAPSULE => segment(p, xf(a[0], a[1]), xf(a[2], a[3])) - r.b[0].max(reach.at_least * 0.5) <= reach.pad,
        kind::TRAPEZOID => {
            let (xa, xb) = (xf(a[0], 0.0).x, xf(a[1], 0.0).x);
            let (ta, tb, bottom) = (xf(0.0, a[2]).y, xf(0.0, a[3]).y, xf(0.0, r.b[0]).y);
            let (lo, hi) = grown(xa, xb, reach.at_least);
            let u = if xb != xa { ((p.x - xa) / (xb - xa)).clamp(0.0, 1.0) } else { 0.0 };
            let (y0, y1) = grown(lerp(ta, tb, u), bottom, reach.at_least);
            p.x >= lo - reach.pad && p.x <= hi + reach.pad && p.y >= y0 - reach.pad && p.y <= y1 + reach.pad
        }
        kind::BAND => {
            let (xa, xb) = (xf(r.b[0], 0.0).x, xf(r.b[1], 0.0).x);
            let (lo, hi) = grown(xa, xb, reach.at_least);
            let u = if xb != xa { (p.x - xa) / (xb - xa) } else { 0.0 };
            let e = band_ease(u, r.b[2]).0;
            let y = |v: f32| xf(0.0, v).y;
            let (y0, y1) = grown(y(lerp(a[0], a[2], e)), y(lerp(a[1], a[3], e)), reach.at_least);
            p.x >= lo - reach.pad && p.x <= hi + reach.pad && p.y >= y0 - reach.pad && p.y <= y1 + reach.pad
        }
        kind::SECTOR => {
            let c = xf(r.b[0], r.b[1]);
            let (r0, r1) = grown(a[0], a[1], reach.at_least);
            let half = (a[3] - a[2]).abs() * 0.5;
            if !(half > 0.0) {
                return false;
            }
            let (dx, dy) = (p.x - c.x, p.y - c.y);
            let radius = dx.hypot(dy);
            let tau = std::f32::consts::TAU;
            let da = dy.atan2(dx) - (a[2] + a[3]) * 0.5;
            let da = da - tau * (da / tau).round();
            let d = (r0 - radius).max(radius - r1).max((da.abs() - half) * radius + r.b[2] * 0.5);
            d <= reach.pad
        }
        _ => false,
    };
    inside && p.x.is_finite() && p.y.is_finite()
}

pub(crate) fn extent(r: &Record, t: &Transform, fraction: f32, text: Option<Rect>) -> Option<Rect> {
    let a = posed(r, fraction);
    let xf = |x: f32, y: f32| t.apply(Point::new(x, y));
    let b = match r.kind {
        kind::RECT | kind::ART | kind::GLASS | kind::HATCH => sorted(xf(a[0], a[1]), xf(a[2], a[3])),
        kind::GLYPH => {
            let b = text?;
            let o = glyph_origin(t, a);
            Rect::new(o.x + b.x0, o.y + b.y0, o.x + b.x1, o.y + b.y1)
        }
        kind::CAPSULE => sorted(xf(a[0], a[1]), xf(a[2], a[3])).inset(-r.b[0]),
        kind::TRAPEZOID => {
            let (xa, xb) = (xf(a[0], 0.0).x, xf(a[1], 0.0).x);
            let ys = [xf(0.0, a[2]).y, xf(0.0, a[3]).y, xf(0.0, r.b[0]).y];
            Rect::new(xa.min(xb), ys.iter().copied().fold(f32::INFINITY, f32::min), xa.max(xb), ys.iter().copied().fold(f32::NEG_INFINITY, f32::max))
        }
        kind::BAND => {
            let (xa, xb) = (xf(r.b[0], 0.0).x, xf(r.b[1], 0.0).x);
            let ys = a.map(|v| xf(0.0, v).y);
            Rect::new(xa.min(xb), ys.iter().copied().fold(f32::INFINITY, f32::min), xa.max(xb), ys.iter().copied().fold(f32::NEG_INFINITY, f32::max))
        }
        kind::SECTOR => crate::scene::arc_extent(xf(r.b[0], r.b[1]), (a[0], a[1]), a[2].min(a[3]), a[2].max(a[3])),
        _ => return None,
    };
    let finite = [b.x0, b.y0, b.x1, b.y1].iter().all(|v| v.is_finite());
    (finite && b.x1 >= b.x0 && b.y1 >= b.y0).then_some(b)
}

pub(crate) fn samples(r: &Record, t: &Transform, fraction: f32, text: Option<Rect>) -> Vec<Point> {
    const AT: [(f32, f32); 5] = [(0.5, 0.5), (0.125, 0.5), (0.875, 0.5), (0.5, 0.125), (0.5, 0.875)];
    let a = posed(r, fraction);
    let xf = |x: f32, y: f32| t.apply(Point::new(x, y));
    let within = |b: Rect| AT.iter().map(|&(u, v)| Point::new(lerp(b.x0, b.x1, u), lerp(b.y0, b.y1, v))).collect::<Vec<_>>();
    match r.kind {
        kind::RECT | kind::ART | kind::GLASS | kind::HATCH | kind::GLYPH => extent(r, t, fraction, text).map_or_else(Vec::new, within),
        kind::CAPSULE => {
            let (p0, p1) = (xf(a[0], a[1]), xf(a[2], a[3]));
            let (dx, dy) = (p1.x - p0.x, p1.y - p0.y);
            let len = dx.hypot(dy);
            let (nx, ny) = if len > 0.0 { (-dy / len, dx / len) } else { (0.0, 1.0) };
            let w = r.b[0];
            AT.iter().map(|&(u, v)| Point::new(lerp(p0.x, p1.x, u) + nx * w * (2.0 * v - 1.0), lerp(p0.y, p1.y, u) + ny * w * (2.0 * v - 1.0))).collect()
        }
        kind::TRAPEZOID => AT
            .iter()
            .map(|&(u, v)| {
                let top = lerp(a[2], a[3], u);
                xf(lerp(a[0], a[1], u), lerp(top, r.b[0], v))
            })
            .collect(),
        kind::BAND => AT
            .iter()
            .map(|&(u, v)| {
                let e = band_ease(u, r.b[2]).0;
                xf(lerp(r.b[0], r.b[1], u), lerp(lerp(a[0], a[2], e), lerp(a[1], a[3], e), v))
            })
            .collect(),
        kind::SECTOR => {
            let c = xf(r.b[0], r.b[1]);
            let (lo, hi) = (a[2].min(a[3]), a[2].max(a[3]));
            AT.iter().map(|&(u, v)| {
                let (angle, radius) = (lerp(lo, hi, u), lerp(a[0], a[1], v));
                Point::new(c.x + radius * angle.cos(), c.y + radius * angle.sin())
            }).collect()
        }
        _ => Vec::new(),
    }
}
