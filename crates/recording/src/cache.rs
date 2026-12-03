use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, OnceLock};

use crate::source::{Chunks, Epoch, SummaryBlock, YearPage};
use crate::{ColumnId, Hour, Key, RunId, TableId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Item {
    Page { run: RunId, column: ColumnId, year: u32 },
    Epoch { run: RunId, column: ColumnId, first: Hour, chunks: Chunks },
    Keys { run: RunId, table: TableId },
    Summary { run: RunId, table: TableId, level: u8, first: Hour },
}

#[derive(Clone, Debug)]
pub enum Held {
    Page(Arc<YearPage>),
    Epoch(Arc<Epoch>),
    Keys(Arc<KeyMap>),
    Summary(Arc<SummaryBlock>),
}

#[derive(Debug, Default)]
pub struct KeyMap {
    pub keys: Vec<Key>,
    index: OnceLock<HashMap<Key, u32>>,
}

impl KeyMap {
    pub fn new(keys: Vec<Key>) -> Self {
        Self { keys, index: OnceLock::new() }
    }

    #[inline]
    pub fn key(&self, ordinal: usize) -> Option<Key> {
        self.keys.get(ordinal).copied()
    }

    pub fn ordinal(&self, key: Key) -> Option<u32> {
        self.index.get_or_init(|| self.keys.iter().enumerate().map(|(at, &key)| (key, at as u32)).collect()).get(&key).copied()
    }

    pub fn held(&self) -> usize {
        let index = self.index.get().map_or(0, |index| index.capacity() * (std::mem::size_of::<Key>() + 8));
        self.keys.capacity() * std::mem::size_of::<Key>() + index
    }
}

struct Entry {
    tick: u64,
    bytes: u64,
    held: Held,
}

fn directory(item: &Item) -> bool {
    matches!(item, Item::Page { .. } | Item::Keys { .. })
}

pub struct Cache {
    cap: u64,
    held: u64,
    directory: u64,
    tick: u64,
    entries: HashMap<Item, Entry>,
    order: BTreeMap<u64, Item>,
}

impl Cache {
    pub fn new(cap: u64) -> Self {
        Self { cap, held: 0, directory: 0, tick: 0, entries: HashMap::new(), order: BTreeMap::new() }
    }

    pub fn cap(&self) -> u64 {
        self.cap
    }

    pub fn held(&self) -> u64 {
        self.held
    }

    pub fn directory(&self) -> u64 {
        self.directory
    }

    pub fn contains(&self, item: &Item) -> bool {
        self.entries.contains_key(item)
    }

    pub fn room(&self, bytes: u64) -> bool {
        self.held.saturating_add(bytes) <= self.cap
    }

    pub fn get(&mut self, item: &Item) -> Option<Held> {
        self.tick += 1;
        let tick = self.tick;
        let entry = self.entries.get_mut(item)?;
        self.order.remove(&entry.tick);
        entry.tick = tick;
        self.order.insert(tick, *item);
        Some(entry.held.clone())
    }

    pub fn insert(&mut self, item: Item, held: Held, bytes: u64) {
        if bytes > self.cap {
            return;
        }
        if let Some(old) = self.entries.remove(&item) {
            self.order.remove(&old.tick);
            self.forget(item, old.bytes);
        }
        while self.held + bytes > self.cap {
            let Some((_, oldest)) = self.order.pop_first() else { break };
            if let Some(old) = self.entries.remove(&oldest) {
                self.forget(oldest, old.bytes);
            }
        }
        self.tick += 1;
        self.order.insert(self.tick, item);
        self.held += bytes;
        if directory(&item) {
            self.directory += bytes;
        }
        self.entries.insert(item, Entry { tick: self.tick, bytes, held });
    }

    fn forget(&mut self, item: Item, bytes: u64) {
        self.held -= bytes;
        if directory(&item) {
            self.directory -= bytes;
        }
    }
}
