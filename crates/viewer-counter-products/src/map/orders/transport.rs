
use super::fixed::{Point, SCALE};

pub(crate) fn invasion_controls(
    path: &[u32],
    width: i64,
    centroid: impl Fn(u32) -> Option<Point>,
    crossing: impl Fn(u32, u32) -> Option<Point>,
) -> Option<Vec<Point>> {
    let mut out: Vec<Point> = Vec::with_capacity(path.len() * 2);
    let mut push = |mut point: Point| {
        if let Some(previous) = out.last() {
            wrap_x(previous[0], &mut point[0], width);
        }
        out.push(point);
    };
    for (at, &province) in path.iter().enumerate() {
        push(centroid(province)?);
        if let Some(&next) = path.get(at + 1)
            && let Some(point) = crossing(province, next)
        {
            push(point);
        }
    }
    Some(out)
}

fn wrap_x(reference: i64, x: &mut i64, width: i64) {
    if width <= 0 {
        return;
    }
    let half = (width / 2) * SCALE;
    while (reference - *x).abs() > half {
        *x += if reference - *x < 0 { -width } else { width } * SCALE;
    }
}

pub(crate) fn paradrop_controls(source: Point, mut target: Point, width: i64) -> Vec<Point> {
    wrap_x(source[0], &mut target[0], width);
    super::submit::controls(&[source, target], None)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lift {
    pub from: f32,
    pub to: f32,
    pub amplitude: f32,
}

impl Lift {
    pub fn new(
        controls: &[Point],
        width: f32,
        to_length: f32,
        maximum: f32,
        height: &dyn Fn(f32, f32) -> f32,
    ) -> Option<Self> {
        if controls.len() <= 1 {
            return None;
        }
        let (first, last) = (controls[0], controls[controls.len() - 1]);
        let (dx, dz) = (first[0] - last[0], first[1] - last[1]);
        let squared = dx.wrapping_mul(dx).wrapping_add(dz.wrapping_mul(dz));
        let root = if squared > 1 {
            squared.isqrt()
        } else {
            squared
        };
        let length = (root as i32) as f32 / SCALE as f32;
        let wrap = |x: f32| {
            if x >= width {
                x - width
            } else if x < 0.0 {
                x + width
            } else {
                x
            }
        };
        let at = |point: Point| {
            height(
                wrap(point[0] as f32 / SCALE as f32),
                point[1] as f32 / SCALE as f32,
            )
        };
        Some(Self {
            from: at(first),
            to: at(last),
            amplitude: (length * to_length).min(maximum),
        })
    }

    pub fn at(&self, t: f32) -> f32 {
        self.from
            + (self.to - self.from) * t
            + (t * f32::from_bits(0x4049_0FDB)).sin() * self.amplitude
    }

    pub(crate) fn at_control(&self, index: usize, count: usize, has_head: bool) -> f32 {
        self.at(index as f32 / (count + if has_head { 2 } else { 0 }) as f32)
    }
}
