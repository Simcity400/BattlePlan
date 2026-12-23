use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;

use dataset::Descriptor;
use dataset::log::{self, Birth, Child, Entry};
use dataset::stream::Dark;
use dataset::stream_out::Light;
use recording::{AMENDED_CELLS, At, Choices, Generation, Line, Reader as LineReader, Refusal};
use recording_format::{Cell as FileCell, ColumnKind, FormId, Hour, Key, ReadAt, RecordingFile, RunId, TableId};
use recording_writer::FormTables;
use dataset::keyed::{Keyed, NameKey};
use widget_data::model::{Cell, CodecError, Reader, RowKey, Writer};

use crate::save;

use crate::cells;
use crate::decl::{Decl, kept};
use crate::streams::standing;

pub const ID: u16 = 0;
pub const INDEX: u16 = 1;
pub const AMENDED: u16 = 2;
pub(crate) const FIRST_CELL: u16 = 3;

pub const COUNT: u16 = 0;

pub(crate) const CHILD_PARENT: u16 = 0;
pub(crate) const CHILD_HOUR: u16 = 1;
pub(crate) const CHILD_FIRST_CELL: u16 = 2;

pub fn index_bytes(index: &[(u8, u64)]) -> Vec<u8> {
    let mut w = Writer::default();
    w.list(index, |w, &(column, value)| {
        w.u8(column);
        w.u64(value);
    });
    w.bytes
}

pub fn count_key(column: u8, value: u64) -> Key {
    (Key::from(column) << 64) | Key::from(value)
}

pub fn indexed(descriptor: &Descriptor) -> bool {
    descriptor.columns.iter().any(|column| column.indexed)
}

pub struct Counts {
    table: u32,
    held: BTreeMap<(u8, u64), i64>,
}

impl Counts {
    pub(crate) fn new(table: u32) -> Counts {
        Counts { table, held: BTreeMap::new() }
    }

    fn carry(&mut self, tables: &mut FormTables<'_>, gained: &[(u8, u64)]) {
        if gained.is_empty() {
            return;
        }
        let table = tables.state(self.table);
        for &(column, value) in gained {
            let count = self.held.entry((column, value)).or_default();
            *count += 1;
            let ordinal = table.born(count_key(column, value));
            table.set(ordinal, COUNT, FileCell::number(*count));
        }
    }

    fn save(&self, w: &mut Writer) {
        w.u64(u64::from(self.table));
        w.list(&self.held.iter().map(|(&key, &count)| (key, count)).collect::<Vec<_>>(), |w, &((column, value), count)| {
            w.u8(column);
            w.u64(value);
            w.i64(count);
        });
    }

    fn load(r: &mut Reader<'_>) -> Result<Counts, CodecError> {
        let table = u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?;
        let held = r.list(|r| Ok(((r.u8()?, r.u64()?), r.i64()?)))?.into_iter().collect();
        Ok(Counts { table, held })
    }
}

fn distinct(index: &[(u8, u64)]) -> Vec<(u8, u64)> {
    let mut pairs = index.to_vec();
    pairs.sort_unstable();
    pairs.dedup();
    pairs
}

pub fn index_of(bytes: &[u8]) -> Result<Vec<(u8, u64)>, CodecError> {
    let mut r = Reader::new(bytes);
    r.list(|r| Ok((r.u8()?, r.u64()?)))
}

pub(crate) fn index_matches(bytes: &[u8], mut pred: impl FnMut(u8, u64) -> bool) -> Result<bool, CodecError> {
    let mut r = Reader::new(bytes);
    let len = usize::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?;
    let mut matched = false;
    for _ in 0..len {
        let col = r.u8()?;
        let val = r.u64()?;
        if !matched && pred(col, val) {
            matched = true;
        }
    }
    Ok(matched)
}

pub fn fields(descriptor: &Descriptor, decl: &Decl) -> Vec<Option<u16>> {
    let mut next = 0u16;
    descriptor
        .columns
        .iter()
        .map(|column| {
            kept(decl, column).then(|| {
                let at = next;
                next += 1;
                at
            })
        })
        .collect()
}

pub fn keyed(decl: &Decl) -> bool {
    crate::named::naming_of(decl.name).and_then(crate::named::Naming::key).is_some()
}

pub fn key_field(fields: &[Option<u16>]) -> u16 {
    u16::try_from(fields.iter().flatten().count()).unwrap_or(u16::MAX)
}

pub fn kinds(fields: &[Option<u16>], keyed: bool) -> Vec<ColumnKind> {
    let mut kinds = vec![ColumnKind::Number, ColumnKind::Bytes, ColumnKind::Number];
    kinds.extend(fields.iter().flatten().map(|_| ColumnKind::Bytes));
    if keyed {
        kinds.push(ColumnKind::Bytes);
    }
    kinds
}

pub(crate) fn amended_kinds(fields: &[Option<u16>], keyed: bool) -> Vec<ColumnKind> {
    let mut kinds = vec![ColumnKind::Number, ColumnKind::Number];
    kinds.extend(self::kinds(fields, keyed));
    kinds
}

pub(crate) fn names_children(decl: &Decl) -> bool {
    crate::named::naming_of(decl.name).is_some_and(|naming| naming.child.is_some())
}

pub(crate) fn child_fields(descriptor: &Descriptor, decl: &Decl) -> Vec<Option<u16>> {
    if keyed(decl) { descriptor.columns.iter().enumerate().map(|(at, column)| u16::try_from(at).ok().filter(|_| !column.parent_only)).collect() } else { fields(descriptor, decl) }
}

pub(crate) fn child_kinds(child_fields: &[Option<u16>], keyed: bool) -> Vec<ColumnKind> {
    let mut kinds = vec![ColumnKind::Number, ColumnKind::Number];
    kinds.extend(child_fields.iter().flatten().map(|_| ColumnKind::Bytes));
    if keyed {
        kinds.push(ColumnKind::Bytes);
    }
    kinds
}

pub(crate) fn child_named_at(descriptor: &Descriptor, decl: &Decl, key: &NameKey) -> Option<Vec<usize>> {
    let child = crate::named::naming_of(decl.name)?.child?;
    (child.columns)(key)?.iter().map(|column| descriptor.columns.iter().position(|spec| spec.key == *column)).collect()
}

fn kept_cells(fields: &[Option<u16>], cells: &[Cell]) -> Vec<Vec<u8>> {
    fields.iter().zip(cells).filter(|(field, _)| field.is_some()).map(|(_, cell)| cells::bytes(cell)).collect()
}

fn key_bytes(key: Option<&NameKey>) -> Vec<u8> {
    key.map_or_else(Vec::new, NameKey::bytes)
}

fn cell_hash(bytes: &[u8]) -> u64 {
    let hash = blake3::hash(bytes);
    u64::from_le_bytes(hash.as_bytes()[..8].try_into().expect("eight bytes"))
}

struct Held {
    row: u64,
    hashes: Vec<u64>,
    index: Vec<(u8, u64)>,
}

#[derive(Clone, Copy)]
pub(crate) struct Origin {
    pub(crate) run: RunId,
    pub(crate) row: u64,
}

pub(crate) type KnownLogs = BTreeMap<(i32, u64), (Origin, Vec<(u8, u64)>)>;

pub(crate) struct Inherited {
    pub(crate) parent: RunId,
    pub(crate) read: Hour,
    pub(crate) form: FormId,
    pub(crate) table: u32,
}

enum ParentLog {
    Recording(Arc<dyn ReadAt + Send + Sync>),
    Known(KnownLogs),
}

struct Inherit {
    given: Inherited,
    parent: ParentLog,
    amended: BTreeMap<(i32, u64), (Origin, Held)>,
}

fn refused(refusal: Refusal) -> String {
    format!("{refusal:?}")
}

pub(crate) fn opened_cached(cached: Option<&LineReader>, file: &RecordingFile, parent: RunId) -> Result<(LineReader, Line), String> {
    let reader = match cached {
        Some(prev) => prev.reopen_with(file.read_at(), recording::Threads::Inline).map_err(|why| why.to_string())?,
        None => LineReader::open_with(file.read_at(), recording::Limits::ASSIGNED, recording::Threads::Inline).map_err(|why| why.to_string())?,
    };
    let line = reader.line(u64::from(parent.0), &Choices::default()).map_err(|why| why.to_string())?;
    Ok((reader, line))
}

fn number(cell: Option<&recording::Cell<'static>>) -> Option<i64> {
    match cell? {
        recording::Cell::Value(recording::Scalar::Int(value)) => Some(*value),
        recording::Cell::Value(recording::Scalar::Uint(value)) => i64::try_from(*value).ok(),
        _ => None,
    }
}

impl Inherit {
    fn find(&self, born: i32, id: u64) -> Result<Option<(Origin, Vec<(u8, u64)>)>, String> {
        let read_at = match &self.parent {
            ParentLog::Known(known) => return Ok(known.get(&(born, id)).cloned()),
            ParentLog::Recording(read_at) => read_at,
        };
        let reader = LineReader::open_with(Arc::clone(read_at), recording::Limits::ASSIGNED, recording::Threads::Inline).map_err(|why| why.to_string())?;
        let line = reader.line(u64::from(self.given.parent.0), &Choices::default()).map_err(|why| why.to_string())?;
        let at = At { revision: reader.revision(), line: line.id, hour: self.given.read };
        let generation = Generation::new(0);
        let mut batch = reader.batch(&generation);
        let births = batch.born(&line, TableId::Form(self.given.form), born..=born.saturating_add(1));
        let mut answers = batch.run(None);
        let births = answers.take(births).map_err(refused)?;
        drop(answers);
        for (stretch, rows) in births.stretches {
            let Some(index) = line.stretches.iter().position(|held| *held == stretch) else { continue };
            let mut batch = reader.batch(&generation);
            let slot = batch.line_log(&at, TableId::Form(self.given.form), index, rows);
            let mut answers = batch.run(None);
            let page = match answers.take(slot) {
                Ok(page) => page,
                Err(Refusal::Refused { name: "not carried", .. }) => continue,
                Err(refusal) => return Err(refused(refusal)),
            };
            for (at, row) in page.rows.iter().enumerate() {
                let cells = &page.cells[at * page.columns..(at + 1) * page.columns];
                if row.born != born || number(cells.get(usize::from(ID))).and_then(|held| u64::try_from(held).ok()) != Some(id) {
                    continue;
                }
                let index = match cells.get(usize::from(INDEX)) {
                    Some(recording::Cell::Value(recording::Scalar::Bytes(bytes))) => index_of(bytes).map_err(|why| format!("an index does not read: {why:?}"))?,
                    _ => Vec::new(),
                };
                return Ok(Some((Origin { run: page.run, row: row.row }, index)));
            }
        }
        Ok(None)
    }
}

pub struct LogWriter {
    table: u32,
    children: u32,
    fields: Vec<Option<u16>>,
    child_fields: Vec<Option<u16>>,
    keyed: bool,
    names_children: bool,
    descriptor: &'static Descriptor,
    decl: &'static Decl,
    held: BTreeMap<(i32, u64), Held>,
    light: Light,
    name: &'static str,
    inherit: Option<Inherit>,
    counts: Option<Counts>,
}

fn invalid(what: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

impl LogWriter {
    pub(crate) fn new(table: u32, children: u32, descriptor: &'static Descriptor, decl: &'static Decl) -> LogWriter {
        LogWriter { table, children, fields: fields(descriptor, decl), child_fields: child_fields(descriptor, decl), keyed: keyed(decl), names_children: names_children(decl), descriptor, decl, held: BTreeMap::new(), light: Light::Never, name: decl.name, inherit: None, counts: None }
    }

    pub(crate) fn counted(mut self, counts: Option<u32>) -> LogWriter {
        self.counts = counts.map(Counts::new);
        self
    }

    fn count(&mut self, tables: &mut FormTables<'_>, gained: &[(u8, u64)]) {
        if let Some(counts) = &mut self.counts {
            counts.carry(tables, gained);
        }
    }

    pub(crate) fn inherit(&mut self, read_at: Arc<dyn ReadAt + Send + Sync>, given: Inherited) {
        self.inherit = Some(Inherit { given, parent: ParentLog::Recording(read_at), amended: BTreeMap::new() });
    }

    pub(crate) fn handed_through(&mut self, read: Hour) {
        if let Some(inherit) = &mut self.inherit {
            inherit.given.read = read;
        }
    }

    pub(crate) fn inherit_known(&mut self, parent: RunId, read: Hour, table: u32, known: KnownLogs) {
        self.inherit = Some(Inherit { given: Inherited { parent, read, form: FormId(0), table }, parent: ParentLog::Known(known), amended: BTreeMap::new() });
    }

    pub(crate) fn snapshot_open(&self, run: RunId) -> KnownLogs {
        let mut out = match self.inherit.as_ref().map(|inherit| &inherit.parent) {
            Some(ParentLog::Known(known)) => known.clone(),
            _ => KnownLogs::default(),
        };
        if let Some(inherit) = &self.inherit {
            for (&occurrence, (origin, held)) in &inherit.amended {
                out.insert(occurrence, (*origin, held.index.clone()));
            }
        }
        for (&occurrence, held) in &self.held {
            out.insert(occurrence, (Origin { run, row: held.row }, held.index.clone()));
        }
        out
    }

    pub(crate) fn inherited_reader(&self) -> Option<Arc<dyn ReadAt + Send + Sync>> {
        match &self.inherit.as_ref()?.parent {
            ParentLog::Recording(reader) => Some(Arc::clone(reader)),
            ParentLog::Known(_) => None,
        }
    }

    fn file_cells(&self, cells: &[Cell]) -> Vec<Vec<u8>> {
        kept_cells(&self.fields, cells)
    }

    fn child(&self, tables: &mut FormTables<'_>, row: u64, child: &Child) {
        self.child_keyed(tables, Key::from(row), row, child);
    }

    fn child_keyed(&self, tables: &mut FormTables<'_>, key: Key, row: u64, child: &Child) {
        let named = child.named.as_ref().filter(|_| self.names_children);
        let blank = named.and_then(|name| child_named_at(self.descriptor, self.decl, name)).unwrap_or_default();
        let empty = cells::bytes(&Cell::Empty);
        let encoded: Vec<Vec<u8>> = self
            .child_fields
            .iter()
            .zip(&child.cells)
            .enumerate()
            .filter(|(_, (field, _))| field.is_some())
            .map(|(at, (_, cell))| if blank.contains(&at) { empty.clone() } else { cells::bytes(cell) })
            .collect();
        let mut file = vec![FileCell::number(row as i64), FileCell::number(i64::from(child.hour))];
        file.extend(encoded.iter().map(|bytes| FileCell::bytes(bytes)));
        let name_cell = self.names_children.then(|| key_bytes(named));
        file.extend(name_cell.iter().map(|bytes| FileCell::bytes(bytes)));
        tables.log(self.children).born(key, &file);
    }

    fn named<'k>(keys: Option<&'k Keyed>, row: &RowKey) -> Option<std::borrow::Cow<'k, [u8]>> {
        keys.and_then(|keys| keys.get_bytes(row))
    }

    fn amend_inherited(&mut self, tables: &mut FormTables<'_>, hour: i32, amendment: &log::Amendment, keys: Option<&Keyed>) -> io::Result<bool> {
        let Some(mut inherit) = self.inherit.take() else { return Ok(false) };
        let done = self.amend_through(&mut inherit, tables, hour, amendment, keys);
        self.inherit = Some(inherit);
        let (done, gained) = done?;
        self.count(tables, &gained);
        Ok(done)
    }

    fn amend_through(&self, inherit: &mut Inherit, tables: &mut FormTables<'_>, hour: i32, amendment: &log::Amendment, keys: Option<&Keyed>) -> io::Result<(bool, Vec<(u8, u64)>)> {
        let name = Self::named(keys, &RowKey::new(amendment.id.to_string()));
        let occurrence = (amendment.born, amendment.id);
        let amended = inherit.given.table;
        let gained = match inherit.amended.get_mut(&occurrence) {
            None => {
                let found = inherit.find(amendment.born, amendment.id).map_err(|why| invalid(format!("{}: an amendment at hour {hour} of occurrence {} born at hour {}, before the load, does not read: {why}", self.name, amendment.id, amendment.born)))?;
                let Some((origin, mut index)) = found else { return Ok((false, Vec::new())) };
                let gained = grow(&mut index, amendment);
                let encoded = self.file_cells(&amendment.cells);
                let hashes: Vec<u64> = encoded.iter().map(|bytes| cell_hash(bytes)).collect();
                let index_cell = index_bytes(&index);
                let mut file = vec![FileCell::number(i64::from(origin.run.0)), FileCell::number(origin.row as i64), FileCell::number(amendment.id as i64), FileCell::bytes(&index_cell), FileCell::number(i64::from(hour))];
                file.extend(encoded.iter().map(|bytes| FileCell::bytes(bytes)));
                let name_cell = self.keyed.then(|| name.as_deref().unwrap_or_default());
                file.extend(name_cell.into_iter().map(FileCell::bytes));
                let row = tables.log(amended).born(Key::from(origin.row) | (Key::from(origin.run.0) << 64), &file);
                inherit.amended.insert(occurrence, (origin, Held { row, hashes, index }));
                gained
            }
            Some((_, held)) => {
                let log = tables.log(amended);
                log.amend(held.row, AMENDED_CELLS + AMENDED, FileCell::number(i64::from(hour)));
                let mut at = 0usize;
                for (field, new) in self.fields.iter().zip(&amendment.cells) {
                    if let Some(field) = field {
                        let bytes = cells::bytes(new);
                        let hash = cell_hash(&bytes);
                        if held.hashes.get(at) != Some(&hash) {
                            log.amend(held.row, AMENDED_CELLS + FIRST_CELL + field, FileCell::bytes(&bytes));
                            if let Some(slot) = held.hashes.get_mut(at) {
                                *slot = hash;
                            }
                        }
                        at += 1;
                    }
                }
                let gained = grow(&mut held.index, amendment);
                if !gained.is_empty() {
                    log.amend(held.row, AMENDED_CELLS + INDEX, FileCell::bytes(&index_bytes(&held.index)));
                }
                if let Some(name) = name.as_deref().filter(|_| self.keyed) {
                    log.amend(held.row, AMENDED_CELLS + FIRST_CELL + key_field(&self.fields), FileCell::bytes(name));
                }
                gained
            }
        };
        if let Some((origin, _)) = inherit.amended.get(&occurrence) {
            let key = ((Key::from(origin.run.0) + 1) << 64) | Key::from(origin.row);
            for child in &amendment.children {
                self.child_keyed(tables, key, origin.row, child);
            }
        }
        Ok((true, gained))
    }

    fn born(&mut self, tables: &mut FormTables<'_>, hour: i32, birth: Birth, keys: Option<&Keyed>) {
        let encoded = self.file_cells(&birth.cells);
        let hashes: Vec<u64> = encoded.iter().map(|bytes| cell_hash(bytes)).collect();
        let index = index_bytes(&birth.index);
        let mut file = vec![FileCell::number(birth.id as i64), FileCell::bytes(&index), FileCell::Missing(tables.intern(NEVER_AMENDED))];
        file.extend(encoded.iter().map(|bytes| FileCell::bytes(bytes)));
        let name = self.keyed.then(|| Self::named(keys, &RowKey::new(birth.id.to_string())));
        if let Some(name) = &name {
            file.push(FileCell::bytes(name.as_deref().unwrap_or_default()));
        }
        let row = tables.log(self.table).born(Key::from(birth.id), &file);
        for child in &birth.children {
            self.child(tables, row, child);
        }
        self.count(tables, &distinct(&birth.index));
        self.held.insert((hour, birth.id), Held { row, hashes, index: birth.index });
    }

    fn amend(&mut self, tables: &mut FormTables<'_>, hour: i32, amendment: log::Amendment, keys: Option<&Keyed>) -> io::Result<()> {
        if !self.held.contains_key(&(amendment.born, amendment.id)) && self.amend_inherited(tables, hour, &amendment, keys)? {
            return Ok(());
        }
        let key_at = FIRST_CELL + key_field(&self.fields);
        let keyed = self.keyed;
        let held = self.held.get_mut(&(amendment.born, amendment.id)).ok_or_else(|| invalid(format!("{}: an amendment at hour {hour} of occurrence {} born at hour {}, which this run never saw born", self.name, amendment.id, amendment.born)))?;
        let row = held.row;
        let log = tables.log(self.table);
        log.amend(row, AMENDED, FileCell::number(i64::from(hour)));
        let mut at = 0usize;
        for (field, new) in self.fields.iter().zip(&amendment.cells) {
            if let Some(field) = field {
                let bytes = cells::bytes(new);
                let hash = cell_hash(&bytes);
                if held.hashes.get(at) != Some(&hash) {
                    log.amend(row, FIRST_CELL + field, FileCell::bytes(&bytes));
                    if let Some(slot) = held.hashes.get_mut(at) {
                        *slot = hash;
                    }
                }
                at += 1;
            }
        }
        let gained = grow(&mut held.index, &amendment);
        if !gained.is_empty() {
            log.amend(row, INDEX, FileCell::bytes(&index_bytes(&held.index)));
        }
        if let Some(name) = Self::named(keys, &RowKey::new(amendment.id.to_string())).filter(|_| keyed) {
            log.amend(row, key_at, FileCell::bytes(name.as_ref()));
        }
        for child in &amendment.children {
            self.child(tables, row, child);
        }
        self.count(tables, &gained);
        Ok(())
    }

    pub(crate) fn close(&mut self, born: i32, id: u64) {
        self.held.remove(&(born, id));
    }

    pub(crate) fn hour(&mut self, tables: &mut FormTables<'_>, hour: i32, bytes: &[u8], keys: Option<&Keyed>) -> io::Result<()> {
        let entries = log::decode(hour, bytes).map_err(|why| invalid(format!("{}: the log hour does not read: {why:?}", self.name)))?;
        let mut light = self.light.clone();
        for entry in entries {
            match entry {
                Entry::Seed | Entry::Load => {}
                Entry::Sight => light = Light::Lit,
                Entry::Dark(dark) => light = Light::Dark(dark),
                Entry::Born(birth) => self.born(tables, hour, birth, keys),
                Entry::Amend(amendment) => self.amend(tables, hour, amendment, keys)?,
            }
        }
        if light != self.light {
            if let Some(standing) = standing(tables, &light) {
                tables.log(self.table).standing(standing);
                tables.log(self.children).standing(standing);
            }
            if let Some(counts) = self.counts.as_ref().filter(|_| counted(&light) != counted(&self.light))
                && let Some(standing) = standing(tables, &counted(&light))
            {
                tables.state(counts.table).standing(standing);
            }
            self.light = light;
        }
        Ok(())
    }
}

fn counted(light: &Light) -> Light {
    match light {
        Light::Dark(Dark::Blind(_)) => Light::Lit,
        other => other.clone(),
    }
}

pub struct CountsWriter {
    counts: Counts,
    held: BTreeMap<(i32, u64), Vec<(u8, u64)>>,
    light: Light,
    name: &'static str,
}

impl CountsWriter {
    pub(crate) fn new(table: u32, decl: &'static Decl) -> CountsWriter {
        CountsWriter { counts: Counts::new(table), held: BTreeMap::new(), light: Light::Never, name: decl.name }
    }

    pub(crate) fn close(&mut self, born: i32, id: u64) {
        self.held.remove(&(born, id));
    }

    pub(crate) fn hour(&mut self, tables: &mut FormTables<'_>, hour: i32, bytes: &[u8]) -> io::Result<()> {
        let entries = log::decode(hour, bytes).map_err(|why| invalid(format!("{}: the log hour does not read: {why:?}", self.name)))?;
        let mut light = self.light.clone();
        for entry in entries {
            match entry {
                Entry::Seed | Entry::Load => {}
                Entry::Sight => light = Light::Lit,
                Entry::Dark(dark) => light = Light::Dark(dark),
                Entry::Born(birth) => {
                    self.counts.carry(tables, &distinct(&birth.index));
                    self.held.insert((hour, birth.id), birth.index);
                }
                Entry::Amend(amendment) => {
                    let index = self.held.get_mut(&(amendment.born, amendment.id)).ok_or_else(|| invalid(format!("{}: an amendment at hour {hour} of occurrence {} born at hour {}, which this run never saw born", self.name, amendment.id, amendment.born)))?;
                    let gained = grow(index, &amendment);
                    self.counts.carry(tables, &gained);
                }
            }
        }
        if light != self.light {
            if let Some(standing) = standing(tables, &light) {
                tables.state(self.counts.table).standing(standing);
            }
            self.light = light;
        }
        Ok(())
    }

    pub(crate) fn save(&self, w: &mut Writer) {
        save::light(w, &self.light);
        w.usize(self.held.len());
        for (&(born, id), index) in &self.held {
            save::hour(w, born);
            w.u64(id);
            w.list(index, |w, &(column, value)| {
                w.u8(column);
                w.u64(value);
            });
        }
        self.counts.save(w);
    }

    pub(crate) fn load(&mut self, r: &mut Reader<'_>) -> Result<(), CodecError> {
        self.light = save::light_of(r)?;
        self.held.clear();
        for _ in 0..r.usize()? {
            let born = save::hour_of(r)?;
            let id = r.u64()?;
            let index = r.list(|r| Ok((r.u8()?, r.u64()?)))?;
            self.held.insert((born, id), index);
        }
        self.counts = Counts::load(r)?;
        Ok(())
    }
}

pub(crate) const NEVER_AMENDED: &str = "Never amended";

fn grow(index: &mut Vec<(u8, u64)>, amendment: &log::Amendment) -> Vec<(u8, u64)> {
    let mut gained = Vec::new();
    for gain in &amendment.index {
        for &value in &gain.added {
            if !index.contains(&(gain.column, value)) {
                index.push((gain.column, value));
                gained.push((gain.column, value));
            }
        }
    }
    gained
}

fn put_held(w: &mut Writer, born: i32, id: u64, held: &Held) {
    save::hour(w, born);
    w.u64(id);
    w.u64(held.row);
    save::hashes(w, &held.hashes);
    w.list(&held.index, |w, &(column, value)| {
        w.u8(column);
        w.u64(value);
    });
}

fn take_held(r: &mut Reader<'_>) -> Result<((i32, u64), Held), CodecError> {
    let born = save::hour_of(r)?;
    let id = r.u64()?;
    let row = r.u64()?;
    let hashes = save::hashes_of(r)?;
    let index = r.list(|r| Ok((r.u8()?, r.u64()?)))?;
    Ok(((born, id), Held { row, hashes, index }))
}

impl LogWriter {
    pub(crate) fn save(&self, w: &mut Writer) {
        save::light(w, &self.light);
        w.usize(self.held.len());
        for (&(born, id), held) in &self.held {
            put_held(w, born, id, held);
        }
        w.opt(&self.inherit, |w, inherit| {
            w.u64(u64::from(inherit.given.parent.0));
            save::hour(w, inherit.given.read);
            w.u64(u64::from(inherit.given.form.0));
            w.u64(u64::from(inherit.given.table));
            w.usize(inherit.amended.len());
            for (&(born, id), (origin, held)) in &inherit.amended {
                w.u64(u64::from(origin.run.0));
                w.u64(origin.row);
                put_held(w, born, id, held);
            }
        });
        w.opt(&self.counts, |w, counts| counts.save(w));
    }

    pub(crate) fn load(&mut self, r: &mut Reader<'_>, reader: Option<Arc<dyn ReadAt + Send + Sync>>) -> Result<(), CodecError> {
        self.light = save::light_of(r)?;
        self.held.clear();
        for _ in 0..r.usize()? {
            let (occurrence, held) = take_held(r)?;
            self.held.insert(occurrence, held);
        }
        let number = |value: u64| u32::try_from(value).map_err(|_| CodecError::BadNumber);
        self.inherit = r.opt(|r| {
            let parent = RunId(number(r.u64()?)?);
            let read = save::hour_of(r)?;
            let form = FormId(u16::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?);
            let table = number(r.u64()?)?;
            let mut amended = BTreeMap::new();
            for _ in 0..r.usize()? {
                let origin = Origin { run: RunId(number(r.u64()?)?), row: r.u64()? };
                let (occurrence, held) = take_held(r)?;
                amended.insert(occurrence, (origin, held));
            }
            let read_at = reader.ok_or_else(|| {
                CodecError::Refused(widget_data::model::Refusal::new("the earlier session's recording is not open"))
            })?;
            Ok(Inherit { given: Inherited { parent, read, form, table }, parent: ParentLog::Recording(read_at), amended })
        })?;
        self.counts = r.opt(Counts::load)?;
        Ok(())
    }
}
