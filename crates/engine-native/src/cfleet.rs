
use engine_sites::Rva;
use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    memory::{RecordLayout, RecordSources, packed_fields},
    read,
    walk::Outcome,
};
use crate::{ccountry, cgame_state, cprovince, cship, ctask_force};

pub const VTABLE_RVA: Rva = Rva(0x029d_f3d8);
pub const HANDLE: usize = 0x08;
pub const HANDLE_TYPE: u32 = 61;
pub const OWNER: usize = 0xa8;
pub const LEADER: usize = 0xb0;
pub const NAME: usize = 0xe0;
pub const TASK_FORCES: usize = 0xb8;
#[cfg(any(test, feature = "test-support"))]
pub const TASK_FORCE_CAPACITY: usize = 0xc0;
pub const TASK_FORCE_COUNT: usize = 0xc4;
pub const HOME_BASE: usize = 0xd8;
pub const MISSION_REGIONS: usize = 0x48;
pub const MISSION_REGION_COUNT: usize = 0x54;
pub const COLOR: usize = 0x110;
pub const COLOR_COMPONENTS: usize = 0x120;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub id: u64,
    pub owner: u32,
    pub home_base: u32,
    pub leader: Option<u64>,
    pub name_start: usize,
    pub name_len: usize,
    pub name_known: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capture {
    pub fleets: Outcome,
    pub task_forces: Outcome,
    pub ships: Outcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimedCapture {
    pub capture: Capture,
    pub read_ticks: [u64; 3],
}

struct Output<'a, R> {
    rows: engine_native_memory::walk::Buffer<'a, R>,
    len: usize,
    unread: u32,
    error: Option<&'static str>,
}

impl<'a, R: Default> Output<'a, R> {
    fn from_buffer(rows: engine_native_memory::walk::Buffer<'a, R>) -> Self {
        Self {
            rows,
            len: 0,
            unread: 0,
            error: None,
        }
    }

    fn needs_row(&mut self) -> Result<bool, &'static str> {
        if self.error.is_some() {
            return Ok(false);
        }
        if !self
            .rows
            .ensure(self.len.checked_add(1).ok_or("naval row demand overflow")?)?
        {
            self.unread = self
                .unread
                .checked_add(1)
                .ok_or("naval unread row count overflow")?;
            return Ok(false);
        }
        Ok(true)
    }

    fn may_take(&self) -> bool {
        self.error.is_none() && (self.rows.is_growing() || self.len < self.rows.len())
    }

    fn push(&mut self, row: Result<R, &'static str>) {
        match row {
            Ok(row) => {
                self.rows[self.len] = row;
                self.len += 1;
            }
            Err(reason) => self.error = Some(reason),
        }
    }

    fn finish(&self) -> Outcome {
        if let Some(reason) = self.error {
            Outcome::Unavailable { reason }
        } else if self.unread != 0 {
            Outcome::Truncated {
                len: self.len,
                unread_rows: self.unread,
            }
        } else {
            Outcome::Rows { len: self.len }
        }
    }
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    fleets: &mut Vec<Row>,
    task_forces: &mut Vec<ctask_force::Row>,
    ships: &mut Vec<cship::Row>,
) -> Capture {
    walk_timed(memory, base, game_state, fleets, task_forces, ships, |_| 0).capture
}

pub fn count(memory: &impl Memory, base: usize, game_state: usize) -> Capture {
    walk_named(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Count,
        engine_native_memory::walk::Buffer::Count,
        engine_native_memory::walk::Buffer::Count,
        |_| 0,
        |_, _| {},
        None,
        true,
    )
    .capture
}

pub fn walk_timed(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    fleets: &mut Vec<Row>,
    task_forces: &mut Vec<ctask_force::Row>,
    ships: &mut Vec<cship::Row>,
    now: impl FnMut(usize) -> u64,
) -> TimedCapture {
    walk_timed_with(
        memory,
        base,
        game_state,
        fleets,
        task_forces,
        ships,
        now,
        |_, _| {},
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "the fleet, task force and ship arenas are caller-owned, and the clock and visit callbacks belong to the caller"
)]
pub fn walk_timed_with(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    fleets: &mut Vec<Row>,
    task_forces: &mut Vec<ctask_force::Row>,
    ships: &mut Vec<cship::Row>,
    now: impl FnMut(usize) -> u64,
    visit: impl FnMut(usize, &mut cship::Row),
) -> TimedCapture {
    walk_named(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(fleets),
        engine_native_memory::walk::Buffer::Growing(task_forces),
        engine_native_memory::walk::Buffer::Growing(ships),
        now,
        visit,
        None,
        true,
    )
}

const SHIP_HINTS: usize = 8;

const SHIP_RUN: usize = 64;

const FLEET_FIELDS: [(usize, usize); 7] = [
    (0, 8),
    (HANDLE, 8),
    (OWNER, 8),
    (LEADER, 8),
    (TASK_FORCES, 16),
    (HOME_BASE, 8),
    (NAME, engine_native_memory::msvc_string::STRIDE),
];

const TASK_CENSUS_FIELDS: [(usize, usize); 12] = [
    (0, 8),
    (ctask_force::SECONDARY_BASE, 8),
    (crate::cunit::HANDLE, 8),
    (crate::cunit::COMBAT_REFERENCE_COUNT, 4),
    (crate::cunit::ROSTER_OWNER, 12),
    (crate::cunit::LOCATION, 8),
    (crate::cunit::ORDINARY_ROUTE_COUNT, 4),
    (ctask_force::FLEET, 8),
    (ctask_force::SHIPS, 16),
    (ctask_force::MISSION, 4),
    (cship::gathered::MINE_EXPOSURE, 8),
    (ctask_force::ATTACHED_HEADQUARTERS, 16),
];

#[derive(Clone, Copy)]
enum Pending {
    Ship {
        ship: usize,
        task: usize,
        task_id: u64,
        ordinal: u32,
    },
    Failure(&'static str),
}

pub struct ShipNaming<'a> {
    pub ship_names: &'a mut Vec<u8>,
    pub name_len: &'a mut usize,
    pub name_required: &'a mut usize,
    pub ship_overrides: &'a mut Vec<u8>,
    pub override_len: &'a mut usize,
    pub override_required: &'a mut usize,
    pub quiet: fn() -> Option<(u64, u64)>,
}

struct ShipRun {
    pending: [Pending; SHIP_RUN],
    len: usize,
    pointers: [usize; SHIP_RUN],
    records: [u8; SHIP_RUN * cship::ROW_EXTENDED_STRIDE],
    members: crate::cname_group_member::MemberBatch,
    equipment: cship::EquipmentMemo,
}

impl ShipRun {
    fn new() -> Self {
        Self {
            pending: [Pending::Failure(""); SHIP_RUN],
            len: 0,
            pointers: [0; SHIP_RUN],
            records: [0; SHIP_RUN * cship::ROW_EXTENDED_STRIDE],
            members: crate::cname_group_member::MemberBatch::default(),
            equipment: cship::EquipmentMemo::default(),
        }
    }

    fn push(
        &mut self,
        entry: Pending,
        memory: &impl Memory,
        base: usize,
        ships: &mut Output<'_, cship::Row>,
        visit: &mut impl FnMut(usize, &mut cship::Row),
        naming: &mut Option<ShipNaming<'_>>,
    ) {
        if self.len == SHIP_RUN {
            self.flush(memory, base, ships, visit, naming);
        }
        self.pending[self.len] = entry;
        self.len += 1;
    }

    fn flush(
        &mut self,
        memory: &impl Memory,
        base: usize,
        ships: &mut Output<'_, cship::Row>,
        visit: &mut impl FnMut(usize, &mut cship::Row),
        naming: &mut Option<ShipNaming<'_>>,
    ) {
        let mut count = 0;
        for entry in &self.pending[..self.len] {
            if let Pending::Ship { ship, .. } = *entry {
                self.pointers[count] = ship;
                count += 1;
            }
        }
        let expected = engine_sites::at(base, cship::VTABLE_RVA).map(|vtable| vtable as u64);
        let mut crew_token = None;
        let mut crew_stable = false;
        let mut extended = false;
        let complete = if count != 0 && ships.may_take() {
            if let Some(naming) = naming.as_ref() {
                crew_token = (naming.quiet)();
                let ext = memory.copy_records(
                    engine_native_memory::memory::RecordSources::Pointers(&self.pointers[..count]),
                    cship::ROW_EXTENDED_LAYOUT.current(),
                    &mut self.records[..count * cship::ROW_EXTENDED_STRIDE],
                ) / cship::ROW_EXTENDED_FIELDS.len();
                crew_stable = crew_token.is_some() && (naming.quiet)() == crew_token;
                if ext == count {
                    extended = true;
                    ext
                } else {
                    memory.copy_records(
                        engine_native_memory::memory::RecordSources::Pointers(&self.pointers[..count]),
                        cship::ROW_LAYOUT.current(),
                        &mut self.records[..count * cship::ROW_STRIDE],
                    ) / cship::ROW_FIELDS.len()
                }
            } else {
                memory.copy_records(
                    engine_native_memory::memory::RecordSources::Pointers(&self.pointers[..count]),
                    cship::ROW_LAYOUT.current(),
                    &mut self.records[..count * cship::ROW_STRIDE],
                ) / cship::ROW_FIELDS.len()
            }
        } else {
            0
        };
        let mut member_ptrs = [0_usize; SHIP_RUN];
        if extended && let Some(expected_vtable) = expected {
            for at in 0..count {
                let rec = &self.records
                    [at * cship::ROW_EXTENDED_STRIDE..(at + 1) * cship::ROW_EXTENDED_STRIDE];
                let vtable = u64::from_le_bytes(rec[0..8].try_into().unwrap());
                let handle = u64::from_le_bytes(rec[8..16].try_into().unwrap());
                if vtable == expected_vtable
                    && handle != 0
                    && handle as u32 == cship::HANDLE_TYPE
                {
                    member_ptrs[at] =
                        usize::try_from(u64::from_le_bytes(rec[72..80].try_into().unwrap()))
                            .unwrap_or(0);
                }
            }
            self.members.capture_with_cached_names(memory, base, &member_ptrs[..count]);
        }
        let stride = if extended {
            cship::ROW_EXTENDED_STRIDE
        } else {
            cship::ROW_STRIDE
        };
        let mut index = 0;
        let mut fell_back = false;
        for entry in &self.pending[..self.len] {
            match *entry {
                Pending::Failure(reason) => {
                    ships.error.get_or_insert(reason);
                }
                Pending::Ship {
                    ship,
                    task,
                    task_id,
                    ordinal,
                } => {
                    let at = index;
                    index += 1;
                    match ships.needs_row() {
                        Ok(true) => {}
                        Ok(false) => continue,
                        Err(reason) => {
                            ships.error.get_or_insert(reason);
                            continue;
                        }
                    }
                    let mut row = match expected {
                        Some(expected) if at < complete => cship::decode_row(
                            &self.records[at * stride..at * stride + cship::ROW_STRIDE],
                            expected,
                            task,
                            task_id,
                        ),
                        _ => {
                            fell_back = true;
                            cship::read_row(memory, base, ship, task, task_id)
                        }
                    }
                    .map(|mut row| {
                        row.roster_ordinal = ordinal;
                        row
                    });
                    if let Ok(row) = &mut row {
                        if let Some(naming) = naming.as_mut() {
                            let captured = if extended
                                && at < complete
                                && (crew_stable || crew_token.is_none())
                            {
                                let rec = &self.records[at * cship::ROW_EXTENDED_STRIDE
                                    ..(at + 1) * cship::ROW_EXTENDED_STRIDE];
                                let crew = crew_stable.then(|| {
                                    [
                                        i32::from_le_bytes(rec[64..68].try_into().unwrap()),
                                        i32::from_le_bytes(rec[68..72].try_into().unwrap()),
                                    ]
                                });
                                let member_ptr = member_ptrs[at];
                                let header = if member_ptr != 0 {
                                    self.members.member(memory, at, member_ptr)
                                } else {
                                    Err("ship cached name member pointer unreadable or null")
                                };
                                let prefetched_name = (member_ptr != 0)
                                    .then(|| self.members.prefetched_cached_name(at))
                                    .flatten();
                                cship::decode_batched_names_and_crew(
                                    memory,
                                    base,
                                    member_ptr,
                                    header,
                                    prefetched_name,
                                    crew,
                                    naming.ship_names,
                                    naming.name_len,
                                    naming.name_required,
                                    naming.ship_overrides,
                                    naming.override_len,
                                    naming.override_required,
                                    &mut self.equipment,
                                )
                            } else {
                                cship::capture_names_and_crew(
                                    memory,
                                    base,
                                    ship,
                                    row.id,
                                    naming.ship_names,
                                    naming.name_len,
                                    naming.name_required,
                                    naming.ship_overrides,
                                    naming.override_len,
                                    naming.override_required,
                                    naming.quiet,
                                )
                            };
                            row.name = captured.name;
                            if let Some((_, len)) = row.name {
                                *naming.name_len += len;
                            }
                            row.naming = captured.naming;
                            if let Some(op) = row.naming {
                                *naming.override_len += op.override_name.1;
                            }
                            row.acquired_manpower = captured.crew.map(|value| value[0]);
                            row.required_manpower = captured.crew.map(|value| value[1]);
                        }
                        visit(ship, row);
                    }
                    ships.push(row);
                }
            }
        }
        if fell_back {
            engine_native_memory::batch_fallback::record(engine_native_memory::batch_fallback::Batch::ShipRuns);
        }
        self.len = 0;
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "the fleet, task force, ship and name arenas are caller-owned, and the clock and visit callbacks belong to the caller"
)]
pub fn walk_timed_with_names(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    fleets: &mut Vec<Row>,
    task_forces: &mut Vec<ctask_force::Row>,
    ships: &mut Vec<cship::Row>,
    now: impl FnMut(usize) -> u64,
    visit: impl FnMut(usize, &mut cship::Row),
    names: &mut Vec<u8>,
) -> TimedCapture {
    walk_named(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(fleets),
        engine_native_memory::walk::Buffer::Growing(task_forces),
        engine_native_memory::walk::Buffer::Growing(ships),
        now,
        visit,
        Some(names),
        true,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "the fleet, task force, ship and name buffers are caller-owned, the clock and visit callbacks belong to the caller, and batching is a flag"
)]
fn walk_named(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    fleets: engine_native_memory::walk::Buffer<'_, Row>,
    task_forces: engine_native_memory::walk::Buffer<'_, ctask_force::Row>,
    ships: engine_native_memory::walk::Buffer<'_, cship::Row>,
    now: impl FnMut(usize) -> u64,
    visit: impl FnMut(usize, &mut cship::Row),
    names: Option<&mut Vec<u8>>,
    batched: bool,
) -> TimedCapture {
    walk_named_observed(
        memory,
        base,
        game_state,
        fleets,
        task_forces,
        ships,
        now,
        visit,
        names,
        batched,
        |_| {},
        None,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "the fleet, task force, ship and name arenas are caller-owned, and the clock, visit and management callbacks belong to the caller"
)]
pub fn walk_timed_with_management(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    fleets: &mut Vec<Row>,
    task_forces: &mut Vec<ctask_force::Row>,
    ships: &mut Vec<cship::Row>,
    now: impl FnMut(usize) -> u64,
    visit: impl FnMut(usize, &mut cship::Row),
    names: &mut Vec<u8>,
    management: impl FnMut(CensusVisit),
) -> TimedCapture {
    walk_named_observed(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(fleets),
        engine_native_memory::walk::Buffer::Growing(task_forces),
        engine_native_memory::walk::Buffer::Growing(ships),
        now,
        visit,
        Some(names),
        true,
        management,
        None,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "Batches fleet, task force, ship, naming, and naval management census in one walk."
)]
pub fn walk_timed_with_management_and_names(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    fleets: &mut Vec<Row>,
    task_forces: &mut Vec<ctask_force::Row>,
    ships: &mut Vec<cship::Row>,
    now: impl FnMut(usize) -> u64,
    visit: impl FnMut(usize, &mut cship::Row),
    names: &mut Vec<u8>,
    management: impl FnMut(CensusVisit),
    ship_naming: ShipNaming<'_>,
) -> TimedCapture {
    walk_named_observed(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(fleets),
        engine_native_memory::walk::Buffer::Growing(task_forces),
        engine_native_memory::walk::Buffer::Growing(ships),
        now,
        visit,
        Some(names),
        true,
        management,
        Some(ship_naming),
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "the fleet, task force, ship and name buffers are caller-owned, the clock, visit, management and naming hooks belong to the caller, and batching is a flag"
)]
fn walk_named_observed(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    fleets: engine_native_memory::walk::Buffer<'_, Row>,
    task_forces: engine_native_memory::walk::Buffer<'_, ctask_force::Row>,
    ships: engine_native_memory::walk::Buffer<'_, cship::Row>,
    mut now: impl FnMut(usize) -> u64,
    mut visit: impl FnMut(usize, &mut cship::Row),
    mut names: Option<&mut Vec<u8>>,
    batched: bool,
    mut management: impl FnMut(CensusVisit),
    mut ship_naming: Option<ShipNaming<'_>>,
) -> TimedCapture {
    let mut names_used = 0;
    let invalid_reference = if names.is_some() {
        engine_sites::at(base, engine_native_parts::creference_registry::INVALID_REFERENCE_RVA)
            .and_then(|address| read::<u64>(memory, address))
    } else {
        None
    };
    let start = now(0);
    let mut read_ticks = [0_u64; 3];
    let source = memory;
    static FLEETS: cship::SwitchedLayout<7, { NAME + engine_native_memory::msvc_string::STRIDE }> =
        cship::SwitchedLayout::new(FLEET_FIELDS);
    static TASKS: cship::SwitchedLayout<12, { ctask_force::ATTACHED_HEADQUARTERS + 16 }> =
        cship::SwitchedLayout::new(TASK_CENSUS_FIELDS);
    let fleet_view = cship::SwitchedObject::new(source, &FLEETS);
    let view = cship::SwitchedObject::new(&fleet_view, &TASKS);
    let memory = &view;
    let mut ship_output = Output::from_buffer(ships);
    let mut run = ShipRun::new();
    let result = (|| {
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        let provinces = game_state
            .checked_add(cgame_state::PROVINCES)
            .and_then(|p| Array::read(memory, p, 8))
            .filter(|a| a.count >= 2)
            .ok_or("province array unreadable or invalid")?;
        let task_reader = ctask_force::Reader {
            memory,
            base,
            provinces,
        };
        let mut fleet_output = Output::from_buffer(fleets);
        let mut task_output = Output::from_buffer(task_forces);
        let mut found_country = false;
        let expected_fleet_vtable = engine_sites::at(base, VTABLE_RVA)
            .ok_or("module address overflow")?;
        let mut prov_cache = [(0_usize, 0_u32); 64];
        const COUNTRY_BATCH: usize = 32;
        const FLEET_ROSTER_FIELDS: [engine_native_memory::memory::RecordField; 1] = [
            engine_native_memory::memory::RecordField {
                source_offset: ccountry::FLEETS,
                destination_offset: 0,
                len: 16,
            },
        ];
        const FLEET_ROSTER_LAYOUT: RecordLayout<'static> =
            RecordLayout::new(&FLEET_ROSTER_FIELDS, 16).expect("valid fleet roster layout");
        const SINGLE_PTR_FIELDS: [engine_native_memory::memory::RecordField; 1] = [
            engine_native_memory::memory::RecordField {
                source_offset: 0,
                destination_offset: 0,
                len: 8,
            },
        ];
        const SINGLE_PTR_LAYOUT: RecordLayout<'static> =
            RecordLayout::new(&SINGLE_PTR_FIELDS, 8).expect("valid single pointer layout");

        let mut process_fleet = |management: &mut dyn FnMut(CensusVisit),
                                 country: engine_native_memory::country_identity::Country,
                                 fleet: usize,
                                 preloaded_tasks: Option<&[usize]>|
         -> Result<(), &'static str> {
            if fleet == 0 {
                return Err("fleet pointer unreadable or null");
            }
            if batched {
                fleet_view.select(fleet);
                if !fleet_view.complete() {
                    engine_native_memory::batch_fallback::record(
                        engine_native_memory::batch_fallback::Batch::FleetGathers,
                    );
                }
            }
            if read::<u64>(memory, fleet) != Some(expected_fleet_vtable as u64) {
                return Err("fleet vtable mismatch");
            }
            let at = |offset| fleet.checked_add(offset).ok_or("fleet address overflow");
            let id = read::<u64>(memory, at(HANDLE)?).ok_or("fleet handle unreadable")?;
            if id == 0 {
                return Err("non-null fleet has null handle");
            }
            let owner_pointer = read::<u64>(memory, at(OWNER)?)
                .and_then(|p| usize::try_from(p).ok())
                .ok_or("fleet owner unreadable")?;
            if owner_pointer != country.pointer {
                return Err("fleet owner differs from country roster");
            }
            management(CensusVisit::Fleet {
                pointer: fleet,
                handle: id,
            });
            let tasks = Array::read(memory, at(TASK_FORCES)?, 8)
                .ok_or("task force roster unreadable or invalid")?;
            if fleet_output.needs_row()? {
                fleet_output.push((|| {
                    let home = read::<u64>(memory, at(HOME_BASE)?)
                        .and_then(|p| usize::try_from(p).ok())
                        .ok_or("fleet home base unreadable")?;
                    let home_base = if home == 0 {
                        0
                    } else {
                        let idx = ((home >> 5) ^ (home >> 11)) & 63;
                        if prov_cache[idx].0 == home {
                            prov_cache[idx].1
                        } else {
                            let id = province(memory, base, provinces, home)?;
                            prov_cache[idx] = (home, id);
                            id
                        }
                    };
                    let mut row = Row {
                        id,
                        owner: country.id,
                        home_base,
                        ..Default::default()
                    };
                    if let Some(arena) = names.as_deref_mut() {
                        row.leader = read::<u64>(memory, at(LEADER)?)
                            .zip(invalid_reference)
                            .map(|(reference, invalid)| {
                                if reference == invalid { 0 } else { reference }
                            });
                        if let Ok((start, len)) = engine_native_memory::msvc_string::append(
                            memory,
                            at(NAME)?,
                            arena,
                            &mut names_used,
                        ) {
                            row.name_start = start;
                            row.name_len = len;
                            row.name_known = true;
                        }
                    }
                    Ok(row)
                })());
            }
            let mut task_page_buf = [0_usize; 64];
            let mut task_first = 0_u32;
            while task_first < tasks.count {
                let page_len = if let Some(pre) = preloaded_tasks {
                    pre.len()
                } else {
                    ((tasks.count - task_first) as usize).min(64)
                };
                let batch_ptrs_ok = if let Some(pre) = preloaded_tasks {
                    task_page_buf[..page_len].copy_from_slice(pre);
                    true
                } else {
                    let mut raw_ptrs = [0_u8; 64 * 8];
                    let ok = tasks.element(task_first, 8).is_some_and(|addr| {
                        engine_native_memory::read_slice(
                            memory,
                            addr,
                            &mut raw_ptrs[..page_len * 8],
                        )
                    });
                    if ok {
                        let mut all_nonzero = true;
                        for i in 0..page_len {
                            let p = u64::from_le_bytes(
                                raw_ptrs[i * 8..(i + 1) * 8].try_into().unwrap(),
                            ) as usize;
                            task_page_buf[i] = p;
                            all_nonzero &= p != 0;
                        }
                        if batched && all_nonzero {
                            let _ = view.select_batch(&task_page_buf[..page_len]);
                        }
                    }
                    ok
                };
                for page_idx in 0..page_len {
                    let task_index = task_first + page_idx as u32;
                    let task_start = now(1);
                    let task_result = (|| {
                        let task = if batch_ptrs_ok {
                            let p = task_page_buf[page_idx];
                            if p == 0 {
                                return Err("task force pointer unreadable or null");
                            }
                            p
                        } else {
                            pointer(memory, tasks, task_index)?
                        };
                        if batched {
                            view.select(task);
                            if !view.complete() {
                                engine_native_memory::batch_fallback::record(
                                    engine_native_memory::batch_fallback::Batch::TaskForceGathers,
                                );
                            }
                        }
                        let task_id = task_reader.identity(task, fleet)?;
                        management(CensusVisit::TaskForce {
                            pointer: task,
                            handle: task_id,
                        });
                        if batched
                            && view.complete()
                            && let Some(tf) =
                                cship::gathered::task_force_fields_from(memory, task)
                        {
                            management(CensusVisit::TaskForceFields(tf));
                        }
                        if task_output.needs_row()? {
                            task_output.push(task_reader.row_with_province_cache(
                                task,
                                task_id,
                                id,
                                Some(&mut prov_cache),
                            ));
                        }
                        Ok::<_, &'static str>((task, task_id))
                    })();
                    read_ticks[1] =
                        read_ticks[1].saturating_add(now(0).saturating_sub(task_start));
                    let (task, task_id) = match task_result {
                        Ok(task) => task,
                        Err(reason) => {
                            task_output.error.get_or_insert(reason);
                            if batched {
                                let ship_start = now(2);
                                run.push(
                                    Pending::Failure(reason),
                                    source,
                                    base,
                                    &mut ship_output,
                                    &mut visit,
                                    &mut ship_naming,
                                );
                                read_ticks[2] =
                                    read_ticks[2].saturating_add(now(0).saturating_sub(ship_start));
                            } else {
                                ship_output.error.get_or_insert(reason);
                            }
                            continue;
                        }
                    };
                    let ship_start = now(2);
                    let ship_result = (|| {
                        let ship_roster = task
                            .checked_add(ctask_force::SHIPS)
                            .and_then(|p| Array::read(memory, p, 8))
                            .ok_or("ship roster unreadable or invalid")?;
                        engine_native_memory::cpdx_array::pointer_pages(
                            memory,
                            ship_roster,
                            ROSTER_POINTER,
                            |first, page| {
                                if batched {
                                    for (index, &ship) in page.iter().enumerate() {
                                        if ship == 0 {
                                            return Err(ROSTER_POINTER);
                                        }
                                        cship::prefetch_row(ship);
                                        run.push(
                                            Pending::Ship {
                                                ship,
                                                task,
                                                task_id,
                                                ordinal: first + index as u32,
                                            },
                                            source,
                                            base,
                                            &mut ship_output,
                                            &mut visit,
                                            &mut ship_naming,
                                        );
                                    }
                                    return Ok(());
                                }
                                for &ship in page.iter().take(SHIP_HINTS) {
                                    cship::prefetch_row(ship);
                                }
                                for (index, &ship) in page.iter().enumerate() {
                                    if let Some(&ahead) = page.get(index + SHIP_HINTS) {
                                        cship::prefetch_row(ahead);
                                    }
                                    if ship == 0 {
                                        return Err(ROSTER_POINTER);
                                    }
                                    if ship_output.needs_row()? {
                                        let ship_index = first + index as u32;
                                        let mut row = cship::read_row(
                                            memory, base, ship, task, task_id,
                                        )
                                        .map(|mut row| {
                                            row.roster_ordinal = ship_index;
                                            row
                                        });
                                        if let Ok(row) = &mut row {
                                            visit(ship, row);
                                        }
                                        ship_output.push(row);
                                    }
                                }
                                Ok(())
                            },
                        )
                    })();
                    if let Err(reason) = ship_result {
                        if batched {
                            run.push(
                                Pending::Failure(reason),
                                source,
                                base,
                                &mut ship_output,
                                &mut visit,
                                &mut ship_naming,
                            );
                        } else {
                            ship_output.error.get_or_insert(reason);
                        }
                    }
                    read_ticks[2] =
                        read_ticks[2].saturating_add(now(0).saturating_sub(ship_start));
                }
                task_first += page_len as u32;
            }
            Ok(())
        };

        let mut chunk_countries = [engine_native_memory::country_identity::Country {
            pointer: 0,
            canonical_slot: 0,
            id: 0,
        }; COUNTRY_BATCH];
        let mut country_ptrs = [0_usize; COUNTRY_BATCH];
        let mut roster_buf = [0_u8; COUNTRY_BATCH * 16];
        let mut chunk_rosters = [None::<Array>; COUNTRY_BATCH];
        let mut flat_fleets = [0_usize; 64];
        let mut fleet_ranges = [(0_usize, 0_usize); COUNTRY_BATCH];
        let mut single_addrs = [0_usize; COUNTRY_BATCH];
        let mut single_meta = [(0_usize, 0_usize); COUNTRY_BATCH];
        let mut single_buf = [0_u8; COUNTRY_BATCH * 8];
        let mut flat_tfs = [0_usize; 64];
        let mut tf_ranges = [None::<(usize, usize)>; 64];
        let mut single_tf_addrs = [0_usize; 64];
        let mut single_tf_meta = [(0_usize, 0_usize); 64];
        let mut single_tf_buf = [0_u8; 64 * 8];
        let mut raw_ptrs = [0_u8; 64 * 8];

        let mut next_slot = 1_u32;
        while next_slot < countries.count() {
            let chunk_limit = if batched { COUNTRY_BATCH } else { 1 };
            let mut chunk_len = 0_usize;
            let mut chunk_err = None;
            while next_slot < countries.count() && chunk_len < chunk_limit {
                let slot = next_slot;
                next_slot += 1;
                match countries.at(slot) {
                    Ok(Some(country)) => {
                        chunk_countries[chunk_len] = country;
                        country_ptrs[chunk_len] = country.pointer;
                        chunk_len += 1;
                    }
                    Ok(None) => {}
                    Err(err) => {
                        chunk_err = Some(err);
                        break;
                    }
                }
            }
            if chunk_len > 0 {
                found_country = true;
                if batched {
                    let copied = source.copy_records(
                        RecordSources::Pointers(&country_ptrs[..chunk_len]),
                        &FLEET_ROSTER_LAYOUT,
                        &mut roster_buf[..chunk_len * 16],
                    );
                    for i in 0..chunk_len {
                        chunk_rosters[i] = if i < copied {
                            Array::from_header(
                                roster_buf[i * 16..(i + 1) * 16].try_into().unwrap(),
                                8,
                            )
                        } else {
                            None
                        };
                    }
                } else {
                    chunk_rosters[0] = None;
                }

                let mut ci = 0_usize;
                while ci < chunk_len {
                    if batched {
                        let mut flat_len = 0_usize;
                        let mut single_len = 0_usize;
                        let mut sub_end = ci;
                        for j in ci..chunk_len {
                            let Some(roster) = chunk_rosters[j] else {
                                break;
                            };
                            let count = roster.count as usize;
                            if count == 0 {
                                fleet_ranges[j] = (flat_len, flat_len);
                                sub_end = j + 1;
                                continue;
                            }
                            if flat_len + count > 64 {
                                break;
                            }
                            if count == 1 {
                                let Some(addr) = roster.element(0, 8) else {
                                    break;
                                };
                                single_addrs[single_len] = addr;
                                single_meta[single_len] = (j, flat_len);
                                single_len += 1;
                                fleet_ranges[j] = (flat_len, flat_len + 1);
                                flat_len += 1;
                                sub_end = j + 1;
                            } else {
                                let ok = roster.element(0, 8).is_some_and(|addr| {
                                    source.copy(addr, &mut raw_ptrs[..count * 8])
                                });
                                if !ok {
                                    break;
                                }
                                let mut all_nonzero = true;
                                for k in 0..count {
                                    let p = usize::try_from(u64::from_le_bytes(
                                        raw_ptrs[k * 8..(k + 1) * 8].try_into().unwrap(),
                                    ))
                                    .unwrap_or(0);
                                    if p == 0 {
                                        all_nonzero = false;
                                        break;
                                    }
                                    flat_fleets[flat_len + k] = p;
                                }
                                if !all_nonzero {
                                    break;
                                }
                                fleet_ranges[j] = (flat_len, flat_len + count);
                                flat_len += count;
                                sub_end = j + 1;
                            }
                        }
                        if single_len > 0 {
                            let copied = source.copy_records(
                                RecordSources::Pointers(&single_addrs[..single_len]),
                                &SINGLE_PTR_LAYOUT,
                                &mut single_buf[..single_len * 8],
                            );
                            let mut truncate_at = None;
                            for k in 0..single_len {
                                if k >= copied {
                                    truncate_at = Some(single_meta[k]);
                                    break;
                                }
                                let p = usize::try_from(u64::from_le_bytes(
                                    single_buf[k * 8..(k + 1) * 8].try_into().unwrap(),
                                ))
                                .unwrap_or(0);
                                if p == 0 {
                                    truncate_at = Some(single_meta[k]);
                                    break;
                                }
                                flat_fleets[single_meta[k].1] = p;
                            }
                            if let Some((bad_country, bad_flat_slot)) = truncate_at {
                                sub_end = bad_country;
                                flat_len = bad_flat_slot;
                            }
                        }
                        if sub_end > ci {
                            if flat_len > 0 {
                                let _ = fleet_view.select_batch(&flat_fleets[..flat_len]);
                                let mut flat_tf_len = 0_usize;
                                let mut single_tf_len = 0_usize;
                                let mut tf_fleet_end = 0_usize;
                                tf_ranges[..flat_len].fill(None);
                                for fi in 0..flat_len {
                                    let fleet = flat_fleets[fi];
                                    fleet_view.select(fleet);
                                    if !fleet_view.complete()
                                        || read::<u64>(&fleet_view, fleet)
                                            != Some(expected_fleet_vtable as u64)
                                    {
                                        break;
                                    }
                                    let Some(tasks) = fleet
                                        .checked_add(TASK_FORCES)
                                        .and_then(|p| Array::read(&fleet_view, p, 8))
                                    else {
                                        break;
                                    };
                                    let count = tasks.count as usize;
                                    if count == 0 {
                                        tf_ranges[fi] = Some((flat_tf_len, flat_tf_len));
                                        tf_fleet_end = fi + 1;
                                        continue;
                                    }
                                    if flat_tf_len + count > 64 {
                                        break;
                                    }
                                    if count == 1 {
                                        let Some(addr) = tasks.element(0, 8) else {
                                            break;
                                        };
                                        single_tf_addrs[single_tf_len] = addr;
                                        single_tf_meta[single_tf_len] = (fi, flat_tf_len);
                                        single_tf_len += 1;
                                        tf_ranges[fi] = Some((flat_tf_len, flat_tf_len + 1));
                                        flat_tf_len += 1;
                                        tf_fleet_end = fi + 1;
                                    } else {
                                        let ok = tasks.element(0, 8).is_some_and(|addr| {
                                            source.copy(addr, &mut raw_ptrs[..count * 8])
                                        });
                                        if !ok {
                                            break;
                                        }
                                        let mut all_nonzero = true;
                                        for k in 0..count {
                                            let p = usize::try_from(u64::from_le_bytes(
                                                raw_ptrs[k * 8..(k + 1) * 8].try_into().unwrap(),
                                            ))
                                            .unwrap_or(0);
                                            if p == 0 {
                                                all_nonzero = false;
                                                break;
                                            }
                                            flat_tfs[flat_tf_len + k] = p;
                                        }
                                        if !all_nonzero {
                                            break;
                                        }
                                        tf_ranges[fi] = Some((flat_tf_len, flat_tf_len + count));
                                        flat_tf_len += count;
                                        tf_fleet_end = fi + 1;
                                    }
                                }
                                if single_tf_len > 0 {
                                    let copied = source.copy_records(
                                        RecordSources::Pointers(&single_tf_addrs[..single_tf_len]),
                                        &SINGLE_PTR_LAYOUT,
                                        &mut single_tf_buf[..single_tf_len * 8],
                                    );
                                    let mut truncate_at = None;
                                    for k in 0..single_tf_len {
                                        if k >= copied {
                                            truncate_at = Some(single_tf_meta[k]);
                                            break;
                                        }
                                        let p = usize::try_from(u64::from_le_bytes(
                                            single_tf_buf[k * 8..(k + 1) * 8].try_into().unwrap(),
                                        ))
                                        .unwrap_or(0);
                                        if p == 0 {
                                            truncate_at = Some(single_tf_meta[k]);
                                            break;
                                        }
                                        flat_tfs[single_tf_meta[k].1] = p;
                                    }
                                    if let Some((bad_fi, bad_slot)) = truncate_at {
                                        for r in &mut tf_ranges[bad_fi..tf_fleet_end] {
                                            *r = None;
                                        }
                                        flat_tf_len = bad_slot;
                                    }
                                }
                                if flat_tf_len > 0 {
                                    let _ = view.select_batch(&flat_tfs[..flat_tf_len]);
                                }
                            }
                            for j in ci..sub_end {
                                let country = chunk_countries[j];
                                management(CensusVisit::Country(country));
                                let (f_start, f_end) = fleet_ranges[j];
                                for fi in f_start..f_end {
                                    let pre_tasks =
                                        tf_ranges[fi].map(|(ts, te)| &flat_tfs[ts..te]);
                                    process_fleet(
                                        &mut management,
                                        country,
                                        flat_fleets[fi],
                                        pre_tasks,
                                    )?;
                                }
                            }
                            ci = sub_end;
                            continue;
                        }
                    }
                    let country = chunk_countries[ci];
                    management(CensusVisit::Country(country));
                    let fleet_roster = if let Some(roster) = chunk_rosters[ci] {
                        roster
                    } else {
                        country
                            .pointer
                            .checked_add(ccountry::FLEETS)
                            .and_then(|p| Array::read(memory, p, 8))
                            .ok_or("fleet roster unreadable or invalid")?
                    };
                    engine_native_memory::cpdx_array::pointer_pages(
                        memory,
                        fleet_roster,
                        "fleet pointer unreadable or null",
                        |_fleet_first, fleet_page| {
                            if batched && fleet_page.iter().all(|&p| p != 0) {
                                let _ = fleet_view.select_batch(fleet_page);
                            }
                            for &fleet in fleet_page {
                                process_fleet(&mut management, country, fleet, None)?;
                            }
                            Ok(())
                        },
                    )?;
                    ci += 1;
                }
            }
            if let Some(err) = chunk_err {
                return Err(err);
            }
        }
        if !found_country {
            return Err("country table has no readable countries");
        }
        Ok((fleet_output.finish(), task_output.finish()))
    })();
    let ship_start = now(2);
    run.flush(source, base, &mut ship_output, &mut visit, &mut ship_naming);
    read_ticks[2] = read_ticks[2].saturating_add(now(0).saturating_sub(ship_start));
    let capture = match result {
        Ok((fleets, task_forces)) => Capture {
            fleets,
            task_forces,
            ships: ship_output.finish(),
        },
        Err(reason) => Capture {
            fleets: Outcome::Unavailable { reason },
            task_forces: Outcome::Unavailable { reason },
            ships: Outcome::Unavailable { reason },
        },
    };
    read_ticks[0] = now(0)
        .saturating_sub(start)
        .saturating_sub(read_ticks[1])
        .saturating_sub(read_ticks[2]);
    if let Some(names) = names {
        names.truncate(names_used);
    }
    TimedCapture {
        capture,
        read_ticks,
    }
}

const ROSTER_POINTER: &str = "naval roster pointer unreadable or null";

fn pointer(memory: &impl Memory, array: Array, index: u32) -> Result<usize, &'static str> {
    array
        .element(index, 8)
        .and_then(|p| read::<u64>(memory, p))
        .and_then(|p| usize::try_from(p).ok())
        .filter(|&p| p != 0)
        .ok_or(ROSTER_POINTER)
}

pub fn province(
    memory: &impl Memory,
    base: usize,
    provinces: Array,
    pointer: usize,
) -> Result<u32, &'static str> {
    if pointer == 0 {
        return Ok(0);
    }
    let vtable = engine_sites::at(base, cprovince::VTABLE_RVA)
        .ok_or("module address overflow")?;
    if read::<u64>(memory, pointer) != Some(vtable as u64) {
        return Err("naval province vtable mismatch");
    }
    let id = pointer
        .checked_add(cprovince::ID)
        .and_then(|p| read::<u32>(memory, p))
        .filter(|&id| id != 0)
        .ok_or("naval province id unreadable or zero")?;
    if provinces
        .element(id, 8)
        .and_then(|p| read::<u64>(memory, p))
        != Some(pointer as u64)
    {
        return Err("naval province differs from registered slot");
    }
    Ok(id)
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CounterRow {
    pub id: u64,
    pub rgba: [u32; 4],
    pub mission_region_count: i32,
    pub start: usize,
    pub len: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CounterWalk {
    pub fleets: Outcome,
    pub task_forces: Outcome,
    pub roster_len: usize,
    pub roster_required: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskForceVisit {
    pub country: engine_native_memory::country_identity::Country,
    pub task: usize,
    pub id: u64,
    pub fleet: usize,
    pub fleet_handle: u64,
    pub leader: u64,
    pub kind: u32,
}

pub enum Visit {
    Fleet {
        country: engine_native_memory::country_identity::Country,
        fleet: usize,
        handle: u64,
        tasks: Array,
        colour_and_regions: Option<([u32; 4], Array)>,
    },
    TaskForce(TaskForceVisit, u32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VisitMode {
    Fuel,
    Mission,
    Full,
}

pub fn visit_task_forces<M: Memory>(
    memory: &M,
    base: usize,
    countries: &ccountry::Reader<'_, M>,
    visit: impl FnMut(Visit) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    visit_task_forces_inner(
        memory,
        base,
        countries,
        VisitMode::Full,
        |_| false,
        |_| (),
        |_| (),
        visit,
    )
}

pub fn visit_mission_task_forces<M: Memory>(
    memory: &M,
    base: usize,
    countries: &ccountry::Reader<'_, M>,
    visit: impl FnMut(Visit) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    visit_task_forces_inner(
        memory,
        base,
        countries,
        VisitMode::Mission,
        |_| false,
        |_| (),
        |_| (),
        visit,
    )
}

pub fn visit_fuel_task_forces<M: Memory>(
    memory: &M,
    base: usize,
    countries: &ccountry::Reader<'_, M>,
    visit: impl FnMut(Visit) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    visit_task_forces_inner(
        memory,
        base,
        countries,
        VisitMode::Fuel,
        |_| false,
        |_| (),
        |_| (),
        visit,
    )
}

fn visit_task_forces_inner<M: Memory>(
    memory: &M,
    base: usize,
    countries: &ccountry::Reader<'_, M>,
    mode: VisitMode,
    mut select_page: impl FnMut(&[usize]) -> bool,
    mut select: impl FnMut(usize),
    mut fleets_before: impl FnMut(&[usize]),
    mut visit: impl FnMut(Visit) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    let body_fields = mode != VisitMode::Fuel;
    let emit_fleet_details = mode == VisitMode::Full;
    let fleet_vtable = engine_sites::at(base, VTABLE_RVA)
        .ok_or("module address overflow")? as u64;
    let primary = engine_sites::at(base, ctask_force::VTABLE_RVA)
        .ok_or("module address overflow")? as u64;
    let secondary = engine_sites::at(base, ctask_force::SECONDARY_VTABLE_RVA)
        .ok_or("module address overflow")? as u64;
    let fleet_fields = packed_fields([
        (0, 8),
        (HANDLE, 8),
        (OWNER, 8),
        (TASK_FORCES, 16),
        (LEADER, 8),
        (COLOR_COMPONENTS, 16),
        (MISSION_REGIONS, 16),
    ]);
    let (fleet_field_count, fleet_stride) = match mode {
        VisitMode::Fuel => (4, 40),
        VisitMode::Mission => (5, 48),
        VisitMode::Full => (7, 80),
    };
    let fleet_layout = RecordLayout::new(&fleet_fields[..fleet_field_count], fleet_stride)
        .expect("fleet identity layout");
    let task_fields = packed_fields([
        (0, 8),
        (ctask_force::SECONDARY_BASE, 8),
        (crate::cunit::HANDLE, 8),
        (ctask_force::FLEET, 8),
        (ctask_force::MISSION, 4),
    ]);
    let task_layout = RecordLayout::new(
        &task_fields[..if body_fields { 5 } else { 4 }],
        if body_fields { 36 } else { 32 },
    )
    .expect("task force identity layout");
    let task_stride = if body_fields { 36 } else { 32 };
    let task_field_count = if body_fields { 5 } else { 4 };
    let mut fleet_buf = [0_u8; 64 * 80];
    let mut task_buf = [0_u8; 64 * 36];
    let country_fleet_fields = packed_fields([(ccountry::FLEETS, 16)]);
    let country_fleet_layout =
        RecordLayout::new(&country_fleet_fields, 16).expect("country fleets layout");
    let mut country_fleet_buf = [0_u8; 64 * 16];
    let mut country_ptrs = [0_usize; 64];
    let empty_country = engine_native_memory::country_identity::Country {
        pointer: 0,
        canonical_slot: 0,
        id: 0,
    };
    let mut country_batch = [empty_country; 64];
    #[derive(Clone, Copy)]
    struct ParsedFleet {
        country: engine_native_memory::country_identity::Country,
        fleet: usize,
        fleet_handle: u64,
        tasks: Array,
        leader: u64,
        colour_and_regions: Option<([u32; 4], Array)>,
    }
    let check_offset = if body_fields {
        ctask_force::MISSION
    } else {
        ctask_force::FLEET
    };
    let visit_tasks_seq = |memory: &M,
                           parsed: ParsedFleet,
                           task_buf: &mut [u8; 64 * 36],
                           select_page: &mut dyn FnMut(&[usize]) -> bool,
                           select: &mut dyn FnMut(usize),
                           visit: &mut dyn FnMut(Visit) -> Result<(), &'static str>|
     -> Result<(), &'static str> {
        visit(Visit::Fleet {
            country: parsed.country,
            fleet: parsed.fleet,
            handle: parsed.fleet_handle,
            tasks: parsed.tasks,
            colour_and_regions: parsed.colour_and_regions,
        })?;
        engine_native_memory::cpdx_array::pointer_pages(
            memory,
            parsed.tasks,
            "task force pointer unreadable or null",
            |first, page| {
                let tasks_valid = page
                    .iter()
                    .all(|&task| task != 0 && task.checked_add(check_offset).is_some());
                let page_gathered = tasks_valid && select_page(page);
                let task_batch_copied = if !page_gathered && tasks_valid && page.len() <= 64 {
                    Some(memory.copy_records(
                        RecordSources::Pointers(page),
                        &task_layout,
                        &mut task_buf[..page.len() * task_stride],
                    ))
                } else {
                    None
                };
                for (offset, &task) in page.iter().enumerate() {
                    if !page_gathered
                        && let Some(&next) = page.get(offset + 1)
                        && emit_fleet_details
                    {
                        for (at, len) in ctask_force::TASK_FIELDS {
                            engine_native_memory::prefetch::span(next.wrapping_add(at), len);
                        }
                    }
                    let (id, kind) = if page_gathered {
                        select(task);
                        let p = read::<u64>(memory, task);
                        let s = read::<u64>(memory, task + ctask_force::SECONDARY_BASE);
                        if p != Some(primary) || s != Some(secondary) {
                            return Err("task force vtable mismatch");
                        }
                        let id = read::<u64>(memory, task + crate::cunit::HANDLE)
                            .ok_or("task force handle unreadable")?;
                        if id == 0 {
                            return Err("non-null task force has null handle");
                        }
                        if read::<u64>(memory, task + ctask_force::FLEET)
                            != Some(parsed.fleet as u64)
                        {
                            return Err("task force parent differs from fleet roster");
                        }
                        let kind = if body_fields {
                            read::<u32>(memory, task + ctask_force::MISSION)
                                .ok_or("task force mission unreadable")?
                        } else {
                            0
                        };
                        (id, kind)
                    } else {
                        let mut single_bytes = [0; 36];
                        let (rec, copied) = if let Some(total_copied) = task_batch_copied {
                            let complete_tasks = total_copied / task_field_count;
                            let copied = if offset < complete_tasks {
                                task_field_count
                            } else if offset == complete_tasks {
                                total_copied % task_field_count
                            } else {
                                0
                            };
                            (
                                &task_buf[offset * task_stride..(offset + 1) * task_stride],
                                copied,
                            )
                        } else {
                            if task == 0 {
                                return Err("task force pointer unreadable or null");
                            }
                            task.checked_add(check_offset)
                                .ok_or("task force address overflow")?;
                            let copied = memory.copy_records(
                                RecordSources::Pointers(&[task]),
                                &task_layout,
                                &mut single_bytes[..task_stride],
                            );
                            (&single_bytes[..task_stride], copied)
                        };
                        let value =
                            |at| u64::from_le_bytes(rec[at..at + 8].try_into().unwrap());
                        if copied < 2 || value(0) != primary || value(8) != secondary {
                            return Err("task force vtable mismatch");
                        }
                        if copied < 3 {
                            return Err("task force handle unreadable");
                        }
                        let id = value(16);
                        if id == 0 {
                            return Err("non-null task force has null handle");
                        }
                        if copied < 4 || value(24) != parsed.fleet as u64 {
                            return Err("task force parent differs from fleet roster");
                        }
                        if body_fields && copied < 5 {
                            return Err("task force mission unreadable");
                        }
                        let kind = if body_fields {
                            u32::from_le_bytes(rec[32..36].try_into().unwrap())
                        } else {
                            0
                        };
                        select(task);
                        (id, kind)
                    };
                    visit(Visit::TaskForce(
                        TaskForceVisit {
                            country: parsed.country,
                            task,
                            id,
                            fleet: parsed.fleet,
                            fleet_handle: parsed.fleet_handle,
                            leader: parsed.leader,
                            kind,
                        },
                        first + offset as u32,
                    ))?;
                }
                Ok(())
            },
        )
    };
    let flush_task_chunk = |memory: &M,
                            parsed_fleets: &[ParsedFleet],
                            fleet_tf_ranges: &[(usize, usize)],
                            tf_ptrs: &[usize],
                            task_buf: &mut [u8; 64 * 36],
                            select_page: &mut dyn FnMut(&[usize]) -> bool,
                            select: &mut dyn FnMut(usize),
                            visit: &mut dyn FnMut(Visit) -> Result<(), &'static str>|
     -> Result<(), &'static str> {
        let tf_len = tf_ptrs.len();
        let page_gathered = tf_len > 0 && select_page(tf_ptrs);
        let task_batch_copied = if tf_len > 0 && !page_gathered {
            Some(memory.copy_records(
                RecordSources::Pointers(tf_ptrs),
                &task_layout,
                &mut task_buf[..tf_len * task_stride],
            ))
        } else {
            None
        };
        for (&parsed, &(t_start, t_count)) in parsed_fleets.iter().zip(fleet_tf_ranges.iter()) {
            visit(Visit::Fleet {
                country: parsed.country,
                fleet: parsed.fleet,
                handle: parsed.fleet_handle,
                tasks: parsed.tasks,
                colour_and_regions: parsed.colour_and_regions,
            })?;
            for offset in 0..t_count {
                let idx = t_start + offset;
                let task = tf_ptrs[idx];
                let (id, kind) = if page_gathered {
                    select(task);
                    let p = read::<u64>(memory, task);
                    let s = read::<u64>(memory, task + ctask_force::SECONDARY_BASE);
                    if p != Some(primary) || s != Some(secondary) {
                        return Err("task force vtable mismatch");
                    }
                    let id = read::<u64>(memory, task + crate::cunit::HANDLE)
                        .ok_or("task force handle unreadable")?;
                    if id == 0 {
                        return Err("non-null task force has null handle");
                    }
                    if read::<u64>(memory, task + ctask_force::FLEET) != Some(parsed.fleet as u64) {
                        return Err("task force parent differs from fleet roster");
                    }
                    let kind = if body_fields {
                        read::<u32>(memory, task + ctask_force::MISSION)
                            .ok_or("task force mission unreadable")?
                    } else {
                        0
                    };
                    (id, kind)
                } else {
                    let total_copied = task_batch_copied.unwrap_or(0);
                    let complete_tasks = total_copied / task_field_count;
                    let copied = if idx < complete_tasks {
                        task_field_count
                    } else if idx == complete_tasks {
                        total_copied % task_field_count
                    } else {
                        0
                    };
                    let rec = &task_buf[idx * task_stride..(idx + 1) * task_stride];
                    let value = |at| u64::from_le_bytes(rec[at..at + 8].try_into().unwrap());
                    if copied < 2 || value(0) != primary || value(8) != secondary {
                        return Err("task force vtable mismatch");
                    }
                    if copied < 3 {
                        return Err("task force handle unreadable");
                    }
                    let id = value(16);
                    if id == 0 {
                        return Err("non-null task force has null handle");
                    }
                    if copied < 4 || value(24) != parsed.fleet as u64 {
                        return Err("task force parent differs from fleet roster");
                    }
                    if body_fields && copied < 5 {
                        return Err("task force mission unreadable");
                    }
                    let kind = if body_fields {
                        u32::from_le_bytes(rec[32..36].try_into().unwrap())
                    } else {
                        0
                    };
                    select(task);
                    (id, kind)
                };
                visit(Visit::TaskForce(
                    TaskForceVisit {
                        country: parsed.country,
                        task,
                        id,
                        fleet: parsed.fleet,
                        fleet_handle: parsed.fleet_handle,
                        leader: parsed.leader,
                        kind,
                    },
                    offset as u32,
                ))?;
            }
        }
        Ok(())
    };
    let flush_fleet_batch = |memory: &M,
                             countries_in: &[engine_native_memory::country_identity::Country],
                             fleet_ptrs: &[usize],
                             fleet_buf: &mut [u8; 64 * 80],
                             task_buf: &mut [u8; 64 * 36],
                             select_page: &mut dyn FnMut(&[usize]) -> bool,
                             select: &mut dyn FnMut(usize),
                             fleets_before: &mut dyn FnMut(&[usize]),
                             visit: &mut dyn FnMut(Visit) -> Result<(), &'static str>|
     -> Result<(), &'static str> {
        let n = fleet_ptrs.len();
        if n == 0 {
            return Ok(());
        }
        fleets_before(fleet_ptrs);
        let total_copied = memory.copy_records(
            RecordSources::Pointers(fleet_ptrs),
            &fleet_layout,
            &mut fleet_buf[..n * fleet_stride],
        );
        let complete_fleets = total_copied / fleet_field_count;
        let mut parsed_fleets = [ParsedFleet {
            country: empty_country,
            fleet: 0,
            fleet_handle: 0,
            tasks: Array::default(),
            leader: 0,
            colour_and_regions: None,
        }; 64];
        let mut valid_count = 0_usize;
        let mut first_err: Option<&'static str> = None;
        for i in 0..n {
            let country = countries_in[i];
            let fleet = fleet_ptrs[i];
            let copied = if i < complete_fleets {
                fleet_field_count
            } else if i == complete_fleets {
                total_copied % fleet_field_count
            } else {
                0
            };
            let rec = &fleet_buf[i * fleet_stride..(i + 1) * fleet_stride];
            let value = |at| u64::from_le_bytes(rec[at..at + 8].try_into().unwrap());
            let parsed = (|| -> Result<ParsedFleet, &'static str> {
                if copied < 1 || value(0) != fleet_vtable {
                    return Err("fleet vtable mismatch");
                }
                if copied < 2 {
                    return Err("fleet handle unreadable");
                }
                let fleet_handle = value(8);
                if fleet_handle == 0 {
                    return Err("non-null fleet has null handle");
                }
                if copied < 3 || value(16) != country.pointer as u64 {
                    return Err("fleet owner differs from country roster");
                }
                if copied < 4 {
                    return Err("task force roster unreadable or invalid");
                }
                let tasks = Array::from_header(rec[24..40].try_into().unwrap(), 8)
                    .ok_or("task force roster unreadable or invalid")?;
                if body_fields && copied < 5 {
                    return Err("fleet leader unreadable");
                }
                let leader = if body_fields { value(40) } else { 0 };
                let colour_and_regions = (emit_fleet_details && copied >= 7)
                    .then(|| {
                        Array::from_header(rec[64..80].try_into().unwrap(), 8).map(|regions| {
                            let rgba = std::array::from_fn(|k| {
                                u32::from_le_bytes(
                                    rec[48 + k * 4..48 + k * 4 + 4].try_into().unwrap(),
                                )
                            });
                            (rgba, regions)
                        })
                    })
                    .flatten();
                Ok(ParsedFleet {
                    country,
                    fleet,
                    fleet_handle,
                    tasks,
                    leader,
                    colour_and_regions,
                })
            })();
            match parsed {
                Ok(p) => {
                    parsed_fleets[valid_count] = p;
                    valid_count += 1;
                }
                Err(err) => {
                    first_err = Some(err);
                    break;
                }
            }
        }
        let mut tf_ptrs = [0_usize; 64];
        let mut tf_raw = [0_u8; 64 * 8];
        let mut fleet_tf_ranges = [(0_usize, 0_usize); 64];
        let mut tf_len = 0_usize;
        let mut chunk_start = 0_usize;
        for fi in 0..valid_count {
            let count = parsed_fleets[fi].tasks.count as usize;
            if count == 0 {
                fleet_tf_ranges[fi] = (tf_len, 0);
                continue;
            }
            if count <= 64 {
                if tf_len + count > 64 {
                    flush_task_chunk(
                        memory,
                        &parsed_fleets[chunk_start..fi],
                        &fleet_tf_ranges[chunk_start..fi],
                        &tf_ptrs[..tf_len],
                        task_buf,
                        select_page,
                        select,
                        visit,
                    )?;
                    chunk_start = fi;
                    tf_len = 0;
                }
                let byte_len = count * 8;
                let mut ok = parsed_fleets[fi]
                    .tasks
                    .element(0, 8)
                    .is_some_and(|addr| {
                        engine_native_memory::read_slice(memory, addr, &mut tf_raw[..byte_len])
                    });
                if ok {
                    for (k, chunk) in tf_raw[..byte_len].chunks_exact(8).enumerate() {
                        let ptr = usize::try_from(u64::from_le_bytes(chunk.try_into().unwrap()))
                            .unwrap_or(0);
                        if ptr == 0 || ptr.checked_add(check_offset).is_none() {
                            ok = false;
                            break;
                        }
                        tf_ptrs[tf_len + k] = ptr;
                    }
                }
                if ok {
                    fleet_tf_ranges[fi] = (tf_len, count);
                    tf_len += count;
                    continue;
                }
            }
            if chunk_start < fi {
                flush_task_chunk(
                    memory,
                    &parsed_fleets[chunk_start..fi],
                    &fleet_tf_ranges[chunk_start..fi],
                    &tf_ptrs[..tf_len],
                    task_buf,
                    select_page,
                    select,
                    visit,
                )?;
                tf_len = 0;
            }
            visit_tasks_seq(memory, parsed_fleets[fi], task_buf, select_page, select, visit)?;
            chunk_start = fi + 1;
        }
        if chunk_start < valid_count {
            flush_task_chunk(
                memory,
                &parsed_fleets[chunk_start..valid_count],
                &fleet_tf_ranges[chunk_start..valid_count],
                &tf_ptrs[..tf_len],
                task_buf,
                select_page,
                select,
                visit,
            )?;
        }
        if let Some(err) = first_err {
            return Err(err);
        }
        Ok(())
    };
    let mut pending_countries = [empty_country; 64];
    let mut pending_fleet_ptrs = [0_usize; 64];
    let mut pending_fleet_len = 0_usize;
    let mut fleet_ptr_raw = [0_u8; 64 * 8];
    let mut found = false;
    let total_slots = countries.count();
    let mut slot = 1_u32;
    while slot < total_slots {
        let mut batch_len = 0_usize;
        while slot < total_slots && batch_len < 64 {
            let current = slot;
            slot += 1;
            let Some(country) = countries.at(current)? else {
                continue;
            };
            found = true;
            country_ptrs[batch_len] = country.pointer;
            country_batch[batch_len] = country;
            batch_len += 1;
        }
        if batch_len == 0 {
            continue;
        }
        let copied = memory.copy_records(
            RecordSources::Pointers(&country_ptrs[..batch_len]),
            &country_fleet_layout,
            &mut country_fleet_buf[..batch_len * 16],
        );
        for batch_i in 0..batch_len {
            let country = country_batch[batch_i];
            let fleets = if batch_i < copied {
                Array::from_header(
                    country_fleet_buf[batch_i * 16..(batch_i + 1) * 16]
                        .try_into()
                        .unwrap(),
                    8,
                )
            } else {
                country
                    .pointer
                    .checked_add(ccountry::FLEETS)
                    .and_then(|p| Array::read(memory, p, 8))
            }
            .ok_or("fleet roster unreadable or invalid")?;
            if fleets.count == 0 {
                continue;
            }
            let count = fleets.count as usize;
            if count <= 64 {
                if pending_fleet_len + count > 64 {
                    flush_fleet_batch(
                        memory,
                        &pending_countries[..pending_fleet_len],
                        &pending_fleet_ptrs[..pending_fleet_len],
                        &mut fleet_buf,
                        &mut task_buf,
                        &mut select_page,
                        &mut select,
                        &mut fleets_before,
                        &mut visit,
                    )?;
                    pending_fleet_len = 0;
                }
                let byte_len = count * 8;
                let mut ok = fleets.element(0, 8).is_some_and(|addr| {
                    engine_native_memory::read_slice(memory, addr, &mut fleet_ptr_raw[..byte_len])
                });
                if ok {
                    for (k, chunk) in fleet_ptr_raw[..byte_len].chunks_exact(8).enumerate() {
                        let ptr = usize::try_from(u64::from_le_bytes(chunk.try_into().unwrap()))
                            .unwrap_or(0);
                        if ptr == 0 || ptr.checked_add(TASK_FORCES).is_none() {
                            ok = false;
                            break;
                        }
                        pending_countries[pending_fleet_len + k] = country;
                        pending_fleet_ptrs[pending_fleet_len + k] = ptr;
                    }
                }
                if ok {
                    pending_fleet_len += count;
                    continue;
                }
            }
            if pending_fleet_len > 0 {
                flush_fleet_batch(
                    memory,
                    &pending_countries[..pending_fleet_len],
                    &pending_fleet_ptrs[..pending_fleet_len],
                    &mut fleet_buf,
                    &mut task_buf,
                    &mut select_page,
                    &mut select,
                    &mut fleets_before,
                    &mut visit,
                )?;
                pending_fleet_len = 0;
            }
            engine_native_memory::cpdx_array::pointer_pages(
                memory,
                fleets,
                "fleet roster pointer unreadable or null",
                |_, fleet_page| {
                    let fleets_valid = fleet_page
                        .iter()
                        .all(|&fleet| fleet != 0 && fleet.checked_add(TASK_FORCES).is_some());
                    if fleets_valid && fleet_page.len() <= 64 {
                        let c = [country; 64];
                        return flush_fleet_batch(
                            memory,
                            &c[..fleet_page.len()],
                            fleet_page,
                            &mut fleet_buf,
                            &mut task_buf,
                            &mut select_page,
                            &mut select,
                            &mut fleets_before,
                            &mut visit,
                        );
                    }
                    for &fleet in fleet_page {
                        if fleet == 0 {
                            return Err("fleet roster pointer unreadable or null");
                        }
                        fleet
                            .checked_add(TASK_FORCES)
                            .ok_or("fleet address overflow")?;
                        flush_fleet_batch(
                            memory,
                            &[country],
                            &[fleet],
                            &mut fleet_buf,
                            &mut task_buf,
                            &mut select_page,
                            &mut select,
                            &mut fleets_before,
                            &mut visit,
                        )?;
                    }
                    Ok(())
                },
            )?;
        }
    }
    if pending_fleet_len > 0 {
        flush_fleet_batch(
            memory,
            &pending_countries[..pending_fleet_len],
            &pending_fleet_ptrs[..pending_fleet_len],
            &mut fleet_buf,
            &mut task_buf,
            &mut select_page,
            &mut select,
            &mut fleets_before,
            &mut visit,
        )?;
    }
    if !found {
        return Err("country table has no readable countries");
    }
    Ok(())
}

pub fn walk_counter_inputs(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    fleets: &mut Vec<CounterRow>,
    rosters: &mut Vec<u64>,
    task_forces: &mut Vec<ctask_force::CounterRow>,
    visit: impl FnMut(usize, u64),
) -> CounterWalk {
    walk_counter_inputs_with_names(
        memory,
        base,
        game_state,
        fleets,
        rosters,
        (task_forces, None),
        visit,
    )
}

pub fn walk_counter_inputs_with_names(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    fleets: &mut Vec<CounterRow>,
    rosters: &mut Vec<u64>,
    (task_forces, names): (
        &mut Vec<ctask_force::CounterRow>,
        Option<&mut crate::cname_group_member::Names<'_>>,
    ),
    visit: impl FnMut(usize, u64),
) -> CounterWalk {
    walk_counter_inputs_with_tooltips(
        memory,
        base,
        game_state,
        fleets,
        rosters,
        (task_forces, names, None),
        visit,
    )
}

pub fn walk_counter_inputs_with_tooltips(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    fleets: &mut Vec<CounterRow>,
    rosters: &mut Vec<u64>,
    (task_forces, names, supply): (
        &mut Vec<ctask_force::CounterRow>,
        Option<&mut crate::cname_group_member::Names<'_>>,
        Option<&mut ctask_force::SupplyOrigins<'_>>,
    ),
    visit: impl FnMut(usize, u64),
) -> CounterWalk {
    walk_counter_inputs_with_port(
        memory,
        base,
        game_state,
        fleets,
        rosters,
        (task_forces, names, supply, None),
        visit,
    )
}

type PortCounterBuffers<'rows, 'names, 'bytes, 'supply, 'origins, 'port, 'sources, M> = (
    engine_native_memory::walk::Buffer<'rows, ctask_force::CounterRow>,
    Option<&'names mut crate::cname_group_member::Names<'bytes>>,
    Option<&'supply mut ctask_force::SupplyOrigins<'origins>>,
    Option<&'port mut ctask_force::port_mission::Collector<'sources, M>>,
);

type PortCounterInputs<'rows, 'names, 'bytes, 'supply, 'origins, 'port, 'sources, M> = (
    &'rows mut Vec<ctask_force::CounterRow>,
    Option<&'names mut crate::cname_group_member::Names<'bytes>>,
    Option<&'supply mut ctask_force::SupplyOrigins<'origins>>,
    Option<&'port mut ctask_force::port_mission::Collector<'sources, M>>,
);

pub fn walk_counter_inputs_with_port<M: Memory>(
    memory: &M,
    base: usize,
    game_state: usize,
    fleets: &mut Vec<CounterRow>,
    rosters: &mut Vec<u64>,
    inputs: PortCounterInputs<'_, '_, '_, '_, '_, '_, '_, M>,
    visit: impl FnMut(usize, u64),
) -> CounterWalk {
    walk_counter_inputs_with_port_observed(
        memory,
        base,
        game_state,
        fleets,
        rosters,
        inputs,
        visit,
        |_, _, _| {},
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "the fleets and rosters are caller-owned, the port inputs are grouped, and the visit and observe callbacks belong to the caller"
)]
pub fn walk_counter_inputs_with_port_observed<M: Memory>(
    memory: &M,
    base: usize,
    game_state: usize,
    fleets: &mut Vec<CounterRow>,
    rosters: &mut Vec<u64>,
    inputs: PortCounterInputs<'_, '_, '_, '_, '_, '_, '_, M>,
    visit: impl FnMut(usize, u64),
    observe: impl FnMut(usize, u64, Option<Result<ctask_force::CounterRow, &'static str>>),
) -> CounterWalk {
    walk_counter_inputs_with_port_and_fleet_observed(
        memory,
        base,
        game_state,
        fleets,
        rosters,
        inputs,
        (|_: usize| (), visit),
        observe,
        |_| (),
        |_, _, _, _| {},
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "the fleets and rosters are caller-owned, the port inputs are grouped, and each callback belongs to the caller"
)]
pub fn walk_counter_inputs_with_port_and_fleet_observed<M: Memory, T>(
    memory: &M,
    base: usize,
    game_state: usize,
    fleets: &mut Vec<CounterRow>,
    rosters: &mut Vec<u64>,
    (task_forces, names, supply, port): PortCounterInputs<'_, '_, '_, '_, '_, '_, '_, M>,
    (select, visit): (impl FnMut(usize), impl FnMut(usize, u64)),
    observe: impl FnMut(usize, u64, Option<Result<ctask_force::CounterRow, &'static str>>),
    fleet_regions_before: impl FnMut(usize) -> T,
    fleet_regions: impl FnMut(usize, u64, Array, T),
) -> CounterWalk {
    walk_counter_inputs_with_port_fleet_and_page_observed(
        memory,
        base,
        game_state,
        fleets,
        rosters,
        (task_forces, names, supply, port),
        (|_: &[usize]| false, select, visit),
        observe,
        fleet_regions_before,
        fleet_regions,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "the fleets and rosters are caller-owned, the port inputs are grouped, and each callback belongs to the caller"
)]
pub fn walk_counter_inputs_with_port_fleet_and_page_observed<M: Memory, T>(
    memory: &M,
    base: usize,
    game_state: usize,
    fleets: &mut Vec<CounterRow>,
    rosters: &mut Vec<u64>,
    (task_forces, names, supply, port): PortCounterInputs<'_, '_, '_, '_, '_, '_, '_, M>,
    (select_page, select, visit): (impl FnMut(&[usize]) -> bool, impl FnMut(usize), impl FnMut(usize, u64)),
    observe: impl FnMut(usize, u64, Option<Result<ctask_force::CounterRow, &'static str>>),
    fleet_regions_before: impl FnMut(usize) -> T,
    fleet_regions: impl FnMut(usize, u64, Array, T),
) -> CounterWalk {
    walk_counter_buffers_with_port_observed(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(fleets),
        engine_native_memory::walk::Buffer::Growing(rosters),
        (
            engine_native_memory::walk::Buffer::Growing(task_forces),
            names,
            supply,
            port,
        ),
        (select_page, select, visit),
        observe,
        fleet_regions_before,
        fleet_regions,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "the fleet and roster buffers are caller-owned, the port buffers are grouped, and each callback belongs to the caller"
)]
fn walk_counter_buffers_with_port_observed<M: Memory, T>(
    memory: &M,
    base: usize,
    game_state: usize,
    fleets: engine_native_memory::walk::Buffer<'_, CounterRow>,
    mut rosters: engine_native_memory::walk::Buffer<'_, u64>,
    (task_forces, mut names, mut supply, mut port): PortCounterBuffers<
        '_,
        '_,
        '_,
        '_,
        '_,
        '_,
        '_,
        M,
    >,
    (mut select_page, mut select, mut visit): (
        impl FnMut(&[usize]) -> bool,
        impl FnMut(usize),
        impl FnMut(usize, u64),
    ),
    mut observe: impl FnMut(usize, u64, Option<Result<ctask_force::CounterRow, &'static str>>),
    mut fleet_regions_before: impl FnMut(usize) -> T,
    mut fleet_regions: impl FnMut(usize, u64, Array, T),
) -> CounterWalk {
    let mut roster_len = 0usize;
    let mut roster_required = 0_usize;
    let result = (|| {
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        let mut fleet_output = Output::from_buffer(fleets);
        let mut task_output = Output::from_buffer(task_forces);
        let mut keep = false;
        let mut task_count = 0;
        let mut cached_fleet_extra: Option<([u32; 4], Array)> = None;
        let region_tokens = std::cell::RefCell::new((
            std::array::from_fn::<Option<(usize, T)>, 64, _>(|_| None),
            &mut fleet_regions_before,
        ));
        let take_tokens = |page: &[usize]| {
            let (tokens, before) = &mut *region_tokens.borrow_mut();
            for (token, &fleet) in tokens.iter_mut().zip(page) {
                *token = Some((fleet, before(fleet)));
            }
        };
        visit_task_forces_inner(memory, base, &countries, VisitMode::Full, &mut select_page, &mut select, take_tokens, |event| {
            let finished = match event {
                Visit::Fleet {
                    fleet,
                    handle,
                    tasks,
                    colour_and_regions,
                    ..
                } => {
                    cached_fleet_extra = colour_and_regions;
                    roster_required = roster_required
                        .checked_add(tasks.count as usize)
                        .ok_or("fleet roster demand overflow")?;
                    keep = fleet_output.needs_row()?
                        && rosters.ensure(
                            roster_len
                                .checked_add(tasks.count as usize)
                                .ok_or("fleet roster sizing overflow")?,
                        )?;
                    if !keep && fleet_output.len < fleet_output.rows.len() {
                        fleet_output.unread = fleet_output
                            .unread
                            .checked_add(1)
                            .ok_or("naval unread row count overflow")?;
                    }
                    task_count = tasks.count;
                    (task_count == 0).then_some((fleet, handle))
                }
                Visit::TaskForce(task, index) => {
                    visit(task.task, task.id);
                    if keep {
                        rosters[roster_len + index as usize] = task.id;
                    }
                    if task_output.needs_row()? {
                        let row = ctask_force::read_counter_inputs(
                            memory, base, game_state, task.task, task.id,
                        )
                        .map(|mut row| {
                            if let Some(names) = names.as_deref_mut() {
                                row.name = ctask_force::cached_name(
                                    memory, base, task.task, task.id, names,
                                )
                                .ok()
                                .flatten();
                                if let Some((start, len)) = row.name {
                                    names.len = start + len;
                                }
                            }
                            if let Some(supply) = supply.as_deref_mut() {
                                row.supply_origins_start = supply.len;
                                match engine_native_parts::cunit_supply_inputs::capture_buffer(
                                    memory,
                                    task.task,
                                    supply.origins.suffix(supply.len),
                                ) {
                                    Ok(inputs) => {
                                        let demand = match inputs.origins_len {
                                            Ok(len) => {
                                                supply.len += len;
                                                len
                                            }
                                            Err(engine_native_parts::cunit_supply_inputs::Failure::OriginsCapacity { required }) => required,
                                            Err(_) => 0,
                                        };
                                        supply.required = supply.required.saturating_add(demand);
                                        row.supply_failure = inputs.origins_len.err();
                                        row.supply = Some(inputs);
                                    }
                                    Err(reason) => row.supply_failure = Some(reason),
                                }
                            }
                            if let Some(port) = port.as_deref_mut() {
                                row.port_mission = Some(port.capture(task.task, task.kind, &row));
                            }
                            row
                        });
                        observe(task.task, task.id, Some(row));
                        task_output.push(row);
                    } else {
                        observe(task.task, task.id, None);
                    }
                    (index + 1 == task_count).then_some((task.fleet, task.fleet_handle))
                }
            };
            if let Some((fleet, id)) = finished.filter(|_| keep) {
                let region_token = {
                    let (tokens, before) = &mut *region_tokens.borrow_mut();
                    tokens
                        .iter_mut()
                        .find_map(|token| token.take_if(|(at, _)| *at == fleet))
                        .map_or_else(|| before(fleet), |(_, token)| token)
                };
                let (rgba, regions) = if let Some((rgba, regions)) = cached_fleet_extra.take() {
                    (rgba, regions)
                } else {
                    let at = |offset| fleet.checked_add(offset).ok_or("fleet address overflow");
                    let mut colour = [0_u8; 16];
                    let mut regions_raw = [0_u8; 16];
                    let copied = memory.copy_scattered(
                        [at(COLOR_COMPONENTS)?, at(MISSION_REGIONS)?],
                        &mut [&mut colour, &mut regions_raw],
                    );
                    if copied < 1 {
                        return Err("fleet colour unreadable");
                    }
                    let regions = (copied == 2)
                        .then(|| Array::from_header(regions_raw, 8))
                        .flatten()
                        .ok_or("fleet mission regions invalid")?;
                    let rgba = std::array::from_fn(|n| {
                        u32::from_le_bytes(colour[n * 4..n * 4 + 4].try_into().unwrap())
                    });
                    (rgba, regions)
                };
                fleet_regions(fleet, id, regions, region_token);
                fleet_output.push(Ok(CounterRow {
                    id,
                    rgba,
                    mission_region_count: regions.count as i32,
                    start: roster_len,
                    len: task_count as usize,
                }));
                roster_len += task_count as usize;
            }
            Ok(())
        })?;
        Ok((fleet_output.finish(), task_output.finish()))
    })();
    match result {
        Ok((fleets, task_forces)) => CounterWalk {
            fleets,
            task_forces,
            roster_len,
            roster_required,
        },
        Err(reason) => CounterWalk {
            fleets: Outcome::Unavailable { reason },
            task_forces: Outcome::Unavailable { reason },
            roster_len: 0,
            roster_required,
        },
    }
}

#[cfg(test)]
mod tests;

pub fn read_mission_regions(
    memory: &impl Memory,
    base: usize,
    regions: Array,
) -> Result<Vec<u32>, &'static str> {
    let mut output = engine_allocation::vec(regions.count as usize)
        .map_err(|_| "fleet region allocation failed")?;
    for index in 0..regions.count {
        let pointer = regions
            .element(index, 8)
            .and_then(|at| read::<u64>(memory, at))
            .ok_or("fleet mission region pointer unreadable")?;
        let id = engine_native_parts::cstrategic_region::id(memory, base, pointer as usize)?
            .ok_or("fleet mission region is null")?;
        output.push(id);
    }
    output.sort_unstable();
    Ok(output)
}

#[derive(Clone, Copy, Debug)]
pub enum CensusVisit {
    Country(engine_native_memory::country_identity::Country),
    Fleet { pointer: usize, handle: u64 },
    TaskForce { pointer: usize, handle: u64 },
    TaskForceFields(cship::TaskForceFields),
}
