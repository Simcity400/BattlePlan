use std::collections::{BTreeMap, HashMap};
use std::io;
use std::ops::Range;
use std::sync::Arc;

use dataset::history::{Declared, Presence, delta, seed};
use dataset::level::{Held, Population};
use dataset::live::{GAP, Walked};
use dataset::log::{Child, Occurrence, Run};
use dataset::log_read::{Ask, Cost, Page, Row};
use dataset::stream::{Dark, Decoder, Record};
use dataset::stream_out::Light;
use dataset::{Facts, Identities, Instance, Registration};
use recording::{Answers, At, Batch, Cell, ColumnId, Field, FormId, Generation, Keys, Line, LogAt, Moves, Reader, Refusal, RunId, Scalar, Standing, Standings, Stood, Stretch, TableId};
use replay_columnar::store::Store;

use crate::back::{HourAsk, HourRead, NOT_ASSEMBLED, ask_hour, fill, names_resolve, refused, standing_of, store, took_hour, unwritten};
use crate::decl::Decl;
use crate::drive::{Driver, Folding};
use crate::logs::{AMENDED, CHILD_FIRST_CELL, CHILD_HOUR, CHILD_PARENT, FIRST_CELL, ID, INDEX, fields, index_of};
use crate::named::{Columns, Naming, naming_of};
use crate::streams::{ID as SPAN_ID, LANE};
use crate::{CHILDREN, cells, form_name};

pub const FILTER_NOT_STORED: &str = "log filter not stored";
pub const WITHHELD: &str = "withheld";

fn failed(what: String) -> Refusal {
    refused(NOT_ASSEMBLED, what)
}

fn damaged(name: &str, what: impl std::fmt::Display) -> Refusal {
    refused("damaged", format!("{name}'s form does not read back: {what}"))
}

fn at_of(reader: &Reader, line: &Line, hour: i32) -> At {
    At { revision: reader.revision(), line: line.id, hour }
}

fn kept(state: &BTreeMap<u64, Held>) -> BTreeMap<u64, Held> {
    state.iter().filter(|(_, held)| **held != Held::Absent).map(|(key, held)| (*key, held.clone())).collect()
}

pub struct Walk {
    driver: Driver,
    rows: Option<FormId>,
    fold: Folding,
    inputs: Vec<usize>,
    store: Option<Store>,
    slots: Vec<HashMap<u128, u32>>,
    decoder: Decoder,
    population: Population,
    bytes: Vec<u8>,
    seeded: bool,
    fresh: bool,
    walked: Walked,
}

pub struct HourAsks<'r>(HourAsk<'r>);

impl Walk {
    pub fn new(registration: Registration, instance: &Instance, facts: &Facts, reader: &Reader) -> Walk {
        let driver = Driver::new(&[registration], facts);
        let inputs = registration.inputs().iter().filter_map(|input| driver.tables().iter().position(|(table, ..)| *table == input.table)).collect();
        Walk {
            fold: Folding::open(registration, instance, facts),
            driver,
            rows: reader.form(recording_writer::transpose::ROWS),
            inputs,
            store: None,
            slots: Vec::new(),
            decoder: Decoder::default(),
            population: Population::default(),
            bytes: Vec::new(),
            seeded: false,
            fresh: true,
            walked: Walked { first: BTreeMap::new(), hours: Vec::new(), state: BTreeMap::new(), standing: Standing::Complete },
        }
    }

    pub fn plan<'r>(&self, batch: &mut Batch<'r>, at: &At) -> HourAsks<'r> {
        HourAsks(ask_hour(batch, at, self.driver.tables(), self.rows))
    }

    pub fn hour<'r>(&mut self, answers: &mut Answers<'r>, asks: HourAsks<'r>, hour: i32) -> Result<(), Refusal> {
        let (_, read) = took_hour(answers, asks.0)?;
        let fresh = std::mem::replace(&mut self.fresh, false);
        self.feed(&read, hour, fresh).map_err(|error| failed(format!("the hour {hour} could not be assembled from its rows: {error}")))?;
        let tables = self.driver.tables();
        self.walked.standing = standing_of(self.inputs.iter().map(|&at| (tables[at].0, &read.tables[at])));
        self.settle(hour)
    }

    fn feed(&mut self, read: &HourRead<'_>, hour: i32, fresh: bool) -> io::Result<()> {
        if fresh {
            let mut held = store()?;
            held.begin_run(hour);
            self.store = Some(held);
            self.slots = vec![HashMap::new(); self.driver.tables().len()];
            self.driver.begin_run();
        }
        let Some(store) = self.store.as_mut() else { return Err(io::Error::other("no hour was begun")) };
        store.begin_hour(hour, &[])?;
        for at in 0..self.driver.tables().len() {
            let (table, columns, _) = &self.driver.tables()[at];
            fill(store, table.index(), columns, &read.tables[at], &mut self.slots[at], read.slots.as_ref(), fresh)?;
        }
        store.settle();
        self.driver.hour(hour, fresh, store, &mut [&mut self.fold])
    }

    pub fn gap(&mut self, hour: i32) -> Result<(), Refusal> {
        self.fold.gap(hour);
        self.fresh = true;
        self.walked.standing = Standing::NotRecorded(Arc::from(GAP));
        self.settle(hour)
    }

    fn settle(&mut self, hour: i32) -> Result<(), Refusal> {
        self.bytes.clear();
        match &mut self.fold {
            Folding::Stream(stream) if self.seeded => {
                stream.take(&mut self.bytes);
            }
            Folding::Stream(stream) => stream.seed(&mut self.bytes),
            Folding::Chain(_) | Folding::Off => return Err(failed("a chart's open bucket is walked from a series stream, and this dataset is none".to_owned())),
        }
        let records = self.decoder.hour(hour, &self.bytes).map_err(|error| failed(format!("the stream does not decode at hour {hour}: {error}")))?;
        let changes = self.population.hour(hour, &records);
        if !self.seeded {
            self.walked.first = kept(&self.population.state);
            self.seeded = true;
        }
        self.walked.hours.push((hour, changes));
        Ok(())
    }

    pub fn walked(mut self) -> Walked {
        self.walked.state = kept(&self.population.state);
        self.walked
    }
}

fn light(name: &str, stood: &Stood) -> Result<Option<Dark>, Refusal> {
    match stood {
        Stood::Gap(_) => Ok(Some(Dark::Gap(Arc::from(GAP)))),
        Stood::NotHeld { run } => Err(refused(crate::back::NOT_IN_FORMAT, format!("{name} is {}: session {} holds no form of it", crate::back::NOT_IN_FORMAT, run.0))),
        Stood::Held { standing, .. } => match standing {
            Standing::Complete | Standing::Truncated { .. } => Ok(None),
            Standing::NotRecorded(why) => Ok(Some(Dark::Gap(Arc::clone(why)))),
            Standing::Unavailable(why) => Ok(Some(Dark::Blind(Arc::clone(why)))),
            Standing::Withheld(why) => Err(refused(WITHHELD, format!("{name} was withheld by the recorder: {why}"))),
        },
    }
}

fn seen_through(line: &Line, run: RunId, hour: i32) -> i32 {
    line.stretches.iter().filter(|stretch| stretch.run == run && stretch.first <= hour).map(|stretch| stretch.last.min(hour)).max().unwrap_or(hour)
}

fn number(cell: &Cell<'_>) -> Option<i64> {
    match *cell {
        Cell::Value(Scalar::Int(value)) => Some(value),
        Cell::Value(Scalar::Uint(value)) => i64::try_from(value).ok(),
        Cell::Value(Scalar::Bool(value)) => Some(i64::from(value)),
        _ => None,
    }
}

fn bytes<'c>(cell: &'c Cell<'_>) -> Option<&'c [u8]> {
    match cell {
        Cell::Value(Scalar::Bytes(bytes)) => Some(bytes),
        _ => None,
    }
}

pub struct LogForm {
    name: &'static str,
    pub index: FormId,
    pub children: FormId,
    fields: Vec<Option<u16>>,
    named: Option<(&'static Naming, Columns, Vec<bool>)>,
    identities: Arc<Identities>,
}

pub fn log_form(reader: &Reader, decl: &'static Decl, registration: Registration, instance: &Instance, identities: &Arc<Identities>) -> Result<LogForm, Refusal> {
    names_resolve(decl, registration)?;
    let name = form_name(instance);
    let index = reader.form(&name).ok_or_else(|| unwritten(registration, &format!("the recording holds no form named {name}")))?;
    let children = reader.form(&format!("{name}{CHILDREN}")).ok_or_else(|| unwritten(registration, &format!("the recording holds no form named {name}{CHILDREN}")))?;
    let descriptor = registration.descriptor();
    let fields = fields(descriptor, decl);
    let named = naming_of(registration.name()).map(|naming| {
        let columns: Vec<&str> = descriptor.columns.iter().map(|column| column.key).collect();
        let covered = descriptor.columns.iter().zip(&fields).map(|(column, field)| field.is_none() && naming.covers(column.key)).collect();
        (naming, Columns::of(naming, descriptor, &columns, |key| descriptor.column(key).is_some_and(|column| !crate::decl::kept(decl, column))), covered)
    });
    Ok(LogForm { name: decl.name, index, children, fields, named, identities: Arc::clone(identities) })
}

impl LogForm {
    fn cells(&self, cells: &[Cell<'static>], first: u16, key: &str, asked: i32) -> Result<Vec<widget_core::model::Cell>, Refusal> {
        let covered = |at: usize| self.named.as_ref().is_some_and(|(_, _, covered)| covered[at]);
        let mut out = self
            .fields
            .iter()
            .enumerate()
            .map(|(at, field)| match field {
                Some(field) => {
                    let held = cells.get(usize::from(first + field)).and_then(bytes).ok_or_else(|| damaged(self.name, "a cell with no bytes"))?;
                    cells::cell(held).map_err(|why| damaged(self.name, format!("{why:?}")))
                }
                None if covered(at) => Ok(widget_core::model::Cell::Empty),
                None => Err(damaged(self.name, "a column the form does not keep")),
            })
            .collect::<Result<Vec<_>, _>>()?;
        if let Some((naming, columns, _)) = &self.named {
            columns.fill(naming, key, &mut out, asked, &self.identities, None);
        }
        Ok(out)
    }

    fn occurrence(&self, row: &recording::LogRow, cells: &[Cell<'static>], asked: i32) -> Result<Occurrence, Refusal> {
        let cell = |at: u16| cells.get(usize::from(at)).ok_or_else(|| damaged(self.name, "a row shorter than its form"));
        let id = number(cell(ID)?).ok_or_else(|| damaged(self.name, "an occurrence with no id"))? as u64;
        let index = index_of(bytes(cell(INDEX)?).ok_or_else(|| damaged(self.name, "an occurrence with no index"))?).map_err(|why| damaged(self.name, format!("{why:?}")))?;
        let amended = match cell(AMENDED)? {
            Cell::Missing(_) => None,
            held => Some(i32::try_from(number(held).ok_or_else(|| damaged(self.name, "an amendment hour that is no number"))?).map_err(|_| damaged(self.name, "an amendment hour out of range"))?),
        };
        Ok(Occurrence { born: row.born, id, index, cells: self.cells(cells, FIRST_CELL, &id.to_string(), asked)?, children: Vec::new(), amended })
    }
}

struct Piece {
    stretch: Stretch,
    rows: Range<u64>,
    position: u64,
}

fn pieces(births: &recording::Births, lo: u64, hi: u64) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut at = 0u64;
    for (stretch, rows) in &births.stretches {
        let count = rows.end - rows.start;
        let (from, to) = (lo.max(at), hi.min(at + count));
        if from < to {
            out.push(Piece { stretch: *stretch, rows: rows.start + (from - at)..rows.start + (to - at), position: from });
        }
        at += count;
    }
    out
}

pub fn page(reader: &Reader, line: &Line, generation: &Generation, form: &LogForm, hour: i32, ask: &Ask) -> Result<Page, Refusal> {
    if ask.filter.is_some() {
        return Err(refused(FILTER_NOT_STORED, format!("{} is read through a filter, and the recording keeps no count of a log's occurrences by the value filtered on", form.name)));
    }
    let head = line.stretches.first().map_or(hour, |stretch| stretch.first);
    let index = TableId::Form(form.index);
    let (standings, births) = {
        let mut batch = reader.batch(generation);
        let standings = batch.standings(line, index, head..=hour);
        let births = batch.born(line, index, head..=hour);
        let mut answers = batch.run(None);
        (answers.take(standings)?, answers.take(births)?)
    };
    let mut gaps: Vec<Run> = Vec::new();
    for run in &standings.runs {
        let Some(dark) = light(form.name, &run.stood)? else { continue };
        match gaps.last_mut() {
            Some(held) if held.last + 1 == run.first && held.dark == dark => held.last = run.last,
            _ => gaps.push(Run { first: run.first, last: run.last, dark }),
        }
    }
    let bounded = !gaps.is_empty();
    let total: u64 = births.stretches.iter().map(|(_, rows)| rows.end - rows.start).sum();
    let hi = total.saturating_sub(ask.offset);
    let lo = hi.saturating_sub(u64::from(ask.limit));
    let wanted = pieces(&births, lo, hi);
    let mut found: Vec<(u64, RunId, u64, Occurrence)> = Vec::new();
    if !wanted.is_empty() {
        let read: Vec<LogAt> = {
            let mut batch = reader.batch(generation);
            let slots: Vec<_> = wanted.iter().map(|piece| batch.log(&at_of(reader, line, seen_through(line, piece.stretch.run, hour)), index, piece.rows.clone())).collect();
            let mut answers = batch.run(None);
            slots.into_iter().map(|slot| answers.take(slot)).collect::<Result<_, _>>()?
        };
        for (piece, held) in wanted.iter().zip(&read) {
            if held.rows.len() as u64 != piece.rows.end - piece.rows.start {
                return Err(damaged(form.name, format!("session {} holds {} of the {} rows its births name", piece.stretch.run.0, held.rows.len(), piece.rows.end - piece.rows.start)));
            }
            for (at, row) in held.rows.iter().enumerate() {
                let (_, cells) = held.row(at).ok_or_else(|| damaged(form.name, "a row with no cells"))?;
                found.push((piece.position + at as u64, held.run, row.row, form.occurrence(row, cells, hour)?));
            }
        }
        children(reader, line, generation, form, hour, &mut found)?;
    }
    let from = if lo == 0 { head } else { found.first().map_or(hour, |(.., occurrence)| occurrence.born) };
    gaps.retain(|run| run.last >= from);
    let light = gaps.last().filter(|run| run.last == hour).map(|run| run.dark.clone());
    let rows = found.into_iter().rev().map(|(position, _, _, occurrence)| Row { position, occurrence }).collect();
    Ok(Page { hour, ask: ask.clone(), total, bounded, rows, gaps, light, cost: Cost::default() })
}

fn children(reader: &Reader, line: &Line, generation: &Generation, form: &LogForm, hour: i32, found: &mut [(u64, RunId, u64, Occurrence)]) -> Result<(), Refusal> {
    let Some(oldest) = found.iter().map(|(.., occurrence)| occurrence.born).min() else { return Ok(()) };
    let table = TableId::Form(form.children);
    let births = {
        let mut batch = reader.batch(generation);
        let slot = batch.born(line, table, oldest..=hour);
        batch.run(None).take(slot)?
    };
    let wanted: Vec<(Stretch, Range<u64>)> = births.stretches.into_iter().filter(|(_, rows)| rows.start < rows.end).collect();
    if wanted.is_empty() {
        return Ok(());
    }
    let read: Vec<LogAt> = {
        let mut batch = reader.batch(generation);
        let slots: Vec<_> = wanted.iter().map(|(stretch, rows)| batch.log(&at_of(reader, line, seen_through(line, stretch.run, hour)), table, rows.clone())).collect();
        let mut answers = batch.run(None);
        slots.into_iter().map(|slot| answers.take(slot)).collect::<Result<_, _>>()?
    };
    let at: HashMap<(RunId, u64), usize> = found.iter().enumerate().map(|(at, (_, run, row, _))| ((*run, *row), at)).collect();
    for held in &read {
        for index in 0..held.rows.len() {
            let (_, cells) = held.row(index).ok_or_else(|| damaged(form.name, "a child row with no cells"))?;
            let parent = cells.get(usize::from(CHILD_PARENT)).and_then(number).ok_or_else(|| damaged(form.name, "a child row with no parent"))?;
            let Some(&owner) = at.get(&(held.run, parent as u64)) else { continue };
            let child_hour = cells.get(usize::from(CHILD_HOUR)).and_then(number).and_then(|hour| i32::try_from(hour).ok()).ok_or_else(|| damaged(form.name, "a child row with no hour"))?;
            let key = found[owner].3.id.to_string();
            let child = Child { hour: child_hour, cells: form.cells(cells, CHILD_FIRST_CELL, &key, hour)? };
            found[owner].3.children.push(child);
        }
    }
    Ok(())
}

pub fn span_form(reader: &Reader, registration: Registration, instance: &Instance) -> Result<FormId, Refusal> {
    let name = form_name(instance);
    reader.form(&name).ok_or_else(|| unwritten(registration, &format!("the recording holds no form named {name}")))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Open {
    from: i64,
    began: bool,
    lane: u64,
    id: i64,
}

const SPAN_COLUMNS: [Field; 4] = [Field::Value(recording::SPAN_FROM), Field::Value(recording::SPAN_BEGAN), Field::Value(LANE), Field::Value(SPAN_ID)];

fn set(open: &mut Open, at: usize, value: i64) {
    match at {
        0 => open.from = value,
        1 => open.began = value != 0,
        2 => open.lane = value as u64,
        _ => open.id = value,
    }
}

fn declared(dark: Option<&Dark>, open: &BTreeMap<u64, Open>, hour: i32) -> Declared {
    match dark {
        Some(dark) => Declared { light: Light::Dark(dark.clone()), open: BTreeMap::new() },
        None => Declared {
            light: Light::Lit,
            open: open.iter().map(|(&key, held)| (key, Presence { lane: held.lane, id: held.id, began: held.began && held.from == i64::from(hour) })).collect(),
        },
    }
}

pub fn history(reader: &Reader, line: &Line, generation: &Generation, name: &str, form: FormId, first: i32, through: i32) -> Result<Vec<(i32, Vec<Record>)>, Refusal> {
    let table = TableId::Form(form);
    let standings: Standings = {
        let mut batch = reader.batch(generation);
        let slot = batch.standings(line, table, first..=through);
        batch.run(None).take(slot)?
    };
    let lights: Vec<Option<Dark>> = standings.runs.iter().map(|run| light(name, &run.stood)).collect::<Result<_, _>>()?;
    let column = |field: Field| ColumnId { table, field };
    let mut batch = reader.batch(generation);
    let mut planned = Vec::with_capacity(standings.runs.len());
    for (run, dark) in standings.runs.iter().zip(&lights) {
        if dark.is_some() {
            planned.push(None);
            continue;
        }
        let (from, to) = (at_of(reader, line, run.first), at_of(reader, line, run.last));
        let alive = batch.alive(&from, table, Keys::All);
        let values: Vec<_> = SPAN_COLUMNS.iter().map(|&field| batch.column(&from, column(field), Keys::All)).collect();
        let moves: Vec<_> = (run.last > run.first).then(|| std::iter::once(Field::Alive).chain(SPAN_COLUMNS).map(|field| batch.moves(&from, &to, column(field))).collect()).unwrap_or_default();
        planned.push(Some((alive, values, moves)));
    }
    let mut answers = batch.run(None);
    let mut out: Vec<(i32, Vec<Record>)> = Vec::new();
    let mut before: Option<Declared> = None;
    let mut emit = |hour: i32, now: Declared| {
        let records = match &before {
            None => seed(&now),
            Some(held) => delta(held, &now),
        };
        if !records.is_empty() {
            out.push((hour, records));
        }
        before = Some(now);
    };
    for ((run, dark), asked) in standings.runs.iter().zip(&lights).zip(planned) {
        let Some((alive, values, moves)) = asked else {
            emit(run.first, declared(dark.as_ref(), &BTreeMap::new(), run.first));
            continue;
        };
        let alive = answers.take(alive)?;
        let values = values.into_iter().map(|slot| answers.take(slot)).collect::<Result<Vec<_>, _>>()?;
        let mut open: BTreeMap<u64, Open> = BTreeMap::new();
        for (key, _) in alive.keys.iter() {
            let mut held = Open::default();
            for (at, column) in values.iter().enumerate() {
                set(&mut held, at, number(&column.values.get(key)).ok_or_else(|| damaged(name, format!("an open span with no value in column {at}")))?);
            }
            open.insert(key as u64, held);
        }
        emit(run.first, declared(None, &open, run.first));
        let mut changes: Vec<(i32, usize, u64, Cell<'static>)> = Vec::new();
        for (at, slot) in moves.into_iter().enumerate() {
            match answers.take(slot)? {
                Moves::Set(set) => changes.extend(set.into_iter().map(|(hour, key, cell)| (hour, at, key as u64, cell))),
                Moves::Whole(why) => return Err(damaged(name, format!("its spans moved as a whole ({why:?}) inside hours of one standing"))),
            }
        }
        changes.sort_by_key(|&(hour, ..)| hour);
        let mut next = 0;
        while next < changes.len() {
            let hour = changes[next].0;
            while next < changes.len() && changes[next].0 == hour {
                let (_, at, key, cell) = &changes[next];
                match (*at, number(cell)) {
                    (0, None) if matches!(cell, Cell::Absent) => {
                        open.remove(key);
                    }
                    (0, _) => {
                        open.entry(*key).or_default();
                    }
                    (at, Some(value)) => {
                        if let Some(held) = open.get_mut(key) {
                            set(held, at - 1, value);
                        }
                    }
                    (_, None) => {}
                }
                next += 1;
            }
            emit(hour, declared(None, &open, hour));
        }
    }
    Ok(out)
}

pub fn series_form(reader: &Reader, registration: Registration, instance: &Instance) -> Result<FormId, Refusal> {
    span_form(reader, registration, instance)
}

const SERIES_COLUMNS: [Field; 3] = [Field::Alive, Field::Value(crate::streams::NUMBER), Field::Value(crate::streams::MARK)];

struct Lines {
    run: RunId,
    cells: BTreeMap<u64, [Cell<'static>; 2]>,
}

impl Lines {
    fn held(&self, reader: &Reader, name: &str, key: u64) -> Result<Held, Refusal> {
        let Some(cells) = self.cells.get(&key) else { return Ok(Held::Absent) };
        let (number, mark) = crate::streams::held(cells);
        let text = |id: recording::StringId| reader.text(self.run, id).map(Arc::from);
        crate::streams::reading_of(number, mark, &text).map(|reading| Held::of(&reading)).map_err(|why| damaged(name, why))
    }
}

struct Timeline {
    shown: BTreeMap<u64, Held>,
    out: Vec<(i32, Vec<(u64, Held)>)>,
}

impl Timeline {
    fn put(&mut self, hour: i32, changes: Vec<(u64, Held)>) {
        let mut moved = Vec::with_capacity(changes.len());
        for (key, held) in changes {
            let was = self.shown.get(&key).unwrap_or(&Held::Absent);
            if *was == held {
                continue;
            }
            if held == Held::Absent {
                self.shown.remove(&key);
            } else {
                self.shown.insert(key, held.clone());
            }
            moved.push((key, held));
        }
        if !moved.is_empty() {
            self.out.push((hour, moved));
        }
    }

    fn whole(&mut self, hour: i32, now: BTreeMap<u64, Held>) {
        let gone: Vec<(u64, Held)> = self.shown.keys().filter(|key| !now.contains_key(key)).map(|&key| (key, Held::Absent)).collect();
        self.put(hour, gone.into_iter().chain(now).collect());
    }
}

pub fn series_timeline(reader: &Reader, line: &Line, generation: &Generation, name: &str, form: FormId, first: i32, through: i32) -> Result<Vec<(i32, Vec<(u64, Held)>)>, Refusal> {
    let table = TableId::Form(form);
    let standings: Standings = {
        let mut batch = reader.batch(generation);
        let slot = batch.standings(line, table, first..=through);
        batch.run(None).take(slot)?
    };
    let lights: Vec<Option<Dark>> = standings.runs.iter().map(|run| light(name, &run.stood)).collect::<Result<_, _>>()?;
    let column = |field: Field| ColumnId { table, field };
    let mut batch = reader.batch(generation);
    let mut planned = Vec::with_capacity(standings.runs.len());
    for (run, dark) in standings.runs.iter().zip(&lights) {
        if dark.is_some() {
            planned.push(None);
            continue;
        }
        let (from, to) = (at_of(reader, line, run.first), at_of(reader, line, run.last));
        let alive = batch.alive(&from, table, Keys::All);
        let values: Vec<_> = SERIES_COLUMNS[1..].iter().map(|&field| batch.column(&from, column(field), Keys::All)).collect();
        let moves: Vec<_> = (run.last > run.first).then(|| SERIES_COLUMNS.iter().map(|&field| batch.moves(&from, &to, column(field))).collect()).unwrap_or_default();
        planned.push(Some((alive, values, moves)));
    }
    let mut answers = batch.run(None);
    let mut timeline = Timeline { shown: BTreeMap::new(), out: Vec::new() };
    for ((run, dark), asked) in standings.runs.iter().zip(&lights).zip(planned) {
        let Some((alive, values, moves)) = asked else {
            let dark = dark.clone().ok_or_else(|| damaged(name, "a lit run was not asked"))?;
            timeline.whole(run.first, BTreeMap::from([(dataset::level::RECORDED, Held::Dark(dark))]));
            continue;
        };
        let Stood::Held { run: held_by, .. } = &run.stood else { return Err(damaged(name, "a lit run is held by no session")) };
        let alive = answers.take(alive)?;
        let values = values.into_iter().map(|slot| answers.take(slot)).collect::<Result<Vec<_>, _>>()?;
        let mut lines = Lines { run: *held_by, cells: BTreeMap::new() };
        for (key, _) in alive.keys.iter() {
            lines.cells.insert(key as u64, [values[0].values.get(key).into_owned(), values[1].values.get(key).into_owned()]);
        }
        let mut now = BTreeMap::from([(dataset::level::RECORDED, Held::Value(1))]);
        for &key in lines.cells.keys() {
            now.insert(key, lines.held(reader, name, key)?);
        }
        timeline.whole(run.first, now);
        let mut changes: Vec<(i32, usize, u64, Cell<'static>)> = Vec::new();
        for (at, slot) in moves.into_iter().enumerate() {
            match answers.take(slot)? {
                Moves::Set(set) => changes.extend(set.into_iter().map(|(hour, key, cell)| (hour, at, key as u64, cell))),
                Moves::Whole(why) => return Err(damaged(name, format!("its lines moved as a whole ({why:?}) inside hours of one standing"))),
            }
        }
        changes.sort_by_key(|&(hour, at, ..)| (hour, at));
        let mut next = 0;
        let mut touched: Vec<u64> = Vec::new();
        while next < changes.len() {
            let hour = changes[next].0;
            touched.clear();
            while next < changes.len() && changes[next].0 == hour {
                let (_, at, key, cell) = &changes[next];
                match (*at, cell) {
                    (0, Cell::Absent) => {
                        lines.cells.remove(key);
                    }
                    (0, _) => {
                        lines.cells.entry(*key).or_insert([Cell::Absent, Cell::Absent]);
                    }
                    (at, cell) => {
                        if let Some(held) = lines.cells.get_mut(key) {
                            held[at - 1] = cell.clone();
                        }
                    }
                }
                touched.push(*key);
                next += 1;
            }
            touched.sort_unstable();
            touched.dedup();
            let moved = touched.iter().map(|&key| lines.held(reader, name, key).map(|held| (key, held))).collect::<Result<Vec<_>, _>>()?;
            timeline.put(hour, moved);
        }
    }
    Ok(timeline.out)
}
