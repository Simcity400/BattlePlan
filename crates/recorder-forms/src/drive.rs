use std::io;
use std::sync::Arc;

use dataset::fold::{self, HOLDER_TABLES, Holders, Hour, Input};
use dataset::source::{self, Listings, StoreInputs};
use widget_core::model::{CodecError, Reader, Writer};
use dataset::{Facts, Fold, Identities, Registration, Stream};
use replay_columnar::manifest::Status;
use replay_columnar::store::Store;
use replay_data::rows::TableId;

pub(crate) const GAP: &str = "No session of this branch was recorded at this hour";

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

    pub(crate) fn changed(&mut self) -> Option<Vec<(u128, Option<Vec<u8>>)>> {
        let mut changed = Vec::new();
        let mut put = |key: u128, record: Option<&[u8]>| changed.push((key, record.map(<[u8]>::to_vec)));
        let known = match self {
            Folding::Chain(fold) => fold.changed(&mut put),
            Folding::Stream(stream) => stream.changed(&mut put),
            Folding::Off => false,
        };
        known.then_some(changed)
    }

    pub(crate) fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        match self {
            Folding::Chain(fold) => fold.import(records),
            Folding::Stream(stream) => stream.import(records),
            Folding::Off => Ok(()),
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

pub(crate) struct Driver {
    tables: Vec<(TableId, Vec<usize>, bool)>,
    maps: Vec<Vec<usize>>,
    fields: Vec<Vec<Vec<usize>>>,
    lends: Vec<bool>,
    holder_tables: Option<[usize; 2]>,
    holder_fields: Vec<Vec<usize>>,
    holders: Holders,
    identities: Arc<Identities>,
    inputs: Option<StoreInputs>,
    before: Vec<Option<Status>>,
    held: Option<(Listings, Vec<Option<Status>>)>,
}

impl Driver {
    pub(crate) fn new(registrations: &[Registration], facts: &Facts) -> Driver {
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
        let fields = registrations.iter().map(|registration| registration.inputs().iter().map(declared).collect()).collect();
        let holder_fields = HOLDER_TABLES.iter().map(declared).collect();
        let declares = |registration: &Registration, holder: &Input| {
            registration.inputs().iter().any(|input| input.table == holder.table && (input.keyed || !holder.keyed) && holder.columns.iter().all(|column| input.columns.contains(column)))
        };
        let lends: Vec<bool> = registrations.iter().map(|registration| HOLDER_TABLES.iter().all(|holder| declares(registration, holder))).collect();
        let holder_tables = at(TableId::TagHolders).zip(at(TableId::TagNames)).map(|(tags, names)| [tags, names]).filter(|_| lends.contains(&true));
        Driver {
            tables,
            maps,
            fields,
            lends,
            holder_tables,
            holder_fields,
            holders: Holders::default(),
            identities: Arc::clone(&facts.identities),
            inputs: None,
            before: Vec::new(),
            held: None,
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

    pub(crate) fn hour(&mut self, hour: i32, first: bool, store: &Store, folds: &mut [&mut Folding]) -> io::Result<()> {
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
        let Some(inputs) = self.inputs.as_mut() else { return Ok(()) };
        if resumed {
            inputs.resumed_hour(store)?;
        } else {
            inputs.hour(store, rebuilt)?;
        }
        let inputs = &*inputs;
        if let Some(map) = self.holder_tables {
            let at = resuming(Hour::stored(hour, fresh, inputs.inputs(), store, &map, &self.before).projecting(&self.holder_fields), resumed);
            self.holders.update(&at.input(0), &at.input(1), hour, &self.identities);
        }
        for (((fold, map), fields), &lends) in folds.iter_mut().zip(&self.maps).zip(&self.fields).zip(&self.lends) {
            let at = resuming(Hour::stored(hour, fresh, inputs.inputs(), store, map, &self.before).projecting(fields), resumed);
            let at = if lends { at.lending(&self.holders) } else { at };
            fold.hour(&at);
        }
        inputs.statuses(store, &mut self.before);
        Ok(())
    }
}
