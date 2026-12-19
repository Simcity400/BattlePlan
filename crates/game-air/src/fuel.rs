const ONE: i64 = crate::SCALE as i64;

pub fn capacity_gate(planes: i32, divisor: i32, threshold: i64) -> bool {
    let denominator = i64::from(divisor).wrapping_mul(100_000);
    if denominator == 0 {
        return threshold < 100_001;
    }
    let planes = i64::from(planes);
    if planes.wrapping_mul(100_000) > -0x7fff_ffff_ffff_ffff {
        threshold
            <= planes
                .wrapping_mul(10_000_000_000)
                .wrapping_div(denominator)
    } else {
        threshold < 0x1_0000_0000
    }
}

pub const MAXIMUM_MISSIONS: usize = 18;

pub fn modified_base(base: i64, ace: i64, country: i64) -> i64 {
    ONE.wrapping_add(ace)
        .wrapping_add(country)
        .max(0)
        .wrapping_mul(base)
        / ONE
}

pub fn ace_term(raw: i64, count: i64, owner: i64) -> i64 {
    (raw.wrapping_mul(count) / ONE).wrapping_mul(ONE.wrapping_add(owner)) / ONE
}

pub fn current_term(modified: i64, weight: i64, mission_cost: i64) -> i64 {
    (modified.wrapping_mul(weight) / ONE).wrapping_mul(mission_cost) / ONE
}

pub fn maximum_term(planes: i32, modified: i64, weight: i64, cost: i64) -> i64 {
    let amount = i64::from(planes).wrapping_mul(modified).wrapping_mul(ONE) / ONE;
    current_term(amount, weight, cost)
}

pub fn region_average(sum: i64, count: i64) -> i64 {
    let denominator = count.wrapping_mul(ONE);
    if denominator != 0 && (sum as u64).wrapping_add(0x7fff_ffff_ffff_fffe) < 0xffff_ffff_ffff_fffd
    {
        sum.wrapping_mul(ONE) / denominator
    } else {
        i64::from(u32::MAX)
    }
}

pub fn period_term(amount: i64, mode: u8, nights: u8) -> i64 {
    let nights = i64::from(nights);
    let count = if mode == 0 { 24 - nights } else { nights };
    let fraction = count.wrapping_mul(10_000_000_000) / 2_400_000;
    fraction.wrapping_mul(amount) / ONE
}
