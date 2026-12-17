use engine_executable::modifier_keys as keys;
use replay_data::rows::NavalCombatShipRow;

const ONE: i64 = 100_000;

pub(super) fn calculate(
    combat: u64,
    side: u8,
    positioning: i64,
    ships: &[NavalCombatShipRow],
    ship_to_fleet_ratio: i64,
    mut anti_air_base: impl FnMut(u64) -> Option<i64>,
) -> Result<i64, &'static str> {
    let mut sum = 0_i64;
    for row in ships.iter().filter(|row| {
        row.combat == combat
            && row.side == side
            && row.member_source == 0
            && row.group_index != u32::MAX
            && row.live_ship != 0
    }) {
        let base = anti_air_base(row.ship).ok_or("live ship AA base is unavailable")?;
        let mut context = row.weapon_context.clone();
        context
            .sources
            .retain(|source| !matches!(source.scope, 9 | 10));
        for source in &mut context.sources {
            source.scope = match source.scope {
                31 => 9,
                32 => 10,
                other => other,
            };
        }
        let additive = super::naval_environment::modifier(&context, keys::NAVY_ANTI_AIR_ATTACK)
            .ok_or("ship AA additive modifier is unavailable")?;
        let multiplicative =
            super::naval_environment::modifier(&context, keys::NAVY_ANTI_AIR_ATTACK_FACTOR)
                .ok_or("ship AA multiplicative modifier is unavailable")?;
        let ship_aa = base
            .wrapping_add(additive)
            .wrapping_mul(ONE.wrapping_add(multiplicative))
            / ONE;
        sum = sum.wrapping_add(ship_aa);
    }
    let fleet = sum.wrapping_mul(ship_to_fleet_ratio) / ONE;
    Ok(fleet.wrapping_mul(positioning) / ONE)
}
