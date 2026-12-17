
use engine_native_memory::{
    Memory,
    batch_fallback::Batch,
    cpdx_array::Array,
    memory::{
        Raw,
        RecordField,
        RecordLayout,
        RecordSources,
        packed_fields,
    },
    read,
    walk::Outcome,
};
use engine_native::ccountry::{self, Ahead};
use crate::{ccountry_decryption_state as state, cintelligence_agency as agency};
use engine_sites::Rva;

pub const VTABLE_RVA: Rva = Rva(0x02a3_7ef0);
pub const DECRYPTION_STATES: usize = 0x28;
pub const OWNER_COUNTRY: usize = 0x08;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub owner_country: u32,
    pub target_country: u32,
    pub amount_raw: i64,
    pub bonus_days: i32,
    pub bonus_active: u8,
    pub decrypting: u8,
    pub ordinal: u32,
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
    walk_inner(memory, base, game_state, output)
        .unwrap_or_else(|reason| Outcome::Unavailable { reason })
}

fn walk_inner(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: engine_native_memory::walk::Buffer<'_, Row>,
) -> Result<Outcome, &'static str> {
    let countries = ccountry::Reader::new(memory, base, game_state)?;
    let mut found_country = false;
    let mut len = 0_usize;
    let mut unread_rows = 0_u32;
    let mut seen = engine_native_memory::slot_set::SlotSet::new();
    let mut ahead = None;
    let mut block = [0_u8; STATE_CHUNK * state::STRIDE];
    for slot in 1..countries.count() {
        let (listed, link) = Ahead::take(&mut ahead, &countries, slot);
        let Some(country) = listed? else {
            continue;
        };
        found_country = true;
        let agency_pointer = link
            .resolve(
                memory,
                country,
                ccountry::INTELLIGENCE_AGENCY,
                Batch::Cryptology,
            )
            .ok_or("cryptology field unreadable or address overflow")
            .and_then(|link| usize::try_from(link).map_err(|_| "cryptology pointer overflow"))?;
        ahead = Ahead::read(
            memory,
            &countries,
            slot + 1,
            ccountry::INTELLIGENCE_AGENCY,
            |object| memory.prefetch(object, agency::CRYPTOLOGY + 8),
        );
        if agency_pointer == 0 {
            continue;
        }
        let crypto = cryptology(memory, base, agency_pointer, country.pointer)?;
        if crypto == 0 {
            continue;
        }
        let states = decryption_states(memory, base, crypto, country.pointer)?;
        output.ensure(
            len.checked_add(states.count as usize)
                .ok_or("cryptology row demand overflow")?,
        )?;
        let owner_start = len;
        let (mut first, mut chunk, mut whole) = (0, 0, false);
        for index in 0..states.count {
            if len == output.len() {
                unread_rows = unread_rows
                    .checked_add(states.count - index)
                    .ok_or("cryptology unread row count overflow")?;
                break;
            }
            if index == first + chunk {
                first = index;
                chunk = (states.count - index)
                    .min(STATE_CHUNK as u32)
                    .min(u32::try_from(output.len() - len).unwrap_or(u32::MAX));
                whole = state_block(memory, states, first, chunk, &mut block);
                if !whole {
                    engine_native_memory::batch_fallback::record(Batch::Cryptology);
                }
            }
            let mut row = if whole {
                let start = (index - first) as usize * state::STRIDE;
                decode_state(base, block[start..start + 32].try_into().unwrap())?
            } else {
                let at = states
                    .element(index, state::STRIDE)
                    .ok_or("cryptology row address overflow")?;
                read_state(memory, base, at)?
            };
            let target = countries.resolve(row.target_country)?;
            let slot = target.canonical_slot;
            let earlier = &output[owner_start..len];
            if seen.insert(slot, || {
                Ok::<_, &'static str>(earlier.iter().any(|p| p.owner_country == slot))
            })? {
                return Err("duplicate cryptology target");
            }
            row.owner_country = target.canonical_slot;
            row.ordinal = index;
            output[len] = row;
            len += 1;
        }
        seen.clear();
        for row in &mut output[owner_start..len] {
            row.owner_country = country.id;
        }
    }
    if !found_country {
        Err("country table has no readable countries")
    } else if unread_rows != 0 {
        Ok(Outcome::Truncated { len, unread_rows })
    } else {
        Ok(Outcome::Rows { len })
    }
}

fn cryptology(
    memory: &impl Memory,
    base: usize,
    agency_pointer: usize,
    country: usize,
) -> Result<usize, &'static str> {
    const FIELDS: [RecordField; 3] =
        packed_fields([(0, 8), (agency::OWNER_COUNTRY, 8), (agency::CRYPTOLOGY, 8)]);
    const LAYOUT: RecordLayout<'static> = RecordLayout::new(&FIELDS, 24).unwrap();
    if agency_pointer.checked_add(agency::CRYPTOLOGY + 8).is_none() {
        authenticate(memory, base, agency_pointer, agency::VTABLE_RVA)?;
        if pointer(memory, agency_pointer, agency::OWNER_COUNTRY)? != country {
            return Err("cryptology agency owner mismatch");
        }
        return pointer(memory, agency_pointer, agency::CRYPTOLOGY);
    }
    let expected = engine_sites::at(base, agency::VTABLE_RVA).ok_or("module address overflow")?;
    let mut bytes = [0_u8; 24];
    let copied = memory.copy_records(
        RecordSources::Pointers(&[agency_pointer]),
        &LAYOUT,
        &mut bytes,
    );
    let word =
        |index: usize| u64::from_le_bytes(bytes[index * 8..index * 8 + 8].try_into().unwrap());
    if copied < 1 || word(0) != expected as u64 {
        return Err("cryptology object vtable unreadable or mismatched");
    }
    if copied < 2 {
        return Err("cryptology field unreadable or address overflow");
    }
    if usize::try_from(word(1)).map_err(|_| "cryptology pointer overflow")? != country {
        return Err("cryptology agency owner mismatch");
    }
    if copied < 3 {
        return Err("cryptology field unreadable or address overflow");
    }
    usize::try_from(word(2)).map_err(|_| "cryptology pointer overflow")
}

fn decryption_states(
    memory: &impl Memory,
    base: usize,
    crypto: usize,
    country: usize,
) -> Result<Array, &'static str> {
    const FIELDS: [RecordField; 3] =
        packed_fields([(0, 8), (OWNER_COUNTRY, 8), (DECRYPTION_STATES, 16)]);
    const LAYOUT: RecordLayout<'static> = RecordLayout::new(&FIELDS, 32).unwrap();
    if crypto.checked_add(DECRYPTION_STATES + 16).is_none() {
        authenticate(memory, base, crypto, VTABLE_RVA)?;
        if pointer(memory, crypto, OWNER_COUNTRY)? != country {
            return Err("cryptology owner mismatch");
        }
        return crypto
            .checked_add(DECRYPTION_STATES)
            .and_then(|address| Array::read(memory, address, state::STRIDE))
            .ok_or("cryptology state array unreadable or invalid");
    }
    let expected = engine_sites::at(base, VTABLE_RVA).ok_or("module address overflow")?;
    let mut bytes = [0_u8; 32];
    let copied = memory.copy_records(RecordSources::Pointers(&[crypto]), &LAYOUT, &mut bytes);
    let word =
        |index: usize| u64::from_le_bytes(bytes[index * 8..index * 8 + 8].try_into().unwrap());
    if copied < 1 || word(0) != expected as u64 {
        return Err("cryptology object vtable unreadable or mismatched");
    }
    if copied < 2 {
        return Err("cryptology field unreadable or address overflow");
    }
    if usize::try_from(word(1)).map_err(|_| "cryptology pointer overflow")? != country {
        return Err("cryptology owner mismatch");
    }
    if copied < 3 {
        return Err("cryptology state array unreadable or invalid");
    }
    Array::from_header(bytes[16..32].try_into().unwrap(), state::STRIDE)
        .ok_or("cryptology state array unreadable or invalid")
}

const STATE_CHUNK: usize = 64;

fn state_block(
    memory: &impl Memory,
    states: Array,
    first: u32,
    chunk: u32,
    block: &mut [u8; STATE_CHUNK * state::STRIDE],
) -> bool {
    let len = (chunk as usize - 1) * state::STRIDE + 32;
    match (
        states.element(first, state::STRIDE),
        states.element(first + chunk - 1, state::STRIDE),
    ) {
        (Some(start), Some(_)) => memory.copy(start, &mut block[..len]),
        _ => false,
    }
}

fn read_state(memory: &impl Memory, base: usize, at: usize) -> Result<Row, &'static str> {
    let bytes = read::<[u8; 32]>(memory, at).ok_or("cryptology state unreadable")?;
    decode_state(base, bytes)
}

fn decode_state(base: usize, bytes: [u8; 32]) -> Result<Row, &'static str> {
    let expected = engine_sites::at(base, state::VTABLE_RVA).ok_or("module address overflow")?;
    if u64::from_le_bytes(bytes[0..8].try_into().unwrap()) != expected as u64 {
        return Err("cryptology state vtable mismatch");
    }
    Ok(Row {
        owner_country: 0,
        target_country: u32::from_le_bytes(bytes[8..12].try_into().unwrap()),
        bonus_days: i32::from_le_bytes(bytes[12..16].try_into().unwrap()),
        bonus_active: bytes[state::BONUS_ACTIVE],
        decrypting: bytes[state::DECRYPTING],
        amount_raw: i64::from_le_bytes(bytes[24..32].try_into().unwrap()),
        ordinal: 0,
    })
}

fn field<T: Raw>(memory: &impl Memory, pointer: usize, offset: usize) -> Result<T, &'static str> {
    pointer
        .checked_add(offset)
        .and_then(|address| read(memory, address))
        .ok_or("cryptology field unreadable or address overflow")
}

fn pointer(memory: &impl Memory, object: usize, offset: usize) -> Result<usize, &'static str> {
    usize::try_from(field::<u64>(memory, object, offset)?)
        .map_err(|_| "cryptology pointer overflow")
}

fn authenticate(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
    rva: Rva,
) -> Result<(), &'static str> {
    let expected = engine_sites::at(base, rva).ok_or("module address overflow")?;
    if read::<u64>(memory, pointer) == Some(expected as u64) {
        Ok(())
    } else {
        Err("cryptology object vtable unreadable or mismatched")
    }
}
