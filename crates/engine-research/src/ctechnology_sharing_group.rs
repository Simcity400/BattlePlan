
use engine_native_memory::{Memory, cpdx_array::Array, read, walk::Outcome};
use engine_native::{ccountry, cgame_state};
use engine_sites::Rva;

pub const VTABLE_RVA: Rva = Rva(0x0279_f740);
pub const ID_TOKEN: usize = 0x08;
pub const BASE_BONUS: usize = 0x10;
pub const MEMBERS: usize = 0x18;
pub const MEMBER_CAPACITY: usize = 0x20;
pub const MEMBER_COUNT: usize = 0x24;
pub const BONUSES: usize = 0x30;
pub const BONUS_COUNT: usize = 0x3c;
pub const TEMPLATE: usize = 0x48;
pub const MEMBER_STRIDE: usize = 4;
pub const BONUS_STRIDE: usize = 8;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Row {
    pub id: u32,
    pub base_bonus: i64,
    pub member_count: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MemberRow {
    pub group: u32,
    pub ordinal: u32,
    pub country: u32,
    pub bonus: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Walk {
    pub groups: Outcome,
    pub members: Outcome,
}

pub fn count(memory: &impl Memory, base: usize, game_state: usize) -> Walk {
    walk_buffer(memory, base, game_state, engine_native_memory::walk::Buffer::Count, engine_native_memory::walk::Buffer::Count)
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    groups: &mut Vec<Row>,
    members: &mut Vec<MemberRow>,
) -> Walk {
    walk_buffer(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(groups),
        engine_native_memory::walk::Buffer::Growing(members),
    )
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut groups: engine_native_memory::walk::Buffer<'_, Row>,
    mut members: engine_native_memory::walk::Buffer<'_, MemberRow>,
) -> Walk {
    let result = (|| {
        let array = game_state
            .checked_add(cgame_state::TECH_SHARING_GROUPS)
            .and_then(|p| Array::read(memory, p, 8))
            .ok_or("technology-sharing group array unreadable or invalid")?;
        if array.count == 0 {
            return Ok(Walk {
                groups: Outcome::Rows { len: 0 },
                members: Outcome::Rows { len: 0 },
            });
        }
        groups.ensure(array.count as usize)?;
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        let mut group_len = 0;
        let mut member_len = 0_usize;
        let mut group_omitted = 0_u32;
        let mut member_omitted = 0_u32;
        for index in 0..array.count {
            let pointer = array
                .element(index, 8)
                .and_then(|p| read::<u64>(memory, p))
                .and_then(|p| usize::try_from(p).ok())
                .filter(|&p| p != 0)
                .ok_or("technology-sharing group pointer unreadable or null")?;
            let header = header(memory, base, pointer)?;
            if groups[..group_len].iter().any(|row| row.id == header.id) {
                return Err("duplicate technology-sharing group identity");
            }
            if group_len < groups.len() {
                groups[group_len] = Row {
                    id: header.id,
                    base_bonus: header.base_bonus,
                    member_count: header.members.count,
                };
                group_len += 1;
            } else {
                group_omitted += 1;
            }
            members.ensure(
                member_len
                    .checked_add(header.members.count as usize)
                    .ok_or("technology-sharing member demand overflow")?,
            )?;
            for ordinal in 0..header.members.count {
                if member_len == members.len() {
                    member_omitted = member_omitted
                        .checked_add(header.members.count - ordinal)
                        .ok_or("technology-sharing omitted row count overflow")?;
                    break;
                }
                let country = header
                    .members
                    .element(ordinal, MEMBER_STRIDE)
                    .and_then(|p| read::<u32>(memory, p))
                    .ok_or("technology-sharing member unreadable")?;
                countries.resolve(country)?;
                let bonus = header
                    .bonuses
                    .element(ordinal, BONUS_STRIDE)
                    .and_then(|p| read::<i64>(memory, p))
                    .ok_or("technology-sharing member bonus unreadable")?;
                members[member_len] = MemberRow {
                    group: header.id,
                    ordinal,
                    country,
                    bonus,
                };
                member_len += 1;
            }
        }
        Ok(Walk {
            groups: outcome(group_len, group_omitted),
            members: outcome(member_len, member_omitted),
        })
    })();
    result.unwrap_or_else(|reason| Walk {
        groups: Outcome::Unavailable { reason },
        members: Outcome::Unavailable { reason },
    })
}

struct Header {
    id: u32,
    base_bonus: i64,
    members: Array,
    bonuses: Array,
}

fn header(memory: &impl Memory, base: usize, pointer: usize) -> Result<Header, &'static str> {
    let expected = engine_sites::at(base, VTABLE_RVA).ok_or("module address overflow")?;
    if read::<u64>(memory, pointer) != Some(expected as u64) {
        return Err("technology-sharing group vtable mismatch");
    }
    let at = |offset| {
        pointer
            .checked_add(offset)
            .ok_or("technology-sharing address overflow")
    };
    let id = read::<u32>(memory, at(ID_TOKEN)?)
        .filter(|&id| id != 0 && id <= i32::MAX as u32)
        .ok_or("technology-sharing group identity unreadable or invalid")?;
    let base_bonus =
        read::<i64>(memory, at(BASE_BONUS)?).ok_or("technology-sharing base bonus unreadable")?;
    let members = Array::read(memory, at(MEMBERS)?, MEMBER_STRIDE)
        .ok_or("technology-sharing member array unreadable or invalid")?;
    let bonuses = Array::read(memory, at(BONUSES)?, BONUS_STRIDE)
        .ok_or("technology-sharing bonus array unreadable or invalid")?;
    if members.count != bonuses.count {
        return Err("technology-sharing member and bonus counts differ");
    }
    Ok(Header {
        id,
        base_bonus,
        members,
        bonuses,
    })
}

fn outcome(len: usize, unread_rows: u32) -> Outcome {
    if unread_rows == 0 {
        Outcome::Rows { len }
    } else {
        Outcome::Truncated { len, unread_rows }
    }
}
