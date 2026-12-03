use std::collections::HashMap;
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
}

impl Interests {
    pub fn declare(&mut self, asker: u64, columns: impl IntoIterator<Item = ColumnId>) {
        let mut wanted: Vec<ColumnId> = columns.into_iter().collect();
        wanted.sort_unstable();
        wanted.dedup();
        let before = self.askers.remove(&asker).unwrap_or_default();
        let (mut old, mut new) = (0, 0);
        loop {
            match (before.get(old).copied(), wanted.get(new).copied()) {
                (Some(held), Some(asked)) if held == asked => {
                    old += 1;
                    new += 1;
                }
                (Some(held), Some(asked)) if held < asked => {
                    self.less(held);
                    old += 1;
                }
                (Some(held), None) => {
                    self.less(held);
                    old += 1;
                }
                (_, Some(asked)) => {
                    self.more(asked);
                    new += 1;
                }
                (None, None) => break,
            }
        }
        if !wanted.is_empty() {
            self.askers.insert(asker, wanted);
        }
    }

    pub fn withdraw(&mut self, asker: u64) {
        self.declare(asker, std::iter::empty());
    }

    pub fn contains(&self, column: &ColumnId) -> bool {
        self.union.contains_key(column)
    }

    #[cfg(test)]
    pub fn union(&self) -> Vec<ColumnId> {
        let mut held: Vec<ColumnId> = self.union.keys().copied().collect();
        held.sort_unstable();
        held
    }

    fn more(&mut self, column: ColumnId) {
        *self.union.entry(column).or_insert(0) += 1;
    }

    fn less(&mut self, column: ColumnId) {
        if let Some(count) = self.union.get_mut(&column) {
            *count -= 1;
            if *count == 0 {
                self.union.remove(&column);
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
