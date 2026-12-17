
use engine_native_memory::{Memory, cpdx_array::Array, read, walk::Outcome};
use engine_native::{cgame_state, cstate};
use engine_native_parts::cstate_template;
use engine_sites::Rva;

pub const STRIDE: usize = 0x10;
pub const AMOUNT: usize = 0x00;
pub const FIXED_POINT_SCALE: i64 = 100_000;
pub const CONSTRUCTOR_RVA: Rva = Rva(0x00c2_0880);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub state: u32,
    pub resource: u32,
    pub ordinal: u32,
    pub amount: i64,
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
    mut output: engine_native_memory::walk::Buffer<'_, Row>,
) -> Outcome {
    let result = (|| {
        let states = game_state
            .checked_add(cgame_state::STATES)
            .and_then(|p| Array::read(memory, p, 8))
            .ok_or("resource state array unreadable or invalid")?;
        if states.count < 2 {
            return Err("resource state array has no state slots");
        }
        let state_vtable =
            engine_sites::at(base, cstate::VTABLE_RVA).ok_or("module address overflow")? as u64;
        let template_vtable = engine_sites::at(base, cstate_template::VTABLE_RVA)
            .ok_or("module address overflow")? as u64;
        let mut len = 0_usize;
        let mut unread_rows = 0_u32;
        for state in 1..states.count {
            let pointer = states
                .element(state, 8)
                .and_then(|p| read::<u64>(memory, p))
                .and_then(|p| usize::try_from(p).ok())
                .ok_or("resource state pointer unreadable")?;
            if pointer == 0 {
                continue;
            }
            if read::<u64>(memory, pointer) != Some(state_vtable) {
                return Err("resource state vtable mismatch");
            }
            if pointer
                .checked_add(cstate::ID)
                .and_then(|p| read::<u32>(memory, p))
                != Some(state)
            {
                return Err("resource state id differs from slot");
            }
            let template = pointer
                .checked_add(cstate::TEMPLATE)
                .and_then(|p| read::<u64>(memory, p))
                .and_then(|p| usize::try_from(p).ok())
                .filter(|&p| p != 0)
                .ok_or("resource state template unreadable or null")?;
            if read::<u64>(memory, template) != Some(template_vtable) {
                return Err("resource state template vtable mismatch");
            }
            if template
                .checked_add(cstate_template::ID)
                .and_then(|p| read::<u32>(memory, p))
                != Some(state)
            {
                return Err("resource state template id mismatch");
            }
            let resources = template
                .checked_add(cstate_template::RESOURCES)
                .and_then(|p| Array::read(memory, p, STRIDE))
                .ok_or("state resource vector unreadable or invalid")?;
            output.ensure(
                len.checked_add(resources.count as usize)
                    .ok_or("state resource row count overflow")?,
            )?;
            let state_start = len;
            for ordinal in 0..resources.count {
                if len == output.len() {
                    unread_rows = unread_rows
                        .checked_add(1)
                        .ok_or("state resource omitted row count overflow")?;
                    continue;
                }
                let entry = resources
                    .element(ordinal, STRIDE)
                    .ok_or("state resource address overflow")?;
                let bytes =
                    read::<[u8; 12]>(memory, entry).ok_or("state resource entry unreadable")?;
                let amount = i64::from_le_bytes(bytes[..8].try_into().unwrap());
                let resource = u32::from_le_bytes(bytes[8..].try_into().unwrap());
                if output[state_start..len]
                    .iter()
                    .any(|row| row.resource == resource)
                {
                    return Err("duplicate resource id in state vector");
                }
                output[len] = Row {
                    state,
                    resource,
                    ordinal,
                    amount,
                };
                len += 1;
            }
        }
        Ok(if unread_rows == 0 {
            Outcome::Rows { len }
        } else {
            Outcome::Truncated { len, unread_rows }
        })
    })();
    result.unwrap_or_else(|reason| Outcome::Unavailable { reason })
}
