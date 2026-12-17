pub use crate::output_log::Drained;
use crate::{
    opinion_changes::Padded,
    output_hooks,
    output_log::{DrainCounters, Log, Reserved, Spill},
};
use engine_native_memory::Memory;
use engine_sites::Rva;
use engine_production::{
    construction_ic_sites::BUILDING_COMPLETE, construction_ic_sites::BUILDING_RESET,
    construction_ic_sites::BUILDING_SPEED, construction_ic_sites::BUILDING_SPEND_RETURN,
    construction_ic_sites::COMPLETE_RETURN, construction_ic_sites::LINKED_COMPLETE_RETURN,
    construction_ic_sites::RAILWAY_ADVANCE, construction_ic_sites::RAILWAY_COMPLETE,
    construction_ic_sites::RAILWAY_PROGRESS, construction_ic_sites::REMOVE_GENERAL_LINE,
    construction_ic_sites::Site,
};
use std::{
    cell::Cell,
    mem::ManuallyDrop,
    ops::Range,
    ptr,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicPtr, AtomicU16, AtomicU64, AtomicUsize, Ordering},
    },
};

#[derive(Default)]
struct Slot {
    line: AtomicU64,
    identity: [AtomicU64; 4],
    partner: AtomicU64,
    amount: AtomicU64,
    bank: AtomicU64,
    flags: AtomicU16,
}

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
static SWAPS: AtomicU64 = AtomicU64::new(0);
static FAILED_OFFERS: AtomicU64 = AtomicU64::new(0);
static SPILLED: AtomicU64 = AtomicU64::new(0);
static OBSERVATION: Log = Log::new(0);
static SPILL: Spill<Entry> = Spill::new();
static CURSOR: &Padded<AtomicU64> = &OBSERVATION.cursor;
static ENABLED: &AtomicBool = &OBSERVATION.enabled;
pub fn active() -> usize {
    OBSERVATION.active()
}
static INSTALLED: [AtomicBool; 7] = [const { AtomicBool::new(false) }; 7];
static ORIGINAL: [AtomicUsize; 7] = [const { AtomicUsize::new(0) }; 7];
static BASE: AtomicUsize = AtomicUsize::new(0);
static RETURNS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];
const RETURN_KEYS: [(Rva, &str); 3] = [
    (BUILDING_SPEND_RETURN, "construction spend caller withheld"),
    (COMPLETE_RETURN, "construction completion caller withheld"),
    (LINKED_COMPLETE_RETURN, "construction linked completion caller withheld"),
];

fn bind_returns(base: usize) -> Result<(), &'static str> {
    for (slot, (key, withheld)) in RETURNS.iter().zip(RETURN_KEYS) {
        let address = engine_sites::resolve(base, key).map_err(|_| withheld)?;
        slot.store(address, Ordering::Relaxed);
    }
    Ok(())
}
static CONSUMED: &AtomicU64 = &OBSERVATION.consumed;
static REFUSED: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
static REFUSAL_PENDING: AtomicBool = AtomicBool::new(false);
static UNHOOKED: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
static COUNTERS: [AtomicU64; 14] = [const { AtomicU64::new(0) }; 14];

pub fn capacity() -> usize {
    OBSERVATION.capacity.load(Ordering::Acquire)
}

pub(crate) fn presize(events: usize) {
    engine_allocation::advisory(|| presize_storage(events));
}

fn presize_storage(events: usize) {
    let Some(capacity) = events
        .checked_mul(2)
        .map(|native| native.max(OBSERVATION.required.load(Ordering::Acquire)))
    else {
        let _ = crate::allocation::oom();
        FAILED_OFFERS.fetch_add(1, Ordering::Relaxed);
        return;
    };
    let Ok(mut swap) = LOG_SWAP.lock() else {
        return;
    };
    let offered = swap.next.as_ref().map_or(0, |storage| storage.slots.len());
    if (swap.current.is_some() && capacity <= self::capacity())
        || (swap.next.is_some() && capacity <= offered)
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
    OBSERVATION.capacity.store(capacity, Ordering::Release);
    if swap.retired.is_some() {
        SWAPS.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn collect() {
    if let Ok(mut swap) = LOG_SWAP.lock() {
        drop(swap.retired.take());
    }
}

fn log() -> Option<&'static Storage> {
    // SAFETY: native writers hold OBSERVATION.enter(); a test that appends on the draining thread
    // holds `test_lock` and drains after. The observer boundary's job is the sole drain,
    // and it finishes with this log before it installs the replacement; the capture gate keeps
    // command-batch writers out through that sequence. Teardown frees the log only once the hooks
    // are removed and no writer is active.
    unsafe { LOG.load(Ordering::SeqCst).as_ref() }
}

const RAILWAY: u16 = 1;
const REPAIR: u16 = 2;
const INSTANT: u16 = 4;
const LINKED: u16 = 8;
const CARRY: u16 = 16;
const COMPLETE: u16 = 32;
const CANCELLED: u16 = 64;
const RESET: u16 = 128;
const ROUTE_FIRST: u16 = 256;
const ROUTE_LAST: u16 = 512;
const HAS_IDENTITY: u16 = 1024;
const LEVELS: u16 = 2048;
const LEVELS_UNKNOWN: u16 = 4096;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub line: u64,
    pub identity: Option<engine_production::construction_ic_sites::Identity>,
    pub carry: bool,
    pub amount: i64,
    pub bank: i64,
    pub railway: bool,
    pub repair: bool,
    pub instant: bool,
    pub partner: Option<u64>,
    pub completion: Option<replay_data::rows::ConstructionCompletion>,
    pub linked_completion: bool,
    pub count_reset: Option<i32>,
    pub levels: Option<Levels>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Levels {
    pub built: u32,
    pub repaired: u32,
    pub unknown: bool,
}

#[derive(Clone, Copy)]
struct Bracket {
    line: usize,
    handle: u64,
    before: Option<engine_production::construction_ic_sites::AdvanceLevels>,
    partner: Option<(u64, Option<i32>)>,
}

thread_local! {
    static RAILWAY_LINE: Cell<(usize, u32)> = const { Cell::new((0, 0)) };
    static ADVANCE: Cell<Option<Bracket>> = const { Cell::new(None) };
}

/// # Safety
/// Caller must own the active session's capture or publication failure path (or hold `test_lock()`
/// in an isolated test) when invalidating construction-IC observation.
pub unsafe fn invalidate() {
    OBSERVATION.invalidate();
}

fn observe(line: usize, amount: i64, railway: bool, carry: bool) -> Option<engine_production::construction_ic_sites::Operands> {
    let base = BASE.load(Ordering::Relaxed);
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let operands =
        match engine_production::construction_ic_sites::operands(&memory, base, line, railway) {
            Ok(operands) => operands,
            Err(reason) => {
                refuse(reason);
                return None;
            }
        };
    let amount = if railway { amount } else { operands.speed };
    let cheat = if railway {
        let instant = match operands.identity {
            Some(identity) => engine_production::construction_ic_sites::railway_instant_owned(
                &memory,
                base,
                identity.country,
            ),
            None => engine_production::construction_ic_sites::railway_instant(&memory, base, line),
        };
        match instant {
            Ok(cheat) => cheat,
            Err(reason) => {
                refuse(reason);
                return None;
            }
        }
    } else {
        operands.instant
    };
    if railway
        && cheat
        && amount != engine_production::construction_ic_sites::RAILWAY_INSTANT_AMOUNT
    {
        refuse("construction output railway instant amount unsupported");
        return None;
    }
    let unwithdrawn = cheat && !railway && operands.repair;
    let instant = cheat && !unwithdrawn;
    if (railway && amount < 0)
        || operands.bank < 0
        || (!carry && !instant && amount >= 0 && operands.bank > amount)
    {
        refuse("construction output amount or CIC bank draw unsupported");
        return None;
    }
    let amount = if instant && !railway {
        amount.max(operands.cost)
    } else if unwithdrawn {
        amount.wrapping_sub(operands.bank)
    } else {
        amount
    };
    append(Entry {
        line: operands.line,
        identity: operands.identity,
        amount,
        bank: if carry || instant || unwithdrawn {
            0
        } else {
            operands.bank
        },
        railway,
        repair: operands.repair,
        instant,
        partner: operands.partner,
        carry,
        completion: None,
        linked_completion: false,
        count_reset: None,
        levels: None,
    });
    Some(operands)
}

fn refuse(reason: &'static str) {
    COUNTERS[11].fetch_add(1, Ordering::Relaxed);
    let _ = REFUSED.set(reason);
    REFUSAL_PENDING.store(true, Ordering::SeqCst);
    OBSERVATION.invalidate();
}

fn observe_building(line: usize, caller: usize) {
    if caller != RETURNS[0].load(Ordering::Relaxed) {
        COUNTERS[1].fetch_add(1, Ordering::Relaxed);
        return;
    }
    COUNTERS[0].fetch_add(1, Ordering::Relaxed);
    let operands = observe(line, 0, false, false);
    ADVANCE.set(None);
    let Some(operands) = operands else {
        return;
    };
    let base = BASE.load(Ordering::Relaxed);
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let before = engine_production::construction_ic_sites::advance_levels(&memory, base, line).ok();
    let partner = operands.partner.map(|partner| {
        let amount = engine_production::construction_ic_sites::linked_partner_amount(&memory, base, line, partner);
        (partner, amount.ok().flatten())
    });
    ADVANCE.set(Some(Bracket { line, handle: operands.line, before: before.filter(|before| before.line == operands.line), partner }));
}

fn observe_advance(line: usize, caller: usize) {
    if caller != RETURNS[1].load(Ordering::Relaxed) {
        return;
    }
    let Some(bracket) = ADVANCE.take().filter(|bracket| bracket.line == line) else {
        return;
    };
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let after = engine_production::construction_ic_sites::advance_levels(&memory, BASE.load(Ordering::Relaxed), line).ok();
    let own = bracket.handle;
    let levels = bracket.before.zip(after).and_then(|(before, after)| advanced(before, after));
    let levels = levels.unwrap_or_else(|| {
        COUNTERS[13].fetch_add(1, Ordering::Relaxed);
        Levels { unknown: true, ..Levels::default() }
    });
    if levels == Levels::default() {
        return;
    }
    append(Entry { line: own, levels: Some(levels), ..Entry::default() });
    if let Some((partner, amount)) = bracket.partner {
        let levels = match amount.filter(|_| !levels.unknown) {
            Some(amount) => Levels { built: levels.built.min(u32::try_from(amount).unwrap_or(0)), ..Levels::default() },
            None => Levels { unknown: true, ..Levels::default() },
        };
        if levels.built != 0 || levels.unknown {
            append(Entry { line: partner, levels: Some(levels), ..Entry::default() });
        }
    }
}

fn advanced(
    before: engine_production::construction_ic_sites::AdvanceLevels,
    after: engine_production::construction_ic_sites::AdvanceLevels,
) -> Option<Levels> {
    let built = i32::from(after.level) - i32::from(before.level);
    let repaired = i32::from(after.healthy_level) - i32::from(before.healthy_level);
    if after.line != before.line || built < 0 {
        return None;
    }
    if before.repair_levels > 0 {
        return (built == 0 && repaired >= 0).then_some(Levels { repaired: repaired as u32, ..Levels::default() });
    }
    Some(Levels { built: built as u32, ..Levels::default() })
}

fn observe_completion(line: usize, caller: usize, result: u8, railway: bool) {
    let base = BASE.load(Ordering::Relaxed);
    if result == 0 || caller != RETURNS[1].load(Ordering::Relaxed) {
        return;
    }
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let event =
        match engine_production::construction_ic_sites::completion(&memory, base, line, railway) {
            Ok(event) => event,
            Err(reason) => {
                refuse(reason);
                return;
            }
        };
    append_completion(event, railway, false);
}

fn observe_linked_completion(status: usize, line: usize, caller: usize) {
    let base = BASE.load(Ordering::Relaxed);
    if caller != RETURNS[2].load(Ordering::Relaxed) {
        return;
    }
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    match engine_production::construction_ic_sites::linked_completion(&memory, base, status, line) {
        Ok(event) => append_completion(event, false, true),
        Err(reason) => refuse(reason),
    }
}

fn observe_count_reset(line: usize) {
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    match engine_production::construction_ic_sites::count_reset(
        &memory,
        BASE.load(Ordering::Relaxed),
        line,
    ) {
        Ok((line, count, identity)) => append(Entry {
            line,
            identity,
            count_reset: Some(count),
            ..Entry::default()
        }),
        Err(reason) => refuse(reason),
    }
}

fn append_completion(
    event: engine_production::construction_ic_sites::Completion,
    railway: bool,
    linked: bool,
) {
    append(Entry {
        line: event.line,
        identity: event.identity,
        railway,
        completion: Some(replay_data::rows::ConstructionCompletion {
            hour: event.hour,
            cancelled: event.cancelled,
        }),
        linked_completion: linked,
        ..Entry::default()
    });
}

fn observe_segment(amount: i64) {
    let (line, calls) = RAILWAY_LINE.get();
    if line == 0 {
        return;
    }
    RAILWAY_LINE.set((line, 1));
    if calls == 0 {
        COUNTERS[3].fetch_add(1, Ordering::Relaxed);
        observe(line, amount, true, false);
    } else {
        COUNTERS[4].fetch_add(1, Ordering::Relaxed);
        observe(line, amount, true, true);
    }
}

fn append(entry: Entry) {
    COUNTERS[5].fetch_add(1, Ordering::Relaxed);
    if entry.identity.is_none() && entry.levels.is_none() {
        COUNTERS[12].fetch_add(1, Ordering::Relaxed);
    }
    if entry.instant {
        COUNTERS[6].fetch_add(1, Ordering::Relaxed);
    }
    let (index, reserved) = OBSERVATION.reserve();
    let slot = match reserved {
        Reserved::Slot(slot) => log().and_then(|log| log.slots.get(slot)),
        Reserved::Spill => None,
    };
    let Some(slot) = slot else {
        SPILLED.fetch_add(1, Ordering::Relaxed);
        OBSERVATION.spill(&SPILL, index, entry);
        return;
    };
    let identity = entry.identity.unwrap_or_default();
    let flags = (u16::from(entry.railway) * RAILWAY)
        | (u16::from(entry.repair) * REPAIR)
        | (u16::from(entry.instant) * INSTANT)
        | (u16::from(entry.partner.is_some() || entry.linked_completion) * LINKED)
        | (u16::from(entry.carry) * CARRY)
        | (u16::from(entry.completion.is_some()) * COMPLETE)
        | (u16::from(entry.completion.is_some_and(|event| event.cancelled)) * CANCELLED)
        | (u16::from(entry.count_reset.is_some()) * RESET)
        | (u16::from(identity.route_first.is_some()) * ROUTE_FIRST)
        | (u16::from(identity.route_last.is_some()) * ROUTE_LAST)
        | (u16::from(entry.identity.is_some()) * HAS_IDENTITY)
        | (u16::from(entry.levels.is_some()) * LEVELS)
        | (u16::from(entry.levels.is_some_and(|levels| levels.unknown)) * LEVELS_UNKNOWN);
    slot.line.store(entry.line, Ordering::SeqCst);
    let pair = |first: u32, second: u32| u64::from(first) | (u64::from(second) << 32);
    for (slot, value) in slot.identity.iter().zip([
        pair(identity.country, identity.building_type),
        pair(identity.target_flags, identity.target_location),
        pair(identity.target_state, identity.target_country),
        pair(
            identity.route_first.unwrap_or(0),
            identity.route_last.unwrap_or(0),
        ),
    ]) {
        slot.store(value, Ordering::SeqCst);
    }
    slot.partner
        .store(entry.partner.unwrap_or(0), Ordering::SeqCst);
    slot.amount.store(
        match (entry.completion, entry.levels) {
            (Some(event), _) => i64::from(event.hour) as u64,
            (None, Some(levels)) => u64::from(levels.built) | (u64::from(levels.repaired) << 32),
            (None, None) => entry.count_reset.map_or(entry.amount, i64::from) as u64,
        },
        Ordering::SeqCst,
    );
    slot.bank.store(entry.bank as u64, Ordering::SeqCst);
    slot.flags.store(flags, Ordering::SeqCst);
    OBSERVATION.finish(index);
}

fn entry(slot: &Slot) -> Entry {
    let flags = slot.flags.load(Ordering::SeqCst);
    let amount = slot.amount.load(Ordering::SeqCst) as i64;
    let identity = (flags & HAS_IDENTITY != 0).then(|| {
        let [owner_type, location, target, route] = slot
            .identity
            .each_ref()
            .map(|value| value.load(Ordering::SeqCst));
        engine_production::construction_ic_sites::Identity {
            country: owner_type as u32,
            building_type: (owner_type >> 32) as u32,
            target_flags: location as u32,
            target_location: (location >> 32) as u32,
            target_state: target as u32,
            target_country: (target >> 32) as u32,
            route_first: (flags & ROUTE_FIRST != 0).then_some(route as u32),
            route_last: (flags & ROUTE_LAST != 0).then_some((route >> 32) as u32),
        }
    });
    Entry {
        line: slot.line.load(Ordering::SeqCst),
        identity,
        carry: flags & CARRY != 0,
        amount: if flags & (COMPLETE | RESET | LEVELS) == 0 {
            amount
        } else {
            0
        },
        bank: slot.bank.load(Ordering::SeqCst) as i64,
        railway: flags & RAILWAY != 0,
        repair: flags & REPAIR != 0,
        instant: flags & INSTANT != 0,
        partner: (flags & LINKED != 0 && flags & COMPLETE == 0)
            .then(|| slot.partner.load(Ordering::SeqCst)),
        completion: (flags & COMPLETE != 0).then_some(replay_data::rows::ConstructionCompletion {
            hour: amount as i32,
            cancelled: flags & CANCELLED != 0,
        }),
        linked_completion: flags & (COMPLETE | LINKED) == (COMPLETE | LINKED),
        count_reset: (flags & RESET != 0).then_some(amount as i32),
        levels: (flags & LEVELS != 0).then_some(Levels {
            built: amount as u64 as u32,
            repaired: (amount as u64 >> 32) as u32,
            unknown: flags & LEVELS_UNKNOWN != 0,
        }),
    }
}

pub(crate) fn drain(output: &mut Vec<Entry>) -> Result<Drained, &'static str> {
    let log = log();
    OBSERVATION.drain(
        output,
        &SPILL,
        |slot| Some(entry(log?.slots.get(slot)?)),
        unavailable,
        "construction line observation restarted during the drain",
        DrainCounters {
            drains: &COUNTERS[7],
            copied: &COUNTERS[8],
            overflow: &COUNTERS[9],
            unobserved: &COUNTERS[10],
        },
    )
}

fn unavailable() -> Option<&'static str> {
    if let Some(reason) = UNHOOKED.get() {
        Some(*reason)
    } else if REFUSAL_PENDING.swap(false, Ordering::SeqCst) {
        REFUSED.get().copied()
    } else if !ENABLED.load(Ordering::SeqCst) {
        Some("construction line hooks are not enabled")
    } else {
        None
    }
}

mod demand;

pub fn presize_from_live(memory: &impl Memory, base: usize) -> Result<(), &'static str> {
    demand::presize(memory, base)
}

pub fn status() -> impl serde::Serialize {
    let counters = COUNTERS
        .each_ref()
        .map(|value| value.load(Ordering::Relaxed));
    let base = output_hooks::status(&OBSERVATION, &UNHOOKED, Some(&INSTALLED));
    base.join(crate::status::status!({
        "capacity": capacity(),
        "required": OBSERVATION.required.load(Ordering::Acquire),
        "swaps": SWAPS.load(Ordering::Relaxed),
        "failed_offers": FAILED_OFFERS.load(Ordering::Relaxed),
        "spilled_entries": SPILLED.load(Ordering::Relaxed),
        "building_spends": counters[0],
        "other_speed_reads": counters[1],
        "railway_advances": counters[2],
        "railway_spends": counters[3],
        "railway_carries": counters[4],
        "entries": counters[5],
        "instant_entries": counters[6],
        "drains": counters[7],
        "handed_over": counters[8],
        "overflowed_logs": counters[9],
        "unobserved_drains": counters[10],
        "refused_entries": counters[11],
        "identity_unread": counters[12],
        "levels_unknown": counters[13],
        "identity_conflicts": crate::construction_tables::identity_conflicts(),
        "refused": REFUSED.get(),
        "scope": "cumulative since attach; building_spends count the speed reads at the advance's spend site (other_speed_reads every other caller, such as the repair rate and the production screen); entries include spends, railway carries, zero-IC building advances, the building levels each advance built or repaired (levels_unknown counts advances whose levels could not be read) and native daily/linked completion decisions"
    }))
}

pub struct Hooks {
    shared: ManuallyDrop<output_hooks::Hooks<7>>,
}
pub const SITES: [&Site; 7] = [
    &BUILDING_SPEED,
    &RAILWAY_ADVANCE,
    &RAILWAY_PROGRESS,
    &BUILDING_COMPLETE,
    &RAILWAY_COMPLETE,
    &REMOVE_GENERAL_LINE,
    &BUILDING_RESET,
];
impl Hooks {
    /// The runtime's build gate admitted this family. Installation failure leaves
    /// the output table unavailable; site order preserves paired observation.
    ///
    /// # Safety
    /// The memory source and base must identify the authenticated executable in
    /// this process. The caller owns this family exclusively and must restore
    /// its hooks and quiesce native calls before releasing code or unloading.
    pub unsafe fn new(memory: &impl Memory, base: usize) -> Self {
        let _ = presize_from_live(memory, base);
        // SAFETY: Caller exclusively owns this hook family during attach before enabling hooks.
        unsafe { install_offered() };
        let domain = output_hooks::Domain {
            failure: output_hooks::Failure::Unavailable,
            observation: &OBSERVATION,
            base: &BASE,
            originals: &ORIGINAL,
            installed: Some(&INSTALLED),
            unhooked: &UNHOOKED,
        };
        Self {
            shared: ManuallyDrop::new(unsafe {
                output_hooks::Hooks::new(
                    base,
                    SITES.map(output_hooks::Site::from),
                    [
                        speed_entry as *const () as usize,
                        railway_advance as *const () as usize,
                        railway_progress as *const () as usize,
                        building_complete_entry as *const () as usize,
                        railway_complete_entry as *const () as usize,
                        linked_complete_entry as *const () as usize,
                        building_reset as *const () as usize,
                    ],
                    domain,
                    bind_returns(base),
                )
            }),
        }
    }
    pub fn set_enabled(&mut self, enabled: bool) -> Result<bool, &'static str> {
        self.shared.set_enabled(enabled)
    }
    pub fn executable_ranges(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.shared.executable_ranges()
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        if active() != 0 {
            return;
        }
        unsafe { ManuallyDrop::drop(&mut self.shared) };
        LOG.store(ptr::null_mut(), Ordering::SeqCst);
        OBSERVATION.capacity.store(0, Ordering::Release);
        let mut swap = LOG_SWAP
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *swap = LogSwap::default();
        SPILL.release();
    }
}

fn original(site: usize) -> usize {
    ORIGINAL[site].load(Ordering::Acquire)
}

unsafe extern "system-unwind" fn building_reset(line: usize) {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::ConstructionIc);
    let _call = OBSERVATION.enter();
    observe_count_reset(line);
    let original: unsafe extern "system-unwind" fn(usize) =
        unsafe { std::mem::transmute(original(6)) };
    timing.original(|| unsafe { original(line) });
}

#[unsafe(naked)]
unsafe extern "system" fn speed_entry() {
    core::arch::naked_asm!("mov r8, qword ptr [rsp]", "jmp {body}", body = sym speed);
}

#[unsafe(naked)]
unsafe extern "system" fn building_complete_entry() {
    core::arch::naked_asm!("mov rdx, qword ptr [rsp]", "jmp {body}", body = sym building_complete);
}
#[unsafe(naked)]
unsafe extern "system" fn railway_complete_entry() {
    core::arch::naked_asm!("mov rdx, qword ptr [rsp]", "jmp {body}", body = sym railway_complete);
}

unsafe extern "system" fn building_complete(line: usize, caller: usize) -> u8 {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::ConstructionIc);
    let _call = OBSERVATION.enter();
    let original: unsafe extern "system" fn(usize) -> u8 =
        unsafe { std::mem::transmute(original(3)) };
    let result = timing.original(|| unsafe { original(line) });
    observe_advance(line, caller);
    observe_completion(line, caller, result, false);
    result
}
unsafe extern "system" fn railway_complete(line: usize, caller: usize) -> u8 {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::ConstructionIc);
    let _call = OBSERVATION.enter();
    let original: unsafe extern "system" fn(usize) -> u8 =
        unsafe { std::mem::transmute(original(4)) };
    let result = timing.original(|| unsafe { original(line) });
    observe_completion(line, caller, result, true);
    result
}

#[unsafe(naked)]
unsafe extern "system" fn linked_complete_entry() {
    core::arch::naked_asm!("mov r8, qword ptr [rsp]", "jmp {body}", body = sym linked_complete);
}
unsafe extern "system" fn linked_complete(status: usize, line: usize, caller: usize) {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::ConstructionIc);
    let _call = OBSERVATION.enter();
    observe_linked_completion(status, line, caller);
    let original: unsafe extern "system" fn(usize, usize) =
        unsafe { std::mem::transmute(original(5)) };
    timing.original(|| unsafe { original(status, line) });
}

unsafe extern "system" fn speed(line: usize, out: usize, caller: usize) -> usize {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::ConstructionIc);
    let _call = OBSERVATION.enter();
    let original: unsafe extern "system" fn(usize, usize) -> usize =
        unsafe { std::mem::transmute(original(0)) };
    let result = timing.original(|| unsafe { original(line, out) });
    observe_building(line, caller);
    result
}

unsafe extern "system" fn railway_advance(line: usize) {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::ConstructionIc);
    let _call = OBSERVATION.enter();
    COUNTERS[2].fetch_add(1, Ordering::Relaxed);
    let outer = RAILWAY_LINE.replace((line, 0));
    let original: unsafe extern "system" fn(usize) = unsafe { std::mem::transmute(original(1)) };
    timing.original(|| unsafe { original(line) });
    RAILWAY_LINE.set(outer);
}

unsafe extern "system" fn railway_progress(
    manager: usize,
    from: u32,
    to: u32,
    amount: i64,
    country: usize,
) -> u8 {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::ConstructionIc);
    let _call = OBSERVATION.enter();
    let original: unsafe extern "system" fn(usize, u32, u32, i64, usize) -> u8 =
        unsafe { std::mem::transmute(original(2)) };
    let completed = timing.original(|| unsafe { original(manager, from, to, amount, country) });
    observe_segment(amount);
    completed
}


