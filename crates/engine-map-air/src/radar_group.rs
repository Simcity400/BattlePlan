
use engine_native_memory::{
    Memory,
    cpdx_array::{Array, copy_u32s},
    read,
    walk::{Buffer, Outcome},
};
use engine_native::{ccountry, cstate};
use engine_native_parts::cradars_pool;
use engine_sites::Rva;

pub const PROVINCES: usize = 0;
pub const PROVINCES_COUNT: usize = 0x0c;
pub const STATE: usize = 0x48;
pub const SCALAR_50: usize = 0x50;
pub const COVERAGE_RADIUS: usize = SCALAR_50;
pub const PARENT: usize = 0x60;
pub const SIZE: usize = 0x70;
pub const UPDATE_RVA: Rva = Rva(0x0112_b630);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub country: u32,
    pub ordinal: u32,
    pub state: Option<u32>,
    pub symbol: Option<Symbol>,
    pub provinces_start: usize,
    pub provinces_len: usize,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Symbol {
    pub radius: i64,
}

pub fn radius(memory: &impl Memory, group: usize) -> Option<i64> {
    group
        .checked_add(COVERAGE_RADIUS)
        .and_then(|at| read::<i64>(memory, at))
}

pub fn symbol(memory: &impl Memory, group: usize, state: usize) -> Option<Symbol> {
    (state != 0)
        .then(|| radius(memory, group))
        .flatten()
        .map(|radius| Symbol { radius })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Walk {
    pub outcome: Outcome,
    pub provinces_len: usize,
    pub required_provinces: usize,
}

pub fn count(memory: &impl Memory, base: usize, game_state: usize) -> Walk {
    walk_buffers(memory, base, game_state, Buffer::Count, Buffer::Count, |_, _| None)
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<Row>,
    provinces: &mut Vec<u32>,
) -> Walk {
    walk_buffers(
        memory,
        base,
        game_state,
        Buffer::Growing(output),
        Buffer::Growing(provinces),
        |_, _| None,
    )
}

pub fn walk_with_symbols(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<Row>,
    provinces: &mut Vec<u32>,
    symbols: impl FnMut(usize, usize) -> Option<Symbol>,
) -> Walk {
    walk_buffers(
        memory,
        base,
        game_state,
        Buffer::Growing(output),
        Buffer::Growing(provinces),
        symbols,
    )
}

fn walk_buffers(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: Buffer<'_, Row>,
    mut provinces: Buffer<'_, u32>,
    mut symbols: impl FnMut(usize, usize) -> Option<Symbol>,
) -> Walk {
    let mut provinces_len = 0;
    let mut required_provinces = 0_usize;
    let result = (|| {
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        let mut len = 0_usize;
        let mut unread_rows = 0_u32;
        for slot in 1..countries.count() {
            let Some(country) = countries.at(slot)? else {
                continue;
            };
            let pool = country
                .pointer
                .checked_add(ccountry::RADARS_POOL)
                .ok_or("radar pool address overflow")?;
            let expected = engine_sites::at(base, cradars_pool::VTABLE_RVA)
                .ok_or("module address overflow")?;
            let mut primary = [0; 8];
            let mut owner = [0; 4];
            let mut header = [0; 16];
            let completed = memory.copy_scattered(
                [
                    Some(pool),
                    country.pointer.checked_add(ccountry::RADARS_POOL_COUNTRY),
                    country.pointer.checked_add(ccountry::RADAR_GROUPS),
                ]
                .map(|at| at.unwrap_or(0)),
                &mut [&mut primary, &mut owner, &mut header],
            );
            if completed == 0 || u64::from_le_bytes(primary) != expected as u64 {
                return Err("radar pool vtable mismatch");
            }
            if completed < 2 {
                return Err("radar pool country reference unreadable");
            }
            if countries.resolve(u32::from_le_bytes(owner))?.pointer != country.pointer {
                return Err("radar pool country differs from its owner");
            }
            let groups = (completed == 3)
                .then(|| Array::from_header(header, 8))
                .flatten()
                .ok_or("radar group vector unreadable or invalid")?;
            output.ensure(
                len.checked_add(groups.count as usize)
                    .ok_or("radar row demand overflow")?,
            )?;
            for ordinal in 0..groups.count {
                let group = groups
                    .element(ordinal, 8)
                    .and_then(|at| read::<u64>(memory, at))
                    .and_then(|pointer| usize::try_from(pointer).ok())
                    .ok_or("radar group pointer unreadable or address overflow")?;
                if group == 0 {
                    return Err("counted radar group vector contains a null group");
                }
                if group % 8 != 0 {
                    return Err("radar group pointer is not eight-aligned");
                }
                let mut parent = [0; 8];
                let mut state = [0; 8];
                let mut header = [0; 16];
                let completed = memory.copy_scattered(
                    [PARENT, STATE, PROVINCES].map(|offset| group.checked_add(offset).unwrap_or(0)),
                    &mut [&mut parent, &mut state, &mut header],
                );
                if completed == 0 || u64::from_le_bytes(parent) != pool as u64 {
                    return Err("radar group parent differs from its country pool");
                }
                let state = (completed >= 2)
                    .then(|| usize::try_from(u64::from_le_bytes(state)).ok())
                    .flatten()
                    .ok_or("radar group state pointer unreadable")?;
                let host = state;
                let state = if state == 0 {
                    None
                } else {
                    let expected = engine_sites::at(base, cstate::VTABLE_RVA)
                        .ok_or("module address overflow")?;
                    if read::<u64>(memory, state) != Some(expected as u64) {
                        return Err("radar group state vtable mismatch");
                    }
                    Some(
                        state
                            .checked_add(cstate::ID)
                            .and_then(|at| read::<u32>(memory, at))
                            .ok_or("radar group state id unreadable")?,
                    )
                };
                let covered = (completed == 3)
                    .then(|| Array::from_header(header, 4))
                    .flatten()
                    .ok_or("radar coverage vector unreadable or invalid")?;
                let count = covered.count as usize;
                required_provinces = required_provinces
                    .checked_add(count)
                    .ok_or("radar coverage demand overflow")?;
                provinces.ensure(required_provinces)?;
                if len == output.len() || count > provinces.len() - provinces_len {
                    unread_rows = unread_rows
                        .checked_add(1)
                        .ok_or("radar group omitted count overflow")?;
                    continue;
                }
                let destination = &mut provinces[provinces_len..provinces_len + count];
                copy_u32s(memory, covered, destination, "radar coverage unreadable")?;
                if destination.contains(&0) {
                    return Err("radar coverage contains province id zero");
                }
                output[len] = Row {
                    country: country.id,
                    ordinal,
                    state,
                    symbol: symbols(group, host),
                    provinces_start: provinces_len,
                    provinces_len: count,
                };
                len += 1;
                provinces_len += count;
            }
        }
        Ok(if unread_rows == 0 {
            Outcome::Rows { len }
        } else {
            Outcome::Truncated { len, unread_rows }
        })
    })();
    Walk {
        outcome: result.unwrap_or_else(|reason| Outcome::Unavailable { reason }),
        provinces_len,
        required_provinces,
    }
}
