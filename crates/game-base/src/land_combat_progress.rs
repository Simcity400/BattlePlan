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
