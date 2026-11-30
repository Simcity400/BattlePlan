use scene_marks::{Area, Point, Rect, Tween};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ends {
    pub a: f32,
    pub b: f32,
    pub width: f32,
}

impl Ends {
    pub fn flat(&self) -> bool {
        self.width <= 0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    pub x0: f32,
    pub x1: f32,
    pub curvature: f32,
    pub segments: u32,
    pub splits: u32,
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn bezier((p0, p1, p2, p3): (f32, f32, f32, f32), t: f32) -> f32 {
    let (q0, q1, q2) = (lerp(p0, p1, t), lerp(p1, p2, t), lerp(p2, p3, t));
    lerp(lerp(q0, q1, t), lerp(q1, q2, t), t)
}

impl Curve {
    pub fn at(&self, t: f32) -> (f32, f32) {
        let c = self.curvature;
        let x = bezier((0.0, c, 1.0 - c, 1.0), t);
        let y = bezier((0.0, 0.0, 1.0, 1.0), t);
        (lerp(self.x0, self.x1, x), y)
    }

    fn steps(&self) -> impl Iterator<Item = (f32, f32)> + '_ {
        let n = self.segments.max(1);
        (0..n).map(move |i| (i as f32 / n as f32, (i + 1) as f32 / n as f32))
    }

    pub fn centre(&self, e: &Ends) -> Vec<Point> {
        let n = self.segments.max(1);
        (0..=n)
            .map(|i| {
                let (x, y) = self.at(i as f32 / n as f32);
                Point::new(x, lerp(e.a, e.b, y) + f32::midpoint(e.width, 0.0))
            })
            .collect()
    }

    pub fn hits(&self, e: &Ends) -> Vec<Rect> {
        if e.flat() {
            return Vec::new();
        }
        self.steps()
            .map(|(t0, t1)| {
                let (xa, _) = self.at(t0);
                let (xb, _) = self.at(t1);
                let (_, ym) = self.at(f32::midpoint(t0, t1));
                let top = lerp(e.a, e.b, ym);
                Rect::new(xa, top, xb, top + e.width)
            })
            .collect()
    }

    pub fn pieces(&self, now: &Ends, then: &Ends) -> Option<Vec<Tween<Area>>> {
        let mut out = Vec::new();
        for (t0, t1) in self.steps() {
            if !self.column(t0, t1, now, then, self.splits, &mut out) {
                return None;
            }
        }
        Some(out)
    }

    pub fn still(&self, now: &Ends) -> Vec<Tween<Area>> {
        self.pieces(now, now).unwrap_or_else(|| {
            let mut out = Vec::new();
            for (t0, t1) in self.steps() {
                self.force(t0, t1, now, &mut out);
            }
            out
        })
    }

    fn edge(&self, e: &Ends, t: f32) -> (f32, f32, f32) {
        let (x, y) = self.at(t);
        let top = lerp(e.a, e.b, y);
        (x, top, top + e.width)
    }

    fn column(&self, t0: f32, t1: f32, now: &Ends, then: &Ends, depth: u32, out: &mut Vec<Tween<Area>>) -> bool {
        let (xa, na0, nb0) = self.edge(now, t0);
        let (xb, na1, nb1) = self.edge(now, t1);
        let (_, ta0, tb0) = self.edge(then, t0);
        let (_, ta1, tb1) = self.edge(then, t1);
        let mut lo = f32::NEG_INFINITY;
        let mut hi = f32::INFINITY;
        for (e, tops, bottoms) in [(now, (na0, na1), (nb0, nb1)), (then, (ta0, ta1), (tb0, tb1))] {
            if !e.flat() {
                lo = lo.max(tops.0.max(tops.1));
                hi = hi.min(bottoms.0.min(bottoms.1));
            }
        }
        if now.flat() && then.flat() {
            return true;
        }
        if lo <= hi {
            let mid = f32::midpoint(lo, hi);
            let h = [mid.round(), lo.ceil(), hi.floor()].into_iter().find(|h| (lo..=hi).contains(h)).unwrap_or(mid);
            let side = |e: &Ends, a: f32, b: f32| if e.flat() { (h, h) } else { (a, b) };
            let (n_top, t_top) = (side(now, na0, na1), side(then, ta0, ta1));
            let (n_bot, t_bot) = (side(now, nb0, nb1), side(then, tb0, tb1));
            let area = |(top0, top1): (f32, f32)| Area { x0: xa, x1: xb, top0, top1, bottom: h };
            out.push(Tween::new(area(n_top), area(t_top)));
            out.push(Tween::new(area(n_bot), area(t_bot)));
            return true;
        }
        if depth == 0 {
            return false;
        }
        let tm = f32::midpoint(t0, t1);
        self.column(t0, tm, now, then, depth - 1, out) && self.column(tm, t1, now, then, depth - 1, out)
    }

    fn force(&self, t0: f32, t1: f32, now: &Ends, out: &mut Vec<Tween<Area>>) {
        let held = out.len();
        if self.column(t0, t1, now, now, self.splits, out) {
            return;
        }
        out.truncate(held);
        let (xa, a0, b0) = self.edge(now, t0);
        let (xb, a1, b1) = self.edge(now, t1);
        let h = f32::midpoint(f32::midpoint(a0, a1), f32::midpoint(b0, b1));
        out.push(Tween::from(Area { x0: xa, x1: xb, top0: a0, top1: a1, bottom: h }));
        out.push(Tween::from(Area { x0: xa, x1: xb, top0: b0, top1: b1, bottom: h }));
    }
}
