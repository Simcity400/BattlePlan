type Clock = engine_native::cgame_state::Clock<u64>;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};

pub const STORAGE_FAILED: &str = "event ledger event storage allocation failed";

pub trait Event: Copy {
    fn set_id(&mut self, id: u64);
}

struct Claim {
    token: usize,
    key: (usize, usize),
}
struct Store<T> {
    entries: Vec<T>,
    claim: Option<Claim>,
    next_call: usize,
    next_id: u64,
    clock: Option<Clock>,
    world_generation: u64,
    partial: bool,
    recovery: bool,
    refusal: Option<&'static str>,
}
impl<T> Store<T> {
    const fn new() -> Self {
        Self {
            entries: Vec::new(),
            claim: None,
            next_call: 1,
            next_id: 0,
            clock: None,
            world_generation: 0,
            partial: true,
            recovery: false,
            refusal: None,
        }
    }
}

pub struct EventLedger<T> {
    store: Mutex<Store<T>>,
    spare: Mutex<Option<Vec<T>>>,
    retired: Mutex<Option<Vec<T>>>,
    pub poisoned: AtomicBool,
    native_recovery: AtomicBool,
    pub stranded: AtomicBool,
    pub active: AtomicUsize,
    pub capacity: AtomicUsize,
    required: AtomicUsize,
    attempted_calls: AtomicUsize,
    attempted_rows: AtomicUsize,
    pub calls: AtomicU64,
    pub events: AtomicU64,
    pub zero_writes: AtomicU64,
    pub overflow: AtomicU64,
    pub refusals: AtomicU64,
    pub lost_drains: AtomicU64,
    pub lost_events: AtomicU64,
    pub lost_events_unknown: AtomicU64,
    pub partial_intervals: AtomicU64,
    pub partial_events: AtomicU64,
    pub drains: AtomicU64,
    pub handed_over: AtomicU64,
    pub overlaps: AtomicU64,
    pub prepare_failures: AtomicU64,
    prepare_last_refusal: Mutex<Option<&'static str>>,
    pub hourly_peak_events: AtomicUsize,
    pub hourly_peak_capacity: AtomicUsize,
}
impl<T: Event> Default for EventLedger<T> {
    fn default() -> Self {
        Self::new()
    }
}
impl<T: Event> EventLedger<T> {
    pub const fn new() -> Self {
        Self {
            store: Mutex::new(Store::new()),
            spare: Mutex::new(None),
            retired: Mutex::new(None),
            poisoned: AtomicBool::new(false),
            native_recovery: AtomicBool::new(false),
            stranded: AtomicBool::new(false),
            active: AtomicUsize::new(0),
            capacity: AtomicUsize::new(0),
            required: AtomicUsize::new(0),
            attempted_calls: AtomicUsize::new(0),
            attempted_rows: AtomicUsize::new(0),
            calls: AtomicU64::new(0),
            events: AtomicU64::new(0),
            zero_writes: AtomicU64::new(0),
            overflow: AtomicU64::new(0),
            refusals: AtomicU64::new(0),
            lost_drains: AtomicU64::new(0),
            lost_events: AtomicU64::new(0),
            lost_events_unknown: AtomicU64::new(0),
            partial_intervals: AtomicU64::new(0),
            partial_events: AtomicU64::new(0),
            drains: AtomicU64::new(0),
            handed_over: AtomicU64::new(0),
            overlaps: AtomicU64::new(0),
            prepare_failures: AtomicU64::new(0),
            prepare_last_refusal: Mutex::new(None),
            hourly_peak_events: AtomicUsize::new(0),
            hourly_peak_capacity: AtomicUsize::new(0),
        }
    }
    pub fn restore_sequence(&self, previous: Option<u64>) -> Result<(), &'static str> {
        if self.active.load(Ordering::SeqCst) != 0 {
            return Err("event ledger sequence restoration requires quiet callbacks");
        }
        let next = match previous {
            Some(previous) => previous
                .checked_add(1)
                .ok_or("event ledger event identity exhausted")?,
            None => 0,
        };
        let mut store = self
            .store
            .lock()
            .map_err(|_| "event ledger sequence storage poisoned")?;
        store.next_id = store.next_id.max(next);
        Ok(())
    }
    pub fn demand(&self) -> usize {
        self.capacity
            .load(Ordering::Acquire)
            .max(self.required.load(Ordering::Acquire))
    }
    pub fn refuse_preparation(&self, reason: &'static str) {
        *self
            .prepare_last_refusal
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(reason);
        self.prepare_failures.fetch_add(1, Ordering::Relaxed);
    }
    pub fn prepare_last_refusal(&self) -> Option<&'static str> {
        *self
            .prepare_last_refusal
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    pub fn prepare(&self, demand: usize) {
        engine_allocation::advisory(|| self.prepare_storage(demand));
    }

    fn prepare_storage(&self, demand: usize) {
        if let Ok(mut retired) = self.retired.lock() {
            drop(retired.take());
        }
        let demand = demand.max(self.required.load(Ordering::Acquire));
        if demand <= self.capacity.load(Ordering::Acquire) {
            return;
        }
        let mut spare = Vec::new();
        if engine_allocation::reserve_exact(&mut spare, demand).is_err() {
            self.refuse_preparation("event ledger preparation allocation failed");
            return;
        }
        if let Ok(mut slot) = self.spare.lock() {
            if slot
                .as_ref()
                .is_none_or(|old| old.capacity() < spare.capacity())
            {
                *slot = Some(spare);
            }
            self.capacity.fetch_max(demand, Ordering::Release);
        }
    }
    pub fn enter(&self) {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.active.fetch_add(1, Ordering::SeqCst) != 0 {
            self.overlaps.fetch_add(1, Ordering::Relaxed);
            self.lost_events_unknown.fetch_add(1, Ordering::Relaxed);
            self.refuse("event ledger native calls overlap");
        }
    }
    pub fn attempt(&self) {
        let attempted = self
            .attempted_calls
            .fetch_add(1, Ordering::Relaxed)
            .saturating_add(1);
        crate::output_log::raise(&self.required, attempted, Ordering::Release);
    }
    pub fn leave(&self) {
        if self.active.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.stranded.store(false, Ordering::SeqCst);
        }
    }
    pub fn mark_stranded(&self) {
        if self.active.load(Ordering::SeqCst) != 0 {
            self.stranded.store(true, Ordering::SeqCst);
            self.native_recovery.store(true, Ordering::SeqCst);
        }
    }
    fn discard(&self, store: &mut Store<T>) {
        self.lost_events
            .fetch_add(store.entries.len() as u64, Ordering::Relaxed);
        store.entries.clear();
    }
    pub fn refuse(&self, reason: &'static str) {
        if !matches!(
            reason,
            STORAGE_FAILED | "event ledger observation invalidated"
        ) {
            self.native_recovery.store(true, Ordering::SeqCst);
        }
        self.invalidate();
        if let Ok(mut store) = self.store.try_lock() {
            store.refusal.get_or_insert(reason);
            self.discard(&mut store);
        }
    }
    fn invalidate(&self) {
        self.refusals.fetch_add(1, Ordering::Relaxed);
        self.poisoned.store(true, Ordering::SeqCst);
    }
    fn record_lost_drain(&self) {
        self.lost_drains.fetch_add(1, Ordering::Relaxed);
        self.lost_events_unknown.fetch_add(1, Ordering::Relaxed);
        self.invalidate();
    }
    /// # Safety
    /// Caller must own the active session's recovery or publication failure path (or an isolated
    /// test ledger) when invalidating live event-ledger observation.
    pub unsafe fn lost_drain(&self) {
        self.record_lost_drain();
    }
    fn record_lost_output(&self, events: usize) {
        self.lost_events.fetch_add(events as u64, Ordering::Relaxed);
        self.lost_drains.fetch_add(1, Ordering::Relaxed);
        self.invalidate();
    }
    /// # Safety
    /// Caller must own the active session's projection or publication failure path (or an isolated
    /// test ledger) when invalidating live event-ledger output.
    pub unsafe fn lost_output(&self, events: usize) {
        self.record_lost_output(events);
    }
    pub fn claim(&self, key: (usize, usize)) -> Result<usize, &'static str> {
        let mut store = self.store.try_lock().map_err(|_| {
            self.overlaps.fetch_add(1, Ordering::Relaxed);
            "event ledger concurrent writer"
        })?;
        if let Some(claim) = &store.claim {
            self.overlaps.fetch_add(1, Ordering::Relaxed);
            return Err(if claim.key == key {
                "event ledger writers overlap the same native record"
            } else {
                "event ledger native calls overlap"
            });
        }
        let token = store.next_call;
        store.next_call = token
            .checked_add(1)
            .ok_or("event ledger claim identity overflow")?;
        store.claim = Some(Claim { token, key });
        Ok(token)
    }
    pub fn complete(
        &self,
        token: usize,
        event: Result<Option<T>, &'static str>,
    ) -> Result<(), &'static str> {
        let mut store = self.store.try_lock().map_err(|_| {
            self.overlaps.fetch_add(1, Ordering::Relaxed);
            "event ledger concurrent post writer"
        })?;
        if store
            .claim
            .as_ref()
            .is_none_or(|claim| claim.token != token)
        {
            return Err("event ledger pending claim missing");
        }
        store.claim = None;
        let event = event?;
        if event.is_some() {
            let attempted = self
                .attempted_rows
                .fetch_add(1, Ordering::Relaxed)
                .saturating_add(1);
            crate::output_log::raise(&self.required, attempted, Ordering::Release);
        }
        if self.poisoned.load(Ordering::SeqCst) {
            return Err("event ledger observation invalidated");
        }
        let Some(mut event) = event else {
            self.zero_writes.fetch_add(1, Ordering::Relaxed);
            return Ok(());
        };
        if store.entries.len() == store.entries.capacity() {
            self.overflow.fetch_add(1, Ordering::Relaxed);
            self.required.fetch_max(
                self.capacity
                    .load(Ordering::Acquire)
                    .saturating_mul(2)
                    .max(store.entries.len().saturating_add(1)),
                Ordering::Release,
            );
            engine_allocation::advisory(|| engine_allocation::reserve(&mut store.entries, 1))
                .map_err(|_| STORAGE_FAILED)?;
        }
        event.set_id(store.next_id);
        store.next_id = store
            .next_id
            .checked_add(1)
            .ok_or("event ledger event identity overflow")?;
        store.entries.push(event);
        self.events.fetch_add(1, Ordering::Relaxed);
        let len = store.entries.len();
        if len > self.hourly_peak_events.load(Ordering::Relaxed) {
            self.hourly_peak_events.store(len, Ordering::Relaxed);
            self.hourly_peak_capacity
                .store(store.entries.capacity(), Ordering::Relaxed);
        }
        Ok(())
    }
    /// # Safety
    /// Caller must run on the admitted hourly capture boundary as the sole consumer advancing this
    /// ledger's clock and interval (or own an isolated test ledger).
    pub unsafe fn boundary(&self, clock: Option<Clock>) {
        self.advance_boundary(clock);
    }
    fn advance_boundary(&self, clock: Option<Clock>) {
        let Some(clock) = clock else {
            self.record_lost_drain();
            return;
        };
        if self.active.load(Ordering::SeqCst) != 0 {
            self.mark_stranded();
            self.record_lost_drain();
            return;
        }
        let generation = self.calls.load(Ordering::SeqCst);
        let Ok(mut store) = self.store.try_lock() else {
            self.native_recovery.store(true, Ordering::SeqCst);
            self.record_lost_drain();
            return;
        };
        self.attempted_calls.store(0, Ordering::Relaxed);
        self.attempted_rows.store(0, Ordering::Relaxed);
        let transition = store.world_generation != crate::world_lifetime::generation()
            || !store.clock.is_some_and(|before| {
                before.hour.checked_add(1) == Some(clock.hour)
                    && before.campaign_id == clock.campaign_id
                    && before.play_session_started_at == clock.play_session_started_at
            });
        store.clock = Some(clock);
        store.world_generation = crate::world_lifetime::generation();
        if transition {
            self.partial_events
                .fetch_add(store.entries.len() as u64, Ordering::Relaxed);
            store.entries.clear();
            store.claim = None;
            store.partial = true;
            store.recovery = false;
            store.refusal = None;
            self.poisoned.store(false, Ordering::SeqCst);
            self.native_recovery.store(false, Ordering::SeqCst);
        } else if self.poisoned.swap(false, Ordering::SeqCst) {
            self.discard(&mut store);
            store.claim = None;
            store.refusal.get_or_insert("event ledger lost interval");
            store.recovery = self.native_recovery.swap(false, Ordering::SeqCst);
        } else {
            store.refusal = None;
            store.partial = std::mem::take(&mut store.recovery);
        }
        if self.active.load(Ordering::SeqCst) != 0
            || self.calls.load(Ordering::SeqCst) != generation
        {
            self.overlaps.fetch_add(1, Ordering::Relaxed);
            self.lost_events_unknown.fetch_add(1, Ordering::Relaxed);
            self.refusals.fetch_add(1, Ordering::Relaxed);
            self.native_recovery.store(true, Ordering::SeqCst);
            self.poisoned.store(true, Ordering::SeqCst);
            store
                .refusal
                .get_or_insert("event ledger writer overlaps boundary");
            self.discard(&mut store);
        }
        if store.partial {
            self.partial_intervals.fetch_add(1, Ordering::Relaxed);
        }
    }
    pub fn interval_incomplete(&self) -> bool {
        self.poisoned.load(Ordering::SeqCst)
            || self.active.load(Ordering::SeqCst) != 0
            || self
                .store
                .try_lock()
                .map_or(true, |store| store.partial || store.refusal.is_some())
    }
    /// # Safety
    /// Caller must be the admitted sole consumer draining this ledger while its storage stays live
    /// and teardown is excluded (or own an isolated test ledger).
    pub unsafe fn drain(&self, output: &mut Vec<T>) -> Result<usize, &'static str> {
        self.drain_buffer(output)
    }
    fn drain_buffer(&self, output: &mut Vec<T>) -> Result<usize, &'static str> {
        self.drain_buffer_with(output, || {})
    }
    fn drain_buffer_with(
        &self,
        output: &mut Vec<T>,
        after_transfer: impl FnOnce(),
    ) -> Result<usize, &'static str> {
        self.drains.fetch_add(1, Ordering::Relaxed);
        if self.active.load(Ordering::SeqCst) != 0 {
            self.mark_stranded();
            self.record_lost_drain();
            return Err("event ledger active or unwound native writer at drain");
        }
        let generation = self.calls.load(Ordering::SeqCst);
        let mut store = self
            .store
            .try_lock()
            .map_err(|_| "event ledger writer overlaps drain")?;
        if let Ok(mut slot) = self.spare.try_lock()
            && let Ok(mut retired) = self.retired.try_lock()
            && retired.is_none()
            && slot.as_ref().is_some_and(|spare| {
                spare.capacity() >= store.entries.len()
                    && spare.capacity() > store.entries.capacity()
            })
        {
            let mut spare = slot.take().unwrap();
            spare.extend_from_slice(&store.entries);
            std::mem::swap(&mut store.entries, &mut spare);
            *retired = Some(spare);
        }
        if let Some(reason) = store.refusal {
            self.discard(&mut store);
            return Err(reason);
        }
        if self.poisoned.load(Ordering::SeqCst) {
            self.discard(&mut store);
            return Err("event ledger lost interval");
        }
        if store.partial {
            self.partial_events
                .fetch_add(store.entries.len() as u64, Ordering::Relaxed);
            store.entries.clear();
            return Err("event ledger first/branch/recovery interval is partial");
        }
        output.clear();
        engine_allocation::reserve_exact(output, store.entries.len())
            .map_err(|_| "event ledger drain allocation failed")?;
        
        if output.capacity() < store.entries.len() {
            self.refusals.fetch_add(1, Ordering::Relaxed);
            self.discard(&mut store);
            return Err("event ledger drain storage exhausted");
        }
        if output.capacity() >= store.entries.capacity() {
            std::mem::swap(output, &mut store.entries);
        } else {
            output.extend_from_slice(&store.entries);
            store.entries.clear();
        }
        after_transfer();
        let poisoned = self.poisoned.load(Ordering::SeqCst);
        let native_overlap = self.active.load(Ordering::SeqCst) != 0
            || self.calls.load(Ordering::SeqCst) != generation;
        if poisoned || native_overlap {
            if native_overlap {
                self.overlaps.fetch_add(1, Ordering::Relaxed);
                self.native_recovery.store(true, Ordering::SeqCst);
            }
            let len = output.len();
            output.clear();
            drop(store);
            self.record_lost_output(len);
            return Err(if native_overlap {
                "event ledger writer overlaps hourly drain"
            } else {
                "event ledger lost interval"
            });
        }
        self.handed_over
            .fetch_add(output.len() as u64, Ordering::Relaxed);
        Ok(output.len())
    }
}
