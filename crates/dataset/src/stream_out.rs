use std::collections::BTreeMap;
use std::sync::Arc;

use widget_core::model::Writer;

use crate::history::{self, Declared, Presence, Said};
use crate::stream::{Dark, Encoder, Reading, Record, segment_starts};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Light {
    #[default]
    Never,
    Lit,
    Dark(Dark),
}

impl Light {
    pub(crate) fn mark(&self, absent: &Arc<str>) -> Option<Record> {
        match self {
            Light::Never => None,
            Light::Lit => Some(Record::Sight { absent: Arc::clone(absent) }),
            Light::Dark(dark) => Some(Record::Dark(dark.clone())),
        }
    }
}

#[derive(Clone, Default)]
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

    fn seed(&mut self, out: &mut Vec<u8>, records: impl IntoIterator<Item = Record>) {
        self.checkpoint = false;
        self.bytes.clear();
        let mut w = Writer { bytes: std::mem::take(out) };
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
        let mark = self.light.mark(&self.absent);
        let listing: Vec<Record> = if self.light == Light::Lit { self.held.iter().map(|(&key, reading)| Record::Set { key, reading: reading.clone() }).collect() } else { Vec::new() };
        self.out.seed(out, std::iter::once(Record::Seed { absent: Arc::clone(&self.absent) }).chain(mark).chain(listing));
    }
}

#[derive(Clone, Default)]
pub struct HistoryOut {
    before: Declared,
    said: Said,
    settled: bool,
    out: Out,
}

impl HistoryOut {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn begin(&mut self, hour: i32) {
        self.settle();
        self.out.begin(hour);
        self.settled = false;
    }

    pub fn dark(&mut self, dark: Dark) {
        self.said.light = Some(Light::Dark(dark));
    }

    pub fn lit(&mut self) -> bool {
        self.said.light = Some(Light::Lit);
        self.before.light != Light::Lit
    }

    pub fn present(&mut self, key: u64, lane: u64, id: i64, began: bool) {
        self.said.presented.insert(key, Presence { lane, id, began });
    }

    pub fn absent(&mut self, key: u64) {
        self.said.absent.insert(key);
    }

    fn settle(&mut self) {
        if std::mem::replace(&mut self.settled, true) {
            return;
        }
        let now = std::mem::take(&mut self.said).declare(&self.before);
        for record in history::delta(&self.before, &now) {
            self.out.push(&record);
        }
        self.before = now;
    }

    pub fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.settle();
        if self.out.checkpoint {
            self.seed(out);
            return true;
        }
        self.out.take(out)
    }

    pub fn seed(&mut self, out: &mut Vec<u8>) {
        self.settle();
        self.out.seed(out, history::seed(&self.before));
    }
}
