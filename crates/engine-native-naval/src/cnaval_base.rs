use engine_native_parts::cnaval_base_layout::{HOLDER, HOLDER_COUNTRY, PROVINCE_ID, VTABLE_RVA};

use engine_sites::Rva;
pub const CONSTRUCT_RVA: Rva = Rva(0x00f1_2e40);
pub const SIZE: usize = 0x58;
pub const HEALTHY_LEVEL: usize = 0x14;
pub const LEVEL: usize = 0x18;

pub const COUNTRY_LIST: usize = 0x40;

use engine_native_memory::{
    Memory,
    cpdx_array::{Array, copy_u32s},
    memory::{RecordField, RecordLayout, RecordSources},
    read,
    walk::Outcome,
};
use engine_native::cgame_state;
use engine_native_parts::rail_anchor_selector as map;

const BASE_BATCH: usize = 64;
const BASE_RECORD_STRIDE: usize = 44;
const BASE_FIELDS: [RecordField; 2] = [
    RecordField {
        source_offset: 0,
        destination_offset: 0,
        len: 28,
    },
    RecordField {
        source_offset: COUNTRY_LIST,
        destination_offset: 28,
        len: 16,
    },
];
const BASE_LAYOUT: RecordLayout<'static> = match RecordLayout::new(&BASE_FIELDS, BASE_RECORD_STRIDE)
{
    Some(layout) => layout,
    None => unreachable!(),
};
const HOLDER_FIELDS: [RecordField; 1] = [RecordField {
    source_offset: HOLDER_COUNTRY,
    destination_offset: 0,
    len: 4,
}];
const HOLDER_LAYOUT: RecordLayout<'static> = match RecordLayout::new(&HOLDER_FIELDS, 4) {
    Some(layout) => layout,
    None => unreachable!(),
};

pub fn country_text(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    country: u32,
) -> Result<Vec<u8>, &'static str> {
    let array = if country == 0 {
        engine_sites::at(base, engine_native_parts::ccountry_database::SINGLETON_RVA)
            .and_then(|address| read::<u64>(memory, address))
            .and_then(|pointer| usize::try_from(pointer).ok())
            .filter(|&pointer| pointer != 0)
            .and_then(|pointer| {
                Array::read(
                    memory,
                    pointer + engine_native_parts::ccountry_database::TAGS,
                    engine_native_memory::msvc_string::STRIDE,
                )
            })
    } else {
        game_state
            .checked_add(cgame_state::COUNTRY_TAGS)
            .and_then(|address| Array::read(memory, address, engine_native_memory::msvc_string::STRIDE))
    }
    .ok_or("naval base raw country tag array unreadable")?;
    let address = array
        .element(country, engine_native_memory::msvc_string::STRIDE)
        .ok_or("naval base raw country tag is outside its string array")?;
    let mut bytes = Vec::new();
    engine_native_memory::msvc_string::append(memory, address, &mut bytes, &mut 0)?;
    Ok(bytes)
}

const ENTRY_STRIDE: usize = 0x18;
const ENTRY_DISTANCE: usize = 0x04;
const ENTRY_KEY: usize = 0x08;
const ENTRY_VALUE: usize = 0x10;
const TERMINAL_DISTANCE: u8 = 0xff;
const CHUNK: usize = 512;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub province: u32,
    pub country: u32,
    pub level: i32,
    pub healthy_level: i32,
    pub countries_start: usize,
    pub countries_len: u32,
    pub countries_unreadable: bool,
}

impl Row {
    pub fn key(self) -> u128 {
        u128::from(self.province)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Walk {
    pub outcome: Outcome,
    pub countries: usize,
    pub required_countries: usize,
}

pub fn count(memory: &impl Memory, base: usize, game_state: usize) -> Walk {
    walk_buffer(memory, base, game_state, engine_native_memory::walk::Buffer::Count, engine_native_memory::walk::Buffer::Count)
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    rows: &mut Vec<Row>,
    countries: &mut Vec<u32>,
) -> Walk {
    walk_buffer(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(rows),
        engine_native_memory::walk::Buffer::Growing(countries),
    )
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    rows: engine_native_memory::walk::Buffer<'_, Row>,
    countries: engine_native_memory::walk::Buffer<'_, u32>,
) -> Walk {
    walk_buffer_observed(memory, base, game_state, rows, countries, |_, _| {})
}

pub fn walk_observed(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    rows: &mut Vec<Row>,
    countries: &mut Vec<u32>,
    observe: impl FnMut(usize, &Row),
) -> Walk {
    walk_buffer_observed(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(rows),
        engine_native_memory::walk::Buffer::Growing(countries),
        observe,
    )
}

fn walk_buffer_observed(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut rows: engine_native_memory::walk::Buffer<'_, Row>,
    mut countries: engine_native_memory::walk::Buffer<'_, u32>,
    mut observe: impl FnMut(usize, &Row),
) -> Walk {
    let mut used = 0_usize;
    let mut required = 0_usize;
    let result = (|| {
        let table = game_state
            .checked_add(cgame_state::STRATEGIC_NAVY_MANAGER)
            .and_then(|at| read::<u64>(memory, at))
            .and_then(|pointer| usize::try_from(pointer).ok())
            .filter(|&pointer| pointer != 0)
            .ok_or("naval base map unreadable or null")?;
        let buckets = table
            .checked_add(map::BUCKETS)
            .and_then(|at| read::<u64>(memory, at))
            .and_then(|pointer| usize::try_from(pointer).ok())
            .filter(|&pointer| pointer != 0)
            .ok_or("naval base bucket array unreadable or null")?;
        let mask = table
            .checked_add(map::MASK)
            .and_then(|at| read::<u32>(memory, at))
            .ok_or("naval base map mask unreadable")?;
        let probe = table
            .checked_add(map::MAX_PROBE)
            .and_then(|at| read::<u8>(memory, at))
            .ok_or("naval base map probe unreadable")?;
        let capacity = mask.checked_add(1).ok_or("naval base map mask overflow")?;
        if !capacity.is_power_of_two() || probe == TERMINAL_DISTANCE {
            return Err("naval base map header invalid");
        }
        let cells = capacity as usize + usize::from(probe) + 1;
        let expected = engine_sites::at(base, VTABLE_RVA)
            .ok_or("module address overflow")? as u64;
        let mut buffer = [0_u8; CHUNK * ENTRY_STRIDE];
        let mut batch_ptrs = [0_usize; BASE_BATCH];
        let mut batch_provinces = [0_u32; BASE_BATCH];
        let mut batch_records = [0_u8; BASE_BATCH * BASE_RECORD_STRIDE];
        let mut holder_ptrs = [0_usize; BASE_BATCH];
        let mut holder_countries = [0_u8; BASE_BATCH * 4];
        let mut len = 0_usize;
        let mut unread = 0_u32;
        let mut first = 0;
        while first < cells {
            let count = CHUNK.min(cells - first);
            let at = buckets
                .checked_add(first * ENTRY_STRIDE)
                .ok_or("naval base bucket address overflow")?;
            let span = &mut buffer[..count * ENTRY_STRIDE];
            if !memory.copy(at, span) {
                return Err("naval base bucket chunk unreadable");
            }
            let mut batch_len = 0_usize;
            for index in 0..=count {
                if index < count {
                    let entry = &span[index * ENTRY_STRIDE..(index + 1) * ENTRY_STRIDE];
                    let distance = entry[ENTRY_DISTANCE];
                    if distance == 0 || distance == TERMINAL_DISTANCE {
                        continue;
                    }
                    let province =
                        u32::from_le_bytes(entry[ENTRY_KEY..ENTRY_KEY + 4].try_into().unwrap());
                    if province == 0 {
                        continue;
                    }
                    let pointer = usize::try_from(u64::from_le_bytes(
                        entry[ENTRY_VALUE..ENTRY_VALUE + 8].try_into().unwrap(),
                    ))
                    .map_err(|_| "naval base address overflow")?;
                    if pointer == 0 {
                        continue;
                    }
                    batch_ptrs[batch_len] = pointer;
                    batch_provinces[batch_len] = province;
                    batch_len += 1;
                    if batch_len < BASE_BATCH {
                        continue;
                    }
                } else if batch_len == 0 {
                    break;
                }
                let batch_ok = memory.copy_records(
                    RecordSources::Pointers(&batch_ptrs[..batch_len]),
                    &BASE_LAYOUT,
                    &mut batch_records[..batch_len * BASE_RECORD_STRIDE],
                ) == batch_len * BASE_LAYOUT.field_count();
                let mut holders_ok = false;
                if batch_ok {
                    let mut all_valid = true;
                    for i in 0..batch_len {
                        let rec = &batch_records[i * BASE_RECORD_STRIDE..(i + 1) * BASE_RECORD_STRIDE];
                        let vt = u64::from_le_bytes(rec[0..8].try_into().unwrap());
                        let holder = usize::try_from(u64::from_le_bytes(
                            rec[HOLDER..HOLDER + 8].try_into().unwrap(),
                        ))
                        .unwrap_or(0);
                        let prov = u32::from_le_bytes(
                            rec[PROVINCE_ID..PROVINCE_ID + 4].try_into().unwrap(),
                        );
                        if vt != expected || holder == 0 || prov != batch_provinces[i] {
                            all_valid = false;
                            break;
                        }
                        holder_ptrs[i] = holder;
                    }
                    if all_valid {
                        holders_ok = memory.copy_records(
                            RecordSources::Pointers(&holder_ptrs[..batch_len]),
                            &HOLDER_LAYOUT,
                            &mut holder_countries[..batch_len * 4],
                        ) == batch_len;
                    }
                }
                for i in 0..batch_len {
                    let pointer = batch_ptrs[i];
                    let province = batch_provinces[i];
                    let (mut row, list) = if holders_ok {
                        let rec = &batch_records[i * BASE_RECORD_STRIDE..(i + 1) * BASE_RECORD_STRIDE];
                        let country = u32::from_le_bytes(
                            holder_countries[i * 4..(i + 1) * 4].try_into().unwrap(),
                        );
                        let healthy_level = i32::from_le_bytes(
                            rec[HEALTHY_LEVEL..HEALTHY_LEVEL + 4].try_into().unwrap(),
                        );
                        let level = i32::from_le_bytes(
                            rec[LEVEL..LEVEL + 4].try_into().unwrap(),
                        );
                        let header: [u8; 16] = rec[28..44].try_into().unwrap();
                        let row = Row {
                            province,
                            country,
                            level,
                            healthy_level,
                            ..Row::default()
                        };
                        let empty = Array { data: 0, count: 0 };
                        let list_count = i32::from_le_bytes(header[12..16].try_into().unwrap());
                        if list_count <= 0 {
                            (row, empty)
                        } else if header[..8] == [0; 8] {
                            (
                                Row {
                                    countries_unreadable: true,
                                    ..row
                                },
                                empty,
                            )
                        } else {
                            let list = Array::from_header(header, 4)
                                .ok_or("naval base country list header is inconsistent")?;
                            (row, list)
                        }
                    } else {
                        if read::<u64>(memory, pointer) != Some(expected) {
                            return Err("naval base vtable mismatch");
                        }
                        read_row(memory, pointer, province)?
                    };
                    observe(pointer, &row);
                    required = required
                        .checked_add(list.count as usize)
                        .ok_or("naval base country demand overflows")?;
                    let end = used
                        .checked_add(list.count as usize)
                        .ok_or("naval base country demand overflows")?;
                    rows.ensure(len.checked_add(1).ok_or("naval base row count overflow")?)?;
                    countries.ensure(end)?;
                    if len < rows.len() && end <= countries.len() {
                        copy_u32s(
                            memory,
                            list,
                            &mut countries[used..end],
                            "naval base country list data unreadable",
                        )?;
                        row.countries_start = used;
                        row.countries_len = list.count;
                        used = end;
                        rows[len] = row;
                        len += 1;
                    } else {
                        if let Some(last) = list.count.checked_sub(1)
                            && list
                                .element(last, 4)
                                .and_then(|at| read::<u32>(memory, at))
                                .is_none()
                        {
                            return Err("naval base country list data unreadable");
                        }
                        unread += 1;
                    }
                }
                batch_len = 0;
            }
            first += count;
        }
        rows[..len].sort_unstable_by_key(|row| row.province);
        if rows[..len]
            .windows(2)
            .any(|p| p[0].province == p[1].province)
        {
            return Err("duplicate naval base province");
        }
        Ok(if unread == 0 {
            Outcome::Rows { len }
        } else {
            Outcome::Truncated {
                len,
                unread_rows: unread,
            }
        })
    })();
    match result {
        Ok(outcome) => Walk {
            outcome,
            countries: used,
            required_countries: required,
        },
        Err(reason) => Walk {
            outcome: Outcome::Unavailable { reason },
            countries: 0,
            required_countries: 0,
        },
    }
}

fn read_row(
    memory: &impl Memory,
    pointer: usize,
    province: u32,
) -> Result<(Row, Array), &'static str> {
    let field = |offset: usize| {
        pointer
            .checked_add(offset)
            .ok_or("naval base field address overflow")
    };
    let value = |offset: usize| -> Result<u32, &'static str> {
        read::<u32>(memory, field(offset)?).ok_or("naval base field unreadable")
    };
    if value(PROVINCE_ID)? != province {
        return Err("naval base province differs from its map key");
    }
    let holder = read::<u64>(memory, field(HOLDER)?)
        .and_then(|pointer| usize::try_from(pointer).ok())
        .filter(|&pointer| pointer != 0)
        .ok_or("naval base holder unreadable or null")?;
    let country = holder
        .checked_add(HOLDER_COUNTRY)
        .and_then(|at| read::<u32>(memory, at))
        .ok_or("naval base holder country unreadable")?;
    let row = Row {
        province,
        country,
        level: value(LEVEL)? as i32,
        healthy_level: value(HEALTHY_LEVEL)? as i32,
        ..Row::default()
    };
    let header = read::<[u8; 16]>(memory, field(COUNTRY_LIST)?)
        .ok_or("naval base country list unreadable")?;
    let empty = Array { data: 0, count: 0 };
    let count = i32::from_le_bytes(header[12..16].try_into().unwrap());
    if count <= 0 {
        return Ok((row, empty));
    }
    if header[..8] == [0; 8] {
        let row = Row {
            countries_unreadable: true,
            ..row
        };
        return Ok((row, empty));
    }
    let list =
        Array::from_header(header, 4).ok_or("naval base country list header is inconsistent")?;
    Ok((row, list))
}
