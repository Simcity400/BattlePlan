
use engine_native_memory::{Memory, cpdx_array::Array, read};
use crate::{
    cbuilding_production_line,
    cgeneral_production_line,
    crailway_production_line,
};
use engine_native::{cprovince::buildings as cbuilding_status, cgame_state};
use engine_native_parts::{cbuilding, cproduction_line};
use engine_sites::Rva;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    pub country: u32,
    pub building_type: u32,
    pub target_flags: u32,
    pub target_location: u32,
    pub target_state: u32,
    pub target_country: u32,
    pub route_first: Option<u32>,
    pub route_last: Option<u32>,
}

fn identity(
    memory: &impl Memory,
    base: usize,
    line: usize,
    railway: bool,
    status: u64,
    building: u64,
    game_state: Option<usize>,
) -> Result<Identity, &'static str> {
    let country = cbuilding_production_line::owning_country(memory, base, status)?;
    let mut result = Identity {
        country,
        ..Identity::default()
    };
    if railway {
        let route = crailway_production_line::route(memory, line)?;
        let endpoint = |index| crailway_production_line::route_province(memory, route, index);
        if route.count != 0 {
            result.route_first = Some(endpoint(0)?);
            result.route_last = if route.count == 1 {
                result.route_first
            } else {
                Some(endpoint(route.count - 1)?)
            };
        }
    } else {
        let state = game_state
            .or_else(|| {
                engine_sites::at(base, cgame_state::SINGLETON_RVA)
                    .and_then(|p| read::<u64>(memory, p))
                    .and_then(|p| usize::try_from(p).ok())
                    .filter(|&p| p != 0)
            })
            .ok_or("construction output game state unreadable or null")?;
        let locations = cbuilding_status::Locations::new(memory, state)?;
        let target = cbuilding_production_line::target_fields(memory, base, building, &locations)?;
        result.building_type = target.building_type;
        result.target_flags = target.identity.flags;
        result.target_location = target.identity.location;
        result.target_state = target.state;
        result.target_country = target.identity.country;
    }
    Ok(result)
}

fn building_identity(
    memory: &impl Memory,
    base: usize,
    line: usize,
    game_state: Option<usize>,
) -> Option<Identity> {
    let mut status = [0; 8];
    let mut building = [0; 8];
    if memory.copy_scattered(
        [
            line.checked_add(cproduction_line::PRODUCTION_STATUS)?,
            line.checked_add(cbuilding_production_line::BUILDING)?,
        ],
        &mut [&mut status, &mut building],
    ) != 2
    {
        return None;
    }
    identity(
        memory,
        base,
        line,
        false,
        u64::from_le_bytes(status),
        u64::from_le_bytes(building),
        game_state,
    )
    .ok()
}

pub fn events_per_pass(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
) -> Result<usize, &'static str> {
    let countries = engine_native::ccountry::Reader::new(memory, base, game_state)?;
    let mut events = 0_usize;
    let expected = |rva| {
        engine_sites::at(base, rva)
            .map(|address| address as u64)
            .ok_or("construction output module address overflow")
    };
    let building = expected(cbuilding_production_line::VTABLE_RVA)?;
    let railway = expected(crailway_production_line::VTABLE_RVA)?;
    let repair = expected(cbuilding_production_line::RAILWAY_GUN_REPAIR_VTABLE_RVA)?;
    for slot in 1..countries.count() {
        let Some(country) = countries.at(slot)? else {
            continue;
        };
        let status = engine_native::cproduction_status::manager(memory, base, country)?;
        let lines = status
            .checked_add(engine_native::cproduction_status::CONSTRUCTION_LINES)
            .and_then(|address| engine_native_memory::cpdx_array::Array::read(memory, address, 8))
            .ok_or("construction output sizing queue unreadable or invalid")?;
        for ordinal in 0..lines.count {
            let pointer = lines
                .element(ordinal, 8)
                .and_then(|address| read::<u64>(memory, address))
                .and_then(|pointer| usize::try_from(pointer).ok())
                .filter(|&pointer| pointer != 0)
                .ok_or("construction output sizing line unreadable or null")?;
            let vtable = read::<u64>(memory, pointer)
                .ok_or("construction output sizing line vtable unreadable")?;
            let demand = if vtable == building {
                5
            } else if vtable == railway {
                let edges = (crailway_production_line::route(memory, pointer)?.count as usize)
                    .saturating_sub(1);
                edges
                    .checked_add(1)
                    .ok_or("construction output railway event demand overflow")?
            } else if vtable == repair {
                0
            } else {
                return Err("construction output sizing line vtable unsupported");
            };
            events = events
                .checked_add(demand)
                .ok_or("construction output event demand overflow")?;
        }
    }
    Ok(events)
}

pub struct Site {
    pub name: &'static str,
    pub rva: Rva,
}

pub const BUILDING_SPEED: Site = Site {
    name: "building speed",
    rva: Rva(0x00ff_2540),
};
pub const BUILDING_SPEND_RETURN: Rva = Rva(0x00fe_edc7);

pub const BUILDING_COMPLETE: Site = Site {
    name: "building completion",
    rva: Rva(0x00ff_2640),
};

pub const BUILDING_RESET: Site = Site {
    name: "building count reset",
    rva: Rva(0x00fe_ea50),
};

pub fn count_reset(
    memory: &impl Memory,
    base: usize,
    line: usize,
) -> Result<(u64, i32, Option<Identity>), &'static str> {
    const UNSUPPORTED: &str = "construction count reset line vtable unreadable or unsupported";
    if line == 0 {
        return Err(UNSUPPORTED);
    }
    let expected = engine_sites::at(base, LINE_VTABLES[0]).ok_or(UNSUPPORTED)?;
    if read::<u64>(memory, line) != Some(expected as u64) {
        return Err(UNSUPPORTED);
    }
    let handle = line
        .checked_add(LINE_HANDLE)
        .and_then(|p| read::<u64>(memory, p))
        .ok_or("construction count reset handle unreadable")?;
    let count = line
        .checked_add(cproduction_line::AMOUNT)
        .and_then(|p| read::<i32>(memory, p))
        .ok_or("construction count reset amount unreadable")?;
    Ok((handle, count, building_identity(memory, base, line, None)))
}

pub const RAILWAY_COMPLETE: Site = Site {
    name: "railway completion",
    rva: Rva(0x01a9_58c0),
};

pub const COMPLETE_RETURN: Rva = Rva(0x00ed_861e);

pub const REMOVE_GENERAL_LINE: Site = Site {
    name: "linked building completion removal",
    rva: Rva(0x00ee_03b0),
};
pub const LINKED_COMPLETE_RETURN: Rva = Rva(0x00fe_f2ec);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Completion {
    pub line: u64,
    pub identity: Option<Identity>,
    pub hour: i32,
    pub cancelled: bool,
}

pub fn completion(
    memory: &impl Memory,
    base: usize,
    line: usize,
    railway: bool,
) -> Result<Completion, &'static str> {
    let mut bytes = [0; crailway_production_line::COMPLETION_FLAG + 1];
    let length = if railway {
        bytes.len()
    } else {
        LINE_HANDLE + 8
    };
    if line == 0 || !memory.copy(line, &mut bytes[..length]) {
        return Err("construction completion line unreadable");
    }
    let word = |offset| u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap());
    if engine_sites::at(base, LINE_VTABLES[usize::from(railway)]) != Some(word(0) as usize) {
        return Err("construction completion line vtable unsupported");
    }
    let handle = word(LINE_HANDLE);
    if handle == 0 {
        return Err("construction completion line handle is null");
    }
    let state = engine_sites::at(base, engine_native::cgame_state::SINGLETON_RVA)
        .and_then(|p| read::<u64>(memory, p))
        .and_then(|p| usize::try_from(p).ok())
        .filter(|p| *p != 0)
        .ok_or("construction completion game state unreadable")?;
    let hour = state
        .checked_add(engine_native::cgame_state::CURRENT_HOUR)
        .and_then(|p| read::<i32>(memory, p))
        .ok_or("construction completion hour unreadable")?;
    Ok(Completion {
        line: handle,
        identity: if railway {
            identity(
                memory,
                base,
                line,
                true,
                word(cproduction_line::PRODUCTION_STATUS),
                0,
                Some(state),
            )
            .ok()
        } else {
            building_identity(memory, base, line, Some(state))
        },
        hour,
        cancelled: railway && bytes[crailway_production_line::COMPLETION_FLAG] != 0,
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AdvanceLevels {
    pub line: u64,
    pub amount: i32,
    pub repair_levels: i32,
    pub level: i16,
    pub healthy_level: i16,
}

fn line_building(memory: &impl Memory, base: usize, line: usize) -> Result<([u8; REPAIR_LEVELS + 4], usize), &'static str> {
    let mut bytes = [0; REPAIR_LEVELS + 4];
    if line == 0 || !memory.copy(line, &mut bytes) {
        return Err("construction advance line unreadable");
    }
    let word = |offset: usize| u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap());
    if engine_sites::at(base, LINE_VTABLES[0]) != Some(word(0) as usize) {
        return Err("construction advance line vtable unsupported");
    }
    let building = usize::try_from(word(cbuilding_production_line::BUILDING))
        .ok()
        .filter(|&building| building != 0)
        .ok_or("construction advance building is null")?;
    Ok((bytes, building))
}

pub fn advance_levels(
    memory: &impl Memory,
    base: usize,
    line: usize,
) -> Result<AdvanceLevels, &'static str> {
    let (bytes, building) = line_building(memory, base, line)?;
    let mut held = [0; cbuilding::HEALTHY_LEVEL + 2];
    if !memory.copy(building, &mut held) {
        return Err("construction advance building unreadable");
    }
    if engine_sites::at(base, cbuilding::VTABLE_RVA)
        != Some(u64::from_le_bytes(held[..8].try_into().unwrap()) as usize)
    {
        return Err("construction advance building vtable unsupported");
    }
    let int = |offset: usize| i32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
    let short = |offset: usize| i16::from_le_bytes([held[offset], held[offset + 1]]);
    Ok(AdvanceLevels {
        line: u64::from_le_bytes(bytes[LINE_HANDLE..LINE_HANDLE + 8].try_into().unwrap()),
        amount: int(cproduction_line::AMOUNT),
        repair_levels: int(REPAIR_LEVELS),
        level: short(cbuilding::LEVEL),
        healthy_level: short(cbuilding::HEALTHY_LEVEL),
    })
}

pub fn linked_partner_amount(
    memory: &impl Memory,
    base: usize,
    line: usize,
    partner: u64,
) -> Result<Option<i32>, &'static str> {
    let (_, building) = line_building(memory, base, line)?;
    for list in [cbuilding::PRIMARY_CONSTRUCTION_LINES, cbuilding::SECONDARY_CONSTRUCTION_LINES] {
        let lines = building
            .checked_add(list)
            .and_then(|address| Array::read(memory, address, 8))
            .ok_or("construction advance building line list unreadable")?;
        for index in 0..lines.count {
            let held = lines
                .element(index, 8)
                .and_then(|address| read::<u64>(memory, address))
                .and_then(|pointer| usize::try_from(pointer).ok())
                .filter(|&pointer| pointer != 0)
                .ok_or("construction advance building line unreadable")?;
            let mut bytes = [0; cproduction_line::AMOUNT + 4];
            if !memory.copy(held, &mut bytes) {
                return Err("construction advance building line unreadable");
            }
            if u64::from_le_bytes(bytes[LINE_HANDLE..LINE_HANDLE + 8].try_into().unwrap()) == partner {
                return Ok(Some(i32::from_le_bytes(
                    bytes[cproduction_line::AMOUNT..].try_into().unwrap(),
                )));
            }
        }
    }
    Ok(None)
}

pub fn linked_completion(
    memory: &impl Memory,
    base: usize,
    status: usize,
    line: usize,
) -> Result<Completion, &'static str> {
    let event = completion(memory, base, line, false)?;
    let mut bytes = [0; cproduction_line::AMOUNT + 4];
    if !memory.copy(line, &mut bytes) {
        return Err("linked construction completion receiver unreadable");
    }
    let word = |offset| u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap());
    let int = |offset| i32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
    if status == 0 || word(cproduction_line::PRODUCTION_STATUS) != status as u64 {
        return Err("linked construction completion owner mismatch");
    }
    if int(cproduction_line::AMOUNT) != 0 {
        return Err("linked construction completion amount is not zero");
    }
    let mut owner = [0; engine_native::cproduction_status::CONSTRUCTION_LINES_COUNT + 4];
    if !memory.copy(status, &mut owner) {
        return Err("linked construction completion owner unreadable");
    }
    let owner_word = |offset| u64::from_le_bytes(owner[offset..offset + 8].try_into().unwrap());
    if engine_sites::at(base, engine_native::cproduction_status::VTABLE_RVA) != Some(owner_word(0) as usize)
    {
        return Err("linked construction completion owner vtable unsupported");
    }
    let owner_int = |offset| i32::from_le_bytes(owner[offset..offset + 4].try_into().unwrap());
    let count = owner_int(engine_native::cproduction_status::CONSTRUCTION_LINES_COUNT);
    let capacity = owner_int(engine_native::cproduction_status::CONSTRUCTION_LINES_CAPACITY);
    let index = int(cproduction_line::PRIORITY);
    if index < 0 || index >= count || count > capacity {
        return Err("linked construction completion roster index invalid");
    }
    let slot = usize::try_from(owner_word(engine_native::cproduction_status::CONSTRUCTION_LINES))
        .ok()
        .filter(|p| *p != 0)
        .and_then(|p| {
            (index as usize)
                .checked_mul(engine_native::cproduction_status::CONSTRUCTION_POINTER_STRIDE)
                .and_then(|offset| p.checked_add(offset))
        })
        .and_then(|p| read::<u64>(memory, p))
        .and_then(|p| usize::try_from(p).ok());
    if slot != Some(line) {
        return Err("linked construction completion roster receiver mismatch");
    }
    Ok(event)
}

pub const RAILWAY_ADVANCE: Site = Site {
    name: "railway advance",
    rva: Rva(0x01a9_44c0),
};

pub const RAILWAY_PROGRESS: Site = Site {
    name: "railway progress",
    rva: Rva(0x00f0_5d60),
};

pub const INSTANT_CONSTRUCTION: Rva = Rva(0x033d_da98);
pub const RAILWAY_INSTANT_AMOUNT: i64 = 10_000_000_000;

pub fn railway_instant(
    memory: &impl Memory,
    base: usize,
    line: usize,
) -> Result<bool, &'static str> {
    let flag = engine_sites::at(base, INSTANT_CONSTRUCTION)
        .and_then(|address| read::<u8>(memory, address))
        .ok_or("construction output instant flag unreadable")?;
    if flag == 0 {
        return Ok(false);
    }
    let country = crate::line_output_sites::owning_country(
        memory,
        base,
        line,
        &[crailway_production_line::VTABLE_RVA],
    )?;
    railway_instant_country(memory, base, country)
}

pub fn railway_instant_owned(
    memory: &impl Memory,
    base: usize,
    country: u32,
) -> Result<bool, &'static str> {
    let flag = engine_sites::at(base, INSTANT_CONSTRUCTION)
        .and_then(|address| read::<u8>(memory, address))
        .ok_or("construction output instant flag unreadable")?;
    if flag == 0 {
        return Ok(false);
    }
    railway_instant_country(memory, base, country)
}

fn railway_instant_country(
    memory: &impl Memory,
    base: usize,
    country: u32,
) -> Result<bool, &'static str> {
    let state = engine_sites::at(base, cgame_state::SINGLETON_RVA)
        .and_then(|address| read::<u64>(memory, address))
        .and_then(|pointer| usize::try_from(pointer).ok())
        .filter(|&pointer| pointer != 0)
        .ok_or("construction output instant viewing state unreadable or null")?;
    let [playing, observed] = cgame_state::local_player(memory, state)?;
    let viewing = if (playing as i32) > 0 {
        playing
    } else {
        observed
    };
    if viewing == country {
        return Ok(true);
    }
    if viewing == 0 || country == 0 {
        return Ok(false);
    }
    let links = state
        .checked_add(cgame_state::COUNTRY_LINKS)
        .and_then(|address| Array::read(memory, address, 4))
        .ok_or("construction output instant country links unreadable")?;
    let link = |raw: u32| {
        links
            .element(raw, 4)
            .and_then(|address| read::<u32>(memory, address))
            .ok_or("construction output instant country link unreadable")
    };
    Ok(link(viewing)? == link(country)?)
}
pub const INVALID_REFERENCE: Rva = Rva(0x033e_b2a0);

pub const LINE_HANDLE: usize = cproduction_line::REFERENCE_TYPE;
pub const CIC_BANK_DRAW: usize = cgeneral_production_line::CIC_BANK_DRAW;
pub const REPAIR_LEVELS: usize = cbuilding_production_line::REPAIR_LEVELS_REMAINING;
pub const LINKED_LINE: usize = cbuilding_production_line::LINKED_LINE;

pub const LINE_VTABLES: [Rva; 2] = [
    cbuilding_production_line::VTABLE_RVA,
    crailway_production_line::VTABLE_RVA,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Operands {
    pub line: u64,
    pub identity: Option<Identity>,
    pub bank: i64,
    pub cost: i64,
    pub speed: i64,
    pub repair: bool,
    pub partner: Option<u64>,
    pub instant: bool,
}

pub fn operands(
    memory: &impl Memory,
    base: usize,
    line: usize,
    railway: bool,
) -> Result<Operands, &'static str> {
    let mut bytes = [0; LINKED_LINE + 8];
    let length = if railway {
        CIC_BANK_DRAW + 8
    } else {
        bytes.len()
    };
    if line == 0 || !memory.copy(line, &mut bytes[..length]) {
        return Err("construction output line unreadable");
    }
    let word = |offset| u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap());
    if engine_sites::at(base, LINE_VTABLES[usize::from(railway)]) != Some(word(0) as usize) {
        return Err("construction output line vtable unsupported");
    }
    let handle = word(LINE_HANDLE);
    if handle == 0 {
        return Err("construction output line handle is null");
    }
    let instant = !railway
        && engine_sites::at(base, INSTANT_CONSTRUCTION)
            .and_then(|p| read::<u8>(memory, p))
            .ok_or("construction output instant flag unreadable")?
            != 0;
    let invalid = if railway {
        0
    } else {
        engine_sites::at(base, INVALID_REFERENCE)
            .and_then(|p| read::<u64>(memory, p))
            .ok_or("construction output invalid reference unreadable")?
    };
    Ok(Operands {
        line: handle,
        identity: identity(
            memory,
            base,
            line,
            railway,
            word(cproduction_line::PRODUCTION_STATUS),
            if railway {
                0
            } else {
                word(cbuilding_production_line::BUILDING)
            },
            None,
        )
        .ok(),
        bank: word(CIC_BANK_DRAW) as i64,
        cost: word(cproduction_line::COST) as i64,
        speed: word(cproduction_line::SPEED) as i64,
        repair: !railway
            && i32::from_le_bytes(bytes[REPAIR_LEVELS..REPAIR_LEVELS + 4].try_into().unwrap()) > 0,
        partner: (!railway && word(LINKED_LINE) != invalid).then(|| word(LINKED_LINE)),
        instant,
    })
}
