
use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    memory::read_slice,
    read,
    walk::Outcome,
};
use engine_native::ccountry;
use crate::country_intel_row;
use engine_sites::Rva;

pub const VTABLE_RVA: Rva = Rva(0x029d_bb28);
pub const CONSTRUCTOR_RVA: Rva = Rva(0x00d6_3480);
pub const SIZE: usize = 0xf0;
pub const OWNER: usize = 0x08;
pub const DATA: usize = 0x10;
pub const CAPACITY: usize = 0x18;
pub const COUNT: usize = 0x1c;

pub fn native_rows(memory: &impl Memory, base: usize, game_state: usize) -> Option<usize> {
    let countries = ccountry::Reader::new(memory, base, game_state).ok()?;
    let expected = engine_sites::at(base, VTABLE_RVA)? as u64;
    let reserved = countries.reserved();
    let mut total = 0_usize;
    for slot in 1..countries.count() {
        let Ok(Some(country)) = countries.at(slot) else {
            continue;
        };
        let Some(table) = country
            .pointer
            .checked_add(ccountry::INTEL_TABLE)
            .and_then(|address| read::<u64>(memory, address))
            .and_then(|value| usize::try_from(value).ok())
            .filter(|&table| table != 0)
        else {
            continue;
        };
        if read::<u64>(memory, table) != Some(expected) {
            continue;
        }
        let Some(vector) = table
            .checked_add(DATA)
            .and_then(|address| read::<[u8; 16]>(memory, address))
            .and_then(|header| Array::from_header(header, country_intel_row::STRIDE))
        else {
            continue;
        };
        total = total.saturating_add(vector.count as usize);
    }
    if let Ok((_, count)) = reserved_vector_at(memory, base, reserved, &mut None, &mut |_, _, _| {})
    {
        total = total.saturating_add(count as usize);
    }
    Some(total)
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<country_intel_row::Row>,
    scratch: &mut [u8],
) -> Outcome {
    walk_buffer(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(output),
        scratch,
    )
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: engine_native_memory::walk::Buffer<'_, country_intel_row::Row>,
    scratch: &mut [u8],
) -> Outcome {
    match ccountry::Reader::new(memory, base, game_state) {
        Ok(countries) => walk_in_reader(
            memory,
            base,
            &countries,
            output.suffix(0),
            scratch,
            &mut |_, _, _| {},
        ),
        Err(reason) => Outcome::Unavailable { reason },
    }
}

pub fn walk_slot_range(
    memory: &impl Memory,
    base: usize,
    countries: &ccountry::Reader<'_, impl Memory>,
    slots: std::ops::Range<u32>,
    mut output: engine_native_memory::walk::Buffer<'_, country_intel_row::Row>,
    scratch: &mut [u8],
    visit: &mut dyn FnMut(u32, usize, usize),
) -> Result<(usize, u32, bool), &'static str> {
    let expected = engine_sites::at(base, VTABLE_RVA).ok_or("module address overflow")? as u64;
    if scratch.len() < country_intel_row::STRIDE {
        return Err("country intel scratch holds no record");
    }
    let mut len = 0_usize;
    let mut unread_rows = 0_u32;
    let mut found_country = false;
    for slot in slots {
        let Some(country) = countries.at(slot)? else {
            continue;
        };
        found_country = true;
        let table = country
            .pointer
            .checked_add(ccountry::INTEL_TABLE)
            .and_then(|address| read::<u64>(memory, address))
            .and_then(|value| usize::try_from(value).ok())
            .ok_or("country intel table unreadable")?;
        if table == 0 {
            continue;
        }
        if read::<u64>(memory, table) != Some(expected) {
            return Err("country intel vtable mismatch");
        }
        visit(country.id, table, country.pointer);
        let header = table
            .checked_add(DATA)
            .and_then(|address| read::<[u8; 16]>(memory, address))
            .ok_or("country intel vector header unreadable")?;
        let data = usize::try_from(u64::from_le_bytes(header[..8].try_into().unwrap()))
            .map_err(|_| "country intel data pointer overflow")?;
        let capacity = i32::from_le_bytes(header[8..12].try_into().unwrap());
        let count = i32::from_le_bytes(header[12..].try_into().unwrap());
        if count <= 0 {
            if count < 0 || capacity < 0 {
                return Err("country intel vector count or capacity is negative");
            }
            continue;
        }
        if count > capacity {
            return Err("country intel vector count exceeds its capacity");
        }
        let count = count as u32;
        let span = (count as usize)
            .checked_mul(country_intel_row::STRIDE)
            .ok_or("country intel span overflow")?;
        if data == 0 || data.checked_add(span).is_none() {
            return Err("country intel data pointer is null or overflows");
        }
        let (written, unread) =
            copy_rows(memory, country.id, data, count, output.suffix(len), scratch)?;
        len += written;
        unread_rows = unread_rows
            .checked_add(unread)
            .ok_or("country intel unread row count overflow")?;
    }
    Ok((len, unread_rows, found_country))
}

pub fn walk_reserved_only(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    positive_len: usize,
    mut output: engine_native_memory::walk::Buffer<'_, country_intel_row::Row>,
    scratch: &mut [u8],
    visit: &mut dyn FnMut(u32, usize, usize),
) -> ReservedCapture {
    let countries = match ccountry::Reader::new(memory, base, game_state) {
        Ok(countries) => countries,
        Err(reason) => {
            return ReservedCapture {
                outcome: Outcome::Unavailable { reason },
                vector_count: Err("reserved country intel prerequisite positive table incomplete"),
                reserved_required: 0,
                reserved_reached: false,
            };
        }
    };
    let positive = Outcome::Rows { len: positive_len };
    let mut known_count = None;
    let mut written = 0;
    let mut required = 0;
    let vector_count = (|| {
        let (data, count) =
            reserved_vector_at(memory, base, countries.reserved(), &mut known_count, visit)?;
        if count == 0 {
            return Ok(0);
        }
        let (stored, unread) =
            copy_rows(memory, 0, data, count, output.suffix(positive_len), scratch)?;
        required = positive_len
            .checked_add(stored)
            .and_then(|n| n.checked_add(unread as usize))
            .ok_or("reserved country intel row demand overflow")?;
        if unread != 0 {
            return Err("reserved country intel row arena too small");
        }
        written = stored;
        Ok(count)
    })();
    if required == 0 {
        required = known_count.map_or(0, |count| positive_len.saturating_add(count as usize));
    }
    ReservedCapture {
        outcome: if vector_count.is_ok() {
            Outcome::Rows {
                len: positive_len + written,
            }
        } else {
            positive
        },
        vector_count,
        reserved_required: required,
        reserved_reached: true,
    }
}

fn walk_in_reader(
    memory: &impl Memory,
    base: usize,
    countries: &ccountry::Reader<'_, impl Memory>,
    output: engine_native_memory::walk::Buffer<'_, country_intel_row::Row>,
    scratch: &mut [u8],
    visit: &mut dyn FnMut(u32, usize, usize),
) -> Outcome {
    match walk_slot_range(memory, base, countries, 1..countries.count(), output, scratch, visit) {
        Ok((_, _, false)) => Outcome::Unavailable {
            reason: "country table has no readable countries",
        },
        Ok((len, 0, true)) => Outcome::Rows { len },
        Ok((len, unread_rows, true)) => Outcome::Truncated { len, unread_rows },
        Err(reason) => Outcome::Unavailable { reason },
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ReservedCapture {
    pub outcome: Outcome,
    pub vector_count: Result<u32, &'static str>,
    pub reserved_required: usize,
    pub reserved_reached: bool,
}

pub fn walk_with_reserved_visit(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: engine_native_memory::walk::Buffer<'_, country_intel_row::Row>,
    scratch: &mut [u8],
    visit: &mut dyn FnMut(u32, usize, usize),
) -> ReservedCapture {
    let countries = match ccountry::Reader::new(memory, base, game_state) {
        Ok(countries) => countries,
        Err(reason) => {
            return ReservedCapture {
                outcome: Outcome::Unavailable { reason },
                vector_count: Err("reserved country intel prerequisite positive table incomplete"),
                reserved_required: 0,
                reserved_reached: false,
            };
        }
    };
    let positive = walk_in_reader(memory, base, &countries, output.suffix(0), scratch, visit);
    let Outcome::Rows { len } = positive else {
        return ReservedCapture {
            outcome: positive,
            vector_count: Err("reserved country intel prerequisite positive table incomplete"),
            reserved_required: 0,
            reserved_reached: false,
        };
    };
    let mut known_count = None;
    let mut written = 0;
    let mut required = 0;
    let vector_count = (|| {
        let (data, count) =
            reserved_vector_at(memory, base, countries.reserved(), &mut known_count, visit)?;
        if count == 0 {
            return Ok(0);
        }
        let (stored, unread) = copy_rows(memory, 0, data, count, output.suffix(len), scratch)?;
        required = len
            .checked_add(stored)
            .and_then(|n| n.checked_add(unread as usize))
            .ok_or("reserved country intel row demand overflow")?;
        if unread != 0 {
            return Err("reserved country intel row arena too small");
        }
        written = stored;
        Ok(count)
    })();
    if required == 0 {
        required = known_count.map_or(0, |count| len.saturating_add(count as usize));
    }
    ReservedCapture {
        outcome: if vector_count.is_ok() {
            Outcome::Rows { len: len + written }
        } else {
            positive
        },
        vector_count,
        reserved_required: required,
        reserved_reached: true,
    }
}

fn reserved_vector_at(
    memory: &impl Memory,
    base: usize,
    country: Result<engine_native_memory::country_identity::Country, &'static str>,
    known_count: &mut Option<u32>,
    visit: &mut dyn FnMut(u32, usize, usize),
) -> Result<(usize, u32), &'static str> {
    let country = country?;
    let table = country
        .pointer
        .checked_add(ccountry::INTEL_TABLE)
        .and_then(|address| read::<u64>(memory, address))
        .and_then(|pointer| usize::try_from(pointer).ok())
        .filter(|pointer| *pointer != 0)
        .ok_or("reserved country intel table unreadable or null")?;
    let identity =
        read::<[u8; 12]>(memory, table).ok_or("reserved country intel identity unreadable")?;
    let expected = engine_sites::at(base, VTABLE_RVA).ok_or("module address overflow")? as u64;
    if u64::from_le_bytes(identity[..8].try_into().unwrap()) != expected {
        return Err("reserved country intel vtable mismatch");
    }
    if u32::from_le_bytes(identity[8..].try_into().unwrap()) != 0 {
        return Err("reserved country intel owner mismatch");
    }
    visit(0, table, country.pointer);
    let header = table
        .checked_add(DATA)
        .and_then(|address| read::<[u8; 16]>(memory, address))
        .ok_or("reserved country intel vector header unreadable")?;
    let capacity = i32::from_le_bytes(header[8..12].try_into().unwrap());
    let count = i32::from_le_bytes(header[12..].try_into().unwrap());
    if count < 0 || capacity < 0 || count > capacity {
        return Err("reserved country intel vector count or capacity invalid");
    }
    let count = count as u32;
    if count == 0 {
        *known_count = Some(0);
        return Ok((0, 0));
    }
    let data = usize::try_from(u64::from_le_bytes(header[..8].try_into().unwrap()))
        .map_err(|_| "reserved country intel data pointer overflow")?;
    let span = (count as usize)
        .checked_mul(country_intel_row::STRIDE)
        .ok_or("reserved country intel span overflow")?;
    if data == 0 || data.checked_add(span).is_none() {
        return Err("reserved country intel data pointer is null or overflows");
    }
    *known_count = Some(count);
    Ok((data, count))
}

fn copy_rows(
    memory: &impl Memory,
    owner: u32,
    data: usize,
    count: u32,
    mut output: engine_native_memory::walk::Buffer<'_, country_intel_row::Row>,
    scratch: &mut [u8],
) -> Result<(usize, u32), &'static str> {
    let batch = scratch.len() / country_intel_row::STRIDE;
    if batch == 0 {
        return Err("country intel scratch holds no record");
    }
    let (mut len, mut unread, mut index) = (0_usize, 0_u32, 0);
    while index < count as usize {
        let chunk = (count as usize - index).min(batch);
        let address = data
            .checked_add(index * country_intel_row::STRIDE)
            .ok_or("country intel record address overflow")?;
        let span = &mut scratch[..chunk * country_intel_row::STRIDE];
        if !read_slice(memory, address, span) {
            return Err("country intel record batch unreadable");
        }
        for (offset, record) in span.chunks_exact(country_intel_row::STRIDE).enumerate() {
            let at = index + offset;
            let row =
                country_intel_row::Row::from_bytes(owner, at as u32, record.try_into().unwrap());
            if at + 1 != count as usize && row.is_zero() {
                continue;
            }
            output.ensure(
                len.checked_add(1)
                    .ok_or("country intel sparse row demand overflow")?,
            )?;
            if len == output.len() {
                unread = unread
                    .checked_add(1)
                    .ok_or("country intel unread row count overflow")?;
            } else {
                output[len] = row;
                len += 1;
            }
        }
        index += chunk;
    }
    Ok((len, unread))
}
