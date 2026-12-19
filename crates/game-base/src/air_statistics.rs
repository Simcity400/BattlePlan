pub const DISPLAY_DIVISOR: i64 = 100_000;
pub const BUILDINGS_BOMBED_DISPLAY_DIVISOR: i64 = 1_000;

pub const WINDOW_SUM_LIMIT: i64 = 0x53e2_d620_fb40;

pub fn window_sum(values: &[i64]) -> i64 {
    values.iter().fold(0_i64, |sum, &value| {
        sum.wrapping_add(value).clamp(-WINDOW_SUM_LIMIT, WINDOW_SUM_LIMIT)
    })
}
