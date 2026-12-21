use std::marker::PhantomData;
use std::ops::Range;
use std::sync::Arc;

use crate::cache::KeyMap;
use crate::plane::{ABSENT, Changes, MISSING, Plane, Span, UNRECORDED, VALUE, Words};
use crate::{At, Born, Cell, Hour, Key, Kind, RunId, Sampled, Standing};

pub const STATE_VALUE: u8 = VALUE;
pub const STATE_MISSING: u8 = MISSING;
pub const STATE_UNRECORDED: u8 = UNRECORDED;
pub const STATE_ABSENT: u8 = ABSENT;

#[derive(Clone, Copy, Debug)]
pub struct RawBytes<'a> {
    states: &'a [u8],
    spans: &'a [Span],
    heap: &'a [u8],
}

impl<'a> RawBytes<'a> {
    #[inline]
    pub fn state(&self, ordinal: usize) -> u8 {
        self.states.get(ordinal).copied().unwrap_or(ABSENT)
    }

    #[inline]
    pub fn bytes(&self, ordinal: usize) -> &'a [u8] {
        let Some(span) = self.spans.get(ordinal) else { return &[] };
        let at = usize::try_from(span.at).unwrap_or(usize::MAX);
        self.heap.get(at..at.saturating_add(span.len as usize)).unwrap_or(&[])
    }
}

#[derive(Clone, Copy, Debug)]
pub enum RawPlane<'a> {
    U8 { states: &'a [u8], values: &'a [u8], is_bool: bool },
    U16 { states: &'a [u8], values: &'a [u16] },
    U32 { states: &'a [u8], values: &'a [u32] },
    U64 { states: &'a [u8], values: &'a [u64] },
    Opt32 { states: &'a [u8], values: &'a [u64] },
    Bytes(RawBytes<'a>),
}

#[derive(Clone, Debug)]
pub(crate) enum Filter {
    All,
    Chunks(Range<u32>),
    Owned { plane: Arc<Plane>, country: u64 },
    Listed(Arc<[u32]>),
}

impl Filter {
    pub(crate) fn ordinals(&self, len: u32) -> Box<dyn Iterator<Item = u32> + '_> {
        match self {
            Filter::Chunks(chunks) => Box::new(chunks.start.saturating_mul(crate::CHUNK).min(len)..chunks.end.saturating_mul(crate::CHUNK).min(len)),
            Filter::Listed(listed) => Box::new(listed.iter().copied().filter(move |&ordinal| ordinal < len)),
            Filter::All => Box::new(0..len),
            Filter::Owned { plane, country } => Box::new((0..len).filter(move |&at| plane.state(at as usize) == VALUE && plane.word(at as usize) == *country)),
        }
    }
}

fn touched_since<'p>(plane: &'p Plane, filter: &Filter, hour: Hour) -> Option<&'p [u32]> {
    match filter {
        Filter::All => plane.touched_since(hour),
        Filter::Chunks(_) | Filter::Owned { .. } | Filter::Listed(_) => None,
    }
}

#[derive(Clone, Debug)]
pub struct ColumnRef<'r> {
    plane: Option<Arc<Plane>>,
    keys: Arc<KeyMap>,
    run: RunId,
    filter: Filter,
    read: Option<Arc<Plane>>,
    _reader: PhantomData<&'r ()>,
}

impl<'r> ColumnRef<'r> {
    pub(crate) fn new(plane: Arc<Plane>, keys: Arc<KeyMap>, run: RunId, filter: Filter, read: Option<Arc<Plane>>) -> Self {
        Self { plane: Some(plane), keys, run, filter, read, _reader: PhantomData }
    }

    pub(crate) fn unrecorded(keys: Arc<KeyMap>, run: RunId) -> Self {
        Self { plane: None, keys, run, filter: Filter::All, read: None, _reader: PhantomData }
    }

    pub fn run(&self) -> RunId {
        self.run
    }

    pub fn kind(&self) -> Option<Kind> {
        self.plane.as_ref().map(|plane| plane.kind)
    }

    pub fn ordinals(&self) -> usize {
        self.plane.as_ref().map_or(0, |plane| plane.len())
    }

    pub fn raw_states(&self) -> Option<&[u8]> {
        if !matches!(self.filter, Filter::All) {
            return None;
        }
        self.plane.as_deref().map(|plane| plane.states.as_slice())
    }

    pub fn fill_live_keys(&self, live_words: &[u64], out: &mut [Key]) {
        self.keys.fill_live_keys(live_words, out);
    }

    pub fn ordinal(&self, key: Key) -> Option<u32> {
        self.keys.ordinal(key)
    }

    pub fn key(&self, ordinal: u32) -> Option<Key> {
        self.keys.key(ordinal as usize)
    }

    pub fn key_map(&self) -> KeyMapRef {
        KeyMapRef(Arc::clone(&self.keys))
    }

    pub fn read(&self, ordinal: u32) -> bool {
        self.read.as_deref().is_none_or(|read| read.state(ordinal as usize) == VALUE && read.word(ordinal as usize) != 0)
    }

    #[inline]
    pub fn has_read_mask(&self) -> bool {
        self.read.is_some()
    }

    pub fn raw_plane(&self) -> Option<RawPlane<'_>> {
        if self.read.is_some() || !matches!(self.filter, Filter::All) {
            return None;
        }
        let plane = self.plane.as_deref()?;
        let states = &plane.states;
        match (&plane.words, plane.kind) {
            (Words::One(values), Kind::Bool) => Some(RawPlane::U8 { states, values, is_bool: true }),
            (Words::One(values), Kind::U8 | Kind::I8) => Some(RawPlane::U8 { states, values, is_bool: false }),
            (Words::Two(values), Kind::U16 | Kind::I16) => Some(RawPlane::U16 { states, values }),
            (Words::Four(values), Kind::U32 | Kind::I32) => Some(RawPlane::U32 { states, values }),
            (Words::Eight(values), Kind::U64 | Kind::I64 | Kind::OptionalU64 | Kind::OptionalI64) => Some(RawPlane::U64 { states, values }),
            (Words::Eight(values), Kind::OptionalU32 | Kind::OptionalI32) => Some(RawPlane::Opt32 { states, values }),
            (Words::Var(spans), Kind::Bytes | Kind::U32List | Kind::U64List | Kind::Opaque) => Some(RawPlane::Bytes(RawBytes { states, spans, heap: &plane.heap })),
            _ => None,
        }
    }

    pub fn get(&self, key: Key) -> Cell<'_> {
        match self.keys.ordinal(key) {
            Some(ordinal) => self.at(ordinal),
            None if self.plane.is_none() => Cell::Unrecorded,
            None => Cell::Absent,
        }
    }

    #[inline]
    pub fn at(&self, ordinal: u32) -> Cell<'_> {
        let Some(plane) = self.plane.as_deref() else { return Cell::Unrecorded };
        let at = ordinal as usize;
        if let Some(read) = self.read.as_deref()
            && plane.state(at) != ABSENT
            && (read.state(at) != VALUE || read.word(at) == 0)
        {
            return Cell::Unrecorded;
        }
        plane.cell(at)
    }

    #[inline]
    pub fn number_at(&self, ordinal: u32, optional: bool) -> Option<i64> {
        let plane = self.plane.as_deref()?;
        let at = ordinal as usize;
        let state = plane.state(at);
        if let Some(read) = self.read.as_deref()
            && state != ABSENT
            && (read.state(at) != VALUE || read.word(at) == 0)
        {
            return None;
        }
        match state {
            VALUE => {
                let word = plane.word(at);
                match plane.kind {
                    Kind::Bool => Some(i64::from(word != 0)),
                    Kind::I8 => Some(i64::from(word as i8)),
                    Kind::I16 => Some(i64::from(word as i16)),
                    Kind::I32 | Kind::OptionalI32 => Some(i64::from(word as i32)),
                    Kind::I64 | Kind::OptionalI64 | Kind::U8 | Kind::U16 | Kind::U32 | Kind::U64 | Kind::OptionalU32 | Kind::OptionalU64 => Some(word as i64),
                    Kind::Bytes | Kind::U32List | Kind::U64List | Kind::Opaque => None,
                }
            }
            ABSENT => (!optional).then_some(0),
            _ => None,
        }
    }

    pub fn touched_since(&self, hour: Hour) -> Option<&[u32]> {
        if self.read.is_some() {
            return None;
        }
        touched_since(self.plane.as_deref()?, &self.filter, hour)
    }

    pub fn events_since(&self, hour: Hour) -> Option<ColumnEvents<'_>> {
        if self.read.is_some() || !matches!(self.filter, Filter::All) {
            return None;
        }
        let plane = self.plane.as_deref()?;
        let (changes, next) = plane.events_since(hour)?;
        Some(ColumnEvents { kind: plane.kind, changes, next })
    }

    pub fn any_unrecorded(&self, alive: &AliveRef<'_>) -> bool {
        let Some(alive_plane) = alive.plane.as_deref() else { return false };
        let Some(plane) = self.plane.as_deref() else {
            return alive_plane.states.contains(&VALUE);
        };
        if self.read.is_some() || !matches!(self.filter, Filter::All) || !matches!(alive.filter, Filter::All) {
            let end = alive_plane.len() as u32;
            return alive.filter.ordinals(end).any(|ordinal| alive.born(ordinal).is_some() && matches!(self.at(ordinal), Cell::Unrecorded | Cell::Absent));
        }
        let both = alive_plane.len().min(plane.len());
        if alive_plane.states[..both].iter().zip(&plane.states[..both]).any(|(&live, &state)| live == VALUE && (state == UNRECORDED || state == ABSENT)) {
            return true;
        }
        alive_plane.states[both..].contains(&VALUE)
    }

    pub fn find_text_icase_keys(&self, alive: &AliveRef<'_>, targets: &[&[u8]]) -> Vec<Key> {
        if targets.is_empty() {
            return Vec::new();
        }
        let Some(plane) = self.plane.as_deref() else { return Vec::new() };
        let Some(alive_plane) = alive.plane.as_deref() else { return Vec::new() };
        if plane.kind != Kind::Bytes {
            return Vec::new();
        }
        let crate::plane::Words::Var(spans) = &plane.words else { return Vec::new() };
        let empty_ok = targets.iter().any(|t| t.is_empty());
        let mut min_len = usize::MAX;
        for t in targets {
            min_len = min_len.min(t.len());
        }
        let n = alive_plane.len().min(spans.len()).min(plane.states.len());
        let heap = &plane.heap;
        let states = &plane.states[..n];
        let spans = &spans[..n];
        let mut out = Vec::new();
        for ord in 0..n {
            let state = states[ord];
            let matched = if state == VALUE {
                let span = spans[ord];
                let len = span.len as usize;
                if len < min_len {
                    false
                } else {
                    let at = span.at as usize;
                    let end = at.saturating_add(len);
                    if end <= heap.len() {
                        let bytes = &heap[at..end];
                        targets.iter().any(|t| {
                            let tl = t.len();
                            (len == tl && bytes.eq_ignore_ascii_case(t))
                                || (len > tl && bytes[tl] == 0 && bytes[..tl].eq_ignore_ascii_case(t))
                        })
                    } else {
                        false
                    }
                }
            } else {
                empty_ok && state == ABSENT
            };
            if matched
                && alive_plane.state(ord) == VALUE
                && self.read(ord as u32)
                && let Some(key) = alive.key(ord as u32)
            {
                out.push(key);
            }
        }
        if empty_ok && alive_plane.len() > n {
            for ord in n..alive_plane.len() {
                if alive_plane.state(ord) == VALUE
                    && self.read(ord as u32)
                    && let Some(key) = alive.key(ord as u32)
                {
                    out.push(key);
                }
            }
        }
        out
    }

    pub fn detach(self) -> ColumnRef<'static> {
        ColumnRef { plane: self.plane, keys: self.keys, run: self.run, filter: self.filter, read: self.read, _reader: PhantomData }
    }

    pub fn iter(&self) -> Iter<'_, 'r> {
        let end = self.ordinals() as u32;
        let (next, end) = match &self.filter {
            Filter::Chunks(chunks) => (chunks.start.saturating_mul(crate::CHUNK).min(end), chunks.end.saturating_mul(crate::CHUNK).min(end)),
            Filter::Listed(listed) => (0, listed.len() as u32),
            Filter::All | Filter::Owned { .. } => (0, end),
        };
        Iter { column: self, next, end }
    }

    fn wanted(&self, ordinal: u32) -> bool {
        match &self.filter {
            Filter::Owned { plane, country } => plane.state(ordinal as usize) == VALUE && plane.word(ordinal as usize) == *country,
            Filter::All | Filter::Chunks(_) | Filter::Listed(_) => true,
        }
    }
}

pub struct Iter<'c, 'r> {
    column: &'c ColumnRef<'r>,
    next: u32,
    end: u32,
}

impl<'c> Iterator for Iter<'c, '_> {
    type Item = (Key, Cell<'c>);

    fn next(&mut self) -> Option<Self::Item> {
        let plane = self.column.plane.as_deref()?;
        while self.next < self.end {
            let at = self.next;
            self.next += 1;
            let ordinal = match &self.column.filter {
                Filter::Listed(listed) => listed[at as usize],
                _ => at,
            };
            if plane.state(ordinal as usize) == ABSENT || !self.column.wanted(ordinal) {
                continue;
            }
            let Some(key) = self.column.keys.key(ordinal as usize) else { continue };
            return Some((key, self.column.at(ordinal)));
        }
        None
    }
}

#[derive(Clone, Debug)]
pub struct ColumnAt<'r> {
    pub at: At,
    pub standing: Standing,
    pub sampled: Option<Sampled>,
    pub frontier: Option<Hour>,
    pub values: ColumnRef<'r>,
}

#[derive(Clone, Debug)]
pub struct KeyMapRef(Arc<KeyMap>);

impl KeyMapRef {
    #[inline]
    pub fn key(&self, ordinal: u32) -> Option<Key> {
        self.0.key(ordinal as usize)
    }

    #[inline]
    pub fn ordinal(&self, key: Key) -> Option<u32> {
        self.0.ordinal(key)
    }

    #[inline]
    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    #[inline]
    pub fn same_keys_prefix(&self, other: &Self) -> usize {
        self.0.same_keys_prefix(&other.0)
    }

    #[inline]
    pub fn matches_keys_8(&self, at: usize, expected: &[Key]) -> bool {
        self.0.matches_keys_8(at, expected)
    }
}

#[derive(Clone, Debug)]
pub struct AliveRef<'r> {
    plane: Option<Arc<Plane>>,
    keys: Arc<KeyMap>,
    opened: Hour,
    filter: Filter,
    _reader: PhantomData<&'r ()>,
}

impl<'r> AliveRef<'r> {
    pub(crate) fn new(plane: Option<Arc<Plane>>, keys: Arc<KeyMap>, opened: Hour, filter: Filter) -> Self {
        Self { plane, keys, opened, filter, _reader: PhantomData }
    }

    pub fn recorded(&self) -> bool {
        self.plane.is_some()
    }

    pub fn ordinals(&self) -> usize {
        self.plane.as_ref().map_or(0, |plane| plane.len())
    }

    pub fn raw_states(&self) -> Option<&[u8]> {
        if !matches!(self.filter, Filter::All) {
            return None;
        }
        self.plane.as_deref().map(|plane| plane.states.as_slice())
    }

    pub fn raw_born_u32(&self) -> Option<&[u32]> {
        if !matches!(self.filter, Filter::All) {
            return None;
        }
        match &self.plane.as_deref()?.words {
            Words::Four(vals) => Some(vals.as_slice()),
            _ => None,
        }
    }

    pub fn raw_born_u64(&self) -> Option<&[u64]> {
        if !matches!(self.filter, Filter::All) {
            return None;
        }
        match &self.plane.as_deref()?.words {
            Words::Eight(vals) => Some(vals.as_slice()),
            _ => None,
        }
    }

    #[inline]
    pub fn opened(&self) -> Hour {
        self.opened
    }

    pub fn fill_live_keys(&self, live_words: &[u64], out: &mut [Key]) {
        self.keys.fill_live_keys(live_words, out);
    }

    pub fn key(&self, ordinal: u32) -> Option<Key> {
        self.keys.key(ordinal as usize)
    }

    pub fn key_map(&self) -> KeyMapRef {
        KeyMapRef(Arc::clone(&self.keys))
    }

    pub fn ordinal(&self, key: Key) -> Option<u32> {
        self.keys.ordinal(key)
    }

    pub fn get(&self, key: Key) -> Option<Born> {
        self.born(self.keys.ordinal(key)?)
    }

    pub fn born(&self, ordinal: u32) -> Option<Born> {
        let plane = self.plane.as_deref()?;
        let at = ordinal as usize;
        if plane.state(at) != VALUE {
            return None;
        }
        let hour = plane.word(at) as u32 as i32;
        Some(if hour <= self.opened { Born::BeforeStretch } else { Born::At(hour) })
    }

    pub fn touched_since(&self, hour: Hour) -> Option<&[u32]> {
        touched_since(self.plane.as_deref()?, &self.filter, hour)
    }

    pub fn events_since(&self, hour: Hour) -> Option<AliveEvents<'_>> {
        if !matches!(self.filter, Filter::All) {
            return None;
        }
        let plane = self.plane.as_deref()?;
        let (changes, next) = plane.events_since(hour)?;
        Some(AliveEvents { changes, opened: self.opened, next })
    }

    pub fn detach(self) -> AliveRef<'static> {
        AliveRef { plane: self.plane, keys: self.keys, opened: self.opened, filter: self.filter, _reader: PhantomData }
    }

    pub fn iter(&self) -> impl Iterator<Item = (Key, Born)> + '_ {
        let end = self.plane.as_ref().map_or(0, |plane| plane.len()) as u32;
        self.filter.ordinals(end).filter_map(move |ordinal| Some((self.keys.key(ordinal as usize)?, self.born(ordinal)?)))
    }

    pub fn count(&self) -> usize {
        self.iter().count()
    }
}

#[derive(Clone, Debug)]
pub struct AliveAt<'r> {
    pub at: At,
    pub standing: Standing,
    pub frontier: Option<Hour>,
    pub keys: AliveRef<'r>,
}

#[derive(Clone, Debug)]
pub struct ColumnEvents<'a> {
    kind: Kind,
    changes: &'a Changes,
    next: usize,
}

impl ColumnEvents<'_> {
    pub fn is_empty(&self) -> bool {
        self.next >= self.changes.len()
    }
}

impl<'a> Iterator for ColumnEvents<'a> {
    type Item = (Hour, u32, Cell<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        let at = self.next;
        if at >= self.changes.len() {
            return None;
        }
        self.next += 1;
        Some((self.changes.hours[at], self.changes.ordinals[at], self.changes.cell(self.kind, at)))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.changes.len().saturating_sub(self.next);
        (left, Some(left))
    }
}

impl ExactSizeIterator for ColumnEvents<'_> {}

#[derive(Clone, Debug)]
pub struct AliveEvents<'a> {
    changes: &'a Changes,
    opened: Hour,
    next: usize,
}

impl AliveEvents<'_> {
    pub fn is_empty(&self) -> bool {
        self.next >= self.changes.len()
    }
}

impl Iterator for AliveEvents<'_> {
    type Item = (Hour, u32, Option<Born>);

    fn next(&mut self) -> Option<Self::Item> {
        let at = self.next;
        if at >= self.changes.len() {
            return None;
        }
        self.next += 1;
        let born = (self.changes.states[at] == VALUE).then(|| {
            let hour = self.changes.words.get(at) as u32 as i32;
            if hour <= self.opened { Born::BeforeStretch } else { Born::At(hour) }
        });
        Some((self.changes.hours[at], self.changes.ordinals[at], born))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.changes.len().saturating_sub(self.next);
        (left, Some(left))
    }
}

impl ExactSizeIterator for AliveEvents<'_> {}
