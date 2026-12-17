
use engine_sites::Rva;
use engine_native_memory::{Memory, read, walk::Outcome};
use engine_native::ccountry;
use crate::{operation_token_map::Header, operation_token_target_entry as entry};

pub const VTABLE_RVA: Rva = Rva(0x02a3_9558);
pub const COUNTRY: usize = 0x08;
pub const TARGETS: usize = 0x28;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub owner: u32,
    pub target: u32,
    pub tokens_start: usize,
    pub tokens_len: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Walk {
    pub outcome: Outcome,
    pub tokens_len: usize,
    pub required_tokens: usize,
}

pub fn count(memory: &impl Memory, base: usize, game_state: usize) -> Walk {
    walk_buffer(memory, base, game_state, engine_native_memory::walk::Buffer::Count, engine_native_memory::walk::Buffer::Count)
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<Row>,
    tokens: &mut Vec<u32>,
) -> Walk {
    walk_buffer(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(output),
        engine_native_memory::walk::Buffer::Growing(tokens),
    )
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: engine_native_memory::walk::Buffer<'_, Row>,
    mut tokens: engine_native_memory::walk::Buffer<'_, u32>,
) -> Walk {
    let result = (|| {
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        let expected = engine_sites::at(base, VTABLE_RVA)
            .ok_or("operation token vtable address overflow")?;
        let empty_storage = engine_sites::at(base, crate::operation_token_map::EMPTY_TARGET_STORAGE_RVA)
            .ok_or("operation token empty storage address overflow")?;
        let mut found_country = false;
        let mut len = 0_usize;
        let mut tokens_len = 0;
        let mut required_tokens = 0_usize;
        let mut unread_rows = 0_u32;
        for slot in 1..countries.count() {
            let Some(country) = countries.at(slot)? else {
                continue;
            };
            found_country = true;
            let manager = country
                .pointer
                .checked_add(ccountry::OPERATION_TOKEN_MANAGER)
                .and_then(|p| read::<u64>(memory, p))
                .and_then(|p| usize::try_from(p).ok())
                .filter(|&p| p != 0)
                .ok_or("country operation token manager unreadable or null")?;
            let identity = read::<[u8; 16]>(memory, manager)
                .ok_or("operation token manager identity unreadable")?;
            if u64::from_le_bytes(identity[..8].try_into().unwrap()) != expected as u64 {
                return Err("operation token manager vtable mismatch");
            }
            if u64::from_le_bytes(identity[COUNTRY..].try_into().unwrap()) != country.pointer as u64
            {
                return Err("operation token manager owner mismatch");
            }
            let map = Header::read(
                memory,
                manager
                    .checked_add(TARGETS)
                    .ok_or("operation token map address overflow")?,
                entry::STRIDE,
                empty_storage,
            )?;
            output.ensure(
                len.checked_add(map.count as usize)
                    .ok_or("operation token row demand overflow")?,
            )?;
            let mut observed = 0_u32;
            for index in 0..map.slots {
                let Some(entry) = entry::read_entry(memory, map.data + index * entry::STRIDE)?
                else {
                    continue;
                };
                let home = (entry.hash & map.mask) as usize;
                if entry.distance > map.overflow || home + usize::from(entry.distance) - 1 != index
                {
                    return Err("operation token map probe distance invalid");
                }
                observed = observed
                    .checked_add(1)
                    .ok_or("operation token map live count overflow")?;
                if observed > map.count {
                    return Err("operation token map census differs from count");
                }
                if entry.target != 0 {
                    countries.resolve(entry.target)?;
                }
                let count = entry.tokens.count as usize;
                required_tokens = required_tokens
                    .checked_add(count)
                    .ok_or("operation token arena requirement overflow")?;
                tokens.ensure(required_tokens)?;
                if len == output.len() || count > tokens.len() - tokens_len {
                    unread_rows = unread_rows
                        .checked_add(1)
                        .ok_or("operation token omitted count overflow")?;
                    continue;
                }
                entry::copy_tokens(
                    memory,
                    entry.tokens,
                    &mut tokens[tokens_len..tokens_len + count],
                )?;
                output[len] = Row {
                    owner: country.id,
                    target: entry.target,
                    tokens_start: tokens_len,
                    tokens_len: count,
                };
                len += 1;
                tokens_len += count;
            }
            if observed != map.count {
                return Err("operation token map census differs from count");
            }
        }
        if !found_country {
            return Err("country table has no readable countries");
        }
        output[..len].sort_unstable_by_key(|row| (row.owner, row.target));
        if output[..len]
            .windows(2)
            .any(|pair| (pair[0].owner, pair[0].target) == (pair[1].owner, pair[1].target))
        {
            return Err("duplicate operation token target identity");
        }
        Ok(Walk {
            outcome: if unread_rows == 0 {
                Outcome::Rows { len }
            } else {
                Outcome::Truncated { len, unread_rows }
            },
            tokens_len,
            required_tokens,
        })
    })();
    result.unwrap_or_else(|reason| Walk {
        outcome: Outcome::Unavailable { reason },
        tokens_len: 0,
        required_tokens: 0,
    })
}
