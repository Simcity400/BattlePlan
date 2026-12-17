use crate::{
    event_ledger::{Event, EventLedger},
    hook::Hook,
};
use engine_mutations::combat_engagement_mutations as native;
use engine_native_memory::Memory;
use engine_native_parts::{cland_border_war_combat, cland_border_war_combatant};
use engine_native::{cland_combat, cland_combatant, cnaval_combat, cnaval_combatant};
use replay_data::rows::CombatEngagementRefreshRow;
use std::{
    cell::Cell,
    ops::Range,
    sync::{
        OnceLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

type Clock = engine_native::cgame_state::Clock<u64>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub kind: u8,
    pub target: u64,
    pub side: u8,
    pub viewer: u32,
    pub triggers: u8,
}

impl Event for Entry {
    fn set_id(&mut self, _id: u64) {}
}

static LEDGER: EventLedger<Entry> = EventLedger::new();
static BASE: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL: [AtomicUsize; native::MUTATIONS.len()] =
    [const { AtomicUsize::new(0) }; native::MUTATIONS.len()];
static INSTALLED: AtomicBool = AtomicBool::new(false);
static ENABLED: AtomicBool = AtomicBool::new(false);
static UNHOOKED: OnceLock<&'static str> = OnceLock::new();
static FLIGHTS: AtomicUsize = AtomicUsize::new(0);

pub fn active() -> usize {
    FLIGHTS
        .load(Ordering::SeqCst)
        .saturating_add(LEDGER.active.load(Ordering::SeqCst))
}

fn foreign_test() -> bool {
    false
}

pub fn mark_stranded() {
    if !foreign_test() {
        LEDGER.mark_stranded();
    }
}

pub fn capacity() -> usize {
    LEDGER.demand()
}

/// # Safety
/// Run only while combat-engagement-refresh observer storage remains live for the active session
/// (or an isolated test owning combat-engagement-refresh observation) and teardown is excluded.
pub unsafe fn presize(demand: usize) {
    if !foreign_test() {
        LEDGER.prepare(demand);
    }
}

/// # Safety
/// Caller must own the active session's recovery or publication failure path (or an isolated test
/// owning combat-engagement-refresh observation) when invalidating refresh drains.
pub unsafe fn lost_drain() {
    if !foreign_test() {
        // SAFETY: Caller owns the combat-engagement-refresh recovery or publication failure path.
        unsafe { LEDGER.lost_drain() };
    }
}

/// # Safety
/// Caller must own the active session's projection or publication failure path (or an isolated
/// test owning combat-engagement-refresh observation) when recording lost refresh output.
pub unsafe fn lost_output(entries: usize) {
    if !foreign_test() {
        // SAFETY: Caller owns the combat-engagement-refresh projection or publication failure path.
        unsafe { LEDGER.lost_output(entries) };
    }
}

/// # Safety
/// Caller must run on the admitted hourly capture boundary as the sole consumer advancing
/// combat-engagement-refresh observation (or an isolated test owning observation).
pub unsafe fn boundary(clock: Option<Clock>) {
    if !foreign_test() {
        // SAFETY: Caller runs on the admitted hourly capture boundary for combat-engagement-refresh observation.
        unsafe { LEDGER.boundary(clock) };
    }
}

/// # Safety
/// Caller must be the admitted hourly capture consumer draining combat-engagement-refresh events
/// while observer storage stays live and teardown is excluded.
pub unsafe fn drain(output: &mut Vec<Entry>) -> Result<usize, &'static str> {
    if foreign_test() || UNHOOKED.get().is_some() || !ENABLED.load(Ordering::SeqCst) {
        return Err("combat engagement refresh hooks unavailable (see status unhooked)");
    }
    // SAFETY: Caller holds hourly capture admission as the sole combat-engagement-refresh consumer.
    unsafe { LEDGER.drain(output) }
}

fn read_side_index(
    memory: &impl Memory,
    combat: usize,
    attacker_offset: usize,
    defender_offset: usize,
    combatant: usize,
) -> Result<u8, &'static str> {
    let attacker = combat
        .checked_add(attacker_offset)
        .and_then(|at| engine_native_memory::read::<u64>(memory, at))
        .ok_or("combat engagement refresh combat attacker unreadable")?;
    let defender = combat
        .checked_add(defender_offset)
        .and_then(|at| engine_native_memory::read::<u64>(memory, at))
        .ok_or("combat engagement refresh combat defender unreadable")?;
    if attacker == defender {
        return Err("combat engagement refresh combat sides identical");
    }
    let combatant = combatant as u64;
    if combatant == attacker {
        Ok(0)
    } else if combatant == defender {
        Ok(1)
    } else {
        Err("combat engagement refresh side backlink mismatch")
    }
}

fn identify_side(
    memory: &impl Memory,
    base: usize,
    combatant: usize,
    triggers: u8,
    naval_only: bool,
) -> Result<Entry, &'static str> {
    if combatant == 0 {
        return Err("combat engagement refresh combatant null");
    }
    let vtable = engine_native_memory::read::<u64>(memory, combatant)
        .ok_or("combat engagement refresh combatant unreadable")?;
    let naval_vtable = engine_sites::at(base, cnaval_combatant::VTABLE_RVA)
        .ok_or("combat engagement refresh naval combatant vtable withheld")?
        as u64;
    let is_naval = if vtable == naval_vtable {
        true
    } else if naval_only {
        return Err("combat engagement refresh naval combatant unauthenticated");
    } else {
        let land_vtable = engine_sites::at(base, cland_combatant::VTABLE_RVA)
            .ok_or("combat engagement refresh land combatant vtable withheld")?
            as u64;
        let border_vtable = engine_sites::at(base, cland_border_war_combatant::VTABLE_RVA)
            .ok_or("combat engagement refresh border war combatant vtable withheld")?
            as u64;
        if vtable != land_vtable && vtable != border_vtable {
            return Err("combat engagement refresh combatant unauthenticated");
        }
        false
    };
    let combat_offset = if is_naval {
        cnaval_combatant::COMBAT
    } else {
        cland_combatant::COMBAT
    };
    let combat = combatant
        .checked_add(combat_offset)
        .and_then(|at| engine_native_memory::read::<u64>(memory, at))
        .and_then(|pointer| usize::try_from(pointer).ok())
        .filter(|&pointer| pointer != 0)
        .ok_or("combat engagement refresh parent combat unreadable")?;
    let combat_vtable = engine_native_memory::read::<u64>(memory, combat)
        .ok_or("combat engagement refresh parent combat vtable unreadable")?;
    if is_naval {
        let expected = engine_sites::at(base, cnaval_combat::VTABLE_RVA)
            .ok_or("combat engagement refresh naval combat vtable withheld")?
            as u64;
        if combat_vtable != expected {
            return Err("combat engagement refresh naval combat unauthenticated");
        }
        let handle = combat
            .checked_add(cnaval_combat::HANDLE)
            .and_then(|at| engine_native_memory::read::<u64>(memory, at))
            .filter(|&handle| handle != 0)
            .ok_or("combat engagement refresh naval combat handle unreadable")?;
        let side = read_side_index(
            memory,
            combat,
            cnaval_combat::ATTACKER,
            cnaval_combat::DEFENDER,
            combatant,
        )?;
        let viewer = read_local_viewing_country(memory, base)?;
        Ok(Entry {
            kind: CombatEngagementRefreshRow::NAVAL_SIDE,
            target: handle,
            side,
            viewer,
            triggers,
        })
    } else {
        let land_vtable = engine_sites::at(base, cland_combat::VTABLE_RVA)
            .ok_or("combat engagement refresh land combat vtable withheld")?
            as u64;
        let border_vtable = engine_sites::at(base, cland_border_war_combat::VTABLE_RVA)
            .ok_or("combat engagement refresh border war combat vtable withheld")?
            as u64;
        let expected_body = if combat_vtable == land_vtable {
            engine_sites::at(base, cland_combat::BODY_VTABLE_RVA)
                .ok_or("combat engagement refresh land combat body vtable withheld")?
                as u64
        } else if combat_vtable == border_vtable {
            engine_sites::at(base, cland_border_war_combat::BODY_VTABLE_RVA)
                .ok_or("combat engagement refresh border war combat body vtable withheld")?
                as u64
        } else {
            return Err("combat engagement refresh land combat unauthenticated");
        };
        let body_vtable = combat
            .checked_add(cland_combat::BODY)
            .and_then(|at| engine_native_memory::read::<u64>(memory, at))
            .ok_or("combat engagement refresh land combat body unreadable")?;
        if body_vtable != expected_body {
            return Err("combat engagement refresh land combat body unauthenticated");
        }
        let handle = combat
            .checked_add(cland_combat::HANDLE)
            .and_then(|at| engine_native_memory::read::<u64>(memory, at))
            .filter(|&handle| handle != 0)
            .ok_or("combat engagement refresh land combat handle unreadable")?;
        let side = read_side_index(
            memory,
            combat,
            cland_combat::ATTACKER,
            cland_combat::DEFENDER,
            combatant,
        )?;
        let viewer = read_local_viewing_country(memory, base)?;
        Ok(Entry {
            kind: CombatEngagementRefreshRow::LAND_SIDE,
            target: handle,
            side,
            viewer,
            triggers,
        })
    }
}

fn identify_controller_target(
    memory: &impl Memory,
    command: usize,
) -> Result<Option<Entry>, &'static str> {
    if command == 0 {
        return Err("combat engagement refresh controller command null");
    }
    let target = command
        .checked_add(native::CHANGE_CONTROLLER_TARGET)
        .and_then(|at| engine_native_memory::read::<u32>(memory, at))
        .ok_or("combat engagement refresh controller target unreadable")?;
    if (target as i32) <= 0 {
        return Ok(None);
    }
    Ok(Some(Entry {
        kind: CombatEngagementRefreshRow::CONTROLLER_TARGET,
        target: u64::from(target),
        side: 0,
        viewer: 0,
        triggers: CombatEngagementRefreshRow::TRIGGER_RECORDED,
    }))
}

fn read_local_viewing_country(memory: &impl Memory, base: usize) -> Result<u32, &'static str> {
    let game = engine_sites::at(base, engine_native::cgame_state::SINGLETON_RVA)
        .and_then(|at| engine_native_memory::read::<u64>(memory, at))
        .and_then(|pointer| usize::try_from(pointer).ok())
        .filter(|&pointer| pointer != 0)
        .ok_or("combat engagement refresh game state unreadable")?;
    let [country, observer] = engine_native::cgame_state::local_player(memory, game)
        .map_err(|_| "combat engagement refresh local viewer unreadable")?;
    let raw = if (country as i32) > 0 {
        country
    } else if (observer as i32) > 0 {
        observer
    } else {
        0
    };
    Ok(raw)
}

fn identify_all_combats(
    memory: &impl Memory,
    base: usize,
    manager: usize,
) -> Result<Option<Entry>, &'static str> {
    if manager == 0 {
        return Err("combat engagement refresh combat manager null");
    }
    let expected = engine_sites::at(base, native::COMBAT_MANAGER_VTABLE_RVA)
        .ok_or("combat engagement refresh combat manager vtable withheld")?
        as u64;
    let vtable = engine_native_memory::read::<u64>(memory, manager)
        .ok_or("combat engagement refresh combat manager unreadable")?;
    if vtable != expected {
        return Err("combat engagement refresh combat manager unauthenticated");
    }
    let target = u64::from(read_local_viewing_country(memory, base)?);
    Ok(Some(Entry {
        kind: CombatEngagementRefreshRow::LOCAL_ALL_SIDES,
        target,
        side: 0,
        viewer: 0,
        triggers: CombatEngagementRefreshRow::TRIGGER_RECORDED,
    }))
}

fn read_manager_cached_viewer(
    memory: &impl Memory,
    base: usize,
    manager: usize,
) -> Result<u32, &'static str> {
    if manager == 0 {
        return Err("combat engagement refresh combat manager null");
    }
    let expected = engine_sites::at(base, native::COMBAT_MANAGER_VTABLE_RVA)
        .ok_or("combat engagement refresh combat manager vtable withheld")?
        as u64;
    let vtable = engine_native_memory::read::<u64>(memory, manager)
        .ok_or("combat engagement refresh combat manager unreadable")?;
    if vtable != expected {
        return Err("combat engagement refresh combat manager unauthenticated");
    }
    manager
        .checked_add(native::COMBAT_MANAGER_CACHED_VIEWER)
        .and_then(|at| engine_native_memory::read::<u32>(memory, at))
        .ok_or("combat engagement refresh combat manager viewer unreadable")
}

fn identify_hourly_viewer_change(before: u32, after: u32) -> Option<Entry> {
    (before != after).then_some(Entry {
        kind: CombatEngagementRefreshRow::LOCAL_ALL_SIDES,
        target: if (after as i32) > 0 {
            u64::from(after)
        } else {
            0
        },
        side: 0,
        viewer: 0,
        triggers: CombatEngagementRefreshRow::TRIGGER_RECORDED
            | CombatEngagementRefreshRow::TRIGGER_CACHE_WRITE,
    })
}

thread_local! {
    static DEPTH: Cell<usize> = const { Cell::new(0) };
}

struct FlightGuard {
    entered_ledger: bool,
    observe: bool,
    completed: bool,
}

impl FlightGuard {
    fn enter(observe: bool) -> Self {
        FLIGHTS.fetch_add(1, Ordering::SeqCst);
        let outer = DEPTH.with(|depth| {
            let current = depth.get();
            depth.set(current + 1);
            current == 0
        });
        if outer {
            LEDGER.enter();
        }
        Self {
            entered_ledger: outer,
            observe,
            completed: false,
        }
    }
}

impl Drop for FlightGuard {
    fn drop(&mut self) {
        DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
        if !self.completed {
            if self.observe && ENABLED.load(Ordering::SeqCst) {
                LEDGER.lost_events_unknown.fetch_add(1, Ordering::Relaxed);
                LEDGER.refuse("combat engagement refresh native call unwound");
            }
            if self.entered_ledger {
                LEDGER.leave();
            }
            return;
        }
        if self.entered_ledger {
            LEDGER.leave();
        }
        FLIGHTS.fetch_sub(1, Ordering::SeqCst);
    }
}

fn commit_observation(
    site_key: usize,
    object: usize,
    generation: u64,
    outcome: Result<Option<Entry>, &'static str>,
) {
    if !ENABLED.load(Ordering::SeqCst) {
        return;
    }
    if LEDGER.poisoned.load(Ordering::SeqCst) || crate::allocation::failed() {
        LEDGER.attempt();
        LEDGER.lost_events_unknown.fetch_add(1, Ordering::Relaxed);
        return;
    }
    if generation != crate::world_lifetime::generation() || crate::world_lifetime::invalidating() {
        LEDGER.attempt();
        LEDGER.lost_events_unknown.fetch_add(1, Ordering::Relaxed);
        LEDGER.refuse("combat engagement refresh native world awaits hourly boundary");
        return;
    }
    match outcome {
        Ok(Some(entry)) => {
            LEDGER.attempt();
            let result = LEDGER
                .claim((site_key, object))
                .and_then(|token| LEDGER.complete(token, Ok(Some(entry))));
            if let Err(reason) = result {
                LEDGER.lost_events_unknown.fetch_add(1, Ordering::Relaxed);
                LEDGER.refuse(reason);
            }
        }
        Ok(None) => {
            LEDGER.zero_writes.fetch_add(1, Ordering::Relaxed);
        }
        Err(reason) => {
            LEDGER.attempt();
            LEDGER.lost_events_unknown.fetch_add(1, Ordering::Relaxed);
            LEDGER.refuse(reason);
        }
    }
}

type NativeFunction = unsafe extern "system-unwind" fn(usize, usize, usize, usize) -> usize;

fn execute_observed<T>(
    site: usize,
    object: usize,
    prepare: impl FnOnce() -> Result<T, &'static str>,
    original: impl FnOnce() -> usize,
    finish: impl FnOnce(T) -> Result<Option<Entry>, &'static str>,
) -> usize {
    let timing = crate::hook_timing::enter(crate::hook_timing::Family::CombatEngagementRefreshes);
    let observe = ENABLED.load(Ordering::SeqCst);
    let mut flight = FlightGuard::enter(observe);
    let generation = crate::world_lifetime::generation();
    let pre = if observe {
        if crate::world_lifetime::invalidating() {
            Some(Err("combat engagement refresh native world awaits hourly boundary"))
        } else {
            Some(prepare())
        }
    } else {
        None
    };
    let result = timing.original(original);
    flight.completed = true;
    if let Some(pre) = pre {
        let outcome = pre.and_then(finish);
        commit_observation(site, object, generation, outcome);
    }
    result
}

fn run_observed(
    site: usize,
    rcx: usize,
    rdx: usize,
    r8: usize,
    r9: usize,
    read: impl FnOnce(&engine_native_memory::memory::LiveMemory, usize) -> Result<Option<Entry>, &'static str>,
) -> usize {
    execute_observed(
        site,
        rcx,
        || {
            // SAFETY: live read occurs inside the native game callback on the paused object pointer.
            let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
            let base = BASE.load(Ordering::Relaxed);
            read(&memory, base)
        },
        || {
            // SAFETY: trampoline address was stored during hook construction before publication.
            let original: NativeFunction =
                unsafe { std::mem::transmute(ORIGINAL[site].load(Ordering::Acquire)) };
            // SAFETY: forwarding the original native arguments to the hooked function trampoline.
            unsafe { original(rcx, rdx, r8, r9) }
        },
        Ok,
    )
}

unsafe extern "system-unwind" fn add_unit(
    combatant: usize,
    unit: usize,
    r8: usize,
    r9: usize,
) -> usize {
    let _hook = crate::hook_timing::label();
    run_observed(0, combatant, unit, r8, r9, |memory, base| {
        identify_side(
            memory,
            base,
            combatant,
            CombatEngagementRefreshRow::TRIGGER_RECORDED,
            false,
        )
        .map(Some)
    })
}

unsafe extern "system-unwind" fn remove_unit(
    combatant: usize,
    unit: usize,
    r8: usize,
    r9: usize,
) -> usize {
    let _hook = crate::hook_timing::label();
    run_observed(1, combatant, unit, r8, r9, |memory, base| {
        identify_side(
            memory,
            base,
            combatant,
            CombatEngagementRefreshRow::TRIGGER_UNITS,
            false,
        )
        .map(Some)
    })
}

unsafe extern "system-unwind" fn naval_add_transfer(
    combatant: usize,
    transfer: usize,
    r8: usize,
    r9: usize,
) -> usize {
    let _hook = crate::hook_timing::label();
    run_observed(2, combatant, transfer, r8, r9, |memory, base| {
        identify_side(
            memory,
            base,
            combatant,
            CombatEngagementRefreshRow::TRIGGER_RECORDED,
            true,
        )
        .map(Some)
    })
}

unsafe extern "system-unwind" fn change_controller(
    command: usize,
    rdx: usize,
    r8: usize,
    r9: usize,
) -> usize {
    let _hook = crate::hook_timing::label();
    run_observed(3, command, rdx, r8, r9, |memory, _base| {
        identify_controller_target(memory, command)
    })
}

unsafe extern "system-unwind" fn update_all_combats(
    manager: usize,
    rdx: usize,
    r8: usize,
    r9: usize,
) -> usize {
    let _hook = crate::hook_timing::label();
    run_observed(4, manager, rdx, r8, r9, |memory, base| {
        identify_all_combats(memory, base, manager)
    })
}

unsafe extern "system-unwind" fn hourly_update(
    manager: usize,
    rdx: usize,
    r8: usize,
    r9: usize,
) -> usize {
    let _hook = crate::hook_timing::label();
    execute_observed(
        5,
        manager,
        || {
            // SAFETY: live read occurs inside the native game callback on the paused manager pointer.
            let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
            let base = BASE.load(Ordering::Relaxed);
            read_manager_cached_viewer(&memory, base, manager)
        },
        || {
            // SAFETY: trampoline address was stored during hook construction before publication.
            let original: NativeFunction =
                unsafe { std::mem::transmute(ORIGINAL[5].load(Ordering::Acquire)) };
            // SAFETY: forwarding the original native arguments to the hooked function trampoline.
            unsafe { original(manager, rdx, r8, r9) }
        },
        |before| {
            // SAFETY: live read occurs immediately after the native hourly update returns on the live manager.
            let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
            let base = BASE.load(Ordering::Relaxed);
            let after = read_manager_cached_viewer(&memory, base, manager)?;
            Ok(identify_hourly_viewer_change(before, after))
        },
    )
}

const REQUIRED_VTABLES: [engine_sites::Rva; 9] = [
    cland_combatant::VTABLE_RVA,
    cland_border_war_combatant::VTABLE_RVA,
    cnaval_combatant::VTABLE_RVA,
    cland_combat::VTABLE_RVA,
    cland_combat::BODY_VTABLE_RVA,
    cland_border_war_combat::VTABLE_RVA,
    cland_border_war_combat::BODY_VTABLE_RVA,
    cnaval_combat::VTABLE_RVA,
    native::COMBAT_MANAGER_VTABLE_RVA,
];

fn begin_enable_transition(enabled: bool) -> bool {
    let was_enabled = ENABLED.load(Ordering::SeqCst);
    if !enabled {
        ENABLED.store(false, Ordering::SeqCst);
        if was_enabled {
            // SAFETY: Hook disable transition owns invalidating in-flight refresh observation.
            unsafe { LEDGER.lost_drain() };
        }
    }
    was_enabled
}

fn finish_enable_transition(was_enabled: bool, enabled: bool, has_hooks: bool) {
    let now_enabled = enabled && has_hooks;
    if now_enabled && !was_enabled {
        // SAFETY: Hook enable transition owns invalidating any pre-enable partial interval.
        unsafe { LEDGER.lost_drain() };
    }
    ENABLED.store(now_enabled, Ordering::SeqCst);
}



pub struct Hooks {
    hooks: Vec<Hook>,
}

impl Hooks {
    /// # Safety
    /// The memory source and base must identify the authenticated executable in
    /// this process. The caller owns this family exclusively and must restore
    /// its hooks and quiesce native calls before releasing code or unloading.
    pub unsafe fn new(_memory: &impl Memory, base: usize) -> Self {
        BASE.store(base, Ordering::Relaxed);
        let callbacks = [
            add_unit as *const () as usize,
            remove_unit as *const () as usize,
            naval_add_transfer as *const () as usize,
            change_controller as *const () as usize,
            update_all_combats as *const () as usize,
            hourly_update as *const () as usize,
        ];
        let install = || -> Result<Vec<Hook>, &'static str> {
            engine_sites::at(base, engine_native::cgame_state::SINGLETON_RVA)
                .ok_or("combat engagement refresh game state singleton withheld on this build")?;
            for rva in REQUIRED_VTABLES {
                engine_sites::at(base, rva)
                    .ok_or("combat engagement refresh vtable withheld on this build")?;
            }
            for site in &native::MUTATIONS {
                crate::located(base, site.rva)?;
            }
            let mut hooks = Vec::with_capacity(native::MUTATIONS.len());
            for (index, site) in native::MUTATIONS.iter().enumerate() {
                let code = engine_sites::hook(base, site.rva)?;
                // SAFETY: code address and sentinel were verified against the live executable image.
                let hook =
                    unsafe { Hook::new(code.address, callbacks[index], code.sentinel::<16>()?) }
                        .map_err(|_| "combat engagement refresh hook construction failed")?;
                ORIGINAL[index].store(hook.trampoline(), Ordering::Release);
                hooks.push(hook);
            }
            Ok(hooks)
        };
        match install() {
            Ok(hooks) => {
                INSTALLED.store(true, Ordering::Release);
                Self { hooks }
            }
            Err(reason) => {
                crate::hook::installation::refused(
                    crate::hook::installation::Kind::Construction,
                    None,
                    reason,
                );
                let _ = UNHOOKED.set(reason);
                Self { hooks: Vec::new() }
            }
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) -> Result<bool, &'static str> {
        let was_enabled = begin_enable_transition(enabled);
        if !Hook::set_family_enabled_shared(&mut self.hooks, enabled)
            .map_err(|_| "combat engagement refresh hook state change failed")?
        {
            return Ok(false);
        }
        finish_enable_transition(was_enabled, enabled, !self.hooks.is_empty());
        Ok(true)
    }

    pub fn executable_ranges(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.hooks.iter().flat_map(Hook::executable_ranges)
    }
}
