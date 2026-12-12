use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use timeline::Span;
use widget_data::model::series::{Summary, flag};
use widget_data::model::{CodecError, Reader, Writer};

use crate::stream::{Dark, Decoder, Encoder, Reading, Record};
use crate::stream_replay::{SeriesEvent, SeriesReplay};

pub const LEVELS: [u32; 3] = [4, 8, 12];

pub const RECORDED: u64 = u64::MAX;

pub const VARIED: u8 = 0x80;

pub fn differs(a: Option<&Arc<str>>, b: Option<&Arc<str>>) -> bool {
    matches!((a, b), (Some(x), Some(y)) if x != y)
}

pub fn unlike(a: (Option<&Arc<str>>, Option<&Dark>), b: (Option<&Arc<str>>, Option<&Dark>)) -> bool {
    differs(a.0, b.0) || matches!((a.1, b.1), (Some(x), Some(y)) if x != y)
}

pub fn recorded(replay: &SeriesReplay) -> Held {
    match replay.dark() {
        Some(dark) => Held::Dark(dark.clone()),
        None => Held::Value(1),
    }
}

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
    pub partial_min: i64,
    pub partial_max: i64,
    pub flags: u8,
}

fn extent(a: (bool, i64, i64), b: (bool, i64, i64)) -> (i64, i64) {
    match (a.0, b.0) {
        (true, true) => (a.1.min(b.1), a.2.max(b.2)),
        (true, false) => (a.1, a.2),
        (false, true) => (b.1, b.2),
        (false, false) => (0, 0),
    }
}

const BREAKS: u8 = flag::BREAK_BEFORE | flag::BREAK_AFTER;

impl Sum {
    pub const EMPTY: Sum = Sum { first: 0, last: 0, min: 0, max: 0, partial_min: 0, partial_max: 0, flags: 0 };

    pub fn held(state: &Held) -> Sum {
        match state {
            Held::Absent => Sum { flags: flag::ABSENT | BREAKS, ..Sum::EMPTY },
            Held::Missing(_) | Held::Dark(_) => Sum { flags: flag::MISSING | BREAKS, ..Sum::EMPTY },
            Held::Value(v) => Sum { first: *v, last: *v, min: *v, max: *v, flags: flag::VALUE | flag::EXACT, ..Sum::EMPTY },
            Held::AtLeast(v, _) => Sum { first: *v, last: *v, partial_min: *v, partial_max: *v, flags: flag::VALUE | flag::PARTIAL, ..Sum::EMPTY },
        }
    }

    pub fn is_exact(&self) -> bool {
        self.flags & flag::EXACT != 0
    }

    pub fn is_partial(&self) -> bool {
        self.flags & flag::PARTIAL != 0
    }

    pub fn extent(&self) -> (i64, i64) {
        extent((self.is_exact(), self.min, self.max), (self.is_partial(), self.partial_min, self.partial_max))
    }

    pub fn is_empty(&self) -> bool {
        self.flags == 0
    }

    pub fn has_value(&self) -> bool {
        self.flags & flag::VALUE != 0
    }

    pub fn varied(&self) -> bool {
        self.flags & VARIED != 0
    }

    pub fn vary(self, varied: bool) -> Sum {
        if varied { Sum { flags: self.flags | VARIED, ..self } } else { self }
    }

    pub fn then(self, b: Sum) -> Sum {
        if self.is_empty() {
            return b;
        }
        if b.is_empty() {
            return self;
        }
        let (av, bv) = (self.has_value(), b.has_value());
        let mut flags = (self.flags | b.flags) & (flag::CONTENT | VARIED);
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
        let (min, max) = extent((self.is_exact(), self.min, self.max), (b.is_exact(), b.min, b.max));
        let (partial_min, partial_max) = extent((self.is_partial(), self.partial_min, self.partial_max), (b.is_partial(), b.partial_min, b.partial_max));
        Sum { first, last, min, max, partial_min, partial_max, flags }
    }

    pub fn summary(&self) -> Summary {
        self.summary_at(widget_data::Scale::ONE)
    }

    pub fn summary_scaled(&self, decimals: u8) -> Summary {
        self.summary_at(widget_data::Scale::Decimal(decimals))
    }

    pub fn summary_at(&self, scale: widget_data::Scale) -> Summary {
        let f = |v: i64| scale.plotted(v);
        let flags = self.flags & !VARIED;
        if !self.has_value() {
            return Summary { flags, ..Summary::EMPTY };
        }
        let (min, max) = if self.is_exact() { (f(self.min), f(self.max)) } else { (0.0, 0.0) };
        let (partial_min, partial_max) = if self.is_partial() { (f(self.partial_min), f(self.partial_max)) } else { (0.0, 0.0) };
        Summary { first: f(self.first), last: f(self.last), min, max, partial_min, partial_max, flags }
    }

    fn encode(&self, w: &mut Writer) {
        w.u8(self.flags);
        if !self.has_value() {
            return;
        }
        w.i64(self.first);
        w.i64(self.last);
        if self.is_exact() {
            w.i64(self.min);
            w.i64(self.max);
        }
        if self.is_partial() {
            w.i64(self.partial_min);
            w.i64(self.partial_max);
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Sum, CodecError> {
        let flags = r.u8()?;
        let mut sum = Sum { flags, ..Sum::EMPTY };
        if !sum.has_value() {
            return Ok(sum);
        }
        (sum.first, sum.last) = (r.i64()?, r.i64()?);
        if sum.is_exact() {
            (sum.min, sum.max) = (r.i64()?, r.i64()?);
        }
        if sum.is_partial() {
            (sum.partial_min, sum.partial_max) = (r.i64()?, r.i64()?);
        }
        Ok(sum)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Held {
    #[default]
    Absent,
    Value(i64),
    Missing(Arc<str>),
    Dark(Dark),
    AtLeast(i64, Arc<str>),
}

impl Held {
    pub fn of(reading: &Reading) -> Held {
        match reading {
            Reading::Value(v) => Held::Value(*v),
            Reading::Missing(why) => Held::Missing(Arc::clone(why)),
            Reading::AtLeast(v, why) => Held::AtLeast(*v, Arc::clone(why)),
        }
    }

    pub fn reading(&self) -> Reading {
        match self {
            Held::Value(v) => Reading::Value(*v),
            Held::AtLeast(v, why) => Reading::AtLeast(*v, Arc::clone(why)),
            Held::Missing(why) => Reading::Missing(Arc::clone(why)),
            Held::Dark(dark) => Reading::Missing(Arc::clone(dark.reason())),
            Held::Absent => Reading::Missing(Arc::from("")),
        }
    }

    pub fn missing(&self) -> Option<&Arc<str>> {
        match self {
            Held::Missing(why) => Some(why),
            Held::Dark(dark) => Some(dark.reason()),
            Held::Value(_) | Held::AtLeast(..) | Held::Absent => None,
        }
    }

    fn explained(&self) -> Option<Held> {
        self.missing().map(|_| self.clone())
    }

    pub fn scaled(&self, decimals: u8) -> Option<widget_data::Fixed> {
        self.scaled_by(widget_data::Scale::Decimal(decimals))
    }

    pub fn scaled_by(&self, scale: widget_data::Scale) -> Option<widget_data::Fixed> {
        match self {
            Held::Value(v) => scale.fixed(*v).ok(),
            Held::AtLeast(..) | Held::Missing(_) | Held::Dark(_) | Held::Absent => None,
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
    pub dark: Option<Dark>,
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
        Held::Missing(why) | Held::Dark(Dark::Gap(why)) => {
            let id = define(encoder, why, out);
            w.u8(2);
            w.u64(id);
        }
        Held::Dark(Dark::Blind(why)) => {
            let id = define(encoder, why, out);
            w.u8(3);
            w.u64(id);
        }
        Held::AtLeast(v, why) => {
            let id = define(encoder, why, out);
            w.u8(4);
            w.i64(*v);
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

fn take_held(r: &mut Reader<'_>, decoder: &mut Decoder, coverage: bool) -> Result<Held, CodecError> {
    Ok(match r.u8()? {
        0 => Held::Absent,
        1 => Held::Value(r.i64()?),
        2 if coverage => Held::Dark(Dark::Gap(decoder.reason(r)?)),
        2 => Held::Missing(decoder.reason(r)?),
        3 if coverage => Held::Dark(Dark::Blind(decoder.reason(r)?)),
        4 if !coverage => {
            let v = r.i64()?;
            Held::AtLeast(v, decoder.reason(r)?)
        }
        tag => return Err(CodecError::BadTag(tag)),
    })
}

#[derive(Clone, Debug, Default)]
pub struct Population {
    replay: SeriesReplay,
    pub state: BTreeMap<u64, Held>,
    keys: Option<BTreeSet<u64>>,
}

fn kept(keys: Option<&BTreeSet<u64>>, key: u64) -> bool {
    key == RECORDED || keys.is_none_or(|k| k.contains(&key))
}

impl Population {
    pub fn only(self, keys: Option<&BTreeSet<u64>>) -> Self {
        Self { keys: keys.cloned(), ..self }
    }

    pub fn replay(&self) -> &SeriesReplay {
        &self.replay
    }

    pub fn resume(state: BTreeMap<u64, Held>, absent: Option<Arc<str>>) -> Self {
        let lines = state.iter().filter(|(k, h)| **k != RECORDED && **h != Held::Absent).map(|(k, h)| (*k, (h.reading(), i32::MIN))).collect();
        let dark = match state.get(&RECORDED) {
            Some(Held::Dark(dark)) => Some(dark.clone()),
            _ => None,
        };
        Self { replay: SeriesReplay::resume_with(lines, dark, absent), state, keys: None }
    }

    fn held(&self, reading: Option<&Reading>) -> Held {
        match reading {
            Some(reading) if self.replay.dark().is_none() => Held::of(reading),
            _ => Held::Absent,
        }
    }

    pub fn hour(&mut self, hour: i32, records: &[Record]) -> Vec<(u64, Held)> {
        let filtered: Vec<Record>;
        let records = match &self.keys {
            Some(keys) => {
                filtered = records.iter().filter(|r| !matches!(r, Record::Set { key, .. } | Record::Gone { key } if !kept(Some(keys), *key))).cloned().collect();
                &filtered
            }
            None => records,
        };
        let mut events: Vec<(u64, Option<Reading>)> = Vec::new();
        self.replay.hour(hour, records, |event| match event {
            SeriesEvent::Reading { key, reading, .. } => events.push((key, Some(reading.clone()))),
            SeriesEvent::Gone { key, .. } => events.push((key, None)),
            SeriesEvent::GapBegins { .. } | SeriesEvent::GapEnds { .. } => {}
        });
        let mut changes: BTreeMap<u64, Held> = BTreeMap::new();
        if self.replay.dark().is_some() {
            for (&key, held) in &self.state {
                if key != RECORDED && *held != Held::Absent {
                    changes.insert(key, Held::Absent);
                }
            }
        }
        if records.iter().any(|r| matches!(r, Record::Sight { .. } | Record::Seed { .. })) {
            let keys: std::collections::BTreeSet<u64> = self.state.keys().chain(self.replay.lines.keys()).copied().filter(|k| *k != RECORDED).collect();
            events = keys.into_iter().map(|k| (k, self.replay.lines.get(&k).map(|(r, _)| r.clone()))).collect();
        }
        for (key, reading) in events {
            let next = self.held(reading.as_ref());
            if self.state.get(&key).cloned().unwrap_or_default() == next {
                changes.remove(&key);
            } else {
                changes.insert(key, next);
            }
        }
        let light = recorded(&self.replay);
        if self.state.get(&RECORDED) != Some(&light) {
            changes.insert(RECORDED, light);
        }
        for (key, held) in &changes {
            self.state.insert(*key, held.clone());
        }
        changes.into_iter().collect()
    }
}

#[derive(Clone, Debug, Default)]
struct KeyAcc {
    state: Held,
    since: i64,
    acc: [Sum; LEVELS.len()],
    changed: [bool; LEVELS.len()],
    reason: [Option<Held>; LEVELS.len()],
    varied: [bool; LEVELS.len()],
}

pub struct LevelBuilder {
    chunk: Span,
    decoder: Decoder,
    population: Population,
    keys: BTreeMap<u64, KeyAcc>,
    out: [Vec<(i32, Vec<u8>)>; LEVELS.len()],
    encoders: [Encoder; LEVELS.len()],
}

impl LevelBuilder {
    pub fn new(chunk: Span) -> Self {
        Self { chunk, decoder: Decoder::default(), population: Population::default(), keys: BTreeMap::new(), out: Default::default(), encoders: Default::default() }
    }

    fn change(&mut self, key: u64, hour: i64, next: Held) {
        let first = i64::from(self.chunk.first());
        let acc = self.keys.entry(key).or_insert_with(|| KeyAcc { since: first, ..KeyAcc::default() });
        if acc.state == next {
            return;
        }
        for (l, &shift) in LEVELS.iter().enumerate() {
            let start = bucket_start(hour >> shift, shift).max(first);
            if hour > start && hour > acc.since {
                acc.acc[l] = acc.acc[l].then(Sum::held(&acc.state));
            }
            acc.changed[l] = true;
            let explained = next.explained();
            acc.varied[l] |= hour != start && matches!((&acc.reason[l], &explained), (Some(was), Some(now)) if was != now);
            if hour == start || acc.reason[l].is_none() {
                acc.reason[l] = explained;
            }
        }
        acc.state = next;
        acc.since = hour;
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
            let mut encoder = Encoder::default();
            let mut out = Vec::new();
            let absent = self.population.replay().absent().cloned().unwrap_or_else(|| Arc::from(""));
            let id = define(&mut encoder, &absent, &mut out);
            let mut w = Writer { bytes: out };
            w.u8(L_SEED);
            w.u64(id);
            let mut out = w.bytes;
            for (&key, acc) in self.keys.iter().filter(|(_, acc)| acc.state != Held::Absent) {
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
            acc.acc[level] = acc.acc[level].then(Sum::held(&acc.state)).vary(acc.varied[level]);
            if acc.changed[level] {
                let mut head = Vec::new();
                let mut body = Writer::default();
                body.u8(L_BUCKET);
                body.u64(key);
                acc.acc[level].encode(&mut body);
                put_held(&mut body, &mut encoder, &acc.state, &mut head);
                match acc.reason[level].as_ref().and_then(|held| held.missing().map(|why| (held, why))) {
                    Some((held, why)) => {
                        let id = define(&mut encoder, why, &mut head);
                        body.u8(if matches!(held, Held::Dark(Dark::Blind(_))) { 3 } else { 1 });
                        body.u64(id);
                    }
                    None => body.u8(0),
                }
                out.extend_from_slice(&head);
                out.extend_from_slice(&body.bytes);
            }
            acc.acc[level] = Sum::EMPTY;
            acc.changed[level] = false;
            acc.varied[level] = false;
            acc.reason[level] = acc.state.explained();
        }
        let (bytes, held) = self.entry(level, bucket);
        bytes.extend_from_slice(&out);
        *held = encoder;
    }

    pub fn hour(&mut self, hour: i32, bytes: &[u8]) -> Result<(), CodecError> {
        let records = self.decoder.hour(hour, bytes)?;
        if let Err(refusal) = self.admits(hour, &records) {
            self.decoder.rewind();
            return Err(refusal);
        }
        let changes = self.population.hour(hour, &records);
        self.changes(hour, changes);
        Ok(())
    }

    pub fn changes(&mut self, hour: i32, changes: Vec<(u64, Held)>) {
        let at = i64::from(hour);
        if hour == self.chunk.first() {
            for (key, next) in changes {
                let reason = next.explained();
                self.keys.insert(key, KeyAcc { state: next, since: at, reason: [reason.clone(), reason.clone(), reason], ..KeyAcc::default() });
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
    }

    pub fn take(&mut self, level: usize) -> Vec<(i32, Vec<u8>)> {
        std::mem::take(&mut self.out[level])
    }

    pub fn ready(&mut self, level: usize, hour: i32) -> Vec<(i32, Vec<u8>)> {
        let shift = LEVELS[level];
        let closed = (i64::from(hour) + 1) & ((1 << shift) - 1) == 0 || hour == self.chunk.last();
        let keep = usize::from(!closed && !self.out[level].is_empty());
        let n = self.out[level].len() - keep;
        self.out[level].drain(..n).collect()
    }
}

impl LevelBuilder {
    fn admits(&self, hour: i32, records: &[Record]) -> Result<(), CodecError> {
        if records.iter().any(|r| matches!(r, Record::Set { key: RECORDED, .. } | Record::Gone { key: RECORDED })) {
            return Err(refused(format!("hour {hour} sets series key {RECORDED}, which the levels hold as the recording's coverage")));
        }
        if (hour == self.chunk.first() || crate::stream::segment_starts(hour)) && !records.iter().any(|r| matches!(r, Record::Seed { .. })) {
            return Err(refused(format!("hour {hour} starts a chunk or a 256-hour segment but holds no seed, so a reader starting there would not see what is held")));
        }
        if !crate::stream::seeds_marked(records) {
            return Err(refused(format!("a seed at hour {hour} is neither lit nor dark, so it says nothing about what was recorded")));
        }
        Ok(())
    }
}

fn refused(rule: String) -> CodecError {
    CodecError::Refused(widget_data::model::Refusal::new(rule))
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
    pub absent: Option<Arc<str>>,
    pub carried: BTreeMap<u64, Held>,
    last: Option<(i64, BTreeMap<u64, Bucket>)>,
    keys: Option<BTreeSet<u64>>,
}

impl LevelReader {
    pub fn only(keys: Option<&BTreeSet<u64>>) -> Self {
        Self { keys: keys.cloned(), ..Self::default() }
    }

    pub fn entry(&mut self, bucket: i64, bytes: &[u8], mut done: impl FnMut(i64, BTreeMap<u64, Bucket>)) -> Result<(), CodecError> {
        self.decoder.reset();
        let mut r = Reader::new(bytes);
        let mut records: BTreeMap<u64, Bucket> = BTreeMap::new();
        while !r.is_done() {
            match r.u8()? {
                L_REASON => self.decoder.define(&mut r)?,
                L_SEED => {
                    self.absent = Some(self.decoder.reason(&mut r)?);
                    self.carried.clear();
                }
                L_HOLD => {
                    let key = r.u64()?;
                    let held = take_held(&mut r, &mut self.decoder, key == RECORDED)?;
                    if kept(self.keys.as_ref(), key) {
                        self.carried.insert(key, held);
                    }
                }
                L_BUCKET => {
                    let key = r.u64()?;
                    let sum = Sum::decode(&mut r)?;
                    let end = take_held(&mut r, &mut self.decoder, key == RECORDED)?;
                    let flag = r.u8()?;
                    let reason = if flag & 1 != 0 { Some(self.decoder.reason(&mut r)?) } else { None };
                    let dark = reason.as_ref().filter(|_| key == RECORDED).map(|why| if flag & 2 != 0 { Dark::Blind(Arc::clone(why)) } else { Dark::Gap(Arc::clone(why)) });
                    if kept(self.keys.as_ref(), key) {
                        records.insert(key, Bucket { sum, end, reason, dark });
                    }
                }
                tag => return Err(CodecError::BadTag(tag)),
            }
        }
        let mut now: BTreeMap<u64, Bucket> = BTreeMap::new();
        for (key, held) in &self.carried {
            if !records.contains_key(key) && *held != Held::Absent {
                let dark = match held {
                    Held::Dark(dark) => Some(dark.clone()),
                    _ => None,
                };
                now.insert(*key, Bucket { sum: Sum::held(held), end: held.clone(), reason: held.missing().cloned(), dark });
            }
        }
        for (key, bucket) in records {
            self.carried.insert(key, bucket.end.clone());
            now.insert(key, bucket);
        }
        match self.last.take() {
            Some((at, mut before)) if at == bucket => {
                for (key, held) in before.iter_mut() {
                    if !now.contains_key(key) {
                        held.sum = held.sum.then(Sum::held(&Held::Absent));
                        held.end = Held::Absent;
                    }
                }
                for (key, b) in now {
                    match before.get_mut(&key) {
                        Some(held) => {
                            held.sum = held.sum.then(b.sum).vary(unlike((held.reason.as_ref(), held.dark.as_ref()), (b.reason.as_ref(), b.dark.as_ref())));
                            held.end = b.end;
                            held.reason = held.reason.take().or(b.reason);
                            held.dark = held.dark.take().or(b.dark);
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
