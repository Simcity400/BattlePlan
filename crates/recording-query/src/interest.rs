use std::collections::{HashMap, HashSet};
use std::sync::Weak;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::reader::Inner;
use crate::{ColumnId, Interest, Line};

pub(crate) const DEFAULT: u64 = 0;

static NEXT: AtomicU64 = AtomicU64::new(DEFAULT + 1);

#[derive(Debug, Default)]
pub(crate) struct Interests {
    askers: HashMap<u64, Vec<ColumnId>>,
    union: HashMap<ColumnId, u32>,
    kept_askers: HashSet<u64>,
    kept: HashMap<ColumnId, u32>,
}

impl Interests {
    pub fn keep(&mut self, asker: u64) {
        if self.kept_askers.insert(asker) {
            for column in self.askers.get(&asker).cloned().unwrap_or_default() {
                *self.kept.entry(column).or_insert(0) += 1;
            }
        }
    }

    pub fn declare(&mut self, asker: u64, columns: impl IntoIterator<Item = ColumnId>) -> Vec<ColumnId> {
        let kept = self.kept_askers.contains(&asker);
        let mut wanted: Vec<ColumnId> = columns.into_iter().collect();
        wanted.sort_unstable();
        wanted.dedup();
        let before = self.askers.remove(&asker).unwrap_or_default();
        let mut released = Vec::new();
        let mut pending = wanted.iter().copied().peekable();
        for held in before {
            while let Some(asked) = pending.next_if(|&asked| asked < held) {
                self.more(asked, kept);
            }
            if pending.next_if_eq(&held).is_none() {
                self.less(held, kept);
                if kept && !self.kept(&held) {
                    released.push(held);
                }
            }
        }
        for asked in pending {
            self.more(asked, kept);
        }
        if !wanted.is_empty() {
            self.askers.insert(asker, wanted);
        }
        released
    }

    pub fn withdraw(&mut self, asker: u64) -> Vec<ColumnId> {
        let released = self.declare(asker, std::iter::empty());
        self.kept_askers.remove(&asker);
        released
    }

    pub fn contains(&self, column: &ColumnId) -> bool {
        self.union.contains_key(column)
    }

    pub fn kept(&self, column: &ColumnId) -> bool {
        self.kept.contains_key(column)
    }

    pub fn union(&self) -> Vec<ColumnId> {
        let mut held: Vec<ColumnId> = self.union.keys().copied().collect();
        held.sort_unstable();
        held
    }

    fn more(&mut self, column: ColumnId, kept: bool) {
        *self.union.entry(column).or_insert(0) += 1;
        if kept {
            *self.kept.entry(column).or_insert(0) += 1;
        }
    }

    fn less(&mut self, column: ColumnId, kept: bool) {
        for (counts, counted) in [(&mut self.union, true), (&mut self.kept, kept)] {
            if !counted {
                continue;
            }
            if let Some(count) = counts.get_mut(&column) {
                *count -= 1;
                if *count == 0 {
                    counts.remove(&column);
                }
            }
        }
    }
}

#[derive(Debug)]
pub struct Asker {
    reader: Weak<Inner>,
    id: u64,
}

impl Asker {
    pub(crate) fn new(reader: Weak<Inner>) -> Self {
        Self { reader, id: NEXT.fetch_add(1, Ordering::Relaxed) }
    }

    pub(crate) fn kept(reader: Weak<Inner>) -> Self {
        let asker = Self::new(reader);
        if let Some(inner) = asker.reader.upgrade() {
            inner.lanes().keep(asker.id);
        }
        asker
    }

    pub fn declare(&self, line: &Line, wanted: &[Interest]) {
        let _ = line;
        if let Some(inner) = self.reader.upgrade() {
            inner.lanes().declare(self.id, wanted.iter().map(|interest| interest.column));
        }
    }
}

impl Drop for Asker {
    fn drop(&mut self) {
        if let Some(inner) = self.reader.upgrade() {
            inner.lanes().withdraw(self.id);
        }
    }
}
