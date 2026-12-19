mod speed;
mod tooltip;

use super::{Array, Block, Game, RaidParent, Result, Snapshot, TableId, TableRows, country};
use crate::native::game::{DATE, PERSISTENT_DATE, air::RAID, cores::words, equipment};
use engine_native::{
    allocation_equipment_row as allocation, cequipment_type, cequipment_variant::pool,
    equipment_entry as entry,
};
use engine_native_air::{
    craid_instance as raid, craid_source as source, raid_equipment,
    raid_speed_inputs::{self, Raid},
};
use replay_data::rows::{RaidEquipmentRow, RaidRow, RaidSource, RaidTargetRow};

const RAID_TYPE: usize = 0x90;
const TARGET: usize = 0x98;
const UNIT: usize = 0xc0;
const AIR_WING: usize = 0xc8;
const SOURCE: usize = 0xd0;
const SHIP: usize = 0x10;
const EQUIPMENT: usize = 0x108;
const NUKES: usize = 0x148;
const DETECTED: usize = 0x188;
const END_DATE: usize = 0x190;
const END_HOUR: usize = 0x198;
const END_PERSISTENT: usize = 0x1a0;
const END_PRESENT: usize = 0x1a8;
const SHOW_FOR: usize = 0x1b0;
const COMPLETION_COUNTRY: usize = 0x1c8;

type Body = Block<{ COMPLETION_COUNTRY + 4 }>;

struct Instance {
    raid: Raid,
    parent_slot: u32,
    ordinal: u32,
    end_known: bool,
    body: Body,
}

impl Game {
    pub(super) fn raid_instances(
        &self,
        parents: Result<&[RaidParent]>,
        state: usize,
        links: Array,
        hour: i32,
        snapshot: &mut Snapshot,
    ) {
        let instances = parents.and_then(|parents| self.read_raid_instances(parents));
        let instances = instances.as_deref().map_err(|&reason| reason);
        snapshot.record(
            TableId::Raids,
            instances.and_then(|list| self.active_raids(list, links)),
        );
        snapshot.record(
            TableId::RaidTargets,
            instances.and_then(|list| self.raid_targets(list)),
        );
        snapshot.record(
            TableId::RaidEquipment,
            instances.and_then(|list| self.raid_equipment(list, hour)),
        );
        snapshot.record(
            TableId::RaidSpeedInputs,
            instances.and_then(|list| self.raid_speeds(list, state, links, hour)),
        );
        snapshot.record(
            TableId::RaidTooltipOperands,
            instances.and_then(|list| self.raid_tooltips(list, state, links)),
        );
    }

    fn read_raid_instances(&self, parents: &[RaidParent]) -> Result<Vec<Instance>> {
        let mut instances = Vec::new();
        for parent in parents {
            for (ordinal, pointer) in self
                .pointers(parent.pointer, country::INSTANCES)?
                .into_iter()
                .enumerate()
            {
                let body = Body::read(self, pointer)?;
                let reference_type = body.field(raid::REFERENCE_TYPE)?;
                let id = body.field(raid::ID)?;
                let phase = body.field(raid::PHASE)?;
                let outcome = body.field(raid::OUTCOME)?;
                if body.pointer(0)? != self.site(RAID)?
                    || reference_type != raid::REFERENCE_TYPE_VALUE
                    || id == 0
                    || !(raid::PHASE_ASSEMBLING..=raid::PHASE_ENDED).contains(&phase)
                    || !(raid::OUTCOME_NONE..=raid::OUTCOME_CANCELED).contains(&outcome)
                {
                    return Err("invalid native raid instance identity or phase");
                }
                let (end_hour, end_known) = match body.field::<u8>(END_PRESENT)? {
                    0 => (None, true),
                    1 if body.pointer(END_DATE)? == self.site(DATE)?
                        && body.pointer(END_PERSISTENT)? == self.site(PERSISTENT_DATE)? =>
                    {
                        (Some(body.field(END_HOUR)?), true)
                    }
                    _ => (None, false),
                };
                instances.push(Instance {
                    raid: Raid {
                        pointer,
                        reference_type,
                        id,
                        phase,
                        outcome,
                        end_hour,
                    },
                    parent_slot: parent.slot,
                    ordinal: ordinal as u32,
                    end_known,
                    body,
                });
            }
        }
        instances.sort_unstable_by_key(|row| (row.raid.id, row.raid.reference_type));
        if instances
            .windows(2)
            .any(|pair| pair[0].raid.id == pair[1].raid.id)
        {
            return Err("duplicate native raid instance");
        }
        Ok(instances)
    }

    fn active_raids(&self, list: &[Instance], links: Array) -> Result<TableRows> {
        let mut rows = Vec::with_capacity(list.len());
        for instance in list {
            let body = &instance.body;
            let raid = &instance.raid;
            let mut completion_recorded = u8::from(instance.end_known) * RaidRow::END_HOUR_RECORDED;
            let country = body.field::<i32>(COMPLETION_COUNTRY)?;
            let completion_country = if country == 0
                || country > 0
                    && self
                        .air_slot(links, country as u32)
                        .is_ok_and(|slot| slot > 0)
            {
                completion_recorded |= RaidRow::COMPLETION_COUNTRY_RECORDED;
                (country > 0).then_some(country as u32)
            } else {
                None
            };
            let show_for = Array::from_header(body.field(SHOW_FOR)?, raid::SHOW_FOR_COUNTRY_STRIDE)
                .ok_or("invalid native raid visibility list")?;
            rows.push(RaidRow {
                reference_type: raid.reference_type,
                id: raid.id,
                parent_slot: instance.parent_slot,
                ordinal: instance.ordinal,
                phase: raid.phase,
                outcome: raid.outcome,
                source: self.raid_source(body, links)?,
                show_for: words(self, show_for)?,
                unit: body.field(UNIT)?,
                air_wing: body.field(AIR_WING)?,
                travelled: Some(body.field(raid::DISTANCE)?),
                preparation_hours: body.field(raid::PREPARATION_HOURS)?,
                end_hour: raid.end_hour,
                completion_country,
                completion_recorded,
            });
        }
        Ok(TableRows::Raids(rows))
    }

    fn raid_source(&self, body: &Body, links: Array) -> Result<RaidSource> {
        let kind_present = body.field(SOURCE + source::KIND_PRESENT)?;
        let kind = match kind_present {
            0 => None,
            1 => Some(body.field(SOURCE + source::KIND)?),
            _ => return Err("invalid native raid source presence"),
        };
        if kind.is_some_and(|value| value > source::KIND_BUILDING) {
            return Err("invalid native raid source kind");
        }
        let country: i32 = body.field(SOURCE + source::COUNTRY)?;
        if country > 0 && self.air_slot(links, country as u32)? == 0 {
            return Err("unlinked native raid source country");
        }
        let pointer = body.pointer(SOURCE + source::PROVINCE)?;
        let province = self.raid_province(pointer)?;
        if pointer != 0 && province == 0 {
            return Err("zero native raid source province");
        }
        let ship: u64 = body.field(SOURCE + SHIP)?;
        Ok(RaidSource {
            kind,
            kind_present,
            country,
            province,
            ship_reference_type: ship as u32,
            ship_reference_id: (ship >> 32) as u32,
            building_type: body.field(SOURCE + source::BUILDING_TYPE)?,
            building_location: body.field(SOURCE + source::BUILDING_LOCATION)?,
            building_country: body.field(SOURCE + source::BUILDING_COUNTRY)?,
        })
    }

    fn raid_targets(&self, list: &[Instance]) -> Result<TableRows> {
        let mut rows = Vec::with_capacity(list.len());
        for instance in list {
            let body = &instance.body;
            let detected = body.field(DETECTED)?;
            if detected > 1 {
                return Err("invalid native raid detection flag");
            }
            let definition = body.pointer(RAID_TYPE)?;
            rows.push(RaidTargetRow {
                reference_type: instance.raid.reference_type,
                id: instance.raid.id,
                scope: self.raid_scope(body, TARGET)?,
                raid_type: if definition == 0 {
                    0
                } else {
                    self.raid_type(definition)?
                },
                detected,
            });
        }
        Ok(TableRows::RaidTargets(rows))
    }

    fn raid_equipment(&self, list: &[Instance], hour: i32) -> Result<TableRows> {
        let mut rows = Vec::new();
        for instance in list {
            let raid = &instance.raid;
            if !instance.end_known {
                return Err("unreadable native raid end date");
            }
            if !raid_equipment::recorded(raid, hour) {
                continue;
            }
            let pool = raid.pointer + EQUIPMENT;
            self.check(
                pool,
                equipment::EQUIPMENT_POOL,
                "invalid native raid equipment pool",
            )?;
            let items = self.array(pool, pool::ITEMS, entry::STRIDE)?;
            let allocations = self.array(pool, pool::ALLOCATIONS, allocation::STRIDE)?;
            let mut row = RaidEquipmentRow {
                reference_type: raid.reference_type,
                id: raid.id,
                phase: raid.phase,
                end_hour: raid.end_hour,
                nukes: instance.body.field(NUKES)?,
                ..Default::default()
            };
            for index in 0..items.count {
                let address = items
                    .element(index, entry::STRIDE)
                    .ok_or("invalid native raid variant address")?;
                let item = Block::<{ entry::STRIDE }>::read(self, address)?;
                let variant = item.pointer(entry::VARIANT)?;
                row.variants.push(if variant == 0 {
                    0
                } else {
                    self.variant(variant)?
                });
                row.amounts.push(item.field(entry::AMOUNT)?);
            }
            for index in 0..allocations.count {
                let address = allocations
                    .element(index, allocation::STRIDE)
                    .ok_or("invalid native raid allocation address")?;
                let item = Block::<{ allocation::STRIDE }>::read(self, address)?;
                let archetype = item.pointer(allocation::ARCHETYPE)?;
                self.check(
                    archetype,
                    equipment::EQUIPMENT_TYPE,
                    "invalid native raid archetype",
                )?;
                row.archetype_tokens
                    .push(self.field(archetype, cequipment_type::TOKEN)?);
                row.archetype_amounts.push(item.field(allocation::AMOUNT)?);
            }
            rows.push(row);
        }
        Ok(TableRows::RaidEquipment(rows))
    }
}
