
use crate::invalid;
use replay_columnar::{manifest::Status, state::Kind, store::Value};
use replay_data::Hour;
use std::{io, ops::Range};

pub type Ordinal = u64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Form {
    #[default]
    Number,
    Text,
    List,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Raw<'a> {
    Numbers { width: u8, signed: bool, bytes: &'a [u8] },
    Texts { width: u8, bytes: &'a [u8] },
    Lists { ends: &'a [u32], bytes: &'a [u8] },
}

#[derive(Clone, Debug, Default)]
pub struct Written {
    pub(crate) column: usize,
    pub(crate) form: Form,
    pub(crate) slots: Vec<u32>,
    pub(crate) width: u8,
    pub(crate) signed: bool,
    pub(crate) numbers: Vec<u8>,
    pub(crate) ends: Vec<u32>,
    pub(crate) bytes: Vec<u8>,
    pub(crate) missing: Vec<u32>,
    pub(crate) unrecorded: Vec<u32>,
}

impl Written {
    pub fn made(column: usize, kind: Kind) -> Self {
        let form = match kind {
            Kind::Bytes => Form::Text,
            Kind::U32List | Kind::U64List | Kind::Opaque => Form::List,
            _ => Form::Number,
        };
        Self { column, form, width: if form == Form::List { 0 } else { 8 }, ..Self::default() }
    }

    pub fn put(&mut self, slot: u32, value: Value<'_>) -> io::Result<()> {
        self.push(slot, value)
    }

    pub fn column(&self) -> usize {
        self.column
    }

    pub fn list(&self) -> bool {
        self.form == Form::List
    }

    pub fn slots(&self) -> &[u32] {
        &self.slots
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn raw(&self) -> Raw<'_> {
        match self.form {
            Form::Number => Raw::Numbers { width: self.width, signed: self.signed, bytes: &self.numbers },
            Form::Text => Raw::Texts { width: self.width, bytes: &self.numbers },
            Form::List => Raw::Lists { ends: &self.ends, bytes: &self.bytes },
        }
    }

    pub fn missing(&self) -> &[u32] {
        &self.missing
    }

    pub fn unrecorded(&self) -> &[u32] {
        &self.unrecorded
    }

    pub fn value(&self, index: usize) -> Value<'_> {
        let at = index as u32;
        if self.unrecorded.binary_search(&at).is_ok() {
            Value::Unrecorded
        } else if self.missing.binary_search(&at).is_ok() {
            Value::Missing
        } else {
            self.held(index)
        }
    }

    pub fn values(&self) -> impl Iterator<Item = (u32, Value<'_>)> + '_ {
        let (mut missing, mut unrecorded) = (0, 0);
        self.slots.iter().enumerate().map(move |(index, &slot)| {
            let at = index as u32;
            if self.unrecorded.get(unrecorded) == Some(&at) {
                unrecorded += 1;
                return (slot, Value::Unrecorded);
            }
            if self.missing.get(missing) == Some(&at) {
                missing += 1;
                return (slot, Value::Missing);
            }
            (slot, self.held(index))
        })
    }

    pub fn each(&self, mut each: impl FnMut(u32, Value<'_>)) {
        if !self.missing.is_empty() || !self.unrecorded.is_empty() {
            self.values().for_each(|(slot, value)| each(slot, value));
            return;
        }
        let slots = &self.slots;
        let number = |bits: u64| if self.form == Form::Text { Value::Text(bits as u32) } else { Value::Number(bits) };
        match (self.form, self.width, self.signed) {
            (Form::List, ..) => {
                let mut start = 0;
                for (&slot, &end) in slots.iter().zip(&self.ends) {
                    each(slot, Value::List(&self.bytes[start..end as usize]));
                    start = end as usize;
                }
            }
            (_, 0, _) => slots.iter().for_each(|&slot| each(slot, number(0))),
            (_, 1, false) => slots.iter().zip(&self.numbers).for_each(|(&slot, &byte)| each(slot, number(u64::from(byte)))),
            (_, 1, true) => slots.iter().zip(&self.numbers).for_each(|(&slot, &byte)| each(slot, number(byte as i8 as i64 as u64))),
            (_, 2, signed) => slots.iter().zip(self.numbers.chunks_exact(2)).for_each(|(&slot, held)| {
                let bits = u16::from_le_bytes([held[0], held[1]]);
                each(slot, number(if signed { bits as i16 as i64 as u64 } else { u64::from(bits) }));
            }),
            (_, 4, signed) => slots.iter().zip(self.numbers.chunks_exact(4)).for_each(|(&slot, held)| {
                let bits = u32::from_le_bytes(held.try_into().expect("four bytes"));
                each(slot, number(if signed { bits as i32 as i64 as u64 } else { u64::from(bits) }));
            }),
            _ => slots.iter().zip(self.numbers.chunks_exact(8)).for_each(|(&slot, held)| each(slot, number(u64::from_le_bytes(held.try_into().expect("eight bytes"))))),
        }
    }

    #[inline]
    fn held(&self, index: usize) -> Value<'_> {
        match self.form {
            Form::List => {
                let start = if index == 0 { 0 } else { self.ends[index - 1] as usize };
                Value::List(&self.bytes[start..self.ends[index] as usize])
            }
            Form::Text => Value::Text(self.number(index) as u32),
            Form::Number => Value::Number(self.number(index)),
        }
    }

    #[inline]
    fn number(&self, index: usize) -> u64 {
        let width = self.width as usize;
        let bytes = &self.numbers[index * width..index * width + width];
        match width {
            0 => 0,
            1 if self.signed => bytes[0] as i8 as i64 as u64,
            1 => u64::from(bytes[0]),
            2 if self.signed => i16::from_le_bytes([bytes[0], bytes[1]]) as i64 as u64,
            2 => u64::from(u16::from_le_bytes([bytes[0], bytes[1]])),
            4 if self.signed => i32::from_le_bytes(bytes.try_into().expect("four bytes")) as i64 as u64,
            4 => u64::from(u32::from_le_bytes(bytes.try_into().expect("four bytes"))),
            _ => u64::from_le_bytes(bytes.try_into().expect("eight bytes")),
        }
    }

    pub(crate) fn push(&mut self, slot: u32, value: Value<'_>) -> io::Result<()> {
        let index = self.slots.len() as u32;
        self.slots.push(slot);
        let bits = match value {
            Value::Unrecorded => {
                self.unrecorded.push(index);
                0
            }
            Value::Missing => {
                self.missing.push(index);
                0
            }
            Value::Number(bits) => bits,
            Value::Text(id) => u64::from(id),
            Value::List(bytes) => {
                self.bytes.extend_from_slice(bytes);
                0
            }
        };
        if self.form == Form::List {
            self.ends.push(u32::try_from(self.bytes.len()).map_err(|_| invalid("A step's list cells of one column pass 4 GiB"))?);
        } else {
            self.numbers.extend_from_slice(&bits.to_le_bytes()[..self.width as usize]);
        }
        Ok(())
    }

    fn clear(&mut self) {
        self.slots.clear();
        self.numbers.clear();
        self.ends.clear();
        self.bytes.clear();
        self.missing.clear();
        self.unrecorded.clear();
    }


    fn payload(&self) -> usize {
        (self.slots.len() + self.ends.len() + self.missing.len() + self.unrecorded.len()) * 4 + self.numbers.len() + self.bytes.len()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Lives {
    pub(crate) hours: Vec<Hour>,
    pub(crate) slots: Vec<u32>,
    pub(crate) keys: Vec<u128>,
    pub(crate) keyed: bool,
}

impl Lives {
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn slots(&self) -> &[u32] {
        &self.slots
    }

    pub fn hours(&self) -> &[Hour] {
        &self.hours
    }

    pub fn keys(&self) -> Option<&[u128]> {
        self.keyed.then_some(self.keys.as_slice())
    }

    pub(crate) fn push(&mut self, hour: Hour, slot: u32, key: u128) {
        self.hours.push(hour);
        self.slots.push(slot);
        if self.keyed {
            self.keys.push(key);
        }
    }

    fn clear(&mut self, keyed: bool) {
        self.hours.clear();
        self.slots.clear();
        self.keys.clear();
        self.keyed = keyed;
    }

}

#[derive(Clone, Debug, Default)]
pub struct Texts {
    pub(crate) ids: Vec<u32>,
    pub(crate) ends: Vec<u32>,
    pub(crate) bytes: Vec<u8>,
}

impl Texts {
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (u32, &[u8])> + '_ {
        self.ids.iter().enumerate().map(|(at, &id)| {
            let start = if at == 0 { 0 } else { self.ends[at - 1] as usize };
            (id, &self.bytes[start..self.ends[at] as usize])
        })
    }

    pub(crate) fn push(&mut self, id: u32, text: &[u8]) {
        self.bytes.extend_from_slice(text);
        self.ids.push(id);
        self.ends.push(self.bytes.len() as u32);
    }

    pub(crate) fn clear(&mut self) {
        self.ids.clear();
        self.ends.clear();
        self.bytes.clear();
    }

}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Forgotten {
    pub hour: Hour,
    pub from: Ordinal,
    pub to: Ordinal,
}

#[derive(Clone, Debug, Default)]
pub struct Logged {
    pub(crate) run: usize,
    pub(crate) first: Ordinal,
    pub(crate) hours: Vec<Hour>,
    pub(crate) keys: Vec<u128>,
    pub(crate) keyed: bool,
    pub(crate) columns: Vec<Written>,
    pub(crate) forgotten: Vec<Forgotten>,
    pub(crate) count: Ordinal,
    pub(crate) listed: u64,
}

impl Logged {
    pub fn run(&self) -> usize {
        self.run
    }

    pub fn appended(&self) -> Range<Ordinal> {
        self.first..self.first + self.hours.len() as Ordinal
    }

    pub fn len(&self) -> usize {
        self.hours.len()
    }

    pub fn is_empty(&self) -> bool {
        self.hours.is_empty()
    }

    pub fn hours(&self) -> &[Hour] {
        &self.hours
    }

    pub fn keys(&self) -> Option<&[u128]> {
        self.keyed.then_some(self.keys.as_slice())
    }

    pub fn columns(&self) -> &[Written] {
        &self.columns
    }

    pub fn column(&self, column: usize) -> Option<&Written> {
        self.columns.iter().find(|written| written.column == column)
    }

    pub fn rows(&self) -> impl Iterator<Item = (u32, Ordinal, Hour)> + '_ {
        self.hours.iter().enumerate().map(|(place, &hour)| (place as u32, self.first + place as Ordinal, hour))
    }

    pub fn forgotten(&self) -> &[Forgotten] {
        &self.forgotten
    }

    pub fn count(&self) -> Ordinal {
        self.count
    }

    pub fn listed(&self) -> u64 {
        self.listed
    }

    fn clear(&mut self) {
        self.hours.clear();
        self.keys.clear();
        self.columns.clear();
        self.forgotten.clear();
    }


    fn payload(&self) -> usize {
        self.hours.len() * 4 + self.keys.len() * 16 + self.forgotten.len() * size_of::<Forgotten>() + self.columns.iter().map(Written::payload).sum::<usize>()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Changes {
    pub(crate) table: usize,
    pub(crate) reset: bool,
    pub(crate) head: Option<Hour>,
    pub(crate) short: u32,
    pub(crate) stalled: bool,
    pub(crate) columns: Vec<Written>,
    pub(crate) deleted: Lives,
    pub(crate) inserted: Lives,
    pub(crate) status: Option<(Status, Option<Hour>)>,
    pub(crate) status_left: Option<Hour>,
    pub(crate) read_rows_changed: bool,
    pub(crate) renumbered: bool,
    pub(crate) renumber: Vec<u32>,
    pub(crate) texts: Texts,
    pub(crate) is_log: bool,
    pub(crate) log: Logged,
}

impl Changes {
    pub fn made(table: usize, head: Hour) -> Self {
        let mut made = Self::default();
        made.begin(table, &[], true, false);
        made.head = Some(head);
        made
    }

    pub fn died(&mut self, hour: Hour, slot: u32, key: u128) {
        self.deleted.push(hour, slot, key);
    }

    pub fn born(&mut self, hour: Hour, slot: u32, key: u128) {
        self.inserted.push(hour, slot, key);
    }

    pub fn written(&mut self, written: Written) {
        self.columns.push(written);
    }

    pub fn name(&mut self, id: u32, text: &[u8]) {
        self.texts.push(id, text);
    }

    pub fn restate(&mut self, status: Status, sampled: Option<Hour>) {
        self.status = Some((status, sampled));
    }

    pub fn mark_undated(&mut self, hour: Hour) {
        self.status_left = Some(self.status_left.map_or(hour, |held| held.min(hour)));
    }

    pub fn table(&self) -> usize {
        self.table
    }

    pub fn reset(&self) -> bool {
        self.reset
    }

    pub fn head(&self) -> Option<Hour> {
        self.head
    }

    pub fn short(&self) -> u32 {
        self.short
    }

    pub fn stalled(&self) -> bool {
        self.stalled
    }

    pub fn short_of(&self, last: Hour) -> bool {
        self.short > 0 || self.head.is_some_and(|head| head < last)
    }

    pub fn columns(&self) -> &[Written] {
        &self.columns
    }

    pub fn deleted(&self) -> &Lives {
        &self.deleted
    }

    pub fn inserted(&self) -> &Lives {
        &self.inserted
    }

    pub fn status(&self) -> Option<(Status, Option<Hour>)> {
        self.status
    }

    pub fn status_left(&self) -> Option<Hour> {
        self.status_left
    }

    pub fn read_rows_changed(&self) -> bool {
        self.read_rows_changed
    }

    pub fn renumber(&self) -> Option<&[u32]> {
        self.renumbered.then_some(self.renumber.as_slice())
    }

    pub fn texts(&self) -> &Texts {
        &self.texts
    }

    pub fn log(&self) -> Option<&Logged> {
        self.is_log.then_some(&self.log)
    }

    pub fn cells(&self) -> usize {
        self.columns.iter().map(Written::len).sum::<usize>() + self.log.columns.iter().map(Written::len).sum::<usize>()
    }

    pub fn rows(&self) -> usize {
        self.deleted.len() + self.inserted.len() + self.log.hours.len() + self.log.forgotten.iter().map(|run| (run.to - run.from) as usize).sum::<usize>()
    }

    pub fn payload(&self) -> usize {
        self.columns.iter().map(Written::payload).sum::<usize>() + (self.deleted.len() + self.inserted.len()) * 8 + self.renumber.len() * 4 + self.texts.bytes.len() + self.texts.ids.len() * 8 + self.log.payload()
    }


    pub(crate) fn begin(&mut self, table: usize, columns: &[usize], keyed: bool, reset: bool) {
        self.table = table;
        self.reset = reset;
        self.head = None;
        self.short = 0;
        self.stalled = false;
        self.columns.truncate(columns.len());
        self.columns.resize_with(columns.len(), Written::default);
        for (written, &column) in self.columns.iter_mut().zip(columns) {
            written.column = column;
            written.clear();
        }
        self.deleted.clear(keyed);
        self.inserted.clear(keyed);
        self.status = None;
        self.status_left = None;
        self.read_rows_changed = false;
        self.renumbered = false;
        self.renumber.clear();
        self.texts.clear();
        self.is_log = false;
        self.log.clear();
    }
}
