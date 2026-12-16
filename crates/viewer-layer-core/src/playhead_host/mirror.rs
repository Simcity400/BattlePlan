use crate::layers::{List, Num, Number, Text};
use playhead::{
    Rebuild, Rows, State, Step, Wanted,
    changes::{Changes, Raw},
    lane::Lane,
    pages::Pages,
};
use replay_columnar::{manifest::Status, state::Kind, store::{KeyIndex, Value}};
use replay_data::{Hour, rows::TableId, scope::CaptureMode};

fn unnamed(reason: u32) -> Box<str> {
    format!("reason {reason}, whose text the recording did not name here").into()
}
use std::{collections::HashMap, io, sync::{Arc, OnceLock}};

mod at_hour;

pub use at_hour::{Marks, Names, Touched, Visited};
pub(crate) use at_hour::{MirrorTexts, PendingFill};

const ABSENT: u16 = u16::MAX;
pub const UNREAD_REASON: &str = "its recorded reason was not read";

#[cfg(any(test, feature = "test-support"))]
pub mod probe {
    use std::cell::Cell;

    thread_local! {
        static READS: Cell<u64> = const { Cell::new(0) };
    }

    pub fn read() {
        READS.with(|reads| reads.set(reads.get() + 1));
    }

    pub fn reads() -> u64 {
        READS.with(Cell::get)
    }
}

pub type Keys = foldhash::fast::RandomState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell<T> {
    Value(T),
    Missing,
    Unrecorded,
}

impl<T> Cell<T> {
    pub fn value(self) -> Option<T> {
        match self {
            Self::Value(value) => Some(value),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default)]
struct Bits(Vec<u64>);

impl Bits {
    #[inline]
    fn get(&self, slot: usize) -> bool {
        self.0.get(slot / 64).is_some_and(|word| word & (1 << (slot % 64)) != 0)
    }

    #[inline]
    fn set(&mut self, slot: usize, on: bool) {
        let word = slot / 64;
        if word >= self.0.len() {
            if !on {
                return;
            }
            self.0.resize(word + 1, 0);
        }
        if on {
            self.0[word] |= 1 << (slot % 64);
        } else {
            self.0[word] &= !(1 << (slot % 64));
        }
    }

    fn renumber(&mut self, old: &[u32], first: usize) {
        for (new, &from) in old.iter().enumerate().skip(first) {
            let on = self.get(from as usize);
            self.set(new, on);
        }
        self.0.truncate(old.len().div_ceil(64));
        if let Some(last) = self.0.last_mut().filter(|_| old.len() % 64 != 0) {
            *last &= (1 << (old.len() % 64)) - 1;
        }
    }

    fn count(&self) -> usize {
        self.0.iter().map(|word| word.count_ones() as usize).sum()
    }

    fn same(&self, other: &Self) -> bool {
        let (shorter, longer) = if self.0.len() <= other.0.len() { (&self.0, &other.0) } else { (&other.0, &self.0) };
        shorter[..] == longer[..shorter.len()] && longer[shorter.len()..].iter().all(|&word| word == 0)
    }

    fn first_free(&self) -> usize {
        self.0.iter().position(|&word| word != u64::MAX).map_or(self.0.len() * 64, |at| at * 64 + self.0[at].trailing_ones() as usize)
    }

    fn ones(&self) -> impl Iterator<Item = u32> + '_ {
        self.0.iter().enumerate().flat_map(|(at, &word)| {
            let mut left = word;
            std::iter::from_fn(move || {
                (left != 0).then(|| {
                    let bit = left.trailing_zeros();
                    left &= left - 1;
                    at as u32 * 64 + bit
                })
            })
        })
    }

    fn bytes(&self) -> usize {
        self.0.capacity() * 8
    }
}

#[derive(Clone, Debug)]
enum Cells {
    W1(Vec<u8>),
    W2(Vec<u16>),
    W4(Vec<u32>),
    W8(Vec<u64>),
    Lists(Vec<Vec<u8>>),
}

impl Cells {
    fn empty_like(&self) -> Self {
        match self {
            Self::W1(_) => Self::W1(Vec::new()),
            Self::W2(_) => Self::W2(Vec::new()),
            Self::W4(_) => Self::W4(Vec::new()),
            Self::W8(_) => Self::W8(Vec::new()),
            Self::Lists(_) => Self::Lists(Vec::new()),
        }
    }

    fn new(kind: Kind) -> Self {
        match kind {
            Kind::U8 | Kind::I8 | Kind::Bool => Self::W1(Vec::new()),
            Kind::U16 | Kind::I16 => Self::W2(Vec::new()),
            Kind::U32 | Kind::I32 | Kind::OptionalU32 | Kind::OptionalI32 | Kind::Bytes => Self::W4(Vec::new()),
            Kind::U64 | Kind::I64 | Kind::OptionalU64 | Kind::OptionalI64 => Self::W8(Vec::new()),
            Kind::U32List | Kind::U64List | Kind::Opaque => Self::Lists(Vec::new()),
        }
    }

    fn grow(&mut self, slots: usize) {
        match self {
            Self::W1(cells) if cells.len() < slots => cells.resize(slots, 0),
            Self::W2(cells) if cells.len() < slots => cells.resize(slots, 0),
            Self::W4(cells) if cells.len() < slots => cells.resize(slots, 0),
            Self::W8(cells) if cells.len() < slots => cells.resize(slots, 0),
            Self::Lists(cells) if cells.len() < slots => cells.resize_with(slots, Vec::new),
            _ => {}
        }
    }

    #[inline]
    fn put(&mut self, slot: usize, bits: u64) {
        match self {
            Self::W1(cells) => cells[slot] = bits as u8,
            Self::W2(cells) => cells[slot] = bits as u16,
            Self::W4(cells) => cells[slot] = bits as u32,
            Self::W8(cells) => cells[slot] = bits,
            Self::Lists(_) => {}
        }
    }

    #[inline]
    fn raw(&self, slot: usize) -> u64 {
        match self {
            Self::W1(cells) => u64::from(cells[slot]),
            Self::W2(cells) => u64::from(cells[slot]),
            Self::W4(cells) => u64::from(cells[slot]),
            Self::W8(cells) => cells[slot],
            Self::Lists(_) => 0,
        }
    }

    fn mask(&self) -> u64 {
        match self {
            Self::W1(_) => u64::from(u8::MAX),
            Self::W2(_) => u64::from(u16::MAX),
            Self::W4(_) => u64::from(u32::MAX),
            Self::W8(_) | Self::Lists(_) => u64::MAX,
        }
    }

    fn len(&self) -> usize {
        match self {
            Self::W1(cells) => cells.len(),
            Self::W2(cells) => cells.len(),
            Self::W4(cells) => cells.len(),
            Self::W8(cells) => cells.len(),
            Self::Lists(cells) => cells.len(),
        }
    }

    fn renumber(&mut self, old: &[u32], first: usize, lists: &mut usize) {
        fn moved<T: Copy>(cells: &mut Vec<T>, old: &[u32], first: usize) {
            for (new, &from) in old.iter().enumerate().skip(first) {
                cells[new] = cells[from as usize];
            }
            cells.truncate(old.len());
        }
        match self {
            Self::W1(cells) => moved(cells, old, first),
            Self::W2(cells) => moved(cells, old, first),
            Self::W4(cells) => moved(cells, old, first),
            Self::W8(cells) => moved(cells, old, first),
            Self::Lists(cells) => {
                for (new, &from) in old.iter().enumerate().skip(first) {
                    cells.swap(new, from as usize);
                }
                if let Some(dropped) = cells.get(old.len()..) {
                    *lists -= dropped.iter().map(Vec::capacity).sum::<usize>();
                }
                cells.truncate(old.len());
            }
        }
    }

    fn bytes(&self) -> usize {
        match self {
            Self::W1(cells) => cells.capacity(),
            Self::W2(cells) => cells.capacity() * 2,
            Self::W4(cells) => cells.capacity() * 4,
            Self::W8(cells) => cells.capacity() * 8,
            Self::Lists(cells) => cells.capacity() * 24,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Resolved<'m>(Option<&'m Column>);

impl<'m> Resolved<'m> {
    #[inline]
    pub fn bits(&self, slot: u32) -> Cell<u64> {
        #[cfg(any(test, feature = "test-support"))]
        probe::read();
        let Some(held) = self.0 else { return Cell::Unrecorded };
        let slot = slot as usize;
        if slot >= held.cells.len() {
            return Cell::Unrecorded;
        }
        match held.standing(slot) {
            Some(Cell::Missing) => Cell::Missing,
            Some(_) => Cell::Unrecorded,
            None => Cell::Value(held.cells.raw(slot)),
        }
    }

    #[inline]
    pub fn list(&self, slot: u32) -> Cell<&'m [u8]> {
        #[cfg(any(test, feature = "test-support"))]
        probe::read();
        let Some(held) = self.0 else { return Cell::Unrecorded };
        if let Some(standing) = held.standing(slot as usize) {
            return match standing {
                Cell::Missing => Cell::Missing,
                _ => Cell::Unrecorded,
            };
        }
        match &held.cells {
            Cells::Lists(cells) => Cell::Value(cells.get(slot as usize).map_or(&[][..], |cell| &cell[..])),
            _ => Cell::Unrecorded,
        }
    }
}

#[derive(Clone, Debug)]
struct Column {
    index: usize,
    named: bool,
    cells: Cells,
    missing: Option<Bits>,
    unrecorded: Option<Bits>,
    lists: usize,
}

impl Column {
    fn empty_like(&self) -> Self {
        Self { index: self.index, named: self.named, cells: self.cells.empty_like(), missing: None, unrecorded: None, lists: 0 }
    }

    fn new(index: usize, kind: Kind) -> Self {
        Self { index, named: kind == Kind::Bytes, cells: Cells::new(kind), missing: None, unrecorded: None, lists: 0 }
    }

    fn holds(&self, slot: usize, value: &Value<'_>) -> bool {
        if slot >= self.cells.len() {
            return false;
        }
        match (self.standing(slot), value) {
            (Some(Cell::Missing), Value::Missing) | (Some(Cell::Unrecorded), Value::Unrecorded) => true,
            (Some(_), _) | (None, Value::Missing | Value::Unrecorded) => false,
            (None, Value::List(bytes)) => matches!(&self.cells, Cells::Lists(cells) if cells[slot][..] == bytes[..]),
            (None, Value::Number(bits)) => self.cells.raw(slot) == bits & self.cells.mask(),
            (None, Value::Text(id)) => self.cells.raw(slot) == u64::from(*id),
        }
    }

    #[inline]
    fn set(&mut self, slot: usize, value: Value<'_>) {
        let (missing, unrecorded) = match value {
            Value::Number(bits) => {
                self.cells.put(slot, bits);
                (false, false)
            }
            Value::Text(id) => {
                self.cells.put(slot, u64::from(id));
                (false, false)
            }
            Value::List(bytes) => {
                if let Cells::Lists(cells) = &mut self.cells {
                    self.lists -= cells[slot].capacity();
                    cells[slot].clear();
                    cells[slot].extend_from_slice(bytes);
                    self.lists += cells[slot].capacity();
                }
                (false, false)
            }
            Value::Missing => (true, false),
            Value::Unrecorded => (false, true),
        };
        mark(&mut self.missing, slot, missing);
        mark(&mut self.unrecorded, slot, unrecorded);
    }

    fn fill_from(&mut self, source: &replay_columnar::store::ColumnState, live: &[u32]) {
        fn fill_scalars<T>(
            cells: &mut [T],
            source: &replay_columnar::store::ColumnState,
            live: &[u32],
            missing: &mut Option<Bits>,
            unrecorded: &mut Option<Bits>,
            cast: impl Fn(u64) -> T,
        ) {
            for &slot in live {
                match source.value(slot) {
                    Value::Number(bits) => cells[slot as usize] = cast(bits),
                    Value::Text(id) => cells[slot as usize] = cast(u64::from(id)),
                    Value::Missing => mark(missing, slot as usize, true),
                    Value::Unrecorded => mark(unrecorded, slot as usize, true),
                    Value::List(_) => {}
                }
            }
        }
        let Self { cells, missing, unrecorded, lists, .. } = self;
        match cells {
            Cells::W1(cells) => fill_scalars(cells, source, live, missing, unrecorded, |bits| bits as u8),
            Cells::W2(cells) => fill_scalars(cells, source, live, missing, unrecorded, |bits| bits as u16),
            Cells::W4(cells) => fill_scalars(cells, source, live, missing, unrecorded, |bits| bits as u32),
            Cells::W8(cells) => fill_scalars(cells, source, live, missing, unrecorded, |bits| bits),
            Cells::Lists(cells) => {
                for &slot in live {
                    match source.value(slot) {
                        Value::List(bytes) if !bytes.is_empty() => {
                            let cell = &mut cells[slot as usize];
                            cell.extend_from_slice(bytes);
                            *lists += cell.capacity();
                        }
                        Value::Missing => mark(missing, slot as usize, true),
                        Value::Unrecorded => mark(unrecorded, slot as usize, true),
                        Value::List(_) | Value::Number(_) | Value::Text(_) => {}
                    }
                }
            }
        }
    }

    fn write(&mut self, written: &playhead::changes::Written) {
        let slots = written.slots();
        let Self { cells, missing, unrecorded, lists, .. } = self;
        match (cells, written.raw()) {
            (Cells::W1(cells), Raw::Numbers { width, signed, bytes }) => scatter(cells, slots, width, signed, bytes, |bits| bits as u8),
            (Cells::W2(cells), Raw::Numbers { width, signed, bytes }) => scatter(cells, slots, width, signed, bytes, |bits| bits as u16),
            (Cells::W4(cells), Raw::Numbers { width, signed, bytes }) => scatter(cells, slots, width, signed, bytes, |bits| bits as u32),
            (Cells::W4(cells), Raw::Texts { width, bytes }) => scatter(cells, slots, width, false, bytes, |bits| bits as u32),
            (Cells::W8(cells), Raw::Numbers { width, signed, bytes }) => scatter(cells, slots, width, signed, bytes, |bits| bits),
            (Cells::Lists(cells), Raw::Lists { ends, bytes }) => {
                let mut start = 0;
                for (&slot, &end) in slots.iter().zip(ends) {
                    let cell = &mut cells[slot as usize];
                    *lists -= cell.capacity();
                    cell.clear();
                    cell.extend_from_slice(&bytes[start..end as usize]);
                    *lists += cell.capacity();
                    start = end as usize;
                }
            }
            (_, _) => {}
        }
        let (gone, lost) = (written.missing(), written.unrecorded());
        if missing.is_some() || unrecorded.is_some() || !gone.is_empty() || !lost.is_empty() {
            if missing.is_some() || unrecorded.is_some() {
                for &slot in slots {
                    clear(missing, slot as usize);
                    clear(unrecorded, slot as usize);
                }
            }
            for &at in gone {
                mark(missing, slots[at as usize] as usize, true);
            }
            for &at in lost {
                mark(unrecorded, slots[at as usize] as usize, true);
            }
        }
    }

    #[inline]
    fn standing(&self, slot: usize) -> Option<Cell<()>> {
        if self.unrecorded.as_ref().is_some_and(|bits| bits.get(slot)) {
            Some(Cell::Unrecorded)
        } else if self.missing.as_ref().is_some_and(|bits| bits.get(slot)) {
            Some(Cell::Missing)
        } else {
            None
        }
    }

    fn renumber(&mut self, old: &[u32], first: usize) {
        self.cells.renumber(old, first, &mut self.lists);
        for bits in [&mut self.missing, &mut self.unrecorded].into_iter().flatten() {
            bits.renumber(old, first);
        }
    }

    fn bytes(&self) -> usize {
        self.cells.bytes() + self.lists + self.missing.as_ref().map_or(0, Bits::bytes) + self.unrecorded.as_ref().map_or(0, Bits::bytes)
    }
}

#[inline]
fn scatter<T>(cells: &mut [T], slots: &[u32], width: u8, signed: bool, bytes: &[u8], cast: impl Fn(u64) -> T) {
    match (width, signed) {
        (0, _) => slots.iter().for_each(|&slot| cells[slot as usize] = cast(0)),
        (1, false) => slots.iter().zip(bytes).for_each(|(&slot, &byte)| cells[slot as usize] = cast(u64::from(byte))),
        (1, true) => slots.iter().zip(bytes).for_each(|(&slot, &byte)| cells[slot as usize] = cast(byte as i8 as i64 as u64)),
        (2, signed) => slots.iter().zip(bytes.chunks_exact(2)).for_each(|(&slot, held)| {
            let bits = u16::from_le_bytes([held[0], held[1]]);
            cells[slot as usize] = cast(if signed { bits as i16 as i64 as u64 } else { u64::from(bits) });
        }),
        (4, signed) => slots.iter().zip(bytes.chunks_exact(4)).for_each(|(&slot, held)| {
            let bits = u32::from_le_bytes([held[0], held[1], held[2], held[3]]);
            cells[slot as usize] = cast(if signed { bits as i32 as i64 as u64 } else { u64::from(bits) });
        }),
        _ => slots.iter().zip(bytes.chunks_exact(8)).for_each(|(&slot, held)| cells[slot as usize] = cast(u64::from_le_bytes(held.try_into().expect("eight bytes")))),
    }
}

#[inline]
fn clear(bits: &mut Option<Bits>, slot: usize) {
    if let Some(bits) = bits
        && let Some(word) = bits.0.get_mut(slot / 64)
    {
        *word &= !(1 << (slot % 64));
    }
}

#[inline]
fn mark(bits: &mut Option<Bits>, slot: usize, on: bool) {
    match bits {
        Some(bits) => bits.set(slot, on),
        None if on => bits.get_or_insert_with(Bits::default).set(slot, true),
        None => {}
    }
}

#[derive(Clone, Debug)]
pub struct Mirror {
    table: usize,
    columns: Vec<Column>,
    position: Vec<u16>,
    watched: Vec<usize>,
    live: Bits,
    keys: Option<Vec<u128>>,
    index: OnceLock<KeyIndex>,
    text: bool,
    texts: MirrorTexts,
    status: (Status, Option<Hour>),
    reason: Option<(u32, Box<str>)>,
    capture: Option<CaptureMode>,
    format: u16,
    head: Option<Hour>,
    gap: bool,
    refused: u64,
    #[cfg(any(test, feature = "test-support"))]
    moved: u64,
    listed: Option<HashMap<u64, u32, Keys>>,
    rows_from: Option<Hour>,
}

impl Mirror {
    pub(crate) fn clone_for_patch(&self) -> Self {
        Self {
            table: self.table,
            columns: self.columns.clone(),
            position: self.position.clone(),
            watched: self.watched.clone(),
            live: self.live.clone(),
            keys: self.keys.clone(),
            index: OnceLock::new(),
            text: self.text,
            texts: self.texts.clone(),
            status: self.status,
            reason: self.reason.clone(),
            capture: self.capture,
            format: self.format,
            head: self.head,
            gap: self.gap,
            refused: self.refused,
            #[cfg(any(test, feature = "test-support"))]
            moved: self.moved,
            listed: self.listed.clone(),
            rows_from: self.rows_from,
        }
    }

    pub(crate) fn empty_like(&self) -> Self {
        Self {
            table: self.table,
            columns: self.columns.iter().map(Column::empty_like).collect(),
            position: self.position.clone(),
            watched: self.watched.clone(),
            live: Bits::default(),
            keys: self.keys.as_ref().map(|_| Vec::new()),
            index: OnceLock::new(),
            text: self.text,
            texts: MirrorTexts::default(),
            status: (Status::NotRecorded, None),
            reason: None,
            capture: self.capture,
            format: self.format,
            head: None,
            gap: false,
            refused: 0,
            #[cfg(any(test, feature = "test-support"))]
            moved: 0,
            listed: self.listed.as_ref().map(|_| HashMap::default()),
            rows_from: None,
        }
    }

    pub fn rebuild(lane: &Lane, columns: &[usize]) -> Self {
        let cells = lane.cells();
        let kinds: Vec<Kind> = cells.columns().iter().map(|column| column.kind()).collect();
        let mut position = vec![ABSENT; kinds.len()];
        let mut held = Vec::with_capacity(columns.len());
        for &index in columns.iter().filter(|&&index| index < kinds.len()) {
            position[index] = held.len() as u16;
            held.push(Column::new(index, kinds[index]));
        }
        let slots = cells.slots() as usize;
        let live: Vec<u32> = cells.rows().collect();
        let mut keys = lane.keyed().then(|| vec![0; slots]);
        let mut words = cells.live().words().to_vec();
        let wanted_words = slots.div_ceil(64);
        if words.len() < wanted_words {
            words.resize(wanted_words, 0);
        } else if words.len() > wanted_words {
            words.truncate(wanted_words);
        }
        let bits = Bits(words);
        if let Some(keys) = &mut keys {
            for &slot in &live {
                keys[slot as usize] = cells.key(slot).expect("a live row has a key");
            }
        }
        for column in &mut held {
            column.cells.grow(slots);
            let source = cells.column(column.index).expect("a selected column");
            column.fill_from(source, &live);
        }
        let text = held.iter().any(|column| column.named);
        let mut texts = MirrorTexts::default();
        if text {
            for (id, value) in lane.texts().iter() {
                texts.insert(id, value);
            }
        }
        let reason = match lane.status().0 {
            Status::Unavailable { reason } => Some((reason, lane.reason().map_or_else(|| unnamed(reason), |text| String::from_utf8_lossy(text).into()))),
            _ => None,
        };
        let listed = lane.log().map(|_| HashMap::default());
        let watched = lane.declared().0.iter().copied().filter(|&column| position.get(column) == Some(&ABSENT)).collect();
        Self {
            table: lane.table(),
            columns: held,
            position,
            watched,
            live: bits,
            keys,
            index: OnceLock::new(),
            text,
            texts,
            status: lane.status(),
            reason,
            capture: None,
            format: lane.format(),
            head: lane.head(),
            gap: false,
            refused: 0,
            #[cfg(any(test, feature = "test-support"))]
            moved: 0,
            listed,
            rows_from: None,
        }
    }

    fn name(&mut self, id: u32, text: &[u8]) {
        self.texts.insert(id, text);
    }

    pub fn put_listed(&mut self, rows: &Rows) {
        let Some(listed) = &mut self.listed else { return };
        self.index.take();
        listed.reserve(rows.ordinals().len());
        for (place, &ordinal) in rows.ordinals().iter().enumerate() {
            listed.insert(ordinal, place as u32);
            self.live.set(place, true);
            if let Some(keys) = &mut self.keys {
                if keys.len() <= place {
                    keys.resize(place + 1, 0);
                }
                keys[place] = rows.keys()[place];
            }
        }
        for written in rows.columns() {
            let Some(&at) = self.position.get(written.column()).filter(|&&at| at != ABSENT) else { continue };
            let column = &mut self.columns[at as usize];
            column.cells.grow(rows.len());
            for (place, value) in written.values() {
                column.set(place as usize, value);
            }
        }
        if self.text {
            for (id, text) in rows.texts().iter() {
                self.name(id, text);
            }
        }
    }

    fn apply_log(&mut self, changes: &Changes) {
        let (Some(log), Some(listed)) = (changes.log(), &mut self.listed) else { return };
        let mut slots = Vec::with_capacity(log.len());
        for (place, ordinal, _) in log.rows() {
            let slot = self.live.first_free();
            self.live.set(slot, true);
            listed.insert(ordinal, slot as u32);
            slots.push(slot);
            if let (Some(keys), Some(held)) = (&mut self.keys, log.keys()) {
                if keys.len() <= slot {
                    keys.resize(slot + 1, 0);
                }
                keys[slot] = held[place as usize];
                if let Some(index) = self.index.get_mut() {
                    index.set(slot as u32, keys);
                }
            }
        }
        for written in log.columns() {
            let Some(&at) = self.position.get(written.column()).filter(|&&at| at != ABSENT) else { continue };
            let column = &mut self.columns[at as usize];
            if let Some(&most) = slots.iter().max() {
                column.cells.grow(most + 1);
            }
            for (place, value) in written.values() {
                column.set(slots[place as usize], value);
            }
        }
        for run in log.forgotten() {
            for ordinal in run.from..run.to {
                let Some(slot) = listed.remove(&ordinal) else { continue };
                self.live.set(slot as usize, false);
                if let (Some(keys), Some(index)) = (&self.keys, self.index.get_mut())
                    && let Some(&key) = keys.get(slot as usize)
                {
                    index.remove(key, slot, keys);
                }
            }
        }
    }

    pub fn apply(&mut self, changes: &Changes) {
        self.gap = false;
        self.apply_log(changes);
        let deleted = changes.deleted();
        for &slot in deleted.slots() {
            self.live.set(slot as usize, false);
            if let (Some(keys), Some(index)) = (&self.keys, self.index.get_mut())
                && let Some(&key) = keys.get(slot as usize)
            {
                index.remove(key, slot, keys);
            }
        }
        let inserted = changes.inserted();
        for (at, &slot) in inserted.slots().iter().enumerate() {
            self.live.set(slot as usize, true);
            if let Some(keys) = &mut self.keys {
                if keys.len() <= slot as usize {
                    keys.resize(slot as usize + 1, 0);
                }
                let key = inserted.keys().map_or(0, |held| held[at]);
                keys[slot as usize] = key;
                if let Some(index) = self.index.get_mut() {
                    index.set(slot, keys);
                }
            }
        }
        for written in changes.columns() {
            let Some(&at) = self.position.get(written.column()).filter(|&&at| at != ABSENT) else {
                if written.column() >= self.width() && !written.is_empty() {
                    self.refused += 1;
                }
                continue;
            };
            let column = &mut self.columns[at as usize];
            if let Some(&most) = written.slots().iter().max() {
                column.cells.grow(most as usize + 1);
            }
            column.write(written);
        }
        if let Some(old) = changes.renumber() {
            self.renumber(old);
        }
        if self.text {
            for (id, text) in changes.texts().iter() {
                self.name(id, text);
            }
        }
        if let Some(status) = changes.status() {
            self.status = status;
            self.reason = match status.0 {
                Status::Unavailable { reason } => {
                    let named = changes.texts().iter().any(|(id, _)| id == reason) || self.texts.contains_key(&reason);
                    match self.reason.take() {
                        Some(held) if held.0 == reason && !named => Some(held),
                        _ => Some((reason, reason_words(reason, changes, self.texts.get(reason)))),
                    }
                }
                _ => None,
            };
        }
        self.advance_head(changes);
    }

    pub(crate) fn advance_head(&mut self, changes: &Changes) {
        self.head = changes.head().or(self.head);
    }

    fn renumber(&mut self, old: &[u32]) {
        debug_assert!(old.windows(2).all(|pair| pair[0] < pair[1]), "a renumber lists the old slots ascending");
        let first = old.iter().enumerate().position(|(new, &from)| from as usize != new).unwrap_or(old.len());
        #[cfg(any(test, feature = "test-support"))]
        {
            self.moved += (old.len() - first) as u64;
        }
        self.live.renumber(old, first);
        if let Some(keys) = &mut self.keys {
            if keys.len() < old.len() {
                keys.resize(old.len(), 0);
            }
            for (new, &from) in old.iter().enumerate().skip(first) {
                keys[new] = keys.get(from as usize).copied().unwrap_or(0);
            }
            keys.truncate(old.len());
            self.index.take();
        }
        self.columns.iter_mut().for_each(|column| column.renumber(old, first));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn moved(&self) -> u64 {
        self.moved
    }

    pub fn table(&self) -> TableId {
        TableId::ALL[self.table]
    }

    pub fn slots(&self) -> usize {
        self.live.0.len() * 64
    }

    pub fn live_count(&self) -> usize {
        self.live.count()
    }

    pub(crate) fn text_pages_id(&self) -> usize {
        self.texts.first_page_id()
    }

    pub(crate) fn columns_count(&self) -> usize {
        self.columns.len()
    }

    #[inline]
    pub fn live(&self, slot: u32) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        probe::read();
        self.live.get(slot as usize)
    }

    pub(crate) fn live_words(&self) -> &[u64] {
        &self.live.0
    }

    pub fn rows(&self) -> impl Iterator<Item = u32> + '_ {
        #[cfg(any(test, feature = "test-support"))]
        probe::read();
        self.live.ones()
    }

    #[inline]
    pub fn key(&self, slot: u32) -> Option<u128> {
        #[cfg(any(test, feature = "test-support"))]
        probe::read();
        self.keys.as_ref().and_then(|keys| keys.get(slot as usize).copied())
    }

    #[inline]
    pub fn slot(&self, key: u128) -> Option<u32> {
        #[cfg(any(test, feature = "test-support"))]
        probe::read();
        let keys = self.keys.as_ref()?;
        self.index.get_or_init(|| KeyIndex::from_slots(keys, self.live.ones(), self.live.count())).find(key, keys)
    }

    #[inline]
    pub fn number<T: Number>(&self, column: Num<T>, slot: u32) -> Cell<T> {
        debug_assert_eq!(column.table.index(), self.table, "a column of another table");
        match self.raw(column.column, slot) {
            Cell::Value(raw) => Cell::Value(T::from_raw(raw)),
            Cell::Missing => Cell::Missing,
            Cell::Unrecorded => Cell::Unrecorded,
        }
    }

    #[inline]
    pub fn text(&self, column: Text, slot: u32) -> Cell<u32> {
        debug_assert_eq!(column.table.index(), self.table, "a column of another table");
        match self.raw(column.column, slot) {
            Cell::Value(raw) => Cell::Value(raw as u32),
            Cell::Missing => Cell::Missing,
            Cell::Unrecorded => Cell::Unrecorded,
        }
    }

    pub fn string(&self, id: u32) -> Option<&[u8]> {
        self.texts.get(id)
    }

    pub fn list(&self, column: List, slot: u32) -> Cell<&[u8]> {
        debug_assert_eq!(column.table.index(), self.table, "a column of another table");
        self.resolve(column.column).list(slot)
    }

    #[inline]
    pub fn resolve(&self, column: usize) -> Resolved<'_> {
        Resolved(self.column(column))
    }

    #[inline]
    fn raw(&self, column: usize, slot: u32) -> Cell<u64> {
        self.resolve(column).bits(slot)
    }

    #[inline]
    fn column(&self, column: usize) -> Option<&Column> {
        self.position.get(column).filter(|&&at| at != ABSENT).map(|&at| &self.columns[at as usize])
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn owned(&self, column: usize, slot: u32) -> Cell<Vec<u8>> {
        let Some(held) = self.column(column) else { return Cell::Unrecorded };
        match (held.standing(slot as usize), &held.cells) {
            (Some(Cell::Missing), _) => Cell::Missing,
            (Some(_), _) => Cell::Unrecorded,
            (None, Cells::Lists(cells)) => Cell::Value(cells[slot as usize].to_vec()),
            (None, Cells::W1(cells)) => Cell::Value(vec![cells[slot as usize]]),
            (None, Cells::W2(cells)) => Cell::Value(cells[slot as usize].to_le_bytes().to_vec()),
            (None, Cells::W4(cells)) => Cell::Value(cells[slot as usize].to_le_bytes().to_vec()),
            (None, Cells::W8(cells)) => Cell::Value(cells[slot as usize].to_le_bytes().to_vec()),
        }
    }

    pub fn raw_cell(&self, column: usize, slot: u32) -> Option<u64> {
        self.raw(column, slot).value()
    }

    pub fn cell(&self, column: usize, slot: u32) -> Cell<u64> {
        self.raw(column, slot)
    }

    pub fn list_cell(&self, column: usize, slot: u32) -> Cell<&[u8]> {
        self.resolve(column).list(slot)
    }

    pub fn sampled(&self) -> Option<Hour> {
        self.status.1
    }

    pub fn holds(&self, column: usize) -> bool {
        self.column(column).is_some()
    }

    pub(super) fn keyed(&self) -> bool {
        self.keys.is_some()
    }

    pub(super) fn covers(&self, read: &crate::layers::Read) -> bool {
        (!read.keyed || self.keyed()) && read.columns.iter().all(|&column| column >= self.width() || self.holds(column))
            && read.watched.iter().all(|&column| column >= self.width() || self.holds(column) || self.watched.contains(&column))
    }

    pub fn width(&self) -> usize {
        self.position.len()
    }

    pub fn differs(&self, other: &Self, kinds: &[Kind]) -> Option<String> {
        if self.status != other.status {
            return Some(format!("its status reads {:?} against {:?}", self.status, other.status));
        }
        if self.head != other.head {
            return Some(format!("its head stands at {:?} against {:?}", self.head, other.head));
        }
        let (mine, theirs): (Vec<u32>, Vec<u32>) = (self.rows().collect(), other.rows().collect());
        if mine != theirs {
            let differing = mine.iter().zip(&theirs).position(|(mine, theirs)| mine != theirs);
            return Some(format!("it holds {} live rows against {}, differing at place {differing:?}", mine.len(), theirs.len()));
        }
        for &slot in &mine {
            if self.key(slot) != other.key(slot) {
                return Some(format!("slot {slot}'s key reads {:?} against {:?}", self.key(slot), other.key(slot)));
            }
            for held in &other.columns {
                let column = held.index;
                if !self.holds(column) {
                    return Some(format!("it holds no column {column}"));
                }
                if self.cell(column, slot) != other.cell(column, slot) {
                    return Some(format!("slot {slot}'s column {column} reads {:?} against {:?}", self.cell(column, slot), other.cell(column, slot)));
                }
                if self.list_cell(column, slot) != other.list_cell(column, slot) {
                    return Some(format!("slot {slot}'s list column {column} differs"));
                }
                if kinds.get(column) == Some(&Kind::Bytes)
                    && let Cell::Value(id) = self.cell(column, slot)
                    && self.string(id as u32) != other.string(id as u32)
                {
                    return Some(format!("slot {slot}'s column {column} names string {id} {:?} against {:?}", self.string(id as u32).map(String::from_utf8_lossy), other.string(id as u32).map(String::from_utf8_lossy)));
                }
            }
        }
        if self.columns.len() != other.columns.len() {
            return Some(format!("it holds {} columns against {}", self.columns.len(), other.columns.len()));
        }
        None
    }

    fn same_rows(&self, other: &Self) -> bool {
        if (self.head, self.table, self.gap, self.status, self.format, self.capture, self.rows_from) != (other.head, other.table, other.gap, other.status, other.format, other.capture, other.rows_from)
            || self.reason != other.reason
            || self.position != other.position
            || self.watched != other.watched
            || self.listed != other.listed
            || self.keys.is_some() != other.keys.is_some()
            || !self.live.same(&other.live)
        {
            return false;
        }
        if let (Some(mine), Some(theirs)) = (&self.keys, &other.keys)
            && self.live.ones().any(|slot| mine.get(slot as usize) != theirs.get(slot as usize))
        {
            return false;
        }
        self.columns.iter().zip(&other.columns).all(|(mine, theirs)| {
            self.live.ones().all(|slot| {
                let slot = slot as usize;
                if mine.standing(slot) != theirs.standing(slot) {
                    return false;
                }
                if mine.standing(slot).is_some() {
                    return true;
                }
                match (&mine.cells, &theirs.cells) {
                    (Cells::Lists(held), Cells::Lists(rebuilt)) => held.get(slot).map_or(&[][..], Vec::as_slice) == rebuilt.get(slot).map_or(&[][..], Vec::as_slice),
                    (Cells::Lists(_), _) | (_, Cells::Lists(_)) => false,
                    _ if slot >= mine.cells.len() || slot >= theirs.cells.len() => slot >= mine.cells.len() && slot >= theirs.cells.len(),
                    _ => {
                        let id = mine.cells.raw(slot);
                        id == theirs.cells.raw(slot) && (!mine.named || self.string(id as u32) == other.string(id as u32))
                    }
                }
            })
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn differs_by_key(&self, other: &Self, kinds: &[Kind]) -> Option<String> {
        let standing = |mirror: &Self| mirror.status().map(|status| if let Status::Unavailable { .. } = status { Status::Unavailable { reason: 0 } } else { status });
        if standing(self) != standing(other) || self.reason() != other.reason() {
            return Some(format!("its standing reads {:?} {:?} against {:?} {:?}", self.status(), self.reason(), other.status(), other.reason()));
        }
        if !matches!(self.status(), Some(Status::Complete | Status::Truncated { .. })) {
            return None;
        }
        let keyed = |mirror: &Self| -> Result<std::collections::BTreeMap<u128, u32>, String> {
            mirror.rows().map(|slot| mirror.key(slot).map(|key| (key, slot)).ok_or_else(|| format!("live slot {slot} has no key"))).collect()
        };
        let (mine, theirs) = match (keyed(self), keyed(other)) {
            (Ok(mine), Ok(theirs)) => (mine, theirs),
            (Err(why), _) | (_, Err(why)) => return Some(why),
        };
        if mine.keys().ne(theirs.keys()) {
            return Some(format!("it holds live keys {:?} against {:?}", mine.keys().collect::<Vec<_>>(), theirs.keys().collect::<Vec<_>>()));
        }
        for (key, (&slot, &held)) in mine.keys().zip(mine.values().zip(theirs.values())) {
            for column in other.columns.iter().map(|column| column.index) {
                if !self.holds(column) {
                    return Some(format!("it holds no column {column}"));
                }
                let kind = kinds.get(column).copied();
                let differs = match kind {
                    Some(Kind::U32List | Kind::U64List | Kind::Opaque) => self.list_cell(column, slot) != other.list_cell(column, held),
                    Some(Kind::Bytes) => match (self.cell(column, slot), other.cell(column, held)) {
                        (Cell::Value(mine), Cell::Value(theirs)) => self.string(mine as u32) != other.string(theirs as u32),
                        (mine, theirs) => mine != theirs,
                    },
                    _ => self.cell(column, slot) != other.cell(column, held),
                };
                if differs {
                    return Some(format!("key {key} column {column} reads {:?} against {:?}", self.owned(column, slot), other.owned(column, held)));
                }
            }
        }
        None
    }

    pub fn status(&self) -> Option<Status> {
        (!self.gap).then_some(self.status.0)
    }

    pub fn complete(&self) -> bool {
        self.status() == Some(Status::Complete)
    }

    pub fn not_recorded(&self) -> Option<String> {
        not_recorded(self.table(), self.status(), self.capture, self.reason())
    }

    pub fn standing(&self) -> ((Status, Option<Hour>), bool, Option<(u32, &str)>) {
        (self.status, self.gap, self.reason.as_ref().map(|(id, text)| (*id, &**text)))
    }

    pub(crate) fn strings(&self) -> Option<MirrorTexts> {
        self.text.then(|| self.texts.clone())
    }
}

pub fn reason_words(reason: u32, changes: &Changes, held: Option<&[u8]>) -> Box<str> {
    let named = changes.texts().iter().find(|&(id, _)| id == reason).map(|(_, text)| String::from_utf8_lossy(text).into());
    named.or_else(|| held.map(|text| String::from_utf8_lossy(text).into())).unwrap_or_else(|| unnamed(reason))
}

pub fn not_recorded(table: TableId, status: Option<Status>, capture: Option<CaptureMode>, reason: Option<&str>) -> Option<String> {
    match status {
        Some(Status::Complete) => None,
        None => Some(format!("{table:?} is not recorded here: a gap in the recording")),
        Some(Status::NotRecorded) => Some(match capture {
            Some(mode) => format!("{table:?} is not recorded in a {mode} recording"),
            None => format!("{table:?} is not recorded at this hour"),
        }),
        Some(Status::Truncated { missing }) => Some(format!("{table:?} is truncated ({missing} missing rows)")),
        Some(Status::Unavailable { .. }) => Some(format!("{table:?} is unavailable: {}", reason.unwrap_or_default())),
    }
}

impl Mirror {
    pub fn reason(&self) -> Option<&str> {
        self.reason.as_ref().map(|(_, text)| &**text)
    }

    pub fn format(&self) -> u16 {
        self.format
    }

    pub fn capture(&self) -> Option<CaptureMode> {
        self.capture
    }

    pub fn set_capture(&mut self, capture: Option<CaptureMode>) {
        self.capture = capture;
    }

    pub fn in_gap(&self) -> bool {
        self.gap
    }

    pub fn standing_in(&self) -> Option<Hour> {
        self.rows_from.filter(|&from| self.head != Some(from))
    }

    pub fn head(&self) -> Option<Hour> {
        self.head
    }

    pub fn refused(&self) -> u64 {
        self.refused
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn bytes_walked(&self) -> usize {
        let columns: usize = self
            .columns
            .iter()
            .map(|column| {
                let cells = match &column.cells {
                    Cells::Lists(cells) => cells.capacity() * 24 + cells.iter().map(Vec::capacity).sum::<usize>(),
                    held => held.bytes(),
                };
                cells + column.missing.as_ref().map_or(0, Bits::bytes) + column.unrecorded.as_ref().map_or(0, Bits::bytes)
            })
            .sum();
        self.live.bytes()
            + self.keys.as_ref().map_or(0, |keys| keys.capacity() * 16)
            + self.index.get().map_or(0, KeyIndex::bytes)
            + columns
            + self.position.capacity() * 2
            + self.watched.capacity() * size_of::<usize>()
            + self.texts.bytes_walked()
            + self.listed.as_ref().map_or(0, |listed| listed.capacity() * 16)
    }

    pub fn bytes(&self) -> usize {
        self.live.bytes()
            + self.keys.as_ref().map_or(0, |keys| keys.capacity() * 16)
            + self.index.get().map_or(0, KeyIndex::bytes)
            + self.columns.iter().map(Column::bytes).sum::<usize>()
            + self.position.capacity() * 2
            + self.texts.bytes()
            + self.listed.as_ref().map_or(0, |listed| listed.capacity() * 16)
    }
}

pub trait Notes {
    fn gap(&mut self);
    fn applied(&mut self, table: usize, changes: &Changes, moved: bool);
    fn awake(&self, table: usize) -> bool;
}

impl Notes for () {
    fn gap(&mut self) {}
    fn applied(&mut self, _table: usize, _changes: &Changes, _moved: bool) {}
    fn awake(&self, _table: usize) -> bool {
        true
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Split {
    pub awake_ns: u64,
    pub awake_sets: u64,
    pub asleep_ns: u64,
    pub asleep_sets: u64,
    pub asleep_cells: u64,
    pub asleep_rows: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Mirrors {
    tables: Vec<Option<Arc<Mirror>>>,
    epoch: u64,
}

impl Mirrors {
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    pub(crate) fn set_epoch(&mut self, epoch: u64) {
        self.epoch = epoch;
    }

    pub fn get(&self, table: TableId) -> Option<&Mirror> {
        self.tables.get(table.index()).and_then(Option::as_deref)
    }

    pub fn get_arc(&self, table: TableId) -> Option<Arc<Mirror>> {
        self.tables.get(table.index()).and_then(|slot| slot.as_ref().map(Arc::clone))
    }

    pub(crate) fn get_mut(&mut self, table: TableId) -> Option<&mut Mirror> {
        self.tables.get_mut(table.index()).and_then(|slot| slot.as_mut().map(Arc::make_mut))
    }

    pub fn insert_arc(&mut self, mirror: Arc<Mirror>) -> Option<Arc<Mirror>> {
        let at = mirror.table;
        if self.tables.len() <= at {
            self.tables.resize_with(at + 1, || None);
        }
        self.tables[at].replace(mirror)
    }

    pub fn insert(&mut self, mirror: Box<Mirror>) -> Option<Box<Mirror>> {
        let at = mirror.table;
        if self.tables.len() <= at {
            self.tables.resize_with(at + 1, || None);
        }
        self.tables[at]
            .replace(Arc::from(*mirror))
            .and_then(|prev| Arc::try_unwrap(prev).ok().map(Box::new))
    }

    pub(crate) fn reseat(&mut self, rebuilt: Box<Mirror>) -> (bool, Option<Box<Mirror>>) {
        match self.tables.get(rebuilt.table).and_then(Option::as_deref) {
            Some(held) if held.same_rows(&rebuilt) => (false, Some(rebuilt)),
            _ => (true, self.insert(rebuilt)),
        }
    }

    pub fn remove(&mut self, table: usize) -> Option<Box<Mirror>> {
        self.tables
            .get_mut(table)
            .and_then(Option::take)
            .map(|prev| Box::new(Arc::try_unwrap(prev).unwrap_or_else(|shared| (*shared).clone())))
    }

    pub fn drop_table(&mut self, table: usize) -> Option<Box<Mirror>> {
        self.tables
            .get_mut(table)
            .and_then(Option::take)
            .and_then(|prev| Arc::try_unwrap(prev).ok().map(Box::new))
    }

    pub(crate) fn take_for_fill(&mut self, table: usize) -> Option<Box<Mirror>> {
        self.take_for_fill_with(table, |_| false)
    }

    pub(crate) fn take_for_fill_with(&mut self, table: usize, can_patch: impl FnOnce(&Mirror) -> bool) -> Option<Box<Mirror>> {
        self.take_for_fill_with_prev(table, can_patch).map(|(mirror, _)| mirror)
    }

    pub(crate) fn take_for_fill_with_prev(
        &mut self,
        table: usize,
        can_patch: impl FnOnce(&Mirror) -> bool,
    ) -> Option<(Box<Mirror>, Option<Arc<Mirror>>)> {
        self.tables
            .get_mut(table)
            .and_then(Option::take)
            .map(|prev| match Arc::try_unwrap(prev) {
                Ok(owned) => (Box::new(owned), None),
                Err(shared) => {
                    if can_patch(&shared) {
                        (Box::new(shared.clone_for_patch()), None)
                    } else {
                        (Box::new(shared.empty_like()), Some(shared))
                    }
                }
            })
    }

    pub fn apply(&mut self, step: &Step) {
        self.applying(step, &[], None, &mut ());
    }

    pub fn apply_timed(&mut self, step: &Step, kept: &[usize], spent: &mut Vec<(u64, u64)>, split: &mut Split, notes: &mut dyn Notes) {
        self.applying(step, kept, Some((spent, split)), notes);
    }

    pub(crate) fn apply_noted(&mut self, step: &Step, notes: &mut dyn Notes) {
        self.applying(step, &[], None, notes);
    }

    fn applying(&mut self, step: &Step, kept: &[usize], mut spent: Option<(&mut Vec<(u64, u64)>, &mut Split)>, notes: &mut dyn Notes) {
        self.epoch = step.epoch();
        if step.gap() {
            self.tables.iter_mut().flatten().for_each(|mirror| Arc::make_mut(mirror).gap = true);
            notes.gap();
            return;
        }
        let mut mark = replay_frame::cpu::thread_cycles();
        for changes in step.tables().iter().filter(|changes| !kept.contains(&changes.table())) {
            if let Some(Some(mirror_arc)) = self.tables.get_mut(changes.table()) {
                let mirror = Arc::make_mut(mirror_arc);
                let started = std::time::Instant::now();
                let before = (mirror.status(), mirror.gap, changes.status().and_then(|_| mirror.reason.clone()));
                let awake = notes.awake(changes.table());
                mirror.apply(changes);
                let moved = before != (mirror.status(), false, changes.status().and_then(|_| mirror.reason.clone()));
                notes.applied(changes.table(), changes, moved);
                if let Some((spent, split)) = spent.as_mut() {
                    if spent.len() <= changes.table() {
                        spent.resize(changes.table() + 1, (0, 0));
                    }
                    let now = replay_frame::cpu::thread_cycles();
                    let took = started.elapsed().as_nanos() as u64;
                    let held = &mut spent[changes.table()];
                    held.0 += took;
                    held.1 += replay_frame::cpu::cycles_between(std::mem::replace(&mut mark, now), now);
                    if awake {
                        (split.awake_ns, split.awake_sets) = (split.awake_ns + took, split.awake_sets + 1);
                    } else {
                        (split.asleep_ns, split.asleep_sets) = (split.asleep_ns + took, split.asleep_sets + 1);
                        split.asleep_cells += changes.columns().iter().map(|written| written.slots().len() as u64).sum::<u64>();
                        split.asleep_rows += (changes.inserted().slots().len() + changes.deleted().slots().len()) as u64;
                    }
                }
            }
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Mirror> + '_ {
        self.tables.iter().flatten().map(|mirror| &**mirror)
    }

}

pub fn rebuild(pages: Arc<dyn Pages>) -> Rebuild {
    Arc::new(move |lane: &Lane, columns: &[usize]| -> io::Result<State> {
        let mut mirror = Mirror::rebuild(lane, columns);
        if let Some(log) = lane.log() {
            let wanted = Wanted { run: lane.run(), table: lane.table(), ordinals: log.live().ones().collect(), columns: columns.to_vec() };
            mirror.put_listed(&playhead::lane::log::rows(&*pages, &wanted)?);
        }
        let bytes = mirror.bytes();
        Ok(State::new(mirror, bytes))
    })
}
