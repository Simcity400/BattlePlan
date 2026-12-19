use engine_air_history::cair_region_combat_data::{Holder, Record, Side};
use replay_data::rows::{
    AirCombatDamage, AirCombatEquipment, AirCombatRecord, AirRegionCombatRow, Recorded,
};
use std::sync::Arc;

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
            ..own.clone()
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
