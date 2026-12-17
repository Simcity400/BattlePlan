
use engine_native_memory::{Memory, msvc_string::Literal, read, read_slice, walk::Outcome};
use engine_native::{ccharacter::{NameWalk, manager as ccharacter_manager}, cgame_state};
use engine_sites::Rva;

pub const TABLE: usize = 0x60;
pub const BUCKETS: usize = 0x08;
pub const COUNT: usize = 0x10;
pub const MASK: usize = 0x14;
pub const MAXIMUM_PROBE: usize = 0x18;
pub const EMPTY_BUCKETS_RVA: Rva = Rva(0x030f_d240);
pub const STRIDE: usize = 0x30;
pub const DISTANCE: usize = 0x04;
pub const KEY: usize = 0x08;

const EMPTY: u8 = 0;
const END: u8 = 0xff;
const BUCKETS_PER_READ: usize = 16;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub start: usize,
    pub len: usize,
}

pub fn count(memory: &impl Memory, base: usize, game_state: usize) -> NameWalk {
    walk_buffer(memory, base, game_state, engine_native_memory::walk::Buffer::Count, engine_native_memory::walk::Buffer::Count)
}

pub const HEADER: usize = 0x19;

pub trait TokenCarry {
    fn plan(&mut self, manager: usize, header: &[u8; HEADER]) -> Option<(usize, usize)>;
    fn carry(&mut self, rows: &mut [Row], bytes: &mut [u8]);
    fn read(&mut self, rows: &[Row], bytes: &[u8]);
}

pub struct Fresh;
impl TokenCarry for Fresh {
    fn plan(&mut self, _: usize, _: &[u8; HEADER]) -> Option<(usize, usize)> {
        None
    }
    fn carry(&mut self, _: &mut [Row], _: &mut [u8]) {}
    fn read(&mut self, _: &[Row], _: &[u8]) {}
}

pub fn walk_carried(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<Row>,
    bytes: &mut Vec<u8>,
    carry: &mut impl TokenCarry,
) -> NameWalk {
    walk_inner(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(output),
        engine_native_memory::walk::Buffer::Growing(bytes),
        carry,
    )
    .unwrap_or_else(|reason| NameWalk {
        outcome: Outcome::Unavailable { reason },
        bytes_len: 0,
        required_bytes: 0,
    })
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<Row>,
    bytes: &mut Vec<u8>,
) -> NameWalk {
    walk_buffer(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(output),
        engine_native_memory::walk::Buffer::Growing(bytes),
    )
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: engine_native_memory::walk::Buffer<'_, Row>,
    bytes: engine_native_memory::walk::Buffer<'_, u8>,
) -> NameWalk {
    walk_inner(memory, base, game_state, output, bytes, &mut Fresh).unwrap_or_else(|reason| {
        NameWalk {
            outcome: Outcome::Unavailable { reason },
            bytes_len: 0,
            required_bytes: 0,
        }
    })
}

fn walk_inner(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: engine_native_memory::walk::Buffer<'_, Row>,
    mut bytes: engine_native_memory::walk::Buffer<'_, u8>,
    carry: &mut impl TokenCarry,
) -> Result<NameWalk, &'static str> {
    let manager = game_state
        .checked_add(cgame_state::CHARACTER_MANAGER)
        .and_then(|address| read::<u64>(memory, address))
        .and_then(|pointer| usize::try_from(pointer).ok())
        .filter(|&pointer| pointer != 0)
        .ok_or("character manager unreadable or null")?;
    let vtable =
        engine_sites::at(base, ccharacter_manager::VTABLE_RVA).ok_or("module address overflow")?;
    if read::<u64>(memory, manager) != Some(vtable as u64) {
        return Err("character manager vtable mismatch");
    }
    let table = manager
        .checked_add(TABLE)
        .ok_or("advisor token table address overflow")?;
    let header = read::<[u8; HEADER]>(memory, table).ok_or("advisor token table unreadable")?;
    let word = |offset: usize| u32::from_le_bytes(header[offset..offset + 4].try_into().unwrap());
    let buckets = usize::try_from(u64::from_le_bytes(
        header[BUCKETS..BUCKETS + 8].try_into().unwrap(),
    ))
    .map_err(|_| "advisor token buckets overflow")?;
    let count = word(COUNT);
    let mask = word(MASK);
    let span = (mask as usize)
        .checked_add(usize::from(header[MAXIMUM_PROBE]))
        .and_then(|span| span.checked_add(1))
        .ok_or("advisor token table span overflow")?;
    if buckets == 0 {
        return Err("advisor token table has null buckets");
    }
    if count > mask.saturating_add(1) {
        return Err("advisor token count exceeds its buckets");
    }
    let empty = engine_sites::at(base, EMPTY_BUCKETS_RVA).ok_or("module address overflow")?;
    if buckets == empty {
        return if count == 0 {
            Ok(NameWalk {
                outcome: Outcome::Rows { len: 0 },
                bytes_len: 0,
                required_bytes: 0,
            })
        } else {
            Err("advisor token table counts keys in the empty buckets")
        };
    }
    if let Some((rows, needed)) = carry.plan(manager, &header)
        && rows == count as usize
        && output.ensure(rows)?
        && bytes.ensure(needed)?
    {
        carry.carry(&mut output[..rows], &mut bytes[..needed]);
        return Ok(NameWalk {
            outcome: Outcome::Rows { len: rows },
            bytes_len: needed,
            required_bytes: needed,
        });
    }
    let mut len = 0;
    let mut bytes_len = 0_usize;
    let mut required_bytes = 0_usize;
    let mut unread_rows = 0_u32;
    let mut live = 0_u32;
    let mut batch = [0_u8; BUCKETS_PER_READ * STRIDE];
    let mut first = 0;
    while first < span {
        let n = (span - first).min(BUCKETS_PER_READ);
        let address = first
            .checked_mul(STRIDE)
            .and_then(|offset| buckets.checked_add(offset))
            .ok_or("advisor token bucket address overflow")?;
        if !read_slice(memory, address, &mut batch[..n * STRIDE]) {
            return Err("advisor token buckets unreadable");
        }
        for (index, bucket) in batch[..n * STRIDE].chunks_exact(STRIDE).enumerate() {
            match bucket[DISTANCE] {
                EMPTY => continue,
                END => return Err("advisor token end bucket inside the table"),
                _ => {}
            }
            live = live
                .checked_add(1)
                .filter(|&live| live <= count)
                .ok_or("advisor token buckets exceed the count")?;
            let key = address + index * STRIDE + KEY;
            let literal = Literal::from_header(key, bucket[KEY..KEY + 32].try_into().unwrap())?;
            Literal::validate(memory, [&literal])?;
            let end = bytes_len
                .checked_add(literal.len)
                .ok_or("advisor token byte count overflow")?;
            output.ensure(count as usize)?;
            bytes.ensure(end)?;
            if unread_rows != 0 || len == output.len() || end > bytes.len() {
                unread_rows += 1;
                required_bytes = required_bytes
                    .checked_add(literal.len)
                    .ok_or("advisor token byte count overflow")?;
                continue;
            }
            Literal::copy_all(memory, [&literal], &mut bytes[bytes_len..end])?;
            output[len] = Row {
                start: bytes_len,
                len: literal.len,
            };
            len += 1;
            bytes_len = end;
        }
        first += n;
    }
    if live != count {
        return Err("advisor token buckets differ from the count");
    }
    if unread_rows == 0 {
        carry.read(&output[..len], &bytes[..bytes_len]);
    }
    Ok(NameWalk {
        outcome: if unread_rows == 0 {
            Outcome::Rows { len }
        } else {
            Outcome::Truncated { len, unread_rows }
        },
        bytes_len,
        required_bytes: required_bytes
            .checked_add(bytes_len)
            .ok_or("advisor token byte count overflow")?,
    })
}
