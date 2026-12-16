use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::sync::Arc;
use std::time::Instant;

use playhead::Step;
use playhead::changes::Changes;
use recording::{AliveAt, At, ColumnAt, ColumnId, Field, Generation, Interest, Keys, Line, LogAt, Moves, Reader, Refusal, Slot, Standing};
use replay_columnar::state::Kind;
use replay_data::{BranchId, Hour, rows::{LOGS, TableId}, scope::CaptureMode};
use viewer_unit_reads::counter_move::MovedHours;

use super::mirror::{Marks, Mirror, Mirrors, Names, Notes, Touched, Visited};
use super::views::Store;
use super::{Declaring, awake_mask, declare, hand_naval, merged};
use crate::layers::{Layer, Moving, Published, Read, Settling, Upstream, View};

pub enum Moved {
    Whole { behind: BTreeSet<usize> },
    Same,
    Step { step: Arc<Step>, reset: BTreeSet<usize>, widened: BTreeSet<usize>, visited: Visited, behind: BTreeSet<usize>, moved: Option<MovedHours> },
}

const MAX_WALK_HOURS: Hour = 48;

fn same_stretch(line: &Line, a: Hour, b: Hour) -> bool {
    let at = |hour| line.stretches.iter().position(|stretch| stretch.first <= hour && hour <= stretch.last);
    matches!((at(a), at(b)), (Some(x), Some(y)) if x == y)
}

fn steps_through(standing: &Standing) -> bool {
    matches!(standing, Standing::Complete | Standing::NotRecorded(_) | Standing::Unavailable(_))
}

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
    steps: bool,
    log: bool,
    at: Option<At>,
    widened_from: Option<At>,
    log_state: Option<(recording::RunId, u64, Standing)>,
}

enum Asked<'r> {
    State(Slot<AliveAt<'r>>),
    Log(Slot<recording::Births>, Slot<recording::Standings>),
}

enum Answered<'r> {
    State(Result<AliveAt<'r>, Refusal>),
    Log(Result<LogAt, Refusal>),
    LogUnchanged,
}

impl Answered<'_> {
    fn refusal(&self) -> Option<&Refusal> {
        match self {
            Answered::State(answer) => answer.as_ref().err(),
            Answered::Log(answer) => answer.as_ref().err(),
            Answered::LogUnchanged => None,
        }
    }
}

pub(super) fn lived_through(changes: &[(Hour, bool)], hour: Hour) -> bool {
    if changes.iter().any(|&(at, _)| at == hour) {
        return false;
    }
    match changes.iter().rev().find(|&&(at, _)| at < hour) {
        Some(&(_, alive)) => alive,
        None => changes.first().is_some_and(|&(_, alive)| !alive),
    }
}

#[derive(Clone)]
pub struct Reading {
    reader: Reader,
    line: Line,
    kinds: Arc<Vec<Vec<Kind>>>,
    capture: Option<CaptureMode>,
    names: Arc<std::sync::RwLock<Names>>,
}

impl Reading {
    pub fn new(reader: Reader, line: Line, kinds: Arc<Vec<Vec<Kind>>>, capture: Option<CaptureMode>) -> Self {
        Self { reader, line, kinds, capture, names: Arc::default() }
    }

    pub fn tables(&self) -> HourTables {
        let asker = self.reader.kept_asker();
        HourTables::with_asker(self.reader.clone(), asker, self.line.clone(), Arc::clone(&self.kinds), self.capture, Arc::clone(&self.names))
    }

    pub(super) fn secondary_tables(&self) -> HourTables {
        HourTables::with_asker(self.reader.clone(), self.reader.asker(), self.line.clone(), Arc::clone(&self.kinds), self.capture, Arc::clone(&self.names))
            .with_follow(recording::Follow::Capped)
    }

    pub fn holds(&self, table: TableId) -> bool {
        self.reader.holds(recorded(table))
    }

    pub fn capture(&self) -> Option<CaptureMode> {
        self.capture
    }

    pub(super) fn reader(&self) -> &Reader {
        &self.reader
    }

    pub(super) fn line(&self) -> &Line {
        &self.line
    }

    pub fn same(&self, other: &Self) -> bool {
        self.line.id == other.line.id && self.reader.revision() == other.reader.revision()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReadWork {
    pub batches: u64,
    pub state_tables_read: u64,
    pub log_tables_read: u64,
    pub columns_read: u64,
}

pub struct HourTables {
    reader: Reader,
    asker: Option<recording::Asker>,
    line: Line,
    kinds: Arc<Vec<Vec<Kind>>>,
    capture: Option<CaptureMode>,
    follow: recording::Follow,
    declared: Vec<Declared>,
    interest: Vec<Interest>,
    names: Arc<std::sync::RwLock<Names>>,
    mirrors: Arc<Mirrors>,
    shown: Option<At>,
    standing_in: Vec<(TableId, Hour)>,
    seek: u64,
    marks: Marks,
    visited: Visited,
    read_work: ReadWork,
    #[cfg(test)]
    log_reads: u64,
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
        Refusal::Superseded => "the read was asked of a revision the recorder rewrote".to_owned(),
    }
}

struct Answer<'r> {
    table: Answered<'r>,
    columns: Vec<Result<ColumnAt<'r>, Refusal>>,
}

struct Walk {
    hours: Vec<Changes>,
    alive: Option<Vec<u32>>,
    columns: Vec<Option<Vec<u32>>>,
    late: bool,
    broken: bool,
}

impl Walk {
    fn touched(&self) -> Touched<'_> {
        if self.broken {
            return Touched { alive: None, columns: self.columns.iter().map(|_| None).collect() };
        }
        Touched { alive: self.alive.as_deref(), columns: self.columns.iter().map(Option::as_deref).collect() }
    }

    fn add(&mut self, touched: &Touched<'_>) {
        fn union(into: &mut Option<Vec<u32>>, touched: Option<&[u32]>) {
            match (into.as_mut(), touched) {
                (Some(held), Some(more)) => held.extend_from_slice(more),
                (_, None) => *into = None,
                (None, Some(_)) => {}
            }
        }
        union(&mut self.alive, touched.alive);
        for (into, &touched) in self.columns.iter_mut().zip(&touched.columns) {
            union(into, touched);
        }
    }
}

fn has_row_changes(changes: &Changes) -> bool {
    !changes.inserted().is_empty() || !changes.deleted().is_empty() || changes.columns().iter().any(|written| !written.is_empty())
}

struct Walking<'a, 'r> {
    reader: &'r Reader,
    at: &'a At,
    generation: &'a Generation,
    deadline: Option<Instant>,
    follow: recording::Follow,
}

impl<'r> Walking<'_, 'r> {
    #[expect(clippy::too_many_arguments, reason = "the declared tables, where each stands, which are walked, their kinds and mirrors, the shared text and mark tables and the two outputs are one walk")]
    fn walk(&self, declared: &[Declared], froms: &[Option<At>], walked: &[bool], kinds: &[Vec<Kind>], mirrors: &Mirrors, names: &mut Names, marks: &mut Marks, answered: &mut [Option<Answer<'r>>], walks: &mut [Option<Walk>]) {
        let mut scratch: Vec<Option<Mirror>> = declared.iter().zip(walked).map(|(table, &walked)| walked.then(|| mirrors.get(table.table).cloned()).flatten()).collect();
        let mut first = self.at.hour;
        for (index, table) in declared.iter().enumerate() {
            let Some(from) = froms[index].filter(|_| walked[index]) else { continue };
            first = first.min(from.hour + 1);
            walks[index] = Some(Walk { hours: Vec::new(), alive: Some(Vec::new()), columns: table.read.columns.iter().map(|_| Some(Vec::new())).collect(), late: false, broken: scratch[index].is_none() });
        }
        for hour in first..=self.at.hour {
            let at = At { hour, ..*self.at };
            let mut batch = self.reader.batch(self.generation);
            batch.follow(self.follow);
            let mut asked = Vec::new();
            for (index, table) in declared.iter().enumerate() {
                let walking = walks[index].as_ref().is_some_and(|walk| !walk.late) && froms[index].is_some_and(|from| from.hour < hour);
                if walking {
                    let alive = batch.alive(&at, recorded(table.table), Keys::All);
                    let columns: Vec<_> = table.read.columns.iter().map(|&column| batch.column(&at, column_of(table.table, value(column)), Keys::All)).collect();
                    asked.push((index, alive, columns));
                }
            }
            if asked.is_empty() {
                continue;
            }
            let mut answers = batch.run(self.deadline);
            for (index, alive, columns) in asked {
                let alive = answers.take(alive);
                let columns: Vec<Result<ColumnAt<'r>, Refusal>> = columns.into_iter().map(|slot| answers.take(slot)).collect();
                let Some(walk) = walks[index].as_mut() else { continue };
                let refusals: Vec<&Refusal> = alive.as_ref().err().into_iter().chain(columns.iter().filter_map(|column| column.as_ref().err())).collect();
                if refusals.iter().any(|refusal| matches!(refusal, Refusal::Late | Refusal::Cancelled | Refusal::Superseded)) {
                    walk.late = true;
                    continue;
                }
                let table_kinds = kinds.get(declared[index].table.index()).map_or(&[][..], Vec::as_slice);
                match (&alive, scratch[index].as_mut()) {
                    (Ok(read), Some(mirror)) if refusals.is_empty() && !walk.broken && steps_through(&read.standing) && mirror.stands_as(&read.standing, names) => {
                        let held: Vec<ColumnAt<'r>> = columns.iter().filter_map(|column| column.as_ref().ok().cloned()).collect();
                        let touched = Touched::of(read, &held, hour - 1);
                        walk.add(&touched);
                        match mirror.step(table_kinds, read, &held, &touched, hour - 1, hour, names, marks) {
                            Ok((changes, _)) if !has_row_changes(&changes) => {
                                mirror.apply(&changes);
                            }
                            Ok((changes, _)) => {
                                mirror.apply(&changes);
                                walk.hours.push(changes);
                            }
                            Err(_) => walk.broken = true,
                        }
                    }
                    _ => walk.broken = true,
                }
                if hour == self.at.hour {
                    answered[index] = Some(Answer { table: Answered::State(alive), columns });
                }
            }
        }
        for (index, walk) in walks.iter_mut().enumerate() {
            if let Some(walk) = walk.as_mut()
                && walk.broken
            {
                walk.hours.clear();
                if answered[index].is_none() {
                    walk.late = true;
                }
            }
        }
    }
}

impl HourTables {
    pub fn new(reader: Reader, line: Line, kinds: Arc<Vec<Vec<Kind>>>, capture: Option<CaptureMode>) -> Self {
        let asker = reader.kept_asker();
        Self::with_asker(reader, asker, line, kinds, capture, Arc::default())
    }

    fn with_asker(reader: Reader, asker: recording::Asker, line: Line, kinds: Arc<Vec<Vec<Kind>>>, capture: Option<CaptureMode>, names: Arc<std::sync::RwLock<Names>>) -> Self {
        Self {
            asker: Some(asker),
            reader,
            line,
            kinds,
            capture,
            follow: recording::Follow::Own,
            declared: Vec::new(),
            interest: Vec::new(),
            names,
            mirrors: Arc::default(),
            shown: None,
            standing_in: Vec::new(),
            seek: 0,
            marks: Marks::default(),
            visited: Visited::default(),
            read_work: ReadWork::default(),
            #[cfg(test)]
            log_reads: 0,
        }
    }

    pub(super) fn clear_for_pause(&mut self) {
        self.declared.clear();
        self.interest.clear();
        self.mirrors = Arc::default();
        self.marks = Marks::default();
        self.shown = None;
        self.standing_in.clear();
        self.declare_interest();
    }

    #[cfg(test)]
    pub fn log_reads(&self) -> u64 {
        self.log_reads
    }

    pub fn with_follow(mut self, follow: recording::Follow) -> Self {
        self.follow = follow;
        self
    }

    pub fn seek(&self) -> u64 {
        self.seek
    }

    pub fn visited(&self) -> Visited {
        self.visited
    }

    pub fn read_work(&self) -> ReadWork {
        self.read_work
    }

    pub fn forget(&mut self) {
        self.shown = None;
        for table in &mut self.declared {
            table.at = None;
            table.log_state = None;
        }
    }

    pub fn read_hour(&self) -> Option<Hour> {
        self.shown.filter(|shown| shown.line == self.line.id && shown.revision == self.reader.revision()).map(|shown| shown.hour)
    }

    pub fn behind(&self) -> BTreeSet<usize> {
        let shown = self.shown;
        self.declared.iter().filter(|table| shown.is_none() || table.at != shown).map(|table| table.table.index()).collect()
    }

    pub fn reading(&self) -> Reading {
        Reading {
            reader: self.reader.clone(),
            line: self.line.clone(),
            kinds: Arc::clone(&self.kinds),
            capture: self.capture,
            names: Arc::clone(&self.names),
        }
    }

    pub fn capture(&self) -> Option<CaptureMode> {
        self.capture
    }

    pub fn standing_in(&self) -> &[(TableId, Hour)] {
        &self.standing_in
    }

    pub fn declare_interest(&self) {
        if let Some(asker) = &self.asker {
            asker.declare(&self.line, &self.interest);
        }
    }

    pub(super) fn resume_following(&mut self) {
        if self.asker.is_none() {
            self.asker = Some(self.reader.kept_asker());
            self.declare_interest();
        }
    }

    pub(super) fn stop_following(&mut self) {
        self.asker = None;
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
        let shown = self.shown.filter(|shown| shown.line == self.line.id && shown.revision == self.reader.revision())?;
        self.declared.iter().all(|table| table.at == Some(shown)).then_some(shown.hour)
    }

    pub fn uniform_hour(&self, subset: &BTreeSet<usize>) -> Option<Hour> {
        let revision = self.reader.revision();
        let line = self.line.id;
        let mut common: Option<Hour> = None;
        for table in &self.declared {
            if !subset.contains(&table.table.index()) {
                continue;
            }
            let at = table.at.filter(|at| at.revision == revision && at.line == line)?;
            match common {
                None => common = Some(at.hour),
                Some(hour) if hour == at.hour => {}
                Some(_) => return None,
            }
        }
        common.or_else(|| self.read_hour())
    }

    pub fn mirrors(&self) -> &Arc<Mirrors> {
        &self.mirrors
    }

    pub fn lend(&mut self, mirrors: &mut Arc<Mirrors>) {
        std::mem::swap(&mut self.mirrors, mirrors);
    }

    pub fn bytes(&self) -> usize {
        self.mirrors.iter().map(Mirror::bytes).sum::<usize>()
            + self.names.read().unwrap_or_else(std::sync::PoisonError::into_inner).bytes()
            + self.marks.bytes()
    }

    pub fn declare(&mut self, reads: &BTreeMap<usize, Read>) {
        let kept: BTreeSet<usize> = reads.keys().copied().collect();
        let stepping: BTreeSet<usize> = self.declared.iter().filter(|declared| declared.steps).map(|declared| declared.table.index()).collect();
        let stood: BTreeMap<usize, (Option<At>, Option<At>, Option<(recording::RunId, u64, Standing)>)> = self
            .declared
            .iter()
            .filter_map(|declared| {
                let any = declared.at.or(declared.widened_from)?;
                Some((declared.table.index(), (declared.at, Some(any), declared.log_state.clone())))
            })
            .collect();
        let mirrors = Arc::make_mut(&mut self.mirrors);
        for decl in self.declared.drain(..) {
            let index = decl.table.index();
            if !kept.contains(&index) {
                mirrors.drop_table(index);
            }
        }
        self.interest.clear();
        for (&index, read) in reads {
            let Some(&table) = TableId::ALL.get(index) else { continue };
            let kinds = self.kinds.get(index).map_or(&[][..], Vec::as_slice);
            let exact_fit = mirrors.get(table).is_some_and(|mirror| {
                mirror.held_columns().eq(read.columns.iter().copied().filter(|&column| column < kinds.len()))
                    && mirror.keyed() == read.keyed
            });
            let covered_fit = !exact_fit
                && stood.get(&index).is_some_and(|(at, _, _)| at.is_some())
                && mirrors.get(table).is_some_and(|mirror| mirror.covers_columns(kinds, &read.columns, read.keyed));
            if covered_fit
                && let Some(mirror) = mirrors.get_mut(table)
            {
                mirror.shrink_to(kinds, &read.columns, &read.watched, read.keyed);
            }
            let fits = exact_fit || covered_fit;
            let widened_from = if fits {
                stood.get(&index).and_then(|(at, any, _)| if at.is_none() { *any } else { None })
            } else {
                let prev_at = stood.get(&index).and_then(|(_, any, _)| *any);
                drop(mirrors.insert(Box::new(Mirror::at_hour(table, kinds, &read.columns, &read.watched, read.keyed, self.capture))));
                prev_at
            };
            let log = LOGS.contains(&table);
            if !log {
                self.interest.push(Interest { column: column_of(table, Field::Alive), keys: Keys::All });
                if !read.columns.is_empty() && self.line.stretches.iter().any(|stretch| {
                    self.reader.run(stretch.run).and_then(|run| run.table(recorded(table))).is_some_and(|info| info.truncatable)
                }) {
                    self.interest.push(Interest { column: column_of(table, Field::Read), keys: Keys::All });
                }
                self.interest.extend(read.columns.iter().map(|&column| Interest { column: column_of(table, value(column)), keys: Keys::All }));
            }
            let (at, log_state) = match stood.get(&index).filter(|_| fits) {
                Some((at, _, log_state)) => (*at, log_state.clone()),
                None => (None, None),
            };
            self.declared.push(Declared { table, read: read.clone(), steps: !log && fits && stepping.contains(&index), log, at, widened_from, log_state });
        }
    }

    pub fn advance(&mut self, hour: Hour, generation: &Generation, deadline: Option<Instant>, notes: &mut dyn Notes) -> Result<Moved, Unread> {
        self.advance_with(hour, generation, deadline, notes, None, &[], false)
    }

    #[expect(clippy::too_many_arguments, reason = "target hour, generation, deadline, view notes, optional table subset, moving columns and seek flag are one advance")]
    pub fn advance_with(&mut self, hour: Hour, generation: &Generation, deadline: Option<Instant>, notes: &mut dyn Notes, only: Option<&BTreeSet<usize>>, moving: &[Moving], sought: bool) -> Result<Moved, Unread> {
        if only.is_none() && self.hour() == Some(hour) {
            return Ok(Moved::Same);
        }
        self.answer(hour, generation, deadline, false, notes, only, moving, sought)
    }

    pub fn read(&mut self, hour: Hour, generation: &Generation, deadline: Option<Instant>) -> Result<&Arc<Mirrors>, Unread> {
        self.forget();
        match self.answer(hour, generation, deadline, true, &mut (), None, &[], true)? {
            Moved::Whole { behind } | Moved::Step { behind, .. } if !behind.is_empty() => Err(Unread::NotReady),
            _ => Ok(&self.mirrors),
        }
    }

    pub fn apply_prepared(&mut self, hour: Hour, step: &Arc<Step>, resets: Vec<Box<Mirror>>, notes: &mut dyn Notes, tables: &BTreeSet<usize>) {
        let at = At { revision: self.reader.revision(), line: self.line.id, hour };
        let filling = Arc::make_mut(&mut self.mirrors);
        for mirror in resets {
            let _ = filling.insert(mirror);
        }
        filling.apply_noted(step, notes);
        for declared in &mut self.declared {
            if !tables.contains(&declared.table.index()) {
                continue;
            }
            declared.at = Some(at);
            if let Some(mirror) = filling.get_mut(declared.table) {
                mirror.set_head(hour);
                mirror.reached(hour);
                declared.steps = !declared.log && mirror.steps_from();
            }
        }
        self.standing_in.retain(|(table, _)| !tables.contains(&table.index()));
        for &index in tables {
            if let Some(&table) = TableId::ALL.get(index)
                && let Some(mirror) = filling.get(table)
                && !mirror.complete()
                && let Some(from) = mirror.standing_in()
            {
                self.standing_in.push((table, from));
            }
        }
        self.shown = Some(at);
    }

    #[expect(clippy::too_many_arguments, reason = "target hour, generation, deadline, whole flag, view notes, optional table subset, moving columns and seek flag are one answer")]
    fn answer(&mut self, hour: Hour, generation: &Generation, deadline: Option<Instant>, whole_only: bool, notes: &mut dyn Notes, only: Option<&BTreeSet<usize>>, moving: &[Moving], sought: bool) -> Result<Moved, Unread> {
        let Self { reader, line, kinds, follow, declared, names: names_mutex, mirrors, shown, standing_in, seek, marks, visited, read_work, .. } = self;
        #[cfg(test)]
        let log_reads = &mut self.log_reads;
        let at = At { revision: reader.revision(), line: line.id, hour };
        let from_any: Vec<Option<At>> = declared
            .iter()
            .map(|table| table.at.filter(|from| from.line == at.line && from.revision == at.revision && same_stretch(line, from.hour, hour)))
            .collect();
        let froms: Vec<Option<At>> = from_any.iter().map(|from| from.filter(|from| from.hour <= hour)).collect();
        let wanted: Vec<bool> = declared
            .iter()
            .zip(&from_any)
            .map(|(table, from)| only.is_none_or(|mask| mask.contains(&table.table.index())) && from.is_none_or(|from| from.hour != hour))
            .collect();
        if !wanted.contains(&true) {
            *shown = Some(at);
            return Ok(Moved::Same);
        }
        let want_hourly_events: Vec<bool> = declared
            .iter()
            .zip(&froms)
            .zip(&wanted)
            .map(|((table, from), &wanted)| {
                wanted && !table.log && table.read.hourly && table.steps && from.is_some_and(|from| hour - from.hour > 1 && !((sought || only.is_some()) && hour - from.hour > MAX_WALK_HOURS))
            })
            .collect();
        let want_move_table = |table: TableId, from: Option<At>, is_wanted: bool| -> bool {
            !sought && is_wanted && from.is_some_and(|from| hour > from.hour) && moving.iter().any(|held| held.table == table)
        };
        let mut batch = reader.batch(generation);
        batch.follow(*follow);
        let kept: Vec<Option<Asked<'_>>> = declared
            .iter()
            .enumerate()
            .map(|(index, table)| {
                wanted[index].then(|| {
                    if table.log {
                        Asked::Log(batch.born(line, recorded(table.table), hour..=hour), batch.standings(line, recorded(table.table), hour..=hour))
                    } else if want_hourly_events[index] || want_move_table(table.table, froms[index], wanted[index]) {
                        Asked::State(batch.alive_events(&at, recorded(table.table), Keys::All))
                    } else {
                        Asked::State(batch.alive(&at, recorded(table.table), Keys::All))
                    }
                })
            })
            .collect();
        let columns_asked: Vec<Vec<_>> = declared
            .iter()
            .enumerate()
            .map(|(index, table)| {
                if !wanted[index] || table.log {
                    return Vec::new();
                }
                let move_table = want_move_table(table.table, froms[index], wanted[index]);
                table
                    .read
                    .columns
                    .iter()
                    .map(|&column| {
                        let events = want_hourly_events[index] || (move_table && moving.iter().any(|held| held.table == table.table && held.province == column));
                        if events {
                            batch.column_events(&at, column_of(table.table, value(column)), Keys::All)
                        } else {
                            batch.column(&at, column_of(table.table, value(column)), Keys::All)
                        }
                    })
                    .collect()
            })
            .collect();
        let state_tables_asked = declared.iter().enumerate().filter(|(i, table)| wanted[*i] && !table.log).count() as u64;
        let columns_asked_count: u64 = columns_asked.iter().map(|cols| cols.len() as u64).sum();
        read_work.batches += 1;
        read_work.state_tables_read += state_tables_asked;
        read_work.columns_read += columns_asked_count;
        let _first_read = (*seek == 0 && shown.is_none()).then(|| viewer_runtime::load_record::stage("side.first_read"));
        let mut answers = batch.run(deadline);
        drop(_first_read);
        let mut answered: Vec<Option<Answer<'_>>> = Vec::with_capacity(declared.len());
        let mut pending_logs: Vec<(usize, u64)> = Vec::new();
        for (index, (asked, columns)) in kept.into_iter().zip(columns_asked).enumerate() {
            let entry = match asked {
                None => None,
                Some(Asked::State(slot)) => Some(Answer {
                    table: Answered::State(answers.take(slot)),
                    columns: columns.into_iter().map(|slot| answers.take(slot)).collect(),
                }),
                Some(Asked::Log(born_slot, standing_slot)) => match (answers.take(born_slot), answers.take(standing_slot)) {
                    (Err(refusal), _) | (_, Err(refusal)) => Some(Answer { table: Answered::Log(Err(refusal)), columns: Vec::new() }),
                    (Ok(births), Ok(standings)) => {
                        let stretch_info = births.stretches.iter().find(|(stretch, _)| stretch.first <= hour && hour <= stretch.last);
                        let end = stretch_info.map_or(0, |(_, rows)| rows.end);
                        let stood = standings.runs.iter().find(|run| run.first <= hour && hour <= run.last).map(|run| &run.stood);
                        let unchanged_empty = !whole_only
                            && from_any[index].is_some()
                            && end == 0
                            && matches!(stood, Some(recording::Stood::Held { run, standing }) if declared[index].log_state.as_ref() == Some(&(*run, 0, standing.clone())));
                        if unchanged_empty {
                            Some(Answer { table: Answered::LogUnchanged, columns: Vec::new() })
                        } else if end == 0
                            && let Some(recording::Stood::Held { run, standing }) = stood
                        {
                            Some(Answer {
                                table: Answered::Log(Ok(recording::LogAt {
                                    at,
                                    run: *run,
                                    standing: standing.clone(),
                                    columns: 0,
                                    rows: Vec::new(),
                                    cells: Vec::new(),
                                })),
                                columns: Vec::new(),
                            })
                        } else {
                            pending_logs.push((index, end));
                            None
                        }
                    }
                },
            };
            answered.push(entry);
        }
        drop(answers);
        let overlap_logs = deadline.is_none()
            && !pending_logs.is_empty()
            && pending_logs.len() < wanted.iter().filter(|&&w| w).count();
        if !pending_logs.is_empty() && !overlap_logs {
            let mut log_batch = reader.batch(generation);
            log_batch.follow(*follow);
            let slots: Vec<_> = pending_logs.iter().map(|&(index, end)| (index, log_batch.log(&at, recorded(declared[index].table), 0..end))).collect();
            read_work.batches += 1;
            read_work.log_tables_read += slots.len() as u64;
            #[cfg(test)]
            {
                *log_reads += slots.len() as u64;
            }
            let mut log_answers = log_batch.run(deadline);
            for (index, slot) in slots {
                answered[index] = Some(Answer { table: Answered::Log(log_answers.take(slot)), columns: Vec::new() });
            }
        }
        let overlapped_log_asks: Vec<(usize, recording::TableId, u64)> = if overlap_logs {
            read_work.batches += 1;
            read_work.log_tables_read += pending_logs.len() as u64;
            #[cfg(test)]
            {
                *log_reads += pending_logs.len() as u64;
            }
            pending_logs.iter().map(|&(index, end)| (index, recorded(declared[index].table), end)).collect()
        } else {
            Vec::new()
        };
        let follow_copy = *follow;
        let reader_ref: &recording::Reader = &*reader;
        std::thread::scope(|log_scope| {
        let log_thread = (!overlapped_log_asks.is_empty()).then(|| {
            let asks = &overlapped_log_asks;
            log_scope.spawn(move || {
                let mut log_batch = reader_ref.batch(generation);
                log_batch.follow(follow_copy);
                let slots: Vec<_> = asks.iter().map(|&(index, table, end)| (index, log_batch.log(&at, table, 0..end))).collect();
                let mut log_answers = log_batch.run(None);
                slots.into_iter().map(|(index, slot)| (index, log_answers.take(slot))).collect::<Vec<_>>()
            })
        });
        let mut names_guard = names_mutex.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let names = &mut *names_guard;
        let mut event_hours: Vec<Option<Vec<Changes>>> = (0..declared.len()).map(|_| None).collect();
        let mut fallback_walk = vec![false; declared.len()];
        for index in 0..declared.len() {
            if !want_hourly_events[index] {
                continue;
            }
            let Some(from) = froms[index] else { continue };
            let Some(Answer { table: Answered::State(Ok(alive)), columns }) = answered[index].as_ref() else { continue };
            if columns.iter().any(Result::is_err) || !steps_through(&alive.standing) {
                continue;
            }
            let Some(mirror) = mirrors.get(declared[index].table) else { continue };
            if !mirror.steps_from() || !mirror.stands_as(&alive.standing, names) {
                continue;
            }
            let held: Vec<ColumnAt<'_>> = columns.iter().filter_map(|column| column.as_ref().ok().cloned()).collect();
            let table_kinds = kinds.get(declared[index].table.index()).map_or(&[][..], Vec::as_slice);
            match mirror.step_from_events(table_kinds, alive, &held, from.hour, names) {
                Ok(Some(built)) => event_hours[index] = Some(built),
                Ok(None) if hour - from.hour <= MAX_WALK_HOURS => fallback_walk[index] = true,
                Ok(None) | Err(_) => {}
            }
        }
        let mut walks: Vec<Option<Walk>> = declared.iter().map(|_| None).collect();
        if fallback_walk.contains(&true) {
            let walking = Walking { reader: reader_ref, at: &at, generation, deadline, follow: *follow };
            walking.walk(declared, &froms, &fallback_walk, kinds, mirrors, names, marks, &mut answered, &mut walks);
        }
        let mut gap = false;
        let mut late: Vec<bool> = walks.iter().map(|walk| walk.as_ref().is_some_and(|walk| walk.late)).collect();
        for (index, answer) in answered.iter().enumerate() {
            let Some(answer) = answer else { continue };
            let refusals = answer.table.refusal().into_iter().chain(answer.columns.iter().filter_map(|column| column.as_ref().err()));
            for refusal in refusals {
                match refusal {
                    Refusal::Late | Refusal::Cancelled | Refusal::Superseded => late[index] = true,
                    Refusal::Outside { first, last } => {
                        let (first, last) = (*first, *last);
                        *shown = None;
                        declared.iter_mut().for_each(|table| {
                            table.at = None;
                            table.log_state = None;
                        });
                        return Err(Unread::Outside { first, last });
                    }
                    Refusal::Beyond { through } => {
                        let through = *through;
                        *shown = None;
                        declared.iter_mut().for_each(|table| {
                            table.at = None;
                            table.log_state = None;
                        });
                        return Err(Unread::Beyond { through });
                    }
                    Refusal::Gap(_) => gap = true,
                    Refusal::Refused { .. } => {}
                }
            }
        }
        let taken: Vec<bool> = answered.iter().zip(&late).map(|(answer, &late)| answer.is_some() && !late).collect();
        if (whole_only && late.contains(&true)) || (wanted.iter().any(|&wanted| wanted) && !taken.contains(&true)) {
            return Err(Unread::NotReady);
        }
        let mut derived_moved = if moving.is_empty() || sought || gap {
            Some(MovedHours::default())
        } else {
            let mut built = MovedHours::default();
            let mut complete = true;
            for held in moving {
                let Some(index) = declared.iter().position(|table| table.table == held.table) else {
                    complete = false;
                    break;
                };
                if !taken[index] {
                    complete = false;
                    break;
                }
                let Some(from) = froms[index].filter(|from| from.hour < hour) else {
                    continue;
                };
                let Some(col_pos) = declared[index].read.columns.iter().position(|&col| col == held.province) else {
                    complete = false;
                    break;
                };
                let Some(Answer { table: Answered::State(Ok(alive)), columns }) = answered[index].as_ref() else {
                    complete = false;
                    break;
                };
                let Some(Ok(prov)) = columns.get(col_pos) else {
                    complete = false;
                    break;
                };
                let Some(mirror) = mirrors.get(held.table) else {
                    complete = false;
                    break;
                };
                if !mirror.steps_from() || !mirror.stands_as(&alive.standing, names) || !mirror.moved_from_events(alive, held.province, prov, from.hour, held.unit, &mut built) {
                    complete = false;
                    break;
                }
            }
            complete.then_some(built)
        };
        let all_fresh = from_any.iter().zip(&taken).all(|(from, &taken)| !taken || from.is_none())
            && (!overlap_logs || pending_logs.iter().all(|&(idx, _)| from_any[idx].is_none()));
        let any_at_same_hour = declared.iter().any(|table| table.at == Some(at));
        let whole = gap || (all_fresh && !any_at_same_hour && (shown.is_none() || only.is_none()));
        if whole {
            derived_moved = None;
        }
        let _first_fill = (whole && *seek == 0).then(|| viewer_runtime::load_record::stage("side.first_fill"));
        let filling = Arc::make_mut(mirrors);
        if whole {
            *seek += 1;
            filling.set_epoch(*seek);
        }
        if only.is_some() || !whole {
            let untaken: BTreeSet<TableId> = declared
                .iter()
                .enumerate()
                .zip(&taken)
                .filter(|&((idx, _), &t)| !t && (!overlap_logs || !pending_logs.iter().any(|&(p, _)| p == idx)))
                .map(|((_, d), _)| d.table)
                .collect();
            standing_in.retain(|(table, _)| untaken.contains(table));
        } else {
            standing_in.clear();
        }
        let mut reset = BTreeSet::new();
        let mut widened = BTreeSet::new();
        let (mut tables, mut hours) = (Vec::new(), Vec::new());
        let mut seen = Visited::default();
        let mut first = hour;
        let mut parallel_fills: Vec<(TableId, Box<Mirror>, AliveAt<'_>, Vec<ColumnAt<'_>>, Option<Hour>, Option<Arc<Mirror>>)> = Vec::new();
        struct PendingStep<'a> {
            index: usize,
            mirror: Box<Mirror>,
            alive: AliveAt<'a>,
            held_columns: Vec<ColumnAt<'a>>,
            from_hour: Hour,
            one_hour: bool,
            hourly: bool,
            fast_skip_hourly: bool,
            built_events: Option<Vec<Changes>>,
            walk: Option<Walk>,
        }
        let mut parallel_steps: Vec<PendingStep<'_>> = Vec::new();
        for (index, (((((table, answer), from), any_from), &taken), walk)) in declared.iter_mut().zip(answered).zip(&froms).zip(&from_any).zip(&taken).zip(walks).enumerate() {
            let Some(Answer { table: answer, columns }) = answer.filter(|_| taken) else { continue };
            table.at = Some(at);
            let from = from.filter(|_| !gap);
            let any_from = any_from.filter(|_| !gap);
            if let Some(from) = from {
                first = first.min(from.hour + 1);
            }
            let mut refused = None;
            let mut held_columns: Vec<ColumnAt<'_>> = Vec::with_capacity(columns.len());
            for column in columns {
                match column {
                    Ok(column) => held_columns.push(column),
                    Err(refusal) => refused = refused.or_else(|| Some(named(&refusal))),
                }
            }
            let Some(mirror) = filling.get(table.table) else { continue };
            let table_kinds = kinds.get(table.table.index()).map_or(&[][..], Vec::as_slice);
            let alive = match answer {
                Answered::State(alive) => alive,
                Answered::LogUnchanged => {
                    let mirror = filling.get_mut(table.table).expect("mirror checked above");
                    mirror.set_head(hour);
                    mirror.reached(hour);
                    if !mirror.complete()
                        && let Some(from_hour) = mirror.standing_in()
                    {
                        standing_in.push((table.table, from_hour));
                    }
                    continue;
                }
                Answered::Log(log) => {
                    let widened_same = table.widened_from.take() == Some(at) && !gap;
                    if !whole {
                        if widened_same {
                            widened.insert(table.table.index());
                        } else {
                            reset.insert(table.table.index());
                        }
                    }
                    table.log_state = None;
                    let why = |refusal: String| format!("{:?} cannot be read: {refusal}", table.table);
                    let mirror = filling.get_mut(table.table).expect("mirror checked above");
                    match log {
                        _ if gap => mirror.fill_gap(hour),
                        Err(refusal) => mirror.fill_refused(&why(named(&refusal)), hour, names),
                        Ok(log) if matches!(log.standing, Standing::NotRecorded(_) | Standing::Unavailable(_)) => {
                            if log.rows.is_empty() {
                                table.log_state = Some((log.run, 0, log.standing.clone()));
                            }
                            if let Some(from_hour) = mirror.fill_standing_in(&log.standing, hour, names) {
                                standing_in.push((table.table, from_hour));
                            }
                        }
                        Ok(log) => {
                            if log.rows.is_empty() {
                                table.log_state = Some((log.run, 0, log.standing.clone()));
                            }
                            mirror.fill_log(table_kinds, &log, hour, names);
                        }
                    }
                    continue;
                }
            };
            let backward = any_from.is_some_and(|prev| prev.hour > hour);
            if backward
                && !whole
                && refused.is_none()
                && table.steps
                && let Ok(alive) = &alive
                && let Some(prev) = any_from
                && mirror.unchanged_since(alive, &held_columns, prev.hour, names)
            {
                let mirror = filling.get_mut(table.table).expect("mirror checked above");
                mirror.set_head(hour);
                mirror.reached(hour);
                if !mirror.complete()
                    && let Some(from_hour) = mirror.standing_in()
                {
                    standing_in.push((table.table, from_hour));
                }
                continue;
            }
            let built_events = event_hours[index].take();
            let one_hour = from.is_some_and(|from| hour - from.hour == 1);
            let fast_skip_hourly = only.is_some() && from.is_some_and(|from| hour - from.hour > MAX_WALK_HOURS);
            let hourly_ready = one_hour || !table.read.hourly || fast_skip_hourly || built_events.is_some() || walk.as_ref().is_some_and(|walk| !walk.broken);
            if let Some(from) = from
                && !whole
                && refused.is_none()
                && table.steps
                && hourly_ready
                && mirror.steps_from()
                && let Ok(alive) = &alive
                && steps_through(&alive.standing)
                && mirror.stands_as(&alive.standing, names)
            {
                if mirror.unchanged_since(alive, &held_columns, from.hour, names) {
                    let mirror = filling.get_mut(table.table).expect("mirror checked above");
                    mirror.set_head(hour);
                    mirror.reached(hour);
                    if !mirror.complete()
                        && let Some(from_hour) = mirror.standing_in()
                    {
                        standing_in.push((table.table, from_hour));
                    }
                    if fast_skip_hourly && table.read.hourly {
                        let mut made = Changes::made(table.table.index(), hour);
                        made.mark_undated(from.hour + 1);
                        tables.push(made);
                    }
                    continue;
                }
                if mirror.columns_count() == held_columns.len() {
                    let owned = filling.remove(table.table.index()).expect("mirror checked above");
                    parallel_steps.push(PendingStep {
                        index,
                        mirror: owned,
                        alive: alive.clone(),
                        held_columns,
                        from_hour: from.hour,
                        one_hour,
                        hourly: table.read.hourly,
                        fast_skip_hourly,
                        built_events,
                        walk,
                    });
                    continue;
                }
            }
            if refused.is_none()
                && table.steps
                && let Ok(alive) = &alive
                && let Some(prev) = any_from
                && mirror.unchanged_since(alive, &held_columns, prev.hour, names)
            {
                let mirror = filling.get_mut(table.table).expect("mirror checked above");
                mirror.set_head(hour);
                mirror.reached(hour);
                if !mirror.complete()
                    && let Some(from_hour) = mirror.standing_in()
                {
                    standing_in.push((table.table, from_hour));
                }
                continue;
            }
            let widened_same = table.widened_from.take() == Some(at) && !gap;
            if !whole {
                if widened_same {
                    widened.insert(table.table.index());
                } else {
                    reset.insert(table.table.index());
                }
            }
            let why = |refusal: String| format!("{:?} cannot be read: {refusal}", table.table);
            table.steps = false;
            match alive {
                _ if gap => filling.get_mut(table.table).expect("mirror checked above").fill_gap(hour),
                Err(refusal) => filling.get_mut(table.table).expect("mirror checked above").fill_refused(&why(named(&refusal)), hour, names),
                Ok(_) if refused.is_some() => filling.get_mut(table.table).expect("mirror checked above").fill_refused(&why(refused.take().unwrap_or_default()), hour, names),
                Ok(alive) if matches!(alive.standing, Standing::NotRecorded(_) | Standing::Unavailable(_)) => {
                    table.steps = true;
                    if let Some(from_hour) = filling.get_mut(table.table).expect("mirror checked above").fill_standing_in(&alive.standing, hour, names) {
                        standing_in.push((table.table, from_hour));
                    }
                }
                Ok(alive) => {
                    table.steps = true;
                    let prev_hour = any_from.map(|prev| prev.hour);
                    if alive.keys.ordinals() > 0 {
                        if let Some((owned, prev_shared)) = filling.take_for_fill_with_prev(table.table.index(), |shared| {
                            prev_hour.is_some_and(|prev| shared.can_patch_readonly(&alive, &held_columns, prev))
                        }) {
                            parallel_fills.push((table.table, owned, alive, held_columns, prev_hour, prev_shared));
                        }
                    } else if let Some(mut owned) = filling.take_for_fill(table.table.index()) {
                        owned.fill(table_kinds, &alive, &held_columns, hour, names);
                        filling.insert(owned);
                    }
                }
            }
        }
        if !parallel_steps.is_empty() {
            let workers = job_priority::usable_processors().min(12).min(parallel_steps.len());
            if parallel_steps.len() <= 2 || workers <= 1 {
                for job in parallel_steps {
                    let table_kinds = kinds.get(job.mirror.table().index()).map_or(&[][..], Vec::as_slice);
                    let touched = match &job.walk {
                        Some(walk) => walk.touched(),
                        None => Touched::of(&job.alive, &job.held_columns, job.from_hour),
                    };
                    if let Ok((mut made, counted)) = job.mirror.step(table_kinds, &job.alive, &job.held_columns, &touched, job.from_hour, hour, &mut *names_guard, marks) {
                        (seen.rows, seen.cells, seen.held) = (seen.rows + counted.rows, seen.cells + counted.cells, seen.held + counted.held);
                        if job.fast_skip_hourly && job.hourly {
                            made.mark_undated(job.from_hour + 1);
                        }
                        match (job.built_events, job.walk) {
                            (Some(built), _) => hours.extend(built),
                            (None, Some(walk)) => hours.extend(walk.hours),
                            (None, None) if job.one_hour && job.hourly && has_row_changes(&made) => hours.push(made.clone()),
                            (None, None) => {}
                        }
                        tables.push(made);
                    }
                    filling.insert(job.mirror);
                }
            } else {
                parallel_steps.sort_unstable_by(|a, b| b.alive.keys.ordinals().cmp(&a.alive.keys.ordinals()));
                let _ = names_guard.seal();
                drop(names_guard);
                let slots: Vec<std::sync::Mutex<Option<PendingStep<'_>>>> =
                    parallel_steps.into_iter().map(|job| std::sync::Mutex::new(Some(job))).collect();
                let next = std::sync::atomic::AtomicUsize::new(0);
                let shared_names: &std::sync::RwLock<Names> = names_mutex;
                let kinds_ref: &[Vec<Kind>] = kinds;
                static FILL_WORKERS: std::sync::OnceLock<viewer_runtime::parallel::Workers> = std::sync::OnceLock::new();
                let pool = FILL_WORKERS.get_or_init(|| {
                    let n = job_priority::usable_processors().clamp(2, 12);
                    let p = Arc::new(viewer_runtime::builder_pool::Pool::new(n).expect("at_hour fill pool"));
                    viewer_runtime::parallel::Workers::new(p)
                });
                let worker_slots: Vec<std::sync::OnceLock<Vec<(usize, Box<Mirror>, Option<(Changes, Visited, Vec<Changes>)>)>>> =
                    (0..workers).map(|_| std::sync::OnceLock::new()).collect();
                pool.run(workers, &|worker_idx| {
                    let mut local_marks = Marks::default();
                    let mut done = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(slot) = slots.get(i) else { break };
                        let Some(job) = slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take() else { continue };
                        let table_kinds = kinds_ref.get(job.mirror.table().index()).map_or(&[][..], Vec::as_slice);
                        let touched = match &job.walk {
                            Some(walk) => walk.touched(),
                            None => Touched::of(&job.alive, &job.held_columns, job.from_hour),
                        };
                        let res = job
                            .mirror
                            .step_shared(table_kinds, &job.alive, &job.held_columns, &touched, job.from_hour, hour, shared_names, &mut local_marks)
                            .ok()
                            .map(|(mut made, counted)| {
                                if job.fast_skip_hourly && job.hourly {
                                    made.mark_undated(job.from_hour + 1);
                                }
                                let extra_hours = match (job.built_events, job.walk) {
                                    (Some(built), _) => built,
                                    (None, Some(walk)) => walk.hours,
                                    (None, None) if job.one_hour && job.hourly && has_row_changes(&made) => vec![made.clone()],
                                    (None, None) => Vec::new(),
                                };
                                (made, counted, extra_hours)
                            });
                        done.push((job.index, job.mirror, res));
                    }
                    let _ = worker_slots[worker_idx].set(done);
                });
                let stepped: Vec<Vec<(usize, Box<Mirror>, Option<(Changes, Visited, Vec<Changes>)>)>> =
                    worker_slots.into_iter().filter_map(std::sync::OnceLock::into_inner).collect();
                let mut flat: Vec<_> = stepped.into_iter().flatten().collect();
                flat.sort_unstable_by_key(|(idx, ..)| *idx);
                for (_, mirror, res) in flat {
                    if let Some((made, counted, extra_hours)) = res {
                        (seen.rows, seen.cells, seen.held) = (seen.rows + counted.rows, seen.cells + counted.cells, seen.held + counted.held);
                        hours.extend(extra_hours);
                        tables.push(made);
                    }
                    filling.insert(mirror);
                }
                names_guard = names_mutex.write().unwrap_or_else(std::sync::PoisonError::into_inner);
            }
        }
        if !parallel_fills.is_empty() {
            parallel_fills.sort_unstable_by(|a, b| b.2.keys.ordinals().cmp(&a.2.keys.ordinals()));
            let workers = job_priority::usable_processors()
                .min(12)
                .min(parallel_fills.len());
            if parallel_fills.len() <= 2 || workers <= 1 {
                for (_, mut mirror, alive, held_columns, prev_hour, prev_shared) in parallel_fills {
                    let table_kinds = kinds.get(mirror.table().index()).map_or(&[][..], Vec::as_slice);
                    let pending = prev_hour
                        .and_then(|prev| mirror.try_patch_readonly(table_kinds, &alive, &held_columns, prev, hour, &*names_guard));
                    if let Some(pending) = pending {
                        if !pending.is_empty() {
                            let had_texts = mirror.finish_fill(pending, &held_columns, &mut *names_guard);
                            if had_texts {
                                let pages = names_guard.seal().to_vec();
                                mirror.sync_texts(&pages);
                            }
                        }
                    } else if prev_shared.is_some() {
                        let _ = names_guard.seal();
                        let pending = mirror.fill_readonly_with_prev(table_kinds, &alive, &held_columns, hour, &*names_guard, prev_shared.as_deref());
                        if !pending.is_empty() {
                            let had_texts = mirror.finish_fill(pending, &held_columns, &mut *names_guard);
                            if had_texts {
                                let pages = names_guard.seal().to_vec();
                                mirror.sync_texts(&pages);
                            }
                        }
                    } else {
                        mirror.fill(table_kinds, &alive, &held_columns, hour, &mut *names_guard);
                    }
                    filling.insert(mirror);
                }
                drop(names_guard);
            } else {
                let _ = names_guard.seal();
                drop(names_guard);
                let names_ro = names_mutex.read().unwrap_or_else(std::sync::PoisonError::into_inner);
                let names_ref: &Names = &*names_ro;
                let slots: Vec<std::sync::Mutex<Option<(Box<Mirror>, AliveAt<'_>, Vec<ColumnAt<'_>>, Option<Hour>, Option<Arc<Mirror>>)>>> =
                    parallel_fills
                        .into_iter()
                        .map(|(_, mirror, alive, cols, prev, prev_shared)| std::sync::Mutex::new(Some((mirror, alive, cols, prev, prev_shared))))
                        .collect();
                let next = std::sync::atomic::AtomicUsize::new(0);
                let kinds_ref: &[Vec<Kind>] = kinds;
                static FILL_WORKERS: std::sync::OnceLock<viewer_runtime::parallel::Workers> = std::sync::OnceLock::new();
                let pool = FILL_WORKERS.get_or_init(|| {
                    let n = job_priority::usable_processors().clamp(2, 12);
                    let p = Arc::new(viewer_runtime::builder_pool::Pool::new(n).expect("at_hour fill pool"));
                    viewer_runtime::parallel::Workers::new(p)
                });
                type FillOut<'a> = (Box<Mirror>, Option<(super::mirror::PendingFill, Vec<ColumnAt<'a>>)>);
                let worker_slots: Vec<std::sync::OnceLock<Vec<FillOut<'_>>>> =
                    (0..workers).map(|_| std::sync::OnceLock::new()).collect();
                pool.run(workers, &|worker_idx| {
                    let mut done = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(slot) = slots.get(i) else { break };
                        let Some((mut mirror, alive, held_columns, prev_hour, prev_shared)) =
                            slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
                        else {
                            continue;
                        };
                        let table_kinds = kinds_ref.get(mirror.table().index()).map_or(&[][..], Vec::as_slice);
                        let pending = prev_hour
                            .and_then(|prev| mirror.try_patch_readonly(table_kinds, &alive, &held_columns, prev, hour, names_ref))
                            .unwrap_or_else(|| mirror.fill_readonly_with_prev(table_kinds, &alive, &held_columns, hour, names_ref, prev_shared.as_deref()));
                        let leftover = (!pending.is_empty()).then_some((pending, held_columns));
                        done.push((mirror, leftover));
                    }
                    let _ = worker_slots[worker_idx].set(done);
                });
                drop(names_ro);
                let filled: Vec<Vec<FillOut<'_>>> =
                    worker_slots.into_iter().filter_map(std::sync::OnceLock::into_inner).collect();
                let mut needs_finish: Vec<(Box<Mirror>, super::mirror::PendingFill, Vec<ColumnAt<'_>>)> = Vec::new();
                for chunk in filled {
                    for (mirror, leftover) in chunk {
                        match leftover {
                            Some((pending, held_columns)) => needs_finish.push((mirror, pending, held_columns)),
                            None => {
                                filling.insert(mirror);
                            }
                        }
                    }
                }
                if !needs_finish.is_empty() {
                    let mut guard = names_mutex.write().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let mut sync_indices = Vec::new();
                    for (idx, (mirror, pending, held_columns)) in needs_finish.iter_mut().enumerate() {
                        let pending = std::mem::take(pending);
                        if mirror.finish_fill(pending, held_columns, &mut guard) {
                            sync_indices.push(idx);
                        }
                    }
                    let pages = guard.seal();
                    for idx in sync_indices {
                        needs_finish[idx].0.sync_texts(pages);
                    }
                    drop(guard);
                    for (mirror, _, _) in needs_finish {
                        filling.insert(mirror);
                    }
                }
            }
        } else {
            drop(names_guard);
        }
        if let Some(handle) = log_thread {
            let log_results = handle.join().unwrap_or_default();
            let mut names_guard = names_mutex.write().unwrap_or_else(std::sync::PoisonError::into_inner);
            let names = &mut *names_guard;
            for (index, log) in log_results {
                match &log {
                    Err(Refusal::Outside { first, last }) => {
                        let (first, last) = (*first, *last);
                        *shown = None;
                        declared.iter_mut().for_each(|table| {
                            table.at = None;
                            table.log_state = None;
                        });
                        return Err(Unread::Outside { first, last });
                    }
                    Err(Refusal::Beyond { through }) => {
                        let through = *through;
                        *shown = None;
                        declared.iter_mut().for_each(|table| {
                            table.at = None;
                            table.log_state = None;
                        });
                        return Err(Unread::Beyond { through });
                    }
                    Err(Refusal::Late | Refusal::Cancelled | Refusal::Superseded) => {
                        if whole_only {
                            return Err(Unread::NotReady);
                        }
                        continue;
                    }
                    _ => {}
                }
                let table = &mut declared[index];
                table.at = Some(at);
                let widened_same = table.widened_from.take() == Some(at) && !gap;
                if !whole {
                    if widened_same {
                        widened.insert(table.table.index());
                    } else {
                        reset.insert(table.table.index());
                    }
                }
                table.log_state = None;
                let why = |refusal: String| format!("{:?} cannot be read: {refusal}", table.table);
                let Some(mirror) = filling.get_mut(table.table) else { continue };
                let table_kinds = kinds.get(table.table.index()).map_or(&[][..], Vec::as_slice);
                match log {
                    _ if gap => mirror.fill_gap(hour),
                    Err(Refusal::Gap(_)) => mirror.fill_gap(hour),
                    Err(refusal) => mirror.fill_refused(&why(named(&refusal)), hour, names),
                    Ok(log) if matches!(log.standing, Standing::NotRecorded(_) | Standing::Unavailable(_)) => {
                        if log.rows.is_empty() {
                            table.log_state = Some((log.run, 0, log.standing.clone()));
                        }
                        if let Some(from_hour) = mirror.fill_standing_in(&log.standing, hour, names) {
                            standing_in.push((table.table, from_hour));
                        }
                    }
                    Ok(log) => {
                        if log.rows.is_empty() {
                            table.log_state = Some((log.run, 0, log.standing.clone()));
                        }
                        mirror.fill_log(table_kinds, &log, hour, names);
                    }
                }
            }
        }
        let behind: BTreeSet<usize> = declared.iter().filter(|table| table.at != Some(at)).map(|table| table.table.index()).collect();
        let moved = if whole {
            Moved::Whole { behind }
        } else {
            let step = Arc::new(Step::made(*seek, first, hour, tables, hours));
            filling.apply_noted(&step, notes);
            for changes in step.tables() {
                let Some(mirror) = filling.get_mut(TableId::ALL[changes.table()]) else { continue };
                mirror.reached(hour);
                if !mirror.complete()
                    && let Some(from_hour) = mirror.standing_in()
                {
                    standing_in.push((mirror.table(), from_hour));
                }
            }
            viewer_runtime::view_record::add("map changes", "rows_visited", seen.rows + seen.cells);
            viewer_runtime::view_record::add("map changes", "rows_held", seen.held);
            viewer_runtime::view_record::add("map changes", "tables_rebuilt", reset.len() as u64);
            Moved::Step { step, reset, widened, visited: seen, behind, moved: derived_moved }
        };
        if !standing_in.is_empty() {
            viewer_runtime::view_record::add("map tables", "tables_standing_in", standing_in.len() as u64);
        }
        *visited = seen;
        *shown = Some(at);
        Ok(moved)
        })
    }
}

#[expect(clippy::too_many_arguments, reason = "the layers' three parallel lists, the tables and the span are one ask")]
pub fn moves_between(layers: &[Box<dyn Layer>], reads: &[Result<BTreeSet<usize>, String>], ready: &[bool], tables: &HourTables, from: Hour, to: Hour, generation: &Generation, deadline: Option<Instant>) -> Result<MovedHours, Unread> {
    let mut moving: Vec<Moving> = Vec::new();
    for (at, layer) in layers.iter().enumerate() {
        if reads[at].is_ok()
            && ready[at]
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
    let (reader, line) = (tables.reader(), tables.line());
    let (since, until) = (At { revision: reader.revision(), line: line.id, hour: from }, At { revision: reader.revision(), line: line.id, hour: to });
    let mut batch = reader.batch(generation);
    batch.follow(tables.follow);
    let asked: Vec<_> = moving
        .iter()
        .map(|held| (batch.moves(&since, &until, column_of(held.table, value(held.province))), batch.moves(&since, &until, column_of(held.table, Field::Alive))))
        .collect();
    let mut answers = batch.run(deadline);
    let mut taken = Vec::with_capacity(asked.len());
    for (province, alive) in asked {
        match (answers.take(province), answers.take(alive)) {
            (Ok(Moves::Set(province)), Ok(Moves::Set(alive))) => taken.push(Some((province, alive))),
            (Err(Refusal::Late | Refusal::Cancelled | Refusal::Superseded), _) | (_, Err(Refusal::Late | Refusal::Cancelled | Refusal::Superseded)) => return Err(Unread::NotReady),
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
    layers_recomposed: u64,
    layers_applied: u64,
    hour: Option<Hour>,
    pending: Option<Hour>,
    engaged: Option<super::engaged_form::EngagedForm>,
}

impl Composer {
    pub fn new(tables: HourTables, branch: BranchId, mut layers: Vec<Box<dyn Layer>>, view: View) -> Self {
        let names = layers.iter().map(|layer| layer.name()).collect();
        let views = Store::reading(tables.reading());
        let viewed: Vec<Option<String>> = layers.iter_mut().map(|layer| layer.views(&views).err().map(|error| error.to_string())).collect();
        let mut composer = Self { tables, views, branch, declared: BTreeMap::new(), layers, names, view, reads: Vec::new(), upstream: Vec::new(), ready: Vec::new(), composed: 0, layers_recomposed: 0, layers_applied: 0, hour: None, pending: None, layers_union: BTreeMap::new(), engaged: None };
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

    pub fn with_engaged(mut self, engaged: Option<super::engaged_form::EngagedForm>) -> Self {
        self.engaged = engaged;
        if let Some(engaged) = &mut self.engaged {
            engaged.resume_following(&self.tables);
        }
        self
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

    pub fn layers_recomposed(&self) -> u64 {
        self.layers_recomposed
    }

    pub fn layers_applied(&self) -> u64 {
        self.layers_applied
    }

    pub fn exact(&self, hour: Hour) -> bool {
        self.hour == Some(hour) && self.pending.is_none()
    }

    pub fn moved(&self, from: Hour, generation: &Generation, deadline: Option<Instant>) -> Result<MovedHours, Unread> {
        let Some(to) = self.hour.filter(|_| self.pending.is_none()) else { return Err(Unread::NotReady) };
        moves_between(&self.layers, &self.reads, &self.ready, &self.tables, from, to, generation, deadline)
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
        if self.layers.iter().any(|layer| layer.inputs_changed()) {
            self.declare();
        } else {
            self.redeclare();
        }
        if self.pending.is_some() || self.hour.is_none() {
            self.tables.forget();
        }
        let awake = awake_mask(&self.declared);
        let Self { tables, views, branch, layers, names, reads, upstream, ready, composed, layers_recomposed, layers_applied, hour: shown, pending, engaged, .. } = self;
        let moved = tables.advance(hour, generation, deadline, &mut views.noting(&awake));
        let moved = match moved {
            Ok(moved) => moved,
            Err(unread) => {
                *pending = Some(hour);
                return Err(unread);
            }
        };
        if let Moved::Whole { behind } | Moved::Step { behind, .. } = &moved
            && !behind.is_empty()
        {
            *pending = Some(hour);
            return Err(Unread::NotReady);
        }
        if let Some(engaged) = engaged.as_ref()
            && let Err(unread) = engaged.fill(tables.reader(), tables.line(), *branch, hour, generation, deadline)
        {
            *pending = Some(hour);
            return Err(unread);
        }
        *composed += 1;
        let step = match moved {
            Moved::Whole { .. } => {
                views.read_anew();
                None
            }
            Moved::Same => Some(None),
            Moved::Step { step, reset, widened, .. } => {
                if widened.is_empty() {
                    views.read_anew_of(&reset);
                } else {
                    let combined: BTreeSet<usize> = reset.union(&widened).copied().collect();
                    views.read_anew_of(&combined);
                }
                Some(Some((step, reset)))
            }
        };
        let mirrors = tables.mirrors();
        views.post(mirrors, hour, *branch, tables.seek(), true);
        layers.iter_mut().for_each(|layer| layer.clear_changed());
        let mut composed_now = vec![false; layers.len()];
        for at in 0..layers.len() {
            let was = ready[at];
            ready[at] = false;
            if reads[at].is_err() || upstream[at].iter().any(|&upper| !ready[upper]) {
                continue;
            }
            let keeps = was
                && !upstream[at].iter().any(|&upper| composed_now[upper])
                && match &step {
                    None => false,
                    Some(None) => true,
                    Some(Some((_, reset))) => reads[at].as_ref().is_ok_and(|read| !read.iter().any(|table| reset.contains(table))),
                };
            let (before, rest) = layers.split_at_mut(at);
            let above = Upstream::new(before);
            if keeps {
                if let Some(Some((step, _))) = &step {
                    rest[0].apply_with(step, mirrors, &above);
                    if rest[0].wants_ahead() {
                        rest[0].ahead(std::slice::from_ref(step));
                    }
                    *layers_applied += 1;
                }
                ready[at] = true;
                continue;
            }
            composed_now[at] = true;
            *layers_recomposed += 1;
            match rest[0].compose_with(mirrors, &above) {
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
