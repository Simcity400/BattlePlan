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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn naval_supremacy_rules_match_game_activity_share_ships_roster_and_ranking() {
        assert_eq!(activity(300_000, 100_000), 400_000);
        assert_eq!(activity(-50_000, 100_000), 100_000);
        assert_eq!(activity(0, 0), 0);

        assert!(is_idle(0, 0));
        assert!(is_idle(-1, 0));
        assert!(!is_idle(1, 0));
        assert!(!is_idle(0, 1));

        assert_eq!(dominance_share_bps(0, 0), Ok(None));
        assert_eq!(dominance_share_bps(300_000, 100_000), Ok(Some(7_500)));
        assert_eq!(dominance_share_bps(100_000, 0), Ok(Some(10_000)));
        assert_eq!(dominance_share_bps(0, 100_000), Ok(Some(0)));
        assert_eq!(dominance_share_bps(-1, 100_000), Err(NEGATIVE_SCORE));
        assert_eq!(dominance_share_bps(100_000, -1), Err(NEGATIVE_SCORE));
        assert_eq!(dominance_share_bps(i64::MAX, i64::MAX), Ok(Some(5_000)));

        let tf_ships = HashMap::from([(100_u64, 2_i32), (200_u64, 1_i32)]);
        assert_eq!(mission_ships_for_ledger(&[100, 200, 100, 0, 999], &tf_ships), 5);

        let mut ok_roster = vec![(1, 50), (0, 40), (2, 50)];
        assert_eq!(check_roster_ordinals(&mut ok_roster), Ok(vec![40, 50, 50]));
        let mut gap_roster = vec![(0, 40), (2, 50)];
        assert_eq!(check_roster_ordinals(&mut gap_roster), Err(INCOMPLETE_ROSTER));
        let mut dup_roster = vec![(0, 40), (0, 50)];
        assert_eq!(check_roster_ordinals(&mut dup_roster), Err(INCOMPLETE_ROSTER));

        let order = ranked_regions([(9, Some(100)), (4, Some(400)), (2, Some(400)), (7, Some(0))].into_iter()).unwrap();
        assert_eq!(order, vec![2, 4, 9]);
        assert_eq!(ranked_regions([(9, Some(100)), (4, None)].into_iter()), Err(UNRECORDED_SCORES));

        let big_min = (u32::MAX as i64 + 1) * ONE;
        assert_eq!(dominance_value(big_min, 1), big_min / (ONE - 1));
        assert_ne!(dominance_value(big_min, 1), u32::MAX as i64);
        assert_eq!(control(100, 0, 100_000, 73_000), Ok(CONTROL_CONTESTED));
        assert_eq!(control(300_000, 100_000, 100_000, 73_000), Ok(CONTROL_FRIENDLY));
        assert_eq!(control(100_000, 300_000, 100_000, 73_000), Ok(CONTROL_ENEMY));
        assert_eq!(share(300_000, 100_000), Ok(75_000));
        assert_eq!(share(0, 0), Ok(0));
        assert_eq!(quotient(3, 0), Ok(ONE));
        assert_eq!(quotient(i64::MIN, 1), Ok(0xffff_ffff));
    }
}
