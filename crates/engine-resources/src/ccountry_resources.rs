
use engine_native_memory::{
    Memory,
    batch_fallback::{Batch, Link},
    cpdx_array::Array,
    memory::{RecordField, RecordLayout, RecordSources},
    read,
    walk::Outcome,
};
use engine_native::ccountry::{self, Ahead};
use crate::{cstrategic_resource, cstrategic_resource_pool};
use engine_sites::Rva;

pub const VTABLE_RVA: Rva = Rva(0x29d8f00);
pub const OWNER: usize = 0x20;
pub const PRODUCED_POOL: usize = 0x28;
pub const ADJUSTMENT_POOL: usize = 0xd8;
pub const IMPORTED_POOL: usize = 0x188;
pub const USED_POOL: usize = 0x238;
pub const SPECIAL_USED_VALUES: usize = 0x240;
pub const TO_EXPORT_POOL: usize = 0x450;
pub const BASE_EXPORT_POOL: usize = 0x500;
pub const EXPORTED_POOL: usize = 0x5b0;
pub const RESOURCE_ORIGINS: usize = 0x710;
pub const BUILDING_RESOURCE_OVERRIDES: usize = 0x7a0;
pub const OVERRIDE_STRIDE: usize = 0x20;
pub const OVERRIDE_BUILDING: usize = 0x00;
pub const OVERRIDE_RESOURCES: usize = 0x08;
pub const OVERRIDE_RESOURCE_STRIDE: usize = 0x10;
pub const EXPORT_BUCKETS: usize = 0x728;
pub const EXPORT_BUCKET_STRIDE: usize = 0x18;
pub const IMPORT_ROUTES: usize = 0x740;
pub const DELIVERY_ROUTES: usize = 0x788;

pub const SPECIAL_TOTAL_POOL: usize = 0x2e8;
pub const PRODUCTION_LINE_POOL: usize = 0x398;

const POOLS: [usize; 9] = [
    PRODUCED_POOL,
    ADJUSTMENT_POOL,
    IMPORTED_POOL,
    USED_POOL,
    SPECIAL_TOTAL_POOL,
    PRODUCTION_LINE_POOL,
    TO_EXPORT_POOL,
    BASE_EXPORT_POOL,
    EXPORTED_POOL,
];

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub country: u32,
    pub resource: u32,
    pub produced: i64,
    pub adjustment: i64,
    pub imported: i64,
    pub used: i64,
    pub special_total: i64,
    pub production_demand: i64,
    pub to_export: i64,
    pub base_export: i64,
    pub exported: i64,
}

pub fn storage_demand(
    memory: &impl Memory,
    base: usize,
    state: usize,
) -> Result<[usize; 3], &'static str> {
    storage_demand_with_country(memory, base, state, |_, _| Ok(()))
}

pub fn storage_demand_with_country(
    memory: &impl Memory,
    base: usize,
    state: usize,
    mut visit: impl FnMut(engine_native_memory::country_identity::Country, usize) -> Result<(), &'static str>,
) -> Result<[usize; 3], &'static str> {
    let definitions = crate::cstrategic_resource_database::Reader::new(memory, base)?
        .count()
        .saturating_sub(1) as usize;
    let countries = ccountry::Reader::new(memory, base, state)?;
    let mut pools = 0_usize;
    let mut exchanges = 0_usize;
    for slot in 1..countries.count() {
        let Some(country) = countries.at(slot)? else {
            continue;
        };
        let manager = resources(memory, base, &countries, country)?;
        visit(country, manager)?;
        let routes = manager
            .checked_add(IMPORT_ROUTES)
            .and_then(|at| Array::read(memory, at, 8))
            .ok_or("resource sizing import routes unreadable or invalid")?;
        pools = pools
            .checked_add(definitions)
            .ok_or("resource sizing row demand overflow")?;
        exchanges = exchanges
            .checked_add(routes.count as usize)
            .ok_or("resource sizing exchange demand overflow")?;
    }
    Ok([definitions, pools, exchanges])
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    descriptors: &[cstrategic_resource::Row],
    output: &mut Vec<Row>,
) -> Outcome {
    walk_buffer(
        memory,
        base,
        game_state,
        descriptors,
        engine_native_memory::walk::Buffer::Growing(output),
    )
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    descriptors: &[cstrategic_resource::Row],
    output: engine_native_memory::walk::Buffer<'_, Row>,
) -> Outcome {
    walk_buffer_with_country(memory, base, game_state, descriptors, output, |_, _| {})
}

pub fn walk_buffer_with_country(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    descriptors: &[cstrategic_resource::Row],
    mut output: engine_native_memory::walk::Buffer<'_, Row>,
    mut visit: impl FnMut(engine_native_memory::country_identity::Country, usize),
) -> Outcome {
    let result = (|| {
        let count = u32::try_from(descriptors.len())
            .ok()
            .and_then(|n| n.checked_add(1))
            .ok_or("resource descriptor count overflow")?;
        for (index, descriptor) in descriptors.iter().enumerate() {
            if descriptor.id != index as u32 + 1 {
                return Err("resource descriptor census is incomplete or unordered");
            }
        }
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        let mut found_country = false;
        let mut len = 0_usize;
        let mut unread_rows = 0_u32;
        let mut addresses = [0_usize; VALUE_CHUNK * 9];
        let mut records = [0_u8; VALUE_CHUNK * 9 * 12];
        let mut blocks = [[0_u8; VALUE_CHUNK * VALUE_STRIDE]; 9];
        let mut ahead = None;
        for slot in 1..countries.count() {
            let (listed, link) = Ahead::take(&mut ahead, &countries, slot);
            let Some(country) = listed? else {
                continue;
            };
            found_country = true;
            let pointer = resources_linked(memory, base, &countries, country, link)?;
            visit(country, pointer);
            let pools = pools(memory, base, pointer, count)?;
            ahead = Ahead::read(
                memory,
                &countries,
                slot + 1,
                ccountry::RESOURCES,
                |object| {
                    memory.prefetch(object, OWNER + 4);
                    for offset in POOLS {
                        if let Some(header) = object.checked_add(offset) {
                            memory.prefetch(header, 24);
                        }
                    }
                },
            );
            output.ensure(
                len.checked_add(descriptors.len())
                    .ok_or("country resource row count overflow")?,
            )?;
            let stored = descriptors.len().min(output.len() - len);
            let mut first = 0;
            while first < stored {
                let chunk = (stored - first).min(VALUE_CHUNK);
                let whole = value_blocks(memory, &pools, descriptors[first].id, chunk, &mut blocks);
                let mut outside = None;
                let mut completed = chunk * 9;
                if !whole {
                    engine_native_memory::batch_fallback::record(Batch::CountryResources);
                    (outside, completed) = value_records(
                        memory,
                        &pools,
                        &descriptors[first..first + chunk],
                        &mut addresses,
                        &mut records,
                    );
                }
                for slot in 0..chunk {
                    if outside == Some(slot) {
                        return Err("resource value outside pool");
                    }
                    if completed < (slot + 1) * 9 {
                        return Err("resource value record unreadable");
                    }
                    let descriptor = &descriptors[first + slot];
                    let mut values = [0_i64; 9];
                    for (value, pool) in values.iter_mut().enumerate() {
                        let record = if whole {
                            let start = slot * VALUE_STRIDE;
                            &blocks[value][start..start + 12]
                        } else {
                            let start = (slot * 9 + value) * 12;
                            &records[start..start + 12]
                        };
                        *pool = cstrategic_resource_pool::from_record(
                            record.try_into().unwrap(),
                            descriptor.token,
                        )?;
                    }
                    output[len] = Row {
                        country: country.id,
                        resource: descriptor.id,
                        produced: values[0],
                        adjustment: values[1],
                        imported: values[2],
                        used: values[3],
                        special_total: values[4],
                        production_demand: values[5],
                        to_export: values[6],
                        base_export: values[7],
                        exported: values[8],
                    };
                    len += 1;
                }
                first += chunk;
            }
            for _ in stored..descriptors.len() {
                unread_rows = unread_rows
                    .checked_add(1)
                    .ok_or("resource unread row count overflow")?;
            }
        }
        if !found_country {
            return Err("country table has no readable countries");
        }
        Ok(if unread_rows == 0 {
            Outcome::Rows { len }
        } else {
            Outcome::Truncated { len, unread_rows }
        })
    })();
    result.unwrap_or_else(|reason| Outcome::Unavailable { reason })
}

pub(crate) fn resources<M: Memory>(
    memory: &M,
    base: usize,
    countries: &ccountry::Reader<'_, M>,
    country: engine_native_memory::country_identity::Country,
) -> Result<usize, &'static str> {
    resources_linked(memory, base, countries, country, Link::Unread)
}

fn resources_linked<M: Memory>(
    memory: &M,
    base: usize,
    countries: &ccountry::Reader<'_, M>,
    country: engine_native_memory::country_identity::Country,
    link: Link,
) -> Result<usize, &'static str> {
    let pointer = link
        .resolve(
            memory,
            country,
            ccountry::RESOURCES,
            Batch::CountryResources,
        )
        .and_then(|p| usize::try_from(p).ok())
        .filter(|&p| p != 0)
        .ok_or("country resources pointer unreadable or null")?;
    let expected = engine_sites::at(base, VTABLE_RVA).ok_or("module address overflow")?;
    const FIELDS: [RecordField; 2] = engine_native_memory::memory::packed_fields([(0, 8), (OWNER, 4)]);
    const LAYOUT: RecordLayout<'static> =
        RecordLayout::new(&FIELDS, 12).expect("valid record layout");
    let owner = if pointer.checked_add(OWNER + 4).is_some() {
        let mut bytes = [0_u8; 12];
        let copied = memory.copy_records(RecordSources::Pointers(&[pointer]), &LAYOUT, &mut bytes);
        if copied < 1 || u64::from_le_bytes(bytes[..8].try_into().unwrap()) != expected as u64 {
            return Err("country resources vtable mismatch");
        }
        if copied < 2 {
            return Err("country resources owner unreadable");
        }
        u32::from_le_bytes(bytes[8..12].try_into().unwrap())
    } else {
        if read::<u64>(memory, pointer) != Some(expected as u64) {
            return Err("country resources vtable mismatch");
        }
        return Err("country resources owner unreadable");
    };
    if countries.resolve(owner)?.pointer != country.pointer {
        return Err("country resources owner disagrees with country");
    }
    Ok(pointer)
}

fn pools(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
    count: u32,
) -> Result<[Array; 9], &'static str> {
    let mut addresses = [0_usize; 9];
    for (address, offset) in addresses.iter_mut().zip(POOLS) {
        *address = pointer
            .checked_add(offset)
            .ok_or("resource pool address overflow")?;
    }
    let mut headers = [[0_u8; 24]; 9];
    if memory
        .copy_scattered_prefetched(addresses, &mut headers.each_mut().map(|h| h.as_mut_slice()))
        != 9
    {
        return Err("resource pool header unreadable");
    }
    let mut pools = [Array { data: 0, count: 0 }; 9];
    for (pool, header) in pools.iter_mut().zip(headers) {
        *pool = cstrategic_resource_pool::from_header(base, header, count)?;
    }
    Ok(pools)
}

fn value_blocks(
    memory: &impl Memory,
    pools: &[Array; 9],
    first: u32,
    chunk: usize,
    blocks: &mut [[u8; VALUE_CHUNK * VALUE_STRIDE]; 9],
) -> bool {
    let len = (chunk - 1) * VALUE_STRIDE + 12;
    let last = first + (chunk as u32 - 1);
    let mut starts = [0_usize; 9];
    for (start, pool) in starts.iter_mut().zip(pools) {
        match (
            pool.element(first, VALUE_STRIDE),
            pool.element(last, VALUE_STRIDE),
        ) {
            (Some(element), Some(_)) => *start = element,
            _ => return false,
        }
    }
    memory.copy_scattered_prefetched(
        starts,
        &mut blocks.each_mut().map(|block| &mut block[..len]),
    ) == 9
}

fn value_records(
    memory: &impl Memory,
    pools: &[Array; 9],
    descriptors: &[cstrategic_resource::Row],
    addresses: &mut [usize; VALUE_CHUNK * 9],
    records: &mut [u8; VALUE_CHUNK * 9 * 12],
) -> (Option<usize>, usize) {
    let mut outside = None;
    'stage: for (slot, descriptor) in descriptors.iter().enumerate() {
        for (pool, address) in pools.iter().zip(&mut addresses[slot * 9..slot * 9 + 9]) {
            match pool.element(descriptor.id, VALUE_STRIDE) {
                Some(element) => *address = element,
                None => {
                    outside = Some(slot);
                    break 'stage;
                }
            }
        }
    }
    let staged = outside.unwrap_or(descriptors.len());
    let completed = memory.copy_records(
        RecordSources::Pointers(&addresses[..staged * 9]),
        &VALUE_LAYOUT,
        &mut records[..staged * 9 * 12],
    );
    (outside, completed)
}

const VALUE_CHUNK: usize = 32;
const VALUE_STRIDE: usize = cstrategic_resource_pool::VALUE_STRIDE;
const VALUE_FIELD: [RecordField; 1] = [RecordField {
    source_offset: 0,
    destination_offset: 0,
    len: 12,
}];
const VALUE_LAYOUT: RecordLayout<'static> =
    RecordLayout::new(&VALUE_FIELD, 12).expect("valid record layout");
