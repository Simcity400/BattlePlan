use engine_air_history::cair_region_combat_data::{Holder, Record, Side};
use engine_native_air::cair_wing;
use replay_data::rows::{
    AirCombatDamage, AirCombatEquipment, AirCombatRecord, AirRegionCombatRow, AirWingRaidReference,
    AirWingRow, Recorded,
};
use std::sync::Arc;

pub fn wing(
    row: &cair_wing::Row,
    attached_orders_group: Option<u64>,
    name: Option<Vec<u8>>,
) -> AirWingRow {
    let fuel = row.fuel_inputs.unwrap_or_default();
    AirWingRow {
        exile_country: row.exile_country.into(),
        id: row.id,
        owner: row.owner,
        country_override: row.country_override,
        air_base: row.air_base,
        base_override: row.base_override,
        planes: row.planes,
        acquired_manpower: row.acquired_manpower.into(),
        mission_mask: row.mission_mask,
        mission_region: row.mission_region,
        base_range_raw: row.base_range_raw,
        ace: row.ace,
        mission_active: row.mission_active,
        eligibility_veto: row.eligibility_veto,
        eligibility_counter: row.eligibility_counter,
        eligibility_limit: row.eligibility_limit,
        attached_orders_group,
        pool_ordinal: row.pool_ordinal,
        name: Recorded::Value(name),
        strategic_bombing_raw: row.strategic_bombing_raw.into(),
        replacement_setting: row.replacement_setting.into(),
        map_flags: row.map_flags.into(),
        fuel_base_raw: fuel.base_fuel.into(),
        fuel_current_type: fuel.current_type.into(),
        fuel_effective_aircraft: fuel.effective_aircraft.into(),
        fuel_context_mode: fuel.context_mode.map(u32::from).into(),
        fuel_capacity_class: fuel.capacity_class.into(),
        fuel_override_resolved: fuel.override_resolved.map(u32::from).into(),
        pool_subunit: row.pool_subunit.into(),
        raid_reference: Recorded::Value(row.raid_reference.map(|value| {
            AirWingRaidReference {
                raw: value.raw,
                resolves: value.resolves,
            }
        })),
    }
}

pub fn wing_unchanged(
    row: &cair_wing::Row,
    attached_orders_group: Option<u64>,
    name: Option<&[u8]>,
    previous: &AirWingRow,
) -> bool {
    let Recorded::Value(previous_name) = &previous.name else {
        return false;
    };
    previous_name.as_deref() == name
        && wing(row, attached_orders_group, None)
            == AirWingRow {
                name: Recorded::Value(None),
                ..*previous
            }
}

pub(crate) fn record(holder: &Holder, record: &Record, refused: impl Fn(u8)) -> AirCombatRecord {
    let damage = |channel| {
        holder
            .damage(record, channel)
            .iter()
            .map(|entry| AirCombatDamage {
                cause: entry.cause,
                amount: entry.amount,
            })
            .collect()
    };
    if let Err(index) = record.equipment {
        refused(index);
    }
    let equipment = holder.equipment(record).ok().map(|entries| {
        entries
            .iter()
            .map(|entry| AirCombatEquipment {
                variant: entry.variant,
                amount_raw: entry.amount_raw,
            })
            .collect()
    });
    AirCombatRecord {
        wing_id: record.wing_id,
        date: record.date,
        planes: record.planes,
        mission_mask: record.mission_mask,
        selection: record.selection,
        classification: record.classification,
        copied: record.copied,
        attributed_country: record.attributed_country,
        first_damage: damage(0),
        second_damage: damage(1),
        equipment: Recorded::Value(equipment),
    }
}

pub fn row(country: u32, region: u32, holder: &Holder, refused: impl Fn(u8)) -> AirRegionCombatRow {
    let records = |side: &Side| {
        Arc::new(
            side.records
                .iter()
                .map(|entry| record(holder, entry, &refused))
                .collect(),
        )
    };
    AirRegionCombatRow {
        country,
        region,
        owner: holder.owner,
        own: records(&holder.sides[0]),
        foreign: records(&holder.sides[1]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_air_history::cair_region_combat_data::{Damage, Equipment};
    use std::cell::Cell;

    #[test]
    fn unavailable_equipment_does_not_erase_damage_or_the_other_side() {
        let own = Record {
            wing_id: 5,
            date: 200,
            planes: 8,
            mission_mask: 4,
            selection: 2,
            classification: 1,
            copied: 0,
            attributed_country: 7,
            damage: [0..1, 1..2],
            equipment: Err(3),
        };
        let foreign = Record {
            wing_id: 11,
            attributed_country: 9,
            damage: [2..2, 2..2],
            equipment: Ok(0..1),
            ..own
        };
        let side = |record| Side {
            count: 1,
            first: 0,
            records: vec![record],
        };
        let holder = Holder {
            owner: 7,
            sides: [side(own), side(foreign)],
            damage: vec![
                Damage {
                    cause: 2,
                    amount: 40,
                },
                Damage {
                    cause: 4,
                    amount: 60,
                },
            ],
            equipment: vec![Equipment {
                variant: 0x2_0000_0046,
                amount_raw: 19,
            }],
        };
        let refusal = Cell::new(None);
        let result = row(7, 3, &holder, |index| {
            assert_eq!(refusal.replace(Some(index)), None)
        });
        assert_eq!(refusal.get(), Some(3));
        assert_eq!(result.own[0].equipment, Recorded::Value(None));
        assert_eq!(result.own[0].first_damage[0].amount, 40);
        assert_eq!(result.own[0].second_damage[0].amount, 60);
        assert_eq!(result.foreign[0].wing_id, 11);
        assert_eq!(
            result.foreign[0].equipment,
            Recorded::Value(Some(vec![AirCombatEquipment {
                variant: 0x2_0000_0046,
                amount_raw: 19
            }]))
        );
    }
}
