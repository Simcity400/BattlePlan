
pub use crate::event_feed_history::Fact;
pub mod decisions;

use crate::{
    event_feed_history::{DetachLosses, ScriptFact, Snapshot, Store, Ticket},
    hook::{Hook, Tap, TapSafety},
};
use engine_events::event_feed_sites as native;
use engine_native_memory::Memory;
use std::{
    cell::UnsafeCell,
    mem::{ManuallyDrop, MaybeUninit, size_of},
    ops::Range,
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering},
    },
};
use windows_sys::Win32::System::Threading::{WaitOnAddress, WakeByAddressAll};

const RETAIN: usize = 1 << 63;
const BEFORE_FAULT: u32 = 1;
const RETURNED_FAULT: u32 = 2;
const NATIVE_ESCAPE: u32 = 4;
const OWNERSHIP_FAULT: u32 = 8;

static FLIGHT: AtomicUsize = AtomicUsize::new(0);
static FAULT: AtomicU32 = AtomicU32::new(0);
static SHARED: AtomicPtr<Owner> = AtomicPtr::new(ptr::null_mut());
static TARGETS: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];
struct Ledger {
    owner: u64,
    cells: Vec<crate::event_feed_history::Receipt>,
}
static LEDGER: Mutex<Ledger> = Mutex::new(Ledger {
    owner: 0,
    cells: Vec::new(),
});
static OWNERS: AtomicU64 = AtomicU64::new(1);
fn ledger(owner: &Owner) -> std::sync::MutexGuard<'static, Ledger> {
    let mut ledger = LEDGER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if ledger.owner != owner.serial {
        ledger.cells.clear();
        ledger.owner = owner.serial;
    }
    ledger
}
static DEMAND: AtomicUsize = AtomicUsize::new(0);
static CAPACITY: AtomicUsize = AtomicUsize::new(0);
static DECISION_DEMAND: AtomicUsize = AtomicUsize::new(0);
static DECISION_CAPACITY: AtomicUsize = AtomicUsize::new(0);
static DECISION_OWNER_DEMAND: AtomicUsize = AtomicUsize::new(0);
static DECISION_OWNER_CAPACITY: AtomicUsize = AtomicUsize::new(0);
static WITNESS_DEMAND: AtomicUsize = AtomicUsize::new(0);
static WITNESS_CAPACITY: AtomicUsize = AtomicUsize::new(0);
static SCRIPT_TOKEN_DEMAND: AtomicUsize = AtomicUsize::new(0);
static SCRIPT_SCOPE_DEMAND: AtomicUsize = AtomicUsize::new(0);
static SCRIPT_GRAPH_DEMAND: AtomicUsize = AtomicUsize::new(0);
static SCRIPT_CAPACITY: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];
static SPARE: Mutex<Option<Store>> = Mutex::new(None);
static RETIRED: Mutex<Option<Store>> = Mutex::new(None);

#[inline]
fn raise_relaxed(slot: &AtomicUsize, value: usize) {
    if value > slot.load(Ordering::Relaxed) {
        slot.fetch_max(value, Ordering::Relaxed);
    }
}

fn script_demands(store: &Store) {
    raise_relaxed(&DEMAND, store.entry_capacity_demand());
    raise_relaxed(&DECISION_DEMAND, store.decision_capacity_demand());
    raise_relaxed(&DECISION_OWNER_DEMAND, store.decision_owner_demand());
    raise_relaxed(&WITNESS_DEMAND, store.staged_demand());
    raise_relaxed(&SCRIPT_TOKEN_DEMAND, store.token_demand);
    raise_relaxed(&SCRIPT_SCOPE_DEMAND, store.scope_demand);
    raise_relaxed(&SCRIPT_GRAPH_DEMAND, store.graph_demand);
}
fn script_capacities(store: &Store) {
    CAPACITY.store(store.capacity(), Ordering::Release);
    DECISION_CAPACITY.store(store.decision_capacity(), Ordering::Release);
    DECISION_OWNER_CAPACITY.store(store.decision_owner_capacity(), Ordering::Release);
    WITNESS_CAPACITY.store(store.witness_capacity(), Ordering::Release);
    for (capacity, value) in SCRIPT_CAPACITY.iter().zip(store.script_capacity()) {
        capacity.store(value, Ordering::Release);
    }
}

#[derive(Clone, Copy)]
pub struct DelayedCensus {
    base: usize,
    state: usize,
    hour: i32,
    generation: u64,
    epoch: u64,
}

pub fn recovery_pending() -> bool {
    crate::event_feed_history::RECOVERY.load(Ordering::Acquire)
        > crate::event_feed_history::RECOVERED.load(Ordering::Acquire)
}

pub fn begin_delayed_census(
    base: usize,
    state: usize,
    hour: i32,
    full: bool,
) -> Option<DelayedCensus> {
    if full {
        crate::event_feed_history::recovery_needed();
    }
    let owner = unsafe { SHARED.load(Ordering::SeqCst).as_ref() }?;
    owner
        .worker(Role::Census, |store| {
            if retained() || !owner.armed.load(Ordering::SeqCst) {
                return None;
            }
            let generation = crate::world_lifetime::token()?;
            if owner.base != base {
                store.reject("delayed-event census world certificate unavailable");
                return None;
            }
            let epoch = store.begin_recovery(generation, state)?;
            Some(DelayedCensus {
                base,
                state,
                hour,
                generation,
                epoch,
            })
        })
        .ok()
        .flatten()
}
pub use crate::event_feed_history::recovery::PreparedOwner;

pub fn delayed_country_work(
    memory: &impl Memory,
    context: DelayedCensus,
    country: engine_native_memory::country_identity::Country,
) -> Option<[bool; 2]> {
    let owner = unsafe { SHARED.load(Ordering::SeqCst).as_ref() }?;
    let work = owner.worker(Role::Census, |store| {
        if retained()
            || !owner.armed.load(Ordering::SeqCst)
            || owner.base != context.base
            || crate::world_lifetime::token() != Some(context.generation)
        {
            return [false; 2];
        }
        let work = store.owner_work(
            memory,
            context.base,
            context.generation,
            context.state,
            context.hour,
            country,
        );
        script_demands(store);
        script_capacities(store);
        work
    });
    let Ok(work) = work else {
        return None;
    };
    work.into_iter().any(|work| work).then_some(work)
}

pub type PreparedRegistries = [Option<Result<PreparedOwner, &'static str>>; 2];

const DELAYED_REGISTRIES: [crate::event_feed_history::OwnerRegistry; 2] = [
    crate::event_feed_history::OwnerRegistry::Decisions,
    crate::event_feed_history::OwnerRegistry::Delayed,
];

pub fn read_delayed_country(
    memory: &impl Memory,
    context: DelayedCensus,
    country: engine_native_memory::country_identity::Country,
    work: [bool; 2],
) -> PreparedRegistries {
    let mut out: PreparedRegistries = [None, None];
    for registry in DELAYED_REGISTRIES {
        let slot = registry as usize;
        if !work[slot] {
            continue;
        }
        let mut selected = [false; 2];
        selected[slot] = true;
        out[slot] = Some(crate::event_feed_history::recovery::PreparedOwner::read(
            memory,
            context.base,
            context.generation,
            context.state,
            context.hour,
            country,
            selected,
        ));
    }
    out
}

fn publish_delayed_registry(
    memory: &impl Memory,
    context: DelayedCensus,
    country: engine_native_memory::country_identity::Country,
    work: [bool; 2],
    prepared: Result<PreparedOwner, &'static str>,
) {
    let Some(owner) = (unsafe { SHARED.load(Ordering::SeqCst).as_ref() }) else {
        return;
    };
    let Ok(mut prepared) = prepared else {
        let _ = owner.worker(Role::Census, |store| {
            if retained()
                || !owner.armed.load(Ordering::SeqCst)
                || crate::world_lifetime::token() != Some(context.generation)
            {
                return;
            }
            store.refuse_owner_preparation(
                memory,
                context.base,
                context.generation,
                context.hour,
                country,
                work,
            );
            script_demands(store);
        });
        return;
    };
    let published = owner.worker(Role::Census, |store| {
        if retained()
            || !owner.armed.load(Ordering::SeqCst)
            || crate::world_lifetime::token() != Some(context.generation)
        {
            return true;
        }
        let fits = store.prepare_owner_demand_fits(&prepared);
        script_demands(store);
        if !fits {
            return false;
        }
        if let Err(reason) = store.publish_owner(
            memory,
            context.base,
            context.generation,
            context.hour,
            &mut prepared,
        ) {
            store.reject(reason);
        }
        script_demands(store);
        script_capacities(store);
        true
    });
    if matches!(published, Ok(true)) {
        return;
    }
    presize(0);
    let _ = owner.worker(Role::Census, |store| {
        if retained()
            || !owner.armed.load(Ordering::SeqCst)
            || crate::world_lifetime::token() != Some(context.generation)
        {
            return;
        }
        install_offered(store);
        if let Err(reason) = store.publish_owner(
            memory,
            context.base,
            context.generation,
            context.hour,
            &mut prepared,
        ) {
            store.reject(reason);
        }
        script_demands(store);
        script_capacities(store);
    });
}

pub fn publish_delayed_country(
    memory: &impl Memory,
    context: DelayedCensus,
    country: engine_native_memory::country_identity::Country,
    mut prepared: PreparedRegistries,
) {
    for registry in DELAYED_REGISTRIES {
        let slot = registry as usize;
        let Some(result) = prepared[slot].take() else {
            continue;
        };
        let mut selected = [false; 2];
        selected[slot] = true;
        publish_delayed_registry(memory, context, country, selected, result);
    }
}

pub fn publish_delayed_batch(
    memory: &impl Memory,
    context: DelayedCensus,
    items: &mut [(
        engine_native_memory::country_identity::Country,
        PreparedRegistries,
    )],
) {
    let Some(owner) = (unsafe { SHARED.load(Ordering::SeqCst).as_ref() }) else {
        return;
    };
    if items.is_empty() {
        return;
    }
    let total_steps = items.len() * DELAYED_REGISTRIES.len();
    let mut step = 0_usize;
    while step < total_steps {
        let progressed = owner.worker(Role::Census, |store| {
            if retained()
                || !owner.armed.load(Ordering::SeqCst)
                || crate::world_lifetime::token() != Some(context.generation)
            {
                return (total_steps, false);
            }
            install_offered(store);
            let mut cursor = step;
            while cursor < total_steps {
                let (country, ref mut prepared) = items[cursor / 2];
                let slot = DELAYED_REGISTRIES[cursor % 2] as usize;
                let Some(ref mut result) = prepared[slot] else {
                    cursor += 1;
                    continue;
                };
                let mut selected = [false; 2];
                selected[slot] = true;
                match result {
                    Err(_) => {
                        store.refuse_owner_preparation(
                            memory,
                            context.base,
                            context.generation,
                            context.hour,
                            country,
                            selected,
                        );
                        script_demands(store);
                        cursor += 1;
                    }
                    Ok(plan) => {
                        if !store.prepare_owner_demand_fits(plan) {
                            for rest_step in (cursor + 1)..total_steps {
                                let rest_slot = DELAYED_REGISTRIES[rest_step % 2] as usize;
                                if let Some(Ok(rest_plan)) = &items[rest_step / 2].1[rest_slot] {
                                    store.prepare_owner_demand(rest_plan);
                                }
                            }
                            script_demands(store);
                            return (cursor, true);
                        }
                        if let Err(reason) = store.publish_owner(
                            memory,
                            context.base,
                            context.generation,
                            context.hour,
                            plan,
                        ) {
                            store.reject(reason);
                        }
                        cursor += 1;
                    }
                }
            }
            script_demands(store);
            script_capacities(store);
            (cursor, false)
        });
        match progressed {
            Ok((next, true)) => {
                step = next;
                presize(0);
                let slot = DELAYED_REGISTRIES[step % 2] as usize;
                if let Some(Ok(plan)) = &mut items[step / 2].1[slot] {
                    let _ = owner.worker(Role::Census, |store| {
                        if retained()
                            || !owner.armed.load(Ordering::SeqCst)
                            || crate::world_lifetime::token() != Some(context.generation)
                        {
                            return;
                        }
                        install_offered(store);
                        if let Err(reason) = store.publish_owner(
                            memory,
                            context.base,
                            context.generation,
                            context.hour,
                            plan,
                        ) {
                            store.reject(reason);
                        }
                        script_demands(store);
                        script_capacities(store);
                    });
                }
                step += 1;
            }
            Ok((next, false)) => {
                step = next;
            }
            Err(_) => return,
        }
    }
}

pub fn baseline_delayed_country(
    memory: &impl Memory,
    context: DelayedCensus,
    country: engine_native_memory::country_identity::Country,
) {
    let Some(work) = delayed_country_work(memory, context, country) else {
        return;
    };
    let prepared = read_delayed_country(memory, context, country, work);
    publish_delayed_country(memory, context, country, prepared);
}
pub fn finish_delayed_census(context: DelayedCensus, complete: bool) {
    let Some(owner) = (unsafe { SHARED.load(Ordering::SeqCst).as_ref() }) else {
        return;
    };
    let _ = owner.worker(Role::Census, |store| {
        if !retained()
            && owner.armed.load(Ordering::SeqCst)
            && crate::world_lifetime::token() == Some(context.generation)
        {
            store.finish_recovery(context.generation, context.epoch, complete);
        }
    });
}
pub fn scheduled_delayed(country: usize) {
    let Some(owner) = (unsafe { SHARED.load(Ordering::SeqCst).as_ref() }) else {
        return;
    };
    let _ = owner.observe(Role::DelayedWriter, |store| {
        let Some(generation) = observed(owner, store) else {
            return;
        };
        let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
        let result = (|| {
            let world = native::provenance::World::new(&memory, owner.base)?;
            let identity = world.country_object(country)?;
            let array = engine_events::script_event_registry::delayed_array(&memory, country)?;
            let ordinal = array
                .count
                .checked_sub(1)
                .ok_or("delayed-event native append is empty")?;
            let row = engine_events::script_event_registry::delayed_at(
                &memory, owner.base, array, ordinal,
            )?;
            store.delayed_stored(
                &world,
                &memory,
                owner.base,
                generation,
                world.hour()?,
                identity,
                row,
            )
        })();
        if let Err(reason) = result {
            store.reject(reason);
        }
        script_demands(store);
    });
}
pub fn retired_delayed(pointer: usize, pass: Option<(usize, u64)>, visited: bool) {
    let Some(owner) = (unsafe { SHARED.load(Ordering::SeqCst).as_ref() }) else {
        return;
    };
    let role = if pass.is_some() {
        Role::DelayedPass
    } else {
        Role::DelayedWriter
    };
    let _ = owner.observe(role, |store| {
        let Some(generation) = observed(owner, store) else {
            return;
        };
        if pass.is_none() && !store.has_delayed(pointer) {
            return;
        }
        let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
        let result = native::provenance::World::new(&memory, owner.base).and_then(|world| {
            store.delayed_removed(
                &world, &memory, owner.base, generation, pointer, pass, visited,
            )
        });
        if let Err(reason) = result {
            store.reject(reason);
        }
        script_demands(store);
    });
}
pub fn reset_delayed_country(pointer: usize) {
    let Some(owner) = (unsafe { SHARED.load(Ordering::SeqCst).as_ref() }) else {
        return;
    };
    let _ = owner.observe(Role::DelayedWriter, |store| {
        store.invalidate_delayed_country(pointer);
        let Some(generation) = observed(owner, store) else {
            return;
        };
        let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
        let result = (|| {
            let world = native::provenance::World::new(&memory, owner.base)?;
            let mut fact = crate::event_feed_history::registry::marker(
                &world,
                &memory,
                replay_data::event_feed_rows::EventFeedScriptChange::DelayedBaseline,
                None,
            )?;
            fact.target = world.country_object(pointer)?;
            store.script_known(&memory, owner.base, generation, world.hour()?, fact)
        })();
        if let Err(reason) = result {
            store.reject(reason);
        }
        script_demands(store);
    });
}

#[doc = " Snapshot offsets are duplicated only in the matching ASM/header."]
#[doc = " The ticket bytes are opaque to C++; only Rust creates/consumes the ticket."]
#[repr(C)]
struct Frame {
    rsp_before_call: usize,
    rcx: usize,
    rdx: usize,
    r8: usize,
    r9: usize,
    rdi: usize,
    rbp: usize,
    rax: usize,
    r10: usize,
    r11: usize,
    xmm: [[u8; 16]; 6],
    site: u32,
    owned_flight: u32,
    terminal: u32,
    reserved: u32,
    ticket: MaybeUninit<Ticket>,
    generation: u64,
    target: usize,
}
const _: () = {
    assert!(size_of::<usize>() == 8);
    assert!(size_of::<Ticket>() == 16);
    assert!(size_of::<Frame>() == 224);
    assert!(std::mem::offset_of!(Frame, xmm) == 80);
    assert!(std::mem::offset_of!(Frame, ticket) == 192);
    assert!(std::mem::offset_of!(Frame, target) == 216);
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Role {
    WarCall,
    Settlement,
    Provenance,
    Script,
    ScriptInstance,
    PendingRegistration,
    DelayedWriter,
    DelayedPass,
    DecisionWriter,
    Refusal,
    BoundaryPrepare,
    BoundarySeal,
    Census,
    Detach,
    Staging,
}
const ROLES: usize = 15;
impl Role {
    fn held(self) -> u8 {
        self as u8 + 1
    }
    fn holder(busy: u64) -> usize {
        ((busy & HOLDER) as usize).saturating_sub(1).min(ROLES - 1)
    }
}
static DECLINED: [[AtomicU64; ROLES]; ROLES] =
    [const { [const { AtomicU64::new(0) }; ROLES] }; ROLES];
static DECLINED_FOR_WAITING_WORKER: [AtomicU64; ROLES] = [const { AtomicU64::new(0) }; ROLES];
static WORKER_WAITS: [[AtomicU64; ROLES]; ROLES] =
    [const { [const { AtomicU64::new(0) }; ROLES] }; ROLES];
static WORKER_LOST_RACES: [AtomicU64; ROLES] = [const { AtomicU64::new(0) }; ROLES];
static WORKER_REFUSALS: [AtomicU64; ROLES] = [const { AtomicU64::new(0) }; ROLES];
const WORKER_SPINS: u32 = 64;
const WORKER_RETAINED: &str = "Event feed owner retained while the worker waited";

const HOLDER: u64 = 0xff;
const WORKER_WAITING: u64 = 1 << 8;
const CANDIDATE: u64 = 1 << 20;
const CANDIDATE_WAITING: u64 = 1 << 21;

fn candidate_held(word: u64) -> bool {
    word & (HOLDER | CANDIDATE | WORKER_WAITING)
        == (u64::from(Role::DecisionWriter.held()) | CANDIDATE)
}

static WRITER_GATE: collector_primitives::asymmetric::FlightGate =
    collector_primitives::asymmetric::FlightGate::new(0);
#[inline(always)]
pub(crate) fn writer_moved() {
    WRITER_GATE.mark_dirty();
}
pub(crate) fn writer_cut() -> Option<u64> {
    if FLIGHT.load(Ordering::SeqCst) & !RETAIN != 0 {
        return None;
    }
    let e0 = WRITER_GATE.quiet_epoch()?;
    let e1 = crate::script_event_observer::quiet_epoch()?;
    let e2 = crate::war_provenance::quiet_epoch()?;
    if FLIGHT.load(Ordering::SeqCst) & !RETAIN != 0 {
        return None;
    }
    Some(e0.wrapping_add(e1).wrapping_add(e2))
}
pub(crate) fn writer_cut_holds(cut: u64) -> bool {
    writer_cut() == Some(cut)
}

#[derive(Clone, Copy)]
struct DecisionSites {
    singleton: Option<usize>,
    status_vtable: Option<usize>,
    country_vtable: Option<usize>,
    admission_override: Option<usize>,
}

impl DecisionSites {
    fn resolve(base: usize) -> Self {
        Self {
            singleton: engine_sites::at(base, engine_native::cgame_state::SINGLETON_RVA),
            status_vtable: engine_sites::at(base, engine_decisions::cdecision_status::VTABLE_RVA),
            country_vtable: engine_sites::at(base, engine_native::ccountry::VTABLE_RVA),
            admission_override: engine_sites::at(
                base,
                engine_decisions::decision_runtime::ADMISSION_OVERRIDE_RVA,
            ),
        }
    }
}

struct Owner {
    base: usize,
    decision_sites: DecisionSites,
    serial: u64,
    armed: AtomicBool,
    busy: AtomicU64,
    releases: AtomicU64,
    phase: AtomicU64,
    entering: [AtomicU64; 2],
    declines: [AtomicU64; 2],
    taken: [AtomicU64; 2],
    seal_loss_count: AtomicU64,
    seal_loss_publication: AtomicU64,
    staged_epoch: AtomicU64,
    store: UnsafeCell<Store>,
}
const NO_SEAL: u64 = u64::MAX;
unsafe impl Send for Owner {}
unsafe impl Sync for Owner {}

impl Owner {
    fn new(base: usize, store: Store) -> Arc<Self> {
        crate::event_feed_history::decisions::discard_power_updates();
        crate::event_feed_history::decisions::discard_quiet_passes();
        Arc::new(Self {
            base,
            decision_sites: DecisionSites::resolve(base),
            serial: OWNERS.fetch_add(1, Ordering::Relaxed),
            armed: AtomicBool::new(false),
            busy: AtomicU64::new(0),
            releases: AtomicU64::new(0),
            phase: AtomicU64::new(0),
            entering: [const { AtomicU64::new(0) }; 2],
            declines: [const { AtomicU64::new(0) }; 2],
            taken: [const { AtomicU64::new(0) }; 2],
            seal_loss_count: AtomicU64::new(0),
            seal_loss_publication: AtomicU64::new(0),
            staged_epoch: AtomicU64::new(store.staged_epoch()),
            store: UnsafeCell::new(store),
        })
    }

    fn access<T>(
        &self,
        role: Role,
        apply: impl FnOnce(&mut Store) -> T,
    ) -> Result<T, &'static str> {
        self.access_mode(role, apply, true, false)
    }

    fn observe<T>(
        &self,
        role: Role,
        apply: impl FnOnce(&mut Store) -> T,
    ) -> Result<T, &'static str> {
        self.access_mode(
            role,
            |store| {
                if decisions::has_pending_pass() {
                    decisions::flush_pending_passes(self, store);
                }
                apply(store)
            },
            false,
            false,
        )
    }

    fn observe_candidate<T>(&self, apply: impl FnOnce(&mut Store) -> T) -> Result<T, &'static str> {
        self.access_mode(
            Role::DecisionWriter,
            |store| {
                if decisions::has_pending_pass() {
                    decisions::flush_pending_passes(self, store);
                }
                apply(store)
            },
            false,
            true,
        )
    }

    fn wait_candidate(&self, mut word: u64) {
        for _ in 0..WORKER_SPINS {
            if !candidate_held(word) {
                return;
            }
            std::hint::spin_loop();
            word = self.busy.load(Ordering::SeqCst);
        }
        if !candidate_held(word) || retained() {
            return;
        }
        let parked = word | CANDIDATE_WAITING;
        if self
            .busy
            .compare_exchange(word, parked, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        unsafe {
            WaitOnAddress(
                self.busy.as_ptr().cast(),
                (&raw const parked).cast(),
                size_of::<u64>(),
                1,
            )
        };
    }

    fn join_phase(&self, mut phase: u64) -> u64 {
        loop {
            let slot = (phase & 1) as usize;
            self.entering[slot].fetch_add(1, Ordering::SeqCst);
            let now = self.phase.load(Ordering::SeqCst);
            if now == phase {
                return phase;
            }
            self.entering[slot].fetch_sub(1, Ordering::SeqCst);
            phase = now;
        }
    }
    fn leave_phase(&self, slot: usize) {
        self.entering[slot].fetch_sub(1, Ordering::SeqCst);
    }

    fn access_mode<T>(
        &self,
        role: Role,
        apply: impl FnOnce(&mut Store) -> T,
        retain_overlap: bool,
        candidate: bool,
    ) -> Result<T, &'static str> {
        let bits = u64::from(role.held()) | if candidate { CANDIDATE } else { 0 };
        writer_moved();
        if self
            .busy
            .compare_exchange(0, bits, Ordering::SeqCst, Ordering::Relaxed)
            .is_ok()
        {
            return self.held(apply, !retain_overlap, None);
        }
        let (slot, word) = loop {
            writer_moved();
            let phase = self.join_phase(self.phase.load(Ordering::SeqCst));
            let slot = (phase & 1) as usize;
            let entered = self
                .busy
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |word| {
                    (word & HOLDER == 0 && (retain_overlap || word & WORKER_WAITING == 0))
                        .then(|| word | bits)
                });
            let word = match entered {
                Ok(_) => {
                    self.leave_phase(slot);
                    return self.held(apply, !retain_overlap, Some(phase));
                }
                Err(word) => word,
            };
            if !candidate || !candidate_held(word) || retained() {
                break (slot, word);
            }
            self.leave_phase(slot);
            self.wait_candidate(word);
        };
        if word & HOLDER == 0 {
            DECLINED_FOR_WAITING_WORKER[role as usize].fetch_add(1, Ordering::Relaxed);
        } else {
            DECLINED[role as usize][Role::holder(word)].fetch_add(1, Ordering::Relaxed);
        }
        if retain_overlap {
            self.leave_phase(slot);
            fault(OWNERSHIP_FAULT);
            return Err("Event feed store overlap; owner retained");
        }
        let counted =
            self.declines[slot].try_update(Ordering::SeqCst, Ordering::SeqCst, |count| {
                count.checked_add(1)
            });
        self.leave_phase(slot);
        if counted.is_err() {
            fault(OWNERSHIP_FAULT);
            return Err("Event feed declined observation count exhausted; owner retained");
        }
        Err(OBSERVATION_OVERLAP)
    }

    fn worker<T>(
        &self,
        role: Role,
        apply: impl FnOnce(&mut Store) -> T,
    ) -> Result<T, &'static str> {
        self.enter_worker(role)?;
        self.held(apply, true, None)
    }

    fn sealing<T>(
        &self,
        role: Role,
        apply: impl FnOnce(&mut Store) -> (T, Option<u64>),
    ) -> Result<(T, u64), &'static str> {
        self.enter_worker(role)?;
        let (value, publication, old) = self.held(
            |store| {
                let (value, publication) = apply(store);
                let old = (self.phase.fetch_add(1, Ordering::SeqCst) & 1) as usize;
                (value, publication, old)
            },
            true,
            None,
        )?;
        let mut spins = 0;
        while self.entering[old].load(Ordering::SeqCst) != 0 {
            if spins < WORKER_SPINS {
                spins += 1;
                std::hint::spin_loop();
            } else {
                std::thread::yield_now();
            }
        }
        let owned = self.take_declines(old);
        if owned != 0 {
            self.seal_loss_count.store(owned, Ordering::SeqCst);
            self.seal_loss_publication
                .store(publication.unwrap_or(NO_SEAL), Ordering::Release);
        }
        Ok((value, if publication.is_some() { owned } else { 0 }))
    }

    fn enter_worker(&self, role: Role) -> Result<(), &'static str> {
        let mut spins = 0;
        let mut found: Option<u64> = None;
        let mut owed = false;
        loop {
            let releases = self.releases.load(Ordering::SeqCst);
            let word = match self
                .busy
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |word| {
                    (word & HOLDER == 0).then(|| (word & !WORKER_WAITING) | u64::from(role.held()))
                }) {
                Ok(_) => return Ok(()),
                Err(word) => word,
            };
            match found {
                None => {
                    WORKER_WAITS[role as usize][Role::holder(word)].fetch_add(1, Ordering::Relaxed);
                    found = Some(releases);
                }
                Some(seen) if !owed => {
                    if releases != seen {
                        owed = true;
                        self.busy.fetch_or(WORKER_WAITING, Ordering::SeqCst);
                        WORKER_LOST_RACES[role as usize].fetch_add(1, Ordering::Relaxed);
                    }
                }
                Some(_) if word & WORKER_WAITING == 0 => {
                    self.busy.fetch_or(WORKER_WAITING, Ordering::SeqCst);
                }
                Some(_) => {}
            }
            if retained() {
                if owed {
                    self.busy.fetch_and(!WORKER_WAITING, Ordering::SeqCst);
                }
                WORKER_REFUSALS[role as usize].fetch_add(1, Ordering::Relaxed);
                return Err(WORKER_RETAINED);
            }
            if spins < WORKER_SPINS {
                spins += 1;
                std::hint::spin_loop();
            } else {
                std::thread::yield_now();
            }
        }
    }

    fn held<T>(
        &self,
        apply: impl FnOnce(&mut Store) -> T,
        take_missed: bool,
        phase: Option<u64>,
    ) -> Result<T, &'static str> {
        let result = catch_unwind(AssertUnwindSafe(|| {
            let store = unsafe { &mut *self.store.get() };
            let publication = if self.seal_loss_publication.load(Ordering::Relaxed) != 0 {
                self.seal_loss_publication.swap(0, Ordering::Acquire)
            } else {
                0
            };
            if publication != 0 {
                let count = self.seal_loss_count.swap(0, Ordering::SeqCst);
                if publication == NO_SEAL {
                    store.invalidate(OBSERVATION_OVERLAP);
                    store.reject_many(OBSERVATION_OVERLAP, count);
                } else {
                    store.seal_declined(publication, count);
                }
            }
            if take_missed {
                self.take_missed(store, phase);
            }
            if crate::event_feed_history::decisions::power_updates_pending() >= 1024 {
                store.decisions.drain_power_updates();
            }
            if crate::event_feed_history::decisions::quiet_passes_pending() != 0 {
                let mut drained = false;
                let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
                crate::event_feed_history::decisions::drain_quiet_passes(|item| {
                    if item.owner_serial != self.serial {
                        return;
                    }
                    if FAULT.load(Ordering::SeqCst) != 0 || !store.decisions.matches(item.generation) {
                        return;
                    }
                    let generation = item.generation;
                    drained = true;
                    if let Err(reason) = store.decision_pass_quiet_resolved(
                        &memory,
                        self.base,
                        generation,
                        item.country,
                        item.identity,
                        item.hour,
                        item.container,
                        item.ordinal,
                    ) {
                        store.decisions.invalidate();
                        store.reject(reason);
                    }
                });
                if drained {
                    script_demands(store);
                }
            }
            let out = apply(store);
            let staged_epoch = store.staged_epoch();
            if self.staged_epoch.load(Ordering::Relaxed) != staged_epoch {
                self.staged_epoch.store(staged_epoch, Ordering::Release);
            }
            out
        }));
        match result {
            Ok(value) => {
                let next = self.releases.load(Ordering::Relaxed).wrapping_add(1);
                self.releases.store(next, Ordering::Release);
                let held = self
                    .busy
                    .fetch_and(!(HOLDER | CANDIDATE | CANDIDATE_WAITING), Ordering::SeqCst);
                if held & CANDIDATE_WAITING != 0 {
                    // SAFETY: the ownership qword stays live through every
                    // synchronous callback and any enclosing native Flight.
                    unsafe { WakeByAddressAll(self.busy.as_ptr().cast()) };
                }
                Ok(value)
            }
            Err(payload) => {
                fault(OWNERSHIP_FAULT);
                std::mem::forget(payload);
                Err("Event feed callback panic; owner retained")
            }
        }
    }

    fn take_declines(&self, slot: usize) -> u64 {
        let declines = self.declines[slot].load(Ordering::SeqCst);
        if declines <= self.taken[slot].load(Ordering::Relaxed) {
            return 0;
        }
        declines.saturating_sub(self.taken[slot].fetch_max(declines, Ordering::SeqCst))
    }
    fn current(&self) -> usize {
        (self.phase.load(Ordering::SeqCst) & 1) as usize
    }
    fn untaken(&self) -> u64 {
        let slot = self.current();
        self.declines[slot]
            .load(Ordering::SeqCst)
            .saturating_sub(self.taken[slot].load(Ordering::SeqCst))
    }

    fn take_missed(&self, store: &mut Store, phase: Option<u64>) -> bool {
        let current = self.phase.load(Ordering::SeqCst);
        if phase.is_some_and(|phase| phase != current) {
            return false;
        }
        let missed = self.take_declines((current & 1) as usize);
        if missed == 0 {
            return false;
        }
        store.invalidate(OBSERVATION_OVERLAP);
        store.reject_many(OBSERVATION_OVERLAP, missed);
        true
    }

    fn revoke_world(&self) {
        self.armed.store(false, Ordering::SeqCst);
    }
}

pub(crate) fn untaken_declines() -> u64 {
    let lost = unsafe { SHARED.load(Ordering::SeqCst).as_ref() }.map_or(0, Owner::untaken);
    lost
}

pub(crate) const OBSERVATION_OVERLAP: &str =
    "Event feed observation overlapped another acquisition";

fn retained() -> bool {
    FAULT.load(Ordering::SeqCst) != 0 || active() & RETAIN != 0
}

fn fault(code: u32) {
    FAULT.fetch_or(code, Ordering::SeqCst);
    FLIGHT.fetch_or(RETAIN, Ordering::SeqCst);
}

/// # Safety
/// Only the assembly entry stub calls this, through `hoi4_event_before`, on the native thread
/// entering the hooked call, with the frame it owns for that call.
unsafe fn before(frame: &mut Frame) -> Result<bool, &'static str> {
    let Some(owner) = (unsafe { SHARED.load(Ordering::SeqCst).as_ref() }) else {
        fault(BEFORE_FAULT);
        return Err("Event feed owner unavailable");
    };
    owner.observe(Role::WarCall, |store| {
        if frame.owned_flight != 1 || FAULT.load(Ordering::SeqCst) != 0 {
            return Err(store.reject("Event feed native flight unavailable"));
        }
        let generation = crate::world_lifetime::token();
        if !owner.armed.load(Ordering::SeqCst) || generation.is_none() {
            store.invalidate("Event feed world observation unavailable");
            return Err(store.reject("Event feed world observation unavailable"));
        }
        let generation = generation.unwrap();
        let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
        let ticket = match frame.site {
            0 => store.war_before(
                &memory,
                owner.base,
                generation,
                native::WarFrame {
                    rsp_before_call: frame.rsp_before_call,
                    rcx: frame.rcx,
                    rdx: frame.rdx,
                    rdi: frame.rdi,
                },
                crate::war_provenance::inside(),
            ),
            1 => store.annex_before(
                &memory,
                owner.base,
                generation,
                native::AnnexFrame {
                    rbp: frame.rbp,
                    r8: frame.r8,
                    r9: frame.r9 as u64,
                },
                crate::war_provenance::inside(),
            ),
            _ => Err(store.reject("Event feed CALL owner differs")),
        };
        script_demands(store);
        let ticket = ticket?;
        frame.ticket.write(ticket);
        frame.generation = generation;
        frame.terminal = 1;
        Ok(true)
    })?
}

pub fn record(
    observe: impl FnOnce(
        &native::provenance::World<'_, engine_native_memory::memory::LiveMemory>,
        &engine_native_memory::memory::LiveMemory,
        usize,
    ) -> Result<Option<Fact>, &'static str>,
) {
    let Some(owner) = (unsafe { SHARED.load(Ordering::SeqCst).as_ref() }) else {
        return;
    };
    let _ = owner.observe(Role::Provenance, |store| {
        let Some(generation) = observed(owner, store) else {
            return;
        };
        let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
        let fact = native::provenance::World::new(&memory, owner.base).and_then(|world| {
            let hour = world.hour()?;
            Ok(observe(&world, &memory, owner.base)?.map(|fact| (hour, fact)))
        });
        match fact {
            Ok(Some((hour, fact))) => {
                let _ = store.known(generation, hour, fact);
            }
            Ok(None) => {}
            Err(reason) => {
                store.reject(reason);
            }
        }
        script_demands(store);
    });
}

pub fn record_script(
    observe: impl FnOnce(
        &native::provenance::World<'_, engine_native_memory::memory::LiveMemory>,
        &engine_native_memory::memory::LiveMemory,
        usize,
    ) -> Result<Option<ScriptFact>, &'static str>,
) {
    let Some(owner) = (unsafe { SHARED.load(Ordering::SeqCst).as_ref() }) else {
        return;
    };
    let _ = owner.observe(Role::Script, |store| {
        let Some(generation) = observed(owner, store) else {
            return;
        };
        let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
        let fact = native::provenance::World::new(&memory, owner.base).and_then(|world| {
            let hour = world.hour()?;
            Ok(observe(&world, &memory, owner.base)?.map(|fact| (hour, fact)))
        });
        match fact {
            Ok(Some((hour, fact))) => {
                let _ = store.script_known(&memory, owner.base, generation, hour, fact);
            }
            Ok(None) => {}
            Err(reason) => {
                store.reject(reason);
            }
        }
        script_demands(store);
    });
}

pub fn script_instance(frame: usize, instance: u32) {
    if let Some(owner) = unsafe { SHARED.load(Ordering::SeqCst).as_ref() } {
        let _ = owner.observe(Role::ScriptInstance, |store| {
            if let Some(generation) = observed(owner, store) {
                store.script_instance(generation, frame, instance);
            }
        });
    }
}

pub fn script_window(frame: usize, verdict: Option<replay_data::event_feed_rows::WindowVerdict>) {
    if let Some(owner) = unsafe { SHARED.load(Ordering::SeqCst).as_ref() } {
        let _ = owner.observe(Role::ScriptInstance, |store| {
            if let Some(generation) = observed(owner, store) {
                store.script_window(generation, frame, verdict);
            }
        });
    }
}

pub fn registered_script_instance(state: usize, event: usize, scope: usize, instance: u32) {
    if let Some(owner) = unsafe { SHARED.load(Ordering::SeqCst).as_ref() } {
        let _ = owner.observe(Role::PendingRegistration, |store| {
            let Some(generation) = observed(owner, store) else {
                return;
            };
            store.registered_instance(generation, scope, event, instance);
            let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
            let result = (|| {
                let world = native::provenance::World::new(&memory, owner.base)?;
                if world.state_pointer() != state {
                    return Err("pending event registration world differs");
                }
                let row =
                    engine_events::script_event_registry::pending_last(&memory, state, instance)?;
                if row.definition != event {
                    return Err("pending event registered definition differs");
                }
                let fact =
                    crate::event_feed_history::registry::pending(&world, &memory, owner.base, row)?;
                store.script_known(&memory, owner.base, generation, world.hour()?, fact)
            })();
            if let Err(reason) = result {
                store.reject(reason);
            }
            script_demands(store);
        });
    }
}

pub struct WriterFlight(crate::script_event_observer::Flight);
impl WriterFlight {
    pub fn enter() -> Self {
        Self(crate::script_event_observer::Flight::enter())
    }
    pub fn returned(&mut self) {
        self.0.returned();
    }
}

pub fn refuse(reason: &'static str) {
    if let Some(owner) = unsafe { SHARED.load(Ordering::SeqCst).as_ref() } {
        let _ = owner.observe(Role::Refusal, |store| store.reject(reason));
    }
}

pub(crate) fn stage_witness(token: u64, witness: crate::event_feed_history::Witness) {
    if let Some(owner) = unsafe { SHARED.load(Ordering::SeqCst).as_ref() } {
        let _ = owner.observe(Role::Staging, |store| {
            if let Err(reason) = store.stage_witness(token, witness) {
                store.reject(reason);
            }
            script_demands(store);
        });
    }
}
pub(crate) fn staging_epoch() -> Option<u64> {
    let owner = unsafe { SHARED.load(Ordering::Acquire).as_ref() }?;
    Some(owner.staged_epoch.load(Ordering::Acquire))
}
pub(crate) fn take_staged(
    token: u64,
    epoch: Option<u64>,
) -> Result<Option<crate::event_feed_history::Witness>, &'static str> {
    let Some(owner) = (unsafe { SHARED.load(Ordering::SeqCst).as_ref() }) else {
        return Ok(None);
    };
    owner
        .observe(Role::Staging, |store| store.take_staged(token, epoch))
        .unwrap_or(Ok(None))
}

fn observed(owner: &Owner, store: &mut Store) -> Option<u64> {
    if FAULT.load(Ordering::SeqCst) != 0 {
        store.reject("Event feed native flight unavailable");
        return None;
    }
    match crate::world_lifetime::token() {
        Some(generation) if owner.armed.load(Ordering::SeqCst) => Some(generation),
        _ => {
            store.invalidate("Event feed world observation unavailable");
            store.reject("Event feed world observation unavailable");
            None
        }
    }
}

/// # Safety
/// C++ invokes only on this exact original's normal return. It never repeats
/// this callback after Err/panic/SEH, and never guesses an incomplete settlement.
unsafe fn returned(frame: &mut Frame) -> Result<(), &'static str> {
    let Some(owner) = (unsafe { SHARED.load(Ordering::SeqCst).as_ref() }) else {
        fault(RETURNED_FAULT);
        return Err("Event feed terminal owner unavailable");
    };
    if frame.terminal != 1 {
        fault(RETURNED_FAULT);
        return Err("Event feed terminal ownership differs");
    }
    frame.terminal = 2;
    let ticket = unsafe { frame.ticket.assume_init_read() };
    let result = owner.access(Role::Settlement, |store| {
        if FAULT.load(Ordering::SeqCst) != 0 {
            store.uncertain(&ticket, "Event feed world or native lifetime invalidated");
            return Err(crate::event_feed_history::Retained {
                ticket,
                reason: "Event feed world or native lifetime invalidated",
            });
        }
        if !crate::world_lifetime::current(Some(frame.generation)) {
            return store.world_returned(ticket);
        }
        let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
        unsafe { store.normal_returned(ticket, frame.generation, &memory, owner.base) }
    })?;
    match result {
        Ok(()) => {
            frame.terminal = 3;
            Ok(())
        }
        Err(retained) => {
            frame.ticket.write(retained.ticket);
            frame.terminal = 4;
            fault(RETURNED_FAULT);
            Err(retained.reason)
        }
    }
}

#[unsafe(no_mangle)]
unsafe extern "system-unwind" fn hoi4_event_before(frame: *mut Frame) -> u32 {
    let _timing = crate::hook_timing::enter(crate::hook_timing::Family::EventFeed);
    u32::from(unsafe { before(&mut *frame) }.unwrap_or(false))
}
#[unsafe(no_mangle)]
unsafe extern "system-unwind" fn hoi4_event_returned(frame: *mut Frame) {
    let _timing = crate::hook_timing::enter_return(crate::hook_timing::Family::EventFeed);
    let _ = unsafe { returned(&mut *frame) };
}
#[unsafe(no_mangle)]
extern "system" fn hoi4_event_observer_fault() {
    fault(BEFORE_FAULT | RETURNED_FAULT);
}
#[unsafe(no_mangle)]
extern "system" fn hoi4_event_native_escape() {
    fault(NATIVE_ESCAPE);
}

core::arch::global_asm!(
    include_str!("event_feed_entry.asm"),
    flight = sym FLIGHT,
    targets = sym TARGETS,
    guard = sym hoi4_event_native_guard,
);
unsafe extern "system-unwind" {
    fn hoi4_event_native_guard(frame: *mut Frame);
    fn event_war_entry();
    fn event_annex_entry();
    static event_stub_start: u8;
    static event_stub_end: u8;
}

struct Held {
    hooks: Vec<Hook>,
    taps: Vec<Tap>,
    owner: Arc<Owner>,
    restored: bool,
}
pub struct Hooks {
    held: Option<ManuallyDrop<Held>>,
}

impl Hooks {
    /// Build verified, unpublished CALL hooks using the shared patch owner.
    ///
    /// # Safety
    /// The memory source and base must identify the authenticated executable in
    /// this process. The caller owns this family exclusively and must restore
    /// its hooks and quiesce native calls before releasing code or unloading.
    pub unsafe fn new(
        memory: &impl Memory,
        base: usize,
        last_sequence: Option<u64>,
        counts: replay_data::event_feed_rows::EventFeedCounts,
        slots: usize,
        enabled: bool,
    ) -> Result<Self, String> {
        if !enabled {
            return Ok(Self { held: None });
        }
        let mut store = Store::new(last_sequence)?;
        store.restore_counts(counts);
        let capacity = slots.saturating_mul(2).max(1024);
        let script_tokens = slots.saturating_mul(8).max(2048);
        store
            .prepare_capacity(capacity)
            .map_err(|_| "Event feed staging allocation failed")?;
        store
            .prepare_scripts(script_tokens, slots.max(64), slots.max(1))
            .map_err(|_| "Event feed script staging allocation failed")?;
        store
            .prepare_delayed(capacity)
            .map_err(|_| "Event feed delayed-event certificate allocation failed")?;
        store
            .prepare_decisions_sized(capacity, slots.max(256))
            .map_err(|_| "Event feed decision certificate allocation failed")?;
        script_capacities(&store);
        let owner = Owner::new(base, store);
        let range = (&raw const event_stub_start) as usize
            ..(&raw const event_stub_end) as usize;
        let make = |site: native::CallSite, callback| {
            let code = engine_sites::hook(base, site.rva)?;
            unsafe {
                Hook::new_call_with_safety(
                    code.address,
                    callback,
                    code.sentinel::<16>()?,
                    TapSafety {
                        in_flight: &FLIGHT,
                        stub: range.clone(),
                    },
                )
            }
            .map_err(|_| "Event feed CALL construction failed")
        };
        native::war_source_sites(base)?;
        let targets = [
            engine_sites::hook(base, native::WAR.target_rva)?.address,
            engine_sites::hook(base, native::ANNEX.target_rva)?.address,
        ];
        let mut hooks = vec![
            make(native::WAR, event_war_entry as *const () as usize)?,
            make(native::ANNEX, event_annex_entry as *const () as usize)?,
        ];
        hooks.extend(unsafe { crate::war_provenance::hooks(memory, base) }?);
        let (script_hooks, taps) = unsafe { crate::script_event_observer::hooks(memory, base) }?;
        hooks.extend(script_hooks);
        if FLIGHT.load(Ordering::SeqCst) != 0
            || FAULT.load(Ordering::SeqCst) != 0
            || !SHARED.load(Ordering::SeqCst).is_null()
        {
            return Err("Event feed previous owner retained".into());
        }
        TARGETS[0].store(targets[0], Ordering::SeqCst);
        TARGETS[1].store(targets[1], Ordering::SeqCst);
        SHARED.store(Arc::as_ptr(&owner).cast_mut(), Ordering::SeqCst);
        Ok(Self {
            held: Some(ManuallyDrop::new(Held {
                hooks,
                taps,
                owner,
                restored: true,
            })),
        })
    }

    pub fn set_enabled(&mut self, enabled: bool) -> Result<bool, String> {
        let Some(held) = self.held.as_mut() else {
            return Ok(true);
        };
        if !enabled && active() != 0 {
            return Ok(false);
        }
        if !enabled {
            held.owner.revoke_world();
        }
        let Held { hooks, taps, .. } = &mut **held;
        let ready = Hook::set_enabled_iter(
            hooks
                .iter_mut()
                .chain(taps.iter_mut().map(Tap::publication_hook)),
            enabled,
        )
        .map_err(|cause| {
            let label = hooks
                .iter_mut()
                .chain(taps.iter_mut().map(Tap::publication_hook))
                .find_map(|hook| hook.snapshot_failure())
                .unwrap_or("Event feed / action, registry, decision store and pass family");
            crate::script_event_observer::terminal_hook_failure(label, "publication", cause)
        })?;
        if ready {
            held.restored = !enabled;
            held.owner.armed.store(enabled, Ordering::SeqCst);
        }
        Ok(ready)
    }

    pub fn executable_ranges(&self) -> Vec<Range<usize>> {
        let Some(held) = self.held.as_ref() else {
            return Vec::new();
        };
        held.hooks
            .iter()
            .flat_map(Hook::executable_ranges)
            .chain(held.taps.iter().flat_map(Tap::executable_ranges))
            .chain(std::iter::once(
                (&raw const event_stub_start) as usize
                    ..(&raw const event_stub_end) as usize,
            ))
            .collect()
    }

    pub fn release_after_quiet(&mut self) -> Result<DetachLosses, &'static str> {
        let Some(held) = self.held.as_ref() else {
            return Ok(DetachLosses::default());
        };
        let losses = held.detach_losses(active())?;
        *SPARE
            .lock()
            .map_err(|_| "Event feed spare storage retained")? = None;
        *RETIRED
            .lock()
            .map_err(|_| "Event feed retired storage retained")? = None;
        SHARED.store(ptr::null_mut(), Ordering::SeqCst);
        TARGETS[0].store(0, Ordering::SeqCst);
        TARGETS[1].store(0, Ordering::SeqCst);
        let mut held = self.held.take().unwrap();
        drop(unsafe { ManuallyDrop::take(&mut held) });
        Ok(losses)
    }
}

impl Held {
    fn detach_losses(&self, native_flights: usize) -> Result<DetachLosses, &'static str> {
        if !self.restored
            || self.hooks.iter().any(Hook::is_enabled)
            || native_flights != 0
            || self.owner.busy.load(Ordering::SeqCst) & HOLDER != 0
        {
            return Err("Event feed owner has unsettled native ownership");
        }
        self.owner.access(Role::Detach, |store| {
            take_receipts(&self.owner, store);
            store.detach_losses()
        })?
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        let _ = self.release_after_quiet();
    }
}

fn take_receipts(owner: &Owner, store: &mut Store) {
    let mut ledger = ledger(owner);
    store.receipts(&ledger.cells);
    ledger.cells.retain(|(_, outcome)| outcome.is_none());
}

pub fn active() -> usize {
    FLIGHT
        .load(Ordering::SeqCst)
        .saturating_add(crate::war_provenance::active())
        .saturating_add(crate::script_event_observer::active())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Forwarder {
    Politics,
    Territory,
    DelayedPass,
}

static FORWARDERS: [AtomicBool; 3] = [const { AtomicBool::new(false) }; 3];

pub fn forwarder(forwarder: Forwarder, enabled: bool) {
    if matches!(forwarder, Forwarder::Politics) && !enabled {
        decisions::political_balance_lost();
    }
    FORWARDERS[forwarder as usize].store(enabled, Ordering::SeqCst);
}

fn coverage(partial: bool) -> replay_data::event_feed_rows::EventFeedCoverage {
    use replay_data::event_feed_rows::EventFeedCoverage;
    if partial
        || !FORWARDERS
            .iter()
            .all(|enabled| enabled.load(Ordering::SeqCst))
    {
        EventFeedCoverage::Partial
    } else {
        EventFeedCoverage::Complete
    }
}

static WARS: AtomicUsize = AtomicUsize::new(0);

pub fn note_wars(count: usize) {
    WARS.store(count, Ordering::Relaxed);
}

/// # Safety
/// Caller must own the active session's capture, recovery, or publication failure path (or an
/// isolated test fixture) when revoking live event-feed world observation.
pub unsafe fn lost_drain() {
    if let Some(owner) = unsafe { SHARED.load(Ordering::SeqCst).as_ref() } {
        owner.revoke_world();
    }
}

fn input_failure(owner: &Owner) -> Option<&'static str> {
    if retained() {
        Some("Event feed native or callback ownership retained")
    } else if !owner.armed.load(Ordering::SeqCst) {
        Some("Event feed publication lost; interval unavailable")
    } else {
        crate::world_lifetime::unavailable_reason()
    }
}

/// # Safety
/// Caller must run on the admitted hourly observer boundary as the sole consumer preparing the
/// event-feed interval with teardown excluded; a stable absent owner (hooks disabled) is permitted
/// and returns unavailable.
pub unsafe fn prepare_growing(hour: i32) -> Result<(), &'static str> {
    let generation = crate::world_lifetime::generation();
    let owner =
        unsafe { SHARED.load(Ordering::SeqCst).as_ref() }.ok_or("Event feed hooks unavailable")?;
    owner
        .worker(Role::BoundaryPrepare, |store| {
            take_receipts(owner, store);
            install_offered(store);
            let failure = input_failure(owner);
            let boundary = crate::event_feed_history::OwnerBoundary {
                generation,
                read_hour: hour,
                coverage: coverage(false),
                failure,
            };
            let result = if failure.is_none() {
                let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
                store.prepare_boundary(boundary, Some((&memory, owner.base)))
            } else {
                store.prepare_boundary::<engine_native_memory::memory::LiveMemory>(boundary, None)
            };
            if let Err(reason) = result {
                store.invalidate(reason);
            }
            script_capacities(store);
            script_demands(store);
            result
        })
        .and_then(|result| result)
}

fn install_offered(store: &mut Store) {
    if active() == 0
        && let (Ok(mut spare), Ok(mut retired)) = (SPARE.try_lock(), RETIRED.try_lock())
        && retired.is_none()
        && let Some(mut offered) = spare.take()
    {
        store.install_capacity(&mut offered);
        script_capacities(store);
        *retired = Some(offered);
    }
}

/// # Safety
/// Caller must hold hourly capture ownership as the sole consumer sealing the prepared event-feed
/// interval while event-feed storage stays live and teardown is excluded.
pub unsafe fn seal(output: &mut Snapshot, hour: i32, partial: bool) {
    seal_hour(output, hour, partial, || {});
}

fn seal_hour(output: &mut Snapshot, hour: i32, partial: bool, during: impl FnOnce()) {
    let generation = crate::world_lifetime::generation();
    let Some(owner) = (unsafe { SHARED.load(Ordering::SeqCst).as_ref() }) else {
        output.refuse(generation, hour, "Event feed hooks unavailable");
        return;
    };
    let room = match owner.worker(Role::BoundarySeal, |store| {
        (store.seal_demand(), store.receipt_room())
    }) {
        Ok((demand, room)) => {
            if let Ok(demand) = demand {
                let _ = output.reserve_with_headroom(demand);
            }
            room
        }
        Err(reason) => {
            owner.revoke_world();
            output.refuse(generation, hour, reason);
            return;
        }
    };
    let mut spare = room
        .and_then(|room| engine_allocation::vec(room).ok())
        .unwrap_or_default();
    let cell = engine_allocation::reserve(&mut ledger(owner).cells, 1).is_ok();
    let sealed = owner.sealing(Role::BoundarySeal, |store| {
        store.install_receipts(&mut spare);
        let boundary = crate::event_feed_history::OwnerBoundary {
            generation,
            read_hour: hour,
            coverage: coverage(partial),
            failure: input_failure(owner),
        };
        let result = if cell {
            store.seal(output, boundary)
        } else {
            Err(crate::event_feed_history::RECEIPT_STORAGE)
        };
        if let Err(reason) = result {
            store.invalidate(reason);
        }
        during();
        script_capacities(store);
        script_demands(store);
        owner.armed.store(true, Ordering::SeqCst);
        let publication = result.is_ok().then(|| output.publication());
        (result, publication)
    });
    drop(spare);
    match sealed {
        Ok((Ok(()), declined)) => {
            let mut ledger = ledger(owner);
            if ledger.cells.len() < ledger.cells.capacity() {
                ledger.cells.push((output.publication(), None));
            } else {
                fault(OWNERSHIP_FAULT);
            }
            drop(ledger);
            if declined != 0 {
                output.declined_during_seal(declined);
            }
        }
        Ok((Err(reason), _)) => output.refuse(generation, hour, reason),
        Err(reason) => {
            owner.revoke_world();
            output.refuse(generation, hour, reason);
        }
    }
}

/// # Safety
/// Caller must be the originating spool resolving a confirmed publication receipt for this session.
pub unsafe fn accepted(pack: &crate::event_feed_history::Prepared) -> std::io::Result<()> {
    resolve(pack.publication(), true);
    Ok(())
}

/// # Safety
/// Caller must be the originating spool resolving a confirmed publication receipt for this session.
pub unsafe fn accepted_receipt(
    receipt: crate::event_feed_history::PublicationReceipt,
) -> std::io::Result<()> {
    resolve(receipt.publication(), true);
    Ok(())
}

/// # Safety
/// Caller must be the originating spool or capture recovery path discarding an uncommitted
/// publication receipt for this session.
pub unsafe fn discarded(publication: u64, generation: u64) {
    if publication != 0 {
        crate::event_window_observer::discarded(generation);
    }
    resolve(publication, false);
}

fn resolve(publication: u64, accepted: bool) {
    if publication == 0 {
        return;
    }
    let mut ledger = LEDGER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Ok(index) = ledger
        .cells
        .binary_search_by_key(&publication, |cell| cell.0)
    {
        ledger.cells[index].1.get_or_insert(accepted);
    }
}

pub fn presize(slots: usize) {
    engine_allocation::advisory(|| presize_storage(slots));
}

pub fn drop_retired() -> bool {
    if let Ok(mut retired) = RETIRED.try_lock() {
        retired.take().is_some()
    } else {
        false
    }
}

fn staging_capacity(current: usize, required: usize) -> usize {
    if required <= current {
        return current;
    }
    if required <= 16_384 {
        required.checked_next_power_of_two().unwrap_or(required)
    } else {
        let padded = required.saturating_add(required / 4);
        padded.checked_next_multiple_of(8_192).unwrap_or(padded)
    }
}

fn presize_storage(slots: usize) {
    if active() & RETAIN != 0 {
        return;
    }
    if let Ok(mut retired) = RETIRED.lock() {
        drop(retired.take());
    }
    let capacity = staging_capacity(
        CAPACITY.load(Ordering::Acquire),
        slots
            .saturating_mul(2)
            .saturating_add(crate::territory_changes::state_slots())
            .saturating_add(WARS.load(Ordering::Relaxed))
            .max(1024)
            .max(DEMAND.load(Ordering::Relaxed)),
    );
    let decision_capacity = staging_capacity(
        DECISION_CAPACITY.load(Ordering::Acquire),
        capacity.max(DECISION_DEMAND.load(Ordering::Relaxed)),
    );
    let owner_capacity = staging_capacity(
        DECISION_OWNER_CAPACITY.load(Ordering::Acquire),
        slots
            .max(256)
            .max(DECISION_OWNER_DEMAND.load(Ordering::Relaxed)),
    );
    let script_demand = [
        staging_capacity(
            SCRIPT_CAPACITY[0].load(Ordering::Acquire),
            slots
                .saturating_mul(32)
                .max(8192)
                .max(SCRIPT_TOKEN_DEMAND.load(Ordering::Relaxed)),
        ),
        staging_capacity(
            SCRIPT_CAPACITY[1].load(Ordering::Acquire),
            slots
                .saturating_mul(8)
                .max(1024)
                .max(SCRIPT_SCOPE_DEMAND.load(Ordering::Relaxed)),
        ),
        staging_capacity(
            SCRIPT_CAPACITY[2].load(Ordering::Acquire),
            slots
                .saturating_mul(4)
                .max(512)
                .max(SCRIPT_GRAPH_DEMAND.load(Ordering::Relaxed)),
        ),
    ];
    let witness_raw = WITNESS_DEMAND.load(Ordering::Relaxed);
    let witness_current = WITNESS_CAPACITY.load(Ordering::Acquire);
    let witness_demand = if witness_raw == 0 {
        witness_current
    } else {
        staging_capacity(witness_current, witness_raw.max(1024))
    };
    if capacity <= CAPACITY.load(Ordering::Acquire)
        && decision_capacity <= DECISION_CAPACITY.load(Ordering::Acquire)
        && owner_capacity <= DECISION_OWNER_CAPACITY.load(Ordering::Acquire)
        && witness_demand <= WITNESS_CAPACITY.load(Ordering::Acquire)
        && script_demand
            .iter()
            .zip(&SCRIPT_CAPACITY)
            .all(|(demand, capacity)| *demand <= capacity.load(Ordering::Acquire))
    {
        return;
    }
    if let Ok(mut spare) = SPARE.lock() {
        if spare.as_ref().is_some_and(|store| {
            store.capacity() >= capacity
                && store.decision_capacity() >= decision_capacity
                && store.decision_owner_capacity() >= owner_capacity
                && store.witness_capacity() >= witness_demand
                && store
                    .script_capacity()
                    .into_iter()
                    .zip(script_demand)
                    .all(|(have, need)| have >= need)
        }) {
            return;
        }
        if let Ok(mut store) = Store::new(None)
            && store.prepare_capacity(capacity).is_ok()
            && store.prepare_staged(witness_demand).is_ok()
            && store
                .prepare_scripts(script_demand[0], script_demand[1], script_demand[2])
                .is_ok()
            && store.prepare_delayed(capacity).is_ok()
            && store
                .prepare_decisions_sized(decision_capacity, owner_capacity)
                .is_ok()
        {
            *spare = Some(store);
        }
    }
}
