use std::collections::BTreeMap;
use std::sync::Arc;

use widget_data::model::Writer;

use crate::handover;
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

    fn pending(&self) -> bool {
        !self.bytes.is_empty() || self.checkpoint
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

const HEADER: u128 = 0;
const KEYED: u128 = 1 << 64;

fn keyed(key: u64) -> u128 {
    KEYED | u128::from(key)
}

fn key_of(low: u128) -> Result<u64, String> {
    if low & KEYED == 0 {
        return Err(format!("a handed-over stream record {low:#x} is neither its header nor a keyed record"));
    }
    u64::try_from(low & !KEYED).map_err(|_| format!("a handed-over stream record {low:#x} is out of range"))
}

fn header(light: &Light, encoder: &Encoder) -> Vec<u8> {
    handover::bytes(|w| {
        handover::light(w, light);
        encoder.put(w);
    })
}

fn header_of(bytes: &[u8]) -> Result<(Light, Encoder), String> {
    handover::read("stream header", bytes, |r| Ok((handover::light_of(r)?, Encoder::take(r)?)))
}

fn header_told(part: u8, was: Vec<u8>, moved: bool, now: impl FnOnce() -> Vec<u8>, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> Vec<u8> {
    if !moved {
        return was;
    }
    let now = now();
    if now != was {
        out(handover::key(part, HEADER), Some(now.as_slice()));
    }
    now
}

fn reading_bytes(reading: &Reading) -> Vec<u8> {
    handover::bytes(|w| handover::reading(w, reading))
}

struct SeriesTold {
    light: Light,
    stamp: (u64, u64),
    header: Vec<u8>,
    lines: BTreeMap<u64, Option<Reading>>,
}

pub struct SeriesOut {
    light: Light,
    held: BTreeMap<u64, Reading>,
    absent: Arc<str>,
    out: Out,
    told: Option<SeriesTold>,
}

impl SeriesOut {
    pub fn new(absent: &str) -> Self {
        Self { light: Light::Never, held: BTreeMap::new(), absent: Arc::from(absent), out: Out::default(), told: None }
    }

    pub fn begin(&mut self, hour: i32) {
        self.out.begin(hour);
    }

    fn touch(&mut self, key: u64) {
        if let Some(told) = &mut self.told {
            told.lines.entry(key).or_insert_with(|| self.held.get(&key).cloned());
        }
    }

    pub fn dark(&mut self, dark: Dark) {
        if self.light == Light::Dark(dark.clone()) {
            return;
        }
        self.out.push(&Record::Dark(dark.clone()));
        self.light = Light::Dark(dark);
        if let Some(told) = &mut self.told {
            for (&key, reading) in &self.held {
                told.lines.entry(key).or_insert_with(|| Some(reading.clone()));
            }
        }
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
            self.touch(key);
            self.out.push(&Record::Set { key, reading: reading.clone() });
            self.held.insert(key, reading);
        }
    }

    pub fn gone(&mut self, key: u64) {
        if self.held.contains_key(&key) {
            self.touch(key);
            self.held.remove(&key);
            self.out.push(&Record::Gone { key });
        }
    }

    pub fn keys(&self) -> impl Iterator<Item = u64> + '_ {
        self.held.keys().copied()
    }

    pub fn keys_range(&self, range: std::ops::RangeInclusive<u64>) -> impl Iterator<Item = u64> + '_ {
        self.held.range(range).map(|(&key, _)| key)
    }

    pub fn parts(&mut self, slot: u32, parts: Result<Vec<(&str, Reading)>, Arc<str>>) {
        let base = u64::from(slot) << 32;
        let held: Vec<u64> = self.held.range(base | u64::from(crate::parts::SERIES_FROM)..=base | u64::from(u32::MAX)).map(|(&key, _)| key).collect();
        let now: BTreeMap<u64, Reading> = match parts {
            Err(why) => BTreeMap::from([(base | u64::from(crate::parts::UNSPLIT), Reading::Missing(why))]),
            Ok(parts) => {
                let mut named: BTreeMap<u64, (&str, Reading)> = BTreeMap::new();
                for (name, reading) in parts {
                    let key = base | u64::from(crate::parts::series_id(name));
                    match named.get_mut(&key) {
                        Some((was, shared)) if *was != name => *shared = Reading::Missing(Arc::from(crate::parts::SHARED_ID)),
                        Some(_) => {}
                        None => {
                            named.insert(key, (name, reading));
                        }
                    }
                }
                named.into_iter().map(|(key, (_, reading))| (key, reading)).collect()
            }
        };
        for key in held {
            if !now.contains_key(&key) {
                self.gone(key);
            }
        }
        for (key, reading) in now {
            self.set(key, reading);
        }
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

    pub fn export(&self, part: u8, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        if self.out.pending() {
            return false;
        }
        out(handover::key(part, HEADER), header(&self.light, &self.out.encoder).as_slice());
        for (&key, reading) in &self.held {
            out(handover::key(part, keyed(key)), reading_bytes(reading).as_slice());
        }
        true
    }

    pub fn import(&mut self, part: u8, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        if self.light != Light::Never || !self.held.is_empty() || self.out.pending() {
            return Err("a series is handed over only into a freshly opened fold".to_owned());
        }
        let mut found = None;
        let mut held = BTreeMap::new();
        for (low, bytes) in handover::of(records, part) {
            if low == HEADER {
                if found.replace(header_of(bytes)?).is_some() {
                    return Err("the handed-over series holds two headers".to_owned());
                }
                continue;
            }
            held.insert(key_of(low)?, handover::read("series line", bytes, handover::reading_of)?);
        }
        let (light, encoder) = found.ok_or_else(|| "the handed-over series holds no header".to_owned())?;
        self.light = light;
        self.held = held;
        self.out.encoder = encoder;
        self.told = None;
        Ok(())
    }

    pub fn changed(&mut self, part: u8, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let stamp = self.out.encoder.stamp();
        let Some(told) = self.told.take() else {
            self.told = Some(SeriesTold { light: self.light.clone(), stamp, header: header(&self.light, &self.out.encoder), lines: BTreeMap::new() });
            return false;
        };
        let moved = told.light != self.light || told.stamp != stamp;
        let held = header_told(part, told.header, moved, || header(&self.light, &self.out.encoder), out);
        self.told = Some(SeriesTold { light: self.light.clone(), stamp, header: held, lines: BTreeMap::new() });
        for (key, was) in told.lines {
            let now = self.held.get(&key);
            if now != was.as_ref() {
                out(handover::key(part, keyed(key)), now.map(reading_bytes).as_deref());
            }
        }
        true
    }
}

#[derive(Clone)]
struct HistoryTold {
    light: Light,
    stamp: (u64, u64),
    header: Vec<u8>,
    open: BTreeMap<u64, Option<Presence>>,
}

impl HistoryTold {
    fn note(&mut self, said: &Said, before: &Declared, now: &Declared) {
        let closing = before.open.keys().copied().take(if now.light == Light::Lit { 0 } else { usize::MAX });
        let keys = said.absent.iter().copied().chain(said.presented.keys().copied()).chain(before.open.iter().filter(|(_, p)| p.began).map(|(&key, _)| key)).chain(closing);
        for key in keys {
            self.open.entry(key).or_insert_with(|| before.open.get(&key).copied());
        }
    }
}

fn presence_bytes(presence: &Presence) -> Vec<u8> {
    handover::bytes(|w| {
        w.u64(presence.lane);
        w.i64(presence.id);
        w.bool(presence.began);
    })
}

#[derive(Clone, Default)]
pub struct HistoryOut {
    before: Declared,
    began_last: Vec<u64>,
    said: Said,
    settled: bool,
    out: Out,
    told: Option<HistoryTold>,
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

    pub fn open(&self) -> impl Iterator<Item = (u64, Presence)> + '_ {
        self.before.open.iter().map(|(&key, &presence)| (key, presence))
    }

    fn settle(&mut self) {
        if std::mem::replace(&mut self.settled, true) {
            return;
        }
        let said = std::mem::take(&mut self.said);
        let next_light = said.light.clone().unwrap_or_else(|| self.before.light.clone());
        let light_changed = next_light != self.before.light;
        if next_light == Light::Lit {
            for key in self.began_last.drain(..) {
                if let Some(presence) = self.before.open.get_mut(&key) {
                    if let Some(told) = &mut self.told {
                        told.open.entry(key).or_insert(Some(*presence));
                    }
                    presence.began = false;
                }
            }
            let mut closes: Vec<u64> = Vec::new();
            for &key in &said.absent {
                if said.presented.contains_key(&key) {
                    continue;
                }
                if let Some(prev) = self.before.open.remove(&key) {
                    if let Some(told) = &mut self.told {
                        told.open.entry(key).or_insert(Some(prev));
                    }
                    closes.push(key);
                }
            }
            for (&key, &presence) in &said.presented {
                if let Some(&prev) = self.before.open.get(&key)
                    && !(!presence.began && presence.lane == prev.lane && presence.id == prev.id)
                {
                    closes.push(key);
                }
            }
            closes.sort_unstable();
            for key in closes {
                self.out.push(&Record::Close { key });
            }
            if light_changed && let Some(record) = next_light.mark(&Arc::from("")) {
                self.out.push(&record);
            }
            for (key, presence) in said.presented {
                let prev = self.before.open.get(&key).copied();
                let continues = matches!(prev, Some(carried) if !presence.began && presence.lane == carried.lane && presence.id == carried.id);
                if !continues {
                    self.out.push(&Record::Open { key, lane: presence.lane, id: presence.id, known: presence.began });
                }
                if let Some(told) = &mut self.told {
                    told.open.entry(key).or_insert(prev);
                }
                if presence.began {
                    self.began_last.push(key);
                }
                self.before.open.insert(key, presence);
            }
            self.before.light = next_light;
            return;
        }
        let now = said.declare(&self.before);
        for record in history::delta(&self.before, &now) {
            self.out.push(&record);
        }
        if let Some(told) = &mut self.told {
            told.note(&said, &self.before, &now);
        }
        self.began_last.clear();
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

    fn pending(&self) -> bool {
        let unsettled = !self.settled && (self.said != Said::default() || self.before.open.values().any(|p| p.began));
        unsettled || self.out.pending()
    }

    pub fn export(&self, part: u8, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        if self.pending() {
            return false;
        }
        out(handover::key(part, HEADER), header(&self.before.light, &self.out.encoder).as_slice());
        for (&key, presence) in &self.before.open {
            out(handover::key(part, keyed(key)), presence_bytes(presence).as_slice());
        }
        true
    }

    pub fn import(&mut self, part: u8, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        if self.before != Declared::default() || self.pending() {
            return Err("a history is handed over only into a freshly opened fold".to_owned());
        }
        let mut found = None;
        let mut open = BTreeMap::new();
        for (low, bytes) in handover::of(records, part) {
            if low == HEADER {
                if found.replace(header_of(bytes)?).is_some() {
                    return Err("the handed-over history holds two headers".to_owned());
                }
                continue;
            }
            let presence = handover::read("open span", bytes, |r| Ok(Presence { lane: r.u64()?, id: r.i64()?, began: r.bool()? }))?;
            open.insert(key_of(low)?, presence);
        }
        let (light, encoder) = found.ok_or_else(|| "the handed-over history holds no header".to_owned())?;
        if light != Light::Lit && !open.is_empty() {
            return Err("the handed-over history holds open spans while it is not lit".to_owned());
        }
        self.began_last = open.iter().filter(|(_, p)| p.began).map(|(&k, _)| k).collect();
        self.before = Declared { light, open };
        self.out.encoder = encoder;
        self.settled = true;
        self.told = None;
        Ok(())
    }

    pub fn changed(&mut self, part: u8, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let stamp = self.out.encoder.stamp();
        let Some(told) = self.told.take() else {
            self.told = Some(HistoryTold { light: self.before.light.clone(), stamp, header: header(&self.before.light, &self.out.encoder), open: BTreeMap::new() });
            return false;
        };
        let moved = told.light != self.before.light || told.stamp != stamp;
        let held = header_told(part, told.header, moved, || header(&self.before.light, &self.out.encoder), out);
        self.told = Some(HistoryTold { light: self.before.light.clone(), stamp, header: held, open: BTreeMap::new() });
        for (key, was) in told.open {
            let now = self.before.open.get(&key);
            if now != was.as_ref() {
                out(handover::key(part, keyed(key)), now.map(presence_bytes).as_deref());
            }
        }
        true
    }
}
