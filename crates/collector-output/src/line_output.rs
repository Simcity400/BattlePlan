#[path = "line_output/rocket_observer.rs"]
mod rocket_observer;
pub use crate::output_log::Drained;
use crate::{
    opinion_changes::Padded,
    output_hooks,
    output_log::{DrainCounters, Log, Reserved, Spill},
};
use engine_native_memory::Memory;
use replay_data::rows::{ConversionSource, OutputPurpose};
use engine_production::{
    line_output_sites::CREDIT, line_output_sites::DELIVERY,
    line_output_sites::LINE_HANDLE, line_output_sites::LINE_ORGANISATION,
    line_output_sites::LINE_VARIANT, line_output_sites::UNIT_SCALE,
    line_output_sites::VARIANT_HANDLE,
};
use std::{
    cell::Cell,
    mem::ManuallyDrop,
    ops::Range,
    ptr,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicPtr, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering},
    },
};

fn capacity_for_lines(events: usize) -> usize {
    events
        .saturating_mul(2)
        .max(OBSERVATION.required.load(Ordering::Relaxed))
}

#[derive(Default)]
struct Slot {
    line: AtomicU64,
    country: AtomicU32,
    variant: AtomicU64,
    organisation: AtomicU64,
    counts: AtomicU64,
    exact: AtomicU8,
    spent: AtomicU64,
    instant: AtomicU64,
    spending_known: AtomicU8,
    kind: AtomicU8,
    purpose: AtomicU8,
    conversion: AtomicU8,
    source: AtomicU64,
}

const NOT_CONVERTING: u8 = u8::MAX;

struct Storage {
    slots: Vec<Slot>,
}
impl Storage {
    fn new(capacity: usize) -> Option<Box<Self>> {
        let mut slots = engine_allocation::vec(capacity).ok()?;
        slots.resize_with(capacity, Slot::default);
        engine_allocation::boxed(Self { slots }).ok()
    }
}

#[derive(Default)]
struct LogSwap {
    current: Option<Box<Storage>>,
    next: Option<Box<Storage>>,
    retired: Option<Box<Storage>>,
}
static LOG_SWAP: Mutex<LogSwap> = Mutex::new(LogSwap {
    current: None,
    next: None,
    retired: None,
});
static LOG: AtomicPtr<Storage> = AtomicPtr::new(ptr::null_mut());
static CAPACITY: &AtomicUsize = &OBSERVATION.capacity;
static SWAPS: AtomicU64 = AtomicU64::new(0);
static FAILED_OFFERS: AtomicU64 = AtomicU64::new(0);

pub fn presize(events: usize) {
    engine_allocation::advisory(|| presize_storage(events));
}

fn presize_storage(events: usize) {
    let Ok(mut swap) = LOG_SWAP.lock() else {
        return;
    };
    let capacity = capacity_for_lines(events);
    if (!LOG.load(Ordering::SeqCst).is_null() && capacity <= CAPACITY.load(Ordering::Acquire))
        || swap
            .next
            .as_ref()
            .is_some_and(|log| capacity <= log.slots.len())
    {
        return;
    }
    if let Some(next) = Storage::new(capacity) {
        swap.next = Some(next);
    } else {
        FAILED_OFFERS.fetch_add(1, Ordering::Relaxed);
    }
}

/// # Safety
/// Caller must hold exclusive pre-publication attach ownership (before enabling hooks), run on
/// the admitted post-drain observer boundary under the capture gate, or hold `test_lock()` in an
/// isolated test with hooks quiesced as the sole log-swap consumer.
pub unsafe fn install_offered() {
    let Ok(mut swap) = LOG_SWAP.try_lock() else {
        return;
    };
    if swap.retired.is_some()
        || native_retention_required()
        || active() != 0
        || CURSOR.load(Ordering::SeqCst) != CONSUMED.load(Ordering::Relaxed)
    {
        return;
    }
    let Some(mut next) = swap.next.take() else {
        return;
    };
    let capacity = next.slots.len();
    let pointer = &raw mut *next;
    swap.retired = swap.current.replace(next);
    LOG.store(pointer, Ordering::SeqCst);
    CAPACITY.store(capacity, Ordering::Release);
    if swap.retired.is_some() {
        SWAPS.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn collect() {
    if native_retention_required() {
        return;
    }
    if let Ok(mut swap) = LOG_SWAP.lock() {
        drop(swap.retired.take());
    }
}

fn log() -> Option<&'static Storage> {
    // SAFETY: a native writer counts itself in `ACTIVE` from the hook's entry until after its
    // append, and an unsettled call holds the log through `native_retention_required`; tests write
    // under `test_lock`. The observer boundary's job is the sole drain, and it installs a
    // replacement only with neither held; the capture gate keeps command-batch writers out through
    // that sequence, and detach drains every callback before releasing storage.
    unsafe { LOG.load(Ordering::SeqCst).as_ref() }
}

static OBSERVATION: Log = Log::new(0);
static SPILL: Spill<Entry> = Spill::new();
static CURSOR: &Padded<AtomicU64> = &OBSERVATION.cursor;
static ENABLED: &AtomicBool = &OBSERVATION.enabled;
pub(super) static ACTIVE: &Padded<AtomicUsize> = &OBSERVATION.active;
pub fn active() -> usize {
    OBSERVATION.active()
}
static ORIGINAL: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];
static BASE: AtomicUsize = AtomicUsize::new(0);
static CREDIT_CALLERS: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];
static DELIVERY_CALLERS: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];
static ROCKET_DELIVERY: AtomicUsize = AtomicUsize::new(0);

fn bind_callers(base: usize) -> Result<(), &'static str> {
    let bind = |slot: &AtomicUsize, key| {
        let address = engine_sites::resolve(base, key)
            .map_err(|_| "production line caller withheld")?;
        slot.store(address, Ordering::Relaxed);
        Ok(())
    };
    for (slot, &key) in CREDIT_CALLERS.iter().zip(&CREDIT.callers) {
        bind(slot, key)?;
    }
    for (slot, &key) in DELIVERY_CALLERS.iter().zip(&DELIVERY.callers) {
        bind(slot, key)?;
    }
    bind(
        &ROCKET_DELIVERY,
        engine_production::line_output_sites::ROCKET_DELIVERY_RETURN,
    )
}
static CONSUMED: &AtomicU64 = &OBSERVATION.consumed;
static UNHOOKED: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
static COUNTERS: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];
static SIZING_REFUSALS: AtomicU64 = AtomicU64::new(0);
static FIRST_SIZING_REFUSAL: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
static DELIVERY_REFUSALS: AtomicU64 = AtomicU64::new(0);
static FIRST_DELIVERY_REFUSAL: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
static SPENDING_REFUSALS: AtomicU64 = AtomicU64::new(0);
static FIRST_SPENDING_REFUSAL: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
static PURPOSE_REFUSALS: AtomicU64 = AtomicU64::new(0);
static FIRST_PURPOSE_REFUSAL: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
static CONVERSION_REFUSALS: AtomicU64 = AtomicU64::new(0);
static FIRST_CONVERSION_REFUSAL: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
static CONVERSION_LAYOUT: AtomicBool = AtomicBool::new(false);

fn bind_conversion_layout(base: usize) {
    let verified = engine_production::line_output_sites::CONVERSION_SOURCE_LAYOUT
        .iter()
        .all(|&key| engine_sites::resolve(base, key).is_ok());
    CONVERSION_LAYOUT.store(verified, Ordering::Relaxed);
}

fn refuse_conversion(reason: &'static str) {
    CONVERSION_REFUSALS.fetch_add(1, Ordering::Relaxed);
    let _ = FIRST_CONVERSION_REFUSAL.set(reason);
}

fn conversion_of(memory: &impl Memory, line: usize) -> (ConversionSource, u64) {
    if !CONVERSION_LAYOUT.load(Ordering::Relaxed) {
        refuse_conversion(ConversionSource::UNVERIFIED);
        return (ConversionSource::Unverified, 0);
    }
    match engine_production::line_output_sites::conversion_source(memory, line) {
        Ok(Some(design)) => (ConversionSource::Design, design),
        Ok(None) => (ConversionSource::NoStock, 0),
        Err(reason) => {
            refuse_conversion(reason);
            (ConversionSource::Unreadable, 0)
        }
    }
}

pub fn refuse_spending(reason: &'static str) {
    SPENDING_REFUSALS.fetch_add(1, Ordering::Relaxed);
    let _ = FIRST_SPENDING_REFUSAL.set(reason);
}

fn refuse_purpose(reason: &'static str) {
    PURPOSE_REFUSALS.fetch_add(1, Ordering::Relaxed);
    let _ = FIRST_PURPOSE_REFUSAL.set(reason);
}

fn refuse_delivery(reason: &'static str) {
    COUNTERS[2].fetch_add(1, Ordering::Relaxed);
    DELIVERY_REFUSALS.fetch_add(1, Ordering::Relaxed);
    let _ = FIRST_DELIVERY_REFUSAL.set(reason);
}
pub fn refuse_sizing(reason: &'static str) {
    SIZING_REFUSALS.fetch_add(1, Ordering::Relaxed);
    let _ = FIRST_SIZING_REFUSAL.set(reason);
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub kind: OutputKind,
    pub line: u64,
    pub country: u32,
    pub variant: u64,
    pub mio: u64,
    pub units: i32,
    pub credit: i32,
    pub spending: Option<(i64, i64)>,
    pub exact: bool,
    pub purpose: OutputPurpose,
    pub conversion: Option<(ConversionSource, u64)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OutputKind {
    #[default]
    Equipment,
    Spending(engine_production::line_output_sites::RocketFailure),
    Delivery {
        units_known: bool,
    },
    UnknownDelivery,
}
impl OutputKind {
    fn raw(self) -> u8 {
        match self {
            Self::Equipment => 0,
            Self::Spending(failure) => 1 + failure as u8,
            Self::Delivery { units_known: true } => 7,
            Self::Delivery { units_known: false } => 8,
            Self::UnknownDelivery => 9,
        }
    }
    fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Equipment),
            1..=6 => Some(Self::Spending(
                engine_production::line_output_sites::RocketFailure::from_raw(raw - 1),
            )),
            7 => Some(Self::Delivery { units_known: true }),
            8 => Some(Self::Delivery { units_known: false }),
            9 => Some(Self::UnknownDelivery),
            _ => None,
        }
    }
}

impl Entry {
    pub fn rocket_event(&self) -> crate::rocket_output::Entry {
        use crate::rocket_output::Entry as Rocket;
        match self.kind {
            OutputKind::Equipment => Rocket::Equipment,
            OutputKind::Spending(mut failure) => {
                if failure == engine_production::line_output_sites::RocketFailure::None
                    && self.spending.is_none()
                {
                    failure = engine_production::line_output_sites::RocketFailure::Amount;
                }
                let (spent_raw, instant_raw) = self.spending.unwrap_or_default();
                Rocket::Spending(engine_production::line_output_sites::RocketTick {
                    country: self.country,
                    variant: self.variant,
                    spent_raw,
                    instant_raw,
                    failure,
                })
            }
            OutputKind::Delivery { units_known } => Rocket::Delivery {
                country: self.country,
                variant: self.variant,
                units: units_known.then_some(self.units),
                coherent: self.exact,
            },
            OutputKind::UnknownDelivery => Rocket::Delivery {
                country: 0,
                variant: 0,
                units: None,
                coherent: false,
            },
        }
    }
}
pub fn native_retention_required() -> bool {
    rocket_observer::retention_required()
}

pub fn rocket_unavailable_reason() -> Option<&'static str> {
    rocket_observer::unavailable_reason()
}

#[derive(Clone, Copy)]
struct Pending {
    generation: Option<u64>,
    producer: Option<usize>,
    variant: usize,
    amount: i64,
    doubled: bool,
}
const NOTHING_PENDING: Pending = Pending {
    generation: None,
    producer: None,
    variant: 0,
    amount: 0,
    doubled: false,
};

thread_local! {
    static PENDING: Cell<Pending> = const { Cell::new(NOTHING_PENDING) };
}

/// # Safety
/// Caller must own the active session's capture or publication failure path (or hold `test_lock()`
/// in an isolated test) when invalidating line-output observation.
pub unsafe fn invalidate() {
    OBSERVATION.invalidate();
}

fn producer(callers: &[AtomicUsize; 4], caller: usize) -> Option<usize> {
    callers
        .iter()
        .position(|address| address.load(Ordering::Relaxed) == caller)
}

#[doc = " A live native value the game is using; the detour's receivers are the line"]
#[doc = " the game just produced for and its variant."]
fn live_u64(address: usize) -> u64 {
    unsafe { std::ptr::read_volatile(address as *const u64) }
}

fn observe_delivery(caller: usize, variant: usize, amount: i64) {
    let Some(index) = producer(&DELIVERY_CALLERS, caller) else {
        COUNTERS[2].fetch_add(1, Ordering::Relaxed);
        return;
    };
    COUNTERS[1].fetch_add(1, Ordering::Relaxed);
    let doubled = PENDING.get().producer.is_some();
    PENDING.set(Pending {
        generation: crate::world_lifetime::token(),
        producer: Some(index),
        variant,
        amount,
        doubled,
    });
}

fn credit_entry(line: usize, speed: i64, count: i32, caller: usize, pending: Pending) -> Option<Entry> {
    let variant = live_u64(line.wrapping_add(LINE_VARIANT)) as usize;
    let producer = producer(&CREDIT_CALLERS, caller);
    let (units, exact) = match pending.producer {
        None => (0, producer.is_some()),
        Some(index) => {
            let units = (pending.amount >= 0 && pending.amount % UNIT_SCALE == 0)
                .then(|| i32::try_from(pending.amount / UNIT_SCALE).ok())
                .flatten();
            match units {
                Some(units)
                    if producer == Some(index)
                        && pending.variant == variant
                        && units == count
                        && !pending.doubled =>
                {
                    (units, true)
                }
                _ => (0, false),
            }
        }
    };
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let base = BASE.load(Ordering::Relaxed);
    let country = engine_production::line_output_sites::producing_country(&memory, base, line).ok()?;
    let spending = producer
        .ok_or("production output producer unsupported")
        .and_then(|producer| {
            engine_production::line_output_sites::applied_spending(&memory, base, country, producer, speed)
        })
        .map_err(refuse_spending)
        .ok();
    let purpose = match producer {
        Some(0) => match engine_production::line_output_sites::converting(&memory, line) {
            Ok(true) => OutputPurpose::Converted,
            Ok(false) => OutputPurpose::New,
            Err(reason) => {
                refuse_purpose(reason);
                OutputPurpose::Unknown
            }
        },
        Some(1 | 2) => OutputPurpose::New,
        Some(3) => OutputPurpose::Refit,
        _ => {
            refuse_purpose("production output producer unsupported");
            OutputPurpose::Unknown
        }
    };
    let conversion = (purpose == OutputPurpose::Converted).then(|| conversion_of(&memory, line));
    Some(Entry {
        kind: OutputKind::Equipment,
        country,
        line: live_u64(line.wrapping_add(LINE_HANDLE)),
        variant: if variant == 0 {
            0
        } else {
            live_u64(variant.wrapping_add(VARIANT_HANDLE))
        },
        mio: live_u64(line.wrapping_add(LINE_ORGANISATION)),
        units,
        credit: count,
        spending,
        exact,
        purpose,
        conversion,
    })
}

fn observe_credit(frozen: Option<Entry>) {
    COUNTERS[0].fetch_add(1, Ordering::Relaxed);
    match frozen {
        Some(entry) => append(entry),
        None => {
            COUNTERS[9].fetch_add(1, Ordering::Relaxed);
            OBSERVATION.invalidate();
        }
    }
}

fn append(entry: Entry) {
    COUNTERS[3].fetch_add(1, Ordering::Relaxed);
    if !entry.exact {
        COUNTERS[4].fetch_add(1, Ordering::Relaxed);
    }
    let (index, reserved) = OBSERVATION.reserve();
    let slot = match reserved {
        Reserved::Slot(slot) => log().and_then(|log| log.slots.get(slot)),
        Reserved::Spill => None,
    };
    let Some(slot) = slot else {
        OBSERVATION.spill(&SPILL, index, entry);
        return;
    };
    slot.line.store(entry.line, Ordering::SeqCst);
    slot.country.store(entry.country, Ordering::SeqCst);
    slot.variant.store(entry.variant, Ordering::SeqCst);
    slot.organisation.store(entry.mio, Ordering::SeqCst);
    slot.counts.store(
        u64::from(entry.units as u32) | u64::from(entry.credit as u32) << 32,
        Ordering::SeqCst,
    );
    slot.exact.store(u8::from(entry.exact), Ordering::SeqCst);
    let (spent, instant) = entry.spending.unwrap_or_default();
    slot.spent.store(spent as u64, Ordering::SeqCst);
    slot.instant.store(instant as u64, Ordering::SeqCst);
    slot.spending_known
        .store(u8::from(entry.spending.is_some()), Ordering::SeqCst);
    slot.kind.store(entry.kind.raw(), Ordering::SeqCst);
    slot.purpose.store(entry.purpose.raw(), Ordering::SeqCst);
    let (conversion, source) = entry
        .conversion
        .map_or((NOT_CONVERTING, 0), |(state, source)| (state.raw(), source));
    slot.conversion.store(conversion, Ordering::SeqCst);
    slot.source.store(source, Ordering::SeqCst);
    OBSERVATION.finish(index);
}

fn entry(slot: &Slot) -> Entry {
    let counts = slot.counts.load(Ordering::SeqCst);
    Entry {
        kind: OutputKind::from_raw(slot.kind.load(Ordering::SeqCst)).unwrap_or_else(|| {
            OBSERVATION.invalidate();
            OutputKind::Equipment
        }),
        line: slot.line.load(Ordering::SeqCst),
        country: slot.country.load(Ordering::SeqCst),
        variant: slot.variant.load(Ordering::SeqCst),
        mio: slot.organisation.load(Ordering::SeqCst),
        units: counts as u32 as i32,
        credit: (counts >> 32) as u32 as i32,
        spending: (slot.spending_known.load(Ordering::SeqCst) != 0).then(|| {
            (
                slot.spent.load(Ordering::SeqCst) as i64,
                slot.instant.load(Ordering::SeqCst) as i64,
            )
        }),
        exact: slot.exact.load(Ordering::SeqCst) != 0,
        purpose: OutputPurpose::from_raw(slot.purpose.load(Ordering::SeqCst)).unwrap_or_default(),
        conversion: match slot.conversion.load(Ordering::SeqCst) {
            NOT_CONVERTING => None,
            raw => Some((
                ConversionSource::from_raw(raw).unwrap_or(ConversionSource::Unreadable),
                slot.source.load(Ordering::SeqCst),
            )),
        },
    }
}

pub(crate) fn drain(output: &mut Vec<Entry>) -> Result<Drained, &'static str> {
    drain_buffer(engine_native_memory::walk::Buffer::Growing(output))
}
fn drain_buffer(output: engine_native_memory::walk::Buffer<'_, Entry>) -> Result<Drained, &'static str> {
    let log = log();
    let unavailable = || {
        if native_retention_required() {
            Some("production native flight or acquired event remains unsettled")
        } else if UNHOOKED.get().is_some() {
            Some("production line hooks are not installed")
        } else if !ENABLED.load(Ordering::SeqCst) {
            Some("production line hooks are not enabled")
        } else {
            crate::world_lifetime::unavailable_reason()
        }
    };
    OBSERVATION.drain_buffer(
        output,
        &SPILL,
        |slot| Some(entry(log?.slots.get(slot)?)),
        unavailable,
        "production line observation restarted during the drain",
        DrainCounters {
            drains: &COUNTERS[5],
            copied: &COUNTERS[6],
            overflow: &COUNTERS[7],
            unobserved: &COUNTERS[8],
        },
    )
}

pub fn status() -> impl serde::Serialize {
    let counters = COUNTERS
        .each_ref()
        .map(|value| value.load(Ordering::Relaxed));
    let base = output_hooks::status::<0>(&OBSERVATION, &UNHOOKED, None);
    base.join(crate::status::status!({
        "capacity": CAPACITY.load(Ordering::Acquire),
        "swaps": SWAPS.load(Ordering::Relaxed),
        "failed_offers": FAILED_OFFERS.load(Ordering::Relaxed),
        "credits": counters[0],
        "producer_deliveries": counters[1],
        "other_deliveries": counters[2],
        "entries": counters[3],
        "inexact_entries": counters[4],
        "drains": counters[5],
        "handed_over": counters[6],
        "overflowed_logs": counters[7],
        "unobserved_drains": counters[8],
        "failed_producer_reads": counters[9],
        "spending_refusals": SPENDING_REFUSALS.load(Ordering::Relaxed),
        "first_spending_refusal": FIRST_SPENDING_REFUSAL.get().copied(),
        "purpose_refusals": PURPOSE_REFUSALS.load(Ordering::Relaxed),
        "first_purpose_refusal": FIRST_PURPOSE_REFUSAL.get().copied(),
        "conversion_layout_verified": CONVERSION_LAYOUT.load(Ordering::Relaxed),
        "conversion_refusals": CONVERSION_REFUSALS.load(Ordering::Relaxed),
        "first_conversion_refusal": FIRST_CONVERSION_REFUSAL.get().copied(),
        "native_retention_required": native_retention_required(),
        "rocket_unavailable": rocket_unavailable_reason(),
        "rocket_capture_refusals": rocket_observer::refusals(),
        "sizing_refusals": SIZING_REFUSALS.load(Ordering::Relaxed),
        "first_sizing_refusal": FIRST_SIZING_REFUSAL.get().copied(),
        "delivery_refusals": DELIVERY_REFUSALS.load(Ordering::Relaxed),
        "first_delivery_refusal": FIRST_DELIVERY_REFUSAL.get().copied(),
        "scope": "cumulative since attach; credits and entries include every ProduceEquipment, including zero-unit ticks; rocket coverage and refusals are reported independently; unknown delivery refusal preserves known spending; spending refusal does not change delivery/MIO exactness"
    }))
}

pub struct Hooks {
    shared: ManuallyDrop<output_hooks::Hooks<3>>,
}

impl Hooks {
    /// The runtime's build gate admitted this family. Installation failure leaves
    /// the output table unavailable; site order preserves paired observation.
    ///
    /// # Safety
    /// The memory source and base must identify the authenticated executable in
    /// this process. The caller owns this family exclusively and must restore
    /// its hooks and quiesce native calls before releasing code or unloading.
    pub unsafe fn new(_memory: &impl Memory, base: usize, events: usize) -> Self {
        presize(events);
        bind_conversion_layout(base);
        // SAFETY: Caller exclusively owns this hook family during attach before enabling hooks.
        unsafe { install_offered() };
        let domain = output_hooks::Domain {
            failure: output_hooks::Failure::Propagate,
            observation: &OBSERVATION,
            base: &BASE,
            originals: &ORIGINAL,
            installed: None,
            unhooked: &UNHOOKED,
        };
        let [credit, delivery, rocket] = rocket_observer::descriptors();
        Self {
            shared: ManuallyDrop::new(unsafe {
                output_hooks::Hooks::new_with_safety(
                    base,
                    [credit.0, delivery.0, rocket.0],
                    [credit.1, delivery.1, rocket.1],
                    domain,
                    if LOG.load(Ordering::SeqCst).is_null() {
                        Err("production line log allocation failed")
                    } else {
                        bind_callers(base)
                    },
                    [credit.2, delivery.2, rocket.2],
                )
            }),
        }
    }
    pub fn set_enabled(&mut self, enabled: bool) -> Result<bool, &'static str> {
        self.shared
            .set_enabled_prepared(enabled, || OBSERVATION.invalidate())
    }
    pub fn executable_ranges(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.shared
            .executable_ranges()
            .chain(rocket_observer::stub_ranges())
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        if native_retention_required() {
            return;
        }
        unsafe { ManuallyDrop::drop(&mut self.shared) };
        LOG.store(ptr::null_mut(), Ordering::SeqCst);
        CAPACITY.store(0, Ordering::Release);
        let mut swap = LOG_SWAP
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *swap = LogSwap::default();
        SPILL.release();
    }
}


