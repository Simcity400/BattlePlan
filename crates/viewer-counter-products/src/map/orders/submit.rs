
use super::fixed::{Point, SCALE};

const POINT_CAP: usize = 0x2000;

fn squared_delta(a: Point, b: Point) -> i64 {
    let [x, z] = [a[0].wrapping_sub(b[0]), a[1].wrapping_sub(b[1])];
    (x.wrapping_mul(x) / SCALE).wrapping_add(z.wrapping_mul(z) / SCALE)
}

fn divided_step(value: i64, steps: i32) -> i64 {
    let denominator = i64::from(steps) * SCALE;
    if denominator == 0 || value.wrapping_add(0x7fff_ffff_ffff_fffe) as u64 >= 0xffff_ffff_ffff_fffd
    {
        i64::from(u32::MAX)
    } else {
        value.wrapping_mul(SCALE) / denominator
    }
}

fn truncate(value: f32) -> i32 {
    if !(-2_147_483_648.0..2_147_483_648.0).contains(&value) {
        i32::MIN
    } else {
        value as i32
    }
}

pub(super) fn controls(points: &[Point], intersection_tests: Option<i32>) -> Vec<Point> {
    let mut controls = Vec::new();
    for &point in points {
        let count = controls.len();
        if count >= POINT_CAP {
            continue;
        }
        if count < 2 {
            controls.extend([point, point]);
            continue;
        }
        let fraction = (count as i64 * 10_000_000_000 / 4_000_000).min(SCALE);
        let threshold = fraction * 300_000 / SCALE + 800;
        let steps;
        if squared_delta(point, controls[count - 2]) > threshold {
            let last = controls[count - 1];
            steps = truncate(
                (squared_delta(point, last) as f32 / SCALE as f32).sqrt()
                    / (threshold as f32 / SCALE as f32).sqrt(),
            );
            let insertions = steps.wrapping_sub(1);
            if insertions > 0 {
                let step = [
                    divided_step(point[0].wrapping_sub(last[0]), steps),
                    divided_step(point[1].wrapping_sub(last[1]), steps),
                ];
                let mut inserted = last;
                for _ in 0..insertions {
                    inserted = [
                        inserted[0].wrapping_add(step[0]),
                        inserted[1].wrapping_add(step[1]),
                    ];
                    controls.push(inserted);
                    if controls.len() >= POINT_CAP - 1 {
                        break;
                    }
                }
            }
            controls.push(point);
        } else {
            controls[count - 1] = point;
            steps = 1;
        }
        if let Some(limit) = intersection_tests {
            remove_loop(&mut controls, threshold, steps, limit);
        }
    }
    controls
}

fn world(point: Point) -> [f32; 2] {
    point.map(|value| value as f32 / SCALE as f32)
}

fn intersects(a: Point, b: Point, c: Point, d: Point) -> bool {
    let (a, b, c, d) = (world(a), world(b), world(c), world(d));
    let ab = [b[0] - a[0], b[1] - a[1]];
    let cd = [d[0] - c[0], d[1] - c[1]];
    let denominator = cd[1] * ab[0] - cd[0] * ab[1];
    if denominator == 0.0 {
        return false;
    }
    let ca = [c[0] - a[0], c[1] - a[1]];
    let t = (ca[0] * cd[1] - ca[1] * cd[0]) / denominator;
    let u = (ca[0] * ab[1] - ca[1] * ab[0]) / denominator;
    (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)
}

fn remove_loop(controls: &mut Vec<Point>, threshold: i64, steps: i32, limit: i32) {
    let count = controls.len();
    if count < 3 {
        return;
    }
    let start = |back: i32| {
        if back < 0 {
            0
        } else {
            count.saturating_sub(back as usize + 1)
        }
    };
    let first = start(limit);
    let recent = start(steps);
    for earlier in first..count - 1 {
        for later in recent.max(earlier + 2)..count - 1 {
            if intersects(
                controls[earlier],
                controls[earlier + 1],
                controls[later],
                controls[later + 1],
            ) {
                controls.drain(earlier..later + 1);
                return;
            }
        }
    }
    let budget = if limit < 0 { count } else { limit as usize };
    let last = world(controls[count - 1]);
    let maximum_squared = threshold as f32 / SCALE as f32 * 1.5;
    for earlier in 0..count.saturating_sub(4) {
        let point = world(controls[earlier]);
        let dx = point[0] - last[0];
        let dz = point[1] - last[1];
        if dz * dz + dx * dx <= maximum_squared {
            controls.drain(earlier..count - 1);
            return;
        }
        if earlier >= budget {
            return;
        }
    }
}
