
pub const STRIDE: usize = 0x58;
pub const DEFINITION: usize = 0x00;
pub const COUNTRY: usize = 0x08;
pub const CASTER: usize = 0x10;
pub const STRATEGIC_REGION: usize = 0x20;
pub const ACTIVATION_HOUR: usize = 0x30;
pub const PHASE: usize = 0x48;
pub const ACTIVE: u8 = 0;
pub const COOLDOWN: u8 = 1;
pub const ALLOCATED_COMMAND_POWER: usize = 0x50;

use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    msvc_string,
    read,
    read_slice,
    walk::Outcome,
};
use crate::cability;
use engine_native::{carmy_leader, cunit_leader};
use engine_native_parts::{cnavy_leader, cstrategic_region};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub country: u32,
    pub ordinal: u32,
    pub scope_country: u32,
    pub token_start: usize,
    pub token_len: usize,
    pub caster: Option<u64>,
    pub strategic_region: Option<u32>,
    pub division_count: i32,
    pub activation_hour: i32,
    pub phase: u8,
    pub allocate_cost: u8,
    pub allocated_command_power: i64,
    pub duration_hours: i32,
    pub cooldown_hours: i32,
    pub target_kind: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenWalk {
    pub outcome: Outcome,
    pub bytes_len: usize,
    pub required_bytes: usize,
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    country: u32,
    array_address: usize,
    mut output: engine_native_memory::walk::Buffer<'_, Row>,
    mut tokens: engine_native_memory::walk::Buffer<'_, u8>,
) -> TokenWalk {
    let result = (|| {
        let array = Array::read(memory, array_address, STRIDE)
            .ok_or("active ability array unreadable or invalid")?;
        output.ensure(array.count as usize)?;
        let mut len = 0;
        let mut bytes_len = 0_usize;
        let mut required_bytes = 0_usize;
        let truncated = |len, ordinal: u32, counted: u32, bytes_len, required_bytes| {
            Ok(TokenWalk {
                outcome: Outcome::Truncated {
                    len,
                    unread_rows: array.count - ordinal,
                },
                bytes_len,
                required_bytes: count_tokens(memory, base, array, counted, required_bytes),
            })
        };
        for ordinal in 0..array.count {
            if len == output.len() {
                return truncated(len, ordinal, ordinal, bytes_len, required_bytes);
            }
            let pointer = array
                .element(ordinal, STRIDE)
                .ok_or("active ability record address overflow")?;
            let record = record(memory, pointer)?;
            let definition = definition(memory, base, record.definition)?;
            required_bytes = required_bytes
                .checked_add(definition.token_len)
                .ok_or("active ability token byte count overflow")?;
            tokens.ensure(
                bytes_len
                    .checked_add(definition.token_len)
                    .ok_or("active ability token byte count overflow")?,
            )?;
            if definition.token_len > tokens.len() - bytes_len {
                return truncated(len, ordinal, ordinal + 1, bytes_len, required_bytes);
            }
            let caster = caster(memory, base, record.caster)?;
            let strategic_region = strategic_region(memory, base, record.strategic_region)?;
            let end = bytes_len + definition.token_len;
            match definition.token {
                Token::Inline(bytes) => {
                    tokens[bytes_len..end].copy_from_slice(&bytes[..definition.token_len])
                }
                Token::Heap(source) => {
                    if !read_slice(memory, source, &mut tokens[bytes_len..end]) {
                        return Err("active ability token bytes unreadable");
                    }
                }
            }
            output[len] = Row {
                country,
                ordinal,
                scope_country: record.scope_country,
                token_start: bytes_len,
                token_len: definition.token_len,
                caster,
                strategic_region,
                division_count: record.division_count,
                activation_hour: record.activation_hour,
                phase: record.phase,
                allocate_cost: definition.allocate_cost,
                allocated_command_power: record.allocated_command_power,
                duration_hours: definition.duration_hours,
                cooldown_hours: definition.cooldown_hours,
                target_kind: definition.target_kind,
            };
            bytes_len = end;
            len += 1;
        }
        Ok(TokenWalk {
            outcome: Outcome::Rows { len },
            bytes_len,
            required_bytes,
        })
    })();
    result.unwrap_or_else(|reason| TokenWalk {
        outcome: Outcome::Unavailable { reason },
        bytes_len: 0,
        required_bytes: 0,
    })
}

pub fn demand(
    memory: &impl Memory,
    base: usize,
    array_address: usize,
) -> Result<(usize, usize), &'static str> {
    let array = Array::read(memory, array_address, STRIDE)
        .ok_or("active ability array unreadable or invalid")?;
    let expected = engine_sites::at(base, cability::VTABLE_RVA)
        .ok_or("active ability module address overflow")? as u64;
    let mut bytes = 0_usize;
    for ordinal in 0..array.count {
        let definition = array
            .element(ordinal, STRIDE)
            .and_then(|pointer| pointer.checked_add(DEFINITION))
            .and_then(|at| read::<u64>(memory, at))
            .and_then(|pointer| usize::try_from(pointer).ok())
            .filter(|&pointer| pointer != 0)
            .ok_or("active ability definition pointer unreadable or null")?;
        if read::<u64>(memory, definition) != Some(expected) {
            return Err("active ability definition vtable mismatch");
        }
        let token = definition
            .checked_add(cability::TOKEN)
            .ok_or("active ability token address overflow")?;
        let descriptor = msvc_string::Descriptor::read(memory, token)?;
        bytes = bytes
            .checked_add(descriptor.len)
            .ok_or("active ability token byte count overflow")?;
    }
    Ok((array.count as usize, bytes))
}

fn count_tokens(
    memory: &impl Memory,
    base: usize,
    array: Array,
    first: u32,
    mut required: usize,
) -> usize {
    let Some(expected) = engine_sites::at(base, cability::VTABLE_RVA) else {
        return required;
    };
    let mut last: Option<(usize, usize)> = None;
    for ordinal in first..array.count {
        let Some(definition) = array
            .element(ordinal, STRIDE)
            .and_then(|record| record.checked_add(DEFINITION))
            .and_then(|address| read::<u64>(memory, address))
            .and_then(|pointer| usize::try_from(pointer).ok())
        else {
            return required;
        };
        let token_len = match last {
            Some((pointer, token_len)) if pointer == definition => token_len,
            _ => {
                let mut vtable = [0; 8];
                let mut header = [0; msvc_string::STRIDE];
                let Some(token) = definition.checked_add(cability::TOKEN) else {
                    return required;
                };
                if memory.copy_scattered([definition, token], &mut [&mut vtable, &mut header]) != 2
                    || u64::from_le_bytes(vtable) != expected as u64
                {
                    return required;
                }
                let length = u64::from_le_bytes(
                    header[msvc_string::LENGTH..msvc_string::CAPACITY]
                        .try_into()
                        .unwrap(),
                );
                let capacity =
                    u64::from_le_bytes(header[msvc_string::CAPACITY..].try_into().unwrap());
                let Some(token_len) = usize::try_from(length)
                    .ok()
                    .filter(|_| length <= capacity && capacity >= msvc_string::INLINE_CAPACITY)
                else {
                    return required;
                };
                last = Some((definition, token_len));
                token_len
            }
        };
        let Some(total) = required.checked_add(token_len) else {
            return required;
        };
        required = total;
    }
    required
}

struct Record {
    definition: usize,
    scope_country: u32,
    caster: usize,
    strategic_region: usize,
    division_count: i32,
    activation_hour: i32,
    phase: u8,
    allocated_command_power: i64,
}

fn record(memory: &impl Memory, pointer: usize) -> Result<Record, &'static str> {
    let at = |offset| {
        pointer
            .checked_add(offset)
            .ok_or("active ability record address overflow")
    };
    let mut definition_country = [0; 12];
    let mut caster_count = [0; 12];
    let mut target = [0; 8];
    let mut hour = [0; 4];
    let mut phase = [0; 1];
    let mut cost = [0; 8];
    if memory.copy_scattered(
        [
            at(DEFINITION)?,
            at(CASTER)?,
            at(STRATEGIC_REGION)?,
            at(ACTIVATION_HOUR)?,
            at(PHASE)?,
            at(ALLOCATED_COMMAND_POWER)?,
        ],
        &mut [
            &mut definition_country,
            &mut caster_count,
            &mut target,
            &mut hour,
            &mut phase,
            &mut cost,
        ],
    ) != 6
    {
        return Err("active ability record fields unreadable");
    }
    let pointer = |bytes: &[u8]| {
        usize::try_from(u64::from_le_bytes(bytes.try_into().unwrap()))
            .map_err(|_| "active ability reference address overflow")
    };
    Ok(Record {
        definition: pointer(&definition_country[..8])?,
        scope_country: u32::from_le_bytes(definition_country[8..].try_into().unwrap()),
        caster: pointer(&caster_count[..8])?,
        strategic_region: pointer(&target)?,
        division_count: i32::from_le_bytes(caster_count[8..].try_into().unwrap()),
        activation_hour: i32::from_le_bytes(hour),
        phase: phase[0],
        allocated_command_power: i64::from_le_bytes(cost),
    })
}

struct Definition {
    token: Token,
    token_len: usize,
    target_kind: i32,
    allocate_cost: u8,
    duration_hours: i32,
    cooldown_hours: i32,
}

enum Token {
    Inline([u8; 16]),
    Heap(usize),
}

fn definition(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
) -> Result<Definition, &'static str> {
    let expected = engine_sites::at(base, cability::VTABLE_RVA)
        .ok_or("active ability module address overflow")? as u64;
    if read::<u64>(memory, pointer) != Some(expected) {
        return Err("active ability definition vtable mismatch");
    }
    let at = |offset| {
        pointer
            .checked_add(offset)
            .ok_or("active ability definition address overflow")
    };
    let mut token = [0; msvc_string::STRIDE];
    let mut target_and_cost_flag = [0; 5];
    let mut duration_cooldown = [0; 8];
    if memory.copy_scattered(
        [
            at(cability::TOKEN)?,
            at(cability::TARGET_KIND)?,
            at(cability::DURATION_HOURS)?,
        ],
        &mut [
            &mut token,
            &mut target_and_cost_flag,
            &mut duration_cooldown,
        ],
    ) != 3
    {
        return Err("active ability definition fields unreadable");
    }
    let length = u64::from_le_bytes(
        token[msvc_string::LENGTH..msvc_string::CAPACITY]
            .try_into()
            .unwrap(),
    );
    let capacity = u64::from_le_bytes(token[msvc_string::CAPACITY..].try_into().unwrap());
    if length > capacity || capacity < msvc_string::INLINE_CAPACITY {
        return Err("active ability token header invalid");
    }
    let token_len = usize::try_from(length).map_err(|_| "active ability token length overflow")?;
    let token = if capacity == msvc_string::INLINE_CAPACITY {
        if token[token_len] != 0 {
            return Err("active ability token terminator unreadable or invalid");
        }
        Token::Inline(token[..16].try_into().unwrap())
    } else {
        let source = usize::try_from(u64::from_le_bytes(token[..8].try_into().unwrap()))
            .ok()
            .filter(|&p| p != 0)
            .ok_or("active ability token pointer invalid")?;
        let terminator = source
            .checked_add(token_len)
            .ok_or("active ability token address overflow")?;
        if read::<u8>(memory, terminator) != Some(0) {
            return Err("active ability token terminator unreadable or invalid");
        }
        Token::Heap(source)
    };
    Ok(Definition {
        token,
        token_len,
        target_kind: i32::from_le_bytes(target_and_cost_flag[..4].try_into().unwrap()),
        allocate_cost: target_and_cost_flag[cability::ALLOCATE_COST - cability::TARGET_KIND],
        duration_hours: i32::from_le_bytes(duration_cooldown[..4].try_into().unwrap()),
        cooldown_hours: i32::from_le_bytes(duration_cooldown[4..].try_into().unwrap()),
    })
}

fn caster(memory: &impl Memory, base: usize, pointer: usize) -> Result<Option<u64>, &'static str> {
    if pointer == 0 {
        return Ok(None);
    }
    let identity =
        read::<[u8; 16]>(memory, pointer).ok_or("active ability caster identity unreadable")?;
    let vtable = u64::from_le_bytes(identity[..8].try_into().unwrap());
    let known = [
        cunit_leader::VTABLE_RVA,
        carmy_leader::VTABLE_RVA,
        cnavy_leader::VTABLE_RVA,
        engine_native_parts::coperative_leader_layout::VTABLE_RVA,
    ];
    if engine_sites::which(base, vtable as usize, &known).is_none() {
        return Err("active ability caster vtable mismatch");
    }
    let handle = u64::from_le_bytes(identity[cunit_leader::TYPE..].try_into().unwrap());
    if handle as u32 != cunit_leader::REFERENCE_TYPE {
        return Err("active ability caster handle type mismatch");
    }
    Ok(Some(handle))
}

fn strategic_region(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
) -> Result<Option<u32>, &'static str> {
    if pointer == 0 {
        return Ok(None);
    }
    let identity = read::<[u8; 16]>(memory, pointer)
        .ok_or("active ability strategic region identity unreadable")?;
    let primary = engine_sites::at(base, cstrategic_region::VTABLE_RVA)
        .ok_or("active ability module address overflow")? as u64;
    let secondary = engine_sites::at(base, cstrategic_region::SECONDARY_VTABLE_RVA)
        .ok_or("active ability module address overflow")? as u64;
    if u64::from_le_bytes(identity[..8].try_into().unwrap()) != primary
        || u64::from_le_bytes(identity[8..].try_into().unwrap()) != secondary
    {
        return Err("active ability strategic region vtable mismatch");
    }
    cstrategic_region::id(memory, base, pointer)
}
