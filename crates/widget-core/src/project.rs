use scene_marks::{Key, Point, Rect, Transform, Tween};

use crate::out::AxisKey;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Domain {
    pub key: AxisKey,
    pub target: (f32, f32),
    pub data: Tween<(f32, f32)>,
}

impl Domain {
    pub fn data_at(&self, fraction: f32) -> (f32, f32) {
        let (a, b) = (self.data.from, self.data.to);
        (a.0 + (b.0 - a.0) * fraction, a.1 + (b.1 - a.1) * fraction)
    }

    pub fn shown_at_rest(&self) -> (f32, f32) {
        let (lo, hi) = (self.data.from.0.min(self.data.to.0), self.data.from.1.max(self.data.to.1));
        (self.target.0.min(lo), self.target.1.max(hi))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub px: (f32, f32),
    pub data: Tween<(f32, f32)>,
    pub origin: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fade {
    pub at: Point,
    pub band: Rect,
    pub px: f32,
    pub top: bool,
    pub sides: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projection {
    pub key: Key,
    pub x: Option<Window>,
    pub y: Option<(AxisKey, (f32, f32))>,
    pub point: Option<Tween<Point>>,
    pub fade: Option<Fade>,
    pub opacity: f32,
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl Projection {
    pub fn scales(&self, fraction: f32, domain: Option<(f32, f32)>) -> (f32, f32, f32, f32) {
        let (sx, tx) = match self.x {
            Some(w) => {
                let d0 = lerp(w.data.from.0 - w.origin, w.data.to.0 - w.origin, fraction);
                let d1 = lerp(w.data.from.1 - w.origin, w.data.to.1 - w.origin, fraction);
                let sx = if d1 > d0 { (w.px.1 - w.px.0) / (d1 - d0) } else { 0.0 };
                (sx, w.px.0 - d0 * sx)
            }
            None => (1.0, 0.0),
        };
        let (sy, ty) = match (self.y, domain) {
            (Some((_, (bottom, top))), Some((lo, hi))) if hi > lo => {
                let sy = (top - bottom) / (hi - lo);
                (sy, bottom - lo * sy)
            }
            (Some(_), _) => (0.0, 0.0),
            (None, _) => (1.0, 0.0),
        };
        (sx, tx, sy, ty)
    }

    pub fn transform(&self, fraction: f32, domain: Option<(f32, f32)>) -> Transform {
        let (sx, tx, sy, ty) = self.scales(fraction, domain);
        let origin = self.x.map_or(0.0, |w| w.origin);
        let fade = self.fade.map_or(1.0, |f| {
            let p = Point::new((f.at.x - origin) * sx + tx, f.at.y * sy + ty);
            let ramp = |d: f32| if f.px > 0.0 { (d / f.px + 1.0).clamp(0.0, 1.0) } else if d >= 0.0 { 1.0 } else { 0.0 };
            let mut o = 1.0f32;
            if f.top && self.y.is_some() {
                o = o.min(ramp(p.y - f.band.y0)).min(ramp(f.band.y1 - p.y));
            }
            if f.sides && self.x.is_some() {
                o = o.min(ramp(p.x - f.band.x0)).min(ramp(f.band.x1 - p.x));
            }
            o
        });
        let opacity = self.opacity * fade;
        match self.point {
            Some(pt) => {
                let q = Point::new(lerp(pt.from.x - origin, pt.to.x - origin, fraction) + origin, lerp(pt.from.y, pt.to.y, fraction));
                let x = if self.x.is_some() { lerp(pt.from.x - origin, pt.to.x - origin, fraction) * sx + tx } else { q.x };
                let y = if self.y.is_some() { q.y * sy + ty } else { q.y };
                Transform { translate: Point::new(x, y), scale: Point::new(1.0, 1.0), opacity }
            }
            None => Transform { translate: Point::new(tx, ty), scale: Point::new(sx, sy), opacity },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leader {
    pub key: Key,
    pub x: f32,
    pub min: f32,
}

impl Leader {
    pub fn transform(&self, wanted: f32, placed: f32, opacity: f32) -> Transform {
        let rise = placed - wanted;
        let shown = if rise.abs() >= self.min { opacity } else { 0.0 };
        Transform { translate: Point::new(self.x, wanted), scale: Point::new(1.0, rise), opacity: shown }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StackItem {
    pub key: Key,
    pub x: f32,
    pub anchor: Tween<f32>,
    pub height: f32,
    pub leader: Option<Leader>,
    pub tie: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    pub axis: AxisKey,
    pub px: (f32, f32),
    pub lane: (f32, f32),
    pub gap: f32,
    pub opacity: f32,
    pub glide: bool,
    pub items: Vec<StackItem>,
}

impl Stack {
    pub fn wanted(&self, fraction: f32, domain: (f32, f32)) -> Vec<f32> {
        let (lo, hi) = domain;
        let sy = if hi > lo { (self.px.1 - self.px.0) / (hi - lo) } else { 0.0 };
        self.items.iter().map(|i| self.px.0 + (i.anchor.at(fraction) - lo) * sy).collect()
    }

    pub fn place(&self, fraction: f32, domain: (f32, f32)) -> Vec<f32> {
        self.placed(&self.wanted(fraction, domain))
    }

    pub fn placed(&self, wanted: &[f32]) -> Vec<f32> {
        self.placed_after(wanted, &[])
    }

    pub fn placed_after(&self, wanted: &[f32], before: &[Option<f32>]) -> Vec<f32> {
        let heights: Vec<f32> = self.items.iter().map(|i| i.height).collect();
        let mut order = order_of(wanted);
        let mut start = 0;
        while start < order.len() {
            let tie = self.items[order[start]].tie;
            let end = start + 1 + order[start + 1..].iter().take_while(|&&i| tie.is_some() && self.items[i].tie == tie).count();
            let was = |i: usize| before.get(i).copied().flatten().unwrap_or(wanted[i]);
            order[start..end].sort_by(|&a, &b| was(a).total_cmp(&was(b)));
            start = end;
        }
        let mut at = wanted.to_vec();
        separate(&mut at, &order, &heights, self.lane, self.gap);
        at
    }

    pub fn kept_apart(&self, at: &mut [f32], placed: &[f32]) {
        let heights: Vec<f32> = self.items.iter().map(|i| i.height).collect();
        separate(at, &order_of(placed), &heights, self.lane, self.gap);
    }
}

pub fn capacity(lane: (f32, f32), height: f32, gap: f32) -> usize {
    let n = ((lane.1 - lane.0 + gap) / (height + gap)).floor();
    if n > 0.0 { n as usize } else { 0 }
}

pub fn decollide(wanted: &[f32], heights: &[f32], lane: (f32, f32), gap: f32) -> Vec<f32> {
    let mut at = wanted.to_vec();
    separate(&mut at, &order_of(wanted), heights, lane, gap);
    at
}

fn order_of(at: &[f32]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..at.len()).collect();
    order.sort_by(|&a, &b| at[a].total_cmp(&at[b]).then(a.cmp(&b)));
    order
}

fn separate(at: &mut [f32], order: &[usize], heights: &[f32], lane: (f32, f32), gap: f32) {
    let half = |i: usize| f32::midpoint(heights[i], 0.0);
    let down = |at: &mut [f32]| {
        let mut floor = lane.0;
        for &i in order {
            at[i] = at[i].max(floor + half(i));
            floor = at[i] + half(i) + gap;
        }
    };
    down(at);
    let mut ceiling = lane.1;
    for &i in order.iter().rev() {
        at[i] = at[i].min(ceiling - half(i));
        ceiling = at[i] - half(i) - gap;
    }
    down(at);
}

#[cfg(test)]
mod tests {
    use scene_marks::{Key, Tween};

    use super::{Stack, StackItem};
    use crate::out::AxisKey;

    #[test]
    fn labels_that_print_the_same_figure_keep_the_order_they_were_placed_in() {
        let item = |name: &str, tie: u64| StackItem { key: Key::of(name), x: 0.0, anchor: Tween::from(0.0), height: 10.0, leader: None, tie: Some(tie) };
        let stack = Stack { axis: AxisKey(Key::of("y")), px: (0.0, 100.0), lane: (0.0, 100.0), gap: 2.0, opacity: 1.0, glide: true, items: vec![item("a", 7), item("b", 7), item("c", 8)] };
        let wanted = [50.0, 49.0, 80.0];
        let fresh = stack.placed(&wanted);
        assert!(fresh[1] < fresh[0], "with nothing placed before, the lower value goes lower: {fresh:?}");
        let held = stack.placed_after(&wanted, &[Some(40.0), Some(52.0), Some(80.0)]);
        assert!(held[0] < held[1], "two labels printing the same figure keep their order rather than swap: {held:?}");
        let parted = Stack { items: vec![item("a", 7), item("b", 6), item("c", 8)], ..stack };
        let moved = parted.placed_after(&wanted, &[Some(40.0), Some(52.0), Some(80.0)]);
        assert!(moved[1] < moved[0], "once their figures part, they take their places: {moved:?}");
    }
}
