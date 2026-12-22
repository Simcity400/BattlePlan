use std::collections::VecDeque;
use crate::hash::{HashMap, HashSet, HashSetExt};
use std::num::NonZeroU32;
use std::sync::Arc;

use crate::model::{DeltaError, Model};
use crate::model::cell::{Cell, RowKey};
use crate::model::table::{Column, DUPLICATE_KEY, Row, UNKNOWN_COLUMN, UNKNOWN_ROW, WRONG_WIDTH};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppendError {
    DuplicateKey,
    Width,
    Overflow,
}

#[derive(Clone, Debug)]
pub struct Log<C = Cell> {
    columns: Arc<[Column]>,
    rows: VecDeque<Row<C>>,
    index: HashMap<RowKey, u64>,
    dropped: u64,
    limit: Option<u32>,
}

impl<C> Default for Log<C> {
    fn default() -> Self {
        Self { columns: Arc::default(), rows: VecDeque::new(), index: HashMap::default(), dropped: 0, limit: None }
    }
}

impl<C: PartialEq> PartialEq for Log<C> {
    fn eq(&self, other: &Self) -> bool {
        self.columns == other.columns && self.limit == other.limit && self.dropped == other.dropped && self.rows == other.rows
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LogDelta<C = Cell> {
    pub reset: Option<Log<C>>,
    pub dropped: u64,
    pub appended: Vec<Row<C>>,
    pub cells: Vec<(RowKey, u32, C)>,
}

impl<C> Default for LogDelta<C> {
    fn default() -> Self {
        Self { reset: None, dropped: 0, appended: Vec::new(), cells: Vec::new() }
    }
}

impl<C> LogDelta<C> {
    pub fn is_empty(&self) -> bool {
        self.reset.is_none() && self.dropped == 0 && self.appended.is_empty() && self.cells.is_empty()
    }

    pub fn reorders(&self) -> bool {
        self.reset.is_some() || self.dropped > 0 || !self.appended.is_empty()
    }
}

impl<C> Log<C> {
    pub fn new(columns: Vec<Column>) -> Self {
        Self { columns: columns.into(), ..Self::default() }
    }

    pub fn bounded(columns: Vec<Column>, limit: NonZeroU32) -> Self {
        Self { limit: Some(limit.get()), ..Self::new(columns) }
    }

    pub fn starting_at(self, dropped: u64) -> Self {
        if self.rows.is_empty() { Self { dropped, ..self } } else { self }
    }

    pub fn columns(&self) -> &[Column] {
        &self.columns
    }

    pub fn column(&self, key: &str) -> Option<usize> {
        self.columns.iter().position(|c| &*c.key == key)
    }

    pub fn limit(&self) -> Option<u32> {
        self.limit
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    pub fn total(&self) -> u64 {
        self.dropped + self.rows.len() as u64
    }

    pub fn row_at(&self, i: usize) -> Option<&Row<C>> {
        self.rows.get(i)
    }

    pub fn rows(&self) -> impl ExactSizeIterator<Item = &Row<C>> + DoubleEndedIterator {
        self.rows.iter()
    }

    pub fn position(&self, key: &RowKey) -> Option<usize> {
        self.index.get(key).and_then(|o| usize::try_from(o - self.dropped).ok())
    }

    pub fn row(&self, key: &RowKey) -> Option<&Row<C>> {
        self.position(key).and_then(|i| self.rows.get(i))
    }

    pub fn get(&self, row: usize, column: usize) -> Option<&C> {
        self.rows.get(row).and_then(|r| r.cells.get(column))
    }

    pub fn append(&mut self, key: RowKey, cells: impl Into<crate::model::RowCells<C>>) -> Result<usize, AppendError> {
        let cells = cells.into();
        if cells.len() != self.columns.len() {
            return Err(AppendError::Width);
        }
        if self.index.contains_key(&key) {
            return Err(AppendError::DuplicateKey);
        }
        if self.total() == u64::MAX {
            return Err(AppendError::Overflow);
        }
        self.index.insert(key.clone(), self.total());
        self.rows.push_back(Row { key, cells });
        if let Some(limit) = self.limit {
            while self.rows.len() > limit as usize {
                self.drop_front();
            }
        }
        Ok(self.rows.len() - 1)
    }

    fn drop_front(&mut self) {
        if let Some(r) = self.rows.pop_front() {
            self.index.remove(&r.key);
            self.dropped += 1;
        }
    }

    pub fn check(&self, d: &LogDelta<C>) -> Result<(), DeltaError> {
        let base = d.reset.as_ref().unwrap_or(self);
        let width = base.columns.len();
        if d.dropped > base.rows.len() as u64 {
            return Err(DeltaError::Position);
        }
        let skip = usize::try_from(d.dropped).unwrap_or(usize::MAX).min(base.rows.len());
        let kept = |k: &RowKey| base.position(k).is_some_and(|i| i >= skip);
        let named = |rule: &'static str, k: &RowKey| DeltaError::Refused(crate::model::Refusal::new(rule).row(k.clone()));
        let mut added: HashSet<&RowKey> = HashSet::with_capacity(d.appended.len());
        for r in &d.appended {
            if r.cells.len() != width {
                return Err(named(WRONG_WIDTH, &r.key));
            }
            if kept(&r.key) || !added.insert(&r.key) {
                return Err(named(DUPLICATE_KEY, &r.key));
            }
        }
        if base.limit.is_some_and(|l| base.rows.len() - skip + d.appended.len() > l as usize) {
            return Err(DeltaError::Bound);
        }
        if base.total().checked_add(d.appended.len() as u64).is_none() {
            return Err(DeltaError::Overflow);
        }
        for (k, column, _) in &d.cells {
            if !kept(k) && !added.contains(k) {
                return Err(named(UNKNOWN_ROW, k));
            }
            if *column as usize >= width {
                return Err(named(UNKNOWN_COLUMN, k));
            }
        }
        Ok(())
    }
}

impl<C: Clone> Log<C> {
    pub fn update(&mut self, key: &RowKey, column: usize, cell: C) {
        if let Some(i) = self.position(key)
            && let Some(r) = self.rows.get_mut(i)
            && column < r.cells.len()
        {
            r.cells.make_mut()[column] = cell;
        }
    }
}

impl<C: Clone + PartialEq> Model for Log<C> {
    type Delta = LogDelta<C>;

    fn check(&self) -> Result<(), crate::model::Refusal> {
        Ok(())
    }

    fn admits(&self, _: &LogDelta<C>) -> Result<(), crate::model::Refusal> {
        Ok(())
    }

    fn diff(&self, next: &Self) -> LogDelta<C> {
        let reset = || LogDelta { reset: Some(next.clone()), ..LogDelta::default() };
        if self.columns != next.columns || self.limit != next.limit || next.dropped < self.dropped || next.dropped - self.dropped > self.rows.len() as u64 {
            return reset();
        }
        let dropped = next.dropped - self.dropped;
        let skip = usize::try_from(dropped).unwrap_or(usize::MAX).min(self.rows.len());
        let mut d = LogDelta { dropped, ..LogDelta::default() };
        let mut theirs = next.rows.iter();
        for old in self.rows.iter().skip(skip) {
            let Some(new) = theirs.next() else { return reset() };
            if old.key != new.key {
                return reset();
            }
            for (c, (a, b)) in old.cells.iter().zip(&new.cells).enumerate() {
                if a != b {
                    d.cells.push((new.key.clone(), u32::try_from(c).unwrap_or(u32::MAX), b.clone()));
                }
            }
        }
        d.appended = theirs.cloned().collect();
        d
    }

    fn change(&mut self, d: &LogDelta<C>) -> Result<(), DeltaError> {
        self.check(d)?;
        if let Some(t) = &d.reset {
            *self = t.clone();
        }
        for _ in 0..d.dropped {
            self.drop_front();
        }
        for r in &d.appended {
            self.index.insert(r.key.clone(), self.total());
            self.rows.push_back(r.clone());
        }
        for (key, column, cell) in &d.cells {
            self.update(key, *column as usize, cell.clone());
        }
        Ok(())
    }
}
