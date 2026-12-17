
use engine_native_memory::{Memory, cpdx_array::Array, read, walk::Outcome};
use engine_native_parts::{cbuilding, cproduction_line};
use engine_native::{
    cprovince::buildings as cbuilding_status,
    ccountry,
    cproduction_status,
};
use crate::{cgeneral_production_line, crailway_production_line};
use engine_sites::Rva;

pub const VTABLE_RVA: Rva = Rva(0x029f_8268);

pub const RAILWAY_GUN_REPAIR_VTABLE_RVA: Rva = Rva(0x029f_8938);

pub const REFERENCE_TYPE_ID: u32 = 59;
pub const BUILDING: usize = 0x78;
pub const REPAIR_LEVELS_REMAINING: usize = 0x80;
pub const LINKED_LINE: usize = 0x98;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub id: u64,
    pub country: u32,
    pub queue_ordinal: u32,
    pub active_factories: i32,
    pub cost: i64,
    pub speed: i64,
    pub produced: i64,
    pub priority: i32,
    pub amount: i32,
    pub created_hour: i32,
    pub building_type: u32,
    pub target_flags: u32,
    pub target_location: u32,
    pub target_state: u32,
    pub target_country: u32,
    pub repair_levels: i32,
}

pub struct Buffers<'a> {
    pub buildings: &'a mut Vec<Row>,
    pub railways: &'a mut Vec<crailway_production_line::Row>,
    pub route_provinces: &'a mut Vec<u32>,
}

pub struct BuffersBuffer<'a> {
    pub buildings: engine_native_memory::walk::Buffer<'a, Row>,
    pub railways: engine_native_memory::walk::Buffer<'a, crailway_production_line::Row>,
    pub route_provinces: engine_native_memory::walk::Buffer<'a, u32>,
}

impl<'a> From<Buffers<'a>> for BuffersBuffer<'a> {
    fn from(value: Buffers<'a>) -> Self {
        Self {
            buildings: engine_native_memory::walk::Buffer::Growing(value.buildings),
            railways: engine_native_memory::walk::Buffer::Growing(value.railways),
            route_provinces: engine_native_memory::walk::Buffer::Growing(value.route_provinces),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Walk {
    pub buildings: Outcome,
    pub railways: Outcome,
    pub route_len: usize,
    pub required_route_len: usize,
}

#[derive(Default)]
struct Census {
    len: usize,
    omitted: u32,
    failure: Option<&'static str>,
}

impl Census {
    fn outcome(&self) -> Outcome {
        if let Some(reason) = self.failure {
            Outcome::Unavailable { reason }
        } else if self.omitted != 0 {
            Outcome::Truncated {
                len: self.len,
                unread_rows: self.omitted,
            }
        } else {
            Outcome::Rows { len: self.len }
        }
    }
    fn omit(&mut self) -> Result<(), &'static str> {
        self.omitted = self
            .omitted
            .checked_add(1)
            .ok_or("construction omitted row count overflow")?;
        Ok(())
    }
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    buffers: Buffers<'_>,
) -> Walk {
    walk_buffer(memory, base, game_state, buffers.into())
}

pub fn count(memory: &impl Memory, base: usize, game_state: usize) -> Walk {
    walk_buffer(
        memory,
        base,
        game_state,
        BuffersBuffer {
            buildings: engine_native_memory::walk::Buffer::Count,
            railways: engine_native_memory::walk::Buffer::Count,
            route_provinces: engine_native_memory::walk::Buffer::Count,
        },
    )
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut buffers: BuffersBuffer<'_>,
) -> Walk {
    let mut buildings = Census::default();
    let mut railways = Census::default();
    let mut route_len = 0_usize;
    let mut required_route_len = 0_usize;
    let result = (|| {
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        let locations = cbuilding_status::Locations::new(memory, game_state);
        let building_vtable =
            engine_sites::at(base, VTABLE_RVA).ok_or("module address overflow")? as u64;
        let railway_vtable = engine_sites::at(base, crailway_production_line::VTABLE_RVA)
            .ok_or("module address overflow")? as u64;
        let repair_vtable = engine_sites::at(base, RAILWAY_GUN_REPAIR_VTABLE_RVA)
            .ok_or("module address overflow")? as u64;
        for slot in 1..countries.count() {
            let Some(country) = countries.at(slot)? else {
                continue;
            };
            let manager = country
                .pointer
                .checked_add(ccountry::PRODUCTION_STATUS)
                .and_then(|p| read::<u64>(memory, p))
                .and_then(|p| usize::try_from(p).ok())
                .filter(|&p| p != 0)
                .ok_or("construction production status unreadable or null")?;
            if manager
                .checked_add(cproduction_status::COUNTRY)
                .and_then(|p| read::<u64>(memory, p))
                != Some(country.pointer as u64)
            {
                return Err("construction production status country backlink mismatch");
            }
            let lines = manager
                .checked_add(cproduction_status::CONSTRUCTION_LINES)
                .and_then(|p| Array::read(memory, p, 8))
                .ok_or("construction queue unreadable or invalid")?;
            for ordinal in 0..lines.count {
                let pointer = lines
                    .element(ordinal, 8)
                    .and_then(|p| read::<u64>(memory, p))
                    .and_then(|p| usize::try_from(p).ok())
                    .filter(|&p| p != 0)
                    .ok_or("construction line pointer unreadable or null")?;
                let vtable =
                    read::<u64>(memory, pointer).ok_or("construction line vtable unreadable")?;
                if vtable == building_vtable {
                    if buildings.failure.is_some() {
                        continue;
                    }
                    buffers.buildings.ensure(
                        buildings
                            .len
                            .checked_add(1)
                            .ok_or("construction row count overflow")?,
                    )?;
                    if buildings.len == buffers.buildings.len() {
                        buildings.omit()?;
                        continue;
                    }
                    let parsed =
                        locations
                            .as_ref()
                            .map_err(|&reason| reason)
                            .and_then(|locations| {
                                building_row(
                                    memory, base, pointer, manager, country.id, ordinal, locations,
                                )
                            });
                    match parsed {
                        Ok(row) => {
                            buffers.buildings[buildings.len] = row;
                            buildings.len += 1;
                        }
                        Err(reason) => buildings.failure = Some(reason),
                    }
                } else if vtable == railway_vtable {
                    if railways.failure.is_some() {
                        continue;
                    }
                    let route = match crailway_production_line::route(memory, pointer) {
                        Ok(route) => route,
                        Err(reason) => {
                            railways.failure = Some(reason);
                            continue;
                        }
                    };
                    required_route_len = required_route_len
                        .checked_add(route.count as usize)
                        .ok_or("railway route capacity count overflow")?;
                    buffers.railways.ensure(
                        railways
                            .len
                            .checked_add(1)
                            .ok_or("railway row count overflow")?,
                    )?;
                    buffers.route_provinces.ensure(required_route_len)?;
                    if railways.len == buffers.railways.len()
                        || route.count as usize > buffers.route_provinces.len() - route_len
                    {
                        railways.omit()?;
                        continue;
                    }
                    let parsed = (|| {
                        let common = common(memory, pointer, manager)?;
                        let mut row = crailway_production_line::Row {
                            id: common.id,
                            country: country.id,
                            queue_ordinal: ordinal,
                            active_factories: common.active_factories,
                            cost: common.cost,
                            speed: common.speed,
                            produced: common.produced,
                            priority: common.priority,
                            amount: common.amount,
                            created_hour: common.created_hour,
                            route_start: route_len,
                            route_len: route.count as usize,
                            ..crailway_production_line::Row::default()
                        };
                        crailway_production_line::fields(memory, pointer, &mut row)?;
                        for index in 0..route.count {
                            buffers.route_provinces[route_len + index as usize] =
                                crailway_production_line::route_province(memory, route, index)?;
                        }
                        Ok(row)
                    })();
                    match parsed {
                        Ok(row) => {
                            route_len += row.route_len;
                            buffers.railways[railways.len] = row;
                            railways.len += 1;
                        }
                        Err(reason) => railways.failure = Some(reason),
                    }
                } else if vtable != repair_vtable {
                    return Err("unsupported construction line vtable");
                }
            }
        }
        Ok(())
    })();
    if let Err(reason) = result {
        buildings.failure = Some(reason);
        railways.failure = Some(reason);
    }
    Walk {
        buildings: buildings.outcome(),
        railways: railways.outcome(),
        route_len: if railways.failure.is_some() {
            0
        } else {
            route_len
        },
        required_route_len,
    }
}

pub const KIND_BUILDING: u8 = 0;
pub const KIND_RAILWAY: u8 = 1;
pub const KIND_RAILWAY_GUN_REPAIR: u8 = 2;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct FactoryUse {
    pub kind: u8,
    pub building_type: u32,
    pub repairing: bool,
    pub factories: i32,
}

pub fn factory_use(
    memory: &impl Memory,
    base: usize,
    manager: usize,
    output: &mut Vec<FactoryUse>,
) -> Result<(), &'static str> {
    output.clear();
    let candidates = [VTABLE_RVA, crailway_production_line::VTABLE_RVA, RAILWAY_GUN_REPAIR_VTABLE_RVA];
    let lines = manager
        .checked_add(cproduction_status::CONSTRUCTION_LINES)
        .and_then(|p| Array::read(memory, p, 8))
        .ok_or("construction queue unreadable or invalid")?;
    for ordinal in 0..lines.count {
        let pointer = lines
            .element(ordinal, 8)
            .and_then(|p| read::<u64>(memory, p))
            .and_then(|p| usize::try_from(p).ok())
            .filter(|&p| p != 0)
            .ok_or("construction line pointer unreadable or null")?;
        let at = |offset| pointer.checked_add(offset).ok_or("construction line address overflow");
        let (mut vtable, mut factories, mut owner) = ([0; 8], [0; 8], [0; 8]);
        if memory.copy_scattered(
            [pointer, at(cproduction_line::ACTIVE_FACTORIES)?, at(cproduction_line::PRODUCTION_STATUS)?],
            &mut [&mut vtable, &mut factories, &mut owner],
        ) != 3
        {
            return Err("construction line factories unreadable");
        }
        check_status(u64::from_le_bytes(owner), manager)?;
        let (active, damaged) = (i32::from_le_bytes(factories[..4].try_into().unwrap()), i32::from_le_bytes(factories[4..].try_into().unwrap()));
        if active < 0 || damaged < 0 {
            return Err("construction line factory count is negative");
        }
        let factories = active.checked_add(damaged).ok_or("construction factory count overflow")?;
        if factories == 0 {
            continue;
        }
        let vtable = usize::try_from(u64::from_le_bytes(vtable)).map_err(|_| "unsupported construction line vtable")?;
        let entry = match engine_sites::which(base, vtable, &candidates) {
            Some(VTABLE_RVA) => {
                let mut target = [0; 8];
                let mut repair = [0; 4];
                if memory.copy_scattered([at(BUILDING)?, at(REPAIR_LEVELS_REMAINING)?], &mut [&mut target, &mut repair]) != 2 {
                    return Err("construction building target unreadable or null");
                }
                let target = usize::try_from(u64::from_le_bytes(target)).ok().filter(|&p| p != 0).ok_or("construction building target unreadable or null")?;
                let expected = engine_sites::at(base, cbuilding::VTABLE_RVA).ok_or("module address overflow")? as u64;
                if read::<u64>(memory, target) != Some(expected) {
                    return Err("construction building target vtable mismatch");
                }
                let building_type = target.checked_add(cbuilding::TYPE_ID).and_then(|p| read::<u32>(memory, p)).ok_or("construction building type unreadable")?;
                FactoryUse { kind: KIND_BUILDING, building_type, repairing: i32::from_le_bytes(repair) > 0, factories }
            }
            Some(crailway_production_line::VTABLE_RVA) => FactoryUse { kind: KIND_RAILWAY, factories, ..FactoryUse::default() },
            Some(RAILWAY_GUN_REPAIR_VTABLE_RVA) => FactoryUse { kind: KIND_RAILWAY_GUN_REPAIR, repairing: true, factories, ..FactoryUse::default() },
            _ => return Err("unsupported construction line vtable"),
        };
        match output.iter_mut().find(|held| (held.kind, held.building_type, held.repairing) == (entry.kind, entry.building_type, entry.repairing)) {
            Some(held) => held.factories = held.factories.checked_add(factories).ok_or("construction factory count overflow")?,
            None => {
                engine_allocation::reserve(output, 1).map_err(|_| "construction factory allocation failed")?;
                output.push(entry);
            }
        }
    }
    Ok(())
}

#[derive(Default)]
struct Common {
    id: u64,
    active_factories: i32,
    cost: i64,
    speed: i64,
    produced: i64,
    priority: i32,
    amount: i32,
    created_hour: i32,
}

pub(crate) fn check_status(status: u64, manager: usize) -> Result<(), &'static str> {
    if status != manager as u64 {
        return Err("construction line production status backlink mismatch");
    }
    Ok(())
}

pub(crate) fn owning_country(
    memory: &impl Memory,
    base: usize,
    status: u64,
) -> Result<u32, &'static str> {
    let pointer = usize::try_from(status).map_err(|_| "construction production status overflow")?;
    let country = cproduction_status::country_pointer(memory, base, pointer)?;
    let vtable = engine_sites::at(base, ccountry::VTABLE_RVA).ok_or("module address overflow")?;
    let id = ccountry::identity(memory, country, vtable)?;
    if id == 0 {
        return Err("production country id is zero");
    }
    check_status(status, cproduction_status::pointer(memory, country)?)?;
    Ok(id)
}

fn common(memory: &impl Memory, pointer: usize, manager: usize) -> Result<Common, &'static str> {
    let at = |offset| {
        pointer
            .checked_add(offset)
            .ok_or("construction line address overflow")
    };
    let mut id = [0; 8];
    let mut factories = [0; 4];
    let mut fixed = [0; 24];
    let mut counts = [0; 8];
    let mut date = [0; 4];
    let mut owner = [0; 8];
    if memory.copy_scattered(
        [
            at(cproduction_line::REFERENCE_TYPE)?,
            at(cproduction_line::ACTIVE_FACTORIES)?,
            at(cproduction_line::COST)?,
            at(cproduction_line::PRIORITY)?,
            at(cgeneral_production_line::CREATED_DATE)?,
            at(cproduction_line::PRODUCTION_STATUS)?,
        ],
        &mut [
            &mut id,
            &mut factories,
            &mut fixed,
            &mut counts,
            &mut date,
            &mut owner,
        ],
    ) != 6
    {
        return Err("construction line common fields unreadable");
    }
    check_status(u64::from_le_bytes(owner), manager)?;
    let id = u64::from_le_bytes(id);
    if id == 0 {
        return Err("construction line handle is zero");
    }
    Ok(Common {
        id,
        active_factories: i32::from_le_bytes(factories),
        cost: i64::from_le_bytes(fixed[..8].try_into().unwrap()),
        speed: i64::from_le_bytes(fixed[8..16].try_into().unwrap()),
        produced: i64::from_le_bytes(fixed[16..].try_into().unwrap()),
        priority: i32::from_le_bytes(counts[..4].try_into().unwrap()),
        amount: i32::from_le_bytes(counts[4..].try_into().unwrap()),
        created_hour: i32::from_le_bytes(date),
    })
}

fn building_row(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
    manager: usize,
    country: u32,
    queue_ordinal: u32,
    locations: &cbuilding_status::Locations,
) -> Result<Row, &'static str> {
    let common = common(memory, pointer, manager)?;
    let target = pointer
        .checked_add(BUILDING)
        .and_then(|p| read::<u64>(memory, p))
        .ok_or("construction building target unreadable or null")?;
    let target = target_fields(memory, base, target, locations)?;
    let repair_levels = pointer
        .checked_add(REPAIR_LEVELS_REMAINING)
        .and_then(|p| read::<i32>(memory, p))
        .ok_or("construction repair level count unreadable")?;
    Ok(Row {
        id: common.id,
        country,
        queue_ordinal,
        active_factories: common.active_factories,
        cost: common.cost,
        speed: common.speed,
        produced: common.produced,
        priority: common.priority,
        amount: common.amount,
        created_hour: common.created_hour,
        building_type: target.building_type,
        target_flags: target.identity.flags,
        target_location: target.identity.location,
        target_state: target.state,
        target_country: target.identity.country,
        repair_levels,
    })
}

pub(crate) struct Target {
    pub building_type: u32,
    pub identity: cbuilding_status::Identity,
    pub state: u32,
}

pub(crate) fn target_fields(
    memory: &impl Memory,
    base: usize,
    target: u64,
    locations: &cbuilding_status::Locations,
) -> Result<Target, &'static str> {
    let target = usize::try_from(target)
        .ok()
        .filter(|&p| p != 0)
        .ok_or("construction building target unreadable or null")?;
    let expected =
        engine_sites::at(base, cbuilding::VTABLE_RVA).ok_or("module address overflow")? as u64;
    if read::<u64>(memory, target) != Some(expected) {
        return Err("construction building target vtable mismatch");
    }
    let status = target
        .checked_add(cbuilding::BUILDING_STATUS)
        .and_then(|p| read::<u64>(memory, p))
        .and_then(|p| usize::try_from(p).ok())
        .filter(|&p| p != 0)
        .ok_or("construction building status unreadable or null")?;
    let (identity, state) = locations.resolve(memory, base, status)?;
    let building_type = target
        .checked_add(cbuilding::TYPE_ID)
        .and_then(|p| read::<u32>(memory, p))
        .ok_or("construction building type unreadable")?;
    Ok(Target {
        building_type,
        identity,
        state,
    })
}
