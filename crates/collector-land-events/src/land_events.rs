use collector_hooks::hook::Hook;
use collector_observers::opinion_changes::Padded;
use collector_primitives::spill_stack::SpillStack;
use engine_land_inputs::{land_edges as edges, land_events as native};
use engine_native_memory::Memory;
use std::{
    cell::Cell,
    ops::Range,
    ptr,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicPtr, AtomicU64, AtomicUsize, Ordering},
    },
};

struct Storage {
    words: Vec<AtomicU64>,
    _charge: collector_primitives::raw_memory::Charge,
}
impl Storage {
    fn new(words: Vec<AtomicU64>, mut charge: collector_primitives::raw_memory::Charge) -> Self {
        charge.set(collector_primitives::raw_memory::Capacity {
            payload_vectors: collector_primitives::raw_memory::vector_bytes(&words),
            ..Default::default()
        });
        Self {
            words,
            _charge: charge,
        }
    }
}
#[derive(Default)]
struct LogSwap {
    current: Option<Box<Storage>>,
    next: Option<Box<Storage>>,
    retired: Option<Box<Storage>>,
}
static TAP_IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);
static TAP_ESCAPED_UNWINDS: AtomicU64 = AtomicU64::new(0);
const TAP_UNWIND_RETENTION: &str = "land verdict resolver escaped unwind; collector retained";
const CALL_UNWIND_RETENTION: &str = "land callback escaped unwind; collector retained";
static BASE: AtomicUsize = AtomicUsize::new(0);
const STORAGE_FAILED: &str = "land event storage allocation failed";

pub(crate) struct Observer {
    tap_in_flight: &'static AtomicUsize,
    tap_unwinds: &'static AtomicU64,
    log_swap: Mutex<LogSwap>,
    log: AtomicPtr<Storage>,
    log_capacity: AtomicUsize,
    log_required: AtomicUsize,
    observer_words: AtomicUsize,
    base_words: AtomicUsize,
    resizing: AtomicBool,
    spill: SpillStack<(u64, Vec<u64>)>,
    spilled: Mutex<Vec<(u64, u64)>>,
    storage_lost: AtomicU64,
    cursor: AtomicU64,
    consumed: AtomicU64,
    epoch: AtomicU64,
    observed_epoch: AtomicU64,
    last_hour: AtomicU64,
    enabled: AtomicBool,
    call_escaped_unwinds: AtomicU64,
    active: Padded<AtomicUsize>,
    producers: Padded<AtomicUsize>,
    lost: AtomicU64,
    pub(crate) damage: Mutex<crate::extended::division_damage::Fold>,
}

impl Observer {
    const fn new(tap_in_flight: &'static AtomicUsize, tap_unwinds: &'static AtomicU64) -> Self {
        Self {
            tap_in_flight,
            tap_unwinds,
            log_swap: Mutex::new(LogSwap {
                current: None,
                next: None,
                retired: None,
            }),
            log: AtomicPtr::new(ptr::null_mut()),
            log_capacity: AtomicUsize::new(0),
            log_required: AtomicUsize::new(0),
            observer_words: AtomicUsize::new(0),
            base_words: AtomicUsize::new(0),
            resizing: AtomicBool::new(false),
            spill: SpillStack::new(),
            spilled: Mutex::new(Vec::new()),
            storage_lost: AtomicU64::new(u64::MAX),
            cursor: AtomicU64::new(0),
            consumed: AtomicU64::new(0),
            epoch: AtomicU64::new(1),
            observed_epoch: AtomicU64::new(0),
            last_hour: AtomicU64::new(0),
            enabled: AtomicBool::new(false),
            call_escaped_unwinds: AtomicU64::new(0),
            active: Padded(AtomicUsize::new(0)),
            producers: Padded(AtomicUsize::new(0)),
            lost: AtomicU64::new(0),
            damage: Mutex::new(crate::extended::division_damage::Fold::new()),
        }
    }

    fn spilled(&self) -> std::sync::MutexGuard<'_, Vec<(u64, u64)>> {
        self.spilled.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    fn take_spill(&self, held: &mut Vec<(u64, u64)>, end: u64) -> bool {
        let mut kept = true;
        for (first, words) in self.spill.take() {
            if engine_allocation::reserve(held, words.len()).is_err() {
                if first < end {
                    kept = false;
                } else {
                    self.storage_lost.fetch_min(first, Ordering::SeqCst);
                    self.fail();
                }
                continue;
            }
            held.extend((first..).zip(words));
        }
        kept
    }

    fn prepare_storage(&self) {
        let Ok(mut swap) = self.log_swap.lock() else {
            return;
        };
        drop(swap.retired.take());
        let required = self.log_required.load(Ordering::Relaxed);
        let mut capacity = self.log_capacity.load(Ordering::Acquire);
        if required <= capacity
            || swap
                .next
                .as_ref()
                .is_some_and(|s| s.words.len() >= required)
        {
            return;
        }
        collector_primitives::table_capture::grow_capacity(&mut capacity, required);
        if let Ok(mut words) = engine_allocation::vec(capacity) {
            words.resize_with(capacity, || AtomicU64::new(0));
            if let Ok(next) = engine_allocation::boxed(Storage::new(words, Default::default())) {
                swap.next = Some(next);
            }
        }
    }

    pub(crate) fn install_offered(&self) {
        let Ok(mut swap) = self.log_swap.try_lock() else {
            return;
        };
        if swap.next.is_none() || swap.retired.is_some() {
            return;
        }
        self.resizing.store(true, Ordering::SeqCst);
        if self.producers.load(Ordering::SeqCst) == 0
            && self.cursor.load(Ordering::SeqCst) == self.consumed.load(Ordering::SeqCst)
        {
            let mut next = swap.next.take().unwrap();
            self.log.store(&raw mut *next, Ordering::SeqCst);
            self.log_capacity.store(next.words.len(), Ordering::Release);
            swap.retired = swap.current.replace(next);
        }
        self.resizing.store(false, Ordering::SeqCst);
    }

    fn release(&self) -> Result<(), &'static str> {
        if self.enabled.load(Ordering::SeqCst)
            || self.active.load(Ordering::SeqCst) != 0
            || self.producers.load(Ordering::SeqCst) != 0
            || self.tap_in_flight.load(Ordering::SeqCst) != 0
        {
            return Err("land event storage release before callback quiescence");
        }
        let buffers = {
            let mut swap = self.log_swap.lock().unwrap_or_else(|error| error.into_inner());
            self.log.store(ptr::null_mut(), Ordering::SeqCst);
            self.log_capacity.store(0, Ordering::Release);
            self.log_required.store(0, Ordering::Relaxed);
            self.base_words.store(0, Ordering::Relaxed);
            self.observer_words.store(0, Ordering::Relaxed);
            self.consumed.store(self.cursor.load(Ordering::SeqCst), Ordering::SeqCst);
            self.storage_lost.store(u64::MAX, Ordering::SeqCst);
            drop(self.spill.take());
            self.forget_damage();
            (std::mem::take(&mut *swap), std::mem::take(&mut *self.spilled()))
        };
        drop(buffers);
        Ok(())
    }

    fn log(&self) -> Option<&Storage> {
        unsafe { self.log.load(Ordering::SeqCst).as_ref() }
    }
    fn escaped_unwind_reason(&self) -> Option<&'static str> {
        if self.tap_unwinds.load(Ordering::SeqCst) != 0 {
            Some(TAP_UNWIND_RETENTION)
        } else if self.call_escaped_unwinds.load(Ordering::SeqCst) != 0 {
            Some(CALL_UNWIND_RETENTION)
        } else {
            None
        }
    }
    fn append_at(
        &self,
        size: usize,
        copy: impl FnOnce(u64, &mut dyn FnMut(u64)) -> Result<(), &'static str>,
    ) {
        if self.escaped_unwind_reason().is_some() {
            return;
        }
        struct Producer<'a> {
            observer: &'a Observer,
            uncommitted: bool,
        }
        impl Drop for Producer<'_> {
            fn drop(&mut self) {
                if self.uncommitted {
                    self.observer.fail();
                }
                self.observer.producers.fetch_sub(1, Ordering::SeqCst);
            }
        }
        self.producers.fetch_add(1, Ordering::SeqCst);
        let mut producer = Producer { observer: self, uncommitted: false };
        let first = self.cursor.fetch_add(size as u64, Ordering::SeqCst);
        let consumed = self.consumed.load(Ordering::SeqCst);
        let required = self.cursor.load(Ordering::SeqCst).wrapping_sub(consumed) as usize;
        self.log_required.fetch_max(required.max(size), Ordering::Relaxed);
        let end = first.wrapping_add(size as u64).wrapping_sub(consumed);
        let ring = (!self.resizing.load(Ordering::SeqCst))
            .then(|| self.log())
            .flatten()
            .filter(|log| end <= log.words.len() as u64);
        let Some(log) = ring else {
            let mut words = Vec::new();
            if engine_allocation::advisory(|| engine_allocation::reserve_exact(&mut words, size.max(1)))
                .is_err()
            {
                self.storage_lost.fetch_min(first, Ordering::SeqCst);
                self.fail();
                return;
            }
            words.push(0);
            producer.uncommitted = true;
            let mut written = 1;
            let result = copy(first, &mut |word| {
                if written < size {
                    words.push(word);
                }
                written += 1;
            });
            producer.uncommitted = false;
            if result.is_err() || written != size {
                self.fail();
                return;
            }
            words[0] = size as u64;
            if self.spill.push((first, words)).is_err() {
                self.storage_lost.fetch_min(first, Ordering::SeqCst);
                self.fail();
            }
            return;
        };
        let capacity = log.words.len() as u64;
        producer.uncommitted = true;
        log.words[(first % capacity) as usize].store(0, Ordering::Relaxed);
        let mut written = 1;
        let result = copy(first, &mut |word| {
            if written < size {
                log.words[(first.wrapping_add(written as u64) % capacity) as usize]
                    .store(word, Ordering::Relaxed);
            }
            written += 1;
        });
        producer.uncommitted = false;
        let lapped = self.consumed.load(Ordering::SeqCst) > first
            && self.cursor.load(Ordering::SeqCst).wrapping_sub(first) > capacity;
        if result.is_err() || written != size || lapped {
            self.fail();
            return;
        }
        log.words[(first % capacity) as usize].store(size as u64, Ordering::Release);
    }

    pub(crate) fn forget_damage(&self) {
        self.damage.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
    }

    pub(crate) fn lost_drain(&self, hour: i32, reason: &'static str) -> Drain {
        self.fail();
        self.forget_damage();
        let first = self.consumed.load(Ordering::SeqCst);
        Drain {
            epoch: self.epoch.load(Ordering::SeqCst),
            first,
            words: 0,
            required: self.cursor.load(Ordering::SeqCst).wrapping_sub(first) as usize,
            from_hour: self.last_hour.load(Ordering::Relaxed) as i32,
            to_hour: hour,
            complete: false,
            lost: self.lost.load(Ordering::Relaxed),
            reason,
        }
    }
    fn drain_buffer(
        &self,
        output: engine_native_memory::walk::Buffer<'_, u64>,
        hour: i32,
        invalidating: bool,
    ) -> Drain {
        if invalidating {
            self.advance_epoch();
        }
        let mut held = self.spilled();
        let end = self.cursor.load(Ordering::SeqCst);
        let storage_lost = self.storage_lost
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |lost| {
                (lost < end).then_some(u64::MAX)
            })
            .is_ok();
        let result = self.drain_interval(output, hour, invalidating, end, storage_lost, &mut held);
        self.take_spill(&mut held, end);
        held.sort_unstable_by_key(|&(index, _)| index);
        let taken = held.partition_point(|&(index, _)| index < end);
        held.drain(..taken);
        result
    }
    fn drain_interval(
        &self,
        mut output: engine_native_memory::walk::Buffer<'_, u64>,
        hour: i32,
        invalidating: bool,
        end: u64,
        storage_lost: bool,
        spilled: &mut Vec<(u64, u64)>,
    ) -> Drain {
        let first = self.consumed.swap(end, Ordering::SeqCst);
        let epoch = self.epoch.load(Ordering::SeqCst);
        let old_epoch = self.observed_epoch.swap(epoch, Ordering::SeqCst);
        let from = self.last_hour.swap(hour as u64, Ordering::Relaxed) as i32;
        let required = end.wrapping_sub(first) as usize;
        self.log_required.fetch_max(required, Ordering::Relaxed);
        let mut result = Drain {
            epoch,
            first,
            words: 0,
            required,
            from_hour: from,
            to_hour: hour,
            complete: false,
            lost: self.lost.load(Ordering::Relaxed),
            reason: "land event interval not observed",
        };
        if let Some(reason) = self.escaped_unwind_reason() {
            result.reason = reason;
            return result;
        }
        if !self.enabled.load(Ordering::SeqCst) {
            result.reason = "land event hooks unavailable";
            return result;
        }
        if invalidating || old_epoch == 0 {
            result.reason = "land events before first sample/load/gap unknown";
            return result;
        }
        if from.checked_add(1) != Some(hour) {
            result.epoch = self.advance_epoch();
            self.observed_epoch.store(result.epoch, Ordering::SeqCst);
            result.reason = "land event hour unavailable or discontinuous";
            return result;
        }
        if let Err(reason) = output.ensure(required) {
            self.fail();
            result.epoch = self.epoch.load(Ordering::SeqCst);
            result.lost = self.lost.load(Ordering::Relaxed);
            self.observed_epoch.store(result.epoch, Ordering::SeqCst);
            result.reason = reason;
            return result;
        }
        if required > output.len() {
            self.fail();
            result.epoch = self.epoch.load(Ordering::SeqCst);
            result.lost = self.lost.load(Ordering::Relaxed);
            self.observed_epoch.store(result.epoch, Ordering::SeqCst);
            result.reason = "land event drain capacity exceeded";
            return result;
        }
        if storage_lost {
            result.epoch = self.epoch.load(Ordering::SeqCst);
            self.observed_epoch.store(result.epoch, Ordering::SeqCst);
            result.reason = STORAGE_FAILED;
            return result;
        }
        if epoch != old_epoch {
            result.reason = "land event epoch changed after a failed read";
            return result;
        }
        if self.producers.load(Ordering::SeqCst) != 0 {
            self.fail();
            result.epoch = self.epoch.load(Ordering::SeqCst);
            result.lost = self.lost.load(Ordering::Relaxed);
            self.observed_epoch.store(result.epoch, Ordering::SeqCst);
            result.reason = "land event producer active at boundary";
            return result;
        }
        if !self.take_spill(spilled, end) {
            self.fail();
            result.epoch = self.epoch.load(Ordering::SeqCst);
            result.lost = self.lost.load(Ordering::Relaxed);
            self.observed_epoch.store(result.epoch, Ordering::SeqCst);
            result.reason = STORAGE_FAILED;
            return result;
        }
        spilled.sort_unstable_by_key(|&(index, _)| index);
        let log = self.log().filter(|log| !log.words.is_empty());
        let mut held = spilled.partition_point(|&(index, _)| index < first);
        let mut missing = false;
        for (n, word) in output[..required].iter_mut().enumerate() {
            let index = first.wrapping_add(n as u64);
            *word = match spilled.get(held) {
                Some(&(at, value)) if at == index => {
                    held += 1;
                    value
                }
                _ => match log {
                    Some(log) => {
                        log.words[(index % log.words.len() as u64) as usize].load(Ordering::Acquire)
                    }
                    None => {
                        missing = true;
                        0
                    }
                },
            };
        }
        if missing
            || self.producers.load(Ordering::SeqCst) != 0
            || self.epoch.load(Ordering::SeqCst) != epoch
            || self.cursor.load(Ordering::SeqCst) != end
        {
            self.fail();
            result.epoch = self.epoch.load(Ordering::SeqCst);
            result.lost = self.lost.load(Ordering::Relaxed);
            self.observed_epoch.store(result.epoch, Ordering::SeqCst);
            result.reason = "land event log changed during drain";
            return result;
        }
        result.complete = true;
        result.words = required;
        result
    }

    pub(crate) fn prepare(&self) {
        engine_allocation::advisory(|| self.prepare_storage());
    }

    fn presize(&self, words: usize) {
        self.base_words.fetch_max(words, Ordering::Relaxed);
        self.log_required.fetch_max(
            words.saturating_add(self.observer_words.load(Ordering::Relaxed)),
            Ordering::Relaxed,
        );
        self.prepare();
    }

    fn observe_observer_rows(&self, rows: usize) {
        let words = rows.saturating_mul(11);
        self.observer_words.fetch_max(words, Ordering::Relaxed);
        self.log_required.fetch_max(
            self.base_words.load(Ordering::Relaxed).saturating_add(words),
            Ordering::Relaxed,
        );
    }

    pub(crate) fn capacity(&self) -> usize {
        self.log_required.load(Ordering::Relaxed)
    }

    fn observing(&self) -> bool {
        self.enabled.load(Ordering::Relaxed) && self.escaped_unwind_reason().is_none()
    }

    fn stop(&self) {
        self.enabled.store(false, Ordering::SeqCst);
    }

    fn fail(&self) {
        self.lost.fetch_add(1, Ordering::Relaxed);
        self.advance_epoch();
    }

    fn advance_epoch(&self) -> u64 {
        self.epoch.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub(crate) fn lost_casualty_reads(&self, count: u64) -> u64 {
        self.lost.fetch_add(count, Ordering::Relaxed).saturating_add(count)
    }

    fn append(&self, size: usize, copy: impl FnOnce(&mut dyn FnMut(u64)) -> Result<(), &'static str>) {
        self.append_at(size, |_, put| copy(put));
    }

    pub(crate) fn drain(&self, output: &mut Vec<u64>, hour: i32, invalidating: bool) -> Drain {
        self.drain_buffer(engine_native_memory::walk::Buffer::Growing(output), hour, invalidating)
    }
}
pub(crate) static LIVE: Observer = Observer::new(&TAP_IN_FLIGHT, &TAP_ESCAPED_UNWINDS);

/// # Safety
/// Run only while land-event storage remains live for the active session (or an isolated test
/// owning land-event observation) and teardown is excluded; spare allocation is serialized under
/// `LOG_SWAP`.
pub unsafe fn prepare() {
    LIVE.prepare();
}

/// # Safety
/// Run only while land-event storage remains live for the active session (or an isolated test
/// owning land-event observation) and teardown is excluded; spare allocation is serialized under
/// `LOG_SWAP`.
pub unsafe fn presize(words: usize) {
    LIVE.presize(words);
}

pub(crate) fn observe_observer_rows(rows: usize) {
    LIVE.observe_observer_rows(rows);
}

pub fn capacity() -> usize {
    LIVE.capacity()
}

/// # Safety
/// Run only at attach or the admitted hour's sole observer boundary while no competing swap or
/// teardown runs.
pub unsafe fn install_offered() {
    LIVE.install_offered();
}

/// # Safety
/// Caller must own session teardown/detach after land-event observation is disabled and callbacks
/// have quiesced (or own an isolated test fixture with no live hooks).
pub unsafe fn release() -> Result<(), &'static str> {
    LIVE.release()
}

/// # Safety
/// Caller must own session teardown/detach or isolated test cleanup for land-event observation.
pub unsafe fn stop_observation() {
    LIVE.stop();
}

/// # Safety
/// Caller must own the active session's capture, decode, or publication failure path (or an
/// isolated test fixture) when invalidating land-event observation.
pub unsafe fn fail() {
    LIVE.fail();
}

/// # Safety
/// Caller must own the active session's capture or publication failure path (or an isolated test
/// fixture) when recording a lost land-event drain.
pub unsafe fn lost_drain(hour: i32, reason: &'static str) -> Drain {
    LIVE.lost_drain(hour, reason)
}

fn escaped_unwind_reason() -> Option<&'static str> {
    LIVE.escaped_unwind_reason()
}

fn observing() -> bool {
    LIVE.observing()
}

fn append(size: usize, copy: impl FnOnce(&mut dyn FnMut(u64)) -> Result<(), &'static str>) {
    LIVE.append(size, copy);
}

fn append_at(size: usize, copy: impl FnOnce(u64, &mut dyn FnMut(u64)) -> Result<(), &'static str>) {
    LIVE.append_at(size, copy);
}

pub fn active() -> usize {
    LIVE.active
        .load(Ordering::SeqCst)
        .saturating_add(TAP_IN_FLIGHT.load(Ordering::SeqCst))
}
const FINALIZE: usize = 0;
const DESTROYED: usize = 1;
const BORDER_FINALIZE: usize = 2;
const BORDER_TERMINATE: usize = 3;
const DISPATCH_ORIGINAL: usize = 4;
const WIPE_ORIGINAL: usize = 5;
const DESTRUCTION_ORIGINAL: usize = 6;
const START_COMBAT: usize = 7;
const ARMY_COMBAT_ENDED: usize = 8;
const ATTACK_ACTIVITY: usize = 9;
static ORIGINAL: [AtomicUsize; 10] = [const { AtomicUsize::new(0) }; 10];
const CORE_HOOKS: usize = 9;
const EDGE_HOOKS: usize = 2;
const DAMAGE_HOOKS: usize = 1;
static EDGES_ARMED: AtomicBool = AtomicBool::new(false);
static EDGES_WITHHELD: Mutex<Option<String>> = Mutex::new(None);
const EDGES_UNARMED: &str = "land combat edge hooks were not installed";
static DAMAGE_ARMED: AtomicBool = AtomicBool::new(false);
static DAMAGE_WITHHELD: Mutex<Option<String>> = Mutex::new(None);
const DAMAGE_UNARMED: &str = "division damage hook was not installed";

pub(crate) fn edges_armed() -> bool {
    EDGES_ARMED.load(Ordering::Acquire)
}

pub fn with_edges_withheld<T>(f: impl FnOnce(Option<&str>) -> T) -> T {
    if edges_armed() {
        return f(None);
    }
    let guard = EDGES_WITHHELD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    f(Some(guard.as_deref().unwrap_or(EDGES_UNARMED)))
}

pub fn edges_withheld() -> Option<String> {
    with_edges_withheld(|reason| reason.map(str::to_owned))
}

pub(crate) fn damage_armed() -> bool {
    DAMAGE_ARMED.load(Ordering::Acquire)
}

pub fn with_damage_withheld<T>(f: impl FnOnce(Option<&str>) -> T) -> T {
    if damage_armed() {
        return f(None);
    }
    let guard = DAMAGE_WITHHELD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    f(Some(guard.as_deref().unwrap_or(DAMAGE_UNARMED)))
}

pub fn damage_withheld() -> Option<String> {
    with_damage_withheld(|reason| reason.map(str::to_owned))
}
#[derive(Clone, Copy)]
struct Border {
    combat: usize,
    handle: u64,
    sides: [usize; 2],
    flags: [u8; 3],
    terminating: [u8; 2],
}
const NO_BORDER: Border = Border {
    combat: 0,
    handle: 0,
    sides: [0; 2],
    flags: [0; 3],
    terminating: [255; 2],
};
thread_local! {static BORDER:Cell<Border>=const{Cell::new(NO_BORDER)};}
#[derive(Clone, Copy)]
struct Dispatch {
    combat: u64,
    sides: [usize; 2],
    leaders: [u64; 2],
    seen: [bool; 2],
    winner: u8,
}
const NO_DISPATCH: Dispatch = Dispatch {
    combat: 0,
    sides: [0; 2],
    leaders: [0; 2],
    seen: [false; 2],
    winner: 0,
};
thread_local! {static DISPATCH:Cell<Dispatch>=const{Cell::new(NO_DISPATCH)};}
thread_local! {static LAST_DISPATCHED:Cell<(usize,u64,u64)>=const{Cell::new((0,0,0))};}
fn take_dispatched(combat: usize, handle: u64) -> bool {
    LAST_DISPATCHED.replace((0, 0, 0)) == (combat, handle, LIVE.epoch.load(Ordering::SeqCst))
}
impl Dispatch {
    fn slot(self, side: usize, caller: usize, base: usize) -> Result<Option<usize>, ()> {
        if self.combat == 0 {
            return Ok(None);
        }
        let returns = native::DISPATCH_LEADER_RETURNS;
        let Some(role) = engine_sites::which(base, caller, &returns)
            .and_then(|key| returns.iter().position(|rva| *rva == key))
        else {
            return Ok(None);
        };
        let winner = usize::from(self.winner == 2);
        let n = if role == 0 { 1 - winner } else { winner };
        if self.sides[n] != side || self.seen[n] {
            return Err(());
        }
        Ok(Some(n))
    }
}
impl Border {
    fn slot(self, side: usize, caller: usize, base: usize) -> Result<Option<usize>, ()> {
        if self.combat == 0 {
            return Ok(None);
        }
        let returns = native::BORDER_TERMINATE_RETURNS;
        let Some(n) = engine_sites::which(base, caller, &returns)
            .and_then(|key| returns.iter().position(|rva| *rva == key))
        else {
            return Ok(None);
        };
        if self.sides[n] != side || self.terminating[n] != 255 {
            return Err(());
        }
        Ok(Some(n))
    }
}
#[derive(Clone, Copy, Default)]
struct Destruction {
    army: usize,
    from: usize,
    to: usize,
    division: u64,
    entry: u64,
    seen: bool,
    failed: bool,
}
thread_local! {static DESTRUCTION:Cell<Destruction>=const{Cell::new(Destruction{army:0,from:0,to:0,division:0,entry:0,seen:false,failed:false})};}

struct Call<'a> {
    observer: &'a Observer,
    completed: Cell<bool>,
    timing: collector_timing::hook_timing::Span,
}
impl Call<'static> {
    fn enter() -> Self {
        Self::enter_for(&LIVE)
    }
}

impl<'a> Call<'a> {
    fn enter_for(observer: &'a Observer) -> Self {
        let timing =
            collector_timing::hook_timing::enter(collector_timing::hook_timing::Family::LandEvents);
        observer.active.fetch_add(1, Ordering::SeqCst);
        Self {
            observer,
            completed: Cell::new(false),
            timing,
        }
    }
    fn finish(&self) {
        self.completed.set(true);
    }
    fn original<T>(&self, original: impl FnOnce() -> T) -> T {
        self.timing.original(original)
    }
}
struct Restore<T: Copy + 'static> {
    cell: &'static std::thread::LocalKey<Cell<T>>,
    previous: T,
}
impl<T: Copy + 'static> Restore<T> {
    fn new(cell: &'static std::thread::LocalKey<Cell<T>>) -> Self {
        Self {
            cell,
            previous: cell.get(),
        }
    }
}
impl<T: Copy + 'static> Drop for Restore<T> {
    fn drop(&mut self) {
        self.cell.set(self.previous);
    }
}
impl Drop for Call<'_> {
    fn drop(&mut self) {
        if !self.completed.get() || std::thread::panicking() {
            self.observer.call_escaped_unwinds.fetch_add(1, Ordering::SeqCst);
            self.observer.enabled.store(false, Ordering::SeqCst);
            self.observer.fail();
            return;
        }
        self.observer.active.fetch_sub(1, Ordering::SeqCst);
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Drain {
    pub epoch: u64,
    pub first: u64,
    pub words: usize,
    pub required: usize,
    pub from_hour: i32,
    pub to_hour: i32,
    pub complete: bool,
    pub lost: u64,
    pub reason: &'static str,
}
fn observe(combat: usize) {
    if !observing() {
        return;
    }
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let base = BASE.load(Ordering::Relaxed);
    let border = BORDER.get();
    if border.combat == combat {
        let packed = u64::from(border.flags[0])
            | u64::from(border.flags[1]) << 8
            | u64::from(border.flags[2]) << 16
            | u64::from(border.terminating[0]) << 24
            | u64::from(border.terminating[1]) << 32;
        match native::final_inputs(&memory, base, combat) {
            Ok(inputs) => {
                append(8, |put| {
                    put(2);
                    put(border.handle);
                    put(packed);
                    for word in inputs {
                        put(word);
                    }
                    Ok(())
                });
            }
            Err(_) => LIVE.fail(),
        }
    } else {
        match native::ResultPlan::read(&memory, base, combat, None) {
            Ok(plan) => {
                let plan = if take_dispatched(combat, plan.combat()) {
                    plan.without_candidates()
                } else {
                    plan
                };
                append(plan.words, |put| plan.copy(&memory, base, put));
            }
            Err(_) => LIVE.fail(),
        }
    }
}
unsafe extern "system-unwind" fn finalize(combat: usize) {
    let _call = Call::enter();
    observe(combat);
    let original: unsafe extern "system-unwind" fn(usize) =
        unsafe { std::mem::transmute(ORIGINAL[FINALIZE].load(Ordering::Acquire)) };
    _call.original(|| unsafe { original(combat) });
    if observing() {
        let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
        let base = BASE.load(Ordering::Relaxed);
        match native::LossesPlan::read(&memory, base, combat) {
            Ok(plan) => {
                append(plan.words, |put| plan.copy(&memory, base, put));
                let (handle, sides) = plan.observer_sources();
                for (side, pointer) in sides.into_iter().enumerate() {
                    if engine_land_inputs::combat_log_events::observer(
                        &memory,
                        base,
                        pointer,
                        &mut |fact| {
                            append(11, |put| {
                                put(9);
                                put(handle);
                                put(side as u64);
                                put(fact.kind);
                                put(fact.item);
                                for value in fact.values {
                                    put(value);
                                }
                                Ok(())
                            });
                        },
                    )
                    .is_err()
                    {
                        LIVE.fail();
                    }
                }
            }
            Err(_) => LIVE.fail(),
        }
        match native::HistoryPlan::read(&memory, base, combat) {
            Ok(plan) => append(plan.words, |put| plan.copy(&memory, put)),
            Err(_) => LIVE.fail(),
        }
    }
    _call.finish();
}

core::arch::global_asm!(
    ".text", ".globl land_wipe_entry", ".seh_proc land_wipe_entry",
    "land_wipe_entry:",
    "push rbp", ".seh_pushreg rbp", "lea rsp, [rsp - 0xd0]", ".seh_stackalloc 0xd0",
    "lea rbp, [rsp + 0xd0]", ".seh_setframe rbp, 0xd0", ".seh_endprologue",
    "mov [rsp + 0x20], rax", "mov [rsp + 0x28], rcx", "mov [rsp + 0x30], rdx",
    "mov [rsp + 0x38], r8", "mov [rsp + 0x40], r9", "mov [rsp + 0x48], r10", "mov [rsp + 0x50], r11",
    "movdqu [rsp + 0x60], xmm0", "movdqu [rsp + 0x70], xmm1", "movdqu [rsp + 0x80], xmm2",
    "movdqu [rsp + 0x90], xmm3", "movdqu [rsp + 0xa0], xmm4", "movdqu [rsp + 0xb0], xmm5",
    "pushfq", "pop rax", "mov [rsp + 0xc0], rax",
    "call {body}",
    "movdqu xmm0, [rsp + 0x60]", "movdqu xmm1, [rsp + 0x70]", "movdqu xmm2, [rsp + 0x80]",
    "movdqu xmm3, [rsp + 0x90]", "movdqu xmm4, [rsp + 0xa0]", "movdqu xmm5, [rsp + 0xb0]",
    "mov rax, [rsp + 0x20]", "mov rcx, [rsp + 0x28]", "mov rdx, [rsp + 0x30]",
    "mov r8, [rsp + 0x38]", "mov r9, [rsp + 0x40]", "mov r10, [rsp + 0x48]", "mov r11, [rsp + 0x50]",
    "push qword ptr [rsp + 0xc0]", "popfq",
    "lea rsp, [rbp]", "pop rbp", "jmp qword ptr [rip + {original} + {offset}]",
    ".seh_endproc", body = sym observe_wipe, original = sym ORIGINAL,
    offset = const WIPE_ORIGINAL * size_of::<AtomicUsize>());
unsafe extern "system-unwind" {
    fn land_wipe_entry();
}
unsafe extern "system-unwind" fn observe_wipe(combatant: usize, army: usize) {
    // SAFETY: This is the installed wipe entry with its original native arguments.
    unsafe { observe_wipe_for(&LIVE, combatant, army) };
}

unsafe fn observe_wipe_for(observer: &Observer, combatant: usize, army: usize) {
    let _call = Call::enter_for(observer);
    if !observer.observing() {
        _call.finish();
        return;
    }
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let base = BASE.load(Ordering::Relaxed);
    match engine_land_inputs::land_wipe::WipePlan::read(&memory, base, combatant, army) {
        Ok(Some(plan)) => observer.append(plan.words, |put| plan.copy(&memory, base, put)),
        Ok(None) => {}
        Err(_) => {
            observer.fail();
        }
    }
    _call.finish();
}
unsafe extern "system-unwind" fn destroyed(
    from: usize,
    to: usize,
    army: usize,
    pool: usize,
    killer: usize,
) {
    let _call = Call::enter();
    if observing() {
        let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
        let base = BASE.load(Ordering::Relaxed);
        let mut context = DESTRUCTION.get();
        let matches = context.army == army && context.from == from && context.to == to;
        if !(matches && context.failed) {
            if matches && context.division != 0 && !context.seen {
                match native::killer_handle(&memory, base, killer) {
                    Ok(handle) => append(4, |put| {
                        put(6);
                        put(context.entry);
                        put(handle);
                        Ok(())
                    }),
                    Err(_) => LIVE.fail(),
                }
                context.seen = true;
                DESTRUCTION.set(context);
            } else {
                LIVE.fail();
                if matches {
                    context.failed = true;
                    DESTRUCTION.set(context);
                }
            }
        }
    }
    let original: unsafe extern "system-unwind" fn(usize, usize, usize, usize, usize) =
        unsafe { std::mem::transmute(ORIGINAL[DESTROYED].load(Ordering::Acquire)) };
    _call.original(|| unsafe { original(from, to, army, pool, killer) });
    _call.finish();
}
unsafe extern "system-unwind" fn destruction(army: usize, from: usize, to: usize) {
    let _call = Call::enter();
    let _restore = Restore::new(&DESTRUCTION);
    if observing() {
        let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
        let base = BASE.load(Ordering::Relaxed);
        match native::DestructionPlan::read(&memory, base, from, to, army, 0) {
            Ok(plan) => {
                DESTRUCTION.set(Destruction {
                    army,
                    from,
                    to,
                    division: plan.division(),
                    entry: 0,
                    seen: false,
                    failed: false,
                });
                append_at(plan.words, |first, put| {
                    let mut context = DESTRUCTION.get();
                    context.entry = first;
                    DESTRUCTION.set(context);
                    plan.copy(&memory, base, put)
                });
            }
            Err(_) => {
                LIVE.fail();
                DESTRUCTION.set(Destruction {
                    army,
                    from,
                    to,
                    failed: true,
                    ..Default::default()
                });
            }
        }
    }
    let original: unsafe extern "system-unwind" fn(usize, usize, usize) =
        unsafe { std::mem::transmute(ORIGINAL[DESTRUCTION_ORIGINAL].load(Ordering::Acquire)) };
    _call.original(|| unsafe { original(army, from, to) });
    if observing() && !DESTRUCTION.get().seen && !DESTRUCTION.get().failed {
        LIVE.fail();
    }
    _call.finish();
}
unsafe extern "system-unwind" fn border_finalize(combat: usize) {
    let _call = Call::enter();
    let _restore = Restore::new(&BORDER);
    if observing() {
        let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
        let fields = engine_native_memory::read::<[u8; 3]>(
            &memory,
            combat + engine_native_parts::cland_border_war_combat::END_FLAGS,
        )
        .zip(engine_native_memory::read::<[u8; 16]>(
            &memory,
            combat + engine_native::cland_combat::ATTACKER,
        ));
        if let Some((flags, sides)) = fields {
            BORDER.set(Border {
                combat,
                handle: engine_native_memory::read::<u64>(
                    &memory,
                    combat + engine_native::cland_combat::HANDLE,
                )
                .unwrap_or(0),
                sides: [
                    u64::from_le_bytes(sides[..8].try_into().unwrap()) as usize,
                    u64::from_le_bytes(sides[8..].try_into().unwrap()) as usize,
                ],
                flags,
                terminating: [255; 2],
            });
        } else {
            LIVE.fail();
            BORDER.set(NO_BORDER);
        }
    }
    if observing() {
        let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
        let base = BASE.load(Ordering::Relaxed);
        let border = BORDER.get();
        if border.combat == combat && border.handle != 0 {
            match native::ResultPlan::read(&memory, base, combat, Some((border.flags, [255; 2]))) {
                Ok(plan) => {
                    let plan = if take_dispatched(combat, plan.combat()) {
                        plan.without_candidates()
                    } else {
                        plan
                    };
                    append(plan.words, |put| plan.copy(&memory, base, put));
                }
                Err(_) => LIVE.fail(),
            }
        } else {
            LIVE.fail();
        }
    }
    let original: unsafe extern "system-unwind" fn(usize) =
        unsafe { std::mem::transmute(ORIGINAL[BORDER_FINALIZE].load(Ordering::Acquire)) };
    _call.original(|| unsafe { original(combat) });
    _call.finish();
}
#[unsafe(naked)]
unsafe extern "system-unwind" fn border_terminate_entry() {
    core::arch::naked_asm!("mov rdx, qword ptr [rsp]", "jmp {body}", body = sym border_terminate);
}
core::arch::global_asm!(
    ".text", ".globl leader_tap_entry", ".seh_proc leader_tap_entry",
    "leader_tap_entry:", "sub rsp, 0x28", ".seh_stackalloc 0x28", ".seh_endprologue",
    "mov r8, qword ptr [rax + {leader_slot}]",
    "lock inc qword ptr [rip + {counter}]", "mov rdx, qword ptr [rsp + 0x28]",
    "lea rdx, [rdx + 1]", "call {body}",
    "lock dec qword ptr [rip + {counter}]", "add rsp, 0x28", "ret",
    ".seh_endproc", ".globl leader_tap_entry_end", "leader_tap_entry_end:",
    counter = sym TAP_IN_FLIGHT, body = sym leader_tap_body,
    leader_slot = const native::DISPATCH_LEADER_VTABLE_SLOT);
unsafe extern "system-unwind" {
    fn leader_tap_entry();
    fn leader_tap_entry_end();
}
fn tap_safety() -> collector_hooks::hook::TapSafety {
    collector_hooks::hook::TapSafety {
        in_flight: &TAP_IN_FLIGHT,
        stub: leader_tap_entry as *const () as usize..leader_tap_entry_end as *const () as usize,
    }
}
unsafe extern "system-unwind" fn leader_tap_body(
    side: usize,
    caller: usize,
    target: usize,
) -> usize {
    struct UnwindTap(bool);
    impl Drop for UnwindTap {
        fn drop(&mut self) {
            if self.0 {
                TAP_ESCAPED_UNWINDS.fetch_add(1, Ordering::SeqCst);
                LIVE.enabled.store(false, Ordering::SeqCst);
                LIVE.fail();
            }
        }
    }
    let mut unwind = UnwindTap(true);
    let result = unsafe { leader_tap(side, caller, target) };
    unwind.0 = false;
    result
}
unsafe extern "system-unwind" fn border_terminate(side: usize, caller: usize) -> u8 {
    let _call = Call::enter();
    let original: unsafe extern "system-unwind" fn(usize) -> u8 =
        unsafe { std::mem::transmute(ORIGINAL[BORDER_TERMINATE].load(Ordering::Acquire)) };
    let result = _call.original(|| unsafe { original(side) });
    let mut border = BORDER.get();
    if observing() {
        match border.slot(side, caller, BASE.load(Ordering::Relaxed)) {
            Ok(Some(n)) => {
                border.terminating[n] = result;
                BORDER.set(border);
            }
            Ok(None) => {}
            Err(()) => LIVE.fail(),
        }
    }
    _call.finish();
    result
}

unsafe extern "system-unwind" fn dispatch(combat: usize, loser: usize, winner: usize) {
    let _call = Call::enter();
    let _restore = Restore::new(&DISPATCH);
    if observing() {
        let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
        match native::dispatch_inputs(&memory, BASE.load(Ordering::Relaxed), combat, loser, winner)
        {
            Ok((header, winner)) => {
                DISPATCH.set(Dispatch {
                    combat: header.handle(),
                    sides: header.sides(),
                    winner,
                    ..NO_DISPATCH
                });
                let verdict = if header.border_war() {
                    Some(([0; 3], [255; 2]))
                } else {
                    None
                };
                match native::ResultPlan::read_header(
                    &memory,
                    BASE.load(Ordering::Relaxed),
                    header,
                    verdict,
                ) {
                    Ok(plan) => {
                        let plan = plan.participants();
                        append(plan.words, |put| {
                            plan.copy(&memory, BASE.load(Ordering::Relaxed), put)
                        });
                    }
                    Err(_) => LIVE.fail(),
                }
            }
            Err(_) => {
                LIVE.fail();
                DISPATCH.set(NO_DISPATCH);
            }
        }
    }
    let original: unsafe extern "system-unwind" fn(usize, usize, usize) =
        unsafe { std::mem::transmute(ORIGINAL[DISPATCH_ORIGINAL].load(Ordering::Acquire)) };
    _call.original(|| unsafe { original(combat, loser, winner) });
    let observed = DISPATCH.get();
    if observing() {
        if observed.combat != 0 && observed.seen == [true; 2] {
            LAST_DISPATCHED.set((combat, observed.combat, LIVE.epoch.load(Ordering::SeqCst)));
            append(6, |put| {
                put(4);
                put(observed.combat);
                put(observed.leaders[0]);
                put(observed.leaders[1]);
                put(u64::from(observed.winner));
                Ok(())
            });
        } else {
            LIVE.fail();
        }
    }
    _call.finish();
}
unsafe extern "system-unwind" fn leader_tap(side: usize, caller: usize, target: usize) -> usize {
    let _call = Call::enter();
    let result = unsafe { leader_observation(&_call, side, caller, target) };
    _call.finish();
    result
}
/// # Safety
/// The original passed here is a live function with the hooked function's ABI that accepts these
/// arguments, and every object they reach stays valid for the reads its site makes; one the
/// original destroys is an identity only once it returns.
unsafe fn leader_observation(call: &Call<'_>, side: usize, caller: usize, target: usize) -> usize {
    let original: unsafe extern "system-unwind" fn(usize) -> usize =
        unsafe { std::mem::transmute(target) };
    let result = call.original(|| unsafe { original(side) });
    let mut observed = DISPATCH.get();
    if observing() && observed.combat != 0 {
        match observed.slot(side, caller, BASE.load(Ordering::Relaxed)) {
            Ok(Some(n)) => {
                let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
                match native::leader_reference(&memory, BASE.load(Ordering::Relaxed), result) {
                    Ok(handle) => {
                        observed.leaders[n] = handle;
                        observed.seen[n] = true;
                        DISPATCH.set(observed);
                    }
                    Err(_) => LIVE.fail(),
                }
            }
            Ok(None) => {}
            Err(()) => LIVE.fail(),
        }
    }
    result
}

unsafe extern "system-unwind" fn start_combat(
    manager: usize,
    province: usize,
    kind: usize,
    attacker: usize,
    defender: usize,
    joining: usize,
) -> usize {
    let _call = Call::enter();
    let original: unsafe extern "system-unwind" fn(usize, usize, usize, usize, usize, usize) -> usize =
        unsafe { std::mem::transmute(ORIGINAL[START_COMBAT].load(Ordering::Acquire)) };
    let combat =
        _call.original(|| unsafe { original(manager, province, kind, attacker, defender, joining) });
    if observing() {
        let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
        let base = BASE.load(Ordering::Relaxed);
        if let Some(opening) = edges::Opening::read(&memory, base, combat) {
            append(opening.words, |put| {
                opening.copy(&memory, base, put);
                Ok(())
            });
        }
    }
    _call.finish();
    combat
}
unsafe extern "system-unwind" fn army_combat_ended(army: usize, combat: usize) {
    let _call = Call::enter();
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let base = BASE.load(Ordering::Relaxed);
    let exit = if observing() {
        edges::Exit::before(&memory, base, army, combat)
    } else {
        None
    };
    let original: unsafe extern "system-unwind" fn(usize, usize) =
        unsafe { std::mem::transmute(ORIGINAL[ARMY_COMBAT_ENDED].load(Ordering::Acquire)) };
    _call.original(|| unsafe { original(army, combat) });
    if let Some(exit) = exit.filter(|_| observing()) {
        append(edges::EXIT_WORDS, |put| {
            exit.copy(&memory, base, army, put);
            Ok(())
        });
    }
    _call.finish();
}

unsafe extern "system-unwind" fn attack_activity(observer: usize, attacker: usize, target: usize, strength: i64) {
    let _call = Call::enter();
    if observing() && target != 0 && strength > 0 {
        let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
        let hit = edges::Hit::read(&memory, BASE.load(Ordering::Relaxed), observer, attacker, target, strength);
        append(edges::HIT_WORDS, |put| {
            hit.copy(put);
            Ok(())
        });
    }
    let original: unsafe extern "system-unwind" fn(usize, usize, usize, i64) =
        unsafe { std::mem::transmute(ORIGINAL[ATTACK_ACTIVITY].load(Ordering::Acquire)) };
    _call.original(|| unsafe { original(observer, attacker, target, strength) });
    _call.finish();
}

/// # Safety
/// `base` identifies the authenticated executable in this process; the hook is published,
/// restored and quiesced with the rest of the land-event family.
unsafe fn damage_hooks(base: usize) -> Result<Vec<Hook>, String> {
    let target = engine_sites::resolve(base, edges::GROUP_ACTIVITY_RVA)
        .map_err(|cause| format!("division damage site withheld: {cause}"))?;
    let (at, original) = engine_sites::hook(base, edges::ATTACK_ACTIVITY_CALL_RVA)
        .and_then(|code| Ok((code.address, code.sentinel::<16>()?)))
        .map_err(|cause| format!("division damage site withheld: {cause}"))?;
    let hook = unsafe { Hook::new_call(at, attack_activity as *const () as usize, original) }
        .map_err(|cause| format!("division damage hook withheld: {cause}"))?;
    ORIGINAL[ATTACK_ACTIVITY].store(target, Ordering::Release);
    Ok(vec![hook])
}

/// # Safety
/// `base` identifies the authenticated executable in this process; the hooks are published,
/// restored and quiesced with the rest of the land-event family.
unsafe fn edge_hooks(base: usize) -> Result<Vec<Hook>, String> {
    let sites = [
        (
            START_COMBAT,
            edges::START_COMBAT_RVA,
            start_combat as *const () as usize,
        ),
        (
            ARMY_COMBAT_ENDED,
            edges::ARMY_COMBAT_ENDED_RVA,
            army_combat_ended as *const () as usize,
        ),
    ];
    let mut located = [(0, [0; 16]); EDGE_HOOKS];
    for ((_, rva, _), slot) in sites.into_iter().zip(&mut located) {
        *slot = engine_sites::hook(base, rva)
            .and_then(|code| Ok((code.address, code.sentinel::<16>()?)))
            .map_err(|cause| format!("land combat edge site withheld: {cause}"))?;
    }
    let mut hooks = Vec::with_capacity(EDGE_HOOKS);
    for ((slot, _, callback), (at, original)) in sites.into_iter().zip(located) {
        let hook = unsafe { Hook::new(at, callback, original) }
            .map_err(|cause| format!("land combat edge hook withheld: {cause}"))?;
        ORIGINAL[slot].store(hook.trampoline(), Ordering::Release);
        hooks.push(hook);
    }
    Ok(hooks)
}

pub struct Hooks {
    hooks: Vec<Hook>,
    refused: bool,
    publication_attempted: bool,
}
impl Hooks {
    /// # Safety
    /// `base` identifies the authenticated executable in this process. The caller owns these sites
    /// exclusively and restores the hooks and quiesces native calls before releasing code or unloading.
    pub unsafe fn new(memory: &impl Memory, base: usize) -> Self {
        let hooks = unsafe { Self::install(memory, base) }.unwrap_or_else(|reason| {
            collector_hooks::hook::installation::refused(
                collector_hooks::hook::installation::Kind::Construction,
                None,
                &reason,
            );
            Vec::new()
        });
        Self {
            refused: hooks.is_empty(),
            hooks,
            publication_attempted: false,
        }
    }
    /// # Safety
    /// `base` identifies the authenticated executable in this process. The caller owns these sites
    /// exclusively and restores the hooks and quiesces native calls before releasing code or unloading.
    unsafe fn install(_memory: &impl Memory, base: usize) -> Result<Vec<Hook>, String> {
        EDGES_ARMED.store(false, Ordering::Release);
        DAMAGE_ARMED.store(false, Ordering::Release);
        let sites = [
            (
                FINALIZE,
                native::FINALIZE_RVA,
                finalize as *const () as usize,
            ),
            (
                DESTROYED,
                native::DESTROY_RVA,
                destroyed as *const () as usize,
            ),
            (
                BORDER_FINALIZE,
                native::BORDER_FINALIZE_RVA,
                border_finalize as *const () as usize,
            ),
            (
                BORDER_TERMINATE,
                native::BORDER_TERMINATE_RVA,
                border_terminate_entry as *const () as usize,
            ),
            (
                DISPATCH_ORIGINAL,
                native::DISPATCH_RVA,
                dispatch as *const () as usize,
            ),
            (
                DESTRUCTION_ORIGINAL,
                native::DESTRUCTION_RVA,
                destruction as *const () as usize,
            ),
            (
                WIPE_ORIGINAL,
                engine_land_inputs::land_wipe::LIFECYCLE_RVA,
                land_wipe_entry as *const () as usize,
            ),
        ];
        engine_sites::require(base, &native::DISPATCH_LEADER_RETURNS)
            .and_then(|()| engine_sites::require(base, &native::BORDER_TERMINATE_RETURNS))
            .map_err(|cause| format!("land event caller withheld: {cause}"))?;
        let mut located = [(0, [0; 16]); 7];
        for ((_, rva, _), slot) in sites.into_iter().zip(&mut located) {
            *slot = collector_hooks::located_hook(base, rva)
                .map_err(|cause| format!("land event site withheld: {cause}"))?;
        }
        let taps = verify_leader_taps(base)?;
        BASE.store(base, Ordering::Relaxed);
        let mut hooks = Vec::new();
        for ((slot, _, callback), (at, original)) in sites.into_iter().zip(located) {
            let hook = if slot == WIPE_ORIGINAL {
                unsafe { Hook::new_push_frame(at, callback, original) }?
            } else {
                unsafe { Hook::new(at, callback, original) }?
            };
            ORIGINAL[slot].store(hook.trampoline(), Ordering::Release);
            hooks.push(hook);
        }
        for (at, original) in taps {
            hooks.push(unsafe {
                Hook::new_indirect_call(
                    at,
                    leader_tap_entry as *const () as usize,
                    original,
                    tap_safety(),
                )
            }?);
        }
        use collector_hooks::hook::installation;
        let (edges, report) = installation::capture(|| unsafe { edge_hooks(base) });
        match (edges, report.failure) {
            (Ok(edges), None) => {
                for site in report.sites {
                    installation::site(site);
                }
                hooks.extend(edges);
                EDGES_ARMED.store(true, Ordering::Release);
            }
            (edges, failure) => {
                if let Some(fatal) = failure.as_ref().filter(|failure| failure.kind.fatal()) {
                    installation::refused(fatal.kind, fatal.site, &fatal.cause);
                }
                let reason = match (edges, failure) {
                    (Err(reason), _) => reason,
                    (Ok(_), Some(failure)) => format!("land combat edge hook withheld: {}", failure.cause),
                    (Ok(_), None) => unreachable!(),
                };
                EDGES_ARMED.store(false, Ordering::Release);
                *EDGES_WITHHELD
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(reason);
            }
        }
        let damage = if EDGES_ARMED.load(Ordering::Acquire) {
            let (damage, report) = installation::capture(|| unsafe { damage_hooks(base) });
            match (damage, report.failure) {
                (Ok(damage), None) => {
                    for site in report.sites {
                        installation::site(site);
                    }
                    Ok(damage)
                }
                (damage, failure) => {
                    if let Some(fatal) = failure.as_ref().filter(|failure| failure.kind.fatal()) {
                        installation::refused(fatal.kind, fatal.site, &fatal.cause);
                    }
                    Err(match (damage, failure) {
                        (Err(reason), _) => reason,
                        (Ok(_), Some(failure)) => format!("division damage hook withheld: {}", failure.cause),
                        (Ok(_), None) => unreachable!(),
                    })
                }
            }
        } else {
            Err("division damage needs the land combat edge hooks, which were withheld".to_owned())
        };
        match damage {
            Ok(damage) => {
                hooks.extend(damage);
                DAMAGE_ARMED.store(true, Ordering::Release);
            }
            Err(reason) => {
                *DAMAGE_WITHHELD
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(reason);
            }
        }
        Ok(hooks)
    }
    pub fn set_enabled(&mut self, enabled: bool) -> Result<bool, String> {
        self.publication_attempted |= enabled;
        LIVE.enabled.store(false, Ordering::SeqCst);
        LIVE.advance_epoch();
        if let Some(reason) = escaped_unwind_reason().filter(|_| enabled) {
            return Err(reason.into());
        }
        if enabled && self.refused {
            return Ok(true);
        }
        match Hook::set_family_enabled(&mut self.hooks, enabled) {
            Ok(false) => return Ok(false),
            Err(reason)
                if enabled && reason == collector_hooks::hook::BYTE_VERIFICATION_FAILURE =>
            {
                self.refused = true;
                collector_hooks::hook::installation::refused(
                    collector_hooks::hook::installation::Kind::Publication,
                    None,
                    &reason,
                );
                return Ok(true);
            }
            Err(reason) => return Err(reason),
            Ok(true) => {}
        }
        let expected = CORE_HOOKS
            + if EDGES_ARMED.load(Ordering::Acquire) { EDGE_HOOKS } else { 0 }
            + if DAMAGE_ARMED.load(Ordering::Acquire) { DAMAGE_HOOKS } else { 0 };
        LIVE.enabled.store(enabled && self.hooks.len() == expected, Ordering::SeqCst);
        if let Some(reason) = escaped_unwind_reason().filter(|_| enabled) {
            LIVE.enabled.store(false, Ordering::SeqCst);
            return Err(reason.into());
        }
        Ok(true)
    }
    pub fn executable_ranges(&self) -> Vec<Range<usize>> {
        self.hooks
            .iter()
            .flat_map(Hook::executable_ranges)
            .chain(std::iter::once(tap_safety().stub))
            .collect()
    }
}
impl Drop for Hooks {
    fn drop(&mut self) {
        if !self.publication_attempted {
            // SAFETY: Publication was never attempted, so hooks were never enabled and no
            // callbacks are active.
            let _ = unsafe { release() };
        }
    }
}

fn verify_leader_taps(base: usize) -> Result<[(usize, [u8; 16]); 2], String> {
    let mut taps = [(0, [0; 16]); 2];
    for (n, &rva) in native::DISPATCH_LEADER_CALLS.iter().enumerate() {
        let located = engine_sites::hook(base, rva).and_then(|code| {
            collector_hooks::hook::installation::site(code.address);
            if code.sentinel::<6>()? != native::DISPATCH_LEADER_CALL_SENTINEL {
                return Err("land event leader call is not the expected vtable-slot CALL");
            }
            Ok((code.address, code.sentinel::<16>()?))
        });
        taps[n] = located.map_err(|cause| {
            collector_hooks::hook::installation::refused(
                collector_hooks::hook::installation::Kind::Sentinel,
                None,
                cause,
            );
            format!(
                "land event call tap {} withheld: {cause}",
                native::DISPATCH_LEADER_CALL_NAMES[n]
            )
        })?;
    }
    Ok(taps)
}

