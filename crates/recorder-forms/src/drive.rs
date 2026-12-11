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

pub(crate) const GAP: &str = "This hour was not recorded";

pub(crate) enum Folding {
    Chain(Box<dyn Fold>),
    Stream(Box<dyn Stream>),
    Off,
}

impl Folding {
    pub(crate) fn open(registration: Registration, instance: &dataset::Instance, facts: &Facts) -> Folding {
        match registration {
            Registration::Chain(dataset) => Folding::Chain((dataset.open)(instance, facts)),
            Registration::Stream(dataset) => Folding::Stream((dataset.open)(instance, facts)),
        }
    }

    pub(crate) fn hour(&mut self, at: &Hour<'_>) {
        match self {
            Folding::Chain(fold) => fold.hour(at),
            Folding::Stream(stream) => stream.hour(at),
            Folding::Off => {}
        }
    }

    pub(crate) fn records(&self) -> Option<Vec<(u128, Vec<u8>)>> {
        let mut records = Vec::new();
        let mut put = |key: u128, record: &[u8]| records.push((key, record.to_vec()));
        let exported = match self {
            Folding::Chain(fold) => fold.export(&mut put),
            Folding::Stream(stream) => stream.export(&mut put),
            Folding::Off => false,
        };
        exported.then_some(records)
    }

    pub(crate) fn changed_with(&mut self, put: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        match self {
            Folding::Chain(fold) => fold.changed(put),
            Folding::Stream(stream) => stream.changed(put),
            Folding::Off => false,
        }
    }

    #[cfg(test)]
    pub(crate) fn changed(&mut self) -> Option<Vec<(u128, Option<Vec<u8>>)>> {
        let mut changed = Vec::new();
        let mut put = |key: u128, record: Option<&[u8]>| changed.push((key, record.map(<[u8]>::to_vec)));
        self.changed_with(&mut put).then_some(changed)
    }

    pub(crate) fn takes_up_load_hour(&self) -> bool {
        match self {
            Folding::Chain(fold) => fold.takes_up_load_hour(),
            Folding::Stream(stream) => stream.takes_up_load_hour(),
            Folding::Off => false,
        }
    }

    pub(crate) fn reach(&self) -> Option<u32> {
        match self {
            Folding::Chain(fold) => fold.reach(),
            Folding::Stream(stream) => stream.reach(),
            Folding::Off => None,
        }
    }

    pub(crate) fn kept(&self) -> Option<Vec<(u128, Vec<u8>)>> {
        let mut records = Vec::new();
        let mut put = |key: u128, record: &[u8]| records.push((key, record.to_vec()));
        let exported = match self {
            Folding::Chain(fold) => fold.export_kept(&mut put),
            Folding::Stream(stream) => stream.export_kept(&mut put),
            Folding::Off => false,
        };
        exported.then_some(records)
    }

    pub(crate) fn changed_kept_with(&mut self, put: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        match self {
            Folding::Chain(fold) => fold.changed_kept(put),
            Folding::Stream(stream) => stream.changed_kept(put),
            Folding::Off => false,
        }
    }

    pub(crate) fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        match self {
            Folding::Chain(fold) => fold.import_kept(records),
            Folding::Stream(stream) => stream.import_kept(records),
            Folding::Off => Ok(()),
        }
    }

    pub(crate) fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        match self {
            Folding::Chain(fold) => fold.import(records),
            Folding::Stream(stream) => stream.import(records),
            Folding::Off => Ok(()),
        }
    }

    pub(crate) fn joined(&mut self, seam: dataset::fold::Seam) {
        match self {
            Folding::Chain(fold) => fold.joined(seam),
            Folding::Stream(stream) => stream.joined(seam),
            Folding::Off => {}
        }
    }

    pub(crate) fn gap(&mut self, hour: i32) {
        match self {
            Folding::Chain(fold) => fold.gap_at(hour, GAP),
            Folding::Stream(stream) => stream.gap(hour, GAP),
            Folding::Off => {}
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
    parallel: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct PreparedHour {
    hour: i32,
    fresh: bool,
    resumed: bool,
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
            parallel: parallel && registrations.len() >= 16,
        }
    }

    pub(crate) fn tables(&self) -> &[(TableId, Vec<usize>, bool)] {
        &self.tables
    }

    pub(crate) fn keyed(&self) -> impl Iterator<Item = TableId> + '_ {
        self.tables.iter().filter(|(_, _, keyed)| *keyed).map(|(table, ..)| *table)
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

    pub(crate) fn resume(&mut self, r: &mut Reader<'_>) -> Result<(), CodecError> {
        let listings = r.opt(Listings::take)?;
        let statuses = r.list(source::take_status)?;
        self.inputs = None;
        self.holders.gap();
        self.held = listings.map(|listings| (listings, statuses));
        Ok(())
    }

    pub(crate) fn prepare_hour(&mut self, hour: i32, first: bool, store: &Store) -> io::Result<PreparedHour> {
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
        if let Some(inputs) = self.inputs.as_mut() {
            if resumed {
                inputs.resumed_hour(store)?;
            } else {
                inputs.hour(store, rebuilt)?;
            }
            if let Some(map) = self.holder_tables {
                let at = resuming(Hour::stored(hour, first, inputs.inputs(), store, &map, &self.before).projecting_with_masks(&self.holder_fields, &self.holder_field_masks), resumed);
                self.holders.update(&at.input(0), &at.input(1), hour, &self.identities);
            }
        }
        Ok(PreparedHour { hour, fresh: first, resumed })
    }

    pub(crate) fn step_dataset(&self, prepared: PreparedHour, index: usize, store: &Store, fold: &mut Folding) {
        let Some(inputs) = self.inputs.as_ref() else { return };
        let at = resuming(
            Hour::stored(prepared.hour, prepared.fresh, inputs.inputs(), store, &self.maps[index], &self.before).projecting_with_masks(&self.fields[index], &self.field_masks[index]),
            prepared.resumed,
        );
        let at = if self.lends[index] { at.lending(&self.holders) } else { at };
        fold.hour(&at);
    }

    pub(crate) fn finish_hour(&mut self, store: &Store) {
        if let Some(inputs) = self.inputs.as_ref() {
            inputs.statuses(store, &mut self.before);
        }
    }

    pub(crate) fn hour(&mut self, hour: i32, first: bool, store: &Store, folds: &mut [&mut Folding]) -> io::Result<()> {
        self.hour_with(hour, first, store, folds, || ())?;
        Ok(())
    }

    pub(crate) fn hour_with<R: Send>(&mut self, hour: i32, first: bool, store: &Store, folds: &mut [&mut Folding], extra: impl FnOnce() -> R + Send) -> io::Result<R> {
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
        let Some(inputs) = self.inputs.as_mut() else { return Ok(extra()) };
        if resumed {
            inputs.resumed_hour(store)?;
        } else {
            inputs.hour(store, rebuilt)?;
        }
        let inputs = &*inputs;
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
                        folds
                            .par_iter_mut()
                            .zip(&self.maps)
                            .zip(&self.fields)
                            .zip(&self.field_masks)
                            .zip(&self.lends)
                            .for_each(|((((fold, map), fields), masks), &lends)| {
                                job_priority::with_context(context, || {
                                    let at = resuming(Hour::stored(hour, fresh, inputs_slice, store, map, before).projecting_with_masks(fields, masks), resumed);
                                    let at = if lends { at.lending(holders) } else { at };
                                    fold.hour(&at);
                                });
                            });
                    },
                );
                out
            })
        } else {
            for ((((fold, map), fields), masks), &lends) in folds.iter_mut().zip(&self.maps).zip(&self.fields).zip(&self.field_masks).zip(&self.lends) {
                let at = resuming(Hour::stored(hour, fresh, inputs.inputs(), store, map, &self.before).projecting_with_masks(fields, masks), resumed);
                let at = if lends { at.lending(&self.holders) } else { at };
                fold.hour(&at);
            }
            extra()
        };
        inputs.statuses(store, &mut self.before);
        Ok(out)
    }
}
