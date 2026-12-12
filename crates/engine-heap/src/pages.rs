#[cfg(windows)]
#[path = "pages/windows.rs"]
mod os;
#[cfg(unix)]
#[path = "pages/unix.rs"]
mod os;

#[cfg(test)]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

pub(crate) const LARGE: usize = 8 << 10;
const PAGE: usize = 4 << 10;

static COMMITTED: AtomicUsize = AtomicUsize::new(0);
static KEPT_BYTES: AtomicUsize = AtomicUsize::new(0);

#[cfg(test)]
static REFUSED_TRIM: AtomicBool = AtomicBool::new(false);
#[cfg(test)]
static REFUSED_UNMAP: AtomicBool = AtomicBool::new(false);

/// # Safety
/// As [`os::trim`].
unsafe fn trimmed(base: *mut u8, held: usize, keep: usize) -> bool {
    #[cfg(test)]
    if REFUSED_TRIM.load(Relaxed) {
        return false;
    }
    // SAFETY: as this function's own contract.
    unsafe { os::trim(base, held, keep) }
}

/// # Safety
/// As [`os::unmap`].
unsafe fn unmapped(base: *mut u8, bytes: usize) -> bool {
    #[cfg(test)]
    if REFUSED_UNMAP.load(Relaxed) {
        return false;
    }
    // SAFETY: as this function's own contract.
    unsafe { os::unmap(base, bytes) }
}

static CALLS: AtomicU64 = AtomicU64::new(0);
static OVERLAPPED: AtomicU64 = AtomicU64::new(0);
static CONTENDED: AtomicU64 = AtomicU64::new(0);
static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

#[inline]
pub(crate) fn own(size: usize, align: usize) -> bool {
    size > LARGE && align <= os::ALIGNMENT
}

pub(crate) fn rounded(size: usize) -> usize {
    size.next_multiple_of(PAGE)
}

pub(crate) fn committed() -> usize {
    COMMITTED.load(Relaxed)
}

pub(crate) fn kept_bytes() -> usize {
    KEPT_BYTES.load(Relaxed)
}

pub(crate) fn contention() -> (u64, u64, u64) {
    (
        CALLS.load(Relaxed),
        OVERLAPPED.load(Relaxed),
        CONTENDED.load(Relaxed),
    )
}

struct InFlight;

impl InFlight {
    fn enter() -> Self {
        CALLS.fetch_add(1, Relaxed);
        if IN_FLIGHT.fetch_add(1, Relaxed) > 0 {
            OVERLAPPED.fetch_add(1, Relaxed);
        }
        Self
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        IN_FLIGHT.fetch_sub(1, Relaxed);
    }
}

const DELAY: Duration = Duration::from_millis(20);
const MAX_KEPT_BYTES: usize = 2 << 20;

#[repr(C)]
struct Node {
    next: usize,
    bytes: usize,
    freed: Instant,
}

struct Kept {
    head: usize,
    tail: usize,
}

const CLASSES: usize = 32;

static KEPT: [Mutex<Kept>; CLASSES] =
    [const { Mutex::new(Kept { head: 0, tail: 0 }) }; CLASSES];

static FILLED: AtomicU32 = AtomicU32::new(0);

static SWEEP: AtomicUsize = AtomicUsize::new(0);

fn class_of(bytes: usize) -> usize {
    (bytes.max(LARGE).ilog2() as usize - LARGE.ilog2() as usize).min(CLASSES - 1)
}

fn node(base: usize) -> *mut Node {
    base as *mut Node
}

impl Kept {
    fn try_push(&mut self, base: usize, bytes: usize, freed: Instant) -> bool {
        let reserved = KEPT_BYTES.try_update(Relaxed, Relaxed, |kept| {
            kept.checked_add(bytes).filter(|&total| total <= MAX_KEPT_BYTES)
        });
        if reserved.is_err() {
            return false;
        }
        // SAFETY: a freed block's committed pages, larger than a header and page aligned.
        unsafe {
            node(base).write(Node {
                next: 0,
                bytes,
                freed,
            })
        };
        match self.tail {
            0 => self.head = base,
            tail => unsafe { (*node(tail)).next = base },
        }
        self.tail = base;
        true
    }

    fn expire(&mut self, now: Instant) -> usize {
        let first = self.head;
        let mut last = 0;
        let mut at = self.head;
        // SAFETY: every linked base holds a header [`Self::try_push`] wrote.
        while at != 0 && now.duration_since(unsafe { (*node(at)).freed }) >= DELAY {
            last = at;
            at = unsafe { (*node(at)).next };
        }
        if last == 0 {
            return 0;
        }
        unsafe { (*node(last)).next = 0 };
        self.head = at;
        if at == 0 {
            self.tail = 0;
        }
        first
    }

    fn take(&mut self, bytes: usize) -> Option<(usize, usize)> {
        let (mut best, mut best_before, mut best_bytes) = (0, 0, usize::MAX);
        let (mut before, mut at) = (0, self.head);
        while at != 0 {
            let held = unsafe { (*node(at)).bytes };
            if held >= bytes && held < best_bytes {
                (best, best_before, best_bytes) = (at, before, held);
                if held == bytes {
                    break;
                }
            }
            before = at;
            at = unsafe { (*node(at)).next };
        }
        if best == 0 {
            return None;
        }
        let next = unsafe { (*node(best)).next };
        match best_before {
            0 => self.head = next,
            before => unsafe { (*node(before)).next = next },
        }
        if self.tail == best {
            self.tail = best_before;
        }
        KEPT_BYTES.fetch_sub(best_bytes, Relaxed);
        Some((best, best_bytes))
    }

    fn take_oldest(&mut self) -> Option<(usize, usize)> {
        let base = match self.head {
            0 => return None,
            base => base,
        };
        // SAFETY: a linked base holds a header [`Self::try_push`] wrote.
        let Node { next, bytes, .. } = unsafe { node(base).read() };
        self.head = next;
        if next == 0 {
            self.tail = 0;
        }
        KEPT_BYTES.fetch_sub(bytes, Relaxed);
        Some((base, bytes))
    }

    fn is_empty(&self) -> bool {
        self.head == 0
    }
}

fn release_chain(mut at: usize) {
    while at != 0 {
        // SAFETY: a header [`Kept::try_push`] wrote, read before its block goes.
        let Node { next, bytes, .. } = unsafe { node(at).read() };
        KEPT_BYTES.fetch_sub(bytes, Relaxed);
        release(at as *mut u8, bytes);
        at = next;
    }
}

fn kept(class: usize) -> Option<MutexGuard<'static, Kept>> {
    match KEPT[class].try_lock() {
        Ok(held) => Some(held),
        Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => {
            CONTENDED.fetch_add(1, Relaxed);
            None
        }
    }
}

fn filled(class: usize, kept: &Kept) {
    let bit = 1 << class;
    if kept.is_empty() {
        FILLED.fetch_and(!bit, Relaxed);
    } else {
        FILLED.fetch_or(bit, Relaxed);
    }
}

fn sweep(touched: usize, now: Instant) {
    let next = SWEEP.fetch_add(1, Relaxed) % CLASSES;
    if next == touched || FILLED.load(Relaxed) & (1 << next) == 0 {
        return;
    }
    let expired = match kept(next) {
        Some(mut kept) => {
            let expired = kept.expire(now);
            filled(next, &kept);
            expired
        }
        None => 0,
    };
    release_chain(expired);
}

fn reuse(bytes: usize, class: usize, now: Instant) -> Option<(usize, usize)> {
    let mut expired = 0;
    let mut reused = None;
    if let Some(mut kept) = kept(class) {
        reused = kept.take(bytes);
        expired = kept.expire(now);
        filled(class, &kept);
    }
    release_chain(expired);
    if reused.is_some() {
        return reused;
    }
    let mut above = FILLED.load(Relaxed) & u32::MAX.checked_shl(class as u32 + 1).unwrap_or(0);
    while above != 0 {
        let higher = above.trailing_zeros() as usize;
        above &= above - 1;
        if let Some(mut kept) = kept(higher) {
            reused = kept.take_oldest();
            filled(higher, &kept);
            if reused.is_some() {
                return reused;
            }
        }
    }
    None
}

fn release(base: *mut u8, bytes: usize) {
    // SAFETY: a block [`alloc`] made whose current size is `bytes`, which nobody uses again.
    if unsafe { unmapped(base, bytes) } {
        COMMITTED.fetch_sub(bytes, Relaxed);
    }
}

/// # Safety
/// [`own`] accepts the layout `size` comes from.
pub(crate) unsafe fn alloc(size: usize, zeroed: bool) -> *mut u8 {
    unsafe { alloc_at(size, zeroed, Instant::now()) }
}

/// # Safety
/// As [`alloc`].
unsafe fn alloc_at(size: usize, zeroed: bool, now: Instant) -> *mut u8 {
    let _call = InFlight::enter();
    let bytes = rounded(size);
    let class = class_of(bytes);
    let reused = reuse(bytes, class, now);
    sweep(class, now);
    if let Some((base, held)) = reused {
        let base = base as *mut u8;
        // SAFETY: a kept block of `held` bytes whose part past `bytes` nobody uses.
        if held == bytes || unsafe { trimmed(base, held, bytes) } {
            COMMITTED.fetch_sub(held - bytes, Relaxed);
            if zeroed {
                unsafe { base.write_bytes(0, size) };
            }
            return base;
        }
        release(base, held);
    }
    let base = os::map(bytes);
    if !base.is_null() {
        COMMITTED.fetch_add(bytes, Relaxed);
    }
    base
}

/// # Safety
/// `pointer` is a live block [`alloc`] returned, `size` its current size after any [`resize`],
/// and the block is never used again.
pub(crate) unsafe fn free(pointer: *mut u8, size: usize) {
    unsafe { free_at(pointer, size, Instant::now()) }
}

/// # Safety
/// As [`free`].
unsafe fn free_at(pointer: *mut u8, size: usize, now: Instant) {
    let _call = InFlight::enter();
    let bytes = rounded(size);
    if bytes > MAX_KEPT_BYTES {
        release(pointer, bytes);
        return;
    }
    let class = class_of(bytes);
    let expired = if let Some(mut kept) = kept(class)
        && kept.try_push(pointer as usize, bytes, now)
    {
        let expired = kept.expire(now);
        filled(class, &kept);
        expired
    } else {
        release(pointer, bytes);
        0
    };
    release_chain(expired);
    sweep(class, now);
}

/// # Safety
/// `pointer` is a live block [`alloc`] returned, `old` its current size, and nothing else uses
/// the block during the call. [`own`] accepts the layout `new` comes from. On `true` the block
/// holds `new` bytes and that is its current size; on `false` it is unchanged.
pub(crate) unsafe fn resize(pointer: *mut u8, old: usize, new: usize) -> bool {
    let (held, wanted) = (rounded(old), rounded(new));
    if wanted <= held {
        if wanted < held {
            // SAFETY: the live block of `held` bytes, whose part past `wanted` the caller gave up.
            if !unsafe { trimmed(pointer, held, wanted) } {
                return false;
            }
            COMMITTED.fetch_sub(held - wanted, Relaxed);
        }
        return true;
    }
    // SAFETY: the live block [`alloc`] returned, currently `held` bytes.
    if !unsafe { os::grow(pointer, held, wanted) } {
        return false;
    }
    COMMITTED.fetch_add(wanted - held, Relaxed);
    true
}

pub(crate) fn release_expired() {
    release_expired_at(Instant::now());
}

pub(crate) fn release_all() {
    for class in 0..CLASSES {
        if FILLED.load(Relaxed) & (1 << class) == 0 {
            continue;
        }
        let chain = match KEPT[class].lock() {
            Ok(mut kept) => {
                let head = kept.head;
                kept.head = 0;
                kept.tail = 0;
                filled(class, &kept);
                head
            }
            Err(poisoned) => {
                let mut kept = poisoned.into_inner();
                let head = kept.head;
                kept.head = 0;
                kept.tail = 0;
                filled(class, &kept);
                head
            }
        };
        release_chain(chain);
    }
}

fn release_expired_at(now: Instant) {
    for class in 0..CLASSES {
        if FILLED.load(Relaxed) & (1 << class) == 0 {
            continue;
        }
        let expired = match kept(class) {
            Some(mut kept) => {
                let expired = kept.expire(now);
                filled(class, &kept);
                expired
            }
            None => 0,
        };
        release_chain(expired);
    }
}

#[cfg(test)]
pub(crate) static EXCLUSIVE: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_class_holds_one_octave_and_every_higher_class_fits_a_lower_request() {
        let _alone = EXCLUSIVE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(class_of(rounded(LARGE + 1)), 0);
        assert_eq!(class_of(2 * LARGE), 1);
        assert_eq!(class_of(2 * LARGE - PAGE), 0);
        assert_eq!(class_of(usize::MAX / 2), CLASSES - 1);
        assert!(reuse(usize::MAX / 2, CLASSES - 1, Instant::now()).is_none());
        for class in 0..8 {
            let smallest = LARGE << class;
            let largest = (LARGE << (class + 1)) - PAGE;
            assert_eq!(class_of(smallest), class);
            assert_eq!(class_of(largest), class);
            assert!(LARGE << (class + 1) > largest);
        }
    }

    #[test]
    fn an_unrepresentable_reservation_is_a_refused_allocation() {
        assert!(os::map(usize::MAX / 2).is_null());
        assert!(os::map(usize::MAX - PAGE + 1).is_null());
    }

    #[test]
    fn large_blocks_are_their_own_pages_reused_by_size_and_given_back() {
        use std::collections::BTreeSet;
        let _alone = EXCLUSIVE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let started = Instant::now();
        release_expired_at(started + DELAY);
        let before = committed();
        let size = 200 * LARGE + PAGE;
        assert!(rounded(size) <= MAX_KEPT_BYTES, "the block is small enough to keep");
        unsafe {
            let first = alloc_at(size, false, started);
            let once = committed();
            assert_eq!(once, before + rounded(size));
            free_at(first, size, started);
            assert_eq!(committed(), once, "a kept block stays committed");
            assert_eq!(kept_bytes(), rounded(size));
            let again = alloc_at(size, false, started);
            assert_eq!(again, first, "the kept block's own pages were reused");
            assert_eq!(kept_bytes(), 0);
            assert_eq!(committed(), once);
            free_at(again, size, started);
            let smaller = size / 4;
            let shrunk = alloc_at(smaller, false, started);
            assert_eq!(shrunk, first, "a higher class serves a smaller request");
            assert_eq!(kept_bytes(), 0);
            assert_eq!(committed(), once - (rounded(size) - rounded(smaller)));
            free_at(shrunk, smaller, started);
        }
        release_expired_at(started + DELAY);
        assert_eq!(committed(), before, "the kept block went back past its delay");
        assert_eq!(kept_bytes(), 0);

        let sizes = [
            LARGE + 1,
            LARGE + PAGE,
            3 * LARGE,
            7 * LARGE + 13,
            64 * LARGE,
            300 * LARGE + 7,
        ];
        let live: Mutex<BTreeSet<usize>> = Mutex::new(BTreeSet::new());
        std::thread::scope(|scope| {
            for thread in 1..=8u8 {
                let live = &live;
                scope.spawn(move || {
                    for round in 0..64usize {
                        let mut held = Vec::new();
                        for (at, size) in sizes.iter().enumerate() {
                            let size = size + round * PAGE;
                            let base = unsafe { alloc(size, at % 2 == 0) };
                            assert!(!base.is_null(), "a large block was refused");
                            assert_eq!(base as usize % PAGE, 0, "a block starts on a page");
                            if at % 2 == 0 {
                                let zeroed = unsafe { std::slice::from_raw_parts(base, size) };
                                assert!(zeroed.iter().all(|byte| *byte == 0), "zeroed as asked");
                            }
                            unsafe { base.write_bytes(thread, size) };
                            assert!(
                                live.lock().unwrap().insert(base as usize),
                                "no live block is handed out twice"
                            );
                            held.push((base, size));
                        }
                        for (base, size) in held {
                            let mine = unsafe { std::slice::from_raw_parts(base, size) };
                            assert!(
                                mine.iter().all(|byte| *byte == thread),
                                "a live block is nobody else's"
                            );
                            live.lock().unwrap().remove(&(base as usize));
                            unsafe { free(base, size) };
                            assert!(kept_bytes() <= MAX_KEPT_BYTES);
                        }
                    }
                });
            }
        });
        assert!(live.into_inner().unwrap().is_empty());
        release_expired_at(Instant::now() + DELAY);
        assert_eq!(committed(), before, "every block's pages came back");
        let (calls, _, _) = contention();
        assert!(calls >= 2 * 8 * 64 * sizes.len() as u64);

        let started = started + DELAY + DELAY;
        let before = committed();
        let size = 8 * LARGE;
        unsafe {
            let block = alloc_at(size, false, started);
            REFUSED_TRIM.store(true, Relaxed);
            assert!(!resize(block, size, LARGE + PAGE), "a shrink whose trim failed is refused");
            assert_eq!(committed(), before + size);
            free_at(block, size, started);
            let smaller = alloc_at(2 * LARGE, true, started);
            REFUSED_TRIM.store(false, Relaxed);
            assert!(!smaller.is_null());
            assert_eq!(committed(), before + 2 * LARGE, "the kept block went back whole and the request got its own");
            smaller.write_bytes(7, 2 * LARGE);
            free_at(smaller, 2 * LARGE, started);
        }
        REFUSED_UNMAP.store(true, Relaxed);
        release_expired_at(started + DELAY);
        REFUSED_UNMAP.store(false, Relaxed);
        assert_eq!(committed(), before + 2 * LARGE, "pages the system kept are still counted");
        assert_eq!(kept_bytes(), 0, "the refused pages cannot be reused");

        let before = committed();
        let block_size = 1 << 20;
        let count = (MAX_KEPT_BYTES / block_size) + 3;
        let mut blocks = Vec::with_capacity(count);
        for _ in 0..count {
            let ptr = unsafe { alloc_at(block_size, false, started) };
            assert!(!ptr.is_null());
            blocks.push(ptr);
        }
        for ptr in blocks {
            unsafe { free_at(ptr, block_size, started) };
        }
        assert_eq!(kept_bytes(), MAX_KEPT_BYTES);
        assert_eq!(committed(), before + MAX_KEPT_BYTES);
        release_all();
        assert_eq!(kept_bytes(), 0);
        assert_eq!(committed(), before);
    }
}
