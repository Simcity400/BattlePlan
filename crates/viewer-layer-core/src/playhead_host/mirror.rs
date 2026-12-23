use crate::layers::{List, Num, Number, Text};
use playhead::{
    Step,
    changes::{Changes, Raw},
};
use replay_columnar::{manifest::Status, state::Kind, store::{KeyIndex, Value}};
use replay_data::{Hour, rows::TableId, scope::CaptureMode};

fn unnamed(reason: u32) -> Box<str> {
    format!("reason {reason}, whose text the recording did not name here").into()
}
use std::sync::{Arc, OnceLock};

mod at_hour;

pub use at_hour::{Marks, Names, Touched, Visited};
pub(crate) use at_hour::{MirrorTexts, PendingFill};

const ABSENT: u16 = u16::MAX;
pub const UNREAD_REASON: &str = "its recorded reason was not read";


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
    keymap: Option<recording::KeyMapRef>,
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
            keymap: self.keymap.clone(),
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
            keymap: None,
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
            rows_from: None,
        }
    }

    fn name(&mut self, id: u32, text: &[u8]) {
        self.texts.insert(id, text);
    }

    pub(crate) fn apply_returning_moved(&mut self, changes: &Changes) -> bool {
        let before = (self.status(), self.gap, changes.status().and_then(|_| self.reason.clone()));
        self.apply(changes);
        before != (self.status(), false, changes.status().and_then(|_| self.reason.clone()))
    }

    pub fn apply(&mut self, changes: &Changes) {
        self.gap = false;
        let deleted = changes.deleted();
        let inserted = changes.inserted();
        let churn = deleted.slots().len() + inserted.slots().len();
        if churn >= 256 && churn.saturating_mul(2) >= self.keys.as_ref().map_or(0, Vec::len) {
            self.index.take();
        }
        for &slot in deleted.slots() {
            self.live.set(slot as usize, false);
            if let (Some(keys), Some(index)) = (&self.keys, self.index.get_mut())
                && let Some(&key) = keys.get(slot as usize)
            {
                index.remove(key, slot, keys);
            }
        }
        for (at, &slot) in inserted.slots().iter().enumerate() {
            self.live.set(slot as usize, true);
            if let Some(keys) = &mut self.keys {
                if keys.len() <= slot as usize {
                    keys.resize(slot as usize + 1, 0);
                }
                let key = inserted.keys().map_or(0, |held| held[at]);
                keys[slot as usize] = key;
                if self.keymap.as_ref().is_some_and(|km| km.key(slot) != Some(key)) {
                    self.keymap = None;
                }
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
        self.live.renumber(old, first);
        if let Some(keys) = &mut self.keys {
            if keys.len() < old.len() {
                keys.resize(old.len(), 0);
            }
            for (new, &from) in old.iter().enumerate().skip(first) {
                keys[new] = keys.get(from as usize).copied().unwrap_or(0);
            }
            keys.truncate(old.len());
            self.keymap = None;
            self.index.take();
        }
        self.columns.iter_mut().for_each(|column| column.renumber(old, first));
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
        self.live.get(slot as usize)
    }

    pub(crate) fn live_words(&self) -> &[u64] {
        &self.live.0
    }

    pub fn rows(&self) -> impl Iterator<Item = u32> + '_ {
        self.live.ones()
    }

    #[inline]
    pub fn key(&self, slot: u32) -> Option<u128> {
        self.keys.as_ref().and_then(|keys| keys.get(slot as usize).copied())
    }

    #[inline]
    pub fn slot(&self, key: u128) -> Option<u32> {
        if let Some(km) = &self.keymap {
            if self.keys.is_some() {
                let ord = km.ordinal(key)?;
                return self.live.get(ord as usize).then_some(ord);
            }
            return None;
        }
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

pub(crate) fn reason_words(reason: u32, changes: &Changes, held: Option<&[u8]>) -> Box<str> {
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


    pub fn bytes(&self) -> usize {
        self.live.bytes()
            + self.keys.as_ref().map_or(0, |keys| keys.capacity() * 16)
            + self.index.get().map_or(0, KeyIndex::bytes)
            + self.columns.iter().map(Column::bytes).sum::<usize>()
            + self.position.capacity() * 2
            + self.texts.bytes()
    }
}

pub trait Notes {
    fn gap(&mut self);
    fn applied(&mut self, table: usize, changes: &Changes, moved: bool);
}

impl Notes for () {
    fn gap(&mut self) {}
    fn applied(&mut self, _table: usize, _changes: &Changes, _moved: bool) {}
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

    pub fn remove(&mut self, table: usize) -> Option<Box<Mirror>> {
        self.tables
            .get_mut(table)
            .and_then(Option::take)
            .map(|prev| Box::new(Arc::try_unwrap(prev).unwrap_or_else(|shared| (*shared).clone())))
    }

    pub(crate) fn take_arc(&mut self, table: usize) -> Option<Arc<Mirror>> {
        self.tables.get_mut(table).and_then(Option::take)
    }

    pub(crate) fn drop_table(&mut self, table: usize) -> Option<Box<Mirror>> {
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
        self.apply_noted(step, &mut ());
    }

    pub(crate) fn apply_noted(&mut self, step: &Step, notes: &mut dyn Notes) {
        self.apply_noted_preapplied(step, &[], notes);
    }

    pub(crate) fn apply_noted_preapplied(&mut self, step: &Step, preapplied: &[Option<bool>], notes: &mut dyn Notes) {
        self.epoch = step.epoch();
        if step.gap() {
            self.tables.iter_mut().flatten().for_each(|mirror| Arc::make_mut(mirror).gap = true);
            notes.gap();
            return;
        }
        for changes in step.tables() {
            let idx = changes.table();
            if let Some(Some(moved)) = preapplied.get(idx).copied() {
                notes.applied(idx, changes, moved);
                continue;
            }
            if let Some(Some(mirror_arc)) = self.tables.get_mut(idx) {
                let mirror = Arc::make_mut(mirror_arc);
                let moved = mirror.apply_returning_moved(changes);
                notes.applied(idx, changes, moved);
            }
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Mirror> + '_ {
        self.tables.iter().flatten().map(|mirror| &**mirror)
    }

}
