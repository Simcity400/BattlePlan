use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use timeline::Span;
use widget_data::model::{Cell, Codec, CodecError, Reader, Refusal, Writer};

use crate::Descriptor;
use crate::keyed::NameKey;
use crate::level::{LEVELS, bucket_of, bucket_start};
use crate::stream::Dark;
use crate::stream_out::Light;

fn strictly_increasing(values: &[u64]) -> bool {
    values.windows(2).all(|w| w[0] < w[1])
}

pub(crate) fn intersects(a: &[u64], b: &[u64]) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a.len() <= 4 && b.len() > 16 {
        return a.iter().any(|v| b.binary_search(v).is_ok());
    }
    if b.len() <= 4 && a.len() > 16 {
        return b.iter().any(|v| a.binary_search(v).is_ok());
    }
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            Ordering::Less => i += 1,
            Ordering::Greater => j += 1,
            Ordering::Equal => return true,
        }
    }
    false
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Filter {
    pub column: u8,
    values: Arc<[u64]>,
}

impl Filter {
    pub fn new(column: u8, values: impl IntoIterator<Item = u64>) -> Self {
        let mut values: Vec<u64> = values.into_iter().collect();
        values.sort_unstable();
        values.dedup();
        Self { column, values: Arc::from(values) }
    }

    pub fn one(column: u8, value: u64) -> Self {
        Self { column, values: Arc::from([value]) }
    }

    pub fn values(&self) -> &[u64] {
        &self.values
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn contains(&self, value: u64) -> bool {
        self.values.binary_search(&value).is_ok()
    }

    pub fn matches_pairs(&self, pairs: &[(u8, u64)]) -> bool {
        pairs.iter().any(|&(column, value)| column == self.column && self.contains(value))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Child {
    pub hour: i32,
    pub cells: Vec<Cell>,
    pub named: Option<NameKey>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Birth {
    pub id: u64,
    pub index: Vec<(u8, u64)>,
    pub cells: Vec<Cell>,
    pub children: Vec<Child>,
}

impl Birth {
    pub fn matches(&self, filter: Option<&Filter>) -> bool {
        filter.is_none_or(|f| f.matches_pairs(&self.index))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexAdd {
    pub column: u8,
    pub prior: Vec<u64>,
    pub added: Vec<u64>,
}

impl IndexAdd {
    pub fn of(column: u8, prior: &[u64], added: &[u64]) -> Option<Self> {
        let mut prior = prior.to_vec();
        prior.sort_unstable();
        prior.dedup();
        let mut added: Vec<u64> = added.iter().copied().filter(|v| prior.binary_search(v).is_err()).collect();
        added.sort_unstable();
        added.dedup();
        if added.is_empty() {
            return None;
        }
        Some(Self { column, prior, added })
    }

    pub fn promotes(&self, filter: &Filter) -> bool {
        self.column == filter.column && !intersects(&self.prior, filter.values()) && intersects(&self.added, filter.values())
    }

    fn check(&self) -> Result<(), CodecError> {
        if self.added.is_empty() {
            return Err(refused("an amendment's index addition names no added value".to_owned()));
        }
        if !strictly_increasing(&self.prior) || !strictly_increasing(&self.added) {
            return Err(refused("an amendment's index addition is not strictly sorted and unique".to_owned()));
        }
        if intersects(&self.prior, &self.added) {
            return Err(refused("an amendment's index addition repeats a value the occurrence already held".to_owned()));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Amendment {
    pub born: i32,
    pub id: u64,
    pub index: Vec<IndexAdd>,
    pub cells: Vec<Cell>,
    pub children: Vec<Child>,
}

impl Amendment {
    pub fn promotes(&self, filter: Option<&Filter>) -> bool {
        let Some(filter) = filter else { return false };
        self.index.iter().any(|gain| gain.promotes(filter))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Seed,
    Sight,
    Dark(Dark),
    Born(Birth),
    Amend(Amendment),
    Load,
}

const SEED: u8 = 16;
const SIGHT: u8 = 17;
const GAP: u8 = 18;
const BLIND: u8 = 19;
const BORN: u8 = 20;
const AMEND: u8 = 21;
const LOAD: u8 = 22;

fn cells(w: &mut Writer, cells: &[Cell]) {
    w.list(cells, |w, cell| cell.encode(w));
}

fn children(w: &mut Writer, children: &[Child]) {
    w.list(children, |w, child| {
        w.i64(i64::from(child.hour));
        cells(w, &child.cells);
        w.opt(&child.named, |w, key| key.put(w));
    });
}

pub fn hour_of(r: &mut Reader<'_>) -> Result<i32, CodecError> {
    i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
}

fn read_cells(r: &mut Reader<'_>) -> Result<Vec<Cell>, CodecError> {
    r.list(Cell::decode)
}

fn read_children(r: &mut Reader<'_>) -> Result<Vec<Child>, CodecError> {
    r.list(|r| Ok(Child { hour: hour_of(r)?, cells: read_cells(r)?, named: r.opt(NameKey::take)? }))
}

pub fn encode(w: &mut Writer, entry: &Entry) {
    match entry {
        Entry::Seed => w.u8(SEED),
        Entry::Sight => w.u8(SIGHT),
        Entry::Load => w.u8(LOAD),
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
            w.list(&amendment.index, |w, gain| {
                w.u8(gain.column);
                w.list(&gain.prior, |w, &v| w.u64(v));
                w.list(&gain.added, |w, &v| w.u64(v));
            });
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
            LOAD => Entry::Load,
            GAP => Entry::Dark(Dark::Gap(r.str()?)),
            BLIND => Entry::Dark(Dark::Blind(r.str()?)),
            BORN => Entry::Born(Birth { id: r.u64()?, index: r.list(|r| Ok((r.u8()?, r.u64()?)))?, cells: read_cells(&mut r)?, children: read_children(&mut r)? }),
            AMEND => {
                let born = hour_of(&mut r)?;
                let id = r.u64()?;
                let index = r.list(|r| Ok(IndexAdd { column: r.u8()?, prior: r.list(Reader::u64)?, added: r.list(Reader::u64)? }))?;
                let mut columns = BTreeSet::new();
                for gain in &index {
                    gain.check()?;
                    if !columns.insert(gain.column) {
                        return Err(refused(format!("hour {hour} amends column {} twice in one amendment", gain.column)));
                    }
                }
                let amendment = Amendment { born, id, index, cells: read_cells(&mut r)?, children: read_children(&mut r)? };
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
    hour: i32,
    closed: Vec<(i32, u64)>,
    told: Option<Light>,
    load: Option<i32>,
}

impl LogOut {
    pub fn new(descriptor: &Descriptor) -> Self {
        let indexed = descriptor.columns.iter().enumerate().filter(|(_, c)| c.indexed).filter_map(|(at, _)| u8::try_from(at).ok()).collect();
        Self { columns: descriptor.columns.len(), indexed, light: Light::Never, said: None, marked: None, entries: Vec::new(), settled: true, hour: 0, closed: Vec::new(), told: None, load: None }
    }

    pub fn begin(&mut self, hour: i32) {
        self.settle();
        self.entries.clear();
        self.closed.clear();
        self.marked = None;
        self.settled = false;
        self.hour = hour;
    }

    pub fn close(&mut self, born: i32, id: u64) {
        self.closed.push((born, id));
    }

    pub fn born_closed(&mut self, birth: Birth) {
        let id = birth.id;
        self.born(birth);
        self.closed.push((self.hour, id));
    }

    pub fn closed(&mut self, out: &mut dyn FnMut(i32, u64)) {
        for (born, id) in self.closed.drain(..) {
            out(born, id);
        }
    }

    fn header(&self) -> Vec<u8> {
        crate::handover::bytes(|w| crate::handover::light(w, &self.light))
    }

    pub fn export(&self, part: u8, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        if !self.settled {
            return false;
        }
        out(crate::handover::key(part, 0), self.header().as_slice());
        true
    }

    pub fn import(&mut self, part: u8, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        if self.light != Light::Never || !self.settled || self.said.is_some() {
            return Err("a log is handed over only into a freshly opened fold".to_owned());
        }
        let mut found = None;
        for (low, bytes) in crate::handover::of(records, part) {
            if low != 0 {
                return Err(format!("the handed-over log holds a record {low:#x} besides its header"));
            }
            if found.replace(crate::handover::read("log header", bytes, crate::handover::light_of)?).is_some() {
                return Err("the handed-over log holds two headers".to_owned());
            }
        }
        self.light = found.ok_or_else(|| "the handed-over log holds no header".to_owned())?;
        self.told = None;
        Ok(())
    }

    pub fn changed(&mut self, part: u8, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let Some(told) = self.told.replace(self.light.clone()) else {
            return false;
        };
        if told != self.light {
            out(crate::handover::key(part, 0), Some(self.header().as_slice()));
        }
        true
    }

    pub fn dark(&mut self, dark: Dark) {
        self.said = Some(Light::Dark(dark));
    }

    pub fn joined(&mut self, seam: crate::fold::Seam) {
        self.load = seam.same_hour().then_some(seam.first);
    }

    fn load_here(&self) -> Option<Entry> {
        (self.load == Some(self.hour) && matches!(self.light, Light::Dark(Dark::Blind(_)))).then_some(Entry::Load)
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
        let mut columns = BTreeSet::new();
        for gain in &amendment.index {
            assert!(self.indexed.contains(&gain.column), "a log amendment indexes column {}, which its descriptor does not name as indexed", gain.column);
            assert!(columns.insert(gain.column), "a log amendment names column {} twice", gain.column);
            gain.check().unwrap_or_else(|e| panic!("a log amendment's index addition is invalid: {e}"));
        }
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
        for entry in self.marked.iter().chain(&self.entries).chain(self.load_here().as_ref()) {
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
        for entry in mark(&self.light).iter().chain(&self.entries).chain(self.load_here().as_ref()) {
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
    pub load: bool,
}

impl Run {
    pub fn new(first: i32, last: i32, dark: Dark) -> Run {
        Run { first, last, dark, load: false }
    }

    pub fn darkness(&self) -> widget_data::model::Darkness {
        if self.load { widget_data::model::Darkness::Load } else { self.dark.darkness() }
    }
}

pub fn dark_run(runs: &mut Vec<Run>, first: i32, last: i32, dark: Dark, loads: &[i32]) {
    let load = matches!(dark, Dark::Blind(_)) && loads.contains(&first);
    match runs.last_mut() {
        Some(held) if held.last + 1 == first && held.dark == dark && !load => held.last = last,
        _ => runs.push(Run { first, last, dark, load }),
    }
}

fn darken_runs(runs: &mut Vec<Run>, hour: i32, dark: &Dark, load: bool) {
    match runs.last_mut() {
        Some(run) if run.last + 1 == hour && run.dark == *dark && (!load || run.load) => run.last = hour,
        _ => runs.push(Run { first: hour, last: hour, dark: dark.clone(), load: load && matches!(dark, Dark::Blind(_)) }),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Promoted {
    pub prior: Vec<u64>,
    pub added: Vec<u64>,
}

impl Promoted {
    pub fn promotes(&self, filter: &Filter) -> bool {
        !intersects(&self.prior, filter.values()) && intersects(&self.added, filter.values())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub births: u64,
    pub values: BTreeMap<(u8, u64), u64>,
    pub groups: BTreeMap<(u8, Vec<u64>), u64>,
    pub amended: BTreeSet<(i32, u64)>,
    pub promoted: BTreeMap<(i32, u64, u8), Promoted>,
    pub dark: Vec<Run>,
}

impl Summary {
    pub fn birth_count(&self, filter: Option<&Filter>) -> u64 {
        let Some(f) = filter else { return self.births };
        if f.is_empty() {
            return 0;
        }
        let mut total: u64 = if f.values().len() * 4 < self.values.len() {
            f.values().iter().filter_map(|&v| self.values.get(&(f.column, v))).sum()
        } else {
            self.values.range((f.column, 0)..=(f.column, u64::MAX)).filter(|&(&(_, v), _)| f.contains(v)).map(|(_, &c)| c).sum()
        };
        for ((column, vals), &count) in self.groups.range((f.column, Vec::new())..) {
            if *column != f.column {
                break;
            }
            if intersects(vals, f.values()) {
                total += count;
            }
        }
        total
    }

    pub fn darken(&mut self, hour: i32, dark: &Dark, load: bool) {
        darken_runs(&mut self.dark, hour, dark, load);
    }

    pub fn entry(&mut self, entry: &Entry) {
        match entry {
            Entry::Born(birth) => {
                self.births += 1;
                match birth.index.as_slice() {
                    [] => {}
                    &[(column, value)] => *self.values.entry((column, value)).or_default() += 1,
                    &[(c0, v0), (c1, v1)] if c0 == c1 => {
                        if v0 == v1 {
                            *self.values.entry((c0, v0)).or_default() += 1;
                        } else {
                            let vals = if v0 < v1 { vec![v0, v1] } else { vec![v1, v0] };
                            *self.groups.entry((c0, vals)).or_default() += 1;
                        }
                    }
                    pairs => {
                        let mut by_col: BTreeMap<u8, Vec<u64>> = BTreeMap::new();
                        for &(column, value) in pairs {
                            by_col.entry(column).or_default().push(value);
                        }
                        for (column, mut vals) in by_col {
                            vals.sort_unstable();
                            vals.dedup();
                            match vals.as_slice() {
                                [] => {}
                                [one] => *self.values.entry((column, *one)).or_default() += 1,
                                _ => *self.groups.entry((column, vals)).or_default() += 1,
                            }
                        }
                    }
                }
            }
            Entry::Amend(amendment) => {
                self.amended.insert((amendment.born, amendment.id));
                for gain in &amendment.index {
                    match self.promoted.entry((amendment.born, amendment.id, gain.column)) {
                        std::collections::btree_map::Entry::Vacant(slot) => {
                            slot.insert(Promoted { prior: gain.prior.clone(), added: gain.added.clone() });
                        }
                        std::collections::btree_map::Entry::Occupied(mut slot) => {
                            let held = slot.get_mut();
                            held.added.extend(gain.added.iter().copied().filter(|v| held.prior.binary_search(v).is_err()));
                            held.added.sort_unstable();
                            held.added.dedup();
                        }
                    }
                }
            }
            Entry::Seed | Entry::Sight | Entry::Dark(_) | Entry::Load => {}
        }
    }

    pub fn encode(&self, w: &mut Writer) {
        w.u64(self.births);
        w.list(&self.values.iter().map(|(&key, &count)| (key, count)).collect::<Vec<_>>(), |w, &((column, value), count)| {
            w.u8(column);
            w.u64(value);
            w.u64(count);
        });
        w.list(&self.groups.iter().collect::<Vec<_>>(), |w, &((column, vals), &count)| {
            w.u8(*column);
            w.list(vals, |w, &v| w.u64(v));
            w.u64(count);
        });
        w.list(&self.amended.iter().copied().collect::<Vec<_>>(), |w, &(born, id)| {
            w.i64(i64::from(born));
            w.u64(id);
        });
        w.list(&self.promoted.iter().collect::<Vec<_>>(), |w, &(&(born, id, column), change)| {
            w.i64(i64::from(born));
            w.u64(id);
            w.u8(column);
            w.list(&change.prior, |w, &v| w.u64(v));
            w.list(&change.added, |w, &v| w.u64(v));
        });
        w.list(&self.dark, |w, run| {
            w.i64(i64::from(run.first));
            w.i64(i64::from(run.last));
            w.u8(match (&run.dark, run.load) {
                (Dark::Gap(_), _) => 0,
                (Dark::Blind(_), false) => 1,
                (Dark::Blind(_), true) => 2,
            });
            w.str(run.dark.reason());
        });
    }

    pub fn decode(bytes: &[u8]) -> Result<Summary, CodecError> {
        let mut r = Reader::new(bytes);
        let births = r.u64()?;
        let values = r.list(|r| Ok(((r.u8()?, r.u64()?), r.u64()?)))?.into_iter().collect();
        let groups: BTreeMap<(u8, Vec<u64>), u64> = r
            .list(|r| {
                let column = r.u8()?;
                let vals = r.list(Reader::u64)?;
                if vals.len() < 2 || !strictly_increasing(&vals) {
                    return Err(refused("a log summary group is not a sorted multi-value set".to_owned()));
                }
                Ok(((column, vals), r.u64()?))
            })?
            .into_iter()
            .collect();
        let amended = r.list(|r| Ok((hour_of(r)?, r.u64()?)))?.into_iter().collect();
        let promoted: BTreeMap<(i32, u64, u8), Promoted> = r
            .list(|r| {
                let born = hour_of(r)?;
                let id = r.u64()?;
                let column = r.u8()?;
                let prior = r.list(Reader::u64)?;
                let added = r.list(Reader::u64)?;
                if added.is_empty() || !strictly_increasing(&prior) || !strictly_increasing(&added) || intersects(&prior, &added) {
                    return Err(refused("a log summary promotion is invalid".to_owned()));
                }
                Ok(((born, id, column), Promoted { prior, added }))
            })?
            .into_iter()
            .collect();
        let dark = r.list(|r| {
            let (first, last, blind, reason) = (hour_of(r)?, hour_of(r)?, r.u8()?, r.str()?);
            Ok(Run { first, last, load: blind == 2, dark: if blind >= 1 { Dark::Blind(reason) } else { Dark::Gap(reason) } })
        })?;
        if !r.is_done() {
            return Err(CodecError::BadNumber);
        }
        Ok(Summary { births, values, groups, amended, promoted, dark })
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
                summary.darken(hour, dark, entries.contains(&Entry::Load));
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

    pub fn matches(&self, filter: Option<&Filter>) -> bool {
        filter.is_none_or(|f| f.matches_pairs(&self.index))
    }

    pub fn amend(&mut self, hour: i32, amendment: &Amendment) {
        self.cells.clone_from(&amendment.cells);
        self.children.extend(amendment.children.iter().cloned());
        for gain in &amendment.index {
            for &value in &gain.added {
                let pair = (gain.column, value);
                if !self.index.contains(&pair) {
                    self.index.push(pair);
                }
            }
        }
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
    pub prior_mismatches: Vec<(i32, i32, u64, u8)>,
}

impl LogReplay {
    pub fn hour(&mut self, hour: i32, entries: &[Entry]) {
        for entry in entries {
            match entry {
                Entry::Seed | Entry::Load => {}
                Entry::Sight => self.light = None,
                Entry::Dark(dark) => self.light = Some(dark.clone()),
                Entry::Born(birth) => {
                    self.at.insert((hour, birth.id), self.occurrences.len());
                    self.occurrences.push(Occurrence::of(hour, birth.clone()));
                }
                Entry::Amend(amendment) => match self.at.get(&(amendment.born, amendment.id)) {
                    Some(&at) => {
                        let occurrence = &mut self.occurrences[at];
                        for gain in &amendment.index {
                            let mut held: Vec<u64> = occurrence.index.iter().filter(|&&(c, _)| c == gain.column).map(|&(_, v)| v).collect();
                            held.sort_unstable();
                            held.dedup();
                            if held != gain.prior {
                                self.prior_mismatches.push((hour, amendment.born, amendment.id, gain.column));
                            }
                        }
                        occurrence.amend(hour, amendment);
                    }
                    None => self.strays.push((hour, amendment.born, amendment.id)),
                },
            }
        }
        if let Some(dark) = &self.light {
            darken_runs(&mut self.dark, hour, dark, entries.contains(&Entry::Load));
        }
    }
}
