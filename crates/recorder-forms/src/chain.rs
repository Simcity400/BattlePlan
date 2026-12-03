use std::collections::HashSet;
use std::io;

use dataset::{Changed, Descriptor, State};
use recording_format::forms::{total_number, total_status};
use recording_format::{Cell as FileCell, Key, StateTable};
use recording_writer::FormTables;
use widget_core::model::{Cell, RowKey};

use crate::cells;
use crate::decl::{Decl, kept};

pub const ROW: u32 = 0;
pub const ATTR_COLUMNS: u16 = 0;
pub const ATTR_MISSING: u16 = 1;
pub const ATTR_POPULATION: u16 = 2;
pub const ATTR_KEY: Key = 0;

pub fn cell_key(row: u32, column: u32) -> Key {
    (Key::from(row) << 32) | Key::from(column)
}

pub fn row_of(key: Key) -> u32 {
    (key >> 32) as u32
}

pub fn column_of(key: Key) -> u32 {
    key as u32
}

pub fn rank_status() -> [u8; 2] {
    [cells::NUMBER, 1]
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) key: RowKey,
    pub(crate) id: u32,
    pub(crate) rank: u64,
}

fn invalid(what: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

fn spread(count: usize) -> impl Iterator<Item = u64> {
    let step = u64::MAX / (count as u64 + 1);
    (1..=count as u64).map(move |at| at * step)
}

struct Hour<'t> {
    table: &'t mut StateTable,
    totals: bool,
    written: HashSet<Key>,
    doomed: Vec<Key>,
}

impl Hour<'_> {
    fn cell(&mut self, row: u32, column: u32, cell: &Cell) {
        let key = cell_key(row, column);
        self.written.insert(key);
        let ordinal = self.table.born(key);
        if !self.totals {
            self.table.set(ordinal, 0, FileCell::bytes(&cells::bytes(cell)));
            return;
        }
        match cells::split(cell) {
            Some((number, status)) => {
                self.table.set(ordinal, total_number(0), FileCell::number(number));
                self.table.set(ordinal, total_status(0), FileCell::bytes(&status));
            }
            None => self.table.set(ordinal, total_status(0), FileCell::bytes(&cells::word(cell))),
        }
    }

    fn rank(&mut self, row: &Row) {
        let key = cell_key(row.id, ROW);
        self.written.insert(key);
        let ordinal = self.table.born(key);
        let rank = row.rank as i64;
        if self.totals {
            self.table.set(ordinal, total_number(0), FileCell::number(rank));
            self.table.set(ordinal, total_status(0), FileCell::bytes(&rank_status()));
        } else {
            self.table.set(ordinal, 0, FileCell::bytes(&rank.to_le_bytes()));
        }
    }

    fn kill(&mut self, key: Key) {
        self.doomed.push(key);
    }

    fn settle(self) {
        for key in self.doomed {
            if self.written.contains(&key) {
                continue;
            }
            if let Some(ordinal) = self.table.ordinal(key).filter(|&ordinal| self.table.is_alive(ordinal)) {
                self.table.died(ordinal);
            }
        }
    }
}

pub(crate) struct ChainWriter {
    cells: u32,
    attrs: u32,
    totals: bool,
    descriptor: &'static Descriptor,
    decl: &'static Decl,
    columns: Vec<Option<u32>>,
    rows: Vec<Row>,
    out: Vec<u8>,
}

impl ChainWriter {
    pub(crate) fn new(cells: u32, attrs: u32, totals: bool, descriptor: &'static Descriptor, decl: &'static Decl) -> ChainWriter {
        ChainWriter { cells, attrs, totals, descriptor, decl, columns: Vec::new(), rows: Vec::new(), out: Vec::new() }
    }

    pub(crate) fn buffer(&mut self) -> &mut Vec<u8> {
        self.out.clear();
        &mut self.out
    }

    fn column_ids(&self, tables: &mut FormTables<'_>, state: &State) -> Vec<Option<u32>> {
        state
            .table
            .columns()
            .iter()
            .map(|column| {
                let written = self.descriptor.column(&column.key).is_none_or(|spec| kept(self.decl, spec));
                written.then(|| tables.lexicon().id(&column.key).0 + 1)
            })
            .collect()
    }

    fn write_attrs(&self, tables: &mut FormTables<'_>, state: &State, columns: bool, missing: bool, population: bool) {
        let reason = state.missing.as_ref().map(|why| tables.lexicon().id(why));
        let table = tables.state(self.attrs);
        let ordinal = table.born(ATTR_KEY);
        if columns {
            table.set(ordinal, ATTR_COLUMNS, FileCell::bytes(&cells::columns(state.table.columns())));
        }
        if missing {
            match reason {
                Some(reason) => table.set(ordinal, ATTR_MISSING, FileCell::Missing(reason)),
                None => table.set(ordinal, ATTR_MISSING, FileCell::bytes(&[])),
            }
        }
        if population {
            table.set(ordinal, ATTR_POPULATION, FileCell::bytes(&cells::population(&state.population)));
        }
    }

    pub(crate) fn hour(&mut self, tables: &mut FormTables<'_>, state: &State, changed: bool, first: bool) -> io::Result<()> {
        if first {
            return self.whole(tables, state);
        }
        if !changed {
            return Ok(());
        }
        let width = state.table.columns().len();
        let delta = dataset::changed(&self.out, width).map_err(|why| invalid(format!("{}: the hour's delta does not read: {why:?}", self.decl.name)))?;
        if delta.reset {
            return self.whole(tables, state);
        }
        self.write_attrs(tables, state, false, delta.missing, delta.population);
        self.apply(tables, state, &delta)
    }

    fn apply(&mut self, tables: &mut FormTables<'_>, state: &State, delta: &Changed) -> io::Result<()> {
        let shown = state.table.rows();
        let mut ids = Vec::with_capacity(delta.inserted.len());
        for &at in &delta.inserted {
            let row = shown.get(at).ok_or_else(|| invalid(format!("{}: an inserted row {at} is past the table", self.decl.name)))?;
            ids.push(tables.lexicon().id(row.key.as_str()).0);
        }
        let mut hour = Hour { table: tables.state(self.cells), totals: self.totals, written: HashSet::new(), doomed: Vec::new() };
        for &at in delta.removed.iter().rev() {
            if at >= self.rows.len() {
                return Err(invalid(format!("{}: a removed row {at} is past the rows written", self.decl.name)));
            }
            let row = self.rows.remove(at);
            hour.kill(cell_key(row.id, ROW));
            for column in self.columns.iter().flatten() {
                hour.kill(cell_key(row.id, *column));
            }
        }
        let mut relabel = false;
        for (&at, &id) in delta.inserted.iter().zip(&ids) {
            if at > self.rows.len() {
                return Err(invalid(format!("{}: an inserted row {at} is past the rows written", self.decl.name)));
            }
            let low = at.checked_sub(1).map_or(0, |before| self.rows[before].rank);
            let high = self.rows.get(at).map_or(u64::MAX, |after| after.rank);
            let rank = low + (high - low) / 2;
            relabel |= rank == low || rank == high;
            self.rows.insert(at, Row { key: shown[at].key.clone(), id, rank });
        }
        if self.rows.len() != shown.len() {
            return Err(invalid(format!("{}: {} rows written, {} shown", self.decl.name, self.rows.len(), shown.len())));
        }
        if relabel {
            for (row, rank) in self.rows.iter_mut().zip(spread(shown.len())) {
                row.rank = rank;
            }
            for row in &self.rows {
                hour.rank(row);
            }
        }
        for &at in &delta.inserted {
            let row = &self.rows[at];
            if !relabel {
                hour.rank(row);
            }
            for (column, id) in self.columns.iter().enumerate() {
                if let Some(id) = id {
                    hour.cell(row.id, *id, &shown[at].cells[column]);
                }
            }
        }
        for &(at, column) in &delta.cells {
            let (Some(row), Some(Some(id))) = (self.rows.get(at), self.columns.get(column)) else { continue };
            hour.cell(row.id, *id, &shown[at].cells[column]);
        }
        hour.settle();
        Ok(())
    }

    pub(crate) fn whole(&mut self, tables: &mut FormTables<'_>, state: &State) -> io::Result<()> {
        let columns = self.column_ids(tables, state);
        let shown = state.table.rows();
        let ids: Vec<u32> = shown.iter().map(|row| tables.lexicon().id(row.key.as_str()).0).collect();
        self.write_attrs(tables, state, true, true, true);
        let mut hour = Hour { table: tables.state(self.cells), totals: self.totals, written: HashSet::new(), doomed: Vec::new() };
        for row in &self.rows {
            hour.kill(cell_key(row.id, ROW));
            for column in self.columns.iter().flatten() {
                hour.kill(cell_key(row.id, *column));
            }
        }
        self.columns = columns;
        self.rows = shown.iter().zip(&ids).zip(spread(shown.len())).map(|((row, &id), rank)| Row { key: row.key.clone(), id, rank }).collect();
        for (row, cells) in self.rows.iter().zip(shown) {
            hour.rank(row);
            for (column, id) in self.columns.iter().enumerate() {
                if let Some(id) = id {
                    hour.cell(row.id, *id, &cells.cells[column]);
                }
            }
        }
        hour.settle();
        Ok(())
    }

    pub(crate) fn save(&self, w: &mut widget_core::model::Writer) {
        crate::save::chain(w, &self.columns, &self.rows);
    }

    pub(crate) fn load(&mut self, r: &mut widget_core::model::Reader<'_>) -> Result<(), widget_core::model::CodecError> {
        let (columns, rows) = crate::save::chain_of(r)?;
        self.columns = columns;
        self.rows = rows;
        Ok(())
    }
}
