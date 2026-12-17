
use engine_sites::Rva;
pub const VTABLE_RVA: Rva = Rva(0x02a0_1090);
pub const REGION: usize = 0x08;
pub const ENTRIES: usize = 0x40;
pub const ENTRY_COUNT: usize = 0x4c;

use engine_native_memory::{Memory, cpdx_array::Array, read, read_slice, walk::Outcome};
use crate::{cdominance_values as values, naval_dominance_entry as entry};
use engine_native::cgame_state;
use engine_native_parts::cstrategic_region;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub region: u32,
    pub region_slot: u32,
    pub country: u32,
    pub current: i64,
    pub base_target: i64,
    pub target: i64,
    pub individual_ratio: i64,
    pub previous: i64,
    pub decline_from: i64,
}

impl Row {
    pub fn key(self) -> u64 {
        (u64::from(self.region) << 32) | u64::from(self.country)
    }
}

pub fn count(memory: &impl Memory, base: usize, game_state: usize) -> Outcome {
    walk_buffer(memory, base, game_state, engine_native_memory::walk::Buffer::Count)
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<Row>,
) -> Outcome {
    walk_buffer(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(output),
    )
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: engine_native_memory::walk::Buffer<'_, Row>,
) -> Outcome {
    match walk_inner(memory, base, game_state, output) {
        Ok(outcome) => outcome,
        Err(reason) => Outcome::Unavailable { reason },
    }
}

fn walk_inner(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: engine_native_memory::walk::Buffer<'_, Row>,
) -> Result<Outcome, &'static str> {
    let regions = game_state
        .checked_add(cgame_state::STRATEGIC_REGIONS)
        .and_then(|address| Array::read(memory, address, 8))
        .filter(|array| array.count != 0)
        .ok_or("naval supremacy region roster unreadable or invalid")?;
    let region_vtable = engine_sites::at(base, cstrategic_region::VTABLE_RVA)
        .ok_or("module address overflow")? as u64;
    let secondary_vtable = engine_sites::at(base, cstrategic_region::SECONDARY_VTABLE_RVA)
        .ok_or("module address overflow")? as u64;
    let dominance_vtable = engine_sites::at(base, VTABLE_RVA)
        .ok_or("module address overflow")? as u64;
    let values_vtable = engine_sites::at(base, values::VTABLE_RVA)
        .ok_or("module address overflow")? as u64;
    let mut len = 0_usize;
    let mut unread_rows = 0_u32;
    const ROWS_PER_COPY: usize = 32;
    let mut buffer = [0_u8; ROWS_PER_COPY * entry::STRIDE];
    for ordinal in 1..regions.count {
        let pointer = regions
            .element(ordinal, 8)
            .and_then(|address| read::<u64>(memory, address))
            .and_then(|value| usize::try_from(value).ok())
            .ok_or("naval supremacy region pointer unreadable")?;
        if pointer == 0 {
            continue;
        }
        let mut vtables = [0; 16];
        let mut identity = [0; cstrategic_region::RUNTIME_SLOT - cstrategic_region::ID + 4];
        let mut dominance = [0; 8];
        let copied = memory.copy_scattered(
            [
                pointer,
                pointer.checked_add(cstrategic_region::ID).unwrap_or(0),
                pointer
        .checked_add(cstrategic_region::postern_offset(cstrategic_region::NAVAL_DOMINANCE))
                    .unwrap_or(0),
            ],
            &mut [&mut vtables, &mut identity, &mut dominance],
        );
        if copied != 3 {
            return Err("naval supremacy region unreadable");
        }
        if u64_at(&vtables, 0) != region_vtable
            || u64_at(&vtables, cstrategic_region::SECONDARY) != secondary_vtable
        {
            return Err("naval supremacy region vtable mismatch");
        }
        let region = u32_at(&identity, 0);
        let region_slot = u32_at(
            &identity,
            cstrategic_region::RUNTIME_SLOT - cstrategic_region::ID,
        );
        if region_slot != ordinal {
            return Err("naval supremacy region roster identity mismatch");
        }
        let dominance = usize::try_from(u64::from_le_bytes(dominance))
            .ok()
            .filter(|&address| address != 0)
            .ok_or("naval supremacy container null or invalid")?;
        let owner =
            read::<[u8; 16]>(memory, dominance).ok_or("naval supremacy container unreadable")?;
        if u64_at(&owner, 0) != dominance_vtable || u64_at(&owner, REGION) != pointer as u64 {
            return Err("naval supremacy container identity mismatch");
        }
        let entries = dominance
            .checked_add(ENTRIES)
            .and_then(|address| Array::read(memory, address, entry::STRIDE))
            .ok_or("naval supremacy values vector unreadable or invalid")?;
        output.ensure(
            len.checked_add(entries.count as usize)
                .ok_or("naval supremacy row count overflow")?,
        )?;
        let available = output.len().saturating_sub(len).min(entries.count as usize);
        unread_rows = unread_rows
            .checked_add(entries.count - available as u32)
            .ok_or("naval supremacy row count overflow")?;
        let mut first = 0;
        while first < available {
            let count = (available - first).min(ROWS_PER_COPY);
            let address = entries
                .element(first as u32, entry::STRIDE)
                .ok_or("naval supremacy values address overflow")?;
            if !read_slice(memory, address, &mut buffer[..count * entry::STRIDE]) {
                return Err("naval supremacy values unreadable");
            }
            for raw in buffer[..count * entry::STRIDE].chunks_exact(entry::STRIDE) {
                let country = u32_at(raw, entry::COUNTRY_KEY);
                let object = &raw[entry::VALUES..];
                if u64_at(object, 0) != values_vtable
                    || u32_at(object, values::COUNTRY) != country
                    || u64_at(object, values::REGION) != pointer as u64
                {
                    return Err("naval supremacy value identity mismatch");
                }
                output[len] = Row {
                    region,
                    region_slot,
                    country,
                    current: u64_at(object, values::CURRENT) as i64,
                    base_target: u64_at(object, values::BASE_TARGET) as i64,
                    target: u64_at(object, values::TARGET) as i64,
                    individual_ratio: u64_at(object, values::INDIVIDUAL_RATIO) as i64,
                    previous: u64_at(object, values::PREVIOUS) as i64,
                    decline_from: u64_at(object, values::DECLINE_FROM) as i64,
                };
                len += 1;
            }
            first += count;
        }
    }
    Ok(if unread_rows == 0 {
        Outcome::Rows { len }
    } else {
        Outcome::Truncated { len, unread_rows }
    })
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("fixed span"))
}

fn u64_at(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("fixed span"))
}
