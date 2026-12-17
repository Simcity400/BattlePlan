
use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    memory::{RecordField, RecordLayout, RecordSources},
    read,
    walk::Outcome,
};
use crate::{
    cace,
    cair_base,
    ccountry_air_container,
    cstrategic_air,
    cstrategic_air_manager,
};
use engine_native_parts::{
    cconvoys,
    cequipment_type,
    modifier_accumulator,
    modifier_definition::{DefinitionMemo, effective_memo},
};
use engine_native::{
    ccountry,
    cequipment_variant::pool as cequipment_variant_pool,
    cgame_state,
    cproduction_status,
};
use engine_sites::Rva;

mod volunteer_air;
pub use volunteer_air::VolunteerAir;

pub const MODIFIER_KEYS: [u32; MODIFIERS] = [
    engine_executable::modifier_keys::AIR_RANGE_FACTOR,
    engine_executable::modifier_keys::NAVAL_COMMANDO_RAID_DISTANCE,
    engine_executable::modifier_keys::AIR_ACE_BONUSES_FACTOR,
    engine_executable::modifier_keys::MAX_COMMAND_POWER,
    engine_executable::modifier_keys::MAX_COMMAND_POWER_MULT,
    engine_executable::modifier_keys::ACE_EFFECTIVENESS_FACTOR,
];
pub const MODIFIERS: usize = 6;
const AIR_RANGE: usize = 0;
pub const MAX_COMMAND_POWER: usize = 3;
pub const MAX_COMMAND_POWER_MULT: usize = 4;
pub const AIR_ACE_BONUSES: usize = 2;
pub const ACE_EFFECTIVENESS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keys {
    pub keys: [Option<u32>; MODIFIERS],
}

impl Keys {
    pub const FIXED: Self = Self {
        keys: [
            Some(MODIFIER_KEYS[0]),
            Some(MODIFIER_KEYS[1]),
            Some(MODIFIER_KEYS[2]),
            Some(MODIFIER_KEYS[3]),
            Some(MODIFIER_KEYS[4]),
            Some(MODIFIER_KEYS[5]),
        ],
    };

    fn sorted(&self) -> ([(u32, usize); MODIFIERS], usize) {
        let mut sorted = [(0, 0); MODIFIERS];
        let mut len = 0;
        for (column, key) in self.keys.iter().enumerate() {
            if let Some(key) = key {
                sorted[len] = (*key, column);
                len += 1;
            }
        }
        sorted[..len].sort_unstable();
        (sorted, len)
    }
}

pub const ACE_TYPE_DEFINITION: usize = 0x170;
pub const ACE_TYPE_MODIFIERS: usize = 0x38 + 0x10;
const RESERVATION: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CountryRow {
    pub canonical_slot: u32,
    pub volunteer_stockpile_planes: Option<i32>,
    pub modifiers: [Option<i64>; MODIFIERS],
    pub autonomous: Option<u32>,
    pub reservations_start: usize,
    pub reservations_len: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommandPowerRow {
    pub canonical_slot: u32,
    pub allocated_raw: i64,
    pub maximum: Option<i64>,
    pub maximum_factor: Option<i64>,
    pub ace_effectiveness: Option<i64>,
    pub ace_bonuses: Option<i64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ArchetypeRow {
    pub canonical_slot: u32,
    pub archetype: u32,
    pub units: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Essential {
    pub archetype: usize,
    pub token: u32,
    pub cap: i32,
}

pub fn essentials(
    memory: &impl Memory,
    base: usize,
    out: &mut Vec<Essential>,
) -> Result<(), &'static str> {
    use crate::raid_database as db;
    out.clear();
    let database = pointer(
        memory,
        engine_sites::at(base, db::SINGLETON_RVA).ok_or("raid definition database unreadable")?,
        0,
        "raid definition database unreadable",
    )?;
    let types = array(
        memory,
        database,
        db::DEFINITIONS,
        8,
        "raid definitions header invalid",
    )?;
    for index in 0..types.count {
        let raid = element(memory, types, index, "raid definition unreadable")?;
        vtable(
            memory,
            base,
            raid,
            db::TYPE_VTABLE_RVA,
            "raid definition vtable mismatch",
        )?;
        let at = raid
            .checked_add(db::ESSENTIAL_EQUIPMENT)
            .ok_or("raid definition address overflow")?;
        db::equipment_map(
            memory,
            at,
            "essential equipment unreadable",
            |_| Ok(()),
            |node| {
                let equipment = pointer(
                    memory,
                    node,
                    db::NODE_EQUIPMENT,
                    "essential equipment unreadable",
                )?;
                vtable(
                    memory,
                    base,
                    equipment,
                    cequipment_type::VTABLE_RVA,
                    "essential equipment vtable mismatch",
                )?;
                let amount = field::<i32>(
                    memory,
                    node,
                    db::NODE_AMOUNT,
                    "essential equipment amount unreadable",
                )?;
                let archetype = pointer(
                    memory,
                    equipment,
                    engine_sites::after_strength(cequipment_type::ARCHETYPE),
                    "essential archetype unreadable",
                )?;
                if let Some(held) = out.iter_mut().find(|held| held.archetype == archetype) {
                    held.cap = held.cap.max(amount);
                    return Ok(());
                }
                vtable(
                    memory,
                    base,
                    archetype,
                    cequipment_type::VTABLE_RVA,
                    "essential archetype vtable mismatch",
                )?;
                let token = field::<u32>(
                    memory,
                    archetype,
                    cequipment_type::TOKEN,
                    "essential archetype unreadable",
                )?;
                engine_allocation::reserve(out, 1)
                    .map_err(|_| "essential archetype allocation failed")?;
                out.push(Essential {
                    archetype,
                    token,
                    cap: amount,
                });
                Ok(())
            },
        )?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SiteRow {
    pub canonical_slot: u32,
    pub ordinal: u32,
    pub list: u8,
    pub base: u64,
    pub container_capacity_raw: Option<i64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AceRow {
    pub ace: u64,
    pub canonical_slot: u32,
    pub wing: u64,
    pub alive: u8,
    pub range: i64,
    pub type_range: i64,
    pub normalization: Option<[Option<i64>; 2]>,
    pub fuel_modifier: Option<[Option<i64>; 1]>,
    pub combat_modifiers: Option<[Option<i64>; 3]>,
    pub type_speed_modifier_raw: Option<i64>,
    pub type_combat_flags: u8,
}

pub struct Buffers<'a> {
    pub memo: &'a DefinitionMemo,
    pub keys: &'a Keys,
    pub essentials: &'a mut Vec<Essential>,
    pub countries: engine_native_memory::walk::Buffer<'a, CountryRow>,
    pub command_power: engine_native_memory::walk::Buffer<'a, CommandPowerRow>,
    pub reservations: engine_native_memory::walk::Buffer<'a, u32>,
    pub archetypes: engine_native_memory::walk::Buffer<'a, ArchetypeRow>,
    pub sites: engine_native_memory::walk::Buffer<'a, SiteRow>,
    pub aces: engine_native_memory::walk::Buffer<'a, AceRow>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Walk {
    pub countries: Outcome,
    pub command_power: Outcome,
    pub archetypes: Outcome,
    pub sites: Outcome,
    pub aces: Outcome,
    pub reservations_len: usize,
    pub required_reservations: usize,
}

#[derive(Default)]
struct Bounded {
    len: usize,
    unread: u32,
}

impl Bounded {
    fn push<T: Default>(
        &mut self,
        output: &mut engine_native_memory::walk::Buffer<'_, T>,
        row: T,
    ) -> Result<(), &'static str> {
        output.ensure(self.len.checked_add(1).ok_or("raid input count overflow")?)?;
        match output.get_mut(self.len) {
            Some(slot) => {
                *slot = row;
                self.len += 1;
            }
            None => {
                self.unread = self
                    .unread
                    .checked_add(1)
                    .ok_or("raid input count overflow")?
            }
        }
        Ok(())
    }

    fn outcome(&self) -> Outcome {
        if self.unread == 0 {
            Outcome::Rows { len: self.len }
        } else {
            Outcome::Truncated {
                len: self.len,
                unread_rows: self.unread,
            }
        }
    }
}

fn field<T: engine_native_memory::memory::Raw>(
    memory: &impl Memory,
    pointer: usize,
    offset: usize,
    what: &'static str,
) -> Result<T, &'static str> {
    pointer
        .checked_add(offset)
        .and_then(|address| read::<T>(memory, address))
        .ok_or(what)
}

fn pointer(
    memory: &impl Memory,
    at: usize,
    offset: usize,
    what: &'static str,
) -> Result<usize, &'static str> {
    usize::try_from(field::<u64>(memory, at, offset, what)?).map_err(|_| what)
}

fn array(
    memory: &impl Memory,
    at: usize,
    offset: usize,
    stride: usize,
    what: &'static str,
) -> Result<Array, &'static str> {
    at.checked_add(offset)
        .and_then(|address| Array::read(memory, address, stride))
        .ok_or(what)
}

fn element(
    memory: &impl Memory,
    array: Array,
    index: u32,
    what: &'static str,
) -> Result<usize, &'static str> {
    array
        .element(index, 8)
        .and_then(|address| read::<u64>(memory, address))
        .and_then(|value| usize::try_from(value).ok())
        .ok_or(what)
}

fn vtable(
    memory: &impl Memory,
    base: usize,
    at: usize,
    rva: Rva,
    what: &'static str,
) -> Result<(), &'static str> {
    let expected = engine_sites::at(base, rva).ok_or(what)?;
    (read::<u64>(memory, at) == Some(expected as u64))
        .then_some(())
        .ok_or(what)
}

fn effective(
    memory: &impl Memory,
    base: usize,
    accumulator: usize,
    key: u32,
    memo: &DefinitionMemo,
) -> Result<i64, &'static str> {
    let value = modifier_accumulator::lookup_at(memory, accumulator, key)?;
    if !value.present {
        return Ok(0);
    }
    effective_memo(memory, base, key, value.raw, memo)
}

type AceRangeTerms = (i64, [Option<i64>; 2], [Option<i64>; 1], [Option<i64>; 3]);

fn ace_range_with_normalization(
    memory: &impl Memory,
    base: usize,
    accumulator: usize,
    key: u32,
    memo: &DefinitionMemo,
) -> Result<AceRangeTerms, &'static str> {
    let mut range = [engine_native_memory::modifier_cache::Value::default()];
    let mut normalization = [None; 2];
    let mut fuel = [None; 1];
    let mut combat = [None; 3];
    modifier_accumulator::lookup_many_at_keeping(
        memory,
        accumulator,
        &[key],
        &mut range,
        &mut |bytes| {
            for row in bytes.chunks_exact(engine_native_parts::modifier_entry::STRIDE) {
                let key = u32::from_le_bytes(row[..4].try_into().unwrap());
                if let Some(index) = [0x105, 0x106].iter().position(|&wanted| wanted == key) {
                    normalization[index] = Some(i64::from_le_bytes(row[8..16].try_into().unwrap()));
                }
                if key == engine_executable::modifier_keys::AIR_FUEL_CONSUMPTION_FACTOR {
                    fuel[0] = Some(i64::from_le_bytes(row[8..16].try_into().unwrap()));
                }
                if let Some(index) = ACE_COMBAT_KEYS.iter().position(|&wanted| wanted == key) {
                    combat[index] = Some(i64::from_le_bytes(row[8..16].try_into().unwrap()));
                }
            }
        },
    )?;
    let value = range[0];
    let effective = if value.present {
        effective_memo(memory, base, key, value.raw, memo)?
    } else {
        0
    };
    Ok((effective, normalization, fuel, combat))
}

const ACE_COMBAT_KEYS: [u32; 3] = [
    engine_executable::modifier_keys::AIR_MAXIMUM_SPEED_FACTOR,
    engine_executable::modifier_keys::AIR_ATTACK_FACTOR,
    engine_executable::modifier_keys::AIR_DEFENCE_FACTOR,
];

#[derive(Clone, Copy)]
struct AceTypeTerms {
    range: i64,
    speed: Option<i64>,
    flags: u8,
}

fn ace_type_terms(
    memory: &impl Memory,
    base: usize,
    accumulator: usize,
    key: u32,
    memo: &DefinitionMemo,
) -> Result<AceTypeTerms, &'static str> {
    let mut range = [engine_native_memory::modifier_cache::Value::default()];
    let mut combat = [None; 3];
    modifier_accumulator::lookup_many_at_keeping(
        memory,
        accumulator,
        &[key],
        &mut range,
        &mut |bytes| {
            for row in bytes.chunks_exact(engine_native_parts::modifier_entry::STRIDE) {
                let key = u32::from_le_bytes(row[..4].try_into().unwrap());
                if let Some(index) = ACE_COMBAT_KEYS.iter().position(|&wanted| wanted == key) {
                    combat[index] = Some(i64::from_le_bytes(row[8..16].try_into().unwrap()));
                }
            }
        },
    )?;
    Ok(AceTypeTerms {
        range: if range[0].present {
            effective_memo(memory, base, key, range[0].raw, memo)?
        } else {
            0
        },
        speed: combat[0],
        flags: 1
            | (u8::from(combat[1].is_some_and(|value| value > 0)) << 1)
            | (u8::from(combat[2].is_some_and(|value| value > 0)) << 2),
    })
}

const BATCH: usize = 64;

const fn layout(fields: &'static [RecordField], stride: usize) -> RecordLayout<'static> {
    match RecordLayout::new(fields, stride) {
        Some(layout) => layout,
        None => panic!("invalid record layout"),
    }
}

const RESERVATION_FIELDS: [RecordField; 1] = [RecordField {
    source_offset: 0,
    destination_offset: 0,
    len: RESERVATION,
}];
const RESERVATION_LAYOUT: RecordLayout<'static> = layout(&RESERVATION_FIELDS, RESERVATION);
const CONTAINER_FIELDS: [RecordField; 2] = [
    RecordField {
        source_offset: 0,
        destination_offset: 0,
        len: 8,
    },
    RecordField {
        source_offset: ccountry_air_container::CAPACITY_RAW,
        destination_offset: 8,
        len: 8,
    },
];
const CONTAINER_LAYOUT: RecordLayout<'static> = layout(&CONTAINER_FIELDS, 16);
const ACE_FIELDS: [RecordField; 4] = [
    RecordField {
        source_offset: 0,
        destination_offset: 0,
        len: 16,
    },
    RecordField {
        source_offset: cace::ASSIGNED_WING_REFERENCE,
        destination_offset: 16,
        len: 8,
    },
    RecordField {
        source_offset: cace::ALIVE,
        destination_offset: 24,
        len: 1,
    },
    RecordField {
        source_offset: ACE_TYPE_DEFINITION,
        destination_offset: 25,
        len: 8,
    },
];
const ACE_BYTES: usize = 33;
const ACE_LAYOUT: RecordLayout<'static> = layout(&ACE_FIELDS, ACE_BYTES);

#[derive(Default)]
struct Shared<T> {
    values: std::collections::HashMap<usize, T>,
}
impl<T: Copy> Shared<T> {
    fn new() -> Self {
        Self {
            values: std::collections::HashMap::new(),
        }
    }
    fn get_or(
        &mut self,
        key: usize,
        load: impl FnOnce() -> Result<T, &'static str>,
    ) -> Result<T, &'static str> {
        if let Some(&value) = self.values.get(&key) {
            return Ok(value);
        }
        let value = load()?;
        engine_allocation::reserve_map(&mut self.values, 1)
            .map_err(|_| "raid shared dependency allocation failed")?;
        self.values.insert(key, value);
        Ok(value)
    }
}

fn search(
    count: u32,
    mut probe: impl FnMut(u32) -> Result<[u8; 16], &'static str>,
    sorted: &[(u32, usize)],
    out: &mut [engine_native_memory::modifier_cache::Value; MODIFIERS],
) -> Result<(), &'static str> {
    let mut lower = 0;
    for &(key, column) in sorted {
        let value = &mut out[column];
        let mut remaining = count - lower;
        let mut found = None;
        while remaining > 0 {
            let half = remaining / 2;
            let entry = probe(lower + half)?;
            if u32::from_le_bytes(entry[..4].try_into().unwrap()) < key {
                lower += half + 1;
                remaining -= half + 1;
            } else {
                found = Some(entry);
                remaining = half;
            }
        }
        *value = match found {
            Some(entry) if u32::from_le_bytes(entry[..4].try_into().unwrap()) == key => {
                engine_native_memory::modifier_cache::Value {
                    raw: i64::from_le_bytes(entry[8..].try_into().unwrap()),
                    present: true,
                }
            }
            _ => engine_native_memory::modifier_cache::Value::default(),
        };
    }
    Ok(())
}

fn pointers(
    memory: &impl Memory,
    array: Array,
    first: u32,
    out: &mut [usize; BATCH],
    what: &'static str,
) -> Result<usize, &'static str> {
    let count = ((array.count - first) as usize).min(BATCH);
    let source = array.slice(first, count as u32, 8).map_err(|_| what)?;
    engine_native_memory::cpdx_array::pointers(memory, source, what, |index, pointer| {
        out[index as usize] = pointer;
        Ok(())
    })?;
    Ok(count)
}

fn gather(memory: &impl Memory, spans: &[(usize, usize)], destination: &mut [u8]) -> usize {
    debug_assert!(spans.len() <= BATCH);
    let mut addresses = [0_usize; BATCH];
    let mut slices: [&mut [u8]; BATCH] = std::array::from_fn(|_| <&mut [u8]>::default());
    let mut rest = destination;
    for (index, &(at, len)) in spans.iter().enumerate() {
        let (head, tail) = std::mem::take(&mut rest).split_at_mut(len);
        addresses[index] = at;
        slices[index] = head;
        rest = tail;
    }
    memory
        .copy_scattered_prefetched(addresses, &mut slices)
        .min(spans.len())
}

const PRODUCTION_FIELDS: [RecordField; 1] = [RecordField {
    source_offset: ccountry::PRODUCTION_STATUS,
    destination_offset: 0,
    len: 8,
}];
const PRODUCTION_LAYOUT: RecordLayout<'static> = layout(&PRODUCTION_FIELDS, 8);
const MANAGER_FIELDS: [RecordField; 4] = [
    RecordField {
        source_offset: 0,
        destination_offset: 0,
        len: 8,
    },
    RecordField {
        source_offset: cproduction_status::COUNTRY,
        destination_offset: 8,
        len: 8,
    },
    RecordField {
        source_offset: cproduction_status::STOCKPILE_POOL,
        destination_offset: 16,
        len: 8,
    },
    RecordField {
        source_offset: cproduction_status::STOCKPILE_POOL + cequipment_variant_pool::ALLOCATIONS,
        destination_offset: 24,
        len: 16,
    },
];
const MANAGER_BYTES: usize = 40;
const MANAGER_LAYOUT: RecordLayout<'static> = layout(&MANAGER_FIELDS, MANAGER_BYTES);
const STOCK_ROWS: usize = 1024;
const ROW: usize = engine_native_parts::allocation_equipment_row::STRIDE;

fn stockpiles(
    memory: &impl Memory,
    base: usize,
    reader: &ccountry::Reader<'_, impl Memory>,
    essentials: &[Essential],
    archetypes: &mut Bounded,
    output: &mut engine_native_memory::walk::Buffer<'_, ArchetypeRow>,
    mut volunteer_air: Option<&mut VolunteerAir>,
) -> Result<(), &'static str> {
    let module = |key: Rva| {
        engine_sites::at(base, key)
            .map(|address| address as u64)
            .ok_or("raid launch site withheld")
    };
    let production_vtable = module(cproduction_status::VTABLE_RVA)?;
    let pool_vtable = module(cequipment_variant_pool::VTABLE_RVA)?;
    let mut rows = [0_u8; STOCK_ROWS * ROW];
    let mut slot = 1;
    while slot < reader.count() {
        let mut slots = [0_u32; BATCH];
        let mut countries = [0_usize; BATCH];
        let mut len = 0;
        while slot < reader.count() && len < BATCH {
            if let Some(country) = reader.at(slot)? {
                slots[len] = slot;
                countries[len] = country.pointer;
                len += 1;
            }
            slot += 1;
        }
        let mut words = [0_u8; BATCH * 8];
        let copied = memory.copy_records(
            RecordSources::Pointers(&countries[..len]),
            &PRODUCTION_LAYOUT,
            &mut words[..len * 8],
        );
        let mut managers = [0_usize; BATCH];
        let mut read = len;
        for (index, manager) in managers[..len].iter_mut().enumerate() {
            if index < copied {
                *manager = usize::try_from(u64::from_le_bytes(
                    words[index * 8..index * 8 + 8].try_into().unwrap(),
                ))
                .unwrap_or(0);
            }
            if *manager == 0 {
                read = index;
                break;
            }
        }
        let mut records = [0_u8; BATCH * MANAGER_BYTES];
        let completed = memory.copy_records(
            RecordSources::Pointers(&managers[..read]),
            &MANAGER_LAYOUT,
            &mut records[..read * MANAGER_BYTES],
        );
        let mut pools = [Err("production status pointer unreadable or null"); BATCH];
        for (index, pool) in pools[..read].iter_mut().enumerate() {
            let record = &records[index * MANAGER_BYTES..][..MANAGER_BYTES];
            let fields = completed
                .saturating_sub(index * MANAGER_FIELDS.len())
                .min(MANAGER_FIELDS.len());
            let word = |at: usize| u64::from_le_bytes(record[at..at + 8].try_into().unwrap());
            *pool = if fields == 0 || word(0) != production_vtable {
                Err("production status vtable mismatch")
            } else if fields < 2 || word(8) != countries[index] as u64 {
                Err("production status country mismatch")
            } else if fields < 3 {
                Err("equipment pool vtable unreadable")
            } else if word(16) != pool_vtable {
                Err("equipment pool vtable mismatch")
            } else {
                (fields == MANAGER_FIELDS.len())
                    .then(|| Array::from_header(record[24..40].try_into().unwrap(), ROW))
                    .flatten()
                    .ok_or("equipment pool array invalid or unreadable")
            };
            if pool.is_err() {
                break;
            }
        }
        let mut next = 0;
        while next < len {
            let pool = pools[next]?;
            if let Some(air) = volunteer_air.as_deref_mut() {
                air.begin(memory, slots[next], countries[next]);
            }
            if pool.count as usize > STOCK_ROWS {
                let mut first = 0;
                while first < pool.count {
                    let count = ((pool.count - first) as usize).min(STOCK_ROWS);
                    let address = pool
                        .element(first, ROW)
                        .ok_or("stockpile allocation address overflow")?;
                    if !memory.copy(address, &mut rows[..count * ROW]) {
                        return Err("equipment allocation unreadable");
                    }
                    if let Some(air) = volunteer_air.as_deref_mut() {
                        air.add(memory, base, slots[next], &rows[..count * ROW]);
                    }
                    emit(
                        &rows[..count * ROW],
                        slots[next],
                        essentials,
                        archetypes,
                        output,
                    )?;
                    first += count as u32;
                }
                next += 1;
                continue;
            }
            let mut spans = [(0_usize, 0_usize); BATCH];
            let mut group = 0;
            let mut total = 0;
            while next + group < len {
                let Ok(pool) = pools[next + group] else {
                    break;
                };
                let bytes = pool.count as usize * ROW;
                if total + bytes > rows.len() {
                    break;
                }
                spans[group] = (pool.data, bytes);
                total += bytes;
                group += 1;
            }
            let copied = gather(memory, &spans[..group], &mut rows[..total]);
            let mut at = 0;
            for index in 0..group {
                if index >= copied {
                    return Err("equipment allocation unreadable");
                }
                let bytes = spans[index].1;
                if let Some(air) = volunteer_air.as_deref_mut() {
                    if index != 0 {
                        air.begin(memory, slots[next + index], countries[next + index]);
                    }
                    air.add(memory, base, slots[next + index], &rows[at..at + bytes]);
                }
                emit(
                    &rows[at..at + bytes],
                    slots[next + index],
                    essentials,
                    archetypes,
                    output,
                )?;
                at += bytes;
            }
            next += group;
        }
    }
    Ok(())
}

fn emit(
    rows: &[u8],
    slot: u32,
    essentials: &[Essential],
    archetypes: &mut Bounded,
    output: &mut engine_native_memory::walk::Buffer<'_, ArchetypeRow>,
) -> Result<(), &'static str> {
    for row in rows.chunks_exact(ROW) {
        let archetype = u64::from_le_bytes(row[..8].try_into().unwrap());
        let Some(essential) = essentials
            .iter()
            .find(|essential| essential.archetype as u64 == archetype)
        else {
            continue;
        };
        let quantity = i64::from_le_bytes(
            row[engine_native_parts::allocation_equipment_row::AMOUNT..ROW]
                .try_into()
                .unwrap(),
        );
        archetypes.push(
            output,
            ArchetypeRow {
                canonical_slot: slot,
                archetype: essential.token,
                units: ((quantity / 100_000) as i32).min(essential.cap),
            },
        )?;
    }
    Ok(())
}

const COUNTRY_FIELDS: [RecordField; 4] = [
    RecordField {
        source_offset: engine_native_memory::country_identity::MODIFIER_ACCUMULATOR,
        destination_offset: 0,
        len: 16,
    },
    RecordField {
        source_offset: ccountry::ALLOCATED_COMMAND_POWER,
        destination_offset: 16,
        len: 8,
    },
    RecordField {
        source_offset: ccountry::CONVOY_STATE + cconvoys::RESERVATIONS,
        destination_offset: 24,
        len: 16,
    },
    RecordField {
        source_offset: ccountry::ACES,
        destination_offset: 40,
        len: 16,
    },
];
const COUNTRY_BYTES: usize = 56;
const COUNTRY_LAYOUT: RecordLayout<'static> = layout(&COUNTRY_FIELDS, COUNTRY_BYTES);
const ACCUMULATOR_ENTRIES: usize = 1024;
const FLAG_CHUNK: usize = 256;

struct Flags {
    array: Array,
    first: u32,
    len: u32,
    bytes: [u8; FLAG_CHUNK],
}

impl Flags {
    fn new(array: Array) -> Self {
        Self {
            array,
            first: 0,
            len: 0,
            bytes: [0; FLAG_CHUNK],
        }
    }

    fn get(&mut self, memory: &impl Memory, slot: u32) -> Result<u8, &'static str> {
        if slot < self.first || slot - self.first >= self.len {
            let count = self.array.count.saturating_sub(slot).min(FLAG_CHUNK as u32);
            let copied = count != 0
                && self
                    .array
                    .slice(slot, count, 1)
                    .is_ok_and(|chunk| memory.copy(chunk.data, &mut self.bytes[..count as usize]));
            self.first = slot;
            self.len = if copied { count } else { 0 };
        }
        if slot - self.first < self.len {
            return Ok(self.bytes[(slot - self.first) as usize]);
        }
        self.array
            .element(slot, 1)
            .and_then(|address| read::<u8>(memory, address))
            .ok_or("autonomous flag unreadable")
    }
}
const STRATEGIC_FIELDS: [RecordField; 3] = [
    RecordField {
        source_offset: 0,
        destination_offset: 0,
        len: 8,
    },
    RecordField {
        source_offset: cstrategic_air::FIRST_AIR_SITES,
        destination_offset: 8,
        len: 16,
    },
    RecordField {
        source_offset: cstrategic_air::SECOND_AIR_SITES,
        destination_offset: 24,
        len: 16,
    },
];
const STRATEGIC_BYTES: usize = 40;
const STRATEGIC_LAYOUT: RecordLayout<'static> = layout(&STRATEGIC_FIELDS, STRATEGIC_BYTES);
const SITE_FIELDS: [RecordField; 2] = [
    RecordField {
        source_offset: 0,
        destination_offset: 0,
        len: 16,
    },
    RecordField {
        source_offset: cair_base::COUNTRY_CONTAINERS,
        destination_offset: 16,
        len: 16,
    },
];
const SITE_BYTES: usize = 32;
const SITE_LAYOUT: RecordLayout<'static> = layout(&SITE_FIELDS, SITE_BYTES);
const POINTER_FIELDS: [RecordField; 1] = [RecordField {
    source_offset: 0,
    destination_offset: 0,
    len: 8,
}];
const POINTER_LAYOUT: RecordLayout<'static> = layout(&POINTER_FIELDS, 8);

#[derive(Default)]
struct Sliced {
    countries: Bounded,
    command_power: Bounded,
    sites: Bounded,
    aces: Bounded,
    reservations_len: usize,
}

#[expect(
    clippy::too_many_arguments,
    reason = "the country reader, buffers, selection, rows and reservation count are separate caller-owned parts of one walk"
)]
fn sliced(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    reader: &ccountry::Reader<'_, impl Memory>,
    buffers: &mut Buffers<'_>,
    selected: &dyn Fn(u32) -> bool,
    rows: &mut Sliced,
    required_reservations: &mut usize,
) -> Result<(), &'static str> {
    let memo = buffers.memo;
    let keys = *buffers.keys;
    let (sorted, sorted_len) = keys.sorted();
    let sorted = &sorted[..sorted_len];
    let air_range = keys.keys[AIR_RANGE];
    let module = |key: Rva| {
        engine_sites::at(base, key)
            .map(|address| address as u64)
            .ok_or("raid launch site withheld")
    };
    let (site_vtable, container_vtable, ace_vtable, strategic_vtable) = (
        module(engine_native_parts::cair_base_layout::VTABLE_RVA)?,
        module(ccountry_air_container::VTABLE_RVA)?,
        module(cace::VTABLE_RVA)?,
        module(cstrategic_air::VTABLE_RVA)?,
    );
    let mut type_ranges = Shared::<AceTypeTerms>::new();
    let mut list = [0_usize; BATCH];
    let humans = array(
        memory,
        game_state,
        cgame_state::HUMAN_STATUS,
        1,
        "human-controller counts invalid",
    )?;
    let mut autonomous = Flags::new(array(
        memory,
        game_state,
        cgame_state::AUTONOMOUS_STATUS,
        1,
        "autonomous flags invalid",
    )?);
    let manager = pointer(
        memory,
        game_state,
        cgame_state::STRATEGIC_AIR_MANAGER,
        "strategic air manager unreadable",
    )?;
    vtable(
        memory,
        base,
        manager,
        cstrategic_air_manager::VTABLE_RVA,
        "strategic air manager vtable mismatch",
    )?;
    let air = array(
        memory,
        manager,
        cstrategic_air_manager::COUNTRY_AIR,
        8,
        "strategic air country table invalid",
    )?;
    const STRIDE: usize = engine_native_parts::modifier_entry::STRIDE;
    let mut entries = [0_u8; ACCUMULATOR_ENTRIES * STRIDE];
    for slot in 1..reader.count() {
        let Some(country) = reader.at(slot)? else {
            continue;
        };
        let mut header = [0_u8; COUNTRY_BYTES];
        let fields = memory.copy_records(
            RecordSources::Pointers(&[country.pointer]),
            &COUNTRY_LAYOUT,
            &mut header,
        );
        let accumulator = (fields >= 1)
            .then(|| Array::from_header(header[..16].try_into().unwrap(), STRIDE))
            .flatten()
            .ok_or("modifier accumulator header unreadable or invalid")?;
        let mut values = [engine_native_memory::modifier_cache::Value::default(); MODIFIERS];
        if accumulator.count as usize <= ACCUMULATOR_ENTRIES {
            let bytes = &mut entries[..accumulator.count as usize * STRIDE];
            if !bytes.is_empty() && !memory.copy(accumulator.data, bytes) {
                return Err("modifier accumulator entry unreadable");
            }
            let bytes = &*bytes;
            search(
                accumulator.count,
                |index| Ok(bytes[index as usize * STRIDE..][..16].try_into().unwrap()),
                sorted,
                &mut values,
            )?;
        } else {
            search(
                accumulator.count,
                |index| {
                    accumulator
                        .element(index, STRIDE)
                        .and_then(|at| read::<[u8; 16]>(memory, at))
                        .ok_or("modifier accumulator entry unreadable")
                },
                sorted,
                &mut values,
            )?;
        }
        let mut modifiers = [None; MODIFIERS];
        for &(key, column) in sorted {
            let value = values[column];
            modifiers[column] = Some(if value.present {
                effective_memo(memory, base, key, value.raw, memo)?
            } else {
                0
            });
        }
        if fields < 2 {
            return Err("allocated command power unreadable");
        }
        rows.command_power.push(
            &mut buffers.command_power,
            CommandPowerRow {
                canonical_slot: slot,
                allocated_raw: i64::from_le_bytes(header[16..24].try_into().unwrap()),
                maximum: modifiers[MAX_COMMAND_POWER],
                maximum_factor: modifiers[MAX_COMMAND_POWER_MULT],
                ace_effectiveness: modifiers[ACE_EFFECTIVENESS],
                ace_bonuses: modifiers[AIR_ACE_BONUSES],
            },
        )?;
        let flag = if slot < humans.count {
            Some(u32::from(autonomous.get(memory, slot)?))
        } else {
            None
        };
        let held = (fields >= 3)
            .then(|| Array::from_header(header[24..40].try_into().unwrap(), 8))
            .flatten()
            .ok_or("convoy reservations invalid")?;
        let start = rows.reservations_len;
        let words = held.count as usize * 2;
        *required_reservations += words;
        buffers.reservations.ensure(*required_reservations)?;
        let fits = buffers.reservations.len() - start >= words;
        let mut first = 0;
        while first < held.count {
            let count = pointers(
                memory,
                held,
                first,
                &mut list,
                "convoy reservation unreadable",
            )?;
            if list[..count].contains(&0) {
                return Err("convoy reservation unreadable or null");
            }
            let mut pairs = [0_u8; BATCH * RESERVATION];
            if memory.copy_records(
                RecordSources::Pointers(&list[..count]),
                &RESERVATION_LAYOUT,
                &mut pairs[..count * RESERVATION],
            ) != count
            {
                return Err("convoy reservation unreadable or null");
            }
            if fits {
                for (index, pair) in pairs[..count * RESERVATION]
                    .chunks_exact(RESERVATION)
                    .enumerate()
                {
                    let at = start + (first as usize + index) * 2;
                    buffers.reservations[at] = u32::from_le_bytes(pair[..4].try_into().unwrap());
                    buffers.reservations[at + 1] =
                        u32::from_le_bytes(pair[4..].try_into().unwrap());
                }
            }
            first += count as u32;
        }
        if fits {
            rows.reservations_len += words;
            rows.countries.push(
                &mut buffers.countries,
                CountryRow {
                    canonical_slot: slot,
                    volunteer_stockpile_planes: None,
                    modifiers,
                    autonomous: flag,
                    reservations_start: start,
                    reservations_len: words,
                },
            )?;
        } else {
            rows.countries.unread = rows
                .countries
                .unread
                .checked_add(1)
                .ok_or("raid input count overflow")?;
        }
        let roster = (fields >= 4)
            .then(|| Array::from_header(header[40..56].try_into().unwrap(), 8))
            .flatten()
            .ok_or("ace roster invalid")?;
        let mut first = 0;
        while first < roster.count {
            let count = pointers(memory, roster, first, &mut list, "ace unreadable")?;
            if list[..count].contains(&0) {
                return Err("ace unreadable");
            }
            let mut records = [0_u8; BATCH * ACE_BYTES];
            let copied = memory.copy_records(
                RecordSources::Pointers(&list[..count]),
                &ACE_LAYOUT,
                &mut records[..count * ACE_BYTES],
            );
            for (index, record) in records[..count * ACE_BYTES]
                .chunks_exact(ACE_BYTES)
                .enumerate()
            {
                if copied < index * ACE_FIELDS.len() + 1
                    || u64::from_le_bytes(record[..8].try_into().unwrap()) != ace_vtable
                {
                    return Err("ace vtable mismatch");
                }
                if copied < (index + 1) * ACE_FIELDS.len() {
                    return Err("ace fields unreadable");
                }
                let ace = list[index];
                let definition =
                    usize::try_from(u64::from_le_bytes(record[25..33].try_into().unwrap()))
                        .map_err(|_| "ace type unreadable")?;
                let type_terms = if definition == 0 {
                    AceTypeTerms {
                        range: 0,
                        speed: None,
                        flags: 1,
                    }
                } else {
                    type_ranges.get_or(definition, || {
                        ace_type_terms(
                            memory,
                            base,
                            definition
                                .checked_add(ACE_TYPE_MODIFIERS)
                                .ok_or("ace type modifier address overflow")?,
                            air_range.ok_or("air_range_factor key not given")?,
                            memo,
                        )
                    })?
                };
                let wing = u64::from_le_bytes(record[16..24].try_into().unwrap());
                let accumulator = ace
                    .checked_add(cace::MODIFIERS)
                    .ok_or("ace modifier address overflow")?;
                let key = air_range.ok_or("air_range_factor key not given")?;
                let (range, normalization, fuel_modifier, combat_modifiers) = if record[24] != 0 {
                    let (range, terms, fuel, combat) =
                        ace_range_with_normalization(memory, base, accumulator, key, memo)?;
                    (range, Some(terms), Some(fuel), Some(combat))
                } else {
                    (
                        effective(memory, base, accumulator, key, memo)?,
                        None,
                        None,
                        None,
                    )
                };
                rows.aces.push(
                    &mut buffers.aces,
                    AceRow {
                        ace: u64::from_le_bytes(record[8..16].try_into().unwrap()),
                        canonical_slot: slot,
                        wing,
                        alive: record[24],
                        range,
                        normalization,
                        fuel_modifier,
                        combat_modifiers,
                        type_range: type_terms.range,
                        type_speed_modifier_raw: (record[24] != 0)
                            .then_some(type_terms.speed)
                            .flatten(),
                        type_combat_flags: if record[24] != 0 { type_terms.flags } else { 0 },
                    },
                )?;
            }
            first += count as u32;
        }
        if !selected(slot) {
            continue;
        }
        let strategic = if slot < air.count {
            element(memory, air, slot, "strategic air country unreadable")?
        } else {
            0
        };
        if strategic != 0 {
            let mut lists = [0_u8; STRATEGIC_BYTES];
            let listed = memory.copy_records(
                RecordSources::Pointers(&[strategic]),
                &STRATEGIC_LAYOUT,
                &mut lists,
            );
            if listed == 0 || u64::from_le_bytes(lists[..8].try_into().unwrap()) != strategic_vtable
            {
                return Err("strategic air country vtable mismatch");
            }
            let mut ordinal = 0;
            for list_index in 0..2_u8 {
                let at = 8 + 16 * list_index as usize;
                let sites = (listed > 1 + list_index as usize)
                    .then(|| Array::from_header(lists[at..at + 16].try_into().unwrap(), 8))
                    .flatten()
                    .ok_or("air site list invalid")?;
                let mut first = 0;
                while first < sites.count {
                    let count = pointers(memory, sites, first, &mut list, "air site unreadable")?;
                    sites_batch(
                        memory,
                        &list[..count],
                        slot,
                        list_index,
                        [site_vtable, container_vtable],
                        &mut ordinal,
                        &mut rows.sites,
                        &mut buffers.sites,
                    )?;
                    first += count as u32;
                }
            }
        }
    }
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    reason = "the list, slot, list index and vtables locate one batch, and the ordinal, sites and output are caller-owned"
)]
fn sites_batch(
    memory: &impl Memory,
    list: &[usize],
    slot: u32,
    list_index: u8,
    [site_vtable, container_vtable]: [u64; 2],
    ordinal: &mut u32,
    sites: &mut Bounded,
    output: &mut engine_native_memory::walk::Buffer<'_, SiteRow>,
) -> Result<(), &'static str> {
    let count = list.len();
    let readable = list.iter().position(|&site| site == 0).unwrap_or(count);
    let mut identities = [0_u8; BATCH * SITE_BYTES];
    let completed = memory.copy_records(
        RecordSources::Pointers(&list[..readable]),
        &SITE_LAYOUT,
        &mut identities[..readable * SITE_BYTES],
    );
    let mut handles = [0_u64; BATCH];
    let mut addresses = [0_usize; BATCH];
    let mut owners = [usize::MAX; BATCH];
    let mut wanted = 0;
    let mut failure = None;
    for index in 0..count {
        let record = &identities[index * SITE_BYTES..][..SITE_BYTES];
        let fields = completed.saturating_sub(index * SITE_FIELDS.len()).min(2);
        if index >= readable
            || fields == 0
            || u64::from_le_bytes(record[..8].try_into().unwrap()) != site_vtable
        {
            failure = Some((index, "air site vtable mismatch"));
            break;
        }
        let Some(table) = (fields == 2)
            .then(|| Array::from_header(record[16..32].try_into().unwrap(), 8))
            .flatten()
        else {
            failure = Some((index, "air site containers invalid"));
            break;
        };
        handles[index] = u64::from_le_bytes(record[8..16].try_into().unwrap());
        if slot < table.count {
            let Some(address) = table.element(slot, 8) else {
                failure = Some((index, "air site container unreadable"));
                break;
            };
            addresses[wanted] = address;
            owners[wanted] = index;
            wanted += 1;
        }
    }
    let mut words = [0_u8; BATCH * 8];
    let found = memory.copy_records(
        RecordSources::Pointers(&addresses[..wanted]),
        &POINTER_LAYOUT,
        &mut words[..wanted * 8],
    );
    if found < wanted {
        return Err("air site container unreadable");
    }
    if let Some((_, reason)) = failure {
        return Err(reason);
    }
    let mut containers = [0_usize; BATCH];
    for (element, &owner) in owners[..wanted].iter().enumerate() {
        containers[owner] = usize::try_from(u64::from_le_bytes(
            words[element * 8..element * 8 + 8].try_into().unwrap(),
        ))
        .map_err(|_| "air site container unreadable")?;
    }
    let mut present = [0_usize; BATCH];
    let mut present_len = 0;
    for &container in &containers[..count] {
        if container != 0 {
            present[present_len] = container;
            present_len += 1;
        }
    }
    let mut records = [0_u8; BATCH * 16];
    if memory.copy_records(
        RecordSources::Pointers(&present[..present_len]),
        &CONTAINER_LAYOUT,
        &mut records[..present_len * 16],
    ) != present_len * 2
    {
        return Err("air site container capacity unreadable");
    }
    let mut next = 0;
    for index in 0..count {
        let capacity = if containers[index] == 0 {
            None
        } else {
            let record = &records[next * 16..next * 16 + 16];
            next += 1;
            if u64::from_le_bytes(record[..8].try_into().unwrap()) != container_vtable {
                return Err("air site container vtable mismatch");
            }
            Some(i64::from_le_bytes(record[8..].try_into().unwrap()))
        };
        sites.push(
            output,
            SiteRow {
                canonical_slot: slot,
                ordinal: *ordinal,
                list: list_index,
                base: handles[index],
                container_capacity_raw: capacity,
            },
        )?;
        *ordinal += 1;
    }
    Ok(())
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct StorageDemand {
    pub countries: usize,
    pub archetypes: usize,
    pub sites: usize,
    pub aces: usize,
    pub reservations: usize,
}

pub fn storage_demand(
    memory: &impl Memory,
    base: usize,
    state: usize,
) -> Result<StorageDemand, &'static str> {
    let countries = ccountry::Reader::new(memory, base, state)?;
    let manager = pointer(
        memory,
        state,
        cgame_state::STRATEGIC_AIR_MANAGER,
        "strategic air manager unreadable",
    )?;
    vtable(
        memory,
        base,
        manager,
        cstrategic_air_manager::VTABLE_RVA,
        "strategic air manager vtable mismatch",
    )?;
    let air = array(
        memory,
        manager,
        cstrategic_air_manager::COUNTRY_AIR,
        8,
        "strategic air country table invalid",
    )?;
    let mut demand = StorageDemand::default();
    let add = |target: &mut usize, count: usize| -> Result<(), &'static str> {
        *target = target
            .checked_add(count)
            .ok_or("raid input sizing demand overflow")?;
        Ok(())
    };
    for slot in 1..countries.count() {
        let Some(country) = countries.at(slot)? else {
            continue;
        };
        add(&mut demand.countries, 1)?;
        let held = array(
            memory,
            country.pointer,
            ccountry::CONVOY_STATE + cconvoys::RESERVATIONS,
            RESERVATION,
            "reservation header invalid",
        )?;
        add(&mut demand.reservations, held.count as usize * 2)?;
        let aces = array(
            memory,
            country.pointer,
            ccountry::ACES,
            8,
            "ace roster invalid",
        )?;
        add(&mut demand.aces, aces.count as usize)?;
        let production = cproduction_status::manager(memory, base, country)?;
        let pool = production
            .checked_add(cproduction_status::STOCKPILE_POOL)
            .ok_or("raid input sizing pool address overflow")?;
        add(
            &mut demand.archetypes,
            cequipment_variant_pool::allocation_entries(memory, base, pool)?.count as usize,
        )?;
        let strategic = if slot < air.count {
            element(memory, air, slot, "strategic air country unreadable")?
        } else {
            0
        };
        if strategic == 0 {
            continue;
        }
        vtable(
            memory,
            base,
            strategic,
            cstrategic_air::VTABLE_RVA,
            "strategic air country vtable mismatch",
        )?;
        for offset in [
            cstrategic_air::FIRST_AIR_SITES,
            cstrategic_air::SECOND_AIR_SITES,
        ] {
            let sites = array(memory, strategic, offset, 8, "air site list invalid")?;
            add(&mut demand.sites, sites.count as usize)?;
        }
    }
    Ok(demand)
}

pub fn required_reservations(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
) -> Result<usize, &'static str> {
    let reader = ccountry::Reader::new(memory, base, game_state)?;
    let mut words = 0_usize;
    for slot in 1..reader.count() {
        let Some(country) = reader.at(slot)? else {
            continue;
        };
        let held = country
            .pointer
            .checked_add(ccountry::CONVOY_STATE + cconvoys::RESERVATIONS)
            .and_then(|at| read::<[u8; 16]>(memory, at))
            .and_then(|header| Array::from_header(header, 8))
            .ok_or("convoy reservations invalid")?;
        words = words
            .checked_add(held.count as usize * 2)
            .ok_or("convoy reservation demand overflow")?;
    }
    Ok(words)
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    buffers: Buffers<'_>,
    selected: &dyn Fn(u32) -> bool,
) -> Walk {
    walk_with_volunteer_air(memory, base, game_state, buffers, selected, None)
}

pub fn walk_with_volunteer_air(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut buffers: Buffers<'_>,
    selected: &dyn Fn(u32) -> bool,
    mut volunteer_air: Option<&mut VolunteerAir>,
) -> Walk {
    buffers.memo.clear();
    let mut archetypes = Bounded::default();
    let mut rows = Sliced::default();
    let mut required_reservations = 0;
    let (stockpile, result) = match ccountry::Reader::new(memory, base, game_state) {
        Ok(reader) => (
            essentials(memory, base, buffers.essentials).and_then(|()| {
                stockpiles(
                    memory,
                    base,
                    &reader,
                    buffers.essentials,
                    &mut archetypes,
                    &mut buffers.archetypes,
                    volunteer_air.as_deref_mut(),
                )
            }),
            sliced(
                memory,
                base,
                game_state,
                &reader,
                &mut buffers,
                selected,
                &mut rows,
                &mut required_reservations,
            ),
        ),
        Err(reason) => (Err(reason), Err(reason)),
    };
    if stockpile.is_ok()
        && let Some(air) = volunteer_air.as_deref()
    {
        for row in &mut buffers.countries[..rows.countries.len] {
            row.volunteer_stockpile_planes = air.total(row.canonical_slot);
        }
    }
    let archetypes = match stockpile {
        Ok(()) => archetypes.outcome(),
        Err(reason) => Outcome::Unavailable { reason },
    };
    match result {
        Ok(()) => Walk {
            countries: rows.countries.outcome(),
            command_power: rows.command_power.outcome(),
            archetypes,
            sites: rows.sites.outcome(),
            aces: rows.aces.outcome(),
            reservations_len: rows.reservations_len,
            required_reservations,
        },
        Err(reason) => {
            let failed = Outcome::Unavailable { reason };
            Walk {
                countries: failed,
                command_power: failed,
                archetypes,
                sites: failed,
                aces: failed,
                reservations_len: 0,
                required_reservations,
            }
        }
    }
}

