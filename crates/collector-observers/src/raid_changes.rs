use crate::{
    dirty_set::{Dirty, DirtySet},
    hook::Hook,
    hook_timing::CallCounters,
    opinion_changes::Padded,
};
use engine_mutations::raid_mutations::{
    self, DAILY_CAPACITIES, MUTATIONS, ORIGIN_ROUTE_SITE, Receiver,
};
use engine_native_memory::{Memory, cpdx_array::Array, memory::LiveMemory, read};
use std::{
    cell::Cell,
    ops::Range,
    sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};

const SITES: usize = MUTATIONS.len();
const ADD_RESOURCE_SITE: usize = 3;
const EXPIRE_TIMED_RESOURCE_SITE: usize = 4;
const DESTROY_STATE_SITE: usize = 5;
const _: () = assert!(MUTATIONS[ADD_RESOURCE_SITE].0.name.len() == "add_resource".len());
const _: () =
    assert!(MUTATIONS[EXPIRE_TIMED_RESOURCE_SITE].0.name.len() == "expire_timed_resource".len());
const _: () = assert!(MUTATIONS[DESTROY_STATE_SITE].0.name.len() == "destroy_state".len());
const CAPACITY_SITE: usize = 24;
const STAT_BUILDING_NAMED: usize = 0;
const STAT_BUILDING_UNNAMED: usize = 1;
const STAT_UNCHANGED_CAPACITIES: usize = 2;
const STAT_DAILY_CERTIFIED: usize = 3;
const STAT_DAILY_PER_CALL: usize = 4;
const STAT_UNTIMED_CAPACITIES: usize = 5;
const STATS: usize = 6;
static WATCHES: Watches = Watches::new();
static ORIGINAL: [AtomicUsize; SITES] = [const { AtomicUsize::new(0) }; SITES];
static DAILY_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static DAILY_FLIGHTS: collector_primitives::asymmetric::FlightGate =
    collector_primitives::asymmetric::FlightGate::new(0);
std::thread_local! {
    static REFRESHING_ORIGIN: Cell<Option<usize>> = const { Cell::new(None) };
}
static BASE: AtomicUsize = AtomicUsize::new(0);
static READS: [[AtomicU64; 6]; 4] = [const { [const { AtomicU64::new(0) }; 6] }; 4];
static IDS: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];
static AIR_CLEARS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    States = 0,
    Countries = 1,
    Sites = 2,
    Routes = 3,
}

pub struct Watches {
    states: DirtySet,
    countries: DirtySet,
    sites: DirtySet,
    routes: DirtySet,
    sites_version: Padded<AtomicU64>,
    temp_version: Padded<AtomicU64>,
    origin_flights: Padded<collector_primitives::asymmetric::FlightGate>,
    calls: CallCounters<SITES>,
    origin_calls: CallCounters<1>,
    unnamed: Padded<AtomicU64>,
    stats: CallCounters<STATS>,
    hooks: Padded<AtomicBool>,
    forwarder: Padded<AtomicBool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    State(Option<usize>),
    Country(Option<usize>),
    Site(Option<usize>),
    EverySite,
    Route(Option<usize>),
    EveryRoute,
    Nothing,
}

impl Default for Watches {
    fn default() -> Self {
        Self::new()
    }
}

impl Watches {
    pub const fn new() -> Self {
        Self {
            states: DirtySet::new(),
            countries: DirtySet::new(),
            sites: DirtySet::new(),
            routes: DirtySet::new(),
            sites_version: Padded(AtomicU64::new(1)),
            temp_version: Padded(AtomicU64::new(1)),
            origin_flights: Padded(collector_primitives::asymmetric::FlightGate::new(0)),
            calls: CallCounters::new(),
            origin_calls: CallCounters::new(),
            unnamed: Padded(AtomicU64::new(0)),
            stats: CallCounters::new(),
            hooks: Padded(AtomicBool::new(false)),
            forwarder: Padded(AtomicBool::new(false)),
        }
    }

    fn sets(&self) -> [&DirtySet; 4] {
        [&self.states, &self.countries, &self.sites, &self.routes]
    }

    fn mark<'a>(&'a self, set: &'a DirtySet, id: Option<usize>) -> Dirty<'a> {
        match id {
            Some(id) => set.notify(id),
            None => {
                self.unnamed.0.fetch_add(1, Ordering::Relaxed);
                set.notify_every()
            }
        }
    }

    #[inline]
    pub fn notify(&self, site: usize, target: Target) -> Option<Dirty<'_>> {
        if site == ORIGIN_ROUTE_SITE {
            self.origin_calls.increment(0);
        } else {
            self.calls.increment(site);
        }
        if matches!(
            site,
            ADD_RESOURCE_SITE | EXPIRE_TIMED_RESOURCE_SITE | DESTROY_STATE_SITE
        ) {
            self.temp_version.0.fetch_add(1, Ordering::Release);
        }
        match target {
            Target::State(id) => Some(self.mark(&self.states, id)),
            Target::Country(id) => Some(self.mark(&self.countries, id)),
            Target::Site(id) => {
                let guard = self.mark(&self.sites, id);
                self.sites_version.0.fetch_add(1, Ordering::Release);
                Some(guard)
            }
            Target::EverySite => {
                let guard = self.sites.notify_every();
                self.sites_version.0.fetch_add(1, Ordering::Release);
                Some(guard)
            }
            Target::Route(id) => Some(self.mark(&self.routes, id)),
            Target::EveryRoute => Some(self.routes.notify_every()),
            Target::Nothing => None,
        }
    }

    fn refresh_origin<R>(
        &self,
        origin: usize,
        mut kind: impl FnMut() -> Option<u8>,
        target: impl FnOnce() -> Target,
        original: impl FnOnce() -> R,
    ) -> R {
        struct Flight<'a> {
            _guard: collector_primitives::asymmetric::FlightGuard<'a>,
            previous_origin: Option<usize>,
        }
        impl Drop for Flight<'_> {
            fn drop(&mut self) {
                REFRESHING_ORIGIN.with(|current| current.set(self.previous_origin));
            }
        }
        let _flight = Flight {
            _guard: self.origin_flights.0.enter(true),
            previous_origin: REFRESHING_ORIGIN.with(|current| current.replace(Some(origin))),
        };
        let before = kind();
        let result = original();
        let after = kind();
        drop(self.notify(
            ORIGIN_ROUTE_SITE,
            if before.is_none() || after.is_none() || before != after {
                target()
            } else {
                Target::Nothing
            },
        ));
        result
    }

    pub fn capacity(
        &self,
        site: usize,
        changed: bool,
        target: impl FnOnce() -> Target,
    ) -> Option<Dirty<'_>> {
        if changed {
            return self.notify(site, target());
        }
        self.stats.increment(STAT_UNCHANGED_CAPACITIES);
        None
    }

    fn building(&self, flags: u32, location: u32) -> Option<Dirty<'_>> {
        if flags & engine_native::cprovince::buildings::STATE_FLAG == 0 {
            return None;
        }
        self.stats.increment(STAT_BUILDING_NAMED);
        Some(self.mark(&self.states, (location != 0).then_some(location as usize)))
    }

    fn building_unnamed(&self) -> Dirty<'_> {
        self.stats.increment(STAT_BUILDING_UNNAMED);
        self.states.notify_every()
    }

    fn apply(&self) {
        let hooks = self.hooks.0.load(Ordering::SeqCst);
        crate::division_panel_changes::state_forwarder(
            hooks && self.forwarder.0.load(Ordering::SeqCst) && !self.states.poisoned(),
        );
        self.states
            .set_enabled(hooks && self.forwarder.0.load(Ordering::SeqCst));
        self.countries.set_enabled(hooks);
        self.sites.set_enabled(hooks);
        self.sites_version.0.fetch_add(1, Ordering::SeqCst);
        self.temp_version.0.fetch_add(1, Ordering::SeqCst);
        self.routes.set_enabled(hooks);
    }




    fn forward(&self, enabled: bool) {
        self.forwarder.0.store(enabled, Ordering::SeqCst);
        self.states
            .set_enabled(enabled && self.hooks.0.load(Ordering::SeqCst));
    }


}

pub trait Changes: Sync {
    fn take(&self, family: Family, visit: &mut dyn FnMut(usize)) -> Option<u64>;
}

impl Changes for Watches {
    fn take(&self, family: Family, visit: &mut dyn FnMut(usize)) -> Option<u64> {
        let origin_before = if family == Family::Routes {
            let epoch = self.origin_flights.0.quiet_epoch()?;
            let calls = self.origin_calls.total(0);
            Some((calls, epoch))
        } else {
            None
        };
        let epoch = self.sets()[family as usize].take(visit);
        if let Some((before_calls, before_epoch)) = origin_before
            && (self.origin_flights.0.quiet_epoch() != Some(before_epoch)
                || self.origin_calls.total(0) != before_calls)
        {
            return None;
        }
        epoch
    }
}

pub struct Observer;
impl Changes for Observer {
    fn take(&self, family: Family, visit: &mut dyn FnMut(usize)) -> Option<u64> {
        WATCHES.take(family, visit)
    }
}

#[inline(always)]
fn target(receiver: Receiver, first: usize, second: usize, third: usize) -> Target {
    let memory = unsafe { LiveMemory::new() };
    target_in(&memory, receiver, first, second, third)
}

fn target_in(
    memory: &impl Memory,
    receiver: Receiver,
    first: usize,
    second: usize,
    third: usize,
) -> Target {
    match receiver {
        Receiver::CountryResources => {
            Target::Country(raid_mutations::country(memory, first).map(|raw| raw as usize))
        }
        Receiver::StrategicAir | Receiver::CountryTag | Receiver::PoolCapacity => {
            match raid_mutations::site_country(memory, receiver, first, second, third) {
                Ok(Some(raw)) => Target::Site(Some(raw as usize)),
                Ok(None) => Target::Nothing,
                Err(raid_mutations::Unreadable) => Target::Site(None),
            }
        }
        Receiver::EveryCountry => Target::EverySite,
        Receiver::Route | Receiver::RouteSender | Receiver::OriginRoute => {
            let (receiver, first) = if matches!(receiver, Receiver::Route) {
                REFRESHING_ORIGIN
                    .with(Cell::get)
                    .filter(|origin| {
                        origin.checked_add(engine_resources::cresource_origin::DELIVERY_ROUTE)
                            == Some(first)
                    })
                    .map_or((receiver, first), |origin| (Receiver::OriginRoute, origin))
            } else {
                (receiver, first)
            };
            match raid_mutations::route_country(memory, receiver, first, second) {
                Ok(Some(raw)) => Target::Route(Some(raw as usize)),
                Ok(None) => Target::Nothing,
                Err(raid_mutations::Unreadable) => Target::Route(None),
            }
        }
        Receiver::EveryRoute => Target::EveryRoute,
        _ => match raid_mutations::state(memory, receiver, first, third) {
            Ok(Some(id)) => Target::State(Some(id as usize)),
            Ok(None) => Target::Nothing,
            Err(raid_mutations::Unreadable) => Target::State(None),
        },
    }
}

#[inline(always)]
fn note_air_clear(site: usize) {
    if site == 21 || site == 22 {
        AIR_CLEARS.fetch_add(1, Ordering::SeqCst);
    }
}

pub fn air_clear_token() -> Option<u64> {
    WATCHES
        .hooks
        .0
        .load(Ordering::SeqCst)
        .then(|| AIR_CLEARS.load(Ordering::SeqCst))
}


pub fn active() -> usize {
    WATCHES.sets().iter().map(|set| set.active()).sum::<usize>()
        + DAILY_FLIGHTS.active()
        + WATCHES.origin_flights.0.active()
}

pub fn boundary(invalidate: bool) {
    if invalidate {
        WATCHES.sites_version.0.fetch_add(1, Ordering::SeqCst);
        WATCHES.temp_version.0.fetch_add(1, Ordering::SeqCst);
    }
    for set in WATCHES.sets() {
        set.boundary(invalidate);
    }
}

pub fn sites_quiet() -> Option<u64> {
    let version = WATCHES.sites_version.0.load(Ordering::Acquire);
    if !WATCHES.hooks.0.load(Ordering::Acquire)
        || WATCHES.sites.poisoned()
        || WATCHES.sites.active() != 0
        || DAILY_FLIGHTS.active() != 0
    {
        return None;
    }
    if WATCHES.sites_version.0.load(Ordering::Acquire) != version {
        return None;
    }
    Some(version)
}

pub fn temporary_quiet() -> Option<u64> {
    let version = WATCHES.temp_version.0.load(Ordering::Acquire);
    if !WATCHES.hooks.0.load(Ordering::Acquire)
        || WATCHES.states.poisoned()
        || WATCHES.states.active() != 0
    {
        return None;
    }
    if WATCHES.temp_version.0.load(Ordering::Acquire) != version {
        return None;
    }
    Some(version)
}

pub fn poison() {
    crate::division_panel_changes::state_forwarder(false);
    WATCHES.states.poison();
}

pub fn forwarder(enabled: bool) {
    WATCHES.forward(enabled);
}

pub fn building_changed(flags: u32, location: u32) -> Option<Dirty<'static>> {
    WATCHES.building(flags, location)
}

pub fn building_unnamed() -> Dirty<'static> {
    WATCHES.building_unnamed()
}

pub fn presize() {
    for (set, ids) in WATCHES.sets().into_iter().zip(&IDS) {
        let ids = ids.load(Ordering::Relaxed);
        if ids != 0 {
            set.offer(ids);
        }
    }
}

pub fn collect() {
    for set in WATCHES.sets() {
        set.collect();
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub marked: u64,
    pub read: u64,
    pub carried: u64,
    pub early: u64,
    pub full: bool,
}

pub fn record(family: Family, counts: &Counts, ids: Option<usize>) {
    for (target, value) in READS[family as usize].iter().zip([
        1,
        counts.marked,
        counts.read,
        counts.carried,
        counts.early,
        u64::from(counts.full),
    ]) {
        target.fetch_add(value, Ordering::Relaxed);
    }
    if let Some(ids) = ids {
        IDS[family as usize].store(ids, Ordering::Relaxed);
    }
}

pub struct Hooks {
    hooks: Vec<Hook>,
}
impl Hooks {
    /// The runtime's build gate admitted this family before construction.
    /// A differing sentinel leaves the family uninstalled; the raid state
    /// tables and RaidAirSites then read every owner every hour.
    ///
    /// # Safety
    /// The memory source and base must identify the authenticated executable in
    /// this process. The caller owns this family exclusively and must restore
    /// its hooks and quiesce native calls before releasing code or unloading.
    pub unsafe fn new(_memory: &impl Memory, base: usize) -> Result<Self, &'static str> {
        let mut hooks = Vec::new();
        if cfg!(feature = "raid_changes")
            && MUTATIONS
                .iter()
                .all(|(site, _)| crate::located(base, site.rva).is_ok())
        {
            BASE.store(base, Ordering::Release);
            let callbacks: [usize; SITES] = [
                refresh_resource_modifier_gates as *const () as usize,
                add_building_dynamic_modifier as *const () as usize,
                remove_building_dynamic_modifier as *const () as usize,
                add_resource as *const () as usize,
                expire_timed_resource as *const () as usize,
                destroy_state as *const () as usize,
                add_core as *const () as usize,
                remove_core as *const () as usize,
                construct_resource_origin as *const () as usize,
                destroy_resource_origin as *const () as usize,
                add_building_resource_modifier as *const () as usize,
                clear_country_resources as *const () as usize,
                construct_strategic_air as *const () as usize,
                append_air_site as *const () as usize,
                append_missile_site as *const () as usize,
                refresh_air_base_access as *const () as usize,
                populate_air_sites as *const () as usize,
                repair_air_base_containers as *const () as usize,
                withdraw_air_site as *const () as usize,
                withdraw_missile_site as *const () as usize,
                transfer_air_base as *const () as usize,
                clear_air_sites as *const () as usize,
                clear_missile_sites as *const () as usize,
                destroy_strategic_air as *const () as usize,
                set_country_pool_capacity as *const () as usize,
                add_claim as *const () as usize,
                remove_claim as *const () as usize,
                add_state_strategic_location as *const () as usize,
                add_province_strategic_location as *const () as usize,
                update_trade_route as *const () as usize,
                construct_trade_route as *const () as usize,
                construct_country_resources as *const () as usize,
                load_trade_route as *const () as usize,
                update_supply_trade_route as *const () as usize,
                refresh_origin_trade_route as *const () as usize,
            ];
            for (index, (site, _)) in MUTATIONS.iter().enumerate() {
                let code = engine_sites::hook(base, site.rva)?;
                let hook =
                    unsafe { Hook::new(code.address, callbacks[index], code.sentinel::<16>()?) }
                        .map_err(|_| "native hook construction failed")?;
                ORIGINAL[index].store(hook.trampoline(), Ordering::Release);
                hooks.push(hook);
            }
            let daily = DAILY_CAPACITIES;
            if crate::located(base, daily.rva).is_ok() {
                let code = engine_sites::hook(base, daily.rva)?;
                let hook = unsafe {
                    Hook::new(
                        code.address,
                        daily_refresh_base_capacities as *const () as usize,
                        code.sentinel::<16>()?,
                    )
                }
                .map_err(|_| "native hook construction failed")?;
                DAILY_ORIGINAL.store(hook.trampoline(), Ordering::Release);
                hooks.push(hook);
            }
        }
        Ok(Self { hooks })
    }
    pub fn set_enabled(&mut self, enabled: bool) -> Result<bool, &'static str> {
        if !enabled {
            crate::occupation_changes::forwarder(
                crate::occupation_changes::Forwarder::States,
                false,
            );
            crate::division_panel_changes::state_forwarder(false);
            crate::territory_changes::modifier_forwarder(false);
            AIR_CLEARS.fetch_add(1, Ordering::SeqCst);
            WATCHES.hooks.0.store(false, Ordering::SeqCst);
            WATCHES.apply();
            crate::country_input_changes::forwarder(
                crate::country_input_changes::Forwarder::Raid,
                false,
            );
            crate::air_base_carry_changes::forwarder(
                crate::air_base_carry_changes::Forwarder::Raid,
                false,
            );
        }
        let publication = if enabled {
            Hook::set_family_enabled_shared_prepared(&mut self.hooks, enabled, || {
                AIR_CLEARS.fetch_add(1, Ordering::SeqCst);
            })
        } else {
            Hook::set_family_enabled_shared(&mut self.hooks, enabled)
        };
        if !publication.map_err(|_| "native hook state change failed")? {
            return Ok(false);
        }
        WATCHES
            .hooks
            .0
            .store(enabled && !self.hooks.is_empty(), Ordering::SeqCst);
        WATCHES.apply();
        crate::country_input_changes::forwarder(
            crate::country_input_changes::Forwarder::Raid,
            enabled && !self.hooks.is_empty(),
        );
        crate::air_base_carry_changes::forwarder(
            crate::air_base_carry_changes::Forwarder::Raid,
            enabled && !self.hooks.is_empty(),
        );
        crate::occupation_changes::forwarder(
            crate::occupation_changes::Forwarder::States,
            enabled && !self.hooks.is_empty(),
        );
        crate::territory_changes::modifier_forwarder(enabled && !self.hooks.is_empty());
        Ok(true)
    }
    pub fn executable_ranges(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.hooks.iter().flat_map(Hook::executable_ranges)
    }
}
impl Drop for Hooks {
    fn drop(&mut self) {
        // SAFETY: like each Hook's relay, the bitmaps are dropped only once
        // the hooks were never enabled, or were removed and drained after
        // the last capture; the building family's forwarders are restored
        // with the other families before any hook is dropped.
        for set in WATCHES.sets() {
            unsafe { set.release() };
        }
    }
}

macro_rules! callback {
    ($name:ident, $site:expr) => {
        unsafe extern "system" fn $name(
            first: usize,
            second: usize,
            third: usize,
            fourth: usize,
        ) -> usize {
            let timing = crate::hook_timing::enter(crate::hook_timing::Family::RaidChanges);
            let _occupation = matches!($site, 0 | 5).then(|| {
                crate::occupation_changes::changed_pair(
                    first,
                    first.wrapping_add(engine_native::cstate::COUNTRY_MODIFIERS),
                )
            });
            let target = target(MUTATIONS[$site].1, first, second, third);
            let _panel = match target {
                Target::State(id) => Some(crate::division_panel_changes::state_notify(id)),
                _ => None,
            };
            let _modifiers = match target {
                Target::State(id) if matches!($site, 0 | 5) => {
                    Some(crate::territory_changes::modifier_state(id))
                }
                _ => None,
            };
            let _mark = WATCHES.notify($site, target);
            let _inputs = crate::country_input_changes::forwarded_raid($site, first, second);
            note_air_clear($site);
            let original: unsafe extern "system" fn(usize, usize, usize, usize) -> usize =
                unsafe { std::mem::transmute(ORIGINAL[$site].load(Ordering::Acquire)) };
            timing.original(|| unsafe { original(first, second, third, fourth) })
        }
    };
}
callback!(refresh_resource_modifier_gates, 0);
callback!(add_building_dynamic_modifier, 1);
callback!(remove_building_dynamic_modifier, 2);
callback!(add_resource, 3);
callback!(expire_timed_resource, 4);
callback!(destroy_state, 5);
callback!(add_core, 6);
callback!(remove_core, 7);
callback!(construct_resource_origin, 8);
callback!(destroy_resource_origin, 9);
callback!(add_building_resource_modifier, 10);
callback!(clear_country_resources, 11);
callback!(construct_strategic_air, 12);
callback!(append_air_site, 13);
callback!(append_missile_site, 14);
callback!(refresh_air_base_access, 15);
callback!(populate_air_sites, 16);
callback!(repair_air_base_containers, 17);
callback!(withdraw_air_site, 18);
callback!(withdraw_missile_site, 19);
callback!(transfer_air_base, 20);
callback!(clear_air_sites, 21);
callback!(clear_missile_sites, 22);
callback!(destroy_strategic_air, 23);
callback!(add_claim, 25);
callback!(remove_claim, 26);
callback!(add_state_strategic_location, 27);
callback!(add_province_strategic_location, 28);
callback!(update_trade_route, 29);
callback!(construct_trade_route, 30);
callback!(construct_country_resources, 31);
callback!(load_trade_route, 32);
callback!(update_supply_trade_route, 33);

unsafe extern "system" fn refresh_origin_trade_route(
    first: usize,
    second: usize,
    third: usize,
    fourth: usize,
) -> usize {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::RaidChanges);
    let original: unsafe extern "system" fn(usize, usize, usize, usize) -> usize =
        unsafe { std::mem::transmute(ORIGINAL[ORIGIN_ROUTE_SITE].load(Ordering::Acquire)) };
    let memory = unsafe { LiveMemory::new() };
    WATCHES.refresh_origin(
        first,
        || raid_mutations::origin_route_kind(&memory, first),
        || target(Receiver::OriginRoute, first, second, third),
        || timing.original(|| unsafe { original(first, second, third, fourth) }),
    )
}

unsafe extern "system" fn set_country_pool_capacity(
    first: usize,
    second: usize,
    third: usize,
    fourth: usize,
) -> usize {
    let original: unsafe extern "system" fn(usize, usize, usize, usize) -> usize =
        unsafe { std::mem::transmute(ORIGINAL[CAPACITY_SITE].load(Ordering::Acquire)) };
    let memory = unsafe { LiveMemory::new() };
    if let Some(links) = DAILY_LINKS.get() {
        DAILY_SEEN.set(DAILY_SEEN.get().wrapping_add(1));
        let (raw, containers) = if DAILY_LAST_BASE.get() == first {
            (read::<u32>(&memory, third), DAILY_LAST_CONTAINERS.get())
        } else {
            let mut raw_bytes = [0_u8; 4];
            let mut containers_bytes = [0_u8; 16];
            if let Some(header) =
                first.checked_add(engine_native_air::cair_base::COUNTRY_CONTAINERS)
                && memory.copy_scattered(
                    [third, header],
                    &mut [&mut raw_bytes[..], &mut containers_bytes[..]],
                ) == 2
            {
                let containers = Array::from_header(containers_bytes, 8);
                if let Some(containers) = containers {
                    DAILY_LAST_BASE.set(first);
                    DAILY_LAST_CONTAINERS.set(Some(containers));
                }
                (Some(u32::from_le_bytes(raw_bytes)), containers)
            } else {
                let raw = read::<u32>(&memory, third);
                let containers = first
                    .checked_add(engine_native_air::cair_base::COUNTRY_CONTAINERS)
                    .and_then(|header| Array::read(&memory, header, 8));
                (raw, containers)
            }
        };
        let held = raw.and_then(|raw| {
            let containers = containers?;
            let slot = if raw == 0 {
                Some(0_u32)
            } else {
                daily_slot(&memory, links, raw)
            }?;
            let container = read::<u64>(&memory, containers.element(slot, 8)?)?;
            if container == 0 {
                return None;
            }
            read::<i64>(
                &memory,
                usize::try_from(container)
                    .ok()?
                    .checked_add(engine_native_air::ccountry_air_container::CAPACITY_RAW)?,
            )
        });
        if held == Some(second as i64) {
            DAILY_UNCHANGED.set(DAILY_UNCHANGED.get().wrapping_add(1));
            return unsafe { original(first, second, third, fourth) };
        }
        DAILY_LAST_BASE.set(0);
        let _mark = match raw.filter(|&r| r != 0) {
            Some(r) => WATCHES.sites.notify(r as usize),
            None => {
                WATCHES.unnamed.0.fetch_add(1, Ordering::Relaxed);
                WATCHES.sites.notify_every()
            }
        };
        DAILY_CHANGED.set(DAILY_CHANGED.get().wrapping_add(1));
        let _carry = crate::air_base_carry_changes::capacity_written(first);
        return unsafe { original(first, second, third, fourth) };
    }
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::RaidChanges);
    let held = raid_mutations::pool_capacity(&memory, BASE.load(Ordering::Relaxed), first, third);
    let changed = held != Some(second as i64);
    let _mark = WATCHES.capacity(CAPACITY_SITE, changed, || {
        target(MUTATIONS[CAPACITY_SITE].1, first, second, third)
    });
    let _carry = changed.then(|| crate::air_base_carry_changes::capacity_written(first));
    timing.original(|| unsafe { original(first, second, third, fourth) })
}

#[inline]
fn daily_links(memory: &impl Memory, base: usize) -> Option<Array> {
    let singleton = engine_sites::at(base, engine_native::cgame_state::SINGLETON_RVA)?;
    let state = usize::try_from(read::<u64>(memory, singleton)?).ok()?;
    if state == 0 {
        return None;
    }
    let header = state.checked_add(engine_native::cgame_state::COUNTRY_LINKS)?;
    let links = Array::read(memory, header, 4)?;
    (links.count != 0).then_some(links)
}

unsafe extern "system" fn daily_refresh_base_capacities(
    first: usize,
    second: usize,
    third: usize,
    fourth: usize,
) -> usize {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::RaidChanges);
    let _daily = DAILY_FLIGHTS.enter(false);
    let memory = unsafe { LiveMemory::new() };
    let links = collector_extended_support::hourly::any_ticking()
        .then(|| daily_links(&memory, BASE.load(Ordering::Relaxed)))
        .flatten();
    let _fast = links.map(DailyFastPass::enter);
    WATCHES.stats.increment(if links.is_none() {
        STAT_DAILY_PER_CALL
    } else {
        STAT_DAILY_CERTIFIED
    });
    let original: unsafe extern "system" fn(usize, usize, usize, usize) -> usize =
        unsafe { std::mem::transmute(DAILY_ORIGINAL.load(Ordering::Acquire)) };
    timing.original(|| unsafe { original(first, second, third, fourth) })
}

thread_local! {
    static DAILY_LINKS: Cell<Option<Array>> = const { Cell::new(None) };
    static DAILY_SEEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static DAILY_UNCHANGED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static DAILY_CHANGED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static DAILY_LAST_BASE: Cell<usize> = const { Cell::new(0) };
    static DAILY_LAST_CONTAINERS: Cell<Option<Array>> = const { Cell::new(None) };
    static DAILY_SLOT_GEN: Cell<u64> = const { Cell::new(0) };
    static DAILY_SLOTS: std::cell::RefCell<[(u64, u32, u32); 512]> =
        const { std::cell::RefCell::new([(0, 0, 0); 512]) };
}

#[inline]
fn daily_slot(memory: &impl Memory, links: Array, raw: u32) -> Option<u32> {
    let gen_id = DAILY_SLOT_GEN.get();
    let idx = (raw as usize) & 511;
    if let Some(slot) = DAILY_SLOTS.with(|table| {
        let entry = table.borrow()[idx];
        (entry.0 == gen_id && entry.1 == raw).then_some(entry.2)
    }) {
        return Some(slot);
    }
    let slot = read::<u32>(memory, links.element(raw, 4)?)?;
    DAILY_SLOTS.with(|table| {
        table.borrow_mut()[idx] = (gen_id, raw, slot);
    });
    Some(slot)
}

struct DailyFastPass {
    prev_links: Option<Array>,
    prev_seen: u64,
    prev_unchanged: u64,
    prev_changed: u64,
}

impl DailyFastPass {
    fn enter(links: Array) -> Self {
        DAILY_SLOT_GEN.set(DAILY_SLOT_GEN.get().wrapping_add(1).max(1));
        DAILY_LAST_BASE.set(0);
        DAILY_LAST_CONTAINERS.set(None);
        Self {
            prev_links: DAILY_LINKS.replace(Some(links)),
            prev_seen: DAILY_SEEN.replace(0),
            prev_unchanged: DAILY_UNCHANGED.replace(0),
            prev_changed: DAILY_CHANGED.replace(0),
        }
    }
}

impl Drop for DailyFastPass {
    fn drop(&mut self) {
        let seen = DAILY_SEEN.replace(self.prev_seen);
        let unchanged = DAILY_UNCHANGED.replace(self.prev_unchanged);
        let changed = DAILY_CHANGED.replace(self.prev_changed);
        DAILY_LAST_BASE.set(0);
        DAILY_LAST_CONTAINERS.set(None);
        DAILY_LINKS.set(self.prev_links);
        if changed != 0 {
            WATCHES.sites_version.0.fetch_add(changed, Ordering::Release);
        }
        if unchanged != 0 {
            WATCHES.stats.add(STAT_UNCHANGED_CAPACITIES, unchanged);
        }
        if seen != 0 {
            WATCHES.stats.add(STAT_UNTIMED_CAPACITIES, seen);
        }
    }
}
