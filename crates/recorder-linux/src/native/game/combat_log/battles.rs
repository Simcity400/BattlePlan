use super::{Game, Result, Rva, event, history};
use crate::native::game::equipment::{EQUIPMENT_POOL, EQUIPMENT_VARIANT};
use engine_land_inputs::cstats_observer;
use engine_native::{cequipment_variant::pool, equipment_variant_identity};
use replay_data::rows::{
    CombatLogBattleCountryRow, CombatLogBattleEquipmentRow, CombatLogBattleModifierRow,
    CombatLogBattleRow, CombatLogBattleSideRow, CombatLogObserverRow, CombatLogReferenceRow,
    TableId, TableRows,
};

const RECORDS: Rva = Rva(0x45a1818);
const REFERENCE_COUNTS: Rva = Rva(0x45a1830);
const OCCUPIED: Rva = Rva(0x45a1848);
const BATTLE: Rva = Rva(0x4427e48);
const SIDE: Rva = Rva(0x4428028);
const MODIFIER_HOURS: Rva = Rva(0x4427fc8);
const ACTIVITY_IN_GROUP: Rva = Rva(0x44280e8);
const DAMAGE_DONE: Rva = Rva(0x4428148);

pub(super) const TABLES: [TableId; 5] = [
    TableId::CombatLogBattles,
    TableId::CombatLogBattleSides,
    TableId::CombatLogBattleEquipment,
    TableId::CombatLogBattleModifiers,
    TableId::CombatLogBattleCountries,
];

#[derive(Default)]
struct Details {
    battles: Vec<CombatLogBattleRow>,
    sides: Vec<CombatLogBattleSideRow>,
    equipment: Vec<CombatLogBattleEquipmentRow>,
    modifiers: Vec<CombatLogBattleModifierRow>,
    countries: Vec<CombatLogBattleCountryRow>,
}

impl Game {
    fn combat_log_site(&self, key: Rva) -> Option<usize> {
        self.image.at(match key {
            history::BATTLE_VTABLE_RVA => BATTLE,
            history::SIDE_VTABLE_RVA => SIDE,
            history::MODIFIER_HOURS_VTABLE_RVA => MODIFIER_HOURS,
            pool::VTABLE_RVA => EQUIPMENT_POOL,
            equipment_variant_identity::VTABLE_RVA => EQUIPMENT_VARIANT,
            cstats_observer::VTABLE_RVA => super::OBSERVER,
            event::ACTIVITY_VTABLE_RVA => ACTIVITY_IN_GROUP,
            event::DAMAGE_VTABLE_RVA => DAMAGE_DONE,
            _ => return None,
        })
    }

    pub(in crate::native::game) fn combat_log_observers(
        &self,
        battles: impl Iterator<Item = (u64, [usize; 2])>,
    ) -> Result<Vec<CombatLogObserverRow>> {
        let mut rows = Vec::new();
        for (combat, sides) in battles {
            for (side, pointer) in sides.into_iter().enumerate() {
                let mut result = Ok(());
                event::observer_located(
                    self,
                    |key| self.combat_log_site(key),
                    pointer + super::STATS_OBSERVER,
                    &mut |fact| {
                        if result.is_ok() {
                            result = CombatLogObserverRow::from_fact(
                                combat,
                                side == 0,
                                fact.kind as u8,
                                fact.item,
                                fact.values,
                            )
                            .map(|row| rows.push(row));
                        }
                    },
                )?;
                result?;
            }
        }
        Ok(rows)
    }
}

pub(super) fn read(game: &Game, references: &[CombatLogReferenceRow]) -> Result<[TableRows; 5]> {
    let records = game.array(game.site(RECORDS)?, 0, history::BATTLE_SIZE)?;
    let counts = game.array(game.site(REFERENCE_COUNTS)?, 0, 2)?;
    let used = game.array(game.site(OCCUPIED)?, 0, 1)?;
    if records.count != counts.count || records.count != used.count {
        return Err("native combat log battle arrays have different lengths");
    }
    let mut ids: Vec<_> = references.iter().map(|row| row.battle).collect();
    ids.sort_unstable();
    ids.dedup();
    let mut details = Details::default();
    for id in ids {
        let id = u32::try_from(id).map_err(|_| "negative native combat log battle index")?;
        let pointer = records
            .element(id, history::BATTLE_SIZE)
            .ok_or("native combat log battle missing")?;
        let count = game.field::<i16>(
            counts
                .element(id, 2)
                .ok_or("native combat log count missing")?,
            0,
        )?;
        let occupied = game.field::<u8>(
            used.element(id, 1)
                .ok_or("native combat log occupancy missing")?,
            0,
        )?;
        if count <= 0 || occupied == 0 {
            return Err("native combat log references an empty battle");
        }
        let mut result = Ok(());
        event::battle_located(
            game,
            |key| game.combat_log_site(key),
            pointer,
            id.into(),
            &mut |fact| {
                if result.is_ok() {
                    result = details.add(fact, count.into());
                }
            },
        )?;
        result?;
    }
    Ok([
        TableRows::CombatLogBattles(details.battles),
        TableRows::CombatLogBattleSides(details.sides),
        TableRows::CombatLogBattleEquipment(details.equipment),
        TableRows::CombatLogBattleModifiers(details.modifiers),
        TableRows::CombatLogBattleCountries(details.countries),
    ])
}

impl Details {
    fn add(&mut self, fact: event::Fact, reference_count: i32) -> Result<()> {
        let battle = fact.root as u32;
        let item = fact.item as u8;
        let [a, b, c, _, _] = fact.values;
        match fact.kind {
            event::BATTLE => self.battles.push(CombatLogBattleRow {
                id: battle,
                reference_count,
                date: a as i32,
                province: b as u32,
                flags: (c as u32).to_le_bytes(),
            }),
            event::SIDE => self.sides.push(CombatLogBattleSideRow {
                battle,
                side: item,
                manpower: a as i32,
                air_factor_raw: b as i64,
                leader: c,
                pool_flags: 0,
            }),
            event::POOL => {
                let side = self
                    .sides
                    .last_mut()
                    .filter(|row| row.battle == battle && row.side == item / 3)
                    .ok_or("native combat log pool outside its side")?;
                let flags = u8::from(a != 0) | (u8::from(b != 0) << 1);
                side.pool_flags |= flags << (2 * (item % 3));
            }
            event::EQUIPMENT => self.equipment.push(CombatLogBattleEquipmentRow {
                battle,
                side: item / 3,
                kind: item % 3,
                ordinal: a as u32,
                variant: b,
                amount_raw: c as i64,
            }),
            event::MODIFIER => self.modifiers.push(CombatLogBattleModifierRow {
                battle,
                side: item,
                ordinal: a as u32,
                modifier: b as i32,
                hours: c as i32,
            }),
            event::COUNTRY => self.countries.push(CombatLogBattleCountryRow {
                battle,
                side: item,
                ordinal: a as u32,
                country: b as u32,
            }),
            _ => return Err("unsupported native combat log battle fact"),
        }
        Ok(())
    }
}
