
use engine_sites::Rva;
pub const VTABLE_RVA: Rva = Rva(0x029d_9ef0);
pub const REASON: usize = 0x08;
pub const DATE: usize = 0x18;
pub const POOL: usize = 0x28;
pub const SIZE: usize = 0x68;

const EPOCH: i32 = 43_800_000;
const YEAR_HOURS: i32 = 8760;
const MONTH_DAYS: [i32; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

pub fn month_zero_based(date: i32) -> i32 {
    let mut day = (date.wrapping_sub(EPOCH) / 24) % 365 - MONTH_DAYS[0];
    let mut month = 0;
    while day >= 0 && month < 11 {
        month += 1;
        day -= MONTH_DAYS[month as usize];
    }
    month
}

pub fn month_bucket(date: i32) -> i32 {
    month_zero_based(date).wrapping_add((date.wrapping_sub(EPOCH) / YEAR_HOURS).wrapping_mul(12))
}
