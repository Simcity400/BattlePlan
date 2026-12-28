use super::Dice;
use crate::tell::Line;
use viewer_gpu::{province_map::HeightField, terrain_sight::TerrainSight};
use viewer_native_gui::free_icons::{self, Ground};

fn height(kind: u64, x: u64, y: u64) -> u8 {
    (match kind {
        0 => (((x * 73_856_093) ^ (y * 19_349_663)) >> 11) & 255,
        1 => if x % 17 < 2 || y % 23 < 2 { 230 } else { 95 + x % 5 },
        2 => (x * x + 3 * y * y) / 97 % 160 + 80,
        _ => if (x * 7 + y * 13) % 101 == 0 { 255 } else { 100 },
    }) as u8
}

pub fn sight(out: &mut Vec<String>) {
    let mut dice = Dice(23);
    for _ in 0..3000 {
        let (distance, cutoff, range) = (dice.between(0.0, 1200.0), dice.between(0.0, 1500.0), dice.between(1.0, 1000.0));
        let (scale, alpha) = free_icons::distance_look(distance, cutoff, range);
        let mut line = Line::new("look");
        line.f(&[distance, cutoff, range]); line.raw("="); line.f(&[scale, alpha]);
        out.push(line.0);
    }
    for (kind, width, rows) in [(0u64, 97u32, 61u32), (1, 256, 128), (2, 301, 200), (3, 640, 333), (0, 2, 2), (1, 1, 5), (2, 64, 1)] {
        let values: Vec<u8> = (0..u64::from(rows)).flat_map(|y| (0..u64::from(width)).map(move |x| height(kind, x, y))).collect();
        let field = HeightField { width, height: rows, values: &values };
        let sight = TerrainSight::new(&field);
        let ground = Ground { field, sight: &sight };
        out.push(format!("field {kind} {width} {rows}"));
        for turn in 0..4000 {
            let reach = (width as f32).min(200.0) * dice.unit();
            let eye = [dice.between(-(width as f32), 2.0 * width as f32), dice.between(5.0, 45.0), dice.between(-5.0, rows as f32 + 5.0)];
            let mut target = [eye[0] + dice.between(-reach, reach), dice.between(5.0, 30.0), eye[2] + dice.between(-reach, reach)];
            if turn % 50 == 0 { target = eye }
            let (skip, band) = ([0.0, 1.0, 2.5][dice.below(3) as usize], [0.0, 0.25, 1.5, -1.0][dice.below(4) as usize]);
            let distance = dice.between(0.0, 900.0);
            let mut line = Line::new("ray");
            line.f(&eye); line.f(&target); line.f(&[skip, band, distance]); line.raw("=");
            line.f(&[sight.clearance(&field, eye, target, skip, band), free_icons::sight_alpha(&ground, eye, target, distance)]);
            out.push(line.0);
        }
    }
}
