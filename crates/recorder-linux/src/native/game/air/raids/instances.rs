mod speed;
mod tooltip;

use super::{Array, Block, Game, RaidParent, Result, Snapshot, TableId, TableRows, country};
use crate::native::game::{
    DATE, PERSISTENT_DATE, air::RAID, cores::words, equipment, pointer_value,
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
const SHIP: usize = source::SHIP_REFERENCE_TYPE;
const EQUIPMENT: usize = 0x108;
const NUKES: usize = 0x148;
const DETECTED: usize = 0x188;
const END_DATE: usize = 0x190;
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
                if body.pointer(0)? != self.site(RAID)? {
                    return Err("native raid instance type mismatch");
                }
                raid::validate(reference_type, id, phase, outcome)?;
                let end = raid::end_hour(
                    body.field(END_DATE).ok(),
                    self.image.at(DATE),
                    self.image.at(PERSISTENT_DATE),
                );
                instances.push(Instance {
                    raid: Raid {
                        pointer,
                        reference_type,
                        id,
                        phase,
                        outcome,
                        end_hour: end.ok().flatten(),
                    },
                    parent_slot: parent.slot,
                    ordinal: ordinal as u32,
                    end_known: end.is_ok(),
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
            let completion = raid::completion_country(body.field(COMPLETION_COUNTRY).ok(), |id| {
                let slot = self.air_slot(links, id)?;
                Ok((slot > 0).then_some(slot))
            });
            if completion.is_ok() {
                completion_recorded |= RaidRow::COMPLETION_COUNTRY_RECORDED;
            }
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
                completion_country: completion.ok().flatten(),
                completion_recorded,
            });
        }
        Ok(TableRows::Raids(rows))
    }

    fn raid_source(&self, body: &Body, links: Array) -> Result<RaidSource> {
        let source = source::decode(
            body.field(SOURCE + source::KIND_PRESENT)?,
            body.field(SOURCE + source::PROVINCE)?,
            || body.field(SOURCE + source::KIND).ok(),
            |country| {
                if country > 0 && self.air_slot(links, country as u32)? == 0 {
                    return Err("unlinked native raid source country");
                }
                Ok(())
            },
            |pointer| self.raid_province(pointer),
        )?;
        Ok(RaidSource {
            kind: source.kind,
            kind_present: source.kind_present,
            country: source.country,
            province: source.province,
            ship_reference_type: source.ship_reference_type,
            ship_reference_id: source.ship_reference_id,
            building_type: source.building_type,
            building_location: source.building_location,
            building_country: source.building_country,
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
            let (items, allocations) = raid_equipment::pool_arrays(self, pool)?;
            let mut row = RaidEquipmentRow {
                reference_type: raid.reference_type,
                id: raid.id,
                phase: raid.phase,
                end_hour: raid.end_hour,
                nukes: instance.body.field(NUKES)?,
                ..Default::default()
            };
            for index in 0..items.count {
                let (pointer, amount) = raid_equipment::item(self, items, index)?;
                let variant = pointer_value(pointer)?;
                row.variants.push(if variant == 0 {
                    0
                } else {
                    self.variant(variant)?
                });
                row.amounts.push(amount);
            }
            for index in 0..allocations.count {
                let (token, amount) = raid_equipment::archetype(
                    self,
                    allocations,
                    index,
                    self.site(equipment::EQUIPMENT_TYPE)?,
                )?;
                row.archetype_tokens.push(token);
                row.archetype_amounts.push(amount);
            }
            rows.push(row);
        }
        Ok(TableRows::RaidEquipment(rows))
    }
}
