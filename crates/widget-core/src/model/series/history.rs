use std::sync::Arc;

use scene_marks::Key;

use crate::fixed::{MAX_SCALE, Scale};
use crate::model::codec::{CodecError, Reader, Writer};
use crate::value::Bound;

pub const BASE_SHIFT: u32 = u8::BITS >> 1;
pub const FAN_SHIFT: u32 = 1 << 1;
pub const BLOCK_SHIFT: u32 = u8::BITS + BASE_SHIFT;
pub const BLOCK_HOURS: u32 = 1 << BLOCK_SHIFT;
pub const MAX_SHIFT: u32 = u32::BITS - 1;
const PAIR: usize = 1 << 1;
const FAN: usize = 1 << FAN_SHIFT;
const LEVELS: usize = ((BLOCK_SHIFT - BASE_SHIFT) / FAN_SHIFT + 1) as usize;

const fn level_shift(level: usize) -> u32 {
    BASE_SHIFT + level as u32 * FAN_SHIFT
}

const fn level_len(level: usize) -> usize {
    1 << (BLOCK_SHIFT - level_shift(level))
}

const fn level_offset(level: usize) -> usize {
    let mut at = 0;
    let mut i = 0;
    while i < level {
        at += level_len(i);
        i += 1;
    }
    at
}

pub const BLOCK_SUMMARIES: usize = level_offset(LEVELS);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GapKind {
    NotRecorded,
    NotApplicable,
    Pending,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reading {
    Value { units: i128, scale: u8, bound: Option<Bound>, reason: u32 },
    Gap { kind: GapKind, reason: u32 },
}

impl Reading {
    pub fn drawn(&self) -> Option<f32> {
        match *self {
            Reading::Value { units, scale, .. } => crate::fixed::Fixed::new(units, scale).ok().map(crate::fixed::Fixed::plotted),
            Reading::Gap { .. } => None,
        }
    }

    pub fn is_value(&self) -> bool {
        matches!(self, Reading::Value { .. })
    }
}


#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Point {
    pub at: u32,
    pub reading: Reading,
}

pub mod flag {
    pub const VALUE: u8 = 1;
    pub const PARTIAL: u8 = VALUE << 1;
    pub const MISSING: u8 = PARTIAL << 1;
    pub const ABSENT: u8 = MISSING << 1;
    pub const BREAK_BEFORE: u8 = ABSENT << 1;
    pub const BREAK_AFTER: u8 = BREAK_BEFORE << 1;
    pub const EXACT: u8 = BREAK_AFTER << 1;
    pub const COARSE: u8 = EXACT << 1;
    pub const CONTENT: u8 = VALUE | PARTIAL | MISSING | ABSENT | EXACT | COARSE;
}

#[cfg(test)]
thread_local! {
    pub(crate) static THENS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Summary {
    pub first: f32,
    pub last: f32,
    pub min: f32,
    pub max: f32,
    pub partial_min: f32,
    pub partial_max: f32,
    pub flags: u8,
}

fn extent(a: (bool, f32, f32), b: (bool, f32, f32)) -> (f32, f32) {
    match (a.0, b.0) {
        (true, true) => (a.1.min(b.1), a.2.max(b.2)),
        (true, false) => (a.1, a.2),
        (false, true) => (b.1, b.2),
        (false, false) => (0.0, 0.0),
    }
}

impl Summary {
    pub const EMPTY: Summary = Summary { first: 0.0, last: 0.0, min: 0.0, max: 0.0, partial_min: 0.0, partial_max: 0.0, flags: 0 };

    pub fn held(state: Option<&Reading>) -> Summary {
        let gap = flag::BREAK_BEFORE | flag::BREAK_AFTER;
        match state {
            None => Summary { flags: flag::ABSENT | gap, ..Summary::EMPTY },
            Some(Reading::Gap { kind: GapKind::NotApplicable, .. }) => Summary { flags: flag::ABSENT | gap, ..Summary::EMPTY },
            Some(Reading::Gap { .. }) => Summary { flags: flag::MISSING | gap, ..Summary::EMPTY },
            Some(r @ Reading::Value { bound: None, .. }) => {
                let v = r.drawn().unwrap_or_default();
                Summary { first: v, last: v, min: v, max: v, flags: flag::VALUE | flag::EXACT, ..Summary::EMPTY }
            }
            Some(r @ Reading::Value { .. }) => {
                let v = r.drawn().unwrap_or_default();
                Summary { first: v, last: v, partial_min: v, partial_max: v, flags: flag::VALUE | flag::PARTIAL, ..Summary::EMPTY }
            }
        }
    }

    pub fn is_exact(&self) -> bool {
        self.flags & flag::EXACT != 0
    }

    pub fn drawn_min(&self) -> f32 {
        extent((self.is_exact(), self.min, self.max), (self.is_partial(), self.partial_min, self.partial_max)).0
    }

    pub fn drawn_max(&self) -> f32 {
        extent((self.is_exact(), self.min, self.max), (self.is_partial(), self.partial_min, self.partial_max)).1
    }

    pub fn is_empty(&self) -> bool {
        self.flags == 0
    }

    pub fn has_value(&self) -> bool {
        self.flags & flag::VALUE != 0
    }

    pub fn is_partial(&self) -> bool {
        self.flags & flag::PARTIAL != 0
    }

    pub fn is_missing(&self) -> bool {
        self.flags & flag::MISSING != 0
    }

    pub fn is_absent(&self) -> bool {
        self.flags & flag::ABSENT != 0
    }

    pub fn breaks_before(&self) -> bool {
        self.flags & flag::BREAK_BEFORE != 0
    }

    pub fn breaks_after(&self) -> bool {
        self.flags & flag::BREAK_AFTER != 0
    }

    pub fn whole(&self) -> bool {
        self.has_value() && !self.breaks_before() && !self.breaks_after() && self.flags & (flag::MISSING | flag::ABSENT) == 0
    }

    pub fn then(self, b: Summary) -> Summary {
        #[cfg(test)]
        THENS.with(|n| n.set(n.get() + 1));
        if self.is_empty() {
            return b;
        }
        if b.is_empty() {
            return self;
        }
        let (av, bv) = (self.has_value(), b.has_value());
        let mut flags = (self.flags | b.flags) & flag::CONTENT;
        if !av || self.breaks_before() {
            flags |= flag::BREAK_BEFORE;
        }
        if !bv || b.breaks_after() {
            flags |= flag::BREAK_AFTER;
        }
        let (first, last) = match (av, bv) {
            (true, true) => (self.first, b.last),
            (true, false) => (self.first, self.last),
            (false, true) => (b.first, b.last),
            (false, false) => (0.0, 0.0),
        };
        let (min, max) = extent((self.is_exact(), self.min, self.max), (b.is_exact(), b.min, b.max));
        let (partial_min, partial_max) = extent((self.is_partial(), self.partial_min, self.partial_max), (b.is_partial(), b.partial_min, b.partial_max));
        Summary { first, last, min, max, partial_min, partial_max, flags }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Tag {
    Exact,
    Partial,
    AtLeast,
    NotRecorded,
    NotApplicable,
    Pending,
}

const TAGS: &[Tag] = &[Tag::Exact, Tag::Partial, Tag::AtLeast, Tag::NotRecorded, Tag::NotApplicable, Tag::Pending];
const SCALE_BITS: u32 = u8::BITS - MAX_SCALE.leading_zeros();
const TAG_BITS: u32 = u8::BITS - SCALE_BITS;
const TAG_MASK: u8 = (1 << TAG_BITS) - 1;

pub(crate) fn write_reading(w: &mut Writer, reading: &Reading, prev: &mut i128) {
    match *reading {
        Reading::Value { units, scale, bound, reason } => {
            let tag = match bound {
                None => Tag::Exact,
                Some(Bound::Partial) => Tag::Partial,
                Some(Bound::AtLeast) => Tag::AtLeast,
            };
            w.u8(tag as u8 | (scale << TAG_BITS));
            w.i128(units - *prev);
            *prev = units;
            if bound.is_some() {
                w.u64(u64::from(reason));
            }
        }
        Reading::Gap { kind, reason } => {
            let tag = match kind {
                GapKind::NotRecorded => Tag::NotRecorded,
                GapKind::NotApplicable => Tag::NotApplicable,
                GapKind::Pending => Tag::Pending,
            };
            w.u8(tag as u8);
            w.u64(u64::from(reason));
        }
    }
}

pub(crate) fn read_reading(r: &mut Reader<'_>, prev: &mut i128, reasons: u32) -> Result<Reading, CodecError> {
    let byte = r.u8()?;
    let tag = *TAGS.get(usize::from(byte & TAG_MASK)).ok_or(CodecError::BadTag(byte))?;
    let reason = |r: &mut Reader<'_>| -> Result<u32, CodecError> {
        let k = u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?;
        if k < reasons { Ok(k) } else { Err(CodecError::BadNumber) }
    };
    Ok(match tag {
        Tag::Exact | Tag::Partial | Tag::AtLeast => {
            let scale = byte >> TAG_BITS;
            if scale > MAX_SCALE {
                return Err(CodecError::BadNumber);
            }
            let units = prev.checked_add(r.i128()?).ok_or(CodecError::BadNumber)?;
            *prev = units;
            let bound = match tag {
                Tag::Partial => Some(Bound::Partial),
                Tag::AtLeast => Some(Bound::AtLeast),
                _ => None,
            };
            let reason = if bound.is_some() { reason(r)? } else { 0 };
            Reading::Value { units, scale, bound, reason }
        }
        Tag::NotRecorded | Tag::NotApplicable | Tag::Pending => {
            if byte & !TAG_MASK != 0 {
                return Err(CodecError::BadTag(byte));
            }
            let kind = match tag {
                Tag::NotRecorded => GapKind::NotRecorded,
                Tag::NotApplicable => GapKind::NotApplicable,
                _ => GapKind::Pending,
            };
            Reading::Gap { kind, reason: reason(r)? }
        }
    })
}

pub(crate) fn write_summary(w: &mut Writer, s: &Summary) {
    w.u8(s.flags);
    for v in [s.first, s.last, s.min, s.max, s.partial_min, s.partial_max] {
        w.u64(u64::from(v.to_bits()));
    }
}

pub(crate) fn read_summary(r: &mut Reader<'_>) -> Result<Summary, CodecError> {
    let flags = r.u8()?;
    let mut next = || -> Result<f32, CodecError> { Ok(f32::from_bits(u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?)) };
    Ok(Summary { flags, first: next()?, last: next()?, min: next()?, max: next()?, partial_min: next()?, partial_max: next()? })
}

pub(crate) fn write_points(w: &mut Writer, start: u32, points: &[Point]) {
    w.usize(points.len());
    let mut at = start;
    let mut units = 0i128;
    for p in points {
        w.u64(u64::from(p.at.wrapping_sub(at)));
        at = p.at;
        write_reading(w, &p.reading, &mut units);
    }
}

pub(crate) fn read_points(r: &mut Reader<'_>, start: u32, reasons: u32, limit: u64) -> Result<Vec<Point>, CodecError> {
    let n = r.usize()?;
    if u64::try_from(n).map_or(true, |n| n > limit) {
        return Err(CodecError::BadNumber);
    }
    let mut out = Vec::with_capacity(n.min(BLOCK_HOURS as usize));
    let mut at = start;
    let mut units = 0i128;
    for i in 0..n {
        let step = u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?;
        if i > 0 && step == 0 {
            return Err(CodecError::BadNumber);
        }
        at = at.checked_add(step).ok_or(CodecError::BadNumber)?;
        let reading = read_reading(r, &mut units, reasons)?;
        out.push(Point { at, reading });
    }
    Ok(out)
}

fn write_enter(w: &mut Writer, enter: Option<&Point>) {
    w.opt(&enter.copied(), |w, p| write_points(w, 0, std::slice::from_ref(p)));
}

fn read_enter(r: &mut Reader<'_>, reasons: u32) -> Result<Option<Point>, CodecError> {
    r.opt(|r| {
        let p = read_points(r, 0, reasons, 1)?;
        match p.as_slice() {
            [one] => Ok(*one),
            _ => Err(CodecError::BadNumber),
        }
    })
}

#[derive(Debug)]
pub struct Block {
    index: u32,
    enter: Option<Point>,
    last: Option<Point>,
    count: u32,
    bytes: Box<[u8]>,
    summaries: Option<Box<[Summary]>>,
    id: u64,
}

impl Block {
    fn new(index: u32, enter: Option<Point>, points: &[Point], summaries: Option<Box<[Summary]>>) -> Block {
        let mut w = Writer::default();
        write_points(&mut w, index << BLOCK_SHIFT, points);
        let bytes = w.bytes.into_boxed_slice();
        let mut e = Writer::default();
        write_enter(&mut e, enter.as_ref());
        let id = Key::of(("history-block", index, &e.bytes[..], &bytes[..])).0;
        let last = points.last().copied().or(enter);
        Block { index, enter, last, count: u32::try_from(points.len()).unwrap_or(u32::MAX), bytes, summaries: summaries.filter(|_| !points.is_empty()), id }
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn index(&self) -> u32 {
        self.index
    }

    pub fn count(&self) -> u32 {
        self.count
    }

    pub fn encoded_len(&self) -> usize {
        self.bytes.len()
    }

    pub fn memory(&self) -> usize {
        size_of::<Block>() + self.bytes.len() + self.summaries.as_ref().map_or(0, |s| s.len() * size_of::<Summary>())
    }

    pub fn points(&self) -> Vec<Point> {
        read_points(&mut Reader::new(&self.bytes), self.index << BLOCK_SHIFT, u32::MAX, u64::from(BLOCK_HOURS)).unwrap_or_default()
    }

    fn summary(&self, level: usize, local: usize) -> Summary {
        match &self.summaries {
            Some(s) => s.get(level_offset(level) + local).copied().unwrap_or(Summary::EMPTY),
            None => Summary::held(self.enter.as_ref().map(|p| &p.reading)),
        }
    }

    fn total(&self) -> Summary {
        self.summary(LEVELS - 1, 0)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.u64(u64::from(self.index));
        write_enter(&mut w, self.enter.as_ref());
        w.bytes.extend_from_slice(&self.bytes);
        w.bytes
    }

    pub fn from_bytes(bytes: &[u8], reasons: u32) -> Result<Block, CodecError> {
        let mut r = Reader::new(bytes);
        let index = u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?;
        let enter = read_enter(&mut r, reasons)?;
        let points = read_points(&mut r, index.checked_shl(BLOCK_SHIFT).ok_or(CodecError::BadNumber)?, reasons, u64::from(BLOCK_HOURS))?;
        if !r.is_done() {
            return Err(CodecError::BadNumber);
        }
        let mut open = Open::new(index, enter);
        open.load(&points)?;
        Ok(open.seal())
    }
}

#[derive(Clone, Debug)]
struct Open {
    index: u32,
    enter: Option<Point>,
    points: Vec<Point>,
    chain: Vec<u64>,
    filled: u32,
    done: [Vec<Summary>; LEVELS],
    acc: [Summary; LEVELS],
}

impl Open {
    fn new(index: u32, enter: Option<Point>) -> Open {
        Open { index, enter, points: Vec::new(), chain: Vec::new(), filled: 0, done: Default::default(), acc: [Summary::EMPTY; LEVELS] }
    }

    fn start(&self) -> u64 {
        u64::from(self.index) << BLOCK_SHIFT
    }

    fn state(&self) -> Option<&Reading> {
        self.points.last().or(self.enter.as_ref()).map(|p| &p.reading)
    }

    fn extend(&mut self, hours: u32) {
        let s = Summary::held(self.state());
        let base = 1u32 << BASE_SHIFT;
        let mut left = hours.min(BLOCK_HOURS - self.filled);
        while left > 0 {
            let into = self.filled & (base - 1);
            let k = left.min(base - into);
            self.acc[0] = self.acc[0].then(s);
            self.filled += k;
            left -= k;
            if self.filled & (base - 1) == 0 {
                self.close(0);
            }
        }
    }

    fn close(&mut self, level: usize) {
        let b = std::mem::replace(&mut self.acc[level], Summary::EMPTY);
        self.done[level].push(b);
        if level + 1 < LEVELS {
            self.acc[level + 1] = self.acc[level + 1].then(b);
            if self.done[level].len().is_multiple_of(FAN) {
                self.close(level + 1);
            }
        }
    }

    fn load(&mut self, points: &[Point]) -> Result<(), CodecError> {
        let start = self.start();
        for p in points {
            let at = u64::from(p.at);
            if at < start + u64::from(self.filled) || at >= start + u64::from(BLOCK_HOURS) {
                return Err(CodecError::BadNumber);
            }
            self.extend(u32::try_from(at - start).map_err(|_| CodecError::BadNumber)? - self.filled);
            self.points.push(*p);
        }
        self.extend(BLOCK_HOURS - self.filled);
        Ok(())
    }

    fn summary(&self, level: usize, local: usize) -> Summary {
        let done = &self.done[level];
        if local < done.len() {
            return done[local];
        }
        if local > done.len() {
            return Summary::EMPTY;
        }
        let mut s = Summary::EMPTY;
        for l in (0..=level).rev() {
            s = s.then(self.acc[l]);
        }
        s
    }

    fn seal(self) -> Block {
        let mut flat = Vec::with_capacity(BLOCK_SUMMARIES);
        for level in &self.done {
            flat.extend_from_slice(level);
        }
        Block::new(self.index, self.enter, &self.points, Some(flat.into_boxed_slice()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushError {
    OutOfOrder,
    Past,
    Future,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Exact {
    pub scale: Scale,
    pub units: Box<[(i64, i64)]>,
}

impl Exact {
    pub fn new(scale: u8, units: Vec<(i64, i64)>) -> Exact {
        Exact { scale: Scale::Decimal(scale), units: units.into_boxed_slice() }
    }

    pub fn scaled(scale: Scale, units: Vec<(i64, i64)>) -> Exact {
        Exact { scale, units: units.into_boxed_slice() }
    }
}

#[derive(Debug)]
pub struct Prefix {
    pub shift: u32,
    pub first: u64,
    pub sums: Box<[Summary]>,
    pub exact: Option<Exact>,
    folds: std::sync::OnceLock<Vec<Box<[Summary]>>>,
}

impl PartialEq for Prefix {
    fn eq(&self, other: &Self) -> bool {
        self.shift == other.shift && self.first == other.first && self.sums == other.sums && self.exact == other.exact
    }
}

impl Prefix {
    pub fn new(shift: u32, first: u64, sums: Box<[Summary]>, exact: Option<Exact>) -> Prefix {
        Prefix { shift, first, sums, exact, folds: std::sync::OnceLock::new() }
    }

    fn levels(&self) -> &[Box<[Summary]>] {
        self.folds.get_or_init(|| {
            let mut levels: Vec<Box<[Summary]>> = Vec::new();
            let mut below: &[Summary] = &self.sums;
            while below.len() > 1 {
                let up: Box<[Summary]> = below.chunks(PAIR).map(|pair| pair.iter().fold(Summary::EMPTY, |s, b| s.then(*b))).collect();
                levels.push(up);
                below = levels.last().map_or(&[], |l| l);
            }
            levels
        })
    }

    pub fn fold(&self, from: usize, to: usize) -> Summary {
        let to = to.min(self.sums.len());
        if from >= to {
            return Summary::EMPTY;
        }
        let levels = self.levels();
        let (mut lo, mut hi) = (from, to);
        let (mut left, mut right) = (Summary::EMPTY, Summary::EMPTY);
        let mut level: &[Summary] = &self.sums;
        let mut up = 0;
        while lo < hi {
            if lo & 1 == 1 {
                left = left.then(level[lo]);
                lo += 1;
            }
            if hi & 1 == 1 {
                hi -= 1;
                right = level[hi].then(right);
            }
            lo >>= 1;
            hi >>= 1;
            level = levels.get(up).map_or(&[], |l| l);
            up += 1;
        }
        left.then(right)
    }

    pub fn extent(&self, i: usize) -> Option<(crate::fixed::Fixed, crate::fixed::Fixed)> {
        let e = self.exact.as_ref()?;
        let (lo, hi) = *e.units.get(i)?;
        self.sums.get(i).filter(|s| s.has_value())?;
        Some((e.scale.fixed(lo).ok()?, e.scale.fixed(hi).ok()?))
    }

    pub fn start(&self) -> u64 {
        self.first << self.shift
    }

    pub fn end(&self) -> u64 {
        (self.first + self.sums.len() as u64) << self.shift
    }

    fn span(&self, lo: u64, hi: u64) -> Summary {
        if hi <= lo || hi <= self.start() || lo >= self.end() {
            return Summary::EMPTY;
        }
        let (lo, hi) = (lo.max(self.start()), hi.min(self.end()));
        let unit = 1u64 << self.shift;
        let (whole_lo, whole_hi) = (lo.div_ceil(unit), hi / unit);
        let coarse = Summary { flags: flag::COARSE | flag::BREAK_BEFORE | flag::BREAK_AFTER, ..Summary::EMPTY };
        if whole_lo >= whole_hi {
            return coarse;
        }
        let head = if lo < whole_lo << self.shift { coarse } else { Summary::EMPTY };
        let tail = if hi > whole_hi << self.shift { coarse } else { Summary::EMPTY };
        let (i0, i1) = (usize::try_from(whole_lo - self.first).unwrap_or(0), usize::try_from(whole_hi - self.first).unwrap_or(0));
        head.then(self.fold(i0, i1)).then(tail)
    }

    fn memory(&self) -> usize {
        size_of::<Prefix>() + self.sums.len() * size_of::<Summary>() + self.exact.as_ref().map_or(0, |e| e.units.len() * size_of::<(i64, i64)>())
    }
}

#[derive(Clone, Debug)]
pub struct History {
    prefix: Option<Arc<Prefix>>,
    sealed: Vec<Arc<Block>>,
    open: Open,
    top: Vec<Vec<Summary>>,
    count: u64,
}

impl Default for History {
    fn default() -> Self {
        History { prefix: None, sealed: Vec::new(), open: Open::new(0, None), top: Vec::new(), count: 0 }
    }
}

fn same_prefix(a: Option<&Arc<Prefix>>, b: Option<&Arc<Prefix>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
        _ => false,
    }
}

impl PartialEq for History {
    fn eq(&self, other: &Self) -> bool {
        same_prefix(self.prefix.as_ref(), other.prefix.as_ref())
            && self.count == other.count
            && self.filled() == other.filled()
            && self.sealed.len() == other.sealed.len()
            && self.sealed.iter().zip(&other.sealed).all(|(a, b)| a.id == b.id)
            && self.open.enter == other.open.enter
            && self.open.points == other.open.points
    }
}

impl History {
    pub fn windowed(shift: u32, first: u64, sums: Vec<Summary>, exact: Option<Exact>, enter: Option<Point>, edge: u64) -> History {
        let mut h = History::default();
        let blocks = edge >> BLOCK_SHIFT;
        for index in 0..blocks {
            h.adopt(Arc::new(Block::new(u32::try_from(index).unwrap_or(u32::MAX), None, &[], None)));
        }
        h.open = Open::new(u32::try_from(blocks).unwrap_or(u32::MAX), None);
        h.open.extend(u32::try_from(edge & u64::from(BLOCK_HOURS - 1)).unwrap_or(0));
        h.open.enter = enter.filter(|p| u64::from(p.at) < edge);
        h.prefix = Some(Arc::new(Prefix::new(shift, first, sums.into_boxed_slice(), exact)));
        h
    }

    pub fn prefix(&self) -> Option<&Arc<Prefix>> {
        self.prefix.as_ref()
    }

    pub fn window_enter(&self) -> (Option<Point>, u64) {
        let edge = self.edge();
        let index = usize::try_from(edge >> BLOCK_SHIFT).unwrap_or(usize::MAX);
        let enter = match self.sealed.get(index) {
            Some(b) => b.enter,
            None => self.open.enter,
        };
        (enter, edge)
    }

    fn edge(&self) -> u64 {
        self.prefix.as_ref().map_or(0, |p| p.end())
    }

    pub fn filled(&self) -> u64 {
        self.open.start() + u64::from(self.open.filled)
    }

    pub fn count(&self) -> u64 {
        self.count
    }

    pub fn blocks(&self) -> &[Arc<Block>] {
        &self.sealed
    }

    pub fn last(&self) -> Option<Point> {
        self.open.points.last().copied().or(self.open.enter)
    }

    pub fn memory(&self) -> usize {
        let prefix = self.prefix.as_ref().map_or(0, |p| p.memory());
        prefix + self.memory_after()
    }

    fn memory_after(&self) -> usize {
        let open = self.open.points.capacity() * size_of::<Point>() + self.open.chain.capacity() * size_of::<u64>() + self.open.done.iter().map(|d| d.capacity() * size_of::<Summary>()).sum::<usize>();
        let top = self.top.iter().map(|t| t.capacity() * size_of::<Summary>()).sum::<usize>();
        size_of::<History>() + self.sealed.iter().map(|b| b.memory()).sum::<usize>() + open + top
    }

    pub fn push(&mut self, p: Point) -> Result<(), PushError> {
        if self.last().is_some_and(|l| p.at <= l.at) {
            return Err(PushError::OutOfOrder);
        }
        if u64::from(p.at) < self.filled() {
            return Err(PushError::Past);
        }
        self.fill(u64::from(p.at));
        let before = self.open.chain.last().copied().unwrap_or_default();
        self.open.chain.push(Key::of((before, p)).0);
        self.open.points.push(p);
        self.count += 1;
        Ok(())
    }

    pub fn extends(&self, earlier: &History) -> bool {
        if !same_prefix(self.prefix.as_ref(), earlier.prefix.as_ref()) {
            return false;
        }
        if self.count < earlier.count || self.filled() < earlier.filled() || self.sealed.len() < earlier.sealed.len() {
            return false;
        }
        let same = |a: &Arc<Block>, b: &Arc<Block>| Arc::ptr_eq(a, b) || (a.id == b.id && a.index == b.index && a.enter == b.enter && a.bytes == b.bytes);
        if !self.sealed.iter().zip(&earlier.sealed).all(|(a, b)| same(a, b)) {
            return false;
        }
        let n = earlier.open.points.len();
        let next = match self.sealed.get(earlier.sealed.len()) {
            Some(b) => {
                let pts = b.points();
                if b.enter != earlier.open.enter || pts.get(..n) != Some(&earlier.open.points[..]) {
                    return false;
                }
                pts.get(n).copied()
            }
            None => {
                if self.open.enter != earlier.open.enter || self.open.points.len() < n || (n > 0 && self.open.chain[n - 1] != earlier.open.chain[n - 1]) {
                    return false;
                }
                if self.open.points[..n] != earlier.open.points[..] {
                    return false;
                }
                self.open.points.get(n).copied()
            }
        };
        next.is_none_or(|p| u64::from(p.at) >= earlier.filled())
    }

    pub fn fill(&mut self, to: u64) {
        let end = u64::from(u32::MAX).min(to);
        while self.filled() < end {
            let room = u64::from(BLOCK_HOURS - self.open.filled);
            let k = room.min(end - self.filled());
            self.open.extend(u32::try_from(k).unwrap_or(BLOCK_HOURS));
            if self.open.filled == BLOCK_HOURS {
                self.seal();
            }
        }
    }

    fn seal(&mut self) {
        let next = Open::new(self.open.index + 1, None);
        let open = std::mem::replace(&mut self.open, next);
        let block = open.seal();
        self.open.enter = block.last;
        self.adopt(Arc::new(block));
    }

    fn adopt(&mut self, block: Arc<Block>) {
        self.sealed.push(block);
        let mut level = 0;
        let mut n = self.sealed.len();
        while n.is_multiple_of(FAN) {
            let node = if level == 0 {
                self.sealed[n - FAN..].iter().fold(Summary::EMPTY, |s, b| s.then(b.total()))
            } else {
                self.top[level - 1][n - FAN..].iter().fold(Summary::EMPTY, |s, b| s.then(*b))
            };
            if self.top.len() <= level {
                self.top.push(Vec::new());
            }
            self.top[level].push(node);
            n = self.top[level].len();
            level += 1;
        }
    }

    pub fn from_blocks(blocks: Vec<Arc<Block>>, enter: Option<Point>, points: &[Point], filled: u64) -> Result<History, PushError> {
        let mut h = History::default();
        for (i, b) in blocks.into_iter().enumerate() {
            if b.index as usize != i || b.enter != h.open.enter {
                return Err(PushError::OutOfOrder);
            }
            h.count += u64::from(b.count);
            h.open = Open::new(b.index + 1, b.last);
            h.adopt(b);
        }
        if enter != h.open.enter {
            return Err(PushError::OutOfOrder);
        }
        for p in points {
            if u64::from(p.at) >> BLOCK_SHIFT != u64::from(h.open.index) {
                return Err(PushError::OutOfOrder);
            }
            h.push(*p)?;
        }
        if filled < h.filled() || filled > h.open.start() + u64::from(BLOCK_HOURS) {
            return Err(PushError::Future);
        }
        h.fill(filled);
        Ok(h)
    }

    pub fn open_points(&self) -> (Option<Point>, &[Point]) {
        (self.open.enter, &self.open.points)
    }

    pub fn points(&self) -> Vec<Point> {
        let mut out = Vec::with_capacity(usize::try_from(self.count).unwrap_or_default());
        for b in &self.sealed {
            out.extend(b.points());
        }
        out.extend_from_slice(&self.open.points);
        out
    }

    pub fn points_after(&self, skip: u64) -> Vec<Point> {
        let mut out = Vec::new();
        let mut seen = 0u64;
        for b in &self.sealed {
            let n = u64::from(b.count);
            if seen + n > skip {
                let from = usize::try_from(skip.saturating_sub(seen)).unwrap_or_default();
                out.extend(b.points().into_iter().skip(from));
            }
            seen += n;
        }
        let from = usize::try_from(skip.saturating_sub(seen)).unwrap_or(usize::MAX);
        out.extend(self.open.points.iter().skip(from).copied());
        out
    }

    pub fn starts(&self, other: &History) -> bool {
        if !same_prefix(self.prefix.as_ref(), other.prefix.as_ref()) {
            return false;
        }
        if other.count < self.count || other.filled() < self.filled() || other.sealed.len() < self.sealed.len() {
            return false;
        }
        if !self.sealed.iter().zip(&other.sealed).all(|(a, b)| a.id == b.id) {
            return false;
        }
        let k = self.sealed.len();
        let (enter, theirs) = match other.sealed.get(k) {
            Some(b) => (b.enter, b.points()),
            None => (other.open.enter, other.open.points.clone()),
        };
        enter == self.open.enter && theirs.starts_with(&self.open.points)
    }

    fn block_points(&self, index: usize) -> (Option<Point>, BlockPoints<'_>) {
        match self.sealed.get(index) {
            Some(b) => (b.enter, BlockPoints::Owned(b.points())),
            None if index == self.sealed.len() => (self.open.enter, BlockPoints::Open(&self.open.points)),
            None => (None, BlockPoints::Owned(Vec::new())),
        }
    }

    pub fn at(&self, hour: u64) -> Option<Point> {
        if hour >= self.filled() || hour < self.edge() {
            return None;
        }
        let index = usize::try_from(hour >> BLOCK_SHIFT).ok()?;
        if let Some(b) = self.sealed.get(index)
            && b.count == 0
        {
            return b.enter;
        }
        let (enter, pts) = self.block_points(index);
        let pts = pts.slice();
        let i = pts.partition_point(|p| u64::from(p.at) <= hour);
        if i == 0 { enter } else { Some(pts[i - 1]) }
    }

    pub fn after(&self, hour: u64) -> Option<Point> {
        let first = usize::try_from(hour >> BLOCK_SHIFT).unwrap_or(usize::MAX);
        for index in first..=self.sealed.len() {
            if self.sealed.get(index).is_some_and(|b| b.count == 0) {
                continue;
            }
            let (_, pts) = self.block_points(index);
            if let Some(p) = pts.slice().iter().find(|p| u64::from(p.at) > hour) {
                return Some(*p);
            }
        }
        None
    }

    pub fn before(&self, hour: u64) -> Option<Point> {
        let first = usize::try_from(hour >> BLOCK_SHIFT).unwrap_or(usize::MAX).min(self.sealed.len());
        for index in (0..=first).rev() {
            if self.sealed.get(index).is_some_and(|b| b.count == 0) {
                continue;
            }
            let (_, pts) = self.block_points(index);
            if let Some(p) = pts.slice().iter().rev().find(|p| u64::from(p.at) < hour) {
                return Some(*p);
            }
        }
        None
    }

    pub fn runs(&self, lo: u64, hi: u64, mut f: impl FnMut(u64, u64, Option<&Reading>)) {
        let lo = lo.max(self.edge());
        let hi = hi.min(self.filled());
        if lo >= hi {
            return;
        }
        let mut index = usize::try_from(lo >> BLOCK_SHIFT).unwrap_or(usize::MAX);
        let mut at = lo;
        let mut run: Option<(u64, Option<Reading>)> = None;
        let mut hold = |from: u64, state: Option<Reading>, point: bool| match &run {
            Some((_, held)) if !point && *held == state => {}
            Some((start, held)) => {
                f(*start, from, held.as_ref());
                run = Some((from, state));
            }
            None => run = Some((from, state)),
        };
        while at < hi && index <= self.sealed.len() {
            let end = (((index as u64) + 1) << BLOCK_SHIFT).min(hi);
            if let Some(b) = self.sealed.get(index)
                && b.count == 0
            {
                hold(at, b.enter.map(|p| p.reading), false);
            } else {
                let (enter, pts) = self.block_points(index);
                let pts = pts.slice();
                let i = pts.partition_point(|p| u64::from(p.at) <= at);
                match i.checked_sub(1).map(|j| pts[j]) {
                    Some(p) => hold(at, Some(p.reading), u64::from(p.at) == at),
                    None => hold(at, enter.map(|p| p.reading), false),
                }
                for p in pts[i..].iter().take_while(|p| u64::from(p.at) < end) {
                    hold(u64::from(p.at), Some(p.reading), true);
                }
            }
            at = end;
            index += 1;
        }
        if let Some((start, held)) = run {
            f(start, at, held.as_ref());
        }
    }

    pub fn bucket(&self, shift: u32, b: u64) -> Summary {
        let Some(p) = &self.prefix else { return self.fine_bucket(shift, b) };
        let shift = shift.min(MAX_SHIFT);
        let Some(lo) = u64::try_from(u128::from(b) << shift).ok() else { return Summary::EMPTY };
        if lo >= p.end() {
            return self.fine_bucket(shift, b);
        }
        let hi = lo.saturating_add(1u64 << shift);
        let head = p.span(lo, hi.min(p.end()));
        if hi <= p.end() { head } else { head.then(self.fine_range(p.end(), hi, 0)) }
    }

    fn fine_bucket(&self, shift: u32, b: u64) -> Summary {
        let shift = shift.min(MAX_SHIFT);
        let Some(lo) = u64::try_from(u128::from(b) << shift).ok() else { return Summary::EMPTY };
        if lo >= self.filled() {
            return Summary::EMPTY;
        }
        if shift < BASE_SHIFT {
            let mut s = Summary::EMPTY;
            self.runs(lo, lo + (1u64 << shift), |_, _, r| s = s.then(Summary::held(r)));
            return s;
        }
        let split = |me: &History| me.bucket(shift - 1, b << 1).then(me.bucket(shift - 1, (b << 1) + 1));
        if shift <= BLOCK_SHIFT {
            let rel = shift - BASE_SHIFT;
            if !rel.is_multiple_of(FAN_SHIFT) {
                return split(self);
            }
            let level = (rel / FAN_SHIFT) as usize;
            let per = BLOCK_SHIFT - shift;
            let Ok(block) = usize::try_from(b >> per) else { return Summary::EMPTY };
            let local = usize::try_from(b & ((1u64 << per) - 1)).unwrap_or_default();
            return match self.sealed.get(block) {
                Some(bl) => bl.summary(level, local),
                None if block == self.sealed.len() => self.open.summary(level, local),
                None => Summary::EMPTY,
            };
        }
        let rel = shift - BLOCK_SHIFT;
        if !rel.is_multiple_of(FAN_SHIFT) {
            return split(self);
        }
        let level = (rel / FAN_SHIFT) as usize;
        if let Some(node) = self.top.get(level - 1).and_then(|t| t.get(usize::try_from(b).ok()?).copied()) {
            return node;
        }
        let mut s = Summary::EMPTY;
        for i in 0..FAN as u64 {
            s = s.then(self.bucket(shift - FAN_SHIFT, (b << FAN_SHIFT) + i));
        }
        s
    }

    pub fn buckets(&self, shift: u32, first: u64, count: usize, out: &mut Vec<Summary>) {
        out.clear();
        if shift >= BASE_SHIFT || self.prefix.as_ref().is_some_and(|p| u128::from(first) << shift.min(MAX_SHIFT) < u128::from(p.end())) {
            out.extend((0..count as u64).map(|i| self.bucket(shift, first + i)));
            return;
        }
        out.resize(count, Summary::EMPTY);
        let Some(lo) = u64::try_from(u128::from(first) << shift).ok().filter(|lo| *lo < self.filled()) else { return };
        let hi = u64::try_from(u128::from(lo) + ((count as u128) << shift)).unwrap_or(u64::MAX);
        self.runs(lo, hi, |a, z, r| {
            let s = Summary::held(r);
            let (i0, i1) = ((a - lo) >> shift, (z - 1 - lo) >> shift);
            for i in i0..=i1 {
                if let Some(slot) = out.get_mut(usize::try_from(i).unwrap_or(usize::MAX)) {
                    *slot = slot.then(s);
                }
            }
        });
    }

    fn held_over(&self, lo: u64, hi: u64) -> Summary {
        let mut s = Summary::EMPTY;
        self.runs(lo, hi, |_, _, r| s = s.then(Summary::held(r)));
        s
    }

    pub fn range(&self, lo: u64, hi: u64, shift: u32) -> Summary {
        let Some(p) = &self.prefix else { return self.fine_range(lo, hi, shift) };
        let hi = hi.min(self.filled());
        if lo >= hi {
            return Summary::EMPTY;
        }
        let head = if lo < p.end() { p.span(lo, hi.min(p.end())) } else { Summary::EMPTY };
        let tail = if hi > p.end() { self.fine_range(lo.max(p.end()), hi, shift) } else { Summary::EMPTY };
        head.then(tail)
    }

    fn fine_range(&self, lo: u64, hi: u64, shift: u32) -> Summary {
        let shift = shift.min(MAX_SHIFT);
        let hi = hi.min(self.filled());
        if lo >= hi {
            return Summary::EMPTY;
        }
        let unit = 1u64 << shift;
        let (start, end) = (lo.div_ceil(unit), hi / unit);
        if start >= end {
            return self.held_over(lo, hi);
        }
        let head = if lo < start << shift { self.held_over(lo, start << shift) } else { Summary::EMPTY };
        let tail = if end << shift < hi { self.held_over(end << shift, hi) } else { Summary::EMPTY };
        let (mut b, last) = (start, end - 1);
        let mut s = head;
        while b <= last {
            let mut j = 0u32;
            while shift + j < MAX_SHIFT && b.is_multiple_of(1u64 << (j + 1)) && b + (1u64 << (j + 1)) - 1 <= last {
                j += 1;
            }
            s = s.then(self.bucket(shift + j, b >> j));
            b += 1u64 << j;
        }
        s.then(tail)
    }
}

enum BlockPoints<'a> {
    Owned(Vec<Point>),
    Open(&'a [Point]),
}

impl BlockPoints<'_> {
    fn slice(&self) -> &[Point] {
        match self {
            BlockPoints::Owned(v) => v,
            BlockPoints::Open(s) => s,
        }
    }
}
