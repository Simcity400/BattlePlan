
use crate::{
    layers::{List, Num, Number, Text},
    playhead_host::mirror::{Cell, Mirror, MirrorTexts, Mirrors, not_recorded, reason_words},
};
use playhead::changes::Changes;
use replay_columnar::{manifest::Status, store::{KeyIndex, Value}};
use replay_data::{
    Hour,
    rows::{Field, NativeValue, Opaque, Recorded, TableId},
    scope::CaptureMode,
};
use std::sync::{Arc, OnceLock};

#[derive(Clone)]
pub struct Shape {
    pub table: TableId,
    numbers: Vec<usize>,
    lists: Vec<(usize, bool)>,
    texts: Vec<usize>,
}

impl Shape {
    pub fn new(table: TableId, numbers: &[usize], lists: &[(usize, bool)]) -> Self {
        Self { table, numbers: numbers.to_vec(), lists: lists.to_vec(), texts: Vec::new() }
    }

    pub fn with_texts(mut self, texts: &[usize]) -> Self {
        self.texts = texts.to_vec();
        self
    }
}

const VALUE: u8 = 0;
const MISSING: u8 = 1;
const UNRECORDED: u8 = 2;
const UNNAMED: u8 = 3;
const EMPTY: u8 = 4;

fn split(cell: Cell<u64>) -> (u64, u8) {
    match cell {
        Cell::Value(raw) => (raw, VALUE),
        Cell::Missing => (0, MISSING),
        Cell::Unrecorded => (0, UNRECORDED),
    }
}

fn join<T>(value: T, state: u8) -> Cell<T> {
    match state {
        VALUE => Cell::Value(value),
        MISSING => Cell::Missing,
        _ => Cell::Unrecorded,
    }
}

fn kept(cell: Cell<&[u8]>, first: bool) -> (Box<[u8]>, u8) {
    match cell {
        Cell::Value(bytes) => (if first { bytes[..bytes.len().min(4)].into() } else { bytes.into() }, VALUE),
        Cell::Missing => (Box::default(), MISSING),
        Cell::Unrecorded => (Box::default(), UNRECORDED),
    }
}

fn cell(value: Value<'_>) -> Cell<Value<'_>> {
    match value {
        Value::Missing => Cell::Missing,
        Value::Unrecorded => Cell::Unrecorded,
        value => Cell::Value(value),
    }
}

#[derive(Default)]
pub struct Standing {
    table: Option<TableId>,
    status: Option<(Status, Option<Hour>)>,
    head: Option<Hour>,
    gap: bool,
    reason: Option<(u32, Box<str>)>,
    capture: Option<CaptureMode>,
    format: u16,
    strings: Option<MirrorTexts>,
}

impl Standing {
    pub fn of(mirror: &Mirror) -> Self {
        let (status, gap, reason) = mirror.standing();
        Self {
            table: Some(mirror.table()),
            status: Some(status),
            head: mirror.head(),
            gap,
            reason: reason.map(|(id, text)| (id, text.into())),
            capture: mirror.capture(),
            format: mirror.format(),
            strings: mirror.strings(),
        }
    }

    pub fn step(&mut self, changes: &Changes) {
        self.gap = false;
        if let Some(strings) = &mut self.strings {
            for (id, text) in changes.texts().iter() {
                strings.insert(id, text);
            }
        }
        if let Some(status) = changes.status() {
            self.status = Some(status);
            match status.0 {
                Status::Unavailable { reason } if self.reason.as_ref().is_none_or(|(id, _)| *id != reason) => {
                    let held = self.string(reason);
                    self.reason = Some((reason, reason_words(reason, changes, held)));
                }
                Status::Unavailable { .. } => {}
                _ => self.reason = None,
            }
        }
        if changes.head().is_some() {
            self.head = changes.head();
        }
    }

    pub fn gap(&mut self) {
        self.gap = true;
    }

    pub fn status(&self) -> Option<Status> {
        if self.gap { None } else { self.status.map(|(status, _)| status) }
    }

    pub fn head(&self) -> Option<Hour> {
        self.head
    }

    pub fn not_recorded(&self) -> Option<String> {
        not_recorded(self.table?, self.status(), self.capture, self.reason.as_ref().map(|(_, text)| &**text))
    }

    fn string(&self, id: u32) -> Option<&[u8]> {
        self.strings.as_ref()?.get(id)
    }

    fn bytes(&self) -> usize {
        self.strings.as_ref().map_or(0, MirrorTexts::bytes)
    }
}

fn kept_first(cell: Cell<&[u8]>) -> (([u8; 4], u8), u8) {
    match cell {
        Cell::Value(bytes) => {
            let n = bytes.len().min(4);
            let mut buf = [0u8; 4];
            buf[..n].copy_from_slice(&bytes[..n]);
            ((buf, n as u8), VALUE)
        }
        Cell::Missing => (([0; 4], 0), MISSING),
        Cell::Unrecorded => (([0; 4], 0), UNRECORDED),
    }
}

enum ListValues {
    First(Vec<([u8; 4], u8)>),
    Full(Vec<Box<[u8]>>),
}

#[derive(Default)]
struct OwnedData {
    standing: Standing,
    live: Vec<bool>,
    keys: Vec<u128>,
    index: OnceLock<KeyIndex>,
    numbers: Vec<(usize, Vec<u64>, Vec<u8>)>,
    lists: Vec<(usize, ListValues, Vec<u8>)>,
    texts: Vec<(usize, Vec<u32>, Vec<u8>)>,
}

enum Backing {
    Mirror { mirror: Arc<Mirror>, shape: Shape, gap: bool },
    Owned(Box<OwnedData>),
}

impl Default for Backing {
    fn default() -> Self {
        Self::Owned(Box::default())
    }
}

#[derive(Clone, Copy)]
pub enum ResolvedNumber<'a, T> {
    Mirror(crate::playhead_host::mirror::Resolved<'a>, std::marker::PhantomData<T>),
    Owned(&'a [u64], &'a [u8], std::marker::PhantomData<T>),
    Empty(std::marker::PhantomData<T>),
}

impl<T: Number> ResolvedNumber<'_, T> {
    #[inline]
    pub fn get(&self, slot: u32) -> Cell<T> {
        match *self {
            Self::Mirror(col, _) => match col.bits(slot) {
                Cell::Value(raw) => Cell::Value(T::from_raw(raw)),
                Cell::Missing => Cell::Missing,
                Cell::Unrecorded => Cell::Unrecorded,
            },
            Self::Owned(values, states, _) => {
                let at = slot as usize;
                if at >= values.len() {
                    return Cell::Unrecorded;
                }
                join(T::from_raw(values[at]), states[at])
            }
            Self::Empty(_) => Cell::Unrecorded,
        }
    }
}

#[derive(Default)]
pub struct Table {
    backing: Backing,
}

pub enum RowsIter<'a> {
    Mirror { words: &'a [u64], at: usize, left: u64 },
    Owned(std::iter::Enumerate<std::slice::Iter<'a, bool>>),
}

impl Iterator for RowsIter<'_> {
    type Item = u32;

    #[inline]
    fn next(&mut self) -> Option<u32> {
        match self {
            Self::Mirror { words, at, left } => {
                while *left == 0 {
                    if *at >= words.len() {
                        return None;
                    }
                    *left = words[*at];
                    *at += 1;
                }
                let bit = left.trailing_zeros();
                *left &= *left - 1;
                Some((*at as u32 - 1) * 64 + bit)
            }
            Self::Owned(iter) => {
                for (slot, &live) in iter.by_ref() {
                    if live {
                        return Some(slot as u32);
                    }
                }
                None
            }
        }
    }
}

fn named(string: Option<&[u8]>, id: u32) -> (u32, u8) {
    (id, if string.is_some() { VALUE } else { UNNAMED })
}

impl OwnedData {
    fn from_mirror(mirror: &Mirror, shape: &Shape, gap: bool) -> Self {
        let slots = mirror.slots();
        let mut live = vec![false; slots];
        let mut keys = vec![0u128; slots];
        let mut live_slots: Vec<u32> = Vec::with_capacity(slots);
        for slot in mirror.rows() {
            let at = slot as usize;
            if at < slots {
                live[at] = true;
                keys[at] = mirror.key(slot).unwrap_or(0);
                live_slots.push(slot);
            }
        }
        let numbers = shape
            .numbers
            .iter()
            .map(|&column| {
                let mut values = vec![0u64; slots];
                let mut states = vec![UNRECORDED; slots];
                let col = mirror.resolve(column);
                for &slot in &live_slots {
                    let at = slot as usize;
                    (values[at], states[at]) = split(col.bits(slot));
                }
                (column, values, states)
            })
            .collect();
        let lists = shape
            .lists
            .iter()
            .map(|&(column, first)| {
                let mut states = vec![UNRECORDED; slots];
                let col = mirror.resolve(column);
                let values = if first {
                    let mut v = vec![([0u8; 4], 0u8); slots];
                    for &slot in &live_slots {
                        let at = slot as usize;
                        (v[at], states[at]) = kept_first(col.list(slot));
                    }
                    ListValues::First(v)
                } else {
                    let mut v = vec![Box::default(); slots];
                    for &slot in &live_slots {
                        let at = slot as usize;
                        (v[at], states[at]) = kept(col.list(slot), false);
                    }
                    ListValues::Full(v)
                };
                (column, values, states)
            })
            .collect();
        let texts = shape
            .texts
            .iter()
            .map(|&column| {
                let mut values = vec![0u32; slots];
                let mut states = vec![UNRECORDED; slots];
                let col = mirror.resolve(column);
                for &slot in &live_slots {
                    let at = slot as usize;
                    (values[at], states[at]) = match col.bits(slot) {
                        Cell::Value(id) => named(mirror.string(id as u32), id as u32),
                        Cell::Missing => (0, MISSING),
                        Cell::Unrecorded => (0, UNRECORDED),
                    };
                }
                (column, values, states)
            })
            .collect();
        let mut standing = Standing::of(mirror);
        if gap {
            standing.gap();
        }
        let index = OnceLock::new();
        if !live_slots.is_empty() && slots <= 32_768 {
            let _ = index.set(KeyIndex::from_slots(&keys, live_slots.iter().copied(), slots));
        }
        Self {
            standing,
            live,
            keys,
            index,
            numbers,
            lists,
            texts,
        }
    }

    fn grow(&mut self, slot: usize) {
        if self.live.len() <= slot {
            let slots = slot + 1;
            self.live.resize(slots, false);
            self.keys.resize(slots, 0);
            for (_, values, states) in &mut self.numbers {
                values.resize(slots, 0);
                states.resize(slots, UNRECORDED);
            }
            for (_, values, states) in &mut self.lists {
                match values {
                    ListValues::First(v) => v.resize(slots, ([0; 4], 0)),
                    ListValues::Full(v) => v.resize_with(slots, Box::default),
                }
                states.resize(slots, UNRECORDED);
            }
            for (_, values, states) in &mut self.texts {
                values.resize(slots, 0);
                states.resize(slots, UNRECORDED);
            }
        }
    }

    fn step(&mut self, changes: &Changes) -> Option<Delta> {
        self.standing.step(changes);
        let inserted = changes.inserted();
        let mut delta = Delta {
            deleted: Lives { slots: changes.deleted().slots().to_vec(), keys: changes.deleted().keys().map_or_else(Vec::new, <[u128]>::to_vec) },
            inserted: Lives { slots: inserted.slots().to_vec(), keys: inserted.keys().map_or_else(|| vec![0; inserted.slots().len()], <[u128]>::to_vec) },
            columns: Vec::new(),
        };
        let churn = delta.deleted.slots().len() + delta.inserted.slots.len();
        if churn >= 256 && churn.saturating_mul(2) >= self.live.len() {
            self.index.take();
        }
        for &slot in delta.deleted.slots() {
            let at = slot as usize;
            if at < self.live.len() && self.live[at] {
                self.live[at] = false;
                if let Some(index) = self.index.get_mut() {
                    index.remove(self.keys[at], slot, &self.keys);
                }
            }
        }
        for (&slot, &key) in delta.inserted.slots.iter().zip(&delta.inserted.keys) {
            let at = slot as usize;
            self.grow(at);
            self.live[at] = true;
            self.keys[at] = key;
            if let Some(index) = self.index.get_mut() {
                index.set(slot, &self.keys);
            }
        }
        let mut seen = vec![false; self.numbers.len() + self.lists.len() + self.texts.len()];
        for written in changes.columns() {
            let column = written.column();
            if written.is_empty() {
                continue;
            }
            if let Some(at) = self.numbers.iter().position(|(kept, _, _)| *kept == column) {
                for (slot, value) in written.values() {
                    let (bits, state) = match cell(value) {
                        Cell::Value(Value::Number(bits)) => (bits, VALUE),
                        Cell::Value(Value::Text(id)) => (u64::from(id), VALUE),
                        Cell::Value(_) => (0, VALUE),
                        Cell::Missing => (0, MISSING),
                        Cell::Unrecorded => (0, UNRECORDED),
                    };
                    let idx = slot as usize;
                    self.grow(idx);
                    let (_, values, states) = &mut self.numbers[at];
                    (values[idx], states[idx]) = (bits, state);
                }
                seen[at] = true;
            } else if let Some(at) = self.lists.iter().position(|(kept, _, _)| *kept == column) {
                let first = matches!(self.lists[at].1, ListValues::First(_));
                if first {
                    for (slot, value) in written.values() {
                        let (item, state) = match cell(value) {
                            Cell::Value(Value::List(bytes)) => kept_first(Cell::Value(bytes)),
                            Cell::Value(_) => kept_first(Cell::Value(&[])),
                            Cell::Missing => kept_first(Cell::Missing),
                            Cell::Unrecorded => kept_first(Cell::Unrecorded),
                        };
                        let idx = slot as usize;
                        self.grow(idx);
                        let (_, ListValues::First(values), states) = &mut self.lists[at] else { unreachable!() };
                        (values[idx], states[idx]) = (item, state);
                    }
                } else {
                    for (slot, value) in written.values() {
                        let (bytes, state) = match cell(value) {
                            Cell::Value(Value::List(bytes)) => kept(Cell::Value(bytes), false),
                            Cell::Value(_) => kept(Cell::Value(&[]), false),
                            Cell::Missing => kept(Cell::Missing, false),
                            Cell::Unrecorded => kept(Cell::Unrecorded, false),
                        };
                        let idx = slot as usize;
                        self.grow(idx);
                        let (_, ListValues::Full(values), states) = &mut self.lists[at] else { unreachable!() };
                        (values[idx], states[idx]) = (bytes, state);
                    }
                }
                seen[self.numbers.len() + at] = true;
            } else if let Some(at) = self.texts.iter().position(|(kept, _, _)| *kept == column) {
                for (slot, value) in written.values() {
                    let (id, state) = match cell(value) {
                        Cell::Value(Value::Text(id)) => named(self.standing.string(id), id),
                        Cell::Value(_) => (0, EMPTY),
                        Cell::Missing => (0, MISSING),
                        Cell::Unrecorded => (0, UNRECORDED),
                    };
                    let idx = slot as usize;
                    self.grow(idx);
                    let (_, values, states) = &mut self.texts[at];
                    (values[idx], states[idx]) = (id, state);
                }
                seen[self.numbers.len() + self.lists.len() + at] = true;
            } else {
                continue;
            }
            let mut slots = written.slots().to_vec();
            slots.extend_from_slice(inserted.slots());
            delta.columns.push(Written { column, slots });
        }
        if !inserted.is_empty() {
            let columns = self.numbers.iter().map(|(column, _, _)| *column).chain(self.lists.iter().map(|(column, _, _)| *column)).chain(self.texts.iter().map(|(column, _, _)| *column));
            for (at, column) in columns.enumerate() {
                if !seen[at] {
                    delta.columns.push(Written { column, slots: inserted.slots().to_vec() });
                }
            }
        }
        if delta.deleted.is_empty() && delta.inserted.is_empty() && delta.columns.is_empty() {
            return None;
        }
        Some(delta)
    }
}

impl Table {
    fn ensure_owned(&mut self) -> &mut OwnedData {
        if matches!(self.backing, Backing::Mirror { .. }) {
            let old = std::mem::take(&mut self.backing);
            let Backing::Mirror { mirror, shape, gap } = old else { unreachable!() };
            self.backing = Backing::Owned(Box::new(OwnedData::from_mirror(&mirror, &shape, gap)));
        }
        let Backing::Owned(owned) = &mut self.backing else { unreachable!() };
        owned
    }

    pub fn has_column(&self, column: usize) -> bool {
        match &self.backing {
            Backing::Mirror { shape, .. } => {
                shape.numbers.contains(&column)
                    || shape.lists.iter().any(|(c, _)| *c == column)
                    || shape.texts.contains(&column)
            }
            Backing::Owned(owned) => {
                owned.numbers.iter().any(|(c, _, _)| *c == column)
                    || owned.lists.iter().any(|(c, _, _)| *c == column)
                    || owned.texts.iter().any(|(c, _, _)| *c == column)
            }
        }
    }

    pub fn touches(&self, changes: &Changes) -> bool {
        !changes.deleted().is_empty()
            || !changes.inserted().is_empty()
            || changes.columns().iter().any(|w| !w.is_empty() && self.has_column(w.column()))
    }

    pub fn is_mirror(&self) -> bool {
        matches!(self.backing, Backing::Mirror { .. })
    }

    pub fn format(&self) -> u16 {
        match &self.backing {
            Backing::Mirror { mirror, .. } => mirror.format(),
            Backing::Owned(owned) => owned.standing.format,
        }
    }

    pub fn from_arc(mirror: Arc<Mirror>, shape: Shape) -> Self {
        Self { backing: Backing::Mirror { mirror, shape, gap: false } }
    }

    pub fn from_mirror(mirror: &Mirror, shape: &Shape) -> Self {
        Self { backing: Backing::Owned(Box::new(OwnedData::from_mirror(mirror, shape, false))) }
    }

    pub fn step(&mut self, changes: &Changes) -> Option<Delta> {
        self.ensure_owned().step(changes)
    }

    pub fn gap(&mut self) {
        match &mut self.backing {
            Backing::Mirror { gap, .. } => *gap = true,
            Backing::Owned(owned) => owned.standing.gap(),
        }
    }

    pub fn not_recorded(&self) -> Option<String> {
        match &self.backing {
            Backing::Mirror { mirror, gap, .. } => {
                let status = if *gap { None } else { mirror.status() };
                not_recorded(mirror.table(), status, mirror.capture(), mirror.reason())
            }
            Backing::Owned(owned) => owned.standing.not_recorded(),
        }
    }

    pub fn slots(&self) -> usize {
        match &self.backing {
            Backing::Mirror { mirror, .. } => mirror.slots(),
            Backing::Owned(owned) => owned.live.len(),
        }
    }

    pub fn rows(&self) -> RowsIter<'_> {
        match &self.backing {
            Backing::Mirror { mirror, .. } => RowsIter::Mirror { words: mirror.live_words(), at: 0, left: 0 },
            Backing::Owned(owned) => RowsIter::Owned(owned.live.iter().enumerate()),
        }
    }

    pub fn live(&self, slot: u32) -> bool {
        match &self.backing {
            Backing::Mirror { mirror, .. } => mirror.live(slot),
            Backing::Owned(owned) => owned.live.get(slot as usize).copied().unwrap_or(false),
        }
    }

    pub fn key(&self, slot: u32) -> Option<u128> {
        match &self.backing {
            Backing::Mirror { mirror, .. } => {
                if (slot as usize) < mirror.slots() {
                    Some(if mirror.live(slot) { mirror.key(slot).unwrap_or(0) } else { 0 })
                } else {
                    None
                }
            }
            Backing::Owned(owned) => owned.keys.get(slot as usize).copied(),
        }
    }

    pub fn slot(&self, key: u128) -> Option<u32> {
        match &self.backing {
            Backing::Mirror { mirror, .. } => mirror.slot(key),
            Backing::Owned(owned) => owned
                .index
                .get_or_init(|| {
                    let rows = owned.live.iter().enumerate().filter(|&(_, &live)| live).map(|(slot, _)| slot as u32);
                    KeyIndex::from_slots(&owned.keys, rows, owned.live.len())
                })
                .find(key, &owned.keys),
        }
    }

    pub fn resolve_number<T: Number>(&self, column: Num<T>) -> ResolvedNumber<'_, T> {
        match &self.backing {
            Backing::Mirror { mirror, shape, .. } => {
                if !shape.numbers.contains(&column.column) {
                    ResolvedNumber::Empty(std::marker::PhantomData)
                } else {
                    ResolvedNumber::Mirror(mirror.resolve(column.column), std::marker::PhantomData)
                }
            }
            Backing::Owned(owned) => match owned.numbers.iter().find(|(held, _, _)| *held == column.column) {
                Some((_, values, states)) => ResolvedNumber::Owned(values, states, std::marker::PhantomData),
                None => ResolvedNumber::Empty(std::marker::PhantomData),
            },
        }
    }

    pub fn number<T: Number>(&self, column: Num<T>, slot: u32) -> Cell<T> {
        match &self.backing {
            Backing::Mirror { mirror, shape, .. } => {
                if !shape.numbers.contains(&column.column) || !mirror.live(slot) {
                    return Cell::Unrecorded;
                }
                mirror.number(column, slot)
            }
            Backing::Owned(owned) => {
                let Some((_, values, states)) = owned.numbers.iter().find(|(held, _, _)| *held == column.column) else { return Cell::Unrecorded };
                let at = slot as usize;
                if at >= values.len() {
                    return Cell::Unrecorded;
                }
                join(T::from_raw(values[at]), states[at])
            }
        }
    }

    pub fn list(&self, column: List, slot: u32) -> Cell<&[u8]> {
        match &self.backing {
            Backing::Mirror { mirror, shape, .. } => {
                let Some(&(_, first)) = shape.lists.iter().find(|(held, _)| *held == column.column) else { return Cell::Unrecorded };
                if !mirror.live(slot) {
                    return Cell::Unrecorded;
                }
                match mirror.list(column, slot) {
                    Cell::Value(bytes) => Cell::Value(if first { &bytes[..bytes.len().min(4)] } else { bytes }),
                    Cell::Missing => Cell::Missing,
                    Cell::Unrecorded => Cell::Unrecorded,
                }
            }
            Backing::Owned(owned) => {
                let Some((_, values, states)) = owned.lists.iter().find(|(held, _, _)| *held == column.column) else { return Cell::Unrecorded };
                let at = slot as usize;
                match values {
                    ListValues::First(v) => {
                        if at >= v.len() {
                            return Cell::Unrecorded;
                        }
                        let (buf, len) = &v[at];
                        join(&buf[..usize::from(*len)], states[at])
                    }
                    ListValues::Full(v) => {
                        if at >= v.len() {
                            return Cell::Unrecorded;
                        }
                        join(&v[at][..], states[at])
                    }
                }
            }
        }
    }

    pub fn named_text(&self, column: Text, slot: u32) -> Result<Cell<&[u8]>, u32> {
        match &self.backing {
            Backing::Mirror { mirror, shape, .. } => {
                if !shape.texts.contains(&column.column) || !mirror.live(slot) {
                    return Ok(Cell::Unrecorded);
                }
                match mirror.text(column, slot) {
                    Cell::Value(id) => match mirror.string(id) {
                        Some(bytes) => Ok(Cell::Value(bytes)),
                        None => Err(id),
                    },
                    Cell::Missing => Ok(Cell::Missing),
                    Cell::Unrecorded => Ok(Cell::Unrecorded),
                }
            }
            Backing::Owned(owned) => {
                let unnamed = owned.texts.iter().find(|(held, _, _)| *held == column.column).and_then(|(_, values, states)| (states.get(slot as usize) == Some(&UNNAMED)).then(|| &values[slot as usize]));
                match unnamed {
                    Some(&id) => Err(id),
                    None => Ok(self.text(column, slot)),
                }
            }
        }
    }


    pub fn text(&self, column: Text, slot: u32) -> Cell<&[u8]> {
        match &self.backing {
            Backing::Mirror { mirror, shape, .. } => {
                if !shape.texts.contains(&column.column) || !mirror.live(slot) {
                    return Cell::Unrecorded;
                }
                match mirror.text(column, slot) {
                    Cell::Value(id) => mirror.string(id).map_or(Cell::Unrecorded, Cell::Value),
                    Cell::Missing => Cell::Missing,
                    Cell::Unrecorded => Cell::Unrecorded,
                }
            }
            Backing::Owned(owned) => {
                let Some((_, values, states)) = owned.texts.iter().find(|(held, _, _)| *held == column.column) else { return Cell::Unrecorded };
                let at = slot as usize;
                if at >= values.len() {
                    return Cell::Unrecorded;
                }
                match states[at] {
                    VALUE => owned.standing.string(values[at]).map_or(Cell::Unrecorded, Cell::Value),
                    EMPTY => Cell::Value(&[]),
                    MISSING => Cell::Missing,
                    _ => Cell::Unrecorded,
                }
            }
        }
    }

    pub fn complete(&self) -> bool {
        self.status() == Some(Status::Complete)
    }

    pub fn status(&self) -> Option<Status> {
        match &self.backing {
            Backing::Mirror { mirror, gap, .. } => if *gap { None } else { mirror.status() },
            Backing::Owned(owned) => owned.standing.status(),
        }
    }

    pub fn head(&self) -> Option<Hour> {
        match &self.backing {
            Backing::Mirror { mirror, .. } => mirror.head(),
            Backing::Owned(owned) => owned.standing.head(),
        }
    }

    pub fn bytes(&self) -> usize {
        match &self.backing {
            Backing::Mirror { mirror, .. } => if Arc::strong_count(mirror) == 1 { mirror.bytes() } else { 0 },
            Backing::Owned(owned) => {
                owned.standing.bytes() + owned.live.capacity() + owned.keys.capacity() * 16 + owned.index.get().map_or(0, KeyIndex::bytes)
                    + owned.numbers.iter().map(|(_, values, states)| values.capacity() * 8 + states.capacity()).sum::<usize>()
                    + owned.lists.iter().map(|(_, values, states)| {
                        let v_bytes = match values {
                            ListValues::First(v) => v.capacity() * std::mem::size_of::<([u8; 4], u8)>(),
                            ListValues::Full(v) => v.capacity() * 16 + v.iter().map(|value| value.len()).sum::<usize>(),
                        };
                        v_bytes + states.capacity()
                    }).sum::<usize>()
                    + owned.texts.iter().map(|(_, values, states)| values.capacity() * 4 + states.capacity()).sum::<usize>()
            }
        }
    }
}

#[derive(Default)]
pub struct Tables {
    tables: Vec<Option<Table>>,
}

impl Tables {
    pub fn from_mirrors(mirrors: &Mirrors, shapes: &[Shape]) -> Self {
        let mut tables = Self::default();
        let max_idx = shapes
            .iter()
            .filter_map(|shape| mirrors.get(shape.table).map(|_| shape.table.index()))
            .max();
        if let Some(max_idx) = max_idx {
            tables.tables.resize_with(max_idx + 1, || None);
        }
        for shape in shapes {
            if let Some(mirror) = mirrors.get_arc(shape.table) {
                tables.tables[shape.table.index()] = Some(Table::from_arc(mirror, shape.clone()));
            }
        }
        tables
    }

    pub fn get(&self, table: TableId) -> Option<&Table> {
        self.tables.get(table.index()).and_then(Option::as_ref)
    }

    pub fn get_mut(&mut self, table: TableId) -> Option<&mut Table> {
        self.tables.get_mut(table.index()).and_then(Option::as_mut)
    }

    pub fn step_parallel(&mut self, step: &playhead::Step) -> Vec<(TableId, Delta)> {
        let mut jobs: Vec<(usize, Table, &Changes, Option<Delta>)> = Vec::new();
        for changes in step.tables() {
            let idx = changes.table();
            if let Some(slot) = self.tables.get_mut(idx)
                && let Some(table) = slot.take()
            {
                jobs.push((idx, table, changes, None));
            }
        }
        if jobs.is_empty() {
            return Vec::new();
        }
        if jobs.len() == 1 {
            let (idx, mut table, changes, _) = jobs.pop().expect("one");
            let delta = table.step(changes);
            self.tables[idx] = Some(table);
            return delta.into_iter().map(|d| (TableId::ALL[idx], d)).collect();
        }
        viewer_runtime::parallel::map_slice_mut(&mut jobs, 1, |_, slice| {
            for (_, table, changes, delta) in slice {
                *delta = table.step(changes);
            }
        });
        let mut out = Vec::with_capacity(jobs.len());
        for (idx, table, _, delta) in jobs {
            self.tables[idx] = Some(table);
            if let Some(delta) = delta {
                out.push((TableId::ALL[idx], delta));
            }
        }
        out
    }

    pub fn release_mirrors(&mut self) {
        for slot in &mut self.tables {
            if slot.as_ref().is_some_and(Table::is_mirror) {
                *slot = None;
            }
        }
    }

    pub fn gap(&mut self) {
        self.tables.iter_mut().flatten().for_each(Table::gap);
    }

    pub fn bytes(&self) -> usize {
        self.tables.iter().flatten().map(Table::bytes).sum()
    }
}

pub fn complete(tables: &Tables, table: TableId) -> Option<&Table> {
    tables.get(table).filter(|table| table.complete())
}

pub trait ListCells {
    fn list_cell(&self, column: List, slot: u32) -> Cell<&[u8]>;
    fn format(&self) -> u16;
}

impl ListCells for Mirror {
    fn list_cell(&self, column: List, slot: u32) -> Cell<&[u8]> {
        self.list(column, slot)
    }

    fn format(&self) -> u16 {
        Mirror::format(self)
    }
}

impl ListCells for Table {
    fn list_cell(&self, column: List, slot: u32) -> Cell<&[u8]> {
        self.list(column, slot)
    }

    fn format(&self) -> u16 {
        Table::format(self)
    }
}

pub fn opaque<T: NativeValue>(rows: &impl ListCells, column: List, slot: u32) -> Result<Recorded<T>, String> {
    let field = match rows.list_cell(column, slot) {
        Cell::Value(bytes) => Field::Opaque(Opaque::Encoded(bytes, rows.format())),
        _ => Field::NotRecorded,
    };
    <Recorded<T> as NativeValue>::from_field(field).map_err(|error| error.to_string())
}

pub fn u32s(table: &Table, column: List, slot: u32) -> impl Iterator<Item = u32> + '_ {
    let bytes = match table.list(column, slot) {
        Cell::Value(bytes) => bytes,
        _ => &[],
    };
    bytes.chunks_exact(4).map(|word| u32::from_le_bytes(word.try_into().expect("four bytes")))
}

#[derive(Default)]
pub struct Lives {
    slots: Vec<u32>,
    keys: Vec<u128>,
}

impl Lives {
    pub fn slots(&self) -> &[u32] {
        &self.slots
    }

    pub fn keys(&self) -> Option<&[u128]> {
        Some(&self.keys)
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }
}

pub struct Written {
    column: usize,
    slots: Vec<u32>,
}

impl Written {
    pub fn column(&self) -> usize {
        self.column
    }

    pub fn slots(&self) -> &[u32] {
        &self.slots
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }
}

pub struct Delta {
    deleted: Lives,
    inserted: Lives,
    columns: Vec<Written>,
}

impl Delta {
    pub fn deleted(&self) -> &Lives {
        &self.deleted
    }

    pub fn inserted(&self) -> &Lives {
        &self.inserted
    }

    pub fn columns(&self) -> &[Written] {
        &self.columns
    }
}

pub trait Keyed {
    fn keyed(&self) -> Vec<(u128, u32)>;
    fn owner_rows(&self, raw: u32) -> Vec<(u32, u32)>;
}

impl Keyed for Mirror {
    fn keyed(&self) -> Vec<(u128, u32)> {
        self.rows().filter_map(|slot| self.key(slot).map(|key| (key, slot))).collect()
    }

    fn owner_rows(&self, raw: u32) -> Vec<(u32, u32)> {
        let mut held: Vec<(u32, u32)> = self
            .rows()
            .filter_map(|slot| {
                let key = self.key(slot)?;
                ((key >> 32) as u32 == raw).then_some((key as u32, slot))
            })
            .collect();
        held.sort_unstable();
        held
    }
}

impl Keyed for Table {
    fn keyed(&self) -> Vec<(u128, u32)> {
        self.rows().filter_map(|slot| self.key(slot).map(|key| (key, slot))).collect()
    }

    fn owner_rows(&self, raw: u32) -> Vec<(u32, u32)> {
        let mut held: Vec<(u32, u32)> = self
            .rows()
            .filter_map(|slot| {
                let key = self.key(slot)?;
                ((key >> 32) as u32 == raw).then_some((key as u32, slot))
            })
            .collect();
        held.sort_unstable();
        held
    }
}

pub fn owner_rows(rows: &impl Keyed, raw: u32) -> Vec<(u32, u32)> {
    rows.owner_rows(raw)
}
