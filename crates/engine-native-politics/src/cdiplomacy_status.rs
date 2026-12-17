use engine_native_parts::cdiplomacy_status_layout::{OWNED_WARGOALS, ENEMY_COUNTRIES};
use engine_native_parts::cdiplomacy_status_layout::{VTABLE_RVA, COUNTRY};

use engine_native_memory::{Memory, cpdx_array::Array, read, walk::Outcome};
use engine_native::{ccountry, cwar_relation::goals as cwar_goal};
use engine_sites::Rva;

pub const CONSTRUCTOR_RVA: Rva = Rva(0x00d9_6000);
pub const ENEMY_COUNTRY_COUNT: usize = ENEMY_COUNTRIES + 0xc;
pub const CAPITULATED: usize = 0x328;
pub const CAPITULATED_HOUR: usize = 0x338;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CapitulationRow {
    pub country: u32,
    pub capitulated: u8,
    pub capitulated_hour: i32,
    pub war_goals: Option<u32>,
    pub war_goals_start: usize,
}

pub fn walk_capitulation(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<CapitulationRow>,
    recipients: &mut Vec<u32>,
) -> Outcome {
    walk_capitulation_buffer(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(output),
        engine_native_memory::walk::Buffer::Growing(recipients),
    )
}

pub fn walk_capitulation_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: engine_native_memory::walk::Buffer<'_, CapitulationRow>,
    mut recipients: engine_native_memory::walk::Buffer<'_, u32>,
) -> Outcome {
    let result = (|| {
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        output.ensure(countries.count() as usize)?;
        let mut len = 0;
        let mut used = 0_usize;
        let mut unread_rows = 0_u32;
        let mut found_country = false;
        for slot in 1..countries.count() {
            let Some(country) = countries.at(slot)? else {
                continue;
            };
            found_country = true;
            if len == output.len() {
                unread_rows = unread_rows
                    .checked_add(1)
                    .ok_or("capitulation unread row count overflow")?;
                continue;
            }
            let (mut row, diplomacy) = read_capitulation(memory, base, country)?;
            match war_goals(memory, base, diplomacy, &mut recipients, used)? {
                Some(goals) => {
                    row.war_goals_start = used;
                    row.war_goals = goals;
                    used += goals.unwrap_or(0) as usize;
                }
                None => {
                    unread_rows = unread_rows
                        .checked_add(1)
                        .ok_or("capitulation unread row count overflow")?;
                    continue;
                }
            }
            output[len] = row;
            len += 1;
        }
        if !found_country {
            Err("country table has no readable countries")
        } else if unread_rows == 0 {
            Ok(Outcome::Rows { len })
        } else {
            Ok(Outcome::Truncated { len, unread_rows })
        }
    })();
    result.unwrap_or_else(|reason| Outcome::Unavailable { reason })
}

fn war_goals(
    memory: &impl Memory,
    base: usize,
    diplomacy: usize,
    recipients: &mut engine_native_memory::walk::Buffer<'_, u32>,
    used: usize,
) -> Result<Option<Option<u32>>, &'static str> {
    let Some(goals) = diplomacy
        .checked_add(OWNED_WARGOALS)
        .and_then(|at| Array::read(memory, at, 8))
    else {
        return Ok(Some(None));
    };
    let count = goals.count as usize;
    let end = used
        .checked_add(count)
        .ok_or("war goal recipient count overflow")?;
    if !recipients.ensure(end)? {
        return Ok(None);
    }
    let vtable =
        engine_sites::at(base, cwar_goal::VTABLE_RVA).ok_or("module address overflow")? as u64;
    for ordinal in 0..goals.count {
        let recipient = goals
            .element(ordinal, 8)
            .and_then(|at| read::<u64>(memory, at))
            .and_then(|goal| usize::try_from(goal).ok())
            .filter(|&goal| goal != 0 && read::<u64>(memory, goal) == Some(vtable))
            .and_then(|goal| goal.checked_add(cwar_goal::RECIPIENT))
            .and_then(|at| read::<u32>(memory, at));
        let Some(recipient) = recipient else {
            return Ok(Some(None));
        };
        recipients[used + ordinal as usize] = recipient;
    }
    Ok(Some(Some(goals.count)))
}

fn read_capitulation(
    memory: &impl Memory,
    base: usize,
    country: engine_native_memory::country_identity::Country,
) -> Result<(CapitulationRow, usize), &'static str> {
    let diplomacy = country
        .pointer
        .checked_add(ccountry::DIPLOMACY_STATUS)
        .and_then(|p| read::<u64>(memory, p))
        .and_then(|p| usize::try_from(p).ok())
        .filter(|&p| p != 0)
        .ok_or("capitulation diplomacy root unreadable or null")?;
    let expected = engine_sites::at(base, VTABLE_RVA).ok_or("module address overflow")?;
    if read::<u64>(memory, diplomacy) != Some(expected as u64) {
        return Err("capitulation diplomacy vtable mismatch");
    }
    let at = |offset| {
        diplomacy
            .checked_add(offset)
            .ok_or("capitulation address overflow")
    };
    let mut backlink = [0; 8];
    let mut capitulated = [0; 1];
    let mut capitulation = [0; 4];
    if memory.copy_scattered(
        [at(COUNTRY)?, at(CAPITULATED)?, at(CAPITULATED_HOUR)?],
        &mut [&mut backlink, &mut capitulated, &mut capitulation],
    ) != 3
    {
        return Err("capitulation field unreadable");
    }
    if u64::from_le_bytes(backlink) != country.pointer as u64 {
        return Err("capitulation diplomacy country backlink mismatch");
    }
    Ok((
        CapitulationRow {
            country: country.id,
            capitulated: capitulated[0],
            capitulated_hour: i32::from_le_bytes(capitulation),
            ..CapitulationRow::default()
        },
        diplomacy,
    ))
}
