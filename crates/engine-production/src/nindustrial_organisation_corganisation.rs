
use engine_native_memory::{
    Memory,
    msvc_string::Descriptor,
    read_slice,
    walk::{Buffer, Outcome},
};
use engine_native::{ccountry, cequipment_variant::{self, TextSpan}, cproduction_status};
use engine_sites::Rva;

pub const VTABLE_RVA: Rva = Rva(0x029e_4568);
pub const REFERENCE_TYPE_ID: u32 = 79;
pub const REFERENCE: usize = 0x08;
pub const TOKEN: usize = 0x38;
pub const NAME: usize = 0x60;
pub const ICON: usize = 0x80;
pub const PRODUCTION_LINES: usize = 0xd8;
pub const HISTORY: usize = 0xf8;
pub const HISTORY_COUNT: usize = 0x100;
pub const HISTORY_LAST: usize = 0x104;
pub const HISTORY_OVERFLOW: usize = 0x108;
pub const OWNER: usize = 0x120;

pub mod details;

const HISTORY_BATCH: usize = 32;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub reference: u64,
    pub country: u32,
    pub ordinal: u32,
    pub owner: u32,
    pub token: u32,
    pub name: TextSpan,
    pub icon: TextSpan,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct HistoryRow {
    pub organisation: u64,
    pub variant: u64,
    pub units: i32,
    pub design_hour: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcomes {
    pub organisations: Outcome,
    pub history: Outcome,
    pub bytes_len: usize,
    pub required_bytes: usize,
}

impl Outcomes {
    pub fn unavailable(reason: &'static str) -> Self {
        Self {
            organisations: Outcome::Unavailable { reason },
            history: Outcome::Unavailable { reason },
            bytes_len: 0,
            required_bytes: 0,
        }
    }
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    organisations: &mut Vec<Row>,
    history: &mut Vec<HistoryRow>,
    bytes: &mut Vec<u8>,
) -> Outcomes {
    walk_with(
        memory,
        base,
        game_state,
        organisations,
        history,
        bytes,
        &mut (),
    )
}

pub trait Visitor {
    fn country(&mut self, _country: &engine_native_memory::country_identity::Country, _status: usize) {}
    fn organisation(&mut self, _pointer: usize, _row: &Row) {}
}
impl Visitor for () {}

pub fn country_slots(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
) -> Result<u32, &'static str> {
    Ok(ccountry::Reader::new(memory, base, game_state)?.count())
}

pub fn walk_with(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    organisations: &mut Vec<Row>,
    history: &mut Vec<HistoryRow>,
    bytes: &mut Vec<u8>,
    visitor: &mut impl Visitor,
) -> Outcomes {
    walk_inner(
        memory,
        base,
        game_state,
        None,
        Buffer::Growing(organisations),
        Buffer::Growing(history),
        Buffer::Growing(bytes),
        visitor,
    )
    .map(|(outcomes, _)| outcomes)
    .unwrap_or_else(Outcomes::unavailable)
}

pub fn walk_slots_with(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    slots: std::ops::Range<u32>,
    organisations: &mut Vec<Row>,
    history: &mut Vec<HistoryRow>,
    bytes: &mut Vec<u8>,
    visitor: &mut impl Visitor,
) -> (Outcomes, bool) {
    match walk_inner(
        memory,
        base,
        game_state,
        Some(slots),
        Buffer::Growing(organisations),
        Buffer::Growing(history),
        Buffer::Growing(bytes),
        visitor,
    ) {
        Ok(result) => result,
        Err(reason) => (Outcomes::unavailable(reason), false),
    }
}

pub fn demand(
    memory: &impl Memory,
    base: usize,
    state: usize,
) -> Result<(usize, usize, usize), &'static str> {
    let countries = ccountry::Reader::new(memory, base, state)?;
    let vtable =
        engine_sites::at(base, VTABLE_RVA).ok_or("organisation module address overflow")? as u64;
    let (mut rows, mut histories, mut bytes) = (0usize, 0usize, 0usize);
    let mut found = false;
    for slot in 1..countries.count() {
        let Some(country) = countries.at(slot)? else {
            continue;
        };
        found = true;
        let status = cproduction_status::manager(memory, base, country)?;
        let array = status
            .checked_add(cproduction_status::ORGANISATIONS)
            .and_then(|address| engine_native_memory::cpdx_array::Array::read(memory, address, 8))
            .ok_or("organisation array unreadable or invalid")?;
        engine_native_memory::cpdx_array::pointers(
            memory,
            array,
            "organisation pointers unreadable",
            |_, pointer| {
                if pointer == 0 {
                    return Err("organisation pointer null");
                }
                let fields = read_fields(memory, vtable, pointer)?;
                rows = rows.checked_add(1).ok_or("organisation demand overflow")?;
                histories = histories
                    .checked_add(fields.history_count as usize)
                    .ok_or("organisation history demand overflow")?;
                bytes = bytes
                    .checked_add(fields.name.len)
                    .and_then(|len| len.checked_add(fields.icon.len))
                    .ok_or("organisation byte demand overflow")?;
                Ok(())
            },
        )?;
    }
    if !found {
        return Err("country table has no readable countries");
    }
    Ok((rows, histories, bytes))
}

fn walk_inner(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    slots: Option<std::ops::Range<u32>>,
    mut organisations: Buffer<'_, Row>,
    mut history: Buffer<'_, HistoryRow>,
    mut bytes: Buffer<'_, u8>,
    visitor: &mut impl Visitor,
) -> Result<(Outcomes, bool), &'static str> {
    let vtable =
        engine_sites::at(base, VTABLE_RVA).ok_or("organisation module address overflow")? as u64;
    let countries = ccountry::Reader::new(memory, base, game_state)?;
    let mut len = 0;
    let mut unread = 0_u32;
    let mut history_len = 0usize;
    let mut history_unread = 0_u32;
    let mut history_failure = None;
    let mut found_country = false;
    let mut bytes_len = 0usize;
    let mut required_bytes = 0;
    let mut full = false;
    let mut pointers = [0_u8; 32 * 8];
    let range = match slots {
        Some(ref range) => range.start.max(1)..range.end.min(countries.count()),
        None => 1..countries.count(),
    };
    for slot in range {
        let Some(country) = countries.at(slot)? else {
            continue;
        };
        found_country = true;
        let status = cproduction_status::manager(memory, base, country)?;
        visitor.country(&country, status);
        let array = status
            .checked_add(cproduction_status::ORGANISATIONS)
            .and_then(|address| engine_native_memory::cpdx_array::Array::read(memory, address, 8))
            .ok_or("organisation array unreadable or invalid")?;
        'batches: for first in (0..array.count).step_by(32) {
            let count = ((array.count - first) as usize).min(32);
            if full || !organisations.ensure(len + 1)? {
                full = true;
                unread = unread
                    .checked_add(array.count - first)
                    .ok_or("organisation unread count overflow")?;
                break;
            }
            let address = array
                .element(first, 8)
                .ok_or("organisation array address overflow")?;
            if !read_slice(memory, address, &mut pointers[..count * 8]) {
                return Err("organisation pointers unreadable");
            }
            for (index, pointer) in pointers[..count * 8].chunks_exact(8).enumerate() {
                let ordinal = first + index as u32;
                if !organisations.ensure(len + 1)? {
                    unread = unread
                        .checked_add(array.count - ordinal)
                        .ok_or("organisation unread count overflow")?;
                    break 'batches;
                }
                let pointer = usize::try_from(u64::from_le_bytes(pointer.try_into().unwrap()))
                    .ok()
                    .filter(|&pointer| pointer != 0)
                    .ok_or("organisation pointer null")?;
                let fields = read_fields(memory, vtable, pointer)?;
                let end = bytes_len
                    .checked_add(fields.name.len)
                    .and_then(|len| len.checked_add(fields.icon.len))
                    .ok_or("organisation byte arena overflow")?;
                if !bytes.is_growing() && end > bytes.len() {
                    full = true;
                    required_bytes = end;
                    unread = unread
                        .checked_add(array.count - ordinal)
                        .ok_or("organisation unread count overflow")?;
                    break 'batches;
                }
                let mut span = |text: &Descriptor| -> Result<TextSpan, &'static str> {
                    let start = bytes_len;
                    text.copy_buffer(memory, &mut bytes, start)?;
                    bytes_len += text.len;
                    Ok(TextSpan {
                        start,
                        len: text.len,
                    })
                };
                organisations[len] = Row {
                    country: country.id,
                    ordinal,
                    name: span(&fields.name)
                        .map_err(|_| "organisation name unreadable or invalid")?,
                    icon: span(&fields.icon)
                        .map_err(|_| "organisation icon unreadable or invalid")?,
                    ..fields.row
                };
                visitor.organisation(pointer, &organisations[len]);
                len += 1;
                if history_failure.is_some() || fields.history_count == 0 {
                    continue;
                }
                let history_end = history_len
                    .checked_add(fields.history_count as usize)
                    .ok_or("organisation history arena overflow")?;
                history.ensure(history_end)?;
                if history_unread != 0 || history_len == history.len() {
                    history_unread = history_unread
                        .checked_add(fields.history_count)
                        .ok_or("organisation history unread count overflow")?;
                    continue;
                }
                match read_history(memory, &fields, &mut history[history_len..]) {
                    Ok((read, unread)) => {
                        history_len += read;
                        history_unread = unread;
                    }
                    Err(reason) => history_failure = Some(reason),
                }
            }
        }
    }
    if slots.is_none() && !found_country {
        return Err("country table has no readable countries");
    }
    let outcome = |len, unread_rows| {
        if unread_rows == 0 {
            Outcome::Rows { len }
        } else {
            Outcome::Truncated { len, unread_rows }
        }
    };
    if unread != 0 {
        history_unread = history_unread.max(1);
    }
    Ok((
        Outcomes {
            organisations: outcome(len, unread),
            history: match history_failure {
                Some(reason) => Outcome::Unavailable { reason },
                None => outcome(history_len, history_unread),
            },
            bytes_len,
            required_bytes: required_bytes.max(bytes_len),
        },
        found_country,
    ))
}

struct Fields {
    row: Row,
    name: Descriptor,
    icon: Descriptor,
    history: usize,
    history_count: u32,
    history_slots: usize,
}

fn read_fields(memory: &impl Memory, vtable: u64, pointer: usize) -> Result<Fields, &'static str> {
    let at = |offset| pointer.checked_add(offset).unwrap_or(0);
    let mut identity = [0; 16];
    let mut token = [0; 4];
    let mut name = [0; 32];
    let mut icon = [0; 32];
    let mut table = [0; HISTORY_OVERFLOW + 1 - HISTORY];
    let mut owner = [0; 4];
    let copied = memory.copy_scattered(
        [
            pointer,
            at(TOKEN),
            at(NAME),
            at(ICON),
            at(HISTORY),
            at(OWNER),
        ],
        &mut [
            &mut identity,
            &mut token,
            &mut name,
            &mut icon,
            &mut table,
            &mut owner,
        ],
    );
    if copied == 0 {
        return Err("organisation identity unreadable");
    }
    let reference = u64::from_le_bytes(identity[REFERENCE..].try_into().unwrap());
    if u64::from_le_bytes(identity[..8].try_into().unwrap()) != vtable
        || reference as u32 != REFERENCE_TYPE_ID
        || reference >> 32 == 0
    {
        return Err("organisation vtable or reference mismatch");
    }
    if copied < 6 {
        return Err("organisation fields unreadable");
    }
    let text = |header: [u8; 32], offset| Descriptor::from_header(memory, at(offset), header);
    let name = text(name, NAME).map_err(|_| "organisation name unreadable or invalid")?;
    let icon = text(icon, ICON).map_err(|_| "organisation icon unreadable or invalid")?;
    let word =
        |offset: usize| u32::from_le_bytes(table[offset - HISTORY..][..4].try_into().unwrap());
    let overflow = table[HISTORY_OVERFLOW - HISTORY];
    let history_slots = word(HISTORY_LAST)
        .checked_add(1)
        .filter(|buckets| {
            buckets.is_power_of_two()
                && (1..=30).contains(&buckets.trailing_zeros())
                && u32::from(overflow) == buckets.trailing_zeros() + 2
        })
        .map(|buckets| buckets as usize + usize::from(overflow))
        .unwrap_or(0);
    Ok(Fields {
        row: Row {
            reference,
            token: u32::from_le_bytes(token),
            owner: u32::from_le_bytes(owner),
            ..Row::default()
        },
        name,
        icon,
        history: usize::try_from(u64::from_le_bytes(table[..8].try_into().unwrap()))
            .map_err(|_| "organisation history pointer overflow")?,
        history_count: word(HISTORY_COUNT),
        history_slots,
    })
}

fn read_history(
    memory: &impl Memory,
    fields: &Fields,
    output: &mut [HistoryRow],
) -> Result<(usize, u32), &'static str> {
    use crate::mio_history_entry::{
        ACTIVE, DESIGN_HOUR, DISTANCE, ITEM_REFERENCE, PRODUCTION_COUNT, STRIDE,
    };
    if fields.history == 0 {
        return Err("organisation history table invalid");
    }
    if fields.history_slots == 0 {
        return Err("organisation history table geometry invalid");
    }
    fields
        .history_slots
        .checked_mul(STRIDE)
        .and_then(|bytes| fields.history.checked_add(bytes))
        .ok_or("organisation history address overflow")?;
    let mut bytes = [0_u8; HISTORY_BATCH * STRIDE];
    let mut len = 0;
    let mut occupied = 0_u32;
    for first in (0..fields.history_slots).step_by(HISTORY_BATCH) {
        let count = (fields.history_slots - first).min(HISTORY_BATCH);
        let address = fields.history + first * STRIDE;
        if !read_slice(memory, address, &mut bytes[..count * STRIDE]) {
            return Err("organisation history unreadable");
        }
        for entry in bytes[..count * STRIDE].chunks_exact(STRIDE) {
            match entry[DISTANCE] as i8 {
                0 => continue,
                -1 => return Err("organisation history sentinel inside its table"),
                _ => {}
            }
            let variant = u64::from_le_bytes(entry[ITEM_REFERENCE..][..8].try_into().unwrap());
            if variant as u32 != cequipment_variant::REFERENCE_TYPE {
                return Err("organisation history key is not a variant");
            }
            occupied += 1;
            if occupied > fields.history_count {
                return Err("organisation history count mismatch");
            }
            if len < output.len() {
                output[len] = HistoryRow {
                    organisation: fields.row.reference,
                    variant,
                    units: i32::from_le_bytes(entry[PRODUCTION_COUNT..][..4].try_into().unwrap()),
                    design_hour: (entry[ACTIVE] != 0)
                        .then(|| i32::from_le_bytes(entry[DESIGN_HOUR..][..4].try_into().unwrap())),
                };
                len += 1;
            }
        }
    }
    if occupied != fields.history_count {
        return Err("organisation history count mismatch");
    }
    Ok((len, occupied - len as u32))
}
