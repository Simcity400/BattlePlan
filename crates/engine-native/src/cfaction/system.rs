
use engine_sites::Rva;
use engine_native_memory::{Memory, cpdx_array::Array, read, walk::Outcome};
use crate::{ccountry, cfaction, cgame_state};

pub const VTABLE_RVA: Rva = Rva(0x029e_2fd0);

pub const FACTIONS: usize = 0x20;
pub const EXTRACTED_RESOURCES: usize = 0x38;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct MemberRow {
    pub country: u32,
    pub faction: u64,
    pub ordinal: u32,
}

pub fn roster(memory: &impl Memory, base: usize, game_state: usize) -> Result<Array, &'static str> {
    let pointer = game_state
        .checked_add(cgame_state::FACTION_SYSTEM)
        .and_then(|p| read::<u64>(memory, p))
        .and_then(|p| usize::try_from(p).ok())
        .filter(|&p| p != 0)
        .ok_or("faction system unreadable or null")?;
    let expected = engine_sites::at(base, VTABLE_RVA)
        .ok_or("module address overflow")?;
    if read::<u64>(memory, pointer) != Some(expected as u64) {
        return Err("faction system vtable mismatch");
    }
    pointer
        .checked_add(FACTIONS)
        .and_then(|p| Array::read(memory, p, 8))
        .ok_or("faction roster unreadable or invalid")
}

pub fn accounts(memory: &impl Memory, base: usize, state: usize) -> Result<Array, &'static str> {
    let system = state
        .checked_add(cgame_state::FACTION_SYSTEM)
        .and_then(|at| read::<u64>(memory, at))
        .and_then(|value| usize::try_from(value).ok())
        .filter(|value| *value != 0)
        .ok_or("faction account system unavailable")?;
    let vtable =
        engine_sites::at(base, VTABLE_RVA).ok_or("faction account system vtable mismatch")?;
    if read::<u64>(memory, system) != Some(vtable as u64) {
        return Err("faction account system vtable mismatch");
    }
    system
        .checked_add(engine_native_parts::cfaction_member_status::ACCOUNTS)
        .and_then(|at| Array::read(memory, at, engine_native_parts::cfaction_member_status::STRIDE))
        .ok_or("faction account array invalid")
}

fn pointer(memory: &impl Memory, array: Array, index: u32) -> Result<usize, &'static str> {
    array
        .element(index, 8)
        .and_then(|p| read::<u64>(memory, p))
        .and_then(|p| usize::try_from(p).ok())
        .filter(|&p| p != 0)
        .ok_or("faction roster pointer unreadable or null")
}

pub fn faction(
    memory: &impl Memory,
    base: usize,
    roster: Array,
    index: u32,
) -> Result<(usize, u64), &'static str> {
    let address = pointer(memory, roster, index)?;
    let id = cfaction::identity(memory, base, address)?;
    for previous in 0..index {
        let other = pointer(memory, roster, previous)?;
        let other_id = other
            .checked_add(cfaction::REFERENCE)
            .and_then(|p| read::<u64>(memory, p))
            .ok_or("faction handle unreadable")?;
        if other == address || other_id == id {
            return Err("duplicate faction pointer or handle");
        }
    }
    Ok((address, id))
}

pub fn count_members(memory: &impl Memory, base: usize, game_state: usize) -> Outcome {
    walk_members_buffer(memory, base, game_state, engine_native_memory::walk::Buffer::Count)
}

pub fn walk_members(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<MemberRow>,
) -> Outcome {
    walk_members_buffer(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(output),
    )
}

fn walk_members_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: engine_native_memory::walk::Buffer<'_, MemberRow>,
) -> Outcome {
    let result = (|| {
        let roster = roster(memory, base, game_state)?;
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        let mut len = 0_usize;
        let mut unread_rows = 0_u32;
        for index in 0..roster.count {
            let (address, id) = faction(memory, base, roster, index)?;
            let members = address
                .checked_add(cfaction::MEMBERS)
                .and_then(|p| Array::read(memory, p, 8))
                .ok_or("faction members unreadable or invalid")?;
            output.ensure(
                len.checked_add(members.count as usize)
                    .ok_or("faction member count overflow")?,
            )?;
            for ordinal in 0..members.count {
                let member = members
                    .element(ordinal, 8)
                    .and_then(|p| read::<u64>(memory, p))
                    .and_then(|p| usize::try_from(p).ok())
                    .filter(|&p| p != 0)
                    .ok_or("faction member pointer unreadable or null")?;
                if len == output.len() {
                    unread_rows = unread_rows
                        .checked_add(1)
                        .ok_or("faction unread member count overflow")?;
                    continue;
                }
                let country_id = member
                    .checked_add(ccountry::ID)
                    .and_then(|p| read::<u32>(memory, p))
                    .ok_or("faction member country id unreadable")?;
                let country = if country_id == 0 {
                    ccountry::read_reserved_root(memory, base, game_state)?
                } else {
                    countries.resolve(country_id)?
                };
                if country.pointer != member {
                    return Err("faction member differs from canonical country object");
                }
                if country_faction(memory, base, member)? != address {
                    return Err("country faction differs from membership roster");
                }
                if output[..len].iter().any(|row| row.country == country.id) {
                    return Err("country has duplicate faction membership");
                }
                output[len] = MemberRow {
                    country: country.id,
                    faction: id,
                    ordinal,
                };
                len += 1;
            }
        }
        if unread_rows != 0 {
            return Ok(Outcome::Truncated { len, unread_rows });
        }
        for slot in 1..countries.count() {
            let Some(country) = countries.at(slot)? else {
                continue;
            };
            let address = country_faction(memory, base, country.pointer)?;
            let member = output[..len].iter().find(|row| row.country == country.id);
            match (address, member) {
                (0, None) => {}
                (0, Some(_)) => return Err("faction member country has no faction"),
                (_, None) => return Err("country faction is missing from member roster"),
                (_, Some(member)) => {
                    if cfaction::identity(memory, base, address)? != member.faction {
                        return Err("country faction handle differs from member roster");
                    }
                }
            }
        }
        Ok(Outcome::Rows { len })
    })();
    result.unwrap_or_else(|reason| Outcome::Unavailable { reason })
}

fn country_faction(
    memory: &impl Memory,
    base: usize,
    country: usize,
) -> Result<usize, &'static str> {
    let diplomacy = country
        .checked_add(ccountry::DIPLOMACY_STATUS)
        .and_then(|p| read::<u64>(memory, p))
        .and_then(|p| usize::try_from(p).ok())
        .filter(|&p| p != 0)
        .ok_or("country diplomacy unreadable or null")?;
    let expected = engine_sites::at(base, engine_native_parts::cdiplomacy_status_layout::VTABLE_RVA)
        .ok_or("module address overflow")?;
    if read::<u64>(memory, diplomacy) != Some(expected as u64) {
        return Err("country diplomacy vtable mismatch");
    }
    if diplomacy
        .checked_add(engine_native_parts::cdiplomacy_status_layout::COUNTRY)
        .and_then(|p| read::<u64>(memory, p))
        != Some(country as u64)
    {
        return Err("country diplomacy owner differs from country");
    }
    diplomacy
        .checked_add(engine_native_parts::cdiplomacy_status_layout::FACTION)
        .and_then(|p| read::<u64>(memory, p))
        .and_then(|p| usize::try_from(p).ok())
        .ok_or("country faction pointer unreadable")
}
