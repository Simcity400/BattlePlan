use crate::builder::band_ease;
use crate::record::{flag, kind, Record};
use crate::{Point, Rect, Transform};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Reach {
    pub pad: f32,
    pub at_least: f32,
    pub span_x: Option<(f32, f32)>,
    pub span_y: Option<(f32, f32)>,
}

fn length(px: f32) -> f32 {
    if px.is_finite() { px.max(0.0) } else { 0.0 }
}

fn span(a: f32, b: f32) -> Option<(f32, f32)> {
    (a.is_finite() && b.is_finite()).then(|| (a.min(b), a.max(b)))
}

impl Reach {
    pub const EXACT: Reach = Reach { pad: 0.0, at_least: 0.0, span_x: None, span_y: None };

    pub fn pad(self, px: f32) -> Self {
        Self { pad: length(px), ..self }
    }

    pub fn at_least(self, px: f32) -> Self {
        Self { at_least: length(px), ..self }
    }

    pub fn span_x(self, x0: f32, x1: f32) -> Self {
        Self { span_x: span(x0, x1), ..self }
    }

    pub fn span_y(self, y0: f32, y1: f32) -> Self {
        Self { span_y: span(y0, y1), ..self }
    }

    pub(crate) fn bits(self) -> [u32; 8] {
        let opt = |s: Option<(f32, f32)>| match s {
            Some((a, b)) => [1, a.to_bits(), b.to_bits()],
            None => [0, 0, 0],
        };
        let (x, y) = (opt(self.span_x), opt(self.span_y));
        [self.pad.to_bits(), self.at_least.to_bits(), x[0], x[1], x[2], y[0], y[1], y[2]]
    }
}

pub(crate) fn lerp(a: f32, b: f32, f: f32) -> f32 {
    if f == 1.0 && a.is_finite() { b } else { a + (b - a) * f }
}

fn posed(r: &Record, fraction: f32) -> [f32; 4] {
    if r.flags & flag::TWO_STATE != 0 { std::array::from_fn(|i| lerp(r.f[i], r.a[i], fraction)) } else { r.a }
}

fn grown(lo: f32, hi: f32, at_least: f32) -> (f32, f32) {
    let (lo, hi) = (lo.min(hi), lo.max(hi));
    let need = at_least - (hi - lo);
    if need > 0.0 { (lo - need * 0.5, hi + need * 0.5) } else { (lo, hi) }
}

fn extend_axis(lo: f32, hi: f32, at_least: f32, span: Option<(f32, f32)>, map: impl Fn(f32) -> f32) -> (f32, f32) {
    let (mut lo, mut hi) = grown(lo, hi, at_least);
    if let Some((a, b)) = span {
        let (sa, sb) = (map(a), map(b));
        lo = lo.min(sa.min(sb));
        hi = hi.max(sa.max(sb));
    }
    (lo, hi)
}

fn rounded_box(p: Point, b: Rect, radius: f32, corners: u8) -> f32 {
    if !(b.x0.is_finite() && b.y0.is_finite() && b.x1.is_finite() && b.y1.is_finite()) {
        return f32::NAN;
    }
    let ex = (b.x0 - p.x).max(p.x - b.x1);
    let ey = (b.y0 - p.y).max(p.y - b.y1);
    let hx = (b.x1 - b.x0) * 0.5;
    let hy = (b.y1 - b.y0) * 0.5;
    let r = radius.max(0.0).min(hx.min(hy)).max(0.0);
    let pick = |square: u8| if corners & square != 0 { 0.0 } else { r };
    let left = (b.x0 - p.x) > (p.x - b.x1);
    let top = (b.y0 - p.y) > (p.y - b.y1);
    let rad = match (left, top) {
        (true, true) => pick(flag::SQUARE_TOP_LEFT),
        (true, false) => pick(flag::SQUARE_BOTTOM_LEFT),
        (false, true) => pick(flag::SQUARE_TOP_RIGHT),
        (false, false) => pick(flag::SQUARE_BOTTOM_RIGHT),
    };
    if rad > 0.0 && ex > -rad && ey > -rad {
        (ex + rad).hypot(ey + rad) - rad
    } else if ex <= 0.0 && ey <= 0.0 {
        ex.max(ey)
    } else {
        ex.max(0.0).hypot(ey.max(0.0))
    }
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
        let (x0, x1) = extend_axis(b.x0, b.x1, reach.at_least, reach.span_x, |x| xf(x, 0.0).x);
        let (y0, y1) = extend_axis(b.y0, b.y1, reach.at_least, reach.span_y, |y| xf(0.0, y).y);
        let rad = if reach.span_x.is_some() || reach.span_y.is_some() { 0.0 } else { radius };
        x1 + reach.pad > x0 - reach.pad && y1 + reach.pad > y0 - reach.pad && rounded_box(p, Rect::new(x0, y0, x1, y1), rad, corners) <= reach.pad
    };
    let inside = match r.kind {
        kind::RECT => boxed(sorted(xf(a[0], a[1]), xf(a[2], a[3])), r.b[0], r.flags),
        kind::ART | kind::GLASS => boxed(sorted(xf(a[0], a[1]), xf(a[2], a[3])), r.b[0], 0),
        kind::HATCH => boxed(sorted(xf(a[0], a[1]), xf(a[2], a[3])), r.b[2], 0),
        kind::GLYPH => text.is_some_and(|b| {
            let o = glyph_origin(t, a);
            boxed(Rect::new(o.x + b.x0, o.y + b.y0, o.x + b.x1, o.y + b.y1), 0.0, 0)
        }),
        kind::CAPSULE => {
            if reach.span_x.is_some() || reach.span_y.is_some() {
                boxed(sorted(xf(a[0], a[1]), xf(a[2], a[3])).inset(-r.b[0]), 0.0, 0)
            } else {
                segment(p, xf(a[0], a[1]), xf(a[2], a[3])) - r.b[0].max(reach.at_least * 0.5) <= reach.pad
            }
        }
        kind::TRAPEZOID => {
            let (xa, xb) = (xf(a[0], 0.0).x, xf(a[1], 0.0).x);
            let (ta, tb, bottom) = (xf(0.0, a[2]).y, xf(0.0, a[3]).y, xf(0.0, r.b[0]).y);
            let (lo, hi) = extend_axis(xa, xb, reach.at_least, reach.span_x, |x| xf(x, 0.0).x);
            let u = if xb != xa { ((p.x - xa) / (xb - xa)).clamp(0.0, 1.0) } else { 0.0 };
            let (y0, y1) = extend_axis(lerp(ta, tb, u), bottom, reach.at_least, reach.span_y, |y| xf(0.0, y).y);
            p.x >= lo - reach.pad && p.x <= hi + reach.pad && p.y >= y0 - reach.pad && p.y <= y1 + reach.pad
        }
        kind::BAND => {
            let (xa, xb) = (xf(r.b[0], 0.0).x, xf(r.b[1], 0.0).x);
            let (lo, hi) = extend_axis(xa, xb, reach.at_least, reach.span_x, |x| xf(x, 0.0).x);
            let u = if xb != xa { (p.x - xa) / (xb - xa) } else { 0.0 };
            let e = band_ease(u, r.b[2]).0;
            let y = |v: f32| xf(0.0, v).y;
            let (y0, y1) = extend_axis(y(lerp(a[0], a[2], e)), y(lerp(a[1], a[3], e)), reach.at_least, reach.span_y, y);
            hi > lo && y1 > y0 && p.x >= lo - reach.pad && p.x <= hi + reach.pad && p.y >= y0 - reach.pad && p.y <= y1 + reach.pad
        }
        kind::SECTOR => {
            if !(a.iter().all(|v| v.is_finite()) && a[1] > a[0]) {
                return false;
            }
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
        kind::SECTOR => {
            if !(a.iter().all(|v| v.is_finite()) && a[1] > a[0]) {
                return None;
            }
            crate::scene::arc_extent(xf(r.b[0], r.b[1]), (a[0], a[1]), a[2].min(a[3]), a[2].max(a[3]))
        }
        _ => return None,
    };
    let finite = [b.x0, b.y0, b.x1, b.y1].iter().all(|v| v.is_finite());
    (finite && b.x1 >= b.x0 && b.y1 >= b.y0).then_some(b)
}

fn grow_reach(b: Rect, t: &Transform, reach: Reach) -> Rect {
    let (x0, x1) = extend_axis(b.x0, b.x1, reach.at_least, reach.span_x, |x| t.apply(Point::new(x, 0.0)).x);
    let (y0, y1) = extend_axis(b.y0, b.y1, reach.at_least, reach.span_y, |y| t.apply(Point::new(0.0, y)).y);
    Rect::new(x0 - reach.pad, y0 - reach.pad, x1 + reach.pad, y1 + reach.pad)
}

pub(crate) fn reach_extent(r: &Record, t: &Transform, fraction: f32, text: Option<Rect>, reach: Reach) -> Option<Rect> {
    let b = extent(r, t, fraction, text)?;
    let reach = if r.kind == kind::SECTOR { Reach { span_x: None, span_y: None, ..reach } } else { reach };
    Some(grow_reach(b, t, reach))
}

fn sector_bounds(c: Point, r0: f32, r1: f32, lo: f32, hi: f32, pad: f32) -> Option<Rect> {
    if !(hi > lo) {
        return None;
    }
    let r_hi = r1 + pad;
    if !(r_hi >= 0.0) {
        return None;
    }
    let r_lo = (r0 - pad).max(0.0);
    let b = if r_hi > r_lo {
        crate::scene::arc_extent(c, (r_lo, r_hi), lo, hi)
    } else {
        Rect::new(c.x - r_hi, c.y - r_hi, c.x + r_hi, c.y + r_hi)
    };
    Some(if pad > 0.0 { b.inset(-pad) } else { b })
}

fn bounds_at(r: &Record, t: &Transform, a: [f32; 4], text: Option<Rect>, reach: Reach) -> Option<Rect> {
    let xf = |x: f32, y: f32| t.apply(Point::new(x, y));
    let b = match r.kind {
        kind::RECT | kind::ART | kind::GLASS | kind::HATCH => grow_reach(sorted(xf(a[0], a[1]), xf(a[2], a[3])), t, reach),
        kind::GLYPH => {
            let b = text?;
            let o = glyph_origin(t, a);
            grow_reach(Rect::new(o.x + b.x0, o.y + b.y0, o.x + b.x1, o.y + b.y1), t, reach)
        }
        kind::CAPSULE => {
            if reach.span_x.is_some() || reach.span_y.is_some() {
                grow_reach(sorted(xf(a[0], a[1]), xf(a[2], a[3])).inset(-r.b[0]), t, reach)
            } else {
                let rad = r.b[0].max(reach.at_least * 0.5) + reach.pad;
                sorted(xf(a[0], a[1]), xf(a[2], a[3])).inset(-rad)
            }
        }
        kind::TRAPEZOID => {
            let (xa, xb) = (xf(a[0], 0.0).x, xf(a[1], 0.0).x);
            let (x0, x1) = extend_axis(xa, xb, reach.at_least, reach.span_x, |x| xf(x, 0.0).x);
            let (ta, tb, bottom) = (xf(0.0, a[2]).y, xf(0.0, a[3]).y, xf(0.0, r.b[0]).y);
            let (ya0, ya1) = extend_axis(ta, bottom, reach.at_least, reach.span_y, |y| xf(0.0, y).y);
            let (yb0, yb1) = extend_axis(tb, bottom, reach.at_least, reach.span_y, |y| xf(0.0, y).y);
            Rect::new(x0 - reach.pad, ya0.min(yb0) - reach.pad, x1 + reach.pad, ya1.max(yb1) + reach.pad)
        }
        kind::BAND => {
            let (xa, xb) = (xf(r.b[0], 0.0).x, xf(r.b[1], 0.0).x);
            let (x0, x1) = extend_axis(xa, xb, reach.at_least, reach.span_x, |x| xf(x, 0.0).x);
            let y = |v: f32| xf(0.0, v).y;
            let (ya0, ya1) = extend_axis(y(a[0]), y(a[1]), reach.at_least, reach.span_y, y);
            let (yb0, yb1) = extend_axis(y(a[2]), y(a[3]), reach.at_least, reach.span_y, y);
            Rect::new(x0 - reach.pad, ya0.min(yb0) - reach.pad, x1 + reach.pad, ya1.max(yb1) + reach.pad)
        }
        kind::SECTOR => {
            if !(a.iter().all(|v| v.is_finite()) && a[1] > a[0]) {
                return None;
            }
            let (r0, r1) = grown(a[0], a[1], reach.at_least);
            sector_bounds(xf(r.b[0], r.b[1]), r0, r1, a[2].min(a[3]), a[2].max(a[3]), reach.pad)?
        }
        _ => return None,
    };
    let finite = [b.x0, b.y0, b.x1, b.y1].iter().all(|v| v.is_finite());
    (finite && b.x1 >= b.x0 && b.y1 >= b.y0).then_some(b)
}

pub(crate) fn bounds(r: &Record, t: &Transform, fraction: Option<f32>, text: Option<Rect>, reach: Reach) -> Option<Rect> {
    if r.flags & flag::TWO_STATE == 0 {
        return bounds_at(r, t, r.a, text, reach);
    }
    if let Some(f) = fraction {
        return bounds_at(r, t, posed(r, f), text, reach);
    }
    if r.kind == kind::SECTOR {
        let valid = |v: [f32; 4]| v.iter().all(|x| x.is_finite()) && v[1] > v[0];
        if !(valid(r.f) && valid(r.a)) {
            return None;
        }
        let c = t.apply(Point::new(r.b[0], r.b[1]));
        let (r0a, r1a) = grown(r.f[0], r.f[1], reach.at_least);
        let (r0b, r1b) = grown(r.a[0], r.a[1], reach.at_least);
        let lo = r.f[2].min(r.f[3]).min(r.a[2]).min(r.a[3]);
        let hi = r.f[2].max(r.f[3]).max(r.a[2]).max(r.a[3]);
        let b = sector_bounds(c, r0a.min(r0b), r1a.max(r1b), lo, hi, reach.pad)?;
        let finite = [b.x0, b.y0, b.x1, b.y1].iter().all(|v| v.is_finite());
        return (finite && b.x1 >= b.x0 && b.y1 >= b.y0).then_some(b);
    }
    let a = bounds_at(r, t, r.f, text, reach)?;
    let b = bounds_at(r, t, r.a, text, reach)?;
    let u = a.union(&b);
    Some(if r.kind == kind::GLYPH { u.inset(-1.0) } else { u })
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
