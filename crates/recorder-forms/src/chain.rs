use std::collections::HashSet;
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::sync::Arc;

use dataset::keyed::{Keyed, NameKey};
use dataset::{Changed, Descriptor, State};
use recording_format::forms::{total_number, total_status};
use recording_format::{Cell as FileCell, Key, Standing, StateTable};
use recording_writer::FormTables;
use widget_data::model::{Cell, Column, RowKey};

use crate::cells;
use crate::decl::{Decl, kept};

#[derive(Clone, Default)]
pub(crate) struct FastHash;

pub(crate) struct FastHasher(u64);

impl Hasher for FastHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        let mut chunks = bytes.chunks_exact(8);
        for chunk in &mut chunks {
            let v = u64::from_ne_bytes(chunk.try_into().unwrap());
            h = (h.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        for &b in chunks.remainder() {
            h = (h.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        self.0 = h;
    }
}

impl BuildHasher for FastHash {
    type Hasher = FastHasher;

    #[inline]
    fn build_hasher(&self) -> FastHasher {
        FastHasher(0)
    }
}

fn is_strictly_sorted(indices: &[usize]) -> bool {
    indices.windows(2).all(|w| w[0] < w[1])
}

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
    written: HashSet<Key, FastHash>,
    doomed: Vec<Key>,
}

impl Hour<'_> {
    fn cell(&mut self, row: Key, column: u32, cell: &Cell) {
        let key = cell_key(row, column);
        self.written.insert(key);
        let ordinal = self.table.born(key);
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

    fn name_key_bytes(&mut self, row: Key, column: u32, bytes: &[u8]) {
        let key_cell = cell_key(row, column);
        self.written.insert(key_cell);
        let ordinal = self.table.born(key_cell);
        self.table.set(ordinal, total_status(0), FileCell::bytes(bytes));
    }

    fn rank(&mut self, row: &Row) {
        let key = cell_key(row.id, ROW);
        self.written.insert(key);
        let ordinal = self.table.born(key);
        let rank = row.rank as i64;
        self.table.set(ordinal, total_number(0), FileCell::number(rank));
        self.table.set(ordinal, total_status(0), FileCell::bytes(&rank_status()));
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

pub(crate) fn pack_row_with(out: &mut Vec<u8>, key: &RowKey, name_key_bytes: Option<&[u8]>, columns: &[Option<u32>], cells: &[Cell]) {
    use widget_data::Codec as _;
    out.clear();
    let mut w = widget_data::model::Writer { bytes: std::mem::take(out) };
    w.str(key.as_str());
    w.opt(&name_key_bytes, |w, raw| {
        w.usize(raw.len());
        w.bytes.extend_from_slice(raw);
    });
    for (col, id) in columns.iter().enumerate() {
        if id.is_some() {
            cells[col].encode(&mut w);
        }
    }
    *out = w.bytes;
}

#[cfg(test)]
pub(crate) fn unpack_row(bytes: &[u8], kept_columns: &[usize], width: usize) -> Result<(RowKey, Vec<Cell>, Option<NameKey>), widget_data::model::CodecError> {
    let (key, cells, raw) = unpack_row_raw(bytes, kept_columns, width)?;
    let name_key = raw.as_deref().map(NameKey::of).transpose()?;
    Ok((key, cells, name_key))
}

pub(crate) fn unpack_row_raw(bytes: &[u8], kept_columns: &[usize], width: usize) -> Result<(RowKey, Vec<Cell>, Option<Vec<u8>>), widget_data::model::CodecError> {
    use widget_data::Codec as _;
    let mut r = widget_data::model::Reader::new(bytes);
    let key = RowKey::from(&*r.str()?);
    let name_key = r.opt(|r| {
        let len = r.usize()?;
        Ok(r.raw(len)?.to_vec())
    })?;
    let mut cells = vec![Cell::Empty; width];
    for &col in kept_columns {
        cells[col] = Cell::decode(&mut r)?;
    }
    if !r.is_done() {
        return Err(widget_data::model::CodecError::BadNumber);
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
    ids: HashSet<Key, FastHash>,
    fault: Option<String>,
    delta: Changed,
    pack_buf: Vec<u8>,
}

pub(crate) type Labels<'f> = dyn Fn() -> Vec<(Arc<str>, NameKey)> + 'f;

pub(crate) struct Keys<'k> {
    pub(crate) keyed: &'k Keyed,
    pub(crate) changed: &'k [RowKey],
}

impl ChainWriter {
    pub(crate) fn new(cells: u32, attrs: u32, totals: bool, descriptor: &'static Descriptor, decl: &'static Decl) -> ChainWriter {
        let key = crate::named::naming_of(decl.name).and_then(crate::named::Naming::key).map(column_id);
        ChainWriter { cells, attrs, totals, descriptor, decl, columns: Vec::new(), key, rows: Vec::new(), ids: HashSet::with_hasher(FastHash), fault: None, delta: Changed::default(), pack_buf: Vec::new() }
    }

    fn rekey(&self, hour: &mut Hour<'_>, keys: Option<&Keys<'_>>, born: &[usize]) {
        let (Some(column), Some(keys)) = (self.key, keys) else { return };
        for &at in born {
            let row = &self.rows[at];
            if let Some(bytes) = keys.keyed.get_bytes(&row.key) {
                hour.name_key_bytes(row.id, column, bytes);
            }
        }
        for row in keys.changed {
            let id = row_id(row.as_str());
            if let (true, Some(bytes)) = (self.ids.contains(&id), keys.keyed.get_bytes(row)) {
                hour.name_key_bytes(id, column, bytes);
            }
        }
    }

    pub(crate) fn delta_buf(&mut self) -> &mut Changed {
        &mut self.delta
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
            self.whole(tables, state, keys.as_ref(), labels, true)?;
        } else if changed {
            if self.delta.reset {
                self.whole(tables, state, keys.as_ref(), labels, false)?;
            } else {
                let delta = std::mem::take(&mut self.delta);
                self.write_attrs(tables, state, None, delta.missing, delta.population);
                let result = self.apply(tables, state, &delta, keys.as_ref());
                self.delta = delta;
                result?;
            }
        } else {
            if self.fault.is_none() && keys.as_ref().is_some_and(|keys| !keys.changed.is_empty()) {
                if !self.totals {
                    self.rekey_packed(tables, state, keys.as_ref());
                } else {
                    let mut hour = Hour { table: tables.state(self.cells), written: HashSet::with_hasher(FastHash), doomed: Vec::new() };
                    self.rekey(&mut hour, keys.as_ref(), &[]);
                    hour.settle();
                }
            }
            return Ok(());
        }
        self.stand(tables, state);
        Ok(())
    }

    fn rekey_packed(&mut self, tables: &mut FormTables<'_>, state: &State, keys: Option<&Keys<'_>>) {
        let (Some(_), Some(keys)) = (self.key, keys) else { return };
        let shown = state.table.rows();
        let any_hit = keys.changed.iter().any(|rk| self.ids.contains(&row_id(rk.as_str())));
        if !any_hit {
            return;
        }
        let table = tables.state(self.cells);
        let mut changed: HashSet<&str, FastHash> = HashSet::with_capacity_and_hasher(keys.changed.len(), FastHash);
        changed.extend(keys.changed.iter().map(RowKey::as_str));
        for (at, row) in self.rows.iter().enumerate() {
            if changed.contains(row.key.as_str()) {
                let name_key = keys.keyed.get_bytes(&row.key);
                pack_row_with(&mut self.pack_buf, &row.key, name_key, &self.columns, &shown[at].cells);
                let ordinal = table.born(row.id);
                table.set(ordinal, PACKED_ROW, FileCell::bytes(&self.pack_buf));
            }
        }
    }

    fn update_rows(&mut self, shown: &[widget_data::model::Row], delta: &Changed, ids: &[Key], mut on_remove: impl FnMut(Row)) -> io::Result<Option<bool>> {
        if delta.removed.len() + delta.inserted.len() > 16 && is_strictly_sorted(&delta.removed) && is_strictly_sorted(&delta.inserted) {
            if let Some(&at) = delta.removed.last()
                && at >= self.rows.len()
            {
                return Err(invalid(format!("{}: a removed row {at} is past the rows written", self.decl.name)));
            }
            let mut kept = Vec::with_capacity(self.rows.len() - delta.removed.len());
            let mut rem = delta.removed.iter().copied().peekable();
            for (i, row) in self.rows.drain(..).enumerate() {
                if rem.next_if_eq(&i).is_some() {
                    self.ids.remove(&row.id);
                    on_remove(row);
                } else {
                    kept.push(row);
                }
            }
            let mut merged = Vec::with_capacity(kept.len() + delta.inserted.len());
            let mut kept_iter = kept.into_iter().peekable();
            let mut relabel = false;
            for (&at, &id) in delta.inserted.iter().zip(ids) {
                while merged.len() < at {
                    let Some(row) = kept_iter.next() else {
                        return Err(invalid(format!("{}: an inserted row {at} is past the rows written", self.decl.name)));
                    };
                    merged.push(row);
                }
                if !self.ids.insert(id) {
                    merged.extend(kept_iter);
                    self.rows = merged;
                    self.shared(&format!("row {}", shown[at].key.as_str()), id);
                    return Ok(None);
                }
                let low = merged.last().map_or(0, |before| before.rank);
                let high = kept_iter.peek().map_or(u64::MAX, |after| after.rank);
                let rank = low + (high - low) / 2;
                relabel |= rank == low || rank == high;
                merged.push(Row { key: shown[at].key.clone(), id, rank });
            }
            merged.extend(kept_iter);
            self.rows = merged;
            return Ok(Some(relabel));
        }
        for &at in delta.removed.iter().rev() {
            if at >= self.rows.len() {
                return Err(invalid(format!("{}: a removed row {at} is past the rows written", self.decl.name)));
            }
            let row = self.rows.remove(at);
            self.ids.remove(&row.id);
            on_remove(row);
        }
        let mut relabel = false;
        for (&at, &id) in delta.inserted.iter().zip(ids) {
            if at > self.rows.len() {
                return Err(invalid(format!("{}: an inserted row {at} is past the rows written", self.decl.name)));
            }
            if !self.ids.insert(id) {
                self.shared(&format!("row {}", shown[at].key.as_str()), id);
                return Ok(None);
            }
            let low = at.checked_sub(1).map_or(0, |before| self.rows[before].rank);
            let high = self.rows.get(at).map_or(u64::MAX, |after| after.rank);
            let rank = low + (high - low) / 2;
            relabel |= rank == low || rank == high;
            self.rows.insert(at, Row { key: shown[at].key.clone(), id, rank });
        }
        Ok(Some(relabel))
    }

    fn apply_packed(&mut self, tables: &mut FormTables<'_>, state: &State, delta: &Changed, keys: Option<&Keys<'_>>) -> io::Result<()> {
        let shown = state.table.rows();
        let mut ids = Vec::with_capacity(delta.inserted.len());
        for &at in &delta.inserted {
            let row = shown.get(at).ok_or_else(|| invalid(format!("{}: an inserted row {at} is past the table", self.decl.name)))?;
            ids.push(row_id(row.key.as_str()));
        }
        let mut doomed = Vec::with_capacity(delta.removed.len());
        let Some(relabel) = self.update_rows(shown, delta, &ids, |row| doomed.push(row.id))? else {
            let table = tables.state(self.cells);
            for key in doomed {
                if let Some(ordinal) = table.ordinal(key).filter(|&ordinal| table.is_alive(ordinal)) {
                    table.died(ordinal);
                }
            }
            return Ok(());
        };
        if self.rows.len() != shown.len() {
            return Err(invalid(format!("{}: {} rows written, {} shown", self.decl.name, self.rows.len(), shown.len())));
        }
        let table = tables.state(self.cells);
        if relabel {
            for (row, rank) in self.rows.iter_mut().zip(spread(shown.len())) {
                row.rank = rank;
            }
            for row in &self.rows {
                let ordinal = table.born(row.id);
                table.set(ordinal, PACKED_RANK, FileCell::number(row.rank as i64));
            }
        }
        let mut dirty: Vec<usize> = Vec::with_capacity(delta.inserted.len() + delta.cells.len());
        for &at in &delta.inserted {
            let row = &self.rows[at];
            let ordinal = table.born(row.id);
            if !relabel {
                table.set(ordinal, PACKED_RANK, FileCell::number(row.rank as i64));
            }
            dirty.push(at);
        }
        for &(at, column) in &delta.cells {
            if self.columns.get(column).is_some_and(Option::is_some) && at < self.rows.len() {
                dirty.push(at);
            }
        }
        if let (Some(_), Some(keys)) = (self.key, keys)
            && !keys.changed.is_empty()
            && keys.changed.iter().any(|rk| self.ids.contains(&row_id(rk.as_str())))
        {
            let mut changed: HashSet<&str, FastHash> = HashSet::with_capacity_and_hasher(keys.changed.len(), FastHash);
            changed.extend(keys.changed.iter().map(RowKey::as_str));
            for (at, row) in self.rows.iter().enumerate() {
                if changed.contains(row.key.as_str()) {
                    dirty.push(at);
                }
            }
        }
        dirty.sort_unstable();
        dirty.dedup();
        for at in dirty {
            let row = &self.rows[at];
            let name_key = self.key.and_then(|_| keys.and_then(|k| k.keyed.get_bytes(&row.key)));
            pack_row_with(&mut self.pack_buf, &row.key, name_key, &self.columns, &shown[at].cells);
            let ordinal = table.born(row.id);
            table.set(ordinal, PACKED_ROW, FileCell::bytes(&self.pack_buf));
        }
        for key in doomed {
            if !self.ids.contains(&key)
                && let Some(ordinal) = table.ordinal(key).filter(|&ordinal| table.is_alive(ordinal))
            {
                table.died(ordinal);
            }
        }
        Ok(())
    }

    fn apply(&mut self, tables: &mut FormTables<'_>, state: &State, delta: &Changed, keys: Option<&Keys<'_>>) -> io::Result<()> {
        if !self.totals {
            return self.apply_packed(tables, state, delta, keys);
        }
        let shown = state.table.rows();
        let mut ids = Vec::with_capacity(delta.inserted.len());
        for &at in &delta.inserted {
            let row = shown.get(at).ok_or_else(|| invalid(format!("{}: an inserted row {at} is past the table", self.decl.name)))?;
            ids.push(row_id(row.key.as_str()));
        }
        let mut removed_rows = Vec::with_capacity(delta.removed.len());
        let relabel = self.update_rows(shown, delta, &ids, |row| removed_rows.push(row))?;
        let mut hour = Hour { table: tables.state(self.cells), written: HashSet::with_hasher(FastHash), doomed: Vec::new() };
        for row in &removed_rows {
            hour.kill_row(row, &self.columns, self.key);
        }
        let Some(relabel) = relabel else {
            hour.settle();
            return Ok(());
        };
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

    fn ranks(&self, shown: &[widget_data::model::Row], fresh: bool) -> Vec<u64> {
        if fresh {
            return spread(shown.len()).collect();
        }
        let held: std::collections::HashMap<Key, u64, FastHash> = self.rows.iter().map(|row| (row.id, row.rank)).collect();
        let kept: Vec<Option<u64>> = shown.iter().map(|row| held.get(&row_id(row.key.as_str())).copied()).collect();
        let mut next = vec![u64::MAX; shown.len() + 1];
        for at in (0..shown.len()).rev() {
            next[at] = kept[at].unwrap_or(next[at + 1]);
        }
        let mut ranks = Vec::with_capacity(shown.len());
        let mut low = 0;
        for (at, rank) in kept.iter().enumerate() {
            let rank = match *rank {
                Some(rank) if rank > low => rank,
                Some(_) => return spread(shown.len()).collect(),
                None => {
                    let high = next[at + 1];
                    let rank = low + high.saturating_sub(low) / 2;
                    if rank == low {
                        return spread(shown.len()).collect();
                    }
                    rank
                }
            };
            ranks.push(rank);
            low = rank;
        }
        ranks
    }

    pub(crate) fn whole(&mut self, tables: &mut FormTables<'_>, state: &State, keys: Option<&Keys<'_>>, labels: &Labels<'_>, fresh: bool) -> io::Result<()> {
        let columns = self.column_ids(state);
        let shown = state.table.rows();
        let ranks = self.ranks(shown, fresh);
        self.write_attrs(tables, state, Some(labels), true, true);
        if !self.totals {
            let old_ids: Vec<Key> = self.rows.iter().map(|row| row.id).collect();
            self.columns = columns;
            self.ids.clear();
            let mut rows = Vec::with_capacity(shown.len());
            for (row, &rank) in shown.iter().zip(&ranks) {
                let id = row_id(row.key.as_str());
                if !self.ids.insert(id) {
                    self.shared(&format!("row {}", row.key.as_str()), id);
                }
                rows.push(Row { key: row.key.clone(), id, rank });
            }
            self.rows = rows;
            let table = tables.state(self.cells);
            for id in old_ids {
                if (self.fault.is_some() || !self.ids.contains(&id))
                    && let Some(ordinal) = table.ordinal(id).filter(|&ordinal| table.is_alive(ordinal))
                {
                    table.died(ordinal);
                }
            }
            if self.fault.is_none() {
                for (row, cells) in self.rows.iter().zip(shown) {
                    let name_key = self.key.and_then(|_| keys.and_then(|k| k.keyed.get_bytes(&row.key)));
                    pack_row_with(&mut self.pack_buf, &row.key, name_key, &self.columns, &cells.cells);
                    let ordinal = table.born(row.id);
                    table.set(ordinal, PACKED_RANK, FileCell::number(row.rank as i64));
                    table.set(ordinal, PACKED_ROW, FileCell::bytes(&self.pack_buf));
                }
            }
            return Ok(());
        }
        let mut hour = Hour { table: tables.state(self.cells), written: HashSet::with_hasher(FastHash), doomed: Vec::new() };
        for row in &self.rows {
            hour.kill_row(row, &self.columns, self.key);
        }
        self.columns = columns;
        self.ids.clear();
        let mut rows = Vec::with_capacity(shown.len());
        for (row, &rank) in shown.iter().zip(&ranks) {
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

    pub(crate) fn save(&self, w: &mut widget_data::model::Writer) {
        crate::save::chain(w, &self.columns, &self.rows);
    }

    pub(crate) fn load(&mut self, r: &mut widget_data::model::Reader<'_>) -> Result<(), widget_data::model::CodecError> {
        let (columns, rows) = crate::save::chain_of(r)?;
        self.columns = columns;
        self.ids = rows.iter().map(|row| row.id).collect();
        self.rows = rows;
        Ok(())
    }
}