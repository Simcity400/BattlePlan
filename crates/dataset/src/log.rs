use std::collections::{BTreeMap, BTreeSet};

use timeline::Span;
use widget_core::model::{Cell, Codec, CodecError, Reader, Refusal, Writer};

use crate::Descriptor;
use crate::level::{LEVELS, bucket_of, bucket_start};
use crate::stream::Dark;
use crate::stream_out::Light;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Filter {
    pub column: u8,
    pub value: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Child {
    pub hour: i32,
    pub cells: Vec<Cell>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Birth {
    pub id: u64,
    pub index: Vec<(u8, u64)>,
    pub cells: Vec<Cell>,
    pub children: Vec<Child>,
}

impl Birth {
    pub fn matches(&self, filter: Option<Filter>) -> bool {
        filter.is_none_or(|f| self.index.iter().any(|&(column, value)| column == f.column && value == f.value))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Amendment {
    pub born: i32,
    pub id: u64,
    pub cells: Vec<Cell>,
    pub children: Vec<Child>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Seed,
    Sight,
    Dark(Dark),
    Born(Birth),
    Amend(Amendment),
}

const SEED: u8 = 16;
const SIGHT: u8 = 17;
const GAP: u8 = 18;
const BLIND: u8 = 19;
const BORN: u8 = 20;
const AMEND: u8 = 21;

fn cells(w: &mut Writer, cells: &[Cell]) {
    w.list(cells, |w, cell| cell.encode(w));
}

fn children(w: &mut Writer, children: &[Child]) {
    w.list(children, |w, child| {
        w.i64(i64::from(child.hour));
        cells(w, &child.cells);
    });
}

fn hour_of(r: &mut Reader<'_>) -> Result<i32, CodecError> {
    i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
}

fn read_cells(r: &mut Reader<'_>) -> Result<Vec<Cell>, CodecError> {
    r.list(Cell::decode)
}

fn read_children(r: &mut Reader<'_>) -> Result<Vec<Child>, CodecError> {
    r.list(|r| Ok(Child { hour: hour_of(r)?, cells: read_cells(r)? }))
}

pub fn encode(w: &mut Writer, entry: &Entry) {
    match entry {
        Entry::Seed => w.u8(SEED),
        Entry::Sight => w.u8(SIGHT),
        Entry::Dark(dark) => {
            w.u8(if matches!(dark, Dark::Gap(_)) { GAP } else { BLIND });
            w.str(dark.reason());
        }
        Entry::Born(birth) => {
            w.u8(BORN);
            w.u64(birth.id);
            w.list(&birth.index, |w, &(column, value)| {
                w.u8(column);
                w.u64(value);
            });
            cells(w, &birth.cells);
            children(w, &birth.children);
        }
        Entry::Amend(amendment) => {
            w.u8(AMEND);
            w.i64(i64::from(amendment.born));
            w.u64(amendment.id);
            cells(w, &amendment.cells);
            children(w, &amendment.children);
        }
    }
}

fn refused(text: String) -> CodecError {
    CodecError::Refused(Refusal::new(text))
}

pub fn decode(hour: i32, bytes: &[u8]) -> Result<Vec<Entry>, CodecError> {
    let mut r = Reader::new(bytes);
    let mut out = Vec::new();
    while !r.is_done() {
        let entry = match r.u8()? {
            SEED => Entry::Seed,
            SIGHT => Entry::Sight,
            GAP => Entry::Dark(Dark::Gap(r.str()?)),
            BLIND => Entry::Dark(Dark::Blind(r.str()?)),
            BORN => Entry::Born(Birth { id: r.u64()?, index: r.list(|r| Ok((r.u8()?, r.u64()?)))?, cells: read_cells(&mut r)?, children: read_children(&mut r)? }),
            AMEND => {
                let amendment = Amendment { born: hour_of(&mut r)?, id: r.u64()?, cells: read_cells(&mut r)?, children: read_children(&mut r)? };
                if amendment.born > hour {
                    return Err(refused(format!("hour {hour} amends an occurrence born later, at hour {}", amendment.born)));
                }
                Entry::Amend(amendment)
            }
            tag => return Err(CodecError::BadTag(tag)),
        };
        out.push(entry);
    }
    let seeds = out.iter().filter(|e| **e == Entry::Seed).count();
    if seeds > 1 || (seeds == 1 && out[0] != Entry::Seed) {
        return Err(refused(format!("hour {hour} holds a seed that does not open it, or two seeds")));
    }
    if seeds == 1 && !matches!(out.get(1), Some(Entry::Sight | Entry::Dark(_))) {
        return Err(refused(format!("the seed at hour {hour} is neither lit nor dark, so it says nothing about what was recorded")));
    }
    Ok(out)
}

pub fn encoded(entries: &[Entry]) -> Vec<u8> {
    let mut w = Writer::default();
    for entry in entries {
        encode(&mut w, entry);
    }
    w.bytes
}

fn mark(light: &Light) -> Option<Entry> {
    match light {
        Light::Never => None,
        Light::Lit => Some(Entry::Sight),
        Light::Dark(dark) => Some(Entry::Dark(dark.clone())),
    }
}

pub struct LogOut {
    columns: usize,
    indexed: Vec<u8>,
    light: Light,
    said: Option<Light>,
    marked: Option<Entry>,
    entries: Vec<Entry>,
    settled: bool,
}

impl LogOut {
    pub fn new(descriptor: &Descriptor) -> Self {
        let indexed = descriptor.columns.iter().enumerate().filter(|(_, c)| c.indexed).filter_map(|(at, _)| u8::try_from(at).ok()).collect();
        Self { columns: descriptor.columns.len(), indexed, light: Light::Never, said: None, marked: None, entries: Vec::new(), settled: true }
    }

    pub fn begin(&mut self, hour: i32) {
        let _ = hour;
        self.settle();
        self.entries.clear();
        self.marked = None;
        self.settled = false;
    }

    pub fn dark(&mut self, dark: Dark) {
        self.said = Some(Light::Dark(dark));
    }

    pub fn lit(&mut self) {
        self.said = Some(Light::Lit);
    }

    pub fn is_lit(&self) -> bool {
        matches!(self.said.as_ref().unwrap_or(&self.light), Light::Lit)
    }

    fn width(&self, what: &str, cells: &[Cell], children: &[Child]) {
        assert_eq!(cells.len(), self.columns, "a log's {what} holds {} cells, and its descriptor names {} columns", cells.len(), self.columns);
        for child in children {
            assert_eq!(child.cells.len(), self.columns, "a log's child row holds {} cells, and its descriptor names {} columns", child.cells.len(), self.columns);
        }
    }

    pub fn born(&mut self, birth: Birth) {
        self.width("occurrence", &birth.cells, &birth.children);
        for (column, _) in &birth.index {
            assert!(self.indexed.contains(column), "a log indexes column {column}, which its descriptor does not name as indexed");
        }
        self.entries.push(Entry::Born(birth));
    }

    pub fn amend(&mut self, amendment: Amendment) {
        self.width("amendment", &amendment.cells, &amendment.children);
        self.entries.push(Entry::Amend(amendment));
    }

    fn settle(&mut self) {
        if std::mem::replace(&mut self.settled, true) {
            return;
        }
        let now = self.said.take().unwrap_or_else(|| self.light.clone());
        if now != self.light {
            self.marked = mark(&now);
        }
        self.light = now;
    }

    pub fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.settle();
        let mut w = Writer { bytes: std::mem::take(out) };
        let start = w.bytes.len();
        for entry in self.marked.iter().chain(&self.entries) {
            encode(&mut w, entry);
        }
        let changed = w.bytes.len() > start;
        *out = w.bytes;
        changed
    }

    pub fn seed(&mut self, out: &mut Vec<u8>) {
        self.settle();
        let mut w = Writer { bytes: std::mem::take(out) };
        encode(&mut w, &Entry::Seed);
        for entry in mark(&self.light).iter().chain(&self.entries) {
            encode(&mut w, entry);
        }
        *out = w.bytes;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub first: i32,
    pub last: i32,
    pub dark: Dark,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub births: u64,
    pub values: BTreeMap<(u8, u64), u64>,
    pub amended: BTreeSet<(i32, u64)>,
    pub dark: Vec<Run>,
}

impl Summary {
    pub fn count(&self, filter: Option<Filter>) -> u64 {
        match filter {
            None => self.births,
            Some(f) => self.values.get(&(f.column, f.value)).copied().unwrap_or(0),
        }
    }

    pub fn darken(&mut self, hour: i32, dark: &Dark) {
        match self.dark.last_mut() {
            Some(run) if run.last + 1 == hour && run.dark == *dark => run.last = hour,
            _ => self.dark.push(Run { first: hour, last: hour, dark: dark.clone() }),
        }
    }

    pub fn entry(&mut self, entry: &Entry) {
        match entry {
            Entry::Born(birth) => {
                self.births += 1;
                let mut seen = BTreeSet::new();
                for &key in &birth.index {
                    if seen.insert(key) {
                        *self.values.entry(key).or_default() += 1;
                    }
                }
            }
            Entry::Amend(amendment) => {
                self.amended.insert((amendment.born, amendment.id));
            }
            Entry::Seed | Entry::Sight | Entry::Dark(_) => {}
        }
    }

    pub fn encode(&self, w: &mut Writer) {
        w.u64(self.births);
        w.list(&self.values.iter().map(|(&key, &count)| (key, count)).collect::<Vec<_>>(), |w, &((column, value), count)| {
            w.u8(column);
            w.u64(value);
            w.u64(count);
        });
        w.list(&self.amended.iter().copied().collect::<Vec<_>>(), |w, &(born, id)| {
            w.i64(i64::from(born));
            w.u64(id);
        });
        w.list(&self.dark, |w, run| {
            w.i64(i64::from(run.first));
            w.i64(i64::from(run.last));
            w.u8(u8::from(matches!(run.dark, Dark::Blind(_))));
            w.str(run.dark.reason());
        });
    }

    pub fn decode(bytes: &[u8]) -> Result<Summary, CodecError> {
        let mut r = Reader::new(bytes);
        let births = r.u64()?;
        let values = r.list(|r| Ok(((r.u8()?, r.u64()?), r.u64()?)))?.into_iter().collect();
        let amended = r.list(|r| Ok((hour_of(r)?, r.u64()?)))?.into_iter().collect();
        let dark = r.list(|r| {
            let (first, last, blind, reason) = (hour_of(r)?, hour_of(r)?, r.u8()?, r.str()?);
            Ok(Run { first, last, dark: if blind == 1 { Dark::Blind(reason) } else { Dark::Gap(reason) } })
        })?;
        if !r.is_done() {
            return Err(CodecError::BadNumber);
        }
        Ok(Summary { births, values, amended, dark })
    }

    pub fn encoded(&self) -> Vec<u8> {
        let mut w = Writer::default();
        self.encode(&mut w);
        w.bytes
    }
}

pub fn light_after(light: Option<Dark>, entries: &[Entry]) -> Option<Dark> {
    entries.iter().fold(light, |light, entry| match entry {
        Entry::Sight => None,
        Entry::Dark(dark) => Some(dark.clone()),
        _ => light,
    })
}

pub struct IndexBuilder {
    chunk: Span,
    light: Option<Dark>,
    open: [Option<(i64, Summary)>; LEVELS.len()],
    out: [Vec<(i32, Vec<u8>)>; LEVELS.len()],
}

impl IndexBuilder {
    pub fn new(chunk: Span) -> Self {
        Self { chunk, light: None, open: Default::default(), out: Default::default() }
    }

    pub fn hour(&mut self, hour: i32, bytes: &[u8]) -> Result<(), CodecError> {
        let entries = decode(hour, bytes)?;
        let starts = hour == self.chunk.first();
        if starts != (entries.first() == Some(&Entry::Seed)) {
            return Err(refused(if starts { format!("hour {hour} starts a chunk but holds no seed, so a reader starting there would not know its light") } else { format!("hour {hour} holds a seed inside a chunk") }));
        }
        self.light = light_after(self.light.take(), &entries);
        let at = i64::from(hour);
        for (l, &shift) in LEVELS.iter().enumerate() {
            let bucket = bucket_of(hour, shift);
            let (_, summary) = self.open[l].get_or_insert_with(|| (bucket, Summary::default()));
            for entry in &entries {
                summary.entry(entry);
            }
            if let Some(dark) = &self.light {
                summary.darken(hour, dark);
            }
            if (at + 1) & ((1 << shift) - 1) == 0 || hour == self.chunk.last() {
                if let Some((bucket, summary)) = self.open[l].take() {
                    self.out[l].push((i32::try_from(bucket).unwrap_or(i32::MAX), summary.encoded()));
                }
            }
        }
        Ok(())
    }

    pub fn ready(&mut self, level: usize, hour: i32) -> Vec<(i32, Vec<u8>)> {
        let _ = hour;
        std::mem::take(&mut self.out[level])
    }

    pub fn take(&mut self, level: usize) -> Vec<(i32, Vec<u8>)> {
        std::mem::take(&mut self.out[level])
    }
}

pub fn build(chunk: Span, hours: &[(i32, Vec<u8>)]) -> Result<[Vec<(i32, Vec<u8>)>; LEVELS.len()], CodecError> {
    let mut b = IndexBuilder::new(chunk);
    for (hour, bytes) in hours {
        b.hour(*hour, bytes)?;
    }
    Ok([b.take(0), b.take(1), b.take(2)])
}

pub fn bucket_hours(chunk: Span, shift: u32, bucket: i64) -> (i32, i32) {
    let first = bucket_start(bucket, shift).max(i64::from(chunk.first()));
    let last = (bucket_start(bucket + 1, shift) - 1).min(i64::from(chunk.last()));
    (i32::try_from(first).unwrap_or(i32::MAX), i32::try_from(last).unwrap_or(i32::MAX))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Occurrence {
    pub born: i32,
    pub id: u64,
    pub index: Vec<(u8, u64)>,
    pub cells: Vec<Cell>,
    pub children: Vec<Child>,
    pub amended: Option<i32>,
}

impl Occurrence {
    pub fn of(born: i32, birth: Birth) -> Self {
        Occurrence { born, id: birth.id, index: birth.index, cells: birth.cells, children: birth.children, amended: None }
    }

    pub fn amend(&mut self, hour: i32, amendment: &Amendment) {
        self.cells.clone_from(&amendment.cells);
        self.children.extend(amendment.children.iter().cloned());
        self.amended = Some(hour);
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogReplay {
    pub light: Option<Dark>,
    pub occurrences: Vec<Occurrence>,
    pub dark: Vec<Run>,
    at: BTreeMap<(i32, u64), usize>,
    pub strays: Vec<(i32, i32, u64)>,
}

impl LogReplay {
    pub fn hour(&mut self, hour: i32, entries: &[Entry]) {
        for entry in entries {
            match entry {
                Entry::Seed => {}
                Entry::Sight => self.light = None,
                Entry::Dark(dark) => self.light = Some(dark.clone()),
                Entry::Born(birth) => {
                    self.at.insert((hour, birth.id), self.occurrences.len());
                    self.occurrences.push(Occurrence::of(hour, birth.clone()));
                }
                Entry::Amend(amendment) => match self.at.get(&(amendment.born, amendment.id)) {
                    Some(&at) => self.occurrences[at].amend(hour, amendment),
                    None => self.strays.push((hour, amendment.born, amendment.id)),
                },
            }
        }
        if let Some(dark) = &self.light {
            match self.dark.last_mut() {
                Some(run) if run.last + 1 == hour && run.dark == *dark => run.last = hour,
                _ => self.dark.push(Run { first: hour, last: hour, dark: dark.clone() }),
            }
        }
    }
}
