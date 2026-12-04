use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::sync::Arc;
use std::time::Instant;

use playhead::Step;
use playhead::changes::{Changes, Written};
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
    Step { step: Arc<Step>, reset: BTreeSet<usize>, visited: Visited, behind: BTreeSet<usize> },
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

fn log_ends(reader: &Reader, line: &Line, declared: &[Declared], wanted: &[bool], hour: Hour, generation: &Generation, deadline: Option<Instant>) -> Vec<Result<u64, Refusal>> {
    if !declared.iter().zip(wanted).any(|(table, &wanted)| table.log && wanted) {
        return Vec::new();
    }
    let mut batch = reader.batch(generation);
    let asked: Vec<_> = declared.iter().zip(wanted).filter(|&(table, &wanted)| table.log && wanted).map(|(table, _)| batch.born(line, recorded(table.table), hour..=hour)).collect();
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
    asker: recording::Asker,
    line: Line,
    kinds: Arc<Vec<Vec<Kind>>>,
    capture: Option<CaptureMode>,
    declared: Vec<Declared>,
    interest: Vec<Interest>,
    names: Names,
    mirrors: Arc<Mirrors>,
    shown: Option<At>,
    standing_in: Vec<(TableId, Hour)>,
    seek: u64,
    marks: Marks,
    visited: Visited,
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

fn unchanged(changes: &Changes) -> bool {
    changes.inserted().is_empty() && changes.deleted().is_empty() && changes.status().is_none() && changes.columns().iter().all(Written::is_empty)
}

struct Walking<'a, 'r> {
    reader: &'r Reader,
    at: &'a At,
    generation: &'a Generation,
    deadline: Option<Instant>,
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
                            Ok((changes, _)) if unchanged(&changes) => {}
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
        Self {
            asker: reader.kept_asker(),
            reader,
            line,
            kinds,
            capture,
            declared: Vec::new(),
            interest: Vec::new(),
            names: Names::default(),
            mirrors: Arc::default(),
            shown: None,
            standing_in: Vec::new(),
            seek: 0,
            marks: Marks::default(),
            visited: Visited::default(),
        }
    }

    pub fn seek(&self) -> u64 {
        self.seek
    }

    pub fn visited(&self) -> Visited {
        self.visited
    }

    pub fn forget(&mut self) {
        self.shown = None;
        for table in &mut self.declared {
            table.at = None;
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
        Reading::new(self.reader.clone(), self.line.clone(), Arc::clone(&self.kinds), self.capture)
    }

    pub fn capture(&self) -> Option<CaptureMode> {
        self.capture
    }

    pub fn standing_in(&self) -> &[(TableId, Hour)] {
        &self.standing_in
    }

    pub fn declare_interest(&self) {
        self.asker.declare(&self.line, &self.interest);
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

    pub fn mirrors(&self) -> &Arc<Mirrors> {
        &self.mirrors
    }

    pub fn lend(&mut self, mirrors: &mut Arc<Mirrors>) {
        std::mem::swap(&mut self.mirrors, mirrors);
    }

    pub fn bytes(&self) -> usize {
        self.mirrors.iter().map(Mirror::bytes).sum::<usize>() + self.names.bytes() + self.marks.bytes()
    }

    pub fn declare(&mut self, reads: &BTreeMap<usize, Read>) {
        let kept: BTreeSet<usize> = reads.keys().copied().collect();
        let stepping: BTreeSet<usize> = self.declared.iter().filter(|declared| declared.steps).map(|declared| declared.table.index()).collect();
        let stood: BTreeMap<usize, At> = self.declared.iter().filter_map(|declared| Some((declared.table.index(), declared.at?))).collect();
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
            }
            let log = LOGS.contains(&table);
            if !log {
                self.interest.push(Interest { column: column_of(table, Field::Alive), keys: Keys::All });
                self.interest.extend(read.columns.iter().map(|&column| Interest { column: column_of(table, value(column)), keys: Keys::All }));
            }
            let at = stood.get(&index).copied().filter(|_| fits);
            self.declared.push(Declared { table, read: read.clone(), steps: !log && fits && stepping.contains(&index), log, at });
        }
    }

    pub fn advance(&mut self, hour: Hour, generation: &Generation, deadline: Option<Instant>, notes: &mut dyn Notes) -> Result<Moved, Unread> {
        if self.hour() == Some(hour) {
            return Ok(Moved::Same);
        }
        self.answer(hour, generation, deadline, false, notes)
    }

    pub fn read(&mut self, hour: Hour, generation: &Generation, deadline: Option<Instant>) -> Result<&Arc<Mirrors>, Unread> {
        self.forget();
        match self.answer(hour, generation, deadline, true, &mut ())? {
            Moved::Whole { behind } | Moved::Step { behind, .. } if !behind.is_empty() => Err(Unread::NotReady),
            _ => Ok(&self.mirrors),
        }
    }

    fn answer(&mut self, hour: Hour, generation: &Generation, deadline: Option<Instant>, whole_only: bool, notes: &mut dyn Notes) -> Result<Moved, Unread> {
        let Self { reader, line, kinds, declared, names, mirrors, shown, standing_in, seek, marks, visited, .. } = self;
        let at = At { revision: reader.revision(), line: line.id, hour };
        let froms: Vec<Option<At>> = declared.iter().map(|table| table.at.filter(|from| from.line == at.line && from.revision == at.revision && from.hour <= hour)).collect();
        let wanted: Vec<bool> = froms.iter().map(|from| from.is_none_or(|from| from.hour < hour)).collect();
        let walked: Vec<bool> = declared
            .iter()
            .zip(&froms)
            .zip(&wanted)
            .map(|((table, from), &wanted)| wanted && !table.log && table.read.hourly && table.steps && from.is_some_and(|from| hour - from.hour > 1))
            .collect();
        let mut ends = log_ends(reader, line, declared, &wanted, hour, generation, deadline).into_iter();
        let mut batch = reader.batch(generation);
        let kept: Vec<Option<Asked<'_>>> = declared
            .iter()
            .zip(&wanted)
            .zip(&walked)
            .map(|((table, &wanted), &walked)| {
                (wanted && !walked).then(|| {
                    if table.log {
                        Asked::Log(ends.next().unwrap_or(Ok(0)).map(|end| batch.log(&at, recorded(table.table), 0..end)))
                    } else {
                        Asked::State(batch.alive(&at, recorded(table.table), Keys::All))
                    }
                })
            })
            .collect();
        let columns_asked: Vec<Vec<_>> = declared
            .iter()
            .zip(&wanted)
            .zip(&walked)
            .map(|((table, &wanted), &walked)| {
                if !wanted || walked || table.log {
                    return Vec::new();
                }
                table.read.columns.iter().map(|&column| batch.column(&at, column_of(table.table, value(column)), Keys::All)).collect()
            })
            .collect();
        let mut answers = batch.run(deadline);
        let mut answered: Vec<Option<Answer<'_>>> = Vec::with_capacity(declared.len());
        for (asked, columns) in kept.into_iter().zip(columns_asked) {
            answered.push(asked.map(|asked| Answer {
                table: match asked {
                    Asked::State(slot) => Answered::State(answers.take(slot)),
                    Asked::Log(slot) => Answered::Log(slot.and_then(|slot| answers.take(slot))),
                },
                columns: columns.into_iter().map(|slot| answers.take(slot)).collect(),
            }));
        }
        drop(answers);
        let mut walks: Vec<Option<Walk>> = walked.iter().map(|_| None).collect();
        if walked.contains(&true) {
            let walking = Walking { reader, at: &at, generation, deadline };
            walking.walk(declared, &froms, &walked, kinds, mirrors, names, marks, &mut answered, &mut walks);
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
                        declared.iter_mut().for_each(|table| table.at = None);
                        return Err(Unread::Outside { first, last });
                    }
                    Refusal::Beyond { through } => {
                        let through = *through;
                        *shown = None;
                        declared.iter_mut().for_each(|table| table.at = None);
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
        let whole = gap || froms.iter().zip(&taken).all(|(from, &taken)| !taken || from.is_none());
        let filling = Arc::make_mut(mirrors);
        if whole {
            *seek += 1;
            filling.set_epoch(*seek);
        }
        standing_in.clear();
        let mut reset = BTreeSet::new();
        let (mut tables, mut hours) = (Vec::new(), Vec::new());
        let mut seen = Visited::default();
        let mut first = hour;
        for ((((table, answer), from), &taken), walk) in declared.iter_mut().zip(answered).zip(&froms).zip(&taken).zip(walks) {
            let Some(Answer { table: answer, columns }) = answer.filter(|_| taken) else { continue };
            table.at = Some(at);
            let from = from.filter(|_| !gap);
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
            let Some(mirror) = filling.get_mut(table.table) else { continue };
            let table_kinds = kinds.get(table.table.index()).map_or(&[][..], Vec::as_slice);
            let alive = match answer {
                Answered::State(alive) => alive,
                Answered::Log(log) => {
                    if !whole {
                        reset.insert(table.table.index());
                    }
                    let why = |refusal: String| format!("{:?} cannot be read: {refusal}", table.table);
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
            let one_hour = from.is_some_and(|from| hour - from.hour == 1);
            if let Some(from) = from
                && !whole
                && refused.is_none()
                && table.steps
                && (one_hour || !table.read.hourly || walk.as_ref().is_some_and(|walk| !walk.broken))
                && mirror.steps_from()
                && let Ok(alive) = &alive
                && steps_through(&alive.standing)
                && mirror.stands_as(&alive.standing, names)
            {
                let touched = match &walk {
                    Some(walk) => walk.touched(),
                    None => Touched::of(alive, &held_columns, from.hour),
                };
                if let Ok((made, counted)) = mirror.step(table_kinds, alive, &held_columns, &touched, from.hour, hour, names, marks) {
                    (seen.rows, seen.cells, seen.held) = (seen.rows + counted.rows, seen.cells + counted.cells, seen.held + counted.held);
                    match walk {
                        Some(walk) => hours.extend(walk.hours),
                        None if table.read.hourly => hours.push(made.clone()),
                        None => {}
                    }
                    tables.push(made);
                    continue;
                }
            }
            if !whole {
                reset.insert(table.table.index());
            }
            let why = |refusal: String| format!("{:?} cannot be read: {refusal}", table.table);
            table.steps = false;
            match alive {
                _ if gap => mirror.fill_gap(hour),
                Err(refusal) => mirror.fill_refused(&why(named(&refusal)), hour, names),
                Ok(_) if refused.is_some() => mirror.fill_refused(&why(refused.take().unwrap_or_default()), hour, names),
                Ok(alive) if matches!(alive.standing, Standing::NotRecorded(_) | Standing::Unavailable(_)) => {
                    table.steps = true;
                    if let Some(from) = mirror.fill_standing_in(&alive.standing, hour, names) {
                        standing_in.push((table.table, from));
                    }
                }
                Ok(alive) => {
                    table.steps = true;
                    mirror.fill(table_kinds, &alive, &held_columns, hour, names);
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
                    && let Some(from) = mirror.standing_in()
                {
                    standing_in.push((mirror.table(), from));
                }
            }
            viewer_runtime::view_record::add("map changes", "rows_visited", seen.rows + seen.cells);
            viewer_runtime::view_record::add("map changes", "rows_held", seen.held);
            viewer_runtime::view_record::add("map changes", "tables_rebuilt", reset.len() as u64);
            Moved::Step { step, reset, visited: seen, behind }
        };
        if !standing_in.is_empty() {
            viewer_runtime::view_record::add("map tables", "tables_standing_in", standing_in.len() as u64);
        }
        *visited = seen;
        *shown = Some(at);
        Ok(moved)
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
    hour: Option<Hour>,
    pending: Option<Hour>,
    engaged: Option<super::engaged_form::EngagedForm>,
}

impl Composer {
    pub fn new(tables: HourTables, branch: BranchId, mut layers: Vec<Box<dyn Layer>>, view: View) -> Self {
        let names = layers.iter().map(|layer| layer.name()).collect();
        let views = Store::reading(tables.reading());
        let viewed: Vec<Option<String>> = layers.iter_mut().map(|layer| layer.views(&views).err().map(|error| error.to_string())).collect();
        let mut composer = Self { tables, views, branch, declared: BTreeMap::new(), layers, names, view, reads: Vec::new(), upstream: Vec::new(), ready: Vec::new(), composed: 0, hour: None, pending: None, layers_union: BTreeMap::new(), engaged: None };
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
        self.redeclare();
        if self.pending.is_some() || self.hour.is_none() {
            self.tables.forget();
        }
        let awake = awake_mask(&self.declared);
        let Self { tables, views, branch, layers, names, reads, upstream, ready, composed, hour: shown, pending, engaged, .. } = self;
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
            Moved::Step { step, reset, .. } => {
                views.read_anew_of(&reset);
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
                }
                ready[at] = true;
                continue;
            }
            composed_now[at] = true;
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
