pub const GRID_BITS: u32 = 16;

pub fn hilbert(mut x: u32, mut y: u32, bits: u32) -> u64 {
    let side = 1u32 << bits;
    let mut index = 0u64;
    let mut step = side >> 1;
    while step > 0 {
        let rx = u32::from(x & step != 0);
        let ry = u32::from(y & step != 0);
        index += u64::from(step) * u64::from(step) * u64::from((3 * rx) ^ ry);
        if ry == 0 {
            if rx == 1 {
                x = side - 1 - x;
                y = side - 1 - y;
            }
            std::mem::swap(&mut x, &mut y);
        }
        step >>= 1;
    }
    index
}

pub fn spatial_order(centres: &[(f32, f32)]) -> Vec<u32> {
    let finite = |value: f32| if value.is_finite() { value } else { 0.0 };
    let (mut low_x, mut low_y, mut high_x, mut high_y) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for &(x, y) in centres {
        let (x, y) = (finite(x), finite(y));
        low_x = low_x.min(x);
        low_y = low_y.min(y);
        high_x = high_x.max(x);
        high_y = high_y.max(y);
    }
    let cells = ((1u32 << GRID_BITS) - 1) as f32;
    let scale = |value: f32, low: f32, high: f32| {
        if high > low { (((value - low) / (high - low)) * cells).round() as u32 } else { 0 }
    };
    let mut ranked: Vec<(u64, u32)> = centres
        .iter()
        .enumerate()
        .map(|(at, &(x, y))| {
            let index = hilbert(scale(finite(x), low_x, high_x), scale(finite(y), low_y, high_y), GRID_BITS);
            (index, at as u32)
        })
        .collect();
    ranked.sort_unstable();
    let mut ordinals = vec![0u32; centres.len()];
    for (ordinal, &(_, at)) in ranked.iter().enumerate() {
        ordinals[at as usize] = ordinal as u32;
    }
    ordinals
}
