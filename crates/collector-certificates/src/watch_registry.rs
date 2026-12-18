
use collector_primitives::asymmetric;
use std::{
    cell::Cell,
    ptr,
    sync::atomic::{
        AtomicBool, AtomicPtr, AtomicU64, AtomicUsize,
        Ordering::{Acquire, Relaxed, Release, SeqCst},
    },
};

thread_local! {
    static QUIESCENT_GROWTH: Cell<bool> = const { Cell::new(false) };
}

struct QuiescentGrowth(bool);
impl Drop for QuiescentGrowth {
    fn drop(&mut self) {
        QUIESCENT_GROWTH.set(self.0);
    }
}

/// # Safety
/// The caller holds the native world's quiescent acquisition lease and
/// exclusively owns capture and registration for every registry bounded inside
/// `f`. No certificate query, concurrent boundary, or release may run during
/// `f`.
pub unsafe fn with_quiescent_growth<R>(f: impl FnOnce() -> R) -> R {
    let _guard = QuiescentGrowth(QUIESCENT_GROWTH.replace(true));
    f()
}

const RUNNING_BITS: u32 = 20;
const RUNNING_LIMIT: u64 = 1 << (RUNNING_BITS - 1);
const UNTRUSTED_ACTIVE: usize = usize::MAX >> 8;
const RUNNING: u64 = 1;
const REVISION: u64 = 1 << RUNNING_BITS;
const UNTRUSTED: u64 = 1 << 63;
const LAST_REVISION: u64 = (UNTRUSTED - 1) >> RUNNING_BITS;

const fn running(state: u64) -> u64 {
    state & (REVISION - 1)
}

const fn revision(state: u64) -> u64 {
    (state & !UNTRUSTED) >> RUNNING_BITS
}

#[repr(align(64))]
struct Hot(AtomicU64);

#[repr(align(64))]
struct PaddedBool(AtomicBool);

const PROBES: usize = 16;
static REFUSED_TOTAL: AtomicU64 = AtomicU64::new(0);
static PEAK_LOAD: AtomicU64 = AtomicU64::new(0);
const SLOTS_PER_WATCH: usize = 4;
const MIN_SLOTS: usize = 1024;

static DUMMY_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[repr(C)]
#[derive(Default)]
struct Slot {
    address: AtomicUsize,
    sequence: AtomicU64,
}

enum Entries {
    Sequenced(Vec<Slot>),
    Plain(Vec<AtomicUsize>),
}

impl Entries {
    #[inline(always)]
    fn len(&self) -> usize {
        match self {
            Self::Sequenced(slots) => slots.len(),
            Self::Plain(addresses) => addresses.len(),
        }
    }

    #[inline(always)]
    fn address_at(&self, index: usize) -> &AtomicUsize {
        match self {
            Self::Sequenced(slots) => &slots[index].address,
            Self::Plain(addresses) => &addresses[index],
        }
    }

    #[inline(always)]
    fn get_slot(&self, index: usize) -> Option<(&AtomicUsize, &AtomicU64)> {
        match self {
            Self::Sequenced(slots) => slots
                .get(index)
                .map(|slot| (&slot.address, &slot.sequence)),
            Self::Plain(addresses) => addresses
                .get(index)
                .map(|addr| (addr, &DUMMY_SEQUENCE)),
        }
    }
}

struct Table {
    entries: Entries,
    marks: Vec<AtomicU64>,
    min_addr: AtomicUsize,
    max_addr: AtomicUsize,
}

enum Lookup<'a> {
    Watched(usize, &'a AtomicU64),
    Registered(usize, &'a AtomicU64),
    Unwatched,
    Full,
}

const MARK_BITS: usize = u64::BITS as usize;

#[inline]
fn mark_slot(word: &AtomicU64, bit: u64) {
    if word.load(Relaxed) & bit == 0 {
        word.fetch_or(bit, Release);
    }
}

impl Table {

    fn new_with(len: usize, marking: bool, with_sequences: bool) -> Option<Box<Self>> {
        debug_assert!(len.is_power_of_two());
        let entries = if with_sequences {
            let mut slots = engine_allocation::vec(len).ok()?;
            slots.resize_with(len, Slot::default);
            Entries::Sequenced(slots)
        } else {
            let mut addresses = engine_allocation::vec(len).ok()?;
            addresses.resize_with(len, AtomicUsize::default);
            Entries::Plain(addresses)
        };
        let words = if marking { len.div_ceil(MARK_BITS) } else { 0 };
        let mut marks = engine_allocation::vec(words).ok()?;
        marks.resize_with(words, AtomicU64::default);
        engine_allocation::boxed(Self {
            entries,
            marks,
            min_addr: AtomicUsize::new(usize::MAX),
            max_addr: AtomicUsize::new(0),
        })
        .ok()
    }

    #[inline(always)]
    fn len(&self) -> usize {
        self.entries.len()
    }

    #[inline(always)]
    fn sequence_at(&self, index: usize) -> &AtomicU64 {
        match &self.entries {
            Entries::Sequenced(slots) => slots.get(index).map_or(&DUMMY_SEQUENCE, |s| &s.sequence),
            Entries::Plain(_) => &DUMMY_SEQUENCE,
        }
    }

    #[inline(always)]
    fn find_impl<const REGISTER: bool>(&self, address: usize) -> Lookup<'_> {
        if address == 0 {
            return Lookup::Unwatched;
        }
        if !REGISTER {
            let lo = self.min_addr.load(Acquire);
            let hi = self.max_addr.load(Acquire);
            if address < lo || address > hi {
                return Lookup::Unwatched;
            }
        }
        match &self.entries {
            Entries::Sequenced(slots) => {
                let len = slots.len();
                let mask = len - 1;
                let first = crate::table_hash::slot(address as u64, len);
                for probe in 0..PROBES.min(len) {
                    let index = (first + probe) & mask;
                    // SAFETY: `slots.len()` is a non-zero power of two and `mask == len - 1`, so `index < len`.
                    let slot = unsafe { slots.get_unchecked(index) };
                    let mut current = slot.address.load(Relaxed);
                    if REGISTER && current == 0 {
                        if address < self.min_addr.load(Relaxed) {
                            self.min_addr.fetch_min(address, Release);
                        }
                        if address > self.max_addr.load(Relaxed) {
                            self.max_addr.fetch_max(address, Release);
                        }
                        match slot.address.compare_exchange(0, address, SeqCst, SeqCst) {
                            Ok(_) => return Lookup::Registered(index, &slot.sequence),
                            Err(winner) => current = winner,
                        }
                    }
                    if current == address {
                        return Lookup::Watched(index, &slot.sequence);
                    }
                    if current == 0 {
                        return Lookup::Unwatched;
                    }
                }
            }
            Entries::Plain(addresses) => {
                let len = addresses.len();
                let mask = len - 1;
                let first = crate::table_hash::slot(address as u64, len);
                for probe in 0..PROBES.min(len) {
                    let index = (first + probe) & mask;
                    // SAFETY: `addresses.len()` is a non-zero power of two and `mask == len - 1`, so `index < len`.
                    let slot_addr = unsafe { addresses.get_unchecked(index) };
                    let mut current = slot_addr.load(Relaxed);
                    if REGISTER && current == 0 {
                        if address < self.min_addr.load(Relaxed) {
                            self.min_addr.fetch_min(address, Release);
                        }
                        if address > self.max_addr.load(Relaxed) {
                            self.max_addr.fetch_max(address, Release);
                        }
                        match slot_addr.compare_exchange(0, address, SeqCst, SeqCst) {
                            Ok(_) => return Lookup::Registered(index, &DUMMY_SEQUENCE),
                            Err(winner) => current = winner,
                        }
                    }
                    if current == address {
                        return Lookup::Watched(index, &DUMMY_SEQUENCE);
                    }
                    if current == 0 {
                        return Lookup::Unwatched;
                    }
                }
            }
        }
        if REGISTER {
            Lookup::Full
        } else {
            Lookup::Unwatched
        }
    }

    #[inline(always)]
    fn find_read(&self, address: usize) -> Lookup<'_> {
        self.find_impl::<false>(address)
    }

    #[inline(always)]
    fn find_or_register(&self, address: usize) -> Lookup<'_> {
        self.find_impl::<true>(address)
    }

    #[cfg(test)]
    fn find(&self, address: usize, register: bool) -> Lookup<'_> {
        if register {
            self.find_or_register(address)
        } else {
            self.find_read(address)
        }
    }

    #[inline]
    fn mark_of(&self, index: usize) -> Option<(&AtomicU64, u64)> {
        self.marks
            .get(index / MARK_BITS)
            .map(|word| (word, 1 << (index % MARK_BITS)))
    }

    fn clear(&self) {
        match &self.entries {
            Entries::Sequenced(slots) => {
                for slot in slots {
                    slot.sequence.store(0, Relaxed);
                    slot.address.store(0, Relaxed);
                }
            }
            Entries::Plain(addresses) => {
                for address in addresses {
                    address.store(0, Relaxed);
                }
            }
        }
        for word in &self.marks {
            word.store(0, Relaxed);
        }
        self.min_addr.store(usize::MAX, Release);
        self.max_addr.store(0, Release);
    }
}

/// Frees a table.
///
/// # Safety
/// `table` is null or came from `Box::into_raw`, and no notification or capture can reach it any
/// more.
unsafe fn free(table: *mut Table) {
    if !table.is_null() {
        drop(unsafe { Box::from_raw(table) });
    }
}

#[derive(Clone, Copy)]
enum Admission {
    None,
    Slot(u8, u8, core::marker::PhantomData<*mut ()>),
    Slow,
}

impl Admission {
    #[inline(always)]
    fn active(self) -> bool {
        !matches!(self, Self::None)
    }
}

pub struct WatchRegistry {
    table: AtomicPtr<Table>,
    epoch: AtomicU64,
    capacity: AtomicUsize,
    enabled: AtomicBool,
    poisoned: AtomicBool,
    purge: bool,
    marking: bool,
    sequences: bool,
    synchronous: bool,
    state: Hot,
    dirty: PaddedBool,
    revision: AtomicU64,
    flush_seq: AtomicU64,
    registered: AtomicUsize,
    refused: AtomicU64,
    offered: AtomicPtr<Table>,
    offer_lock: std::sync::Mutex<()>,
    draining: AtomicPtr<Table>,
    retired: AtomicPtr<Table>,
    requested: AtomicUsize,
    refused_at_offer: AtomicU64,
    refused_at_clear: AtomicU64,
    purged_for_refusal: AtomicBool,
    clears: AtomicU64,
    installs: AtomicU64,
    deferred: AtomicU64,
    held: AtomicU64,
    failed_offers: AtomicU64,
    taken: AtomicU64,
    refused_takes: AtomicU64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Boundary {
    Unchanged,
    Deferred,
    Cleared,
    Installed,
}
impl Boundary {
    pub fn installed(self) -> bool {
        self == Self::Installed
    }
    pub fn renewed(self) -> bool {
        matches!(self, Self::Cleared | Self::Installed)
    }
}

impl Default for WatchRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl WatchRegistry {
    pub const fn new() -> Self {
        Self::with(true, false, true)
    }

    pub const fn retaining() -> Self {
        Self::with(false, false, true)
    }

    pub const fn marking() -> Self {
        Self::with(true, true, true)
    }

    pub const fn marks_only() -> Self {
        Self::with(true, true, false)
    }

    pub const fn with_synchronous(mut self) -> Self {
        self.synchronous = true;
        self
    }

    const fn with(purge: bool, marking: bool, sequences: bool) -> Self {
        Self {
            table: AtomicPtr::new(ptr::null_mut()),
            offered: AtomicPtr::new(ptr::null_mut()),
            offer_lock: std::sync::Mutex::new(()),
            draining: AtomicPtr::new(ptr::null_mut()),
            retired: AtomicPtr::new(ptr::null_mut()),
            capacity: AtomicUsize::new(0),
            requested: AtomicUsize::new(0),
            registered: AtomicUsize::new(0),
            purge,
            marking,
            sequences,
            synchronous: false,
            epoch: AtomicU64::new(1),
            state: Hot(AtomicU64::new(0)),
            dirty: PaddedBool(AtomicBool::new(false)),
            revision: AtomicU64::new(0),
            flush_seq: AtomicU64::new(0),
            enabled: AtomicBool::new(false),
            poisoned: AtomicBool::new(false),
            refused: AtomicU64::new(0),
            refused_at_offer: AtomicU64::new(0),
            refused_at_clear: AtomicU64::new(0),
            purged_for_refusal: AtomicBool::new(false),
            clears: AtomicU64::new(0),
            installs: AtomicU64::new(0),
            deferred: AtomicU64::new(0),
            held: AtomicU64::new(0),
            failed_offers: AtomicU64::new(0),
            taken: AtomicU64::new(0),
            refused_takes: AtomicU64::new(0),
        }
    }

    #[inline]
    fn table(&self) -> Option<&Table> {
        // SAFETY: during capture only a retired table is freed (`collect`); teardown (`release`)
        // frees the installed table once callbacks and acquisition readers have quiesced. A
        // boundary swap parks the old table in `draining`, since a notification that entered
        // after the quiet check may still hold its mark; `retire_drained` retires it only once a
        // later quiet check sees none running.
        // Worker growth retires the old table at once, which its exclusive lease allows because
        // no notifier runs during the call. A `Notification` keeps its mark until it drops and
        // counts as running until then, so neither path reclaims a table under a live guard.
        unsafe { self.table.load(Acquire).as_ref() }
    }

    #[inline]
    fn increment(&self, value: &AtomicU64) {
        if value.fetch_add(1, SeqCst) == u64::MAX {
            self.poison();
        }
    }

    #[inline]
    fn bump_sequence(&self, value: &AtomicU64) {
        let prev = value.load(Relaxed);
        if prev == u64::MAX {
            self.poison();
        } else {
            value.store(prev + 1, Release);
        }
    }

    fn new_epoch(&self) {
        self.increment(&self.epoch);
    }

    #[inline(always)]
    fn tag(&self) -> usize {
        std::ptr::from_ref::<Self>(self) as usize
    }

    #[inline(always)]
    fn admit(&self, writer: bool) -> Admission {
        if !self.synchronous
            && self.state.0.load(Relaxed) == 0
            && let Some((slot_idx, entry_idx)) = asymmetric::enter_slot(self.tag())
        {
            if writer && !self.dirty.0.load(Relaxed) {
                self.dirty.0.store(true, Relaxed);
            }
            return Admission::Slot(slot_idx, entry_idx, core::marker::PhantomData);
        }
        if self.admit_word(writer) {
            Admission::Slow
        } else {
            Admission::None
        }
    }

    #[cold]
    #[inline(never)]
    fn admit_word(&self, writer: bool) -> bool {
        let delta = RUNNING + if writer { REVISION } else { 0 };
        let current = self.state.0.load(Relaxed);
        if current & UNTRUSTED == 0
            && running(current) + 1 < RUNNING_LIMIT / 2
            && (!writer || revision(current) < LAST_REVISION - (RUNNING_LIMIT / 2))
        {
            let before = self.state.0.fetch_add(delta, SeqCst);
            if before & UNTRUSTED == 0
                && running(before) + 1 < RUNNING_LIMIT
                && (!writer || revision(before) < LAST_REVISION)
            {
                return true;
            }
            return self.admit_overflow(delta);
        }
        self.admit_slow(writer)
    }

    #[cold]
    #[inline(never)]
    fn admit_overflow(&self, delta: u64) -> bool {
        self.state.0.fetch_or(UNTRUSTED, SeqCst);
        self.state.0.fetch_sub(delta, SeqCst);
        self.poison();
        false
    }

    #[cold]
    #[inline(never)]
    fn admit_slow(&self, writer: bool) -> bool {
        let mut current = self.state.0.load(Relaxed);
        loop {
            if current & UNTRUSTED != 0 {
                return false;
            }
            let full = running(current) + 1 >= RUNNING_LIMIT
                || writer && revision(current) == LAST_REVISION;
            let next = if full {
                current | UNTRUSTED
            } else {
                current + RUNNING + if writer { REVISION } else { 0 }
            };
            match self
                .state
                .0
                .compare_exchange_weak(current, next, SeqCst, Relaxed)
            {
                Ok(_) if full => {
                    self.poison();
                    return false;
                }
                Ok(_) => return true,
                Err(actual) => current = actual,
            }
        }
    }

    #[inline(always)]
    fn enter(&self) -> Admission {
        self.admit(true)
    }

    #[inline(always)]
    fn leave(&self, admit: Admission) {
        match admit {
            Admission::Slot(slot_idx, entry_idx, _) => asymmetric::leave_slot(slot_idx, entry_idx),
            Admission::Slow => {
                self.state.0.fetch_sub(RUNNING, SeqCst);
            }
            Admission::None => {}
        }
    }

    fn lock_flush(&self) -> u64 {
        loop {
            let seq = self.flush_seq.load(Acquire);
            if seq & 1 != 0 {
                std::hint::spin_loop();
                continue;
            }
            if self
                .flush_seq
                .compare_exchange_weak(seq, seq + 1, SeqCst, Relaxed)
                .is_ok()
            {
                return seq + 1;
            }
        }
    }

    fn unlock_flush(&self, locked: u64) {
        self.flush_seq.store(locked + 1, SeqCst);
    }

    #[inline]
    fn quiet_now_fast(&self) -> bool {
        let state = self.state.0.load(SeqCst);
        running(state) == 0
            && state & UNTRUSTED == 0
            && (self.synchronous || !asymmetric::any_active(self.tag()))
    }

    #[inline]
    fn quiet_now(&self) -> bool {
        if !self.quiet_now_fast() {
            return false;
        }
        if !self.synchronous && asymmetric::flush_writers_for(self.tag()) {
            self.quiet_now_fast()
        } else {
            true
        }
    }

    fn clean_quiet_revision(&self) -> Option<u64> {
        let seq = self.flush_seq.load(SeqCst);
        if seq & 1 != 0 || self.dirty.0.load(SeqCst) {
            return None;
        }
        let state = self.state.0.load(SeqCst);
        if running(state) != 0 || state & UNTRUSTED != 0 {
            return None;
        }
        let rev = revision(state).wrapping_add(self.revision.load(SeqCst));
        (self.flush_seq.load(SeqCst) == seq).then_some(rev)
    }

    fn clean_sole_runner_revision(&self) -> Option<u64> {
        let seq = self.flush_seq.load(SeqCst);
        if seq & 1 != 0 || self.dirty.0.load(SeqCst) {
            return None;
        }
        let state = self.state.0.load(SeqCst);
        let total = (running(state) as usize).saturating_add(asymmetric::count_active(self.tag()));
        if state & UNTRUSTED != 0 || total != 1 {
            return None;
        }
        let rev = revision(state).wrapping_add(self.revision.load(SeqCst));
        (self.flush_seq.load(SeqCst) == seq).then_some(rev)
    }

    fn quiet_state(&self) -> Option<u64> {
        let mut state = self.state.0.load(SeqCst);
        if running(state) != 0 || state & UNTRUSTED != 0 {
            return None;
        }
        if self.synchronous {
            return Some(revision(state));
        }
        let tag = self.tag();
        if asymmetric::current_thread_has(tag) || asymmetric::any_active(tag) {
            return None;
        }
        if asymmetric::flush_writers_for(tag) {
            state = self.state.0.load(SeqCst);
            if running(state) != 0 || state & UNTRUSTED != 0 || asymmetric::any_active(tag) {
                return None;
            }
        }
        if let Some(rev) = self.clean_quiet_revision() {
            return Some(rev);
        }
        let locked = self.lock_flush();
        let result = (|| {
            if self.dirty.0.swap(false, SeqCst) {
                self.revision.fetch_add(1, SeqCst);
                asymmetric::flush_writers_for(tag);
            }
            let state = self.state.0.load(SeqCst);
            if running(state) != 0 || state & UNTRUSTED != 0 || asymmetric::any_active(tag) {
                self.dirty.0.store(true, SeqCst);
                return None;
            }
            Some(revision(state).wrapping_add(self.revision.load(SeqCst)))
        })();
        self.unlock_flush(locked);
        result
    }

    #[inline(always)]
    fn observing(&self) -> bool {
        self.enabled.load(SeqCst) && !self.poisoned.load(SeqCst)
    }

    #[inline(always)]
    fn bump_revision(&self) {
        if !self.synchronous
            && self.state.0.load(Relaxed) == 0
            && let Some((slot_idx, entry_idx)) = asymmetric::enter_slot(self.tag())
        {
            if !self.dirty.0.load(Relaxed) {
                self.dirty.0.store(true, Relaxed);
            }
            asymmetric::leave_slot(slot_idx, entry_idx);
            return;
        }
        self.bump_revision_slow();
    }

    #[cold]
    #[inline(never)]
    fn bump_revision_slow(&self) {
        let current = self.state.0.load(Relaxed);
        if current & UNTRUSTED == 0 && revision(current) < LAST_REVISION - (RUNNING_LIMIT / 2) {
            let before = self.state.0.fetch_add(REVISION, SeqCst);
            if before & UNTRUSTED == 0 && revision(before) < LAST_REVISION {
                return;
            }
            self.admit_overflow(REVISION);
            return;
        }
        let admit = self.enter();
        self.leave(admit);
    }

    #[inline]
    pub fn touch(&self, receiver: usize) {
        let admit = self.enter();
        if receiver != 0
            && let Some(table) = self.table()
            && let Lookup::Watched(index, sequence) = table.find_read(receiver)
        {
            if self.sequences {
                self.bump_sequence(sequence);
            }
            if let Some((word, bit)) = table.mark_of(index) {
                mark_slot(word, bit);
            }
        }
        self.leave(admit);
    }

    #[inline]
    pub fn touch_if(&self, receiver: usize, should_mark: impl FnOnce() -> bool) -> bool {
        if receiver == 0 {
            return false;
        }
        let admit = self.admit(false);
        let mut marked = false;
        if let Some(table) = self.table()
            && let Lookup::Watched(index, sequence) = table.find_read(receiver)
        {
            let mark = table.mark_of(index);
            let already_marked = !self.sequences
                && mark.is_some_and(|(word, bit)| (word.load(Relaxed) & bit) != 0);
            if !already_marked && should_mark() {
                if !self.synchronous && matches!(admit, Admission::Slot(..)) {
                    if !self.dirty.0.load(Relaxed) {
                        self.dirty.0.store(true, Relaxed);
                    }
                } else {
                    self.bump_revision_slow();
                }
                if self.sequences {
                    self.bump_sequence(sequence);
                }
                if let Some((word, bit)) = mark {
                    mark_slot(word, bit);
                }
                marked = true;
            }
        }
        self.leave(admit);
        marked
    }

    #[inline]
    pub fn touch_every(&self) {
        self.bump_revision();
        self.new_epoch();
    }

    #[inline]
    pub fn notify(&self, receiver: usize) -> Notification<'_> {
        let admit = self.enter();
        let (sequence, mark) = match (receiver != 0).then(|| self.table()).flatten() {
            Some(table) => match table.find_read(receiver) {
                Lookup::Watched(index, sequence) => (Some(sequence), table.mark_of(index)),
                _ => (None, None),
            },
            None => (None, None),
        };
        if self.sequences
            && let Some(sequence) = sequence
        {
            self.bump_sequence(sequence);
        }
        if let Some((word, bit)) = mark {
            mark_slot(word, bit);
        }
        Notification {
            registry: self,
            mark,
            every: false,
            admit,
        }
    }

    #[inline]
    pub fn try_notify_watched(&self, receiver: usize) -> Option<Notification<'_>> {
        if receiver == 0 {
            return None;
        }
        let admit = self.admit(false);
        let (sequence, mark) = match self.table() {
            Some(table) => match table.find_read(receiver) {
                Lookup::Watched(index, sequence) => (Some(sequence), table.mark_of(index)),
                _ => (None, None),
            },
            None => (None, None),
        };
        if sequence.is_none() && mark.is_none() {
            self.leave(admit);
            return None;
        }
        if !self.synchronous && matches!(admit, Admission::Slot(..)) {
            if !self.dirty.0.load(Relaxed) {
                self.dirty.0.store(true, Relaxed);
            }
        } else {
            self.bump_revision_slow();
        }
        if self.sequences
            && let Some(sequence) = sequence
        {
            self.bump_sequence(sequence);
        }
        if let Some((word, bit)) = mark {
            mark_slot(word, bit);
        }
        Some(Notification {
            registry: self,
            mark,
            every: false,
            admit,
        })
    }

    #[inline]
    pub fn notify_watched(&self, receiver: usize) -> Notification<'_> {
        if let Some(notification) = self.try_notify_watched(receiver) {
            return notification;
        }
        Notification {
            registry: self,
            mark: None,
            every: false,
            admit: Admission::None,
        }
    }

    #[inline]
    pub fn notify_pair_watched(&self, first: usize, second: usize) -> NotificationPair<'_> {
        let admit = self.admit(false);
        let mut marks = [None, None];
        let mut hit = false;
        if let Some(table) = self.table() {
            for (slot, receiver) in [first, second].into_iter().enumerate() {
                if receiver == 0 || (slot == 1 && receiver == first) {
                    continue;
                }
                if let Lookup::Watched(index, sequence) = table.find_read(receiver) {
                    hit = true;
                    if self.sequences {
                        self.bump_sequence(sequence);
                    }
                    let mark = table.mark_of(index);
                    if let Some((word, bit)) = mark {
                        mark_slot(word, bit);
                    }
                    marks[slot] = mark;
                }
            }
        }
        if hit {
            if !self.synchronous && matches!(admit, Admission::Slot(..)) {
                if !self.dirty.0.load(Relaxed) {
                    self.dirty.0.store(true, Relaxed);
                }
            } else {
                self.bump_revision_slow();
            }
        }
        NotificationPair {
            registry: self,
            marks,
            admit,
        }
    }

    #[inline]
    pub fn touch_batch(&self, receivers: &[usize]) {
        if receivers.is_empty() {
            return;
        }
        let admit = self.admit(false);
        let mut hit = false;
        if let Some(table) = self.table() {
            for &receiver in receivers {
                if receiver == 0 {
                    continue;
                }
                if let Lookup::Watched(index, sequence) = table.find_read(receiver) {
                    hit = true;
                    if self.sequences {
                        self.bump_sequence(sequence);
                    }
                    if let Some((word, bit)) = table.mark_of(index) {
                        mark_slot(word, bit);
                    }
                }
            }
        }
        if hit {
            if !self.synchronous && matches!(admit, Admission::Slot(..)) {
                if !self.dirty.0.load(Relaxed) {
                    self.dirty.0.store(true, Relaxed);
                }
            } else {
                self.bump_revision_slow();
            }
        }
        self.leave(admit);
    }

    #[inline]
    pub fn notify_if(
        &self,
        receiver: usize,
        may_watch: impl FnOnce() -> bool,
    ) -> Notification<'_> {
        let admit = self.admit(false);
        let (sequence, mark) = match (receiver != 0 && may_watch())
            .then(|| self.table())
            .flatten()
        {
            Some(table) => match table.find_read(receiver) {
                Lookup::Watched(index, sequence) => (Some(sequence), table.mark_of(index)),
                _ => (None, None),
            },
            None => (None, None),
        };
        if sequence.is_some() || mark.is_some() {
            if !self.synchronous && matches!(admit, Admission::Slot(..)) {
                if !self.dirty.0.load(Relaxed) {
                    self.dirty.0.store(true, Relaxed);
                }
            } else {
                self.bump_revision_slow();
            }
            if self.sequences
                && let Some(sequence) = sequence
            {
                self.bump_sequence(sequence);
            }
            if let Some((word, bit)) = mark {
                mark_slot(word, bit);
            }
        }
        Notification {
            registry: self,
            mark,
            every: false,
            admit,
        }
    }

    #[inline]
    pub fn notify_pair(&self, first: usize, second: usize) -> NotificationPair<'_> {
        let admit = self.enter();
        let mut marks = [None, None];
        if let Some(table) = self.table() {
            for (slot, receiver) in [first, second].into_iter().enumerate() {
                if receiver == 0 || (slot == 1 && receiver == first) {
                    continue;
                }
                if let Lookup::Watched(index, sequence) = table.find_read(receiver) {
                    if self.sequences {
                        self.bump_sequence(sequence);
                    }
                    let mark = table.mark_of(index);
                    if let Some((word, bit)) = mark {
                        mark_slot(word, bit);
                    }
                    marks[slot] = mark;
                }
            }
        }
        NotificationPair {
            registry: self,
            marks,
            admit,
        }
    }

    #[inline]
    pub fn notify_every(&self) -> Notification<'_> {
        let admit = self.enter();
        self.new_epoch();
        Notification {
            registry: self,
            mark: None,
            every: true,
            admit,
        }
    }

    pub fn running(&self) -> Running<'_> {
        Running {
            registry: self,
            admit: self.admit(false),
        }
    }

    pub fn take(&self, mut visit: impl FnMut(usize)) -> Option<u64> {
        if !self.marking || !self.observing() {
            return None;
        }
        if !self.quiet_now() {
            self.refused_takes.fetch_add(1, Relaxed);
            return None;
        }
        let epoch = self.epoch.load(SeqCst);
        let table = self.table()?;
        let mut taken = 0;
        for (index, word) in table.marks.iter().enumerate() {
            if word.load(Relaxed) == 0 {
                continue;
            }
            let mut value = word.swap(0, SeqCst);
            while value != 0 {
                let slot = index * MARK_BITS + value.trailing_zeros() as usize;
                value &= value - 1;
                let address = table.entries.address_at(slot).load(SeqCst);
                if address != 0 {
                    visit(address);
                    taken += 1;
                }
            }
        }
        self.taken.fetch_add(taken, Relaxed);
        if self.epoch.load(SeqCst) == epoch && self.quiet_now() {
            Some(epoch)
        } else {
            self.refused_takes.fetch_add(1, Relaxed);
            None
        }
    }

    #[inline]
    pub fn has_refused(&self) -> bool {
        self.refused.load(Relaxed) != 0
    }

    #[inline]
    pub fn has_pending_offer(&self) -> bool {
        !self.offered.load(SeqCst).is_null()
    }

    pub fn takes(&self) -> (u64, u64) {
        (self.taken.load(Relaxed), self.refused_takes.load(Relaxed))
    }

    #[inline]
    pub fn quiet(&self) -> Option<(u64, u64)> {
        if !self.observing() {
            return None;
        }
        let epoch = self.epoch.load(SeqCst);
        let rev = self.quiet_state()?;
        Some((epoch, rev))
    }

    #[inline]
    pub fn sequence(&self, receiver: usize) -> Option<(u64, u64)> {
        self.register(receiver).map(|(certificate, _)| certificate)
    }

    #[inline]
    pub fn observed_sequence(&self, receiver: usize) -> Option<(u64, u64)> {
        if !self.observing() {
            return None;
        }
        let epoch = self.epoch.load(SeqCst);
        let sequence = match self.table()?.find_read(receiver) {
            Lookup::Watched(_, sequence) => sequence.load(SeqCst),
            _ => return None,
        };
        (self.epoch.load(SeqCst) == epoch && self.quiet_now_fast()).then_some((epoch, sequence))
    }

    #[inline]
    pub fn range_sequence(&self, receiver: usize) -> Option<(u64, u64)> {
        if !self.observing() {
            return None;
        }
        let epoch = self.epoch.load(SeqCst);
        let (sequence, fresh) = match self.table()?.find_or_register(receiver) {
            Lookup::Watched(_, sequence) => (sequence, false),
            Lookup::Registered(_, sequence) => {
                self.registered.fetch_add(1, SeqCst);
                (sequence, true)
            }
            Lookup::Unwatched | Lookup::Full => return None,
        };
        let sequence = sequence.load(SeqCst);
        let quiet = if fresh {
            self.quiet_now()
        } else {
            self.quiet_now_fast()
        };
        (self.epoch.load(SeqCst) == epoch && quiet).then_some((epoch, sequence))
    }

    #[inline]
    pub fn observed_sequence_at(
        &self,
        receiver: usize,
        held_slot: usize,
    ) -> Option<((u64, u64), usize)> {
        if !self.observing() {
            return None;
        }
        let epoch = self.epoch.load(SeqCst);
        let table = self.table()?;
        let lookup = table
            .entries
            .get_slot(held_slot)
            .filter(|(addr, _)| receiver != 0 && addr.load(Relaxed) == receiver)
            .map(|(_, seq)| Lookup::Watched(held_slot, seq))
            .unwrap_or_else(|| table.find_read(receiver));
        let Lookup::Watched(index, sequence) = lookup else {
            return None;
        };
        let sequence = sequence.load(SeqCst);
        (self.epoch.load(SeqCst) == epoch && self.quiet_now_fast())
            .then_some(((epoch, sequence), index))
    }

    #[inline]
    pub fn sequence_at(&self, receiver: usize, held_slot: usize) -> Option<((u64, u64), usize)> {
        if !self.observing() {
            return None;
        }
        let epoch = self.epoch.load(SeqCst);
        let table = self.table()?;
        let lookup = table
            .entries
            .get_slot(held_slot)
            .filter(|(addr, _)| receiver != 0 && addr.load(Relaxed) == receiver)
            .map(|(_, seq)| Lookup::Watched(held_slot, seq))
            .unwrap_or_else(|| table.find_or_register(receiver));
        let (index, sequence, fresh) = match lookup {
            Lookup::Watched(index, sequence) => (index, sequence, false),
            Lookup::Registered(index, sequence) => {
                self.registered.fetch_add(1, SeqCst);
                (index, sequence, true)
            }
            Lookup::Unwatched => return None,
            Lookup::Full => {
                self.refuse();
                return None;
            }
        };
        let sequence = sequence.load(SeqCst);
        let quiet = if fresh {
            self.quiet_now()
        } else {
            self.quiet_now_fast()
        };
        (self.epoch.load(SeqCst) == epoch && quiet).then_some(((epoch, sequence), index))
    }

    #[inline]
    pub fn register(&self, receiver: usize) -> Option<((u64, u64), bool)> {
        if !self.observing() {
            return None;
        }
        let epoch = self.epoch.load(SeqCst);
        let (sequence, fresh) = match self.table()?.find_or_register(receiver) {
            Lookup::Watched(_, sequence) => (sequence, false),
            Lookup::Registered(_, sequence) => {
                self.registered.fetch_add(1, SeqCst);
                (sequence, true)
            }
            Lookup::Unwatched => return None,
            Lookup::Full => {
                self.refuse();
                return None;
            }
        };
        let sequence = sequence.load(SeqCst);
        let quiet = if fresh {
            self.quiet_now()
        } else {
            self.quiet_now_fast()
        };
        (self.epoch.load(SeqCst) == epoch && quiet).then_some(((epoch, sequence), fresh))
    }

    pub fn boundary(&self, invalidate: bool) -> Boundary {
        if invalidate {
            self.new_epoch();
        }
        let full = self.purge && self.registered.load(Relaxed) * 2 > self.capacity.load(Relaxed);
        let refused = self.refused.load(Relaxed);
        let refused_since_clear = self.purge && refused > self.refused_at_clear.load(Relaxed);
        let first = self.table.load(SeqCst).is_null();
        let restart = invalidate || first;
        if !restart {
            if self.quiet_now() {
                self.retire_drained();
            }
            if QUIESCENT_GROWTH.get()
                && !self.offered.load(SeqCst).is_null()
                // SAFETY: `with_quiescent_growth` guarantees exclusive capture/registration ownership.
                && unsafe { self.install_growth_quiescent_preserving() }
            {
                return Boundary::Installed;
            }
            if QUIESCENT_GROWTH.get() && refused_since_clear && self.offered.load(SeqCst).is_null()
            {
                if !self.quiet_now() {
                    self.deferred.fetch_add(1, Relaxed);
                    return Boundary::Deferred;
                }
                if let Some(table) = self.table() {
                    self.new_epoch();
                    table.clear();
                    self.new_epoch();
                    self.registered.store(0, SeqCst);
                    self.clears.fetch_add(1, Relaxed);
                    self.refused_at_clear.store(refused, Relaxed);
                    self.refused_at_offer.fetch_max(refused, Relaxed);
                    self.purged_for_refusal.store(true, Relaxed);
                    return Boundary::Cleared;
                }
            }
            if self.purge && !refused_since_clear {
                self.purged_for_refusal.store(false, Relaxed);
            }
            if full || !self.offered.load(SeqCst).is_null() {
                self.held.fetch_add(1, Relaxed);
            }
            return Boundary::Unchanged;
        }
        if !self.quiet_now() {
            if full
                || invalidate
                || !self.offered.load(SeqCst).is_null()
                || !self.draining.load(SeqCst).is_null()
            {
                self.deferred.fetch_add(1, Relaxed);
            }
            return Boundary::Deferred;
        }
        self.retire_drained();
        if self.draining.load(SeqCst).is_null() && self.retired.load(SeqCst).is_null() {
            let next = self.offered.swap(ptr::null_mut(), SeqCst);
            // SAFETY: an offered table is owned here once swapped out.
            if let Some(len) = unsafe { next.as_ref() }.map(Table::len) {
                self.new_epoch();
                let previous = self.table.swap(next, SeqCst);
                self.new_epoch();
                self.capacity.store(len, Relaxed);
                self.registered.store(0, SeqCst);
                self.installs.fetch_add(1, Relaxed);
                self.refused_at_clear.store(refused, Relaxed);
                self.purged_for_refusal.store(false, Relaxed);
                self.draining.store(previous, SeqCst);
                if self.quiet_now() {
                    self.retire_drained();
                }
                return Boundary::Installed;
            }
        }
        if full || invalidate {
            if let Some(table) = self.table() {
                self.new_epoch();
                table.clear();
                self.new_epoch();
                self.registered.store(0, SeqCst);
                self.clears.fetch_add(1, Relaxed);
                self.refused_at_clear.store(refused, Relaxed);
                self.purged_for_refusal.store(false, Relaxed);
                return Boundary::Cleared;
            }
        }
        Boundary::Unchanged
    }

    /// Install prepared growth on a worker while preserving every registered
    /// receiver's sequence and the quiet token. Retire the old allocation for
    /// off-lease collection. This performs no allocation and touches no native
    /// object. Marking registries keep their existing boundary protocol.
    ///
    /// # Safety
    /// The caller holds the native world's quiescent acquisition lease and
    /// exclusively owns this registry's capture/registration side. No notifier,
    /// certificate query, boundary or release may run during the call. Status
    /// readers, offers and collection of an earlier retired table may run.
    pub unsafe fn install_growth_quiescent(&self) -> bool {
        if self.marking {
            return false;
        }
        // SAFETY: caller upholds the quiescent acquisition lease and exclusive capture/registration ownership.
        unsafe { self.install_growth_quiescent_preserving() }
    }

    /// # Safety
    /// The caller holds the native world's quiescent acquisition lease and
    /// exclusively owns this registry's capture/registration side. No
    /// certificate query, boundary or release may run during the call.
    unsafe fn install_growth_quiescent_preserving(&self) -> bool {
        if !self.observing()
            || !self.draining.load(SeqCst).is_null()
            || !self.retired.load(SeqCst).is_null()
        {
            return false;
        }
        let Some(state) = self.quiet_state() else {
            return false;
        };
        let epoch = self.epoch.load(SeqCst);
        let previous = self.table.load(SeqCst);
        let Some(old) = (unsafe { previous.as_ref() }) else {
            return false;
        };
        let offered = self.offered.swap(ptr::null_mut(), SeqCst);
        let Some(next) = (unsafe { offered.as_ref() }) else {
            return false;
        };
        let mut copied_count = 0usize;
        let copied = next.len() > old.len()
            && (0..old.len()).all(|old_index| {
                let receiver = old.entries.address_at(old_index).load(SeqCst);
                if receiver == 0 {
                    return true;
                }
                match next.find_or_register(receiver) {
                    Lookup::Watched(new_index, sequence)
                    | Lookup::Registered(new_index, sequence) => {
                        if self.sequences {
                            sequence.store(old.sequence_at(old_index).load(SeqCst), SeqCst);
                        }
                        if self.marking
                            && let Some((old_word, old_bit)) = old.mark_of(old_index)
                            && old_word.load(SeqCst) & old_bit != 0
                            && let Some((new_word, new_bit)) = next.mark_of(new_index)
                        {
                            mark_slot(new_word, new_bit);
                        }
                        copied_count += 1;
                        true
                    }
                    _ => false,
                }
            });
        if !copied
            || self.quiet_state() != Some(state)
            || self.epoch.load(SeqCst) != epoch
            || self.table.load(SeqCst) != previous
        {
            self.requested
                .compare_exchange(next.len(), old.len(), SeqCst, SeqCst)
                .ok();
            self.failed_offers.fetch_add(1, Relaxed);
            self.retired.store(offered, SeqCst);
            return false;
        }
        self.table.store(offered, SeqCst);
        self.capacity.store(next.len(), Relaxed);
        self.registered.store(copied_count, SeqCst);
        self.installs.fetch_add(1, Relaxed);
        self.refused_at_clear
            .store(self.refused.load(Relaxed), Relaxed);
        self.purged_for_refusal.store(false, Relaxed);
        if self.quiet_state() == Some(state) {
            self.retired.store(previous, SeqCst);
        } else {
            self.new_epoch();
            self.draining.store(previous, SeqCst);
            if self.quiet_now() {
                self.retire_drained();
            }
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

    pub fn offer(&self, watches: usize) {
        let Some(mut len) = watches
            .checked_mul(SLOTS_PER_WATCH)
            .and_then(|slots| slots.max(MIN_SLOTS).checked_next_power_of_two())
        else {
            let _ = engine_allocation::oom();
            self.failed_offers.fetch_add(1, Relaxed);
            return;
        };
        let refused = self.refused.load(Relaxed);
        let cap = self.capacity.load(Relaxed);
        let grow_on_refusal = !self.purge || self.purged_for_refusal.load(Relaxed);
        let floor = self
            .refused_at_offer
            .load(Relaxed)
            .max(self.refused_at_clear.load(Relaxed));
        if grow_on_refusal
            && refused > floor
            && cap != 0
            && let Some(grown) = cap.checked_mul(2)
        {
            len = len.max(grown);
        }
        if self.offer_slots(len) {
            self.refused_at_offer.fetch_max(refused, Relaxed);
        }
    }

    pub fn growth_pending(&self) -> bool {
        self.requested.load(SeqCst) > self.capacity.load(Relaxed)
    }

    pub fn capacity(&self) -> usize {
        self.capacity.load(Relaxed)
    }

    pub fn refused(&self) -> u64 {
        self.refused.load(Relaxed)
    }

    fn refuse(&self) {
        self.refused.fetch_add(1, Relaxed);
        REFUSED_TOTAL.fetch_add(1, Relaxed);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn defer_retirement(&self) {
        assert!(self.draining.load(SeqCst).is_null());
        let previous = self.retired.swap(ptr::null_mut(), SeqCst);
        assert!(!previous.is_null());
        self.draining.store(previous, SeqCst);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn enabled(len: usize) -> Self {
        let registry = Self::new();
        registry.offer_slots(len);
        registry.boundary(false);
        registry.set_enabled(true);
        registry
    }

    fn offer_slots(&self, len: usize) -> bool {
        self.offer_slots_with(len, || {})
    }

    fn offer_slots_with(&self, len: usize, before_publish: impl FnOnce()) -> bool {
        if len <= self.requested.load(SeqCst) {
            return false;
        }
        let Some(table) = Table::new_with(len, self.marking, self.sequences) else {
            self.failed_offers.fetch_add(1, Relaxed);
            return false;
        };
        before_publish();
        let previous = {
            let _guard = self
                .offer_lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if len <= self.requested.load(SeqCst) {
                return false;
            }
            self.requested.store(len, SeqCst);
            self.offered.swap(Box::into_raw(table), SeqCst)
        };
        // SAFETY: an offered table was never installed; the swap owns it.
        unsafe { free(previous) };
        true
    }

    pub fn collect(&self) {
        let retired = self.retired.swap(ptr::null_mut(), SeqCst);
        // SAFETY: only a drained table is retired, and the swap owns it.
        unsafe { free(retired) };
    }

    /// Free every table.
    ///
    /// # Safety
    /// No notification or capture may run: the hooks are removed and
    /// drained, and the acquisition pool has stopped.
    pub unsafe fn release(&self) {
        for table in [&self.table, &self.offered, &self.draining, &self.retired] {
            unsafe { free(table.swap(ptr::null_mut(), SeqCst)) };
        }
        self.capacity.store(0, Relaxed);
        self.requested.store(0, SeqCst);
        self.registered.store(0, Relaxed);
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

    pub fn registered(&self) -> usize {
        self.registered.load(SeqCst)
    }

    pub fn active(&self) -> usize {
        if self.synchronous {
            let state = self.state.0.load(SeqCst);
            return if state & UNTRUSTED != 0 {
                UNTRUSTED_ACTIVE
            } else {
                running(state) as usize
            };
        }
        asymmetric::flush_writers_for(self.tag());
        let state = self.state.0.load(SeqCst);
        if state & UNTRUSTED != 0 {
            UNTRUSTED_ACTIVE
        } else {
            (running(state) as usize).saturating_add(asymmetric::count_active(self.tag()))
        }
    }

    fn sole_runner_revision(&self) -> Option<u64> {
        if self.synchronous {
            let state = self.state.0.load(SeqCst);
            return (state & UNTRUSTED == 0 && running(state) == 1).then_some(revision(state));
        }
        let state = self.state.0.load(SeqCst);
        if state & UNTRUSTED != 0 {
            return None;
        }
        let tag = self.tag();
        if (running(state) as usize).saturating_add(asymmetric::count_active(tag)) > 1 {
            return None;
        }
        asymmetric::flush_writers_for(tag);
        let state = self.state.0.load(SeqCst);
        if state & UNTRUSTED != 0 {
            return None;
        }
        let total = (running(state) as usize).saturating_add(asymmetric::count_active(tag));
        if total != 1 {
            return None;
        }
        if let Some(rev) = self.clean_sole_runner_revision() {
            return Some(rev);
        }
        let locked = self.lock_flush();
        let result = (|| {
            if self.dirty.0.swap(false, SeqCst) {
                self.revision.fetch_add(1, SeqCst);
                asymmetric::flush_writers_for(tag);
            }
            let state = self.state.0.load(SeqCst);
            let total = (running(state) as usize).saturating_add(asymmetric::count_active(tag));
            if state & UNTRUSTED != 0 || total != 1 {
                self.dirty.0.store(true, SeqCst);
                return None;
            }
            Some(revision(state).wrapping_add(self.revision.load(SeqCst)))
        })();
        self.unlock_flush(locked);
        result
    }

}

impl Drop for WatchRegistry {
    fn drop(&mut self) {
        // SAFETY: exclusive access; nothing else can reach the tables.
        unsafe { self.release() };
    }
}

pub struct Notification<'a> {
    registry: &'a WatchRegistry,
    mark: Option<(&'a AtomicU64, u64)>,
    every: bool,
    admit: Admission,
}

impl Notification<'_> {
    pub fn has_mark(&self) -> bool {
        self.mark.is_some()
    }
}

pub struct NotificationPair<'a> {
    registry: &'a WatchRegistry,
    marks: [Option<(&'a AtomicU64, u64)>; 2],
    admit: Admission,
}

impl Drop for NotificationPair<'_> {
    #[inline]
    fn drop(&mut self) {
        for mark in self.marks.into_iter().flatten() {
            mark_slot(mark.0, mark.1);
        }
        self.registry.leave(self.admit);
    }
}

pub struct Running<'a> {
    registry: &'a WatchRegistry,
    admit: Admission,
}

impl Running<'_> {
    pub fn dependency_stamp(&self, receiver: usize) -> Option<(u64, u64)> {
        if !self.admit.active() || !self.registry.observing() {
            return None;
        }
        let epoch = self.registry.epoch.load(SeqCst);
        let before = self.registry.sole_runner_revision()?;
        let sequence = match self.registry.table()?.find_read(receiver) {
            Lookup::Watched(_, sequence) => sequence.load(SeqCst),
            _ => return None,
        };
        (self.registry.sole_runner_revision() == Some(before)
            && self.registry.epoch.load(SeqCst) == epoch
            && self.registry.observing())
        .then_some((epoch, sequence))
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.registry.leave(self.admit);
    }
}

impl Drop for Notification<'_> {
    #[inline]
    fn drop(&mut self) {
        if let Some((word, bit)) = self.mark {
            mark_slot(word, bit);
        }
        if self.every {
            self.registry.new_epoch();
        }
        self.registry.leave(self.admit);
    }
}

pub fn refused_total() -> u64 {
    REFUSED_TOTAL.load(Relaxed)
}

pub fn status<const N: usize>(named: [(&'static str, &WatchRegistry); N]) -> impl serde::Serialize {
    use collector_status::status::{map, status};
    let registries = named.map(|(name, registry)| {
        let (registered, capacity) = (registry.registered(), registry.capacity());
        if capacity != 0 {
            PEAK_LOAD.fetch_max((registered as f64 / capacity as f64).to_bits() + 1, Relaxed);
        }
        let counts = status!({
            "registered": registered,
            "capacity": capacity,
            "refused": registry.refused(),
        });
        (name, counts)
    });
    status!({
        "refused_total": refused_total(),
        "peak_load": PEAK_LOAD.load(Relaxed).checked_sub(1).map(f64::from_bits),
        "longest_probe": None::<u64>,
        "note": "refusals since the collector loaded; peak_load is the highest registered/capacity of these registries at any status read; the longest probe is not tracked, as that would add work to registration",
        "registries": map(registries.into_iter()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hook_dependency_stamp_excludes_other_writers_and_is_not_an_acquisition_certificate() {
        let watches = registry(64);
        let before = watches.sequence(0x1000).unwrap();
        let running = watches.running();
        assert!(watches.sequence(0x1000).is_none());
        assert_eq!(running.dependency_stamp(0x1000), Some(before));
        let writer = watches.notify(0x1000);
        assert!(running.dependency_stamp(0x1000).is_none());
        drop(writer);
        assert_ne!(running.dependency_stamp(0x1000), Some(before));
        let other = watches.running();
        assert!(running.dependency_stamp(0x1000).is_none());
        drop(other);
        assert!(running.dependency_stamp(0x1000).is_some());
        drop(running);
        assert!(watches.sequence(0x1000).is_some());
    }

    fn registry(len: usize) -> WatchRegistry {
        let registry = WatchRegistry::enabled(len);
        assert_eq!(registry.capacity.load(Relaxed), len);
        registry
    }

    #[test]
    fn a_running_writer_blocks_certificates_without_revoking_them() {
        let registry = registry(64);
        let certificate = registry.sequence(0x1000).unwrap();
        let quiet = registry.quiet().unwrap();
        let running = registry.running();
        assert!(registry.sequence(0x1000).is_none() && registry.quiet().is_none());
        drop(running);
        assert_eq!(registry.sequence(0x1000), Some(certificate));
        assert_eq!(registry.quiet(), Some(quiet));
        let running = registry.running();
        drop(registry.notify(0x1000));
        drop(running);
        assert_ne!(registry.sequence(0x1000), Some(certificate));
    }

    #[test]
    fn held_slot_certificates_keep_writer_and_running_semantics() {
        let registry = registry(64);
        let (held, slot) = registry.sequence_at(8, usize::MAX).unwrap();
        let other = registry.sequence_at(16, usize::MAX).unwrap();
        assert_eq!(
            registry.table().unwrap().entries.address_at(slot).load(SeqCst),
            8
        );
        assert_eq!(registry.sequence(8), Some(held));
        for _ in 0..3 {
            assert_eq!(registry.sequence_at(8, slot), Some((held, slot)));
        }
        assert_eq!(registry.registered(), 2);
        let quiet = registry.quiet();
        let running = registry.running();
        assert!(registry.sequence_at(8, slot).is_none());
        assert!(registry.quiet().is_none());
        drop(running);
        assert_eq!(registry.sequence_at(8, slot), Some((held, slot)));
        assert_eq!(registry.quiet(), quiet);
        let writer = registry.notify(8);
        assert!(registry.sequence_at(8, slot).is_none());
        assert!(registry.sequence_at(16, other.1).is_none());
        drop(writer);
        assert_eq!(
            registry.sequence_at(8, slot),
            Some(((held.0, held.1 + 1), slot))
        );
        assert_eq!(registry.sequence_at(16, other.1), Some(other));
        assert_eq!(registry.registered(), 2);
    }

    #[test]
    fn held_slot_certificates_refuse_disabled_poisoned_or_untrusted_observation() {
        let empty = WatchRegistry::new();
        empty.set_enabled(true);
        assert!(empty.sequence_at(8, usize::MAX).is_none());
        let registry = registry(64);
        let held = registry.sequence_at(8, usize::MAX).unwrap();
        registry.set_enabled(false);
        assert!(registry.sequence_at(8, held.1).is_none());
        assert!(registry.quiet().is_none());
        registry.set_enabled(true);
        let enabled = registry.sequence_at(8, held.1).unwrap();
        assert_ne!(enabled.0.0, held.0.0);
        registry.state.0.store(UNTRUSTED, SeqCst);
        assert!(registry.sequence_at(8, held.1).is_none());
        registry.state.0.store(0, SeqCst);
        registry.poison();
        assert!(registry.sequence_at(8, held.1).is_none());
        assert!(registry.quiet().is_none());
        assert_eq!(registry.registered(), 1);
    }

    #[test]
    fn watches_are_exact_and_a_full_table_refuses_and_counts() {
        let registry = registry(4);
        assert!(registry.sequence(0).is_none());
        for address in [8, 16, 24, 32] {
            assert_eq!(registry.sequence(address).map(|(_, s)| s), Some(0));
        }
        assert!(registry.sequence(40).is_none());
        assert_eq!(registry.refused.load(Relaxed), 1);
        drop(registry.notify(8));
        assert_eq!(registry.sequence(8).map(|(_, s)| s), Some(1));
        assert_eq!(registry.sequence(16).map(|(_, s)| s), Some(0));
        let quiet = registry.quiet().unwrap();
        drop(registry.notify(40));
        assert_ne!(registry.quiet(), Some(quiet));
        assert_eq!(registry.sequence(24).map(|(_, s)| s), Some(0));
    }

    #[test]
    fn a_clear_starts_an_epoch_so_no_certificate_survives_it() {
        let registry = registry(64);
        let certified = registry.sequence(8).unwrap();
        assert_eq!(registry.boundary(true), Boundary::Cleared);
        assert_eq!(registry.clears.load(Relaxed), 1);
        assert_eq!(registry.registered.load(Relaxed), 0);
        drop(registry.notify(8));
        let fresh = registry.sequence(8).unwrap();
        assert_eq!(fresh.1, 0);
        assert_ne!(fresh, certified);
    }

    #[test]
    fn a_running_notification_defers_the_clear_but_not_the_epoch() {
        let registry = registry(64);
        let certified = registry.sequence(8).unwrap();
        let running = registry.notify(8);
        assert_eq!(registry.boundary(true), Boundary::Deferred);
        assert_eq!(registry.deferred.load(Relaxed), 1);
        assert_eq!(registry.clears.load(Relaxed), 0);
        assert!(registry.sequence(8).is_none());
        assert!(registry.quiet().is_none());
        drop(running);
        assert_ne!(registry.sequence(8), Some(certified));
        let fresh = registry.sequence(8).unwrap();
        registry.boundary(false);
        assert_eq!(registry.clears.load(Relaxed), 0);
        assert_eq!(registry.sequence(8), Some(fresh));
        registry.boundary(true);
        assert_eq!(registry.clears.load(Relaxed), 1);
        assert_eq!(registry.registered.load(Relaxed), 0);
    }

    #[test]
    fn a_notification_spanning_a_clear_never_advances_a_new_certificate() {
        for bumped_after_clear in [false, true] {
            let registry = registry(64);
            registry.sequence(8).unwrap();
            let table = registry.table().unwrap();
            let Lookup::Watched(_, slot) = table.find(8, false) else {
                unreachable!("registered above")
            };
            let running = (!bumped_after_clear).then(|| registry.notify(8));
            registry.new_epoch();
            table.clear();
            registry.new_epoch();
            let running = running.unwrap_or_else(|| {
                let admit = registry.enter();
                slot.fetch_add(1, SeqCst);
                Notification {
                    registry: &registry,
                    mark: None,
                    every: false,
                    admit,
                }
            });
            assert!(registry.sequence(8).is_none());
            drop(running);
            let (_, baseline) = registry.sequence(8).unwrap();
            assert_eq!(registry.sequence(8).map(|(_, s)| s), Some(baseline));
            drop(registry.notify(8));
            assert_eq!(registry.sequence(8).map(|(_, s)| s), Some(baseline + 1));
        }
    }

    #[test]
    fn an_unnamed_receiver_revokes_every_certificate() {
        let registry = registry(64);
        let certified = [8, 16].map(|address| registry.sequence(address).unwrap());
        let running = registry.notify_every();
        assert!(registry.sequence(8).is_none() && registry.quiet().is_none());
        drop(running);
        for (address, certificate) in [8, 16].into_iter().zip(certified) {
            assert_ne!(registry.sequence(address), Some(certificate));
        }
    }

    #[test]
    fn a_writer_bumps_once_at_entry_and_is_refused_until_it_returns() {
        let registry = registry(64);
        let (epoch, sequence) = registry.sequence(8).unwrap();
        let (_, initial_revision) = registry.quiet().unwrap();
        let writer = registry.notify(8);
        assert_eq!(registry.active(), 1);
        assert!(registry.sequence(8).is_none() && registry.quiet().is_none());
        let nested = registry.notify(16);
        assert_eq!(registry.active(), 2);
        drop(nested);
        drop(writer);
        assert_eq!(registry.active(), 0);
        assert_eq!(registry.sequence(8), Some((epoch, sequence + 1)));
        let (after_epoch, after_revision) = registry.quiet().unwrap();
        assert_eq!(after_epoch, epoch);
        assert!(after_revision > initial_revision);
        drop(registry.running());
        assert_eq!(registry.quiet(), Some((epoch, after_revision)));
        assert_eq!(std::mem::align_of::<Hot>(), 64);
        assert_eq!(std::mem::size_of::<Hot>(), 64);
        registry
            .state
            .0
            .store(LAST_REVISION << RUNNING_BITS, SeqCst);
        drop(registry.notify(8));
        assert!(registry.poisoned());
        assert_eq!(registry.state.0.load(SeqCst) & UNTRUSTED, UNTRUSTED);
        assert_eq!(revision(registry.state.0.load(SeqCst)), LAST_REVISION);
        assert!(registry.quiet().is_none());
    }

    fn marking(len: usize) -> WatchRegistry {
        let registry = WatchRegistry::marking();
        registry.offer_slots(len);
        registry.boundary(false);
        registry.set_enabled(true);
        registry
    }

    fn take(registry: &WatchRegistry) -> (Option<u64>, Vec<usize>) {
        let mut seen = Vec::new();
        let epoch = registry.take(|address| seen.push(address));
        seen.sort_unstable();
        (epoch, seen)
    }

    #[test]
    fn a_marking_registry_takes_each_touched_receiver_once_within_one_epoch() {
        let registry = marking(64);
        for address in [8, 16, 24] {
            registry.sequence(address).unwrap();
        }
        let (Some(epoch), seen) = take(&registry) else {
            unreachable!("observing")
        };
        assert!(seen.is_empty());
        assert_eq!(registry.register(48).map(|(_, fresh)| fresh), Some(true));
        assert_eq!(registry.register(48).map(|(_, fresh)| fresh), Some(false));
        drop(registry.notify(16));
        drop(registry.notify(16));
        drop(registry.notify(40));
        assert_eq!(take(&registry), (Some(epoch), vec![16]));
        assert_eq!(take(&registry), (Some(epoch), vec![]));
        assert_eq!(registry.takes(), (1, 0));
        let running = registry.notify(24);
        assert_eq!(take(&registry), (None, vec![]));
        drop(running);
        assert_eq!(take(&registry), (Some(epoch), vec![24]));
        drop(registry.notify(8));
        let mut running = None;
        let certified = registry.take(|address| {
            if address == 8 {
                running = Some(registry.notify(8));
            }
        });
        assert_eq!(certified, None);
        drop(running);
        assert_eq!(take(&registry), (Some(epoch), vec![8]));
        registry.boundary(true);
        assert_ne!(take(&registry).0, Some(epoch));
    }

    #[test]
    fn touch_updates_sequence_and_mark_and_never_leaves_active_admissions() {
        let registry = marking(64);
        let before = registry.sequence(0x2000).unwrap();
        registry.touch(0x2000);
        assert_eq!(registry.active(), 0);
        assert_eq!(registry.sequence(0x2000), Some((before.0, before.1 + 1)));
        assert_eq!(take(&registry), (Some(before.0), vec![0x2000]));
        unsafe { registry.release() };
    }

    #[test]
    fn quiet_state_waits_for_in_flight_flush_before_certifying_revision() {
        let registry = std::sync::Arc::new(WatchRegistry::enabled(64));
        let initial = registry.quiet().unwrap();
        drop(registry.notify(0x2000));
        let locked = registry.lock_flush();
        assert!(registry.dirty.0.swap(false, SeqCst));
        assert_eq!(registry.clean_quiet_revision(), None);
        {
            let _running = registry.running();
            assert_eq!(registry.clean_sole_runner_revision(), None);
        }
        let started = std::sync::Arc::new(std::sync::Barrier::new(2));
        let reader = {
            let (registry, started) = (
                std::sync::Arc::clone(&registry),
                std::sync::Arc::clone(&started),
            );
            std::thread::spawn(move || {
                started.wait();
                registry.quiet()
            })
        };
        started.wait();
        registry.revision.fetch_add(1, SeqCst);
        registry.unlock_flush(locked);
        let after = reader.join().unwrap().unwrap();
        assert_ne!(after, initial);
        assert_eq!(registry.clean_quiet_revision(), Some(after.1));
        {
            let _running = registry.running();
            assert_eq!(registry.clean_sole_runner_revision(), Some(after.1));
            assert_eq!(registry.sole_runner_revision(), Some(after.1));
        }
        unsafe { registry.release() };
    }
}
