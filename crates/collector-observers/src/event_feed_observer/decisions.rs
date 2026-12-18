use super::*;
use replay_data::event_feed_rows::decisions::{DecisionChange, Operation};
use std::cell::{Cell, RefCell};

#[derive(Clone, Copy)]
struct CachedStatus {
    state: usize,
    country_ptr: usize,
    owner: native::CountryIdentity,
    canonical_slot: u32,
    countries_data: usize,
    slot_addr: usize,
}

#[derive(Default)]
struct PtrHasher(u64);
impl std::hash::Hasher for PtrHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }
    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.0 = (self.0 ^ (i as u64)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

#[derive(Default)]
struct StatusCache {
    generation: u64,
    base: usize,
    entries: std::collections::HashMap<usize, CachedStatus, std::hash::BuildHasherDefault<PtrHasher>>,
    countries:
        std::collections::HashMap<usize, CachedStatus, std::hash::BuildHasherDefault<PtrHasher>>,
}

#[derive(Clone, Copy)]
struct PendingPass {
    status: usize,
    container: u8,
    ordinal: u32,
    flushed: bool,
    anchor: Option<PassAnchor>,
}

struct PendingPassStack {
    len: usize,
    items: [PendingPass; 8],
}

impl PendingPassStack {
    const fn new() -> Self {
        Self {
            len: 0,
            items: [PendingPass {
                status: 0,
                container: 0,
                ordinal: 0,
                flushed: false,
                anchor: None,
            }; 8],
        }
    }
}

#[derive(Clone, Copy)]
struct HourlyQuietStatus {
    serial: u64,
    generation: u64,
    base: usize,
    status: usize,
    country: usize,
    owner: native::CountryIdentity,
    hour: i32,
}

std::thread_local! {
    static STATUS_CACHE: RefCell<StatusCache> = RefCell::new(StatusCache::default());
    static PENDING_PASS_DEPTH: Cell<usize> = const { Cell::new(0) };
    static PENDING_PASSES: RefCell<PendingPassStack> = const { RefCell::new(PendingPassStack::new()) };
    static HOURLY_QUIET_DEPTH: Cell<usize> = const { Cell::new(0) };
    static HOURLY_QUIET_STATUS: Cell<Option<HourlyQuietStatus>> = const { Cell::new(None) };
}

pub struct HourlyQuietScope {
    prev: Option<HourlyQuietStatus>,
}

#[inline]
pub fn enter_hourly_quiet() -> HourlyQuietScope {
    HOURLY_QUIET_DEPTH.set(HOURLY_QUIET_DEPTH.get() + 1);
    HourlyQuietScope {
        prev: HOURLY_QUIET_STATUS.replace(None),
    }
}

impl Drop for HourlyQuietScope {
    #[inline]
    fn drop(&mut self) {
        HOURLY_QUIET_STATUS.set(self.prev);
        let depth = HOURLY_QUIET_DEPTH.get();
        if depth > 0 {
            HOURLY_QUIET_DEPTH.set(depth - 1);
        }
    }
}

#[inline]
pub(super) fn invalidate_hourly_quiet() {
    if HOURLY_QUIET_DEPTH.get() != 0 {
        HOURLY_QUIET_STATUS.set(None);
    }
}

pub(super) fn resolve_delayed_country(
    serial: u64,
    generation: u64,
    base: usize,
    country: usize,
) -> Option<(engine_events::event_feed_sites::CountryIdentity, i32)> {
    if HOURLY_QUIET_DEPTH.get() != 0
        && let Some(cached) = HOURLY_QUIET_STATUS.get()
        && cached.serial == serial
        && cached.generation == generation
        && cached.base == base
        && cached.country == country
    {
        return Some((cached.owner, cached.hour));
    }
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let cached = STATUS_CACHE.with(|cache| {
        let cache = cache.borrow();
        (cache.generation == generation && cache.base == base)
            .then(|| cache.countries.get(&country).copied())
            .flatten()
    });
    if let Some(cached) = cached
        && let (
            Some(singleton_addr),
            Some(country_vtable_expected),
            Some(hour_addr),
            Some(countries_hdr_addr),
            Some(id_addr),
            Some(target_addr),
        ) = (
            engine_sites::at(base, engine_native::cgame_state::SINGLETON_RVA),
            engine_sites::at(base, engine_native::ccountry::VTABLE_RVA),
            cached
                .state
                .checked_add(engine_native::cgame_state::CURRENT_HOUR),
            cached
                .state
                .checked_add(engine_native::cgame_state::COUNTRIES),
            cached.country_ptr.checked_add(engine_native::ccountry::ID),
            cached
                .country_ptr
                .checked_add(engine_native::ccountry::SURRENDER_TARGET),
        )
    {
        let mut state_bytes = [0_u8; 8];
        let mut countries_hdr_bytes = [0_u8; 16];
        let mut slot_bytes = [0_u8; 8];
        let mut country_vtable_bytes = [0_u8; 8];
        let mut id_bytes = [0_u8; 4];
        let mut target_bytes = [0_u8; 4];
        let mut hour_bytes = [0_u8; 4];
        let all_ok = memory.copy_scattered_prefetched(
            [
                singleton_addr,
                countries_hdr_addr,
                cached.slot_addr,
                cached.country_ptr,
                id_addr,
                target_addr,
                hour_addr,
            ],
            &mut [
                &mut state_bytes[..],
                &mut countries_hdr_bytes[..],
                &mut slot_bytes[..],
                &mut country_vtable_bytes[..],
                &mut id_bytes[..],
                &mut target_bytes[..],
                &mut hour_bytes[..],
            ],
        ) == 7
            && u64::from_le_bytes(state_bytes) == cached.state as u64
            && engine_native_memory::cpdx_array::Array::from_header(countries_hdr_bytes, 8)
                .is_some_and(|arr| {
                    arr.data == cached.countries_data
                        && cached.canonical_slot < arr.count
                        && u64::from_le_bytes(slot_bytes) == cached.country_ptr as u64
                })
            && u64::from_le_bytes(country_vtable_bytes) == country_vtable_expected as u64
            && u32::from_le_bytes(id_bytes) == cached.owner.reference
            && u32::from_le_bytes(target_bytes) == cached.owner.instance;
        if all_ok {
            return Some((cached.owner, i32::from_le_bytes(hour_bytes)));
        }
    }
    None
}

#[inline(always)]
pub(super) fn has_pending_pass() -> bool {
    PENDING_PASS_DEPTH.get() != 0
}

#[cold]
pub(super) fn flush_pending_passes(owner: &Owner, store: &mut Store) {
    invalidate_hourly_quiet();
    let sites = owner.decision_sites;
    let Some(generation) = observed(owner, store) else {
        PENDING_PASSES.with(|stack| {
            let mut stack = stack.borrow_mut();
            let len = stack.len;
            for item in &mut stack.items[..len] {
                item.flushed = true;
            }
        });
        PENDING_PASS_DEPTH.set(0);
        return;
    };
    if !store.decisions.matches(generation) {
        PENDING_PASSES.with(|stack| {
            let mut stack = stack.borrow_mut();
            let len = stack.len;
            for item in &mut stack.items[..len] {
                item.flushed = true;
            }
        });
        PENDING_PASS_DEPTH.set(0);
        return;
    }
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let mut to_flush = [(0_usize, 0_u8, 0_u32, 0_usize); 8];
    let mut count = 0_usize;
    PENDING_PASSES.with(|stack| {
        let mut stack = stack.borrow_mut();
        let len = stack.len;
        for (idx, item) in stack.items[..len].iter_mut().enumerate() {
            if !item.flushed {
                item.flushed = true;
                to_flush[count] = (item.status, item.container, item.ordinal, idx);
                count += 1;
            }
        }
    });
    PENDING_PASS_DEPTH.set(0);
    for &(status, container, ordinal, idx) in &to_flush[..count] {
        match prefetch_status_world(&memory, owner.base, sites, generation, status, false) {
            Ok(sw) => {
                let anchor = PassAnchor {
                    country: sw.country,
                    owner: sw.owner,
                    hour: sw.hour,
                    generation,
                };
                match store.decision_marker_resolved(
                    &memory,
                    owner.base,
                    generation,
                    sw.country,
                    sw.owner,
                    || Ok(sw.hour),
                    None,
                    DecisionChange {
                        operation: Operation::PassBegin,
                        container,
                        ordinal,
                        flags: 0,
                        political_power: None,
                    },
                ) {
                    Ok(()) => {
                        PENDING_PASSES.with(|stack| {
                            let mut stack = stack.borrow_mut();
                            if idx < stack.len {
                                stack.items[idx].anchor = Some(anchor);
                            }
                        });
                    }
                    Err(reason) => {
                        store.decisions.invalidate();
                        store.reject(reason);
                    }
                }
            }
            Err(reason) => {
                store.decisions.invalidate();
                store.reject(reason);
            }
        }
    }
    if count != 0 {
        script_demands(store);
    }
}

pub enum PassGuard {
    Deferred(usize),
    Immediate(Option<PassAnchor>),
}

#[inline]
pub fn pass_begin_deferred(status: usize, container: u8, ordinal: u32) -> PassGuard {
    let pushed = PENDING_PASSES.with(|stack| {
        let mut stack = stack.borrow_mut();
        if stack.len < stack.items.len() {
            let idx = stack.len;
            stack.items[idx] = PendingPass {
                status,
                container,
                ordinal,
                flushed: false,
                anchor: None,
            };
            stack.len = idx + 1;
            Some(idx)
        } else {
            None
        }
    });
    match pushed {
        Some(idx) => {
            PENDING_PASS_DEPTH.set(PENDING_PASS_DEPTH.get() + 1);
            PassGuard::Deferred(idx)
        }
        None => PassGuard::Immediate(pass_begin(status, container, ordinal)),
    }
}

#[inline]
pub fn pass_end_deferred(status: usize, container: u8, ordinal: u32, guard: PassGuard) {
    match guard {
        PassGuard::Deferred(idx) => {
            let popped = PENDING_PASSES.with(|stack| {
                let mut stack = stack.borrow_mut();
                debug_assert_eq!(stack.len, idx + 1);
                let item = stack.items[idx];
                stack.len = idx;
                item
            });
            if !popped.flushed {
                let depth = PENDING_PASS_DEPTH.get();
                if depth > 0 {
                    PENDING_PASS_DEPTH.set(depth - 1);
                }
                pass_quiet(status, container, ordinal);
            } else {
                pass_end(status, container, popped.anchor);
            }
        }
        PassGuard::Immediate(anchor) => pass_end(status, container, anchor),
    }
}

pub fn pass_cancel_deferred(guard: PassGuard) {
    if let PassGuard::Deferred(idx) = guard {
        let flushed = PENDING_PASSES.with(|stack| {
            let mut stack = stack.borrow_mut();
            if stack.len == idx + 1 {
                let flushed = stack.items[idx].flushed;
                stack.len = idx;
                flushed
            } else {
                true
            }
        });
        if !flushed {
            let depth = PENDING_PASS_DEPTH.get();
            if depth > 0 {
                PENDING_PASS_DEPTH.set(depth - 1);
            }
        }
    }
}

fn pass_quiet(status: usize, container: u8, ordinal: u32) {
    let Some(owner) = (unsafe { SHARED.load(Ordering::Acquire).as_ref() }) else {
        return;
    };
    let sites = owner.decision_sites;
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let armed = FAULT.load(Ordering::Relaxed) == 0 && owner.armed.load(Ordering::Acquire);
    let in_hourly = HOURLY_QUIET_DEPTH.get() != 0;
    let prefetched: Option<(u64, usize, native::CountryIdentity, i32)> = armed
        .then(crate::world_lifetime::token)
        .flatten()
        .and_then(|gen_id| {
            if in_hourly
                && let Some(cached) = HOURLY_QUIET_STATUS.get()
                && cached.serial == owner.serial
                && cached.generation == gen_id
                && cached.base == owner.base
                && cached.status == status
            {
                return Some((gen_id, cached.country, cached.owner, cached.hour));
            }
            prefetch_status_world(&memory, owner.base, sites, gen_id, status, false)
                .ok()
                .map(|sw| {
                    if in_hourly {
                        HOURLY_QUIET_STATUS.set(Some(HourlyQuietStatus {
                            serial: owner.serial,
                            generation: gen_id,
                            base: owner.base,
                            status,
                            country: sw.country,
                            owner: sw.owner,
                            hour: sw.hour,
                        }));
                    }
                    (gen_id, sw.country, sw.owner, sw.hour)
                })
        });
    if let Some((gen_id, country, identity, hour)) = prefetched
        && !retained()
        && !has_pending_pass()
        && crate::event_feed_history::decisions::quiet_pending() < 3072
    {
        let busy = owner.busy.load(Ordering::Acquire);
        let holder = busy & HOLDER;
        if (busy & WORKER_WAITING == 0)
            && (holder == 0 || holder == u64::from(Role::DecisionWriter.held()))
        {
            writer_moved();
            if crate::event_feed_history::decisions::enqueue_quiet_pass(
                crate::event_feed_history::decisions::QuietPass {
                    owner_serial: owner.serial,
                    generation: gen_id,
                    country,
                    identity,
                    hour,
                    container,
                    ordinal,
                },
            ) {
                return;
            }
        }
    }
    let _ = owner.observe(Role::DecisionWriter, |store| {
        let Some(generation) = observed(owner, store) else {
            return;
        };
        if !store.decisions.matches(generation) {
            return;
        }
        let resolved = match prefetched {
            Some((gen_id, country, identity, hour)) if gen_id == generation => {
                Ok((country, identity, hour))
            }
            _ => prefetch_status_world(&memory, owner.base, sites, generation, status, false)
                .map(|sw| (sw.country, sw.owner, sw.hour)),
        };
        match resolved.and_then(|(country, identity, hour)| {
            store.decision_pass_quiet_resolved(
                &memory,
                owner.base,
                generation,
                country,
                identity,
                hour,
                container,
                ordinal,
            )
        }) {
            Ok(()) => script_demands(store),
            Err(reason) => {
                store.decisions.invalidate();
                store.reject(reason);
                script_demands(store);
            }
        }
    });
}
fn access_raw(
    candidate: bool,
    observe: impl FnOnce(
        &mut Store,
        &engine_native_memory::memory::LiveMemory,
        usize,
        DecisionSites,
        u64,
    ) -> Result<bool, &'static str>,
) {
    invalidate_hourly_quiet();
    let Some(owner) = (unsafe { SHARED.load(Ordering::Acquire).as_ref() }) else {
        return;
    };
    let sites = owner.decision_sites;
    let publish = |store: &mut Store| {
        let Some(generation) = observed(owner, store) else {
            return;
        };
        if !store.decisions.matches(generation) {
            return;
        }
        let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
        match observe(store, &memory, owner.base, sites, generation) {
            Ok(false) => return,
            Ok(true) => {}
            Err(reason) => {
                store.decisions.invalidate();
                store.reject(reason);
            }
        }
        script_demands(store);
    };
    let _ = if candidate {
        owner.observe_candidate(publish)
    } else {
        owner.observe(Role::DecisionWriter, publish)
    };
}
fn access(
    candidate: bool,
    observe: impl FnOnce(
        &mut Store,
        &native::provenance::World<'_, engine_native_memory::memory::LiveMemory>,
        &engine_native_memory::memory::LiveMemory,
        usize,
        u64,
    ) -> Result<(), &'static str>,
) {
    access_raw(candidate, |store, memory, base, _sites, generation| {
        let world = native::provenance::World::new(memory, base)?;
        observe(store, &world, memory, base, generation)?;
        Ok(true)
    });
}
fn country(memory: &impl Memory, base: usize, status: usize) -> Result<usize, &'static str> {
    let expected = engine_sites::at(base, engine_decisions::cdecision_status::VTABLE_RVA)
        .ok_or("decision writer owner status differs")? as u64;
    let Some(country_addr) = status.checked_add(engine_decisions::cdecision_status::COUNTRY) else {
        if engine_native_memory::read::<u64>(memory, status) != Some(expected) {
            return Err("decision writer owner status differs");
        }
        return Err("decision writer owner unreadable");
    };
    let mut vtable_bytes = [0u8; 8];
    let mut country_bytes = [0u8; 8];
    let copied = memory.copy_scattered(
        [status, country_addr],
        &mut [&mut vtable_bytes[..], &mut country_bytes[..]],
    );
    if copied == 0 || u64::from_le_bytes(vtable_bytes) != expected {
        return Err("decision writer owner status differs");
    }
    if copied < 2 {
        return Err("decision writer owner unreadable");
    }
    Ok(u64::from_le_bytes(country_bytes) as usize)
}
struct StatusWorld<'a, M: Memory> {
    world: native::provenance::World<'a, M>,
    country: usize,
    owner: native::CountryIdentity,
    hour: i32,
    rebuild: Option<(i32, i32)>,
}

fn prefetch_status_world<'a, M: Memory>(
    memory: &'a M,
    base: usize,
    sites: DecisionSites,
    generation: u64,
    status: usize,
    need_rebuild: bool,
) -> Result<StatusWorld<'a, M>, &'static str> {
    if let (
        Some(singleton_addr),
        Some(status_vtable_expected),
        Some(country_vtable_expected),
        Some(country_addr),
    ) = (
        sites.singleton,
        sites.status_vtable,
        sites.country_vtable,
        status.checked_add(engine_decisions::cdecision_status::COUNTRY),
    ) {
        let cached = STATUS_CACHE.with(|cache| {
            let cache = cache.borrow();
            (cache.generation == generation && cache.base == base)
                .then(|| cache.entries.get(&status).copied())
                .flatten()
        });
        if let Some(cached) = cached
            && let (
                Some(hour_addr),
                Some(countries_hdr_addr),
                Some(id_addr),
                Some(target_addr),
                Some(seed_addr),
                Some(override_addr),
            ) = (
                cached
                    .state
                    .checked_add(engine_native::cgame_state::CURRENT_HOUR),
                cached
                    .state
                    .checked_add(engine_native::cgame_state::COUNTRIES),
                cached.country_ptr.checked_add(engine_native::ccountry::ID),
                cached
                    .country_ptr
                    .checked_add(engine_native::ccountry::SURRENDER_TARGET),
                if need_rebuild {
                    cached
                        .state
                        .checked_add(engine_native::cgame_state::CAMPAIGN_SEED)
                } else {
                    Some(0)
                },
                if need_rebuild {
                    sites.admission_override
                } else {
                    Some(0)
                },
            )
        {
            let mut state_bytes = [0_u8; 8];
            let mut status_vtable_bytes = [0_u8; 8];
            let mut status_country_bytes = [0_u8; 8];
            let mut countries_hdr_bytes = [0_u8; 16];
            let mut slot_bytes = [0_u8; 8];
            let mut country_vtable_bytes = [0_u8; 8];
            let mut id_bytes = [0_u8; 4];
            let mut target_bytes = [0_u8; 4];
            let mut hour_bytes = [0_u8; 4];
            let mut seed_bytes = [0_u8; 4];
            let mut ov_bytes = [0_u8; 1];
            let copied = if need_rebuild {
                memory.copy_scattered_prefetched(
                    [
                        singleton_addr,
                        status,
                        country_addr,
                        countries_hdr_addr,
                        cached.slot_addr,
                        cached.country_ptr,
                        id_addr,
                        target_addr,
                        hour_addr,
                        seed_addr,
                        override_addr,
                    ],
                    &mut [
                        &mut state_bytes[..],
                        &mut status_vtable_bytes[..],
                        &mut status_country_bytes[..],
                        &mut countries_hdr_bytes[..],
                        &mut slot_bytes[..],
                        &mut country_vtable_bytes[..],
                        &mut id_bytes[..],
                        &mut target_bytes[..],
                        &mut hour_bytes[..],
                        &mut seed_bytes[..],
                        &mut ov_bytes[..],
                    ],
                ) == 11
            } else {
                memory.copy_scattered_prefetched(
                    [
                        singleton_addr,
                        status,
                        country_addr,
                        countries_hdr_addr,
                        cached.slot_addr,
                        cached.country_ptr,
                        id_addr,
                        target_addr,
                        hour_addr,
                    ],
                    &mut [
                        &mut state_bytes[..],
                        &mut status_vtable_bytes[..],
                        &mut status_country_bytes[..],
                        &mut countries_hdr_bytes[..],
                        &mut slot_bytes[..],
                        &mut country_vtable_bytes[..],
                        &mut id_bytes[..],
                        &mut target_bytes[..],
                        &mut hour_bytes[..],
                    ],
                ) == 9
            };
            let all_ok = copied
                && u64::from_le_bytes(state_bytes) == cached.state as u64
                && u64::from_le_bytes(status_vtable_bytes) == status_vtable_expected as u64
                && u64::from_le_bytes(status_country_bytes) == cached.country_ptr as u64
                && engine_native_memory::cpdx_array::Array::from_header(countries_hdr_bytes, 8)
                    .is_some_and(|arr| {
                        arr.data == cached.countries_data
                            && cached.canonical_slot < arr.count
                            && u64::from_le_bytes(slot_bytes) == cached.country_ptr as u64
                    })
                && u64::from_le_bytes(country_vtable_bytes) == country_vtable_expected as u64
                && u32::from_le_bytes(id_bytes) == cached.owner.reference
                && u32::from_le_bytes(target_bytes) == cached.owner.instance;
            if all_ok {
                let hour = i32::from_le_bytes(hour_bytes);
                let rebuild = need_rebuild
                    .then(|| (i32::from_le_bytes(seed_bytes), i32::from(ov_bytes[0] != 0)));
                let world =
                    native::provenance::World::from_prefetched(memory, base, cached.state, None)?;
                return Ok(StatusWorld {
                    world,
                    country: cached.country_ptr,
                    owner: cached.owner,
                    hour,
                    rebuild,
                });
            }
        }
        let override_addr = if need_rebuild {
            sites.admission_override
        } else {
            Some(0)
        };
        if let Some(override_addr) = override_addr {
            let mut state_bytes = [0_u8; 8];
            let mut status_vtable = [0_u8; 8];
            let mut country_bytes = [0_u8; 8];
            let mut override_byte = [0_u8; 1];
            let copied_ok = if need_rebuild {
                memory.copy_scattered(
                    [singleton_addr, status, country_addr, override_addr],
                    &mut [
                        &mut state_bytes[..],
                        &mut status_vtable[..],
                        &mut country_bytes[..],
                        &mut override_byte[..],
                    ],
                ) == 4
            } else {
                memory.copy_scattered(
                    [singleton_addr, status, country_addr],
                    &mut [
                        &mut state_bytes[..],
                        &mut status_vtable[..],
                        &mut country_bytes[..],
                    ],
                ) == 3
            };
            if copied_ok {
                let state = usize::try_from(u64::from_le_bytes(state_bytes))
                    .map_err(|_| "event feed pointer overflow")?;
                if state == 0 {
                    return Err("event feed game state is null");
                }
                if u64::from_le_bytes(status_vtable) != status_vtable_expected as u64 {
                    return Err("decision writer owner status differs");
                }
                let country_ptr = u64::from_le_bytes(country_bytes) as usize;
                if country_ptr == 0 {
                    return Err("event feed object identity mismatch");
                }
                if let (
                    Some(hour_addr),
                    Some(countries_addr),
                    Some(links_addr),
                    Some(id_addr),
                    Some(target_addr),
                    Some(seed_addr),
                ) = (
                    state.checked_add(engine_native::cgame_state::CURRENT_HOUR),
                    state.checked_add(engine_native::cgame_state::COUNTRIES),
                    state.checked_add(engine_native::cgame_state::COUNTRY_LINKS),
                    country_ptr.checked_add(engine_native::ccountry::ID),
                    country_ptr.checked_add(engine_native::ccountry::SURRENDER_TARGET),
                    if need_rebuild {
                        state.checked_add(engine_native::cgame_state::CAMPAIGN_SEED)
                    } else {
                        Some(0)
                    },
                ) {
                    let mut hour_bytes = [0_u8; 4];
                    let mut countries_bytes = [0_u8; 16];
                    let mut links_bytes = [0_u8; 16];
                    let mut country_vtable = [0_u8; 8];
                    let mut id_bytes = [0_u8; 4];
                    let mut target_bytes = [0_u8; 4];
                    let mut seed_bytes = [0_u8; 4];
                    let copied2_ok = if need_rebuild {
                        memory.copy_scattered(
                            [
                                hour_addr,
                                countries_addr,
                                links_addr,
                                country_ptr,
                                id_addr,
                                target_addr,
                                seed_addr,
                            ],
                            &mut [
                                &mut hour_bytes[..],
                                &mut countries_bytes[..],
                                &mut links_bytes[..],
                                &mut country_vtable[..],
                                &mut id_bytes[..],
                                &mut target_bytes[..],
                                &mut seed_bytes[..],
                            ],
                        ) == 7
                    } else {
                        memory.copy_scattered(
                            [
                                hour_addr,
                                countries_addr,
                                links_addr,
                                country_ptr,
                                id_addr,
                                target_addr,
                            ],
                            &mut [
                                &mut hour_bytes[..],
                                &mut countries_bytes[..],
                                &mut links_bytes[..],
                                &mut country_vtable[..],
                                &mut id_bytes[..],
                                &mut target_bytes[..],
                            ],
                        ) == 6
                    };
                    if copied2_ok {
                        if u64::from_le_bytes(country_vtable) != country_vtable_expected as u64 {
                            return Err("event feed object identity mismatch");
                        }
                        if let (Some(countries_arr), Some(links_arr)) = (
                            engine_native_memory::cpdx_array::Array::from_header(
                                countries_bytes,
                                8,
                            ),
                            engine_native_memory::cpdx_array::Array::from_header(links_bytes, 4),
                        ) {
                            let world = native::provenance::World::from_prefetched(
                                memory,
                                base,
                                state,
                                Some([countries_arr, links_arr]),
                            )?;
                            let reference = u32::from_le_bytes(id_bytes);
                            let instance = u32::from_le_bytes(target_bytes);
                            let (resolved_country, owner) = world.verify_country_identity(
                                country_ptr,
                                reference,
                                instance,
                            )?;
                            if let Some(slot_addr) =
                                countries_arr.element(resolved_country.canonical_slot, 8)
                            {
                                STATUS_CACHE.with(|cache| {
                                    let mut cache = cache.borrow_mut();
                                    if cache.generation != generation || cache.base != base {
                                        cache.entries.clear();
                                        cache.countries.clear();
                                        cache.generation = generation;
                                        cache.base = base;
                                    }
                                    let entry = CachedStatus {
                                        state,
                                        country_ptr,
                                        owner,
                                        canonical_slot: resolved_country.canonical_slot,
                                        countries_data: countries_arr.data,
                                        slot_addr,
                                    };
                                    if cache.entries.len() < 1024
                                        || cache.entries.contains_key(&status)
                                    {
                                        cache.entries.insert(status, entry);
                                    }
                                    if cache.countries.len() < 1024
                                        || cache.countries.contains_key(&country_ptr)
                                    {
                                        cache.countries.insert(country_ptr, entry);
                                    }
                                });
                            }
                            let hour = i32::from_le_bytes(hour_bytes);
                            let rebuild = need_rebuild.then(|| {
                                (
                                    i32::from_le_bytes(seed_bytes),
                                    i32::from(override_byte[0] != 0),
                                )
                            });
                            return Ok(StatusWorld {
                                world,
                                country: country_ptr,
                                owner,
                                hour,
                                rebuild,
                            });
                        }
                    }
                }
            }
        }
    }
    let world = native::provenance::World::new(memory, base)?;
    let country_ptr = country(memory, base, status)?;
    let owner = world.country_object(country_ptr)?;
    let rebuild = if need_rebuild {
        let days = engine_native_memory::read::<i32>(
            memory,
            world.state_pointer() + engine_native::cgame_state::CAMPAIGN_SEED,
        )
        .ok_or("decision rebuild campaign seed unreadable")?;
        let lifecycle = i32::from(
            engine_sites::at(base, engine_decisions::decision_runtime::ADMISSION_OVERRIDE_RVA)
                .and_then(|at| engine_native_memory::read::<u8>(memory, at))
                .ok_or("decision rebuild admission override unreadable")?
                != 0,
        );
        Some((days, lifecycle))
    } else {
        None
    };
    let hour = world.hour()?;
    Ok(StatusWorld {
        world,
        country: country_ptr,
        owner,
        hour,
        rebuild,
    })
}

fn prefetch_country_world<'a, M: Memory>(
    memory: &'a M,
    base: usize,
    sites: DecisionSites,
    generation: u64,
    country_ptr: usize,
) -> Result<StatusWorld<'a, M>, &'static str> {
    if country_ptr == 0 {
        return Err("event feed object identity mismatch");
    }
    if let (
        Some(singleton_addr),
        Some(country_vtable_expected),
        Some(id_addr),
        Some(target_addr),
    ) = (
        sites.singleton,
        sites.country_vtable,
        country_ptr.checked_add(engine_native::ccountry::ID),
        country_ptr.checked_add(engine_native::ccountry::SURRENDER_TARGET),
    ) {
        let cached = STATUS_CACHE.with(|cache| {
            let cache = cache.borrow();
            (cache.generation == generation && cache.base == base)
                .then(|| cache.countries.get(&country_ptr).copied())
                .flatten()
        });
        if let Some(cached) = cached
            && let (Some(hour_addr), Some(countries_hdr_addr)) = (
                cached
                    .state
                    .checked_add(engine_native::cgame_state::CURRENT_HOUR),
                cached
                    .state
                    .checked_add(engine_native::cgame_state::COUNTRIES),
            )
        {
            let mut state_bytes = [0_u8; 8];
            let mut countries_hdr_bytes = [0_u8; 16];
            let mut slot_bytes = [0_u8; 8];
            let mut country_vtable_bytes = [0_u8; 8];
            let mut id_bytes = [0_u8; 4];
            let mut target_bytes = [0_u8; 4];
            let mut hour_bytes = [0_u8; 4];
            let all_ok = memory.copy_scattered_prefetched(
                [
                    singleton_addr,
                    countries_hdr_addr,
                    cached.slot_addr,
                    country_ptr,
                    id_addr,
                    target_addr,
                    hour_addr,
                ],
                &mut [
                    &mut state_bytes[..],
                    &mut countries_hdr_bytes[..],
                    &mut slot_bytes[..],
                    &mut country_vtable_bytes[..],
                    &mut id_bytes[..],
                    &mut target_bytes[..],
                    &mut hour_bytes[..],
                ],
            ) == 7
                && u64::from_le_bytes(state_bytes) == cached.state as u64
                && engine_native_memory::cpdx_array::Array::from_header(countries_hdr_bytes, 8)
                    .is_some_and(|arr| {
                        arr.data == cached.countries_data
                            && cached.canonical_slot < arr.count
                            && u64::from_le_bytes(slot_bytes) == country_ptr as u64
                    })
                && u64::from_le_bytes(country_vtable_bytes) == country_vtable_expected as u64
                && u32::from_le_bytes(id_bytes) == cached.owner.reference
                && u32::from_le_bytes(target_bytes) == cached.owner.instance;
            if all_ok {
                let world = native::provenance::World::from_prefetched(
                    memory,
                    base,
                    cached.state,
                    None,
                )?;
                return Ok(StatusWorld {
                    world,
                    country: country_ptr,
                    owner: cached.owner,
                    hour: i32::from_le_bytes(hour_bytes),
                    rebuild: None,
                });
            }
        }
        let mut state_bytes = [0_u8; 8];
        let mut country_vtable = [0_u8; 8];
        let mut id_bytes = [0_u8; 4];
        let mut target_bytes = [0_u8; 4];
        if memory.copy_scattered(
            [singleton_addr, country_ptr, id_addr, target_addr],
            &mut [
                &mut state_bytes[..],
                &mut country_vtable[..],
                &mut id_bytes[..],
                &mut target_bytes[..],
            ],
        ) == 4
        {
            let state = usize::try_from(u64::from_le_bytes(state_bytes))
                .map_err(|_| "event feed pointer overflow")?;
            if state == 0 {
                return Err("event feed game state is null");
            }
            if u64::from_le_bytes(country_vtable) != country_vtable_expected as u64 {
                return Err("event feed object identity mismatch");
            }
            if let (Some(hour_addr), Some(countries_addr), Some(links_addr)) = (
                state.checked_add(engine_native::cgame_state::CURRENT_HOUR),
                state.checked_add(engine_native::cgame_state::COUNTRIES),
                state.checked_add(engine_native::cgame_state::COUNTRY_LINKS),
            ) {
                let mut hour_bytes = [0_u8; 4];
                let mut countries_bytes = [0_u8; 16];
                let mut links_bytes = [0_u8; 16];
                if memory.copy_scattered(
                    [hour_addr, countries_addr, links_addr],
                    &mut [
                        &mut hour_bytes[..],
                        &mut countries_bytes[..],
                        &mut links_bytes[..],
                    ],
                ) == 3
                    && let (Some(countries_arr), Some(links_arr)) = (
                        engine_native_memory::cpdx_array::Array::from_header(countries_bytes, 8),
                        engine_native_memory::cpdx_array::Array::from_header(links_bytes, 4),
                    )
                {
                    let world = native::provenance::World::from_prefetched(
                        memory,
                        base,
                        state,
                        Some([countries_arr, links_arr]),
                    )?;
                    let reference = u32::from_le_bytes(id_bytes);
                    let instance = u32::from_le_bytes(target_bytes);
                    let (resolved_country, owner) =
                        world.verify_country_identity(country_ptr, reference, instance)?;
                    if let Some(slot_addr) =
                        countries_arr.element(resolved_country.canonical_slot, 8)
                    {
                        STATUS_CACHE.with(|cache| {
                            let mut cache = cache.borrow_mut();
                            if cache.generation != generation || cache.base != base {
                                cache.entries.clear();
                                cache.countries.clear();
                                cache.generation = generation;
                                cache.base = base;
                            }
                            if cache.countries.len() < 1024
                                || cache.countries.contains_key(&country_ptr)
                            {
                                cache.countries.insert(
                                    country_ptr,
                                    CachedStatus {
                                        state,
                                        country_ptr,
                                        owner,
                                        canonical_slot: resolved_country.canonical_slot,
                                        countries_data: countries_arr.data,
                                        slot_addr,
                                    },
                                );
                            }
                        });
                    }
                    let hour = i32::from_le_bytes(hour_bytes);
                    return Ok(StatusWorld {
                        world,
                        country: country_ptr,
                        owner,
                        hour,
                        rebuild: None,
                    });
                }
            }
        }
    }
    let world = native::provenance::World::new(memory, base)?;
    let owner = world.country_object(country_ptr)?;
    let hour = world.hour()?;
    Ok(StatusWorld {
        world,
        country: country_ptr,
        owner,
        hour,
        rebuild: None,
    })
}

pub fn instance(status: usize, pointer: usize, container: u8, operation: Operation, flags: u8) {
    access_raw(false, |store, memory, base, sites, generation| {
        let sw = prefetch_status_world(memory, base, sites, generation, status, false)?;
        store.decision_selected_source_resolved(
            &sw.world,
            memory,
            base,
            generation,
            sw.country,
            sw.owner,
            || Ok(sw.hour),
            pointer,
            DecisionChange {
                operation,
                container,
                flags,
                ordinal: 0,
                political_power: None,
            },
            false,
            (None, None),
            None,
        )?;
        Ok(true)
    });
}
pub fn write(pointer: usize, state: Option<i32>, days: Option<i32>) {
    access_raw(false, |store, memory, base, sites, generation| {
        let Some(slot) = store.decisions.find(pointer) else {
            return Ok(false);
        };
        let sw = prefetch_country_world(memory, base, sites, generation, slot.owner)?;
        store.decision_selected_source_resolved(
            &sw.world,
            memory,
            base,
            generation,
            sw.country,
            sw.owner,
            || Ok(sw.hour),
            pointer,
            DecisionChange::new(Operation::Update, slot.container),
            false,
            (state, days),
            None,
        )?;
        Ok(true)
    });
}
pub fn cut(pointer: usize) {
    access_raw(false, |store, memory, base, sites, generation| {
        let Some(slot) = store.decisions.find(pointer) else {
            return Ok(false);
        };
        let sw = prefetch_country_world(memory, base, sites, generation, slot.owner)?;
        store.decision_selected_source_resolved(
            &sw.world,
            memory,
            base,
            generation,
            sw.country,
            sw.owner,
            || Ok(sw.hour),
            pointer,
            DecisionChange::new(Operation::PassCut, slot.container),
            false,
            (None, None),
            None,
        )?;
        Ok(true)
    });
}
pub fn retire(pointer: usize, swap: bool, visited: bool) {
    access_raw(false, |store, memory, base, sites, generation| {
        if let Some(slot) = store.decisions.find(pointer) {
            let sw = prefetch_country_world(memory, base, sites, generation, slot.owner)?;
            store.decision_retire_resolved(
                &sw.world,
                memory,
                base,
                generation,
                sw.owner,
                sw.hour,
                pointer,
                swap,
                visited,
            )?;
            return Ok(true);
        }
        if store.decisions.uncertified(pointer).is_none() {
            return Ok(false);
        }
        let world = native::provenance::World::new(memory, base)?;
        store.decision_retire(&world, memory, base, generation, pointer, swap, visited)?;
        Ok(true)
    });
}
pub fn finalize_candidates(status: usize) {
    access_raw(false, |store, memory, base, sites, generation| {
        let sw = prefetch_status_world(memory, base, sites, generation, status, true)?;
        store.decision_marker_resolved(
            memory,
            base,
            generation,
            sw.country,
            sw.owner,
            || Ok(sw.hour),
            sw.rebuild,
            DecisionChange {
                operation: Operation::Rebuild,
                container: 3,
                ordinal: 0,
                flags: 0,
                political_power: None,
            },
        )?;
        store.decision_marker_resolved(
            memory,
            base,
            generation,
            sw.country,
            sw.owner,
            || Ok(sw.hour),
            None,
            DecisionChange {
                operation: Operation::Candidate,
                container: 0,
                ordinal: 0,
                flags: replay_data::event_feed_rows::decisions::ALL
                    | replay_data::event_feed_rows::decisions::CLEAR_ALL_CANDIDATES,
                political_power: None,
            },
        )?;
        Ok(true)
    });
}
#[derive(Clone, Copy)]
pub struct PassAnchor {
    country: usize,
    owner: native::CountryIdentity,
    hour: i32,
    generation: u64,
}
pub fn pass_begin(status: usize, container: u8, ordinal: u32) -> Option<PassAnchor> {
    let mut resolved = None;
    access_raw(false, |store, memory, base, sites, generation| {
        let sw = prefetch_status_world(memory, base, sites, generation, status, false)?;
        store.decision_marker_resolved(
            memory,
            base,
            generation,
            sw.country,
            sw.owner,
            || Ok(sw.hour),
            None,
            DecisionChange {
                operation: Operation::PassBegin,
                container,
                ordinal,
                flags: 0,
                political_power: None,
            },
        )?;
        resolved = Some(PassAnchor {
            country: sw.country,
            owner: sw.owner,
            hour: sw.hour,
            generation,
        });
        Ok(true)
    });
    resolved
}
pub fn pass_end(status: usize, container: u8, anchor: Option<PassAnchor>) {
    access_raw(false, |store, memory, base, sites, generation| {
        let (country, owner, hour) = if let Some(anchor) = anchor
            && anchor.generation == generation
        {
            (anchor.country, anchor.owner, anchor.hour)
        } else {
            let sw = prefetch_status_world(memory, base, sites, generation, status, false)?;
            (sw.country, sw.owner, sw.hour)
        };
        store.decision_marker_resolved(
            memory,
            base,
            generation,
            country,
            owner,
            || Ok(hour),
            None,
            DecisionChange {
                operation: Operation::PassEnd,
                container,
                ordinal: 0,
                flags: 0,
                political_power: None,
            },
        )?;
        Ok(true)
    });
}
pub fn marker(status: usize, operation: Operation, container: u8, ordinal: u32, flags: u8) {
    if operation == Operation::Rebuild && container != 3 {
        return;
    }
    access_raw(false, |store, memory, base, sites, generation| {
        let sw = prefetch_status_world(memory, base, sites, generation, status, operation == Operation::Rebuild)?;
        store.decision_marker_resolved(
            memory,
            base,
            generation,
            sw.country,
            sw.owner,
            || Ok(sw.hour),
            sw.rebuild,
            DecisionChange {
                operation,
                container,
                ordinal,
                flags,
                political_power: None,
            },
        )?;
        Ok(true)
    });
}
pub fn random(status: usize, definition: usize, target: u32) {
    access_raw(false, |store, memory, base, sites, generation| {
        let sw = prefetch_status_world(memory, base, sites, generation, status, false)?;
        store.decision_random_resolved(
            memory,
            base,
            generation,
            sw.owner,
            || Ok(sw.hour),
            definition,
            target,
            None,
        )?;
        Ok(true)
    });
}

pub fn taken_erase(status: usize, definition: usize, ordinal: Option<u32>, swap: bool) {
    access_raw(false, |store, memory, base, sites, generation| {
        let sw = prefetch_status_world(memory, base, sites, generation, status, false)?;
        let mut flags = if swap {
            replay_data::event_feed_rows::decisions::SWAP
        } else {
            0
        };
        flags |= if ordinal.is_some() {
            replay_data::event_feed_rows::decisions::ORDINAL
        } else {
            replay_data::event_feed_rows::decisions::ALL
        };
        let change = DecisionChange {
            operation: Operation::Erase,
            container: 0,
            flags,
            ordinal: ordinal.unwrap_or(0),
            political_power: None,
        };
        let mut value = crate::event_feed_history::registry::marker_for(
            memory,
            replay_data::event_feed_rows::EventFeedScriptChange::Decision(change),
            Some(0),
        );
        value.actor = sw.owner;
        value.token = engine_native_memory::msvc_string::Descriptor::read(
            memory,
            definition + engine_decisions::cdecision::TOKEN,
        )?;
        store.script_known(memory, base, generation, sw.hour, value)?;
        Ok(true)
    });
}
pub fn candidates(
    status: usize,
    kind: u8,
    items: &[(usize, u32, u32)],
) {
    if items.is_empty() {
        return;
    }
    struct DecisionTokenCache {
        generation: u64,
        base: usize,
        entries: std::collections::HashMap<
            usize,
            engine_native_memory::msvc_string::Descriptor,
            std::hash::BuildHasherDefault<PtrHasher>,
        >,
    }
    thread_local! {
        static DECISION_TOKENS: std::cell::RefCell<DecisionTokenCache> = std::cell::RefCell::new(DecisionTokenCache {
            generation: 0,
            base: 0,
            entries: std::collections::HashMap::with_hasher(std::hash::BuildHasherDefault::default()),
        });
    }
    access_raw(true, |store, memory, base, sites, generation| {
        let sw = prefetch_status_world(memory, base, sites, generation, status, false)?;
        DECISION_TOKENS.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.generation != generation || cache.base != base {
                cache.entries.clear();
                cache.generation = generation;
                cache.base = base;
            }
            for &(definition, target, root) in items {
                let token = if let Some(&cached) = cache.entries.get(&definition) {
                    cached
                } else {
                    let read = engine_native_memory::msvc_string::Descriptor::read(
                        memory,
                        definition + engine_decisions::cdecision::TOKEN,
                    )?;
                    if cache.entries.len() < 8192 {
                        cache.entries.insert(definition, read);
                    }
                    read
                };
                store.decision_key_resolved(
                    &sw.world,
                    memory,
                    base,
                    generation,
                    sw.owner,
                    sw.hour,
                    DecisionChange {
                        operation: Operation::Candidate,
                        container: kind,
                        flags: 0,
                        ordinal: target,
                        political_power: None,
                    },
                    token,
                    Some(root),
                )?;
            }
            Ok(true)
        })
    });
}
pub fn candidate(status: usize, kind: u8, definition: usize, target: u32, root: u32) {
    candidates(status, kind, &[(definition, target, root)]);
}
pub fn ignored(country: usize, token: usize, ignored: bool) {
    access(false, |store, world, memory, base, generation| {
        store.decision_key(
            world,
            memory,
            base,
            generation,
            country,
            DecisionChange {
                operation: Operation::Ignore,
                container: 0,
                flags: if ignored {
                    replay_data::event_feed_rows::decisions::IGNORED
                } else {
                    0
                },
                ordinal: 0,
                political_power: None,
            },
            engine_native_memory::msvc_string::Descriptor::read(memory, token)?,
            None,
        )
    });
}
pub(crate) fn committed_flags(
    ignored: Option<(bool, bool)>,
    removed: Option<bool>,
) -> Option<(Option<bool>, bool)> {
    if ignored.is_some_and(|(was, now)| was == now) || removed == Some(true) {
        return None;
    }
    Some((ignored.map(|(_, now)| now), removed.is_some()))
}
pub fn flags_committed(pointer: usize, ignored: Option<(bool, bool)>, removed: Option<bool>) {
    let Some((ignored, removed)) = committed_flags(ignored, removed) else {
        return;
    };
    access_raw(false, |store, memory, base, sites, generation| {
        let Some(slot) = store.decisions.find(pointer) else {
            return Ok(false);
        };
        let sw = prefetch_country_world(memory, base, sites, generation, slot.owner)?;
        let flags = if ignored == Some(true) {
            replay_data::event_feed_rows::decisions::IGNORED
        } else {
            0
        } | if removed {
            replay_data::event_feed_rows::decisions::REMOVE_REQUESTED
        } else {
            0
        };
        store.decision_selected_source_resolved(
            &sw.world,
            memory,
            base,
            generation,
            sw.country,
            sw.owner,
            || Ok(sw.hour),
            pointer,
            DecisionChange {
                operation: if ignored.is_some() {
                    Operation::Ignore
                } else {
                    Operation::Update
                },
                container: slot.container,
                flags,
                ordinal: 0,
                political_power: None,
            },
            false,
            (None, None),
            None,
        )?;
        Ok(true)
    });
}

pub fn activated(status: usize, pointer: usize, container: u8, state: i32, days: i32) -> bool {
    let mut recorded = false;
    access_raw(false, |store, memory, base, sites, generation| {
        let sw = prefetch_status_world(memory, base, sites, generation, status, false)?;
        store.decision_selected_source_resolved(
            &sw.world,
            memory,
            base,
            generation,
            sw.country,
            sw.owner,
            || Ok(sw.hour),
            pointer,
            DecisionChange::new(Operation::Store, container),
            false,
            (Some(state), Some(days)),
            Some(replay_data::event_feed_rows::EventFeedSource::DecisionActivated),
        )?;
        recorded = true;
        Ok(true)
    });
    recorded
}

pub fn write_result(
    pointer: usize,
    state: Option<i32>,
    days: Option<i32>,
    source: replay_data::event_feed_rows::EventFeedSource,
) -> bool {
    let mut recorded = false;
    access_raw(false, |store, memory, base, sites, generation| {
        let Some(slot) = store
            .decisions
            .find(pointer)
            .or_else(|| store.decisions.uncertified(pointer))
        else {
            return Ok(false);
        };
        let sw = prefetch_country_world(memory, base, sites, generation, slot.owner)?;
        recorded = store.decision_result_resolved(
            &sw.world,
            memory,
            base,
            generation,
            sw.country,
            sw.owner,
            sw.hour,
            pointer,
            (state, days),
            source,
            "decision result reached an uncertified owner",
        )?;
        Ok(true)
    });
    recorded
}

pub fn political_balance(pointer: usize, reference: u32, _instance: u32, before: i64, after: i64) {
    let Some(owner) = (unsafe { SHARED.load(Ordering::Acquire).as_ref() }) else {
        return;
    };
    if retained() || !owner.armed.load(Ordering::Acquire) {
        return;
    }
    let Some(generation) = crate::world_lifetime::token() else {
        return;
    };
    writer_moved();
    let epoch = crate::event_feed_history::decisions::POWER_EPOCH.load(Ordering::Acquire);
    if !crate::event_feed_history::decisions::enqueue_power_update(
        generation, pointer, reference, before, after, epoch,
    ) {
        political_balance_lost();
    }
}

pub fn political_balance_lost() {
    crate::event_feed_history::decisions::POWER_EPOCH.fetch_add(1, Ordering::AcqRel);
}
fn reactivation_days(
    container: u8,
    pointer: usize,
    paired: (usize, i32),
) -> Result<Option<i32>, &'static str> {
    match container {
        replay_data::event_feed_rows::decisions::TARGETED => Ok(None),
        replay_data::event_feed_rows::decisions::TARGETED_TIMED if paired.0 == pointer => {
            Ok(Some(paired.1))
        }
        _ => Err("timed targeted reactivation duration certificate differs"),
    }
}
pub fn reactivated(pointer: usize, state: i32, paired: (usize, i32)) {
    access(false, |store, world, memory, base, generation| {
        const UNATTRIBUTED: &str =
            "targeted reactivation has no owner baseline/pointer certificate";
        let slot = store
            .decisions
            .find(pointer)
            .or_else(|| store.decisions.uncertified(pointer))
            .ok_or(UNATTRIBUTED)?;
        let days = reactivation_days(slot.container, pointer, paired)?;
        store
            .decision_result(
                world,
                memory,
                base,
                generation,
                pointer,
                (Some(state), days),
                replay_data::event_feed_rows::EventFeedSource::DecisionActivated,
                "targeted reactivation reached an uncertified owner",
            )?
            .then_some(())
            .ok_or(UNATTRIBUTED)
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    use replay_data::event_feed_rows::decisions::{TARGETED, TARGETED_TIMED};
    #[test]
    fn ordinary_reactivation_has_no_duration_setter_but_timed_requires_matching_pair() {
        assert_eq!(reactivation_days(TARGETED, 17, (0, 0)).unwrap(), None);
        assert_eq!(reactivation_days(TARGETED, 17, (19, 99)).unwrap(), None);
        assert_eq!(
            reactivation_days(TARGETED_TIMED, 17, (17, 15)).unwrap(),
            Some(15)
        );
        assert!(reactivation_days(TARGETED_TIMED, 17, (0, 0)).is_err());
        assert!(reactivation_days(TARGETED_TIMED, 17, (19, 15)).is_err());
    }
}
