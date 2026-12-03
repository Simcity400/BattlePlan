use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use replay_data::rows::TableId;

use crate::descriptor::{Descriptor, Instance};
use crate::fold::{self, Facts, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use crate::stream::{Dark, Kind, Reading, Stream, StreamDataset};
use crate::stream_out::SeriesOut;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Slot,
    Object,
}

#[derive(Clone, Copy, Debug)]
pub struct Reasons {
    pub column: &'static str,
    pub texts: &'static [&'static str],
}

#[derive(Clone, Copy, Debug)]
pub struct CountrySeries {
    pub descriptor: &'static Descriptor,
    pub inputs: &'static [Input],
    pub key: Key,
    pub value: &'static str,
    pub reasons: Option<Reasons>,
    pub missing: &'static str,
    pub absent: &'static str,
    pub skip: &'static [u64],
}

impl CountrySeries {
    pub const fn dataset(self, open: fn(&Instance, &Facts) -> Box<dyn Stream>) -> StreamDataset {
        StreamDataset { descriptor: self.descriptor, inputs: self.inputs, kind: Kind::Series, seed: Seed::HourBefore, open }
    }

    pub fn open(self) -> Box<dyn Stream> {
        Box::new(Declared::new(self))
    }

    fn table(&self) -> (usize, TableId) {
        let at = self.inputs.len().checked_sub(1).unwrap_or_else(|| panic!("{} declares no table", self.descriptor.name));
        (at, self.inputs[at].table)
    }

    pub fn source(&self) -> (TableId, usize) {
        let (_, table) = self.table();
        (table, fold::column(table, self.value))
    }

    pub fn unrecorded(&self) -> String {
        format!("{} at this hour", self.missing)
    }
}

pub struct Declared {
    series: CountrySeries,
    out: SeriesOut,
    at: usize,
    table: TableId,
    value: usize,
    reason: Option<usize>,
    holding: Holding,
    readings: HashMap<u32, Reading>,
}

impl Declared {
    pub fn new(series: CountrySeries) -> Self {
        let (at, table) = series.table();
        if series.key == Key::Object {
            let lends = series.inputs.len() == 3 && series.inputs[0] == HOLDER_TABLES[0] && series.inputs[1] == HOLDER_TABLES[1];
            assert!(lends, "{} keys an object id by its holder slot, so its inputs are fold::HOLDER_TABLES and then its table", series.descriptor.name);
        }
        Self {
            series,
            out: SeriesOut::new(series.absent),
            at,
            table,
            value: fold::column(table, series.value),
            reason: series.reasons.map(|r| fold::column(table, r.column)),
            holding: Holding::default(),
            readings: HashMap::new(),
        }
    }

    fn reading(&self, rows: &In<'_>, slot: u32) -> Reading {
        if let Some(value) = rows.number(self.value, slot) {
            return Reading::Value(value);
        }
        let said = self.reason.zip(self.series.reasons).and_then(|(column, reasons)| {
            let code = rows.number(column, slot).and_then(|c| usize::try_from(c).ok())?;
            reasons.texts.get(code).filter(|why| !why.is_empty())
        });
        Reading::Missing(Arc::from(match said {
            Some(why) => format!("{}: {why}", self.series.missing),
            None => self.series.unrecorded(),
        }))
    }

    fn set(&mut self, key: u64, reading: Reading) {
        if !self.series.skip.contains(&key) {
            self.out.set(key, reading);
        }
    }

    fn by_slot(&mut self, rows: &In<'_>) {
        if self.out.lit() || rows.whole {
            let listed = rows.rows();
            let present: BTreeSet<u64> = listed.iter().map(|&(_, key)| key as u64).collect();
            let gone: Vec<u64> = self.out.keys().filter(|key| !present.contains(key)).collect();
            for key in gone {
                self.out.gone(key);
            }
            for (slot, key) in listed {
                let reading = self.reading(rows, slot);
                self.set(key as u64, reading);
            }
            return;
        }
        for &(_, key) in rows.deleted() {
            self.out.gone(key as u64);
        }
        for (slot, key) in rows.touched() {
            let reading = self.reading(rows, slot);
            self.set(key as u64, reading);
        }
    }

    fn held(&self, slot: u32) -> Option<&Reading> {
        if !self.holding.held(slot) {
            return None;
        }
        self.holding.ids_of_slot(slot).find_map(|id| self.readings.get(&id))
    }

    fn by_object(&mut self, rows: &In<'_>, rekeyed: BTreeSet<u32>) {
        let mut ids: BTreeSet<u32> = BTreeSet::new();
        let listing = self.out.lit() || rows.whole;
        if listing {
            self.readings = rows.rows().into_iter().map(|(slot, key)| (key as u32, self.reading(rows, slot))).collect();
        } else {
            for &(_, key) in rows.deleted() {
                self.readings.remove(&(key as u32));
                ids.insert(key as u32);
            }
            for (slot, key) in rows.touched() {
                let reading = self.reading(rows, slot);
                self.readings.insert(key as u32, reading);
                ids.insert(key as u32);
            }
        }
        let slots: BTreeSet<u32> = if listing {
            fold::visit(self.readings.len());
            let all: BTreeSet<u32> = self.readings.keys().flat_map(|&id| self.holding.slots_of_id(id)).filter(|&slot| self.holding.held(slot)).collect();
            let gone: Vec<u64> = self.out.keys().filter(|key| u32::try_from(*key).is_ok_and(|slot| !all.contains(&slot))).collect();
            for key in gone {
                self.out.gone(key);
            }
            all
        } else {
            ids.iter().flat_map(|&id| self.holding.slots_of_id(id)).chain(rekeyed).collect()
        };
        for slot in slots {
            match self.held(slot).cloned() {
                Some(reading) => self.set(u64::from(slot), reading),
                None => self.out.gone(u64::from(slot)),
            }
        }
    }
}

impl Stream for Declared {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        let rekeyed = match self.series.key {
            Key::Object => self.holding.update(&at.input(0), &at.input(1)),
            Key::Slot => BTreeSet::new(),
        };
        let rows = at.input(self.at);
        if !rows.complete() {
            self.out.dark(Dark::Blind(Arc::from(rows.refusal(self.table))));
            return;
        }
        if let Some(why) = self.holding.refused() {
            self.out.dark(Dark::Blind(Arc::from(why)));
            return;
        }
        match self.series.key {
            Key::Slot => self.by_slot(&rows),
            Key::Object => self.by_object(&rows, rekeyed),
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.holding = Holding::default();
        self.readings.clear();
        self.out.begin(hour);
        self.out.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }
}
