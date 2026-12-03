use std::collections::BTreeMap;
use std::io;

use dataset::Descriptor;
use dataset::log::{self, Birth, Child, Entry};
use dataset::stream_out::Light;
use recording_format::{Cell as FileCell, ColumnKind, Key};
use recording_writer::FormTables;
use widget_core::model::{Cell, CodecError, Reader, Writer};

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

pub fn kinds(fields: &[Option<u16>]) -> Vec<ColumnKind> {
    let mut kinds = vec![ColumnKind::Number, ColumnKind::Bytes, ColumnKind::Number];
    kinds.extend(fields.iter().flatten().map(|_| ColumnKind::Bytes));
    kinds
}

pub fn child_kinds(fields: &[Option<u16>]) -> Vec<ColumnKind> {
    let mut kinds = vec![ColumnKind::Number, ColumnKind::Number];
    kinds.extend(fields.iter().flatten().map(|_| ColumnKind::Bytes));
    kinds
}

struct Held {
    row: u64,
    cells: Vec<Cell>,
    index: Vec<(u8, u64)>,
}

pub(crate) struct LogWriter {
    table: u32,
    children: u32,
    fields: Vec<Option<u16>>,
    held: BTreeMap<(i32, u64), Held>,
    light: Light,
    name: &'static str,
}

fn invalid(what: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

impl LogWriter {
    pub(crate) fn new(table: u32, children: u32, descriptor: &'static Descriptor, decl: &'static Decl) -> LogWriter {
        LogWriter { table, children, fields: fields(descriptor, decl), held: BTreeMap::new(), light: Light::Never, name: decl.name }
    }

    fn file_cells(&self, cells: &[Cell]) -> Vec<Vec<u8>> {
        self.fields.iter().zip(cells).filter(|(field, _)| field.is_some()).map(|(_, cell)| cells::bytes(cell)).collect()
    }

    fn child(&self, tables: &mut FormTables<'_>, row: u64, child: &Child) {
        let encoded = self.file_cells(&child.cells);
        let mut file = vec![FileCell::number(row as i64), FileCell::number(i64::from(child.hour))];
        file.extend(encoded.iter().map(|bytes| FileCell::bytes(bytes)));
        tables.log(self.children).born(Key::from(row), &file);
    }

    fn born(&mut self, tables: &mut FormTables<'_>, hour: i32, birth: Birth) {
        let encoded = self.file_cells(&birth.cells);
        let index = index_bytes(&birth.index);
        let mut file = vec![FileCell::number(birth.id as i64), FileCell::bytes(&index), FileCell::Missing(tables.lexicon().id(NEVER_AMENDED))];
        file.extend(encoded.iter().map(|bytes| FileCell::bytes(bytes)));
        let row = tables.log(self.table).born(Key::from(birth.id), &file);
        for child in &birth.children {
            self.child(tables, row, child);
        }
        self.held.insert((hour, birth.id), Held { row, cells: birth.cells, index: birth.index });
    }

    fn amend(&mut self, tables: &mut FormTables<'_>, hour: i32, amendment: log::Amendment) -> io::Result<()> {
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
        for gain in &amendment.index {
            for &value in &gain.added {
                if !held.index.contains(&(gain.column, value)) {
                    held.index.push((gain.column, value));
                }
            }
        }
        if held.index.len() != before {
            log.amend(row, INDEX, FileCell::bytes(&index_bytes(&held.index)));
        }
        for child in &amendment.children {
            self.child(tables, row, child);
        }
        Ok(())
    }

    pub(crate) fn close(&mut self, born: i32, id: u64) {
        self.held.remove(&(born, id));
    }

    pub(crate) fn hour(&mut self, tables: &mut FormTables<'_>, hour: i32, bytes: &[u8]) -> io::Result<()> {
        let entries = log::decode(hour, bytes).map_err(|why| invalid(format!("{}: the log hour does not read: {why:?}", self.name)))?;
        let mut light = self.light.clone();
        for entry in entries {
            match entry {
                Entry::Seed => {}
                Entry::Sight => light = Light::Lit,
                Entry::Dark(dark) => light = Light::Dark(dark),
                Entry::Born(birth) => self.born(tables, hour, birth),
                Entry::Amend(amendment) => self.amend(tables, hour, amendment)?,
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

impl LogWriter {
    pub(crate) fn save(&self, w: &mut Writer) {
        save::light(w, &self.light);
        w.usize(self.held.len());
        for (&(born, id), held) in &self.held {
            save::hour(w, born);
            w.u64(id);
            w.u64(held.row);
            save::cells(w, &held.cells);
            w.list(&held.index, |w, &(column, value)| {
                w.u8(column);
                w.u64(value);
            });
        }
    }

    pub(crate) fn load(&mut self, r: &mut Reader<'_>) -> Result<(), CodecError> {
        self.light = save::light_of(r)?;
        self.held.clear();
        for _ in 0..r.usize()? {
            let born = save::hour_of(r)?;
            let id = r.u64()?;
            let row = r.u64()?;
            let cells = save::cells_of(r)?;
            let index = r.list(|r| Ok((r.u8()?, r.u64()?)))?;
            self.held.insert((born, id), Held { row, cells, index });
        }
        Ok(())
    }
}
