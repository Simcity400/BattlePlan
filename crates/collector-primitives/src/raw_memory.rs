
use std::mem::size_of;
use std::sync::Mutex;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Capacity {
    pub payload_vectors: u64,
    pub auxiliary_vectors: u64,
    pub index_vectors: u64,
    pub index_map_entries_lower_bound: u64,
}

impl Capacity {
    fn total(self) -> u64 {
        self.payload_vectors
            + self.auxiliary_vectors
            + self.index_vectors
            + self.index_map_entries_lower_bound
    }

    fn replace(&mut self, previous: Self, next: Self) {
        self.payload_vectors =
            self.payload_vectors - previous.payload_vectors + next.payload_vectors;
        self.auxiliary_vectors =
            self.auxiliary_vectors - previous.auxiliary_vectors + next.auxiliary_vectors;
        self.index_vectors = self.index_vectors - previous.index_vectors + next.index_vectors;
        self.index_map_entries_lower_bound = self.index_map_entries_lower_bound
            - previous.index_map_entries_lower_bound
            + next.index_map_entries_lower_bound;
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Snapshot {
    pub current: Capacity,
    pub allocated_index_owners: u64,
    pub peak_total_lower_bound: u64,
}

#[derive(Debug)]
pub struct Tracker {
    snapshot: Mutex<Snapshot>,
    #[cfg(test)]
    updates: std::sync::atomic::AtomicU64,
}

impl Default for Tracker {
    fn default() -> Self {
        Self::new()
    }
}

impl Tracker {
    pub const fn new() -> Self {
        Self {
            snapshot: Mutex::new(Snapshot {
                current: Capacity {
                    payload_vectors: 0,
                    auxiliary_vectors: 0,
                    index_vectors: 0,
                    index_map_entries_lower_bound: 0,
                },
                allocated_index_owners: 0,
                peak_total_lower_bound: 0,
            }),
            #[cfg(test)]
            updates: std::sync::atomic::AtomicU64::new(0),
        }
    }

    fn replace(&self, previous: Capacity, next: Capacity) {
        #[cfg(test)]
        self.updates
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut snapshot = self
            .snapshot
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        match (previous.index_vectors != 0, next.index_vectors != 0) {
            (false, true) => snapshot.allocated_index_owners += 1,
            (true, false) => snapshot.allocated_index_owners -= 1,
            _ => {}
        }
        snapshot.current.replace(previous, next);
        snapshot.peak_total_lower_bound = snapshot
            .peak_total_lower_bound
            .max(snapshot.current.total());
    }

    pub fn snapshot(&self) -> Snapshot {
        *self
            .snapshot
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }
}

static TRACKER: Tracker = Tracker::new();

#[derive(Debug)]
pub struct Charge {
    tracker: &'static Tracker,
    capacity: Capacity,
}

impl Default for Charge {
    fn default() -> Self {
        Self::empty_on(&TRACKER)
    }
}

impl Charge {
    pub fn empty_on(tracker: &'static Tracker) -> Self {
        Self {
            tracker,
            capacity: Capacity::default(),
        }
    }

    pub fn tracker(&self) -> &'static Tracker {
        self.tracker
    }

    pub fn set(&mut self, capacity: Capacity) {
        if capacity != self.capacity {
            self.tracker.replace(self.capacity, capacity);
            self.capacity = capacity;
        }
    }
}

impl Drop for Charge {
    fn drop(&mut self) {
        self.set(Capacity::default());
    }
}

pub fn vector_bytes<T>(values: &Vec<T>) -> u64 {
    values.capacity() as u64 * size_of::<T>() as u64
}
