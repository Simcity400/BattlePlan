use std::collections::BTreeMap;
use std::io;

use dataset::Descriptor;
use dataset::log::{self, Birth, Child, Entry};
use dataset::stream_out::Light;
use recording::{AMENDED_CELLS, At, Choices, Generation, Line, Reader as LineReader, Refusal};
use recording_format::{Cell as FileCell, ColumnKind, FormId, Hour, Key, RecordingFile, RunId, TableId};
use recording_writer::FormTables;
use dataset::keyed::{Keyed, NameKey};
use widget_core::model::{Cell, CodecError, Reader, RowKey, Writer};

use crate::save;

use crate::cells;
use crate::decl::{Decl, kept};
use crate::streams::standing;

pub const ID: u16 = 0;
pub const INDEX: u16 = 1;
pub const AMENDED: u16 = 2;
pub const FIRST_CELL: u16 = 3;

pub const CHILD_PARENT: u16 = 0;
pub const CHILD_HOUR: u16 = 1;
pub const CHILD_FIRST_CELL: u16 = 2;

pub fn index_bytes(index: &[(u8, u64)]) -> Vec<u8> {
    let mut w = Writer::default();
    w.list(index, |w, &(column, value)| {
        w.u8(column);
        w.u64(value);
    });
    w.bytes
}

pub fn index_of(bytes: &[u8]) -> Result<Vec<(u8, u64)>, CodecError> {
    let mut r = Reader::new(bytes);
    r.list(|r| Ok((r.u8()?, r.u64()?)))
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

pub fn amended_kinds(fields: &[Option<u16>], keyed: bool) -> Vec<ColumnKind> {
    let mut kinds = vec![ColumnKind::Number, ColumnKind::Number];
    kinds.extend(self::kinds(fields, keyed));
    kinds
}

pub fn child_kinds(fields: &[Option<u16>], keyed: bool) -> Vec<ColumnKind> {
    let mut kinds = vec![ColumnKind::Number, ColumnKind::Number];
    kinds.extend(fields.iter().flatten().map(|_| ColumnKind::Bytes));
    if keyed {
        kinds.push(ColumnKind::Bytes);
    }
    kinds
}

pub fn child_key(id: u64, hour: i32) -> RowKey {
    RowKey::new(format!("{id}@{hour}"))
}

fn key_bytes(key: Option<&NameKey>) -> Vec<u8> {
    key.map_or_else(Vec::new, NameKey::bytes)
}

struct Held {
    row: u64,
    cells: Vec<Cell>,
    index: Vec<(u8, u64)>,
}

struct Origin {
    run: RunId,
    row: u64,
}

pub(crate) struct Inherited {
    pub(crate) parent: RunId,
    pub(crate) read: Hour,
    pub(crate) form: FormId,
    pub(crate) table: u32,
}

struct Inherit {
    given: Inherited,
    line: Option<(LineReader, Line)>,
    amended: BTreeMap<(i32, u64), (Origin, Held)>,
}

fn refused(refusal: Refusal) -> String {
    format!("{refusal:?}")
}

pub(crate) fn opened(file: &RecordingFile, parent: RunId) -> Result<(LineReader, Line), String> {
    let reader = LineReader::open_with(file.read_at(), recording::Limits::ASSIGNED, recording::Threads::Inline).map_err(|why| why.to_string())?;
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
        let Some((reader, line)) = &self.line else { return Err("the earlier session's recording is not open".to_owned()) };
        let at = At { revision: reader.revision(), line: line.id, hour: self.given.read };
        let generation = Generation::new(0);
        let mut batch = reader.batch(&generation);
        let births = batch.born(line, TableId::Form(self.given.form), born..=born);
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
                if number(cells.get(usize::from(ID))).and_then(|held| u64::try_from(held).ok()) != Some(id) {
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

pub(crate) struct LogWriter {
    table: u32,
    children: u32,
    fields: Vec<Option<u16>>,
    keyed: bool,
    held: BTreeMap<(i32, u64), Held>,
    light: Light,
    name: &'static str,
    inherit: Option<Inherit>,
}

fn invalid(what: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

impl LogWriter {
    pub(crate) fn new(table: u32, children: u32, descriptor: &'static Descriptor, decl: &'static Decl) -> LogWriter {
        LogWriter { table, children, fields: fields(descriptor, decl), keyed: keyed(decl), held: BTreeMap::new(), light: Light::Never, name: decl.name, inherit: None }
    }

    pub(crate) fn inherit(&mut self, line: (LineReader, Line), given: Inherited) {
        self.inherit = Some(Inherit { given, line: Some(line), amended: BTreeMap::new() });
    }

    pub(crate) fn reopen(&mut self, file: &RecordingFile) -> Result<(), String> {
        if let Some(inherit) = &mut self.inherit {
            inherit.line = Some(opened(file, inherit.given.parent)?);
        }
        Ok(())
    }

    fn file_cells(&self, cells: &[Cell]) -> Vec<Vec<u8>> {
        self.fields.iter().zip(cells).filter(|(field, _)| field.is_some()).map(|(_, cell)| cells::bytes(cell)).collect()
    }

    fn child(&self, tables: &mut FormTables<'_>, row: u64, child: &Child, name: Option<&NameKey>) {
        self.child_keyed(tables, Key::from(row), row, child, name);
    }

    fn child_keyed(&self, tables: &mut FormTables<'_>, key: Key, row: u64, child: &Child, name: Option<&NameKey>) {
        let encoded = self.file_cells(&child.cells);
        let mut file = vec![FileCell::number(row as i64), FileCell::number(i64::from(child.hour))];
        file.extend(encoded.iter().map(|bytes| FileCell::bytes(bytes)));
        let name = self.keyed.then(|| key_bytes(name));
        file.extend(name.iter().map(|bytes| FileCell::bytes(bytes)));
        tables.log(self.children).born(key, &file);
    }

    fn named<'k>(keys: Option<&'k Keyed>, row: &RowKey) -> Option<&'k NameKey> {
        keys.and_then(|keys| keys.get(row))
    }

    fn amend_inherited(&mut self, tables: &mut FormTables<'_>, hour: i32, amendment: &log::Amendment, keys: Option<&Keyed>) -> io::Result<bool> {
        let Some(mut inherit) = self.inherit.take() else { return Ok(false) };
        let done = self.amend_through(&mut inherit, tables, hour, amendment, keys);
        self.inherit = Some(inherit);
        done
    }

    fn amend_through(&self, inherit: &mut Inherit, tables: &mut FormTables<'_>, hour: i32, amendment: &log::Amendment, keys: Option<&Keyed>) -> io::Result<bool> {
        let name = Self::named(keys, &RowKey::new(amendment.id.to_string()));
        let occurrence = (amendment.born, amendment.id);
        let amended = inherit.given.table;
        match inherit.amended.get_mut(&occurrence) {
            None => {
                let found = inherit.find(amendment.born, amendment.id).map_err(|why| invalid(format!("{}: an amendment at hour {hour} of occurrence {} born at hour {}, before the load, does not read: {why}", self.name, amendment.id, amendment.born)))?;
                let Some((origin, mut index)) = found else { return Ok(false) };
                grow(&mut index, amendment);
                let encoded = self.file_cells(&amendment.cells);
                let index_cell = index_bytes(&index);
                let mut file = vec![FileCell::number(i64::from(origin.run.0)), FileCell::number(origin.row as i64), FileCell::number(amendment.id as i64), FileCell::bytes(&index_cell), FileCell::number(i64::from(hour))];
                file.extend(encoded.iter().map(|bytes| FileCell::bytes(bytes)));
                let name_cell = self.keyed.then(|| key_bytes(name));
                file.extend(name_cell.iter().map(|bytes| FileCell::bytes(bytes)));
                let row = tables.log(amended).born(Key::from(origin.row) | (Key::from(origin.run.0) << 64), &file);
                inherit.amended.insert(occurrence, (origin, Held { row, cells: amendment.cells.clone(), index }));
            }
            Some((_, held)) => {
                let log = tables.log(amended);
                log.amend(held.row, AMENDED_CELLS + AMENDED, FileCell::number(i64::from(hour)));
                for ((field, old), new) in self.fields.iter().zip(&mut held.cells).zip(&amendment.cells) {
                    if old != new {
                        if let Some(field) = field {
                            log.amend(held.row, AMENDED_CELLS + FIRST_CELL + field, FileCell::bytes(&cells::bytes(new)));
                        }
                        *old = new.clone();
                    }
                }
                let before = held.index.len();
                grow(&mut held.index, amendment);
                if held.index.len() != before {
                    log.amend(held.row, AMENDED_CELLS + INDEX, FileCell::bytes(&index_bytes(&held.index)));
                }
                if let Some(name) = name.filter(|_| self.keyed) {
                    log.amend(held.row, AMENDED_CELLS + FIRST_CELL + key_field(&self.fields), FileCell::bytes(&name.bytes()));
                }
            }
        }
        if let Some((origin, _)) = inherit.amended.get(&occurrence) {
            let key = ((Key::from(origin.run.0) + 1) << 64) | Key::from(origin.row);
            for child in &amendment.children {
                self.child_keyed(tables, key, origin.row, child, Self::named(keys, &child_key(amendment.id, child.hour)));
            }
        }
        Ok(true)
    }

    fn born(&mut self, tables: &mut FormTables<'_>, hour: i32, birth: Birth, keys: Option<&Keyed>) {
        let encoded = self.file_cells(&birth.cells);
        let index = index_bytes(&birth.index);
        let mut file = vec![FileCell::number(birth.id as i64), FileCell::bytes(&index), FileCell::Missing(tables.lexicon().id(NEVER_AMENDED))];
        file.extend(encoded.iter().map(|bytes| FileCell::bytes(bytes)));
        let name = self.keyed.then(|| key_bytes(Self::named(keys, &RowKey::new(birth.id.to_string()))));
        file.extend(name.iter().map(|bytes| FileCell::bytes(bytes)));
        let row = tables.log(self.table).born(Key::from(birth.id), &file);
        for child in &birth.children {
            self.child(tables, row, child, Self::named(keys, &child_key(birth.id, child.hour)));
        }
        self.held.insert((hour, birth.id), Held { row, cells: birth.cells, index: birth.index });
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
        for ((field, old), new) in self.fields.iter().zip(&mut held.cells).zip(&amendment.cells) {
            if old != new {
                if let Some(field) = field {
                    log.amend(row, FIRST_CELL + field, FileCell::bytes(&cells::bytes(new)));
                }
                *old = new.clone();
            }
        }
        let before = held.index.len();
        grow(&mut held.index, &amendment);
        if held.index.len() != before {
            log.amend(row, INDEX, FileCell::bytes(&index_bytes(&held.index)));
        }
        if let Some(name) = Self::named(keys, &RowKey::new(amendment.id.to_string())).filter(|_| keyed) {
            log.amend(row, key_at, FileCell::bytes(&name.bytes()));
        }
        for child in &amendment.children {
            self.child(tables, row, child, Self::named(keys, &child_key(amendment.id, child.hour)));
        }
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
                Entry::Seed => {}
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
            self.light = light;
        }
        Ok(())
    }
}

pub const NEVER_AMENDED: &str = "Never amended";

fn grow(index: &mut Vec<(u8, u64)>, amendment: &log::Amendment) {
    for gain in &amendment.index {
        for &value in &gain.added {
            if !index.contains(&(gain.column, value)) {
                index.push((gain.column, value));
            }
        }
    }
}

fn put_held(w: &mut Writer, born: i32, id: u64, held: &Held) {
    save::hour(w, born);
    w.u64(id);
    w.u64(held.row);
    save::cells(w, &held.cells);
    w.list(&held.index, |w, &(column, value)| {
        w.u8(column);
        w.u64(value);
    });
}

fn take_held(r: &mut Reader<'_>) -> Result<((i32, u64), Held), CodecError> {
    let born = save::hour_of(r)?;
    let id = r.u64()?;
    let row = r.u64()?;
    let cells = save::cells_of(r)?;
    let index = r.list(|r| Ok((r.u8()?, r.u64()?)))?;
    Ok(((born, id), Held { row, cells, index }))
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
    }

    pub(crate) fn load(&mut self, r: &mut Reader<'_>) -> Result<(), CodecError> {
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
            Ok(Inherit { given: Inherited { parent, read, form, table }, line: None, amended })
        })?;
        Ok(())
    }
}
