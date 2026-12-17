
use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    memory::{RecordField, RecordLayout, RecordSources, read_slice},
    read,
    walk::{Buffer, Outcome},
};
use engine_native::{ccountry, cgame_state, cstate};
use crate::dlc_feature_state;
use engine_native_parts::modifier_accumulator;
use engine_sites::Rva;

pub const UNIT_MODIFIER: u32 = crate::modifier_keys::INTEL_FROM_COMBAT_FACTOR;
pub const NETWORK_MODIFIER: u32 = crate::modifier_keys::LOCAL_INTEL_TO_ENEMIES;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CountryRow {
    pub country: u32,
    pub unit_modifier: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StateRow {
    pub state: u32,
    pub country: u32,
    pub network_modifier: i64,
}

fn outcome(len: usize, unread: usize) -> Outcome {
    match u32::try_from(unread) {
        Ok(0) => Outcome::Rows { len },
        Ok(unread_rows) => Outcome::Truncated { len, unread_rows },
        Err(_) => Outcome::Unavailable {
            reason: "visibility row count overflow",
        },
    }
}

pub fn count_countries(memory: &impl Memory, base: usize, game_state: usize) -> (Outcome, usize) {
    countries_buffer(memory, base, game_state, Buffer::Count)
}

pub fn countries(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<CountryRow>,
) -> (Outcome, usize) {
    countries_buffer(memory, base, game_state, Buffer::Growing(output))
}

pub fn countries_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: Buffer<'_, CountryRow>,
) -> (Outcome, usize) {
    countries_buffer_with(memory, base, game_state, output, &mut |_, accumulator| {
        modifier_accumulator::lookup_at(memory, accumulator, UNIT_MODIFIER)
    })
}

pub fn countries_buffer_with(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: Buffer<'_, CountryRow>,
    lookup: &mut impl FnMut(
        engine_native_memory::country_identity::Country,
        usize,
    ) -> Result<engine_native_memory::modifier_cache::Value, &'static str>,
) -> (Outcome, usize) {
    let mut slots = 0;
    let result = (|| {
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        slots = countries.count() as usize;
        output.ensure(slots)?;
        let (mut len, mut unread) = (0, 0);
        for slot in 1..countries.count() {
            let Some(country) = countries.at(slot)? else {
                continue;
            };
            let accumulator = country
                .pointer
                .checked_add(engine_native_memory::country_identity::MODIFIER_ACCUMULATOR)
                .ok_or("country modifier address overflow")?;
            let raw = lookup(country, accumulator)?;
            let value = if raw.present {
                engine_native_parts::modifier_definition::effective(memory, base, UNIT_MODIFIER, raw.raw)?
            } else {
                0
            };
            if value == 0 {
                continue;
            }
            match output.get_mut(len) {
                Some(row) => {
                    *row = CountryRow {
                        country: country.id,
                        unit_modifier: value,
                    };
                    len += 1;
                }
                None => unread += 1,
            }
        }
        Ok(outcome(len, unread))
    })();
    (
        result.unwrap_or_else(|reason| Outcome::Unavailable { reason }),
        slots,
    )
}

const STATE_FIELDS: [RecordField; 4] = [
    RecordField {
        source_offset: 0,
        destination_offset: 0,
        len: 8,
    },
    RecordField {
        source_offset: cstate::ID,
        destination_offset: 8,
        len: 4,
    },
    RecordField {
        source_offset: cstate::OWNER,
        destination_offset: 12,
        len: 4,
    },
    RecordField {
        source_offset: cstate::CONTROLLER,
        destination_offset: 16,
        len: 4,
    },
];
const STATE_BYTES: usize = 20;
const STATE_LAYOUT: RecordLayout<'static> =
    RecordLayout::new(&STATE_FIELDS, STATE_BYTES).expect("valid state layout");
const BATCH: usize = 64;

pub fn count_states(memory: &impl Memory, base: usize, game_state: usize) -> Outcome {
    states_buffer(memory, base, game_state, Buffer::Count)
}

pub fn states(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<StateRow>,
) -> Outcome {
    states_buffer(memory, base, game_state, Buffer::Growing(output))
}

pub fn states_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: Buffer<'_, StateRow>,
) -> Outcome {
    states_buffer_extent(memory, base, game_state, output, &mut None)
}

pub fn states_buffer_extent(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: Buffer<'_, StateRow>,
    extent: &mut Option<u32>,
) -> Outcome {
    *extent = None;
    let result = (|| {
        let array = game_state
            .checked_add(cgame_state::STATES)
            .and_then(|address| Array::read(memory, address, 8))
            .filter(|array| array.count > 1)
            .ok_or("state array unreadable or empty")?;
        *extent = Some(array.count);
        output.ensure(array.count as usize)?;
        let vtable =
            engine_sites::at(base, cstate::VTABLE_RVA).ok_or("module address overflow")? as u64;
        let (mut len, mut unread) = (0, 0);
        let mut slots = [0_u8; BATCH * 8];
        let mut pointers = [0_usize; BATCH];
        let mut records = [0_u8; BATCH * STATE_BYTES];
        let mut first = 1;
        while first < array.count {
            let count = ((array.count - first) as usize).min(BATCH);
            let address = array
                .element(first, 8)
                .ok_or("state array address overflow")?;
            if !read_slice(memory, address, &mut slots[..count * 8]) {
                return Err("state pointers unreadable");
            }
            let mut live = 0;
            for chunk in slots[..count * 8].chunks_exact(8) {
                let pointer = usize::try_from(u64::from_le_bytes(chunk.try_into().unwrap()))
                    .map_err(|_| "state pointer overflow")?;
                if pointer != 0 {
                    pointers[live] = pointer;
                    live += 1;
                }
            }
            let copied = memory.copy_records(
                RecordSources::Pointers(&pointers[..live]),
                &STATE_LAYOUT,
                &mut records[..live * STATE_BYTES],
            );
            if copied < live * STATE_FIELDS.len() {
                return Err("state fields unreadable");
            }
            for (&pointer, record) in pointers[..live]
                .iter()
                .zip(records.chunks_exact(STATE_BYTES))
            {
                let word = |at: usize| u32::from_le_bytes(record[at..at + 4].try_into().unwrap());
                if u64::from_le_bytes(record[..8].try_into().unwrap()) != vtable {
                    return Err("state vtable mismatch");
                }
                let (state, owner, controller) = (word(8), word(12), word(16));
                if owner == controller || owner == 0 {
                    continue;
                }
                let network_modifier = cstate::movement_modifier(
                    memory,
                    base,
                    game_state,
                    pointer,
                    owner,
                    NETWORK_MODIFIER,
                )?;
                if network_modifier == 0 {
                    continue;
                }
                match output.get_mut(len) {
                    Some(row) => {
                        *row = StateRow {
                            state,
                            country: owner,
                            network_modifier,
                        };
                        len += 1;
                    }
                    None => unread += 1,
                }
            }
            first += count as u32;
        }
        Ok(outcome(len, unread))
    })();
    result.unwrap_or_else(|reason| Outcome::Unavailable { reason })
}

pub const HUMAN_AI_RVA: Rva = Rva(0x033d_daa9);

pub const INSTANT_DECISIONS_RVA: Rva = Rva(0x033d_daa3);

pub fn instant_decisions(memory: &impl Memory, base: usize) -> Result<u8, &'static str> {
    engine_sites::at(base, INSTANT_DECISIONS_RVA)
        .and_then(|address| read(memory, address))
        .ok_or("instant decisions byte unreadable")
}

pub fn human_ai(memory: &impl Memory, base: usize) -> Result<u8, &'static str> {
    engine_sites::at(base, HUMAN_AI_RVA)
        .and_then(|address| read(memory, address))
        .ok_or("human_ai byte unreadable")
}

pub fn dlc_mask(memory: &impl Memory, base: usize) -> Result<u32, &'static str> {
    engine_sites::at(base, dlc_feature_state::MASK_RVA)
        .and_then(|address| read(memory, address))
        .ok_or("simulation DLC mask unreadable")
}
