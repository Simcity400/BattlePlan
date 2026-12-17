use engine_native_memory::{Memory, cpdx_array::Array, read};
use crate::{ccountry, cstate};
use engine_native_parts::{creference_registry, cwar_goal_type};
use engine_sites::Rva;

pub const VTABLE_RVA: Rva = Rva(0x02a5_9250);
pub const HANDLE: usize = 8;
pub const ACTOR: usize = 0x38;
pub const RECIPIENT: usize = 0x3c;
pub const TYPE: usize = 0x40;
pub const STATES: usize = 0x48;
pub const COUNTRIES: usize = 0x60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub owner: u32,
    pub relation_ordinal: u32,
    pub side: u8,
    pub ordinal: u32,
    pub handle: u64,
    pub resolved: u8,
    pub type_token: u32,
    pub actor: u32,
    pub recipient: u32,
    pub state_count: u32,
    pub first_state: u32,
    pub country_count: u32,
    pub first_country: u32,
}

pub fn read_goal(
    memory: &impl Memory,
    base: usize,
    countries: &ccountry::Reader<'_, impl Memory>,
    mut row: Row,
) -> Result<Row, &'static str> {
    let Some(pointer) = creference_registry::resolve(memory, base, row.handle)? else {
        return Ok(row);
    };
    if read::<u64>(memory, pointer) != engine_sites::at(base, VTABLE_RVA).map(|p| p as u64) {
        return Err("war goal vtable mismatch");
    }
    let field = |offset| {
        pointer
            .checked_add(offset)
            .ok_or("war goal address overflow")
    };
    if read::<u64>(memory, field(HANDLE)?) != Some(row.handle) {
        return Err("war goal handle mismatch");
    }
    row.actor = read(memory, field(ACTOR)?).ok_or("war goal actor unreadable")?;
    row.recipient = read(memory, field(RECIPIENT)?).ok_or("war goal recipient unreadable")?;
    countries.resolve(row.actor)?;
    countries.resolve(row.recipient)?;
    let definition =
        read::<u64>(memory, field(TYPE)?).ok_or("war goal type pointer unreadable")? as usize;
    row.type_token = cwar_goal_type::token(memory, base, definition)?;
    let states = Array::read(memory, field(STATES)?, 8)
        .ok_or("war goal state array invalid or unreadable")?;
    row.state_count = states.count;
    if states.count != 0 {
        let state = read::<u64>(memory, states.data)
            .ok_or("war goal first state pointer unreadable")? as usize;
        if state == 0
            || read::<u64>(memory, state)
                != engine_sites::at(base, cstate::VTABLE_RVA).map(|p| p as u64)
        {
            return Err("war goal state vtable mismatch");
        }
        row.first_state = state
            .checked_add(cstate::ID)
            .and_then(|p| read(memory, p))
            .ok_or("war goal first state id unreadable")?;
    }
    let targets = Array::read(memory, field(COUNTRIES)?, 4)
        .ok_or("war goal country array invalid or unreadable")?;
    row.country_count = targets.count;
    if targets.count != 0 {
        row.first_country =
            read(memory, targets.data).ok_or("war goal first country unreadable")?;
        countries.resolve(row.first_country)?;
    }
    row.resolved = 1;
    Ok(row)
}
