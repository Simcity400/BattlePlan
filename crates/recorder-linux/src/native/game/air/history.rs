use super::{Game, Recorded, Result, Rva, Snapshot, TableId, TableRows, cstrategic_air};
use crate::native::game::{cores::words, equipment};
use engine_air_history::{
    cair_region_combat_data as combat, cloop_history as history, loop_history_window, menu_history,
    sair_wing_combat_data, sdamage_entry,
};
use engine_native::cequipment_variant::pool;
use engine_native::equipment_variant_identity;
use engine_native_memory::cpdx_array;
use replay_data::rows::{
    AirCombatDamage, AirCombatEquipment, AirCombatRecord, AirHistoryWindow,
    AirNavalPatrolHistoryRow, AirRegionCombatRow, AirRegionalMissionRow, AirStatisticsRow,
};
use std::{collections::HashMap, sync::Arc};

pub(super) const HISTORY: Rva = Rva(0x4478410);
pub(super) const WINDOW: Rva = Rva(0x4478350);
const COMBAT: Rva = Rva(0x4424070);
const RECORD: Rva = Rva(0x4423ff8);
const DAMAGE: Rva = Rva(0x4423f80);

pub(super) type Missions = HashMap<usize, (u64, u32, Option<u32>)>;

fn records(holder: &combat::Holder, side: &combat::Side) -> Arc<Vec<AirCombatRecord>> {
    let convert = |record: &combat::Record| {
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
    };
    Arc::new(side.records.iter().map(convert).collect())
}

impl Game {
    fn air_history_site(&self, key: Rva) -> Option<usize> {
        self.image.at(match key {
            history::VTABLE_RVA => HISTORY,
            loop_history_window::VTABLE_RVA => WINDOW,
            combat::VTABLE_RVA => COMBAT,
            sair_wing_combat_data::VTABLE_RVA => RECORD,
            sdamage_entry::VTABLE_RVA => DAMAGE,
            pool::VTABLE_RVA => equipment::EQUIPMENT_POOL,
            equipment_variant_identity::VTABLE_RVA => equipment::EQUIPMENT_VARIANT,
            _ => return None,
        })
    }

    pub(super) fn air_history(
        &self,
        roots: &[(u32, usize)],
        missions: &Missions,
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        snapshot.record(
            TableId::AirRegionalMissions,
            self.regional_missions(roots, missions),
        );
        snapshot.scheduled(TableId::AirStatistics, hour, full, || {
            self.air_statistics(roots)
        });
        snapshot.scheduled(TableId::AirRegionCombat, hour, full, || {
            self.air_combat(roots)
        });
    }

    fn regional_missions(&self, roots: &[(u32, usize)], missions: &Missions) -> Result<TableRows> {
        let mut rows = Vec::new();
        for &(owner, air) in roots {
            let outer = self.array(air, cstrategic_air::REGIONAL_MISSIONS, cpdx_array::STRIDE)?;
            let all = self.pointers(air, cstrategic_air::ALL_ACTIVE_MISSIONS)?;
            let regions = words(
                self,
                self.array(air, cstrategic_air::ACTIVE_MISSION_REGIONS, 4)?,
            )?;
            if regions.windows(2).any(|pair| pair[0] >= pair[1]) {
                return Err("native active air regions out of order");
            }
            let mut order = HashMap::with_capacity(all.len());
            for (index, mission) in all.into_iter().enumerate() {
                if order.insert(mission, (index as u64 + 1) << 16).is_some() {
                    return Err("duplicate native active air mission");
                }
            }
            for region in regions {
                let address = outer
                    .element(region, cpdx_array::STRIDE)
                    .ok_or("native mission region missing")?;
                for (ordinal, pointer) in self.pointers(address, 0)?.into_iter().enumerate() {
                    rows.push(mission_row(
                        missions,
                        &mut order,
                        pointer,
                        owner,
                        region,
                        ordinal as u32,
                    )?);
                }
            }
            if !order.is_empty() {
                return Err("native active mission missing from regional roster");
            }
        }
        rows.sort_unstable_by_key(|row| row.wing);
        Ok(TableRows::AirRegionalMissions(rows))
    }

    pub(super) fn patrol_histories(&self, owners: cpdx_array::Array) -> Result<TableRows> {
        let mut rows = Vec::new();
        let mut histories = Vec::new();
        let mut subjects = Vec::new();
        for (slot, owner) in self.read_slots(owners)?.into_iter().enumerate() {
            let country = slot as u32;
            rows.push(AirNavalPatrolHistoryRow::availability_witness(country));
            if owner == 0 {
                continue;
            }
            self.check(
                owner,
                super::COUNTRY_AIR,
                "native patrol history owner mismatch",
            )?;
            for (region, pointer) in self
                .slots(owner, cstrategic_air::HISTORY_TABLE)?
                .into_iter()
                .enumerate()
            {
                if pointer != 0 {
                    histories.push(pointer);
                    subjects.push((country, region as u32));
                }
            }
        }
        let mut scratch = menu_history::Scratch::new();
        menu_history::capture_located(
            self,
            |key| self.air_history_site(key),
            &histories,
            &mut scratch,
            |index, history| {
                let history = history?;
                let (country, region) = subjects[index];
                for record in history.records {
                    let mut row = AirNavalPatrolHistoryRow {
                        country,
                        region,
                        level: record.level,
                        index: record.slot,
                        ..Default::default()
                    };
                    row.set_channels(&record.values);
                    rows.push(row);
                }
                for (level, window) in history.windows.into_iter().enumerate() {
                    rows.push(AirNavalPatrolHistoryRow::window_marker(
                        country,
                        region,
                        level as u8,
                        AirHistoryWindow {
                            capacity: window.capacity,
                            current: window.current,
                            wrapped: window.wrapped,
                            complete: true,
                        },
                        true,
                    ));
                }
                Ok(())
            },
        )?;
        rows.sort_unstable_by_key(|row| (row.country, row.region, row.level, row.index));
        Ok(TableRows::AirNavalPatrolHistories(rows))
    }

    fn air_statistics(&self, roots: &[(u32, usize)]) -> Result<TableRows> {
        let mut rows = Vec::new();
        for &(country, air) in roots {
            for (region, address) in self
                .slots(air, cstrategic_air::HISTORY_TABLE)?
                .into_iter()
                .enumerate()
            {
                if address == 0 {
                    continue;
                }
                let row = history::read_current(
                    self,
                    |key| self.air_history_site(key),
                    address,
                    country,
                    region as u32,
                )?;
                rows.push(AirStatisticsRow {
                    country,
                    region: row.region,
                    year_slot: row.year_slot,
                    year_window_wrapped: row.year_window_wrapped,
                    channels: row.channels,
                });
            }
        }
        rows.sort_unstable_by_key(|row| (row.country, row.region));
        Ok(TableRows::AirStatistics(rows))
    }

    fn air_combat(&self, roots: &[(u32, usize)]) -> Result<TableRows> {
        let mut reader = combat::Reader::new();
        let mut holder = combat::Holder::default();
        let mut rows = Vec::new();
        for &(country, air) in roots {
            for (region, address) in self
                .slots(air, cstrategic_air::REGION_COMBAT)?
                .into_iter()
                .enumerate()
            {
                if address == 0 {
                    continue;
                }
                combat::read_holder_located(
                    self,
                    |key| self.air_history_site(key),
                    address,
                    None,
                    &mut reader,
                    &mut holder,
                )?;
                rows.push(AirRegionCombatRow {
                    country,
                    region: region as u32,
                    owner: holder.owner,
                    own: records(&holder, &holder.sides[0]),
                    foreign: records(&holder, &holder.sides[1]),
                });
            }
        }
        rows.sort_unstable_by_key(|row| (row.country, row.region));
        Ok(TableRows::AirRegionCombat(rows))
    }
}

fn mission_row(
    missions: &Missions,
    order: &mut HashMap<usize, u64>,
    pointer: usize,
    owner: u32,
    region: u32,
    ordinal: u32,
) -> Result<AirRegionalMissionRow> {
    let &(wing, country, location) = missions
        .get(&pointer)
        .ok_or("native air mission missing from wing census")?;
    if owner != country || location != Some(region) {
        return Err("native air mission owner or region differs from wing");
    }
    let label = order
        .remove(&pointer)
        .ok_or("native regional mission absent or repeated in active roster")?;
    Ok(AirRegionalMissionRow {
        wing,
        ordinal,
        active_order: Some(label),
    })
}
