
use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    memory::{RecordField, RecordLayout, RecordSources},
    read,
    walk::Outcome,
};
use engine_native_air::cstrategic_air;
use crate::{loop_history_record_fields, loop_history_window};
use engine_sites::Rva;

const SLOT_FIELD: [RecordField; 1] = [RecordField {
    source_offset: 0,
    destination_offset: 0,
    len: 8,
}];
const SLOT_LAYOUT: RecordLayout<'static> =
    RecordLayout::new(&SLOT_FIELD, 8).expect("valid record layout");

pub const VTABLE_RVA: Rva = Rva(0x02a4_c388);
pub const QUEUE: usize = 0x08;
pub const DAILY_WINDOW: usize = 0x10;
pub use engine_executable::native_values::air_history::DAILY_WINDOW_CAPACITY;
pub const WINDOW: usize = 0x20;
pub const SELF_REFERENCE: usize = 0x28;
pub const ROLL_UP: usize = 0x30;
pub const FIELD_COUNT: usize = 0x34;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub country: u32,
    pub region: u32,
    pub year_slot: u32,
    pub year_window_wrapped: u8,
    pub channels: [i64; 24],
}

impl Row {
    pub fn key(self) -> u64 {
        (u64::from(self.country) << 32) | u64::from(self.region)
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
        Ok((len, 0)) => Outcome::Rows { len },
        Ok((len, unread_rows)) => Outcome::Truncated { len, unread_rows },
        Err(reason) => Outcome::Unavailable { reason },
    }
}

fn walk_inner(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: engine_native_memory::walk::Buffer<'_, Row>,
) -> Result<(usize, u32), &'static str> {
    let mut len = 0_usize;
    let mut unread_rows = 0_u32;
    const BATCH: usize = 64;
    let mut slots = [0_usize; BATCH];
    let mut slot_bytes = [0_u8; BATCH * 8];
    cstrategic_air::visit(memory, base, game_state, |root| {
        let histories = array(memory, root.address, cstrategic_air::HISTORY_TABLE, 8)?;
        let mut first = 0;
        while first < histories.count {
            let count = ((histories.count - first) as usize).min(BATCH);
            let mut overflow = None;
            for (index, slot) in slots[..count].iter_mut().enumerate() {
                match histories.element(first + index as u32, 8) {
                    Some(element) => *slot = element,
                    None => {
                        overflow = Some(index);
                        break;
                    }
                }
            }
            let staged = overflow.unwrap_or(count);
            let copied = memory.copy_records(
                RecordSources::Pointers(&slots[..staged]),
                &SLOT_LAYOUT,
                &mut slot_bytes[..staged * 8],
            );
            for index in 0..count {
                let region = first + index as u32;
                if overflow == Some(index) {
                    return Err("air history region address overflow");
                }
                if index >= copied {
                    return Err("air history field unreadable or address overflow");
                }
                let history = usize::try_from(u64::from_le_bytes(
                    slot_bytes[index * 8..index * 8 + 8].try_into().unwrap(),
                ))
                .map_err(|_| "air history pointer outside address space")?;
                if history == 0 {
                    continue;
                }
                output.ensure(len.checked_add(1).ok_or("air history row count overflow")?)?;
                if len == output.len() {
                    unread_rows = unread_rows
                        .checked_add(1)
                        .ok_or("air history row count overflow")?;
                    continue;
                }
                output[len] = read_current(memory, base, history, root.country, region)?;
                len += 1;
            }
            first += count as u32;
        }
        Ok(())
    })?;
    Ok((len, unread_rows))
}

fn read_current(
    memory: &impl Memory,
    base: usize,
    history: usize,
    country: u32,
    region: u32,
) -> Result<Row, &'static str> {
    authenticate(memory, base, history, VTABLE_RVA)?;
    if field::<u32>(memory, history, FIELD_COUNT)? != air_stats::FIELD_COUNT {
        return Err("air history field count differs from pinned schema");
    }
    if pointer(memory, history, SELF_REFERENCE)? != history {
        return Err("air history self reference mismatch");
    }
    let window = pointer(memory, history, WINDOW)?;
    authenticate(memory, base, window, loop_history_window::VTABLE_RVA)?;
    let records = array(memory, window, loop_history_window::RECORDS, 8)?;
    let capacity = field::<u32>(memory, window, loop_history_window::CAPACITY)?;
    let year_slot = field::<u32>(memory, window, loop_history_window::CURRENT_SLOT)?;
    let year_window_wrapped = field::<u8>(memory, window, loop_history_window::WRAPPED)?;
    if capacity as i32 <= 0
        || records.count != capacity
        || year_slot >= capacity
        || year_window_wrapped > 1
    {
        return Err("air history yearly window is invalid");
    }
    if pointer(memory, window, loop_history_window::HISTORY)? != history {
        return Err("air history window owner mismatch");
    }
    let record = pointer(memory, window, loop_history_window::RECORD_FIELDS)?;
    let slot = records
        .element(year_slot, 8)
        .ok_or("air history current slot address overflow")?;
    if record == 0 || pointer(memory, slot, 0)? != record {
        return Err("air history current record disagrees with circular slot");
    }
    if pointer(memory, record, loop_history_record_fields::HISTORY)? != history {
        return Err("air history record owner mismatch");
    }
    let values = array(memory, record, loop_history_record_fields::VALUES, 8)?;
    if values.count != air_stats::FIELD_COUNT {
        return Err("air history record field count differs from pinned schema");
    }
    Ok(Row {
        country,
        region,
        year_slot,
        year_window_wrapped,
        channels: read_channels(memory, values)?,
    })
}

fn read_channels(memory: &impl Memory, values: Array) -> Result<[i64; 24], &'static str> {
    let mut head = [0_u8; 32];
    let mut bombers = [0_u8; 8];
    let mut cas = [0_u8; 8];
    let mut transports = [0_u8; 8];
    let mut middle = [0_u8; 72];
    let mut enemy_bombers = [0_u8; 8];
    let mut enemy_cas = [0_u8; 8];
    let mut enemy_transports = [0_u8; 8];
    let mut tail = [0_u8; 40];
    let mut addresses = [0; 9];
    for (address, index) in addresses
        .iter_mut()
        .zip([0, 10, 17, 24, 36, 51, 58, 65, 77])
    {
        *address = values
            .element(index, loop_history_record_fields::VALUE_STRIDE)
            .ok_or("air history channel address overflow")?;
    }
    if memory.copy_scattered(
        addresses,
        &mut [
            &mut head,
            &mut bombers,
            &mut cas,
            &mut transports,
            &mut middle,
            &mut enemy_bombers,
            &mut enemy_cas,
            &mut enemy_transports,
            &mut tail,
        ],
    ) != addresses.len()
    {
        return Err("air history channel unreadable");
    }
    let mut channels = [0; 24];
    let mut fields = channels.iter_mut();
    for span in [
        head.as_slice(),
        &bombers,
        &cas,
        &transports,
        &middle,
        &enemy_bombers,
        &enemy_cas,
        &enemy_transports,
        &tail,
    ] {
        for bytes in span.chunks_exact(8) {
            if let Some(field) = fields.next() {
                *field = i64::from_le_bytes(bytes.try_into().expect("eight-byte channel"));
            }
        }
    }
    Ok(channels)
}

fn authenticate(
    memory: &impl Memory,
    base: usize,
    object: usize,
    vtable: Rva,
) -> Result<(), &'static str> {
    let expected = engine_sites::at(base, vtable).ok_or("air history vtable address overflow")?;
    if object == 0 || read::<u64>(memory, object) != Some(expected as u64) {
        return Err("air history object vtable unreadable or mismatched");
    }
    Ok(())
}

fn field<T: engine_native_memory::memory::Raw>(
    memory: &impl Memory,
    object: usize,
    offset: usize,
) -> Result<T, &'static str> {
    object
        .checked_add(offset)
        .and_then(|address| read::<T>(memory, address))
        .ok_or("air history field unreadable or address overflow")
}

fn pointer(memory: &impl Memory, object: usize, offset: usize) -> Result<usize, &'static str> {
    usize::try_from(field::<u64>(memory, object, offset)?)
        .map_err(|_| "air history pointer outside address space")
}

fn array(
    memory: &impl Memory,
    object: usize,
    offset: usize,
    stride: usize,
) -> Result<Array, &'static str> {
    object
        .checked_add(offset)
        .and_then(|address| Array::read(memory, address, stride))
        .ok_or("air history array unreadable or invalid")
}

pub mod air_stats {
    pub use engine_executable::native_values::air_history::FIELD_COUNT;
    pub use game_base::air_statistics::{BUILDINGS_BOMBED_DISPLAY_DIVISOR, DISPLAY_DIVISOR};

    pub const OUR_BUILDINGS_BOMBED: usize = 0;
    pub const OUR_TROOPS_BOMBED: usize = 1;
    pub const OUR_SHIPS_BOMBED: usize = 2;
    pub const OUR_FIGHTERS_LOST: usize = 3;
    pub const OUR_BOMBERS_LOST: usize = 10;
    pub const OUR_CAS_LOST: usize = 17;
    pub const OUR_TRANSPORTS_LOST: usize = 24;
    pub const OUR_TRAINS_LOST: usize = 36;
    pub const OUR_TRUCKS_LOST: usize = 37;
    pub const OUR_RAILWAY_GUNS_LOST: usize = 38;
    pub const OUR_BOMBERS_DISRUPTED: usize = 39;
    pub const OUR_MISSILES_LOST: usize = 40;
    pub const ENEMY_BUILDINGS_BOMBED: usize = 41;
    pub const ENEMY_TROOPS_BOMBED: usize = 42;
    pub const ENEMY_SHIPS_SUNK: usize = 43;
    pub const ENEMY_FIGHTERS_LOST: usize = 44;
    pub const ENEMY_BOMBERS_LOST: usize = 51;
    pub const ENEMY_CAS_LOST: usize = 58;
    pub const ENEMY_TRANSPORTS_LOST: usize = 65;
    pub const ENEMY_TRAINS_LOST: usize = 77;
    pub const ENEMY_TRUCKS_LOST: usize = 78;
    pub const ENEMY_RAILWAY_GUNS_LOST: usize = 79;
    pub const ENEMY_BOMBERS_DISRUPTED: usize = 80;
    pub const ENEMY_MISSILES_LOST: usize = 81;

    pub const CHANNELS: [usize; 24] = [
        OUR_BUILDINGS_BOMBED,
        OUR_TROOPS_BOMBED,
        OUR_SHIPS_BOMBED,
        OUR_FIGHTERS_LOST,
        OUR_BOMBERS_LOST,
        OUR_CAS_LOST,
        OUR_TRANSPORTS_LOST,
        OUR_TRAINS_LOST,
        OUR_TRUCKS_LOST,
        OUR_RAILWAY_GUNS_LOST,
        OUR_BOMBERS_DISRUPTED,
        OUR_MISSILES_LOST,
        ENEMY_BUILDINGS_BOMBED,
        ENEMY_TROOPS_BOMBED,
        ENEMY_SHIPS_SUNK,
        ENEMY_FIGHTERS_LOST,
        ENEMY_BOMBERS_LOST,
        ENEMY_CAS_LOST,
        ENEMY_TRANSPORTS_LOST,
        ENEMY_TRAINS_LOST,
        ENEMY_TRUCKS_LOST,
        ENEMY_RAILWAY_GUNS_LOST,
        ENEMY_BOMBERS_DISRUPTED,
        ENEMY_MISSILES_LOST,
    ];
}
