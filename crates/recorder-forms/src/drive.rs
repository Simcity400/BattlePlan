use std::io;
use std::sync::{Arc, OnceLock};

use rayon::prelude::*;

use dataset::fold::{self, HOLDER_TABLES, Holders, Hour, Input};
use dataset::source::{self, Listings, StoreInputs};
use widget_data::model::{CodecError, Reader, Writer};
use dataset::{Facts, Fold, Identities, Registration, Stream};
use replay_columnar::manifest::Status;
use replay_columnar::store::Store;
use replay_data::rows::TableId;

pub(crate) const GAP: &str = "No session of this branch was recorded at this hour";

pub(crate) enum Folding {
    Chain(Box<dyn Fold>),
    Stream(Box<dyn Stream>),
    Frozen { raw_len: u32, compressed: Box<[u8]>, next_wake: Option<i32> },
    Off,
}

impl Folding {
    pub(crate) fn open(registration: Registration, instance: &dataset::Instance, facts: &Facts) -> Folding {
        match registration {
            Registration::Chain(dataset) => Folding::Chain((dataset.open)(instance, facts)),
            Registration::Stream(dataset) => Folding::Stream((dataset.open)(instance, facts)),
        }
    }

    pub(crate) fn is_frozen(&self) -> bool {
        matches!(self, Folding::Frozen { .. })
    }

    pub(crate) fn next_wake(&self) -> Option<i32> {
        match self {
            Folding::Chain(fold) => fold.next_wake(),
            Folding::Stream(stream) => stream.next_wake(),
            Folding::Frozen { next_wake, .. } => *next_wake,
            Folding::Off => Some(i32::MIN),
        }
    }

    pub(crate) fn try_freeze(&mut self) -> bool {
        if matches!(self, Folding::Frozen { .. } | Folding::Off) {
            return false;
        }
        let next_wake = self.next_wake();
        if next_wake == Some(i32::MIN) {
            return false;
        }
        self.freeze_with_wake(next_wake, 1024)
    }

    pub(crate) fn force_freeze(&mut self) -> bool {
        if matches!(self, Folding::Frozen { .. } | Folding::Off) {
            return false;
        }
        let next_wake = self.next_wake();
        self.freeze_with_wake(next_wake, 128)
    }

    fn freeze_with_wake(&mut self, next_wake: Option<i32>, min_bytes: usize) -> bool {
        let Some(records) = self.records() else {
            return false;
        };
        let mut w = Writer::default();
        crate::save::records(&mut w, &records);
        drop(records);
        if w.bytes.len() < min_bytes {
            return false;
        }
        let Ok(raw_len) = u32::try_from(w.bytes.len()) else {
            return false;
        };
        let Some(compressed) = recording_format::codec::zstd_compress_fast(&w.bytes) else {
            return false;
        };
        *self = Folding::Frozen { raw_len, compressed: compressed.into_boxed_slice(), next_wake };
        true
    }

    pub(crate) fn thaw(&mut self, registration: Registration, instance: &dataset::Instance, facts: &Facts, carry_kept: Option<bool>) -> Result<(), String> {
        let Folding::Frozen { raw_len, compressed, .. } = self else {
            return Ok(());
        };
        let raw = recording_format::codec::zstd_decompress_exact(compressed, *raw_len as usize)
            .map_err(|why| format!("frozen fold state does not decompress: {why}"))?;
        let mut r = Reader::new(&raw);
        let records = crate::save::records_of(&mut r).map_err(|why| format!("frozen fold state does not read: {why:?}"))?;
        drop(raw);
        let mut fold = Folding::open(registration, instance, facts);
        fold.import(&records)?;
        drop(records);
        if let Some(kept) = carry_kept {
            let _ = if kept { fold.changed_kept_with(&mut |_, _| {}) } else { fold.changed_with(&mut |_, _| {}) };
        }
        *self = fold;
        Ok(())
    }

    pub(crate) fn hour(&mut self, at: &Hour<'_>) {
        match self {
            Folding::Chain(fold) => fold.hour(at),
            Folding::Stream(stream) => stream.hour(at),
            Folding::Frozen { .. } | Folding::Off => {}
        }
    }

    pub(crate) fn records(&self) -> Option<Vec<(u128, Vec<u8>)>> {
        if let Folding::Frozen { raw_len, compressed, .. } = self {
            let raw = recording_format::codec::zstd_decompress_exact(compressed, *raw_len as usize).ok()?;
            let mut r = Reader::new(&raw);
            return crate::save::records_of(&mut r).ok();
        }
        let mut records = Vec::new();
        let mut put = |key: u128, record: &[u8]| records.push((key, record.to_vec()));
        let exported = match self {
            Folding::Chain(fold) => fold.export(&mut put),
            Folding::Stream(stream) => stream.export(&mut put),
            Folding::Frozen { .. } | Folding::Off => false,
        };
        exported.then_some(records)
    }

    pub(crate) fn changed_with(&mut self, put: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        match self {
            Folding::Chain(fold) => fold.changed(put),
            Folding::Stream(stream) => stream.changed(put),
            Folding::Frozen { .. } | Folding::Off => false,
        }
    }

    #[cfg(test)]
    pub(crate) fn changed(&mut self) -> Option<Vec<(u128, Option<Vec<u8>>)>> {
        let mut changed = Vec::new();
        let mut put = |key: u128, record: Option<&[u8]>| changed.push((key, record.map(<[u8]>::to_vec)));
        self.changed_with(&mut put).then_some(changed)
    }

    pub(crate) fn reach(&self) -> Option<u32> {
        match self {
            Folding::Chain(fold) => fold.reach(),
            Folding::Stream(stream) => stream.reach(),
            Folding::Frozen { .. } | Folding::Off => None,
        }
    }

    pub(crate) fn kept(&self) -> Option<Vec<(u128, Vec<u8>)>> {
        let mut records = Vec::new();
        let mut put = |key: u128, record: &[u8]| records.push((key, record.to_vec()));
        let exported = match self {
            Folding::Chain(fold) => fold.export_kept(&mut put),
            Folding::Stream(stream) => stream.export_kept(&mut put),
            Folding::Frozen { .. } | Folding::Off => false,
        };
        exported.then_some(records)
    }

    pub(crate) fn changed_kept_with(&mut self, put: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        match self {
            Folding::Chain(fold) => fold.changed_kept(put),
            Folding::Stream(stream) => stream.changed_kept(put),
            Folding::Frozen { .. } | Folding::Off => false,
        }
    }

    pub(crate) fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        match self {
            Folding::Chain(fold) => fold.import_kept(records),
            Folding::Stream(stream) => stream.import_kept(records),
            Folding::Frozen { .. } | Folding::Off => Ok(()),
        }
    }

    pub(crate) fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        match self {
            Folding::Chain(fold) => fold.import(records),
            Folding::Stream(stream) => stream.import(records),
            Folding::Frozen { .. } | Folding::Off => Ok(()),
        }
    }

    pub(crate) fn joined(&mut self, missed: bool) {
        match self {
            Folding::Chain(fold) => fold.joined(missed),
            Folding::Stream(stream) => stream.joined(missed),
            Folding::Frozen { .. } | Folding::Off => {}
        }
    }

    pub(crate) fn gap(&mut self, hour: i32) {
        match self {
            Folding::Chain(fold) => fold.gap_at(hour, GAP),
            Folding::Stream(stream) => stream.gap(hour, GAP),
            Folding::Frozen { .. } | Folding::Off => {}
        }
    }

    pub(crate) fn shed_caches(&mut self) {
        match self {
            Folding::Chain(fold) => fold.shed(),
            Folding::Stream(stream) => stream.shed(),
            Folding::Frozen { .. } | Folding::Off => {}
        }
    }

    pub(crate) fn shrink_keys(&mut self) {
        match self {
            Folding::Chain(fold) => {
                if let Some(keys) = fold.keys_mut() {
                    keys.shrink_excess();
                }
            }
            Folding::Stream(stream) => {
                if let Some(keys) = stream.keys_mut() {
                    keys.shrink_excess();
                }
            }
            Folding::Frozen { .. } | Folding::Off => {}
        }
    }
}

fn resuming(at: Hour<'_>, resumed: bool) -> Hour<'_> {
    if resumed { at.resuming() } else { at }
}

fn declared(input: &Input) -> Vec<usize> {
    let mut fields: Vec<usize> = input.columns.iter().map(|name| fold::column(input.table, name)).collect();
    fields.sort_unstable();
    fields
}

fn field_mask_of(cols: &[usize]) -> u64 {
    let mut mask = 0u64;
    for &col in cols {
        if col < 64 {
            mask |= 1u64 << col;
        }
    }
    mask
}

const PARALLEL_ROWS: usize = 2048;

fn fold_pool() -> Option<&'static rayon::ThreadPool> {
    static POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        let threads = std::thread::available_parallelism().map_or(1, usize::from).min(6);
        (threads > 1).then(|| rayon::ThreadPoolBuilder::new().num_threads(threads).build().ok()).flatten()
    })
    .as_ref()
}

fn live_rows(store: &Store, tables: &[(TableId, Vec<usize>, bool)]) -> usize {
    tables.iter().filter_map(|(table, ..)| store.table_state(table.index())).map(|state| state.live().count()).sum()
}

pub(crate) struct Driver {
    tables: Vec<(TableId, Vec<usize>, bool)>,
    maps: Vec<Vec<usize>>,
    fields: Vec<Vec<Vec<usize>>>,
    field_masks: Vec<Vec<u64>>,
    lends: Vec<bool>,
    holder_tables: Option<[usize; 2]>,
    holder_fields: Vec<Vec<usize>>,
    holder_field_masks: Vec<u64>,
    holders: Holders,
    identities: Arc<Identities>,
    inputs: Option<StoreInputs>,
    before: Vec<Option<Status>>,
    held: Option<(Listings, Vec<Option<Status>>)>,
    tick: u64,
    parallel: bool,
    pool: Option<rayon::ThreadPool>,
    pool_threads: usize,
    live_lanes: Vec<rayon::ThreadPool>,
}

impl Driver {
    pub(crate) fn new(registrations: &[Registration], facts: &Facts) -> Driver {
        Self::build(registrations, facts, true)
    }

    pub(crate) fn new_serial(registrations: &[Registration], facts: &Facts) -> Driver {
        Self::build(registrations, facts, false)
    }

    fn build(registrations: &[Registration], facts: &Facts, parallel: bool) -> Driver {
        let mut tables: Vec<(TableId, Vec<usize>, bool)> = Vec::new();
        for input in registrations.iter().flat_map(|registration| registration.inputs()) {
            let columns = input.columns.iter().map(|name| fold::column(input.table, name));
            match tables.iter_mut().find(|(table, ..)| *table == input.table) {
                Some((_, held, keyed)) => {
                    held.extend(columns);
                    *keyed |= input.keyed;
                }
                None => tables.push((input.table, columns.collect(), input.keyed)),
            }
        }
        for (_, columns, _) in &mut tables {
            columns.sort_unstable();
            columns.dedup();
        }
        let at = |table: TableId| tables.iter().position(|(held, ..)| *held == table);
        let maps = registrations.iter().map(|registration| registration.inputs().iter().map(|input| at(input.table).unwrap_or(0)).collect()).collect();
        let fields: Vec<Vec<Vec<usize>>> = registrations.iter().map(|registration| registration.inputs().iter().map(declared).collect()).collect();
        let field_masks: Vec<Vec<u64>> = fields.iter().map(|reg| reg.iter().map(|cols| field_mask_of(cols)).collect()).collect();
        let holder_fields: Vec<Vec<usize>> = HOLDER_TABLES.iter().map(declared).collect();
        let holder_field_masks: Vec<u64> = holder_fields.iter().map(|cols| field_mask_of(cols)).collect();
        let declares = |registration: &Registration, holder: &Input| {
            registration.inputs().iter().any(|input| input.table == holder.table && (input.keyed || !holder.keyed) && holder.columns.iter().all(|column| input.columns.contains(column)))
        };
        let lends: Vec<bool> = registrations.iter().map(|registration| HOLDER_TABLES.iter().all(|holder| declares(registration, holder))).collect();
        let holder_tables = at(TableId::TagHolders).zip(at(TableId::TagNames)).map(|(tags, names)| [tags, names]).filter(|_| lends.contains(&true));
        Driver {
            tables,
            maps,
            fields,
            field_masks,
            lends,
            holder_tables,
            holder_fields,
            holder_field_masks,
            holders: Holders::default(),
            identities: Arc::clone(&facts.identities),
            inputs: None,
            before: Vec::new(),
            held: None,
            tick: 0,
            parallel: parallel && registrations.len() >= 16,
            pool: None,
            pool_threads: 0,
            live_lanes: Vec::new(),
        }
    }

    pub(crate) fn tables(&self) -> &[(TableId, Vec<usize>, bool)] {
        &self.tables
    }

    pub(crate) fn keyed(&self) -> impl Iterator<Item = TableId> + '_ {
        self.tables.iter().filter(|(_, _, keyed)| *keyed).map(|(table, ..)| *table)
    }

    pub(crate) fn shed_lanes<T: Send>(&self, items: &mut [T], shed_one: impl Fn(&mut T) + Sync, collect: &(dyn Fn() + Sync)) {
        if self.live_lanes.is_empty() {
            for item in items.iter_mut() {
                shed_one(item);
            }
            if let Some(pool) = self.pool.as_ref() {
                pool.broadcast(|_| collect());
            }
            collect();
            return;
        }
        let lanes = self.live_lanes.len() + 1;
        let n = items.len();
        struct SharedSlice<'a, T> {
            ptr: *mut T,
            len: usize,
            _marker: std::marker::PhantomData<&'a mut [T]>,
        }
        // SAFETY: lane `l` accesses only indices `i` where `i % lanes == l`, which are pairwise disjoint.
        unsafe impl<T: Send> Sync for SharedSlice<'_, T> {}
        impl<T> SharedSlice<'_, T> {
            #[inline]
            unsafe fn get_mut(&self, idx: usize) -> &mut T {
                debug_assert!(idx < self.len);
                // SAFETY: caller guarantees `idx < self.len` and exclusive access to `idx`.
                unsafe { &mut *self.ptr.add(idx) }
            }
        }
        let shared = SharedSlice { ptr: items.as_mut_ptr(), len: n, _marker: std::marker::PhantomData };
        let run_lane = |lane: usize| {
            let mut idx = lane;
            while idx < n {
                // SAFETY: `idx < n` and `idx % lanes == lane` is unique to this lane.
                let item = unsafe { shared.get_mut(idx) };
                shed_one(item);
                idx += lanes;
            }
            collect();
        };
        fn spawn_lanes<'a, F: Fn(usize) + Sync + 'a>(pools: &[rayon::ThreadPool], lane: usize, work: &'a F) {
            if let Some((pool, rest)) = pools.split_first() {
                pool.in_place_scope(|s| {
                    s.spawn(move |_| work(lane));
                    spawn_lanes(rest, lane + 1, work);
                });
            } else {
                work(0);
            }
        }
        spawn_lanes(&self.live_lanes, 1, &run_lane);
        if let Some(pool) = self.pool.as_ref() {
            pool.broadcast(|_| collect());
        }
    }

    pub(crate) fn ensure_live_pool(&mut self) -> bool {
        if !self.parallel || self.maps.len() < 16 {
            return false;
        }
        if self.live_lanes.is_empty() {
            let workers = (std::thread::available_parallelism().map_or(1, usize::from) / 4).clamp(1, 3);
            for _ in 0..workers {
                if let Ok(pool) = rayon::ThreadPoolBuilder::new().num_threads(1).build() {
                    self.live_lanes.push(pool);
                }
            }
        }
        !self.live_lanes.is_empty()
    }

    pub(crate) fn use_parallel(&mut self, first: bool) -> bool {
        if !self.parallel || first || job_priority::is_background_thread() || self.maps.len() < 16 {
            return false;
        }
        let desired = std::thread::available_parallelism().map_or(1, usize::from).min(4);
        if desired <= 1 {
            return false;
        }
        if self.pool_threads < desired {
            self.pool = rayon::ThreadPoolBuilder::new().num_threads(desired).build().ok();
            self.pool_threads = if self.pool.is_some() { desired } else { 0 };
        }
        self.pool.is_some()
    }

    pub(crate) fn begin_run(&mut self) {
        self.inputs = None;
        self.held = None;
        self.holders.gap();
    }

    pub(crate) fn save(&self, w: &mut Writer) {
        match &self.held {
            Some((listings, statuses)) => {
                w.opt(&Some(listings), |w, listings| listings.put(w));
                w.list(statuses, |w, &status| source::put_status(w, status));
            }
            None => {
                w.opt(&self.inputs.as_ref().map(StoreInputs::listings), |w, listings| listings.put(w));
                w.list(&self.before, |w, &status| source::put_status(w, status));
            }
        }
    }

    pub(crate) fn set_held(&mut self, listings: Listings, statuses: Vec<Option<Status>>) {
        self.inputs = None;
        self.held = Some((listings, statuses));
    }

    pub(crate) fn prime_prev(&mut self, prev: i32, store: &Store, mut step_seeded: impl FnMut(usize, &Hour<'_>)) -> io::Result<()> {
        let mut inputs = StoreInputs::new(store, &self.tables);
        self.before = vec![None; self.tables.len()];
        self.held = None;
        self.holders.gap();
        inputs.hour(store, true)?;
        self.tick = self.tick.wrapping_add(1).max(1);
        let tick = self.tick;
        if let Some(map) = self.holder_tables {
            let at = Hour::stored(prev, true, inputs.inputs(), store, &map, &self.before).projecting_with_masks(&self.holder_fields, &self.holder_field_masks);
            self.holders.update(&at.input(0), &at.input(1), prev, &self.identities);
        }
        for (idx, (((map, fields), masks), &lends)) in self.maps.iter().zip(&self.fields).zip(&self.field_masks).zip(&self.lends).enumerate() {
            let at = Hour::stored(prev, true, inputs.inputs(), store, map, &self.before).at_tick(tick).projecting_with_masks(fields, masks);
            let at = if lends { at.lending(&self.holders) } else { at };
            step_seeded(idx, &at);
        }
        inputs.statuses(store, &mut self.before);
        self.inputs = Some(inputs);
        Ok(())
    }

    pub(crate) fn resume(&mut self, r: &mut Reader<'_>) -> Result<(), CodecError> {
        let listings = r.opt(Listings::take)?;
        let statuses = r.list(source::take_status)?;
        self.inputs = None;
        self.holders.gap();
        self.held = listings.map(|listings| (listings, statuses));
        Ok(())
    }

    pub(crate) fn hour(&mut self, hour: i32, first: bool, store: &Store, folds: &mut [&mut Folding]) -> io::Result<()> {
        self.hour_with(hour, first, store, folds, |fold, at| fold.hour(at), || ())?;
        Ok(())
    }

    pub(crate) fn drive_serial<R>(&mut self, hour: i32, first: bool, store: &Store, step: impl FnMut(usize, &Hour<'_>) -> io::Result<()>, extra: impl FnOnce() -> R) -> io::Result<R> {
        self.drive_serial_inner(hour, first, false, store, step, extra)
    }

    pub(crate) fn drive_batch_hour(&mut self, hour: i32, first: bool, force_resumed: bool, store: &Store, step: impl FnMut(usize, &Hour<'_>) -> io::Result<()>) -> io::Result<()> {
        self.drive_serial_inner(hour, first, force_resumed, store, step, || ())
    }

    fn drive_serial_inner<R>(&mut self, hour: i32, first: bool, force_resumed: bool, store: &Store, mut step: impl FnMut(usize, &Hour<'_>) -> io::Result<()>, extra: impl FnOnce() -> R) -> io::Result<R> {
        let rebuilt = first || self.inputs.is_none();
        let mut resumed = force_resumed && !first;
        if rebuilt {
            let mut inputs = StoreInputs::new(store, &self.tables);
            self.before = vec![None; self.tables.len()];
            if let Some((listings, statuses)) = self.held.take().filter(|_| !first) {
                inputs.restore(store, &listings)?;
                if statuses.len() != self.before.len() {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, format!("the saved forms read {} input tables and this build reads {}", statuses.len(), self.before.len())));
                }
                self.before = statuses;
                resumed = true;
            }
            self.inputs = Some(inputs);
        }
        let fresh = first;
        self.tick = self.tick.wrapping_add(1).max(1);
        let tick = self.tick;
        let Some(inputs) = self.inputs.as_mut() else { return Ok(extra()) };
        {
            let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("forms:store_inputs"), engine_allocation::labels::Kind::Operator);
            if resumed {
                inputs.resumed_hour(store)?;
            } else {
                inputs.hour(store, rebuilt)?;
            }
        }
        let inputs = &*inputs;
        if let Some(map) = self.holder_tables {
            let at = resuming(Hour::stored(hour, fresh, inputs.inputs(), store, &map, &self.before).projecting_with_masks(&self.holder_fields, &self.holder_field_masks), resumed);
            self.holders.update(&at.input(0), &at.input(1), hour, &self.identities);
        }
        for (idx, (((map, fields), masks), &lends)) in self.maps.iter().zip(&self.fields).zip(&self.field_masks).zip(&self.lends).enumerate() {
            let at = resuming(Hour::stored(hour, fresh, inputs.inputs(), store, map, &self.before).at_tick(tick).projecting_with_masks(fields, masks), resumed);
            let at = if lends { at.lending(&self.holders) } else { at };
            step(idx, &at)?;
        }
        let out = {
            let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("forms:engaged"), engine_allocation::labels::Kind::Operator);
            extra()
        };
        inputs.statuses(store, &mut self.before);
        Ok(out)
    }

    pub(crate) fn hour_with<T: Send, R: Send>(&mut self, hour: i32, first: bool, store: &Store, items: &mut [T], step: impl Fn(&mut T, &Hour<'_>) + Sync, extra: impl FnOnce() -> R + Send) -> io::Result<R> {
        let rebuilt = first || self.inputs.is_none();
        let mut resumed = false;
        if rebuilt {
            let mut inputs = StoreInputs::new(store, &self.tables);
            self.before = vec![None; self.tables.len()];
            if let Some((listings, statuses)) = self.held.take().filter(|_| !first) {
                inputs.restore(store, &listings)?;
                if statuses.len() != self.before.len() {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, format!("the saved forms read {} input tables and this build reads {}", statuses.len(), self.before.len())));
                }
                self.before = statuses;
                resumed = true;
            }
            self.inputs = Some(inputs);
        }
        let fresh = first;
        self.tick = self.tick.wrapping_add(1).max(1);
        let tick = self.tick;
        let Some(inputs) = self.inputs.as_mut() else { return Ok(extra()) };
        {
            let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("forms:store_inputs"), engine_allocation::labels::Kind::Operator);
            if resumed {
                inputs.resumed_hour(store)?;
            } else {
                inputs.hour(store, rebuilt)?;
            }
        }
        let _ = self.use_parallel(fresh);
        let inputs = self.inputs.as_ref().expect("inputs initialized");
        if let Some(map) = self.holder_tables {
            let at = resuming(Hour::stored(hour, fresh, inputs.inputs(), store, &map, &self.before).projecting_with_masks(&self.holder_fields, &self.holder_field_masks), resumed);
            self.holders.update(&at.input(0), &at.input(1), hour, &self.identities);
        }
        let pool = (self.parallel && !fresh && !job_priority::is_background_thread() && live_rows(store, &self.tables) >= PARALLEL_ROWS)
            .then(fold_pool)
            .flatten();
        let out = if let Some(pool) = pool {
            let context = job_priority::context();
            let inputs_slice = inputs.inputs();
            let before = &self.before;
            let holders = &self.holders;
            pool.install(|| {
                let (out, ()) = rayon::join(
                    || job_priority::with_context(context, extra),
                    || {
                        items
                            .par_iter_mut()
                            .zip(&self.maps)
                            .zip(&self.fields)
                            .zip(&self.field_masks)
                            .zip(&self.lends)
                            .for_each(|((((item, map), fields), masks), &lends)| {
                                job_priority::with_context(context, || {
                                    let at = resuming(Hour::stored(hour, fresh, inputs_slice, store, map, before).at_tick(tick).projecting_with_masks(fields, masks), resumed);
                                    let at = if lends { at.lending(holders) } else { at };
                                    step(item, &at);
                                });
                            });
                    },
                );
                out
            })
        } else {
            for ((((item, map), fields), masks), &lends) in items.iter_mut().zip(&self.maps).zip(&self.fields).zip(&self.field_masks).zip(&self.lends) {
                let at = resuming(Hour::stored(hour, fresh, inputs.inputs(), store, map, &self.before).at_tick(tick).projecting_with_masks(fields, masks), resumed);
                let at = if lends { at.lending(&self.holders) } else { at };
                step(item, &at);
            }
            let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("forms:engaged"), engine_allocation::labels::Kind::Operator);
            extra()
        };
        inputs.statuses(store, &mut self.before);
        Ok(out)
    }

    #[expect(clippy::too_many_arguments, reason = "Static two-lane live driver threads store inputs, fold callback, write callback, and engaged hook together")]
    pub(crate) fn hour_two_lane<T: Send, R: Send>(
        &mut self,
        hour: i32,
        first: bool,
        store: &Store,
        items: &mut [T],
        fold_step: impl Fn(&mut T, &Hour<'_>) + Sync,
        mut write_step: impl FnMut(&mut T) -> io::Result<()>,
        extra: impl FnOnce() -> R + Send,
    ) -> io::Result<R> {
        let rebuilt = first || self.inputs.is_none();
        let mut resumed = false;
        if rebuilt {
            let mut inputs = StoreInputs::new(store, &self.tables);
            self.before = vec![None; self.tables.len()];
            if let Some((listings, statuses)) = self.held.take().filter(|_| !first) {
                inputs.restore(store, &listings)?;
                if statuses.len() != self.before.len() {
                    return Err(io::Error::new(io::ErrorKind::InvalidData, format!("the saved forms read {} input tables and this build reads {}", statuses.len(), self.before.len())));
                }
                self.before = statuses;
                resumed = true;
            }
            self.inputs = Some(inputs);
        }
        let fresh = first;
        self.tick = self.tick.wrapping_add(1).max(1);
        let tick = self.tick;
        let Some(inputs) = self.inputs.as_mut() else { return Ok(extra()) };
        {
            let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("forms:store_inputs"), engine_allocation::labels::Kind::Operator);
            if resumed {
                inputs.resumed_hour(store)?;
            } else {
                inputs.hour(store, rebuilt)?;
            }
        }
        let _ = self.ensure_live_pool();
        let inputs = self.inputs.as_ref().expect("inputs initialized");
        if let Some(map) = self.holder_tables {
            let at = resuming(Hour::stored(hour, fresh, inputs.inputs(), store, &map, &self.before).projecting_with_masks(&self.holder_fields, &self.holder_field_masks), resumed);
            self.holders.update(&at.input(0), &at.input(1), hour, &self.identities);
        }
        if self.live_lanes.is_empty() {
            for ((((item, map), fields), masks), &lends) in items.iter_mut().zip(&self.maps).zip(&self.fields).zip(&self.field_masks).zip(&self.lends) {
                let at = resuming(Hour::stored(hour, fresh, inputs.inputs(), store, map, &self.before).at_tick(tick).projecting_with_masks(fields, masks), resumed);
                let at = if lends { at.lending(&self.holders) } else { at };
                fold_step(item, &at);
                write_step(item)?;
            }
            let out = extra();
            inputs.statuses(store, &mut self.before);
            return Ok(out);
        }
        let context = job_priority::context();
        let inputs_slice = inputs.inputs();
        let before = &self.before;
        let holders = &self.holders;
        let lanes = self.live_lanes.len() + 1;
        let n = items.len();
        let out = if fresh {
            for (idx, item) in items.iter_mut().enumerate() {
                let lane = idx % lanes;
                if lane == 0 {
                    let at = resuming(Hour::stored(hour, fresh, inputs_slice, store, &self.maps[idx], before).at_tick(tick).projecting_with_masks(&self.fields[idx], &self.field_masks[idx]), resumed);
                    let at = if self.lends[idx] { at.lending(holders) } else { at };
                    fold_step(item, &at);
                } else {
                    self.live_lanes[lane - 1].install(|| {
                        job_priority::with_context(context, || {
                            let at = resuming(Hour::stored(hour, fresh, inputs_slice, store, &self.maps[idx], before).at_tick(tick).projecting_with_masks(&self.fields[idx], &self.field_masks[idx]), resumed);
                            let at = if self.lends[idx] { at.lending(holders) } else { at };
                            fold_step(item, &at);
                        });
                    });
                }
                write_step(item)?;
            }
            for pool in &self.live_lanes {
                pool.install(engine_allocation::collect_now);
            }
            extra()
        } else {
            struct SharedMut<'a, T> {
                ptr: *mut T,
                len: usize,
                _marker: std::marker::PhantomData<&'a mut [T]>,
            }
            // SAFETY: lane `l` accesses only indices `i` where `i % lanes == l`, which are pairwise disjoint.
            unsafe impl<T: Send> Sync for SharedMut<'_, T> {}
            impl<T> SharedMut<'_, T> {
                #[inline]
                unsafe fn get_mut(&self, idx: usize) -> &mut T {
                    debug_assert!(idx < self.len);
                    // SAFETY: caller guarantees `idx < self.len` and exclusive access to `idx`.
                    unsafe { &mut *self.ptr.add(idx) }
                }
            }
            fn run_workers<'a, F: Fn(usize) + Sync + 'a>(pools: &[rayon::ThreadPool], lane: usize, work: &'a F, main: impl FnOnce()) {
                if let Some((pool, rest)) = pools.split_first() {
                    pool.in_place_scope(|s| {
                        s.spawn(move |_| work(lane));
                        run_workers(rest, lane + 1, work, main);
                    });
                } else {
                    main();
                }
            }
            let extra_claimed = std::sync::atomic::AtomicBool::new(false);
            let extra_slot = std::sync::Mutex::new(Some(extra));
            let computed = std::sync::Mutex::new(None::<R>);
            let maps = &self.maps;
            let fields = &self.fields;
            let field_masks = &self.field_masks;
            let lends = &self.lends;
            let shared = SharedMut { ptr: items.as_mut_ptr(), len: n, _marker: std::marker::PhantomData };
            let run_lane = |lane: usize| {
                job_priority::with_context(context, || {
                    let mut idx = lane;
                    while idx < n {
                        // SAFETY: each `idx < n` with `idx % lanes == lane` belongs exclusively to `lane`.
                        let item = unsafe { shared.get_mut(idx) };
                        let at = resuming(
                            Hour::stored(hour, fresh, inputs_slice, store, &maps[idx], before)
                                .at_tick(tick)
                                .projecting_with_masks(&fields[idx], &field_masks[idx]),
                            resumed,
                        );
                        let at = if lends[idx] { at.lending(holders) } else { at };
                        fold_step(item, &at);
                        idx += lanes;
                    }
                    if !extra_claimed.swap(true, std::sync::atomic::Ordering::AcqRel)
                        && let Some(run_extra) = extra_slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
                    {
                        let res = run_extra();
                        *computed.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(res);
                    }
                });
            };
            run_workers(&self.live_lanes, 1, &run_lane, || run_lane(0));
            for item in items.iter_mut() {
                write_step(item)?;
            }
            computed.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner).expect("extra ran")
        };
        inputs.statuses(store, &mut self.before);
        Ok(out)
    }
}
