pub(in crate::native::game) mod output;

use super::super::{
    BUILDING_STATUS, COUNTRY_PRODUCTION, Country, PROVINCE, STATE, STATE_BUILDINGS, Snapshot,
    cores::words,
};
use super::{BUILDING, Block, Game, OWNER, Result, buildings, cbuilding};
use engine_native::{cgame_state, cproduction_status, cprovince};
use engine_native_memory::cpdx_array::Array;
use engine_native_parts::cproduction_line as line;
use engine_production::{
    cbuilding_production_line as building, cgeneral_production_line, crailway_production_line,
};
use engine_sites::Rva;
use replay_data::{
    cadence,
    rows::{
        BuildingConstructionRow, ConstructionFactoryUse, RailwayConstructionRow, TableId, TableRows,
    },
};

pub(in crate::native::game) const BUILDING_LINE: Rva = Rva(0x43b0200);
const RAIL_LINE: Rva = Rva(0x449b560);
const GUN_REPAIR_LINE: Rva = Rva(0x449b438);
const ACTIVE_FACTORIES: usize = 0x14;
const DAMAGED_FACTORIES: usize = 0x18;
const BASE_LEVEL: usize = 0x74;
const TARGET_LEVEL: usize = 0x78;
const CANCELLED: usize = 0x7c;
const ROUTE: usize = 0x80;
const CURRENT_SEGMENT: usize = 0x98;
const REMAINING_COST: usize = 0xa0;
const STATE_ID: usize = 0x48;
const PROVINCE_STATE: usize = 0xe0;
const PROVINCE_BUILDINGS: usize = 0x1b0;

type Line = Block<{ cgeneral_production_line::CREATED_DATE + 4 }>;

pub(in crate::native::game) struct Locations {
    pub(in crate::native::game) states: Array,
    pub(in crate::native::game) provinces: Array,
}

impl Locations {
    pub(in crate::native::game) fn target(
        &self,
        game: &Game,
        status: usize,
    ) -> Result<(buildings::Identity, u32)> {
        let header = Block::<{ buildings::COUNTRY + 4 }>::read(game, status)?;
        if header.pointer(0)? != game.site(BUILDING_STATUS)? {
            return Err("native construction building status type mismatch");
        }
        let identity = buildings::Identity {
            flags: header.field(buildings::FLAGS)?,
            location: header.field(buildings::ID)?,
            country: header.field(buildings::COUNTRY)?,
        };
        let province = identity.flags & buildings::PROVINCE_FLAG != 0;
        let (roster, class, id, buildings) = if province {
            (self.provinces, PROVINCE, cprovince::ID, PROVINCE_BUILDINGS)
        } else {
            (self.states, STATE, STATE_ID, STATE_BUILDINGS)
        };
        let slot = roster
            .element(identity.location, 8)
            .ok_or("native construction target outside map")?;
        let pointer = game.pointer(slot, 0)?;
        game.check(pointer, class, "native construction target type mismatch")?;
        if identity.location == 0
            || game.field::<u32>(pointer, id)? != identity.location
            || pointer + buildings != status
        {
            return Err("native construction target location mismatch");
        }
        let state = if !province {
            identity.location
        } else {
            let state = game.pointer(pointer, PROVINCE_STATE)?;
            if state == 0 {
                return Ok((identity, 0));
            }
            game.check(
                state,
                STATE,
                "native construction province state type mismatch",
            )?;
            let id = game.field(state, STATE_ID)?;
            let slot = self
                .states
                .element(id, 8)
                .ok_or("native construction state outside map")?;
            if id == 0 || game.pointer(slot, 0)? != state {
                return Err("native construction province state mismatch");
            }
            id
        };
        Ok((identity, state))
    }
}

impl Game {
    fn construction_line(&self, status: usize, pointer: usize) -> Result<(Line, u8)> {
        let body = Line::read(self, pointer)?;
        if body.pointer(line::PRODUCTION_STATUS)? != status
            || body.field::<u64>(line::REFERENCE_TYPE)? == 0
        {
            return Err("native construction line identity or production status mismatch");
        }
        let class = body.pointer(0)?;
        let kind = if class == self.site(BUILDING_LINE)? {
            building::KIND_BUILDING
        } else if class == self.site(RAIL_LINE)? {
            building::KIND_RAILWAY
        } else if class == self.site(GUN_REPAIR_LINE)? {
            building::KIND_RAILWAY_GUN_REPAIR
        } else {
            return Err("unsupported native construction line type");
        };
        Ok((body, kind))
    }

    fn construction_building(&self, line: usize) -> Result<(u32, usize, i32)> {
        let target = self.pointer(line, building::BUILDING)?;
        let body = Block::<{ OWNER + 8 }>::read(self, target)?;
        if body.pointer(0)? != self.site(BUILDING)? {
            return Err("native construction building type mismatch");
        }
        Ok((
            body.field(cbuilding::TYPE_ID)?,
            body.pointer(OWNER)?,
            self.field(line, building::REPAIR_LEVELS_REMAINING)?,
        ))
    }

    pub(in super::super) fn construction_factory_use(
        &self,
        status: usize,
    ) -> Result<Vec<ConstructionFactoryUse>> {
        let mut uses: Vec<ConstructionFactoryUse> = Vec::new();
        for pointer in self.pointers(status, cproduction_status::CONSTRUCTION_LINES)? {
            let (body, kind) = self.construction_line(status, pointer)?;
            let active = body.field::<i32>(ACTIVE_FACTORIES)?;
            let damaged = body.field::<i32>(DAMAGED_FACTORIES)?;
            if active < 0 || damaged < 0 {
                return Err("negative native construction factory count");
            }
            let factories = active
                .checked_add(damaged)
                .ok_or("native construction factory count overflow")?;
            if factories == 0 {
                continue;
            }
            let (building_type, repairing) = if kind == building::KIND_BUILDING {
                let (building_type, _, levels) = self.construction_building(pointer)?;
                (building_type, levels > 0)
            } else {
                (0, kind == building::KIND_RAILWAY_GUN_REPAIR)
            };
            if let Some(entry) = uses.iter_mut().find(|entry| {
                (entry.kind, entry.building_type, entry.repairing)
                    == (kind, building_type, repairing)
            }) {
                entry.factories = entry
                    .factories
                    .checked_add(factories)
                    .ok_or("native construction factory count overflow")?;
            } else {
                uses.push(ConstructionFactoryUse {
                    kind,
                    building_type,
                    repairing,
                    factories,
                });
            }
        }
        Ok(uses)
    }

    pub(in super::super) fn construction(
        &self,
        state: usize,
        countries: &[Country],
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        let tables = [TableId::BuildingConstruction, TableId::RailwayConstruction];
        if !cadence::should_walk(tables[0], hour, full) {
            snapshot.group(tables, Err(cadence::SKIPPED_REASON));
            return;
        }
        snapshot.group(tables, self.construction_queues(state, countries));
    }

    fn construction_queues(&self, state: usize, countries: &[Country]) -> Result<[TableRows; 2]> {
        let locations = Locations {
            states: self.array(state, cgame_state::STATES, 8)?,
            provinces: self.array(state, cgame_state::PROVINCES, 8)?,
        };
        let mut buildings = Vec::new();
        let mut railways = Vec::new();
        for country in countries {
            let status = self.pointer(country.pointer, COUNTRY_PRODUCTION)?;
            if self.pointer(status, cproduction_status::COUNTRY)? != country.pointer {
                return Err("native construction country mismatch");
            }
            for (ordinal, pointer) in self
                .pointers(status, cproduction_status::CONSTRUCTION_LINES)?
                .into_iter()
                .enumerate()
            {
                let (body, kind) = self.construction_line(status, pointer)?;
                if kind == building::KIND_RAILWAY_GUN_REPAIR {
                    continue;
                }
                let country = country.id;
                let queue_ordinal = ordinal as u32;
                let id = body.field(line::REFERENCE_TYPE)?;
                let active_factories = body.field(ACTIVE_FACTORIES)?;
                let cost = body.field(line::COST)?;
                let speed = body.field(line::SPEED)?;
                let produced = body.field(line::PRODUCED)?;
                let priority = body.field(line::PRIORITY)?;
                let amount = body.field(line::AMOUNT)?;
                let created_hour = body.field(cgeneral_production_line::CREATED_DATE)?;
                if kind == building::KIND_BUILDING {
                    let (building_type, status, repair_levels) =
                        self.construction_building(pointer)?;
                    let (target, target_state) = locations.target(self, status)?;
                    buildings.push(BuildingConstructionRow {
                        id,
                        country,
                        queue_ordinal,
                        active_factories,
                        cost,
                        speed,
                        produced,
                        priority,
                        amount,
                        created_hour,
                        building_type,
                        repair_levels,
                        target_state,
                        target_flags: target.flags,
                        target_location: target.location,
                        target_country: target.country,
                    });
                } else {
                    let route = self.array(
                        pointer,
                        ROUTE,
                        crailway_production_line::ROUTE_PROVINCE_STRIDE,
                    )?;
                    let cancelled = self.field::<u8>(pointer, CANCELLED)?;
                    if cancelled > 1 {
                        return Err("invalid native railway construction flag");
                    }
                    railways.push(RailwayConstructionRow {
                        id,
                        country,
                        queue_ordinal,
                        active_factories,
                        cost,
                        speed,
                        produced,
                        priority,
                        amount,
                        created_hour,
                        cancelled,
                        base_level: self.field(pointer, BASE_LEVEL)?,
                        target_level: self.field(pointer, TARGET_LEVEL)?,
                        current_segment: self.field(pointer, CURRENT_SEGMENT)?,
                        remaining_cost: self.field(pointer, REMAINING_COST)?,
                        route: words(self, route)?,
                    });
                }
            }
        }
        buildings.sort_unstable_by_key(|row| row.id);
        railways.sort_unstable_by_key(|row| row.id);
        if buildings.windows(2).any(|w| w[0].id == w[1].id)
            || railways.windows(2).any(|w| w[0].id == w[1].id)
        {
            return Err("duplicate native construction line");
        }
        Ok([
            TableRows::BuildingConstruction(buildings),
            TableRows::RailwayConstruction(railways),
        ])
    }
}
