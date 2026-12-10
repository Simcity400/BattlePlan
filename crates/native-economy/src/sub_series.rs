use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Holding, Hour, In, Input};
use dataset::handover;
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use replay_data::rows::TableId;
use views::series::{part_key, split};

pub type Read = fn(&In<'_>, u32, &[usize]) -> Option<Reading>;

pub struct SubSeries {
    out: SeriesOut,
    holding: Holding,
    table: TableId,
    what: &'static str,
    read: Read,
    columns: Vec<usize>,
    rows: HashMap<u32, BTreeMap<u32, Reading>>,
    complete: bool,
    shown: BTreeMap<u32, BTreeSet<u32>>,
}

impl SubSeries {
    pub fn new(absent: &str, input: &Input, what: &'static str, read: Read) -> Self {
        let columns = input.columns.iter().map(|name| fold::column(input.table, name)).collect();
        Self { out: SeriesOut::new(absent), holding: Holding::default(), table: input.table, what, read, columns, rows: HashMap::new(), complete: false, shown: BTreeMap::new() }
    }

    fn dark(&mut self, dark: Dark) {
        self.shown.clear();
        self.out.dark(dark);
    }

    fn emit(&mut self, slot: u32) {
        let wanted: BTreeMap<u32, Reading> = if self.holding.held(slot) { self.holding.ids_of_slot(slot).find_map(|id| self.rows.get(&id)).cloned().unwrap_or_default() } else { BTreeMap::new() };
        let was = self.shown.remove(&slot).unwrap_or_default();
        for &sub in was.iter().filter(|sub| !wanted.contains_key(sub)) {
            self.out.gone(part_key(u64::from(slot), sub));
        }
        if wanted.is_empty() {
            return;
        }
        self.shown.insert(slot, wanted.keys().copied().collect());
        for (sub, reading) in wanted {
            self.out.set(part_key(u64::from(slot), sub), reading);
        }
    }

    pub fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        let rekeyed = self.holding.update(&at.input(0), &at.input(1));
        let table = at.input(2);
        let mut ids: BTreeSet<u32> = BTreeSet::new();
        let mut all = false;
        if !table.complete() {
            self.rows.clear();
            self.complete = false;
        } else if table.whole || table.moved || !self.complete {
            self.rows.clear();
            for (row, key) in table.rows() {
                let subs = self.rows.entry((key >> 32) as u32).or_default();
                match (self.read)(&table, row, &self.columns) {
                    Some(reading) => subs.insert(key as u32, reading),
                    None => subs.remove(&(key as u32)),
                };
            }
            self.rows.retain(|_, subs| !subs.is_empty());
            self.complete = true;
            all = true;
        } else if !table.quiet() {
            for &(_, key) in table.deleted() {
                let id = (key >> 32) as u32;
                if let Some(subs) = self.rows.get_mut(&id) {
                    subs.remove(&(key as u32));
                    if subs.is_empty() {
                        self.rows.remove(&id);
                    }
                }
                ids.insert(id);
            }
            for (row, key) in table.touched() {
                let id = (key >> 32) as u32;
                let subs = self.rows.entry(id).or_default();
                match (self.read)(&table, row, &self.columns) {
                    Some(reading) => subs.insert(key as u32, reading),
                    None => subs.remove(&(key as u32)),
                };
                if subs.is_empty() {
                    self.rows.remove(&id);
                }
                ids.insert(id);
            }
        }
        if let Some(why) = self.holding.refused() {
            let why = Arc::from(why);
            self.dark(Dark::Blind(why));
            return;
        }
        if !table.complete() {
            let why = format!("{} are not known at this hour: {}", self.what, table.refusal(self.table));
            self.dark(Dark::Blind(Arc::from(why)));
            return;
        }
        if self.out.lit() || all {
            let mut slots: BTreeSet<u32> = self.holding.slots().collect();
            slots.extend(self.shown.keys().copied());
            for slot in slots {
                self.emit(slot);
            }
            return;
        }
        let slots: BTreeSet<u32> = ids.iter().flat_map(|&id| self.holding.slots_of_id(id).collect::<Vec<_>>()).chain(rekeyed).collect();
        for slot in slots {
            self.emit(slot);
        }
    }

    pub fn gap(&mut self, hour: i32, reason: &str) {
        self.holding = Holding::default();
        self.rows.clear();
        self.complete = false;
        self.out.begin(hour);
        self.dark(Dark::Gap(Arc::from(reason)));
    }

    pub fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    pub fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    pub fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.out.export(handover::SERIES, out)
    }

    pub fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SERIES])?;
        self.out.import(handover::SERIES, records)?;
        for key in self.out.keys() {
            let (slot, sub) = split(key);
            let slot = u32::try_from(slot).map_err(|_| format!("a handed-over line {key:#x} names no holder slot"))?;
            self.shown.entry(slot).or_default().insert(sub);
        }
        Ok(())
    }

    pub fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.out.changed(handover::SERIES, out)
    }
}
