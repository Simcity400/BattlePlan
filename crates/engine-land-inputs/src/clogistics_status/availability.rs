use super::{
    BATCH, HISTORY_BYTES, RECORD_BYTES, STATUS_BYTES, STOCK_ROLL_UP, STOCK_SERIES, SERIES,
    SERIES_COUNT, COUNTRY, VTABLE_RVA, Vtables, check_history, check_record, check_window, i32_at,
    i64_at, read_archetype_list, u64_at, WINDOW_BYTES,
};
use crate::{cloop_history, loop_history_window as window};
use engine_native::{ccountry, ccountry_supply_system, ccountry_supply_system::world};
use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    memory::{RecordField, RecordSources, postern_fields},
    read, read_slice,
    walk::{Buffer, Outcome},
};
use engine_native::postern_layout::PosternLayout;
use engine_native_parts::{cconvoys, cequipment_database as database, supply_companion};
use engine_native::cequipment_type;
use engine_sites::Rva;

pub const AVAILABLE: u8 = 1;
pub const UNDECIDED: u8 = 2;
pub(crate) const STOCK_SCALE: i64 = 100_000;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub country: u32,
    pub archetype: u32,
    pub token: u32,
    pub state: u8,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Kind {
    pub token: u32,
    pub convoy: bool,
    pub truck: bool,
    pub train: bool,
}

const KIND_FIELDS: [RecordField; 8] = [
    RecordField { source_offset: 0, destination_offset: 0, len: 8 },
    RecordField { source_offset: cequipment_type::TOKEN, destination_offset: 8, len: 4 },
    RecordField { source_offset: cequipment_type::SUPPLY_TRUCK, destination_offset: 12, len: 1 },
    RecordField { source_offset: cequipment_type::ARCHETYPE, destination_offset: 16, len: 8 },
    RecordField { source_offset: cequipment_type::STOCKPILE_INDEX, destination_offset: 24, len: 4 },
    RecordField { source_offset: cequipment_type::PRIMARY_CATEGORY_FLAGS, destination_offset: 32, len: 8 },
    RecordField { source_offset: cequipment_type::SECONDARY_CATEGORY_FLAGS, destination_offset: 40, len: 8 },
    RecordField { source_offset: cequipment_type::IS_ARCHETYPE, destination_offset: 48, len: 1 },
];
const KIND_STRIDE: usize = 56;
const KIND_LAYOUT: PosternLayout = PosternLayout::new(
    &KIND_FIELDS,
    &postern_fields(KIND_FIELDS, cequipment_type::MAX_STRENGTH_FACTOR),
    KIND_STRIDE,
);

pub(crate) fn normalized_category(mask: u64) -> u64 {
    if mask & cequipment_type::SHIP_MASK == 0 {
        return mask;
    }
    if mask & cequipment_type::NORMALIZE_FIRST_SELECTOR != 0 {
        mask & !cequipment_type::NORMALIZE_FIRST_CLEAR
    } else if mask & cequipment_type::NORMALIZE_SECOND_SELECTOR != 0 {
        mask & !cequipment_type::NORMALIZE_SECOND_CLEAR
    } else if mask & cequipment_type::NORMALIZE_THIRD_SELECTOR != 0 {
        mask & !cequipment_type::SPECIAL_POOL_MASK
    } else {
        mask
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Supply {
    pub allocated_trucks: i32,
    pub required_trucks: i32,
    pub required_trains: i32,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Convoys {
    pub cache: Option<i64>,
    pub assigned: i32,
}

pub fn available(kind: Kind, stock: i64, supply: Supply, convoys: Convoys) -> Option<i64> {
    let mut total = if kind.convoy {
        let cache = convoys.cache?;
        i64::from(((cache / STOCK_SCALE) as i32).wrapping_sub(convoys.assigned)).wrapping_mul(STOCK_SCALE)
    } else {
        stock
    };
    if kind.truck {
        total = total
            .wrapping_add(i64::from(supply.allocated_trucks).wrapping_mul(STOCK_SCALE))
            .wrapping_add(i64::from(supply.required_trucks).wrapping_mul(-STOCK_SCALE));
    } else if kind.train {
        total = total.wrapping_add(i64::from(supply.required_trains).wrapping_mul(-STOCK_SCALE));
    }
    Some(total.max(0))
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    kinds: &mut Vec<Kind>,
    rows: &mut Vec<Row>,
) -> Outcome {
    walk_buffer(memory, base, game_state, kinds, Buffer::Growing(rows))
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    kinds: &mut Vec<Kind>,
    rows: Buffer<'_, Row>,
) -> Outcome {
    match walk_inner(memory, base, game_state, kinds, rows) {
        Ok((len, 0)) => Outcome::Rows { len },
        Ok((len, unread_rows)) => Outcome::Truncated { len, unread_rows },
        Err(reason) => Outcome::Unavailable { reason },
    }
}

fn walk_inner(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    kinds: &mut Vec<Kind>,
    mut rows: Buffer<'_, Row>,
) -> Result<(usize, u32), &'static str> {
    let systems = world::Reader::new(memory, base, game_state)?;
    let address = |key: Rva| {
        engine_sites::at(base, key)
            .map(|address| address as u64)
            .ok_or("equipment availability module address overflow")
    };
    let vtables = Vtables {
        status: address(VTABLE_RVA)?,
        history: address(cloop_history::VTABLE_RVA)?,
        window: address(window::VTABLE_RVA)?,
    };
    let convoy_vtable = address(cconvoys::VTABLE_RVA)?;
    let mut list: Option<(Array, Families)> = None;
    let mut stock = [0_u8; BATCH * 8];
    let mut len = 0_usize;
    let mut unread_rows = 0_u32;
    let mut found = false;
    for slot in 1..systems.count() {
        let Some(system) = systems.at(slot)? else {
            continue;
        };
        found = true;
        let country = system.country;
        let values = read_stock_record(memory, &vtables, country)?;
        let (archetypes, families) = match list {
            Some(read) => read,
            None => {
                let archetypes = read_archetype_list(memory, base)?;
                let families = read_kinds(memory, base, archetypes, kinds)?;
                list = Some((archetypes, families));
                (archetypes, families)
            }
        };
        if values.count != archetypes.count {
            return Err("logistics stock record size differs from the equipment archetype count");
        }
        let supply = read_supply(memory, &system, families)?;
        let convoys = if families.convoy {
            read_convoys(memory, convoy_vtable, country.pointer)?
        } else {
            Convoys::default()
        };
        for (first, chunk) in (0..).step_by(BATCH).zip(kinds[..archetypes.count as usize].chunks(BATCH)) {
            let count = chunk.len();
            let span = values
                .slice(first, count as u32, crate::loop_history_record_fields::VALUE_STRIDE)
                .map_err(|_| "logistics stock value window invalid")?;
            if !read_slice(memory, span.data, &mut stock[..count * 8]) {
                return Err("logistics stock values unreadable");
            }
            for (index, &kind) in chunk.iter().enumerate() {
                let state = match available(kind, i64_at(&stock, index * 8), supply, convoys) {
                    Some(total) if total > 0 => AVAILABLE,
                    Some(_) => continue,
                    None => UNDECIDED,
                };
                rows.ensure(len.checked_add(1).ok_or("equipment availability row count overflow")?)?;
                if len == rows.len() {
                    unread_rows = unread_rows
                        .checked_add(1)
                        .ok_or("equipment availability unread row count exceeds u32")?;
                    continue;
                }
                rows[len] = Row {
                    country: country.id,
                    archetype: first + index as u32,
                    token: kind.token,
                    state,
                };
                len += 1;
            }
        }
    }
    if !found {
        return Err("equipment availability country table has no countries");
    }
    Ok((len, unread_rows))
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Families {
    convoy: bool,
    truck: bool,
    train: bool,
}

fn read_kinds(
    memory: &impl Memory,
    base: usize,
    list: Array,
    kinds: &mut Vec<Kind>,
) -> Result<Families, &'static str> {
    let expected = engine_sites::at(base, cequipment_type::VTABLE_RVA)
        .ok_or("equipment type vtable address overflow")? as u64;
    let count = list.count as usize;
    engine_native_memory::walk::grow(kinds, count)?;
    let layout = KIND_LAYOUT.current();
    let primary_offset = engine_sites::after_strength(cequipment_type::PRIMARY_CATEGORY_FLAGS);
    let mut pointer_bytes = [0_u8; BATCH * 8];
    let mut pointers = [0_usize; BATCH];
    let mut fields = [0_u8; BATCH * KIND_STRIDE];
    let mut families = Families::default();
    for (first, chunk) in (0..).step_by(BATCH).zip(kinds[..count].chunks_mut(BATCH)) {
        let batch = chunk.len();
        let span = list
            .slice(first, batch as u32, database::ARCHETYPE_STRIDE)
            .map_err(|_| "equipment archetype list window invalid")?;
        if !read_slice(memory, span.data, &mut pointer_bytes[..batch * 8]) {
            return Err("equipment archetype list unreadable");
        }
        for (pointer, bytes) in pointers.iter_mut().zip(pointer_bytes.chunks_exact(8)) {
            *pointer = u64::from_le_bytes(bytes.try_into().unwrap()) as usize;
        }
        let copied = memory.copy_records(
            RecordSources::Pointers(&pointers[..batch]),
            layout,
            &mut fields[..batch * KIND_STRIDE],
        );
        for (index, kind) in chunk.iter_mut().enumerate() {
            if copied < (index + 1) * KIND_FIELDS.len() {
                return Err("equipment archetype unreadable");
            }
            let bytes = &fields[index * KIND_STRIDE..(index + 1) * KIND_STRIDE];
            if u64_at(bytes, 0) != expected {
                return Err("equipment archetype vtable mismatch");
            }
            if bytes[48] != 1 {
                return Err("equipment archetype list holds a type that is not an archetype");
            }
            if i32_at(bytes, 24) != first as i32 + index as i32 {
                return Err("equipment archetype index differs from its list position");
            }
            let truck = match bytes[12] {
                0 => false,
                1 => true,
                _ => return Err("equipment archetype supply_truck flag is not a boolean"),
            };
            let mut primary = u64_at(bytes, 32);
            if primary == 0 {
                let archetype = u64_at(bytes, 16) as usize;
                primary = archetype
                    .checked_add(primary_offset)
                    .filter(|_| archetype != 0)
                    .and_then(|at| read::<u64>(memory, at))
                    .ok_or("equipment archetype category unreadable")?;
            }
            let category = normalized_category(primary | u64_at(bytes, 40));
            *kind = Kind {
                token: u32::from_le_bytes(bytes[8..12].try_into().unwrap()),
                convoy: category & cequipment_type::SPECIAL_POOL_MASK != 0,
                truck,
                train: category & cequipment_type::TRAIN_MASK != 0,
            };
            families.convoy |= kind.convoy;
            families.truck |= kind.truck;
            families.train |= kind.train && !kind.truck;
        }
    }
    Ok(families)
}

fn read_stock_record(
    memory: &impl Memory,
    vtables: &Vtables,
    country: engine_native_memory::country_identity::Country,
) -> Result<Array, &'static str> {
    let status = country
        .pointer
        .checked_add(ccountry::LOGISTICS_STATUS)
        .and_then(|address| read::<u64>(memory, address))
        .and_then(|pointer| usize::try_from(pointer).ok())
        .filter(|&status| status != 0)
        .ok_or("logistics status pointer unreadable or null")?;
    let mut head = [0; STATUS_BYTES];
    if !read_slice(memory, status, &mut head) {
        return Err("logistics status unreadable");
    }
    if u64_at(&head, 0) != vtables.status {
        return Err("logistics status vtable mismatch");
    }
    if u64_at(&head, COUNTRY) != country.pointer as u64 {
        return Err("logistics status country mismatch");
    }
    let series = Array::from_header(head[SERIES..SERIES + 16].try_into().unwrap(), 8)
        .filter(|series| series.count == SERIES_COUNT)
        .ok_or("logistics series array is not the constructed 19 series")?;
    let history = series
        .element(STOCK_SERIES, 8)
        .and_then(|address| read::<u64>(memory, address))
        .and_then(|pointer| usize::try_from(pointer).ok())
        .filter(|&history| history != 0)
        .ok_or("logistics stock series pointer unreadable or null")?;
    let mut history_bytes = [0; HISTORY_BYTES];
    if !read_slice(memory, history, &mut history_bytes) {
        return Err("logistics stock series unreadable");
    }
    let daily = check_history(vtables, history, &history_bytes, STOCK_ROLL_UP)?;
    let mut window_bytes = [0; WINDOW_BYTES];
    if !read_slice(memory, daily, &mut window_bytes) {
        return Err("logistics daily window unreadable");
    }
    let current = check_window(vtables, history, &window_bytes)?;
    let mut slot = [0; 8];
    let mut record = [0; RECORD_BYTES];
    if memory.copy_scattered([current.slot_entry, current.record], &mut [&mut slot, &mut record]) != 2 {
        return Err("logistics current record unreadable");
    }
    check_record(history, &current, &slot, &record, &history_bytes)
}

fn read_supply(
    memory: &impl Memory,
    system: &world::CountrySystem,
    families: Families,
) -> Result<Supply, &'static str> {
    let field = |object: usize, offset: usize, missing: &'static str| {
        object
            .checked_add(offset)
            .and_then(|address| read::<i32>(memory, address))
            .ok_or(missing)
    };
    let mut supply = Supply::default();
    if families.truck {
        supply.allocated_trucks = field(
            system.pointer,
            ccountry_supply_system::ALLOCATED_TRUCKS,
            "country supply allocated trucks unreadable",
        )?;
        supply.required_trucks = field(
            system.pointer,
            ccountry_supply_system::REQUIRED_TRUCKS,
            "country supply required trucks unreadable",
        )?;
    }
    if families.train {
        supply.required_trains = field(
            system.companion,
            supply_companion::REQUIRED_TRAINS,
            "country supply required trains unreadable",
        )?;
    }
    Ok(supply)
}

const CONVOY_HEAD: usize = cconvoys::COUNTRY + 8;

fn read_convoys(memory: &impl Memory, vtable: u64, country: usize) -> Result<Convoys, &'static str> {
    let state = country
        .checked_add(ccountry::CONVOY_STATE)
        .ok_or("country convoy pool address overflow")?;
    let field = |offset: usize| state.checked_add(offset).ok_or("country convoy pool address overflow");
    let mut head = [0_u8; CONVOY_HEAD];
    let mut assigned = [0_u8; 4];
    let mut valid = [0_u8; 1];
    let mut cache = [0_u8; 8];
    if memory.copy_scattered(
        [state, field(cconvoys::ASSIGNED)?, field(cconvoys::CACHE_VALID)?, field(cconvoys::CACHE_RAW)?],
        &mut [&mut head, &mut assigned, &mut valid, &mut cache],
    ) != 4
    {
        return Err("country convoy pool unreadable");
    }
    if u64_at(&head, 0) != vtable {
        return Err("country convoy pool vtable mismatch");
    }
    if u64_at(&head, cconvoys::COUNTRY) != country as u64 {
        return Err("country convoy pool owner mismatch");
    }
    let cache = match valid[0] {
        0 => None,
        1 => Some(i64::from_le_bytes(cache)),
        _ => return Err("country convoy pool cache flag is not a boolean"),
    };
    Ok(Convoys {
        cache,
        assigned: i32::from_le_bytes(assigned),
    })
}
