use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};

type Key = (usize, u32, u32);
static GENERATION: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Default)]
pub(super) struct Store {
    scope: (usize, usize),
    daily: bool,
    pub(super) generation: u64,
    pub(super) reset_generation: u64,
    entries: Vec<(Key, i64, bool, u32)>,
    sorted: usize,
    charge: Option<collector_primitives::raw_memory::Charge>,
}

pub(super) static STORE: Mutex<Store> = Mutex::new(Store {
    scope: (0, 0),
    daily: false,
    generation: 0,
    reset_generation: 0,
    entries: Vec::new(),
    sorted: 0,
    charge: None,
});

impl Store {
    pub(super) fn forget(&mut self) {
        self.scope = (0, 0);
        self.daily = false;
        self.generation = 0;
        self.reset_generation = 0;
        self.entries.clear();
        self.sorted = 0;
    }

    pub(super) fn clear_daily(&mut self) {
        self.daily = false;
        self.entries.clear();
        self.sorted = 0;
    }

    pub(super) fn begin(&mut self, scope: (usize, usize), full: bool, daily: bool) {
        if full || self.scope != scope || self.reset_generation == 0 {
            self.entries.clear();
            self.sorted = 0;
            self.generation = GENERATION.fetch_add(1, Ordering::Relaxed);
            self.reset_generation = GENERATION.fetch_add(1, Ordering::Relaxed);
            self.scope = scope;
        } else if self.generation == 0 || (daily && !self.daily) {
            self.entries.clear();
            self.sorted = 0;
            self.generation = GENERATION.fetch_add(1, Ordering::Relaxed);
        }
        self.daily = daily;
        for entry in &mut self.entries {
            entry.2 = false;
        }
    }

    pub(super) fn get(&mut self, key: Key) -> Option<i64> {
        if self.daily {
            return None;
        }
        let at = match self.entries[..self.sorted].binary_search_by_key(&key, |entry| entry.0) {
            Ok(at) => at,
            Err(_) => {
                self.sorted
                    + self.entries[self.sorted..]
                        .iter()
                        .rposition(|entry| entry.0 == key)?
            }
        };
        self.entries[at].2 = true;
        Some(self.entries[at].1)
    }

    pub(super) fn put(&mut self, key: Key, value: i64) {
        if let Ok(at) = self.entries[..self.sorted].binary_search_by_key(&key, |entry| entry.0) {
            (self.entries[at].1, self.entries[at].2) = (value, true);
            return;
        }
        if engine_allocation::advisory(|| engine_allocation::reserve(&mut self.entries, 1)).is_err() {
            if let Some(entry) = self.entries[self.sorted..].iter_mut().rfind(|entry| entry.0 == key) {
                entry.1 = value;
            }
            return;
        }
        let in_order = self.sorted == self.entries.len()
            && self.entries.last().is_none_or(|last| last.0 < key);
        let position = self.entries.len() as u32;
        self.entries.push((key, value, true, position));
        if in_order {
            self.sorted += 1;
        }
    }

    fn settle(&mut self) {
        if self.sorted == self.entries.len() {
            return;
        }
        self.entries.sort_unstable_by_key(|entry| (entry.0, entry.3));
        self.entries.dedup_by(|later, earlier| {
            let same = later.0 == earlier.0;
            if same {
                *earlier = *later;
            }
            same
        });
        self.sorted = self.entries.len();
    }

    pub(super) fn observe_prepared(&mut self, log: &collector_raw::raw::RawLog<{ super::N }>) {
        self.settle();
        for span in log
            .spans
            .iter()
            .filter(|span| span.ok && span.len == 8 && span.mask & (1 << 3) != 0)
        {
            let Some(pointer) = span
                .addr
                .checked_sub(engine_native::cunit_leader::EXPERIENCE)
            else {
                continue;
            };
            let at = self.entries.partition_point(|entry| entry.0.0 < pointer);
            for entry in self.entries[at..]
                .iter_mut()
                .take_while(|entry| entry.0.0 == pointer)
            {
                let start = span.start as usize;
                entry.1 = i64::from_le_bytes(log.bytes[start..start + 8].try_into().unwrap());
                entry.2 = true;
            }
        }
    }

    pub(super) fn touch(&mut self, pointer: usize, character: u32) {
        self.settle();
        let at = self.entries.partition_point(|entry| entry.0.0 < pointer);
        for entry in self.entries[at..]
            .iter_mut()
            .take_while(|entry| entry.0.0 == pointer)
        {
            if entry.0.1 == character {
                entry.2 = true;
            }
        }
    }

    pub(super) fn finish(&mut self, complete: bool) {
        if complete {
            self.settle();
            self.entries.retain(|entry| entry.2);
        } else {
            self.entries.clear();
        }
        self.sorted = self.entries.len();
        if !complete {
            self.generation = GENERATION.fetch_add(1, Ordering::Relaxed);
            self.reset_generation = GENERATION.fetch_add(1, Ordering::Relaxed);
        }
        self.charge.get_or_insert_with(Default::default).set(
            collector_primitives::raw_memory::Capacity {
                auxiliary_vectors: collector_primitives::raw_memory::vector_bytes(&self.entries),
                ..Default::default()
            },
        );
    }
}
