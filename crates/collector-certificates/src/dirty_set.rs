
use collector_primitives::asymmetric::{FlightGate, FlightGuard};
use std::{
    ptr,
    sync::atomic::{
        AtomicBool, AtomicPtr, AtomicU64, AtomicUsize,
        Ordering::{Acquire, Relaxed, Release, SeqCst},
    },
};

const BITS: usize = u64::BITS as usize;

struct Bits {
    words: Vec<AtomicU64>,
}

impl Bits {
    fn new(words: usize) -> Option<Box<Self>> {
        let mut bits = engine_allocation::vec(words).ok()?;
        bits.resize_with(words, AtomicU64::default);
        engine_allocation::boxed(Self { words: bits }).ok()
    }

    fn ids(&self) -> usize {
        self.words.len() * BITS
    }
}

/// Frees a bitmap.
///
/// # Safety
/// `bits` is null or came from `Box::into_raw`, and no writer or consumer can reach it any more.
unsafe fn free(bits: *mut Bits) {
    if !bits.is_null() {
        drop(unsafe { Box::from_raw(bits) });
    }
}

pub struct DirtySet {
    bits: AtomicPtr<Bits>,
    offered: AtomicPtr<Bits>,
    draining: AtomicPtr<Bits>,
    retired: AtomicPtr<Bits>,
    capacity: AtomicUsize,
    requested: AtomicUsize,
    epoch: AtomicU64,
    active: FlightGate,
    enabled: AtomicBool,
    poisoned: AtomicBool,
    installs: AtomicU64,
    deferred: AtomicU64,
    held: AtomicU64,
    failed_offers: AtomicU64,
    overflows: AtomicU64,
    demand: AtomicUsize,
    outgrown: AtomicBool,
    everies: AtomicU64,
    taken: AtomicU64,
    refused: AtomicU64,
}

impl Default for DirtySet {
    fn default() -> Self {
        Self::new()
    }
}

impl DirtySet {
    pub const fn new() -> Self {
        Self {
            bits: AtomicPtr::new(ptr::null_mut()),
            offered: AtomicPtr::new(ptr::null_mut()),
            draining: AtomicPtr::new(ptr::null_mut()),
            retired: AtomicPtr::new(ptr::null_mut()),
            capacity: AtomicUsize::new(0),
            requested: AtomicUsize::new(0),
            epoch: AtomicU64::new(1),
            active: FlightGate::new(0),
            enabled: AtomicBool::new(false),
            poisoned: AtomicBool::new(false),
            installs: AtomicU64::new(0),
            deferred: AtomicU64::new(0),
            held: AtomicU64::new(0),
            failed_offers: AtomicU64::new(0),
            overflows: AtomicU64::new(0),
            demand: AtomicUsize::new(0),
            outgrown: AtomicBool::new(false),
            everies: AtomicU64::new(0),
            taken: AtomicU64::new(0),
            refused: AtomicU64::new(0),
        }
    }

    #[inline]
    fn installed(&self) -> Option<&Bits> {
        // SAFETY: during capture a bitmap is freed only after a boundary replaced it and saw no
        // writer running, and consumers run only after the boundary; teardown (`release`) frees
        // the installed bitmap once callbacks and acquisition readers have quiesced.
        unsafe { self.bits.load(Acquire).as_ref() }
    }

    fn new_epoch(&self) {
        if self.epoch.fetch_add(1, SeqCst) == u64::MAX {
            self.poison();
        }
    }

    fn observing(&self) -> bool {
        self.enabled.load(SeqCst) && !self.poisoned.load(SeqCst)
    }

    #[inline]
    fn mark(&self, id: usize) -> Mark<'_> {
        match self.installed().and_then(|bits| bits.words.get(id / BITS)) {
            Some(word) => {
                let bit = 1 << (id % BITS);
                if word.load(Relaxed) & bit == 0 {
                    word.fetch_or(bit, Release);
                }
                Mark::Word(word, bit)
            }
            None => {
                self.overflows.fetch_add(1, Relaxed);
                self.demand.fetch_max(id.saturating_add(1), SeqCst);
                self.outgrown.store(true, SeqCst);
                self.new_epoch();
                Mark::Overflow(id)
            }
        }
    }

    #[inline]
    pub fn notify(&self, id: usize) -> Dirty<'_> {
        let flight = self.active.enter(false);
        let mark = self.mark(id);
        Dirty {
            set: self,
            mark,
            _flight: flight,
        }
    }

    pub fn notify_every(&self) -> Dirty<'_> {
        let flight = self.active.enter(false);
        self.everies.fetch_add(1, Relaxed);
        self.new_epoch();
        Dirty {
            set: self,
            mark: Mark::Every,
            _flight: flight,
        }
    }

    #[inline]
    pub fn mark_in_flight(&self, id: usize) -> RawMark<'_> {
        RawMark {
            set: self,
            mark: self.mark(id),
        }
    }

    pub fn mark_every_in_flight(&self) -> RawMark<'_> {
        self.everies.fetch_add(1, Relaxed);
        self.new_epoch();
        RawMark {
            set: self,
            mark: Mark::Every,
        }
    }

    pub fn take(&self, visit: impl FnMut(usize)) -> Option<u64> {
        self.take_with_flight(None, visit)
    }

    pub fn take_with_flight(
        &self,
        external: Option<&FlightGate>,
        mut visit: impl FnMut(usize),
    ) -> Option<u64> {
        if !self.observing() {
            return None;
        }
        if self.active.any_active() || external.is_some_and(FlightGate::any_active) {
            self.refused.fetch_add(1, Relaxed);
            return None;
        }
        let epoch = self.epoch.load(SeqCst);
        let bits = self.installed()?;
        let mut taken = 0;
        for (index, word) in bits.words.iter().enumerate() {
            if word.load(Relaxed) == 0 {
                continue;
            }
            let mut value = word.swap(0, SeqCst);
            while value != 0 {
                visit(index * BITS + value.trailing_zeros() as usize);
                value &= value - 1;
                taken += 1;
            }
        }
        self.taken.fetch_add(taken, Relaxed);
        if self.epoch.load(SeqCst) == epoch
            && !self.active.any_active()
            && !external.is_some_and(FlightGate::any_active)
        {
            Some(epoch)
        } else {
            self.refused.fetch_add(1, Relaxed);
            None
        }
    }

    pub fn boundary(&self, invalidate: bool) -> bool {
        self.boundary_with_flight(invalidate, false)
    }

    pub fn boundary_with_flight(&self, invalidate: bool, external_active: bool) -> bool {
        if invalidate {
            self.new_epoch();
        }
        let any_active = || external_active || self.active.any_active();
        let first = self.bits.load(SeqCst).is_null();
        if !invalidate && !first && !self.outgrown.load(SeqCst) {
            if !self.offered.load(SeqCst).is_null() {
                self.held.fetch_add(1, Relaxed);
            }
            if !self.draining.load(SeqCst).is_null() && !any_active() {
                self.retire_drained();
            }
            return false;
        }
        if any_active() {
            if !self.offered.load(SeqCst).is_null() || !self.draining.load(SeqCst).is_null() {
                self.deferred.fetch_add(1, Relaxed);
            }
            return false;
        }
        self.retire_drained();
        if !self.draining.load(SeqCst).is_null() || !self.retired.load(SeqCst).is_null() {
            return false;
        }
        let next = self.offered.swap(ptr::null_mut(), SeqCst);
        // SAFETY: an offered bitmap is owned here once swapped out.
        let Some(ids) = unsafe { next.as_ref() }.map(Bits::ids) else {
            return false;
        };
        self.new_epoch();
        let previous = self.bits.swap(next, SeqCst);
        self.new_epoch();
        self.capacity.store(ids, Relaxed);
        if ids >= self.demand.load(SeqCst) {
            self.outgrown.store(false, SeqCst);
        }
        self.installs.fetch_add(1, Relaxed);
        self.draining.store(previous, SeqCst);
        if !any_active() {
            self.retire_drained();
        }
        true
    }

    fn retire_drained(&self) {
        let drained = self.draining.load(SeqCst);
        if !drained.is_null()
            && self
                .retired
                .compare_exchange(ptr::null_mut(), drained, SeqCst, SeqCst)
                .is_ok()
        {
            self.draining.store(ptr::null_mut(), SeqCst);
        }
    }

    pub fn offer(&self, ids: usize) {
        let ids = ids.max(self.demand.load(SeqCst));
        let Some(words) = ids.checked_add(BITS - 1).map(|bits| bits / BITS) else {
            let _ = engine_allocation::oom();
            self.failed_offers.fetch_add(1, Relaxed);
            return;
        };
        let words = words.max(1);
        if words * BITS <= self.requested.load(SeqCst) {
            return;
        }
        let Some(bits) = Bits::new(words) else {
            self.failed_offers.fetch_add(1, Relaxed);
            return;
        };
        self.requested.store(words * BITS, SeqCst);
        let previous = self.offered.swap(Box::into_raw(bits), SeqCst);
        // SAFETY: an offered bitmap was never installed; the swap owns it.
        unsafe { free(previous) };
    }

    pub fn collect(&self) {
        let retired = self.retired.swap(ptr::null_mut(), SeqCst);
        // SAFETY: only a drained bitmap is retired, and the swap owns it.
        unsafe { free(retired) };
    }

    /// Free every bitmap.
    ///
    /// # Safety
    /// No writer or consumer may run: the hooks are removed and drained, and
    /// the acquisition pool has stopped.
    pub unsafe fn release(&self) {
        for bits in [&self.bits, &self.offered, &self.draining, &self.retired] {
            unsafe { free(bits.swap(ptr::null_mut(), SeqCst)) };
        }
        self.capacity.store(0, Relaxed);
        self.requested.store(0, SeqCst);
        self.demand.store(0, SeqCst);
        self.outgrown.store(false, SeqCst);
        self.new_epoch();
    }

    pub fn set_enabled(&self, enabled: bool) {
        if enabled {
            self.new_epoch();
        }
        self.enabled.store(enabled, SeqCst);
    }

    pub fn poison(&self) {
        self.poisoned.store(true, SeqCst);
    }

    pub fn poisoned(&self) -> bool {
        self.poisoned.load(SeqCst)
    }

    pub fn active(&self) -> usize {
        self.active.active()
    }

}

impl Drop for DirtySet {
    fn drop(&mut self) {
        // SAFETY: exclusive access; nothing else can reach the bitmaps.
        unsafe { self.release() };
    }
}

enum Mark<'a> {
    Word(&'a AtomicU64, u64),
    Overflow(usize),
    Every,
}

#[must_use]
pub struct RawMark<'a> {
    set: &'a DirtySet,
    mark: Mark<'a>,
}

impl Drop for RawMark<'_> {
    #[inline]
    fn drop(&mut self) {
        match self.mark {
            Mark::Word(word, bit) => {
                if word.load(Relaxed) & bit == 0 {
                    word.fetch_or(bit, Release);
                }
            }
            Mark::Overflow(id) => {
                let _ = self.set.mark(id);
            }
            Mark::Every => self.set.new_epoch(),
        }
    }
}

#[must_use]
pub struct Dirty<'a> {
    set: &'a DirtySet,
    mark: Mark<'a>,
    _flight: FlightGuard<'a>,
}

impl Drop for Dirty<'_> {
    #[inline]
    fn drop(&mut self) {
        match self.mark {
            Mark::Word(word, bit) => {
                if word.load(Relaxed) & bit == 0 {
                    word.fetch_or(bit, Release);
                }
            }
            Mark::Overflow(id) => {
                let _ = self.set.mark(id);
            }
            Mark::Every => self.set.new_epoch(),
        }
    }
}
