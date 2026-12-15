use std::sync::Arc;

use recording_format::marks::scheduled;

use crate::batch::{Ctx, Needs, has_values};
use crate::cache::KeyMap;
use crate::plane::{Plane, VALUE};
use crate::source::{Refresh, TableInfo};
use crate::{At, Cell, Field, Hour, Refusal, RunId, SLOTS, Sampled, Scalar, TableId};

const PERIOD: Hour = SLOTS as Hour;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub tables: Vec<(TableId, TableMarks)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Mark {
    Unread,
    Read,
    Whole,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableMarks {
    pub read: Vec<Hour>,
    pub unread: Vec<Hour>,
    pub whole: Vec<Hour>,
}

static NO_MARKS: TableMarks = TableMarks { read: Vec::new(), unread: Vec::new(), whole: Vec::new() };

impl Marks {
    pub fn of_rows(rows: impl IntoIterator<Item = (TableId, Hour, Mark)>) -> Result<Marks, String> {
        let mut rows: Vec<(TableId, Hour, Mark)> = rows.into_iter().collect();
        rows.sort_unstable();
        let mut tables: Vec<(TableId, TableMarks)> = Vec::new();
        for pair in rows.windows(2) {
            if (pair[0].0, pair[0].1) == (pair[1].0, pair[1].1) {
                return Err(format!("{:?} holds two read marks at hour {}", pair[0].0, pair[0].1));
            }
        }
        for (table, hour, mark) in rows {
            if tables.last().is_none_or(|(held, _)| *held != table) {
                tables.push((table, TableMarks::default()));
            }
            let Some((_, marks)) = tables.last_mut() else { continue };
            match mark {
                Mark::Unread => marks.unread.push(hour),
                Mark::Read => marks.read.push(hour),
                Mark::Whole => marks.whole.push(hour),
            }
        }
        Ok(Marks { tables })
    }

    pub fn of(&self, table: TableId) -> &TableMarks {
        self.tables.binary_search_by_key(&table, |(held, _)| *held).map_or(&NO_MARKS, |at| &self.tables[at].1)
    }

    pub fn held(&self) -> usize {
        self.tables.iter().map(|(_, marks)| (marks.read.capacity() + marks.unread.capacity() + marks.whole.capacity()) * std::mem::size_of::<Hour>()).sum::<usize>()
            + self.tables.capacity() * std::mem::size_of::<(TableId, TableMarks)>()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SampledAt {
    pub at: At,
    pub table: TableId,
    pub refresh: Refresh,
    pub marked: bool,
    pub read: bool,
    pub whole: bool,
    pub last: Option<Hour>,
    pub sampled: Sampled,
    pub slice_reads: Option<Arc<[(u32, Hour)]>>,
}

impl SampledAt {
    pub fn slice_read(&self, owner: u32) -> Option<Hour> {
        let reads = self.slice_reads.as_deref()?;
        reads.binary_search_by_key(&owner, |&(held, _)| held).ok().map(|at| reads[at].1)
    }

    pub fn for_owner(&self, owner: u32) -> Option<Hour> {
        self.slice_read(owner).or_else(|| self.sampled.for_owner(owner))
    }

    pub fn read_owner(&self, owner: u32) -> bool {
        if self.refresh != Refresh::Sliced || self.whole || !self.read {
            return self.read;
        }
        match self.slice_read(owner) {
            Some(hour) => hour == self.at.hour,
            None => owner as usize % SLOTS == self.at.hour.rem_euclid(PERIOD) as usize,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sampling {
    pub read: bool,
    pub whole: bool,
    pub last: Option<Hour>,
    pub sampled: Sampled,
}

fn holds(hours: &[Hour], hour: Hour) -> bool {
    hours.binary_search(&hour).is_ok()
}

fn latest(hours: &[Hour], floor: Hour, hour: Hour) -> Option<Hour> {
    let at = hours.partition_point(|&held| held <= hour);
    at.checked_sub(1).map(|at| hours[at]).filter(|&held| held >= floor)
}

fn slot_of(slot: u32) -> Hour {
    (slot % SLOTS as u32) as Hour
}

fn on_slot(hour: Hour, slot: Hour) -> Hour {
    hour - (hour - slot).rem_euclid(PERIOD)
}

fn scheduled_back(marks: &TableMarks, from: Hour, step: Hour, floor: Hour) -> Option<Hour> {
    let mut hour = from;
    while hour >= floor {
        if !holds(&marks.unread, hour) {
            return Some(hour);
        }
        hour = hour.checked_sub(step)?;
    }
    None
}

fn of_last(last: Option<Hour>) -> Sampled {
    last.map_or(Sampled::Unread, Sampled::Hour)
}

fn by_rule(refresh: Refresh, hour: Hour, floor: Hour) -> Sampling {
    match refresh {
        Refresh::Hourly | Refresh::Static => Sampling { read: true, whole: false, last: Some(hour), sampled: Sampled::Hour(hour) },
        Refresh::Daily { slot } => {
            let last = on_slot(hour, slot_of(slot)).max(floor);
            Sampling { read: last == hour, whole: false, last: Some(last), sampled: Sampled::Hour(last) }
        }
        Refresh::Sliced => {
            let slots = std::array::from_fn(|slot| Some(on_slot(hour, slot as Hour).max(floor)));
            Sampling { read: true, whole: false, last: Some(hour), sampled: Sampled::PerOwner { at: hour, slots } }
        }
    }
}

fn by_marks(refresh: Refresh, marks: &TableMarks, hour: Hour, floor: Hour) -> Sampling {
    let read = if holds(&marks.read, hour) || holds(&marks.whole, hour) {
        true
    } else if holds(&marks.unread, hour) {
        false
    } else {
        scheduled(refresh, hour)
    };
    let whole = holds(&marks.whole, hour);
    let off_rule = latest(&marks.read, floor, hour).max(latest(&marks.whole, floor, hour));
    match refresh {
        Refresh::Hourly => {
            let last = scheduled_back(marks, hour, 1, floor).max(off_rule);
            Sampling { read, whole, last, sampled: of_last(last) }
        }
        Refresh::Static => Sampling { read, whole, last: off_rule, sampled: of_last(off_rule) },
        Refresh::Daily { slot } => {
            let last = scheduled_back(marks, on_slot(hour, slot_of(slot)), PERIOD, floor).max(off_rule);
            Sampling { read, whole, last, sampled: of_last(last) }
        }
        Refresh::Sliced => {
            let last = scheduled_back(marks, hour, 1, floor).max(off_rule);
            let read_whole = latest(&marks.whole, floor, hour);
            let slots = std::array::from_fn(|slot| scheduled_back(marks, on_slot(hour, slot as Hour), PERIOD, floor).max(read_whole));
            Sampling { read, whole, last, sampled: Sampled::PerOwner { at: hour, slots } }
        }
    }
}

pub(crate) fn sampling(info: &TableInfo, marks: Option<&Marks>, hour: Hour, floor: Hour) -> Sampling {
    match marks {
        None => by_rule(info.refresh, hour, floor),
        Some(marks) => by_marks(info.refresh, marks.of(info.table), hour, floor),
    }
}

pub(crate) fn column_sampled(ctx: &Ctx<'_>, run: RunId, info: &TableInfo, hour: Hour, floor: Hour) -> Option<Sampled> {
    let marks = ctx.inner.marks(run).ok()?;
    Some(sampling(info, marks, hour, floor).sampled)
}

pub(crate) fn last_read(ctx: &Ctx<'_>, run: RunId, info: &TableInfo, hour: Hour, floor: Hour) -> Option<Hour> {
    let marks = ctx.inner.marks(run).ok()?;
    sampling(info, marks, hour, floor).last
}

fn slice_reads_table() -> TableId {
    TableId::from(replay_data::rows::TableId::SliceReads)
}

pub(crate) fn plan(ctx: &Ctx<'_>, needs: &mut Needs, at: &At, table: TableId) -> Result<Option<usize>, Refusal> {
    let placed = ctx.place(at)?;
    let run = placed.stretch.run;
    let (_, info) = ctx.table(run, table)?;
    if info.refresh != Refresh::Sliced || table.recorded().is_none() {
        return Ok(None);
    }
    let Some((_, reads)) = ctx.table_if_held(run, slice_reads_table())? else { return Ok(None) };
    if !has_values(&reads.standing_at(at.hour)) {
        return Ok(None);
    }
    needs.need(run, reads, Field::Value(0), at.hour).map(Some)
}

fn owners(table: TableId, plane: &Plane, keys: &KeyMap) -> Option<Arc<[(u32, Hour)]>> {
    let index = u128::from(table.recorded()?.index() as u32);
    let mut held: Vec<(u32, Hour)> = (0..plane.len())
        .filter(|&ordinal| plane.state(ordinal) == VALUE)
        .filter_map(|ordinal| {
            let key = keys.key(ordinal)?;
            let hour = match plane.cell(ordinal) {
                Cell::Value(Scalar::Int(hour)) => Hour::try_from(hour).ok()?,
                _ => return None,
            };
            (key >> 32 == index).then_some((key as u32, hour))
        })
        .collect();
    held.sort_unstable();
    Some(held.into())
}

pub(crate) fn answer(ctx: &Ctx<'_>, at: &At, table: TableId, slices: Option<(Arc<Plane>, Arc<KeyMap>)>) -> Result<SampledAt, Refusal> {
    let placed = ctx.place(at)?;
    let run = placed.stretch.run;
    let (_, info) = ctx.table(run, table)?;
    let marks = ctx.inner.marks(run).map_err(Refusal::from)?;
    let found = sampling(info, marks, at.hour, placed.readings_from());
    let slice_reads = slices.and_then(|(plane, keys)| owners(table, &plane, &keys));
    Ok(SampledAt { at: *at, table, refresh: info.refresh, marked: marks.is_some(), read: found.read, whole: found.whole, last: found.last, sampled: found.sampled, slice_reads })
}
