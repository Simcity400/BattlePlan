use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use crate::line::Resolved;
use replay_columnar::store::KeyIndex;

use crate::source::{Chunks, Epoch, YearPage};
use crate::{ColumnId, Hour, Key, LineId, RunId, TableId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Item {
    Page { run: RunId, column: ColumnId, year: u32 },
    Epoch { run: RunId, column: ColumnId, first: Hour, chunks: Chunks },
    Keys { run: RunId, table: TableId },
}

#[derive(Clone, Debug)]
pub enum Held {
    Page(Arc<YearPage>),
    Epoch(Arc<Epoch>),
    Keys(Arc<KeyMap>),
}

#[derive(Debug, Default)]
pub struct KeyMap {
    pub keys: Vec<Key>,
    index: OnceLock<KeyIndex>,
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
        self.index.get_or_init(|| KeyIndex::from_slots(&self.keys, 0..self.keys.len() as u32, self.keys.len())).find(key, &self.keys)
    }

    pub fn held(&self) -> usize {
        let index = self.index.get().map_or(0, KeyIndex::bytes);
        self.keys.capacity() * std::mem::size_of::<Key>() + index
    }
}

struct Entry {
    tick: AtomicU64,
    bytes: u64,
    held: Held,
}

fn directory(item: &Item) -> bool {
    matches!(item, Item::Page { .. } | Item::Keys { .. })
}

#[derive(Default)]
pub struct Store {
    entries: HashMap<Item, Entry>,
    lines: HashMap<LineId, Arc<Resolved>>,
}

pub struct Cache {
    cap: u64,
    held: AtomicU64,
    directory: AtomicU64,
    tick: AtomicU64,
    store: RwLock<Store>,
}

pub struct View<'c> {
    tick: &'c AtomicU64,
    store: RwLockReadGuard<'c, Store>,
}

impl View<'_> {
    pub fn get(&self, item: &Item) -> Option<Held> {
        let entry = self.store.entries.get(item)?;
        entry.tick.store(self.tick.fetch_add(1, Ordering::Relaxed) + 1, Ordering::Relaxed);
        Some(entry.held.clone())
    }

    pub fn line(&self, line: LineId) -> Option<Arc<Resolved>> {
        self.store.lines.get(&line).cloned()
    }
}

impl Cache {
    pub fn new(cap: u64) -> Self {
        Self { cap, held: AtomicU64::new(0), directory: AtomicU64::new(0), tick: AtomicU64::new(0), store: RwLock::new(Store::default()) }
    }

    pub fn cap(&self) -> u64 {
        self.cap
    }

    pub fn held(&self) -> u64 {
        self.held.load(Ordering::Relaxed)
    }

    pub fn directory(&self) -> u64 {
        self.directory.load(Ordering::Relaxed)
    }

    pub fn read(&self) -> View<'_> {
        #[cfg(test)]
        crate::counts::lock();
        View { tick: &self.tick, store: self.store.read().unwrap_or_else(PoisonError::into_inner) }
    }

    fn write(&self) -> RwLockWriteGuard<'_, Store> {
        #[cfg(test)]
        crate::counts::lock();
        self.store.write().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn get(&self, item: &Item) -> Option<Held> {
        self.read().get(item)
    }

    pub fn contains(&self, item: &Item) -> bool {
        self.read().store.entries.contains_key(item)
    }

    pub fn room(&self, bytes: u64) -> bool {
        self.held().saturating_add(bytes) <= self.cap
    }

    pub fn line(&self, line: LineId) -> Option<Arc<Resolved>> {
        self.read().line(line)
    }

    pub fn add_line(&self, line: LineId, resolved: Arc<Resolved>) {
        self.write().lines.insert(line, resolved);
    }

    pub fn insert(&self, item: Item, held: Held, bytes: u64) {
        if bytes > self.cap {
            return;
        }
        let mut store = self.write();
        if let Some(old) = store.entries.remove(&item) {
            self.forget(item, old.bytes);
        }
        if self.held().saturating_add(bytes) > self.cap {
            let mut order: Vec<(bool, u64, Item, u64)> = store
                .entries
                .iter()
                .map(|(item, entry)| (directory(item), entry.tick.load(Ordering::Relaxed), *item, entry.bytes))
                .collect();
            order.sort_unstable_by_key(|&(dir, tick, ..)| (dir, tick));
            for (_, _, oldest, size) in order {
                if self.held().saturating_add(bytes) <= self.cap {
                    break;
                }
                store.entries.remove(&oldest);
                self.forget(oldest, size);
            }
        }
        let tick = self.tick.fetch_add(1, Ordering::Relaxed) + 1;
        self.held.fetch_add(bytes, Ordering::Relaxed);
        if directory(&item) {
            self.directory.fetch_add(bytes, Ordering::Relaxed);
        }
        store.entries.insert(item, Entry { tick: AtomicU64::new(tick), bytes, held });
    }

    pub fn insert_many(&self, items: Vec<(Item, Held, u64)>) {
        if items.is_empty() {
            return;
        }
        let mut store = self.write();
        for (item, held, bytes) in items {
            if bytes > self.cap {
                continue;
            }
            if let Some(old) = store.entries.remove(&item) {
                self.forget(item, old.bytes);
            }
            let tick = self.tick.fetch_add(1, Ordering::Relaxed) + 1;
            self.held.fetch_add(bytes, Ordering::Relaxed);
            if directory(&item) {
                self.directory.fetch_add(bytes, Ordering::Relaxed);
            }
            store.entries.insert(item, Entry { tick: AtomicU64::new(tick), bytes, held });
        }
        if self.held() > self.cap {
            let mut order: Vec<(bool, u64, Item, u64)> = store
                .entries
                .iter()
                .map(|(item, entry)| (directory(item), entry.tick.load(Ordering::Relaxed), *item, entry.bytes))
                .collect();
            order.sort_unstable_by_key(|&(dir, tick, ..)| (dir, tick));
            for (_, _, oldest, size) in order {
                if self.held() <= self.cap {
                    break;
                }
                if store.entries.remove(&oldest).is_some() {
                    self.forget(oldest, size);
                }
            }
        }
    }

    pub fn trim_to(&self, target: u64) {
        if self.held() <= target {
            return;
        }
        let mut store = self.write();
        let mut order: Vec<(u64, Item, u64)> = store.entries.iter().map(|(item, entry)| (entry.tick.load(Ordering::Relaxed), *item, entry.bytes)).collect();
        order.sort_unstable_by_key(|&(tick, ..)| tick);
        for (_, oldest, size) in order {
            if self.held() <= target {
                break;
            }
            if store.entries.remove(&oldest).is_some() {
                self.forget(oldest, size);
            }
        }
    }

    fn forget(&self, item: Item, bytes: u64) {
        self.held.fetch_sub(bytes, Ordering::Relaxed);
        if directory(&item) {
            self.directory.fetch_sub(bytes, Ordering::Relaxed);
        }
    }
}