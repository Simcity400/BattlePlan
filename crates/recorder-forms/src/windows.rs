use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::sync::Arc;

use dataset::history::{Declared, Presence, delta, seed};
use dataset::level::Held;
use dataset::live::GAP;
use dataset::log::{Child, Occurrence, Run};
use dataset::log_read::{Ask, Cost, Page, Row};
use dataset::stream::{Dark, Record};
use dataset::stream_out::Light;
use dataset::keyed::{NameKey, Named};
use dataset::{Facts, Instance, Registration};
use widget_data::{Fixed, TextValue, Value};
use recording::{At, Cell, ColumnId, Field, FormId, Generation, Keys, Line, LogAt, Moves, Reader, Refusal, RunId, Scalar, Slot, Standing, Standings, Stood, Stretch, TableId};

use crate::back::{companion_of, form_of, names_resolve, refused};
use crate::decl::Decl;
use crate::logs::{AMENDED, CHILD_FIRST_CELL, CHILD_HOUR, CHILD_PARENT, FIRST_CELL, ID, INDEX, fields, index_matches, index_of};
use crate::named::{Columns, Naming, naming_of};
use crate::streams::{ID as SPAN_ID, LANE};
use crate::{CHILDREN, cells, form_name};

mod feed;
mod sifted;
pub use feed::feed_page;
pub use sifted::sifted_page;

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

fn dark_runs(name: &str, standings: &Standings, loads: &[i32]) -> Result<Vec<Run>, Refusal> {
    let mut runs: Vec<Run> = Vec::new();
    for run in &standings.runs {
        if let Some(dark) = light(name, &run.stood)? {
            dataset::log::dark_run(&mut runs, run.first, run.last, dark, loads);
        }
    }
    Ok(runs)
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
    pub amended: Option<FormId>,
    pub counts: Option<FormId>,
    fields: Vec<Option<u16>>,
    child_fields: Vec<Option<u16>>,
    key_at: Option<u16>,
    child_key_at: Option<u16>,
    named: Option<(&'static Naming, Columns, Vec<bool>)>,
    numbering: Option<Numbering>,
    facts: Facts,
    decl: &'static Decl,
    descriptor: &'static dataset::Descriptor,
}

pub fn log_form(reader: &Reader, decl: &'static Decl, registration: Registration, instance: &Instance, facts: &Facts) -> Result<LogForm, Refusal> {
    names_resolve(decl, registration)?;
    let name = form_name(instance);
    let index = form_of(reader, registration, &name)?;
    let children = form_of(reader, registration, &format!("{name}{CHILDREN}"))?;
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
    let amended = companion_of(reader, &format!("{name}{}", recording::AMENDED))?;
    let counts = companion_of(reader, &format!("{name}{}", crate::COUNTS))?;
    let numbering = named.as_ref().and_then(|(naming, ..)| Numbering::of(naming, descriptor));
    Ok(LogForm { name: decl.name, index, children, amended, counts, fields, child_fields, key_at, child_key_at, named, numbering, facts: facts.clone(), decl, descriptor })
}

struct Numbering {
    at: usize,
    by: usize,
    missing: &'static str,
}

impl Numbering {
    fn of(naming: &Naming, descriptor: &dataset::Descriptor) -> Option<Numbering> {
        let numbered = naming.numbered?;
        let resolver = naming.resolver.filter(|resolver| resolver.pure)?;
        Some(Numbering {
            at: descriptor.columns.iter().position(|column| column.key == numbered.column)?,
            by: resolver.columns.iter().position(|&column| column == numbered.by)?,
            missing: numbered.missing,
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct Tally {
    hour: i32,
    births: Vec<(Stretch, Range<u64>)>,
    counts: HashMap<Arc<str>, u32>,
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

    fn whole_cells(&self, cells: &[Cell<'static>], first: u16) -> Result<Vec<widget_data::model::Cell>, Refusal> {
        self.child_fields
            .iter()
            .map(|field| {
                let Some(field) = *field else { return Ok(widget_data::model::Cell::Empty) };
                let held = cells.get(usize::from(first + field)).and_then(bytes).ok_or_else(|| damaged(self.name, "a cell with no bytes"))?;
                cells::cell(held).map_err(|why| damaged(self.name, format!("{why:?}")))
            })
            .collect()
    }

    fn name_child(&self, out: &mut [widget_data::model::Cell], cells: &[Cell<'static>]) -> Result<Option<NameKey>, Refusal> {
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

    fn cells(&self, cells: &[Cell<'static>], first: u16, key: &str, asked: i32, name_key: Option<&NameKey>, include_children: bool) -> Result<Vec<widget_data::model::Cell>, Refusal> {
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
                None if covered(at) => Ok(widget_data::model::Cell::Empty),
                None => Err(damaged(self.name, "a column the form does not keep")),
            })
            .collect::<Result<Vec<_>, _>>()?;
        if let Some((naming, columns, _)) = &self.named {
            if include_children {
                columns.fill(naming, key, name_key, &mut out, asked, &self.facts, None);
            } else {
                columns.fill_shallow(naming, key, name_key, &mut out, asked, &self.facts, None);
            }
        }
        Ok(out)
    }

    fn counted_as(&self, cells: &[Cell<'static>], by: usize) -> Result<Option<Arc<str>>, Refusal> {
        let Some(resolver) = self.named.as_ref().and_then(|(naming, ..)| naming.resolver.map(|resolver| (naming.dataset, resolver))) else { return Ok(None) };
        let Some(key) = self.name_key(cells, FIRST_CELL)? else { return Ok(None) };
        let (dataset, resolver) = resolver;
        let found = self.facts.resolved.cells(dataset, &key, || match (resolver.resolve)(&self.facts, "", Some(&key), 0) {
            Some(Named::Cells(found)) => Some(found),
            _ => None,
        });
        Ok(found.and_then(|found| match found.get(by) {
            Some(widget_data::model::Cell::Text(TextValue::Known(text))) => Some(Arc::from(text.as_str())),
            _ => None,
        }))
    }

    fn raw_key<'a>(&self, cells: &'a [Cell<'static>]) -> Option<&'a [u8]> {
        let at = self.key_at?;
        let raw = cells.get(usize::from(FIRST_CELL + at)).and_then(bytes)?;
        (!raw.is_empty()).then_some(raw)
    }

    fn counted_as_raw(&self, raw: &[u8], by: usize) -> Result<Option<Arc<str>>, Refusal> {
        let Some(resolver) = self.named.as_ref().and_then(|(naming, ..)| naming.resolver.map(|resolver| (naming.dataset, resolver))) else { return Ok(None) };
        let key = NameKey::of(raw).map_err(|why| damaged(self.name, format!("{why:?}")))?;
        let (dataset, resolver) = resolver;
        let found = self.facts.resolved.cells(dataset, &key, || match (resolver.resolve)(&self.facts, "", Some(&key), 0) {
            Some(Named::Cells(found)) => Some(found),
            _ => None,
        });
        Ok(found.and_then(|found| match found.get(by) {
            Some(widget_data::model::Cell::Text(TextValue::Known(text))) => Some(Arc::from(text.as_str())),
            _ => None,
        }))
    }

    fn counted_as_cached<S: std::hash::BuildHasher>(
        &self,
        cells: &[Cell<'static>],
        by: usize,
        cache: &mut HashMap<Box<[u8]>, Option<Arc<str>>, S>,
    ) -> Result<Option<Arc<str>>, Refusal> {
        let Some(raw) = self.raw_key(cells) else { return Ok(None) };
        if let Some(hit) = cache.get(raw) {
            return Ok(hit.clone());
        }
        let resolved = self.counted_as_raw(raw, by)?;
        cache.insert(Box::from(raw), resolved.clone());
        Ok(resolved)
    }

    fn hidden(&self, cells: &[Cell<'static>]) -> Result<bool, Refusal> {
        let Some((naming, ..)) = &self.named else { return Ok(false) };
        if naming.hides.is_none() || self.facts.show_hidden {
            return Ok(false);
        }
        Ok(naming.hidden(&self.facts, self.name_key(cells, FIRST_CELL)?.as_ref()))
    }

    fn admits(&self, sift: &dataset::log_sift::Sift, row: &recording::LogRow, cells: &[Cell<'static>], asked: i32, shallow: &Occurrence) -> Result<bool, Refusal> {
        if sift.search.is_none() {
            return Ok(sift.admits(&shallow.cells));
        }
        Ok(sift.admits(&self.occurrence(row, cells, asked, true)?.cells))
    }

    fn occurrence(&self, row: &recording::LogRow, cells: &[Cell<'static>], asked: i32, include_children: bool) -> Result<Occurrence, Refusal> {
        let cell = |at: u16| cells.get(usize::from(at)).ok_or_else(|| damaged(self.name, "a row shorter than its form"));
        let id = number(cell(ID)?).ok_or_else(|| damaged(self.name, "an occurrence with no id"))? as u64;
        let index = index_of(bytes(cell(INDEX)?).ok_or_else(|| damaged(self.name, "an occurrence with no index"))?).map_err(|why| damaged(self.name, format!("{why:?}")))?;
        let amended = match cell(AMENDED)? {
            Cell::Missing(_) => None,
            held => Some(i32::try_from(number(held).ok_or_else(|| damaged(self.name, "an amendment hour that is no number"))?).map_err(|_| damaged(self.name, "an amendment hour out of range"))?),
        };
        let name_key = self.name_key(cells, FIRST_CELL)?;
        let cells = self.cells(cells, FIRST_CELL, &id.to_string(), asked, name_key.as_ref(), include_children)?;
        Ok(Occurrence { born: row.born, id, index, cells, children: Vec::new(), amended })
    }

    fn occurrence_cached(
        &self,
        row: &recording::LogRow,
        cells: &[Cell<'static>],
        asked: i32,
        include_children: bool,
        raw_guard: Option<&dataset::keyed::RawResolved<'_>>,
        raw_cache: &mut HashMap<Box<[u8]>, Option<Arc<[widget_data::model::Cell]>>, crate::chain::FastHash>,
        pending: &mut Vec<(Box<[u8]>, Option<Arc<[widget_data::model::Cell]>>)>,
    ) -> Result<Occurrence, Refusal> {
        let Some((naming, columns, covered)) = &self.named else {
            return self.occurrence(row, cells, asked, include_children);
        };
        let Some(resolver) = naming.resolver.filter(|r| r.pure) else {
            return self.occurrence(row, cells, asked, include_children);
        };
        if !include_children && naming.shallow.is_some() {
            return self.occurrence(row, cells, asked, include_children);
        }
        let cell = |at: u16| cells.get(usize::from(at)).ok_or_else(|| damaged(self.name, "a row shorter than its form"));
        let id = number(cell(ID)?).ok_or_else(|| damaged(self.name, "an occurrence with no id"))? as u64;
        let index = index_of(bytes(cell(INDEX)?).ok_or_else(|| damaged(self.name, "an occurrence with no index"))?).map_err(|why| damaged(self.name, format!("{why:?}")))?;
        let amended = match cell(AMENDED)? {
            Cell::Missing(_) => None,
            held => Some(i32::try_from(number(held).ok_or_else(|| damaged(self.name, "an amendment hour that is no number"))?).map_err(|_| damaged(self.name, "an amendment hour out of range"))?),
        };
        let mut out = self
            .fields
            .iter()
            .enumerate()
            .map(|(at, field)| match field {
                Some(field) => {
                    let held = cells.get(usize::from(FIRST_CELL + field)).and_then(bytes).ok_or_else(|| damaged(self.name, "a cell with no bytes"))?;
                    cells::cell(held).map_err(|why| damaged(self.name, format!("{why:?}")))
                }
                None if covered[at] => Ok(widget_data::model::Cell::Empty),
                None => Err(damaged(self.name, "a column the form does not keep")),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let id_str = if naming.country.is_some() { id.to_string() } else { String::new() };
        let key_str = id_str.as_str();
        let want_resolved = naming
            .country
            .is_none_or(|country| matches!((country.row)(key_str), crate::named::Row::Resolved | crate::named::Row::Both));
        let found: Option<Arc<[widget_data::model::Cell]>> = if !want_resolved {
            None
        } else {
            match self.raw_key(cells) {
                None => None,
                Some(raw) => {
                    if let Some(hit) = raw_guard.and_then(|g| g.get(raw)) {
                        hit.cloned()
                    } else if let Some(hit) = raw_cache.get(raw) {
                        hit.clone()
                    } else {
                        let name_key = NameKey::of(raw).map_err(|why| damaged(self.name, format!("a name key that does not read: {why:?}")))?;
                        let resolved: Option<Arc<[widget_data::model::Cell]>> = match (resolver.resolve)(&self.facts, key_str, Some(&name_key), asked) {
                            Some(Named::Cells(found)) => Some(Arc::from(found)),
                            _ => None,
                        };
                        let boxed: Box<[u8]> = Box::from(raw);
                        raw_cache.insert(boxed.clone(), resolved.clone());
                        pending.push((boxed, resolved.clone()));
                        resolved
                    }
                }
            }
        };
        columns.fill_pure_cached(naming, key_str, found.as_deref(), &mut out, asked, &self.facts, None);
        Ok(Occurrence { born: row.born, id, index, cells: out, children: Vec::new(), amended })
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

const SCANNED: u64 = 4096;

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

#[expect(clippy::too_many_arguments, reason = "filtered log scanning needs the reader, line, generation, form, births, hour, ask, filter, known count and whether child rows are wanted")]
fn filtered(reader: &Reader, line: &Line, generation: &Generation, form: &LogForm, births: &[(Stretch, Range<u64>)], hour: i32, ask: &Ask, filter: &dataset::log::Filter, known: Option<u64>, include_children: bool) -> Result<(u64, Vec<(u64, RunId, u64, Occurrence)>), Refusal> {
    let index = TableId::Form(form.index);
    let wanted = ask.offset..ask.offset + u64::from(ask.limit);
    let needs_hidden = form.named.as_ref().is_some_and(|(naming, ..)| naming.hides.is_some()) && !form.facts.show_hidden;
    let mut scan_fields = vec![INDEX];
    if needs_hidden && let Some(key_at) = form.key_at {
        let kf = FIRST_CELL + key_at;
        if kf != INDEX {
            scan_fields.push(kf);
        }
    }
    let chunks = piece_chunks(&pieces(births, 0, u64::MAX), true);
    let mut matched: Vec<(u64, usize, RunId, u64)> = Vec::new();
    let mut rank = 0u64;
    let wave_size = if ask.limit == u32::MAX { chunks.len().max(1) } else { WAVE_CHUNKS };
    'scan: for wave in chunks.chunks(wave_size) {
        if known.is_some_and(|_| rank >= wanted.end) {
            break;
        }
        let read_chunks = read_log_wave_fields(reader, line, generation, form, hour, wave, Some(&scan_fields))?;
        for ((stretch, _), (run, held)) in wave.iter().zip(read_chunks) {
            let stretch_idx = line
                .stretches
                .iter()
                .position(|s| s == stretch)
                .ok_or_else(|| damaged(form.name, "a stretch its births name is not on the line"))?;
            for at in (0..held.rows.len()).rev() {
                let (row, cells) = held.row(at).ok_or_else(|| damaged(form.name, "a row with no cells"))?;
                let raw_idx = cells.get(usize::from(INDEX)).and_then(bytes).ok_or_else(|| damaged(form.name, "an occurrence with no index"))?;
                let hit = index_matches(raw_idx, |col, val| col == filter.column && filter.contains(val))
                    .map_err(|why| damaged(form.name, format!("{why:?}")))?;
                if !hit {
                    continue;
                }
                if wanted.contains(&rank) && (!needs_hidden || !form.hidden(cells)?) {
                    matched.push((rank, stretch_idx, run, row.row));
                }
                rank += 1;
                if known.is_some_and(|_| rank >= wanted.end) {
                    break 'scan;
                }
            }
        }
    }
    let total = match known {
        Some(total) if rank > total || (rank < wanted.end && rank != total) => return Err(damaged(form.name, format!("its count of {total} occurrences by the value filtered on disagrees with the {rank} it holds"))),
        Some(total) => total,
        None => rank,
    };
    let mut ranked: Vec<(u64, RunId, u64, Occurrence)> = Vec::with_capacity(matched.len());
    if !matched.is_empty() {
        let mut by_stretch: BTreeMap<usize, Vec<u64>> = BTreeMap::new();
        for &(_, stretch_idx, _, row_id) in &matched {
            by_stretch.entry(stretch_idx).or_default().push(row_id);
        }
        let mut stretches: Vec<(usize, Vec<u64>)> = Vec::with_capacity(by_stretch.len());
        for (stretch_idx, mut row_ids) in by_stretch {
            row_ids.sort_unstable();
            row_ids.dedup();
            stretches.push((stretch_idx, row_ids));
        }
        let at = at_of(reader, line, hour);
        let logs: Vec<LogAt> = {
            let mut batch = reader.batch(generation);
            let slots: Vec<_> = stretches
                .iter()
                .map(|&(stretch_idx, ref row_ids)| batch.line_log_rows(&at, index, stretch_idx, row_ids.clone()))
                .collect();
            let mut answers = batch.run(None);
            slots.into_iter().map(|slot| answers.take(slot)).collect::<Result<_, _>>()?
        };
        if matched.len() >= 128 {
            let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(6).min(matched.len());
            let chunk = matched.len().div_ceil(threads);
            let stretches_ref = &stretches;
            let logs_ref = &logs;
            let parts: Vec<Result<Vec<(u64, RunId, u64, Occurrence)>, Refusal>> = std::thread::scope(|scope| {
                let handles: Vec<_> = matched
                    .chunks(chunk)
                    .map(|slice| {
                        scope.spawn(move || {
                            let mut out = Vec::with_capacity(slice.len());
                            for &(r, stretch_idx, run, row_id) in slice {
                                let pos = stretches_ref.binary_search_by_key(&stretch_idx, |&(s, _)| s).map_err(|_| damaged(form.name, "a matched row outside stretch groups"))?;
                                let held = logs_ref.get(pos).ok_or_else(|| damaged(form.name, "a matched row outside stretch logs"))?;
                                let at_row = held
                                    .rows
                                    .binary_search_by_key(&row_id, |row| row.row)
                                    .map_err(|_| damaged(form.name, "a matched row missing from its log rows"))?;
                                let (row, cells) = held.row(at_row).ok_or_else(|| damaged(form.name, "a row with no cells"))?;
                                out.push((r, run, row_id, form.occurrence(row, cells, hour, include_children)?));
                            }
                            Ok(out)
                        })
                    })
                    .collect();
                handles.into_iter().map(|h| h.join().expect("filtered occurrence worker panicked")).collect()
            });
            for part in parts {
                ranked.extend(part?);
            }
        } else {
            for &(r, stretch_idx, run, row_id) in &matched {
                let pos = stretches.binary_search_by_key(&stretch_idx, |&(s, _)| s).map_err(|_| damaged(form.name, "a matched row outside stretch groups"))?;
                let held = logs.get(pos).ok_or_else(|| damaged(form.name, "a matched row outside stretch logs"))?;
                let at_row = held
                    .rows
                    .binary_search_by_key(&row_id, |row| row.row)
                    .map_err(|_| damaged(form.name, "a matched row missing from its log rows"))?;
                let (row, cells) = held.row(at_row).ok_or_else(|| damaged(form.name, "a row with no cells"))?;
                ranked.push((r, run, row_id, form.occurrence(row, cells, hour, include_children)?));
            }
        }
    }
    let mut found: Vec<(u64, RunId, u64, Occurrence)> = ranked.into_iter().map(|(rank, run, row, occurrence)| (total - 1 - rank, run, row, occurrence)).collect();
    found.reverse();
    Ok((total, found))
}

type FeedHigh = (i32, Vec<(Stretch, Range<u64>)>, Arc<Vec<native_politics::feed_view::FeedEntry>>);

pub struct LogCursor {
    pub hour: i32,
    pub births: Vec<(Stretch, Range<u64>)>,
    pub page: Page,
    pub found: Vec<(u64, RunId, u64, Occurrence)>,
    pub gaps: Vec<Run>,
    pub total: u64,
    pub head: i32,
    pub tally: Option<Tally>,
    feed: Option<Arc<native_politics::feed_view::FeedIndex>>,
    feed_high: Option<FeedHigh>,
    sifted: Option<Arc<sifted::SiftIndex>>,
}

fn piece_row_count(pieces: &[Piece]) -> u64 {
    pieces.iter().map(|piece| piece.rows.end - piece.rows.start).sum()
}

fn find_source_pos(births: &[(Stretch, Range<u64>)], run: RunId, row: u64) -> Option<u64> {
    let mut at = 0u64;
    for (stretch, rows) in births {
        if stretch.run == run && rows.contains(&row) {
            return Some(at + (row - rows.start));
        }
        at += rows.end - rows.start;
    }
    None
}

const WAVE_CHUNKS: usize = 16;

fn piece_chunks(pieces: &[Piece], reverse: bool) -> Vec<(Stretch, Range<u64>)> {
    let mut chunks = Vec::new();
    if reverse {
        for piece in pieces.iter().rev() {
            let mut end = piece.rows.end;
            while end > piece.rows.start {
                let start = end.saturating_sub(SCANNED).max(piece.rows.start);
                chunks.push((piece.stretch, start..end));
                end = start;
            }
        }
    } else {
        for piece in pieces {
            let mut start = piece.rows.start;
            while start < piece.rows.end {
                let end = (start + SCANNED).min(piece.rows.end);
                chunks.push((piece.stretch, start..end));
                start = end;
            }
        }
    }
    chunks
}

fn read_log_wave(
    reader: &Reader,
    line: &Line,
    generation: &Generation,
    form: &LogForm,
    hour: i32,
    chunks: &[(Stretch, Range<u64>)],
) -> Result<Vec<(RunId, LogAt)>, Refusal> {
    read_log_wave_fields(reader, line, generation, form, hour, chunks, None)
}

fn read_log_wave_fields(
    reader: &Reader,
    line: &Line,
    generation: &Generation,
    form: &LogForm,
    hour: i32,
    chunks: &[(Stretch, Range<u64>)],
    fields: Option<&[u16]>,
) -> Result<Vec<(RunId, LogAt)>, Refusal> {
    let index = TableId::Form(form.index);
    let at = at_of(reader, line, hour);
    let mut batch = reader.batch(generation);
    let mut planned = Vec::with_capacity(chunks.len());
    for (stretch, range) in chunks {
        let stretch_idx = line
            .stretches
            .iter()
            .position(|held| held == stretch)
            .ok_or_else(|| damaged(form.name, "a stretch its births name is not on the line"))?;
        let slot = match fields {
            Some(fields) => batch.line_log_fields(&at, index, stretch_idx, range.clone(), fields),
            None => batch.line_log(&at, index, stretch_idx, range.clone()),
        };
        planned.push((stretch.run, range.end - range.start, slot));
    }
    let mut answers = batch.run(None);
    let mut out = Vec::with_capacity(planned.len());
    for (run, expected, slot) in planned {
        let held = answers.take(slot)?;
        if held.rows.len() as u64 != expected {
            return Err(damaged(form.name, format!("session {} holds {} of the {} rows its births name", run.0, held.rows.len(), expected)));
        }
        out.push((run, held));
    }
    Ok(out)
}

#[expect(clippy::too_many_arguments, reason = "a numbering pass reads one line of one form at one hour, from the tally of an earlier pass, into the occurrences found")]
fn numbered(reader: &Reader, line: &Line, generation: &Generation, form: &LogForm, hour: i32, births: &[(Stretch, Range<u64>)], from: Option<&Tally>, fresh_found: bool, found: &mut [(u64, RunId, u64, Occurrence)]) -> Result<Option<Tally>, Refusal> {
    let Some(numbering) = &form.numbering else { return Ok(None) };
    let total_rows: u64 = births.iter().map(|(_, rows)| rows.end - rows.start).sum();
    let index = TableId::Form(form.index);
    let owners: HashMap<(RunId, u64), usize> = found.iter().enumerate().map(|(at, (_, run, row, _))| ((*run, *row), at)).collect();
    let mut key_cache: HashMap<Box<[u8]>, Option<Arc<str>>> = HashMap::new();

    let key_only: Option<[u16; 1]> = form.key_at.map(|k| [FIRST_CELL + k]);
    let key_slice: Option<&[u16]> = key_only.as_ref().map(|a| &a[..]);
    if !fresh_found
        && let Some((tally, added)) = from.and_then(|tally| births_extend(&tally.births, births).map(|added| (tally, added)))
    {
        let mut counts = tally.counts.clone();
        let chunks = piece_chunks(&added, false);
        for wave in chunks.chunks(WAVE_CHUNKS) {
            for (run, held) in read_log_wave_fields(reader, line, generation, form, hour, wave, key_slice)? {
                for at in 0..held.rows.len() {
                    let (row, cells) = held.row(at).ok_or_else(|| damaged(form.name, "a row with no cells"))?;
                    let number = match form.counted_as_cached(cells, numbering.by, &mut key_cache)? {
                        Some(place) => {
                            let count = counts.entry(place).or_insert(0);
                            *count = count.saturating_add(1);
                            widget_data::model::Cell::Value(Value::known(Fixed::integer(i128::from(*count))))
                        }
                        None => widget_data::model::Cell::Value(Value::NotRecorded(dataset::rows::reason(numbering.missing))),
                    };
                    if let Some(&owner) = owners.get(&(run, row.row)) {
                        *found[owner].3.cells.get_mut(numbering.at).ok_or_else(|| damaged(form.name, "an occurrence shorter than its numbered column"))? = number;
                    }
                }
            }
        }
        return Ok(Some(Tally { hour, births: births.to_vec(), counts }));
    }

    if fresh_found && let Some(tally) = from {
        let delta: Option<(i8, Vec<Piece>)> = if let Some(added) = births_extend(&tally.births, births) {
            (piece_row_count(&added) < total_rows).then_some((1, added))
        } else if let Some(dropped) = births_extend(births, &tally.births) {
            (piece_row_count(&dropped) < total_rows).then_some((-1, dropped))
        } else {
            None
        };
        if let Some((sign, diff)) = delta {
            let lo = tally.hour.min(hour);
            let hi = tally.hour.max(hour);
            let common = if sign > 0 { &tally.births } else { births };
            let key_field = form.key_at.map(|k| FIRST_CELL + k);
            let mut valid = true;
            if lo < hi
                && let Some(amended) = form.amended
            {
                let amended_table = TableId::Form(amended);
                let held_stretches: Vec<Stretch> = line
                    .stretches
                    .iter()
                    .copied()
                    .filter(|s| s.last > lo && s.first <= hi && reader.run_holds(s.run, amended_table))
                    .collect();
                if !held_stretches.is_empty() {
                    let comp_line = Line { id: line.id, stretches: Arc::from(held_stretches), joins: Arc::new([]) };
                    if reader.log_amended(&comp_line, amended_table, (lo + 1)..=hi) {
                        valid = false;
                    } else {
                        let mut batch = reader.batch(generation);
                        let slot = batch.born(&comp_line, amended_table, (lo + 1)..=hi);
                        let births_am = batch.run(None).take(slot)?;
                        if births_am.stretches.iter().any(|(_, rows)| rows.start < rows.end) {
                            valid = false;
                        }
                    }
                }
            }
            if valid
                && lo < hi
                && let Some(key_field) = key_field
            {
                match reader.log_amended_rows(line, index, (lo + 1)..=hi) {
                    Some(list) => {
                        let mut key_checks: Vec<(usize, u64)> = Vec::new();
                        for &(run, row_id, field) in &list {
                            if field != key_field {
                                continue;
                            }
                            if let Some(stretch_idx) = common
                                .iter()
                                .find(|(s, rows)| s.run == run && rows.contains(&row_id))
                                .and_then(|(s, _)| line.stretches.iter().position(|held| held == s))
                                && !key_checks.contains(&(stretch_idx, row_id))
                            {
                                key_checks.push((stretch_idx, row_id));
                            }
                        }
                        if !key_checks.is_empty() {
                            let (lo_rows, hi_rows) = {
                                let mut batch = reader.batch(generation);
                                let l_slots: Vec<_> = key_checks
                                    .iter()
                                    .map(|&(stretch_idx, row_id)| batch.line_log(&at_of(reader, line, lo), index, stretch_idx, row_id..row_id + 1))
                                    .collect();
                                let h_slots: Vec<_> = key_checks
                                    .iter()
                                    .map(|&(stretch_idx, row_id)| batch.line_log(&at_of(reader, line, hi), index, stretch_idx, row_id..row_id + 1))
                                    .collect();
                                let mut answers = batch.run(None);
                                let lo_rows: Vec<LogAt> = l_slots.into_iter().map(|slot| answers.take(slot)).collect::<Result<_, _>>()?;
                                let hi_rows: Vec<LogAt> = h_slots.into_iter().map(|slot| answers.take(slot)).collect::<Result<_, _>>()?;
                                (lo_rows, hi_rows)
                            };
                            for (l_held, h_held) in lo_rows.iter().zip(&hi_rows) {
                                let l_key = match l_held.row(0) {
                                    Some((_, cells)) => form.counted_as(cells, numbering.by)?,
                                    None => None,
                                };
                                let h_key = match h_held.row(0) {
                                    Some((_, cells)) => form.counted_as(cells, numbering.by)?,
                                    None => None,
                                };
                                if l_key != h_key {
                                    valid = false;
                                    break;
                                }
                            }
                        }
                    }
                    None => {
                        if reader.log_amended(line, index, (lo + 1)..=hi) {
                            valid = false;
                        }
                    }
                }
            }
            let mut counts = tally.counts.clone();
            let read_hour = if sign < 0 { tally.hour } else { hour };
            if valid {
                let chunks = piece_chunks(&diff, false);
                'diff: for wave in chunks.chunks(WAVE_CHUNKS) {
                    let read_chunks = read_log_wave_fields(reader, line, generation, form, read_hour, wave, key_slice)?;
                    let count_diff_chunk = |(_, held): (RunId, LogAt)| -> Result<HashMap<Arc<str>, u32, crate::chain::FastHash>, Refusal> {
                        let mut raw_counts: HashMap<&[u8], u32, crate::chain::FastHash> = HashMap::with_hasher(crate::chain::FastHash);
                        for at in 0..held.rows.len() {
                            let (_, cells) = held.row(at).ok_or_else(|| damaged(form.name, "a row with no cells"))?;
                            if let Some(raw) = form.raw_key(cells) {
                                *raw_counts.entry(raw).or_insert(0) += 1;
                            }
                        }
                        let mut local_counts: HashMap<Arc<str>, u32, crate::chain::FastHash> =
                            HashMap::with_capacity_and_hasher(raw_counts.len(), crate::chain::FastHash);
                        for (raw, n) in raw_counts {
                            if let Some(place) = form.counted_as_raw(raw, numbering.by)? {
                                let c = local_counts.entry(place).or_insert(0);
                                *c = c.saturating_add(n);
                            }
                        }
                        Ok(local_counts)
                    };
                    let counted_parts: Vec<Result<HashMap<Arc<str>, u32, crate::chain::FastHash>, Refusal>> = if read_chunks.len() > 2 {
                        reader.spread(read_chunks, count_diff_chunk)
                    } else {
                        read_chunks.into_iter().map(count_diff_chunk).collect()
                    };
                    for part in counted_parts {
                        for (place, delta) in part? {
                            if sign > 0 {
                                let count = counts.entry(place).or_insert(0);
                                *count = count.saturating_add(delta);
                            } else if let Some(count) = counts.get_mut(&place) && *count >= delta {
                                *count -= delta;
                                if *count == 0 {
                                    counts.remove(&place);
                                }
                            } else {
                                valid = false;
                                break 'diff;
                            }
                        }
                    }
                }
            }
            if valid {
                let mut assigned: Vec<(usize, widget_data::model::Cell)> = Vec::new();
                if let Some((_, first_run, first_row, _)) = found.first()
                    && let Some(first_pos) = find_source_pos(births, *first_run, *first_row)
                {
                    let suffix = pieces(births, first_pos, total_rows);
                    let mut running = counts.clone();
                    let chunks = piece_chunks(&suffix, true);
                    'suffix: for wave in chunks.chunks(WAVE_CHUNKS) {
                        for (run, held) in read_log_wave_fields(reader, line, generation, form, hour, wave, key_slice)? {
                            for at in (0..held.rows.len()).rev() {
                                let (row, cells) = held.row(at).ok_or_else(|| damaged(form.name, "a row with no cells"))?;
                                let number = match form.counted_as_cached(cells, numbering.by, &mut key_cache)? {
                                    Some(place) => {
                                        let Some(count) = running.get_mut(&place) else {
                                            valid = false;
                                            break 'suffix;
                                        };
                                        if *count == 0 {
                                            valid = false;
                                            break 'suffix;
                                        }
                                        let current = *count;
                                        *count -= 1;
                                        widget_data::model::Cell::Value(Value::known(Fixed::integer(i128::from(current))))
                                    }
                                    None => widget_data::model::Cell::Value(Value::NotRecorded(dataset::rows::reason(numbering.missing))),
                                };
                                if let Some(&owner) = owners.get(&(run, row.row)) {
                                    assigned.push((owner, number));
                                }
                            }
                        }
                    }
                }
                if valid {
                    for (owner, number) in assigned {
                        *found[owner].3.cells.get_mut(numbering.at).ok_or_else(|| damaged(form.name, "an occurrence shorter than its numbered column"))? = number;
                    }
                    return Ok(Some(Tally { hour, births: births.to_vec(), counts }));
                }
            }
        }
    }

    let mut counts: HashMap<Arc<str>, u32> = HashMap::new();
    let walked = pieces(births, 0, total_rows);
    let chunks = piece_chunks(&walked, false);
    let owner_runs: HashMap<RunId, (u64, u64), crate::chain::FastHash> = {
        let mut by_run: HashMap<RunId, (u64, u64), crate::chain::FastHash> = HashMap::with_hasher(crate::chain::FastHash);
        for &(run, row) in owners.keys() {
            by_run
                .entry(run)
                .and_modify(|(lo, hi)| {
                    if row < *lo {
                        *lo = row;
                    }
                    if row > *hi {
                        *hi = row;
                    }
                })
                .or_insert((row, row));
        }
        by_run
    };
    for wave in chunks.chunks(WAVE_CHUNKS) {
        let read_chunks = read_log_wave_fields(reader, line, generation, form, hour, wave, key_slice)?;
        type ChunkCounted = (HashMap<Arc<str>, u32, crate::chain::FastHash>, Vec<(usize, Option<(Arc<str>, u32)>)>);
        let count_chunk = |(run, held): (RunId, LogAt)| -> Result<ChunkCounted, Refusal> {
            let may_have_owner = held
                .rows
                .first()
                .zip(held.rows.last())
                .zip(owner_runs.get(&run))
                .is_some_and(|((first, last), &(lo, hi))| !(last.row < lo || first.row > hi));
            if !may_have_owner {
                let mut raw_counts: HashMap<&[u8], u32, crate::chain::FastHash> = HashMap::with_hasher(crate::chain::FastHash);
                for at in 0..held.rows.len() {
                    let (_, cells) = held.row(at).ok_or_else(|| damaged(form.name, "a row with no cells"))?;
                    if let Some(raw) = form.raw_key(cells) {
                        *raw_counts.entry(raw).or_insert(0) += 1;
                    }
                }
                let mut local_counts: HashMap<Arc<str>, u32, crate::chain::FastHash> =
                    HashMap::with_capacity_and_hasher(raw_counts.len(), crate::chain::FastHash);
                for (raw, n) in raw_counts {
                    if let Some(place) = form.counted_as_raw(raw, numbering.by)? {
                        let c = local_counts.entry(place).or_insert(0);
                        *c = c.saturating_add(n);
                    }
                }
                return Ok((local_counts, Vec::new()));
            }
            let mut local_cache: HashMap<Box<[u8]>, Option<Arc<str>>, crate::chain::FastHash> = HashMap::with_hasher(crate::chain::FastHash);
            let mut local_counts: HashMap<Arc<str>, u32, crate::chain::FastHash> = HashMap::with_hasher(crate::chain::FastHash);
            let mut local_owners: Vec<(usize, Option<(Arc<str>, u32)>)> = Vec::new();
            for at in 0..held.rows.len() {
                let (row, cells) = held.row(at).ok_or_else(|| damaged(form.name, "a row with no cells"))?;
                let counted = form.counted_as_cached(cells, numbering.by, &mut local_cache)?.map(|place| {
                    let c = local_counts.entry(Arc::clone(&place)).or_insert(0);
                    *c = c.saturating_add(1);
                    (place, *c)
                });
                if let Some(&owner) = owners.get(&(run, row.row)) {
                    local_owners.push((owner, counted));
                }
            }
            Ok((local_counts, local_owners))
        };
        let parts: Vec<Result<ChunkCounted, Refusal>> = if read_chunks.len() > 2 {
            reader.spread(read_chunks, count_chunk)
        } else {
            read_chunks.into_iter().map(count_chunk).collect()
        };
        for part in parts {
            let (local_counts, local_owners) = part?;
            for (owner, counted) in local_owners {
                let number = match counted {
                    Some((place, in_chunk)) => {
                        let prefix = counts.get(&place).copied().unwrap_or(0);
                        widget_data::model::Cell::Value(Value::known(Fixed::integer(i128::from(prefix.saturating_add(in_chunk)))))
                    }
                    None => widget_data::model::Cell::Value(Value::NotRecorded(dataset::rows::reason(numbering.missing))),
                };
                *found[owner].3.cells.get_mut(numbering.at).ok_or_else(|| damaged(form.name, "an occurrence shorter than its numbered column"))? = number;
            }
            for (place, delta) in local_counts {
                let count = counts.entry(place).or_insert(0);
                *count = count.saturating_add(delta);
            }
        }
    }
    Ok(Some(Tally { hour, births: births.to_vec(), counts }))
}

fn births_extend(prev: &[(Stretch, Range<u64>)], next: &[(Stretch, Range<u64>)]) -> Option<Vec<Piece>> {
    if next.len() < prev.len() {
        return None;
    }
    let mut pos = 0u64;
    let mut added = Vec::new();
    for (i, (ps, pr)) in prev.iter().enumerate() {
        let (ns, nr) = &next[i];
        if ns.run != ps.run || ns.first != ps.first || nr.start != pr.start || nr.end < pr.end {
            return None;
        }
        if i + 1 < prev.len() && nr.end != pr.end {
            return None;
        }
        pos += pr.end - pr.start;
        if nr.end > pr.end {
            added.push(Piece { stretch: *ns, rows: pr.end..nr.end, position: pos });
            pos += nr.end - pr.end;
        }
    }
    for (ns, nr) in &next[prev.len()..] {
        if nr.end > nr.start {
            added.push(Piece { stretch: *ns, rows: nr.clone(), position: pos });
            pos += nr.end - nr.start;
        }
    }
    Some(added)
}

pub fn page_with_cursor(reader: &Reader, line: &Line, generation: &Generation, form: &LogForm, hour: i32, ask: &Ask, prev: Option<&LogCursor>) -> Result<LogCursor, Refusal> {
    page_with_cursor_shallow(reader, line, generation, form, hour, ask, prev, true)
}

fn check_companion_amended(
    reader: &Reader,
    line: &Line,
    amended: Option<recording::FormId>,
    lo: i32,
    hi: i32,
) -> (bool, Option<(Line, TableId)>, Vec<(RunId, u64)>) {
    let Some(amended) = amended else {
        return (false, None, Vec::new());
    };
    let table = TableId::Form(amended);
    let held_stretches: Vec<Stretch> = line
        .stretches
        .iter()
        .copied()
        .filter(|s| s.last > lo && s.first <= hi && reader.run_holds(s.run, table))
        .collect();
    if held_stretches.is_empty() {
        return (false, None, Vec::new());
    }
    let comp_line = Line { id: line.id, stretches: Arc::from(held_stretches), joins: Arc::new([]) };
    match reader.log_amended_rows(&comp_line, table, (lo + 1)..=hi) {
        Some(list) => {
            let mut rows: Vec<(RunId, u64)> = list.into_iter().map(|(run, row, _)| (run, row)).collect();
            rows.sort_unstable();
            rows.dedup();
            (false, Some((comp_line, table)), rows)
        }
        None => {
            if reader.log_amended(&comp_line, table, (lo + 1)..=hi) {
                (true, None, Vec::new())
            } else {
                (false, Some((comp_line, table)), Vec::new())
            }
        }
    }
}

#[expect(clippy::too_many_arguments, reason = "incremental log paging takes the reader, line, generation, form, hour, ask, prior cursor and whether child rows are wanted")]
pub fn page_with_cursor_shallow(reader: &Reader, line: &Line, generation: &Generation, form: &LogForm, hour: i32, ask: &Ask, prev: Option<&LogCursor>, include_children: bool) -> Result<LogCursor, Refusal> {
    let include_children = include_children || form.name == native_world::threat_events::THREAT_EVENTS.name;
    if !ask.sift.is_plain() {
        return sifted_page(reader, line, generation, form, hour, ask, prev, include_children);
    }
    if let Some(prev) = prev
        && ask.offset == 0
        && prev.page.ask == *ask
        && hour < prev.hour
        && ask.limit == u32::MAX
        && ask.filter.is_none()
        && form.numbering.is_none()
        && !include_children
        && form.named.as_ref().is_none_or(|(naming, ..)| naming.hides.is_none())
    {
        let index = TableId::Form(form.index);
        let exact_amended = reader.log_amended_rows(line, index, (hour + 1)..=prev.hour);
        let (comp_unknown, comp_query, comp_rows) = check_companion_amended(reader, line, form.amended, hour, prev.hour);
        if !comp_unknown
            && let Some(ref exact_list) = exact_amended
        {
            let at = at_of(reader, line, hour);
            let first_hour = line.stretches.first().map_or(hour, |stretch| stretch.first);
            let mut batch = reader.batch(generation);
            let born_slot = batch.carried(&at, form.index);
            let standing_slot = batch.standings(line, index, first_hour..=hour);
            let amended_slot = comp_query.as_ref().map(|(comp_line, table)| batch.born(comp_line, *table, (hour + 1)..=prev.hour));
            let mut answers = batch.run(None);
            let born = answers.take(born_slot)?;
            let standings = answers.take(standing_slot)?;
            let amended_births = match amended_slot {
                Some(slot) => Some(answers.take(slot)?),
                None => None,
            };
            let births = match born.body {
                recording::Carried::Log { rows } => rows,
                recording::Carried::Table { .. } => Vec::new(),
            };
            if births_extend(&births, &prev.births).is_some() {
                let mut patch_rows: Vec<(RunId, u64)> = Vec::new();
                let mut seen_patch: std::collections::HashSet<(RunId, u64)> = std::collections::HashSet::new();
                for &(run, row_id, _) in exact_list {
                    if seen_patch.insert((run, row_id)) {
                        patch_rows.push((run, row_id));
                    }
                }
                if let Some((_, comp_table)) = comp_query.as_ref() {
                    let mut ranges_to_read: Vec<(usize, Range<u64>)> = Vec::new();
                    if let Some(ab) = &amended_births {
                        for (stretch, rows) in &ab.stretches {
                            if rows.start < rows.end
                                && let Some(s_idx) = line.stretches.iter().position(|held| held == stretch)
                            {
                                ranges_to_read.push((s_idx, rows.clone()));
                            }
                        }
                    }
                    let mut single_rows: Vec<(usize, u64)> = Vec::with_capacity(comp_rows.len());
                    for &(am_run, am_row) in &comp_rows {
                        if let Some(s_idx) = line.stretches.iter().position(|s| s.run == am_run && s.last > hour && s.first <= prev.hour) {
                            single_rows.push((s_idx, am_row));
                        }
                    }
                    single_rows.sort_unstable();
                    single_rows.dedup();
                    for (s_idx, am_row) in single_rows {
                        match ranges_to_read.last_mut() {
                            Some((last_s, last_r)) if *last_s == s_idx && last_r.end == am_row => {
                                last_r.end = am_row + 1;
                            }
                            _ => ranges_to_read.push((s_idx, am_row..am_row + 1)),
                        }
                    }
                    if !ranges_to_read.is_empty() {
                        let at_prev = at_of(reader, line, prev.hour);
                        let mut cbatch = reader.batch(generation);
                        let slots: Vec<_> = ranges_to_read
                            .iter()
                            .map(|(s_idx, range)| cbatch.line_log_fields(&at_prev, *comp_table, *s_idx, range.clone(), &[]))
                            .collect();
                        let mut canswers = cbatch.run(None);
                        for slot in slots {
                            let held = canswers.take(slot)?;
                            for row in &held.rows {
                                let origin_run = RunId((row.key >> 64) as u32);
                                let origin_row = row.key as u64;
                                if births.iter().any(|(s, r)| s.run == origin_run && r.contains(&origin_row))
                                    && seen_patch.insert((origin_run, origin_row))
                                {
                                    patch_rows.push((origin_run, origin_row));
                                }
                            }
                        }
                    }
                }
                let total: u64 = births.iter().map(|(_, rows)| rows.end.saturating_sub(rows.start)).sum();
                let gaps = dark_runs(form.name, &standings, &reader.loads(line))?;
                let bounded = !gaps.is_empty();
                let mut found = prev.found.clone();
                found.retain(|&(position, ..)| position < total);
                if !patch_rows.is_empty() && !found.is_empty() {
                    let mut to_refresh: Vec<(usize, usize, u64)> = Vec::new();
                    if patch_rows.len() > 8 {
                        let mut by_key: HashMap<(RunId, u64), usize, crate::chain::FastHash> =
                            HashMap::with_capacity_and_hasher(found.len(), crate::chain::FastHash);
                        for (pos, &(_, r, rid, _)) in found.iter().enumerate() {
                            by_key.insert((r, rid), pos);
                        }
                        for &(run, row_id) in &patch_rows {
                            if let Some(&pos) = by_key.get(&(run, row_id))
                                && let Some(stretch_idx) = births
                                    .iter()
                                    .find(|(s, rows)| s.run == run && rows.contains(&row_id))
                                    .and_then(|(s, _)| line.stretches.iter().position(|held| held == s))
                            {
                                to_refresh.push((pos, stretch_idx, row_id));
                            }
                        }
                    } else {
                        for &(run, row_id) in &patch_rows {
                            if let Some(pos) = found.iter().position(|&(_, r, rid, _)| r == run && rid == row_id)
                                && let Some(stretch_idx) = births
                                    .iter()
                                    .find(|(s, rows)| s.run == run && rows.contains(&row_id))
                                    .and_then(|(s, _)| line.stretches.iter().position(|held| held == s))
                            {
                                to_refresh.push((pos, stretch_idx, row_id));
                            }
                        }
                    }
                    if !to_refresh.is_empty() {
                        to_refresh.sort_unstable_by_key(|&(_, stretch_idx, row_id)| (stretch_idx, row_id));
                        let mut coalesced: Vec<(usize, Range<u64>, Vec<(usize, u64)>)> = Vec::new();
                        for &(pos, stretch_idx, row_id) in &to_refresh {
                            match coalesced.last_mut() {
                                Some((last_s, last_r, items)) if *last_s == stretch_idx && last_r.end == row_id => {
                                    last_r.end = row_id + 1;
                                    items.push((pos, row_id));
                                }
                                _ => coalesced.push((stretch_idx, row_id..row_id + 1, vec![(pos, row_id)])),
                            }
                        }
                        let refreshed: Vec<LogAt> = {
                            let mut rbatch = reader.batch(generation);
                            let slots: Vec<_> = coalesced
                                .iter()
                                .map(|(stretch_idx, range, _)| rbatch.line_log(&at, index, *stretch_idx, range.clone()))
                                .collect();
                            let mut ranswers = rbatch.run(None);
                            slots.into_iter().map(|slot| ranswers.take(slot)).collect::<Result<_, _>>()?
                        };
                        let raw_shard = form
                            .named
                            .as_ref()
                            .filter(|(naming, _, _)| naming.resolver.is_some_and(|r| r.pure) && naming.shallow.is_none() && naming.country.is_none())
                            .map(|(naming, _, _)| form.facts.resolved.raw_shard(naming.dataset));
                        let raw_guard = raw_shard.as_ref().map(dataset::keyed::RawShard::read);
                        let mut raw_cache = HashMap::with_hasher(crate::chain::FastHash);
                        let mut pending = Vec::new();
                        for ((_, _, items), held) in coalesced.iter().zip(&refreshed) {
                            for (local_idx, &(pos, _)) in items.iter().enumerate() {
                                let Some((row, cells)) = held.row(local_idx) else { continue };
                                let occurrence = form.occurrence_cached(row, cells, hour, false, raw_guard.as_ref(), &mut raw_cache, &mut pending)?;
                                found[pos].3 = occurrence;
                            }
                        }
                        drop(raw_guard);
                        if let Some(shard) = &raw_shard
                            && !pending.is_empty()
                        {
                            shard.insert_batch(pending);
                        }
                    }
                }
                let head = births.first().map_or(hour, |(stretch, _)| stretch.first);
                let mut shown_gaps = gaps.clone();
                shown_gaps.retain(|run| run.last >= head);
                let light = shown_gaps.last().filter(|run| run.last == hour).map(|run| run.dark.clone());
                let rows = found.iter().rev().map(|(position, _, _, occurrence)| Row { position: *position, occurrence: occurrence.clone() }).collect();
                let page = Page { hour, ask: ask.clone(), total, bounded, rows, gaps: shown_gaps, light, cost: Cost::default() };
                return Ok(LogCursor { hour, births, page, found, gaps, total, head, tally: None, feed: None, feed_high: None, sifted: None });
            }
        }
    }
    if let Some(prev) = prev
        && ask.offset == 0
        && prev.page.ask == *ask
        && hour >= prev.hour
    {
        if hour == prev.hour {
            return Ok(LogCursor {
                hour: prev.hour,
                births: prev.births.clone(),
                page: prev.page.clone(),
                found: prev.found.clone(),
                gaps: prev.gaps.clone(),
                total: prev.total,
                head: prev.head,
                tally: prev.tally.clone(),
                feed: None,
                feed_high: None,
                sifted: None,
            });
        }
        let index = TableId::Form(form.index);
        let children_table = TableId::Form(form.children);
        if ask.limit < u32::MAX && hour - prev.hour > 1000 && form.numbering.is_none() {
            return page_fresh(reader, line, generation, form, hour, ask, include_children, prev.tally.as_ref());
        }
        let exact_amended = reader.log_amended_rows(line, index, (prev.hour + 1)..=hour);
        let mut patch_rows: Vec<(RunId, u64)> = Vec::new();
        let idx_am = match exact_amended {
            Some(ref list) if list.is_empty() => false,
            Some(ref list) => {
                let key_field = form.key_at.map(|k| FIRST_CELL + k);
                let tracks_key = form.numbering.is_some() || form.named.as_ref().is_some_and(|(naming, ..)| naming.hides.is_some());
                let mut semantic_changed: Vec<(RunId, u64, bool, bool)> = Vec::new();
                let mut seen_patch: std::collections::HashSet<(RunId, u64)> = std::collections::HashSet::with_capacity(list.len());
                for &(run, row, field) in list {
                    if seen_patch.insert((run, row)) {
                        patch_rows.push((run, row));
                    }
                    let check_filter = ask.filter.is_some() && field == INDEX;
                    let check_key = tracks_key && Some(field) == key_field;
                    if check_filter || check_key {
                        if let Some(entry) = semantic_changed.iter_mut().find(|e| e.0 == run && e.1 == row) {
                            entry.2 |= check_filter;
                            entry.3 |= check_key;
                        } else {
                            semantic_changed.push((run, row, check_filter, check_key));
                        }
                    }
                }
                if semantic_changed.is_empty() {
                    false
                } else {
                    let mut checks: Vec<(usize, u64, bool, bool)> = Vec::new();
                    for &(run, row_id, check_filter, check_key) in &semantic_changed {
                        if let Some(stretch_idx) = prev
                            .births
                            .iter()
                            .find(|(s, rows)| s.run == run && rows.contains(&row_id))
                            .and_then(|(s, _)| line.stretches.iter().position(|held| held == s))
                        {
                            checks.push((stretch_idx, row_id, check_filter, check_key));
                        }
                    }
                    if checks.is_empty() {
                        false
                    } else {
                        let (prev_rows, now_rows) = {
                            let mut batch = reader.batch(generation);
                            let p_slots: Vec<_> = checks
                                .iter()
                                .map(|&(stretch_idx, row_id, _, _)| batch.line_log(&at_of(reader, line, prev.hour), index, stretch_idx, row_id..row_id + 1))
                                .collect();
                            let n_slots: Vec<_> = checks
                                .iter()
                                .map(|&(stretch_idx, row_id, _, _)| batch.line_log(&at_of(reader, line, hour), index, stretch_idx, row_id..row_id + 1))
                                .collect();
                            let mut answers = batch.run(None);
                            let prev_rows: Vec<LogAt> = p_slots.into_iter().map(|slot| answers.take(slot)).collect::<Result<_, _>>()?;
                            let now_rows: Vec<LogAt> = n_slots.into_iter().map(|slot| answers.take(slot)).collect::<Result<_, _>>()?;
                            (prev_rows, now_rows)
                        };
                        let mut changed = false;
                        for ((&(_, _, check_filter, check_key), p_held), n_held) in checks.iter().zip(&prev_rows).zip(&now_rows) {
                            let p_cells = p_held.row(0).map(|(_, cells)| cells);
                            let n_cells = n_held.row(0).map(|(_, cells)| cells);
                            if check_filter
                                && let Some(filter) = &ask.filter
                            {
                                let p_match = match p_cells {
                                    Some(cells) => {
                                        let idx = index_of(cells.get(usize::from(INDEX)).and_then(bytes).ok_or_else(|| damaged(form.name, "an occurrence with no index"))?).map_err(|why| damaged(form.name, format!("{why:?}")))?;
                                        filter.matches_pairs(&idx)
                                    }
                                    None => false,
                                };
                                let n_match = match n_cells {
                                    Some(cells) => {
                                        let idx = index_of(cells.get(usize::from(INDEX)).and_then(bytes).ok_or_else(|| damaged(form.name, "an occurrence with no index"))?).map_err(|why| damaged(form.name, format!("{why:?}")))?;
                                        filter.matches_pairs(&idx)
                                    }
                                    None => false,
                                };
                                if p_match != n_match {
                                    changed = true;
                                    break;
                                }
                            }
                            if check_key {
                                if let Some(numbering) = &form.numbering {
                                    let p_key = match p_cells {
                                        Some(cells) => form.counted_as(cells, numbering.by)?,
                                        None => None,
                                    };
                                    let n_key = match n_cells {
                                        Some(cells) => form.counted_as(cells, numbering.by)?,
                                        None => None,
                                    };
                                    if p_key != n_key {
                                        changed = true;
                                        break;
                                    }
                                }
                                let p_hidden = match p_cells {
                                    Some(cells) => form.hidden(cells)?,
                                    None => false,
                                };
                                let n_hidden = match n_cells {
                                    Some(cells) => form.hidden(cells)?,
                                    None => false,
                                };
                                if p_hidden != n_hidden {
                                    changed = true;
                                    break;
                                }
                            }
                        }
                        changed
                    }
                }
            }
            None => reader.log_amended(line, index, (prev.hour + 1)..=hour),
        };
        let (comp_unknown, comp_query, comp_amended_rows) = check_companion_amended(reader, line, form.amended, prev.hour, hour);
        let can_patch_companion = ask.filter.is_none()
            && ask.sift.is_plain()
            && form.numbering.is_none()
            && form.named.as_ref().is_none_or(|(naming, ..)| naming.hides.is_none());
        let comp_am = comp_unknown || (!comp_amended_rows.is_empty() && !can_patch_companion);
        let amended_in_range = idx_am || comp_am;
        if !amended_in_range {
            let (births_carried, delta_standings, child_births, amended_births) = {
                let mut batch = reader.batch(generation);
                batch.follow(recording::Follow::Own);
                let s_births = batch.carried(&at_of(reader, line, hour), form.index);
                let s_stand = batch.standings(line, index, (prev.hour + 1)..=hour);
                let s_child = include_children.then(|| batch.born(line, children_table, (prev.hour + 1)..=hour));
                let s_amended = comp_query.as_ref().map(|(comp_line, table)| batch.born(comp_line, *table, (prev.hour + 1)..=hour));
                let mut answers = batch.run(None);
                let child_births = match s_child {
                    Some(slot) => Some(answers.take(slot)?),
                    None => None,
                };
                let amended_births = match s_amended {
                    Some(slot) => Some(answers.take(slot)?),
                    None => None,
                };
                (answers.take(s_births)?, answers.take(s_stand)?, child_births, amended_births)
            };
            let born_am_count: u64 = amended_births
                .as_ref()
                .map_or(0, |b| b.stretches.iter().map(|(_, rows)| rows.end.saturating_sub(rows.start)).sum());
            let mut inherited_amended = false;
            if born_am_count > 0 || !comp_amended_rows.is_empty() {
                if can_patch_companion
                    && let Some((_, comp_table)) = comp_query.as_ref()
                {
                    let mut ranges_to_read: Vec<(usize, Range<u64>)> = Vec::new();
                    if let Some(births) = &amended_births {
                        for (stretch, rows) in &births.stretches {
                            if rows.start < rows.end
                                && let Some(s_idx) = line.stretches.iter().position(|held| held == stretch)
                            {
                                ranges_to_read.push((s_idx, rows.clone()));
                            }
                        }
                    }
                    let mut single_rows: Vec<(usize, u64)> = Vec::with_capacity(comp_amended_rows.len());
                    for &(am_run, am_row) in &comp_amended_rows {
                        if let Some(s_idx) = line.stretches.iter().position(|s| s.run == am_run && s.last > prev.hour && s.first <= hour) {
                            single_rows.push((s_idx, am_row));
                        }
                    }
                    single_rows.sort_unstable();
                    single_rows.dedup();
                    for (s_idx, am_row) in single_rows {
                        match ranges_to_read.last_mut() {
                            Some((last_s, last_r)) if *last_s == s_idx && last_r.end == am_row => {
                                last_r.end = am_row + 1;
                            }
                            _ => ranges_to_read.push((s_idx, am_row..am_row + 1)),
                        }
                    }
                    if !ranges_to_read.is_empty() {
                        let at = at_of(reader, line, hour);
                        let mut batch = reader.batch(generation);
                        let slots: Vec<_> = ranges_to_read
                            .iter()
                            .map(|(s_idx, range)| batch.line_log_fields(&at, *comp_table, *s_idx, range.clone(), &[]))
                            .collect();
                        let mut answers = batch.run(None);
                        let mut seen_patch: std::collections::HashSet<(RunId, u64)> = patch_rows.iter().copied().collect();
                        for slot in slots {
                            let held = answers.take(slot)?;
                            for row in &held.rows {
                                let origin_run = RunId((row.key >> 64) as u32);
                                let origin_row = row.key as u64;
                                if prev.births.iter().any(|(s, r)| s.run == origin_run && r.contains(&origin_row))
                                    && seen_patch.insert((origin_run, origin_row))
                                {
                                    patch_rows.push((origin_run, origin_row));
                                }
                            }
                        }
                    }
                } else {
                    inherited_amended = true;
                }
            }
            if !inherited_amended {
                let recording::Carried::Log { rows: births } = births_carried.body else { return Err(damaged(form.name, "a log form read back as a table")) };
                let new_gaps = dark_runs(form.name, &delta_standings, &reader.loads(line))?;
                let new_child_stretches: Vec<(Stretch, Range<u64>)> = child_births.map_or_else(Vec::new, |births| births.stretches.into_iter().filter(|(_, rows)| rows.start < rows.end).collect());
                if let Some(added) = births_extend(&prev.births, &births)
                    && (piece_row_count(&added) <= 512 || ask.limit == u32::MAX || form.numbering.is_some())
                {
                    let mut gaps = prev.gaps.clone();
                    for run in new_gaps {
                        match gaps.last_mut() {
                            Some(held) if held.last + 1 == run.first && held.dark == run.dark => held.last = run.last,
                            _ => gaps.push(run),
                        }
                    }
                    let bounded = !gaps.is_empty();
                    let mut found = prev.found.clone();
                    let mut total = prev.total;
                    if !added.is_empty() {
                        let read: Vec<LogAt> = {
                            let mut batch = reader.batch(generation);
                            let slots: Vec<_> = added
                                .iter()
                                .map(|piece| {
                                    let stretch = line.stretches.iter().position(|held| *held == piece.stretch).ok_or_else(|| damaged(form.name, "a stretch its births name is not on the line"))?;
                                    Ok(batch.line_log(&at_of(reader, line, hour), index, stretch, piece.rows.clone()))
                                })
                                .collect::<Result<_, Refusal>>()?;
                            let mut answers = batch.run(None);
                            slots.into_iter().map(|slot| answers.take(slot)).collect::<Result<_, _>>()?
                        };
                        let added_rows: usize = read.iter().map(|h| h.rows.len()).sum();
                        if ask.filter.is_none() && added_rows > 128 {
                            for (piece, held) in added.iter().zip(&read) {
                                if held.rows.len() as u64 != piece.rows.end - piece.rows.start {
                                    return Err(damaged(form.name, format!("session {} holds {} of the {} rows its births name", piece.stretch.run.0, held.rows.len(), piece.rows.end - piece.rows.start)));
                                }
                            }
                            let slice_len = added_rows.div_ceil(12).max(128);
                            let mut slices: Vec<(u64, RunId, usize, usize, usize)> = Vec::new();
                            let mut pos = total;
                            for (piece_idx, (piece, held)) in added.iter().zip(&read).enumerate() {
                                let len = held.rows.len();
                                let mut start = 0;
                                while start < len {
                                    let end = (start + slice_len).min(len);
                                    slices.push((pos + start as u64, piece.stretch.run, piece_idx, start, end));
                                    start = end;
                                }
                                pos += len as u64;
                            }
                            total = pos;
                            let read_ref = &read;
                            let raw_shard = form
                                .named
                                .as_ref()
                                .filter(|(naming, _, _)| {
                                    naming.resolver.is_some_and(|r| r.pure)
                                        && (include_children || naming.shallow.is_none())
                                        && naming.country.is_none()
                                })
                                .map(|(naming, _, _)| form.facts.resolved.raw_shard(naming.dataset));
                            let shard_ref = raw_shard.as_ref();
                            let parts = reader.spread(slices, |(base_pos, run, piece_idx, start, end)| -> Result<(Vec<(u64, RunId, u64, Occurrence)>, Vec<(Box<[u8]>, Option<Arc<[widget_data::model::Cell]>>)>), Refusal> {
                                let held = &read_ref[piece_idx];
                                let raw_guard = shard_ref.map(dataset::keyed::RawShard::read);
                                let mut raw_cache = HashMap::with_hasher(crate::chain::FastHash);
                                let mut pending = Vec::new();
                                let mut local = Vec::with_capacity(end - start);
                                for at in start..end {
                                    let row = &held.rows[at];
                                    let (_, cells) = held.row(at).ok_or_else(|| damaged(form.name, "a row with no cells"))?;
                                    if !form.hidden(cells)? {
                                        local.push((base_pos + (at - start) as u64, run, row.row, form.occurrence_cached(row, cells, hour, include_children, raw_guard.as_ref(), &mut raw_cache, &mut pending)?));
                                    }
                                }
                                Ok((local, pending))
                            });
                            let mut all_pending = Vec::new();
                            for part in parts {
                                let (local, pending) = part?;
                                found.extend(local);
                                all_pending.extend(pending);
                            }
                            if let Some(shard) = &raw_shard
                                && !all_pending.is_empty()
                            {
                                shard.insert_batch(all_pending);
                            }
                        } else {
                            let raw_shard = form
                                .named
                                .as_ref()
                                .filter(|(naming, _, _)| {
                                    naming.resolver.is_some_and(|r| r.pure)
                                        && (include_children || naming.shallow.is_none())
                                        && naming.country.is_none()
                                })
                                .map(|(naming, _, _)| form.facts.resolved.raw_shard(naming.dataset));
                            let raw_guard = raw_shard.as_ref().map(dataset::keyed::RawShard::read);
                            let mut raw_cache = HashMap::with_hasher(crate::chain::FastHash);
                            let mut pending = Vec::new();
                            for (piece, held) in added.iter().zip(&read) {
                                if held.rows.len() as u64 != piece.rows.end - piece.rows.start {
                                    return Err(damaged(form.name, format!("session {} holds {} of the {} rows its births name", piece.stretch.run.0, held.rows.len(), piece.rows.end - piece.rows.start)));
                                }
                                for (at, row) in held.rows.iter().enumerate() {
                                    let (_, cells) = held.row(at).ok_or_else(|| damaged(form.name, "a row with no cells"))?;
                                    if let Some(filter) = &ask.filter {
                                        let idx = index_of(cells.get(usize::from(INDEX)).and_then(bytes).ok_or_else(|| damaged(form.name, "an occurrence with no index"))?).map_err(|why| damaged(form.name, format!("{why:?}")))?;
                                        if !filter.matches_pairs(&idx) {
                                            continue;
                                        }
                                    }
                                    if !form.hidden(cells)? {
                                        found.push((total, piece.stretch.run, row.row, form.occurrence_cached(row, cells, hour, include_children, raw_guard.as_ref(), &mut raw_cache, &mut pending)?));
                                    }
                                    total += 1;
                                }
                            }
                            drop(raw_guard);
                            if let Some(shard) = &raw_shard
                                && !pending.is_empty()
                            {
                                shard.insert_batch(pending);
                            }
                        }
                        let lo = total.saturating_sub(u64::from(ask.limit));
                        found.retain(|&(position, ..)| position >= lo);
                    }
                    if !found.is_empty() && !new_child_stretches.is_empty() {
                        apply_children(reader, line, generation, form, hour, &new_child_stretches, &mut found)?;
                    }
                    let tally = numbered(reader, line, generation, form, hour, &births, prev.tally.as_ref(), false, &mut found)?;
                    if !patch_rows.is_empty() && !found.is_empty() {
                        let mut to_refresh: Vec<(usize, usize, u64)> = Vec::new();
                        if patch_rows.len() > 8 {
                            let mut by_key: HashMap<(RunId, u64), usize, crate::chain::FastHash> =
                                HashMap::with_capacity_and_hasher(found.len(), crate::chain::FastHash);
                            for (pos, &(_, r, rid, _)) in found.iter().enumerate() {
                                by_key.insert((r, rid), pos);
                            }
                            for &(run, row_id) in &patch_rows {
                                if let Some(&pos) = by_key.get(&(run, row_id))
                                    && let Some(stretch_idx) = births
                                        .iter()
                                        .find(|(s, rows)| s.run == run && rows.contains(&row_id))
                                        .and_then(|(s, _)| line.stretches.iter().position(|held| held == s))
                                {
                                    to_refresh.push((pos, stretch_idx, row_id));
                                }
                            }
                        } else {
                            for &(run, row_id) in &patch_rows {
                                if let Some(pos) = found.iter().position(|&(_, r, rid, _)| r == run && rid == row_id)
                                    && let Some(stretch_idx) = births
                                        .iter()
                                        .find(|(s, rows)| s.run == run && rows.contains(&row_id))
                                        .and_then(|(s, _)| line.stretches.iter().position(|held| held == s))
                                {
                                    to_refresh.push((pos, stretch_idx, row_id));
                                }
                            }
                        }
                        if !to_refresh.is_empty() {
                            to_refresh.sort_unstable_by_key(|&(_, stretch_idx, row_id)| (stretch_idx, row_id));
                            let mut by_stretch: Vec<(usize, Vec<u64>, Vec<usize>)> = Vec::new();
                            for &(pos, stretch_idx, row_id) in &to_refresh {
                                match by_stretch.last_mut() {
                                    Some((last_s, ids, positions)) if *last_s == stretch_idx => {
                                        ids.push(row_id);
                                        positions.push(pos);
                                    }
                                    _ => by_stretch.push((stretch_idx, vec![row_id], vec![pos])),
                                }
                            }
                            let refreshed: Vec<LogAt> = {
                                let at = at_of(reader, line, hour);
                                let mut batch = reader.batch(generation);
                                let slots: Vec<_> = by_stretch
                                    .iter()
                                    .map(|(stretch_idx, ids, _)| batch.line_log_rows(&at, index, *stretch_idx, ids.clone()))
                                    .collect();
                                let mut answers = batch.run(None);
                                slots.into_iter().map(|slot| answers.take(slot)).collect::<Result<_, _>>()?
                            };
                            let mut refreshed_entries: Vec<(usize, (u64, RunId, u64, Occurrence))> = Vec::with_capacity(to_refresh.len());
                            let raw_shard = form
                                .named
                                .as_ref()
                                .filter(|(naming, _, _)| {
                                    naming.resolver.is_some_and(|r| r.pure)
                                        && (include_children || naming.shallow.is_none())
                                        && naming.country.is_none()
                                })
                                .map(|(naming, _, _)| form.facts.resolved.raw_shard(naming.dataset));
                            let raw_guard = raw_shard.as_ref().map(dataset::keyed::RawShard::read);
                            let mut raw_cache = HashMap::with_hasher(crate::chain::FastHash);
                            let mut pending = Vec::new();
                            for ((_, ids, positions), held) in by_stretch.iter().zip(&refreshed) {
                                let mut row_idx = 0usize;
                                for (&row_id, &pos) in ids.iter().zip(positions) {
                                    while row_idx < held.rows.len() && held.rows[row_idx].row < row_id {
                                        row_idx += 1;
                                    }
                                    let Some((row, cells)) = held.row(row_idx).filter(|(r, _)| r.row == row_id) else { continue };
                                    row_idx += 1;
                                    let mut occurrence = form.occurrence_cached(row, cells, hour, include_children, raw_guard.as_ref(), &mut raw_cache, &mut pending)?;
                                    if let Some(numbering) = &form.numbering
                                        && let Some(prev_num) = found[pos].3.cells.get(numbering.at)
                                        && let Some(slot) = occurrence.cells.get_mut(numbering.at)
                                    {
                                        *slot = prev_num.clone();
                                    }
                                    refreshed_entries.push((pos, (found[pos].0, found[pos].1, found[pos].2, occurrence)));
                                }
                            }
                            drop(raw_guard);
                            if let Some(shard) = &raw_shard
                                && !pending.is_empty()
                            {
                                shard.insert_batch(pending);
                            }
                            if include_children && !refreshed_entries.is_empty() {
                                let mut just_entries: Vec<(u64, RunId, u64, Occurrence)> = refreshed_entries.iter().map(|(_, e)| e.clone()).collect();
                                children(reader, line, generation, form, hour, &mut just_entries)?;
                                for ((pos, _), entry) in refreshed_entries.into_iter().zip(just_entries) {
                                    found[pos] = entry;
                                }
                            } else {
                                for (pos, entry) in refreshed_entries {
                                    found[pos] = entry;
                                }
                            }
                        }
                    }
                    let head = if prev.births.is_empty() { births.first().map_or(hour, |(stretch, _)| stretch.first) } else { prev.head };
                    let lo = total.saturating_sub(u64::from(ask.limit));
                    let from = if lo == 0 { head } else { found.first().map_or(hour, |(.., occurrence)| occurrence.born) };
                    let mut shown_gaps = gaps.clone();
                    shown_gaps.retain(|run| run.last >= from);
                    let light = shown_gaps.last().filter(|run| run.last == hour).map(|run| run.dark.clone());
                    let rows = found.iter().rev().map(|(position, _, _, occurrence)| Row { position: *position, occurrence: occurrence.clone() }).collect();
                    let page = Page { hour, ask: ask.clone(), total, bounded, rows, gaps: shown_gaps, light, cost: Cost::default() };
                    return Ok(LogCursor { hour, births, page, found, gaps, total, head, tally, feed: None, feed_high: None, sifted: None });
                } else if std::env::var_os("BATTLEPLAN_PROFILE_LIVE").is_some() && form.name == "production.construction-log" {
                    eprintln!("[PROF log-fallthrough] births_extend=None prev={} h={}", prev.hour, hour);
                }
            } else if std::env::var_os("BATTLEPLAN_PROFILE_LIVE").is_some() && form.name == "production.construction-log" {
                eprintln!("[PROF log-fallthrough] inherited_amended=true prev={} h={}", prev.hour, hour);
            }
        } else if std::env::var_os("BATTLEPLAN_PROFILE_LIVE").is_some() && form.name == "production.construction-log" {
            eprintln!("[PROF log-fallthrough] amended_in_range=true idx_am={} comp_am={} prev={} h={}", idx_am, comp_am, prev.hour, hour);
        }
    } else if std::env::var_os("BATTLEPLAN_PROFILE_LIVE").is_some() && form.name == "production.construction-log" {
        eprintln!("[PROF log-noprev] h={} has_prev={} prev_h={:?} ask_limit={}", hour, prev.is_some(), prev.map(|p| p.hour), ask.limit);
    }
    page_fresh(reader, line, generation, form, hour, ask, include_children, prev.and_then(|p| p.tally.as_ref()))
}

pub fn page(reader: &Reader, line: &Line, generation: &Generation, form: &LogForm, hour: i32, ask: &Ask) -> Result<Page, Refusal> {
    if !ask.sift.is_plain() {
        return sifted_page(reader, line, generation, form, hour, ask, None, true).map(|cursor| cursor.page);
    }
    Ok(page_fresh(reader, line, generation, form, hour, ask, true, None)?.page)
}

pub fn scan_index_filtered(
    reader: &Reader,
    line: &Line,
    generation: &Generation,
    form: &LogForm,
    hour: i32,
    keep_col: usize,
    keep: impl Fn(&widget_data::model::Cell) -> bool,
) -> Result<Option<Vec<Occurrence>>, Refusal> {
    let index = TableId::Form(form.index);
    let head = line.stretches.first().map_or(hour, |stretch| stretch.first);
    let (births, standings) = {
        let mut batch = reader.batch(generation);
        batch.follow(recording::Follow::Own);
        let s_births = batch.carried(&at_of(reader, line, hour), form.index);
        let s_standings = batch.standings(line, index, head..=hour);
        let mut answers = batch.run(None);
        (answers.take(s_births)?, answers.take(s_standings)?)
    };
    let mut incomplete = match &births.standing {
        Standing::Complete => false,
        Standing::Withheld(why) => return Err(refused(WITHHELD, format!("{} was withheld by the recorder: {why}", form.name))),
        _ => true,
    };
    for run in &standings.runs {
        if light(form.name, &run.stood)?.is_some()
            || matches!(run.stood, Stood::Held { standing: Standing::Truncated { .. }, .. })
        {
            incomplete = true;
        }
    }
    if incomplete {
        return Ok(None);
    }
    let recording::Carried::Log { rows: births } = births.body else { return Err(damaged(form.name, "a log form read back as a table")) };
    let keep_field = form.fields.get(keep_col).copied().flatten();
    let mut out = Vec::new();
    let mut chunks = Vec::new();
    for (stretch, rows) in &births {
        let mut start = rows.start;
        while start < rows.end {
            let end = (start + SCANNED).min(rows.end);
            chunks.push((*stretch, start..end));
            start = end;
        }
    }
    for wave in chunks.chunks(WAVE_CHUNKS) {
        for (_, held) in read_log_wave(reader, line, generation, form, hour, wave)? {
            for at in 0..held.rows.len() {
                let (row, cells) = held.row(at).ok_or_else(|| damaged(form.name, "a row with no cells"))?;
                if let Some(field) = keep_field {
                    let raw = cells.get(usize::from(FIRST_CELL + field)).and_then(bytes).ok_or_else(|| damaged(form.name, "a cell with no bytes"))?;
                    let cell = cells::cell(raw).map_err(|why| damaged(form.name, format!("{why:?}")))?;
                    if !keep(&cell) {
                        continue;
                    }
                }
                if !form.hidden(cells)? {
                    out.push(form.occurrence(row, cells, hour, false)?);
                }
            }
        }
    }
    Ok(Some(out))
}

fn page_fresh(reader: &Reader, line: &Line, generation: &Generation, form: &LogForm, hour: i32, ask: &Ask, include_children: bool, prev_tally: Option<&Tally>) -> Result<LogCursor, Refusal> {
    let prof = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").is_some();
    let t0 = prof.then(std::time::Instant::now);
    let index = TableId::Form(form.index);
    let births = {
        let mut batch = reader.batch(generation);
        batch.follow(recording::Follow::Own);
        let slot = batch.carried(&at_of(reader, line, hour), form.index);
        batch.run(None).take(slot)?
    };
    let t_births = prof.then(std::time::Instant::now);
    let recording::Carried::Log { rows: births } = births.body else { return Err(damaged(form.name, "a log form read back as a table")) };
    let head = births.first().map_or(hour, |(stretch, _)| stretch.first);
    let standings = {
        let mut batch = reader.batch(generation);
        let slot = batch.standings(line, index, head..=hour);
        batch.run(None).take(slot)?
    };
    let t_stand = prof.then(std::time::Instant::now);
    let all_gaps = dark_runs(form.name, &standings, &reader.loads(line))?;
    let bounded = !all_gaps.is_empty();
    let (total, mut found) = match &ask.filter {
        Some(filter) => {
            let known = match filter.values() {
                [_] if births.iter().all(|(stretch, _)| stretch.first <= stretch.last) => Some(counted(reader, line, generation, form, &births, &standings, hour, filter)?),
                _ => None,
            };
            filtered(reader, line, generation, form, &births, hour, ask, filter, known, include_children)?
        }
        None => (births.iter().map(|(_, rows)| rows.end - rows.start).sum(), Vec::new()),
    };
    let t_filt = prof.then(std::time::Instant::now);
    let hi = total.saturating_sub(ask.offset);
    let lo = hi.saturating_sub(u64::from(ask.limit));
    let wanted = if ask.filter.is_some() { Vec::new() } else { pieces(&births, lo, hi) };
    if include_children && !found.is_empty() {
        children(reader, line, generation, form, hour, &mut found)?;
    }
    if !wanted.is_empty() {
        let mut chunks: Vec<(Stretch, Range<u64>, u64)> = Vec::new();
        for piece in &wanted {
            let mut start = piece.rows.start;
            while start < piece.rows.end {
                let end = (start + SCANNED).min(piece.rows.end);
                chunks.push((piece.stretch, start..end, piece.position + (start - piece.rows.start)));
                start = end;
            }
        }
        let total_wanted: u64 = chunks.iter().map(|(_, r, _)| r.end - r.start).sum();
        let wave_size = if ask.limit == u32::MAX { chunks.len().max(1) } else { WAVE_CHUNKS };
        let mut prof_read_ms = 0.0f64;
        let mut prof_dec_ms = 0.0f64;
        for wave in chunks.chunks(wave_size) {
            let pairs: Vec<(Stretch, Range<u64>)> = wave.iter().map(|(s, r, _)| (*s, r.clone())).collect();
            let tr = prof.then(std::time::Instant::now);
            let read = read_log_wave(reader, line, generation, form, hour, &pairs)?;
            if let Some(tr) = tr {
                prof_read_ms += tr.elapsed().as_secs_f64() * 1000.0;
            }
            let td = prof.then(std::time::Instant::now);
            let pure_naming = form
                .named
                .as_ref()
                .filter(|(naming, _, _)| {
                    naming.resolver.is_some_and(|r| r.pure)
                        && (include_children || naming.shallow.is_none())
                        && naming.country.is_none()
                })
                .map(|(naming, _, _)| *naming);
            let raw_shard = pure_naming.map(|naming| form.facts.resolved.raw_shard(naming.dataset));
            if total_wanted > 128 {
                if let (Some(naming), Some(shard)) = (pure_naming, &raw_shard) {
                    let resolver = naming.resolver.expect("pure resolver checked");
                    let mut seen: std::collections::HashSet<&[u8], crate::chain::FastHash> =
                        std::collections::HashSet::with_hasher(crate::chain::FastHash);
                    let mut missing_raw: Vec<Box<[u8]>> = Vec::new();
                    {
                        let guard = shard.read();
                        for (_, held) in &read {
                            for at in 0..held.rows.len() {
                                if let Some((_, cells)) = held.row(at)
                                    && let Some(raw) = form.raw_key(cells)
                                    && seen.insert(raw)
                                    && guard.get(raw).is_none()
                                {
                                    missing_raw.push(Box::from(raw));
                                }
                            }
                        }
                    }
                    if !missing_raw.is_empty() {
                        let warm_chunk = missing_raw.len().div_ceil(12).max(16);
                        let mut warm_chunks: Vec<Vec<Box<[u8]>>> = Vec::new();
                        let mut iter = missing_raw.into_iter();
                        loop {
                            let chunk: Vec<Box<[u8]>> = iter.by_ref().take(warm_chunk).collect();
                            if chunk.is_empty() {
                                break;
                            }
                            warm_chunks.push(chunk);
                        }
                        let warmed = reader.spread(warm_chunks, |chunk| -> Result<Vec<(Box<[u8]>, Option<Arc<[widget_data::model::Cell]>>)>, Refusal> {
                            let mut out = Vec::with_capacity(chunk.len());
                            for raw in chunk {
                                let name_key = NameKey::of(&raw).map_err(|why| damaged(form.name, format!("a name key that does not read: {why:?}")))?;
                                let resolved: Option<Arc<[widget_data::model::Cell]>> = match (resolver.resolve)(&form.facts, "", Some(&name_key), hour) {
                                    Some(Named::Cells(found)) => Some(Arc::from(found)),
                                    _ => None,
                                };
                                out.push((raw, resolved));
                            }
                            Ok(out)
                        });
                        let mut all_warmed = Vec::new();
                        for part in warmed {
                            all_warmed.extend(part?);
                        }
                        shard.insert_batch(all_warmed);
                    }
                }
                let wave_rows: usize = read.iter().map(|(_, h)| h.rows.len()).sum();
                let slice_len = wave_rows.div_ceil(12).max(128);
                let mut slices: Vec<(u64, RunId, usize, usize, usize)> = Vec::new();
                for (item_idx, (&(_, _, base_pos), (run, held))) in wave.iter().zip(&read).enumerate() {
                    let len = held.rows.len();
                    let mut start = 0;
                    while start < len {
                        let end = (start + slice_len).min(len);
                        slices.push((base_pos + start as u64, *run, item_idx, start, end));
                        start = end;
                    }
                }
                let read_ref = &read;
                let shard_ref = raw_shard.as_ref();
                let parts = reader.spread(slices, |(base_pos, run, item_idx, start, end)| -> Result<(Vec<(u64, RunId, u64, Occurrence)>, Vec<(Box<[u8]>, Option<Arc<[widget_data::model::Cell]>>)>), Refusal> {
                    let held = &read_ref[item_idx].1;
                    let raw_guard = shard_ref.map(dataset::keyed::RawShard::read);
                    let mut raw_cache = HashMap::with_hasher(crate::chain::FastHash);
                    let mut pending = Vec::new();
                    let mut local = Vec::with_capacity(end - start);
                    for at in start..end {
                        let row = &held.rows[at];
                        let (_, cells) = held.row(at).ok_or_else(|| damaged(form.name, "a row with no cells"))?;
                        if !form.hidden(cells)? {
                            local.push((base_pos + (at - start) as u64, run, row.row, form.occurrence_cached(row, cells, hour, include_children, raw_guard.as_ref(), &mut raw_cache, &mut pending)?));
                        }
                    }
                    Ok((local, pending))
                });
                let mut all_pending = Vec::new();
                for part in parts {
                    let (local, pending) = part?;
                    found.extend(local);
                    all_pending.extend(pending);
                }
                if let Some(shard) = &raw_shard
                    && !all_pending.is_empty()
                {
                    shard.insert_batch(all_pending);
                }
            } else {
                let raw_guard = raw_shard.as_ref().map(dataset::keyed::RawShard::read);
                let mut raw_cache = HashMap::with_hasher(crate::chain::FastHash);
                let mut pending = Vec::new();
                for (&(_, _, base_pos), (run, held)) in wave.iter().zip(read) {
                    for (at, row) in held.rows.iter().enumerate() {
                        let (_, cells) = held.row(at).ok_or_else(|| damaged(form.name, "a row with no cells"))?;
                        if !form.hidden(cells)? {
                            found.push((base_pos + at as u64, run, row.row, form.occurrence_cached(row, cells, hour, include_children, raw_guard.as_ref(), &mut raw_cache, &mut pending)?));
                        }
                    }
                }
                drop(raw_guard);
                if let Some(shard) = &raw_shard
                    && !pending.is_empty()
                {
                    shard.insert_batch(pending);
                }
            }
            if let Some(td) = td {
                prof_dec_ms += td.elapsed().as_secs_f64() * 1000.0;
            }
        }
        if prof && (prof_read_ms + prof_dec_ms) >= 10.0 {
            eprintln!("[PROF log-want] read={:.1}ms dec={:.1}ms form={} h={} rows={}", prof_read_ms, prof_dec_ms, form.name, hour, total_wanted);
        }
        if include_children {
            children(reader, line, generation, form, hour, &mut found)?;
        }
    }
    let t_want = prof.then(std::time::Instant::now);
    let tally = numbered(reader, line, generation, form, hour, &births, prev_tally, true, &mut found)?;
    if let (Some(t0), Some(tb), Some(ts), Some(tf), Some(tw)) = (t0, t_births, t_stand, t_filt, t_want) {
        let tot = t0.elapsed().as_secs_f64() * 1000.0;
        if tot >= 10.0 {
            eprintln!(
                "[PROF log-fresh] {:.1}ms (births={:.1} stand={:.1} filt={:.1} want={:.1} num={:.1}) form={} h={} total={} found={} prev_tally={}",
                tot,
                tb.duration_since(t0).as_secs_f64() * 1000.0,
                ts.duration_since(tb).as_secs_f64() * 1000.0,
                tf.duration_since(ts).as_secs_f64() * 1000.0,
                tw.duration_since(tf).as_secs_f64() * 1000.0,
                tw.elapsed().as_secs_f64() * 1000.0,
                form.name,
                hour,
                total,
                found.len(),
                prev_tally.is_some(),
            );
        }
    }
    let from = if lo == 0 { head } else { found.first().map_or(hour, |(.., occurrence)| occurrence.born) };
    let mut gaps = all_gaps.clone();
    gaps.retain(|run| run.last >= from);
    let light = gaps.last().filter(|run| run.last == hour).map(|run| run.dark.clone());
    let rows = found.iter().rev().map(|(position, _, _, occurrence)| Row { position: *position, occurrence: occurrence.clone() }).collect();
    let page = Page { hour, ask: ask.clone(), total, bounded, rows, gaps, light, cost: Cost::default() };
    Ok(LogCursor { hour, births, page, found, gaps: all_gaps, total, head, tally, feed: None, feed_high: None, sifted: None })
}

fn children(reader: &Reader, line: &Line, generation: &Generation, form: &LogForm, hour: i32, found: &mut [(u64, RunId, u64, Occurrence)]) -> Result<(), Refusal> {
    if found.is_empty() {
        return Ok(());
    }
    let mut intervals: Vec<(i32, i32)> = found
        .iter()
        .map(|(.., occurrence)| {
            let lo = occurrence.born.min(hour);
            let hi = occurrence.born.max(occurrence.amended.unwrap_or(occurrence.born)).min(hour);
            (lo, hi.max(lo))
        })
        .collect();
    intervals.sort_unstable();
    let mut merged: Vec<(i32, i32)> = Vec::with_capacity(intervals.len());
    for (lo, hi) in intervals {
        if let Some(last) = merged.last_mut()
            && lo <= last.1.saturating_add(24)
        {
            last.1 = last.1.max(hi);
        } else {
            merged.push((lo, hi));
        }
    }
    if merged.len() > 16 {
        let span = merged.last().unwrap().1.saturating_sub(merged[0].0);
        let mut gap = (span / 16).max(24);
        while merged.len() > 16 {
            let mut next: Vec<(i32, i32)> = Vec::with_capacity(merged.len());
            for (lo, hi) in merged {
                if let Some(last) = next.last_mut()
                    && lo <= last.1.saturating_add(gap)
                {
                    last.1 = last.1.max(hi);
                } else {
                    next.push((lo, hi));
                }
            }
            merged = next;
            gap = gap.saturating_mul(2).max(48);
        }
    }
    let table = TableId::Form(form.children);
    let wanted: Vec<(Stretch, Range<u64>)> = {
        let mut batch = reader.batch(generation);
        let slots: Vec<_> = merged.iter().map(|&(lo, hi)| batch.born(line, table, lo..=hi)).collect();
        let mut answers = batch.run(None);
        let mut out: Vec<(Stretch, Range<u64>)> = Vec::new();
        for slot in slots {
            for (stretch, rows) in answers.take(slot)?.stretches {
                if rows.start >= rows.end {
                    continue;
                }
                if let Some((last_stretch, last_rows)) = out.last_mut()
                    && *last_stretch == stretch
                    && rows.start <= last_rows.end
                {
                    last_rows.end = last_rows.end.max(rows.end);
                } else {
                    out.push((stretch, rows));
                }
            }
        }
        out
    };
    if wanted.is_empty() {
        return Ok(());
    }
    apply_children(reader, line, generation, form, hour, &wanted, found)
}

fn apply_children(reader: &Reader, line: &Line, generation: &Generation, form: &LogForm, hour: i32, wanted: &[(Stretch, Range<u64>)], found: &mut [(u64, RunId, u64, Occurrence)]) -> Result<(), Refusal> {
    let table = TableId::Form(form.children);
    let at: HashMap<(RunId, u64), usize> = found.iter().enumerate().map(|(at, (_, run, row, _))| ((*run, *row), at)).collect();
    let mut chunks: Vec<(Stretch, Range<u64>)> = Vec::new();
    for (stretch, rows) in wanted {
        let mut start = rows.start;
        while start < rows.end {
            let end = (start + SCANNED).min(rows.end);
            chunks.push((*stretch, start..end));
            start = end;
        }
    }
    let mut matched: Vec<(usize, i32, Vec<Cell<'static>>)> = Vec::new();
    for wave in chunks.chunks(WAVE_CHUNKS) {
        let mut batch = reader.batch(generation);
        let slots: Vec<_> = wave
            .iter()
            .map(|(stretch, range)| {
                match line.stretches.iter().position(|held| held == stretch).filter(|_| stretch.first > stretch.last) {
                    Some(index) => batch.line_log(&at_of(reader, line, hour), table, index, range.clone()),
                    None => {
                        let at_hour = at_of(reader, line, seen_through(line, stretch.run, hour));
                        batch.log(&at_hour, table, range.clone())
                    }
                }
            })
            .collect();
        let mut answers = batch.run(None);
        for slot in slots {
            let held: LogAt = answers.take(slot)?;
            for index in 0..held.rows.len() {
                let (row, cells) = held.row(index).ok_or_else(|| damaged(form.name, "a child row with no cells"))?;
                let parent = cells.get(usize::from(CHILD_PARENT)).and_then(number).ok_or_else(|| damaged(form.name, "a child row with no parent"))?;
                let origin = match (row.key >> 64) as u64 {
                    0 => held.run,
                    inherited => RunId(u32::try_from(inherited - 1).map_err(|_| damaged(form.name, "a child row naming no session"))?),
                };
                let Some(&owner) = at.get(&(origin, parent as u64)) else { continue };
                let child_hour = cells.get(usize::from(CHILD_HOUR)).and_then(number).and_then(|hour| i32::try_from(hour).ok()).ok_or_else(|| damaged(form.name, "a child row with no hour"))?;
                matched.push((owner, child_hour, cells.to_vec()));
            }
        }
    }
    let build = |(owner, child_hour, cells): (usize, i32, Vec<Cell<'static>>)| -> Result<(usize, Child), Refusal> {
        let mut child_cells = if form.key_at.is_some() {
            form.whole_cells(&cells, CHILD_FIRST_CELL)?
        } else {
            let key = found[owner].3.id.to_string();
            form.cells(&cells, CHILD_FIRST_CELL, &key, hour, None, true)?
        };
        let named = form.name_child(&mut child_cells, &cells)?;
        Ok((owner, Child { hour: child_hour, cells: child_cells, named }))
    };
    let built: Vec<(usize, Child)> = if matched.len() > 4 && form.key_at.is_some() {
        reader
            .spread(matched, |(owner, child_hour, cells)| -> Result<(usize, Child), Refusal> {
                let mut child_cells = form.whole_cells(&cells, CHILD_FIRST_CELL)?;
                let named = form.name_child(&mut child_cells, &cells)?;
                Ok((owner, Child { hour: child_hour, cells: child_cells, named }))
            })
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?
    } else {
        matched.into_iter().map(build).collect::<Result<Vec<_>, _>>()?
    };
    for (owner, child) in built {
        found[owner].3.children.push(child);
    }
    Ok(())
}

pub fn span_form(reader: &Reader, registration: Registration, instance: &Instance) -> Result<FormId, Refusal> {
    form_of(reader, registration, &form_name(instance))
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

fn emit_declared(before: &mut Option<Declared>, out: &mut Vec<(i32, Vec<Record>)>, hour: i32, now: Declared) {
    let records = match before.as_ref() {
        None => seed(&now),
        Some(held) => delta(held, &now),
    };
    if !records.is_empty() {
        out.push((hour, records));
    }
    *before = Some(now);
}

pub struct HistoryCursor {
    pub first: i32,
    pub hour: i32,
    run: Option<(RunId, Standing)>,
    open: BTreeMap<u64, Open>,
    future_from: BTreeMap<i32, Vec<u64>>,
    before: Option<Declared>,
}

pub fn history(reader: &Reader, line: &Line, generation: &Generation, name: &str, form: FormId, first: i32, through: i32) -> Result<Vec<(i32, Vec<Record>)>, Refusal> {
    Ok(history_from(reader, line, generation, name, form, first, through, None)?.1)
}

pub fn history_from(reader: &Reader, line: &Line, generation: &Generation, name: &str, form: FormId, first: i32, through: i32, prev: Option<HistoryCursor>) -> Result<(HistoryCursor, Vec<(i32, Vec<Record>)>), Refusal> {
    let table = TableId::Form(form);
    let (mut cur, read_from) = match prev {
        Some(prev) if prev.first == first && through >= prev.hour => {
            if through == prev.hour {
                return Ok((prev, Vec::new()));
            }
            let next_from = prev.hour + 1;
            (prev, next_from)
        }
        _ => (
            HistoryCursor {
                first,
                hour: first,
                run: None,
                open: BTreeMap::new(),
                future_from: BTreeMap::new(),
                before: None,
            },
            first,
        ),
    };
    let mut delta_gains: Vec<(i32, Vec<Record>)> = Vec::new();
    let standings: Standings = {
        let mut batch = reader.batch(generation);
        let slot = batch.standings(line, table, read_from..=through);
        batch.run(None).take(slot)?
    };
    let lights: Vec<Option<Dark>> = standings.runs.iter().map(|run| light(name, &run.stood)).collect::<Result<_, _>>()?;
    let column = |field: Field| ColumnId { table, field };
    let mut batch = reader.batch(generation);
    let mut planned = Vec::with_capacity(standings.runs.len());
    let mut carried_run = cur.run.clone();
    let mut carried_hour = cur.hour;
    for (run, dark) in standings.runs.iter().zip(&lights) {
        if dark.is_some() {
            carried_run = None;
            planned.push(None);
            continue;
        }
        let held_by = match &run.stood {
            Stood::Held { run: held_by, standing } => Some((*held_by, standing.clone())),
            _ => None,
        };
        let continuing = held_by.is_some() && held_by == carried_run && run.first == carried_hour + 1;
        if continuing {
            let (from, to) = (at_of(reader, line, carried_hour), at_of(reader, line, run.last));
            let moves: Vec<_> = std::iter::once(Field::Alive).chain(SPAN_COLUMNS).map(|field| batch.moves(&from, &to, column(field))).collect();
            planned.push(Some((held_by.clone(), None, moves)));
        } else {
            let (from, to) = (at_of(reader, line, run.first), at_of(reader, line, run.last));
            let alive = batch.alive(&from, table, Keys::All);
            let values: Vec<_> = SPAN_COLUMNS.iter().map(|&field| batch.column(&from, column(field), Keys::All)).collect();
            let moves: Vec<_> = (run.last > run.first).then(|| std::iter::once(Field::Alive).chain(SPAN_COLUMNS).map(|field| batch.moves(&from, &to, column(field))).collect()).unwrap_or_default();
            planned.push(Some((held_by.clone(), Some((alive, values)), moves)));
        }
        carried_run = held_by;
        carried_hour = run.last;
    }
    let mut answers = batch.run(None);
    for ((run, dark), asked) in standings.runs.iter().zip(&lights).zip(planned) {
        let Some((held_by, seeded, moves)) = asked else {
            cur.run = None;
            cur.open.clear();
            cur.future_from.clear();
            emit_declared(&mut cur.before, &mut delta_gains, run.first, declared(dark.as_ref(), &BTreeMap::new(), run.first));
            continue;
        };
        if let Some((alive, values)) = seeded {
            let alive = answers.take(alive)?;
            let values = values.into_iter().map(|slot| answers.take(slot)).collect::<Result<Vec<_>, _>>()?;
            cur.open.clear();
            cur.future_from.clear();
            for (key, _) in alive.keys.iter() {
                let mut held = Open::default();
                for (at, column) in values.iter().enumerate() {
                    set(&mut held, at, number(&column.values.get(key)).ok_or_else(|| damaged(name, format!("an open span with no value in column {at}")))?);
                }
                cur.open.insert(key as u64, held);
            }
            emit_declared(&mut cur.before, &mut delta_gains, run.first, declared(None, &cur.open, run.first));
            for (&key, held) in &cur.open {
                if held.began && held.from > i64::from(run.first)
                    && let Ok(h) = i32::try_from(held.from)
                {
                    cur.future_from.entry(h).or_default().push(key);
                }
            }
        }
        let mut changes: Vec<(i32, usize, u64, Cell<'static>)> = Vec::new();
        for (at, slot) in moves.into_iter().enumerate() {
            match answers.take(slot)? {
                Moves::Set(set) => changes.extend(set.into_iter().map(|(hour, key, cell)| (hour, at, key as u64, cell))),
                Moves::Whole(why) => return Err(damaged(name, format!("its spans moved as a whole ({why:?}) inside hours of one standing"))),
            }
        }
        changes.sort_by_key(|&(hour, ..)| hour);
        let mut touched: Vec<u64> = Vec::new();
        let mut next = 0;
        while next < changes.len() {
            let hour = changes[next].0;
            touched.clear();
            while next < changes.len() && changes[next].0 == hour {
                let (_, at, key, cell) = &changes[next];
                touched.push(*key);
                match (*at, number(cell)) {
                    (0, None) if matches!(cell, Cell::Absent) => {
                        cur.open.remove(key);
                    }
                    (0, _) => {
                        cur.open.entry(*key).or_default();
                    }
                    (at, Some(value)) => {
                        if let Some(held) = cur.open.get_mut(key) {
                            set(held, at - 1, value);
                            if held.began && held.from > i64::from(hour)
                                && let Ok(h) = i32::try_from(held.from)
                            {
                                cur.future_from.entry(h).or_default().push(*key);
                            }
                        }
                    }
                    (_, None) => {}
                }
                next += 1;
            }
            if let Some(extra) = cur.future_from.remove(&hour) {
                touched.extend(extra);
            }
            touched.sort_unstable();
            touched.dedup();
            let Some(prev_dec) = cur.before.as_mut() else {
                emit_declared(&mut cur.before, &mut delta_gains, hour, declared(None, &cur.open, hour));
                continue;
            };
            let mut closes = Vec::new();
            let mut opens = Vec::new();
            for &key in &touched {
                let now_p = cur.open.get(&key).map(|held| presence(held, hour));
                let was_p = prev_dec.open.get(&key).copied();
                let continues = matches!((now_p, was_p), (Some(p), Some(carried)) if !p.began && p.lane == carried.lane && p.id == carried.id);
                if !continues {
                    if was_p.is_some() {
                        closes.push(Record::Close { key });
                    }
                    if let Some(p) = now_p {
                        opens.push(Record::Open { key, lane: p.lane, id: p.id, known: p.began });
                    }
                }
                match now_p {
                    Some(p) => {
                        prev_dec.open.insert(key, p);
                    }
                    None => {
                        prev_dec.open.remove(&key);
                    }
                }
            }
            if !closes.is_empty() || !opens.is_empty() {
                closes.extend(opens);
                delta_gains.push((hour, closes));
            }
        }
        cur.run = held_by;
    }
    cur.hour = through;
    Ok((cur, delta_gains))
}

pub fn series_form(reader: &Reader, registration: Registration, instance: &Instance) -> Result<(FormId, String), Refusal> {
    let name = match registration.chain() {
        true => format!("{}{}", form_name(instance), crate::SERIES),
        false => form_name(instance),
    };
    let form = form_of(reader, registration, &name)?;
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
    shown: HashMap<u64, Held>,
    out: Vec<(i32, Vec<(u64, Held)>)>,
}

impl Timeline {
    pub fn finish(self) -> Vec<(i32, Vec<(u64, Held)>)> {
        self.out
    }

    pub fn into_parts(self) -> (Vec<(i32, Vec<(u64, Held)>)>, BTreeMap<u64, Held>) {
        (self.out, self.shown.into_iter().collect())
    }

    pub fn put(&mut self, hour: i32, mut changes: Vec<(u64, Held)>) {
        if changes.is_empty() {
            return;
        }
        // Preserve last entry per duplicate key (matching BTreeMap::from_iter) in sorted key order.
        if changes.len() > 1 {
            let mut indexed: Vec<(u64, usize, Held)> = changes
                .into_iter()
                .enumerate()
                .map(|(i, (k, v))| (k, i, v))
                .collect();
            indexed.sort_unstable_by_key(|&(k, i, _)| (k, i));
            changes = Vec::with_capacity(indexed.len());
            for (k, _, v) in indexed {
                if let Some(last) = changes.last_mut()
                    && last.0 == k
                {
                    last.1 = v;
                } else {
                    changes.push((k, v));
                }
            }
        }
        let mut moved = Vec::new();
        for (key, held) in changes {
            if self.shown.get(&key).unwrap_or(&Held::Absent) == &held {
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

    pub fn put_unique(&mut self, hour: i32, changes: &mut Vec<(u64, Held)>) {
        if changes.is_empty() {
            return;
        }
        if changes.len() > 1 && !changes.is_sorted_by_key(|&(k, _)| k) {
            changes.sort_unstable_by_key(|&(k, _)| k);
        }
        let mut moved = Vec::new();
        for (key, held) in changes.drain(..) {
            if self.shown.get(&key).unwrap_or(&Held::Absent) == &held {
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

    fn snapshot(&self) -> Vec<(u64, Held)> {
        let mut out: Vec<(u64, Held)> = self.shown.iter().map(|(&k, v)| (k, v.clone())).collect();
        out.sort_unstable_by_key(|&(k, _)| k);
        out
    }
}

pub struct SeriesCursor {
    hour: i32,
    lines: Lines,
    shown: HashMap<u64, Held>,
    gone: Option<TableId>,
    seeded: bool,
}

impl SeriesCursor {
    pub fn bytes(&self) -> usize {
        let cells = self.lines.cells.len() * (std::mem::size_of::<(u64, [Cell<'static>; 2])>() + 16);
        let inherited = self.lines.inherited.as_ref().map_or(0, |inh| {
            inh.lines.len() * (std::mem::size_of::<(u64, [Cell<'static>; 2])>() + 16)
                + inh.gone.len() * (std::mem::size_of::<u64>() + 8)
        });
        let shown = self.shown.len() * (std::mem::size_of::<(u64, Held)>() + 16);
        cells + inherited + shown
    }
}

pub fn series_timeline(reader: &Reader, line: &Line, generation: &Generation, name: &str, form: FormId, first: i32, through: i32) -> Result<Vec<(i32, Vec<(u64, Held)>)>, Refusal> {
    series_timeline_with(reader, line, generation, name, form, first, through, None, None)
}

#[expect(clippy::too_many_arguments, reason = "series timeline takes reader context, form, span, optional cached standings and an optional cursor")]
pub fn series_timeline_with(
    reader: &Reader,
    line: &Line,
    generation: &Generation,
    name: &str,
    form: FormId,
    first: i32,
    through: i32,
    cached_standings: Option<&Standings>,
    mut cursor: Option<&mut Option<SeriesCursor>>,
) -> Result<Vec<(i32, Vec<(u64, Held)>)>, Refusal> {
    let table = TableId::Form(form);
    let owned_standings;
    let standings: &Standings = match cached_standings {
        Some(s) => s,
        None => {
            let mut batch = reader.batch(generation);
            let slot = batch.standings(line, table, first..=through);
            owned_standings = batch.run(None).take(slot)?;
            &owned_standings
        }
    };
    let lights: Vec<Option<Dark>> = standings.runs.iter().map(|run| light(name, &run.stood)).collect::<Result<_, _>>()?;
    let can_advance = cursor.as_deref().and_then(Option::as_ref).is_some_and(|held_cursor| {
        standings.runs.len() == 1
            && lights[0].is_none()
            && matches!(standings.runs[0].stood, Stood::Held { run: held_by, .. } if held_cursor.lines.run == held_by)
            && (held_cursor.hour == first || held_cursor.hour + 1 == first)
            && standings.runs[0].first == first
            && standings.runs[0].last == through
    });
    if can_advance
        && let Some(slot_cursor) = cursor.as_deref_mut()
        && let Some(mut held_cursor) = slot_cursor.take()
    {
        let start_from = held_cursor.hour;
        let mut timeline = Timeline { shown: std::mem::take(&mut held_cursor.shown), out: Vec::new() };
        if start_from == first {
            timeline.out.push((first, timeline.snapshot()));
        }
        if through > start_from {
            let (from, to) = (at_of(reader, line, start_from), at_of(reader, line, through));
            let column = |field: Field| ColumnId { table, field };
            let mut batch = reader.batch(generation);
            let moves: Vec<_> = SERIES_COLUMNS.iter().map(|&field| batch.moves(&from, &to, column(field))).collect();
            let gone_moves = held_cursor.gone.filter(|_| held_cursor.seeded).map(|gone| batch.moves(&from, &to, ColumnId { table: gone, field: Field::Alive }));
            let mut answers = batch.run(None);
            let mut changes: Vec<(i32, usize, u64, Cell<'static>)> = Vec::new();
            for (at, slot) in moves.into_iter().enumerate() {
                match answers.take(slot)? {
                    Moves::Set(set) => changes.extend(set.into_iter().map(|(hour, key, cell)| (hour, at, key as u64, cell))),
                    Moves::Whole(why) => return Err(damaged(name, format!("its lines moved as a whole ({why:?}) inside hours of one standing"))),
                }
            }
            if let Some(slot) = gone_moves {
                match answers.take(slot)? {
                    Moves::Set(set) => changes.extend(set.into_iter().map(|(hour, key, cell)| (hour, SERIES_COLUMNS.len(), key as u64, cell))),
                    Moves::Whole(why) => return Err(damaged(name, format!("its dropped lines moved as a whole ({why:?}) inside hours of one standing"))),
                }
            }
            changes.sort_by_key(|&(hour, at, ..)| (hour, at));
            let mut next = 0;
            let mut touched: Vec<u64> = Vec::new();
            let mut emitted_first = start_from == first;
            while next < changes.len() {
                let hour = changes[next].0;
                if !emitted_first && hour > first {
                    timeline.out.push((first, timeline.snapshot()));
                    emitted_first = true;
                }
                touched.clear();
                while next < changes.len() && changes[next].0 == hour {
                    let (_, at, key, cell) = &changes[next];
                    match (*at, cell) {
                        (at, cell) if at == SERIES_COLUMNS.len() => {
                            if let Some(inherited) = held_cursor.lines.inherited.as_mut() {
                                match cell {
                                    Cell::Absent => inherited.gone.remove(key),
                                    _ => inherited.gone.insert(*key),
                                };
                            }
                        }
                        (0, Cell::Absent) => {
                            held_cursor.lines.cells.remove(key);
                        }
                        (0, _) => {
                            held_cursor.lines.cells.entry(*key).or_insert([Cell::Absent, Cell::Absent]);
                        }
                        (at, cell) => {
                            if let Some(held) = held_cursor.lines.cells.get_mut(key) {
                                held[at - 1] = cell.clone();
                            }
                        }
                    }
                    touched.push(*key);
                    next += 1;
                }
                touched.sort_unstable();
                touched.dedup();
                let moved = touched.iter().map(|&key| held_cursor.lines.held(reader, name, key).map(|held| (key, held))).collect::<Result<Vec<_>, _>>()?;
                if !emitted_first && hour == first {
                    for (key, held) in moved {
                        if held == Held::Absent {
                            timeline.shown.remove(&key);
                        } else {
                            timeline.shown.insert(key, held);
                        }
                    }
                    timeline.out.push((first, timeline.snapshot()));
                    emitted_first = true;
                } else {
                    timeline.put(hour, moved);
                }
            }
            if !emitted_first {
                timeline.out.push((first, timeline.snapshot()));
            }
        } else if start_from != first {
            timeline.out.push((first, timeline.snapshot()));
        }
        held_cursor.hour = through;
        held_cursor.shown = timeline.shown;
        *slot_cursor = Some(held_cursor);
        return Ok(timeline.out);
    }
    let gone = companion_of(reader, &format!("{name}{}", recording::GONE))?.map(TableId::Form);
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
        planned.push(Some((alive, values, moves, inherited, seeded)));
    }
    let mut answers = batch.run(None);
    let mut timeline = Timeline::default();
    let mut last_lines: Option<(Lines, bool)> = None;
    for ((run, dark), asked) in standings.runs.iter().zip(&lights).zip(planned) {
        let Some((alive, values, moves, inherited, seeded)) = asked else {
            let dark = dark.clone().ok_or_else(|| damaged(name, "a lit run was not asked"))?;
            timeline.whole(run.first, BTreeMap::from([(dataset::level::RECORDED, Held::Dark(dark))]));
            last_lines = None;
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
        last_lines = Some((lines, seeded));
    }
    if let Some(slot_cursor) = cursor {
        *slot_cursor = last_lines.map(|(lines, seeded)| SeriesCursor { hour: through, lines, shown: timeline.shown, gone, seeded });
    }
    Ok(timeline.out)
}
