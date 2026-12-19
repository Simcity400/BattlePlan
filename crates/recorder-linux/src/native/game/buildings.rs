pub(super) mod construction;
mod infrastructure;

pub(super) use infrastructure::{Definition, Map, State};

use super::{BUILDING, BUILDING_TEMPLATE, Block, Game, Result, cores::words};
use engine_native::{cbuilding, cprovince::buildings};
use engine_native_memory::cpdx_array::Array;
use engine_native_parts::cbuilding_template;
use replay_data::rows::BuildingRow;
use std::collections::HashMap;

pub(super) const OWNER: usize = 0x1b8;
pub(super) const TEMPLATE: usize = 0x1c0;
pub(super) const TEMPLATE_ORDINAL: usize = 0x2b8;
pub(super) const FORT_WEIGHT: usize = 0x2e0;

struct Template {
    building_type: u32,
    ordinal: u32,
    fort_weight: i32,
}

#[derive(Default)]
pub(super) struct Buildings {
    pub rows: Vec<BuildingRow>,
    templates: HashMap<usize, Template>,
}

impl Buildings {
    pub fn location<const N: usize>(
        &mut self,
        game: &Game,
        body: &Block<N>,
        offset: usize,
        status: usize,
        province: bool,
    ) -> Result<i32> {
        let flags = body.field::<u32>(offset + buildings::FLAGS)?;
        if (flags & buildings::PROVINCE_FLAG != 0) != province {
            return Err("native building location scope mismatch");
        }
        let location = body.field(offset + buildings::ID)?;
        let country = body.field(offset + buildings::COUNTRY)?;
        let roster = |field, stride| {
            Array::from_header(body.field(offset + field)?, stride)
                .ok_or("invalid native building roster")
        };
        let all = roster(buildings::BUILDINGS, 8)?;
        let active = roster(buildings::ACTIVE_BUILDINGS, 8)?;
        if all.count == 0 && active.count == 0 {
            return Ok(0);
        }
        let indices = words(game, roster(buildings::BUILDING_INDICES, 4)?)?;
        let mut active = game.read_slots(active)?.into_iter().peekable();
        let start = self.rows.len();
        let mut fort = 0_i32;
        for (ordinal, pointer) in game.read_slots(all)?.into_iter().enumerate() {
            let building = Block::<{ TEMPLATE + 8 }>::read(game, pointer)?;
            if building.pointer(0)? != game.site(BUILDING)? || building.pointer(OWNER)? != status {
                return Err("native building owner or type mismatch");
            }
            let template = building.pointer(TEMPLATE)?;
            let definition = match self.templates.entry(template) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    let definition = Block::<{ FORT_WEIGHT + 4 }>::read(game, template)?;
                    if definition.pointer(0)? != game.site(BUILDING_TEMPLATE)? {
                        return Err("native building template type mismatch");
                    }
                    entry.insert(Template {
                        building_type: definition.field(cbuilding_template::TYPE_ID)?,
                        ordinal: definition.field(TEMPLATE_ORDINAL)?,
                        fort_weight: definition.field(FORT_WEIGHT)?,
                    })
                }
            };
            if building.field::<u32>(cbuilding::TYPE_ID)? != definition.building_type
                || indices.get(definition.ordinal as usize).copied() != Some(ordinal as u32)
            {
                return Err("native building template or index mismatch");
            }
            let healthy_level = building.field::<i16>(cbuilding::HEALTHY_LEVEL)?;
            let is_active = active.next_if_eq(&pointer).is_some();
            if province && is_active {
                fort = fort
                    .wrapping_add(i32::from(healthy_level).wrapping_mul(definition.fort_weight));
            }
            self.rows.push(BuildingRow {
                location,
                building_type: definition.building_type,
                ordinal: ordinal as u32,
                status_flags: flags,
                country,
                level: building.field(cbuilding::LEVEL)?,
                healthy_level,
                partial_health: building.field(cbuilding::PARTIAL_HEALTH)?,
                active: is_active,
            });
        }
        if active.next().is_some() {
            return Err("native active buildings are not an ordered subset of the roster");
        }
        let rows = &mut self.rows[start..];
        rows.sort_unstable_by_key(|row| row.building_type);
        if rows
            .windows(2)
            .any(|pair| pair[0].building_type == pair[1].building_type)
        {
            return Err("duplicate native building type in location");
        }
        Ok(fort)
    }
}
