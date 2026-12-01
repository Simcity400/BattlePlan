use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use widget_core::model::Writer;

use crate::stream::{Dark, Encoder, Reading, Record, segment_starts};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Light {
    #[default]
    Never,
    Lit,
    Dark(Dark),
}

impl Light {
    fn mark(&self, absent: &Arc<str>) -> Option<Record> {
        match self {
            Light::Never => None,
            Light::Lit => Some(Record::Sight { absent: Arc::clone(absent) }),
            Light::Dark(dark) => Some(Record::Dark(dark.clone())),
        }
    }
}

#[derive(Default)]
struct Out {
    encoder: Encoder,
    bytes: Vec<u8>,
    checkpoint: bool,
}

impl Out {
    fn begin(&mut self, hour: i32) {
        self.checkpoint = segment_starts(hour);
        if self.checkpoint {
            self.encoder.reset();
        }
    }

    fn push(&mut self, record: &Record) {
        let mut w = Writer { bytes: std::mem::take(&mut self.bytes) };
        self.encoder.encode(&mut w, record);
        self.bytes = w.bytes;
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        out.extend_from_slice(&self.bytes);
        let changed = !self.bytes.is_empty();
        self.bytes.clear();
        changed
    }

    fn seed(&mut self, out: &mut Vec<u8>, absent: &Arc<str>, records: impl IntoIterator<Item = Record>) {
        self.bytes.clear();
        let mut w = Writer { bytes: std::mem::take(out) };
        self.encoder.reset();
        self.encoder.encode(&mut w, &Record::Seed { absent: Arc::clone(absent) });
        for record in records {
            self.encoder.encode(&mut w, &record);
        }
        *out = w.bytes;
    }
}

pub struct SeriesOut {
    light: Light,
    held: BTreeMap<u64, Reading>,
    absent: Arc<str>,
    out: Out,
}

impl SeriesOut {
    pub fn new(absent: &str) -> Self {
        Self { light: Light::Never, held: BTreeMap::new(), absent: Arc::from(absent), out: Out::default() }
    }

    pub fn begin(&mut self, hour: i32) {
        self.out.begin(hour);
    }

    pub fn dark(&mut self, dark: Dark) {
        if self.light == Light::Dark(dark.clone()) {
            return;
        }
        self.out.push(&Record::Dark(dark.clone()));
        self.light = Light::Dark(dark);
        self.held.clear();
    }

    pub fn lit(&mut self) -> bool {
        if self.light == Light::Lit {
            return false;
        }
        self.out.push(&Record::Sight { absent: Arc::clone(&self.absent) });
        self.light = Light::Lit;
        true
    }

    pub fn set(&mut self, key: u64, reading: Reading) {
        if self.held.get(&key) != Some(&reading) {
            self.out.push(&Record::Set { key, reading: reading.clone() });
            self.held.insert(key, reading);
        }
    }

    pub fn gone(&mut self, key: u64) {
        if self.held.remove(&key).is_some() {
            self.out.push(&Record::Gone { key });
        }
    }

    pub fn keys(&self) -> impl Iterator<Item = u64> + '_ {
        self.held.keys().copied()
    }

    pub fn take(&mut self, out: &mut Vec<u8>) -> bool {
        if std::mem::take(&mut self.out.checkpoint) {
            self.seed(out);
            return true;
        }
        self.out.take(out)
    }

    pub fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.checkpoint = false;
        let mark = self.light.mark(&self.absent);
        let listing: Vec<Record> = if self.light == Light::Lit { self.held.iter().map(|(&key, reading)| Record::Set { key, reading: reading.clone() }).collect() } else { Vec::new() };
        self.out.seed(out, &self.absent, mark.into_iter().chain(listing));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Opened {
    lane: u64,
    hour: i32,
    known: bool,
}

pub struct HistoryOut {
    light: Light,
    open: BTreeMap<u64, Opened>,
    closed: BTreeSet<u64>,
    hour: i32,
    listing: bool,
    out: Out,
}

impl Default for HistoryOut {
    fn default() -> Self {
        Self::new()
    }
}

impl HistoryOut {
    pub fn new() -> Self {
        Self { light: Light::Never, open: BTreeMap::new(), closed: BTreeSet::new(), hour: i32::MIN, listing: false, out: Out::default() }
    }

    pub fn begin(&mut self, hour: i32, fresh: bool) {
        self.out.begin(hour);
        self.hour = hour;
        self.listing = fresh;
        self.closed.clear();
    }

    pub fn dark(&mut self, dark: Dark) {
        if self.light == Light::Dark(dark.clone()) {
            return;
        }
        self.out.push(&Record::Dark(dark.clone()));
        self.light = Light::Dark(dark);
        self.open.clear();
    }

    pub fn lit(&mut self) -> bool {
        if self.light == Light::Lit {
            return false;
        }
        self.out.push(&Record::Sight { absent: Arc::from("") });
        self.light = Light::Lit;
        self.listing = true;
        true
    }

    pub fn present(&mut self, key: u64, lane: u64) {
        self.open_run(key, lane, !self.listing);
    }

    pub fn began(&mut self, key: u64, lane: u64) {
        self.open_run(key, lane, true);
    }

    fn open_run(&mut self, key: u64, lane: u64, known: bool) {
        if self.open.contains_key(&key) {
            return;
        }
        self.out.push(&Record::Open { key, lane, known });
        self.open.insert(key, Opened { lane, hour: self.hour, known });
    }

    pub fn absent(&mut self, key: u64) {
        if self.open.remove(&key).is_some() {
            self.closed.insert(key);
            self.out.push(&Record::Close { key });
        }
    }

    pub fn keys(&self) -> impl Iterator<Item = u64> + '_ {
        self.open.keys().copied()
    }

    pub fn take(&mut self, out: &mut Vec<u8>) -> bool {
        if std::mem::take(&mut self.out.checkpoint) {
            self.seed(out);
            return true;
        }
        self.out.take(out)
    }

    pub fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.checkpoint = false;
        let mark = self.light.mark(&Arc::from(""));
        let hour = self.hour;
        let reopened = self.open.keys().filter(|key| self.closed.contains(key)).map(|&key| Record::Close { key });
        let listing: Vec<Record> = reopened.chain(self.open.iter().map(|(&key, o)| Record::Open { key, lane: o.lane, known: o.known && o.hour == hour })).collect();
        self.out.seed(out, &Arc::from(""), mark.into_iter().chain(listing));
    }
}
