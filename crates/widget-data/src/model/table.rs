use foldhash::fast::FixedState;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};

type KeyIndex = HashMap<RowKey, usize, FixedState>;

use crate::format::Format;
use crate::model::{DeltaError, Model};
use crate::model::cell::{Cell, Paint, RowKey};
use crate::model::codec::{Codec, CodecError, Reader, Writer};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Column {
    pub key: Arc<str>,
    pub label: Arc<str>,
    pub format: Format,
    pub paint: Option<Paint>,
}

impl Column {
    pub fn new(key: impl Into<Arc<str>>, label: impl Into<Arc<str>>) -> Self {
        Self { key: key.into(), label: label.into(), format: Format::Integer, paint: None }
    }

    pub fn format(self, format: Format) -> Self {
        Self { format, ..self }
    }

    pub fn paint(self, paint: Paint) -> Self {
        Self { paint: Some(paint), ..self }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct RowCells<C = Cell>(Arc<[C]>);

impl<C> Clone for RowCells<C> {
    #[inline]
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<C> Default for RowCells<C> {
    fn default() -> Self {
        Self(Arc::from([]))
    }
}

impl<C> RowCells<C> {
    #[inline]
    pub fn as_slice(&self) -> &[C] {
        &self.0
    }
}

impl<C: Clone> RowCells<C> {
    #[inline]
    pub fn make_mut(&mut self) -> &mut [C] {
        if Arc::get_mut(&mut self.0).is_none() {
            self.0 = Arc::from(self.0.as_ref());
        }
        Arc::get_mut(&mut self.0).expect("unique row cells")
    }
}

impl<C> std::ops::Deref for RowCells<C> {
    type Target = [C];

    #[inline]
    fn deref(&self) -> &[C] {
        &self.0
    }
}

impl<C: Clone> std::ops::DerefMut for RowCells<C> {
    #[inline]
    fn deref_mut(&mut self) -> &mut [C] {
        self.make_mut()
    }
}

impl<C> AsRef<[C]> for RowCells<C> {
    #[inline]
    fn as_ref(&self) -> &[C] {
        &self.0
    }
}

impl<C> From<Vec<C>> for RowCells<C> {
    #[inline]
    fn from(v: Vec<C>) -> Self {
        Self(Arc::from(v))
    }
}

impl<'a, C> IntoIterator for &'a RowCells<C> {
    type Item = &'a C;
    type IntoIter = std::slice::Iter<'a, C>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row<C = Cell> {
    pub key: RowKey,
    pub cells: RowCells<C>,
}

impl<C> Row<C> {
    pub fn new(key: RowKey, cells: impl Into<RowCells<C>>) -> Self {
        Self { key, cells: cells.into() }
    }
}

#[derive(Debug)]
pub struct Table<C = Cell> {
    columns: Arc<[Column]>,
    rows: Vec<Row<C>>,
    index: OnceLock<KeyIndex>,
}

impl<C: Clone> Clone for Table<C> {
    fn clone(&self) -> Self {
        Self { columns: Arc::clone(&self.columns), rows: self.rows.clone(), index: OnceLock::new() }
    }
}

impl<C> Default for Table<C> {
    fn default() -> Self {
        Self { columns: Arc::from([]), rows: Vec::new(), index: OnceLock::new() }
    }
}

impl<C: PartialEq> PartialEq for Table<C> {
    fn eq(&self, other: &Self) -> bool {
        self.columns == other.columns && self.rows == other.rows
    }
}

pub const UNKNOWN_ROW: &str = "the change names a row the table does not hold";
pub const UNKNOWN_COLUMN: &str = "the change names a column the table does not have";
pub const DUPLICATE_KEY: &str = "two rows share one key";
pub const TWICE: &str = "the change names one row twice";
pub const WRONG_WIDTH: &str = "a row holds the wrong number of cells";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableError {
    DuplicateKey,
    Width,
}

impl<C> Table<C> {
    pub fn new(columns: Vec<Column>) -> Self {
        Self { columns: columns.into(), rows: Vec::new(), index: OnceLock::new() }
    }

    pub fn with_capacity(columns: Vec<Column>, capacity: usize) -> Self {
        let index = OnceLock::new();
        if capacity > 0 {
            let _ = index.set(KeyIndex::with_capacity_and_hasher(capacity, FixedState::default()));
        }
        Self { columns: columns.into(), rows: Vec::with_capacity(capacity), index }
    }

    fn build_index(rows: &[Row<C>]) -> KeyIndex {
        let mut index = KeyIndex::with_capacity_and_hasher(rows.len(), FixedState::default());
        index.extend(rows.iter().enumerate().map(|(i, r)| (r.key.clone(), i)));
        index
    }

    fn key_index(&self) -> &KeyIndex {
        self.index.get_or_init(|| Self::build_index(&self.rows))
    }

    pub fn columns(&self) -> &[Column] {
        &self.columns
    }

    pub fn column(&self, key: &str) -> Option<usize> {
        self.columns.iter().position(|c| &*c.key == key)
    }

    pub fn rows(&self) -> &[Row<C>] {
        &self.rows
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn position(&self, key: &RowKey) -> Option<usize> {
        self.key_index().get(key).copied()
    }

    pub fn row(&self, key: &RowKey) -> Option<&Row<C>> {
        self.position(key).map(|i| &self.rows[i])
    }

    pub fn get(&self, row: usize, column: usize) -> Option<&C> {
        self.rows.get(row).and_then(|r| r.cells.get(column))
    }

    pub fn push(&mut self, key: RowKey, cells: impl Into<RowCells<C>>) -> Result<usize, TableError> {
        let cells = cells.into();
        if cells.len() != self.columns.len() {
            return Err(TableError::Width);
        }
        if self.index.get().is_none() {
            let _ = self.index.set(Self::build_index(&self.rows));
        }
        let index = self.index.get_mut().expect("index initialized");
        let at = self.rows.len();
        match index.entry(key.clone()) {
            std::collections::hash_map::Entry::Occupied(_) => return Err(TableError::DuplicateKey),
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(at);
            }
        }
        self.rows.push(Row { key, cells });
        Ok(at)
    }

    pub fn replace_cells(&mut self, row: usize, cells: impl Into<RowCells<C>>) -> Result<(), TableError> {
        let cells = cells.into();
        if cells.len() != self.columns.len() {
            return Err(TableError::Width);
        }
        if let Some(slot) = self.rows.get_mut(row) {
            slot.cells = cells;
        }
        Ok(())
    }

    pub fn sort_by(&mut self, mut f: impl FnMut(&Row<C>, &Row<C>) -> std::cmp::Ordering) {
        self.rows.sort_by(|a, b| f(a, b));
        self.reindex();
    }

    pub fn clear_index(&mut self) {
        self.index = OnceLock::new();
    }

    fn reindex(&mut self) {
        if let Some(index) = self.index.get_mut() {
            index.clear();
            index.reserve(self.rows.len());
            index.extend(self.rows.iter().enumerate().map(|(i, r)| (r.key.clone(), i)));
        }
    }
}

impl Table<Cell> {
    pub fn memory_bytes(&self) -> usize {
        let mut total = size_of::<Self>()
            + self.columns.len().saturating_mul(size_of::<Column>())
            + self.columns.iter().map(|c| c.key.len().saturating_add(c.label.len())).sum::<usize>()
            + self.rows.capacity().saturating_mul(size_of::<Row<Cell>>());
        if let Some(index) = self.index.get() {
            total = total.saturating_add(
                index.capacity().saturating_mul(size_of::<RowKey>() + size_of::<usize>() + 1),
            );
        }
        for row in &self.rows {
            total = total
                .saturating_add(row.key.as_str().len())
                .saturating_add(row.cells.len().saturating_mul(size_of::<Cell>()))
                .saturating_add(size_of::<[usize; 2]>());
            for cell in row.cells.iter() {
                total = total.saturating_add(cell.heap_bytes());
            }
        }
        total
    }
}

impl<C> Table<C> {

    pub fn check(&self, d: &TableDelta<C>) -> Result<(), DeltaError> {
        let base = d.reset.as_ref().unwrap_or(self);
        let base_index = base.key_index();
        let width = base.columns.len();
        let named = |rule: &'static str, k: &RowKey| DeltaError::Refused(crate::model::Refusal::new(rule).row(k.clone()));
        let mut gone: HashSet<&RowKey> = HashSet::with_capacity(d.removed.len());
        for k in &d.removed {
            if !base_index.contains_key(k) {
                return Err(named(UNKNOWN_ROW, k));
            }
            if !gone.insert(k) {
                return Err(named(TWICE, k));
            }
        }
        let mut added: HashSet<&RowKey> = HashSet::with_capacity(d.inserted.len());
        for r in &d.inserted {
            if r.cells.len() != width {
                return Err(named(WRONG_WIDTH, &r.key));
            }
            if (base_index.contains_key(&r.key) && !gone.contains(&r.key)) || !added.insert(&r.key) {
                return Err(named(DUPLICATE_KEY, &r.key));
            }
        }
        let held = |k: &RowKey| (base_index.contains_key(k) && !gone.contains(k)) || added.contains(k);
        for (k, column, _) in &d.cells {
            if !held(k) {
                return Err(named(UNKNOWN_ROW, k));
            }
            if *column as usize >= width {
                return Err(named(UNKNOWN_COLUMN, k));
            }
        }
        let len = base.rows.len() - gone.len() + added.len();
        let mut moved: HashSet<&RowKey> = HashSet::with_capacity(d.moves.len());
        let mut to: HashSet<u32> = HashSet::with_capacity(d.moves.len());
        for (k, at) in &d.moves {
            if !held(k) {
                return Err(named(UNKNOWN_ROW, k));
            }
            if !moved.insert(k) {
                return Err(named(TWICE, k));
            }
            if *at as usize >= len || !to.insert(*at) {
                return Err(DeltaError::Position);
            }
        }
        Ok(())
    }
}

impl<C: Clone> Table<C> {
    pub fn set(&mut self, row: usize, column: usize, cell: C) {
        if let Some(r) = self.rows.get_mut(row)
            && column < r.cells.len()
        {
            r.cells.make_mut()[column] = cell;
        }
    }

    pub fn apply_sorted(&mut self, removed: &[usize], inserted: Vec<(usize, Row<C>)>, changed: Vec<(usize, usize, C)>) {
        for (at, column, cell) in changed {
            self.set(at, column, cell);
        }
        if removed.is_empty() && inserted.is_empty() {
            return;
        }
        if self.rows.is_empty() && removed.is_empty() {
            self.rows = inserted.into_iter().map(|(_, row)| row).collect();
            self.index = OnceLock::new();
            return;
        }
        let first_changed = removed.first().copied().unwrap_or(usize::MAX).min(inserted.first().map_or(usize::MAX, |&(pos, _)| pos));
        let edits = removed.len() + inserted.len();
        if edits.saturating_mul(edits) <= self.rows.len() {
            if let Some(index) = self.index.get_mut() {
                for &at in removed {
                    if let Some(row) = self.rows.get(at) {
                        index.remove(&row.key);
                    }
                }
            }
            for &at in removed.iter().rev() {
                if at < self.rows.len() {
                    self.rows.remove(at);
                }
            }
            for (pos, row) in inserted {
                let pos = pos.min(self.rows.len());
                self.rows.insert(pos, row);
            }
            if let Some(index) = self.index.get_mut() {
                let from = first_changed.min(self.rows.len());
                for (i, row) in self.rows.iter().enumerate().skip(from) {
                    index.insert(row.key.clone(), i);
                }
            }
            return;
        }
        if first_changed > 0 && first_changed <= self.rows.len() {
            if let Some(index) = self.index.get_mut() {
                for &at in removed {
                    if let Some(row) = self.rows.get(at) {
                        index.remove(&row.key);
                    }
                }
            }
            let new_len = self.rows.len().saturating_sub(removed.len()) + inserted.len();
            let mut next = Vec::with_capacity(new_len);
            let mut rem = removed.iter().copied().peekable();
            let mut ins = inserted.into_iter().peekable();
            for (old_at, row) in std::mem::take(&mut self.rows).into_iter().enumerate() {
                if rem.next_if_eq(&old_at).is_some() {
                    continue;
                }
                while ins.peek().is_some_and(|(pos, _)| *pos == next.len()) {
                    if let Some((_, added)) = ins.next() {
                        next.push(added);
                    }
                }
                next.push(row);
            }
            for (_, added) in ins {
                next.push(added);
            }
            self.rows = next;
            if let Some(index) = self.index.get_mut() {
                for (i, row) in self.rows.iter().enumerate().skip(first_changed) {
                    index.insert(row.key.clone(), i);
                }
            }
            return;
        }
        let new_len = self.rows.len().saturating_sub(removed.len()) + inserted.len();
        let mut next = Vec::with_capacity(new_len);
        let mut rem = removed.iter().copied().peekable();
        let mut ins = inserted.into_iter().peekable();
        for (old_at, row) in std::mem::take(&mut self.rows).into_iter().enumerate() {
            if rem.next_if_eq(&old_at).is_some() {
                continue;
            }
            while ins.peek().is_some_and(|(pos, _)| *pos == next.len()) {
                if let Some((_, added)) = ins.next() {
                    next.push(added);
                }
            }
            next.push(row);
        }
        for (_, added) in ins {
            next.push(added);
        }
        self.rows = next;
        self.reindex();
    }
}

impl Table<Cell> {
    pub fn cell(&self, row: usize, column: usize) -> &Cell {
        static EMPTY: Cell = Cell::Empty;
        self.get(row, column).unwrap_or(&EMPTY)
    }

    pub fn values(&self) -> impl Iterator<Item = &crate::Value> {
        self.rows.iter().flat_map(|r| r.cells.iter().filter_map(Cell::value))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TableDelta<C = Cell> {
    pub reset: Option<Table<C>>,
    pub removed: Vec<RowKey>,
    pub inserted: Vec<Row<C>>,
    pub cells: Vec<(RowKey, u32, C)>,
    pub moves: Vec<(RowKey, u32)>,
}

impl<C> Default for TableDelta<C> {
    fn default() -> Self {
        Self { reset: None, removed: Vec::new(), inserted: Vec::new(), cells: Vec::new(), moves: Vec::new() }
    }
}

impl<C> TableDelta<C> {
    pub fn is_empty(&self) -> bool {
        self.reset.is_none() && self.removed.is_empty() && self.inserted.is_empty() && self.cells.is_empty() && self.moves.is_empty()
    }

    pub fn reorders(&self) -> bool {
        self.reset.is_some() || !self.removed.is_empty() || !self.inserted.is_empty() || !self.moves.is_empty()
    }
}

fn longest_increasing(seq: &[usize]) -> Vec<bool> {
    let mut tails: Vec<usize> = Vec::new();
    let mut prev = vec![usize::MAX; seq.len()];
    for (i, &v) in seq.iter().enumerate() {
        let at = tails.partition_point(|&t| seq[t] < v);
        if at > 0 {
            prev[i] = tails[at - 1];
        }
        if at == tails.len() {
            tails.push(i);
        } else {
            tails[at] = i;
        }
    }
    let mut keep = vec![false; seq.len()];
    let mut at = tails.last().copied();
    while let Some(i) = at {
        keep[i] = true;
        at = (prev[i] != usize::MAX).then_some(prev[i]);
    }
    keep
}

impl<C: Clone + PartialEq + Codec> Model for Table<C> {
    type Delta = TableDelta<C>;

    fn check(&self) -> Result<(), crate::model::Refusal> {
        Ok(())
    }

    fn admits(&self, _: &TableDelta<C>) -> Result<(), crate::model::Refusal> {
        Ok(())
    }

    fn diff(&self, next: &Self) -> TableDelta<C> {
        if self.columns != next.columns {
            return TableDelta { reset: Some(next.clone()), ..TableDelta::default() };
        }
        let mut d = TableDelta::default();
        let next_index = next.key_index();
        for r in &self.rows {
            if !next_index.contains_key(&r.key) {
                d.removed.push(r.key.clone());
            }
        }
        let mut current: Vec<&RowKey> = self.rows.iter().map(|r| &r.key).filter(|k| next_index.contains_key(*k)).collect();
        for r in &next.rows {
            match self.row(&r.key) {
                Some(old) => {
                    for (c, (a, b)) in old.cells.iter().zip(&r.cells).enumerate() {
                        if a != b {
                            d.cells.push((r.key.clone(), u32::try_from(c).unwrap_or(u32::MAX), b.clone()));
                        }
                    }
                }
                None => {
                    d.inserted.push(r.clone());
                    current.push(&r.key);
                }
            }
        }
        let at: HashMap<&RowKey, usize> = current.iter().enumerate().map(|(i, k)| (*k, i)).collect();
        let seq: Vec<usize> = next.rows.iter().map(|r| at[&r.key]).collect();
        let keep = longest_increasing(&seq);
        for (i, r) in next.rows.iter().enumerate() {
            if !keep[i] {
                d.moves.push((r.key.clone(), u32::try_from(i).unwrap_or(u32::MAX)));
            }
        }
        d
    }

    fn change(&mut self, d: &TableDelta<C>) -> Result<(), DeltaError> {
        self.check(d)?;
        if let Some(t) = &d.reset {
            *self = t.clone();
        }
        if !d.removed.is_empty() {
            let gone: std::collections::HashSet<&RowKey> = d.removed.iter().collect();
            self.rows.retain(|r| !gone.contains(&r.key));
        }
        self.rows.extend(d.inserted.iter().cloned());
        if !d.removed.is_empty() || !d.inserted.is_empty() {
            self.reindex();
        }
        for (key, column, cell) in &d.cells {
            if let Some(i) = self.position(key) {
                self.set(i, *column as usize, cell.clone());
            }
        }
        if !d.moves.is_empty() {
            let moving: std::collections::HashSet<&RowKey> = d.moves.iter().map(|(k, _)| k).collect();
            let mut taken: HashMap<RowKey, Row<C>> = HashMap::with_capacity(d.moves.len());
            let mut stay = Vec::with_capacity(self.rows.len());
            for r in self.rows.drain(..) {
                if moving.contains(&r.key) {
                    taken.insert(r.key.clone(), r);
                } else {
                    stay.push(r);
                }
            }
            let mut moves: Vec<&(RowKey, u32)> = d.moves.iter().collect();
            moves.sort_by_key(|(_, at)| *at);
            for (key, at) in moves {
                if let Some(r) = taken.remove(key) {
                    let at = (*at as usize).min(stay.len());
                    stay.insert(at, r);
                }
            }
            self.rows = stay;
            self.reindex();
        }
        Ok(())
    }
}

impl Codec for Column {
    fn encode(&self, w: &mut Writer) {
        w.str(&self.key);
        w.str(&self.label);
        self.format.encode(w);
        w.opt(&self.paint, |w, p| p.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let key = r.str()?;
        let label = r.str()?;
        let format = Format::decode(r)?;
        let paint = r.opt(Paint::decode)?;
        Ok(Column { key, label, format, paint })
    }
}

impl<C: Codec> Codec for Row<C> {
    fn encode(&self, w: &mut Writer) {
        self.key.encode(w);
        w.list(&self.cells, |w, c| c.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let key = RowKey::decode(r)?;
        Ok(Row { key, cells: RowCells::from(r.list(C::decode)?) })
    }
}

impl<C: Codec> Codec for Table<C> {
    fn encode(&self, w: &mut Writer) {
        w.list(&self.columns, |w, c| c.encode(w));
        w.list(&self.rows, |w, r| r.encode(w));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let columns = r.list(Column::decode)?;
        let rows = r.list(Row::<C>::decode)?;
        let mut t = Table::new(columns);
        for row in rows {
            let key = row.key.clone();
            t.push(row.key, row.cells).map_err(|e| {
                let rule = match e {
                    TableError::DuplicateKey => DUPLICATE_KEY,
                    TableError::Width => WRONG_WIDTH,
                };
                CodecError::Refused(crate::model::Refusal::new(rule).row(key))
            })?;
        }
        Ok(t)
    }
}

impl<C: Codec> Codec for TableDelta<C> {
    fn encode(&self, w: &mut Writer) {
        w.opt(&self.reset, |w, t| t.encode(w));
        w.list(&self.removed, |w, k| k.encode(w));
        w.list(&self.inserted, |w, r| r.encode(w));
        w.list(&self.cells, |w, (k, c, cell)| {
            k.encode(w);
            w.u64(u64::from(*c));
            cell.encode(w);
        });
        w.list(&self.moves, |w, (k, at)| {
            k.encode(w);
            w.u64(u64::from(*at));
        });
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let u32_of = |r: &mut Reader<'_>| u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber);
        Ok(TableDelta {
            reset: r.opt(Table::<C>::decode)?,
            removed: r.list(RowKey::decode)?,
            inserted: r.list(Row::<C>::decode)?,
            cells: r.list(|r| Ok((RowKey::decode(r)?, u32_of(r)?, C::decode(r)?)))?,
            moves: r.list(|r| Ok((RowKey::decode(r)?, u32_of(r)?)))?,
        })
    }
}
