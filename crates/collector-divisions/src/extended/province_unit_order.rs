use crate::{
    division_census::UnitInputs,
    province_unit_changes::{self, Changes, Counts},
};
use collector_primitives::{
    clock::qpc,
    table_capture::{Arena, CaptureRows, grow_vec},
};
use collector_projection::table_conversion::table;
use engine_allocation::{advisory, copy_vec, owned_vec, reserve};
use engine_native_memory::{Memory, walk::Outcome};
use engine_native::{carmy, cprovince::{self, KnownUnit, UnitOrderRow}};
use replay_data::{rows::ProvinceUnitOrderRow, rows::TableId, rows::TableRows, rows::tables};
use replay_frame::frame::TableView;
pub const N: usize = 1;
pub const TABLES: [TableId; N] = [TableId::ProvinceUnitOrder];

#[derive(Clone, Copy, Debug)]
pub struct CaptureContext {
    pub base: usize,
    pub game_state: usize,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CaptureReport {
    pub ticks: [u64; N],
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub struct Capacities {
    rows: usize,
    arena: usize,
}

collector_primitives::capacity_max!(Capacities { rows, arena });

impl Capacities {
    pub fn presize(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
    ) -> Result<(), &'static str> {
        let demand = cprovince::count_unit_order_with_land(memory, base, state, |_, _| Ok(()));
        let count = collector_extended_support::demand::rows(demand.outcome)?;
        collector_primitives::country_slots::raise(
            &mut self.rows,
            collector_primitives::country_slots::rows(count, 1),
        );
        collector_primitives::country_slots::raise(
            &mut self.arena,
            collector_primitives::country_slots::rows(demand.required, 1),
        );
        Ok(())
    }
}

#[derive(Default)]
struct Held {
    epoch: Option<u64>,
    generation: u64,
    header: [u8; 16],
    pointers: Vec<usize>,
    counts: Vec<[u32; 2]>,
    handles: Vec<u64>,
    land: Vec<(u32, u64)>,
}

impl Held {
    fn hold(
        &mut self,
        header: [u8; 16],
        pointers: &mut Vec<usize>,
        rows: &[UnitOrderRow],
        handles: &[u64],
        land: &[(u32, u64)],
    ) -> std::io::Result<()> {
        std::mem::swap(&mut self.pointers, pointers);
        self.counts.clear();
        advisory(|| reserve(&mut self.counts, rows.len()))?;
        self.counts.extend(
            rows.iter()
                .map(|row| [row.mixed[1] as u32, row.naval[1] as u32]),
        );
        self.hold_occupants(handles, land)?;
        self.header = header;
        Ok(())
    }

    fn hold_occupants(&mut self, handles: &[u64], land: &[(u32, u64)]) -> std::io::Result<()> {
        self.handles.clear();
        self.land.clear();
        advisory(|| {
            reserve(&mut self.handles, handles.len())?;
            reserve(&mut self.land, land.len())
        })?;
        self.handles.extend_from_slice(handles);
        self.land.extend_from_slice(land);
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Hour {
    epoch: Option<u64>,
    carryable: bool,
    marks: u64,
}

pub struct ProvinceUnitStore {
    changes: &'static dyn Changes,
    held: Held,
    listed: Vec<u32>,
    slots: Vec<usize>,
    rows: Vec<UnitOrderRow>,
    handles: Vec<u64>,
    land: Vec<(u32, u64)>,
    bytes: usize,
}

impl ProvinceUnitStore {
    pub fn new(changes: &'static dyn Changes) -> Self {
        Self {
            changes,
            held: Held::default(),
            listed: Vec::new(),
            slots: Vec::new(),
            rows: Vec::new(),
            handles: Vec::new(),
            land: Vec::new(),
            bytes: 0,
        }
    }

    pub fn forget(&mut self) {
        self.held.epoch = None;
    }

    pub fn allocated_bytes(&self) -> usize {
        self.bytes
    }


    fn begin(&mut self) -> Hour {
        self.listed.clear();
        let mut marks = 0;
        let mut kept = true;
        let listed = &mut self.listed;
        let epoch = self.changes.take(&mut |id| {
            marks += 1;
            match u32::try_from(id) {
                Ok(id) if advisory(|| reserve(listed, 1)).is_ok() => listed.push(id),
                _ => kept = false,
            }
        });
        let carryable = kept && epoch.is_some() && self.held.epoch == epoch;
        self.held.epoch = None;
        Hour {
            epoch,
            carryable,
            marks,
        }
    }

    fn measure(&mut self) {
        self.bytes = (self.held.pointers.capacity() + self.slots.capacity()) * 8
            + self.held.counts.capacity() * 8
            + (self.held.handles.capacity() + self.handles.capacity()) * 8
            + (self.held.land.capacity() + self.land.capacity())
                * std::mem::size_of::<(u32, u64)>()
            + self.listed.capacity() * 4
            + self.rows.capacity() * std::mem::size_of::<UnitOrderRow>();
    }
}

fn census_unit(known: &[(usize, KnownUnit)], unit: usize) -> Option<KnownUnit> {
    known
        .binary_search_by_key(&unit, |entry| entry.0)
        .ok()
        .map(|index| known[index].1)
}

pub struct Captured {
    rows: CaptureRows<cprovince::UnitOrderRow>,
    arena: Arena<u64>,
    terminal_failure: Option<&'static str>,
    generation: u64,
    base_generation: u64,
    changed_provinces: Vec<u32>,
    land: Vec<(u32, u64)>,
    known: Vec<(usize, KnownUnit)>,
}
impl Captured {

    pub fn vacant() -> Self {
        Self::with_capacities(&Capacities { rows: 0, arena: 0 })
    }

    pub fn with_capacities(c: &Capacities) -> Self {
        Self {
            rows: CaptureRows::new(c.rows),
            arena: Arena::new(c.arena),
            terminal_failure: None,
            generation: 0,
            base_generation: 0,
            changed_provinces: Vec::new(),
            land: Vec::new(),
            known: Vec::new(),
        }
    }
    pub fn reset(&mut self) {
        self.terminal_failure = None;
        self.generation = 0;
        self.base_generation = 0;
        self.changed_provinces.clear();
        self.rows.reset();
        self.arena.reset();
        self.land.clear();
        self.known.clear();
    }
    pub fn allocated_bytes(&self) -> usize {
        self.rows.allocated_bytes()
            + self.arena.allocated_bytes()
            + self.changed_provinces.capacity() * std::mem::size_of::<u32>()
            + self.land.capacity() * std::mem::size_of::<(u32, u64)>()
            + self.known.capacity() * std::mem::size_of::<(usize, KnownUnit)>()
    }
    pub fn grow(&mut self, c: &mut Capacities) {
        c.rows = c.rows.max(self.rows.rows.len());
        c.arena = c.arena.max(self.arena.first.len());
        self.rows.grow(&mut c.rows);
        self.arena.grow(&mut c.arena);
    }

    pub fn capture_owned(
        &mut self,
        memory: &impl Memory,
        context: CaptureContext,
        census: Option<&UnitInputs>,
        store: Option<&mut ProvinceUnitStore>,
    ) -> CaptureReport {
        CaptureReport {
            ticks: self.capture_with_census(
                memory,
                context.base,
                context.game_state,
                census,
                store,
            ),
        }
    }

    pub fn fail_owned_capture(&mut self, reason: &'static str) -> CaptureReport {
        self.terminal_failure = Some(reason);
        CaptureReport::default()
    }


    fn capture_with_census(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
        census: Option<&UnitInputs>,
        store: Option<&mut ProvinceUnitStore>,
    ) -> [u64; N] {
        self.reset();
        let _reads = collector_memory::read_accounting::table(TableId::ProvinceUnitOrder);
        let begin = qpc();
        match store {
            Some(store) => {
                let hour = store.begin();
                let Some(header) = cprovince::unit_order_header(memory, state) else {
                    self.rows.outcome = Outcome::Unavailable {
                        reason: "province order root unreadable",
                    };
                    store.measure();
                    return [qpc().saturating_sub(begin).max(0) as u64];
                };
                let slots = hour.carryable
                    && header == store.held.header
                    && cprovince::unit_order_slots(memory, header, &mut store.slots).is_ok();
                let carried = slots
                    && store.slots == store.held.pointers
                    && self.carry(memory, base, state, census, store, hour);
                if !carried {
                    self.walk(memory, base, state, census);
                    if let Outcome::Rows { len } = self.rows.outcome {
                        if let Some(epoch) = hour.epoch
                            && (slots
                                || cprovince::unit_order_slots(memory, header, &mut store.slots)
                                    .is_ok())
                            && store.slots.len() == len
                            && store
                                .held
                                .hold(
                                    header,
                                    &mut store.slots,
                                    &self.rows.rows[..len],
                                    &self.arena.first[..self.arena.len],
                                    &self.land,
                                )
                                .is_ok()
                        {
                            store.held.epoch = Some(epoch);
                            store.held.generation = collector_projection::projection::generation();
                            self.generation = store.held.generation;
                        }
                        province_unit_changes::record(
                            &Counts {
                                read: len as u64,
                                full: true,
                                ..Counts::default()
                            },
                            Some(len + 1),
                        );
                    }
                }
                store.measure();
            }
            None => self.walk(memory, base, state, census),
        }
        [qpc().saturating_sub(begin).max(0) as u64]
    }

    fn walk(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
        census: Option<&UnitInputs>,
    ) {
        self.admit_census(base, census);
        let known = &self.known;
        let land = &mut self.land;
        let acquired = cprovince::walk_unit_order_with_known(
            memory,
            base,
            state,
            &mut self.rows.rows,
            &mut self.arena.first,
            |unit| census_unit(known, unit),
            |province, handle| {
                reserve(land, 1).map_err(|_| "province land membership allocation failed")?;
                land.push((province, handle));
                Ok(())
            },
        );
        self.rows.outcome = acquired.outcome;
        self.arena.len = acquired.len;
        self.arena.required = acquired.required;
    }

    fn carry(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
        census: Option<&UnitInputs>,
        store: &mut ProvinceUnitStore,
        hour: Hour,
    ) -> bool {
        let provinces = store.held.counts.len() + 1;
        store
            .listed
            .retain(|&id| (1..provinces as u32).contains(&id));
        if !grow_vec(&mut self.rows.rows, provinces - 1) {
            return false;
        }
        store.rows.clear();
        store.handles.clear();
        store.land.clear();
        let fresh = if store.listed.is_empty() {
            Outcome::Rows { len: 0 }
        } else {
            self.admit_census(base, census);
            let known = &self.known;
            let fresh_land = &mut store.land;
            let walk = cprovince::walk_unit_order_listed(
                memory,
                base,
                state,
                &store.listed,
                &mut store.rows,
                &mut store.handles,
                |unit| census_unit(known, unit),
                |province, handle| {
                    reserve(fresh_land, 1)
                        .map_err(|_| "province land membership allocation failed")?;
                    fresh_land.push((province, handle));
                    Ok(())
                },
            );
            store.handles.truncate(walk.len);
            walk.outcome
        };
        if fresh
            != (Outcome::Rows {
                len: store.listed.len(),
            })
        {
            self.rows.outcome = match fresh {
                Outcome::Rows { .. } => Outcome::Unavailable {
                    reason: "province order listed walk truncated",
                },
                failure => failure,
            };
            return true;
        }
        let held = &store.held;
        let replaced: usize = store
            .listed
            .iter()
            .map(|&id| held.counts[id as usize - 1].iter().sum::<u32>() as usize)
            .sum();
        let total = held.handles.len() - replaced + store.handles.len();
        if !grow_vec(&mut self.arena.first, total)
            || advisory(|| reserve(&mut self.land, held.land.len() + store.land.len())).is_err()
        {
            return false;
        }
        let counts = Counts {
            reused: (provinces - 1 - store.listed.len()) as u64,
            read: store.listed.len() as u64,
            quiet: hour.marks == 0,
            ..Counts::default()
        };
        let (mut used, mut from, mut held_land, mut fresh_land, mut next) = (0, 0, 0, 0, 0);
        for id in 1..provinces as u32 {
            let [mixed, naval] = held.counts[id as usize - 1];
            let held_len = (mixed + naval) as usize;
            let held_end = held_land
                + held.land[held_land..]
                    .iter()
                    .take_while(|visit| visit.0 == id)
                    .count();
            let row = if store.listed.get(next) == Some(&id) {
                let row = store.rows[next];
                let fresh_end = fresh_land
                    + store.land[fresh_land..]
                        .iter()
                        .take_while(|visit| visit.0 == id)
                        .count();
                let start = used;
                for range in [row.mixed, row.naval] {
                    self.arena.first[used..used + range[1]]
                        .copy_from_slice(&store.handles[range[0]..][..range[1]]);
                    used += range[1];
                }
                self.land
                    .extend_from_slice(&store.land[fresh_land..fresh_end]);
                fresh_land = fresh_end;
                next += 1;
                UnitOrderRow {
                    province: id,
                    mixed: [start, row.mixed[1]],
                    naval: [start + row.mixed[1], row.naval[1]],
                }
            } else {
                self.arena.first[used..used + held_len]
                    .copy_from_slice(&held.handles[from..from + held_len]);
                self.land.extend_from_slice(&held.land[held_land..held_end]);
                let row = UnitOrderRow {
                    province: id,
                    mixed: [used, mixed as usize],
                    naval: [used + mixed as usize, naval as usize],
                };
                used += held_len;
                row
            };
            self.rows.rows[id as usize - 1] = row;
            from += held_len;
            held_land = held_end;
        }
        self.rows.outcome = Outcome::Rows { len: provinces - 1 };
        self.arena.len = used;
        self.arena.required = used;
        province_unit_changes::record(&counts, Some(provinces));
        if store.listed.is_empty() {
            store.held.epoch = hour.epoch;
            self.generation = store.held.generation;
        } else {
            let prev_generation = store.held.generation;
            for (&id, row) in store.listed.iter().zip(&store.rows) {
                store.held.counts[id as usize - 1] = [row.mixed[1] as u32, row.naval[1] as u32];
            }
            if store
                .held
                .hold_occupants(&self.arena.first[..used], &self.land)
                .is_ok()
            {
                store.held.epoch = hour.epoch;
                store.held.generation = collector_projection::projection::generation();
                self.generation = store.held.generation;
                if prev_generation != 0
                    && advisory(|| reserve(&mut self.changed_provinces, store.listed.len())).is_ok()
                {
                    self.base_generation = prev_generation;
                    self.changed_provinces.extend_from_slice(&store.listed);
                }
            }
        }
        true
    }

    fn admit_census(&mut self, base: usize, census: Option<&UnitInputs>) {
        self.known.clear();
        let Some(census) = census else {
            return;
        };
        let seeds = census.seeds();
        let (Some(primary), Some(secondary)) = (
            engine_sites::at(base, carmy::VTABLE_RVA),
            engine_sites::at(base, carmy::SECONDARY_VTABLE_RVA),
        ) else {
            return;
        };
        if !matches!(census.outcome(), Outcome::Rows { len } if len == seeds.len())
            || engine_allocation::advisory(|| reserve(&mut self.known, seeds.len())).is_err()
        {
            return;
        }
        for seed in seeds {
            let (Some(handle), Some(location)) = (seed.handle, seed.location) else {
                continue;
            };
            if seed.pointer != 0
                && seed.primary_vtable == Some(primary as u64)
                && seed.secondary_vtable == Some(secondary as u64)
                && seed.class == Some(0)
                && handle == seed.division
                && handle >> 32 != 0
            {
                self.known
                    .push((seed.pointer, KnownUnit { handle, location }));
            }
        }
        self.known.sort_unstable_by_key(|entry| entry.0);
        let (mut write, mut read) = (0, 0);
        while read < self.known.len() {
            let entry = self.known[read];
            let mut end = read + 1;
            let mut agree = true;
            while end < self.known.len() && self.known[end].0 == entry.0 {
                agree &= self.known[end].1 == entry.1;
                end += 1;
            }
            if agree {
                self.known[write] = entry;
                write += 1;
            }
            read = end;
        }
        self.known.truncate(write);
    }
    pub fn outcomes(&self) -> [Outcome; N] {
        [self
            .terminal_failure
            .map_or(self.rows.outcome, |reason| Outcome::Unavailable { reason })]
    }
    pub fn land(&self) -> Result<&[(u32, u64)], &'static str> {
        match self.outcomes()[0] {
            Outcome::Rows { .. } => Ok(&self.land),
            Outcome::Unavailable { reason } => Err(reason),
            Outcome::Truncated { .. } => Err("border demand province unit order truncated"),
        }
    }

    fn build_row(&self, r: &UnitOrderRow) -> ProvinceUnitOrderRow {
        ProvinceUnitOrderRow {
            province: r.province,
            mixed: owned_vec(copy_vec(
                &self.arena.first[r.mixed[0]..r.mixed[0] + r.mixed[1]],
            )),
            naval: owned_vec(copy_vec(
                &self.arena.first[r.naval[0]..r.naval[0] + r.naval[1]],
            )),
        }
    }

    pub fn table_inputs(
        &self,
        projection: Option<&mut collector_projection::projection::Projection<'_>>,
    ) -> [replay_frame::frame::TableInput; N] {
        struct ProvinceOrderLedger {
            stamp: (u64, replay_data::BranchId, replay_data::Hour),
            generation: u64,
        }
        let Some(projection) = projection else {
            return [table::<tables::ProvinceUnitOrder, _>(
                self.outcomes()[0],
                &self.rows.rows,
                |r| self.build_row(r),
            )
            .into()];
        };
        [projection.timed(TableId::ProvinceUnitOrder, || {
            let prev = projection.take_custom::<ProvinceOrderLedger>(TableId::ProvinceUnitOrder);
            let outcome = self.outcomes()[0];
            if self.terminal_failure.is_none()
                && self.generation != 0
                && let Outcome::Rows { len } = outcome
                && len <= self.rows.rows.len()
                && let Some((token, _)) = projection.slice_meta(TableId::ProvinceUnitOrder)
                && let Some(prev) = prev.as_deref()
                && prev.stamp == token.baseline()
            {
                if self.base_generation == 0 && prev.generation == self.generation {
                    if let Ok(ledger) = engine_allocation::boxed(ProvinceOrderLedger {
                        stamp: projection.current_stamp(),
                        generation: self.generation,
                    }) {
                        projection.put_custom(TableId::ProvinceUnitOrder, ledger);
                    }
                    projection.note_compared(TableId::ProvinceUnitOrder, None);
                    return replay_frame::frame::TableInput::ComparedEqual(token);
                }
                if self.base_generation != 0
                    && prev.generation == self.base_generation
                    && !self.changed_provinces.is_empty()
                    && self
                        .changed_provinces
                        .windows(2)
                        .all(|pair| pair[0] < pair[1])
                    && self
                        .changed_provinces
                        .iter()
                        .all(|&id| id >= 1 && (id as usize) <= len)
                    && let Ok(mut keys) = engine_allocation::vec(self.changed_provinces.len())
                    && let Ok(mut rows) = engine_allocation::vec(self.changed_provinces.len())
                {
                    for &id in &self.changed_provinces {
                        let r = &self.rows.rows[id as usize - 1];
                        keys.push(u128::from(r.province));
                        rows.push(self.build_row(r));
                    }
                    if !collector_memory::terminal::failed() {
                        let update = std::sync::Arc::new(replay_data::sliced::SliceUpdate::keyed(
                            keys,
                            TableRows::ProvinceUnitOrder(rows),
                        ));
                        if let Ok(ledger) = engine_allocation::boxed(ProvinceOrderLedger {
                            stamp: projection.current_stamp(),
                            generation: self.generation,
                        }) {
                            projection.put_custom(TableId::ProvinceUnitOrder, ledger);
                        }
                        projection.note_compared(
                            TableId::ProvinceUnitOrder,
                            Some(self.changed_provinces.len()),
                        );
                        return replay_frame::frame::TableInput::SliceUpdate { token, update };
                    }
                }
            }
            let view = table::<tables::ProvinceUnitOrder, _>(outcome, &self.rows.rows, |r| {
                self.build_row(r)
            });
            match view {
                TableView::Complete(rows) => {
                    if self.terminal_failure.is_none()
                        && self.generation != 0
                        && let Ok(ledger) = engine_allocation::boxed(ProvinceOrderLedger {
                            stamp: projection.current_stamp(),
                            generation: self.generation,
                        })
                    {
                        projection.put_custom(TableId::ProvinceUnitOrder, ledger);
                    }
                    replay_frame::frame::TableInput::SharedComplete(std::sync::Arc::new(rows))
                }
                other => other.into(),
            }
        })]
    }
}

