use std::{
    cell::Cell,
    sync::{
        OnceLock,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
};
use windows_sys::Win32::System::Threading::{WaitOnAddress, WakeByAddressAll};

const IDLE: u32 = 0;
const RUNNING: u32 = 1;
pub const SLOTS: usize = 128;

#[repr(align(64))]
struct AlignedU32(AtomicU32);

static STATE: AlignedU32 = AlignedU32(AtomicU32::new(IDLE));
static WAITING: AlignedU32 = AlignedU32(AtomicU32::new(0));
static WAITS: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];
static EXEMPT: [AtomicBool; SLOTS] = [const { AtomicBool::new(false) }; SLOTS];
static WAIT_NS: AtomicU64 = AtomicU64::new(0);
static HURRY: OnceLock<fn()> = OnceLock::new();
thread_local!(static READER: Cell<bool> = const { Cell::new(false) });

/// # Safety
/// Call only on a designated collector reader or worker thread owned by the active session; this
/// permanently exempts the current thread from waiting on the capture gate.
pub unsafe fn reader() {
    READER.set(true);
}

/// # Safety
/// Only the attaching runtime (or an isolated test owning the capture gate) may register the
/// process-wide wait callback once during initialization.
pub unsafe fn on_wait(hurry: fn()) {
    let _ = HURRY.set(hurry);
}

/// # Safety
/// Only the active session's capture-point guard (or an isolated test owning the capture gate) may
/// open the gate, and every `true` return must be paired with `end()` so writers are not blocked
/// indefinitely.
pub unsafe fn begin() -> bool {
    STATE
        .0
        .compare_exchange(IDLE, RUNNING, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
}

/// # Safety
/// Only the owner that opened the gate with `begin()`, or the beside worker to which that callback
/// transferred gate ownership for `serve`, may release it once the guarded capture window finishes.
pub unsafe fn end() {
    STATE.0.store(IDLE, Ordering::SeqCst);
    if WAITING.0.load(Ordering::SeqCst) != 0 {
        unsafe { WakeByAddressAll(STATE.0.as_ptr().cast()) };
    }
}

pub fn running() -> bool {
    STATE.0.load(Ordering::SeqCst) == RUNNING
}

/// # Safety
/// Only the owning hook family's attach/detach lifecycle may toggle its slot's capture-gate
/// exemption while maintaining that family's concurrency contract.
pub unsafe fn exempt(slot: usize, exempt: bool) {
    EXEMPT[slot.min(SLOTS - 1)].store(exempt, Ordering::SeqCst);
}

#[inline(always)]
pub fn is_running() -> bool {
    STATE.0.load(Ordering::Relaxed) == RUNNING
}

#[inline(always)]
pub fn pass(slot: usize) {
    if STATE.0.load(Ordering::Relaxed) == RUNNING {
        wait(slot);
    }
}

#[cold]
pub fn wait_if_blocking(slot: usize) -> bool {
    if READER.get() || EXEMPT[slot.min(SLOTS - 1)].load(Ordering::SeqCst) {
        return false;
    }
    wait_out(slot);
    true
}

pub fn hold(slot: usize) {
    if STATE.0.load(Ordering::SeqCst) == RUNNING && !READER.get() {
        wait_out(slot);
    }
}

#[cold]
fn wait(slot: usize) {
    if READER.get() || EXEMPT[slot.min(SLOTS - 1)].load(Ordering::SeqCst) {
        return;
    }
    wait_out(slot);
}

#[cold]
fn wait_out(slot: usize) {
    WAITING.0.fetch_add(1, Ordering::SeqCst);
    let started = std::time::Instant::now();
    if let Some(hurry) = HURRY.get() {
        hurry();
    }
    let running = RUNNING;
    while STATE.0.load(Ordering::SeqCst) == RUNNING {
        unsafe {
            WaitOnAddress(
                STATE.0.as_ptr().cast(),
                (&raw const running).cast(),
                size_of::<u32>(),
                100,
            )
        };
    }
    WAITS[slot.min(SLOTS - 1)].fetch_add(1, Ordering::Relaxed);
    WAIT_NS.fetch_add(
        u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX),
        Ordering::Relaxed,
    );
    WAITING.0.fetch_sub(1, Ordering::SeqCst);
}

pub fn waiting() -> u32 {
    WAITING.0.load(Ordering::SeqCst)
}

pub fn waits(slot: usize) -> u64 {
    WAITS[slot.min(SLOTS - 1)].load(Ordering::Relaxed)
}

pub fn wait_ns() -> u64 {
    WAIT_NS.load(Ordering::Relaxed)
}
