
use super::{keyed::Keyed, naval_environment::modifier_default_leader};
use engine_executable::modifier_keys as keys;
use replay_data::{rows::NavalCombatShipRow, rows::ShipModelRow};
use std::collections::BTreeMap;

const ONE: i64 = 100_000;

fn carrier_air_bonus(
    member: &NavalCombatShipRow,
    model: &ShipModelRow,
    dense_counts: Option<&BTreeMap<u64, i32>>,
) -> Option<i64> {
    let flags = model.formation_flags | model.counter.as_ref()?.positive_equipment_flags;
    if flags & ((1_u64 << 22) | (1_u64 << 37)) == 0
        || member.weapon_context.air_base == 0
        || member.weapon_context.air_base_maximum == 0
        || member.weapon_context.air_detection_base == 0
    {
        return Some(0);
    }
    let count = *dense_counts?.get(&member.weapon_context.air_base)?;
    let capacity = i64::from(member.weapon_context.air_base_maximum) * ONE;
    let fill = i64::from(count)
        .wrapping_mul(10_000_000_000)
        .wrapping_div(capacity)
        .clamp(0, ONE);
    Some(fill.wrapping_mul(member.weapon_context.air_detection_base) / ONE)
}

fn ship_surface_detection(
    member: &NavalCombatShipRow,
    model: &ShipModelRow,
    dense_counts: Option<&BTreeMap<u64, i32>>,
) -> Option<i64> {
    let modifier = modifier_default_leader(&member.weapon_context, keys::NAVAL_DETECTION)?;
    let base = ONE
        .wrapping_add(modifier)
        .wrapping_mul(member.weapon_context.detection_base)
        / ONE;
    Some(
        base.wrapping_add(carrier_air_bonus(member, model, dense_counts)?)
            .max(0),
    )
}

pub(super) fn sum_active_surface_detection(
    members: &[&NavalCombatShipRow],
    models: Option<Keyed<'_, ShipModelRow>>,
    dense_counts: Option<&BTreeMap<u64, i32>>,
    side: u8,
) -> Option<i64> {
    let active: Vec<_> = members
        .iter()
        .copied()
        .filter(|member| {
            member.side == side
                && member.member_source == 0
                && member.group_index != u32::MAX
                && member.state & 0x34 == 0
                && member.live_ship != 0
        })
        .collect();
    if active.is_empty() {
        return Some(0);
    }
    let models = models?;
    let mut total = 0_i64;
    for member in active {
        let model = models.get(member.ship)?;
        total = total.wrapping_add(ship_surface_detection(member, model, dense_counts)?);
    }
    Some(total)
}
