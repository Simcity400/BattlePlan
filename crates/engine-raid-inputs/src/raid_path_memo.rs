
use engine_native_memory::{Memory, memory::read_slice, read, walk::Outcome};
use engine_native::cgame_state;
use engine_native_air::craid_system;

pub const LAND_MEMO: usize = 0x258;
pub const NAVAL_MEMO: usize = 0x230;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dispatcher {
    Land,
    Naval,
}
impl Dispatcher {
    fn offset(self) -> usize {
        match self {
            Self::Land => LAND_MEMO,
            Self::Naval => NAVAL_MEMO,
        }
    }
}
const BUCKETS: usize = 0x08;
const COUNT: usize = 0x10;
const MASK: usize = 0x14;
const MAX_PROBE: usize = 0x18;
const LOCK: usize = 0x20;
const HEADER: usize = LOCK + 4 - BUCKETS;
const BUCKET: usize = 0x20;
const PROBE: usize = 0x04;
const SOURCE: usize = 0x08;
const TARGET: usize = 0x0c;
const DISTANCE: usize = 0x10;
const OK: usize = 0x18;
const END: u8 = 0xff;
const BATCH: usize = 256;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub source: u32,
    pub target: u32,
    pub distance: i64,
    pub ok: u8,
}

pub fn required_rows(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    dispatcher: Dispatcher,
) -> Option<usize> {
    let memo = memo_address(memory, base, game_state, dispatcher).ok()?;
    table_slots(&read_header(memory, memo).ok()?).ok()
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    dispatcher: Dispatcher,
    rows: &mut Vec<Row>,
    torn: &mut u32,
) -> Outcome {
    walk_buffer(
        memory,
        base,
        game_state,
        dispatcher,
        engine_native_memory::walk::Buffer::Growing(rows),
        torn,
    )
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    dispatcher: Dispatcher,
    rows: engine_native_memory::walk::Buffer<'_, Row>,
    torn: &mut u32,
) -> Outcome {
    match walk_rows(memory, base, game_state, dispatcher, rows, torn) {
        Ok(outcome) => outcome,
        Err(reason) => Outcome::Unavailable { reason },
    }
}

fn walk_rows(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    dispatcher: Dispatcher,
    rows: engine_native_memory::walk::Buffer<'_, Row>,
    torn: &mut u32,
) -> Result<Outcome, &'static str> {
    let memo = memo_address(memory, base, game_state, dispatcher)?;
    let before = read_header(memory, memo)?;
    let copied = copy_table(memory, &before, rows);
    let after = read_header(memory, memo)?;
    let locked = |header: &[u8; HEADER]| header[LOCK - BUCKETS..] != [0; 4];
    if before != after || locked(&before) || locked(&after) {
        *torn += 1;
        return Err("raid path memo was written during the read");
    }
    copied
}

fn memo_address(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    dispatcher: Dispatcher,
) -> Result<usize, &'static str> {
    let system = game_state
        .checked_add(cgame_state::RAID_SYSTEM)
        .and_then(|at| read::<u64>(memory, at))
        .and_then(|pointer| usize::try_from(pointer).ok())
        .filter(|&pointer| pointer != 0)
        .ok_or("raid system unreadable or null")?;
    let vtable =
        engine_sites::at(base, craid_system::VTABLE_RVA).ok_or("module address overflow")? as u64;
    if read::<u64>(memory, system) != Some(vtable) {
        return Err("raid system vtable mismatch");
    }
    system
        .checked_add(dispatcher.offset())
        .ok_or("raid path memo address overflow")
}

fn read_header(memory: &impl Memory, memo: usize) -> Result<[u8; HEADER], &'static str> {
    let mut bytes = [0_u8; HEADER];
    memo.checked_add(BUCKETS)
        .is_some_and(|at| read_slice(memory, at, &mut bytes))
        .then_some(bytes)
        .ok_or("raid path memo header unreadable")
}

fn table_slots(header: &[u8; HEADER]) -> Result<usize, &'static str> {
    let mask = u32::from_le_bytes(header[MASK - BUCKETS..][..4].try_into().unwrap());
    let slots = mask
        .checked_add(1)
        .filter(|slots| slots.is_power_of_two())
        .ok_or("raid path memo mask is not a power of two less one")?;
    (slots as usize)
        .checked_add(usize::from(header[MAX_PROBE - BUCKETS]))
        .ok_or("raid path memo slot count overflow")
}

fn copy_table(
    memory: &impl Memory,
    header: &[u8; HEADER],
    mut rows: engine_native_memory::walk::Buffer<'_, Row>,
) -> Result<Outcome, &'static str> {
    let field = |at: usize| &header[at - BUCKETS..];
    let buckets = usize::try_from(u64::from_le_bytes(field(BUCKETS)[..8].try_into().unwrap()))
        .ok()
        .filter(|&pointer| pointer != 0)
        .ok_or("raid path memo buckets unreadable or null")?;
    let count = u32::from_le_bytes(field(COUNT)[..4].try_into().unwrap());
    let max_probe = field(MAX_PROBE)[0];
    rows.ensure(count as usize)?;
    let slots = table_slots(header)?;
    let mut chunk = [0_u8; BATCH * BUCKET];
    let (mut len, mut occupied, mut unread) = (0, 0_u32, 0_u32);
    let mut first = 0;
    while first <= slots {
        let batch = (slots + 1 - first).min(BATCH);
        let address = buckets
            .checked_add(first * BUCKET)
            .ok_or("raid path memo address overflow")?;
        let bytes = &mut chunk[..batch * BUCKET];
        if !read_slice(memory, address, bytes) {
            return Err("raid path memo buckets unreadable");
        }
        for (index, bucket) in bytes.chunks_exact(BUCKET).enumerate() {
            let probe = bucket[PROBE];
            if first + index == slots {
                if probe != END {
                    return Err("raid path memo end sentinel missing");
                }
                continue;
            }
            if probe == 0 {
                continue;
            }
            if probe == END || probe > max_probe {
                return Err("raid path memo probe length invalid");
            }
            occupied += 1;
            if bucket[OK] > 1 {
                return Err("raid path memo ok byte invalid");
            }
            if len == rows.len() {
                unread += 1;
                continue;
            }
            let word = |at: usize| u32::from_le_bytes(bucket[at..at + 4].try_into().unwrap());
            rows[len] = Row {
                source: word(SOURCE),
                target: word(TARGET),
                distance: i64::from_le_bytes(bucket[DISTANCE..DISTANCE + 8].try_into().unwrap()),
                ok: bucket[OK],
            };
            len += 1;
        }
        first += batch;
    }
    if occupied != count {
        return Err("raid path memo count disagrees with its buckets");
    }
    rows[..len].sort_unstable_by_key(|row| (row.source, row.target));
    if rows[..len]
        .windows(2)
        .any(|pair| (pair[0].source, pair[0].target) == (pair[1].source, pair[1].target))
    {
        return Err("raid path memo holds a duplicate key");
    }
    Ok(if unread == 0 {
        Outcome::Rows { len }
    } else {
        Outcome::Truncated {
            len,
            unread_rows: unread,
        }
    })
}
