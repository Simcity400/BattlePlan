use std::collections::HashMap;
use std::sync::Arc;

use widget_data::model::{CodecError, Reader, Writer};

use crate::fold::{Dataset, Facts, Hour, Input, Seed};
use crate::{Descriptor, Instance};

pub(crate) const SEGMENT_SHIFT: u32 = 8;

pub fn segment_starts(hour: i32) -> bool {
    hour.rem_euclid(1 << SEGMENT_SHIFT) == 0
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Dark {
    Gap(Arc<str>),
    Blind(Arc<str>),
}

impl Dark {
    pub fn reason(&self) -> &Arc<str> {
        match self {
            Dark::Gap(why) | Dark::Blind(why) => why,
        }
    }

    pub fn darkness(&self) -> widget_data::model::Darkness {
        match self {
            Dark::Gap(_) => widget_data::model::Darkness::Gap,
            Dark::Blind(_) => widget_data::model::Darkness::Blind,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Reading {
    Value(i64),
    Missing(Arc<str>),
    AtLeast(i64, Arc<str>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Record {
    Seed { absent: Arc<str> },
    Sight { absent: Arc<str> },
    Dark(Dark),
    Set { key: u64, reading: Reading },
    Gone { key: u64 },
    Open { key: u64, lane: u64, id: i64, known: bool },
    Close { key: u64 },
}

const SEED: u8 = 0;
const SIGHT: u8 = 1;
const GAP: u8 = 2;
const BLIND: u8 = 3;
const VALUE: u8 = 4;
const MISSING: u8 = 5;
const OPEN_KNOWN: u8 = 6;
const OPEN_CARRIED: u8 = 7;
const CLOSE: u8 = 8;
const REASON: u8 = 9;
const AT_LEAST: u8 = 10;

#[derive(Clone, Debug, Default)]
pub struct Encoder {
    ids: HashMap<Arc<str>, u64>,
    next: u64,
    absent: Option<(Arc<str>, u64)>,
    generation: u64,
}

impl Encoder {
    pub fn reset(&mut self) {
        self.ids.clear();
        self.next = 0;
        self.absent = None;
        self.generation += 1;
    }

    pub(crate) fn stamp(&self) -> (u64, u64) {
        (self.generation, self.next)
    }

    pub(crate) fn put(&self, w: &mut Writer) {
        let mut ids: Vec<(&Arc<str>, u64)> = self.ids.iter().map(|(text, &id)| (text, id)).collect();
        ids.sort_unstable_by_key(|&(_, id)| id);
        w.list(&ids, |w, (text, id)| {
            w.str(text);
            w.u64(*id);
        });
        w.u64(self.next);
        w.opt(&self.absent, |w, (text, id)| {
            w.str(text);
            w.u64(*id);
        });
    }

    pub(crate) fn take(r: &mut Reader<'_>) -> Result<Encoder, CodecError> {
        let ids: HashMap<Arc<str>, u64> = r.list(|r| Ok((r.str()?, r.u64()?)))?.into_iter().collect();
        let next = r.u64()?;
        let absent = r.opt(|r| Ok((r.str()?, r.u64()?)))?;
        if ids.values().chain(absent.iter().map(|(_, id)| id)).any(|&id| id >= next) {
            return Err(CodecError::BadNumber);
        }
        Ok(Encoder { ids, next, absent, generation: 0 })
    }

    fn define(&mut self, w: &mut Writer, text: &Arc<str>) -> u64 {
        let id = self.next;
        self.next += 1;
        w.u8(REASON);
        w.str(text);
        id
    }

    pub fn reason(&mut self, w: &mut Writer, text: &Arc<str>) -> u64 {
        if let Some(&id) = self.ids.get(text) {
            return id;
        }
        let id = self.define(w, text);
        self.ids.insert(Arc::clone(text), id);
        id
    }

    fn absent(&mut self, w: &mut Writer, text: &Arc<str>) -> u64 {
        match &self.absent {
            Some((held, id)) if held == text => *id,
            _ => {
                let id = self.define(w, text);
                self.absent = Some((Arc::clone(text), id));
                id
            }
        }
    }

    pub fn encode(&mut self, w: &mut Writer, record: &Record) {
        match record {
            Record::Seed { absent } => {
                self.reset();
                w.u8(SEED);
                w.str(absent);
                self.absent = Some((Arc::clone(absent), 0));
                self.next = 1;
            }
            Record::Sight { absent } => {
                let id = self.absent(w, absent);
                w.u8(SIGHT);
                w.u64(id);
            }
            Record::Dark(dark) => {
                let id = self.reason(w, dark.reason());
                w.u8(if matches!(dark, Dark::Gap(_)) { GAP } else { BLIND });
                w.u64(id);
            }
            Record::Set { key, reading: Reading::Value(v) } => {
                w.u8(VALUE);
                w.u64(*key);
                w.i64(*v);
            }
            Record::Set { key, reading: Reading::Missing(why) } => {
                let id = self.reason(w, why);
                w.u8(MISSING);
                w.u64(*key);
                w.u64(id);
            }
            Record::Set { key, reading: Reading::AtLeast(v, why) } => {
                let id = self.reason(w, why);
                w.u8(AT_LEAST);
                w.u64(*key);
                w.i64(*v);
                w.u64(id);
            }
            Record::Gone { key } => {
                if let Some((_, id)) = self.absent {
                    w.u8(MISSING);
                    w.u64(*key);
                    w.u64(id);
                }
            }
            Record::Open { key, lane, id, known } => {
                w.u8(if *known { OPEN_KNOWN } else { OPEN_CARRIED });
                w.u64(*key);
                w.u64(*lane);
                w.i64(*id);
            }
            Record::Close { key } => {
                w.u8(CLOSE);
                w.u64(*key);
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Decoder {
    table: Vec<Arc<str>>,
    absent: Option<usize>,
    undo: Option<(usize, Option<usize>, Option<Vec<Arc<str>>>)>,
}

impl Decoder {
    pub fn reset(&mut self) {
        self.table.clear();
        self.absent = None;
    }

    pub fn put(&self, w: &mut Writer) {
        w.list(&self.table, |w, text| w.str(text));
        w.opt(&self.absent, |w, &absent| w.usize(absent));
    }

    pub fn take(r: &mut Reader<'_>) -> Result<Decoder, CodecError> {
        let table = r.list(Reader::str)?;
        let absent = r.opt(Reader::usize)?;
        if absent.is_some_and(|absent| absent >= table.len()) {
            return Err(CodecError::BadNumber);
        }
        Ok(Decoder { table, absent, undo: None })
    }

    fn id(&self, r: &mut Reader<'_>) -> Result<usize, CodecError> {
        let id = usize::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?;
        if id < self.table.len() { Ok(id) } else { Err(CodecError::BadNumber) }
    }

    pub fn reason(&mut self, r: &mut Reader<'_>) -> Result<Arc<str>, CodecError> {
        let id = self.id(r)?;
        Ok(Arc::clone(&self.table[id]))
    }

    pub fn define(&mut self, r: &mut Reader<'_>) -> Result<(), CodecError> {
        let text = r.str()?;
        self.table.push(text);
        Ok(())
    }

    pub fn hour(&mut self, hour: i32, bytes: &[u8]) -> Result<Vec<Record>, CodecError> {
        let (defined, absent) = (self.table.len(), self.absent);
        let mut cleared = segment_starts(hour).then(|| self.clear());
        let records = self.records(bytes, &mut cleared).and_then(|records| checked(hour, records));
        self.undo = Some((defined, absent, cleared.map(|(table, _)| table)));
        if records.is_err() {
            self.rewind();
        }
        records
    }

    pub fn rewind(&mut self) {
        if let Some((defined, absent, cleared)) = self.undo.take() {
            if let Some(table) = cleared {
                self.table = table;
            }
            self.table.truncate(defined);
            self.absent = absent;
        }
    }

    fn clear(&mut self) -> (Vec<Arc<str>>, Option<usize>) {
        (std::mem::take(&mut self.table), self.absent.take())
    }

    fn records(&mut self, bytes: &[u8], cleared: &mut Option<(Vec<Arc<str>>, Option<usize>)>) -> Result<Vec<Record>, CodecError> {
        let mut r = Reader::new(bytes);
        let mut out = Vec::new();
        while !r.is_done() {
            let tag = r.u8()?;
            out.push(match tag {
                REASON => {
                    self.define(&mut r)?;
                    continue;
                }
                SEED => {
                    match cleared {
                        Some(_) => self.reset(),
                        None => *cleared = Some(self.clear()),
                    }
                    let absent = r.str()?;
                    self.table.push(Arc::clone(&absent));
                    self.absent = Some(0);
                    Record::Seed { absent }
                }
                SIGHT => {
                    let id = self.id(&mut r)?;
                    self.absent = Some(id);
                    Record::Sight { absent: Arc::clone(&self.table[id]) }
                }
                GAP => Record::Dark(Dark::Gap(self.reason(&mut r)?)),
                BLIND => Record::Dark(Dark::Blind(self.reason(&mut r)?)),
                VALUE => Record::Set { key: r.u64()?, reading: Reading::Value(r.i64()?) },
                AT_LEAST => {
                    let (key, v) = (r.u64()?, r.i64()?);
                    Record::Set { key, reading: Reading::AtLeast(v, self.reason(&mut r)?) }
                }
                MISSING => {
                    let key = r.u64()?;
                    let id = self.id(&mut r)?;
                    if self.absent == Some(id) { Record::Gone { key } } else { Record::Set { key, reading: Reading::Missing(Arc::clone(&self.table[id])) } }
                }
                OPEN_KNOWN | OPEN_CARRIED => Record::Open { key: r.u64()?, lane: r.u64()?, id: r.i64()?, known: tag == OPEN_KNOWN },
                CLOSE => Record::Close { key: r.u64()? },
                tag => return Err(CodecError::BadTag(tag)),
            });
        }
        Ok(out)
    }
}

fn refused(text: String) -> CodecError {
    CodecError::Refused(widget_data::model::Refusal::new(text))
}

fn checked(hour: i32, records: Vec<Record>) -> Result<Vec<Record>, CodecError> {
    if !seeds_marked(&records) {
        return Err(refused(format!("a seed at hour {hour} is neither lit nor dark, so it says nothing about what was recorded")));
    }
    let seeds = records.iter().filter(|r| matches!(r, Record::Seed { .. })).count();
    if seeds > 1 {
        return Err(refused(format!("hour {hour} holds two seeds, so it declares two states")));
    }
    if seeds == 1 && records.iter().any(|r| matches!(r, Record::Close { .. })) {
        return Err(refused(format!("the seed at hour {hour} holds a close, but a seed lists only what is open")));
    }
    Ok(records)
}

pub(crate) fn seeds_marked(records: &[Record]) -> bool {
    let mut unmarked = false;
    for record in records {
        match record {
            Record::Seed { .. } if unmarked => return false,
            Record::Seed { .. } => unmarked = true,
            Record::Sight { .. } | Record::Dark(_) => unmarked = false,
            _ => {}
        }
    }
    !unmarked
}

pub trait Stream: Send {
    fn hour(&mut self, at: &Hour<'_>);

    fn gap(&mut self, hour: i32, reason: &str);

    fn take(&mut self, out: &mut Vec<u8>) -> bool;

    fn seed(&mut self, out: &mut Vec<u8>);

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        let _ = out;
        false
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let _ = records;
        Err("this stream keeps no state it can hand over".to_owned())
    }

    fn joined(&mut self, seam: crate::fold::Seam) {
        let _ = seam;
    }

    fn takes_up_load_hour(&self) -> bool {
        false
    }

    fn ended(&mut self, hour: i32) -> bool {
        let _ = hour;
        false
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let _ = out;
        false
    }

    fn reach(&self) -> Option<u32> {
        None
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        let _ = out;
        false
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let _ = records;
        Err("this stream is handed over only whole".to_owned())
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let _ = out;
        false
    }

    fn closed(&mut self, out: &mut dyn FnMut(i32, u64)) {
        let _ = out;
    }

    fn keys_mut(&mut self) -> Option<&mut crate::keyed::Keyed> {
        None
    }

    fn shed(&mut self) {}

    fn next_wake(&self) -> Option<i32> {
        Some(i32::MIN)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Series,
    History,
    Log,
}

pub struct StreamDataset {
    pub descriptor: &'static Descriptor,
    pub inputs: &'static [Input],
    pub kind: Kind,
    pub seed: Seed,
    pub stored: crate::fold::Stored,
    pub open: fn(&Instance, &Facts) -> Box<dyn Stream>,
}

#[derive(Clone, Copy)]
pub enum Registration {
    Chain(&'static Dataset),
    Stream(&'static StreamDataset),
}

impl Registration {
    pub fn descriptor(self) -> &'static Descriptor {
        match self {
            Registration::Chain(d) => d.descriptor,
            Registration::Stream(d) => d.descriptor,
        }
    }

    pub fn name(self) -> &'static str {
        self.descriptor().name
    }

    pub fn inputs(self) -> &'static [Input] {
        match self {
            Registration::Chain(d) => d.inputs,
            Registration::Stream(d) => d.inputs,
        }
    }

    pub fn seed(self) -> Seed {
        match self {
            Registration::Chain(d) => d.seed,
            Registration::Stream(d) => d.seed,
        }
    }

    pub fn stored(self) -> crate::fold::Stored {
        match self {
            Registration::Chain(d) => d.stored,
            Registration::Stream(d) => d.stored,
        }
    }

    pub fn form(self) -> Option<crate::form::Form> {
        match self.stored() {
            crate::fold::Stored::Form(form) => Some(form),
            crate::fold::Stored::Nothing | crate::fold::Stored::Rows(_) => None,
        }
    }

    pub fn chain(self) -> bool {
        matches!(self, Registration::Chain(_))
    }

    pub fn streams(self) -> Option<Kind> {
        match self {
            Registration::Chain(d) => d.series.then_some(Kind::Series),
            Registration::Stream(d) => Some(d.kind),
        }
    }
}

impl From<&'static Dataset> for Registration {
    fn from(dataset: &'static Dataset) -> Self {
        Registration::Chain(dataset)
    }
}

impl From<&'static StreamDataset> for Registration {
    fn from(dataset: &'static StreamDataset) -> Self {
        Registration::Stream(dataset)
    }
}

impl std::fmt::Debug for Registration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.name())
    }
}
