use crate::watch_registry::{Notification, WatchRegistry};
use engine_native::carmy_leader::RetreatBans;
use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};

static WATCHES: WatchRegistry = WatchRegistry::new();
static CALLS: AtomicU64 = AtomicU64::new(0);
static READS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static LEADERS: AtomicUsize = AtomicUsize::new(0);
static STORE: Mutex<Option<Box<Store>>> = Mutex::new(None);

pub fn active() -> usize {
    WATCHES.active()
}

pub fn boundary(invalidate: bool) {
    WATCHES.boundary(invalidate);
}

pub fn prepare(leaders: usize) {
    LEADERS.fetch_max(leaders, Ordering::Relaxed);
    presize();
}

pub fn presize() {
    let leaders = LEADERS.load(Ordering::Relaxed);
    if leaders != 0 {
        WATCHES.offer(leaders);
    }
}

pub fn collect() {
    WATCHES.collect();
}

pub fn forwarder(enabled: bool) {
    WATCHES.set_enabled(cfg!(feature = "retreat_ban_changes") && enabled);
}

/// Free the watch tables once the forwarding patches were removed and
/// drained after the last capture.
///
/// # Safety
/// No notification may still hold a table.
pub unsafe fn release() {
    unsafe { WATCHES.release() };
}

pub fn forwarded(leader: usize) -> Notification<'static> {
    CALLS.fetch_add(1, Ordering::Relaxed);
    WATCHES.notify(leader)
}

pub trait Changes {
    fn sequence(&self, leader: usize) -> Option<(u64, u64)>;
}

pub struct Observer;
impl Changes for Observer {
    fn sequence(&self, leader: usize) -> Option<(u64, u64)> {
        WATCHES.sequence(leader)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    pub certificate: (u64, u64),
    pub bans: RetreatBans,
}

#[derive(Default)]
pub struct Store {
    pub held: HashMap<usize, Held>,
}

pub fn take_store() -> Box<Store> {
    match STORE.try_lock() {
        Ok(mut slot) => slot.take().unwrap_or_default(),
        Err(_) => Box::default(),
    }
}

pub fn return_store(store: Box<Store>) {
    if let Ok(mut slot) = STORE.try_lock() {
        *slot = Some(store);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub reused: u64,
    pub read: u64,
    pub refused: u64,
    pub leaders: u64,
}

pub struct Leaders<'a> {
    store: &'a mut Store,
    changes: &'a dyn Changes,
    pending: Vec<(usize, (u64, u64))>,
    carried: Vec<usize>,
    counts: Counts,
}

impl<'a> Leaders<'a> {
    pub fn new(store: &'a mut Store, changes: &'a dyn Changes) -> Self {
        Self {
            store,
            changes,
            pending: Vec::new(),
            carried: Vec::new(),
            counts: Counts::default(),
        }
    }

    pub fn held(&mut self, leader: usize) -> Option<RetreatBans> {
        self.counts.leaders += 1;
        let Some(certificate) = self.changes.sequence(leader) else {
            self.counts.refused += 1;
            return None;
        };
        let held = self
            .store
            .held
            .get(&leader)
            .filter(|held| held.certificate == certificate)
            .map(|held| held.bans);
        if held.is_some() {
            if engine_allocation::reserve(&mut self.carried, 1).is_ok() {
                self.carried.push(leader);
                self.counts.reused += 1;
                return held;
            }
            return None;
        }
        if engine_allocation::reserve(&mut self.pending, 1).is_ok() {
            self.pending.push((leader, certificate));
        }
        None
    }

    pub fn finish(
        mut self,
        results: impl Iterator<Item = Result<Option<RetreatBans>, &'static str>>,
    ) -> Counts {
        self.pending.sort_unstable_by_key(|entry| entry.0);
        self.carried.sort_unstable();
        let mut fresh: Vec<(usize, Held)> = Vec::new();
        for bans in results.filter_map(|result| result.ok().flatten()) {
            let Ok(at) = self
                .pending
                .binary_search_by_key(&bans.leader, |entry| entry.0)
            else {
                continue;
            };
            let (leader, certificate) = self.pending[at];
            self.counts.read += 1;
            if engine_allocation::reserve(&mut fresh, 1).is_ok() {
                fresh.push((leader, Held { certificate, bans }));
            }
        }
        let carried = &self.carried;
        self.store
            .held
            .retain(|leader, _| carried.binary_search(leader).is_ok());
        if engine_allocation::reserve_map(&mut self.store.held, fresh.len()).is_ok() {
            self.store.held.extend(fresh);
        }
        self.counts
    }
}

pub fn record(counts: &Counts) {
    for (target, value) in READS
        .iter()
        .zip([counts.reused, counts.read, counts.refused])
    {
        target.fetch_add(value, Ordering::Relaxed);
    }
    if counts.leaders != 0 {
        LEADERS.fetch_max(counts.leaders as usize, Ordering::Relaxed);
    }
}

pub fn failed() {
    READS[3].fetch_add(1, Ordering::Relaxed);
}
