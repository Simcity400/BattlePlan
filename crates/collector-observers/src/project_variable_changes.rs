use crate::country_input_changes::{self, ProjectMark};
use collector_primitives::asymmetric::{FlightGate, FlightGuard};
use std::{
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
    sync::{
        RwLock, RwLockReadGuard,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
};

const BLOOM_WORDS: usize = 32768;
const BLOOM_MASK: usize = BLOOM_WORDS * 64 - 1;
static FLIGHT: FlightGate = FlightGate::new(0);
static COUNT: AtomicUsize = AtomicUsize::new(0);
static BLOOM: [AtomicU64; BLOOM_WORDS] = [const { AtomicU64::new(0) }; BLOOM_WORDS];

#[inline(always)]
fn bloom_bits(store: usize) -> (usize, u64, usize, u64) {
    let mut hash = (store as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    hash ^= hash >> 32;
    let first = (hash as usize) & BLOOM_MASK;
    let second = ((hash >> 24) as usize) & BLOOM_MASK;
    (first >> 6, 1_u64 << (first & 63), second >> 6, 1_u64 << (second & 63))
}

#[inline(always)]
fn bloom_contains(store: usize) -> bool {
    let (w0, m0, w1, m1) = bloom_bits(store);
    (BLOOM[w0].load(Ordering::Relaxed) & m0 != 0) && (BLOOM[w1].load(Ordering::Relaxed) & m1 != 0)
}

fn bloom_insert(store: usize) {
    let (w0, m0, w1, m1) = bloom_bits(store);
    BLOOM[w0].fetch_or(m0, Ordering::SeqCst);
    BLOOM[w1].fetch_or(m1, Ordering::SeqCst);
}

#[derive(Default)]
struct FastHasher(u64);

impl Hasher for FastHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut state = self.0;
        for &byte in bytes {
            state = (state ^ u64::from(byte)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        self.0 = state;
    }

    #[inline]
    fn write_usize(&mut self, value: usize) {
        self.0 = (self.0 ^ (value as u64)).wrapping_mul(0x517c_c1b7_2722_0a95);
        self.0 ^= self.0 >> 32;
    }
}

type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FastHasher>>;

struct Entry {
    owner: u32,
    id: u32,
    born_quiet: AtomicBool,
    revision: AtomicU64,
    active: AtomicUsize,
    pending_revision: AtomicU64,
    pending_active: AtomicUsize,
}
static OWNERS: RwLock<Option<FastMap<usize, Entry>>> = RwLock::new(None);
static EPOCH: AtomicU64 = AtomicU64::new(0);
static GLOBAL_CHANGE: AtomicU64 = AtomicU64::new(0);
static GLOBAL_ACTIVE: AtomicUsize = AtomicUsize::new(0);
static CONTENDED_ACTIVE: AtomicUsize = AtomicUsize::new(0);
static ENABLED: AtomicBool = AtomicBool::new(false);

#[inline]
fn certified_stamp(revision: &AtomicU64, active: &AtomicUsize) -> Option<(u64, u64)> {
    if CONTENDED_ACTIVE.load(Ordering::SeqCst) != 0 {
        return None;
    }
    let epoch = EPOCH.load(Ordering::SeqCst);
    let rev = revision.load(Ordering::SeqCst);
    (CONTENDED_ACTIVE.load(Ordering::SeqCst) == 0
        && active.load(Ordering::SeqCst) == 0
        && EPOCH.load(Ordering::SeqCst) == epoch)
        .then_some((epoch, rev))
}

pub fn global_quiet() -> Option<(u64, u64)> {
    if !ENABLED.load(Ordering::Acquire)
        || !PROJECT_HOOKS.load(Ordering::Acquire)
        || GLOBAL_ACTIVE.load(Ordering::SeqCst) != 0
    {
        return None;
    }
    FLIGHT.quiet_epoch()?;
    let change = GLOBAL_CHANGE.load(Ordering::SeqCst);
    let epoch = EPOCH.load(Ordering::SeqCst);
    if GLOBAL_ACTIVE.load(Ordering::SeqCst) != 0
        || GLOBAL_CHANGE.load(Ordering::SeqCst) != change
        || FLIGHT.quiet_epoch().is_none()
    {
        return None;
    }
    Some((epoch, change))
}

pub fn enabled(value: bool) {
    ENABLED.store(value, Ordering::SeqCst);
    invalidate();
}

fn finalize_born_quiet(store: usize, owner: u32, id: u32) -> Option<(u64, u64)> {
    FLIGHT.quiet_epoch()?;
    let entries = OWNERS.try_read().ok()?;
    let entry = entries.as_ref()?.get(&store)?;
    if entry.owner != owner || entry.id != id {
        return None;
    }
    entry.born_quiet.store(true, Ordering::SeqCst);
    certified_stamp(&entry.revision, &entry.active)
}

pub fn register(store: usize, owner: u32, id: u32) -> Option<(u64, u64)> {
    if !ENABLED.load(Ordering::SeqCst) {
        return None;
    }
    if let Ok(entries) = OWNERS.try_read()
        && let Some(entry) = entries.as_ref().and_then(|entries| entries.get(&store))
        && entry.owner == owner
        && entry.id == id
    {
        if entry.born_quiet.load(Ordering::SeqCst) {
            return certified_stamp(&entry.revision, &entry.active);
        }
        drop(entries);
        return finalize_born_quiet(store, owner, id);
    }
    {
        let mut entries = OWNERS.try_write().ok()?;
        let entries = entries.get_or_insert_with(FastMap::default);
        if !entries.contains_key(&store) {
            engine_allocation::reserve_map(entries, 1).ok()?;
            entries.insert(
                store,
                Entry {
                    owner,
                    id,
                    born_quiet: AtomicBool::new(false),
                    revision: AtomicU64::new(0),
                    active: AtomicUsize::new(0),
                    pending_revision: AtomicU64::new(0),
                    pending_active: AtomicUsize::new(0),
                },
            );
            bloom_insert(store);
            COUNT.store(entries.len(), Ordering::SeqCst);
        }
        let entry = entries.get_mut(&store)?;
        if entry.owner != owner || entry.id != id {
            entry.owner = owner;
            entry.id = id;
            entry.revision.fetch_add(1, Ordering::SeqCst);
            entry.pending_revision.fetch_add(1, Ordering::SeqCst);
            GLOBAL_CHANGE.fetch_add(1, Ordering::SeqCst);
        }
        if entry.born_quiet.load(Ordering::SeqCst) {
            return certified_stamp(&entry.revision, &entry.active);
        }
    }
    finalize_born_quiet(store, owner, id)
}

pub fn register_batch(items: &[(usize, u32, u32)]) -> bool {
    if items.is_empty() {
        return true;
    }
    if !ENABLED.load(Ordering::SeqCst) {
        return false;
    }
    let mut needs_quiet = false;
    {
        let Ok(mut entries) = OWNERS.try_write() else {
            return false;
        };
        let entries = entries.get_or_insert_with(FastMap::default);
        if engine_allocation::reserve_map(entries, items.len()).is_err() {
            return false;
        }
        for &(store, owner, id) in items {
            let entry = match entries.entry(store) {
                std::collections::hash_map::Entry::Occupied(held) => held.into_mut(),
                std::collections::hash_map::Entry::Vacant(free) => {
                    bloom_insert(store);
                    free.insert(Entry {
                        owner,
                        id,
                        born_quiet: AtomicBool::new(false),
                        revision: AtomicU64::new(0),
                        active: AtomicUsize::new(0),
                        pending_revision: AtomicU64::new(0),
                        pending_active: AtomicUsize::new(0),
                    })
                }
            };
            if entry.owner != owner || entry.id != id {
                entry.owner = owner;
                entry.id = id;
                entry.revision.fetch_add(1, Ordering::SeqCst);
                entry.pending_revision.fetch_add(1, Ordering::SeqCst);
                GLOBAL_CHANGE.fetch_add(1, Ordering::SeqCst);
            }
            if !entry.born_quiet.load(Ordering::SeqCst) {
                needs_quiet = true;
            }
        }
        COUNT.store(entries.len(), Ordering::SeqCst);
    }
    if !needs_quiet {
        return true;
    }
    if FLIGHT.quiet_epoch().is_none() {
        return false;
    }
    let Ok(entries) = OWNERS.try_read() else {
        return false;
    };
    let Some(entries) = entries.as_ref() else {
        return false;
    };
    for &(store, owner, id) in items {
        let Some(entry) = entries.get(&store) else {
            return false;
        };
        if entry.owner != owner || entry.id != id {
            return false;
        }
        entry.born_quiet.store(true, Ordering::SeqCst);
        if certified_stamp(&entry.revision, &entry.active).is_none() {
            return false;
        }
    }
    true
}

pub struct Write {
    _flight: FlightGuard<'static>,
    entries: Option<RwLockReadGuard<'static, Option<FastMap<usize, Entry>>>>,
    store: usize,
    contended: bool,
    _mark: Option<ProjectMark<'static>>,
}
impl Drop for Write {
    fn drop(&mut self) {
        if let Some(entry) = self
            .entries
            .as_ref()
            .and_then(|entries| entries.as_ref())
            .and_then(|entries| entries.get(&self.store))
        {
            entry.revision.fetch_add(1, Ordering::SeqCst);
            GLOBAL_CHANGE.fetch_add(1, Ordering::SeqCst);
            entry.active.fetch_sub(1, Ordering::SeqCst);
            GLOBAL_ACTIVE.fetch_sub(1, Ordering::SeqCst);
        } else if self.contended {
            EPOCH.fetch_add(1, Ordering::SeqCst);
            GLOBAL_CHANGE.fetch_add(1, Ordering::SeqCst);
            CONTENDED_ACTIVE.fetch_sub(1, Ordering::SeqCst);
            GLOBAL_ACTIVE.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

#[inline]
pub fn writing(store: usize) -> Write {
    let flight = FLIGHT.enter(false);
    if COUNT.load(Ordering::Relaxed) == 0 || !bloom_contains(store) {
        return Write {
            _flight: flight,
            entries: None,
            store,
            contended: false,
            _mark: None,
        };
    }
    writing_slow(flight, store)
}

#[cold]
#[inline(never)]
fn writing_slow(flight: FlightGuard<'static>, store: usize) -> Write {
    match OWNERS.try_read() {
        Ok(entries) => {
            if let Some(entry) = entries.as_ref().and_then(|entries| entries.get(&store)) {
                GLOBAL_ACTIVE.fetch_add(1, Ordering::SeqCst);
                entry.active.fetch_add(1, Ordering::SeqCst);
                entry.revision.fetch_add(1, Ordering::SeqCst);
                GLOBAL_CHANGE.fetch_add(1, Ordering::SeqCst);
                let mark = country_input_changes::project_variables_written(Some(entry.owner));
                Write {
                    _flight: flight,
                    entries: Some(entries),
                    store,
                    contended: false,
                    _mark: Some(mark),
                }
            } else {
                drop(entries);
                Write {
                    _flight: flight,
                    entries: None,
                    store,
                    contended: false,
                    _mark: None,
                }
            }
        }
        Err(_) => {
            CONTENDED_ACTIVE.fetch_add(1, Ordering::SeqCst);
            GLOBAL_ACTIVE.fetch_add(1, Ordering::SeqCst);
            EPOCH.fetch_add(1, Ordering::SeqCst);
            GLOBAL_CHANGE.fetch_add(1, Ordering::SeqCst);
            Write {
                _flight: flight,
                entries: None,
                store,
                contended: true,
                _mark: Some(country_input_changes::project_variables_written(None)),
            }
        }
    }
}

pub fn invalidate() {
    EPOCH.fetch_add(1, Ordering::SeqCst);
    GLOBAL_CHANGE.fetch_add(1, Ordering::SeqCst);
    drop(country_input_changes::project_variables_written(None));
}

pub fn retain_live(mut keep: impl FnMut(u32, u32) -> bool) {
    if let Ok(entries) = OWNERS.try_read() {
        let Some(entries) = entries.as_ref() else {
            return;
        };
        if entries.values().all(|entry| keep(entry.owner, entry.id)) {
            return;
        }
    }
    if let Ok(mut entries) = OWNERS.try_write()
        && let Some(entries) = entries.as_mut()
    {
        let before = entries.len();
        entries.retain(|_, entry| keep(entry.owner, entry.id));
        if entries.len() != before {
            EPOCH.fetch_add(1, Ordering::SeqCst);
            GLOBAL_CHANGE.fetch_add(1, Ordering::SeqCst);
        }
        COUNT.store(entries.len(), Ordering::SeqCst);
    }
}

pub struct StampReader(RwLockReadGuard<'static, Option<FastMap<usize, Entry>>>);

pub fn stamp_reader() -> Option<StampReader> {
    OWNERS.try_read().ok().map(StampReader)
}

impl StampReader {
    #[inline]
    pub fn stamps(
        &self,
        store: usize,
        owner: u32,
        id: u32,
    ) -> Option<(Option<(u64, u64)>, Option<(u64, u64)>)> {
        let enabled = ENABLED.load(Ordering::Acquire);
        let project_hooks = PROJECT_HOOKS.load(Ordering::Acquire);
        let entry = self.0.as_ref().and_then(|entries| entries.get(&store));
        if enabled {
            let entry = entry.filter(|entry| {
                entry.owner == owner
                    && entry.id == id
                    && entry.born_quiet.load(Ordering::Acquire)
            })?;
            if CONTENDED_ACTIVE.load(Ordering::Acquire) != 0 {
                return Some((None, None));
            }
            let epoch = EPOCH.load(Ordering::Acquire);
            let rev = entry.revision.load(Ordering::Acquire);
            let pending_rev = if project_hooks {
                entry.pending_revision.load(Ordering::Acquire)
            } else {
                0
            };
            std::sync::atomic::fence(Ordering::SeqCst);
            let ok_global = CONTENDED_ACTIVE.load(Ordering::Relaxed) == 0
                && EPOCH.load(Ordering::Relaxed) == epoch;
            let stamp = (ok_global && entry.active.load(Ordering::Relaxed) == 0)
                .then_some((epoch, rev));
            let pending_stamp = (project_hooks
                && ok_global
                && entry.pending_active.load(Ordering::Relaxed) == 0)
                .then_some((epoch, pending_rev));
            return Some((stamp, pending_stamp));
        }
        let pending_stamp = if !project_hooks {
            None
        } else {
            entry
                .filter(|entry| entry.born_quiet.load(Ordering::Acquire))
                .and_then(|entry| certified_stamp(&entry.pending_revision, &entry.pending_active))
        };
        Some((None, pending_stamp))
    }
}

static PROJECT_HOOKS: AtomicBool = AtomicBool::new(false);
pub fn project_hooks_enabled(value: bool) {
    PROJECT_HOOKS.store(value, Ordering::SeqCst);
    EPOCH.fetch_add(1, Ordering::SeqCst);
    GLOBAL_CHANGE.fetch_add(1, Ordering::SeqCst);
}
pub fn pending_stamp(store: usize) -> Option<(u64, u64)> {
    if !PROJECT_HOOKS.load(Ordering::SeqCst) {
        return None;
    }
    let entries = OWNERS.try_read().ok()?;
    let entry = entries.as_ref()?.get(&store)?;
    if !entry.born_quiet.load(Ordering::SeqCst) {
        return None;
    }
    certified_stamp(&entry.pending_revision, &entry.pending_active)
}
pub struct ProjectWrite {
    _flight: FlightGuard<'static>,
    entries: Option<RwLockReadGuard<'static, Option<FastMap<usize, Entry>>>>,
    store: usize,
    contended: bool,
}
impl Drop for ProjectWrite {
    fn drop(&mut self) {
        if let Some(entry) = self
            .entries
            .as_ref()
            .and_then(|entries| entries.as_ref())
            .and_then(|entries| entries.get(&self.store))
        {
            entry.pending_revision.fetch_add(1, Ordering::SeqCst);
            GLOBAL_CHANGE.fetch_add(1, Ordering::SeqCst);
            entry.pending_active.fetch_sub(1, Ordering::SeqCst);
            GLOBAL_ACTIVE.fetch_sub(1, Ordering::SeqCst);
        } else if self.contended {
            EPOCH.fetch_add(1, Ordering::SeqCst);
            GLOBAL_CHANGE.fetch_add(1, Ordering::SeqCst);
            CONTENDED_ACTIVE.fetch_sub(1, Ordering::SeqCst);
            GLOBAL_ACTIVE.fetch_sub(1, Ordering::SeqCst);
        }
    }
}
pub fn writing_project(project: usize) -> ProjectWrite {
    let flight = FLIGHT.enter(false);
    let store = project
        .checked_add(engine_projects::nproject_cproject::VARIABLES)
        .unwrap_or(0);
    if COUNT.load(Ordering::Relaxed) == 0 || !bloom_contains(store) {
        return ProjectWrite {
            _flight: flight,
            entries: None,
            store,
            contended: false,
        };
    }
    match OWNERS.try_read() {
        Ok(entries) => {
            if let Some(entry) = entries.as_ref().and_then(|entries| entries.get(&store)) {
                GLOBAL_ACTIVE.fetch_add(1, Ordering::SeqCst);
                entry.pending_active.fetch_add(1, Ordering::SeqCst);
                entry.pending_revision.fetch_add(1, Ordering::SeqCst);
                GLOBAL_CHANGE.fetch_add(1, Ordering::SeqCst);
                ProjectWrite {
                    _flight: flight,
                    entries: Some(entries),
                    store,
                    contended: false,
                }
            } else {
                drop(entries);
                ProjectWrite {
                    _flight: flight,
                    entries: None,
                    store,
                    contended: false,
                }
            }
        }
        Err(_) => {
            CONTENDED_ACTIVE.fetch_add(1, Ordering::SeqCst);
            GLOBAL_ACTIVE.fetch_add(1, Ordering::SeqCst);
            EPOCH.fetch_add(1, Ordering::SeqCst);
            GLOBAL_CHANGE.fetch_add(1, Ordering::SeqCst);
            ProjectWrite {
                _flight: flight,
                entries: None,
                store,
                contended: true,
            }
        }
    }
}

pub struct Reset {
    _flight: FlightGuard<'static>,
    entries: Option<RwLockReadGuard<'static, Option<FastMap<usize, Entry>>>>,
    owner: Option<u32>,
}
pub fn resetting() -> Reset {
    let flight = FLIGHT.enter(false);
    CONTENDED_ACTIVE.fetch_add(1, Ordering::SeqCst);
    GLOBAL_ACTIVE.fetch_add(1, Ordering::SeqCst);
    invalidate();
    Reset {
        _flight: flight,
        entries: None,
        owner: None,
    }
}
pub(crate) fn resetting_owner(owner: Option<u32>) -> Reset {
    let Some(owner) = owner else {
        return resetting();
    };
    let flight = FLIGHT.enter(false);
    match OWNERS.try_read() {
        Ok(entries) => {
            GLOBAL_ACTIVE.fetch_add(1, Ordering::SeqCst);
            if let Some(map) = entries.as_ref() {
                let mut touched = false;
                for entry in map.values() {
                    if entry.owner == owner {
                        entry.active.fetch_add(1, Ordering::SeqCst);
                        entry.pending_active.fetch_add(1, Ordering::SeqCst);
                        entry.revision.fetch_add(1, Ordering::SeqCst);
                        entry.pending_revision.fetch_add(1, Ordering::SeqCst);
                        touched = true;
                    }
                }
                if touched {
                    GLOBAL_CHANGE.fetch_add(1, Ordering::SeqCst);
                }
            }
            Reset {
                _flight: flight,
                entries: Some(entries),
                owner: Some(owner),
            }
        }
        Err(_) => {
            CONTENDED_ACTIVE.fetch_add(1, Ordering::SeqCst);
            GLOBAL_ACTIVE.fetch_add(1, Ordering::SeqCst);
            invalidate();
            Reset {
                _flight: flight,
                entries: None,
                owner: None,
            }
        }
    }
}
impl Drop for Reset {
    fn drop(&mut self) {
        if let (Some(owner), Some(entries)) = (self.owner, self.entries.as_ref()) {
            if let Some(map) = entries.as_ref() {
                let mut touched = false;
                for entry in map.values() {
                    if entry.owner == owner {
                        entry.revision.fetch_add(1, Ordering::SeqCst);
                        entry.pending_revision.fetch_add(1, Ordering::SeqCst);
                        entry.active.fetch_sub(1, Ordering::SeqCst);
                        entry.pending_active.fetch_sub(1, Ordering::SeqCst);
                        touched = true;
                    }
                }
                if touched {
                    GLOBAL_CHANGE.fetch_add(1, Ordering::SeqCst);
                }
            }
            GLOBAL_ACTIVE.fetch_sub(1, Ordering::SeqCst);
        } else {
            invalidate();
            CONTENDED_ACTIVE.fetch_sub(1, Ordering::SeqCst);
            GLOBAL_ACTIVE.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn contended_project_and_variable_writers_withhold_stamps_until_drop_and_invalidate() {
        let _serial = SERIAL.lock().unwrap();
        let was_enabled = ENABLED.load(Ordering::SeqCst);
        let was_hooks = PROJECT_HOOKS.load(Ordering::SeqCst);
        enabled(true);
        project_hooks_enabled(true);
        let project_a = 0x2000_usize;
        let store_a = project_a + engine_projects::nproject_cproject::VARIABLES;
        let initial_var = register(store_a, 11, 1).expect("registered project A");
        let initial_pending = pending_stamp(store_a).expect("pending stamp for project A");

        let owner_write_lock = OWNERS.try_write().unwrap();
        let contended_project = writing_project(project_a);
        drop(owner_write_lock);

        assert!(pending_stamp(store_a).is_none());
        assert!(register(store_a, 11, 1).is_none());
        assert_eq!(
            stamp_reader().unwrap().stamps(store_a, 11, 1),
            Some((None, None))
        );
        assert!(global_quiet().is_none());
        drop(contended_project);

        let after_project = pending_stamp(store_a).expect("pending stamp after contended drop");
        assert_ne!(after_project, initial_pending);
        let after_project_var = register(store_a, 11, 1).expect("var stamp after contended drop");
        assert_ne!(after_project_var, initial_var);

        let owner_write_lock = OWNERS.try_write().unwrap();
        let contended_var = writing(store_a);
        drop(owner_write_lock);

        assert!(register(store_a, 11, 1).is_none());
        assert!(pending_stamp(store_a).is_none());
        assert_eq!(
            stamp_reader().unwrap().stamps(store_a, 11, 1),
            Some((None, None))
        );
        assert!(global_quiet().is_none());
        drop(contended_var);

        let after_var = register(store_a, 11, 1).expect("var stamp after contended var drop");
        assert_ne!(after_var, after_project_var);
        let after_var_pending =
            pending_stamp(store_a).expect("pending stamp after contended var drop");
        assert_ne!(after_var_pending, after_project);

        let reset = resetting();
        assert!(register(store_a, 11, 1).is_none());
        assert!(pending_stamp(store_a).is_none());
        assert_eq!(
            stamp_reader().unwrap().stamps(store_a, 11, 1),
            Some((None, None))
        );
        assert!(global_quiet().is_none());
        drop(reset);

        let after_reset = register(store_a, 11, 1).expect("var stamp after reset drop");
        assert_ne!(after_reset, after_var);
        let after_reset_pending = pending_stamp(store_a).expect("pending stamp after reset drop");
        assert_ne!(after_reset_pending, after_var_pending);

        retain_live(|owner, id| owner != 11 || id != 1);
        enabled(was_enabled);
        project_hooks_enabled(was_hooks);
    }
}
