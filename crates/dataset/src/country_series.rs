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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    Value(i64),
    Refused(&'static str),
    Reason(&'static str),
    Unrecorded,
}

#[derive(Clone, Copy, Debug)]
pub enum Values {
    Plain,
    Scaled { by: i64, too_large: &'static str },
    Mapped(fn(i64) -> Result<i64, &'static str>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scale {
    pub by: i64,
    pub too_large: &'static str,
}

impl Scale {
    pub const ONE: Scale = Scale { by: 1, too_large: "" };

    pub fn of(self, value: i64) -> Result<i64, &'static str> {
        value.checked_mul(self.by).ok_or(self.too_large)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Part {
    pub value: &'static str,
    pub reasons: Option<Reasons>,
    pub missing: &'static str,
    pub values: Values,
}

impl Part {
    pub const fn new(value: &'static str, missing: &'static str) -> Self {
        Self { value, reasons: None, missing, values: Values::Plain }
    }

    pub const fn reasons(self, reasons: Reasons) -> Self {
        Self { reasons: Some(reasons), ..self }
    }

    pub const fn scaled(self, by: i64, too_large: &'static str) -> Self {
        assert!(by > 0, "a part's scale is a positive constant");
        Self { values: Values::Scaled { by, too_large }, ..self }
    }

    pub const fn map(self, map: fn(i64) -> Result<i64, &'static str>) -> Self {
        Self { values: Values::Mapped(map), ..self }
    }

    pub fn scale(&self) -> Option<Scale> {
        match self.values {
            Values::Plain => Some(Scale::ONE),
            Values::Scaled { by, too_large } => Some(Scale { by, too_large }),
            Values::Mapped(_) => None,
        }
    }

    pub fn value_of(&self, value: i64) -> Result<i64, &'static str> {
        match self.values {
            Values::Plain => Ok(value),
            Values::Scaled { by, too_large } => Scale { by, too_large }.of(value),
            Values::Mapped(map) => map(value),
        }
    }

    pub fn said(&self, value: Option<i64>, code: impl FnOnce() -> Option<i64>) -> Said {
        if let Some(value) = value {
            return match self.value_of(value) {
                Ok(value) => Said::Value(value),
                Err(why) => Said::Refused(why),
            };
        }
        let said = self.reasons.and_then(|reasons| {
            let code = code().and_then(|c| usize::try_from(c).ok())?;
            reasons.texts.get(code).copied().filter(|why| !why.is_empty())
        });
        said.map_or(Said::Unrecorded, Said::Reason)
    }

    pub fn told(&self, said: Said) -> Reading {
        match said {
            Said::Value(value) => Reading::Value(value),
            Said::Refused(why) => Reading::Missing(Arc::from(why)),
            Said::Reason(why) => Reading::Missing(Arc::from(format!("{}: {why}", self.missing))),
            Said::Unrecorded => Reading::Missing(Arc::from(self.unrecorded())),
        }
    }

    pub fn reading(&self, value: Option<i64>, code: impl FnOnce() -> Option<i64>) -> Reading {
        self.told(self.said(value, code))
    }

    pub fn unrecorded(&self) -> String {
        format!("{} at this hour", self.missing)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CountrySeries {
    pub descriptor: &'static Descriptor,
    pub inputs: &'static [Input],
    pub key: Key,
    pub parts: &'static [Part],
    pub holders_first: bool,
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

    pub fn table(&self) -> TableId {
        let at = self.inputs.len().checked_sub(1).unwrap_or_else(|| panic!("{} declares no table", self.descriptor.name));
        self.inputs[at].table
    }

    pub fn source(&self) -> (TableId, usize) {
        let table = self.table();
        (table, fold::column(table, self.parts[0].value))
    }

    pub fn line(&self, row: u128, part: usize) -> u64 {
        match (self.parts.len(), self.key) {
            (1, Key::Slot) => row as u64,
            (1, Key::Object) => u64::from(row as u32),
            _ => (u64::from(row as u32) << 32) | part as u64,
        }
    }

    pub fn slot_of(&self, line: u64) -> u64 {
        match self.parts.len() {
            1 => line,
            _ => line >> 32,
        }
    }
}

pub struct Declared {
    series: CountrySeries,
    out: SeriesOut,
    at: usize,
    table: TableId,
    columns: Vec<(usize, Option<usize>)>,
    holding: Holding,
    readings: HashMap<(u32, usize), Reading>,
}

impl Declared {
    pub fn new(series: CountrySeries) -> Self {
        let table = series.table();
        if series.key == Key::Object {
            let lends = series.inputs.len() == 3 && series.inputs[0] == HOLDER_TABLES[0] && series.inputs[1] == HOLDER_TABLES[1];
            assert!(lends, "{} keys an object id by its holder slot, so its inputs are fold::HOLDER_TABLES and then its table", series.descriptor.name);
        }
        Self {
            series,
            out: SeriesOut::new(series.absent),
            at: series.inputs.len() - 1,
            table,
            columns: series.parts.iter().map(|part| (fold::column(table, part.value), part.reasons.map(|r| fold::column(table, r.column)))).collect(),
            holding: Holding::default(),
            readings: HashMap::new(),
        }
    }

    fn reading(&self, rows: &In<'_>, slot: u32, part: usize) -> Reading {
        let (value, reason) = self.columns[part];
        self.series.parts[part].reading(rows.number(value, slot), || reason.and_then(|column| rows.number(column, slot)))
    }

    fn set(&mut self, key: u64, reading: Reading) {
        if !self.series.skip.contains(&key) {
            self.out.set(key, reading);
        }
    }

    fn set_row(&mut self, rows: &In<'_>, slot: u32, key: u128) {
        for part in 0..self.series.parts.len() {
            let reading = self.reading(rows, slot, part);
            self.set(self.series.line(key, part), reading);
        }
    }

    fn by_slot(&mut self, rows: &In<'_>) {
        let series = self.series;
        if self.out.lit() || rows.whole {
            let listed = rows.rows();
            let present: BTreeSet<u64> = listed.iter().flat_map(|&(_, key)| (0..series.parts.len()).map(move |part| series.line(key, part))).collect();
            let gone: Vec<u64> = self.out.keys().filter(|key| !present.contains(key)).collect();
            for key in gone {
                self.out.gone(key);
            }
            for (slot, key) in listed {
                self.set_row(rows, slot, key);
            }
            return;
        }
        for &(_, key) in rows.deleted() {
            for part in 0..series.parts.len() {
                self.out.gone(series.line(key, part));
            }
        }
        for (slot, key) in rows.touched() {
            self.set_row(rows, slot, key);
        }
    }

    fn held(&self, slot: u32, part: usize) -> Option<&Reading> {
        if !self.holding.held(slot) {
            return None;
        }
        self.holding.ids_of_slot(slot).find_map(|id| self.readings.get(&(id, part)))
    }

    fn read_row(&mut self, rows: &In<'_>, slot: u32, key: u128) {
        for part in 0..self.series.parts.len() {
            let reading = self.reading(rows, slot, part);
            self.readings.insert((key as u32, part), reading);
        }
    }

    fn by_object(&mut self, rows: &In<'_>, rekeyed: BTreeSet<u32>) {
        let parts = self.series.parts.len();
        let mut ids: BTreeSet<u32> = BTreeSet::new();
        let listing = self.out.lit() || rows.whole;
        if listing {
            self.readings.clear();
            for (slot, key) in rows.rows() {
                self.read_row(rows, slot, key);
            }
        } else {
            for &(_, key) in rows.deleted() {
                for part in 0..parts {
                    self.readings.remove(&(key as u32, part));
                }
                ids.insert(key as u32);
            }
            for (slot, key) in rows.touched() {
                self.read_row(rows, slot, key);
                ids.insert(key as u32);
            }
        }
        let slots: BTreeSet<u32> = if listing {
            fold::visit(self.readings.len() / parts.max(1));
            let all: BTreeSet<u32> = self.readings.keys().filter(|&&(_, part)| part == 0).flat_map(|&(id, _)| self.holding.slots_of_id(id)).filter(|&slot| self.holding.held(slot)).collect();
            let gone: Vec<u64> = self.out.keys().filter(|key| u32::try_from(self.series.slot_of(*key)).is_ok_and(|slot| !all.contains(&slot))).collect();
            for key in gone {
                self.out.gone(key);
            }
            all
        } else {
            ids.iter().flat_map(|&id| self.holding.slots_of_id(id)).chain(rekeyed).collect()
        };
        for slot in slots {
            for part in 0..parts {
                let line = self.series.line(u128::from(slot), part);
                match self.held(slot, part).cloned() {
                    Some(reading) => self.set(line, reading),
                    None => self.out.gone(line),
                }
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
        if let Some(why) = self.holding.refused().filter(|_| self.series.holders_first) {
            self.out.dark(Dark::Blind(Arc::from(why)));
            return;
        }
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
