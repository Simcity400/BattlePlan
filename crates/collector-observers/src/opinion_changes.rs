use crate::hook::Hook;
use engine_mutations::{opinion_mutations::MUTATIONS, opinion_mutations::RELATIONS};
use engine_native_memory::Memory;
use engine_native::crelation::status::Mark;
use std::{
    ops::Range,
    ptr,
    sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, AtomicUsize, Ordering},
};

struct Log {
    slots: Box<[(AtomicUsize, AtomicUsize)]>,
}

impl Log {
    fn new(len: usize) -> Option<Box<Self>> {
        debug_assert!(len.is_power_of_two());
        let mut slots = engine_allocation::vec(len).ok()?;
        slots.resize_with(len, || (AtomicUsize::new(0), AtomicUsize::new(0)));
        Some(Box::new(Self {
            slots: slots.into_boxed_slice(),
        }))
    }

    fn len(&self) -> u64 {
        self.slots.len() as u64
    }
}

static LOG: AtomicPtr<Log> = AtomicPtr::new(ptr::null_mut());
static OFFERED: AtomicPtr<Log> = AtomicPtr::new(ptr::null_mut());
static DRAINING: AtomicPtr<Log> = AtomicPtr::new(ptr::null_mut());
static RETIRED: AtomicPtr<Log> = AtomicPtr::new(ptr::null_mut());
static INSTALLS: AtomicU64 = AtomicU64::new(0);
static INSTALLED_LEN: AtomicUsize = AtomicUsize::new(0);
static OFFERED_LEN: AtomicUsize = AtomicUsize::new(0);

fn free(log: *mut Log) {
    if !log.is_null() {
        // SAFETY: each pointer came from Box::into_raw and is owned here.
        drop(unsafe { Box::from_raw(log) });
    }
}

fn installed() -> Option<&'static Log> {
    // SAFETY: a replaced log is freed only after a drain saw no writer
    // running, and the consumer is the only drain. Teardown's `release` frees
    // the installed log only once the hooks are drained and acquisition has
    // stopped, so no borrow from here outlives either.
    unsafe { LOG.load(Ordering::Acquire).as_ref() }
}
#[repr(align(64))]
pub struct Padded<T>(pub T);
impl<T> std::ops::Deref for Padded<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

static CURSOR: Padded<AtomicU64> = Padded(AtomicU64::new(0));
static EPOCH: AtomicU64 = AtomicU64::new(1);
static ENABLED: AtomicBool = AtomicBool::new(false);
static WAR_FORWARD: AtomicBool = AtomicBool::new(false);
static ACTIVE_GATE: collector_primitives::asymmetric::FlightGate =
    collector_primitives::asymmetric::FlightGate::new(0);
const SITES: usize = MUTATIONS.len() + RELATIONS.len();
static ORIGINAL: [AtomicUsize; SITES] = [const { AtomicUsize::new(0) }; SITES];
static EVENTS: crate::hook_timing::CallCounters<{ SITES + 1 }> =
    crate::hook_timing::CallCounters::new();
static UNHOOKED: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
static COUNTS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
static WALKS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];

pub fn active() -> usize {
    ACTIVE_GATE.active()
}

pub fn invalidate() {
    EPOCH.fetch_add(1, Ordering::SeqCst);
}

#[doc = " The opinion a live status holds. The receiver is the status the native"]
#[doc = " writer is about to read and write."]
fn opinion(status: usize) -> i32 {
    let address = status.wrapping_add(engine_native::crelation::status::OPINION);
    unsafe { std::ptr::read_volatile(address as *const i32) }
}

#[doc = " The owning diplomacy of a live status the native writer is writing. Only"]
#[doc = " the status constructor writes it (`engine_native::crelation::status::DIPLOMACY_STATUS`)."]
fn diplomacy(status: usize) -> usize {
    let address = status.wrapping_add(engine_native::crelation::status::DIPLOMACY_STATUS);
    unsafe { std::ptr::read_volatile(address as *const usize) }
}

struct Mutation {
    _guard: collector_primitives::asymmetric::FlightGuard<'static>,
}
impl Mutation {
    #[inline(always)]
    fn enter(site: usize) -> Self {
        let guard = ACTIVE_GATE.enter(false);
        if site != 0 {
            EVENTS.increment(site);
        }
        Self { _guard: guard }
    }

    #[inline(always)]
    fn mark(&self, status: usize, before: i32) {
        if opinion(status) != before {
            self.mark_always(status);
        }
    }

    fn mark_always(&self, status: usize) {
        let index = CURSOR.fetch_add(1, Ordering::AcqRel);
        publish(index, status, diplomacy(status));
    }
}

pub struct Replaced {
    mutation: Mutation,
    status: usize,
}

impl Drop for Replaced {
    fn drop(&mut self) {
        self.mutation.mark_always(self.status);
    }
}

pub fn relation_replaced(status: usize) -> Option<Replaced> {
    if !ENABLED.load(Ordering::SeqCst) {
        return None;
    }
    EVENTS.increment(SITES);
    Some(Replaced {
        mutation: Mutation::enter(0),
        status,
    })
}

pub fn set_war_forward(enabled: bool) {
    WAR_FORWARD.store(enabled, Ordering::SeqCst);
    invalidate();
}

fn publish(index: u64, status: usize, diplomacy: usize) -> bool {
    let Some(log) = installed() else {
        invalidate();
        return true;
    };
    let slot = (index & (log.len() - 1)) as usize;
    let entry = &log.slots[slot];
    entry.1.store(diplomacy, Ordering::Relaxed);
    entry.0.store(status, Ordering::Release);
    let lapped = CURSOR.load(Ordering::Acquire).wrapping_sub(index) > log.len();
    if lapped {
        invalidate();
    }
    lapped
}

pub fn drain(
    consumed: &mut u64,
    output: &mut [Mark],
    required: &mut usize,
) -> Option<(u64, Option<usize>)> {
    let cursor = CURSOR.load(Ordering::SeqCst);
    let epoch = EPOCH.load(Ordering::SeqCst);
    let observing = ENABLED.load(Ordering::SeqCst) && WAR_FORWARD.load(Ordering::SeqCst);
    let settled = !ACTIVE_GATE.any_active();
    let first = std::mem::replace(consumed, cursor);
    let pending = cursor.wrapping_sub(first);
    *required = usize::try_from(pending).unwrap_or(usize::MAX);
    let log = installed();
    if settled {
        install_offered();
    }
    if !observing {
        COUNTS[1].fetch_add(1, Ordering::Relaxed);
        return None;
    }
    let fits = log.map_or(pending == 0, |log| pending <= log.len());
    let marks = if fits {
        if !settled || pending as usize > output.len() {
            None
        } else if !log.is_none_or(|log| {
            copy_marks(log, first, &mut output[..pending as usize], || {
                CURSOR.load(Ordering::SeqCst)
            })
        }) {
            COUNTS[2].fetch_add(1, Ordering::Relaxed);
            None
        } else if EPOCH.load(Ordering::SeqCst) != epoch {
            None
        } else {
            COUNTS[4].fetch_add(pending, Ordering::Relaxed);
            Some(pending as usize)
        }
    } else {
        COUNTS[2].fetch_add(1, Ordering::Relaxed);
        None
    };
    COUNTS[if marks.is_some() { 0 } else { 1 }].fetch_add(1, Ordering::Relaxed);
    Some((epoch, marks))
}

fn install_offered() {
    let previous = DRAINING.swap(ptr::null_mut(), Ordering::SeqCst);
    if !previous.is_null()
        && RETIRED
            .compare_exchange(
                ptr::null_mut(),
                previous,
                Ordering::SeqCst,
                Ordering::SeqCst,
            )
            .is_err()
    {
        DRAINING.store(previous, Ordering::SeqCst);
        return;
    }
    let offered = OFFERED.swap(ptr::null_mut(), Ordering::SeqCst);
    if offered.is_null() {
        return;
    }
    INSTALLED_LEN.store(unsafe { &*offered }.slots.len(), Ordering::SeqCst);
    let replaced = LOG.swap(offered, Ordering::SeqCst);
    DRAINING.store(replaced, Ordering::SeqCst);
    INSTALLS.fetch_add(1, Ordering::Relaxed);
    if ACTIVE_GATE.any_active() {
        invalidate();
    }
}

pub fn offer(marks: usize) {
    let Some(len) = marks
        .checked_add(marks / 4)
        .and_then(|len| len.max(1).checked_next_power_of_two())
    else {
        return;
    };
    if len <= OFFERED_LEN.load(Ordering::SeqCst) {
        return;
    }
    let Some(log) = Log::new(len) else {
        return;
    };
    OFFERED_LEN.store(len, Ordering::SeqCst);
    free(OFFERED.swap(Box::into_raw(log), Ordering::SeqCst));
}

pub fn collect() {
    free(RETIRED.swap(ptr::null_mut(), Ordering::SeqCst));
}

#[doc = " Free every log. No writer or drain may run: the hooks were removed and"]
#[doc = " drained and the acquisition pool has stopped."]
fn release() {
    for log in [&LOG, &OFFERED, &DRAINING, &RETIRED] {
        free(log.swap(ptr::null_mut(), Ordering::SeqCst));
    }
    INSTALLED_LEN.store(0, Ordering::SeqCst);
    OFFERED_LEN.store(0, Ordering::SeqCst);
    invalidate();
}


fn copy_marks(log: &Log, first: u64, output: &mut [Mark], cursor: impl Fn() -> u64) -> bool {
    let mask = log.len() - 1;
    for (offset, mark) in output.iter_mut().enumerate() {
        let slot = ((first + offset as u64) & mask) as usize;
        let entry = &log.slots[slot];
        *mark = Mark {
            status: entry.0.load(Ordering::SeqCst),
            diplomacy: entry.1.load(Ordering::SeqCst),
        };
    }
    cursor().wrapping_sub(first) <= log.len()
}

pub fn cursor() -> u64 {
    CURSOR.load(Ordering::SeqCst)
}

pub fn store_lent() {
    COUNTS[3].fetch_add(1, Ordering::Relaxed);
}

pub fn record(
    counts: engine_native::crelation::status::BaselineCounts,
    previous: &mut engine_native::crelation::status::BaselineCounts,
) {
    let now = [
        counts.full_walks,
        counts.incremental_walks,
        counts.reused_owners,
        counts.marks,
        counts.refused_observations,
        counts.read_owners,
        counts.invalidated_owners,
    ];
    let before = [
        previous.full_walks,
        previous.incremental_walks,
        previous.reused_owners,
        previous.marks,
        previous.refused_observations,
        previous.read_owners,
        previous.invalidated_owners,
    ];
    for ((total, now), before) in WALKS.iter().zip(now).zip(before) {
        total.fetch_add(now.saturating_sub(before), Ordering::Relaxed);
    }
    *previous = counts;
}

pub fn status() -> impl serde::Serialize {
    let counts = COUNTS.each_ref().map(|value| value.load(Ordering::Relaxed));
    let walks = WALKS.each_ref().map(|value| value.load(Ordering::Relaxed));
    let event_counts: [u64; SITES + 1] = std::array::from_fn(|site| EVENTS.total(site));
    let events = crate::status::map(
        MUTATIONS
            .iter()
            .chain(&RELATIONS)
            .map(|site| site.name)
            .chain(["replace_relation_forwarded"])
            .zip(event_counts)
            .skip(1),
    );
    crate::status::status!({
        "configured": cfg!(feature = "opinion_changes"),
        "unhooked": UNHOOKED.get(),
        "war_forward": WAR_FORWARD.load(Ordering::SeqCst),
        "observed_refreshes": counts[0],
        "unobserved_refreshes": counts[1],
        "overflowed_logs": counts[2],
        "store_lent": counts[3],
        "marks": counts[4],
        "log_capacity": INSTALLED_LEN.load(Ordering::Relaxed),
        "log_installs": INSTALLS.load(Ordering::Relaxed),
        "full_walks": walks[0],
        "incremental_walks": walks[1],
        "reused_owners": walks[2],
        "read_marks": walks[3],
        "refused_observations": walks[4],
        "read_owners": walks[5],
        "invalidated_owners": walks[6],
        "events": events,
        "scope": "cumulative since attach; each hour reads one owner slice and every owner a drained mark names (every owner when the marks are not handed over: overflowed_logs counts a log too small for the hour's marks, which offers a larger one); an incremental walk replays each selected owner whose country, diplomacy and matrix are unchanged and reads only the statuses a writer changed since its last read, and reads an invalid owner in full (read_owners); events count calls except recompute_opinion, whose changes are the marks"
    })
}

pub struct Hooks {
    hooks: Vec<Hook>,
}
impl Hooks {
    /// The runtime's build gate admitted this family before construction.
    /// Never fails: without every hook, refreshes read every status.
    ///
    /// # Safety
    /// The memory source and base must identify the authenticated executable in
    /// this process. The caller owns this family exclusively and must restore
    /// its hooks and quiesce native calls before releasing code or unloading.
    pub unsafe fn new(_memory: &impl Memory, base: usize) -> Result<Self, &'static str> {
        let hooks = if cfg!(feature = "opinion_changes") {
            unsafe { Self::install(base) }.unwrap_or_else(|reason| {
                crate::hook::installation::refused(
                    crate::hook::installation::Kind::Construction,
                    None,
                    reason,
                );
                let _ = UNHOOKED.set(reason);
                Vec::new()
            })
        } else {
            Vec::new()
        };
        Ok(Self { hooks })
    }

    /// # Safety
    /// `base` identifies the authenticated executable in this process. The caller owns these sites
    /// exclusively and restores the hooks and quiesces native calls before releasing code or unloading.
    unsafe fn install(base: usize) -> Result<Vec<Hook>, &'static str> {
        let callbacks: [usize; SITES] = [
            recompute_opinion as *const () as usize,
            reset as *const () as usize,
            load_token as *const () as usize,
            construct as *const () as usize,
            air_relation as *const () as usize,
            attache_relation as *const () as usize,
            boost_party_relation as *const () as usize,
            subject_relation as *const () as usize,
            docking_relation as *const () as usize,
            embargo_relation as *const () as usize,
            equipment_purchase_relation as *const () as usize,
            guarantee_relation as *const () as usize,
            improve_relation as *const () as usize,
            lend_lease_relation as *const () as usize,
            licence_relation as *const () as usize,
            market_access_relation as *const () as usize,
            military_access_relation as *const () as usize,
            blockade_relation as *const () as usize,
            non_aggression_relation as *const () as usize,
        ];
        let sites = || MUTATIONS.iter().chain(&RELATIONS);
        for site in sites() {
            crate::located(base, site.rva)?;
        }
        let mut hooks = Vec::new();
        for (index, site) in sites().enumerate() {
            let code = engine_sites::hook(base, site.rva)?;
            let hook = unsafe { Hook::new(code.address, callbacks[index], code.sentinel::<16>()?) }
                .map_err(|_| "native hook construction failed")?;
            ORIGINAL[index].store(hook.trampoline(), Ordering::Release);
            hooks.push(hook);
        }
        Ok(hooks)
    }

    pub fn set_enabled(&mut self, enabled: bool) -> Result<bool, &'static str> {
        if !enabled {
            crate::occupation_changes::forwarder(
                crate::occupation_changes::Forwarder::Relations,
                false,
            );
            ENABLED.store(false, Ordering::SeqCst);
            crate::war_changes::forwarder(crate::war_changes::Forwarder::Opinions, false);
            crate::country_input_changes::forwarder(
                crate::country_input_changes::Forwarder::Opinions,
                false,
            );
        }
        if !Hook::set_family_enabled_shared_prepared(&mut self.hooks, enabled, invalidate)
            .map_err(|_| "native hook state change failed")?
        {
            return Ok(false);
        }
        ENABLED.store(enabled && !self.hooks.is_empty(), Ordering::SeqCst);
        crate::war_changes::forwarder(
            crate::war_changes::Forwarder::Opinions,
            enabled && !self.hooks.is_empty(),
        );
        crate::country_input_changes::forwarder(
            crate::country_input_changes::Forwarder::Opinions,
            enabled && !self.hooks.is_empty(),
        );
        crate::occupation_changes::forwarder(
            crate::occupation_changes::Forwarder::Relations,
            enabled && !self.hooks.is_empty(),
        );
        Ok(true)
    }

    pub fn executable_ranges(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.hooks.iter().flat_map(Hook::executable_ranges)
    }
}
impl Drop for Hooks {
    fn drop(&mut self) {
        release();
    }
}

fn original(site: usize) -> usize {
    ORIGINAL[site].load(Ordering::Acquire)
}

std::thread_local! {
    static IN_STATUS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

struct InStatus(usize);
impl InStatus {
    #[inline(always)]
    fn enter(status: usize) -> Self {
        Self(IN_STATUS.replace(status))
    }
}
impl Drop for InStatus {
    #[inline(always)]
    fn drop(&mut self) {
        IN_STATUS.set(self.0);
    }
}

unsafe extern "system" fn recompute_opinion(status: usize) {
    let original: unsafe extern "system" fn(usize) = unsafe { std::mem::transmute(original(0)) };
    if IN_STATUS.get() == status && status != 0 {
        unsafe { original(status) };
        return;
    }
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::OpinionChanges);
    let mutation = Mutation::enter(0);
    let before = opinion(status);
    timing.original(|| unsafe { original(status) });
    mutation.mark(status, before);
}

unsafe extern "system" fn reset(status: usize, first: usize, second: usize, value: usize) {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::OpinionChanges);
    let _occupation = crate::occupation_changes::changed(status);
    let mutation = Mutation::enter(1);
    let _in_status = InStatus::enter(status);
    let _wars = crate::war_changes::forwarded(crate::war_changes::Site::StatusReset);
    let _participation =
        crate::war_changes::participation_change(crate::war_changes::Site::StatusReset, status, 0);
    let _inputs = crate::country_input_changes::forwarded(
        crate::country_input_changes::Forward::RelationReset,
        status,
        0,
    );
    let original: unsafe extern "system" fn(usize, usize, usize, usize) =
        unsafe { std::mem::transmute(original(1)) };
    timing.original(|| unsafe { original(status, first, second, value) });
    mutation.mark_always(status);
}

macro_rules! relation {
    ($name:ident, $index:expr) => {
        unsafe extern "system" fn $name(status: usize, relation: usize, slot: usize) {
            let timing = crate::hook_timing::enter(crate::hook_timing::Family::OpinionChanges);
            let site = MUTATIONS.len() + $index;
            let mutation = Mutation::enter(site);
            let _in_status = InStatus::enter(status);
            let _wars = crate::war_changes::forwarded(crate::war_changes::Site::RelationSlot);
            let _participation = crate::war_changes::participation_change(
                crate::war_changes::Site::RelationSlot,
                status,
                0,
            );
            let _inputs = crate::country_input_changes::forwarded(
                crate::country_input_changes::Forward::RelationSlot,
                status,
                0,
            );
            let original: unsafe extern "system" fn(usize, usize, usize) =
                unsafe { std::mem::transmute(original(site)) };
            timing.original(|| unsafe { original(status, relation, slot) });
            mutation.mark_always(status);
        }
    };
}
relation!(air_relation, 0);
relation!(attache_relation, 1);
relation!(boost_party_relation, 2);
relation!(subject_relation, 3);
relation!(docking_relation, 4);
relation!(embargo_relation, 5);
relation!(equipment_purchase_relation, 6);
relation!(guarantee_relation, 7);
relation!(improve_relation, 8);
relation!(lend_lease_relation, 9);
relation!(licence_relation, 10);
relation!(market_access_relation, 11);
relation!(military_access_relation, 12);
relation!(blockade_relation, 13);
relation!(non_aggression_relation, 14);

unsafe extern "system" fn load_token(status: usize, reader: usize, token: i32) {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::OpinionChanges);
    let _mutation = Mutation::enter(2);
    let _wars = crate::war_changes::forwarded(crate::war_changes::Site::StatusLoad);
    let _participation =
        crate::war_changes::participation_change(crate::war_changes::Site::StatusLoad, status, 0);
    let original: unsafe extern "system" fn(usize, usize, i32) =
        unsafe { std::mem::transmute(original(2)) };
    timing.original(|| unsafe { original(status, reader, token) });
    invalidate();
}

unsafe extern "system" fn construct(storage: usize, diplomacy: usize, target: usize) -> usize {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::OpinionChanges);
    let _mutation = Mutation::enter(3);
    let _wars = crate::war_changes::forwarded(crate::war_changes::Site::StatusConstruct);
    let _participation = crate::war_changes::participation_change(
        crate::war_changes::Site::StatusConstruct,
        storage,
        diplomacy,
    );
    invalidate();
    let original: unsafe extern "system" fn(usize, usize, usize) -> usize =
        unsafe { std::mem::transmute(original(3)) };
    let result = timing.original(|| unsafe { original(storage, diplomacy, target) });
    invalidate();
    result
}


