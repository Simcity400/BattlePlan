use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use dataset::Registration;
use recording::{At, CarriedView, Carry, Cell, ColumnId, Field, FormId, Generation, Hour, Key, Line, Moves, Reader, Reason, Refusal, Standing, TableId};
use recording_format::ReadAt;
use recording_format::bits::{Bytes, Out};
use recording_format::rows::{Row as Held, Rows, RowsWriter, Timeline};
use widget_data::Codec as _;
use widget_data::model::{Cell as Shown, Reader as WireReader, RowKey, Writer as WireWriter};

use crate::back::{bytes_of, number_of, refused, with_resolved_columns};
use crate::chain::{ATTR_COLUMNS, ATTR_KEY, PACKED_RANK, PACKED_ROW, RawNameKey, unpack_row_raw};
use crate::decl::{Decl, kept};
use crate::named::naming_of;

pub const UNBUILT: &str = "rows not built";

const DAMAGED: &str = "damaged";
const FIELDS: [Field; 3] = [Field::Value(PACKED_ROW), Field::Value(PACKED_RANK), Field::Alive];
const HOURS_PER_READ: Hour = 24 * 30;

pub type FormRow = (Key, u64, Option<RowKey>, Vec<Shown>, Option<RawNameKey>);

fn unbuilt(name: &str, why: impl std::fmt::Display) -> Refusal {
    refused(UNBUILT, format!("{name}'s rows cannot be kept by row: {why}"))
}

fn damaged(why: impl std::fmt::Display) -> Refusal {
    refused(DAMAGED, format!("a rows file does not read back: {why}"))
}

fn at(reader: &Reader, line: &Line, hour: Hour) -> At {
    At { revision: reader.revision(), line: line.id, hour }
}

fn view(reader: &Reader, going: &Generation, at: &At, form: FormId) -> Result<CarriedView, Refusal> {
    let mut batch = reader.batch(going);
    let slot = batch.carried_view(at, form);
    batch.run(None).take(slot)
}

fn has_values(standing: &Standing) -> bool {
    matches!(standing, Standing::Complete | Standing::Truncated { .. })
}

fn fits(kept_columns: &[usize], width: usize) -> bool {
    kept_columns.iter().all(|&column| column < width)
}

pub fn layout(reader: &Reader, going: &Generation, line: &Line, attrs: FormId, decl: &Decl, registration: Registration) -> Result<(Vec<usize>, usize), Refusal> {
    let name = registration.name();
    let mut held: Option<Vec<u8>> = None;
    for stretch in line.stretches.iter().filter(|stretch| stretch.first <= stretch.last) {
        let mut batch = reader.batch(going);
        let (from, to) = (at(reader, line, stretch.first), at(reader, line, stretch.last));
        let view = batch.carried_view(&from, attrs);
        let moved = [Field::Value(ATTR_COLUMNS), Field::Alive].map(|field| batch.moves(&from, &to, ColumnId { table: TableId::Form(attrs), field }));
        let mut answers = batch.run(None);
        let view = answers.take(view)?;
        if view.is_log() {
            return Err(unbuilt(name, "its attributes are a log"));
        }
        let row = view.find_row(ATTR_KEY).ok_or_else(|| unbuilt(name, format!("it has no attributes row at hour {}", stretch.first)))?;
        let columns = row.get(usize::from(ATTR_COLUMNS)).and_then(bytes_of).ok_or_else(|| unbuilt(name, format!("its attributes name no columns at hour {}", stretch.first)))?;
        if held.as_deref().is_some_and(|held| held != columns) {
            return Err(unbuilt(name, format!("its columns change at hour {}", stretch.first)));
        }
        let columns = held.insert(columns.to_vec()).clone();
        let [named, alive] = moved;
        let named = match answers.take(named)? {
            Moves::Set(set) => set,
            Moves::Whole(why) => return Err(unbuilt(name, format!("its columns move as a whole ({why:?}) within hours {} to {}", stretch.first, stretch.last))),
        };
        if let Some((hour, ..)) = named.iter().find(|(_, key, cell)| *key == ATTR_KEY && bytes_of(cell) != Some(&columns[..])) {
            return Err(unbuilt(name, format!("its columns change at hour {hour}")));
        }
        let alive = match answers.take(alive)? {
            Moves::Set(set) => set,
            Moves::Whole(why) => return Err(unbuilt(name, format!("its attributes move as a whole ({why:?}) within hours {} to {}", stretch.first, stretch.last))),
        };
        if let Some((hour, ..)) = alive.iter().find(|(_, key, cell)| *key == ATTR_KEY && !matches!(cell, Cell::Value(_))) {
            return Err(unbuilt(name, format!("its attributes row ends at hour {hour}")));
        }
    }
    let held = held.ok_or_else(|| unbuilt(name, "its line holds no hour"))?;
    let columns = crate::cells::columns_of(&held).map_err(|why| unbuilt(name, format!("its columns do not read: {why:?}")))?;
    let columns = with_resolved_columns(columns, decl, registration, naming_of(name));
    let descriptor = registration.descriptor();
    let kept_columns = columns.iter().enumerate().filter(|(_, column)| descriptor.column(&column.key).is_none_or(|spec| kept(decl, spec))).map(|(at, _)| at).collect();
    Ok((kept_columns, columns.len()))
}

struct Row {
    row: Option<Arc<str>>,
    born: Hour,
    alive: bool,
    packed: bool,
    rank: Option<u64>,
    life: Vec<(Hour, bool)>,
    ranks: Vec<(Hour, u64)>,
    cells: Vec<Vec<(Hour, Range<usize>)>>,
    bytes: Vec<u8>,
}

impl Row {
    fn new(born: Hour, columns: usize) -> Row {
        Row { row: None, born, alive: false, packed: false, rank: None, life: Vec::new(), ranks: Vec::new(), cells: vec![Vec::new(); columns], bytes: Vec::new() }
    }

    fn cell(&mut self, column: usize, hour: Hour, bytes: &[u8]) {
        let held = &mut self.cells[column];
        if held.last().is_some_and(|(_, range)| self.bytes[range.clone()] == *bytes) {
            return;
        }
        let from = self.bytes.len();
        self.bytes.extend_from_slice(bytes);
        held.push((hour, from..self.bytes.len()));
    }

    fn ranked(&mut self, hour: Hour, rank: Option<u64>) {
        self.rank = rank;
        if let Some(rank) = rank
            && self.ranks.last().map(|&(_, held)| held) != Some(rank)
        {
            self.ranks.push((hour, rank));
        }
    }
}

#[derive(Default)]
struct Change<'c> {
    packed: Option<Option<&'c [u8]>>,
    rank: Option<Option<u64>>,
    alive: Option<bool>,
}

struct Builder<'b> {
    name: &'b str,
    kept_columns: &'b [usize],
    width: usize,
    rows: HashMap<Key, Row>,
    keys: HashMap<Arc<str>, Key>,
    scratch: WireWriter,
}

impl Builder<'_> {
    fn apply(&mut self, hour: Hour, key: Key, change: Change<'_>) -> Result<(), Refusal> {
        let name = self.name;
        let row = self.rows.entry(key).or_insert_with(|| Row::new(hour, self.kept_columns.len() + 1));
        match change.packed {
            Some(Some(bytes)) => {
                let (row_key, cells, name_key) = unpack_row_raw(bytes, self.kept_columns, self.width).map_err(|why| unbuilt(name, format!("a packed row at hour {hour} does not read: {why:?}")))?;
                match &row.row {
                    None => match self.keys.entry(Arc::clone(&row_key.0)) {
                        Entry::Occupied(other) if *other.get() != key => return Err(unbuilt(name, format!("two of its rows are both keyed {}", row_key.as_str()))),
                        Entry::Occupied(_) => {}
                        Entry::Vacant(free) => {
                            free.insert(key);
                            row.row = Some(Arc::clone(&row_key.0));
                        }
                    },
                    Some(held) if **held != *row_key.as_str() => return Err(unbuilt(name, format!("its row {held} is keyed {} from hour {hour}", row_key.as_str()))),
                    Some(_) => {}
                }
                for (at, &column) in self.kept_columns.iter().enumerate() {
                    self.scratch.bytes.clear();
                    cells[column].encode(&mut self.scratch);
                    row.cell(at, hour, &self.scratch.bytes);
                }
                let named: &[u8] = match &name_key {
                    None => &[],
                    Some(raw) if raw.is_empty() => return Err(unbuilt(name, format!("its row {} names an empty name key at hour {hour}", row_key.as_str()))),
                    Some(raw) => raw,
                };
                row.cell(self.kept_columns.len(), hour, named);
                row.packed = true;
            }
            Some(None) => row.packed = false,
            None => {}
        }
        if let Some(rank) = change.rank {
            row.ranked(hour, rank);
        }
        if let Some(alive) = change.alive {
            row.alive = alive;
        }
        if row.alive && !(row.packed && row.rank.is_some()) {
            return Err(unbuilt(name, format!("it shows a row at hour {hour} whose packed cells or rank do not read")));
        }
        if row.life.last().is_some_and(|&(_, alive)| alive) != row.alive {
            row.life.push((hour, row.alive));
        }
        Ok(())
    }

    fn seen(&mut self, hour: Hour, view: &CarriedView) -> Result<(), Refusal> {
        let name = self.name;
        let mut present = HashSet::new();
        view.for_each_row(|key, cells: &[Cell<'_>]| {
            let rank = cells.get(usize::from(PACKED_RANK)).and_then(number_of).ok_or_else(|| unbuilt(name, format!("a rank with no number at hour {hour}")))? as u64;
            let packed = cells.get(usize::from(PACKED_ROW)).and_then(bytes_of).ok_or_else(|| unbuilt(name, format!("a packed row with no bytes at hour {hour}")))?;
            present.insert(key);
            self.apply(hour, key, Change { packed: Some(Some(packed)), rank: Some(Some(rank)), alive: Some(true) })
        })?;
        for (&key, row) in &mut self.rows {
            if present.contains(&key) {
                continue;
            }
            row.packed = false;
            row.rank = None;
            row.alive = false;
            if row.life.last().is_some_and(|&(_, alive)| alive) {
                row.life.push((hour, false));
            }
        }
        Ok(())
    }

    fn moved(&mut self, from: Hour, to: Hour, mut moved: Vec<(Hour, Key, usize, Cell<'static>)>) -> Result<(), Refusal> {
        if let Some((hour, ..)) = moved.iter().find(|(hour, ..)| *hour <= from || *hour > to) {
            return Err(unbuilt(self.name, format!("asked for its changes after hour {from} through {to}, the reader gave one at hour {hour}")));
        }
        moved.sort_by_key(|&(hour, key, ..)| (hour, key));
        for group in moved.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
            let mut change = Change::default();
            for (_, _, field, cell) in group {
                match FIELDS[*field] {
                    Field::Value(PACKED_ROW) => change.packed = Some(bytes_of(cell)),
                    Field::Value(_) => change.rank = Some(number_of(cell).map(|rank| rank as u64)),
                    _ => change.alive = Some(matches!(cell, Cell::Value(_))),
                }
            }
            self.apply(group[0].0, group[0].1, change)?;
        }
        Ok(())
    }

    fn finish(self, stood: &[Stood]) -> Vec<u8> {
        let mut writer = RowsWriter::new(self.kept_columns.len() + 2);
        for (key, row) in self.rows {
            let Row { row: Some(row_key), born, life, ranks, cells, bytes, .. } = row else { continue };
            if life.is_empty() {
                continue;
            }
            let key = key.to_le_bytes();
            let mut cells: Vec<Vec<(Hour, &[u8])>> = cells.iter().map(|held| held.iter().map(|(hour, range)| (*hour, &bytes[range.clone()])).collect()).collect();
            cells.push(vec![(born, &key[..])]);
            writer.row(row_key.as_bytes(), &Timeline { life, rank: ranks, cells });
        }
        writer.finish(&stood_bytes(stood))
    }
}

fn moves(reader: &Reader, going: &Generation, line: &Line, form: FormId, from: Hour, to: Hour) -> Result<Result<Vec<(Hour, Key, usize, Cell<'static>)>, (Field, recording::Why)>, Refusal> {
    let mut batch = reader.batch(going);
    let (low, high) = (at(reader, line, from), at(reader, line, to));
    let asked = FIELDS.map(|field| batch.moves(&low, &high, ColumnId { table: TableId::Form(form), field }));
    let mut answers = batch.run(None);
    let mut moved = Vec::new();
    for (at, slot) in asked.into_iter().enumerate() {
        match answers.take(slot)? {
            Moves::Set(set) => moved.extend(set.into_iter().map(|(hour, key, cell)| (hour, key, at, cell))),
            Moves::Whole(why) => return Ok(Err((FIELDS[at], why))),
        }
    }
    Ok(Ok(moved))
}

pub fn build(reader: &Reader, going: &Generation, line: &Line, form: FormId, name: &str, kept_columns: &[usize], width: usize) -> Result<Vec<u8>, Refusal> {
    if !fits(kept_columns, width) {
        return Err(unbuilt(name, format!("its kept columns {kept_columns:?} do not fit its {width} columns")));
    }
    let joined = line.stretches.iter().any(|stretch| stretch.run != line.stretches[0].run);
    let mut builder = Builder { name, kept_columns, width, rows: HashMap::new(), keys: HashMap::new(), scratch: WireWriter::default() };
    let mut through: Option<Hour> = None;
    let mut stood: Vec<Stood> = Vec::new();
    let began = going.load();
    for stretch in line.stretches.iter().filter(|stretch| stretch.first <= stretch.last) {
        if let Some(through) = through
            && stretch.first <= through
        {
            return Err(unbuilt(name, format!("its line goes back to hour {} after hour {through}", stretch.first)));
        }
        through = Some(stretch.last);
        let first = view(reader, going, &at(reader, line, stretch.first), form)?;
        if first.is_log() || first.width() != 2 {
            return Err(unbuilt(name, "it is not a form of packed rows"));
        }
        if joined && !matches!(first.carry, Carry::None | Carry::Local) {
            return Err(unbuilt(name, format!("it carries {:?} across a join, so rows from before the join show through it", first.carry)));
        }
        let last = view(reader, going, &at(reader, line, stretch.last), form)?;
        if (&last.standing, &last.note) != (&first.standing, &first.note) {
            return Err(unbuilt(name, format!("it stands {:?} at hour {} and {:?} at hour {}", first.standing, stretch.first, last.standing, stretch.last)));
        }
        stood.push((stretch.first, stretch.last, first.standing.clone(), first.note.clone()));
        if !has_values(&first.standing) {
            let mut shown = 0usize;
            for held in [&first, &last] {
                held.for_each_row(|_, _| {
                    shown += 1;
                    Ok::<(), Refusal>(())
                })?;
            }
            if shown > 0 {
                return Err(unbuilt(name, format!("it shows rows within hours {} to {}, which stand {:?}", stretch.first, stretch.last, first.standing)));
            }
        }
        builder.seen(stretch.first, &first)?;
        drop(first);
        let mut from = stretch.first;
        while from < stretch.last {
            if going.load() != began {
                return Err(Refusal::Cancelled);
            }
            let to = from.saturating_add(HOURS_PER_READ).min(stretch.last);
            match moves(reader, going, line, form, from, to)? {
                Ok(moved) => builder.moved(from, to, moved)?,
                Err((field, why)) => return Err(unbuilt(name, format!("its {field:?} moves as a whole ({why:?}) after hour {from} through {to}"))),
            }
            from = to;
        }
    }
    Ok(builder.finish(&stood))
}

pub struct FormRows<R = std::fs::File> {
    rows: Rows<R>,
    stood: Arc<[Stood]>,
}

impl<R: ReadAt> FormRows<R> {
    pub fn open(read: R) -> Result<FormRows<R>, Refusal> {
        let rows = Rows::open(read).map_err(damaged)?;
        let stood = stood_of(rows.note())?.into();
        Ok(FormRows { rows, stood })
    }

    pub fn stood(&self, hour: Hour) -> Option<(&Standing, Option<&Reason>)> {
        stood_at(&self.stood, hour)
    }

    pub fn prefixed(&self, prefix: &str) -> Result<Prefixed, Refusal> {
        let rows = self
            .rows
            .prefixed(prefix.as_bytes())
            .map(|at| {
                let key = std::str::from_utf8(self.rows.key(at)).map_err(|_| damaged("a row key is not text"))?;
                Ok((RowKey::from(key), self.rows.row(at).map_err(damaged)?))
            })
            .collect::<Result<Vec<_>, Refusal>>()?;
        Ok(Prefixed { columns: self.rows.columns(), rows, stood: Arc::clone(&self.stood) })
    }

    pub fn at(&self, hour: Hour, prefix: &str, kept_columns: &[usize], width: usize) -> Result<Vec<FormRow>, Refusal> {
        self.prefixed(prefix)?.at(hour, kept_columns, width)
    }

    pub fn unchanged(&self, from: Hour, to: Hour, prefix: &str) -> Result<bool, Refusal> {
        Ok(self.prefixed(prefix)?.unchanged(from, to))
    }
}

pub struct Prefixed {
    columns: usize,
    rows: Vec<(RowKey, Held)>,
    stood: Arc<[Stood]>,
}

type Stood = (Hour, Hour, Standing, Option<Reason>);

fn stood_at(stood: &[Stood], hour: Hour) -> Option<(&Standing, Option<&Reason>)> {
    stood.iter().find(|(first, last, ..)| (*first..=*last).contains(&hour)).map(|(_, _, standing, note)| (standing, note.as_ref()))
}

fn stood_bytes(stood: &[Stood]) -> Vec<u8> {
    let mut out = Out::new();
    out.varint(stood.len() as u64);
    for (first, last, standing, note) in stood {
        out.zigzag(i64::from(*first));
        out.zigzag(i64::from(*last));
        let (tag, missing, reason) = match standing {
            Standing::Complete => (0, 0, None),
            Standing::Truncated { missing } => (1, *missing, None),
            Standing::Unavailable(reason) => (2, 0, Some(reason)),
            Standing::NotRecorded(reason) => (3, 0, Some(reason)),
            Standing::Withheld(reason) => (4, 0, Some(reason)),
        };
        out.u8(tag);
        out.varint(u64::from(missing));
        out.blob(reason.map_or(&[][..], |reason| reason.as_bytes()));
        out.u8(u8::from(note.is_some()));
        out.blob(note.as_ref().map_or(&[][..], |note| note.as_bytes()));
    }
    out.bytes
}

fn stood_of(bytes: &[u8]) -> Result<Vec<Stood>, Refusal> {
    let mut read = Bytes::new(bytes);
    let text = |bytes: &[u8]| std::str::from_utf8(bytes).map(Reason::from).map_err(|_| damaged("a standing's reason is not text"));
    let count = read.count().map_err(damaged)?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let (first, last) = (read.hour().map_err(damaged)?, read.hour().map_err(damaged)?);
        let (tag, missing) = (read.u8().map_err(damaged)?, read.varint_u32().map_err(damaged)?);
        let reason = text(read.blob().map_err(damaged)?)?;
        let standing = match tag {
            0 => Standing::Complete,
            1 => Standing::Truncated { missing },
            2 => Standing::Unavailable(reason),
            3 => Standing::NotRecorded(reason),
            4 => Standing::Withheld(reason),
            other => return Err(damaged(format!("a standing of kind {other}"))),
        };
        let noted = read.u8().map_err(damaged)? != 0;
        let note = text(read.blob().map_err(damaged)?)?;
        out.push((first, last, standing, noted.then_some(note)));
    }
    read.finish("the rows' standings").map_err(damaged)?;
    Ok(out)
}

impl Prefixed {
    pub fn stood(&self, hour: Hour) -> Option<(&Standing, Option<&Reason>)> {
        stood_at(&self.stood, hour)
    }

    pub fn at(&self, hour: Hour, kept_columns: &[usize], width: usize) -> Result<Vec<FormRow>, Refusal> {
        if self.columns != kept_columns.len() + 2 || !fits(kept_columns, width) {
            return Err(damaged(format!("it holds {} columns, not the {} kept of {width} with a name key and a form key", self.columns, kept_columns.len())));
        }
        let (named, keyed) = (kept_columns.len(), kept_columns.len() + 1);
        let mut out = Vec::new();
        for (row_key, row) in &self.rows {
            if !row.alive(hour) {
                continue;
            }
            let row_key = row_key.as_str();
            let rank = row.rank(hour).ok_or_else(|| damaged(format!("row {row_key} is alive at hour {hour} with no rank")))?;
            let key = row.cell(keyed, hour).and_then(|bytes| <[u8; 16]>::try_from(bytes).ok()).map(Key::from_le_bytes).ok_or_else(|| damaged(format!("row {row_key} has no form key at hour {hour}")))?;
            let mut cells = vec![Shown::Empty; width];
            for (held, &column) in kept_columns.iter().enumerate() {
                let bytes = row.cell(held, hour).ok_or_else(|| damaged(format!("row {row_key} has no cell {held} at hour {hour}")))?;
                let mut read = WireReader::new(bytes);
                cells[column] = Shown::decode(&mut read).map_err(|why| damaged(format!("row {row_key}'s cell {held} at hour {hour} does not read: {why:?}")))?;
                if !read.is_done() {
                    return Err(damaged(format!("row {row_key}'s cell {held} at hour {hour} runs on past its value")));
                }
            }
            let name_key = row.cell(named, hour).ok_or_else(|| damaged(format!("row {row_key} has no name key cell at hour {hour}")))?;
            out.push((key, rank, Some(RowKey::from(row_key)), cells, (!name_key.is_empty()).then(|| RawNameKey::from_slice(name_key))));
        }
        Ok(out)
    }

    pub fn unchanged(&self, from: Hour, to: Hour) -> bool {
        !self.rows.iter().any(|(_, row)| row.changed_between(from, to))
    }
}

pub type MadeFrom = [u8; 16];

pub fn made_from(reader: &Reader, name: &str) -> MadeFrom {
    let files = reader.overlay_files().iter().map(|held| held.recording_file());
    let supplies = |file: &&recording_format::RecordingFile| file.root().forms.iter().any(|decl| decl.derived && decl.name == name);
    files.into_iter().find(supplies).map(|file| file.revision().root).unwrap_or_default()
}

fn file_name(reader: &Reader, name: &str, version: u32, line: &Line, kept_columns: &[usize], width: usize) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"bp-form-rows-v2");
    hasher.update(&made_from(reader, name));
    hasher.update(&(name.len() as u32).to_le_bytes());
    hasher.update(name.as_bytes());
    hasher.update(&version.to_le_bytes());
    for stretch in line.stretches.iter() {
        hasher.update(&stretch.run.0.to_le_bytes());
        hasher.update(&stretch.first.to_le_bytes());
        hasher.update(&stretch.last.to_le_bytes());
    }
    hasher.update(&(width as u32).to_le_bytes());
    for &column in kept_columns {
        hasher.update(&(column as u32).to_le_bytes());
    }
    let mut short = [0u8; 16];
    short.copy_from_slice(&hasher.finalize().as_bytes()[..16]);
    format!("{}.rows", crate::local_cache::hex_digest(short))
}

pub fn opened(path: &std::path::Path) -> Option<FormRows> {
    FormRows::open(std::fs::File::open(path).ok()?).ok()
}

pub fn held(reader: &Reader, going: &Generation, line: &Line, (_, attrs): (FormId, FormId), decl: &Decl, registration: Registration, name: &str, dir: &std::path::Path) -> Option<FormRows> {
    let (kept_columns, width) = layout(reader, going, line, attrs, decl, registration).ok()?;
    opened(&dir.join(file_name(reader, name, crate::version_of_dataset(registration), line, &kept_columns, width)))
}

pub fn stored(reader: &Reader, going: &Generation, line: &Line, (form, attrs): (FormId, FormId), decl: &Decl, registration: Registration, name: &str, dir: &std::path::Path) -> Result<FormRows, Refusal> {
    let (kept_columns, width) = layout(reader, going, line, attrs, decl, registration)?;
    let path = dir.join(file_name(reader, name, crate::version_of_dataset(registration), line, &kept_columns, width));
    if let Some(held) = opened(&path) {
        return Ok(held);
    }
    let bytes = build(reader, going, line, form, name, &kept_columns, width)?;
    let written = |why: std::io::Error| unbuilt(name, format!("its rows could not be written to {}: {why}", path.display()));
    std::fs::create_dir_all(dir).map_err(written)?;
    let temp = crate::local_cache::temp_path_for(&path);
    std::fs::write(&temp, &bytes).map_err(written)?;
    if let Err(why) = std::fs::rename(&temp, &path) {
        let _ = std::fs::remove_file(&temp);
        if !path.exists() {
            return Err(written(why));
        }
    }
    opened(&path).ok_or_else(|| unbuilt(name, format!("its rows written to {} do not open", path.display())))
}

pub fn agrees<R: ReadAt>(reader: &Reader, going: &Generation, line: &Line, form: FormId, rows: &FormRows<R>, kept_columns: &[usize], width: usize, hours: &[Hour]) -> Result<(), String> {
    if !fits(kept_columns, width) {
        return Err(format!("the kept columns {kept_columns:?} do not fit {width} columns"));
    }
    for &hour in hours {
        let view = view(reader, going, &at(reader, line, hour), form).map_err(|why| format!("hour {hour}: today's answer refuses: {why:?}"))?;
        if rows.stood(hour) != Some((&view.standing, view.note.as_ref())) {
            return Err(format!("hour {hour}: it stands {:?} noted {:?} today but {:?} in the rows file", view.standing, view.note, rows.stood(hour)));
        }
        let mut today: Vec<FormRow> = Vec::new();
        view.for_each_row(|key, cells: &[Cell<'_>]| {
            let rank = cells.get(usize::from(PACKED_RANK)).and_then(number_of).ok_or_else(|| format!("hour {hour}: today's row {key:#x} has a rank with no number"))? as u64;
            let packed = cells.get(usize::from(PACKED_ROW)).and_then(bytes_of).ok_or_else(|| format!("hour {hour}: today's row {key:#x} has a packed row with no bytes"))?;
            let (row_key, cells, name_key) = unpack_row_raw(packed, kept_columns, width).map_err(|why| format!("hour {hour}: today's row {key:#x} does not unpack: {why:?}"))?;
            today.push((key, rank, Some(row_key), cells, name_key));
            Ok::<(), String>(())
        })?;
        let mut file = rows.at(hour, "", kept_columns, width).map_err(|why| format!("hour {hour}: the rows file refuses: {why:?}"))?;
        today.sort_by_key(|row| row.0);
        file.sort_by_key(|row| row.0);
        let named = |row: &FormRow| row.2.as_ref().map_or_else(|| format!("{:#x}", row.0), |key| key.as_str().to_owned());
        let (mut a, mut b) = (today.iter().peekable(), file.iter().peekable());
        loop {
            match (a.peek(), b.peek()) {
                (None, None) => break,
                (Some(shown), None) => return Err(format!("hour {hour}: row {} is shown today but not by the rows file", named(shown))),
                (None, Some(held)) => return Err(format!("hour {hour}: row {} is shown by the rows file but not today", named(held))),
                (Some(shown), Some(held)) if shown.0 < held.0 => return Err(format!("hour {hour}: row {} is shown today but not by the rows file", named(shown))),
                (Some(shown), Some(held)) if shown.0 > held.0 => return Err(format!("hour {hour}: row {} is shown by the rows file but not today", named(held))),
                (Some(shown), Some(held)) => {
                    let row = named(shown);
                    if shown.1 != held.1 {
                        return Err(format!("hour {hour}: row {row} ranks {} today but {} in the rows file", shown.1, held.1));
                    }
                    if shown.2 != held.2 {
                        return Err(format!("hour {hour}: row {row} is keyed {} in the rows file", named(held)));
                    }
                    if let Some(column) = (0..width).find(|&column| shown.3.get(column) != held.3.get(column)) {
                        return Err(format!("hour {hour}: row {row} column {column} is {:?} today but {:?} in the rows file", shown.3.get(column), held.3.get(column)));
                    }
                    if shown.3.len() != held.3.len() {
                        return Err(format!("hour {hour}: row {row} has {} cells today but {} in the rows file", shown.3.len(), held.3.len()));
                    }
                    if shown.4.as_deref() != held.4.as_deref() {
                        return Err(format!("hour {hour}: row {row} names {:?} today but {:?} in the rows file", shown.4.as_deref(), held.4.as_deref()));
                    }
                    a.next();
                    b.next();
                }
            }
        }
    }
    Ok(())
}
