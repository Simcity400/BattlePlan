use std::collections::HashSet;
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::sync::Arc;

use dataset::keyed::{Keyed, NameKey};
use dataset::{Changed, Descriptor, ShownView};
use recording_format::forms::{total_number, total_status};
use recording_format::{Cell as FileCell, Key, Standing, StateTable};
use recording_writer::FormTables;
use widget_data::model::{Cell, Column, RowKey};

use crate::cells;
use crate::decl::{Decl, kept};

#[derive(Clone, Default)]
pub struct FastHash;

pub struct FastHasher(u64);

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
pub(crate) const PACKED_RANK: u16 = 0;
pub(crate) const PACKED_ROW: u16 = 1;
pub(crate) const ATTR_COLUMNS: u16 = 0;
pub(crate) const ATTR_MISSING: u16 = 1;
pub(crate) const ATTR_POPULATION: u16 = 2;
pub(crate) const ATTR_LABELS: u16 = 3;
pub(crate) const ATTR_IN_PART: u16 = 4;
pub(crate) const ATTR_KEY: Key = 0;

fn hashed(text: &str) -> [u8; 32] {
    *blake3::hash(text.as_bytes()).as_bytes()
}

pub fn row_id(key: &str) -> Key {
    dataset::chain_row_id(key)
}

pub(crate) fn column_id(key: &str) -> u32 {
    let hash = hashed(key);
    u32::from_le_bytes(hash[16..20].try_into().expect("four bytes")).max(NAME + 1)
}

pub(crate) fn cell_key(row: Key, column: u32) -> Key {
    row | Key::from(column)
}

pub fn row_of(key: Key) -> Key {
    key & !Key::from(u32::MAX)
}

pub fn column_of(key: Key) -> u32 {
    key as u32
}

pub(crate) fn rank_status() -> [u8; 2] {
    [cells::NUMBER, 1]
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
    word_buf: Vec<u8>,
}

impl Hour<'_> {
    fn cell(&mut self, row: Key, column: u32, cell: &Cell) {
        let key = cell_key(row, column);
        if !self.doomed.is_empty() {
            self.written.insert(key);
        }
        let ordinal = self.table.born(key);
        match cells::split_into(cell, &mut self.word_buf) {
            Some((number, status)) => {
                self.table.set(ordinal, total_number(0), FileCell::number(number));
                self.table.set(ordinal, total_status(0), FileCell::bytes(status));
            }
            None => {
                cells::word_into(cell, &mut self.word_buf);
                self.table.set(ordinal, total_status(0), FileCell::bytes(&self.word_buf));
            }
        }
    }

    fn name(&mut self, id: Key, key: &str) {
        self.cell(id, NAME, &Cell::Key(RowKey::new(key)));
    }

    fn name_key_bytes(&mut self, row: Key, column: u32, bytes: &[u8]) {
        let key_cell = cell_key(row, column);
        if !self.doomed.is_empty() {
            self.written.insert(key_cell);
        }
        let ordinal = self.table.born(key_cell);
        self.table.set(ordinal, total_status(0), FileCell::bytes(bytes));
    }

    fn rank(&mut self, id: Key, rank: u64) {
        let key = cell_key(id, ROW);
        if !self.doomed.is_empty() {
            self.written.insert(key);
        }
        let ordinal = self.table.born(key);
        let rank = rank as i64;
        self.table.set(ordinal, total_number(0), FileCell::number(rank));
        self.table.set(ordinal, total_status(0), FileCell::bytes(&rank_status()));
    }

    fn kill_row(&mut self, id: Key, columns: &[Option<u32>], key: Option<u32>) {
        self.doomed.push(cell_key(id, ROW));
        self.doomed.push(cell_key(id, NAME));
        self.doomed.extend(columns.iter().flatten().chain(&key).map(|&column| cell_key(id, column)));
    }

    fn settle(self, written_out: &mut HashSet<Key, FastHash>, doomed_out: &mut Vec<Key>, word_out: &mut Vec<u8>) {
        for &key in &self.doomed {
            if self.written.contains(&key) {
                continue;
            }
            if let Some(ordinal) = self.table.ordinal(key).filter(|&ordinal| self.table.is_alive(ordinal)) {
                self.table.died(ordinal);
            }
        }
        *written_out = self.written;
        written_out.clear();
        *doomed_out = self.doomed;
        doomed_out.clear();
        *word_out = self.word_buf;
        word_out.clear();
    }
}

pub(crate) fn pack_row_with(out: &mut Vec<u8>, key: &str, name_key_bytes: Option<&[u8]>, columns: &[Option<u32>], cells: &[Cell]) {
    use widget_data::Codec as _;
    out.clear();
    let mut w = widget_data::model::Writer { bytes: std::mem::take(out) };
    w.str(key);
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

pub enum RawNameKey {
    Inline { buf: [u8; 32], len: u8 },
    Heap(Box<[u8]>),
}

impl RawNameKey {
    #[inline]
    pub(crate) fn from_slice(bytes: &[u8]) -> Self {
        if bytes.len() <= 32 {
            let mut buf = [0u8; 32];
            buf[..bytes.len()].copy_from_slice(bytes);
            Self::Inline { buf, len: bytes.len() as u8 }
        } else {
            Self::Heap(bytes.into())
        }
    }
}

impl std::ops::Deref for RawNameKey {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &[u8] {
        match self {
            Self::Inline { buf, len } => &buf[..usize::from(*len)],
            Self::Heap(boxed) => boxed,
        }
    }
}

pub(crate) fn unpack_row_raw(bytes: &[u8], kept_columns: &[usize], width: usize) -> Result<(RowKey, Vec<Cell>, Option<RawNameKey>), widget_data::model::CodecError> {
    use widget_data::Codec as _;
    let mut r = widget_data::model::Reader::new(bytes);
    let key = RowKey::from(&*r.str()?);
    let name_key = r.opt(|r| {
        let len = r.usize()?;
        Ok(RawNameKey::from_slice(r.raw(len)?))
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

pub struct ChainWriter {
    cells: u32,
    attrs: u32,
    totals: bool,
    descriptor: &'static Descriptor,
    decl: &'static Decl,
    columns: Vec<Option<u32>>,
    key: Option<u32>,
    row_ranks: Vec<u64>,
    row_ids: Vec<Key>,
    fault: Option<String>,
    delta: Changed,
    pack_buf: Vec<u8>,
    cell_buf: Vec<Cell>,
    written_buf: HashSet<Key, FastHash>,
    doomed_buf: Vec<Key>,
}

pub(crate) type Labels<'f> = dyn Fn() -> Vec<(Arc<str>, NameKey)> + 'f;

pub(crate) struct Keys<'k> {
    pub(crate) keyed: &'k Keyed,
    pub(crate) changed: &'k [RowKey],
}

impl ChainWriter {
    pub(crate) fn new(cells: u32, attrs: u32, totals: bool, descriptor: &'static Descriptor, decl: &'static Decl) -> ChainWriter {
        let key = crate::named::naming_of(decl.name).and_then(crate::named::Naming::key).map(column_id);
        ChainWriter { cells, attrs, totals, descriptor, decl, columns: Vec::new(), key, row_ranks: Vec::new(), row_ids: Vec::new(), fault: None, delta: Changed::default(), pack_buf: Vec::new(), cell_buf: Vec::new(), written_buf: HashSet::with_hasher(FastHash), doomed_buf: Vec::new() }
    }

    fn cached_row_id(&self, state: &ShownView<'_>, at: usize) -> Option<Key> {
        if let Some(&id) = self.row_ids.get(at)
            && id != 0
        {
            return Some(id);
        }
        state.row_key_str(at).map(|rkey| row_id(&rkey))
    }

    fn rekey(&self, hour: &mut Hour<'_>, state: &ShownView<'_>, keys: Option<&Keys<'_>>, born: &[usize]) {
        let (Some(column), Some(keys)) = (self.key, keys) else { return };
        for &at in born {
            let Some(rkey) = state.row_key_str(at) else { continue };
            if let Some(bytes) = keys.keyed.get_bytes_str(&rkey) {
                hour.name_key_bytes(row_id(&rkey), column, bytes.as_ref());
            }
        }
        for row in keys.changed {
            let id = row_id(row.as_str());
            let alive = hour.table.ordinal(cell_key(id, ROW)).is_some_and(|o| hour.table.is_alive(o));
            if let (true, Some(bytes)) = (alive, keys.keyed.get_bytes(row)) {
                hour.name_key_bytes(id, column, bytes.as_ref());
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

    fn column_ids(&mut self, state: &ShownView<'_>) -> Vec<Option<u32>> {
        let columns = state.columns();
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

    fn write_attrs(&self, tables: &mut FormTables<'_>, state: &ShownView<'_>, columns: Option<&Labels<'_>>, missing: bool, population: bool) {
        let reason = state.missing().map(|why| (tables.intern(why), why.in_part()));
        let table = tables.state(self.attrs);
        let ordinal = table.born(ATTR_KEY);
        if let Some(labels) = columns {
            let labels = labels();
            let stored: Vec<Column> = state.columns().iter().map(|column| if labels.iter().any(|(key, _)| *key == column.key) { Column { label: Arc::from(""), ..column.clone() } } else { column.clone() }).collect();
            table.set(ordinal, ATTR_COLUMNS, FileCell::bytes(&cells::columns(&stored)));
            table.set(ordinal, ATTR_LABELS, FileCell::bytes(&crate::named::labels_bytes(&labels)));
        }
        if missing {
            match reason {
                Some((reason, part)) => {
                    table.set(ordinal, ATTR_MISSING, FileCell::Missing(reason));
                    table.set(ordinal, ATTR_IN_PART, FileCell::number(i64::from(part)));
                }
                None => {
                    table.set(ordinal, ATTR_MISSING, FileCell::bytes(&[]));
                    table.set(ordinal, ATTR_IN_PART, FileCell::number(0));
                }
            }
        }
        if population {
            table.set(ordinal, ATTR_POPULATION, FileCell::bytes(&cells::population(state.population())));
        }
    }

    fn stand(&self, tables: &mut FormTables<'_>, state: &ShownView<'_>) {
        let standing = match state.missing() {
            Some(why) if state.is_empty() => Standing::NotRecorded(tables.intern(why)),
            _ => Standing::Complete,
        };
        tables.state(self.cells).standing(standing);
    }

    pub(crate) fn hour(&mut self, tables: &mut FormTables<'_>, state: ShownView<'_>, keys: Option<Keys<'_>>, labels: &Labels<'_>, changed: bool, first: bool) -> io::Result<()> {
        if first {
            self.whole(tables, &state, keys.as_ref(), labels, true)?;
        } else if changed {
            if self.delta.reset {
                self.whole(tables, &state, keys.as_ref(), labels, false)?;
            } else {
                let delta = std::mem::take(&mut self.delta);
                self.write_attrs(tables, &state, None, delta.missing, delta.population);
                let result = self.apply(tables, &state, &delta, keys.as_ref());
                self.delta = delta;
                result?;
            }
        } else {
            if self.fault.is_none() && keys.as_ref().is_some_and(|keys| !keys.changed.is_empty()) {
                if !self.totals {
                    self.rekey_packed(tables, &state, keys.as_ref());
                } else {
                    self.written_buf.clear();
                    self.doomed_buf.clear();
                    let mut hour = Hour { table: tables.state(self.cells), written: std::mem::take(&mut self.written_buf), doomed: std::mem::take(&mut self.doomed_buf), word_buf: std::mem::take(&mut self.pack_buf) };
                    self.rekey(&mut hour, &state, keys.as_ref(), &[]);
                    hour.settle(&mut self.written_buf, &mut self.doomed_buf, &mut self.pack_buf);
                }
            }
            return Ok(());
        }
        self.stand(tables, &state);
        Ok(())
    }

    fn rekey_packed(&mut self, tables: &mut FormTables<'_>, state: &ShownView<'_>, keys: Option<&Keys<'_>>) {
        let (Some(_), Some(keys)) = (self.key, keys) else { return };
        let table = tables.state(self.cells);
        let mut live_ids: HashSet<Key, FastHash> = HashSet::with_hasher(FastHash);
        for rk in keys.changed {
            let id = row_id(rk.as_str());
            if table.ordinal(id).is_some_and(|o| table.is_alive(o)) {
                live_ids.insert(id);
            }
        }
        if live_ids.is_empty() {
            return;
        }
        if self.row_ids.len() == state.len() {
            let mut matched = Vec::with_capacity(live_ids.len());
            for (at, &id) in self.row_ids.iter().enumerate() {
                if live_ids.contains(&id) {
                    matched.push((at, id));
                }
            }
            for (at, id) in matched {
                if let Some(rkey) = state.row_key_str(at) {
                    let name_key = keys.keyed.get_bytes_str(&rkey);
                    state.with_cells(at, &mut self.cell_buf, |cells| {
                        pack_row_with(&mut self.pack_buf, &rkey, name_key.as_deref(), &self.columns, cells);
                    });
                    let ordinal = table.born(id);
                    table.set(ordinal, PACKED_ROW, FileCell::bytes(&self.pack_buf));
                }
            }
            return;
        }
        let mut changed: HashSet<&str, FastHash> = HashSet::with_capacity_and_hasher(keys.changed.len(), FastHash);
        changed.extend(keys.changed.iter().map(RowKey::as_str));
        state.for_each_row(|_at, rkey, cells| {
            if changed.contains(rkey) {
                let id = row_id(rkey);
                let name_key = keys.keyed.get_bytes_str(rkey);
                pack_row_with(&mut self.pack_buf, rkey, name_key.as_deref(), &self.columns, cells);
                let ordinal = table.born(id);
                table.set(ordinal, PACKED_ROW, FileCell::bytes(&self.pack_buf));
            }
        });
    }

    fn update_rows(
        &mut self,
        state: &ShownView<'_>,
        delta: &Changed,
        ids: &[Key],
        mut is_live: impl FnMut(Key) -> bool,
        mut on_remove: impl FnMut(Key),
    ) -> io::Result<Option<(bool, HashSet<Key, FastHash>)>> {
        if delta.removed.len() != delta.removed_row_ids.len() {
            return Err(invalid(format!("{}: removed row ids count differs from removed rows", self.decl.name)));
        }
        let mut removed_set: HashSet<Key, FastHash> = if !delta.removed.is_empty() && !delta.inserted.is_empty() {
            HashSet::with_capacity_and_hasher(delta.removed.len(), FastHash)
        } else {
            HashSet::with_hasher(FastHash)
        };
        let mut inserted_set: HashSet<Key, FastHash> = if !delta.inserted.is_empty() {
            HashSet::with_capacity_and_hasher(delta.inserted.len(), FastHash)
        } else {
            HashSet::with_hasher(FastHash)
        };
        let track_ids = self.row_ids.len() == self.row_ranks.len();
        if delta.removed.len() + delta.inserted.len() > 16 && is_strictly_sorted(&delta.removed) && is_strictly_sorted(&delta.inserted) {
            if let Some(&at) = delta.removed.last()
                && at >= self.row_ranks.len()
            {
                return Err(invalid(format!("{}: a removed row {at} is past the rows written", self.decl.name)));
            }
            let keep_cap = self.row_ranks.len() - delta.removed.len();
            let mut kept_ranks = Vec::with_capacity(keep_cap);
            let mut kept_ids = if track_ids { Vec::with_capacity(keep_cap) } else { Vec::new() };
            let mut old_ids = std::mem::take(&mut self.row_ids).into_iter();
            let mut rem = delta.removed.iter().copied().zip(delta.removed_row_ids.iter().copied()).peekable();
            for (i, rank) in self.row_ranks.drain(..).enumerate() {
                let old_id = old_ids.next();
                if let Some((_, id)) = rem.next_if(|&(r, _)| r == i) {
                    if !delta.inserted.is_empty() {
                        removed_set.insert(id);
                    }
                    on_remove(id);
                } else {
                    kept_ranks.push(rank);
                    if track_ids {
                        kept_ids.push(old_id.unwrap_or(0));
                    }
                }
            }
            let merged_cap = kept_ranks.len() + delta.inserted.len();
            let mut merged_ranks = Vec::with_capacity(merged_cap);
            let mut merged_ids = if track_ids { Vec::with_capacity(merged_cap) } else { Vec::new() };
            let mut kept_iter = kept_ranks.into_iter().peekable();
            let mut kept_id_iter = kept_ids.into_iter();
            let mut relabel = false;
            for (&at, &id) in delta.inserted.iter().zip(ids) {
                while merged_ranks.len() < at {
                    let Some(krank) = kept_iter.next() else {
                        return Err(invalid(format!("{}: an inserted row {at} is past the rows written", self.decl.name)));
                    };
                    merged_ranks.push(krank);
                    if track_ids {
                        merged_ids.push(kept_id_iter.next().unwrap_or(0));
                    }
                }
                let rkey = state.row_key_str(at).expect("inserted row key");
                if (is_live(id) && !removed_set.contains(&id)) || !inserted_set.insert(id) {
                    merged_ranks.extend(kept_iter);
                    self.row_ranks = merged_ranks;
                    if track_ids {
                        merged_ids.extend(kept_id_iter);
                        self.row_ids = merged_ids;
                    }
                    self.shared(&format!("row {rkey}"), id);
                    return Ok(None);
                }
                let low = merged_ranks.last().copied().unwrap_or(0);
                let high = kept_iter.peek().copied().unwrap_or(u64::MAX);
                let rank = low + (high - low) / 2;
                relabel |= rank == low || rank == high;
                merged_ranks.push(rank);
                if track_ids {
                    merged_ids.push(id);
                }
            }
            merged_ranks.extend(kept_iter);
            self.row_ranks = merged_ranks;
            if track_ids {
                merged_ids.extend(kept_id_iter);
                self.row_ids = merged_ids;
            }
            return Ok(Some((relabel, inserted_set)));
        }
        if !track_ids {
            self.row_ids.clear();
        }
        for (&at, &id) in delta.removed.iter().rev().zip(delta.removed_row_ids.iter().rev()) {
            if at >= self.row_ranks.len() {
                return Err(invalid(format!("{}: a removed row {at} is past the rows written", self.decl.name)));
            }
            self.row_ranks.remove(at);
            if track_ids {
                self.row_ids.remove(at);
            }
            if !delta.inserted.is_empty() {
                removed_set.insert(id);
            }
            on_remove(id);
        }
        let mut relabel = false;
        for (&at, &id) in delta.inserted.iter().zip(ids) {
            if at > self.row_ranks.len() {
                return Err(invalid(format!("{}: an inserted row {at} is past the rows written", self.decl.name)));
            }
            let rkey = state.row_key_str(at).expect("inserted row key");
            if (is_live(id) && !removed_set.contains(&id)) || !inserted_set.insert(id) {
                self.shared(&format!("row {rkey}"), id);
                return Ok(None);
            }
            let low = at.checked_sub(1).map_or(0, |before| self.row_ranks[before]);
            let high = self.row_ranks.get(at).copied().unwrap_or(u64::MAX);
            let rank = low + (high - low) / 2;
            relabel |= rank == low || rank == high;
            self.row_ranks.insert(at, rank);
            if track_ids {
                self.row_ids.insert(at, id);
            }
        }
        Ok(Some((relabel, inserted_set)))
    }

    fn apply_packed(&mut self, tables: &mut FormTables<'_>, state: &ShownView<'_>, delta: &Changed, keys: Option<&Keys<'_>>) -> io::Result<()> {
        let mut ids = Vec::with_capacity(delta.inserted.len());
        for &at in &delta.inserted {
            let rkey = state.row_key_str(at).ok_or_else(|| invalid(format!("{}: an inserted row {at} is past the table", self.decl.name)))?;
            ids.push(row_id(&rkey));
        }
        let table = tables.state(self.cells);
        let mut doomed = Vec::with_capacity(delta.removed.len());
        let Some((relabel, inserted_set)) = self.update_rows(
            state,
            delta,
            &ids,
            |id| table.ordinal(id).is_some_and(|o| table.is_alive(o)),
            |id| doomed.push(id),
        )? else {
            for key in doomed {
                if let Some(ordinal) = table.ordinal(key).filter(|&ordinal| table.is_alive(ordinal)) {
                    table.died(ordinal);
                }
            }
            return Ok(());
        };
        if self.row_ranks.len() != state.len() {
            return Err(invalid(format!("{}: {} rows written, {} shown", self.decl.name, self.row_ranks.len(), state.len())));
        }
        if relabel {
            for (at, (rank_slot, rank)) in self.row_ranks.iter_mut().zip(spread(state.len())).enumerate() {
                *rank_slot = rank;
                let rkey = state.row_key_str(at).expect("relabel row key");
                let id = row_id(&rkey);
                let ordinal = table.born_for_fill(id);
                table.set(ordinal, PACKED_RANK, FileCell::number(rank as i64));
            }
        }
        let mut dirty: Vec<usize> = Vec::with_capacity(delta.inserted.len() + delta.cells.len());
        for (&at, &id) in delta.inserted.iter().zip(&ids) {
            if !relabel {
                let rank = self.row_ranks[at];
                let ordinal = table.born_for_fill(id);
                table.set(ordinal, PACKED_RANK, FileCell::number(rank as i64));
            }
            dirty.push(at);
        }
        for &(at, column) in &delta.cells {
            if self.columns.get(column).is_some_and(Option::is_some) && at < self.row_ranks.len() {
                dirty.push(at);
            }
        }
        if let (Some(_), Some(keys)) = (self.key, keys)
            && !keys.changed.is_empty()
        {
            let mut extra_ids: HashSet<Key, FastHash> = HashSet::with_hasher(FastHash);
            let mut cell_dirty_ids: Option<HashSet<Key, FastHash>> = None;
            for rk in keys.changed {
                let id = row_id(rk.as_str());
                if inserted_set.contains(&id) {
                    continue;
                }
                if !table.ordinal(id).is_some_and(|o| table.is_alive(o)) {
                    continue;
                }
                let already = cell_dirty_ids.get_or_insert_with(|| {
                    let mut set = HashSet::with_capacity_and_hasher(dirty.len(), FastHash);
                    for &at in &dirty {
                        if let Some(existing_id) = self.row_ids.get(at).copied().filter(|&x| x != 0) {
                            set.insert(existing_id);
                        } else if let Some(rkey) = state.row_key_str(at) {
                            set.insert(row_id(&rkey));
                        }
                    }
                    set
                });
                if !already.contains(&id) {
                    extra_ids.insert(id);
                }
            }
            if !extra_ids.is_empty() {
                if self.row_ids.len() == self.row_ranks.len() {
                    for (at, &id) in self.row_ids.iter().enumerate() {
                        if extra_ids.contains(&id) {
                            dirty.push(at);
                        }
                    }
                } else {
                    state.for_each_row(|at, rkey, _| {
                        if at < self.row_ranks.len() && extra_ids.contains(&row_id(rkey)) {
                            dirty.push(at);
                        }
                    });
                }
            }
        }
        dirty.sort_unstable();
        dirty.dedup();
        for at in dirty {
            let rkey = state.row_key_str(at).expect("dirty row key");
            let id = self.row_ids.get(at).copied().filter(|&id| id != 0).unwrap_or_else(|| row_id(&rkey));
            let name_key = self.key.and_then(|_| keys.and_then(|k| k.keyed.get_bytes_str(&rkey)));
            state.with_cells(at, &mut self.cell_buf, |cells| {
                pack_row_with(&mut self.pack_buf, &rkey, name_key.as_deref(), &self.columns, cells);
            });
            let ordinal = table.born(id);
            table.set(ordinal, PACKED_ROW, FileCell::bytes(&self.pack_buf));
        }
        for key in doomed {
            if !inserted_set.contains(&key)
                && let Some(ordinal) = table.ordinal(key).filter(|&ordinal| table.is_alive(ordinal))
            {
                table.died(ordinal);
            }
        }
        Ok(())
    }

    fn apply(&mut self, tables: &mut FormTables<'_>, state: &ShownView<'_>, delta: &Changed, keys: Option<&Keys<'_>>) -> io::Result<()> {
        if !self.totals {
            return self.apply_packed(tables, state, delta, keys);
        }
        let mut ids = Vec::with_capacity(delta.inserted.len());
        for &at in &delta.inserted {
            let rkey = state.row_key_str(at).ok_or_else(|| invalid(format!("{}: an inserted row {at} is past the table", self.decl.name)))?;
            ids.push(row_id(&rkey));
        }
        let table = tables.state(self.cells);
        let mut removed_ids = Vec::with_capacity(delta.removed.len());
        let updated = self.update_rows(
            state,
            delta,
            &ids,
            |id| table.ordinal(cell_key(id, ROW)).is_some_and(|o| table.is_alive(o)),
            |id| removed_ids.push(id),
        )?;
        self.written_buf.clear();
        self.doomed_buf.clear();
        let mut hour = Hour { table, written: std::mem::take(&mut self.written_buf), doomed: std::mem::take(&mut self.doomed_buf), word_buf: std::mem::take(&mut self.pack_buf) };
        for &id in &removed_ids {
            hour.kill_row(id, &self.columns, self.key);
        }
        let Some((relabel, _)) = updated else {
            hour.settle(&mut self.written_buf, &mut self.doomed_buf, &mut self.pack_buf);
            return Ok(());
        };
        if self.row_ranks.len() != state.len() {
            return Err(invalid(format!("{}: {} rows written, {} shown", self.decl.name, self.row_ranks.len(), state.len())));
        }
        if relabel {
            for (at, (rank_slot, rank)) in self.row_ranks.iter_mut().zip(spread(state.len())).enumerate() {
                *rank_slot = rank;
                let rkey = state.row_key_str(at).expect("relabel row key");
                let id = row_id(&rkey);
                hour.rank(id, rank);
            }
        }
        for (&at, &id) in delta.inserted.iter().zip(&ids) {
            let rank = self.row_ranks[at];
            if !relabel {
                hour.rank(id, rank);
            }
            let rkey = state.row_key_str(at).expect("inserted row key");
            hour.name(id, &rkey);
            state.with_cells(at, &mut self.cell_buf, |cells| {
                for (column, col_id) in self.columns.iter().enumerate() {
                    if let Some(col_id) = col_id {
                        hour.cell(id, *col_id, &cells[column]);
                    }
                }
            });
        }
        let mut decoded_at: Option<usize> = None;
        let mut cached_id: Option<(usize, Key)> = None;
        for &(at, column) in &delta.cells {
            if at >= self.row_ranks.len() {
                continue;
            }
            let Some(Some(col_id)) = self.columns.get(column) else { continue };
            let id = match cached_id {
                Some((prev, id)) if prev == at => id,
                _ => {
                    let Some(id) = self.cached_row_id(state, at) else { continue };
                    cached_id = Some((at, id));
                    id
                }
            };
            if let Some(cell) = state.direct_cell(at, column) {
                hour.cell(id, *col_id, cell);
            } else {
                if decoded_at != Some(at) {
                    state.row_cells_cloned(at, &mut self.cell_buf);
                    decoded_at = Some(at);
                }
                hour.cell(id, *col_id, &self.cell_buf[column]);
            }
        }
        self.rekey(&mut hour, state, keys, &delta.inserted);
        hour.settle(&mut self.written_buf, &mut self.doomed_buf, &mut self.pack_buf);
        Ok(())
    }

    fn ranks(&self, state: &ShownView<'_>, fresh: bool) -> Vec<u64> {
        let n = state.len();
        if fresh {
            return spread(n).collect();
        }
        let held: std::collections::HashMap<Key, u64, FastHash> = self.row_ids.iter().copied().zip(self.row_ranks.iter().copied()).collect();
        let mut kept = Vec::with_capacity(n);
        state.for_each_key(|rkey| {
            kept.push(held.get(&row_id(rkey)).copied());
        });
        let mut next = vec![u64::MAX; n + 1];
        for at in (0..n).rev() {
            next[at] = kept[at].unwrap_or(next[at + 1]);
        }
        let mut ranks = Vec::with_capacity(n);
        let mut low = 0;
        for (at, rank) in kept.iter().enumerate() {
            let rank = match *rank {
                Some(rank) if rank > low => rank,
                Some(_) => return spread(n).collect(),
                None => {
                    let high = next[at + 1];
                    let rank = low + high.saturating_sub(low) / 2;
                    if rank == low {
                        return spread(n).collect();
                    }
                    rank
                }
            };
            ranks.push(rank);
            low = rank;
        }
        ranks
    }

    pub(crate) fn whole(&mut self, tables: &mut FormTables<'_>, state: &ShownView<'_>, keys: Option<&Keys<'_>>, labels: &Labels<'_>, fresh: bool) -> io::Result<()> {
        let columns = self.column_ids(state);
        let row_count = state.len();
        let ranks = self.ranks(state, fresh);
        self.write_attrs(tables, state, Some(labels), true, true);
        if !self.totals {
            self.columns = columns;
            let mut seen: HashSet<Key, FastHash> = HashSet::with_capacity_and_hasher(row_count, FastHash);
            let mut row_ids = Vec::with_capacity(row_count);
            let mut row_ranks = Vec::with_capacity(row_count);
            state.for_each_row(|at, rkey, _cells| {
                let rank = ranks[at];
                let id = row_id(rkey);
                if !seen.insert(id) {
                    self.shared(&format!("row {rkey}"), id);
                }
                row_ids.push(id);
                row_ranks.push(rank);
            });
            self.row_ranks = row_ranks;
            self.row_ids = row_ids;
            let table = tables.state(self.cells);
            let existing = table.keys() as u32;
            for ordinal in 0..existing {
                if table.is_alive(ordinal)
                    && let Some(id) = table.key(ordinal)
                    && (self.fault.is_some() || !seen.contains(&id))
                {
                    table.died(ordinal);
                }
            }
            drop(seen);
            if self.fault.is_none() {
                state.for_each_row(|at, rkey, cells| {
                    let id = self.row_ids[at];
                    let rank = self.row_ranks[at];
                    let name_key = self.key.and_then(|_| keys.and_then(|k| k.keyed.get_bytes_str(rkey)));
                    pack_row_with(&mut self.pack_buf, rkey, name_key.as_deref(), &self.columns, cells);
                    let ordinal = table.born_for_fill(id);
                    table.set(ordinal, PACKED_RANK, FileCell::number(rank as i64));
                    table.set(ordinal, PACKED_ROW, FileCell::bytes(&self.pack_buf));
                });
            }
            return Ok(());
        }
        self.written_buf.clear();
        self.doomed_buf.clear();
        let mut hour = Hour { table: tables.state(self.cells), written: std::mem::take(&mut self.written_buf), doomed: std::mem::take(&mut self.doomed_buf), word_buf: std::mem::take(&mut self.pack_buf) };
        let existing = hour.table.keys() as u32;
        for ordinal in 0..existing {
            if hour.table.is_alive(ordinal)
                && let Some(key) = hour.table.key(ordinal)
            {
                hour.doomed.push(key);
            }
        }
        self.columns = columns;
        let mut seen: HashSet<Key, FastHash> = HashSet::with_capacity_and_hasher(row_count, FastHash);
        let mut row_ids = Vec::with_capacity(row_count);
        let mut row_ranks = Vec::with_capacity(row_count);
        state.for_each_row(|at, rkey, _cells| {
            let rank = ranks[at];
            let id = row_id(rkey);
            if !seen.insert(id) {
                self.shared(&format!("row {rkey}"), id);
            }
            row_ids.push(id);
            row_ranks.push(rank);
        });
        drop(seen);
        self.row_ranks = row_ranks;
        self.row_ids = row_ids;
        if self.fault.is_none() {
            state.for_each_row(|at, rkey, cells| {
                let id = self.row_ids[at];
                let rank = self.row_ranks[at];
                hour.rank(id, rank);
                hour.name(id, rkey);
                for (column, col_id) in self.columns.iter().enumerate() {
                    if let Some(col_id) = col_id {
                        hour.cell(id, *col_id, &cells[column]);
                    }
                }
                if let (Some(column), Some(keys)) = (self.key, keys)
                    && let Some(bytes) = keys.keyed.get_bytes_str(rkey)
                {
                    hour.name_key_bytes(id, column, bytes.as_ref());
                }
            });
        }
        hour.settle(&mut self.written_buf, &mut self.doomed_buf, &mut self.pack_buf);
        Ok(())
    }

    pub(crate) fn save(&self, w: &mut widget_data::model::Writer) {
        crate::save::chain(w, &self.columns, &self.row_ids, &self.row_ranks);
    }

    pub(crate) fn load(&mut self, r: &mut widget_data::model::Reader<'_>) -> Result<(), widget_data::model::CodecError> {
        let (columns, row_ids, row_ranks) = crate::save::chain_of(r)?;
        self.columns = columns;
        self.row_ids = row_ids;
        self.row_ranks = row_ranks;
        Ok(())
    }
}
