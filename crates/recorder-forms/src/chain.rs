use std::collections::HashSet;
use std::io;
use std::sync::Arc;

use dataset::keyed::{Keyed, NameKey};
use dataset::{Changed, Descriptor, State};
use recording_format::forms::{total_number, total_status};
use recording_format::{Cell as FileCell, Key, Standing, StateTable};
use recording_writer::FormTables;
use widget_core::model::{Cell, Column, RowKey};

use crate::cells;
use crate::decl::{Decl, kept};

pub const ROW: u32 = 0;
pub const NAME: u32 = 1;
pub const PACKED_RANK: u16 = 0;
pub const PACKED_ROW: u16 = 1;
pub const ATTR_COLUMNS: u16 = 0;
pub const ATTR_MISSING: u16 = 1;
pub const ATTR_POPULATION: u16 = 2;
pub const ATTR_LABELS: u16 = 3;
pub const ATTR_KEY: Key = 0;

const COLUMN_BITS: u32 = 32;

fn hashed(text: &str) -> [u8; 32] {
    *blake3::hash(text.as_bytes()).as_bytes()
}

pub fn row_id(key: &str) -> Key {
    let hash = hashed(key);
    Key::from_le_bytes(hash[..16].try_into().expect("sixteen bytes")) << COLUMN_BITS
}

pub fn column_id(key: &str) -> u32 {
    let hash = hashed(key);
    u32::from_le_bytes(hash[16..20].try_into().expect("four bytes")).max(NAME + 1)
}

pub fn cell_key(row: Key, column: u32) -> Key {
    row | Key::from(column)
}

pub fn row_of(key: Key) -> Key {
    key & !Key::from(u32::MAX)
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
    pub(crate) id: Key,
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
    fn cell(&mut self, row: Key, column: u32, cell: &Cell) {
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

    fn name(&mut self, row: &Row) {
        self.cell(row.id, NAME, &Cell::Key(row.key.clone()));
    }

    fn name_key(&mut self, row: Key, column: u32, key: &NameKey) {
        let key_cell = cell_key(row, column);
        self.written.insert(key_cell);
        let ordinal = self.table.born(key_cell);
        self.table.set(ordinal, if self.totals { total_status(0) } else { 0 }, FileCell::bytes(&key.bytes()));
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

    fn kill_row(&mut self, row: &Row, columns: &[Option<u32>], key: Option<u32>) {
        self.doomed.push(cell_key(row.id, ROW));
        self.doomed.push(cell_key(row.id, NAME));
        self.doomed.extend(columns.iter().flatten().chain(&key).map(|&column| cell_key(row.id, column)));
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

pub(crate) fn unpack_row(bytes: &[u8], kept_columns: &[usize], width: usize) -> Result<(RowKey, Vec<Cell>, Option<NameKey>), widget_core::model::CodecError> {
    use widget_core::Codec as _;
    let mut r = widget_core::model::Reader::new(bytes);
    let key = RowKey::from(&*r.str()?);
    let name_key = r.opt(|r| {
        let len = r.usize()?;
        NameKey::of(r.raw(len)?)
    })?;
    let mut cells = vec![Cell::Empty; width];
    for &column in kept_columns {
        cells[column] = Cell::decode(&mut r)?;
    }
    if !r.is_done() {
        return Err(widget_core::model::CodecError::BadNumber);
    }
    Ok((key, cells, name_key))
}

pub(crate) struct ChainWriter {
    cells: u32,
    attrs: u32,
    totals: bool,
    descriptor: &'static Descriptor,
    decl: &'static Decl,
    columns: Vec<Option<u32>>,
    key: Option<u32>,
    rows: Vec<Row>,
    ids: HashSet<Key>,
    fault: Option<String>,
    out: Vec<u8>,
}

pub(crate) type Labels<'f> = dyn Fn() -> Vec<(Arc<str>, NameKey)> + 'f;

pub(crate) struct Keys<'k> {
    pub(crate) keyed: &'k Keyed,
    pub(crate) changed: &'k [RowKey],
}

impl ChainWriter {
    pub(crate) fn new(cells: u32, attrs: u32, totals: bool, descriptor: &'static Descriptor, decl: &'static Decl) -> ChainWriter {
        let key = crate::named::naming_of(decl.name).and_then(crate::named::Naming::key).map(column_id);
        ChainWriter { cells, attrs, totals, descriptor, decl, columns: Vec::new(), key, rows: Vec::new(), ids: HashSet::new(), fault: None, out: Vec::new() }
    }

    fn rekey(&self, hour: &mut Hour<'_>, keys: Option<&Keys<'_>>, born: &[usize]) {
        let (Some(column), Some(keys)) = (self.key, keys) else { return };
        for &at in born {
            let row = &self.rows[at];
            if let Some(key) = keys.keyed.get(&row.key) {
                hour.name_key(row.id, column, key);
            }
        }
        for row in keys.changed {
            let id = row_id(row.as_str());
            if let (true, Some(key)) = (self.ids.contains(&id), keys.keyed.get(row)) {
                hour.name_key(id, column, key);
            }
        }
    }

    pub(crate) fn buffer(&mut self) -> &mut Vec<u8> {
        self.out.clear();
        &mut self.out
    }

    pub(crate) fn fault(&self) -> Option<&str> {
        self.fault.as_deref()
    }

    fn shared(&mut self, what: &str, id: Key) {
        self.fault.get_or_insert_with(|| format!("{what} and another share key {id:#x} in the recording, so neither can be told apart"));
    }

    fn column_ids(&mut self, state: &State) -> Vec<Option<u32>> {
        let columns = state.table.columns();
        let ids: Vec<Option<u32>> = columns
            .iter()
            .map(|column| self.descriptor.column(&column.key).is_none_or(|spec| kept(self.decl, spec)).then(|| column_id(&column.key)))
            .collect();
        let mut seen = HashSet::with_capacity(ids.len());
        for (column, id) in columns.iter().zip(&ids) {
            if let Some(id) = *id
                && !seen.insert(id)
            {
                self.shared(&format!("column {}", column.key), Key::from(id));
            }
        }
        ids
    }

    fn write_attrs(&self, tables: &mut FormTables<'_>, state: &State, columns: Option<&Labels<'_>>, missing: bool, population: bool) {
        let reason = state.missing.as_ref().map(|why| tables.lexicon().id(why));
        let table = tables.state(self.attrs);
        let ordinal = table.born(ATTR_KEY);
        if let Some(labels) = columns {
            let labels = labels();
            let stored: Vec<Column> = state.table.columns().iter().map(|column| if labels.iter().any(|(key, _)| *key == column.key) { Column { label: Arc::from(""), ..column.clone() } } else { column.clone() }).collect();
            table.set(ordinal, ATTR_COLUMNS, FileCell::bytes(&cells::columns(&stored)));
            table.set(ordinal, ATTR_LABELS, FileCell::bytes(&crate::named::labels_bytes(&labels)));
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

    fn stand(&self, tables: &mut FormTables<'_>, state: &State) {
        let standing = match &state.missing {
            Some(why) if state.table.rows().is_empty() => Standing::NotRecorded(tables.lexicon().id(why)),
            _ => Standing::Complete,
        };
        tables.state(self.cells).standing(standing);
    }

    pub(crate) fn hour(&mut self, tables: &mut FormTables<'_>, state: &State, keys: Option<Keys<'_>>, labels: &Labels<'_>, changed: bool, first: bool) -> io::Result<()> {
        if first {
            self.whole(tables, state, keys.as_ref(), labels)?;
        } else if changed {
            let width = state.table.columns().len();
            let delta = dataset::changed(&self.out, width).map_err(|why| invalid(format!("{}: the hour's delta does not read: {why:?}", self.decl.name)))?;
            if delta.reset {
                self.whole(tables, state, keys.as_ref(), labels)?;
            } else {
                self.write_attrs(tables, state, None, delta.missing, delta.population);
                self.apply(tables, state, &delta, keys.as_ref())?;
            }
        } else {
            if self.fault.is_none() && keys.as_ref().is_some_and(|keys| !keys.changed.is_empty()) {
                let mut hour = Hour { table: tables.state(self.cells), totals: self.totals, written: HashSet::new(), doomed: Vec::new() };
                self.rekey(&mut hour, keys.as_ref(), &[]);
                hour.settle();
            }
            return Ok(());
        }
        self.stand(tables, state);
        Ok(())
    }

    fn apply(&mut self, tables: &mut FormTables<'_>, state: &State, delta: &Changed, keys: Option<&Keys<'_>>) -> io::Result<()> {
        let shown = state.table.rows();
        let mut ids = Vec::with_capacity(delta.inserted.len());
        for &at in &delta.inserted {
            let row = shown.get(at).ok_or_else(|| invalid(format!("{}: an inserted row {at} is past the table", self.decl.name)))?;
            ids.push(row_id(row.key.as_str()));
        }
        let mut hour = Hour { table: tables.state(self.cells), totals: self.totals, written: HashSet::new(), doomed: Vec::new() };
        for &at in delta.removed.iter().rev() {
            if at >= self.rows.len() {
                return Err(invalid(format!("{}: a removed row {at} is past the rows written", self.decl.name)));
            }
            let row = self.rows.remove(at);
            self.ids.remove(&row.id);
            hour.kill_row(&row, &self.columns, self.key);
        }
        let mut relabel = false;
        for (&at, &id) in delta.inserted.iter().zip(&ids) {
            if at > self.rows.len() {
                return Err(invalid(format!("{}: an inserted row {at} is past the rows written", self.decl.name)));
            }
            if !self.ids.insert(id) {
                self.shared(&format!("row {}", shown[at].key.as_str()), id);
                hour.settle();
                return Ok(());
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
            hour.name(row);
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
        self.rekey(&mut hour, keys, &delta.inserted);
        hour.settle();
        Ok(())
    }

    pub(crate) fn whole(&mut self, tables: &mut FormTables<'_>, state: &State, keys: Option<&Keys<'_>>, labels: &Labels<'_>) -> io::Result<()> {
        let columns = self.column_ids(state);
        let shown = state.table.rows();
        self.write_attrs(tables, state, Some(labels), true, true);
        let mut hour = Hour { table: tables.state(self.cells), totals: self.totals, written: HashSet::new(), doomed: Vec::new() };
        for row in &self.rows {
            hour.kill_row(row, &self.columns, self.key);
        }
        self.columns = columns;
        self.ids.clear();
        let mut rows = Vec::with_capacity(shown.len());
        for (row, rank) in shown.iter().zip(spread(shown.len())) {
            let id = row_id(row.key.as_str());
            if !self.ids.insert(id) {
                self.shared(&format!("row {}", row.key.as_str()), id);
            }
            rows.push(Row { key: row.key.clone(), id, rank });
        }
        self.rows = rows;
        if self.fault.is_none() {
            for (row, cells) in self.rows.iter().zip(shown) {
                hour.rank(row);
                hour.name(row);
                for (column, id) in self.columns.iter().enumerate() {
                    if let Some(id) = id {
                        hour.cell(row.id, *id, &cells.cells[column]);
                    }
                }
            }
            let born: Vec<usize> = (0..self.rows.len()).collect();
            self.rekey(&mut hour, keys.map(|keys| Keys { keyed: keys.keyed, changed: &[] }).as_ref(), &born);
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
        self.ids = rows.iter().map(|row| row.id).collect();
        self.rows = rows;
        Ok(())
    }
}