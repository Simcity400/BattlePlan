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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyRun {
    first_ord: u32,
    len: u32,
    start: u64,
}

#[derive(Debug)]
struct KeyRuns {
    runs: Vec<KeyRun>,
    total: usize,
    sorted: bool,
}

impl KeyRuns {
    #[inline]
    fn get(&self, ordinal: usize) -> Option<Key> {
        if ordinal >= self.total {
            return None;
        }
        let ord = ordinal as u32;
        let run = if self.runs.len() == 1 {
            self.runs[0]
        } else {
            let idx = self.runs.partition_point(|r| r.first_ord <= ord) - 1;
            self.runs[idx]
        };
        Some(u128::from(run.start + u64::from(ord - run.first_ord)))
    }

    #[inline]
    fn find_sorted(&self, key: Key) -> Option<u32> {
        if !self.sorted || key > u128::from(u64::MAX) {
            return None;
        }
        let k = key as u64;
        let idx = self.runs.partition_point(|r| r.start <= k);
        let run = self.runs.get(idx.checked_sub(1)?)?;
        let off = k - run.start;
        (off < u64::from(run.len)).then_some(run.first_ord + off as u32)
    }

    fn bytes(&self) -> usize {
        self.runs.capacity() * std::mem::size_of::<KeyRun>()
    }
}

#[derive(Debug)]
enum CompactKeys {
    U32(Vec<u32>),
    U64(Vec<u64>),
    U128(Vec<u128>),
    Runs(KeyRuns),
}

impl Default for CompactKeys {
    fn default() -> Self {
        Self::U32(Vec::new())
    }
}

impl CompactKeys {
    fn from_keys(keys: Vec<Key>) -> Self {
        let max = keys.iter().copied().fold(0u128, u128::max);
        if max <= u128::from(u64::MAX) && keys.len() >= 128 && keys.len() <= u32::MAX as usize {
            let flat_bytes = keys.len() * if max <= u128::from(u32::MAX) { 4 } else { 8 };
            let max_runs = flat_bytes / (std::mem::size_of::<KeyRun>() * 2);
            if max_runs > 0 {
                let mut runs: Vec<KeyRun> = Vec::new();
                let mut sorted = true;
                let mut i = 0usize;
                let mut ok = true;
                while i < keys.len() {
                    if runs.len() >= max_runs {
                        ok = false;
                        break;
                    }
                    let start = keys[i] as u64;
                    if let Some(prev) = runs.last()
                        && start <= prev.start.saturating_add(u64::from(prev.len) - 1)
                    {
                        sorted = false;
                    }
                    let first_ord = i as u32;
                    let mut len = 1u32;
                    let mut prev = start;
                    i += 1;
                    while i < keys.len() {
                        let next = keys[i] as u64;
                        if next == prev.wrapping_add(1) && next > prev {
                            prev = next;
                            len += 1;
                            i += 1;
                        } else {
                            break;
                        }
                    }
                    runs.push(KeyRun { first_ord, len, start });
                }
                if ok {
                    runs.shrink_to_fit();
                    return Self::Runs(KeyRuns { runs, total: keys.len(), sorted });
                }
            }
        }
        if max <= u128::from(u32::MAX) {
            Self::U32(keys.into_iter().map(|k| k as u32).collect())
        } else if max <= u128::from(u64::MAX) {
            Self::U64(keys.into_iter().map(|k| k as u64).collect())
        } else {
            Self::U128(keys)
        }
    }

    #[inline]
    fn len(&self) -> usize {
        match self {
            Self::U32(v) => v.len(),
            Self::U64(v) => v.len(),
            Self::U128(v) => v.len(),
            Self::Runs(r) => r.total,
        }
    }

    #[inline]
    fn get(&self, ordinal: usize) -> Option<Key> {
        match self {
            Self::U32(v) => v.get(ordinal).map(|&k| u128::from(k)),
            Self::U64(v) => v.get(ordinal).map(|&k| u128::from(k)),
            Self::U128(v) => v.get(ordinal).copied(),
            Self::Runs(r) => r.get(ordinal),
        }
    }

    fn bytes(&self) -> usize {
        match self {
            Self::U32(v) => v.capacity() * std::mem::size_of::<u32>(),
            Self::U64(v) => v.capacity() * std::mem::size_of::<u64>(),
            Self::U128(v) => v.capacity() * std::mem::size_of::<u128>(),
            Self::Runs(r) => r.bytes(),
        }
    }
}

impl replay_columnar::store::RowKeys for CompactKeys {
    #[inline]
    fn row_key(&self, slot: u32) -> u128 {
        match self {
            Self::U32(v) => u128::from(v[slot as usize]),
            Self::U64(v) => u128::from(v[slot as usize]),
            Self::U128(v) => v[slot as usize],
            Self::Runs(r) => r.get(slot as usize).unwrap_or(0),
        }
    }
}

#[derive(Debug, Default)]
pub struct KeyMap {
    keys: CompactKeys,
    index: OnceLock<KeyIndex>,
}

pub enum KeyMapIter<'a> {
    U32(std::slice::Iter<'a, u32>),
    U64(std::slice::Iter<'a, u64>),
    U128(std::slice::Iter<'a, u128>),
    Runs { runs: &'a [KeyRun], idx: usize, off: u32, left: usize },
}

impl Iterator for KeyMapIter<'_> {
    type Item = Key;

    #[inline]
    fn next(&mut self) -> Option<Key> {
        match self {
            Self::U32(it) => it.next().map(|&k| u128::from(k)),
            Self::U64(it) => it.next().map(|&k| u128::from(k)),
            Self::U128(it) => it.next().copied(),
            Self::Runs { runs, idx, off, left } => {
                let run = runs.get(*idx)?;
                let val = u128::from(run.start + u64::from(*off));
                *off += 1;
                *left -= 1;
                if *off == run.len {
                    *idx += 1;
                    *off = 0;
                }
                Some(val)
            }
        }
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        match self {
            Self::U32(it) => it.size_hint(),
            Self::U64(it) => it.size_hint(),
            Self::U128(it) => it.size_hint(),
            Self::Runs { left, .. } => (*left, Some(*left)),
        }
    }
}

impl ExactSizeIterator for KeyMapIter<'_> {}

impl KeyMap {
    pub fn new(keys: Vec<Key>) -> Self {
        Self { keys: CompactKeys::from_keys(keys), index: OnceLock::new() }
    }

    #[inline]
    pub fn iter(&self) -> KeyMapIter<'_> {
        match &self.keys {
            CompactKeys::U32(v) => KeyMapIter::U32(v.iter()),
            CompactKeys::U64(v) => KeyMapIter::U64(v.iter()),
            CompactKeys::U128(v) => KeyMapIter::U128(v.iter()),
            CompactKeys::Runs(r) => KeyMapIter::Runs { runs: &r.runs, idx: 0, off: 0, left: r.total },
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.keys.len() == 0
    }

    #[inline]
    pub fn key(&self, ordinal: usize) -> Option<Key> {
        self.keys.get(ordinal)
    }

    pub fn fill_live_keys(&self, live_words: &[u64], out: &mut [Key]) {
        match &self.keys {
            CompactKeys::U32(v) => {
                let len = v.len().min(out.len());
                for (wi, &word) in live_words.iter().enumerate() {
                    let mut left = word;
                    let base = wi * 64;
                    while left != 0 {
                        let bit = left.trailing_zeros() as usize;
                        left &= left - 1;
                        let slot = base + bit;
                        if slot < len {
                            out[slot] = u128::from(v[slot]);
                        }
                    }
                }
            }
            CompactKeys::U64(v) => {
                let len = v.len().min(out.len());
                for (wi, &word) in live_words.iter().enumerate() {
                    let mut left = word;
                    let base = wi * 64;
                    while left != 0 {
                        let bit = left.trailing_zeros() as usize;
                        left &= left - 1;
                        let slot = base + bit;
                        if slot < len {
                            out[slot] = u128::from(v[slot]);
                        }
                    }
                }
            }
            CompactKeys::U128(v) => {
                let len = v.len().min(out.len());
                for (wi, &word) in live_words.iter().enumerate() {
                    let mut left = word;
                    let base = wi * 64;
                    while left != 0 {
                        let bit = left.trailing_zeros() as usize;
                        left &= left - 1;
                        let slot = base + bit;
                        if slot < len {
                            out[slot] = v[slot];
                        }
                    }
                }
            }
            CompactKeys::Runs(r) => {
                let len = r.total.min(out.len());
                let runs = &r.runs;
                let mut ridx = 0usize;
                for (wi, &word) in live_words.iter().enumerate() {
                    let mut left = word;
                    let base = wi * 64;
                    while left != 0 {
                        let bit = left.trailing_zeros() as usize;
                        left &= left - 1;
                        let slot = base + bit;
                        if slot < len {
                            let ord = slot as u32;
                            while ridx + 1 < runs.len() && runs[ridx + 1].first_ord <= ord {
                                ridx += 1;
                            }
                            let run = runs[ridx];
                            out[slot] = u128::from(run.start + u64::from(ord - run.first_ord));
                        }
                    }
                }
            }
        }
    }

    pub fn ordinal(&self, key: Key) -> Option<u32> {
        if let CompactKeys::Runs(r) = &self.keys
            && r.sorted
        {
            return r.find_sorted(key);
        }
        self.index.get_or_init(|| KeyIndex::from_slots(&self.keys, 0..self.keys.len() as u32, self.keys.len())).find(key, &self.keys)
    }

    pub fn same_keys_prefix(&self, other: &KeyMap) -> usize {
        if std::ptr::eq(self, other) {
            return self.len();
        }
        match (&self.keys, &other.keys) {
            (CompactKeys::Runs(a), CompactKeys::Runs(b)) => {
                if a.runs == b.runs {
                    return a.total;
                }
                let mut matched = 0usize;
                for (ra, rb) in a.runs.iter().zip(&b.runs) {
                    if ra == rb {
                        matched += ra.len as usize;
                    } else if ra.first_ord == rb.first_ord && ra.start == rb.start {
                        matched += ra.len.min(rb.len) as usize;
                        break;
                    } else {
                        break;
                    }
                }
                matched
            }
            (CompactKeys::U32(a), CompactKeys::U32(b)) => {
                let n = a.len().min(b.len());
                if a[..n] == b[..n] {
                    return n;
                }
                let mut i = 0usize;
                while i + 8 <= n && a[i..i + 8] == b[i..i + 8] {
                    i += 8;
                }
                while i < n && a[i] == b[i] {
                    i += 1;
                }
                i
            }
            (CompactKeys::U64(a), CompactKeys::U64(b)) => {
                let n = a.len().min(b.len());
                if a[..n] == b[..n] {
                    return n;
                }
                let mut i = 0usize;
                while i + 8 <= n && a[i..i + 8] == b[i..i + 8] {
                    i += 8;
                }
                while i < n && a[i] == b[i] {
                    i += 1;
                }
                i
            }
            (CompactKeys::U128(a), CompactKeys::U128(b)) => {
                let n = a.len().min(b.len());
                if a[..n] == b[..n] {
                    return n;
                }
                let mut i = 0usize;
                while i < n && a[i] == b[i] {
                    i += 1;
                }
                i
            }
            _ => 0,
        }
    }

    #[inline]
    pub fn matches_keys_8(&self, at: usize, expected: &[Key]) -> bool {
        if expected.len() < 8 || at + 8 > self.len() {
            return false;
        }
        match &self.keys {
            CompactKeys::U32(v) => (0..8).all(|i| u128::from(v[at + i]) == expected[i]),
            CompactKeys::U64(v) => (0..8).all(|i| u128::from(v[at + i]) == expected[i]),
            CompactKeys::U128(v) => v[at..at + 8] == expected[..8],
            CompactKeys::Runs(r) => {
                let ord = at as u32;
                let run = if r.runs.len() == 1 {
                    r.runs[0]
                } else {
                    let idx = r.runs.partition_point(|run| run.first_ord <= ord) - 1;
                    r.runs[idx]
                };
                let off = ord - run.first_ord;
                if off + 8 <= run.len {
                    let base = u128::from(run.start + u64::from(off));
                    (0..8).all(|i| expected[i] == base + i as u128)
                } else {
                    (0..8).all(|i| r.get(at + i) == Some(expected[i]))
                }
            }
        }
    }

    pub fn held(&self) -> usize {
        let index = self.index.get().map_or(0, KeyIndex::bytes);
        self.keys.bytes() + index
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

fn priority(item: &Item) -> u8 {
    match item {
        Item::Epoch { .. } => 0,
        Item::Keys { .. } => 1,
        Item::Page { .. } => 2,
    }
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
        View { tick: &self.tick, store: self.store.read().unwrap_or_else(PoisonError::into_inner) }
    }

    fn write(&self) -> RwLockWriteGuard<'_, Store> {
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
            let mut order: Vec<(u8, u64, Item, u64)> = store
                .entries
                .iter()
                .map(|(item, entry)| (priority(item), entry.tick.load(Ordering::Relaxed), *item, entry.bytes))
                .collect();
            order.sort_unstable_by_key(|&(prio, tick, ..)| (prio, tick));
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

    pub(crate) fn insert_many(&self, items: Vec<(Item, Held, u64)>) {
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
            let mut order: Vec<(u8, u64, Item, u64)> = store
                .entries
                .iter()
                .map(|(item, entry)| (priority(item), entry.tick.load(Ordering::Relaxed), *item, entry.bytes))
                .collect();
            order.sort_unstable_by_key(|&(prio, tick, ..)| (prio, tick));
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

    pub(crate) fn trim_to(&self, target: u64) {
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
