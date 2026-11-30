use std::collections::BTreeMap;
use std::sync::Arc;

use timeline::Span;
use widget_core::model::series::{Summary, flag};
use widget_core::model::{CodecError, Reader, Writer};

use crate::stream::{Decoder, Encoder, Reading};
use crate::stream_replay::{SeriesEvent, SeriesReplay};

pub const LEVELS: [u32; 3] = [4, 8, 12];

pub fn bucket_of(hour: i32, shift: u32) -> i64 {
    i64::from(hour) >> shift
}

pub fn bucket_start(bucket: i64, shift: u32) -> i64 {
    bucket << shift
}

pub fn level_span(chunk: Span, shift: u32) -> Span {
    let at = |hour: i32| i32::try_from(bucket_of(hour, shift)).unwrap_or(i32::MAX);
    Span::new(at(chunk.first()), at(chunk.last())).unwrap_or(chunk)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Sum {
    pub first: i64,
    pub last: i64,
    pub min: i64,
    pub max: i64,
    pub flags: u8,
}

const BREAKS: u8 = flag::BREAK_BEFORE | flag::BREAK_AFTER;

impl Sum {
    pub const EMPTY: Sum = Sum { first: 0, last: 0, min: 0, max: 0, flags: 0 };

    pub fn held(state: &Held) -> Sum {
        match state {
            Held::Absent => Sum { flags: flag::ABSENT | BREAKS, ..Sum::EMPTY },
            Held::Missing(_) => Sum { flags: flag::MISSING | BREAKS, ..Sum::EMPTY },
            Held::Value(v) => Sum { first: *v, last: *v, min: *v, max: *v, flags: flag::VALUE | flag::EXACT },
        }
    }

    pub fn is_empty(&self) -> bool {
        self.flags == 0
    }

    pub fn has_value(&self) -> bool {
        self.flags & flag::VALUE != 0
    }

    pub fn then(self, b: Sum) -> Sum {
        if self.is_empty() {
            return b;
        }
        if b.is_empty() {
            return self;
        }
        let (av, bv) = (self.has_value(), b.has_value());
        let mut flags = (self.flags | b.flags) & flag::CONTENT;
        if !av || self.flags & flag::BREAK_BEFORE != 0 {
            flags |= flag::BREAK_BEFORE;
        }
        if !bv || b.flags & flag::BREAK_AFTER != 0 {
            flags |= flag::BREAK_AFTER;
        }
        let (first, last) = match (av, bv) {
            (true, true) => (self.first, b.last),
            (true, false) => (self.first, self.last),
            (false, true) => (b.first, b.last),
            (false, false) => (0, 0),
        };
        let (min, max) = match (av, bv) {
            (true, true) => (self.min.min(b.min), self.max.max(b.max)),
            (true, false) => (self.min, self.max),
            (false, true) => (b.min, b.max),
            (false, false) => (0, 0),
        };
        Sum { first, last, min, max, flags }
    }

    pub fn summary(&self) -> Summary {
        let f = |v: i64| widget_core::Fixed::from(v).plotted();
        if !self.has_value() {
            return Summary { flags: self.flags, ..Summary::EMPTY };
        }
        Summary { first: f(self.first), last: f(self.last), min: f(self.min), max: f(self.max), partial_min: 0.0, partial_max: 0.0, flags: self.flags }
    }

    fn encode(&self, w: &mut Writer) {
        w.u8(self.flags);
        if self.has_value() {
            for v in [self.first, self.last, self.min, self.max] {
                w.i64(v);
            }
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Sum, CodecError> {
        let flags = r.u8()?;
        if flags & flag::VALUE == 0 {
            return Ok(Sum { flags, ..Sum::EMPTY });
        }
        Ok(Sum { flags, first: r.i64()?, last: r.i64()?, min: r.i64()?, max: r.i64()? })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Held {
    #[default]
    Absent,
    Value(i64),
    Missing(Arc<str>),
}

impl Held {
    pub fn of(reading: &Reading) -> Held {
        match reading {
            Reading::Value(v) => Held::Value(*v),
            Reading::Missing(why) => Held::Missing(Arc::clone(why)),
        }
    }

    pub fn same_kind(&self, other: &Held) -> bool {
        match (self, other) {
            (Held::Missing(_), Held::Missing(_)) => true,
            (a, b) => a == b,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bucket {
    pub sum: Sum,
    pub end: Held,
    pub reason: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Stored {
    bucket: Bucket,
    lead: bool,
}

const L_SEED: u8 = 0;
const L_HOLD: u8 = 1;
const L_BUCKET: u8 = 2;
const L_REASON: u8 = 9;

fn put_held(w: &mut Writer, encoder: &mut Encoder, held: &Held, out: &mut Vec<u8>) {
    match held {
        Held::Absent => w.u8(0),
        Held::Value(v) => {
            w.u8(1);
            w.i64(*v);
        }
        Held::Missing(why) => {
            let id = define(encoder, why, out);
            w.u8(2);
            w.u64(id);
        }
    }
}

fn define(encoder: &mut Encoder, text: &Arc<str>, out: &mut Vec<u8>) -> u64 {
    let mut w = Writer { bytes: std::mem::take(out) };
    let id = encoder.reason(&mut w, text);
    *out = w.bytes;
    id
}

fn take_held(r: &mut Reader<'_>, decoder: &mut Decoder) -> Result<Held, CodecError> {
    Ok(match r.u8()? {
        0 => Held::Absent,
        1 => Held::Value(r.i64()?),
        2 => Held::Missing(decoder.reason(r)?),
        tag => return Err(CodecError::BadTag(tag)),
    })
}

#[derive(Clone, Debug, Default)]
struct KeyAcc {
    state: Held,
    unknown: bool,
    lead: [bool; LEVELS.len()],
    since: i64,
    acc: [Sum; LEVELS.len()],
    changed: [bool; LEVELS.len()],
    reason: [Option<Arc<str>>; LEVELS.len()],
}

pub struct LevelBuilder {
    chunk: Span,
    decoder: Decoder,
    replay: SeriesReplay,
    keys: BTreeMap<u64, KeyAcc>,
    out: [Vec<(i32, Vec<u8>)>; LEVELS.len()],
    encoders: [Encoder; LEVELS.len()],
}

impl LevelBuilder {
    pub fn new(chunk: Span) -> Self {
        Self { chunk, decoder: Decoder::default(), replay: SeriesReplay::default(), keys: BTreeMap::new(), out: Default::default(), encoders: Default::default() }
    }

    fn change(&mut self, key: u64, hour: i64, next: Held) {
        let first = i64::from(self.chunk.first());
        let acc = self.keys.entry(key).or_insert_with(|| KeyAcc { since: first, unknown: true, ..KeyAcc::default() });
        if acc.state == next && !acc.unknown {
            return;
        }
        for (l, &shift) in LEVELS.iter().enumerate() {
            let start = bucket_start(hour >> shift, shift).max(first);
            if hour > start && hour > acc.since {
                if acc.unknown {
                    acc.lead[l] = true;
                } else {
                    acc.acc[l] = acc.acc[l].then(Sum::held(&acc.state));
                }
            }
            acc.changed[l] = true;
            if let Held::Missing(why) = &next
                && acc.reason[l].is_none()
            {
                acc.reason[l] = Some(Arc::clone(why));
            }
        }
        acc.state = next;
        acc.since = hour;
        acc.unknown = false;
    }

    fn entry(&mut self, level: usize, bucket: i64) -> (&mut Vec<u8>, &mut Encoder) {
        let at = i32::try_from(bucket).unwrap_or(i32::MAX);
        if self.out[level].last().is_none_or(|(last, _)| *last != at) {
            self.out[level].push((at, Vec::new()));
            self.encoders[level].reset();
        }
        let (_, bytes) = self.out[level].last_mut().expect("an entry was just made");
        (bytes, &mut self.encoders[level])
    }

    fn seed(&mut self) {
        for (l, &shift) in LEVELS.iter().enumerate() {
            let mut out = Vec::new();
            let mut encoder = Encoder::default();
            let absent = self.replay.absent().cloned().unwrap_or_else(|| Arc::from(""));
            let id = define(&mut encoder, &absent, &mut out);
            let mut w = Writer { bytes: out };
            w.u8(L_SEED);
            w.u64(id);
            let mut out = w.bytes;
            for (&key, acc) in &self.keys {
                let mut head = Vec::new();
                let mut body = Writer::default();
                body.u8(L_HOLD);
                body.u64(key);
                put_held(&mut body, &mut encoder, &acc.state, &mut head);
                out.extend_from_slice(&head);
                out.extend_from_slice(&body.bytes);
            }
            let (bytes, held) = self.entry(l, bucket_of(self.chunk.first(), shift));
            bytes.extend_from_slice(&out);
            *held = encoder;
        }
    }

    fn close(&mut self, level: usize, bucket: i64) {
        let (_, held) = self.entry(level, bucket);
        let mut encoder = std::mem::take(held);
        let mut out = Vec::new();
        for (&key, acc) in &mut self.keys {
            acc.acc[level] = acc.acc[level].then(Sum::held(&acc.state));
            if acc.changed[level] {
                let mut head = Vec::new();
                let mut body = Writer::default();
                body.u8(L_BUCKET);
                body.u64(key);
                acc.acc[level].encode(&mut body);
                put_held(&mut body, &mut encoder, &acc.state, &mut head);
                let lead = if acc.lead[level] { 2 } else { 0 };
                match &acc.reason[level] {
                    Some(why) => {
                        let id = define(&mut encoder, why, &mut head);
                        body.u8(1 | lead);
                        body.u64(id);
                    }
                    None => body.u8(lead),
                }
                out.extend_from_slice(&head);
                out.extend_from_slice(&body.bytes);
            }
            acc.acc[level] = Sum::EMPTY;
            acc.changed[level] = false;
            acc.reason[level] = None;
            acc.lead[level] = false;
        }
        let (bytes, held) = self.entry(level, bucket);
        bytes.extend_from_slice(&out);
        *held = encoder;
    }

    pub fn hour(&mut self, hour: i32, bytes: &[u8]) -> Result<(), CodecError> {
        let records = self.decoder.hour(hour, bytes)?;
        let mut changes: Vec<(u64, Held)> = Vec::new();
        let mut gap: Option<Arc<str>> = None;
        self.replay.hour(hour, &records, |event| match event {
            SeriesEvent::Reading { key, reading, .. } => changes.push((key, Held::of(reading))),
            SeriesEvent::GapBegins { reason, .. } => gap = Some(Arc::clone(reason)),
            SeriesEvent::GapEnds { .. } => {}
        });
        if let Some(why) = gap {
            let known: Vec<u64> = self.keys.keys().copied().collect();
            for key in known {
                if !changes.iter().any(|(k, _)| *k == key) {
                    changes.push((key, Held::Missing(Arc::clone(&why))));
                }
            }
        }
        let at = i64::from(hour);
        if hour == self.chunk.first() {
            for (key, next) in changes {
                self.keys.insert(key, KeyAcc { state: next, since: at, ..KeyAcc::default() });
            }
            self.seed();
        } else {
            for (key, next) in changes {
                self.change(key, at, next);
            }
        }
        for (l, &shift) in LEVELS.iter().enumerate() {
            if (at + 1) & ((1 << shift) - 1) == 0 || hour == self.chunk.last() {
                self.close(l, at >> shift);
            }
        }
        Ok(())
    }

    pub fn take(&mut self, level: usize) -> Vec<(i32, Vec<u8>)> {
        std::mem::take(&mut self.out[level])
    }
}

pub fn build(chunk: Span, hours: &[(i32, Vec<u8>)]) -> Result<[Vec<(i32, Vec<u8>)>; LEVELS.len()], CodecError> {
    let mut b = LevelBuilder::new(chunk);
    for (hour, bytes) in hours {
        b.hour(*hour, bytes)?;
    }
    Ok([b.take(0), b.take(1), b.take(2)])
}

#[derive(Clone, Debug, Default)]
pub struct LevelReader {
    decoder: Decoder,
    pub carried: BTreeMap<u64, Held>,
    last: Option<(i64, BTreeMap<u64, Bucket>)>,
}

impl LevelReader {
    pub fn entry(&mut self, bucket: i64, bytes: &[u8], mut done: impl FnMut(i64, BTreeMap<u64, Bucket>)) -> Result<(), CodecError> {
        self.decoder.reset();
        let mut r = Reader::new(bytes);
        let mut records: BTreeMap<u64, Stored> = BTreeMap::new();
        let mut seeded = false;
        while !r.is_done() {
            match r.u8()? {
                L_REASON => self.decoder.define(&mut r)?,
                L_SEED => {
                    let absent = self.decoder.reason(&mut r)?;
                    seeded = true;
                    for held in self.carried.values_mut() {
                        if let Held::Value(_) = held {
                            *held = Held::Missing(Arc::clone(&absent));
                        }
                    }
                }
                L_HOLD => {
                    let key = r.u64()?;
                    let held = take_held(&mut r, &mut self.decoder)?;
                    self.carried.insert(key, held);
                }
                L_BUCKET => {
                    let key = r.u64()?;
                    let sum = Sum::decode(&mut r)?;
                    let end = take_held(&mut r, &mut self.decoder)?;
                    let bits = r.u8()?;
                    let reason = if bits & 1 != 0 { Some(self.decoder.reason(&mut r)?) } else { None };
                    records.insert(key, Stored { bucket: Bucket { sum, end, reason }, lead: bits & 2 != 0 });
                }
                tag => return Err(CodecError::BadTag(tag)),
            }
        }
        let mut now: BTreeMap<u64, Bucket> = BTreeMap::new();
        for (key, held) in &self.carried {
            if !records.contains_key(key) && *held != Held::Absent {
                let reason = match held {
                    Held::Missing(why) => Some(Arc::clone(why)),
                    _ => None,
                };
                now.insert(*key, Bucket { sum: Sum::held(held), end: held.clone(), reason });
            }
        }
        for (key, Stored { mut bucket, lead }) in records {
            if lead {
                let before = self.carried.get(&key).cloned().unwrap_or_default();
                bucket.sum = Sum::held(&before).then(bucket.sum);
                if let Held::Missing(why) = &before {
                    bucket.reason = Some(Arc::clone(why));
                }
            }
            self.carried.insert(key, bucket.end.clone());
            now.insert(key, bucket);
        }
        let _ = seeded;
        match self.last.take() {
            Some((at, mut before)) if at == bucket => {
                for (key, b) in now {
                    match before.get_mut(&key) {
                        Some(held) => {
                            held.sum = held.sum.then(b.sum);
                            held.end = b.end;
                            held.reason = held.reason.take().or(b.reason);
                        }
                        None => {
                            let mut b = b;
                            b.sum = Sum::held(&Held::Absent).then(b.sum);
                            before.insert(key, b);
                        }
                    }
                }
                self.last = Some((at, before));
            }
            Some((at, before)) => {
                done(at, before);
                self.last = Some((bucket, now));
            }
            None => self.last = Some((bucket, now)),
        }
        Ok(())
    }

    pub fn finish(&mut self, mut done: impl FnMut(i64, BTreeMap<u64, Bucket>)) {
        if let Some((at, b)) = self.last.take() {
            done(at, b);
        }
    }
}
