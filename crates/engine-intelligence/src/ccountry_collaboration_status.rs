
use engine_sites::Rva;
use engine_native_memory::{
    Memory,
    country_identity::Country,
    cpdx_array::Array,
    read,
    walk::Outcome,
};
use engine_native::ccountry::{self, Reader};
use crate::ccountry_collaboration_data::{self, Row};

pub const VTABLE_RVA: Rva = Rva(0x02a3_7748);
pub const RELATIONS: usize = 0x28;
pub const OWNER: usize = 0x40;
pub const INCOMING_COUNTRIES: usize = 0x48;

#[derive(Clone, Copy)]
struct Status {
    outgoing: Array,
    incoming: Array,
}

fn status(memory: &impl Memory, base: usize, country: Country) -> Result<Status, &'static str> {
    let pointer = country
        .pointer
        .checked_add(ccountry::COLLABORATION_STATUS)
        .and_then(|address| read::<u64>(memory, address))
        .and_then(|pointer| usize::try_from(pointer).ok())
        .filter(|&pointer| pointer != 0)
        .ok_or("collaboration status pointer unreadable or null")?;
    let vtable = engine_sites::at(base, VTABLE_RVA)
        .ok_or("module address overflow")?;
    let owner_address = pointer
        .checked_add(OWNER)
        .ok_or("collaboration status address overflow")?;
    let mut actual_vtable = [0; 8];
    let mut actual_owner = [0; 8];
    let completed = memory.copy_scattered(
        [pointer, owner_address],
        &mut [&mut actual_vtable, &mut actual_owner],
    );
    if completed < 1 || u64::from_le_bytes(actual_vtable) != vtable as u64 {
        return Err("collaboration status vtable mismatch or unreadable");
    }
    if completed < 2 || u64::from_le_bytes(actual_owner) != country.pointer as u64 {
        return Err("collaboration status owner mismatch or unreadable");
    }
    let outgoing = pointer
        .checked_add(RELATIONS)
        .and_then(|address| Array::read(memory, address, 8))
        .ok_or("collaboration outgoing array unreadable or invalid")?;
    let incoming = pointer
        .checked_add(INCOMING_COUNTRIES)
        .and_then(|address| Array::read(memory, address, 4))
        .ok_or("collaboration incoming array unreadable or invalid")?;
    Ok(Status { outgoing, incoming })
}

fn incoming_country<M: Memory>(
    memory: &M,
    countries: &Reader<'_, M>,
    array: Array,
    index: u32,
) -> Result<Country, &'static str> {
    let raw = array
        .element(index, 4)
        .and_then(|address| read::<u32>(memory, address))
        .ok_or("collaboration incoming country unreadable")?;
    countries.resolve(raw)
}

fn relation(
    memory: &impl Memory,
    base: usize,
    array: Array,
    index: u32,
    source: u32,
) -> Result<Row, &'static str> {
    let pointer = array
        .element(index, 8)
        .and_then(|address| read::<u64>(memory, address))
        .and_then(|pointer| usize::try_from(pointer).ok())
        .filter(|&pointer| pointer != 0)
        .ok_or("collaboration relation pointer unreadable or null")?;
    ccountry_collaboration_data::read_row(memory, base, pointer, source)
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
        Ok((len, 0)) => Outcome::Rows { len },
        Ok((len, unread_rows)) => Outcome::Truncated { len, unread_rows },
        Err(reason) => Outcome::Unavailable { reason },
    }
}

fn walk_inner<M: Memory>(
    memory: &M,
    base: usize,
    game_state: usize,
    mut output: engine_native_memory::walk::Buffer<'_, Row>,
) -> Result<(usize, u32), &'static str> {
    let countries = Reader::new(memory, base, game_state)?;
    let mut observed = false;
    let mut len = 0_usize;
    let mut unread_rows = 0_u32;
    for slot in 1..countries.count() {
        let Some(country) = countries.at(slot)? else {
            continue;
        };
        observed = true;
        let own_status = status(memory, base, country)?;
        output.ensure(
            len.checked_add(own_status.outgoing.count as usize)
                .ok_or("collaboration row count overflow")?,
        )?;
        for index in 0..own_status.outgoing.count {
            if len == output.len() {
                unread_rows = unread_rows
                    .checked_add(own_status.outgoing.count - index)
                    .ok_or("collaboration omitted row count overflow")?;
                break;
            }
            let row = relation(memory, base, own_status.outgoing, index, country.id)?;
            let target = countries.resolve(row.target)?;
            if target.canonical_slot == country.canonical_slot {
                return Err("collaboration relation targets its source country");
            }
            let target_status = status(memory, base, target)?;
            let mut matches = 0_u32;
            for incoming in 0..target_status.incoming.count {
                if incoming_country(memory, &countries, target_status.incoming, incoming)?
                    .canonical_slot
                    == country.canonical_slot
                {
                    matches += 1;
                }
            }
            if matches != 1 {
                return Err(
                    "collaboration outgoing relation lacks unique reciprocal incoming link",
                );
            }
            output[len] = row;
            len += 1;
        }
        if unread_rows == 0 {
            for incoming in 0..own_status.incoming.count {
                let source = incoming_country(memory, &countries, own_status.incoming, incoming)?;
                if source.canonical_slot == country.canonical_slot {
                    return Err("collaboration incoming link targets its own country");
                }
                let source_status = status(memory, base, source)?;
                let mut matches = 0_u32;
                for index in 0..source_status.outgoing.count {
                    let row = relation(memory, base, source_status.outgoing, index, source.id)?;
                    if countries.resolve(row.target)?.canonical_slot == country.canonical_slot {
                        matches += 1;
                    }
                }
                if matches != 1 {
                    return Err(
                        "collaboration incoming link lacks unique reciprocal outgoing relation",
                    );
                }
            }
        }
    }
    if !observed {
        return Err("collaboration country table has no readable countries");
    }
    output[..len].sort_unstable_by_key(|row| (row.source, row.target));
    if output[..len]
        .windows(2)
        .any(|rows| (rows[0].source, rows[0].target) == (rows[1].source, rows[1].target))
    {
        return Err("duplicate collaboration source and target");
    }
    Ok((len, unread_rows))
}
