use engine_native_parts::cair_wing_layout::GROUP_HANDLE;
use engine_native_parts::cair_wing_layout::{
    POOL,
    SECONDARY,
    SECONDARY_VTABLE_RVA,
    VTABLE_RVA,
};

use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    memory::{
        PosternLayout,
        RecordField,
        RecordLayout,
        RecordSources,
        packed_fields,
        packed_stride,
        postern_fields,
    },
    msvc_string,
    read,
    walk::{Buffer, Outcome},
};
use crate::{air_mission, cstrategic_air, cstrategic_air_manager};
use engine_native_parts::{cair_wing_pool, creference_registry, cstrategic_region};
use engine_native::{ccountry, cgame_state, corders_group};
use engine_sites::{Rva, after_strength};

pub mod fuel_inputs;
pub mod replacement;
pub mod transport_operands;

pub const ID: usize = 0x1c;
pub const PLANE_COUNT: usize = 0x7c;
pub const ACQUIRED_MANPOWER: usize = 0x80;
pub const AIR_ACCIDENTS: usize = 0x84;
pub const MISSION: usize = 0x90;
pub const EQUIPMENT_BANK: usize = 0x1f8;
pub const EQUIPMENT_POOL: usize = 0x1d8;
#[cfg(any(test, feature = "layout-fixtures"))]
pub const EQUIPMENT_BANK_CAPACITY: usize = 0x200;
pub const EQUIPMENT_BANK_COUNT: usize = 0x204;
pub const EXPERIENCE: usize = 0x218;
pub const MODIFIERS: usize = 0x238;
pub const NIGHT_OPERATIONS_STAT: usize = 0x4c;
pub const BASE_OVERRIDE: usize = 0x48;
pub const RELOCATION_PROGRESS: usize = 0x50;
pub const RELOCATION_DISTANCE: usize = 0x58;
pub const ELIGIBILITY_COUNTER: usize = 0x60;
pub const ELIGIBILITY_LIMIT: usize = 0x64;
pub const ELIGIBILITY_VETO: usize = 0x79;
pub const ACE_REFERENCE: usize = 0x2e8;
pub const BASE_RANGE: usize = 0x500;
pub const MAXIMUM_SPEED: usize = 0x580;
pub const BASE_FUEL: usize = 0x5b8;
pub const COUNTRY_OVERRIDE: usize = 0x9c4;
pub const EXILE_COUNTRY: usize = 0x9c8;
pub const ATTACHED_ORDERS_GROUP: usize = 0x9b8;
pub const NAME: usize = 0x998;
pub const TACTICAL_MISSION: u32 = 1 << 1;

pub const DEFAULT_STATS: usize = 0x390;
pub const MISSION_STATS: usize = 0x968;
pub const MISSION_STAT_INDEXES: usize = 0x18;
pub const MISSION_STAT_STRIDE: usize = 0x270;

pub fn mission_stat_stride() -> usize {
    engine_sites::stat_count() * size_of::<i64>()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScoreLeaf {
    pub id: u64,
    pub planes: Result<i32, &'static str>,
    pub score_stat: Option<(i8, [u8; 16], i64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameScoreWalk {
    pub shared: SharedWalk,
    pub score: Outcome,
    pub ended: bool,
    pub row_fallbacks: u32,
}

pub const EVERY_OWNER: std::ops::Range<u32> = 0..u32::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissionStatError {
    MultipleMissionBits,
    IndexUnreadable,
    AddressOverflow,
    HeaderInvalid,
    IndexNegative,
    IndexOutsideArray,
}

impl MissionStatError {
    pub const fn reason(self) -> &'static str {
        match self {
            Self::MultipleMissionBits => "air wing mission stat requires one mission bit",
            Self::IndexUnreadable => "air wing mission stat index unreadable",
            Self::AddressOverflow => "air wing mission stat address overflow",
            Self::HeaderInvalid => "air wing mission stat header invalid",
            Self::IndexNegative => "air wing mission stat index negative",
            Self::IndexOutsideArray => "air wing mission stat index outside array",
        }
    }
}

pub fn mission_stat_index(
    memory: &impl Memory,
    wing: usize,
    mission: u32,
) -> Result<i8, MissionStatError> {
    if mission == 0 {
        return Ok(-1);
    }
    if !mission.is_power_of_two() {
        return Err(MissionStatError::MultipleMissionBits);
    }
    wing.checked_add(after_strength(MISSION_STATS) + MISSION_STAT_INDEXES)
        .and_then(|at| at.checked_add(mission.trailing_zeros() as usize))
        .and_then(|at| read(memory, at))
        .ok_or(MissionStatError::IndexUnreadable)
}

pub fn mission_stat_record(
    memory: &impl Memory,
    wing: usize,
    index: i8,
) -> Result<usize, MissionStatError> {
    if index == -1 {
        return wing
            .checked_add(DEFAULT_STATS)
            .ok_or(MissionStatError::AddressOverflow);
    }
    let roster = wing
        .checked_add(after_strength(MISSION_STATS))
        .and_then(|at| Array::read(memory, at, mission_stat_stride()))
        .ok_or(MissionStatError::HeaderInvalid)?;
    let index = u32::try_from(index).map_err(|_| MissionStatError::IndexNegative)?;
    roster
        .element(index, mission_stat_stride())
        .ok_or(MissionStatError::IndexOutsideArray)
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub id: u64,
    pub owner: u32,
    pub owner_pointer: usize,
    pub owner_slot: u32,
    pub pool_ordinal: u32,
    pub country_override: i32,
    pub air_base: u64,
    pub base_override: u64,
    pub planes: i32,
    pub acquired_manpower: Option<i32>,
    pub exile_country: Option<i32>,
    pub mission_mask: u32,
    pub mission_region: Option<u32>,
    pub region_pointer: usize,
    pub base_range_raw: i64,
    pub ace: u64,
    pub mission_active: u8,
    pub eligibility_veto: u8,
    pub eligibility_counter: i32,
    pub eligibility_limit: i32,
    pub attached_orders_group: Option<u64>,
    pub attached_group_pointer: u64,
    pub name: Option<(usize, usize)>,
    pub pool_subunit: Option<u32>,
    pub raid_reference: Option<transport_operands::RaidReference>,
    pub strategic_bombing_raw: Option<i64>,
    pub replacement_setting: Option<u8>,
    pub map_flags: Option<u32>,
    pub fuel_inputs: Option<fuel_inputs::Inputs>,
}

pub struct NameArena<'a> {
    pub bytes: &'a mut Vec<u8>,
    pub used: usize,
    pub required: usize,
    pub failures: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameFailure {
    Native(crate::raid_tooltip_operands::NameReadError),
    Capacity,
    Allocation,
    Overflow,
}

impl NameFailure {
    pub const REASONS: [&'static str; 8] = [
        "air wing name native string header invalid",
        "air wing name native string data pointer null",
        "air wing name native string terminator invalid",
        "air wing name native string address or length overflow",
        "air wing name native string header or bytes unreadable",
        "air wing name arena capacity refused",
        "air wing name arena allocation failed",
        "air wing name arena demand or address overflow",
    ];
    pub const fn index(self) -> usize {
        use crate::raid_tooltip_operands::NameReadError;
        match self {
            Self::Native(NameReadError::Header) => 0,
            Self::Native(NameReadError::NullPointer) => 1,
            Self::Native(NameReadError::Terminator) => 2,
            Self::Native(NameReadError::Overflow) => 3,
            Self::Native(NameReadError::Unreadable) => 4,
            Self::Capacity => 5,
            Self::Allocation => 6,
            Self::Overflow => 7,
        }
    }
}

impl NameArena<'_> {
    pub fn capture(
        &mut self,
        memory: &impl Memory,
        pointer: usize,
        header: Option<[u8; msvc_string::STRIDE]>,
    ) -> Option<(usize, usize)> {
        match capture_name(
            memory,
            pointer,
            header,
            Buffer::Growing(&mut *self.bytes),
            &mut self.used,
            &mut self.required,
        ) {
            Ok(span) => Some(span),
            Err(_) => {
                self.failures = self.failures.saturating_add(1);
                None
            }
        }
    }
}

pub struct PendingHeapName {
    pub row_index: usize,
    pub source: usize,
    pub start: usize,
    pub len: usize,
}

pub fn queue_name_growing(
    memory: &impl Memory,
    pointer: usize,
    header: Option<[u8; msvc_string::STRIDE]>,
    row_index: usize,
    bytes: &mut Vec<u8>,
    used: &mut usize,
    required: &mut usize,
    pending: &mut Vec<PendingHeapName>,
) -> Result<(usize, usize), NameFailure> {
    use crate::raid_tooltip_operands::{NameReadError, StoredString};
    let at = pointer.checked_add(after_strength(NAME)).ok_or(NameFailure::Overflow)?;
    let name = match header {
        Some(header) => StoredString::from_whole_header(memory, at, header),
        None => StoredString::read_whole(memory, at),
    }
    .map_err(NameFailure::Native)?;
    *required = required
        .checked_add(name.len)
        .ok_or(NameFailure::Overflow)?;
    let start = *used;
    let end = start.checked_add(name.len).ok_or(NameFailure::Overflow)?;
    let mut buf = Buffer::Growing(bytes);
    buf.ensure(end).map_err(|_| NameFailure::Allocation)?;
    if let Some(inline) = name.inline_bytes() {
        if inline[name.len] != 0 {
            return Err(NameFailure::Native(NameReadError::Terminator));
        }
        let output = buf.get_mut(start..end).ok_or(NameFailure::Capacity)?;
        output.copy_from_slice(&inline[..name.len]);
        *used = end;
        return Ok((start, name.len));
    }
    if engine_allocation::advisory(|| engine_allocation::reserve(pending, 1)).is_ok() {
        *used = end;
        pending.push(PendingHeapName {
            row_index,
            source: name.source(),
            start,
            len: name.len,
        });
        return Ok((start, name.len));
    }
    let output = buf.get_mut(start..end).ok_or(NameFailure::Capacity)?;
    name.copy(memory, output).map_err(NameFailure::Native)?;
    *used = end;
    Ok((start, name.len))
}

pub fn resolve_pending_names(
    memory: &impl Memory,
    pending: &[PendingHeapName],
    names: &mut [u8],
    rows: &mut [Row],
    name_failures: &mut usize,
    name_failure_reasons: &mut [usize],
) {
    use crate::raid_tooltip_operands::NameReadError;
    const CHUNK: usize = 32;
    const MAX_INLINE: usize = 127;
    let mut scratch = [[0_u8; MAX_INLINE + 1]; CHUNK];
    for chunk in pending.chunks(CHUNK) {
        let count = chunk.len();
        let names_len = names.len();
        let all_small = chunk
            .iter()
            .all(|item| item.len <= MAX_INLINE && item.start.saturating_add(item.len) <= names_len);
        if all_small && count > 0 {
            let anchor = chunk[0].source;
            let mut addrs = [anchor; CHUNK];
            let mut scratch_iter = scratch.iter_mut();
            let mut slices: [&mut [u8]; CHUNK] = std::array::from_fn(|i| {
                let buf = scratch_iter.next().unwrap();
                if i < count {
                    addrs[i] = chunk[i].source;
                    &mut buf[..chunk[i].len + 1]
                } else {
                    &mut buf[..0]
                }
            });
            let copied = memory.copy_scattered_prefetched(addrs, &mut slices);
            if copied == CHUNK {
                for (i, item) in chunk.iter().enumerate() {
                    if scratch[i][item.len] != 0 {
                        if let Some(row) = rows.get_mut(item.row_index) {
                            row.name = None;
                        }
                        let failure = NameFailure::Native(NameReadError::Terminator);
                        *name_failures = name_failures.saturating_add(1);
                        name_failure_reasons[failure.index()] += 1;
                    } else {
                        names[item.start..item.start + item.len]
                            .copy_from_slice(&scratch[i][..item.len]);
                    }
                }
                continue;
            }
        }
        for item in chunk {
            let mut terminator = [0_u8; 1];
            let dest = &mut names[item.start..item.start + item.len];
            let copied = memory.copy_scattered(
                [item.source, item.source + item.len],
                &mut [&mut *dest, &mut terminator],
            );
            let err = match copied {
                2 if terminator[0] == 0 => None,
                2 => Some(NameFailure::Native(NameReadError::Terminator)),
                0 => match engine_native_memory::read::<u8>(memory, item.source + item.len) {
                    Some(0) | None => Some(NameFailure::Native(NameReadError::Unreadable)),
                    Some(_) => Some(NameFailure::Native(NameReadError::Terminator)),
                },
                _ => Some(NameFailure::Native(NameReadError::Unreadable)),
            };
            if let Some(failure) = err {
                if let Some(row) = rows.get_mut(item.row_index) {
                    row.name = None;
                }
                *name_failures = name_failures.saturating_add(1);
                name_failure_reasons[failure.index()] += 1;
            }
        }
    }
}

pub fn capture_name_growing(
    memory: &impl Memory,
    pointer: usize,
    header: Option<[u8; msvc_string::STRIDE]>,
    bytes: &mut Vec<u8>,
    used: &mut usize,
    required: &mut usize,
) -> Result<(usize, usize), NameFailure> {
    capture_name(
        memory,
        pointer,
        header,
        Buffer::Growing(bytes),
        used,
        required,
    )
}

fn capture_name(
    memory: &impl Memory,
    pointer: usize,
    header: Option<[u8; msvc_string::STRIDE]>,
    mut bytes: Buffer<'_, u8>,
    used: &mut usize,
    required: &mut usize,
) -> Result<(usize, usize), NameFailure> {
    use crate::raid_tooltip_operands::StoredString;
    let at = pointer.checked_add(after_strength(NAME)).ok_or(NameFailure::Overflow)?;
    let name = match header {
        Some(header) => StoredString::from_whole_header(memory, at, header),
        None => StoredString::read_whole(memory, at),
    }
    .map_err(NameFailure::Native)?;
    *required = required
        .checked_add(name.len)
        .ok_or(NameFailure::Overflow)?;
    let start = *used;
    let end = start.checked_add(name.len).ok_or(NameFailure::Overflow)?;
    bytes.ensure(end).map_err(|_| NameFailure::Allocation)?;
    let output = bytes.get_mut(start..end).ok_or(NameFailure::Capacity)?;
    name.copy(memory, output).map_err(NameFailure::Native)?;
    *used = end;
    Ok((start, name.len))
}

pub fn name_demand(memory: &impl Memory, base: usize, state: usize) -> Result<usize, &'static str> {
    let mut required = Ok(0usize);
    let walked = walk_shared(
        memory,
        base,
        state,
        Buffer::Count,
        Buffer::Count,
        |pointer, _, _, admitted| {
            if let Ok(bytes) = required {
                required = (|| {
                    use crate::raid_tooltip_operands::{NameReadError, StoredString};
                    let at = pointer
                        .checked_add(after_strength(NAME))
                        .ok_or("air wing name address overflow")?;
                    let name = match admitted.name_header {
                        Some(header) => StoredString::from_whole_header(memory, at, header),
                        None => StoredString::read(memory, at),
                    }
                    .map_err(NameReadError::reason)?;
                    bytes
                        .checked_add(name.len)
                        .ok_or("air wing name arena demand overflow")
                })();
            }
        },
    );
    match walked.naval {
        Outcome::Rows { .. } => required,
        Outcome::Unavailable { reason } => Err(reason),
        Outcome::Truncated { .. } => Err("air wing name demand census truncated"),
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Source {
    pub pointer: usize,
    pub pool: usize,
    pub row: Row,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SharedWalk {
    pub map: Outcome,
    pub sources: Outcome,
    pub naval: Outcome,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Admitted {
    pub map: bool,
    pub sources: bool,
    pub naval: bool,
    pub name_header: Option<[u8; msvc_string::STRIDE]>,
    pub crew: Option<[i32; 2]>,
    pub fuel: Option<fuel_inputs::Gathered>,
    pub cumulative: Option<(i32, i64)>,
    pub group_handle: Option<u64>,
    pub replacement_setting: Option<u8>,
    pub pool_definition: Option<usize>,
    pub raid_reference_raw: Option<u64>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CumulativeRow {
    pub id: u64,
    pub accidents: i32,
    pub experience: i64,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct EquipmentRow {
    pub wing: u64,
    pub ordinal: u32,
    pub variant: u64,
    pub amount_raw: i64,
    pub variant_pointer: usize,
}

pub fn read_cumulative(
    memory: &impl Memory,
    pointer: usize,
    wing: &Row,
) -> Result<CumulativeRow, &'static str> {
    let mut accidents = [0; 4];
    let mut experience = [0; 8];
    if memory.copy_scattered(
        [AIR_ACCIDENTS, EXPERIENCE].map(|offset| pointer.checked_add(offset).unwrap_or(0)),
        &mut [&mut accidents, &mut experience],
    ) != 2
    {
        return Err("air wing cumulative field unreadable or address overflow");
    }
    Ok(CumulativeRow {
        id: wing.id,
        accidents: i32::from_le_bytes(accidents),
        experience: i64::from_le_bytes(experience),
    })
}

pub fn equipment_pool(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
) -> Result<Array, &'static str> {
    let pool = pointer
        .checked_add(EQUIPMENT_POOL)
        .ok_or("air wing equipment pool address overflow")?;
    engine_native::cequipment_variant::pool::entries(memory, base, pool)
}

pub fn read_equipment(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
    wing: &Row,
    output: &mut [EquipmentRow],
) -> Outcome {
    let result = (|| {
        let entries = equipment_pool(memory, base, pointer)?;
        let len = output.len().min(entries.count as usize);
        for (ordinal, destination) in output[..len].iter_mut().enumerate() {
            let address = entries
                .element(ordinal as u32, engine_native_parts::equipment_entry::STRIDE)
                .ok_or("air wing equipment entry address overflow")?;
            let entry = engine_native_parts::equipment_entry::read(memory, base, address, ordinal as u32)?;
            *destination = EquipmentRow {
                wing: wing.id,
                ordinal: entry.source_ordinal,
                variant: entry.variant_handle,
                amount_raw: entry.amount_raw,
                variant_pointer: entry.variant_pointer,
            };
        }
        let unread_rows = entries.count - len as u32;
        Ok(if unread_rows == 0 {
            Outcome::Rows { len }
        } else {
            Outcome::Truncated { len, unread_rows }
        })
    })();
    result.unwrap_or_else(|reason| Outcome::Unavailable { reason })
}

pub fn walk(memory: &impl Memory, base: usize, game_state: usize, output: &mut Vec<Row>) -> Outcome {
    walk_with(memory, base, game_state, output, |_, _, _| {})
}

pub fn count(memory: &impl Memory, base: usize, game_state: usize) -> Outcome {
    walk_projected(
        memory,
        base,
        game_state,
        EVERY_OWNER,
        Buffer::Count,
        None,
        false,
        |_, _, _, _| {},
        |_, _| {},
        false,
        |_, _| {},
    )
    .shared
    .map
}

pub fn walk_with(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<Row>,
    mut visit: impl FnMut(usize, usize, &Row),
) -> Outcome {
    walk_projected(
        memory,
        base,
        game_state,
        EVERY_OWNER,
        Buffer::Growing(output),
        None,
        false,
        |pointer, pool, row, _| visit(pointer, pool, row),
        |_, _| {},
        false,
        |_, _| {},
    )
    .shared
    .map
}

pub fn walk_shared(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: Buffer<'_, Row>,
    sources: Buffer<'_, Source>,
    mut visit: impl FnMut(usize, usize, &Row, Admitted),
) -> SharedWalk {
    walk_projected(
        memory,
        base,
        game_state,
        EVERY_OWNER,
        output,
        Some(sources),
        true,
        |pointer, pool, row, admitted| visit(pointer, pool, row, admitted),
        |_, _| {},
        false,
        |_, _| {},
    )
    .shared
}

#[cfg(test)]
pub fn walk_with_names(
    memory: &impl Memory,
    base: usize,
    state: usize,
    output: &mut Vec<Row>,
    names: &mut NameArena<'_>,
    mut visit: impl FnMut(usize, usize, &Row),
) -> Outcome {
    walk_projected(
        memory,
        base,
        state,
        EVERY_OWNER,
        Buffer::Growing(output),
        None,
        false,
        |pointer, pool, row, admitted| {
            row.name = names.capture(memory, pointer, admitted.name_header);
            visit(pointer, pool, row);
        },
        |_, _| {},
        false,
        |_, _| {},
    )
    .shared
    .map
}

#[cfg(test)]
pub fn walk_shared_names_with_operands(
    memory: &impl Memory,
    base: usize,
    state: usize,
    output: &mut Vec<Row>,
    sources: &mut Vec<Source>,
    names: &mut NameArena<'_>,
    mut visit: impl FnMut(usize, usize, &mut Row, Admitted),
) -> SharedWalk {
    walk_projected(
        memory,
        base,
        state,
        EVERY_OWNER,
        Buffer::Growing(output),
        Some(Buffer::Growing(sources)),
        true,
        |pointer, pool, row, admitted| {
            if admitted.map {
                row.name = names.capture(memory, pointer, admitted.name_header);
            }
            visit(pointer, pool, row, admitted);
        },
        |_, _| {},
        false,
        |_, _| {},
    )
    .shared
}

#[cfg(test)]
#[expect(
    clippy::too_many_arguments,
    reason = "the output, names and the row, score and owner callbacks are separate caller-owned parts of one walk"
)]
pub(crate) fn walk_game_score_with_owners(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<Row>,
    mut names: Option<&mut NameArena<'_>>,
    scored: bool,
    mut visit: impl FnMut(usize, usize, &mut Row),
    score_visit: impl FnMut(usize, &ScoreLeaf),
    owners: impl FnMut(u32, Option<usize>),
) -> GameScoreWalk {
    walk_projected(
        memory,
        base,
        game_state,
        EVERY_OWNER,
        Buffer::Growing(output),
        None,
        false,
        |pointer, pool, row, admitted| {
            if let Some(names) = &mut names {
                row.name = names.capture(memory, pointer, admitted.name_header);
            }
            visit(pointer, pool, row);
        },
        owners,
        scored,
        score_visit,
    )
}

#[cfg(test)]
#[expect(
    clippy::too_many_arguments,
    reason = "the output, sources, names and the row, score and owner callbacks are separate caller-owned parts of one walk"
)]
pub(crate) fn walk_shared_game_score_with_owners(memory: &impl Memory, base: usize, game_state: usize, output: &mut Vec<Row>, sources: &mut Vec<Source>, names: Option<&mut NameArena<'_>>, scored: bool, visit: impl FnMut(usize, usize, &mut Row, Admitted), score_visit: impl FnMut(usize, &ScoreLeaf), owners: impl FnMut(u32, Option<usize>)) -> GameScoreWalk {
    walk_shared_game_score_buffers_with_owners(memory, base, game_state, EVERY_OWNER, Buffer::Growing(output), Buffer::Growing(sources), names, scored, visit, score_visit, owners)
}

pub fn walk_shared_game_score_buffers_with_owners(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    slots: std::ops::Range<u32>,
    output: Buffer<'_, Row>,
    sources: Buffer<'_, Source>,
    mut names: Option<&mut NameArena<'_>>,
    scored: bool,
    mut visit: impl FnMut(usize, usize, &mut Row, Admitted),
    score_visit: impl FnMut(usize, &ScoreLeaf),
    owners: impl FnMut(u32, Option<usize>),
) -> GameScoreWalk {
    walk_projected(
        memory,
        base,
        game_state,
        slots,
        output,
        Some(sources),
        true,
        |pointer, pool, row, admitted| {
            if admitted.map
                && let Some(names) = &mut names
            {
                row.name = names.capture(memory, pointer, admitted.name_header);
            }
            visit(pointer, pool, row, admitted);
        },
        owners,
        scored,
        score_visit,
    )
}

struct Projection {
    capacity: usize,
    len: usize,
    unread_rows: u32,
    failure: Option<&'static str>,
}

impl Projection {
    fn new(capacity: usize) -> Self {
        Self {
            capacity,
            len: 0,
            unread_rows: 0,
            failure: None,
        }
    }

    fn needs_row(&self) -> bool {
        self.failure.is_none() && self.len < self.capacity
    }

    fn omit(&mut self) {
        if self.failure.is_none() {
            match self.unread_rows.checked_add(1) {
                Some(unread_rows) => self.unread_rows = unread_rows,
                None => self.fail("air wing unread row count overflow"),
            }
        }
    }

    fn fail(&mut self, reason: &'static str) {
        self.failure.get_or_insert(reason);
    }

    fn outcome(&self) -> Outcome {
        match self.failure {
            Some(reason) => Outcome::Unavailable { reason },
            None if self.unread_rows == 0 => Outcome::Rows { len: self.len },
            None => Outcome::Truncated {
                len: self.len,
                unread_rows: self.unread_rows,
            },
        }
    }
}

pub const ROW_BATCH: usize = 64;
const STEP_BATCH: usize = 4 * ROW_BATCH;

const MANDATORY_FIELDS: usize = 14;

const _: () = {
    assert!(ACQUIRED_MANPOWER == PLANE_COUNT + 4);
    assert!(air_mission::ENABLED_MASK == 0x10);
    assert!(air_mission::CURRENT_TYPE == 0x14);
    assert!(air_mission::CONTEXT_MODE == 0x18);
    assert!(air_mission::CAPACITY_CLASS == 0x1c);
    assert!(air_mission::ACTIVE == 0x20);
    assert!(air_mission::WING == 0x28);
    assert!(air_mission::REGION == 0x30);
    assert!(EXILE_COUNTRY == COUNTRY_OVERRIDE + 4);
    assert!(replacement::SETTING == COUNTRY_OVERRIDE + 8);
    assert!(BASE_OVERRIDE == GROUP_HANDLE + 8);
    assert!(AIR_ACCIDENTS == PLANE_COUNT + 8);
    assert!(DEFAULT_STATS + 0x32 * 8 == BASE_RANGE + 32);
    assert!(DEFAULT_STATS + 0x33 * 8 == BASE_RANGE + 40);
    assert!(MISSION_STATS == 0x968);
    assert!(MISSION_STAT_INDEXES == 24);
};

const ROW_SPANS: [(usize, usize); 17] = [
    (0, 8),
    (SECONDARY, 16),
    (POOL, 8),
    (BASE_OVERRIDE, 8),
    (PLANE_COUNT, 8),
    (MISSION, 56),
    (MISSION + air_mission::EFFECTIVE_AIRCRAFTS, 4),
    (ELIGIBILITY_VETO, 1),
    (ELIGIBILITY_COUNTER, 8),
    (ACE_REFERENCE, 8),
    (BASE_RANGE, 40),
    (BASE_FUEL, 8),
    (MISSION_STATS, 28),
    (NAME, msvc_string::STRIDE),
    (ATTACHED_ORDERS_GROUP, 8),
    (COUNTRY_OVERRIDE, 9),
    (transport_operands::RAID_REFERENCE, 8),
];
const ROW_SCORE_SPANS: [(usize, usize); 17] = [
    (0, 8),
    (SECONDARY, 16),
    (POOL, 8),
    (BASE_OVERRIDE, 8),
    (PLANE_COUNT, 8),
    (MISSION, 56),
    (MISSION + air_mission::EFFECTIVE_AIRCRAFTS, 4),
    (ELIGIBILITY_VETO, 1),
    (ELIGIBILITY_COUNTER, 8),
    (ACE_REFERENCE, 8),
    (BASE_RANGE, 48),
    (BASE_FUEL, 8),
    (MISSION_STATS, 28),
    (NAME, msvc_string::STRIDE),
    (ATTACHED_ORDERS_GROUP, 8),
    (COUNTRY_OVERRIDE, 9),
    (transport_operands::RAID_REFERENCE, 8),
];
const ROW_FIELDS: [RecordField; 17] = packed_fields(ROW_SPANS);
const ROW_STRIDE: usize = packed_stride(ROW_SPANS);
const ROW_LAYOUT: PosternLayout = PosternLayout::new(
    &ROW_FIELDS,
    &postern_fields(ROW_FIELDS, MAXIMUM_SPEED),
    ROW_STRIDE,
);
const ROW_SCORE_FIELDS: [RecordField; 17] = packed_fields(ROW_SCORE_SPANS);
const ROW_SCORE_STRIDE: usize = packed_stride(ROW_SCORE_SPANS);
const ROW_SCORE_LAYOUT: PosternLayout = PosternLayout::new(
    &ROW_SCORE_FIELDS,
    &postern_fields(ROW_SCORE_FIELDS, MAXIMUM_SPEED),
    ROW_SCORE_STRIDE,
);
const POOL_SPANS: [(usize, usize); 1] = [(0, cair_wing_pool::SIZE)];
const POOL_FIELDS: [RecordField; 1] = packed_fields(POOL_SPANS);
const POOL_LAYOUT: RecordLayout<'static> = match RecordLayout::new(&POOL_FIELDS, cair_wing_pool::SIZE)
{
    Some(layout) => layout,
    None => panic!("air wing pool layout"),
};

#[cfg(test)]
thread_local! {
    static SERIAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[derive(Clone, Copy)]
enum Step {
    Owner {
        slot: u32,
        entry: Option<usize>,
    },
    Pool {
        wings: u32,
        air_base: Result<u64, &'static str>,
    },
    Wing {
        wing: usize,
        pool: usize,
        pool_definition: Option<usize>,
        owner: u32,
        owner_pointer: usize,
        owner_slot: u32,
        ordinal: u32,
        air_base: u64,
    },
}

struct Queue {
    steps: [Step; STEP_BATCH],
    len: usize,
    wings: usize,
}

impl Queue {
    fn push(&mut self, step: Step) -> bool {
        self.steps[self.len] = step;
        self.len += 1;
        self.wings += usize::from(matches!(step, Step::Wing { .. }));
        self.len == STEP_BATCH || self.wings == ROW_BATCH
    }

    fn take(&mut self) -> usize {
        let len = self.len;
        self.len = 0;
        self.wings = 0;
        len
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "the slots, output, sources and the row, owner and score callbacks are separate caller-owned parts of one walk"
)]
fn walk_projected(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    slots: std::ops::Range<u32>,
    mut output: Buffer<'_, Row>,
    mut sources: Option<Buffer<'_, Source>>,
    naval: bool,
    mut visit: impl FnMut(usize, usize, &mut Row, Admitted),
    mut owner_visit: impl FnMut(u32, Option<usize>),
    scored: bool,
    mut score_visit: impl FnMut(usize, &ScoreLeaf),
) -> GameScoreWalk {
    let mut map = Projection::new(output.len());
    let mut source = sources.as_ref().map(|rows| Projection::new(rows.len()));
    let mut naval = naval.then(|| Projection::new(usize::MAX));
    let mut score = scored.then(|| Projection::new(usize::MAX));
    #[cfg(test)]
    if SERIAL.get() {
        return serial_reference::walk_projected(
            memory,
            base,
            game_state,
            slots,
            output,
            sources,
            naval.is_some(),
            visit,
            owner_visit,
            scored,
            score_visit,
        );
    }
    let fallbacks = std::cell::Cell::new(0_u32);
    let fallback = || {
        engine_native_memory::batch_fallback::record(engine_native_memory::batch_fallback::Batch::AirWingCensus);
        fallbacks.set(fallbacks.get().saturating_add(1));
    };
    let reader = Reader {
        memory,
        base,
        expected_primary: engine_sites::at(base, VTABLE_RVA),
        expected_secondary: engine_sites::at(base, SECONDARY_VTABLE_RVA),
        regions: RegionMemo::new(),
        groups: GroupMemo::new(),
        resolver: std::cell::RefCell::new(creference_registry::ScopedResolver::new(base)),
    };
    let mut queue = Queue {
        steps: [Step::Owner {
            slot: 0,
            entry: None,
        }; STEP_BATCH],
        len: 0,
        wings: 0,
    };
    let result = {
        let mut replay = |steps: &[Step]| -> Result<bool, &'static str> {
            let mut pointers = [0_usize; ROW_BATCH];
            let mut wings = 0;
            for step in steps {
                if let Step::Wing { wing, .. } = *step {
                    pointers[wings] = wing;
                    wings += 1;
                }
            }
            let mut records = [0_u8; ROW_BATCH * ROW_SCORE_STRIDE];
            let mut gathered: Option<(usize, usize, bool)> = None;
            let mut index = 0;
            for step in steps {
                let (wing, pool, pool_definition, owner, owner_pointer, owner_slot, ordinal, air_base) =
                    match *step {
                        Step::Owner { slot, entry } => {
                            owner_visit(slot, entry);
                            continue;
                        }
                        Step::Pool {
                            wings: count,
                            air_base,
                        } => {
                            let required = map
                                .len
                                .checked_add(count as usize)
                                .ok_or("air wing roster demand overflow")?;
                            output.ensure(required)?;
                            map.capacity = output.len();
                            if let (Some(source), Some(sources)) = (&mut source, &mut sources) {
                                let required = source
                                    .len
                                    .checked_add(count as usize)
                                    .ok_or("air wing source demand overflow")?;
                                sources.ensure(required)?;
                                source.capacity = sources.len();
                            }
                            if let Err(reason) = air_base {
                                map.fail(reason);
                                if let Some(source) = &mut source {
                                    source.fail(reason);
                                }
                                if let Some(naval) = &mut naval {
                                    naval.fail(reason);
                                }
                                if score.is_none() {
                                    return Err(reason);
                                }
                            }
                            continue;
                        }
                        Step::Wing {
                            wing,
                            pool,
                            pool_definition,
                            owner,
                            owner_pointer,
                            owner_slot,
                            ordinal,
                            air_base,
                        } => (
                            wing,
                            pool,
                            pool_definition,
                            owner,
                            owner_pointer,
                            owner_slot,
                            ordinal,
                            air_base,
                        ),
                    };
                let queued = index;
                index += 1;
                let map_needs = map.needs_row();
                let source_needs = source.as_ref().is_some_and(Projection::needs_row);
                let naval_needs = naval.as_ref().is_some_and(Projection::needs_row);
                let score_needs = score.as_ref().is_some_and(Projection::needs_row);
                if !map_needs {
                    map.omit();
                }
                if let Some(source) = &mut source
                    && !source_needs
                {
                    source.omit();
                }
                if let Some(naval) = &mut naval
                    && !naval_needs
                {
                    naval.omit();
                }
                if let Some(score) = &mut score
                    && !score_needs
                {
                    score.omit();
                }
                let details = map_needs || source_needs || naval_needs;
                if details || score_needs {
                    let (first, rows, with_score) = *gathered.get_or_insert_with(|| {
                        let wanted = wings - queued;
                        let with_score = score.is_some();
                        let (layout, fields_len, stride) = if with_score {
                            (ROW_SCORE_LAYOUT.current(), ROW_SCORE_FIELDS.len(), ROW_SCORE_STRIDE)
                        } else {
                            (ROW_LAYOUT.current(), ROW_FIELDS.len(), ROW_STRIDE)
                        };
                        let completed = memory.copy_records(
                            RecordSources::Pointers(&pointers[queued..wings]),
                            layout,
                            &mut records[..wanted * stride],
                        );
                        let rows = completed / fields_len;
                        if rows < wanted {
                            fallback();
                        }
                        (queued, rows, with_score)
                    });
                    let fields = if queued - first < rows {
                        let stride = if with_score {
                            ROW_SCORE_STRIDE
                        } else {
                            ROW_STRIDE
                        };
                        let at = (queued - first) * stride;
                        RowFields::gathered(&records[at..at + stride], with_score)
                    } else {
                        hint_wing(memory, wing);
                        reader.row_fields(wing, details)
                    };
                    match reader.row(
                        &fields,
                        wing,
                        pool,
                        owner,
                        ordinal,
                        air_base,
                        details,
                        |leaf| {
                            if let Some(score) = score.as_mut().filter(|_| score_needs) {
                                match leaf {
                                    Ok(leaf) => {
                                        score_visit(wing, &leaf);
                                        score.len += 1;
                                    }
                                    Err(reason) => score.fail(reason),
                                }
                            }
                        },
                    ) {
                        Ok(Some(mut row)) => {
                            row.owner_pointer = owner_pointer;
                            row.owner_slot = owner_slot;
                            visit(
                                wing,
                                pool,
                                &mut row,
                                Admitted {
                                    map: map_needs,
                                    sources: source_needs,
                                    naval: naval_needs,
                                    name_header: fields.name,
                                    crew: fields.crew,
                                    fuel: fields.fuel,
                                    cumulative: fields.cumulative,
                                    group_handle: fields.group_handle,
                                    replacement_setting: fields.replacement_setting,
                                    pool_definition,
                                    raid_reference_raw: fields.raid_reference_raw,
                                },
                            );
                            if map_needs {
                                output[map.len] = row;
                                map.len += 1;
                            }
                            if let Some(source) = source.as_mut().filter(|_| source_needs) {
                                if let Some(destination) = sources
                                    .as_deref_mut()
                                    .and_then(|rows| rows.get_mut(source.len))
                                {
                                    *destination = Source {
                                        pointer: wing,
                                        pool,
                                        row,
                                    };
                                    source.len += 1;
                                } else {
                                    source.fail("air wing source projection storage missing");
                                }
                            }
                            if let Some(naval) = naval.as_mut().filter(|_| naval_needs) {
                                naval.len += 1;
                            }
                        }
                        Ok(None) => {}
                        Err(reason) => {
                            if map_needs {
                                map.fail(reason);
                            }
                            if let Some(source) = source.as_mut().filter(|_| source_needs) {
                                source.fail(reason);
                            }
                            if let Some(naval) = naval.as_mut().filter(|_| naval_needs) {
                                naval.fail(reason);
                            }
                        }
                    }
                }
                if map.failure.is_some()
                    && source
                        .as_ref()
                        .is_none_or(|source| source.failure.is_some())
                    && naval.as_ref().is_none_or(|naval| naval.failure.is_some())
                    && score.as_ref().is_none_or(|score| score.failure.is_some())
                {
                    return Ok(true);
                }
            }
            Ok(false)
        };
        let roster = (|| -> Result<bool, &'static str> {
            macro_rules! queue {
                ($step:expr) => {
                    if queue.push($step) {
                        let len = queue.take();
                        if replay(&queue.steps[..len])? {
                            return Ok(true);
                        }
                    }
                };
            }
            let countries = ccountry::Reader::new(memory, base, game_state)?;
            let manager = reader.pointer(game_state, cgame_state::STRATEGIC_AIR_MANAGER)?;
            if manager == 0 {
                if slots.start == 0 {
                    for slot in 0..countries.count() {
                        queue!(Step::Owner { slot, entry: None });
                    }
                }
                return Err("strategic air manager absent");
            }
            let vtable =
                read::<u64>(memory, manager).ok_or("strategic air manager vtable unreadable")?;
            let expected = engine_sites::at(base, cstrategic_air_manager::VTABLE_RVA)
                .ok_or("module address overflow")?;
            if vtable != expected as u64 {
                return Err("strategic air manager vtable mismatch");
            }
            let owners = reader.array(manager, cstrategic_air_manager::COUNTRY_AIR)?;
            if owners.count == 0 {
                if slots.start == 0 {
                    for slot in 0..countries.count() {
                        queue!(Step::Owner { slot, entry: None });
                    }
                }
                return Err("strategic air manager has no country slots");
            }
            let pool_vtable =
                engine_sites::at(base, cair_wing_pool::VTABLE_RVA).map(|at| at as u64);
            let air_vtable =
                engine_sites::at(base, cstrategic_air::VTABLE_RVA).map(|at| at as u64);
            let mut pool_buf = [0_u8; cair_wing_pool::SIZE];
            let mut pool_ptrs = [0_u8; ROW_BATCH * 8];
            let mut pool_addrs = [0_usize; ROW_BATCH];
            let mut pool_batch_buf = [0_u8; ROW_BATCH * cair_wing_pool::SIZE];
            let mut words = [0_u8; ROW_BATCH * 8];
            const AIR_HEADER_STRIDE: usize = 28;
            const AIR_HEADER_FIELDS: [RecordField; 3] = [
                RecordField {
                    source_offset: 0,
                    destination_offset: 0,
                    len: 8,
                },
                RecordField {
                    source_offset: cstrategic_air::COUNTRY,
                    destination_offset: 8,
                    len: 4,
                },
                RecordField {
                    source_offset: cstrategic_air::POOLS,
                    destination_offset: 12,
                    len: 16,
                },
            ];
            const AIR_HEADER_LAYOUT: RecordLayout<'static> =
                RecordLayout::new(&AIR_HEADER_FIELDS, AIR_HEADER_STRIDE)
                    .expect("valid strategic air header layout");
            const SINGLE_PTR_FIELDS: [RecordField; 1] = [RecordField {
                source_offset: 0,
                destination_offset: 0,
                len: 8,
            }];
            const SINGLE_PTR_LAYOUT: RecordLayout<'static> =
                RecordLayout::new(&SINGLE_PTR_FIELDS, 8).expect("valid single pointer layout");
            let mut owner_ptrs_raw = [0_u8; ROW_BATCH * 8];
            let mut owner_addrs = [0_usize; ROW_BATCH];
            let mut owner_hdr_idx = [usize::MAX; ROW_BATCH];
            let mut owner_hdr_buf = [0_u8; ROW_BATCH * AIR_HEADER_STRIDE];
            let mut owner_hdr_copied = 0_usize;
            let mut owner_batch_start = u32::MAX;
            let mut owner_batch_len = 0_u32;
            let mut owner_flat_pool_range = [None::<(usize, usize)>; ROW_BATCH];
            let mut flat_pool_addrs = [0_usize; ROW_BATCH];
            let mut flat_pool_buf = [0_u8; ROW_BATCH * cair_wing_pool::SIZE];
            let mut flat_pool_copied = 0_usize;
            let mut flat_single_wing = [None::<usize>; ROW_BATCH];
            let mut single_pool_addrs = [0_usize; ROW_BATCH];
            let mut single_pool_meta = [(0_usize, 0_usize); ROW_BATCH];
            let mut single_pool_buf = [0_u8; ROW_BATCH * 8];
            let mut single_wing_addrs = [0_usize; ROW_BATCH];
            let mut single_wing_pool_idx = [0_usize; ROW_BATCH];
            let mut single_wing_buf = [0_u8; ROW_BATCH * 8];
            let end_slot = slots.end.min(owners.count);
            for slot in slots.start..end_slot {
                if slot < owner_batch_start
                    || slot >= owner_batch_start.saturating_add(owner_batch_len)
                {
                    let run = (end_slot - slot).min(ROW_BATCH as u32);
                    if owners
                        .element(slot, 8)
                        .is_some_and(|at| memory.copy(at, &mut owner_ptrs_raw[..run as usize * 8]))
                    {
                        owner_batch_start = slot;
                        owner_batch_len = run;
                        owner_hdr_copied = 0;
                        owner_flat_pool_range.fill(None);
                        flat_pool_copied = 0;
                        if let Some(expected_air) = air_vtable {
                            let mut non_null = 0usize;
                            for i in 0..run as usize {
                                let ptr = usize::try_from(u64::from_le_bytes(
                                    owner_ptrs_raw[i * 8..i * 8 + 8].try_into().unwrap(),
                                ))
                                .unwrap_or(0);
                                if ptr != 0 {
                                    owner_hdr_idx[i] = non_null;
                                    owner_addrs[non_null] = ptr;
                                    non_null += 1;
                                } else {
                                    owner_hdr_idx[i] = usize::MAX;
                                }
                            }
                            if non_null > 0 {
                                owner_hdr_copied = memory.copy_records(
                                    RecordSources::Pointers(&owner_addrs[..non_null]),
                                    &AIR_HEADER_LAYOUT,
                                    &mut owner_hdr_buf[..non_null * AIR_HEADER_STRIDE],
                                ) / AIR_HEADER_FIELDS.len();
                            }
                            if let Some(expected_pool) = pool_vtable
                                && owner_hdr_copied > 0
                            {
                                let mut flat_len = 0_usize;
                                let mut single_len = 0_usize;
                                for hi in 0..owner_hdr_copied {
                                    let rec = &owner_hdr_buf
                                        [hi * AIR_HEADER_STRIDE..(hi + 1) * AIR_HEADER_STRIDE];
                                    if u64::from_le_bytes(rec[0..8].try_into().unwrap())
                                        != expected_air
                                    {
                                        continue;
                                    }
                                    let Some(pools) =
                                        Array::from_header(rec[12..28].try_into().unwrap(), 8)
                                    else {
                                        continue;
                                    };
                                    let count = pools.count as usize;
                                    if count == 0 {
                                        owner_flat_pool_range[hi] = Some((flat_len, flat_len));
                                        continue;
                                    }
                                    if flat_len + count > ROW_BATCH {
                                        continue;
                                    }
                                    if count == 1 {
                                        let Some(addr) = pools.element(0, 8) else {
                                            continue;
                                        };
                                        single_pool_addrs[single_len] = addr;
                                        single_pool_meta[single_len] = (hi, flat_len);
                                        single_len += 1;
                                        owner_flat_pool_range[hi] = Some((flat_len, flat_len + 1));
                                        flat_len += 1;
                                    } else if pools.element(0, 8).is_some_and(|at| {
                                        memory.copy(at, &mut pool_ptrs[..count * 8])
                                    }) {
                                        let mut all_valid = true;
                                        for k in 0..count {
                                            let raw = u64::from_le_bytes(
                                                pool_ptrs[k * 8..k * 8 + 8].try_into().unwrap(),
                                            );
                                            match usize::try_from(raw) {
                                                Ok(addr) if addr != 0 => {
                                                    flat_pool_addrs[flat_len + k] = addr;
                                                }
                                                _ => {
                                                    all_valid = false;
                                                    break;
                                                }
                                            }
                                        }
                                        if all_valid {
                                            owner_flat_pool_range[hi] =
                                                Some((flat_len, flat_len + count));
                                            flat_len += count;
                                        }
                                    }
                                }
                                if single_len > 0 {
                                    let copied = memory.copy_records(
                                        RecordSources::Pointers(&single_pool_addrs[..single_len]),
                                        &SINGLE_PTR_LAYOUT,
                                        &mut single_pool_buf[..single_len * 8],
                                    );
                                    let mut truncate_slot = None;
                                    for k in 0..single_len {
                                        let (_, flat_slot) = single_pool_meta[k];
                                        if k >= copied {
                                            truncate_slot = Some(flat_slot);
                                            break;
                                        }
                                        let raw = u64::from_le_bytes(
                                            single_pool_buf[k * 8..k * 8 + 8].try_into().unwrap(),
                                        );
                                        match usize::try_from(raw) {
                                            Ok(addr) if addr != 0 => {
                                                flat_pool_addrs[flat_slot] = addr;
                                            }
                                            _ => {
                                                truncate_slot = Some(flat_slot);
                                                break;
                                            }
                                        }
                                    }
                                    if let Some(limit) = truncate_slot {
                                        flat_len = limit;
                                        for r in &mut owner_flat_pool_range[..owner_hdr_copied] {
                                            if let Some((_, end)) = *r
                                                && end > limit
                                            {
                                                *r = None;
                                            }
                                        }
                                    }
                                }
                                if flat_len > 0 {
                                    flat_pool_copied = memory.copy_records(
                                        RecordSources::Pointers(&flat_pool_addrs[..flat_len]),
                                        &POOL_LAYOUT,
                                        &mut flat_pool_buf[..flat_len * cair_wing_pool::SIZE],
                                    );
                                    flat_single_wing[..flat_len].fill(None);
                                    let mut sw_len = 0_usize;
                                    for pi in 0..flat_pool_copied {
                                        let bytes = &flat_pool_buf[pi * cair_wing_pool::SIZE
                                            ..(pi + 1) * cair_wing_pool::SIZE];
                                        if u64::from_le_bytes(bytes[0..8].try_into().unwrap())
                                            != expected_pool
                                        {
                                            continue;
                                        }
                                        let header: [u8; 16] = bytes
                                            [cair_wing_pool::WINGS..cair_wing_pool::WINGS + 16]
                                            .try_into()
                                            .unwrap();
                                        if let Some(wings) = Array::from_header(header, 8)
                                            && wings.count == 1
                                            && let Some(addr) = wings.element(0, 8)
                                        {
                                            single_wing_addrs[sw_len] = addr;
                                            single_wing_pool_idx[sw_len] = pi;
                                            sw_len += 1;
                                        }
                                    }
                                    if sw_len > 0 {
                                        let copied = memory.copy_records(
                                            RecordSources::Pointers(&single_wing_addrs[..sw_len]),
                                            &SINGLE_PTR_LAYOUT,
                                            &mut single_wing_buf[..sw_len * 8],
                                        );
                                        for k in 0..copied {
                                            let raw = u64::from_le_bytes(
                                                single_wing_buf[k * 8..k * 8 + 8]
                                                    .try_into()
                                                    .unwrap(),
                                            );
                                            if let Ok(w) = usize::try_from(raw)
                                                && w != 0
                                            {
                                                flat_single_wing[single_wing_pool_idx[k]] = Some(w);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    } else {
                        owner_batch_start = u32::MAX;
                        owner_batch_len = 0;
                        owner_hdr_copied = 0;
                        owner_flat_pool_range.fill(None);
                        flat_pool_copied = 0;
                    }
                }
                let owner_pointer = if owner_batch_len != 0 {
                    let off = (slot - owner_batch_start) as usize * 8;
                    usize::try_from(u64::from_le_bytes(
                        owner_ptrs_raw[off..off + 8].try_into().unwrap(),
                    ))
                    .map_err(|_| "air wing roster pointer unreadable or address overflow")?
                } else {
                    reader.element(owners, slot)?
                };
                if owner_pointer == 0 {
                    queue!(Step::Owner { slot, entry: None });
                    continue;
                }
                let batched_hdr = (owner_batch_len != 0)
                    .then(|| owner_hdr_idx[(slot - owner_batch_start) as usize])
                    .filter(|&idx| idx < owner_hdr_copied);
                let (owner, pools) = if let (Some(expected_air), Some(hdr_idx)) =
                    (air_vtable, batched_hdr)
                {
                    let rec = &owner_hdr_buf
                        [hdr_idx * AIR_HEADER_STRIDE..(hdr_idx + 1) * AIR_HEADER_STRIDE];
                    if u64::from_le_bytes(rec[0..8].try_into().unwrap()) != expected_air {
                        return Err("strategic air country vtable mismatch");
                    }
                    let owner = u32::from_le_bytes(rec[8..12].try_into().unwrap());
                    let pools = Array::from_header(rec[12..28].try_into().unwrap(), 8)
                        .ok_or("air wing roster unreadable or invalid")?;
                    (owner, pools)
                } else if let (Some(expected_air), Some(country_at), Some(pools_at)) = (
                    air_vtable,
                    owner_pointer.checked_add(cstrategic_air::COUNTRY),
                    owner_pointer.checked_add(cstrategic_air::POOLS),
                ) {
                    let mut vt_bytes = [0_u8; 8];
                    let mut owner_bytes = [0_u8; 4];
                    let mut pools_bytes = [0_u8; 16];
                    if memory.copy_scattered(
                        [owner_pointer, country_at, pools_at],
                        &mut [&mut vt_bytes[..], &mut owner_bytes[..], &mut pools_bytes[..]],
                    ) == 3
                    {
                        if u64::from_le_bytes(vt_bytes) != expected_air {
                            return Err("strategic air country vtable mismatch");
                        }
                        let owner = u32::from_le_bytes(owner_bytes);
                        let pools = Array::from_header(pools_bytes, 8)
                            .ok_or("air wing roster unreadable or invalid")?;
                        (owner, pools)
                    } else {
                        reader.vtable(
                            owner_pointer,
                            cstrategic_air::VTABLE_RVA,
                            "strategic air country vtable mismatch",
                        )?;
                        let owner = reader.field::<u32>(owner_pointer, cstrategic_air::COUNTRY)?;
                        let pools = reader.array(owner_pointer, cstrategic_air::POOLS)?;
                        (owner, pools)
                    }
                } else {
                    reader.vtable(
                        owner_pointer,
                        cstrategic_air::VTABLE_RVA,
                        "strategic air country vtable mismatch",
                    )?;
                    let owner = reader.field::<u32>(owner_pointer, cstrategic_air::COUNTRY)?;
                    let pools = reader.array(owner_pointer, cstrategic_air::POOLS)?;
                    (owner, pools)
                };
                let owner_country = if slot == 0 && scored {
                    let country = crate::game_score_inputs::read_slot_zero(
                        memory,
                        base,
                        countries.arrays()[0],
                    )?
                    .ok_or("strategic air slot zero owner has no catalogue object")?;
                    if country.id != owner {
                        return Err("strategic air slot zero owner differs from catalogue object");
                    }
                    country
                } else {
                    countries.resolve(owner)?
                };
                let owner_slot = owner_country.canonical_slot;
                if owner_slot != slot {
                    return Err("strategic air owner differs from canonical country slot");
                }
                queue!(Step::Owner {
                    slot,
                    entry: Some(owner_pointer),
                });
                let owner_flat = batched_hdr.and_then(|hi| owner_flat_pool_range[hi]);
                let mut pool_ordinal = 0_u32;
                let mut pool_batch_start = u32::MAX;
                let mut pool_batch_len = 0_u32;
                let mut pool_batch_copied = 0_usize;
                for pool_index in 0..pools.count {
                    let flat_idx = owner_flat.map(|(fp_start, _)| fp_start + pool_index as usize);
                    let (pool, pooled_slice) = if let Some(fp_idx) = flat_idx {
                        let pool = flat_pool_addrs[fp_idx];
                        let slice = (fp_idx < flat_pool_copied).then(|| {
                            &flat_pool_buf
                                [fp_idx * cair_wing_pool::SIZE..(fp_idx + 1) * cair_wing_pool::SIZE]
                        });
                        (pool, slice)
                    } else {
                        if pool_index < pool_batch_start
                            || pool_index >= pool_batch_start.saturating_add(pool_batch_len)
                        {
                            let run = (pools.count - pool_index).min(ROW_BATCH as u32);
                            let slice = &mut pool_ptrs[..run as usize * 8];
                            if pools
                                .element(pool_index, 8)
                                .is_some_and(|at| memory.copy(at, slice))
                            {
                                pool_batch_start = pool_index;
                                pool_batch_len = run;
                                let mut all_valid = true;
                                for i in 0..run as usize {
                                    let raw = u64::from_le_bytes(
                                        pool_ptrs[i * 8..i * 8 + 8].try_into().unwrap(),
                                    );
                                    match usize::try_from(raw) {
                                        Ok(addr) if addr != 0 => pool_addrs[i] = addr,
                                        _ => {
                                            all_valid = false;
                                            break;
                                        }
                                    }
                                }
                                pool_batch_copied = if all_valid && pool_vtable.is_some() {
                                    memory.copy_records(
                                        RecordSources::Pointers(&pool_addrs[..run as usize]),
                                        &POOL_LAYOUT,
                                        &mut pool_batch_buf[..run as usize * cair_wing_pool::SIZE],
                                    )
                                } else {
                                    0
                                };
                            } else {
                                pool_batch_start = u32::MAX;
                                pool_batch_len = 0;
                                pool_batch_copied = 0;
                            }
                        }
                        let batch_idx = if pool_index >= pool_batch_start
                            && pool_index < pool_batch_start.saturating_add(pool_batch_len)
                        {
                            Some((pool_index - pool_batch_start) as usize)
                        } else {
                            None
                        };
                        let pool = if let Some(idx) = batch_idx {
                            usize::try_from(u64::from_le_bytes(
                                pool_ptrs[idx * 8..idx * 8 + 8].try_into().unwrap(),
                            ))
                            .map_err(|_| "air wing pointer address overflow")?
                        } else {
                            reader.element(pools, pool_index)?
                        };
                        let slice = batch_idx
                            .filter(|&idx| idx < pool_batch_copied)
                            .map(|idx| {
                                &pool_batch_buf
                                    [idx * cair_wing_pool::SIZE..(idx + 1) * cair_wing_pool::SIZE]
                            });
                        (pool, slice)
                    };
                    let (wings, air_base, pool_definition) = if let Some(expected_vtable) = pool_vtable
                        && let Some(bytes) = pooled_slice.or_else(|| {
                            memory.copy(pool, &mut pool_buf).then_some(&pool_buf[..])
                        })
                    {
                        let vtable = u64::from_le_bytes(bytes[0..8].try_into().unwrap());
                        if vtable != expected_vtable {
                            return Err("air wing pool vtable mismatch");
                        }
                        let owner_word = u64::from_le_bytes(
                            bytes[cair_wing_pool::OWNER..cair_wing_pool::OWNER + 8]
                                .try_into()
                                .unwrap(),
                        );
                        let pool_owner = usize::try_from(owner_word)
                            .map_err(|_| "air wing pointer address overflow")?;
                        if pool_owner != owner_pointer {
                            return Err("air wing pool owner differs from roster");
                        }
                        let header: [u8; 16] = bytes
                            [cair_wing_pool::WINGS..cair_wing_pool::WINGS + 16]
                            .try_into()
                            .unwrap();
                        let wings = Array::from_header(header, 8)
                            .ok_or("air wing roster unreadable or invalid")?;
                        let air_base = Ok(u64::from_le_bytes(
                            bytes[cair_wing_pool::AIR_BASE_REFERENCE
                                ..cair_wing_pool::AIR_BASE_REFERENCE + 8]
                                .try_into()
                                .unwrap(),
                        ));
                        let def_word = u64::from_le_bytes(
                            bytes[cair_wing_pool::DEFINITION..cair_wing_pool::DEFINITION + 8]
                                .try_into()
                                .unwrap(),
                        );
                        (wings, air_base, usize::try_from(def_word).ok())
                    } else {
                        reader.vtable(
                            pool,
                            cair_wing_pool::VTABLE_RVA,
                            "air wing pool vtable mismatch",
                        )?;
                        if reader.pointer(pool, cair_wing_pool::OWNER)? != owner_pointer {
                            return Err("air wing pool owner differs from roster");
                        }
                        let wings = reader.array(pool, cair_wing_pool::WINGS)?;
                        let air_base =
                            reader.field::<u64>(pool, cair_wing_pool::AIR_BASE_REFERENCE);
                        (wings, air_base, None)
                    };
                    queue!(Step::Pool {
                        wings: wings.count,
                        air_base,
                    });
                    if air_base.is_err() && !scored {
                        return Ok(false);
                    }
                    let air_base = air_base.unwrap_or(0);
                    if wings.count == 1
                        && let Some(fp_idx) = flat_idx
                        && fp_idx < flat_pool_copied
                        && let Some(wing) = flat_single_wing[fp_idx]
                    {
                        let ordinal = pool_ordinal;
                        pool_ordinal = pool_ordinal
                            .checked_add(1)
                            .ok_or("air wing pool ordinal overflow")?;
                        queue!(Step::Wing {
                            wing,
                            pool,
                            pool_definition,
                            owner,
                            owner_pointer: owner_country.pointer,
                            owner_slot,
                            ordinal,
                            air_base,
                        });
                        continue;
                    }
                    memory.prefetch(wings.data, (wings.count as usize).saturating_mul(8));
                    let mut next = 0_u32;
                    while next < wings.count {
                        let run = (wings.count - next).min(ROW_BATCH as u32);
                        let words = &mut words[..run as usize * 8];
                        let copied = wings
                            .element(next, 8)
                            .is_some_and(|at| memory.copy(at, words));
                        if !copied {
                            fallback();
                        }
                        for offset in 0..run {
                            let wing = if copied {
                                let at = offset as usize * 8;
                                usize::try_from(u64::from_le_bytes(
                                    words[at..at + 8].try_into().unwrap(),
                                ))
                                .map_err(
                                    |_| "air wing roster pointer unreadable or address overflow",
                                )?
                            } else {
                                reader.element(wings, next + offset)?
                            };
                            if wing == 0 {
                                return Err("air wing roster contains null wing");
                            }
                            let ordinal = pool_ordinal;
                            pool_ordinal = pool_ordinal
                                .checked_add(1)
                                .ok_or("air wing pool ordinal overflow")?;
                            queue!(Step::Wing {
                                wing,
                                pool,
                                pool_definition,
                                owner,
                                owner_pointer: owner_country.pointer,
                                owner_slot,
                                ordinal,
                                air_base,
                            });
                        }
                        next += run;
                    }
                }
            }
            Ok(false)
        })();
        match roster {
            Ok(true) => Ok(true),
            roster => {
                let len = queue.take();
                match replay(&queue.steps[..len]) {
                    Ok(true) => Ok(true),
                    Ok(false) => roster,
                    Err(reason) => Err(reason),
                }
            }
        }
    };
    let ended = result.unwrap_or_else(|reason| {
        map.fail(reason);
        if let Some(source) = &mut source {
            source.fail(reason);
        }
        if let Some(naval) = &mut naval {
            naval.fail(reason);
        }
        if let Some(score) = &mut score {
            score.fail(reason);
        }
        true
    });
    GameScoreWalk {
        shared: SharedWalk {
            map: map.outcome(),
            sources: source.map_or(Outcome::Rows { len: 0 }, |source| source.outcome()),
            naval: naval.map_or(Outcome::Rows { len: 0 }, |naval| naval.outcome()),
        },
        score: score.map_or(Outcome::Rows { len: 0 }, |score| score.outcome()),
        ended,
        row_fallbacks: fallbacks.get(),
    }
}

fn hint_wing(memory: &impl Memory, wing: usize) {
    for (offset, len) in [
        (0, MISSION + air_mission::REGION + 8),
        (ACE_REFERENCE, 8),
        (BASE_RANGE, 8),
        (after_strength(BASE_FUEL), 8),
        (after_strength(NAME), replacement::SETTING + 1 - NAME),
    ] {
        memory.prefetch(wing.wrapping_add(offset), len);
    }
}

#[derive(Default)]
struct RowFields {
    completed: usize,
    primary: [u8; 8],
    secondary_and_handle: [u8; 16],
    pool: [u8; 8],
    planes: [u8; 4],
    base_override: [u8; 8],
    mask: [u8; 4],
    region: [u8; 8],
    active: [u8; 1],
    veto: [u8; 1],
    eligibility: [u8; 8],
    country_override: [u8; 4],
    base_range: [u8; 8],
    ace: [u8; 8],
    group: [u8; 8],
    name: Option<[u8; msvc_string::STRIDE]>,
    crew: Option<[i32; 2]>,
    fuel: Option<fuel_inputs::Gathered>,
    cumulative: Option<(i32, i64)>,
    group_handle: Option<u64>,
    replacement_setting: Option<u8>,
    score_stat: Option<(i8, [u8; 16], i64)>,
    strategic_bombing: Option<(i8, [u8; 16], i64)>,
    raid_reference_raw: Option<u64>,
}

impl RowFields {
    fn gathered(record: &[u8], with_score: bool) -> Self {
        let fields = if with_score {
            &ROW_SCORE_FIELDS
        } else {
            &ROW_FIELDS
        };
        let take = |field: usize| {
            let at = fields[field].destination_offset;
            let len = fields[field].len;
            &record[at..at + len]
        };
        let planes_block = take(4);
        let mission_block = take(5);
        let effective_aircraft = take(6);
        let range_and_default = take(10);
        let base_fuel = take(11);
        let mission_stats = take(12);
        let country_block = take(15);
        Self {
            completed: MANDATORY_FIELDS,
            primary: take(0).try_into().unwrap(),
            secondary_and_handle: take(1).try_into().unwrap(),
            pool: take(2).try_into().unwrap(),
            planes: planes_block[..4].try_into().unwrap(),
            base_override: take(3).try_into().unwrap(),
            mask: mission_block[16..20].try_into().unwrap(),
            region: mission_block[48..56].try_into().unwrap(),
            active: [mission_block[32]],
            veto: take(7).try_into().unwrap(),
            eligibility: take(8).try_into().unwrap(),
            country_override: country_block[..4].try_into().unwrap(),
            base_range: range_and_default[..8].try_into().unwrap(),
            ace: take(9).try_into().unwrap(),
            group: take(14).try_into().unwrap(),
            name: Some(take(13).try_into().unwrap()),
            crew: Some([
                i32::from_le_bytes(planes_block[4..8].try_into().unwrap()),
                i32::from_le_bytes(country_block[4..8].try_into().unwrap()),
            ]),
            fuel: Some(fuel_inputs::Gathered {
                base_fuel: i64::from_le_bytes(base_fuel.try_into().unwrap()),
                mission_vtable: u64::from_le_bytes(mission_block[..8].try_into().unwrap()),
                current_type: i32::from_le_bytes(mission_block[20..24].try_into().unwrap()),
                effective_aircraft: i32::from_le_bytes(effective_aircraft.try_into().unwrap()),
                context_mode: mission_block[24],
                wing_backlink: u64::from_le_bytes(mission_block[40..48].try_into().unwrap()),
                capacity_class: i32::from_le_bytes(mission_block[28..32].try_into().unwrap()),
            }),
            cumulative: None,
            group_handle: None,
            replacement_setting: Some(country_block[8]),
            score_stat: with_score.then(|| {
                (
                    mission_stats[24] as i8,
                    mission_stats[..16].try_into().unwrap(),
                    i64::from_le_bytes(range_and_default[40..48].try_into().unwrap()),
                )
            }),
            strategic_bombing: Some((
                mission_stats[27] as i8,
                mission_stats[..16].try_into().unwrap(),
                i64::from_le_bytes(range_and_default[32..40].try_into().unwrap()),
            )),
            raid_reference_raw: Some(u64::from_le_bytes(take(16).try_into().unwrap())),
        }
    }
}

struct Reader<'a, M> {
    memory: &'a M,
    base: usize,
    expected_primary: Option<usize>,
    expected_secondary: Option<usize>,
    regions: RegionMemo,
    groups: GroupMemo,
    resolver: std::cell::RefCell<creference_registry::ScopedResolver>,
}

struct GroupMemo {
    cells: [std::cell::Cell<(usize, Option<u64>)>; GroupMemo::CELLS],
}

impl GroupMemo {
    const CELLS: usize = 256;

    fn new() -> Self {
        Self {
            cells: std::array::from_fn(|_| std::cell::Cell::new((0, None))),
        }
    }

    fn slot(pointer: usize) -> usize {
        ((pointer >> 4) ^ (pointer >> 12)) & (Self::CELLS - 1)
    }

    fn get(&self, pointer: usize) -> Option<Option<u64>> {
        let (cached, value) = self.cells[Self::slot(pointer)].get();
        (cached == pointer).then_some(value)
    }

    fn set(&self, pointer: usize, value: Option<u64>) {
        self.cells[Self::slot(pointer)].set((pointer, value));
    }
}

struct RegionMemo {
    cells: [std::cell::Cell<(usize, u32)>; RegionMemo::CELLS],
}

impl RegionMemo {
    const CELLS: usize = 512;

    fn new() -> Self {
        Self {
            cells: std::array::from_fn(|_| std::cell::Cell::new((0, 0))),
        }
    }

    fn cell(&self, region: usize) -> &std::cell::Cell<(usize, u32)> {
        &self.cells[((region >> 4) ^ (region >> 13)) % Self::CELLS]
    }

    fn get(&self, region: usize) -> Option<u32> {
        let (held, id) = self.cell(region).get();
        (held == region && region != 0).then_some(id)
    }

    fn set(&self, region: usize, id: u32) {
        self.cell(region).set((region, id));
    }
}

impl<M: Memory> Reader<'_, M> {
    fn field<T: engine_native_memory::memory::Raw>(
        &self,
        pointer: usize,
        offset: usize,
    ) -> Result<T, &'static str> {
        pointer
            .checked_add(offset)
            .and_then(|p| read(self.memory, p))
            .ok_or("air wing field unreadable or address overflow")
    }

    fn pointer(&self, pointer: usize, offset: usize) -> Result<usize, &'static str> {
        usize::try_from(self.field::<u64>(pointer, offset)?)
            .map_err(|_| "air wing pointer address overflow")
    }

    fn array(&self, pointer: usize, offset: usize) -> Result<Array, &'static str> {
        pointer
            .checked_add(offset)
            .and_then(|p| Array::read(self.memory, p, 8))
            .ok_or("air wing roster unreadable or invalid")
    }

    fn element(&self, array: Array, index: u32) -> Result<usize, &'static str> {
        array
            .element(index, 8)
            .and_then(|p| read::<u64>(self.memory, p))
            .and_then(|p| usize::try_from(p).ok())
            .ok_or("air wing roster pointer unreadable or address overflow")
    }

    fn vtable(&self, pointer: usize, rva: Rva, reason: &'static str) -> Result<(), &'static str> {
        let expected = engine_sites::at(self.base, rva).ok_or("module address overflow")?;
        if read::<u64>(self.memory, pointer) == Some(expected as u64) {
            Ok(())
        } else {
            Err(reason)
        }
    }

    fn row_fields(&self, pointer: usize, details: bool) -> RowFields {
        let mut fields = RowFields::default();
        let detail = |len: usize| if details { len } else { 0 };
        fields.completed = self.memory.copy_scattered(
            [
                0,
                SECONDARY,
                POOL,
                PLANE_COUNT,
                BASE_OVERRIDE,
                MISSION + air_mission::ENABLED_MASK,
                MISSION + air_mission::REGION,
                MISSION + air_mission::ACTIVE,
                ELIGIBILITY_VETO,
                ELIGIBILITY_COUNTER,
                after_strength(COUNTRY_OVERRIDE),
                BASE_RANGE,
                ACE_REFERENCE,
                after_strength(ATTACHED_ORDERS_GROUP),
            ]
            .map(|offset| pointer.checked_add(offset).unwrap_or(0)),
            &mut [
                &mut fields.primary,
                &mut fields.secondary_and_handle,
                &mut fields.pool,
                &mut fields.planes,
                &mut fields.base_override[..detail(8)],
                &mut fields.mask[..detail(4)],
                &mut fields.region[..detail(8)],
                &mut fields.active[..detail(1)],
                &mut fields.veto[..detail(1)],
                &mut fields.eligibility[..detail(8)],
                &mut fields.country_override[..detail(4)],
                &mut fields.base_range[..detail(8)],
                &mut fields.ace[..detail(8)],
                &mut fields.group[..detail(8)],
            ],
        );
        fields
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the pointer, pool, owner, ordinal and air base identify one wing, and the score callback is caller-owned"
    )]
    fn row(
        &self,
        fields: &RowFields,
        pointer: usize,
        pool: usize,
        owner: u32,
        pool_ordinal: u32,
        air_base: u64,
        details: bool,
        mut score_visit: impl FnMut(Result<ScoreLeaf, &'static str>),
    ) -> Result<Option<Row>, &'static str> {
        let RowFields {
            completed,
            primary,
            secondary_and_handle,
            pool: pool_bytes,
            planes,
            base_override: override_bytes,
            mask,
            region,
            active,
            veto,
            eligibility,
            country_override,
            base_range,
            ace,
            group,
            name: _,
            crew: _,
            fuel: _,
            cumulative: _,
            group_handle: _,
            replacement_setting: _,
            score_stat,
            strategic_bombing,
            raid_reference_raw: _,
        } = *fields;
        let leaf = (|| {
            let expected_primary = self.expected_primary.ok_or("module address overflow")?;
            let expected_secondary = self.expected_secondary.ok_or("module address overflow")?;
            if completed == 0 || u64::from_le_bytes(primary) != expected_primary as u64 {
                return Err("air wing primary vtable mismatch");
            }
            if completed < 2
                || u64::from_le_bytes(secondary_and_handle[..8].try_into().unwrap())
                    != expected_secondary as u64
            {
                return Err("air wing secondary vtable mismatch or handle unreadable");
            }
            let id = u64::from_le_bytes(secondary_and_handle[8..].try_into().unwrap());
            if id == 0 {
                return Err("non-null air wing has null handle");
            }
            if completed < 3 {
                return Err("air wing pool field unreadable");
            }
            if u64::from_le_bytes(pool_bytes) != pool as u64 {
                return Err("air wing pool differs from roster");
            }
            Ok(ScoreLeaf {
                id,
                planes: if completed >= 4 {
                    Ok(i32::from_le_bytes(planes))
                } else {
                    Err("game score air-wing plane count unreadable")
                },
                score_stat,
            })
        })();
        score_visit(leaf);
        let leaf = leaf?;
        if !details {
            return Ok(None);
        }
        if completed != MANDATORY_FIELDS {
            return Err("air wing row field unreadable or address overflow");
        }
        let region = usize::try_from(u64::from_le_bytes(region))
            .map_err(|_| "air wing region address overflow")?;
        let mission_region = if region == 0 {
            None
        } else if let Some(id) = self.regions.get(region) {
            Some(id)
        } else {
            self.vtable(
                region,
                cstrategic_region::VTABLE_RVA,
                "air wing mission region vtable mismatch",
            )?;
            self.vtable(
                region
                    .checked_add(cstrategic_region::SECONDARY)
                    .ok_or("air wing region address overflow")?,
                cstrategic_region::SECONDARY_VTABLE_RVA,
                "air wing mission region secondary vtable mismatch",
            )?;
            let id = self.field::<u32>(region, cstrategic_region::ID)?;
            self.regions.set(region, id);
            Some(id)
        };
        let mission_mask = u32::from_le_bytes(mask);
        let attached_orders_group = if mission_mask & TACTICAL_MISSION == 0 {
            None
        } else {
            match usize::try_from(u64::from_le_bytes(group)) {
                Ok(0) => Some(0),
                Ok(group) => {
                    if let Some(cached) = self.groups.get(group) {
                        cached
                    } else {
                        let resolved = corders_group::plan_pointer_handle(
                            self.memory,
                            self.base,
                            group,
                        )
                        .ok()
                        .filter(|&handle| {
                            self.resolver.borrow_mut().resolve(self.memory, handle)
                                == Ok(Some(group))
                        });
                        self.groups.set(group, resolved);
                        resolved
                    }
                }
                Err(_) => None,
            }
        };
        Ok(Some(Row {
            id: leaf.id,
            owner,
            owner_pointer: 0,
            owner_slot: 0,
            pool_ordinal,
            country_override: i32::from_le_bytes(country_override),
            air_base,
            base_override: u64::from_le_bytes(override_bytes),
            planes: i32::from_le_bytes(planes),
            acquired_manpower: None,
            exile_country: None,
            mission_mask: u32::from_le_bytes(mask),
            mission_region,
            region_pointer: region,
            base_range_raw: i64::from_le_bytes(base_range),
            ace: u64::from_le_bytes(ace),
            mission_active: active[0],
            eligibility_veto: veto[0],
            eligibility_counter: i32::from_le_bytes(eligibility[..4].try_into().unwrap()),
            eligibility_limit: i32::from_le_bytes(eligibility[4..].try_into().unwrap()),
            attached_orders_group,
            attached_group_pointer: u64::from_le_bytes(group),
            name: None,
            pool_subunit: None,
            raid_reference: None,
            replacement_setting: None,
            map_flags: None,
            fuel_inputs: None,
            strategic_bombing_raw: (mission_mask & 8 != 0 && mission_mask & 0x202 == 0)
                .then(|| match strategic_bombing {
                    Some((-1, _, default)) => Ok(default),
                    Some((index, raw_header, _)) => {
                        let header = Array::from_header(raw_header, mission_stat_stride())
                            .ok_or("strategic bombing mission-stat vector invalid")?;
                        if index < 0 || index as u32 >= header.count {
                            return Err("strategic bombing mission index outside vector");
                        }
                        let at = header
                            .element(index as u32, mission_stat_stride())
                            .and_then(|at| at.checked_add(0x32 * 8))
                            .ok_or("strategic bombing selected stat address overflow")?;
                        read(self.memory, at).ok_or("strategic bombing selected stat unreadable")
                    }
                    None => strategic_bombing_stat(self.memory, pointer),
                })
                .and_then(Result::ok),
        }))
    }
}

pub fn strategic_bombing_stat(memory: &impl Memory, wing: usize) -> Result<i64, &'static str> {
    let collection = wing
        .checked_add(after_strength(MISSION_STATS))
        .ok_or("strategic bombing stat address overflow")?;
    let index: i8 = collection
        .checked_add(0x18 + 3)
        .and_then(|at| read(memory, at))
        .ok_or("strategic bombing mission index unreadable")?;
    let at = if index == -1 {
        wing.checked_add(0x390 + 0x32 * 8)
    } else {
        let header = Array::read(memory, collection, mission_stat_stride())
            .ok_or("strategic bombing mission-stat vector invalid")?;
        if index < 0 || index as u32 >= header.count {
            return Err("strategic bombing mission index outside vector");
        }
        header
            .element(index as u32, mission_stat_stride())
            .and_then(|at| at.checked_add(0x32 * 8))
    }
    .ok_or("strategic bombing selected stat address overflow")?;
    read(memory, at).ok_or("strategic bombing selected stat unreadable")
}

#[cfg(test)]
mod serial_reference;
#[cfg(test)]
mod tests;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WingMembership {
    pub wing: u64,
    pub group: u64,
}

pub fn read_wing_membership(
    memory: &impl Memory,
    pointer: usize,
    wing: &Row,
) -> Result<WingMembership, &'static str> {
    let group = pointer
        .checked_add(GROUP_HANDLE)
        .and_then(|address| read::<u64>(memory, address))
        .ok_or("air wing theatre group reference unreadable")?;
    Ok(WingMembership {
        wing: wing.id,
        group,
    })
}
