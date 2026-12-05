mod history;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use scene_marks::Key;

pub use history::{BASE_SHIFT, BLOCK_HOURS, BLOCK_SHIFT, BLOCK_SUMMARIES, Block, Exact, GapKind, History, MAX_SHIFT, Point, Prefix, PushError, Reading, Summary, flag};

use crate::fixed::{Fixed, Scale};
use crate::model::{DeltaError, Model};
use crate::model::cell::RowKey;
use crate::model::codec::{Codec, CodecError, Reader, Writer};
use crate::value::{Reason, Value};
use history::{read_points, read_reading, write_points, write_reading};

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub key: RowKey,
    pub lineage: u64,
    pub history: History,
}

impl Line {
    fn new(key: RowKey, lineage: u64) -> Line {
        Line { key, lineage, history: History::default() }
    }
}

pub fn first_lineage(origin: i32, key: &RowKey) -> u64 {
    Key::of(("series-line", origin, key.as_str())).0
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SeriesError {
    DuplicateLine(RowKey),
    OutOfOrder { key: RowKey, hour: i32 },
    Past { key: RowKey, hour: i32 },
    Future { key: RowKey, hour: i32 },
    BeforeOrigin { hour: i32 },
    OutOfRange { key: RowKey, hour: i32 },
    Backwards { hour: i32 },
    NoLine { line: usize },
    Misaligned { hour: i32, shift: u32 },
    Hourly { key: RowKey },
    Exact { key: RowKey, sums: usize, exact: usize },
}

impl fmt::Display for SeriesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SeriesError::DuplicateLine(k) => write!(f, "two series share the key {k:?}"),
            SeriesError::OutOfOrder { key, hour } => write!(f, "series {key:?} has a reading at hour {hour} that is not after its last reading"),
            SeriesError::Past { key, hour } => write!(f, "series {key:?} has a reading at hour {hour}, which the model has already passed"),
            SeriesError::Future { key, hour } => write!(f, "series {key:?} has a reading at hour {hour}, after the model's hour"),
            SeriesError::BeforeOrigin { hour } => write!(f, "hour {hour} is before the series' first hour"),
            SeriesError::OutOfRange { key, hour } => write!(f, "series {key:?} has a value at hour {hour} too large to record"),
            SeriesError::Backwards { hour } => write!(f, "a step to hour {hour} goes backwards"),
            SeriesError::NoLine { line } => write!(f, "the series has no line {line}"),
            SeriesError::Hourly { key } => write!(f, "series {key:?} is given an hourly window; an hourly window is given as its readings, so the picture is the hourly truth"),
            SeriesError::Exact { key, sums, exact } => write!(f, "series {key:?} is given {exact} exact extents for {sums} held buckets; give one for each bucket, or none"),
            SeriesError::Misaligned { hour, shift } => write!(f, "a window starting at hour {hour} does not start a bucket of 2^{shift} hours from the series' first hour, or ends after its hour"),
        }
    }
}

impl std::error::Error for SeriesError {}

#[derive(Clone, Debug, Default)]
pub struct Series {
    origin: i32,
    hour: i32,
    reasons: Vec<Reason>,
    lines: Vec<Line>,
    index: HashMap<RowKey, usize>,
}

impl PartialEq for Series {
    fn eq(&self, other: &Self) -> bool {
        self.origin == other.origin && self.hour == other.hour && self.reasons == other.reasons && self.lines == other.lines
    }
}

fn intern(reasons: &[Reason], fresh: &mut Vec<Reason>, reason: &Reason) -> u32 {
    let i = reasons.iter().chain(fresh.iter()).position(|r| r == reason).unwrap_or_else(|| {
        fresh.push(reason.clone());
        reasons.len() + fresh.len() - 1
    });
    u32::try_from(i).unwrap_or(u32::MAX)
}

const MAX_READING_UNITS: i128 = i128::MAX / 2;

fn reading_units(units: i128) -> Option<i128> {
    (-MAX_READING_UNITS..=MAX_READING_UNITS).contains(&units).then_some(units)
}

fn to_reading(value: &Value, reason: &mut impl FnMut(&Reason) -> u32) -> Option<Reading> {
    Some(match value {
        Value::Known(n) => {
            let f = n.get();
            Reading::Value { units: reading_units(f.units())?, scale: f.scale(), bound: None, reason: 0 }
        }
        Value::Zero => Reading::Value { units: 0, scale: 0, bound: None, reason: 0 },
        Value::Partial { value, reason: r, bound } => {
            Reading::Value { units: reading_units(value.units())?, scale: value.scale(), bound: Some(*bound), reason: reason(r) }
        }
        Value::NotRecorded(r) => Reading::Gap { kind: GapKind::NotRecorded, reason: reason(r) },
        Value::NotApplicable(r) => Reading::Gap { kind: GapKind::NotApplicable, reason: reason(r) },
        Value::Pending(r) => Reading::Gap { kind: GapKind::Pending, reason: reason(r) },
    })
}

impl Series {
    pub fn new(origin: i32, hour: i32) -> Result<Series, SeriesError> {
        if hour < origin {
            return Err(SeriesError::BeforeOrigin { hour });
        }
        Ok(Series { origin, hour, ..Series::default() })
    }

    pub fn origin(&self) -> i32 {
        self.origin
    }

    pub fn hour(&self) -> i32 {
        self.hour
    }

    pub fn covered(&self) -> u64 {
        u64::try_from(i64::from(self.hour) - i64::from(self.origin) + 1).unwrap_or_default()
    }

    pub fn offset(&self, hour: i32) -> Option<u64> {
        u64::try_from(i64::from(hour) - i64::from(self.origin)).ok()
    }

    pub fn hour_of(&self, at: u64) -> i32 {
        i32::try_from(i64::from(self.origin).saturating_add(i64::try_from(at).unwrap_or(i64::MAX))).unwrap_or(i32::MAX)
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    pub fn position(&self, key: &RowKey) -> Option<usize> {
        self.index.get(key).copied()
    }

    pub fn line(&self, key: &RowKey) -> Option<&Line> {
        self.position(key).map(|i| &self.lines[i])
    }

    pub fn reasons(&self) -> &[Reason] {
        &self.reasons
    }

    pub fn value(&self, reading: &Reading) -> Value {
        let reason = |i: u32| self.reasons.get(i as usize).cloned().unwrap_or_else(|| crate::value::fixed_reason("The recording gives no reason."));
        match *reading {
            Reading::Value { units, scale, bound, reason: r } => {
                let f = Fixed::new(units, scale).unwrap_or(Fixed::ZERO);
                match bound {
                    None => Value::known(f),
                    Some(b) => Value::partial(f, reason(r), b),
                }
            }
            Reading::Gap { kind: GapKind::NotRecorded, reason: r } => Value::NotRecorded(reason(r)),
            Reading::Gap { kind: GapKind::NotApplicable, reason: r } => Value::NotApplicable(reason(r)),
            Reading::Gap { kind: GapKind::Pending, reason: r } => Value::Pending(reason(r)),
        }
    }

    pub fn value_at(&self, key: &RowKey, hour: i32) -> Option<(i32, Value)> {
        let p = self.line(key)?.history.at(self.offset(hour)?)?;
        Some((self.hour_of(u64::from(p.at)), self.value(&p.reading)))
    }

    pub fn memory(&self) -> usize {
        size_of::<Series>() + self.lines.iter().map(|l| l.history.memory() + size_of::<Line>()).sum::<usize>()
    }

    fn reindex(&mut self) {
        self.index = self.lines.iter().enumerate().map(|(i, l)| (l.key.clone(), i)).collect();
    }

    pub fn add_line(&mut self, key: RowKey) -> Result<usize, SeriesError> {
        if self.index.contains_key(&key) {
            return Err(SeriesError::DuplicateLine(key));
        }
        self.lines.push(Line::new(key.clone(), first_lineage(self.origin, &key)));
        self.index.insert(key, self.lines.len() - 1);
        Ok(self.lines.len() - 1)
    }

    pub fn shift(&self) -> u32 {
        self.lines.iter().filter_map(|l| l.history.prefix().map(|p| p.shift)).max().unwrap_or(0)
    }

    pub fn add_window(&mut self, key: RowKey, shift: u32, first: i32, sums: Vec<Summary>, exact: Option<Exact>, enter: Option<(i32, &Value)>) -> Result<usize, SeriesError> {
        if self.index.contains_key(&key) {
            return Err(SeriesError::DuplicateLine(key));
        }
        if let Some(e) = exact.as_ref().filter(|e| e.units.len() != sums.len()) {
            return Err(SeriesError::Exact { key, sums: sums.len(), exact: e.units.len() });
        }
        if shift == 0 {
            return Err(SeriesError::Hourly { key });
        }
        let misaligned = SeriesError::Misaligned { hour: first, shift };
        let start = self.offset(first).ok_or(misaligned.clone())?;
        if shift >= MAX_SHIFT || start & ((1u64 << shift) - 1) != 0 {
            return Err(misaligned);
        }
        let edge = start + ((sums.len() as u64) << shift);
        if edge > self.covered() {
            return Err(misaligned);
        }
        let enter = match enter {
            Some((hour, value)) => {
                let at = self.offset(hour).and_then(|a| u32::try_from(a).ok()).filter(|a| u64::from(*a) < edge).ok_or(SeriesError::OutOfOrder { key: key.clone(), hour })?;
                let mut fresh = Vec::new();
                let reading = to_reading(value, &mut |r| intern(&self.reasons, &mut fresh, r)).ok_or(SeriesError::OutOfRange { key: key.clone(), hour })?;
                self.reasons.extend(fresh);
                Some(Point { at, reading })
            }
            None => None,
        };
        let mut line = Line::new(key.clone(), first_lineage(self.origin, &key));
        line.history = History::windowed(shift, start >> shift, sums, exact, enter, edge);
        self.lines.push(line);
        self.index.insert(key, self.lines.len() - 1);
        Ok(self.lines.len() - 1)
    }

    pub fn record(&mut self, line: usize, hour: i32, value: &Value) -> Result<(), SeriesError> {
        let key = self.lines.get(line).map(|l| l.key.clone()).ok_or(SeriesError::NoLine { line })?;
        let at = self.offset(hour).ok_or(SeriesError::BeforeOrigin { hour })?;
        if hour > self.hour {
            return Err(SeriesError::Future { key, hour });
        }
        let at = u32::try_from(at).map_err(|_| SeriesError::OutOfRange { key: key.clone(), hour })?;
        let h = &self.lines[line].history;
        if h.last().is_some_and(|l| at <= l.at) {
            return Err(SeriesError::OutOfOrder { key, hour });
        }
        if u64::from(at) < h.filled() {
            return Err(SeriesError::Past { key, hour });
        }
        let mut fresh = Vec::new();
        let reading = to_reading(value, &mut |r| intern(&self.reasons, &mut fresh, r)).ok_or(SeriesError::OutOfRange { key: key.clone(), hour })?;
        self.reasons.extend(fresh);
        self.lines[line].history.push(Point { at, reading }).map_err(|_| SeriesError::OutOfOrder { key, hour })
    }

    pub fn finish(&mut self) {
        let covered = self.covered();
        for l in &mut self.lines {
            l.history.fill(covered);
        }
    }

    pub fn step(&self, hour: i32) -> Result<SeriesStep<'_>, SeriesError> {
        if hour < self.hour {
            return Err(SeriesError::Backwards { hour });
        }
        let delta = SeriesDelta { hour: (hour != self.hour).then_some(hour), ..SeriesDelta::default() };
        Ok(SeriesStep { base: self, hour, delta, at: HashMap::new(), raw: Vec::new(), fresh: Vec::new(), fresh_at: HashMap::new() })
    }

    pub fn encode_keyframe(&self, w: &mut Writer, sink: &mut dyn FnMut(&Arc<Block>)) {
        self.head(w);
        w.list(&self.lines, |w, l| {
            l.key.encode(w);
            w.u64(l.lineage);
            w.bool(l.history.prefix().is_some());
            if l.history.prefix().is_some() {
                write_window(w, &l.history);
                write_points(w, 0, &l.history.points());
                return;
            }
            w.list(l.history.blocks(), |w, b| {
                sink(b);
                w.u64(b.id());
            });
            let (enter, points) = l.history.open_points();
            w.opt(&enter, |w, p| write_points(w, 0, std::slice::from_ref(p)));
            write_points(w, 0, points);
        });
    }

    pub fn decode_keyframe(r: &mut Reader<'_>, find: &dyn Fn(u64) -> Option<Arc<Block>>) -> Result<Series, CodecError> {
        let mut s = Series::read_head(r)?;
        let reasons = u32::try_from(s.reasons.len()).map_err(|_| CodecError::BadNumber)?;
        let covered = s.covered();
        s.lines = r.list(|r| {
            let key = RowKey::decode(r)?;
            let lineage = r.u64()?;
            if r.bool()? {
                let mut history = read_window(r, reasons, covered)?.ok_or(CodecError::BadNumber)?;
                for p in read_points(r, 0, reasons, covered)? {
                    history.push(p).map_err(|_| CodecError::BadNumber)?;
                }
                history.fill(covered);
                return Ok(Line { key, lineage, history });
            }
            let blocks = r.list(|r| {
                let id = r.u64()?;
                find(id).ok_or(CodecError::MissingBlock(id))
            })?;
            let enter = r.opt(|r| match read_points(r, 0, reasons, 1)?.as_slice() {
                [p] => Ok(*p),
                _ => Err(CodecError::BadNumber),
            })?;
            let points = read_points(r, 0, reasons, u64::from(BLOCK_HOURS))?;
            let history = History::from_blocks(blocks, enter, &points, covered).map_err(|_| CodecError::BadNumber)?;
            Ok(Line { key, lineage, history })
        })?;
        s.reindex();
        if s.index.len() != s.lines.len() {
            return Err(CodecError::BadText);
        }
        Ok(s)
    }

    fn head(&self, w: &mut Writer) {
        w.i64(i64::from(self.origin));
        w.i64(i64::from(self.hour));
        w.list(&self.reasons, |w, r| r.encode(w));
    }

    fn read_head(r: &mut Reader<'_>) -> Result<Series, CodecError> {
        let origin = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
        let hour = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
        if hour < origin {
            return Err(CodecError::BadNumber);
        }
        let reasons = r.list(Reason::decode)?;
        Ok(Series { origin, hour, reasons, ..Series::default() })
    }
}

#[cfg(test)]
thread_local! {
    pub(crate) static PROBES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn probe<T>(found: T) -> T {
    #[cfg(test)]
    PROBES.with(|p| p.set(p.get() + 1));
    found
}

pub struct SeriesStep<'a> {
    base: &'a Series,
    hour: i32,
    delta: SeriesDelta,
    at: HashMap<RowKey, i32>,
    raw: Vec<(usize, i32, RowKey, Value)>,
    fresh: Vec<RowKey>,
    fresh_at: HashMap<RowKey, usize>,
}

impl SeriesStep<'_> {
    pub fn reading(&mut self, key: &RowKey, hour: i32, value: &Value) -> Result<&mut Self, SeriesError> {
        if hour > self.hour {
            return Err(SeriesError::Future { key: key.clone(), hour });
        }
        if hour <= self.base.hour {
            return Err(SeriesError::Past { key: key.clone(), hour });
        }
        if self.at.get(key).is_some_and(|last| hour <= *last) {
            return Err(SeriesError::OutOfOrder { key: key.clone(), hour });
        }
        if to_reading(value, &mut |_| 0).is_none() {
            return Err(SeriesError::OutOfRange { key: key.clone(), hour });
        }
        let line = match self.base.position(key) {
            Some(i) => i,
            None => {
                let i = match probe(self.fresh_at.get(key)) {
                    Some(&i) => i,
                    None => {
                        self.fresh.push(key.clone());
                        self.fresh_at.insert(key.clone(), self.fresh.len() - 1);
                        self.fresh.len() - 1
                    }
                };
                self.base.lines.len() + i
            }
        };
        self.at.insert(key.clone(), hour);
        self.raw.push((line, hour, key.clone(), value.clone()));
        Ok(self)
    }

    pub fn remove(&mut self, key: &RowKey) -> &mut Self {
        if self.base.line(key).is_some() && !self.delta.removed.contains(key) {
            self.delta.removed.push(key.clone());
        }
        self
    }

    pub fn order(&mut self, keys: Vec<RowKey>) -> &mut Self {
        self.delta.order = Some(keys);
        self
    }

    pub fn finish(mut self) -> SeriesDelta {
        let mut raw = std::mem::take(&mut self.raw);
        raw.sort_by_key(|(line, hour, _, _)| (*hour, *line));
        let base = &self.base.reasons;
        let mut slots: HashMap<usize, usize> = HashMap::new();
        let mut order: Vec<usize> = Vec::new();
        for (line, hour, key, value) in raw {
            let fresh = &mut self.delta.reasons;
            let Some(reading) = to_reading(&value, &mut |r| intern(base, fresh, r)) else { continue };
            let slot = *slots.entry(line).or_insert_with(|| {
                self.delta.appended.push((key, Vec::new()));
                order.push(line);
                self.delta.appended.len() - 1
            });
            self.delta.appended[slot].1.push((hour, reading));
        }
        let mut by_line: Vec<(usize, (RowKey, Stamped))> = order.into_iter().zip(std::mem::take(&mut self.delta.appended)).collect();
        by_line.sort_by_key(|(line, _)| *line);
        self.delta.appended = by_line.into_iter().map(|(_, a)| a).collect();
        self.delta
    }
}

pub type Stamped = Vec<(i32, Reading)>;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct SeriesDelta {
    pub hour: Option<i32>,
    pub reasons: Vec<Reason>,
    pub removed: Vec<RowKey>,
    pub replaced: Vec<(RowKey, u64, Stamped)>,
    pub appended: Vec<(RowKey, Stamped)>,
    pub order: Option<Vec<RowKey>>,
    pub reset: Option<Box<Series>>,
}

impl SeriesDelta {
    pub fn is_empty(&self) -> bool {
        self.hour.is_none()
            && self.reasons.is_empty()
            && self.removed.is_empty()
            && self.replaced.is_empty()
            && self.appended.is_empty()
            && self.order.is_none()
            && self.reset.is_none()
    }
}

impl Series {
    fn stamped(&self, points: Vec<Point>) -> Stamped {
        points.into_iter().map(|p| (self.hour_of(u64::from(p.at)), p.reading)).collect()
    }

    fn push_stamped(&self, line: &mut Line, points: &[(i32, Reading)]) {
        for (hour, reading) in points {
            let Some(at) = self.offset(*hour).and_then(|a| u32::try_from(a).ok()) else { continue };
            if u64::from(at) < self.covered() {
                let _ = line.history.push(Point { at, reading: *reading });
            }
        }
    }

    fn check(&self, d: &SeriesDelta) -> Result<(), DeltaError> {
        if d.reset.is_some() {
            return Ok(());
        }
        let hour = d.hour.map_or(self.hour, |h| h.max(self.hour));
        let covered = u64::try_from(i64::from(hour) - i64::from(self.origin) + 1).unwrap_or_default();
        let held = |key: &RowKey| match self.line(key) {
            Some(l) if !d.removed.contains(key) => (l.history.last().map(|p| p.at), l.history.filled()),
            _ => (None, 0),
        };
        let mut tails: HashMap<&RowKey, (Option<u32>, u64)> = HashMap::new();
        let replaced = d.replaced.iter().map(|(k, _, p)| (k, p, true));
        for (key, points, fresh) in replaced.chain(d.appended.iter().map(|(k, p)| (k, p, false))) {
            let (mut last, mut filled) = if fresh { (None, 0) } else { tails.get(key).copied().unwrap_or_else(|| held(key)) };
            for (h, _) in points {
                let at = self
                    .offset(*h)
                    .and_then(|a| u32::try_from(a).ok())
                    .filter(|a| u64::from(*a) < covered && u64::from(*a) >= filled && last.is_none_or(|l| *a > l))
                    .ok_or(DeltaError::Reading)?;
                (last, filled) = (Some(at), u64::from(at));
            }
            tails.insert(key, (last, filled));
        }
        Ok(())
    }
}

impl Model for Series {
    type Delta = SeriesDelta;

    fn check(&self) -> Result<(), crate::model::Refusal> {
        Ok(())
    }

    fn admits(&self, _: &SeriesDelta) -> Result<(), crate::model::Refusal> {
        Ok(())
    }

    fn diff(&self, next: &Self) -> SeriesDelta {
        let reset = || SeriesDelta { reset: Some(Box::new(next.clone())), ..SeriesDelta::default() };
        if self.origin != next.origin || next.hour < self.hour || !next.reasons.starts_with(&self.reasons) {
            return reset();
        }
        let windows_move = next.lines.iter().any(|l| match (self.line(&l.key), l.history.prefix()) {
            (Some(old), _) => old.history.prefix().map(|p| (p.shift, p.first, p.sums.len())) != l.history.prefix().map(|p| (p.shift, p.first, p.sums.len())) || !old.history.starts(&l.history),
            (None, prefix) => prefix.is_some(),
        });
        if windows_move && next.lines.iter().any(|l| l.history.prefix().is_some()) {
            return reset();
        }
        let mut d = SeriesDelta { hour: (self.hour != next.hour).then_some(next.hour), ..SeriesDelta::default() };
        d.reasons = next.reasons[self.reasons.len()..].to_vec();
        for l in &next.lines {
            match self.line(&l.key) {
                Some(old) if old.lineage == l.lineage && old.history.starts(&l.history) && {
                    let tail = l.history.points_after(old.history.count());
                    let fits = tail.first().is_none_or(|p| u64::from(p.at) >= old.history.filled());
                    if fits && !tail.is_empty() {
                        d.appended.push((l.key.clone(), next.stamped(tail)));
                    }
                    fits
                } => {}
                None if l.lineage == first_lineage(next.origin, &l.key) => {
                    d.appended.push((l.key.clone(), next.stamped(l.history.points())));
                }
                _ => d.replaced.push((l.key.clone(), l.lineage, next.stamped(l.history.points()))),
            }
        }
        d.removed = self.lines.iter().filter(|l| next.line(&l.key).is_none()).map(|l| l.key.clone()).collect();
        let kept: Vec<&RowKey> = self.lines.iter().map(|l| &l.key).filter(|k| next.line(k).is_some()).collect();
        let fresh = next.lines.iter().filter(|l| self.line(&l.key).is_none()).map(|l| &l.key);
        let expected: Vec<&RowKey> = kept.into_iter().chain(fresh).collect();
        if expected.len() != next.lines.len() || expected.iter().zip(&next.lines).any(|(a, b)| **a != b.key) {
            d.order = Some(next.lines.iter().map(|l| l.key.clone()).collect());
        }
        d
    }

    fn change(&mut self, d: &SeriesDelta) -> Result<(), DeltaError> {
        self.check(d)?;
        if let Some(r) = &d.reset {
            *self = (**r).clone();
            return Ok(());
        }
        self.reasons.extend(d.reasons.iter().cloned());
        if !d.removed.is_empty() {
            self.lines.retain(|l| !d.removed.contains(&l.key));
            self.reindex();
        }
        if let Some(h) = d.hour {
            self.hour = h.max(self.hour);
        }
        for (key, lineage, points) in &d.replaced {
            let mut line = Line::new(key.clone(), *lineage);
            self.push_stamped(&mut line, points);
            match self.position(key) {
                Some(i) => self.lines[i] = line,
                None => {
                    self.lines.push(line);
                    self.index.insert(key.clone(), self.lines.len() - 1);
                }
            }
        }
        for (key, points) in &d.appended {
            let i = match self.position(key) {
                Some(i) => i,
                None => {
                    self.lines.push(Line::new(key.clone(), first_lineage(self.origin, key)));
                    self.index.insert(key.clone(), self.lines.len() - 1);
                    self.lines.len() - 1
                }
            };
            let mut line = std::mem::replace(&mut self.lines[i], Line::new(key.clone(), 0));
            self.push_stamped(&mut line, points);
            self.lines[i] = line;
        }
        self.finish();
        if let Some(order) = &d.order {
            let mut old: Vec<Option<Line>> = std::mem::take(&mut self.lines).into_iter().map(Some).collect();
            for key in order {
                if let Some(i) = self.index.get(key)
                    && let Some(l) = old[*i].take()
                {
                    self.lines.push(l);
                }
            }
            self.lines.extend(old.into_iter().flatten());
            self.reindex();
        }
        Ok(())
    }
}

const BINARY_SCALE: u8 = 0x80;

fn write_scale(w: &mut Writer, scale: Scale) {
    match scale {
        Scale::Decimal(d) => w.u8(d),
        Scale::Binary(b) => w.u8(b | BINARY_SCALE),
    }
}

fn read_scale(r: &mut Reader<'_>) -> Result<Scale, CodecError> {
    let raw = r.u8()?;
    let (binary, n) = (raw & BINARY_SCALE != 0, raw & !BINARY_SCALE);
    if n > crate::fixed::MAX_SCALE {
        return Err(CodecError::BadNumber);
    }
    Ok(if binary { Scale::Binary(n) } else { Scale::Decimal(n) })
}

fn write_stamped(w: &mut Writer, anchor: i32, points: &[(i32, Reading)]) {
    w.usize(points.len());
    let mut prev = 0i128;
    for (hour, reading) in points {
        w.i64(i64::from(anchor) - i64::from(*hour));
        write_reading(w, reading, &mut prev);
    }
}

fn read_stamped(r: &mut Reader<'_>, anchor: i32, reasons: u32) -> Result<Stamped, CodecError> {
    let n = r.usize()?;
    let mut prev = 0i128;
    let mut out = Vec::with_capacity(n.min(BLOCK_HOURS as usize));
    for _ in 0..n {
        let hour = i64::from(anchor).checked_sub(r.i64()?).and_then(|h| i32::try_from(h).ok()).ok_or(CodecError::BadNumber)?;
        out.push((hour, read_reading(r, &mut prev, reasons)?));
    }
    Ok(out)
}

fn write_window(w: &mut Writer, h: &History) {
    w.opt(&h.prefix().cloned(), |w, p| {
        w.u64(u64::from(p.shift));
        w.u64(p.first);
        w.list(&p.sums, |w, s| history::write_summary(w, s));
        w.opt(&p.exact, |w, e| {
            write_scale(w, e.scale);
            w.list(&e.units, |w, (lo, hi)| {
                w.i64(*lo);
                w.i64(*hi);
            });
        });
        let (enter, _) = h.window_enter();
        w.opt(&enter, |w, e| write_points(w, 0, std::slice::from_ref(e)));
    });
}

fn read_window(r: &mut Reader<'_>, reasons: u32, covered: u64) -> Result<Option<History>, CodecError> {
    r.opt(|r| {
        let shift = u32::try_from(r.u64()?).ok().filter(|s| *s < MAX_SHIFT).ok_or(CodecError::BadNumber)?;
        let first = r.u64()?;
        let sums = r.list(history::read_summary)?;
        let exact = r.opt(|r| {
            let scale = read_scale(r)?;
            Ok(Exact::scaled(scale, r.list(|r| Ok((r.i64()?, r.i64()?)))?))
        })?;
        if exact.as_ref().is_some_and(|e| e.units.len() != sums.len()) {
            return Err(CodecError::BadNumber);
        }
        let enter = r.opt(|r| match read_points(r, 0, reasons, 1)?.as_slice() {
            [p] => Ok(*p),
            _ => Err(CodecError::BadNumber),
        })?;
        let edge = first.checked_add(sums.len() as u64).and_then(|n| n.checked_shl(shift)).filter(|e| *e <= covered).ok_or(CodecError::BadNumber)?;
        Ok(History::windowed(shift, first, sums, exact, enter, edge))
    })
}

impl Codec for Series {
    fn encode(&self, w: &mut Writer) {
        self.head(w);
        w.list(&self.lines, |w, l| {
            l.key.encode(w);
            w.u64(l.lineage);
            write_window(w, &l.history);
            write_points(w, 0, &l.history.points());
        });
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let mut s = Series::read_head(r)?;
        let reasons = u32::try_from(s.reasons.len()).map_err(|_| CodecError::BadNumber)?;
        let covered = s.covered();
        s.lines = r.list(|r| {
            let key = RowKey::decode(r)?;
            let lineage = r.u64()?;
            let mut line = Line::new(key, lineage);
            if let Some(h) = read_window(r, reasons, covered)? {
                line.history = h;
            }
            for p in read_points(r, 0, reasons, covered)? {
                if u64::from(p.at) >= covered {
                    return Err(CodecError::BadNumber);
                }
                line.history.push(p).map_err(|_| CodecError::BadNumber)?;
            }
            line.history.fill(covered);
            Ok(line)
        })?;
        s.reindex();
        if s.index.len() != s.lines.len() {
            return Err(CodecError::BadText);
        }
        Ok(s)
    }
}

impl Codec for SeriesDelta {
    fn encode(&self, w: &mut Writer) {
        let anchor = self.hour.unwrap_or_default();
        w.opt(&self.hour, |w, h| w.i64(i64::from(*h)));
        w.list(&self.reasons, |w, r| r.encode(w));
        w.list(&self.removed, |w, k| k.encode(w));
        w.list(&self.replaced, |w, (k, lineage, p)| {
            k.encode(w);
            w.u64(*lineage);
            write_stamped(w, anchor, p);
        });
        w.list(&self.appended, |w, (k, p)| {
            k.encode(w);
            write_stamped(w, anchor, p);
        });
        w.opt(&self.order, |w, o| w.list(o, |w, k| k.encode(w)));
        w.opt(&self.reset, |w, s| s.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let hour = r.opt(|r| i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber))?;
        let anchor = hour.unwrap_or_default();
        let reasons = r.list(Reason::decode)?;
        let limit = u32::MAX;
        let removed = r.list(RowKey::decode)?;
        let replaced = r.list(|r| Ok((RowKey::decode(r)?, r.u64()?, read_stamped(r, anchor, limit)?)))?;
        let appended = r.list(|r| Ok((RowKey::decode(r)?, read_stamped(r, anchor, limit)?)))?;
        let order = r.opt(|r| r.list(RowKey::decode))?;
        let reset = r.opt(|r| Series::decode(r).map(Box::new))?;
        Ok(SeriesDelta { hour, reasons, removed, replaced, appended, order, reset })
    }
}
