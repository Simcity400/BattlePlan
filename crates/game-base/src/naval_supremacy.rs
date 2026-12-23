use std::collections::HashMap;

pub const SCALE: i32 = 100_000;
pub const ONE: i64 = 100_000;
pub const SHARE_BPS_MAX: i64 = 10_000;
pub const CONTROL_CONTESTED: u8 = 0;
pub const CONTROL_FRIENDLY: u8 = 1;
pub const CONTROL_ENEMY: u8 = 2;
pub const NEGATIVE_SCORE: &str = "A naval dominance score is negative, so no share in 0..=100% is defined";
pub const INCOMPLETE_ROSTER: &str = "country diplomacy roster ordinal is incomplete";
pub const UNRECORDED_SCORES: &str = "A region's naval scores are not recorded on this day";
pub const DIVISION_OVERFLOW: &str = "native regional dominance division overflows";

pub fn dominance_value(minimum: i64, ratio: i64) -> i64 {
    let (scaled, remaining) = if ratio < ONE {
        (minimum.wrapping_mul(ratio), ONE.wrapping_sub(ratio))
    } else {
        (minimum.wrapping_mul(99_000), 1_000)
    };
    if remaining == 0 {
        return u32::MAX as i64;
    }
    let quotient = scaled / ONE;
    if (quotient as u64).wrapping_add(0x7fff_ffff_ffff_fffe) > 0xffff_ffff_ffff_fffc {
        u32::MAX as i64
    } else {
        quotient.wrapping_mul(ONE) / remaining
    }
}

fn fraction(numerator: i64, denominator: i64) -> i64 {
    if denominator == 0 {
        return 0;
    }
    if (numerator as u64).wrapping_add(0x7fff_ffff_ffff_fffe) >= 0xffff_ffff_ffff_fffd {
        0xffff_ffff
    } else {
        numerator.wrapping_mul(ONE).wrapping_div(denominator)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShipPower {
    pub range_neutral: i64,
    pub speed_neutral: i64,
    pub carrier_size: i64,
    pub heavy_gun_attack: i64,
}

impl ShipPower {
    pub fn of(self, [weight, range, speed, carrier, attack]: [i64; 5]) -> i64 {
        let range = fraction(range.wrapping_sub(self.range_neutral), self.range_neutral.wrapping_mul(200_000) / ONE);
        let speed = fraction(speed.wrapping_sub(self.speed_neutral), self.speed_neutral.wrapping_mul(200_000) / ONE);
        let carrier = carrier.wrapping_mul(self.carrier_size) / ONE;
        let attack = attack.wrapping_mul(self.heavy_gun_attack) / ONE;
        speed.wrapping_add(attack).wrapping_add(carrier).wrapping_add(range).wrapping_add(ONE).wrapping_mul(weight) / ONE
    }
}

pub fn quotient(numerator: i64, denominator: i64) -> Result<i64, &'static str> {
    if denominator == 0 {
        return Ok(ONE);
    }
    if (numerator as u64).wrapping_add(0x7fff_ffff_ffff_fffe) >= 0xffff_ffff_ffff_fffd {
        return Ok(0xffff_ffff);
    }
    numerator
        .wrapping_mul(ONE)
        .checked_div(denominator)
        .ok_or(DIVISION_OVERFLOW)
}

pub fn share(friendly: i64, enemy: i64) -> Result<i64, &'static str> {
    let denominator = friendly.wrapping_add(enemy);
    if denominator == 0 {
        Ok(0)
    } else {
        quotient(friendly, denominator)
    }
}

pub fn control(friendly: i64, enemy: i64, minimum: i64, ratio: i64) -> Result<u8, &'static str> {
    let threshold = dominance_value(minimum, ratio);
    Ok(
        if (quotient(friendly, enemy)? < ratio && quotient(enemy, friendly)? < ratio)
            || (friendly < threshold && enemy < threshold)
        {
            CONTROL_CONTESTED
        } else if friendly >= enemy {
            CONTROL_FRIENDLY
        } else {
            CONTROL_ENEMY
        },
    )
}

pub fn activity(friendly: i64, enemy: i64) -> i128 {
    i128::from(friendly.max(0)) + i128::from(enemy.max(0))
}

pub fn is_idle(friendly: i64, enemy: i64) -> bool {
    friendly <= 0 && enemy <= 0
}

pub fn dominance_share_bps(friendly: i64, enemy: i64) -> Result<Option<i64>, &'static str> {
    if friendly < 0 || enemy < 0 {
        return Err(NEGATIVE_SCORE);
    }
    let total = i128::from(friendly) + i128::from(enemy);
    if total == 0 {
        return Ok(None);
    }
    let bps = (i128::from(friendly) * i128::from(SHARE_BPS_MAX)) / total;
    Ok(Some(bps as i64))
}

pub fn mission_ships_for_ledger(task_forces: &[u64], tf_ships: &HashMap<u64, i32>) -> i32 {
    task_forces
        .iter()
        .filter(|&&tf| tf != 0)
        .fold(0_i32, |sum, tf| sum.wrapping_add(tf_ships.get(tf).copied().unwrap_or(0)))
}

pub fn check_roster_ordinals(entries: &mut [(u32, u32)]) -> Result<Vec<u32>, &'static str> {
    entries.sort_by_key(|&(ordinal, _)| ordinal);
    if entries.iter().enumerate().any(|(index, &(ordinal, _))| ordinal as usize != index) {
        return Err(INCOMPLETE_ROSTER);
    }
    Ok(entries.iter().map(|&(_, other)| other).collect())
}

pub fn ranked_regions(at_hour: impl Iterator<Item = (u32, Option<i128>)>) -> Result<Vec<u32>, &'static str> {
    let mut order: Vec<(u32, i128)> = Vec::new();
    for (id, score) in at_hour {
        match score {
            None => return Err(UNRECORDED_SCORES),
            Some(score) if score > 0 => order.push((id, score)),
            Some(_) => {}
        }
    }
    order.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    Ok(order.into_iter().map(|(id, _)| id).collect())
}
