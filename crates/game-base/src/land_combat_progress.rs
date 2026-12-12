pub const SCALE: i64 = 100_000;

pub fn attacker_progress(attacker: i64, defender: i64) -> i64 {
    let total = attacker.wrapping_add(defender);
    if total < 1 {
        return SCALE / 2;
    }
    if (attacker as u64).wrapping_add(0x7fff_ffff_ffff_fffe) >= 0xffff_ffff_ffff_fffd {
        return SCALE;
    }
    (attacker.wrapping_mul(SCALE) / total).clamp(0, SCALE)
}

pub fn land_progress(attackers: &[u64], defenders: &[u64], organisation: impl Fn(u64) -> Option<i64>) -> Result<i64, u64> {
    let sum = |members: &[u64]| -> Result<i64, u64> {
        members.iter().try_fold(0_i64, |total, &member| Ok(total.wrapping_add(organisation(member).ok_or(member)?)))
    };
    let attacker = sum(attackers)?;
    Ok(attacker_progress(attacker, sum(defenders)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_follows_the_games_formula_with_its_guards_clamp_and_wrapping() {
        for (attacker, defender, expected) in [
            (1, 2, 33_333),
            (2, 1, 66_666),
            (0, 7, 0),
            (7, 0, 100_000),
            (0, 0, 50_000),
            (-5, 3, 50_000),
            (i64::MAX, 0, 100_000),
            (-1, 10, 0),
            (10, -1, 100_000),
            (i64::MAX, 1, 50_000),
            (i64::MAX / 2, 1, 0),
        ] {
            assert_eq!(attacker_progress(attacker, defender), expected, "{attacker} against {defender}");
        }
    }

    #[test]
    fn progress_sums_every_member_and_a_missing_one_is_unknown() {
        let organisation = |known: &'static [(u64, i64)]| move |id: u64| known.iter().find(|(member, _)| *member == id).map(|(_, value)| *value);
        assert_eq!(land_progress(&[1, 2], &[3], organisation(&[(1, 1), (2, 2), (3, 6)])), Ok(33_333));
        assert_eq!(land_progress(&[1, 2], &[3], organisation(&[(1, 1), (3, 6)])), Err(2));
        assert_eq!(land_progress(&[1, 2], &[3], organisation(&[(1, 1), (2, 2)])), Err(3));
        assert_eq!(land_progress(&[1, 1], &[3], organisation(&[(1, 1), (3, 2)])), Ok(50_000));
    }
}
