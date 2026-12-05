use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::sync::Arc;

use dataset::history::{Declared, Presence, delta, seed};
use dataset::level::Held;
use dataset::live::GAP;
use dataset::log::{Child, Occurrence, Run};
use dataset::log_read::{Ask, Cost, Page, Row};
use dataset::stream::{Dark, Record};
use dataset::stream_out::Light;
use dataset::keyed::NameKey;
use dataset::{Facts, Instance, Registration};
use recording::{At, Cell, ColumnId, Field, FormId, Generation, Keys, Line, LogAt, Moves, Reader, Refusal, RunId, Scalar, Standing, Standings, Stood, Stretch, TableId};

use crate::back::{names_resolve, refused, unwritten};
use crate::decl::Decl;
use crate::logs::{AMENDED, CHILD_FIRST_CELL, CHILD_HOUR, CHILD_PARENT, FIRST_CELL, ID, INDEX, fields, index_of};
use crate::named::{Columns, Naming, naming_of};
use crate::streams::{ID as SPAN_ID, LANE};
use crate::{CHILDREN, cells, form_name};

pub const FILTER_NOT_STORED: &str = "log filter not stored";
pub const WITHHELD: &str = "withheld";

fn damaged(name: &str, what: impl std::fmt::Display) -> Refusal {
    refused("damaged", format!("{name}'s form does not read back: {what}"))
}

fn at_of(reader: &Reader, line: &Line, hour: i32) -> At {
    At { revision: reader.revision(), line: line.id, hour }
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
    pub counts: Option<FormId>,
    fields: Vec<Option<u16>>,
    child_fields: Vec<Option<u16>>,
    key_at: Option<u16>,
    child_key_at: Option<u16>,
    named: Option<(&'static Naming, Columns, Vec<bool>)>,
    facts: Facts,
    decl: &'static Decl,
    descriptor: &'static dataset::Descriptor,
}

pub fn log_form(reader: &Reader, decl: &'static Decl, registration: Registration, instance: &Instance, facts: &Facts) -> Result<LogForm, Refusal> {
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
    let key_at = crate::logs::keyed(decl).then(|| crate::logs::key_field(&fields));
    let child_fields = crate::logs::child_fields(descriptor, decl);
    let child_key_at = crate::logs::names_children(decl).then(|| crate::logs::key_field(&child_fields));
    let counts = reader.form(&format!("{name}{}", crate::COUNTS));
    Ok(LogForm { name: decl.name, index, children, counts, fields, child_fields, key_at, child_key_at, named, facts: facts.clone(), decl, descriptor })
}

impl LogForm {
    fn name_key(&self, cells: &[Cell<'static>], first: u16) -> Result<Option<NameKey>, Refusal> {
        self.key_in(cells, first, self.key_at)
    }

    fn key_in(&self, cells: &[Cell<'static>], first: u16, at: Option<u16>) -> Result<Option<NameKey>, Refusal> {
        let Some(at) = at else { return Ok(None) };
        match cells.get(usize::from(first + at)).and_then(bytes) {
            None | Some([]) => Ok(None),
            Some(held) => NameKey::of(held).map(Some).map_err(|why| damaged(self.name, format!("a name key that does not read: {why:?}"))),
        }
    }

    fn whole_cells(&self, cells: &[Cell<'static>], first: u16) -> Result<Vec<widget_core::model::Cell>, Refusal> {
        self.child_fields
            .iter()
            .map(|field| {
                let field = field.ok_or_else(|| damaged(self.name, "a child column the form does not keep"))?;
                let held = cells.get(usize::from(first + field)).and_then(bytes).ok_or_else(|| damaged(self.name, "a cell with no bytes"))?;
                cells::cell(held).map_err(|why| damaged(self.name, format!("{why:?}")))
            })
            .collect()
    }

    fn name_child(&self, out: &mut [widget_core::model::Cell], cells: &[Cell<'static>]) -> Result<Option<NameKey>, Refusal> {
        let Some(key) = self.key_in(cells, CHILD_FIRST_CELL, self.child_key_at)? else { return Ok(None) };
        let unnamed = || damaged(self.name, "a child's name key that its form does not name");
        let child = self.named.as_ref().and_then(|(naming, ..)| naming.child).ok_or_else(unnamed)?;
        let positions = crate::logs::child_named_at(self.descriptor, self.decl, &key).ok_or_else(unnamed)?;
        let named = self.facts.resolved.cells(self.name, &key, || (child.resolve)(&self.facts, &key)).ok_or_else(unnamed)?;
        if named.len() != positions.len() {
            return Err(unnamed());
        }
        for (position, cell) in positions.into_iter().zip(named.iter()) {
            *out.get_mut(position).ok_or_else(unnamed)? = cell.clone();
        }
        Ok(Some(key))
    }

    fn cells(&self, cells: &[Cell<'static>], first: u16, key: &str, asked: i32, name_key: Option<&NameKey>) -> Result<Vec<widget_core::model::Cell>, Refusal> {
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
            columns.fill(naming, key, name_key, &mut out, asked, &self.facts, None);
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
        let name_key = self.name_key(cells, FIRST_CELL)?;
        let cells = self.cells(cells, FIRST_CELL, &id.to_string(), asked, name_key.as_ref())?;
        Ok(Occurrence { born: row.born, id, index, cells, children: Vec::new(), amended })
    }
}

struct Piece {
    stretch: Stretch,
    rows: Range<u64>,
    position: u64,
}

fn pieces(births: &[(Stretch, Range<u64>)], lo: u64, hi: u64) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut at = 0u64;
    for (stretch, rows) in births {
        let count = rows.end - rows.start;
        let (from, to) = (lo.max(at), hi.min(at + count));
        if from < to {
            out.push(Piece { stretch: *stretch, rows: rows.start + (from - at)..rows.start + (to - at), position: from });
        }
        at += count;
    }
    out
}

const SCANNED: u64 = 256;

fn counted(reader: &Reader, line: &Line, generation: &Generation, form: &LogForm, births: &[(Stretch, Range<u64>)], standings: &Standings, hour: i32, filter: &dataset::log::Filter) -> Result<u64, Refusal> {
    let Some(counts) = form.counts else { return Err(refused(FILTER_NOT_STORED, format!("{} keeps no count of its occurrences by the value filtered on", form.name))) };
    let [value] = filter.values() else { return Err(damaged(form.name, "a count asked for several values")) };
    let key = [crate::logs::count_key(filter.column, *value)];
    let mut through: Vec<(RunId, i32)> = Vec::new();
    for (stretch, _) in births {
        let lit = standings.runs.iter().filter(|run| run.first <= stretch.last.min(hour) && run.last >= stretch.first && matches!(run.stood, Stood::Held { run: held, .. } if held == stretch.run)).filter(|run| matches!(light(form.name, &run.stood), Ok(None | Some(Dark::Blind(_))))).map(|run| run.last.min(stretch.last).min(hour)).max();
        let Some(last) = lit else { continue };
        match through.iter_mut().find(|(run, _)| *run == stretch.run) {
            Some((_, held)) => *held = (*held).max(last),
            None => through.push((stretch.run, last)),
        }
    }
    let column = ColumnId { table: TableId::Form(counts), field: Field::Value(crate::logs::COUNT) };
    let mut batch = reader.batch(generation);
    let slots: Vec<_> = through.iter().map(|&(_, last)| batch.column(&at_of(reader, line, last), column, Keys::Listed(&key))).collect();
    let mut answers = batch.run(None);
    let mut total = 0u64;
    for slot in slots {
        let held = answers.take(slot)?;
        if let Some(count) = number(&held.values.get(key[0])) {
            total += u64::try_from(count).map_err(|_| damaged(form.name, "a negative count"))?;
        }
    }
    Ok(total)
}

fn filtered(reader: &Reader, line: &Line, generation: &Generation, form: &LogForm, births: &[(Stretch, Range<u64>)], hour: i32, ask: &Ask, filter: &dataset::log::Filter, known: Option<u64>) -> Result<(u64, Vec<(u64, RunId, u64, Occurrence)>), Refusal> {
    let index = TableId::Form(form.index);
    let wanted = ask.offset..ask.offset + u64::from(ask.limit);
    let mut ranked: Vec<(u64, RunId, u64, Occurrence)> = Vec::new();
    let mut rank = 0u64;
    'scan: for (stretch, rows) in births.iter().rev() {
        let at = line.stretches.iter().position(|held| held == stretch).ok_or_else(|| damaged(form.name, "a stretch its births name is not on the line"))?;
        let mut end = rows.end;
        while end > rows.start {
            if known.is_some_and(|_| rank >= wanted.end) {
                break 'scan;
            }
            let start = end.saturating_sub(SCANNED).max(rows.start);
            let held = {
                let mut batch = reader.batch(generation);
                let slot = batch.line_log(&at_of(reader, line, hour), index, at, start..end);
                batch.run(None).take(slot)?
            };
            if held.rows.len() as u64 != end - start {
                return Err(damaged(form.name, format!("session {} holds {} of the {} rows its births name", stretch.run.0, held.rows.len(), end - start)));
            }
            for at in (0..held.rows.len()).rev() {
                let (row, cells) = held.row(at).ok_or_else(|| damaged(form.name, "a row with no cells"))?;
                let index = index_of(cells.get(usize::from(INDEX)).and_then(bytes).ok_or_else(|| damaged(form.name, "an occurrence with no index"))?).map_err(|why| damaged(form.name, format!("{why:?}")))?;
                if !filter.matches_pairs(&index) {
                    continue;
                }
                if wanted.contains(&rank) {
                    ranked.push((rank, stretch.run, row.row, form.occurrence(row, cells, hour)?));
                }
                rank += 1;
            }
            end = start;
        }
    }
    let total = match known {
        Some(total) if rank > total || (rank < wanted.end && rank != total) => return Err(damaged(form.name, format!("its count of {total} occurrences by the value filtered on disagrees with the {rank} it holds"))),
        Some(total) => total,
        None => rank,
    };
    let mut found: Vec<(u64, RunId, u64, Occurrence)> = ranked.into_iter().map(|(rank, run, row, occurrence)| (total - 1 - rank, run, row, occurrence)).collect();
    found.reverse();
    Ok((total, found))
}

pub fn page(reader: &Reader, line: &Line, generation: &Generation, form: &LogForm, hour: i32, ask: &Ask) -> Result<Page, Refusal> {
    let index = TableId::Form(form.index);
    let births = {
        let mut batch = reader.batch(generation);
        let slot = batch.carried(&at_of(reader, line, hour), form.index);
        batch.run(None).take(slot)?
    };
    let recording::Carried::Log { rows: births } = births.body else { return Err(damaged(form.name, "a log form read back as a table")) };
    let head = births.first().map_or(hour, |(stretch, _)| stretch.first);
    let standings = {
        let mut batch = reader.batch(generation);
        let slot = batch.standings(line, index, head..=hour);
        batch.run(None).take(slot)?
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
    let (total, mut found) = match &ask.filter {
        Some(filter) => {
            let known = match filter.values() {
                [_] => Some(counted(reader, line, generation, form, &births, &standings, hour, filter)?),
                _ => None,
            };
            filtered(reader, line, generation, form, &births, hour, ask, filter, known)?
        }
        None => (births.iter().map(|(_, rows)| rows.end - rows.start).sum(), Vec::new()),
    };
    let hi = total.saturating_sub(ask.offset);
    let lo = hi.saturating_sub(u64::from(ask.limit));
    let wanted = if ask.filter.is_some() { Vec::new() } else { pieces(&births, lo, hi) };
    if !found.is_empty() {
        children(reader, line, generation, form, hour, &mut found)?;
    }
    if !wanted.is_empty() {
        let read: Vec<LogAt> = {
            let mut batch = reader.batch(generation);
            let slots: Vec<_> = wanted
                .iter()
                .map(|piece| {
                    let stretch = line.stretches.iter().position(|held| *held == piece.stretch).ok_or_else(|| damaged(form.name, "a stretch its births name is not on the line"))?;
                    Ok(batch.line_log(&at_of(reader, line, hour), index, stretch, piece.rows.clone()))
                })
                .collect::<Result<_, Refusal>>()?;
            let mut answers = batch.run(None);
            slots.into_iter().map(|slot| answers.take(slot)).collect::<Result<_, _>>()?
        };
        for (piece, held) in wanted.iter().zip(&read) {
            if held.rows.len() as u64 != piece.rows.end - piece.rows.start {
                return Err(damaged(form.name, format!("session {} holds {} of the {} rows its births name", piece.stretch.run.0, held.rows.len(), piece.rows.end - piece.rows.start)));
            }
            for (at, row) in held.rows.iter().enumerate() {
                let (_, cells) = held.row(at).ok_or_else(|| damaged(form.name, "a row with no cells"))?;
                found.push((piece.position + at as u64, piece.stretch.run, row.row, form.occurrence(row, cells, hour)?));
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
            let (row, cells) = held.row(index).ok_or_else(|| damaged(form.name, "a child row with no cells"))?;
            let parent = cells.get(usize::from(CHILD_PARENT)).and_then(number).ok_or_else(|| damaged(form.name, "a child row with no parent"))?;
            let origin = match (row.key >> 64) as u64 {
                0 => held.run,
                inherited => RunId(u32::try_from(inherited - 1).map_err(|_| damaged(form.name, "a child row naming no session"))?),
            };
            let Some(&owner) = at.get(&(origin, parent as u64)) else { continue };
            let child_hour = cells.get(usize::from(CHILD_HOUR)).and_then(number).and_then(|hour| i32::try_from(hour).ok()).ok_or_else(|| damaged(form.name, "a child row with no hour"))?;
            let key = found[owner].3.id.to_string();
            let mut child_cells = if form.key_at.is_some() { form.whole_cells(cells, CHILD_FIRST_CELL)? } else { form.cells(cells, CHILD_FIRST_CELL, &key, hour, None)? };
            let named = form.name_child(&mut child_cells, cells)?;
            let child = Child { hour: child_hour, cells: child_cells, named };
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

fn presence(held: &Open, hour: i32) -> Presence {
    Presence { lane: held.lane, id: held.id, began: held.began && held.from == i64::from(hour) }
}

fn declared(dark: Option<&Dark>, open: &BTreeMap<u64, Open>, hour: i32) -> Declared {
    match dark {
        Some(dark) => Declared { light: Light::Dark(dark.clone()), open: BTreeMap::new() },
        None => Declared { light: Light::Lit, open: open.iter().map(|(&key, held)| (key, presence(held, hour))).collect() },
    }
}

fn emit(out: &mut Vec<(i32, Vec<Record>)>, before: &mut Option<Declared>, hour: i32, now: Declared) {
    let records = match before {
        None => seed(&now),
        Some(held) => delta(held, &now),
    };
    if !records.is_empty() {
        out.push((hour, records));
    }
    *before = Some(now);
}

fn moved(before: &mut Declared, open: &BTreeMap<u64, Open>, touched: &BTreeSet<u64>, hour: i32) -> Vec<Record> {
    let mut records = Vec::new();
    let mut opened = Vec::new();
    for &key in touched {
        let now = open.get(&key).map(|held| presence(held, hour));
        let was = before.open.get(&key);
        let continues = matches!((now, was), (Some(p), Some(held)) if !p.began && p.lane == held.lane && p.id == held.id);
        if !continues && was.is_some() {
            records.push(Record::Close { key });
        }
        match now {
            Some(p) => {
                if !continues {
                    opened.push(Record::Open { key, lane: p.lane, id: p.id, known: p.began });
                }
                before.open.insert(key, p);
            }
            None => _ = before.open.remove(&key),
        }
    }
    records.extend(opened);
    records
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
    for ((run, dark), asked) in standings.runs.iter().zip(&lights).zip(planned) {
        let Some((alive, values, moves)) = asked else {
            emit(&mut out, &mut before, run.first, declared(dark.as_ref(), &BTreeMap::new(), run.first));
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
        emit(&mut out, &mut before, run.first, declared(None, &open, run.first));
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
            let mut touched = BTreeSet::new();
            while next < changes.len() && changes[next].0 == hour {
                let (_, at, key, cell) = &changes[next];
                touched.insert(*key);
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
            let Some(held) = before.as_mut() else { return Err(damaged(name, "its spans moved before any standing declared them")) };
            let records = moved(held, &open, &touched, hour);
            if !records.is_empty() {
                out.push((hour, records));
            }
        }
    }
    Ok(out)
}

pub fn series_form(reader: &Reader, registration: Registration, instance: &Instance) -> Result<(FormId, String), Refusal> {
    let name = match registration.chain() {
        true => format!("{}{}", form_name(instance), crate::SERIES),
        false => form_name(instance),
    };
    let form = reader.form(&name).ok_or_else(|| unwritten(registration, &format!("the recording holds no form named {name}")))?;
    Ok((form, name))
}

const SERIES_COLUMNS: [Field; 3] = [Field::Alive, Field::Value(crate::streams::NUMBER), Field::Value(crate::streams::MARK)];

struct Lines {
    run: RunId,
    cells: BTreeMap<u64, [Cell<'static>; 2]>,
    inherited: Option<Inherited>,
}

struct Inherited {
    run: RunId,
    lines: BTreeMap<u64, [Cell<'static>; 2]>,
    gone: std::collections::BTreeSet<u64>,
}

fn decoded(reader: &Reader, name: &str, run: RunId, cells: &[Cell<'static>; 2]) -> Result<Held, Refusal> {
    let (number, mark) = crate::streams::held(cells);
    let text = |id: recording::StringId| reader.text(run, id).map(Arc::from);
    crate::streams::reading_of(number, mark, &text).map(|reading| Held::of(&reading)).map_err(|why| damaged(name, why))
}

impl Lines {
    fn held(&self, reader: &Reader, name: &str, key: u64) -> Result<Held, Refusal> {
        if let Some(cells) = self.cells.get(&key) {
            return decoded(reader, name, self.run, cells);
        }
        match self.inherited.as_ref().filter(|inherited| !inherited.gone.contains(&key)).and_then(|inherited| inherited.lines.get(&key).map(|cells| (inherited.run, cells))) {
            Some((run, cells)) => decoded(reader, name, run, cells),
            None => Ok(Held::Absent),
        }
    }

    fn keys(&self) -> Vec<u64> {
        let mut keys: Vec<u64> = self.cells.keys().copied().collect();
        if let Some(inherited) = &self.inherited {
            keys.extend(inherited.lines.keys().filter(|key| !inherited.gone.contains(key)));
        }
        keys.sort_unstable();
        keys.dedup();
        keys
    }
}

fn seeded_cut(line: &Line, run: RunId, hour: i32) -> Option<(RunId, i32)> {
    let at = line.stretches.iter().position(|stretch| stretch.run == run && stretch.first <= hour && hour <= stretch.last)?;
    let first = (0..=at).rev().take_while(|&index| line.stretches[index].run == run).last()?;
    let before = line.stretches.get(first.checked_sub(1)?)?;
    Some((before.run, before.last))
}

#[derive(Default)]
pub struct Timeline {
    shown: BTreeMap<u64, Held>,
    out: Vec<(i32, Vec<(u64, Held)>)>,
}

impl Timeline {
    pub fn finish(self) -> Vec<(i32, Vec<(u64, Held)>)> {
        self.out
    }

    pub fn put(&mut self, hour: i32, changes: Vec<(u64, Held)>) {
        let changes: BTreeMap<u64, Held> = changes.into_iter().collect();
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

    pub fn whole(&mut self, hour: i32, now: BTreeMap<u64, Held>) {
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
    let gone = reader.form(&format!("{name}{}", recording::GONE)).map(TableId::Form);
    let held_gone: Vec<bool> = match gone {
        Some(gone) => {
            let mut batch = reader.batch(generation);
            let slot = batch.standings(line, gone, first..=through);
            let gone_standings = batch.run(None).take(slot)?;
            standings.runs.iter().map(|run| gone_standings.runs.iter().any(|held| held.first <= run.first && run.first <= held.last && matches!(held.stood, Stood::Held { .. }))).collect()
        }
        None => vec![false; standings.runs.len()],
    };
    let column = |field: Field| ColumnId { table, field };
    let mut batch = reader.batch(generation);
    let mut planned = Vec::with_capacity(standings.runs.len());
    for ((run, dark), &seeded) in standings.runs.iter().zip(&lights).zip(&held_gone) {
        if dark.is_some() {
            planned.push(None);
            continue;
        }
        let (from, to) = (at_of(reader, line, run.first), at_of(reader, line, run.last));
        let alive = batch.alive(&from, table, Keys::All);
        let values: Vec<_> = SERIES_COLUMNS[1..].iter().map(|&field| batch.column(&from, column(field), Keys::All)).collect();
        let moves: Vec<_> = (run.last > run.first).then(|| SERIES_COLUMNS.iter().map(|&field| batch.moves(&from, &to, column(field))).collect()).unwrap_or_default();
        let held_by = match &run.stood {
            Stood::Held { run: held_by, .. } => Some(*held_by),
            _ => None,
        };
        let inherited = match (gone, held_by.and_then(|held_by| seeded_cut(line, held_by, run.first))) {
            (Some(gone), Some((parent, cut))) if seeded => {
                let gone_moves = (run.last > run.first).then(|| batch.moves(&from, &to, ColumnId { table: gone, field: Field::Alive }));
                Some((parent, batch.carried(&at_of(reader, line, cut), form), batch.alive(&from, gone, Keys::All), gone_moves))
            }
            _ => None,
        };
        planned.push(Some((alive, values, moves, inherited)));
    }
    let mut answers = batch.run(None);
    let mut timeline = Timeline::default();
    for ((run, dark), asked) in standings.runs.iter().zip(&lights).zip(planned) {
        let Some((alive, values, moves, inherited)) = asked else {
            let dark = dark.clone().ok_or_else(|| damaged(name, "a lit run was not asked"))?;
            timeline.whole(run.first, BTreeMap::from([(dataset::level::RECORDED, Held::Dark(dark))]));
            continue;
        };
        let Stood::Held { run: held_by, .. } = &run.stood else { return Err(damaged(name, "a lit run is held by no session")) };
        let alive = answers.take(alive)?;
        let values = values.into_iter().map(|slot| answers.take(slot)).collect::<Result<Vec<_>, _>>()?;
        let mut lines = Lines { run: *held_by, cells: BTreeMap::new(), inherited: None };
        for (key, _) in alive.keys.iter() {
            lines.cells.insert(key as u64, [values[0].values.get(key).into_owned(), values[1].values.get(key).into_owned()]);
        }
        let mut changes: Vec<(i32, usize, u64, Cell<'static>)> = Vec::new();
        if let Some((parent, carried, gone_alive, gone_moves)) = inherited {
            let carried = answers.take(carried)?;
            let recording::Carried::Table { columns, keys, cells } = &carried.body else { return Err(damaged(name, "the session it was seeded from holds no table of lines")) };
            let at = |row: usize, field: u16| cells.get(row * columns + usize::from(field)).cloned().unwrap_or(Cell::Absent);
            let lines_of = keys.iter().enumerate().map(|(row, &key)| (key as u64, [at(row, crate::streams::NUMBER), at(row, crate::streams::MARK)])).collect();
            let gone_now = answers.take(gone_alive)?.keys.iter().map(|(key, _)| key as u64).collect();
            lines.inherited = Some(Inherited { run: parent, lines: lines_of, gone: gone_now });
            if let Some(slot) = gone_moves {
                match answers.take(slot)? {
                    Moves::Set(set) => changes.extend(set.into_iter().map(|(hour, key, cell)| (hour, SERIES_COLUMNS.len(), key as u64, cell))),
                    Moves::Whole(why) => return Err(damaged(name, format!("its dropped lines moved as a whole ({why:?}) inside hours of one standing"))),
                }
            }
        }
        let mut now = BTreeMap::from([(dataset::level::RECORDED, Held::Value(1))]);
        for key in lines.keys() {
            now.insert(key, lines.held(reader, name, key)?);
        }
        timeline.whole(run.first, now);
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
                    (at, cell) if at == SERIES_COLUMNS.len() => {
                        if let Some(inherited) = lines.inherited.as_mut() {
                            match cell {
                                Cell::Absent => inherited.gone.remove(key),
                                _ => inherited.gone.insert(*key),
                            };
                        }
                    }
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
    Ok(timeline.finish())
}
