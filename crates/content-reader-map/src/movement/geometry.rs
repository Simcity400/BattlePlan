use std::io;

use content_reader_parser::fields::invalid;

pub(super) fn native_line(a: [i32; 2], b: [i32; 2], capacity: usize, mut point: impl FnMut([i32; 2]) -> bool) {
    let steep = b[0].wrapping_sub(a[0]).wrapping_abs() < b[1].wrapping_sub(a[1]).wrapping_abs();
    let (mut a, mut b) = if steep {
        ([a[1], a[0]], [b[1], b[0]])
    } else {
        (a, b)
    };
    if a[0] > b[0] {
        std::mem::swap(&mut a, &mut b);
    }
    let dx = b[0].wrapping_sub(a[0]);
    let dy = b[1].wrapping_sub(a[1]).wrapping_abs();
    let step = if a[1] < b[1] { 1 } else { -1 };
    let mut y = a[1];
    let mut error = 0_i32;
    for x in (a[0]..=b[0]).take(capacity) {
        if !point(if steep { [y, x] } else { [x, y] }) {
            return;
        }
        error = error.wrapping_add(dy);
        if error.wrapping_mul(2) >= dx {
            y = y.wrapping_add(step);
            error = error.wrapping_sub(dx);
        }
    }
}

pub(crate) fn unwrap_towards(a: [i32; 2], mut b: [i32; 2], width: i32) -> [i32; 2] {
    if b[0].wrapping_sub(a[0]).wrapping_abs() > width / 2 {
        b[0] = b[0].wrapping_add(if a[0] < width / 2 { -width } else { width });
    }
    b
}

pub(crate) fn route_points(
    a: [i32; 2],
    b: [i32; 2],
    crossing: [i32; 2],
    width: usize,
    height: usize,
    points: &mut Vec<[i32; 2]>,
) -> io::Result<()> {
    let capacity = width + height;
    let b = unwrap_towards(a, b, width as i32);
    points.clear();
    native_line(a, crossing, capacity, |point| {
        points.push(point);
        true
    });
    if points.is_empty() {
        return Err(invalid("movement line has no source point"));
    }
    if points[0] == crossing {
        let last = points.len() - 1;
        points.swap(0, last);
    }
    points.pop();
    native_line(crossing, b, capacity, |point| {
        points.push(point);
        true
    });
    if points.len() > capacity {
        return Err(invalid("movement line exceeds native capacity"));
    }
    Ok(())
}

pub(crate) fn midpoint(a: [i32; 2], b: [i32; 2], width: i32) -> [i32; 2] {
    let mut bx = b[0];
    if bx.wrapping_sub(a[0]).wrapping_abs() > width / 2 && bx > width / 2 {
        bx = bx.wrapping_sub(width);
    }
    [bx.wrapping_add(a[0]) / 2, b[1].wrapping_add(a[1]) / 2]
}

pub(crate) fn native_distance_scale(sum: i64) -> i64 {
    if (sum as u64).wrapping_add(0x7fff_ffff_ffff_fffe) <= 0xffff_ffff_ffff_fffc {
        sum.wrapping_mul(100_000) / 300_000
    } else {
        0xffff_ffff
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Crossing {
    pub point: [i32; 2],
    pub no_midpoint: bool,
}
