use super::*;
use crate::cprovince::controller_areas::Pointers;

#[derive(Clone, Copy, Debug, Default)]
struct Held {
    pointer: usize,
    state_ptr: Option<usize>,
    row: Row,
    areas: Pointers,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub carried: u64,
    pub read: u64,
    pub refreshed: u64,
    pub quiet: bool,
    pub full: bool,
}

#[derive(Debug, Default)]
pub struct RowStore {
    epochs: Option<[u64; 2]>,
    building_epoch: Option<u64>,
    header: Array,
    held: Vec<Held>,
    held_len: usize,
    pointer_bytes: Vec<u8>,
    scratch_bytes: Vec<u8>,
    has_border_conflict: bool,
    needs_bunker_refresh: bool,
    all_carried: bool,
    generation: u64,
    marks: Vec<u32>,
    state_marks: Vec<u32>,
    modifier_marks: Vec<u32>,
    modifier_take: Option<u64>,
    bunkers: Option<u64>,
    countries: Vec<u8>,
    fresh_countries: Vec<u8>,
    carried: Vec<u32>,
    bunker_cache: std::collections::HashMap<(usize, u32), Option<i64>>,
    counts: Counts,
    bytes: usize,
    pub force_full: bool,
}

impl RowStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn marks_mut(&mut self) -> (&mut Vec<u32>, &mut Vec<u32>) {
        (&mut self.marks, &mut self.state_marks)
    }

    pub fn modifier_marks_mut(&mut self) -> (&mut Vec<u32>, &mut Option<u64>) {
        (&mut self.modifier_marks, &mut self.modifier_take)
    }

    pub fn set_building_take(&mut self, epoch: Option<u64>) {
        if epoch.is_none() || self.building_epoch != epoch {
            self.epochs = None;
        }
        self.building_epoch = epoch;
    }

    pub fn forget(&mut self) {
        self.epochs = None;
        self.building_epoch = None;
        self.bunkers = None;
        self.marks.clear();
        self.state_marks.clear();
        self.modifier_marks.clear();
        self.modifier_take = None;
        self.carried.clear();
        self.all_carried = false;
        self.held_len = 0;
        self.pointer_bytes.clear();
        self.has_border_conflict = false;
        self.needs_bunker_refresh = false;
        self.generation = self.generation.wrapping_add(1).max(1);
    }

    pub fn holds(&self) -> bool {
        self.epochs.is_some()
    }

    pub fn counts(&self) -> Counts {
        self.counts
    }

    pub fn allocated_bytes(&self) -> usize {
        self.bytes
    }

    fn measure(&self) -> usize {
        self.held.capacity() * size_of::<Held>()
            + self.pointer_bytes.capacity()
            + self.scratch_bytes.capacity()
            + (self.marks.capacity()
                + self.state_marks.capacity()
                + self.modifier_marks.capacity()
                + self.carried.capacity())
                * size_of::<u32>()
            + self.countries.capacity()
            + self.fresh_countries.capacity()
            + self.bunker_cache.capacity() * size_of::<((usize, u32), Option<i64>)>()
    }

    pub(super) fn refresh_areas(
        &mut self,
        memory: &impl Memory,
        rows: &[Row],
        areas: &mut [Pointers],
        keep: &dyn Fn(u32) -> bool,
    ) -> Result<(), &'static str> {
        let mut at = [0_usize; BATCH_ROWS];
        let mut pointers = [0_usize; BATCH_ROWS];
        let mut raw = [0_u8; BATCH_ROWS * AREA_BYTES];
        let total = if self.all_carried {
            self.held_len
        } else {
            self.carried.len()
        };
        let mut refreshed_any = false;
        let mut next = 0;
        while next < total {
            let mut count = 0;
            while count < BATCH_ROWS && next < total {
                let index = if self.all_carried {
                    next
                } else {
                    self.carried[next] as usize
                };
                next += 1;
                let (Some(row), Some(current)) = (rows.get(index), areas.get(index)) else {
                    return Err("carried province row out of range");
                };
                if keep(row.id) {
                    at[count] = index;
                    pointers[count] = current.province;
                    count += 1;
                }
            }
            if count == 0 {
                continue;
            }
            refreshed_any = true;
            if memory.copy_records(
                RecordSources::Pointers(&pointers[..count]),
                &AREA_LAYOUT,
                &mut raw[..count * AREA_BYTES],
            ) != count * AREA_FIELDS.len()
            {
                return Err("province movement fields unreadable");
            }
            for (slot, record) in raw[..count * AREA_BYTES]
                .chunks_exact(AREA_BYTES)
                .enumerate()
            {
                let word = |offset: usize| {
                    u64::from_le_bytes(record[offset..offset + 8].try_into().unwrap()) as usize
                };
                let definition = Some(word(0))
                    .filter(|&definition| definition != 0)
                    .ok_or("province definition pointer invalid")?;
                let fresh = Pointers {
                    province: pointers[slot],
                    definition,
                    controller: word(8),
                    owner: word(16),
                };
                areas[at[slot]] = fresh;
                if let Some(held) = self.held.get_mut(rows[at[slot]].id as usize) {
                    held.areas = fresh;
                }
            }
        }
        if refreshed_any {
            self.generation = self.generation.wrapping_add(1).max(1);
        }
        Ok(())
    }

    pub(super) fn carried_rows(&self) -> usize {
        if self.all_carried {
            self.held_len
        } else {
            self.carried.len()
        }
    }
}

const AREA_FIELDS: [RecordField; 2] = [
    RecordField {
        source_offset: DEFINITION,
        destination_offset: 0,
        len: 8,
    },
    RecordField {
        source_offset: CONTROLLER_AREA,
        destination_offset: 8,
        len: 16,
    },
];
const AREA_BYTES: usize = 24;
const AREA_LAYOUT: RecordLayout<'static> =
    RecordLayout::new(&AREA_FIELDS, AREA_BYTES).expect("valid record layout");

pub(super) struct Hour<'a> {
    pub store: &'a mut RowStore,
    pub take: Option<[u64; 2]>,
    pub copied_generation: &'a mut u64,
}

#[expect(
    clippy::too_many_arguments,
    reason = "the array locates the provinces, and the hour, output, controller areas, conflict buffers, state and state cache are caller-owned"
)]
pub(super) fn walk(
    hour: &mut Hour<'_>,
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    array: Array,
    output: &mut [Row],
    areas: &mut [Pointers],
    conflicts: &mut ConflictBuffers<'_>,
    conflict: &mut ConflictState,
    states: &mut StateCache,
) -> Outcome {
    let take = hour.take;
    let store = &mut *hour.store;
    let copied_generation = &mut *hour.copied_generation;
    let required = array.count as usize - 1;
    store.counts = Counts::default();
    store.carried.clear();
    store.all_carried = false;
    for marks in [
        &mut store.marks,
        &mut store.state_marks,
        &mut store.modifier_marks,
    ] {
        marks.sort_unstable();
        marks.dedup();
    }
    let modifiers = store.modifier_take.take();
    let witnessed = modifiers.is_some()
        && crate::ccountry::copy_links_and_roster(memory, game_state, &mut store.fresh_countries);
    let bunkers =
        witnessed && store.bunkers == modifiers && store.countries == store.fresh_countries;
    let force_full = std::mem::take(&mut store.force_full);
    let eligible = !force_full
        && take.is_some()
        && take == store.epochs
        && store.header == array
        && store.held.len() == array.count as usize
        && output.len() >= required
        && areas.len() >= required
        && engine_allocation::advisory(|| engine_allocation::reserve(&mut store.carried, required))
            .is_ok();
    let outcome = if eligible {
        carry(
            store,
            copied_generation,
            memory,
            base,
            game_state,
            array,
            output,
            areas,
            conflicts,
            conflict,
            states,
            bunkers,
        )
    } else {
        *copied_generation = 0;
        let outcome = read_rows(
            memory, base, game_state, array, output, areas, conflicts, conflict, states,
        );
        store.counts.full = true;
        store.counts.read = outcome.len() as u64;
        outcome
    };
    let held = match outcome {
        Outcome::Rows { len } => {
            take.is_some()
                && (eligible
                    || areas
                        .get(..len)
                        .is_some_and(|areas| {
                            let ok = hold(store, array, &output[..len], areas);
                            if ok {
                                *copied_generation = store.generation;
                            }
                            ok
                        }))
        }
        _ => {
            *copied_generation = 0;
            false
        }
    };
    if held {
        store.epochs = take;
        store.header = array;
        store.bunkers = modifiers.filter(|_| witnessed);
        if witnessed {
            std::mem::swap(&mut store.countries, &mut store.fresh_countries);
        }
    } else {
        store.forget();
    }
    store.marks.clear();
    store.state_marks.clear();
    store.modifier_marks.clear();
    store.bytes = store.measure();
    outcome
}

fn hold(store: &mut RowStore, array: Array, rows: &[Row], areas: &[Pointers]) -> bool {
    let required = array.count as usize - 1;
    let ptr_bytes_len = required * 8;
    store.held.clear();
    store.pointer_bytes.clear();
    if engine_allocation::advisory(|| {
        engine_allocation::resize_default(&mut store.held, array.count as usize)?;
        engine_allocation::resize(&mut store.pointer_bytes, ptr_bytes_len, 0u8)?;
        engine_allocation::resize(&mut store.scratch_bytes, ptr_bytes_len, 0u8)
    })
    .is_err()
    {
        return false;
    }
    let mut has_border_conflict = false;
    let mut needs_bunker_refresh = false;
    for (row, areas) in rows.iter().zip(areas) {
        let Some(held) = store.held.get_mut(row.id as usize) else {
            return false;
        };
        if row.move_gate & Row::MOVE_BORDER_CONFLICT != 0 {
            has_border_conflict = true;
        }
        if row.fort_positive != 0 && (row.controller as i32) > 0 && row.fort_bunker.is_none() {
            needs_bunker_refresh = true;
        }
        let slot_off = (row.id as usize - 1) * 8;
        store.pointer_bytes[slot_off..slot_off + 8]
            .copy_from_slice(&(areas.province as u64).to_le_bytes());
        *held = Held {
            pointer: areas.province,
            state_ptr: None,
            row: Row {
                controller_area: None,
                owner_area: None,
                area_node: None,
                ..*row
            },
            areas: *areas,
        };
    }
    store.held_len = rows.len();
    store.has_border_conflict = has_border_conflict;
    store.needs_bunker_refresh = needs_bunker_refresh;
    store.generation = store.generation.wrapping_add(1).max(1);
    true
}

#[derive(Clone, Copy)]
enum Kind {
    Carried,
    Read {
        body: usize,
    },
}

#[expect(
    clippy::too_many_arguments,
    reason = "the array locates the provinces, the store, output, controller areas, conflict buffers, state and state cache are caller-owned, and bunkers is a flag"
)]
fn carry(
    store: &mut RowStore,
    copied_generation: &mut u64,
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    array: Array,
    output: &mut [Row],
    areas: &mut [Pointers],
    conflicts: &mut ConflictBuffers<'_>,
    conflict: &mut ConflictState,
    states: &mut StateCache,
    bunkers: bool,
) -> Outcome {
    store.counts.quiet = store.marks.is_empty() && store.state_marks.is_empty();
    let required = array.count as usize - 1;
    let ptr_bytes_len = required * 8;
    if store.counts.quiet
        && bunkers
        && store.modifier_marks.is_empty()
        && !store.has_border_conflict
        && !store.needs_bunker_refresh
        && store.held_len != 0
        && store.held_len <= output.len()
        && store.held_len <= areas.len()
        && store.pointer_bytes.len() == ptr_bytes_len
        && store.scratch_bytes.len() == ptr_bytes_len
        && let Some(start_addr) = array.element(1, 8)
        && memory.copy(start_addr, &mut store.scratch_bytes[..ptr_bytes_len])
        && store.scratch_bytes[..ptr_bytes_len] == store.pointer_bytes[..ptr_bytes_len]
    {
        let len = store.held_len;
        if *copied_generation != store.generation {
            let mut out_idx = 0usize;
            for held in &store.held[1..array.count as usize] {
                if held.pointer != 0 {
                    output[out_idx] = held.row;
                    areas[out_idx] = held.areas;
                    out_idx += 1;
                }
            }
            debug_assert_eq!(out_idx, len);
            *copied_generation = store.generation;
        }
        store.all_carried = true;
        store.counts.carried = len as u64;
        return Outcome::Rows { len };
    }
    store.bunker_cache.clear();
    let mut batch = ProvinceBatch::new();
    let mut movement = MovementBatch::new();
    let mut countries = None;
    let mut bodies = [0_usize; BATCH_ROWS];
    let mut state_ptrs = [0_usize; BATCH_ROWS];
    let mut ids = [0_u32; BATCH_ROWS];
    let mut fields = [MovementFields::default(); BATCH_ROWS];
    let mut kinds = [Kind::Carried; BATCH_ROWS];
    let mut provinces = [0_u32; BATCH_ROWS];
    let mut marked = 0;
    let mut first = 1;
    let mut len = 0_usize;
    while first < array.count {
        batch.read_pointers(memory, array, first);
        let admitted = len;
        let mut staged = 0;
        for slot in 0..batch.pointer_count {
            let pointer = batch.pointer(slot);
            let id = first + slot as u32;
            let held = &mut store.held[id as usize];
            if pointer == 0 {
                held.pointer = 0;
                continue;
            }
            while store.marks.get(marked).is_some_and(|&mark| mark < id) {
                marked += 1;
            }
            let carryable = held.pointer == pointer
                && store.marks.get(marked) != Some(&id)
                && (held.row.state == 0
                    || store.state_marks.binary_search(&held.row.state).is_err())
                && held.row.move_gate & Row::MOVE_BORDER_CONFLICT == 0;
            let index = len - admitted;
            provinces[index] = id;
            kinds[index] = if carryable {
                Kind::Carried
            } else {
                bodies[staged] = pointer;
                staged += 1;
                Kind::Read { body: staged - 1 }
            };
            len += 1;
        }
        batch.read_bodies(memory, &bodies[..staged]);
        for index in 0..len - admitted {
            let id = provinces[index];
            output[admitted + index] = match kinds[index] {
                Kind::Carried => store.held[id as usize].row,
                Kind::Read { body, .. } => {
                    match batch.row_body(memory, base, id, bodies[body], body, states) {
                        Ok(row) => {
                            ids[body] = row.id;
                            state_ptrs[body] = batch.state_ptr(body);
                            row
                        }
                        Err(reason) => return Outcome::Unavailable { reason },
                    }
                }
            };
        }
        if staged != 0
            && let Err(reason) = movement.read(
                memory,
                &bodies[..staged],
                &ids[..staged],
                &mut fields[..staged],
            )
        {
            return Outcome::Unavailable { reason };
        }
        for index in 0..len - admitted {
            let at = admitted + index;
            let row = &mut output[at];
            let held = &mut store.held[provinces[index] as usize];
            match kinds[index] {
                Kind::Carried => {
                    let kept = bunkers
                        && row.fort_bunker.is_some()
                        && (row.state == 0
                            || store.modifier_marks.binary_search(&row.state).is_err());
                    if row.fort_positive != 0 && (row.controller as i32) > 0 && !kept {
                        if held.state_ptr.is_none() {
                            held.state_ptr = held
                                .pointer
                                .checked_add(STATE)
                                .and_then(|address| engine_native_memory::read::<u64>(memory, address))
                                .and_then(|state| usize::try_from(state).ok());
                        }
                        row.fort_bunker = held.state_ptr.and_then(|state_ptr| {
                            fort_bunker(
                                memory,
                                base,
                                game_state,
                                held.pointer,
                                Some(state_ptr),
                                row.controller,
                                &mut countries,
                                &mut store.bunker_cache,
                            )
                        });
                        held.row.fort_bunker = row.fort_bunker;
                        store.counts.refreshed += 1;
                    }
                    areas[at] = held.areas;
                    store.carried.push(at as u32);
                    store.counts.carried += 1;
                }
                Kind::Read { body } => {
                    let (fields, pointer) = (fields[body], bodies[body]);
                    let state_ptr = state_ptrs[body];
                    row.fort_positive = u8::from(fields.fort_sum > 0);
                    row.fort_bunker = if fields.fort_sum > 0 && (row.controller as i32) > 0 {
                        fort_bunker(
                            memory,
                            base,
                            game_state,
                            pointer,
                            Some(state_ptr),
                            row.controller,
                            &mut countries,
                            &mut store.bunker_cache,
                        )
                    } else {
                        None
                    };
                    row.move_gate = fields.move_gate;
                    row.port_sea = fields.port_sea;
                    let fresh = Pointers {
                        province: pointer,
                        definition: fields.definition,
                        controller: fields.controller_area,
                        owner: fields.owner_area,
                    };
                    areas[at] = fresh;
                    if fields.move_gate & Row::MOVE_BORDER_CONFLICT != 0 {
                        conflict.record(memory, base, pointer, row.id, conflicts);
                    }
                    *held = Held {
                        pointer,
                        state_ptr: Some(state_ptr),
                        row: *row,
                        areas: fresh,
                    };
                    store.counts.read += 1;
                }
            }
        }
        if batch.pointer_count < batch.len {
            return Outcome::Unavailable {
                reason: if array
                    .element(first + batch.pointer_count as u32, 8)
                    .is_none()
                {
                    "table address overflow"
                } else {
                    "table pointer unreadable"
                },
            };
        }
        first += batch.len as u32;
    }
    if len == 0 {
        *copied_generation = 0;
        Outcome::Unavailable {
            reason: "province table has no readable provinces",
        }
    } else {
        if store.counts.read != 0 || store.counts.refreshed != 0 || store.held_len != len {
            store.held_len = len;
            let mut has_border_conflict = false;
            let mut needs_bunker_refresh = false;
            if store.pointer_bytes.len() == ptr_bytes_len {
                for slot in 1..array.count as usize {
                    let held = &store.held[slot];
                    let off = (slot - 1) * 8;
                    store.pointer_bytes[off..off + 8]
                        .copy_from_slice(&(held.pointer as u64).to_le_bytes());
                    if held.pointer != 0 {
                        if held.row.move_gate & Row::MOVE_BORDER_CONFLICT != 0 {
                            has_border_conflict = true;
                        }
                        if held.row.fort_positive != 0
                            && (held.row.controller as i32) > 0
                            && held.row.fort_bunker.is_none()
                        {
                            needs_bunker_refresh = true;
                        }
                    }
                }
            }
            store.has_border_conflict = has_border_conflict;
            store.needs_bunker_refresh = needs_bunker_refresh;
            store.generation = store.generation.wrapping_add(1).max(1);
        }
        *copied_generation = store.generation;
        Outcome::Rows { len }
    }
}
