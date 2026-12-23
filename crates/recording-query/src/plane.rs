use std::borrow::Cow;
use std::ops::Range;

use crate::{Cell, Hour, Kind, Scalar, StringId};

pub const VALUE: u8 = 0;
pub const MISSING: u8 = 1;
pub const UNRECORDED: u8 = 2;
pub const ABSENT: u8 = 3;

const COMPACT_FLOOR: usize = 1 << 16;
const TOUCHED_KEEP: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    One,
    Two,
    Four,
    Eight,
    Var,
}

pub const fn width(kind: Kind) -> Width {
    match kind {
        Kind::U8 | Kind::I8 | Kind::Bool => Width::One,
        Kind::U16 | Kind::I16 => Width::Two,
        Kind::U32 | Kind::I32 => Width::Four,
        Kind::U64 | Kind::I64 | Kind::OptionalI32 | Kind::OptionalU32 | Kind::OptionalI64 | Kind::OptionalU64 => Width::Eight,
        Kind::Bytes | Kind::U32List | Kind::U64List | Kind::Opaque => Width::Var,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub at: u64,
    pub len: u32,
}

impl Span {
    fn range(self) -> Range<usize> {
        let at = usize::try_from(self.at).unwrap_or(usize::MAX);
        at..at.saturating_add(self.len as usize)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Words {
    One(Vec<u8>),
    Two(Vec<u16>),
    Four(Vec<u32>),
    Eight(Vec<u64>),
    Var(Vec<Span>),
}

impl Words {
    pub fn new(width: Width) -> Self {
        match width {
            Width::One => Words::One(Vec::new()),
            Width::Two => Words::Two(Vec::new()),
            Width::Four => Words::Four(Vec::new()),
            Width::Eight => Words::Eight(Vec::new()),
            Width::Var => Words::Var(Vec::new()),
        }
    }

    pub fn len(&self) -> usize {
        match self {
            Words::One(words) => words.len(),
            Words::Two(words) => words.len(),
            Words::Four(words) => words.len(),
            Words::Eight(words) => words.len(),
            Words::Var(spans) => spans.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn reserve(&mut self, more: usize) {
        match self {
            Words::One(words) => words.reserve(more),
            Words::Two(words) => words.reserve(more),
            Words::Four(words) => words.reserve(more),
            Words::Eight(words) => words.reserve(more),
            Words::Var(spans) => spans.reserve(more),
        }
    }

    pub fn resize(&mut self, len: usize) {
        match self {
            Words::One(words) => words.resize(len, 0),
            Words::Two(words) => words.resize(len, 0),
            Words::Four(words) => words.resize(len, 0),
            Words::Eight(words) => words.resize(len, 0),
            Words::Var(spans) => spans.resize(len, Span::default()),
        }
    }

    #[inline]
    pub fn get(&self, at: usize) -> u64 {
        match self {
            Words::One(words) => u64::from(words[at]),
            Words::Two(words) => u64::from(words[at]),
            Words::Four(words) => u64::from(words[at]),
            Words::Eight(words) => words[at],
            Words::Var(_) => 0,
        }
    }

    #[inline]
    pub fn set(&mut self, at: usize, word: u64) {
        match self {
            Words::One(words) => words[at] = word as u8,
            Words::Two(words) => words[at] = word as u16,
            Words::Four(words) => words[at] = word as u32,
            Words::Eight(words) => words[at] = word,
            Words::Var(_) => {}
        }
    }

    pub fn assign(&mut self, from: &Words) {
        match (self, from) {
            (Words::One(to), Words::One(from)) => to.clone_from(from),
            (Words::Two(to), Words::Two(from)) => to.clone_from(from),
            (Words::Four(to), Words::Four(from)) => to.clone_from(from),
            (Words::Eight(to), Words::Eight(from)) => to.clone_from(from),
            (Words::Var(to), Words::Var(from)) => to.clone_from(from),
            (to, from) => *to = from.clone(),
        }
    }

    pub fn push(&mut self, word: u64) {
        match self {
            Words::One(words) => words.push(word as u8),
            Words::Two(words) => words.push(word as u16),
            Words::Four(words) => words.push(word as u32),
            Words::Eight(words) => words.push(word),
            Words::Var(spans) => spans.push(Span::default()),
        }
    }

    pub fn extend(&mut self, values: &[i64], word: impl Fn(i64) -> u64) {
        match self {
            Words::One(words) => words.extend(values.iter().map(|&value| word(value) as u8)),
            Words::Two(words) => words.extend(values.iter().map(|&value| word(value) as u16)),
            Words::Four(words) => words.extend(values.iter().map(|&value| word(value) as u32)),
            Words::Eight(words) => words.extend(values.iter().map(|&value| word(value))),
            Words::Var(spans) => spans.resize(spans.len() + values.len(), Span::default()),
        }
    }

    pub fn span(&self, at: usize) -> Span {
        match self {
            Words::Var(spans) => spans[at],
            _ => Span::default(),
        }
    }

    pub fn push_span(&mut self, span: Span) {
        if let Words::Var(spans) = self {
            spans.push(span);
        }
    }

    pub fn bytes(&self) -> usize {
        match self {
            Words::One(words) => words.capacity(),
            Words::Two(words) => words.capacity() * 2,
            Words::Four(words) => words.capacity() * 4,
            Words::Eight(words) => words.capacity() * 8,
            Words::Var(spans) => spans.capacity() * std::mem::size_of::<Span>(),
        }
    }
}

#[derive(Clone, Debug, Default)]
struct Touched {
    since: Option<(Hour, Hour)>,
    ordinals: Vec<u32>,
    seen: Vec<u64>,
}

impl Touched {
    fn reset(&mut self, since: Option<(Hour, Hour)>) {
        for &ordinal in &self.ordinals {
            self.seen[ordinal as usize / 64] &= !(1 << (ordinal % 64));
        }
        self.ordinals.clear();
        if self.ordinals.capacity() > TOUCHED_KEEP {
            self.ordinals = Vec::new();
        }
        self.since = since;
    }

    fn note(&mut self, ordinals: &[u32]) {
        if self.since.is_none() {
            return;
        }
        for &ordinal in ordinals {
            let (word, bit) = (ordinal as usize / 64, 1u64 << (ordinal % 64));
            if word >= self.seen.len() {
                self.seen.resize(word + 1, 0);
            }
            if self.seen[word] & bit == 0 {
                self.seen[word] |= bit;
                self.ordinals.push(ordinal);
            }
        }
    }

    fn note_u16(&mut self, ordinals: &[u16]) {
        if self.since.is_none() {
            return;
        }
        for &ordinal in ordinals {
            let ord = u32::from(ordinal);
            let (word, bit) = (ord as usize / 64, 1u64 << (ord % 64));
            if word >= self.seen.len() {
                self.seen.resize(word + 1, 0);
            }
            if self.seen[word] & bit == 0 {
                self.seen[word] |= bit;
                self.ordinals.push(ord);
            }
        }
    }
}

#[derive(Clone, Debug)]
struct Events {
    since: Option<(Hour, Hour)>,
    changes: Changes,
}

#[derive(Debug)]
pub struct Plane {
    pub kind: Kind,
    pub words: Words,
    pub states: Vec<u8>,
    pub reasons: Vec<(u32, u32)>,
    default_reason: u32,
    pub heap: Vec<u8>,
    shared_heap_end: u64,
    garbage: usize,
    touched: Touched,
    events: Option<Box<Events>>,
}

impl PartialEq for Plane {
    fn eq(&self, other: &Self) -> bool {
        (self.kind, &self.words, &self.states, &self.reasons, self.default_reason, &self.heap, self.garbage)
            == (other.kind, &other.words, &other.states, &other.reasons, other.default_reason, &other.heap, other.garbage)
    }
}

impl Eq for Plane {}

impl Clone for Plane {
    fn clone(&self) -> Self {
        Self { kind: self.kind, words: self.words.clone(), states: self.states.clone(), reasons: self.reasons.clone(), default_reason: self.default_reason, heap: self.heap.clone(), shared_heap_end: self.shared_heap_end, garbage: self.garbage, touched: self.touched.clone(), events: self.events.clone() }
    }
}

impl Plane {
    pub fn new(kind: Kind) -> Self {
        Self { kind, words: Words::new(width(kind)), states: Vec::new(), reasons: Vec::new(), default_reason: 0, heap: Vec::new(), shared_heap_end: 0, garbage: 0, touched: Touched::default(), events: None }
    }

    pub(crate) fn track(&mut self, since: Option<(Hour, Hour)>) {
        self.touched.reset(since);
    }

    pub(crate) fn track_on(&mut self, from: Hour, to: Hour) {
        match self.touched.since {
            Some((first, last)) if last == from => self.touched.since = Some((first, to)),
            _ => self.touched.reset(Some((from, to))),
        }
    }

    pub(crate) fn touched_empty(&self) -> bool {
        self.touched.ordinals.is_empty()
    }

    pub(crate) fn touched_since(&self, hour: Hour) -> Option<&[u32]> {
        self.touched
            .since
            .filter(|&(from, to)| {
                let (lo, hi) = if from <= to { (from, to) } else { (to, from) };
                lo <= hour && hour <= hi
            })
            .map(|_| self.touched.ordinals.as_slice())
    }

    pub(crate) fn track_events(&mut self, since: Option<(Hour, Hour)>) {
        if let Some(since) = since {
            let held = self.events.get_or_insert_with(|| Box::new(Events { since: None, changes: Changes::new(self.kind) }));
            held.since = Some(since);
            held.changes.clear();
        } else if let Some(held) = self.events.as_mut() {
            held.since = None;
            held.changes.clear();
        }
    }

    pub(crate) fn track_events_on(&mut self, from: Hour, to: Hour) {
        let held = self.events.get_or_insert_with(|| Box::new(Events { since: None, changes: Changes::new(self.kind) }));
        match held.since {
            Some((first, last)) if last == from => held.since = Some((first, to)),
            _ => {
                held.since = Some((from, to));
                held.changes.clear();
            }
        }
    }

    pub fn recording_events(&self) -> bool {
        self.events.as_ref().is_some_and(|held| held.since.is_some())
    }

    pub fn record_word(&mut self, hour: Hour, ordinal: u32, word: u64) {
        if let Some(held) = self.events.as_mut().filter(|held| held.since.is_some()) {
            held.changes.push_value(hour, ordinal, word);
        }
    }

    pub fn record_bytes(&mut self, hour: Hour, ordinal: u32, bytes: &[u8]) {
        if let Some(held) = self.events.as_mut().filter(|held| held.since.is_some()) {
            held.changes.push_bytes(hour, ordinal, bytes);
        }
    }

    pub fn record_state(&mut self, hour: Hour, ordinal: u32, state: u8, reason: u32) {
        if let Some(held) = self.events.as_mut().filter(|held| held.since.is_some()) {
            held.changes.push_state(hour, ordinal, state, reason);
        }
    }

    pub fn record_numbers(&mut self, hour: Hour, ordinals: &[u32], states: &[u8], values: &[i64], word: impl Fn(i64) -> u64, missing: impl Fn(u8, i64) -> Option<u32>) {
        if let Some(held) = self.events.as_mut().filter(|held| held.since.is_some()) {
            held.changes.extend_numbers(hour, ordinals, states, values, word, missing);
        }
    }

    pub(crate) fn events_since(&self, hour: Hour) -> Option<(&Changes, usize)> {
        let held = self.events.as_ref()?;
        let (from, to) = held.since?;
        (from <= hour && hour <= to).then(|| (&held.changes, held.changes.through(hour)))
    }

    pub(crate) fn touched(&self) -> usize {
        self.touched.ordinals.len()
    }

    pub fn len(&self) -> usize {
        self.states.len()
    }

    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    pub fn reserve(&mut self, keys: usize) {
        self.words.reserve(keys);
        self.states.reserve(keys);
    }

    pub fn grow(&mut self, len: usize) {
        if len > self.states.len() {
            self.words.resize(len);
            self.states.resize(len, ABSENT);
        }
    }

    pub fn clear(&mut self) {
        self.track(None);
        self.track_events(None);
        self.words.resize(0);
        self.states.clear();
        self.reasons.clear();
        self.default_reason = 0;
        self.heap.clear();
        self.shared_heap_end = 0;
        self.garbage = 0;
    }

    fn put(&mut self, ordinal: usize, state: u8) {
        self.touched.note(&[ordinal as u32]);
        self.grow(ordinal + 1);
        if std::mem::replace(&mut self.states[ordinal], state) == MISSING && state != MISSING {
            clear_reason(&mut self.reasons, ordinal as u32);
        }
    }

    pub fn put_word(&mut self, ordinal: usize, word: u64) {
        self.put(ordinal, VALUE);
        self.words.set(ordinal, word);
    }

    pub fn put_bytes(&mut self, ordinal: usize, bytes: &[u8]) {
        self.put(ordinal, VALUE);
        self.set_bytes(ordinal, bytes);
    }

    pub fn put_state(&mut self, ordinal: usize, state: u8, reason: u32) {
        self.put(ordinal, state);
        if state == MISSING {
            set_reason(&mut self.reasons, ordinal as u32, reason);
        }
    }

    pub fn put_numbers(&mut self, ordinals: &[u32], states: &[u8], values: &[i64], word: impl Fn(i64) -> u64, missing: impl Fn(u8, i64) -> Option<u32>) {
        if let Some(top) = ordinals.iter().copied().max() {
            self.grow(top as usize + 1);
        }
        self.touched.note(ordinals);
        let Plane { words, states: to_states, reasons, .. } = self;
        match words {
            Words::One(to) => put_fixed(to, to_states, reasons, ordinals, states, values, |value| word(value) as u8, &missing),
            Words::Two(to) => put_fixed(to, to_states, reasons, ordinals, states, values, |value| word(value) as u16, &missing),
            Words::Four(to) => put_fixed(to, to_states, reasons, ordinals, states, values, |value| word(value) as u32, &missing),
            Words::Eight(to) => put_fixed(to, to_states, reasons, ordinals, states, values, &word, &missing),
            Words::Var(_) => {}
        }
    }

    pub fn put_number_deltas(&mut self, ordinals: &[u32], states: &[u8], deltas: &[i64], missing: impl Fn(u8, i64) -> Option<u32>) {
        if let Some(top) = ordinals.iter().copied().max() {
            self.grow(top as usize + 1);
        }
        self.touched.note(ordinals);
        let Plane { words, states: to_states, reasons, .. } = self;
        match words {
            Words::One(to) => put_deltas_fixed(to, to_states, reasons, ordinals, states, deltas, |prev, d| prev.wrapping_add(d as u8), |d| d as u8, &missing),
            Words::Two(to) => put_deltas_fixed(to, to_states, reasons, ordinals, states, deltas, |prev, d| prev.wrapping_add(d as u16), |d| d as u16, &missing),
            Words::Four(to) => put_deltas_fixed(to, to_states, reasons, ordinals, states, deltas, |prev, d| prev.wrapping_add(d as u32), |d| d as u32, &missing),
            Words::Eight(to) => put_deltas_fixed(to, to_states, reasons, ordinals, states, deltas, |prev, d| prev.wrapping_add(d as u64), |d| d as u64, &missing),
            Words::Var(_) => {}
        }
    }

    pub fn assign(&mut self, from: &Plane) {
        self.track(None);
        if self.kind != from.kind {
            self.events = None;
        } else {
            self.track_events(None);
        }
        self.kind = from.kind;
        self.words.assign(&from.words);
        self.states.clone_from(&from.states);
        self.reasons.clone_from(&from.reasons);
        self.default_reason = from.default_reason;
        self.heap.clone_from(&from.heap);
        self.shared_heap_end = from.shared_heap_end;
        self.garbage = from.garbage;
    }

    #[inline]
    pub fn state(&self, ordinal: usize) -> u8 {
        self.states.get(ordinal).copied().unwrap_or(ABSENT)
    }

    #[inline]
    pub fn word(&self, ordinal: usize) -> u64 {
        if ordinal < self.words.len() { self.words.get(ordinal) } else { 0 }
    }

    pub fn bytes_at(&self, ordinal: usize) -> &[u8] {
        if ordinal >= self.words.len() {
            return &[];
        }
        self.heap.get(self.words.span(ordinal).range()).unwrap_or(&[])
    }

    pub fn reason(&self, ordinal: usize) -> u32 {
        let Ok(ordinal) = u32::try_from(ordinal) else { return self.default_reason };
        self.reasons.binary_search_by_key(&ordinal, |&(held, _)| held).map_or(self.default_reason, |at| self.reasons[at].1)
    }

    fn set_reason(&mut self, ordinal: u32, reason: u32) {
        set_reason(&mut self.reasons, ordinal, reason);
    }

    fn clear_reason(&mut self, ordinal: u32) {
        clear_reason(&mut self.reasons, ordinal);
    }

    pub fn push_value(&mut self, word: u64) {
        self.words.push(word);
        self.states.push(VALUE);
    }

    pub fn extend_numbers(&mut self, states: &[u8], numbers: &[i64], word: impl Fn(i64) -> u64, missing: impl Fn(u8, i64) -> Option<u32>) {
        let start = self.states.len();
        self.states.extend_from_slice(states);
        self.words.extend(numbers, word);
        for (at, (&state, &number)) in states.iter().zip(numbers).enumerate() {
            if let Some(reason) = missing(state, number) {
                self.states[start + at] = MISSING;
                self.words.set(start + at, 0);
                self.set_reason((start + at) as u32, reason);
            } else if state != VALUE && number != 0 {
                self.words.set(start + at, 0);
            }
        }
    }

    pub fn extend_plain_numbers(&mut self, states: &[u8], numbers: &[i64], word: impl Fn(i64) -> u64, missing: impl Fn(u8, i64) -> Option<u32>) {
        let start = self.states.len();
        self.states.extend_from_slice(states);
        self.words.extend(numbers, word);
        if states.iter().all(|&state| state == VALUE) {
            return;
        }
        for (at, (&state, &number)) in states.iter().zip(numbers).enumerate() {
            if state != VALUE {
                if let Some(reason) = missing(state, number) {
                    self.states[start + at] = MISSING;
                    self.words.set(start + at, 0);
                    self.set_reason((start + at) as u32, reason);
                } else if number != 0 {
                    self.words.set(start + at, 0);
                }
            }
        }
    }

    pub fn extend_bytes_bulk(&mut self, states: &[u8], indices: &[i64], heap: &[u8], spans: &[(u32, u32)], missing: impl Fn(u8, i64) -> Option<u32>) {
        let start = self.states.len();
        let heap_base = self.heap.len() as u64;
        self.heap.extend_from_slice(heap);
        self.shared_heap_end = self.heap.len() as u64;
        self.states.extend_from_slice(states);
        if let Words::Var(dst) = &mut self.words {
            dst.reserve(states.len());
            let mut missing_reasons: Vec<(u32, u32)> = Vec::new();
            for (at, (&state, &idx)) in states.iter().zip(indices).enumerate() {
                if state == VALUE {
                    let (off, len) = spans.get(idx as usize).copied().unwrap_or((0, 0));
                    dst.push(Span { at: heap_base + u64::from(off), len });
                } else {
                    dst.push(Span { at: 0, len: 0 });
                    if let Some(reason) = missing(state, idx) {
                        missing_reasons.push(((start + at) as u32, reason));
                    }
                }
            }
            for (ord, reason) in missing_reasons {
                self.set_reason(ord, reason);
            }
        }
    }

    pub fn extend_bytes_bulk_owned(&mut self, states: Vec<u8>, indices: &[i64], heap: Vec<u8>, spans: &[(u32, u32)], missing: impl Fn(u8, i64) -> Option<u32>) {
        if !self.states.is_empty() || !self.heap.is_empty() {
            self.extend_bytes_bulk(&states, indices, &heap, spans, missing);
            return;
        }
        self.heap = heap;
        self.shared_heap_end = self.heap.len() as u64;
        self.states = states;
        if let Words::Var(dst) = &mut self.words {
            let n = self.states.len();
            dst.reserve(n);
            let mut missing_reasons: Vec<(u32, u32)> = Vec::new();
            for (at, (&state, &idx)) in self.states.iter().zip(indices).enumerate() {
                if state == VALUE {
                    let (off, len) = spans.get(idx as usize).copied().unwrap_or((0, 0));
                    dst.push(Span { at: u64::from(off), len });
                } else {
                    dst.push(Span { at: 0, len: 0 });
                    if let Some(reason) = missing(state, idx) {
                        missing_reasons.push((at as u32, reason));
                    }
                }
            }
            for (ord, reason) in missing_reasons {
                self.set_reason(ord, reason);
            }
        }
    }

    pub fn push_bytes(&mut self, bytes: &[u8]) {
        let span = Span { at: self.heap.len() as u64, len: u32::try_from(bytes.len()).unwrap_or(u32::MAX) };
        self.heap.extend_from_slice(bytes);
        self.words.push_span(span);
        self.states.push(VALUE);
    }

    pub fn push_state(&mut self, state: u8, reason: u32) {
        let ordinal = self.states.len();
        self.words.resize(ordinal + 1);
        self.states.push(state);
        if state == MISSING {
            self.set_reason(ordinal as u32, reason);
        }
    }

    fn set_bytes(&mut self, ordinal: usize, bytes: &[u8]) {
        let Words::Var(spans) = &mut self.words else { return };
        let held = spans[ordinal];
        let len = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
        let owned = held.len > 0 && held.at >= self.shared_heap_end;
        if owned && len <= held.len {
            let at = held.range().start;
            self.heap[at..at + bytes.len()].copy_from_slice(bytes);
            spans[ordinal] = Span { at: held.at, len };
            self.garbage += (held.len - len) as usize;
            return;
        }
        if owned {
            self.garbage += held.len as usize;
        }
        if len == 0 {
            spans[ordinal] = Span { at: 0, len: 0 };
            return;
        }
        spans[ordinal] = Span { at: self.heap.len() as u64, len };
        self.heap.extend_from_slice(bytes);
        if self.heap.len() > (COMPACT_FLOOR << 2) && self.garbage * 3 > self.heap.len() * 2 {
            self.compact();
        }
    }

    pub(crate) fn compact_if_bloated(&mut self) {
        if self.heap.len() > COMPACT_FLOOR && self.garbage * 2 > self.heap.len() {
            self.compact();
        }
    }

    fn compact(&mut self) {
        let Words::Var(spans) = &mut self.words else { return };
        let live: usize = spans
            .iter()
            .enumerate()
            .filter(|&(i, _)| self.states.get(i).copied() == Some(VALUE))
            .map(|(_, span)| span.len as usize)
            .sum();
        let mut heap = Vec::with_capacity(live);
        for (i, span) in spans.iter_mut().enumerate() {
            if self.states.get(i).copied() == Some(VALUE) && span.len > 0 {
                let bytes = &self.heap[span.range()];
                let at = heap.len() as u64;
                heap.extend_from_slice(bytes);
                *span = Span { at, len: span.len };
            } else {
                *span = Span { at: 0, len: 0 };
            }
        }
        self.heap = heap;
        self.shared_heap_end = 0;
        self.garbage = 0;
    }

    pub fn apply(&mut self, changes: &Changes, range: Range<usize>) {
        if range.is_empty() {
            return;
        }
        if let Some(top) = changes.ordinals[range.clone()].iter().copied().max() {
            self.grow(top as usize + 1);
        }
        let states = &changes.states[range.clone()];
        let ordinals = &changes.ordinals[range.clone()];
        self.touched.note(ordinals);
        if let Some(held) = self.events.as_mut().filter(|held| held.since.is_some()) {
            held.changes.extend_range(changes, range.clone());
        }
        if let Words::Var(from) = &changes.words {
            for (at, (&ordinal, &state)) in ordinals.iter().zip(states).enumerate() {
                let ordinal = ordinal as usize;
                self.states[ordinal] = state;
                if state == VALUE {
                    let bytes = changes.heap.get(from[range.start + at].range()).unwrap_or(&[]);
                    self.set_bytes(ordinal, bytes);
                }
            }
        } else {
            match (&mut self.words, &changes.words) {
                (Words::One(to), Words::One(from)) => fixed(to, &mut self.states, ordinals, states, &from[range.clone()]),
                (Words::Two(to), Words::Two(from)) => fixed(to, &mut self.states, ordinals, states, &from[range.clone()]),
                (Words::Four(to), Words::Four(from)) => fixed(to, &mut self.states, ordinals, states, &from[range.clone()]),
                (Words::Eight(to), Words::Eight(from)) => fixed(to, &mut self.states, ordinals, states, &from[range.clone()]),
                _ => {}
            }
        }
        if changes.reasons.is_empty() && self.reasons.is_empty() {
            return;
        }
        for (at, (&ordinal, &state)) in ordinals.iter().zip(states).enumerate() {
            if state == MISSING {
                self.set_reason(ordinal, changes.reason(range.start + at));
            } else if !self.reasons.is_empty() {
                self.clear_reason(ordinal);
            }
        }
    }

    pub(crate) fn apply_with_undo(&mut self, changes: &Changes, range: Range<usize>, undo: &mut Undo) {
        if range.is_empty() {
            return;
        }
        if !undo.valid {
            self.apply(changes, range);
            return;
        }
        if let Some(top) = changes.ordinals[range.clone()].iter().copied().max() {
            self.grow(top as usize + 1);
        }
        let states = &changes.states[range.clone()];
        let ordinals = &changes.ordinals[range.clone()];
        self.touched.note(ordinals);
        if let Some(held) = self.events.as_mut().filter(|held| held.since.is_some()) {
            held.changes.extend_range(changes, range.clone());
        }
        const MAX_UNDO_HEAP: usize = 8 << 20;
        const MAX_UNDO_ENTRIES: usize = 1 << 20;
        let is_var = matches!(changes.words, Words::Var(_));
        for (at, (&ordinal, &state)) in ordinals.iter().zip(states).enumerate() {
            let idx = ordinal as usize;
            let old_state = self.states[idx];
            if undo.valid {
                if undo.ordinals.len() >= MAX_UNDO_ENTRIES {
                    undo.invalidate();
                } else {
                    let entry_idx = undo.ordinals.len() as u32;
                    undo.hours.push(changes.hours[range.start + at]);
                    undo.ordinals.push(ordinal);
                    undo.states.push(old_state);
                    if old_state == MISSING {
                        undo.reasons.push((entry_idx, self.reason(idx)));
                    }
                    if is_var {
                        let old_bytes = if old_state == VALUE { self.bytes_at(idx) } else { &[] };
                        if undo.heap.len().saturating_add(old_bytes.len()) > MAX_UNDO_HEAP {
                            undo.invalidate();
                        } else {
                            let start = undo.heap.len() as u64;
                            undo.heap.extend_from_slice(old_bytes);
                            undo.words.push_span(Span { at: start, len: old_bytes.len() as u32 });
                        }
                    } else {
                        undo.words.push(self.words.get(idx));
                    }
                }
            }
            self.states[idx] = state;
            if state == VALUE {
                if let Words::Var(from) = &changes.words {
                    let bytes = changes.heap.get(from[range.start + at].range()).unwrap_or(&[]);
                    self.set_bytes(idx, bytes);
                } else {
                    self.words.set(idx, changes.words.get(range.start + at));
                }
            }
            if state == MISSING {
                self.set_reason(ordinal, changes.reason(range.start + at));
            } else if old_state == MISSING {
                self.clear_reason(ordinal);
            }
        }
    }

    pub fn save_undo(&mut self, undo: &mut Undo, hour: Hour, ordinal: u32) {
        if !undo.valid {
            return;
        }
        const MAX_UNDO_HEAP: usize = 8 << 20;
        const MAX_UNDO_ENTRIES: usize = 1 << 20;
        if undo.ordinals.len() >= MAX_UNDO_ENTRIES {
            undo.invalidate();
            return;
        }
        let idx = ordinal as usize;
        let old_state = self.states.get(idx).copied().unwrap_or(ABSENT);
        let entry_idx = undo.ordinals.len() as u32;
        undo.hours.push(hour);
        undo.ordinals.push(ordinal);
        undo.states.push(old_state);
        if old_state == MISSING {
            undo.reasons.push((entry_idx, self.reason(idx)));
        }
        if matches!(undo.words, Words::Var(_)) {
            let old_bytes = if old_state == VALUE && idx < self.states.len() { self.bytes_at(idx) } else { &[] };
            if undo.heap.len().saturating_add(old_bytes.len()) > MAX_UNDO_HEAP {
                undo.invalidate();
            } else {
                let start = undo.heap.len() as u64;
                undo.heap.extend_from_slice(old_bytes);
                undo.words.push_span(Span { at: start, len: old_bytes.len() as u32 });
            }
        } else {
            let word = if idx < self.states.len() { self.words.get(idx) } else { 0 };
            undo.words.push(word);
        }
    }

    pub fn save_undo_numbers(&mut self, undo: &mut Undo, hour: Hour, ordinals: &[u32]) {
        if !undo.valid {
            return;
        }
        for &ordinal in ordinals {
            self.save_undo(undo, hour, ordinal);
            if !undo.valid {
                return;
            }
        }
    }

    fn revert_one(&mut self, undo: &mut Undo) {
        let entry_idx = (undo.ordinals.len() - 1) as u32;
        undo.hours.pop();
        let ordinal = undo.ordinals.pop().expect("undo non-empty");
        let old_state = undo.states.pop().expect("undo states aligned");
        let idx = ordinal as usize;
        let cur_state = self.states[idx];
        self.states[idx] = old_state;
        match &mut undo.words {
            Words::Var(spans) => {
                let span = spans.pop().expect("undo spans aligned");
                if old_state == VALUE {
                    let range = span.range();
                    let bytes = undo.heap.get(range).unwrap_or(&[]);
                    self.set_bytes(idx, bytes);
                }
                undo.heap.truncate(span.at as usize);
            }
            Words::One(v) => {
                let word = u64::from(v.pop().expect("undo words aligned"));
                if old_state == VALUE {
                    self.words.set(idx, word);
                }
            }
            Words::Two(v) => {
                let word = u64::from(v.pop().expect("undo words aligned"));
                if old_state == VALUE {
                    self.words.set(idx, word);
                }
            }
            Words::Four(v) => {
                let word = u64::from(v.pop().expect("undo words aligned"));
                if old_state == VALUE {
                    self.words.set(idx, word);
                }
            }
            Words::Eight(v) => {
                let word = v.pop().expect("undo words aligned");
                if old_state == VALUE {
                    self.words.set(idx, word);
                }
            }
        }
        if old_state == MISSING {
            if undo.reasons.last().is_some_and(|&(at, _)| at == entry_idx) {
                let (_, reason) = undo.reasons.pop().expect("reason present");
                self.set_reason(ordinal, reason);
            }
        } else if cur_state == MISSING {
            self.clear_reason(ordinal);
        }
        self.touched.note(&[ordinal]);
    }

    pub fn revert(&mut self, undo: &mut Undo, target: usize) {
        while undo.ordinals.len() > target {
            self.revert_one(undo);
        }
    }

    pub(crate) fn revert_to_hour(&mut self, undo: &mut Undo, target: Hour) -> usize {
        let mut undone = 0;
        while undo.hours.last().is_some_and(|&hour| hour > target) {
            self.revert_one(undo);
            undone += 1;
        }
        undone
    }

    pub fn cell(&self, ordinal: usize) -> Cell<'_> {
        match self.state(ordinal) {
            VALUE => Cell::Value(self.scalar(ordinal)),
            MISSING => Cell::Missing(StringId(self.reason(ordinal))),
            UNRECORDED => Cell::Unrecorded,
            _ => Cell::Absent,
        }
    }

    pub fn scalar(&self, ordinal: usize) -> Scalar<'_> {
        scalar(self.kind, self.word(ordinal), || self.bytes_at(ordinal))
    }

    #[inline]
    pub fn prior_number(&self, ordinal: usize) -> Option<i64> {
        if self.states.get(ordinal).copied() != Some(VALUE) {
            return None;
        }
        let word = self.words.get(ordinal);
        Some(match self.kind {
            Kind::I8 => i64::from(word as u8 as i8),
            Kind::I16 => i64::from(word as u16 as i16),
            Kind::I32 => i64::from(word as u32 as i32),
            Kind::U8 | Kind::U16 | Kind::U32 | Kind::U64 | Kind::I64 | Kind::Bool => word as i64,
            _ => return None,
        })
    }

    #[inline]
    pub fn prior_bytes(&self, ordinal: usize) -> Option<&[u8]> {
        if self.states.get(ordinal).copied() != Some(VALUE) {
            return None;
        }
        match &self.words {
            Words::Var(spans) => Some(&self.heap[spans[ordinal].range()]),
            _ => None,
        }
    }

    pub fn held(&self) -> usize {
        let events = self.events.as_ref().map_or(0, |held| std::mem::size_of::<Events>() + held.changes.held());
        self.words.bytes() + self.states.capacity() + self.heap.capacity() + self.reasons.capacity() * 8 + self.touched.ordinals.capacity() * 4 + self.touched.seen.capacity() * 8 + events + std::mem::size_of::<Self>()
    }
}

fn set_reason(reasons: &mut Vec<(u32, u32)>, ordinal: u32, reason: u32) {
    match reasons.binary_search_by_key(&ordinal, |&(held, _)| held) {
        Ok(at) => reasons[at].1 = reason,
        Err(at) => reasons.insert(at, (ordinal, reason)),
    }
}

fn clear_reason(reasons: &mut Vec<(u32, u32)>, ordinal: u32) {
    if let Ok(at) = reasons.binary_search_by_key(&ordinal, |&(held, _)| held) {
        reasons.remove(at);
    }
}

#[expect(clippy::too_many_arguments, reason = "the plane's three parts and a change run's three parts, split so each is borrowed once")]
fn put_fixed<T: Copy>(
    to: &mut [T],
    to_states: &mut [u8],
    reasons: &mut Vec<(u32, u32)>,
    ordinals: &[u32],
    states: &[u8],
    values: &[i64],
    word: impl Fn(i64) -> T,
    missing: impl Fn(u8, i64) -> Option<u32>,
) {
    for ((&ordinal, &state), &value) in ordinals.iter().zip(states).zip(values) {
        let at = ordinal as usize;
        let before = to_states[at];
        match missing(state, value) {
            Some(reason) => {
                to_states[at] = MISSING;
                set_reason(reasons, ordinal, reason);
            }
            None => {
                to_states[at] = state;
                if state == VALUE {
                    to[at] = word(value);
                }
                if before == MISSING {
                    clear_reason(reasons, ordinal);
                }
            }
        }
    }
}

#[expect(clippy::too_many_arguments, reason = "the plane's three parts, a change run's delta parts and width ops, split so each is borrowed once")]
fn put_deltas_fixed<T: Copy>(
    to: &mut [T],
    to_states: &mut [u8],
    reasons: &mut Vec<(u32, u32)>,
    ordinals: &[u32],
    states: &[u8],
    deltas: &[i64],
    add: impl Fn(T, i64) -> T,
    from: impl Fn(i64) -> T,
    missing: impl Fn(u8, i64) -> Option<u32>,
) {
    let mut delta = deltas.iter();
    for (&ordinal, &state) in ordinals.iter().zip(states) {
        let at = ordinal as usize;
        let raw = if state <= MISSING { delta.next().copied().unwrap_or(0) } else { 0 };
        let before = to_states[at];
        if state == VALUE {
            to[at] = if before == VALUE { add(to[at], raw) } else { from(raw) };
            to_states[at] = VALUE;
            if before == MISSING {
                clear_reason(reasons, ordinal);
            }
        } else if let Some(reason) = missing(state, raw) {
            to_states[at] = MISSING;
            set_reason(reasons, ordinal, reason);
        } else {
            to_states[at] = state;
            if before == MISSING {
                clear_reason(reasons, ordinal);
            }
        }
    }
}

fn fixed<T: Copy>(to: &mut [T], to_states: &mut [u8], ordinals: &[u32], states: &[u8], from: &[T]) {
    for ((&ordinal, &state), &word) in ordinals.iter().zip(states).zip(from) {
        let ordinal = ordinal as usize;
        to_states[ordinal] = state;
        if state == VALUE {
            to[ordinal] = word;
        }
    }
}

pub fn scalar<'a>(kind: Kind, word: u64, bytes: impl FnOnce() -> &'a [u8]) -> Scalar<'a> {
    match kind {
        Kind::I8 => Scalar::Int(i64::from(word as u8 as i8)),
        Kind::I16 => Scalar::Int(i64::from(word as u16 as i16)),
        Kind::I32 => Scalar::Int(i64::from(word as u32 as i32)),
        Kind::I64 => Scalar::Int(word as i64),
        Kind::U8 | Kind::U16 | Kind::U32 | Kind::U64 => Scalar::Uint(word),
        Kind::Bool => Scalar::Bool(word != 0),
        Kind::OptionalI32 => Scalar::Int(i64::from(word as u32 as i32)),
        Kind::OptionalU32 => Scalar::Uint(word & u64::from(u32::MAX)),
        Kind::OptionalI64 => Scalar::Int(word as i64),
        Kind::OptionalU64 => Scalar::Uint(word),
        Kind::Bytes | Kind::U32List | Kind::U64List | Kind::Opaque => Scalar::Bytes(Cow::Borrowed(bytes())),
    }
}

#[derive(Clone, Debug)]
pub struct Undo {
    hours: Vec<Hour>,
    ordinals: Vec<u32>,
    states: Vec<u8>,
    words: Words,
    heap: Vec<u8>,
    reasons: Vec<(u32, u32)>,
    pub valid: bool,
}

impl Undo {
    pub fn new(kind: Kind) -> Self {
        Self { hours: Vec::new(), ordinals: Vec::new(), states: Vec::new(), words: Words::new(width(kind)), heap: Vec::new(), reasons: Vec::new(), valid: true }
    }

    pub fn clear(&mut self) {
        self.hours.clear();
        self.ordinals.clear();
        self.states.clear();
        match &mut self.words {
            Words::One(v) => v.clear(),
            Words::Two(v) => v.clear(),
            Words::Four(v) => v.clear(),
            Words::Eight(v) => v.clear(),
            Words::Var(v) => v.clear(),
        }
        self.heap.clear();
        self.reasons.clear();
        self.valid = true;
    }

    pub fn invalidate(&mut self) {
        self.hours = Vec::new();
        self.ordinals = Vec::new();
        self.states = Vec::new();
        self.words = Words::new(match &self.words {
            Words::One(_) => Width::One,
            Words::Two(_) => Width::Two,
            Words::Four(_) => Width::Four,
            Words::Eight(_) => Width::Eight,
            Words::Var(_) => Width::Var,
        });
        self.heap = Vec::new();
        self.reasons = Vec::new();
        self.valid = false;
    }

    pub fn held(&self) -> usize {
        self.hours.capacity() * std::mem::size_of::<Hour>()
            + self.ordinals.capacity() * 4
            + self.states.capacity()
            + self.words.bytes()
            + self.heap.capacity()
            + self.reasons.capacity() * 8
    }

    pub fn len(&self) -> usize {
        self.ordinals.len()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changes {
    pub hours: Vec<Hour>,
    pub ordinals: Vec<u32>,
    pub states: Vec<u8>,
    pub words: Words,
    pub heap: Vec<u8>,
    pub reasons: Vec<(u32, u32)>,
}

impl Changes {
    pub fn new(kind: Kind) -> Self {
        Self { hours: Vec::new(), ordinals: Vec::new(), states: Vec::new(), words: Words::new(width(kind)), heap: Vec::new(), reasons: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.hours.len()
    }

    pub fn is_empty(&self) -> bool {
        self.hours.is_empty()
    }

    pub fn reserve(&mut self, more: usize) {
        self.hours.reserve(more);
        self.ordinals.reserve(more);
        self.states.reserve(more);
        self.words.reserve(more);
    }

    #[inline]
    pub fn through(&self, hour: Hour) -> usize {
        self.hours.partition_point(|&at| at <= hour)
    }

    pub fn reason(&self, entry: usize) -> u32 {
        let entry = entry as u32;
        self.reasons.binary_search_by_key(&entry, |&(at, _)| at).map_or(0, |at| self.reasons[at].1)
    }

    pub fn bytes_at(&self, entry: usize) -> &[u8] {
        self.heap.get(self.words.span(entry).range()).unwrap_or(&[])
    }

    pub fn push_value(&mut self, hour: Hour, ordinal: u32, word: u64) {
        self.hours.push(hour);
        self.ordinals.push(ordinal);
        self.states.push(VALUE);
        self.words.push(word);
    }

    pub fn extend_numbers(&mut self, hour: Hour, ordinals: &[u32], states: &[u8], values: &[i64], word: impl Fn(i64) -> u64, missing: impl Fn(u8, i64) -> Option<u32>) {
        let start = self.hours.len();
        self.hours.resize(start + ordinals.len(), hour);
        self.ordinals.extend_from_slice(ordinals);
        self.states.extend_from_slice(states);
        self.words.extend(values, word);
        for (at, (&state, &value)) in states.iter().zip(values).enumerate() {
            if let Some(reason) = missing(state, value) {
                self.states[start + at] = MISSING;
                self.words.set(start + at, 0);
                self.reasons.push(((start + at) as u32, reason));
            } else if state != VALUE && value != 0 {
                self.words.set(start + at, 0);
            }
        }
    }

    pub fn push_bytes(&mut self, hour: Hour, ordinal: u32, bytes: &[u8]) {
        let span = Span { at: self.heap.len() as u64, len: u32::try_from(bytes.len()).unwrap_or(u32::MAX) };
        self.heap.extend_from_slice(bytes);
        self.hours.push(hour);
        self.ordinals.push(ordinal);
        self.states.push(VALUE);
        self.words.push_span(span);
    }

    pub fn push_state(&mut self, hour: Hour, ordinal: u32, state: u8, reason: u32) {
        let entry = self.hours.len() as u32;
        self.hours.push(hour);
        self.ordinals.push(ordinal);
        self.states.push(state);
        self.words.push(0);
        if state == MISSING {
            self.reasons.push((entry, reason));
        }
    }

    pub fn cell(&self, kind: Kind, entry: usize) -> Cell<'_> {
        match self.states[entry] {
            VALUE => Cell::Value(scalar(kind, self.words.get(entry), || self.bytes_at(entry))),
            MISSING => Cell::Missing(StringId(self.reason(entry))),
            UNRECORDED => Cell::Unrecorded,
            _ => Cell::Absent,
        }
    }

    pub fn clear(&mut self) {
        self.hours.clear();
        self.ordinals.clear();
        self.states.clear();
        self.reasons.clear();
        self.heap.clear();
        self.words.resize(0);
        if self.hours.capacity() > TOUCHED_KEEP {
            self.hours = Vec::new();
            self.ordinals = Vec::new();
            self.states = Vec::new();
            self.reasons = Vec::new();
            self.words = match self.words {
                Words::One(_) => Words::One(Vec::new()),
                Words::Two(_) => Words::Two(Vec::new()),
                Words::Four(_) => Words::Four(Vec::new()),
                Words::Eight(_) => Words::Eight(Vec::new()),
                Words::Var(_) => Words::Var(Vec::new()),
            };
        }
        if self.heap.capacity() > COMPACT_FLOOR {
            self.heap = Vec::new();
        }
    }

    pub(crate) fn extend_range(&mut self, from: &Changes, range: Range<usize>) {
        if range.is_empty() {
            return;
        }
        let base = self.hours.len();
        let states = &from.states[range.clone()];
        self.hours.extend_from_slice(&from.hours[range.clone()]);
        self.ordinals.extend_from_slice(&from.ordinals[range.clone()]);
        self.states.extend_from_slice(states);
        match (&mut self.words, &from.words) {
            (Words::One(to), Words::One(src)) => to.extend_from_slice(&src[range.clone()]),
            (Words::Two(to), Words::Two(src)) => to.extend_from_slice(&src[range.clone()]),
            (Words::Four(to), Words::Four(src)) => to.extend_from_slice(&src[range.clone()]),
            (Words::Eight(to), Words::Eight(src)) => to.extend_from_slice(&src[range.clone()]),
            (Words::Var(to), Words::Var(src)) => {
                to.reserve(range.len());
                for (&state, &span) in states.iter().zip(&src[range.clone()]) {
                    if state == VALUE {
                        let bytes = from.heap.get(span.range()).unwrap_or(&[]);
                        let at = self.heap.len() as u64;
                        self.heap.extend_from_slice(bytes);
                        to.push(Span { at, len: u32::try_from(bytes.len()).unwrap_or(u32::MAX) });
                    } else {
                        to.push(Span::default());
                    }
                }
            }
            _ => {}
        }
        if !from.reasons.is_empty() {
            let start = range.start as u32;
            let end = range.end as u32;
            let first = from.reasons.partition_point(|&(at, _)| at < start);
            for &(at, reason) in &from.reasons[first..] {
                if at >= end {
                    break;
                }
                self.reasons.push((base as u32 + (at - start), reason));
            }
        }
    }

    pub fn held(&self) -> usize {
        self.hours.capacity() * 4 + self.ordinals.capacity() * 4 + self.states.capacity() + self.words.bytes() + self.heap.capacity() + self.reasons.capacity() * 8
    }
}

#[derive(Clone, Debug)]
pub struct CompactEpoch {
    pub kind: Kind,
    pub first: Hour,
    pub last: Hour,
    pub keys_count: usize,
    pub snap_words: Words,
    pub snap_states: Option<Vec<u8>>,
    end_cache: std::sync::OnceLock<(Words, Option<Vec<u8>>)>,
    pub hour_offsets: Vec<u32>,
    pub keys: Vec<u16>,
    pub xor_vals: Words,
    pub xor_states: Option<Vec<u8>>,
}

impl CompactEpoch {
    #[expect(clippy::too_many_arguments, reason = "compact epoch fields are constructed together once per cached epoch")]
    pub fn new(
        kind: Kind,
        first: Hour,
        last: Hour,
        keys_count: usize,
        snap_words: Words,
        snap_states: Option<Vec<u8>>,
        hour_offsets: Vec<u32>,
        keys: Vec<u16>,
        xor_vals: Words,
        xor_states: Option<Vec<u8>>,
    ) -> Self {
        Self {
            kind,
            first,
            last,
            keys_count,
            snap_words,
            snap_states,
            end_cache: std::sync::OnceLock::new(),
            hour_offsets,
            keys,
            xor_vals,
            xor_states,
        }
    }

    fn end_snapshot(&self) -> &(Words, Option<Vec<u8>>) {
        self.end_cache.get_or_init(|| {
            let mut end_words = self.snap_words.clone();
            match (&mut end_words, &self.xor_vals) {
                (Words::One(dst), Words::One(xvs)) => {
                    for (&k, &xv) in self.keys.iter().zip(xvs) {
                        dst[k as usize] ^= xv;
                    }
                }
                (Words::Two(dst), Words::Two(xvs)) => {
                    for (&k, &xv) in self.keys.iter().zip(xvs) {
                        dst[k as usize] ^= xv;
                    }
                }
                (Words::Four(dst), Words::Four(xvs)) => {
                    for (&k, &xv) in self.keys.iter().zip(xvs) {
                        dst[k as usize] ^= xv;
                    }
                }
                (Words::Eight(dst), Words::Eight(xvs)) => {
                    for (&k, &xv) in self.keys.iter().zip(xvs) {
                        dst[k as usize] ^= xv;
                    }
                }
                _ => {}
            }
            let end_states = match (&self.snap_states, &self.xor_states) {
                (None, None) => None,
                (Some(ss), None) => Some(ss.clone()),
                (ss_opt, Some(xs)) => {
                    let mut es = match ss_opt {
                        Some(ss) => ss.clone(),
                        None => vec![VALUE; self.keys_count],
                    };
                    for (&k, &xst) in self.keys.iter().zip(xs) {
                        es[k as usize] ^= xst;
                    }
                    (!es.iter().all(|&s| s == VALUE)).then_some(es)
                }
            };
            (end_words, end_states)
        })
    }

    pub(crate) fn has_changes(&self) -> bool {
        !self.keys.is_empty()
    }

    pub fn bytes(&self) -> usize {
        let end_bytes = self.end_cache.get().map_or(0, |(w, s)| w.bytes() + s.as_ref().map_or(0, Vec::capacity));
        std::mem::size_of::<Self>()
            + self.snap_words.bytes()
            + self.snap_states.as_ref().map_or(0, Vec::capacity)
            + end_bytes
            + self.hour_offsets.capacity() * std::mem::size_of::<u32>()
            + self.keys.capacity() * std::mem::size_of::<u16>()
            + self.xor_vals.bytes()
            + self.xor_states.as_ref().map_or(0, Vec::capacity)
    }

    #[inline]
    pub fn through(&self, hour: Hour) -> usize {
        if hour <= self.first || self.hour_offsets.len() < 2 {
            return 0;
        }
        let off = ((i64::from(hour) - i64::from(self.first)) as usize).min(self.hour_offsets.len() - 2);
        self.hour_offsets[off + 1] as usize
    }

    pub fn reset(&self, plane: &mut Plane, target: usize) {
        let total = self.keys.len();
        let from_end = total > 0 && target > total / 2;
        plane.kind = self.kind;
        plane.states.clear();
        if from_end {
            let (end_words, end_states) = self.end_snapshot();
            plane.words.assign(end_words);
            match end_states {
                None => plane.states.resize(self.keys_count, VALUE),
                Some(states) => plane.states.extend_from_slice(states),
            }
        } else {
            plane.words.assign(&self.snap_words);
            match &self.snap_states {
                None => plane.states.resize(self.keys_count, VALUE),
                Some(states) => plane.states.extend_from_slice(states),
            }
        }
        plane.reasons.clear();
        plane.default_reason = if matches!(self.kind, Kind::OptionalI32 | Kind::OptionalU32) {
            crate::NONE_REASON.0
        } else {
            0
        };
        plane.heap.clear();
        plane.shared_heap_end = 0;
        plane.garbage = 0;
        if from_end {
            if target < total {
                self.apply_backward(plane, target..total, false);
            }
        } else if target > 0 {
            self.apply_forward(plane, 0..target, false);
        }
    }

    pub fn step(&self, plane: &mut Plane, from: usize, to: usize) {
        if to == from {
            return;
        }
        if to > from {
            self.apply_forward(plane, from..to, true);
        } else {
            self.apply_backward(plane, to..from, true);
        }
    }

    fn apply_forward(&self, plane: &mut Plane, range: Range<usize>, mark_touched: bool) {
        let keys = &self.keys[range.clone()];
        match (&mut plane.words, &self.xor_vals) {
            (Words::One(dst), Words::One(xvs)) => {
                for (&k, &xv) in keys.iter().zip(&xvs[range.clone()]) {
                    dst[k as usize] ^= xv;
                }
            }
            (Words::Two(dst), Words::Two(xvs)) => {
                for (&k, &xv) in keys.iter().zip(&xvs[range.clone()]) {
                    dst[k as usize] ^= xv;
                }
            }
            (Words::Four(dst), Words::Four(xvs)) => {
                for (&k, &xv) in keys.iter().zip(&xvs[range.clone()]) {
                    dst[k as usize] ^= xv;
                }
            }
            (Words::Eight(dst), Words::Eight(xvs)) => {
                for (&k, &xv) in keys.iter().zip(&xvs[range.clone()]) {
                    dst[k as usize] ^= xv;
                }
            }
            _ => {}
        }
        if let Some(xs) = &self.xor_states {
            let states = &mut plane.states;
            for (&k, &xst) in keys.iter().zip(&xs[range]) {
                states[k as usize] ^= xst;
            }
        }
        if mark_touched {
            plane.touched.note_u16(keys);
        }
    }

    fn apply_backward(&self, plane: &mut Plane, range: Range<usize>, mark_touched: bool) {
        let keys = &self.keys[range.clone()];
        match (&mut plane.words, &self.xor_vals) {
            (Words::One(dst), Words::One(xvs)) => {
                for (&k, &xv) in keys.iter().rev().zip(xvs[range.clone()].iter().rev()) {
                    dst[k as usize] ^= xv;
                }
            }
            (Words::Two(dst), Words::Two(xvs)) => {
                for (&k, &xv) in keys.iter().rev().zip(xvs[range.clone()].iter().rev()) {
                    dst[k as usize] ^= xv;
                }
            }
            (Words::Four(dst), Words::Four(xvs)) => {
                for (&k, &xv) in keys.iter().rev().zip(xvs[range.clone()].iter().rev()) {
                    dst[k as usize] ^= xv;
                }
            }
            (Words::Eight(dst), Words::Eight(xvs)) => {
                for (&k, &xv) in keys.iter().rev().zip(xvs[range.clone()].iter().rev()) {
                    dst[k as usize] ^= xv;
                }
            }
            _ => {}
        }
        if let Some(xs) = &self.xor_states {
            let states = &mut plane.states;
            for (&k, &xst) in keys.iter().rev().zip(xs[range].iter().rev()) {
                states[k as usize] ^= xst;
            }
        }
        if mark_touched {
            plane.touched.note_u16(keys);
        }
    }
}
