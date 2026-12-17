
use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    memory::{RecordField, RecordLayout, RecordSources},
    walk::{Buffer, Outcome},
};
use engine_native::ccountry;
use crate::{
    nproject_cprogram_status,
    nproject_cproject_pool,
    nproject_cproject_state_machine::{self as machine, State},
    nproject_sproject_history as history,
};
use engine_sites::Rva;

pub const VTABLE_RVA: Rva = Rva(0x029f_f400);
pub const REFERENCE_TYPE: u32 = 86;
pub const POOL_STRIDE: usize = 0x1c0;
pub const TYPE: usize = 0x08;
pub const ID: usize = 0x0c;
pub const DEFINITION_HANDLE: usize = 0x18;
pub const OWNER: usize = 0x1c;
pub const STATE_MACHINE: usize = 0x28;
pub const PROGRAM_REFERENCE_TYPE: usize = 0x60;
pub const HISTORY: usize = 0x68;
pub const HISTORY_CAPACITY: usize = 0x70;
pub const HISTORY_COUNT: usize = 0x74;
pub const STARTED: usize = 0x1bc;
pub const COMPLETED: usize = 0x1bd;
pub const VARIABLES: usize = 0x138;
pub const PENDING_REWARD: usize = 0x190;
pub const REWARD_TOKEN: usize = 0x08;
pub const REWARD_VTABLE_RVA: Rva = Rva(0x2799268);
const DEFINITION_DATA: usize = 0x20;
const TEMPLATE_DATA: usize = 0x18;
const TEMPLATE_VTABLE_RVA: Rva = Rva(0x29b_dee8);
const TEMPLATE_REWARDS: usize = 0x358;

pub fn pending_reward_ordinal(
    memory: &impl Memory,
    base: usize,
    project: usize,
    pending: usize,
) -> Result<u32, &'static str> {
    let definition = project
        .checked_add(DEFINITION_DATA)
        .and_then(|at| engine_native_memory::read::<u64>(memory, at))
        .and_then(|pointer| usize::try_from(pointer).ok())
        .filter(|pointer| *pointer != 0)
        .ok_or("pending reward template unreadable")?;
    let template = definition
        .checked_sub(TEMPLATE_DATA)
        .ok_or("pending reward template address invalid")?;
    let expected = engine_sites::at(base, TEMPLATE_VTABLE_RVA)
        .ok_or("pending reward template identity mismatch")?;
    if engine_native_memory::read::<u64>(memory, template) != Some(expected as u64) {
        return Err("pending reward template identity mismatch");
    }
    let rewards = definition
        .checked_add(TEMPLATE_REWARDS)
        .and_then(|at| Array::read(memory, at, 16))
        .ok_or("pending reward template roster invalid")?;
    for ordinal in 0..rewards.count {
        let address = rewards
            .element(ordinal, 16)
            .ok_or("pending reward template occurrence invalid")?;
        let pointer = engine_native_memory::read::<u64>(memory, address)
            .ok_or("pending reward template occurrence unreadable")?;
        if pointer == pending as u64 {
            return Ok(ordinal);
        }
    }
    Err("pending reward object is absent from its template")
}

const BATCH: usize = 64;
const HEADER_LEN: usize = HISTORY_COUNT + 4;
const RECORD_SIZE: usize = HEADER_LEN + 2;
const PROJECT_FIELDS: [RecordField; 2] = [
    RecordField {
        source_offset: 0,
        destination_offset: 0,
        len: HEADER_LEN,
    },
    RecordField {
        source_offset: STARTED,
        destination_offset: HEADER_LEN,
        len: 2,
    },
];
const PROJECT_LAYOUT: RecordLayout<'static> =
    RecordLayout::new(&PROJECT_FIELDS, RECORD_SIZE).expect("valid record layout");
const PROJECT_HEADER_LAYOUT: RecordLayout<'static> =
    RecordLayout::new(std::slice::from_ref(&PROJECT_FIELDS[0]), RECORD_SIZE)
        .expect("valid record layout");

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub source_pointer: usize,
    pub owner: u32,
    pub local_id: u32,
    pub definition_id: u32,
    pub program_reference: u64,
    pub started: u8,
    pub completed: u8,
    pub state: State,
}

impl Row {
    pub fn key(self) -> u64 {
        (u64::from(self.owner) << 32) | u64::from(self.local_id)
    }
}

const POOL_HEAD_FIELDS: [RecordField; 1] = [RecordField {
    source_offset: 0,
    destination_offset: 0,
    len: nproject_cproject_pool::PROJECTS + 16,
}];
const POOL_HEAD_LAYOUT: RecordLayout<'static> =
    RecordLayout::new(&POOL_HEAD_FIELDS, nproject_cproject_pool::PROJECTS + 16)
        .expect("valid project pool head layout");

fn for_each_pool_in_countries<M: Memory>(
    memory: &M,
    base: usize,
    game_state: usize,
    selected: &[engine_native_memory::country_identity::Country],
    mut visit: impl FnMut(
        &ccountry::Reader<'_, M>,
        engine_native_memory::country_identity::Country,
        Array,
    ) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    if selected.is_empty() {
        return Ok(());
    }
    let countries = ccountry::Reader::new(memory, base, game_state)?;
    let pool_vtable = engine_sites::at(base, nproject_cproject_pool::VTABLE_RVA)
        .ok_or("module address overflow")? as u64;
    let mut statuses = [nproject_cprogram_status::BatchedStatus::EMPTY;
        nproject_cprogram_status::BATCH];
    let mut pool_ptrs = [0_usize; nproject_cprogram_status::BATCH];
    let mut pool_slots = [0_usize; nproject_cprogram_status::BATCH];
    let mut pool_bytes =
        [0_u8; nproject_cprogram_status::BATCH * (nproject_cproject_pool::PROJECTS + 16)];
    let head_len = nproject_cproject_pool::PROJECTS + 16;
    for chunk in selected.chunks(nproject_cprogram_status::BATCH) {
        let (ok_len, status_err) =
            nproject_cprogram_status::read_batch(memory, base, &countries, chunk, &mut statuses);
        let mut pool_count = 0_usize;
        for (i, entry) in statuses[..ok_len].iter().enumerate() {
            if let Some(block) = &entry.block
                && let Ok(pool) = nproject_cprogram_status::pool_from_block(block)
                && pool.checked_add(head_len).is_some()
            {
                pool_ptrs[pool_count] = pool;
                pool_slots[pool_count] = i;
                pool_count += 1;
            }
        }
        let pools_copied = if pool_count > 0 {
            memory.copy_records(
                RecordSources::Pointers(&pool_ptrs[..pool_count]),
                &POOL_HEAD_LAYOUT,
                &mut pool_bytes[..pool_count * head_len],
            )
        } else {
            0
        };
        let mut pool_index = [usize::MAX; nproject_cprogram_status::BATCH];
        for k in 0..pools_copied {
            pool_index[pool_slots[k]] = k;
        }
        for (i, entry) in statuses[..ok_len].iter().enumerate() {
            let projects = if pool_index[i] != usize::MAX {
                let k = pool_index[i];
                let slice = &pool_bytes[k * head_len..(k + 1) * head_len];
                if u64::from_le_bytes(slice[..8].try_into().unwrap()) != pool_vtable {
                    return Err("project pool vtable mismatch");
                }
                Array::from_header(
                    slice[nproject_cproject_pool::PROJECTS..head_len]
                        .try_into()
                        .unwrap(),
                    POOL_STRIDE,
                )
                .ok_or("project pool array unreadable or invalid")?
            } else {
                nproject_cproject_pool::from_status(memory, base, entry.status)?
            };
            visit(&countries, entry.country, projects)?;
        }
        if let Some(err) = status_err {
            return Err(err);
        }
    }
    Ok(())
}

fn for_each_pool<M: Memory>(
    memory: &M,
    base: usize,
    game_state: usize,
    select: &mut dyn FnMut(u32) -> bool,
    mut visit: impl FnMut(
        &ccountry::Reader<'_, M>,
        engine_native_memory::country_identity::Country,
        Array,
    ) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    let countries = ccountry::Reader::new(memory, base, game_state)?;
    let pool_vtable = engine_sites::at(base, nproject_cproject_pool::VTABLE_RVA)
        .ok_or("module address overflow")? as u64;
    let mut found_country = false;
    let mut batch_countries = [engine_native_memory::country_identity::Country {
        pointer: 0,
        canonical_slot: 0,
        id: 0,
    }; nproject_cprogram_status::BATCH];
    let mut statuses = [nproject_cprogram_status::BatchedStatus::EMPTY;
        nproject_cprogram_status::BATCH];
    let mut pool_ptrs = [0_usize; nproject_cprogram_status::BATCH];
    let mut pool_slots = [0_usize; nproject_cprogram_status::BATCH];
    let mut pool_bytes =
        [0_u8; nproject_cprogram_status::BATCH * (nproject_cproject_pool::PROJECTS + 16)];
    let mut slot = 1_u32;
    while slot < countries.count() {
        let mut n = 0_usize;
        let mut batch_err = None;
        while slot < countries.count() && n < nproject_cprogram_status::BATCH {
            let cur = slot;
            slot += 1;
            let country = match countries.at(cur) {
                Ok(Some(country)) => country,
                Ok(None) => continue,
                Err(err) => {
                    batch_err = Some(err);
                    break;
                }
            };
            found_country = true;
            if !select(country.id) {
                continue;
            }
            batch_countries[n] = country;
            n += 1;
        }
        if n > 0 {
            let (ok_len, status_err) = nproject_cprogram_status::read_batch(
                memory,
                base,
                &countries,
                &batch_countries[..n],
                &mut statuses,
            );
            let mut pool_count = 0_usize;
            for (i, entry) in statuses[..ok_len].iter().enumerate() {
                if let Some(block) = &entry.block
                    && let Ok(pool) = nproject_cprogram_status::pool_from_block(block)
                    && pool
                        .checked_add(nproject_cproject_pool::PROJECTS + 16)
                        .is_some()
                {
                    pool_ptrs[pool_count] = pool;
                    pool_slots[pool_count] = i;
                    pool_count += 1;
                }
            }
            let head_len = nproject_cproject_pool::PROJECTS + 16;
            let pools_copied = if pool_count > 0 {
                memory.copy_records(
                    RecordSources::Pointers(&pool_ptrs[..pool_count]),
                    &POOL_HEAD_LAYOUT,
                    &mut pool_bytes[..pool_count * head_len],
                )
            } else {
                0
            };
            let mut pool_index = [usize::MAX; nproject_cprogram_status::BATCH];
            for k in 0..pools_copied {
                pool_index[pool_slots[k]] = k;
            }
            for (i, entry) in statuses[..ok_len].iter().enumerate() {
                let projects = if pool_index[i] != usize::MAX {
                    let k = pool_index[i];
                    let slice = &pool_bytes[k * head_len..(k + 1) * head_len];
                    if u64::from_le_bytes(slice[..8].try_into().unwrap()) != pool_vtable {
                        return Err("project pool vtable mismatch");
                    }
                    Array::from_header(
                        slice[nproject_cproject_pool::PROJECTS..head_len]
                            .try_into()
                            .unwrap(),
                        POOL_STRIDE,
                    )
                    .ok_or("project pool array unreadable or invalid")?
                } else {
                    nproject_cproject_pool::from_status(memory, base, entry.status)?
                };
                visit(&countries, entry.country, projects)?;
            }
            if let Some(err) = status_err {
                return Err(err);
            }
        }
        if let Some(err) = batch_err {
            return Err(err);
        }
    }
    if !found_country {
        return Err("project country roster contains no countries");
    }
    Ok(())
}

pub fn walk(memory: &impl Memory, base: usize, game_state: usize, output: &mut Vec<Row>) -> Outcome {
    walk_tables(
        memory,
        base,
        game_state,
        Buffer::Growing(output),
        None,
        &mut |_| true,
    )
    .0
}

pub fn count_with_history(memory: &impl Memory, base: usize, game_state: usize) -> (Outcome, Outcome) {
    walk_with_history_buffer(memory, base, game_state, Buffer::Count, Buffer::Count)
}

pub fn walk_with_history_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    projects: Buffer<'_, Row>,
    histories: Buffer<'_, history::Row>,
) -> (Outcome, Outcome) {
    walk_tables(
        memory,
        base,
        game_state,
        projects,
        Some(histories),
        &mut |_| true,
    )
}

pub fn walk_with_history_selected(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    projects: Buffer<'_, Row>,
    histories: Buffer<'_, history::Row>,
    select: &mut dyn FnMut(u32) -> bool,
) -> (Outcome, Outcome) {
    walk_tables(memory, base, game_state, projects, Some(histories), select)
}

pub struct PartitionReport {
    pub outcomes: (Outcome, Outcome),
    pub census_error: Option<&'static str>,
}

pub fn walk_partition(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    projects: Buffer<'_, Row>,
    histories: Buffer<'_, history::Row>,
    select: &mut dyn FnMut(u32) -> bool,
) -> PartitionReport {
    walk_tables_report(
        memory,
        base,
        game_state,
        projects,
        Some(histories),
        None,
        select,
        false,
    )
}

pub fn walk_partition_countries(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    selected: &[engine_native_memory::country_identity::Country],
    projects: Buffer<'_, Row>,
    histories: Buffer<'_, history::Row>,
) -> PartitionReport {
    walk_tables_report(
        memory,
        base,
        game_state,
        projects,
        Some(histories),
        Some(selected),
        &mut |_| true,
        false,
    )
}

pub fn walk_with_history_countries(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    selected: &[engine_native_memory::country_identity::Country],
    projects: Buffer<'_, Row>,
    histories: Buffer<'_, history::Row>,
) -> (Outcome, Outcome) {
    walk_tables_report(
        memory,
        base,
        game_state,
        projects,
        Some(histories),
        Some(selected),
        &mut |_| true,
        true,
    )
    .outcomes
}

fn walk_tables(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    projects: Buffer<'_, Row>,
    histories: Option<Buffer<'_, history::Row>>,
    select: &mut dyn FnMut(u32) -> bool,
) -> (Outcome, Outcome) {
    walk_tables_report(
        memory,
        base,
        game_state,
        projects,
        histories,
        None,
        select,
        true,
    )
    .outcomes
}

fn walk_tables_report(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut projects: Buffer<'_, Row>,
    mut histories: Option<Buffer<'_, history::Row>>,
    selected_countries: Option<&[engine_native_memory::country_identity::Country]>,
    select: &mut dyn FnMut(u32) -> bool,
    check_duplicates: bool,
) -> PartitionReport {
    let mut project_len = 0_usize;
    let mut project_unread = 0_u32;
    let mut project_error = None;
    let mut history_len = 0_usize;
    let mut history_unread = 0_u32;
    let mut history_error = None;
    let mut headers = [0; RECORD_SIZE * BATCH];
    let mut machines = [0; machine::FIELDS_SIZE * BATCH];
    let mut phases = [0; machine::PHASE_SIZE * BATCH];
    let mut pointers = [0; BATCH];
    let mut machine_pointers = [0; BATCH];
    let mut phase_pointers = [0; BATCH];
    let result = (|| {
        let expected = engine_sites::at(base, VTABLE_RVA).ok_or("project vtable overflow")? as u64;
        let decoder = machine::Decoder::new(base)?;
        let visit_pool =
            |countries: &ccountry::Reader<'_, _>,
             country: engine_native_memory::country_identity::Country,
             pool: Array|
             -> Result<(), &'static str> {
                if project_error.is_none() {
                    projects.ensure(
                        project_len
                            .checked_add(pool.count as usize)
                            .ok_or("project row count overflow")?,
                    )?;
                }
                let mut index = 0;
                let mut authenticated_owner = country.id;
                while index < pool.count {
                    let capture_project = project_error.is_none() && project_len < projects.len();
                    let mut count = BATCH.min((pool.count - index) as usize);
                    if capture_project {
                        count = count.min(projects.len() - project_len);
                    }
                    for (ordinal, pointer) in pointers[..count].iter_mut().enumerate() {
                        *pointer = pool
                            .element(index + ordinal as u32, POOL_STRIDE)
                            .ok_or("project address overflow")?;
                    }
                    let layout = if capture_project {
                        &PROJECT_LAYOUT
                    } else {
                        &PROJECT_HEADER_LAYOUT
                    };
                    let fields = layout.fields();
                    let copied = memory.copy_records(
                        RecordSources::Pointers(&pointers[..count]),
                        layout,
                        &mut headers[..count * RECORD_SIZE],
                    );
                    if copied > count * fields.len() {
                        return Err("project batch copy count invalid");
                    }
                    if copied < count * fields.len() && copied.is_multiple_of(fields.len()) {
                        return Err("project identity unreadable");
                    }
                    let header_count = copied.div_ceil(fields.len());
                    if header_count == 0 {
                        return Err("project identity unreadable");
                    }
                    if copied < count * fields.len() {
                        project_error = Some("project lifecycle unreadable");
                    }
                    for ordinal in 0..header_count {
                        let bytes = &headers[ordinal * RECORD_SIZE..(ordinal + 1) * RECORD_SIZE];
                        if u64_at(bytes, 0) != expected {
                            return Err("project vtable mismatch");
                        }
                        if u32_at(bytes, TYPE) != REFERENCE_TYPE {
                            return Err("project reference type mismatch");
                        }
                        if u32_at(bytes, ID) == 0 {
                            return Err("project local id is zero");
                        }
                        let owner = u32_at(bytes, OWNER);
                        if owner != authenticated_owner {
                            if countries.resolve(owner)?.pointer != country.pointer {
                                return Err("project pool owner mismatch");
                            }
                            authenticated_owner = owner;
                        }
                        machine_pointers[ordinal] =
                            usize::try_from(u64_at(bytes, STATE_MACHINE))
                                .map_err(|_| "project state address overflow")?;
                    }
                    if capture_project && project_error.is_none() {
                        let copied = memory.copy_records(
                            RecordSources::Pointers(&machine_pointers[..header_count]),
                            &machine::LAYOUT,
                            &mut machines[..header_count * machine::FIELDS_SIZE],
                        );
                        let copied = copied == header_count * machine::FIELDS.len() && {
                            for (ordinal, source) in
                                phase_pointers[..header_count].iter_mut().enumerate()
                            {
                                *source = machine::phase_source(
                                    machine_pointers[ordinal],
                                    machine_fields(&machines, ordinal),
                                );
                            }
                            memory.copy_records(
                                RecordSources::Pointers(&phase_pointers[..header_count]),
                                &machine::PHASE_LAYOUT,
                                &mut phases[..header_count * machine::PHASE_SIZE],
                            ) == header_count
                        };
                        if !copied {
                            project_error = Some("project state machine unreadable");
                        }
                    }
                    for ordinal in 0..header_count {
                        let bytes = &headers[ordinal * RECORD_SIZE..(ordinal + 1) * RECORD_SIZE];
                        let owner = u32_at(bytes, OWNER);
                        let id = u32_at(bytes, ID);
                        if project_error.is_none() {
                            if !capture_project {
                                project_unread = project_unread
                                    .checked_add(1)
                                    .ok_or("project row count overflow")?;
                            } else {
                                let row = (|| {
                                    let flags = &bytes[HEADER_LEN..];
                                    if flags.iter().any(|&flag| flag > 1) {
                                        return Err("project lifecycle flag invalid");
                                    }
                                    let phase = ordinal * machine::PHASE_SIZE;
                                    Ok(Row {
                                        source_pointer: pointers[ordinal],
                                        owner,
                                        local_id: id,
                                        definition_id: u32_at(bytes, DEFINITION_HANDLE),
                                        program_reference: u64_at(bytes, PROGRAM_REFERENCE_TYPE),
                                        started: flags[0],
                                        completed: flags[1],
                                        state: decoder.decode(
                                            machine_pointers[ordinal],
                                            machine_fields(&machines, ordinal),
                                            phases[phase..phase + machine::PHASE_SIZE]
                                                .try_into()
                                                .unwrap(),
                                        )?,
                                    })
                                })();
                                match row {
                                    Ok(row) => {
                                        projects[project_len] = row;
                                        project_len += 1;
                                    }
                                    Err(reason) => project_error = Some(reason),
                                }
                            }
                        }
                        if let Some(output) = histories.as_mut().filter(|_| history_error.is_none())
                        {
                            let result = (|| {
                                let array = history_array(bytes[..HEADER_LEN].try_into().unwrap())?;
                                output.ensure(
                                    history_len
                                        .checked_add(array.count as usize)
                                        .ok_or("project history row count overflow")?,
                                )?;
                                let read_count =
                                    (array.count as usize).min(output.len() - history_len) as u32;
                                history_unread = history_unread
                                    .checked_add(array.count - read_count)
                                    .ok_or("project history omitted row count overflow")?;
                                for ordinal in 0..read_count {
                                    let address = array
                                        .element(ordinal, history::STRIDE)
                                        .ok_or("project history row address overflow")?;
                                    output[history_len] = history::read_row(
                                        memory, base, address, owner, id, ordinal,
                                    )?;
                                    history_len += 1;
                                }
                                Ok(())
                            })();
                            if let Err(reason) = result {
                                history_error = Some(reason);
                            }
                        }
                    }
                    index += header_count as u32;
                }
                Ok(())
            };
        if let Some(selected) = selected_countries {
            for_each_pool_in_countries(memory, base, game_state, selected, visit_pool)
        } else {
            for_each_pool(memory, base, game_state, select, visit_pool)
        }
    })();
    if let Err(reason) = result {
        return PartitionReport {
            outcomes: (
                Outcome::Unavailable { reason },
                Outcome::Unavailable { reason },
            ),
            census_error: Some(reason),
        };
    }
    if check_duplicates && project_error.is_none() {
        projects[..project_len].sort_unstable_by_key(|row| row.key());
        if projects[..project_len]
            .windows(2)
            .any(|pair| pair[0].key() == pair[1].key())
        {
            project_error = Some("duplicate country-local project id");
        }
    }
    if let Some(mut histories) = histories.filter(|_| check_duplicates && history_error.is_none()) {
        histories[..history_len].sort_unstable_by_key(|row| (row.owner, row.project, row.ordinal));
        if histories[..history_len].windows(2).any(|pair| {
            (pair[0].owner, pair[0].project, pair[0].ordinal)
                == (pair[1].owner, pair[1].project, pair[1].ordinal)
        }) {
            history_error = Some("duplicate country-local project history row");
        }
    }
    PartitionReport {
        outcomes: (
            outcome(project_len, project_unread, project_error),
            outcome(history_len, history_unread, history_error),
        ),
        census_error: None,
    }
}

fn outcome(len: usize, unread_rows: u32, error: Option<&'static str>) -> Outcome {
    match error {
        Some(reason) => Outcome::Unavailable { reason },
        None if unread_rows != 0 => Outcome::Truncated { len, unread_rows },
        None => Outcome::Rows { len },
    }
}

fn machine_fields(machines: &[u8], ordinal: usize) -> &[u8; machine::FIELDS_SIZE] {
    machines[ordinal * machine::FIELDS_SIZE..(ordinal + 1) * machine::FIELDS_SIZE]
        .try_into()
        .unwrap()
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn u64_at(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

fn history_array(bytes: &[u8; HISTORY_COUNT + 4]) -> Result<Array, &'static str> {
    let data =
        usize::try_from(u64_at(bytes, HISTORY)).map_err(|_| "project history address overflow")?;
    let capacity = u32_at(bytes, HISTORY_CAPACITY);
    let count = u32_at(bytes, HISTORY_COUNT);
    if capacity > i32::MAX as u32
        || count > capacity
        || (count != 0 && data == 0)
        || (count as usize)
            .checked_mul(history::STRIDE)
            .and_then(|len| data.checked_add(len))
            .is_none()
    {
        return Err("project history array unreadable or invalid");
    }
    Ok(Array { data, count })
}
