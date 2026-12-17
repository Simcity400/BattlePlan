
use engine_native_memory::{Memory, cpdx_array::Array, read, walk::Outcome};
use engine_native_air::{ccountry_raid_status::TypeTokens, craid_system, raid_database};
use engine_native::cgame_state;
use engine_sites::Rva;

pub const CACHE: usize = 0xf0;
pub const VTABLE_RVA: Rva = Rva(0x02a5_d9f8);
pub const COUNTRY: usize = 0x08;
pub const ALLOWED_TYPES: usize = 0x10;
pub const INDEX_STRIDE: usize = 2;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub country: u32,
    pub allowed_start: usize,
    pub allowed_len: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Walk {
    pub outcome: Outcome,
    pub tokens_len: usize,
    pub required_tokens: usize,
}

pub fn required_tokens(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
) -> Result<usize, &'static str> {
    let walk = walk_buffer(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Count,
        engine_native_memory::walk::Buffer::Count,
        &mut TypeTokens::empty(),
    );
    match walk.outcome {
        Outcome::Unavailable { reason } => Err(reason),
        _ => Ok(walk.required_tokens),
    }
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    rows: &mut Vec<Row>,
    tokens: &mut Vec<u32>,
    known: &mut TypeTokens,
) -> Walk {
    walk_buffer(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(rows),
        engine_native_memory::walk::Buffer::Growing(tokens),
        known,
    )
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut rows: engine_native_memory::walk::Buffer<'_, Row>,
    mut tokens: engine_native_memory::walk::Buffer<'_, u32>,
    known: &mut TypeTokens,
) -> Walk {
    let mut walk = Walk {
        outcome: Outcome::Rows { len: 0 },
        tokens_len: 0,
        required_tokens: 0,
    };
    let result = (|| {
        let root = game_state
            .checked_add(cgame_state::RAID_SYSTEM)
            .and_then(|p| read::<u64>(memory, p))
            .and_then(|p| usize::try_from(p).ok())
            .filter(|&p| p != 0)
            .ok_or("raid system unreadable or null")?;
        let vtable = |rva: Rva| engine_sites::at(base, rva).ok_or("module address overflow");
        if read::<u64>(memory, root) != Some(vtable(craid_system::VTABLE_RVA)? as u64) {
            return Err("raid system vtable mismatch");
        }
        let cache = root
            .checked_add(CACHE)
            .ok_or("player raid cache address overflow")?;
        let header = read::<[u8; ALLOWED_TYPES + 16]>(memory, cache)
            .ok_or("player raid cache unreadable")?;
        if u64::from_le_bytes(header[..8].try_into().unwrap()) != vtable(VTABLE_RVA)? as u64 {
            return Err("player raid cache vtable mismatch");
        }
        let country = u32::from_le_bytes(header[COUNTRY..COUNTRY + 4].try_into().unwrap());
        let allowed = Array::from_header(header[ALLOWED_TYPES..].try_into().unwrap(), INDEX_STRIDE)
            .ok_or("player raid cache allowed list invalid")?;
        let count = allowed.count as usize;
        walk.required_tokens = count;
        rows.ensure(1)?;
        tokens.ensure(count)?;
        let growing = rows.is_growing();
        let (Some(row), Some(output)) = (rows.first_mut(), tokens.get_mut(..count)) else {
            return Ok(Outcome::Truncated {
                len: 0,
                unread_rows: 1,
            });
        };
        let database = engine_sites::at(base, raid_database::SINGLETON_RVA)
            .and_then(|at| read::<u64>(memory, at))
            .and_then(|p| usize::try_from(p).ok())
            .filter(|&p| p != 0)
            .ok_or("raid database unreadable or null")?;
        let definitions = database
            .checked_add(raid_database::DEFINITIONS)
            .and_then(|at| read::<u64>(memory, at))
            .and_then(|p| usize::try_from(p).ok())
            .ok_or("raid database definitions unreadable")?;
        let defined = database
            .checked_add(raid_database::DEFINITIONS_COUNT)
            .and_then(|at| read::<i32>(memory, at))
            .and_then(|count| usize::try_from(count).ok())
            .ok_or("raid database count unreadable")?;
        known.begin_with_count(defined);
        if growing {
            known.prepare_worker()?;
        }
        const BATCH: usize = 256;
        let mut bytes = [0_u8; BATCH * INDEX_STRIDE];
        for (chunk, slot) in output.chunks_mut(BATCH).enumerate() {
            let bytes = &mut bytes[..slot.len() * INDEX_STRIDE];
            let copied = allowed
                .element((chunk * BATCH) as u32, INDEX_STRIDE)
                .is_some_and(|at| engine_native_memory::memory::read_slice(memory, at, bytes));
            if !copied {
                return Err("player raid cache allowed list unreadable");
            }
            for (token, index) in slot.iter_mut().zip(bytes.chunks_exact(INDEX_STRIDE)) {
                let index = usize::from(u16::from_le_bytes(index.try_into().unwrap()));
                if index >= defined {
                    return Err("player raid cache index outside the raid database");
                }
                let definition = index
                    .checked_mul(8)
                    .and_then(|offset| definitions.checked_add(offset))
                    .and_then(|at| read::<u64>(memory, at))
                    .and_then(|p| usize::try_from(p).ok())
                    .filter(|&p| p != 0)
                    .ok_or("raid database definition unreadable or null")?;
                *token = known.token(memory, base, definition)?;
            }
        }
        *row = Row {
            country,
            allowed_start: 0,
            allowed_len: count,
        };
        walk.tokens_len = count;
        Ok(Outcome::Rows { len: 1 })
    })();
    walk.outcome = result.unwrap_or_else(|reason| {
        walk.tokens_len = 0;
        Outcome::Unavailable { reason }
    });
    walk
}
