use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::sync::Arc;
use std::time::Instant;

use recording::{AliveAt, At, ColumnAt, ColumnId, Field, Generation, Interest, Keys, Line, LogAt, Moves, Reader, Refusal, Slot, Standing};
use replay_columnar::state::Kind;
use replay_data::{BranchId, Hour, rows::{LOGS, TableId}, scope::CaptureMode};
use viewer_unit_reads::counter_move::MovedHours;

use super::mirror::{Mirror, Mirrors, Names};
use super::views::Store;
use super::{Declaring, declare, hand_naval, merged};
use crate::layers::{Layer, Moving, Published, Read, Settling, Upstream, View};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unread {
    NotReady,
    Outside { first: Hour, last: Hour },
    Beyond { through: Hour },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayerAt {
    Shown(Hour),
    Waiting,
    NotReady,
    Refused(String),
}

struct Declared {
    table: TableId,
    read: Read,
    log: bool,
}

enum Asked<'r> {
    State(Slot<AliveAt<'r>>),
    Log(Result<Slot<LogAt>, Refusal>),
}

enum Answered<'r> {
    State(Result<AliveAt<'r>, Refusal>),
    Log(Result<LogAt, Refusal>),
}

impl Answered<'_> {
    fn refusal(&self) -> Option<&Refusal> {
        match self {
            Answered::State(answer) => answer.as_ref().err(),
            Answered::Log(answer) => answer.as_ref().err(),
        }
    }
}

fn lived_through(changes: &[(Hour, bool)], hour: Hour) -> bool {
    if changes.iter().any(|&(at, _)| at == hour) {
        return false;
    }
    match changes.iter().rev().find(|&&(at, _)| at < hour) {
        Some(&(_, alive)) => alive,
        None => changes.first().is_some_and(|&(_, alive)| !alive),
    }
}

fn log_ends(reader: &Reader, line: &Line, declared: &[Declared], hour: Hour, generation: &Generation, deadline: Option<Instant>) -> Vec<Result<u64, Refusal>> {
    if !declared.iter().any(|table| table.log) {
        return Vec::new();
    }
    let mut batch = reader.batch(generation);
    let asked: Vec<_> = declared.iter().filter(|table| table.log).map(|table| batch.born(line, recorded(table.table), hour..=hour)).collect();
    let mut answers = batch.run(deadline);
    asked
        .into_iter()
        .map(|slot| answers.take(slot).map(|births| births.stretches.iter().find(|(stretch, _)| stretch.first <= hour && hour <= stretch.last).map_or(0, |(_, rows)| rows.end)))
        .collect()
}

#[derive(Clone)]
pub struct Reading {
    reader: Reader,
    line: Line,
    kinds: Arc<Vec<Vec<Kind>>>,
    capture: Option<CaptureMode>,
}

impl Reading {
    pub fn new(reader: Reader, line: Line, kinds: Arc<Vec<Vec<Kind>>>, capture: Option<CaptureMode>) -> Self {
        Self { reader, line, kinds, capture }
    }

    pub fn tables(&self) -> HourTables {
        HourTables::new(self.reader.clone(), self.line.clone(), Arc::clone(&self.kinds), self.capture)
    }

    pub fn holds(&self, table: TableId) -> bool {
        self.reader.holds(recorded(table))
    }

    pub fn capture(&self) -> Option<CaptureMode> {
        self.capture
    }

    pub fn same(&self, other: &Self) -> bool {
        self.line.id == other.line.id && self.reader.revision() == other.reader.revision()
    }
}

pub struct HourTables {
    reader: Reader,
    line: Line,
    kinds: Arc<Vec<Vec<Kind>>>,
    capture: Option<CaptureMode>,
    declared: Vec<Declared>,
    interest: Vec<Interest>,
    names: Names,
    mirrors: Arc<Mirrors>,
    hour: Option<Hour>,
    standing_in: Vec<(TableId, Hour)>,
    reads: u64,
}

fn recorded(table: TableId) -> recording::TableId {
    recording::TableId::from(table)
}

fn column_of(table: TableId, field: Field) -> ColumnId {
    ColumnId { table: recorded(table), field }
}

fn value(column: usize) -> Field {
    Field::Value(u16::try_from(column).unwrap_or(u16::MAX))
}

fn refuse(reads: &mut [Result<BTreeSet<usize>, String>], ready: &mut [bool], at: usize, error: io::Error) {
    (reads[at], ready[at]) = (Err(error.to_string()), false);
}

fn named(refusal: &Refusal) -> String {
    match refusal {
        Refusal::Refused { name, detail } => format!("{name}: {detail}"),
        Refusal::Gap(gap) => format!("a gap in the recording: {}", gap.reason),
        Refusal::Outside { first, last } => format!("outside the recorded hours {first} to {last}"),
        Refusal::Beyond { through } => format!("beyond the last recorded hour {through}"),
        Refusal::Cancelled => "the read was cancelled".to_owned(),
        Refusal::Late => "the read was late".to_owned(),
    }
}

impl HourTables {
    pub fn new(reader: Reader, line: Line, kinds: Arc<Vec<Vec<Kind>>>, capture: Option<CaptureMode>) -> Self {
        Self { reader, line, kinds, capture, declared: Vec::new(), interest: Vec::new(), names: Names::default(), mirrors: Arc::default(), hour: None, standing_in: Vec::new(), reads: 0 }
    }

    pub fn reading(&self) -> Reading {
        Reading::new(self.reader.clone(), self.line.clone(), Arc::clone(&self.kinds), self.capture)
    }

    pub fn capture(&self) -> Option<CaptureMode> {
        self.capture
    }

    pub fn standing_in(&self) -> &[(TableId, Hour)] {
        &self.standing_in
    }

    pub fn declare_interest(&self) {
        self.reader.interest(&self.line, &self.interest);
    }

    pub fn reader(&self) -> &Reader {
        &self.reader
    }

    pub fn line(&self) -> &Line {
        &self.line
    }

    pub fn kinds(&self) -> &[Vec<Kind>] {
        &self.kinds
    }

    pub fn interest(&self) -> &[Interest] {
        &self.interest
    }

    pub fn hour(&self) -> Option<Hour> {
        self.hour
    }

    pub fn mirrors(&self) -> &Arc<Mirrors> {
        &self.mirrors
    }

    pub fn bytes(&self) -> usize {
        self.mirrors.iter().map(Mirror::bytes).sum::<usize>() + self.names.bytes()
    }

    pub fn declare(&mut self, reads: &BTreeMap<usize, Read>) {
        let kept: BTreeSet<usize> = reads.keys().copied().collect();
        let mirrors = Arc::make_mut(&mut self.mirrors);
        for gone in self.declared.iter().map(|declared| declared.table.index()).filter(|table| !kept.contains(table)) {
            drop(mirrors.remove(gone));
        }
        self.declared.clear();
        self.interest.clear();
        for (&index, read) in reads {
            let Some(&table) = TableId::ALL.get(index) else { continue };
            let kinds = self.kinds.get(index).map_or(&[][..], Vec::as_slice);
            let fits = mirrors.get(table).is_some_and(|mirror| mirror.held_columns().eq(read.columns.iter().copied().filter(|&column| column < kinds.len())) && mirror.keyed() == read.keyed);
            if !fits {
                drop(mirrors.insert(Box::new(Mirror::at_hour(table, kinds, &read.columns, &read.watched, read.keyed, self.capture))));
                self.hour = None;
            }
            let log = LOGS.contains(&table);
            if !log {
                self.interest.push(Interest { column: column_of(table, Field::Alive), keys: Keys::All });
                self.interest.extend(read.columns.iter().map(|&column| Interest { column: column_of(table, value(column)), keys: Keys::All }));
            }
            self.declared.push(Declared { table, read: read.clone(), log });
        }
    }

    pub fn read(&mut self, hour: Hour, generation: &Generation, deadline: Option<Instant>) -> Result<&Arc<Mirrors>, Unread> {
        let Self { reader, line, kinds, declared, names, mirrors, hour: held, standing_in, reads, .. } = self;
        let at = At { revision: reader.revision(), line: line.id, hour };
        let mut ends = log_ends(reader, line, declared, hour, generation, deadline).into_iter();
        let mut batch = reader.batch(generation);
        let asked: Vec<Asked<'_>> = declared
            .iter()
            .map(|table| {
                if table.log {
                    Asked::Log(ends.next().unwrap_or(Ok(0)).map(|end| batch.log(&at, recorded(table.table), 0..end)))
                } else {
                    Asked::State(batch.alive(&at, recorded(table.table), Keys::All))
                }
            })
            .collect();
        let columns_asked: Vec<_> = declared
            .iter()
            .filter(|table| !table.log)
            .flat_map(|table| table.read.columns.iter().map(move |&column| (table.table, column)))
            .map(|(table, column)| batch.column(&at, column_of(table, value(column)), Keys::All))
            .collect();
        let mut answers = batch.run(deadline);
        let tables: Vec<Answered<'_>> = asked
            .into_iter()
            .map(|asked| match asked {
                Asked::State(slot) => Answered::State(answers.take(slot)),
                Asked::Log(slot) => Answered::Log(slot.and_then(|slot| answers.take(slot))),
            })
            .collect();
        let columns: Vec<Result<ColumnAt<'_>, Refusal>> = columns_asked.into_iter().map(|slot| answers.take(slot)).collect();
        let refusals = tables.iter().filter_map(Answered::refusal).chain(columns.iter().filter_map(|answer| answer.as_ref().err()));
        let mut gap = false;
        for refusal in refusals {
            match refusal {
                Refusal::Late | Refusal::Cancelled => {
                    *held = None;
                    return Err(Unread::NotReady);
                }
                Refusal::Outside { first, last } => {
                    *held = None;
                    return Err(Unread::Outside { first: *first, last: *last });
                }
                Refusal::Beyond { through } => {
                    *held = None;
                    return Err(Unread::Beyond { through: *through });
                }
                Refusal::Gap(_) => gap = true,
                Refusal::Refused { .. } => {}
            }
        }
        let mut answered: Vec<ColumnAt<'_>> = Vec::new();
        let mut columns = columns.into_iter();
        let filling = Arc::make_mut(mirrors);
        *reads += 1;
        filling.set_epoch(*reads);
        standing_in.clear();
        for (table, answer) in declared.iter().zip(tables) {
            answered.clear();
            let mut refused = None;
            if !table.log {
                for answer in columns.by_ref().take(table.read.columns.len()) {
                    match answer {
                        Ok(column) => answered.push(column),
                        Err(refusal) => refused = refused.or_else(|| Some(named(&refusal))),
                    }
                }
            }
            let Some(mirror) = filling.get_mut(table.table) else { continue };
            let why = |refusal: String| format!("{:?} cannot be read: {refusal}", table.table);
            let table_kinds = kinds.get(table.table.index()).map_or(&[][..], Vec::as_slice);
            let alive = match answer {
                Answered::State(alive) => alive,
                Answered::Log(log) => {
                    match log {
                        _ if gap => mirror.fill_gap(hour),
                        Err(refusal) => mirror.fill_refused(&why(named(&refusal)), hour, names),
                        Ok(log) if matches!(log.standing, Standing::NotRecorded(_) | Standing::Unavailable(_)) => {
                            if let Some(from) = mirror.fill_standing_in(&log.standing, hour, names) {
                                standing_in.push((table.table, from));
                            }
                        }
                        Ok(log) => mirror.fill_log(table_kinds, &log, hour, names),
                    }
                    continue;
                }
            };
            match alive {
                _ if gap => mirror.fill_gap(hour),
                Err(refusal) => mirror.fill_refused(&why(named(&refusal)), hour, names),
                Ok(_) if refused.is_some() => mirror.fill_refused(&why(refused.take().unwrap_or_default()), hour, names),
                Ok(alive) if matches!(alive.standing, Standing::NotRecorded(_) | Standing::Unavailable(_)) => {
                    if let Some(from) = mirror.fill_standing_in(&alive.standing, hour, names) {
                        standing_in.push((table.table, from));
                    }
                }
                Ok(alive) => mirror.fill(table_kinds, &alive, &answered, hour, names),
            }
        }
        if !standing_in.is_empty() {
            viewer_runtime::view_record::add("map tables", "tables_standing_in", standing_in.len() as u64);
        }
        *held = Some(hour);
        Ok(mirrors)
    }
}

pub struct Composer {
    tables: HourTables,
    views: Store,
    branch: BranchId,
    declared: BTreeMap<usize, Read>,
    layers: Vec<Box<dyn Layer>>,
    names: Vec<&'static str>,
    view: View,
    layers_union: BTreeMap<usize, Read>,
    reads: Vec<Result<BTreeSet<usize>, String>>,
    upstream: Vec<Vec<usize>>,
    ready: Vec<bool>,
    composed: u64,
    hour: Option<Hour>,
    pending: Option<Hour>,
}

impl Composer {
    pub fn new(tables: HourTables, branch: BranchId, mut layers: Vec<Box<dyn Layer>>, view: View) -> Self {
        let names = layers.iter().map(|layer| layer.name()).collect();
        let views = Store::reading(tables.reading());
        let viewed: Vec<Option<String>> = layers.iter_mut().map(|layer| layer.views(&views).err().map(|error| error.to_string())).collect();
        let mut composer = Self { tables, views, branch, declared: BTreeMap::new(), layers, names, view, reads: Vec::new(), upstream: Vec::new(), ready: Vec::new(), composed: 0, hour: None, pending: None, layers_union: BTreeMap::new() };
        composer.declare();
        for (at, why) in viewed.into_iter().enumerate() {
            if let Some(why) = why {
                composer.reads[at] = Err(why);
            }
        }
        composer
    }

    fn declare(&mut self) {
        let kinds = Arc::clone(&self.tables.kinds);
        let Declaring { union, reads, upstream, .. } = declare(&kinds, &mut self.layers, &self.view);
        self.layers_union = union;
        self.ready = vec![false; self.layers.len()];
        (self.reads, self.upstream, self.hour) = (reads, upstream, None);
        self.redeclare();
    }

    fn redeclare(&mut self) {
        self.views.accept_asks();
        let union = merged(&self.layers_union, self.views.declarations());
        if union != self.declared || self.tables.interest().is_empty() {
            self.tables.declare(&union);
            self.tables.declare_interest();
            self.declared = union;
        }
    }

    pub fn set_view(&mut self, view: View) {
        if view != self.view {
            self.view = view;
            self.declare();
        }
    }

    pub fn tables(&self) -> &HourTables {
        &self.tables
    }

    pub fn views(&self) -> &Store {
        &self.views
    }

    pub fn layers(&self) -> &[Box<dyn Layer>] {
        &self.layers
    }

    pub fn hour(&self) -> Option<Hour> {
        self.hour
    }

    pub fn exact(&self, hour: Hour) -> bool {
        self.hour == Some(hour) && self.pending.is_none()
    }

    pub fn moved(&self, from: Hour, generation: &Generation, deadline: Option<Instant>) -> Result<MovedHours, Unread> {
        let Some(to) = self.hour.filter(|_| self.pending.is_none()) else { return Err(Unread::NotReady) };
        let mut moving: Vec<Moving> = Vec::new();
        for (at, layer) in self.layers.iter().enumerate() {
            if self.reads[at].is_ok()
                && self.ready[at]
                && let Some(held) = layer.moving()
                && !moving.iter().any(|kept| (kept.table, kept.province) == (held.table, held.province))
            {
                moving.push(held);
            }
        }
        let mut moved = MovedHours::default();
        if moving.is_empty() || from >= to {
            return Ok(moved);
        }
        let (reader, line) = (self.tables.reader(), self.tables.line());
        let (since, until) = (At { revision: reader.revision(), line: line.id, hour: from }, At { revision: reader.revision(), line: line.id, hour: to });
        let mut batch = reader.batch(generation);
        let asked: Vec<_> = moving
            .iter()
            .map(|held| (batch.moves(&since, &until, column_of(held.table, value(held.province))), batch.moves(&since, &until, column_of(held.table, Field::Alive))))
            .collect();
        let mut answers = batch.run(deadline);
        let mut taken = Vec::with_capacity(asked.len());
        for (province, alive) in asked {
            match (answers.take(province), answers.take(alive)) {
                (Ok(Moves::Set(province)), Ok(Moves::Set(alive))) => taken.push(Some((province, alive))),
                (Err(Refusal::Late | Refusal::Cancelled), _) | (_, Err(Refusal::Late | Refusal::Cancelled)) => return Err(Unread::NotReady),
                (Err(Refusal::Outside { first, last }), _) | (_, Err(Refusal::Outside { first, last })) => return Err(Unread::Outside { first, last }),
                (Err(Refusal::Beyond { through }), _) | (_, Err(Refusal::Beyond { through })) => return Err(Unread::Beyond { through }),
                _ => taken.push(None),
            }
        }
        for (held, answer) in moving.iter().zip(taken) {
            let Some((province, alive)) = answer else { continue };
            let mut lived: HashMap<recording::Key, Vec<(Hour, bool)>> = HashMap::new();
            for (hour, key, cell) in alive {
                lived.entry(key).or_default().push((hour, matches!(cell, recording::Cell::Value(_))));
            }
            for (hour, key, cell) in &province {
                let recording::Cell::Value(scalar) = cell else { continue };
                let Some(number) = scalar.number() else { continue };
                if lived.get(key).is_some_and(|changes| !lived_through(changes, *hour)) {
                    continue;
                }
                moved.note((held.unit)(*key as u64), *hour, number as u32);
            }
        }
        Ok(moved)
    }

    pub fn state(&self, at: usize) -> LayerAt {
        match (&self.reads[at], self.ready[at], self.pending, self.hour) {
            (Err(why), ..) => LayerAt::Refused(why.clone()),
            (Ok(_), _, Some(_), _) | (Ok(_), false, ..) | (Ok(_), true, None, None) => LayerAt::NotReady,
            (Ok(_), true, None, Some(hour)) => match self.layers[at].published() {
                Published::Current => LayerAt::Shown(hour),
                Published::At(_) | Published::Cadence(_) | Published::Nothing => LayerAt::Waiting,
            },
        }
    }

    pub fn compose(&mut self, hour: Hour, generation: &Generation, deadline: Option<Instant>) -> Result<(), Unread> {
        self.views.settled();
        self.redeclare();
        let Self { tables, views, branch, layers, names, reads, upstream, ready, composed, hour: shown, pending, .. } = self;
        let mirrors = match tables.read(hour, generation, deadline) {
            Ok(mirrors) => mirrors,
            Err(unread) => {
                *pending = Some(hour);
                return Err(unread);
            }
        };
        *composed += 1;
        views.read_anew();
        views.post(mirrors, hour, *branch, *composed, true);
        for at in 0..layers.len() {
            ready[at] = false;
            if reads[at].is_err() || upstream[at].iter().any(|&upper| !ready[upper]) {
                continue;
            }
            let (before, rest) = layers.split_at_mut(at);
            match rest[0].compose_with(mirrors, &Upstream::new(before)) {
                Ok(()) => ready[at] = true,
                Err(error) => refuse(reads, ready, at, error),
            }
        }
        views.made();
        let (mut joins, mut dated) = (vec![false; layers.len()], vec![false; layers.len()]);
        for at in 0..layers.len() {
            if !ready[at] {
                continue;
            }
            let (before, rest) = layers.split_at_mut(at);
            let (layer, above) = (&mut rest[0], Upstream::new(before));
            let settled = if layer.timed() {
                dated[at] = true;
                layer.settle_with(mirrors, &above, Settling::Whole)
            } else {
                match layer.ask(mirrors, &above) {
                    Ok(asked) => {
                        joins[at] = asked || upstream[at].iter().any(|&upper| joins[upper]);
                        if joins[at] { Ok(()) } else { layer.settle_with(mirrors, &above, Settling::Whole) }
                    }
                    Err(error) => Err(error),
                }
            };
            if let Err(error) = settled {
                refuse(reads, ready, at, error);
            }
        }
        hand_naval(names, layers, reads, ready);
        for at in 0..layers.len() {
            if dated[at] && ready[at]
                && let Err(error) = layers[at].timed_at(hour, *composed)
            {
                refuse(reads, ready, at, error);
            }
        }
        for at in 0..layers.len() {
            if !(joins[at] && ready[at]) {
                continue;
            }
            let (before, rest) = layers.split_at_mut(at);
            if let Err(error) = rest[0].join(mirrors, &Upstream::new(before), Settling::Whole) {
                refuse(reads, ready, at, error);
            }
        }
        for at in 0..layers.len() {
            if ready[at]
                && let Err(error) = layers[at].stage()
            {
                refuse(reads, ready, at, error);
            }
        }
        (*shown, *pending) = (Some(hour), None);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
