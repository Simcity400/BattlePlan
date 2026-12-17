
use viewer_gpu::province_geometry::{Centers, province_at};

use content_reader_map::map::MapData;

use super::fixed::{self, Point, SCALE};

const MAX_RAY_SAMPLES: usize = 1_025;
const MAX_CONTROLS: usize = 8_192;

pub(super) fn points(
    centers: &Centers,
    map: &MapData,
    province: u32,
    predecessor_path: &[u32],
    centroid: impl Fn(u32) -> Option<[i32; 2]>,
) -> Vec<Point> {
    let Some(&center) = centers.centers.get(&province) else {
        return Vec::new();
    };
    let Some(direction) = direction(province, predecessor_path, centroid) else {
        return Vec::new();
    };
    let center = center.map(|v| v * SCALE);
    let step = direction.map(|v| v * 50_000 / SCALE);
    let mut controls = Vec::new();
    if let Some(point) = ray_endpoint(map, province, center, step) {
        append_control(&mut controls, point);
    }
    if let Some(point) = ray_endpoint(map, province, center, step.map(|v| -v)) {
        append_control(&mut controls, point);
    }
    controls
}

fn direction(
    province: u32,
    predecessor_path: &[u32],
    centroid: impl Fn(u32) -> Option<[i32; 2]>,
) -> Option<Point> {
    let mut direction = fixed::normalize([SCALE, SCALE]);
    if let Some(&previous) = predecessor_path.iter().rev().find(|&&id| id != province)
        && previous != u32::MAX
    {
        let target = fixed::from_pixel(centroid(province)?);
        let previous = fixed::from_pixel(centroid(previous)?);
        direction = fixed::rotate_quarter(fixed::normalize([
            target[0] - previous[0],
            target[1] - previous[1],
        ]));
    }
    Some(direction)
}

fn ray_endpoint(map: &MapData, province: u32, center: Point, step: Point) -> Option<Point> {
    let mut point = center;
    for _ in 0..MAX_RAY_SAMPLES {
        point = [point[0] + step[0], point[1] + step[1]];
        let sampled = province_at(map, point.map(fixed::round));
        if sampled == 0 || sampled != province {
            return Some(point);
        }
    }
    None
}

fn squared_distance([ax, az]: Point, [bx, bz]: Point) -> i64 {
    let x = bx - ax;
    let z = bz - az;
    x * x / SCALE + z * z / SCALE
}

fn append_control(controls: &mut Vec<Point>, point: Point) {
    let count = controls.len();
    if count >= MAX_CONTROLS {
        return;
    }
    if count < 2 {
        controls.extend([point, point]);
        return;
    }
    let threshold = (count as i64 * 2_500).min(SCALE) * 300_000 / SCALE + 800;
    if squared_distance(controls[count - 2], point) <= threshold {
        controls[count - 1] = point;
        return;
    }
    let mut previous = controls[count - 1];
    let distance = (squared_distance(previous, point) as f32 / SCALE as f32).sqrt();
    let spacing = (threshold as f32 / SCALE as f32).sqrt();
    let count = (distance / spacing) as i32;
    if count > 1 {
        let divisor = i64::from(count) * SCALE;
        let step = [
            (point[0] - previous[0]) * SCALE / divisor,
            (point[1] - previous[1]) * SCALE / divisor,
        ];
        for _ in 0..count - 1 {
            previous = [previous[0] + step[0], previous[1] + step[1]];
            controls.push(previous);
            if controls.len() >= MAX_CONTROLS - 1 {
                break;
            }
        }
    }
    controls.push(point);
}
