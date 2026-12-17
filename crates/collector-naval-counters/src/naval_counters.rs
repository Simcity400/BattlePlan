use crate::{
    clock::qpc,
    table_capture::{Arena, CaptureRows, grow_capacity},
    table_conversion::{table, unavailable},
};
use engine_allocation::{collect_vec, copy_vec, owned_vec};
use collector_observers::fleet_region_changes::Certificate as FleetCertificate;
use engine_native_memory::{Memory, walk::Outcome};
use engine_native::{cfleet, ctask_force, cunit::FirstCombatMemo};
use replay_data::{
    rows::FleetCounterInputRow, rows::FreshTaskForceCounterEta, rows::NavalEngagementTarget,
    rows::NavalPortMissionInputs, rows::NavalSearcher, rows::Recorded, rows::TableId,
    rows::TaskForceCounterInputRow, rows::TaskForceMapMotionRow, rows::TaskForceMissionRow,
    rows::tables,
};
use replay_frame::frame::TableView;

pub const N: usize = 4;
pub const TABLES: [TableId; N] = [
    TableId::TaskForceCounterInputs,
    TableId::FleetCounterInputs,
    TableId::TaskForceMapMotion,
    TableId::TaskForceMissions,
];

static ARROW_REFUSALS: [std::sync::atomic::AtomicU64; 6] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 6];

static FRESH_REFUSALS: [std::sync::atomic::AtomicU64; 6] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 6];


fn task_gather_enabled() -> bool {
    true
}

static PHASES: [std::sync::atomic::AtomicU64; 5] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 5];

static WORLD_HOLDS: [std::sync::atomic::AtomicU64; 6] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 6];

#[derive(Clone, Copy)]
pub struct Holds {
    pub world: Option<u64>,
    pub fleets: ctask_force::Certify,
}

fn unobserved(_: usize) -> Option<(u64, u64)> {
    None
}

impl Holds {
    pub const NONE: Self = Self {
        world: None,
        fleets: unobserved,
    };
}

pub fn phase_data() -> impl serde::Serialize {
    let load = |index: usize| PHASES[index].load(std::sync::atomic::Ordering::Relaxed);
    let held = |index: usize| WORLD_HOLDS[index].load(std::sync::atomic::Ordering::Relaxed);
    let mut frequency = 0;
    let hz = unsafe {
        windows_sys::Win32::System::Performance::QueryPerformanceFrequency(&raw mut frequency)
    } != 0;
    let ns = |ticks: u64| {
        (hz && frequency > 0)
            .then(|| (u128::from(ticks) * 1_000_000_000 / frequency as u128) as u64)
    };
    crate::status::status!({
        "captures": load(0),
        "task_forces": load(1),
        "walk_ns": ns(load(2)),
        "missions_ns": ns(load(3)),
        "motion_ns": ns(load(4)),
        "fresh_eta_task_forces": engine_native::ctask_force::FRESH_ETA[0]
            .load(std::sync::atomic::Ordering::Relaxed),
        "fresh_eta_ns": ns(engine_native::ctask_force::FRESH_ETA[1]
            .load(std::sync::atomic::Ordering::Relaxed)),
        "world_holds": {
            "region_ids_held": held(0),
            "region_ids_read": held(1),
            "locations_held": held(2),
            "locations_read": held(3),
            "fleet_leaders_carried": held(4),
            "fleet_leaders_read": held(5),
        },
        "scope": "cumulative since attach: the counter walk's captures, task forces visited (each task force's fields gathered in one guarded call after its identity read), and the whole walk's time with the part spent in the mission reader and the motion reader, of which fresh_eta_ns is the fresh ETA graph (every motion capture since attach, counted in fresh_eta_task_forces); the rest is the fleet and task-force census, counter, cached-name, supply and port-mission reads; world_holds counts mission region ids and fresh ETA location region and terrain answered from those held for the native world occurrence and those read (an unobserved world, a new world or a failed Ordinary family holds none), and fresh ETA fleet leaders served while the fleet's leader-binding certificate and the leader's naval tree certificate, each taken before its read, hold, and those read",
    })
}

pub fn fresh_eta_data() -> impl serde::Serialize {
    crate::status::status!({
        "base_speed_refused": FRESH_REFUSALS[0].load(std::sync::atomic::Ordering::Relaxed),
        "speed_modifier_refused": FRESH_REFUSALS[1].load(std::sync::atomic::Ordering::Relaxed),
        "terrain_class_refused": FRESH_REFUSALS[2].load(std::sync::atomic::Ordering::Relaxed),
        "modified_range_refused": FRESH_REFUSALS[3].load(std::sync::atomic::Ordering::Relaxed),
        "exiled_refused": FRESH_REFUSALS[4].load(std::sync::atomic::Ordering::Relaxed),
        "strategic_redeployment_refused": FRESH_REFUSALS[5].load(std::sync::atomic::Ordering::Relaxed),
        "scope": "cumulative component refusals in current-hour task-force counter ETA demand; old motion remains available",
    })
}

pub fn movement_arrow_data() -> impl serde::Serialize {
    crate::status::status!({
        "movement_numerator_refused": ARROW_REFUSALS[0].load(std::sync::atomic::Ordering::Relaxed),
        "retreat_refused": ARROW_REFUSALS[1].load(std::sync::atomic::Ordering::Relaxed),
        "withdrawal_refused": ARROW_REFUSALS[2].load(std::sync::atomic::Ordering::Relaxed),
        "naval_transfer_refused": ARROW_REFUSALS[3].load(std::sync::atomic::Ordering::Relaxed),
        "combat_links_refused": ARROW_REFUSALS[4].load(std::sync::atomic::Ordering::Relaxed),
        "cached_name_refused": ARROW_REFUSALS[5].load(std::sync::atomic::Ordering::Relaxed),
        "scope": "cumulative field-local task-force movement, combat-link and cached-name refusals; established counter and motion fields remain available",
    })
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Capacities {
    task_forces: usize,
    fleets: usize,
    rosters: usize,
    motion: usize,
    paths: usize,
    missions: usize,
    regions: usize,
    names: usize,
    supply_origins: usize,
    port_searchers: usize,
    port_avoided: usize,
    port_bytes: usize,
    port_answers: usize,
}

collector_primitives::capacity_max!(Capacities {
    task_forces,
    fleets,
    rosters,
    motion,
    paths,
    missions,
    regions,
    names,
    supply_origins,
    port_searchers,
    port_avoided,
    port_bytes,
    port_answers,
});

impl Capacities {
    /// # Safety
    /// Run only against the authenticated session image while fleet-region watches remain live for
    /// the active session (or an isolated test) and `WatchRegistry::release` is excluded.
    pub unsafe fn presize(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
    ) -> Result<(), &'static str> {
        let countries = engine_native::ccountry::Reader::new(memory, base, state)?;
        let mut demand = *self;
        let mut fleets = 0_usize;
        let mut tasks = 0_usize;
        let mut paths = 0_usize;
        let mut regions = 0_usize;
        let mut names = 0_usize;
        let mut origins = 0_usize;
        let mut port = ctask_force::port_mission::Demand::default();
        let mut refusal = None;
        let add = |total: &mut usize, count: usize| {
            *total = total
                .checked_add(count)
                .ok_or("naval counter sizing overflow")?;
            Ok::<(), &'static str>(())
        };
        cfleet::visit_task_forces(memory, base, &countries, |visit| {
            match visit {
                cfleet::Visit::Fleet { .. } => add(&mut fleets, 1)?,
                cfleet::Visit::TaskForce(task, _) => {
                    add(&mut tasks, 1)?;
                    for offset in [
                        engine_native::cunit::ORDINARY_ROUTE_DATA,
                        engine_native::cunit::ALTERNATE_ROUTE_DATA,
                    ] {
                        let array = task
                            .task
                            .checked_add(offset)
                            .and_then(|at| engine_native_memory::cpdx_array::Array::read(memory, at, 4))
                            .ok_or("task-force route sizing header unreadable or invalid")?;
                        add(&mut paths, array.count as usize)?;
                    }
                    let array = task
                        .task
                        .checked_add(ctask_force::NAVAL_MISSION)
                        .and_then(|root| {
                            root.checked_add(engine_native_parts::cnaval_mission::ACCESSIBLE_REGIONS)
                        })
                        .and_then(|at| engine_native_memory::cpdx_array::Array::read(memory, at, 8))
                        .ok_or("task-force region sizing header unreadable or invalid")?;
                    add(&mut regions, array.count as usize)?;
                    let observed =
                        ctask_force::port_mission::demand(memory, base, task.task, task.kind);
                    add(&mut port.searchers, observed.searchers)?;
                    add(&mut port.avoided, observed.avoided)?;
                    add(&mut port.bytes, observed.bytes)?;
                    add(&mut port.references, observed.references)?;
                    if let Some(reason) = observed.refusal {
                        refusal.get_or_insert(reason);
                    }
                    for result in [
                        ctask_force::cached_name_demand(memory, base, task.task, task.id)
                            .and_then(|count| add(&mut names, count)),
                        engine_native_parts::cunit_supply_inputs::origin_demand(memory, task.task)
                            .map_err(|failure| failure.reason())
                            .and_then(|count| add(&mut origins, count)),
                    ] {
                        if let Err(reason) = result {
                            refusal.get_or_insert(reason);
                        }
                    }
                }
            }
            Ok(())
        })?;
        demand.task_forces = demand.task_forces.max(tasks);
        demand.fleets = demand.fleets.max(fleets);
        // SAFETY: Caller guarantees live fleet-region watches with `release` excluded.
        unsafe {
            collector_observers::fleet_region_changes::demand(fleets);
            collector_observers::fleet_region_changes::presize();
        }
        demand.rosters = demand.rosters.max(tasks);
        demand.motion = demand.motion.max(tasks);
        demand.paths = demand.paths.max(paths);
        demand.missions = demand.missions.max(tasks);
        demand.regions = demand.regions.max(regions);
        demand.names = demand.names.max(names);
        demand.supply_origins = demand.supply_origins.max(origins);
        demand.raise_for_port(port)?;
        *self = demand;
        refusal.map_or(Ok(()), Err)
    }

    pub fn raise_for_names(&mut self, rows: usize, bytes: usize) {
        self.task_forces = self.task_forces.max(rows);
        self.names = self.names.max(bytes);
    }

    pub fn raise_for_supply_origins(&mut self, origins: usize) {
        self.supply_origins = self.supply_origins.max(origins);
    }

    pub fn raise_for_port(
        &mut self,
        demand: engine_native::ctask_force::port_mission::Demand,
    ) -> Result<(), &'static str> {
        self.port_searchers = self.port_searchers.max(demand.searchers);
        self.port_avoided = self.port_avoided.max(demand.avoided);
        self.port_bytes = self.port_bytes.max(demand.bytes);
        let answers = engine_native::ctask_force::port_mission::reference_slots(demand.references)
            .ok_or("port reference sizing overflow")?;
        self.port_answers = self.port_answers.max(answers);
        Ok(())
    }
}

#[derive(Clone)]
struct HeldFleetRegions {
    pointer: usize,
    certificate: Option<FleetCertificate>,
    regions: Option<std::sync::Arc<Vec<u32>>>,
}

fn observe_fleet_regions(
    store: &mut std::collections::BTreeMap<u64, HeldFleetRegions>,
    pointer: usize,
    id: u64,
    before_header: Option<FleetCertificate>,
    mut certificate: impl FnMut() -> Option<FleetCertificate>,
    read: impl FnOnce() -> Result<Vec<u32>, &'static str>,
) -> Option<(usize, usize)> {
    let after_header = certificate();
    let header_certified = before_header.is_some() && before_header == after_header;
    if header_certified
        && store
            .get(&id)
            .is_some_and(|held| held.pointer == pointer && held.certificate == before_header)
    {
        return None;
    }
    let bytes = |held: &HeldFleetRegions| {
        held.regions
            .as_ref()
            .map_or(0, |rows| rows.capacity() * size_of::<u32>())
            + size_of::<HeldFleetRegions>()
    };
    let previous = store.get(&id).map_or(0, bytes);
    let regions = header_certified
        .then(|| read().ok())
        .flatten()
        .map(std::sync::Arc::new);
    let after = certificate();
    let certified = header_certified && before_header == after;
    let regions = certified.then_some(regions).flatten();
    let held = HeldFleetRegions {
        pointer,
        certificate: certified.then_some(after).flatten(),
        regions,
    };
    let next = bytes(&held);
    store.insert(id, held);
    Some((previous, next))
}

pub struct Captured {
    owned_pending: bool,
    fleet_regions: std::collections::BTreeMap<u64, HeldFleetRegions>,
    fleet_region_bytes: usize,
    last_fleet_regions_quiet: Option<(u64, u64)>,
    skipped_fleet_regions: Vec<(usize, u64, engine_native_memory::cpdx_array::Array)>,
    task_forces: CaptureRows<ctask_force::CounterRow>,
    fleets: CaptureRows<cfleet::CounterRow>,
    rosters: Arena<u64>,
    motion: CaptureRows<ctask_force::MapMotionRow>,
    paths: Arena<u32>,
    combats: FirstCombatMemo,
    missions: CaptureRows<ctask_force::MissionRow>,
    regions: Arena<u32>,
    names: Arena<u8>,
    supply_origins: Arena<engine_native_parts::cunit_supply_inputs::Origin>,
    port_searchers: Arena<ctask_force::port_mission::Searcher>,
    port_avoided: Arena<Option<engine_native::cname_group_member::Span>>,
    port_bytes: Arena<u8>,
    port_answers: Arena<ctask_force::port_mission::ReferenceAnswer>,
    censuses: CensusStore,
    region_ids: ctask_force::WorldIds,
    locations: ctask_force::WorldHold<(u32, usize)>,
    terrains: ctask_force::WorldTerrainCache,
    fleet_leaders: ctask_force::FleetLeaders,
}

#[derive(Default)]
struct CensusStore {
    held: Vec<ctask_force::HeldCensus>,
    serve: Vec<ctask_force::HeldCensus>,
    log: Vec<ctask_force::HeldCensus>,
}

fn held_census(
    sorted: &[ctask_force::HeldCensus],
    identity: &ctask_force::CensusIdentity,
) -> Option<ctask_force::HeldCensus> {
    sorted
        .binary_search_by_key(identity, ctask_force::HeldCensus::identity)
        .ok()
        .map(|index| sorted[index])
}

impl CensusStore {
    fn prepare(&mut self) {
        self.serve.clear();
        std::mem::swap(&mut self.held, &mut self.serve);
        self.log.clear();
    }

    fn finish(
        &mut self,
        complete: bool,
        certificate: impl Fn(usize) -> Option<ctask_force::Certificate>,
    ) -> u64 {
        let mut served = 0_u64;
        self.log
            .sort_unstable_by_key(ctask_force::HeldCensus::identity);
        self.log.dedup_by_key(|census| census.identity());
        self.held.clear();
        if complete
            && engine_allocation::advisory(|| {
                engine_allocation::reserve(&mut self.held, self.log.len())
            })
            .is_ok()
        {
            for census in &self.log {
                if held_census(&self.serve, &census.identity())
                    .is_some_and(|held| held.certificate == census.certificate)
                {
                    served += 1;
                }
                if certificate(census.receiver) == Some(census.certificate) {
                    self.held.push(*census);
                }
            }
        }
        self.serve.clear();
        served
    }

    fn forget(&mut self) {
        self.held.clear();
        self.serve.clear();
        self.log.clear();
    }

    fn allocated_bytes(&self) -> usize {
        (self.held.capacity() + self.serve.capacity() + self.log.capacity())
            * size_of::<ctask_force::HeldCensus>()
    }
}
impl Captured {
    pub fn vacant() -> Self {
        // SAFETY: Zero fleet capacity neither updates fleet demand nor offers watch storage.
        unsafe { Self::with_capacities(&Capacities::default()) }
    }

    /// # Safety
    /// Allocate only while fleet-region watches remain live for the active session (or an isolated
    /// test) and `WatchRegistry::release` is excluded; `WatchRegistry::offer` atomically swaps
    /// offered tables if frame construction overlaps with sizing.
    pub unsafe fn with_capacities(capacity: &Capacities) -> Self {
        if capacity.fleets != 0 {
            // SAFETY: Caller guarantees live fleet-region watches with `release` excluded.
            unsafe {
                collector_observers::fleet_region_changes::demand(capacity.fleets);
                collector_observers::fleet_region_changes::presize();
            }
        }
        Self {
            owned_pending: false,
            task_forces: CaptureRows::new(capacity.task_forces),
            fleets: CaptureRows::new(capacity.fleets),
            fleet_regions: Default::default(),
            fleet_region_bytes: 0,
            last_fleet_regions_quiet: None,
            skipped_fleet_regions: Vec::new(),
            rosters: Arena::new(capacity.rosters),
            motion: CaptureRows::new(capacity.motion),
            paths: Arena::new(capacity.paths),
            combats: FirstCombatMemo::try_new(capacity.motion)
                .map_err(crate::allocation::io)
                .unwrap_or_default(),
            missions: CaptureRows::new(capacity.missions),
            regions: Arena::new(capacity.regions),
            names: Arena::new(capacity.names),
            supply_origins: Arena::new(capacity.supply_origins),
            port_searchers: Arena::new(capacity.port_searchers),
            port_avoided: Arena::new(capacity.port_avoided),
            port_bytes: Arena::new(capacity.port_bytes),
            censuses: CensusStore::default(),
            port_answers: Arena::new(capacity.port_answers),
            region_ids: Default::default(),
            locations: Default::default(),
            terrains: Default::default(),
            fleet_leaders: Default::default(),
        }
    }
    pub fn forget_censuses(&mut self) {
        self.censuses.forget();
        self.fleet_regions.clear();
        self.fleet_region_bytes = 0;
        self.last_fleet_regions_quiet = None;
        self.region_ids.forget();
        self.locations.forget();
        self.terrains.forget();
        self.fleet_leaders.forget();
    }



    pub fn reset(&mut self) {
        self.decode_owned();
        self.clear_fresh_owner_demands();
        self.task_forces.reset();
        self.fleets.reset();
        self.rosters.reset();
        self.motion.reset();
        self.paths.reset();
        self.combats.clear();
        self.missions.reset();
        self.regions.reset();
        self.names.reset();
        self.supply_origins.reset();
        self.port_searchers.reset();
        self.port_avoided.reset();
        self.port_bytes.reset();
        self.port_answers.reset();
    }
    pub fn allocated_bytes(&self) -> usize {
        self.task_forces.allocated_bytes()
            + self.fleet_region_bytes
            + self.fleets.allocated_bytes()
            + self.rosters.allocated_bytes()
            + self.motion.allocated_bytes()
            + self.paths.allocated_bytes()
            + self.combats.allocated_bytes()
            + self.missions.allocated_bytes()
            + self.regions.allocated_bytes()
            + self.names.allocated_bytes()
            + self.supply_origins.allocated_bytes()
            + self.port_searchers.allocated_bytes()
            + self.port_avoided.allocated_bytes()
            + self.port_bytes.allocated_bytes()
            + self.port_answers.allocated_bytes()
            + self.censuses.allocated_bytes()
            + self.region_ids.allocated_bytes()
            + self.locations.allocated_bytes()
            + self.terrains.allocated_bytes()
            + self.fleet_leaders.allocated_bytes()
    }
    pub fn grow(&mut self, capacity: &mut Capacities) {
        self.task_forces.grow(&mut capacity.task_forces);
        self.fleets.grow(&mut capacity.fleets);
        grow_capacity(&mut capacity.rosters, self.rosters.required);
        self.rosters.grow(&mut capacity.rosters);
        self.motion.grow(&mut capacity.motion);
        grow_capacity(&mut capacity.paths, self.paths.required);
        self.paths.grow(&mut capacity.paths);
        if self
            .combats
            .reserve(capacity.motion)
            .map_err(crate::allocation::io)
            .is_err()
        {
            return;
        }
        self.missions.grow(&mut capacity.missions);
        grow_capacity(&mut capacity.regions, self.regions.required);
        self.regions.grow(&mut capacity.regions);
        self.names.grow(&mut capacity.names);
        self.supply_origins.grow(&mut capacity.supply_origins);
        self.port_searchers.grow(&mut capacity.port_searchers);
        self.port_avoided.grow(&mut capacity.port_avoided);
        self.port_bytes.grow(&mut capacity.port_bytes);
        self.port_answers.grow(&mut capacity.port_answers);
    }
    /// # Safety
    /// Run only during admitted naval capture (or an isolated fixture) while fleet-region watches
    /// remain live and teardown is excluded.
    pub unsafe fn acquire_with_hour(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
        hour: i32,
        modifier_guard: Result<(), &'static str>,
        holds: Holds,
    ) -> [u64; N] {
        self.capture_impl(memory, base, state, Some(hour), modifier_guard, holds, true)
    }


    #[expect(
        clippy::too_many_arguments,
        reason = "the capture takes the modifier guard, holds and deferral beside the read operands"
    )]
    fn capture_impl(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
        hour: Option<i32>,
        modifier_guard: Result<(), &'static str>,
        holds: Holds,
        defer_owned: bool,
    ) -> [u64; N] {
        self.clear_fresh_owner_demands();
        let _reads = crate::read_accounting::table(TABLES[0]);
        let begin = qpc();
        self.region_ids.begin(holds.world);
        self.locations.begin(holds.world);
        self.terrains.begin(holds.world);
        self.fleet_leaders.begin();
        self.combats.clear();
        let tasks = engine_native::cship::SwitchedObject::new(memory, ctask_force::TASK_FIELDS);
        let memory = &tasks;
        let (mut visited, missions_ticks, motion_ticks) = (0_u64, 0_u64, 0_u64);
        self.censuses.prepare();
        let mut motion = ctask_force::MapMotionCollector::new(
            memory,
            base,
            state,
            &mut self.motion.rows,
            &mut self.paths.first,
            &mut self.combats,
        )
        .with_fresh_modifier_guard(modifier_guard)
        .with_censuses(ctask_force::Censuses {
            held: &self.censuses.serve,
            certify: &crate::naval_tree_changes::sequence,
            log: &mut self.censuses.log,
        })
        .with_world_locations(&mut self.locations)
        .with_world_terrains(&mut self.terrains)
        .with_fleet_leaders(
            &mut self.fleet_leaders,
            holds.fleets,
            crate::naval_tree_changes::sequence,
        );
        if let Some(hour) = hour {
            motion = motion.with_fresh_hour(hour);
        }
        let mut missions = ctask_force::MissionCollector::new(
            memory,
            base,
            state,
            &mut self.missions.rows,
            &mut self.regions.first,
        )
        .with_region_ids(&mut self.region_ids);
        let mut names = engine_native::cname_group_member::Names {
            bytes: engine_native_memory::walk::Buffer::Growing(&mut self.names.first),
            len: 0,
            required: 0,
        };
        let mut supply = ctask_force::SupplyOrigins {
            origins: engine_native_memory::walk::Buffer::Growing(&mut self.supply_origins.first),
            len: 0,
            required: 0,
        };
        let mut port = hour.map(|hour| {
            ctask_force::port_mission::Collector::new(
                memory,
                base,
                hour,
                &mut self.port_searchers.first,
                &mut self.port_avoided.first,
                &mut self.port_bytes.first,
                &mut self.port_answers.first,
            )
        });
        let regions_quiet_before = collector_observers::fleet_region_changes::quiet();
        let regions_fast_quiet =
            regions_quiet_before.is_some() && regions_quiet_before == self.last_fleet_regions_quiet;
        self.skipped_fleet_regions.clear();
        let captured = cfleet::walk_counter_inputs_with_port_fleet_and_page_observed(
            memory,
            base,
            state,
            &mut self.fleets.rows,
            &mut self.rosters.first,
            (
                &mut self.task_forces.rows,
                Some(&mut names),
                Some(&mut supply),
                port.as_mut(),
            ),
            (
                |page: &[usize]| task_gather_enabled() && tasks.select_batch(page),
                |pointer: usize| {
                    if task_gather_enabled() {
                        tasks.select(pointer);
                    }
                },
                |pointer: usize, id: u64| {
                    visited += 1;
                    missions.visit(pointer, id);
                },
            ),
            |pointer, id, _original| {
                motion.visit(pointer, id);
            },
            |pointer| {
                if regions_fast_quiet {
                    None
                } else {
                    Some(collector_observers::fleet_region_changes::sequence(pointer))
                }
            },
            |pointer, id, header, before_header| {
                let before_header = match before_header {
                    None => {
                        self.skipped_fleet_regions.push((pointer, id, header));
                        if self.fleet_regions.get(&id).is_some_and(|held| {
                            held.pointer == pointer && held.certificate.is_some()
                        }) {
                            return;
                        }
                        collector_observers::fleet_region_changes::sequence(pointer)
                    }
                    Some(before_header) => before_header,
                };
                if let Some((previous, next)) = observe_fleet_regions(
                    &mut self.fleet_regions,
                    pointer,
                    id,
                    before_header,
                    || collector_observers::fleet_region_changes::sequence(pointer),
                    || cfleet::read_mission_regions(memory, base, header),
                ) {
                    self.fleet_region_bytes = self
                        .fleet_region_bytes
                        .saturating_sub(previous)
                        .saturating_add(next);
                }
            },
        );
        let regions_quiet_after = collector_observers::fleet_region_changes::quiet();
        if regions_quiet_before.is_some() && regions_quiet_after == regions_quiet_before {
            self.last_fleet_regions_quiet = regions_quiet_after;
        } else {
            self.last_fleet_regions_quiet = None;
            for &(pointer, id, header) in &self.skipped_fleet_regions {
                let before_header = collector_observers::fleet_region_changes::sequence(pointer);
                if let Some((previous, next)) = observe_fleet_regions(
                    &mut self.fleet_regions,
                    pointer,
                    id,
                    before_header,
                    || collector_observers::fleet_region_changes::sequence(pointer),
                    || cfleet::read_mission_regions(memory, base, header),
                ) {
                    self.fleet_region_bytes = self
                        .fleet_region_bytes
                        .saturating_sub(previous)
                        .saturating_add(next);
                }
            }
        }

        let port = port
            .map(ctask_force::port_mission::Collector::finish)
            .unwrap_or_default();
        self.port_searchers.len = port.searching_len;
        self.port_searchers.required = port.searching_required;
        self.port_avoided.len = port.avoided_len;
        self.port_avoided.required = port.avoided_required;
        self.port_bytes.len = port.bytes_len;
        self.port_bytes.required = port.bytes_required;
        self.port_answers.required =
            ctask_force::port_mission::reference_slots(port.reference_required)
                .unwrap_or(usize::MAX);
        self.names.len = names.len;
        self.names.required = names.required;
        self.supply_origins.len = supply.len;
        self.supply_origins.required = supply.required;
        let total = qpc().saturating_sub(begin).max(0) as u64;
        for (phase, value) in PHASES
            .iter()
            .zip([1, visited, total, missions_ticks, motion_ticks])
        {
            phase.fetch_add(value, std::sync::atomic::Ordering::Relaxed);
        }
        let failed = match captured.task_forces {
            Outcome::Unavailable { reason } => Some(reason),
            _ => None,
        };
        let walked = motion.finish(failed);
        let served = self.censuses.finish(
            matches!(walked.outcome, Outcome::Rows { .. }),
            crate::naval_tree_changes::sequence,
        );
        crate::naval_tree_changes::censuses(served);
        let registered = missions.finish(failed);
        for (total, value) in WORLD_HOLDS.iter().zip([
            self.region_ids.held,
            self.region_ids.read,
            self.locations.held,
            self.locations.read,
            self.fleet_leaders.carried,
            self.fleet_leaders.read,
        ]) {
            total.fetch_add(value, std::sync::atomic::Ordering::Relaxed);
        }
        self.missions.outcome = registered.outcome;
        self.regions.len = registered.regions_len;
        self.regions.required = registered.required_regions;
        self.task_forces.outcome = captured.task_forces;
        self.fleets.outcome = captured.fleets;
        // SAFETY: Admitted naval capture records measured fleet demand for the live session.
        unsafe { collector_observers::fleet_region_changes::demand(self.fleets.outcome.len()) };
        self.rosters.len = captured.roster_len;
        self.rosters.required = captured.roster_required;
        self.motion.outcome = walked.outcome;
        self.paths.len = walked.paths_len;
        self.paths.required = walked.required_paths;
        self.owned_pending = true;
        if !defer_owned {
            self.decode_owned();
        }
        [qpc().saturating_sub(begin).max(0) as u64, 0, 0, 0]
    }

    pub fn decode_owned(&mut self) {
        if !std::mem::take(&mut self.owned_pending) {
            return;
        }
        let mut arrow_refusals = [0_u64; 6];
        let mut fresh_refusals = [0_u64; 6];
        for row in &self.task_forces.rows[..self.task_forces.outcome.len()] {
            if row.name.is_none() {
                arrow_refusals[5] += 1;
            }
        }
        if !matches!(self.fleets.outcome, Outcome::Rows { .. }) {
            self.fleet_regions.clear();
            self.fleet_region_bytes = 0;
            self.last_fleet_regions_quiet = None;
        }
        if self.fleet_regions.len() > self.fleets.outcome.len().saturating_mul(2) {
            let live: std::collections::BTreeSet<_> = self.fleets.rows[..self.fleets.outcome.len()]
                .iter()
                .map(|row| row.id)
                .collect();
            self.fleet_regions.retain(|id, _| live.contains(id));
            self.fleet_region_bytes = self
                .fleet_regions
                .values()
                .map(|held| {
                    held.regions
                        .as_ref()
                        .map_or(0, |rows| rows.capacity() * size_of::<u32>())
                        + size_of::<HeldFleetRegions>()
                })
                .sum();
        }
        for row in &self.motion.rows[..self.motion.outcome.len()] {
            if let Some(fresh) = row.fresh {
                for (index, refused) in [
                    fresh.base_speed.is_err(),
                    fresh.speed_modifier.is_err(),
                    fresh.terrain_class.is_err(),
                    fresh.modified_range.is_err(),
                    fresh.exiled.is_err(),
                    fresh.strategic_redeployment.is_err(),
                ]
                .into_iter()
                .enumerate()
                {
                    if refused {
                        fresh_refusals[index] += 1;
                    }
                }
            }
            for (index, missing) in [
                row.movement_numerator.is_none(),
                row.retreat.is_none(),
                row.withdrawal.is_none(),
                row.naval_transfer.is_none(),
                row.combat_links.is_none(),
            ]
            .into_iter()
            .enumerate()
            {
                if missing {
                    arrow_refusals[index] += 1;
                }
            }
        }
        for (counter, refused) in FRESH_REFUSALS.iter().zip(fresh_refusals) {
            if refused != 0 {
                counter.fetch_add(refused, std::sync::atomic::Ordering::Relaxed);
            }
        }
        for (counter, refused) in ARROW_REFUSALS.iter().zip(arrow_refusals) {
            if refused != 0 {
                counter.fetch_add(refused, std::sync::atomic::Ordering::Relaxed);
            }
        }
    }
    fn supply_origins(
        &self,
        row: &ctask_force::CounterRow,
    ) -> Option<&[engine_native_parts::cunit_supply_inputs::Origin]> {
        let len = row.supply?.origins_len.ok()?;
        let end = row.supply_origins_start.checked_add(len)?;
        self.supply_origins
            .first
            .get(..self.supply_origins.len)?
            .get(row.supply_origins_start..end)
    }

    fn port_inputs(&self, row: &ctask_force::CounterRow) -> Option<NavalPortMissionInputs> {
        let input = row.port_mission?;
        let span = |(start, len): engine_native::cname_group_member::Span| {
            start.checked_add(len).map(|end| start..end)
        };
        let searching = input.searching.and_then(|range| {
            let records = self
                .port_searchers
                .first
                .get(..self.port_searchers.len)?
                .get(span(range)?)?;
            Some(owned_vec(collect_vec(records.iter().map(|entry| {
                NavalSearcher {
                    reference: entry.reference,
                    resolves: entry.resolves,
                    roster_owner: entry.roster_owner,
                }
            }))))
        });
        let avoided_ship_types = input.avoided_ship_types.and_then(|range| {
            let records = self
                .port_avoided
                .first
                .get(..self.port_avoided.len)?
                .get(span(range)?)?;
            Some(owned_vec(collect_vec(records.iter().map(|entry| {
                let bytes = self
                    .port_bytes
                    .first
                    .get(..self.port_bytes.len)?
                    .get(span((*entry)?)?)?;
                Some(owned_vec(copy_vec(bytes)))
            }))))
        });
        Some(NavalPortMissionInputs {
            sample_hour: replay_data::rows::PacketHour::Host,
            searching,
            engagement_target: input.engagement_target.map(|target| NavalEngagementTarget {
                reference: target.reference,
                resolves: target.resolves,
            }),
            avoided_ship_types,
        })
    }

    pub fn outcomes(&self) -> [Outcome; N] {
        [
            self.task_forces.outcome,
            self.fleets.outcome,
            self.motion.outcome,
            self.missions.outcome,
        ]
    }


    pub fn clear_fresh_owner_demands(&mut self) {
        for row in &mut self.motion.rows {
            row.fresh_owner = None;
        }
    }

    fn port_inputs_match(
        &self,
        row: &ctask_force::CounterRow,
        previous: &Recorded<Option<NavalPortMissionInputs>>,
    ) -> bool {
        let Recorded::Value(previous) = previous else {
            return false;
        };
        match (row.port_mission, previous) {
            (None, None) => true,
            (Some(input), Some(prev)) => {
                if prev.sample_hour != replay_data::rows::PacketHour::Host {
                    return false;
                }
                let target_eq = match (input.engagement_target, &prev.engagement_target) {
                    (None, None) => true,
                    (Some(a), Some(b)) => a.reference == b.reference && a.resolves == b.resolves,
                    _ => false,
                };
                if !target_eq {
                    return false;
                }
                let span = |(start, len): engine_native::cname_group_member::Span| {
                    start.checked_add(len).map(|end| start..end)
                };
                let cur_searchers = input.searching.and_then(|range| {
                    self.port_searchers
                        .first
                        .get(..self.port_searchers.len)?
                        .get(span(range)?)
                });
                let searchers_eq = match (cur_searchers, &prev.searching) {
                    (None, None) => true,
                    (Some(cur), Some(p)) => {
                        cur.len() == p.len()
                            && cur.iter().zip(p).all(|(a, b)| {
                                a.reference == b.reference
                                    && a.resolves == b.resolves
                                    && a.roster_owner == b.roster_owner
                            })
                    }
                    _ => false,
                };
                if !searchers_eq {
                    return false;
                }
                let cur_avoided = input.avoided_ship_types.and_then(|range| {
                    self.port_avoided
                        .first
                        .get(..self.port_avoided.len)?
                        .get(span(range)?)
                });
                match (cur_avoided, &prev.avoided_ship_types) {
                    (None, None) => true,
                    (Some(cur), Some(p)) => {
                        if cur.len() != p.len() {
                            return false;
                        }
                        let Some(port_bytes) = self.port_bytes.first.get(..self.port_bytes.len)
                        else {
                            return false;
                        };
                        cur.iter().zip(p).all(|(entry, prev_entry)| match (entry, prev_entry) {
                            (None, None) => true,
                            (Some(range), Some(prev_bytes)) => span(*range)
                                .and_then(|r| port_bytes.get(r))
                                .is_some_and(|bytes| bytes == prev_bytes.as_slice()),
                            _ => false,
                        })
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    pub fn table_inputs(
        &self,
        mut projection: Option<&mut collector_projection::projection::Projection<'_>>,
    ) -> [replay_frame::frame::TableInput; N] {
        use replay_frame::frame::TableInput;
        let [tasks, fleets, ..] = self.outcomes();
        let names = self.names.first.get(..self.names.len);
        let task_input =
            collector_projection::projection::project_table::<tables::TaskForceCounterInputs, _>(
            projection.as_deref_mut(),
            tasks,
            &self.task_forces.rows,
            |row| u128::from(row.id),
            |row, prev| {
                if prev.task_force != row.id
                    || prev.is_in_regions != row.is_in_regions
                    || prev.running_away != row.running_away
                    || prev.engagement_rule != row.engagement_rule
                    || prev.mission_region_count != row.mission_region_count
                    || prev.bombardment_region != row.bombardment_region
                    || prev.repair_parent != row.repair_parent
                    || prev.detached_activity != row.detached_activity
                    || prev.repair_last_mission != row.repair_last_mission
                    || prev.received_supply_ratio != row.received_supply_ratio
                    || prev.attached_headquarters != row.attached_headquarters
                {
                    return false;
                }
                let cur_name = row.name.and_then(|(start, len)| {
                    names?.get(start..start.checked_add(len)?)
                });
                let name_eq = match (cur_name, &prev.name) {
                    (Some(cur), Recorded::Value(Some(p))) => p.as_slice() == cur,
                    (None, Recorded::Value(None)) => true,
                    _ => false,
                };
                if !name_eq {
                    return false;
                }
                if !super::supply_inputs::matches(row.supply, self.supply_origins(row), &prev.supply)
                {
                    return false;
                }
                self.port_inputs_match(row, &prev.port_mission)
            },
            |row| {
                task(
                    row,
                    names,
                    self.supply_origins(row),
                    self.port_inputs(row),
                )
            },
        );
        let motion = self.motion_input(projection.as_deref_mut());
        let missions = self.mission_input(projection.as_deref_mut());
        let Some(rosters) = self.rosters.first.get(..self.rosters.len) else {
            return [
                task_input,
                TableInput::Sampled(unavailable("fleet roster arena length invalid")),
                motion,
                missions,
            ];
        };
        let fleet_rows = &self.fleets.rows[..fleets.len().min(self.fleets.rows.len())];
        if fleet_rows.iter().any(|r| {
            r.start
                .checked_add(r.len)
                .is_none_or(|end| end > rosters.len())
        }) {
            return [
                task_input,
                TableInput::Sampled(unavailable("fleet roster lies outside captured arena")),
                motion,
                missions,
            ];
        }
        [
            task_input,
            collector_projection::projection::project_table::<tables::FleetCounterInputs, _>(
                projection,
                fleets,
                &self.fleets.rows,
                |r| u128::from(r.id),
                |r, prev| {
                    if prev.fleet != r.id
                        || prev.red != r.rgba[0]
                        || prev.green != r.rgba[1]
                        || prev.blue != r.rgba[2]
                        || prev.alpha != r.rgba[3]
                        || prev.mission_region_count != r.mission_region_count
                        || prev.task_forces.as_slice() != &rosters[r.start..r.start + r.len]
                    {
                        return false;
                    }
                    let cur_regions = self
                        .fleet_regions
                        .get(&r.id)
                        .and_then(|held| held.regions.as_deref());
                    match (cur_regions, &prev.mission_regions) {
                        (None, Recorded::Value(None)) => true,
                        (Some(cur), Recorded::Value(Some(p))) => p.as_slice() == cur,
                        _ => false,
                    }
                },
                |r| FleetCounterInputRow {
                    fleet: r.id,
                    red: r.rgba[0],
                    green: r.rgba[1],
                    blue: r.rgba[2],
                    alpha: r.rgba[3],
                    mission_region_count: r.mission_region_count,
                    mission_regions: (self
                        .fleet_regions
                        .get(&r.id)
                        .and_then(|held| held.regions.clone()))
                    .into(),
                    task_forces: owned_vec(copy_vec(&rosters[r.start..r.start + r.len])),
                },
            ),
            motion,
            missions,
        ]
    }

    pub fn tables(&self) -> [TableView; N] {
        let [tasks, fleets, ..] = self.outcomes();
        let task_table = || {
            table::<tables::TaskForceCounterInputs, _>(tasks, &self.task_forces.rows, |row| {
                task(
                    row,
                    self.names.first.get(..self.names.len),
                    self.supply_origins(row),
                    self.port_inputs(row),
                )
            })
        };
        let motion = self.motion_table();
        let missions = self.mission_table();
        let Some(rosters) = self.rosters.first.get(..self.rosters.len) else {
            return [
                task_table(),
                unavailable("fleet roster arena length invalid"),
                motion,
                missions,
            ];
        };
        let fleet_rows = &self.fleets.rows[..fleets.len().min(self.fleets.rows.len())];
        if fleet_rows.iter().any(|r| {
            r.start
                .checked_add(r.len)
                .is_none_or(|end| end > rosters.len())
        }) {
            return [
                task_table(),
                unavailable("fleet roster lies outside captured arena"),
                motion,
                missions,
            ];
        }
        [
            task_table(),
            table::<tables::FleetCounterInputs, _>(fleets, &self.fleets.rows, |r| {
                FleetCounterInputRow {
                    fleet: r.id,
                    red: r.rgba[0],
                    green: r.rgba[1],
                    blue: r.rgba[2],
                    alpha: r.rgba[3],
                    mission_region_count: r.mission_region_count,
                    mission_regions: (self
                        .fleet_regions
                        .get(&r.id)
                        .and_then(|held| held.regions.clone()))
                    .into(),
                    task_forces: owned_vec(copy_vec(&rosters[r.start..r.start + r.len])),
                }
            }),
            motion,
            missions,
        ]
    }

    fn mission_input(
        &self,
        projection: Option<&mut collector_projection::projection::Projection<'_>>,
    ) -> replay_frame::frame::TableInput {
        use replay_frame::frame::TableInput;
        let Some(regions) = self.regions.first.get(..self.regions.len) else {
            return TableInput::Sampled(unavailable("task-force mission region arena length invalid"));
        };
        let rows = &self.missions.rows[..self.missions.outcome.len().min(self.missions.rows.len())];
        if rows.iter().any(|row| {
            row.regions_start
                .checked_add(row.regions_len)
                .is_none_or(|end| end > regions.len())
        }) {
            return TableInput::Sampled(unavailable(
                "task-force mission regions lie outside the captured arena",
            ));
        }
        collector_projection::projection::project_table::<tables::TaskForceMissions, _>(
            projection,
            self.missions.outcome,
            &self.missions.rows,
            |r| u128::from(r.id),
            |r, prev| {
                prev.task_force == r.id
                    && prev.owner == r.owner
                    && prev.current_region == r.current_region
                    && prev.regions.as_slice() == &regions[r.regions_start..r.regions_start + r.regions_len]
            },
            |r| TaskForceMissionRow {
                task_force: r.id,
                owner: r.owner,
                current_region: r.current_region,
                regions: owned_vec(copy_vec(
                    &regions[r.regions_start..r.regions_start + r.regions_len],
                )),
            },
        )
    }

    fn mission_table(&self) -> TableView {
        match self.mission_input(None) {
            replay_frame::frame::TableInput::Sampled(view) => view,
            _ => unreachable!("no projection supplied"),
        }
    }

    fn motion_input(
        &self,
        projection: Option<&mut collector_projection::projection::Projection<'_>>,
    ) -> replay_frame::frame::TableInput {
        use replay_frame::frame::TableInput;
        let Some(paths) = self.paths.first.get(..self.paths.len) else {
            return TableInput::Sampled(unavailable("task-force route arena length invalid"));
        };
        let rows = &self.motion.rows[..self.motion.outcome.len().min(self.motion.rows.len())];
        if rows.iter().any(|row| {
            row.ordinary_start
                .checked_add(row.ordinary_len)
                .and_then(|end| end.checked_add(row.alternate_len))
                .is_none_or(|end| end > paths.len())
        }) {
            return TableInput::Sampled(unavailable(
                "task-force route lies outside the captured arena",
            ));
        }
        let Ok(mut handles) = collect_vec(rows.iter().map(|row| row.id)) else {
            return TableInput::Sampled(unavailable("collector allocation failed"));
        };
        handles.sort_unstable();
        if handles.windows(2).any(|pair| pair[0] == pair[1]) {
            return TableInput::Sampled(unavailable(
                "task force appears in more than one fleet roster",
            ));
        }
        collector_projection::projection::project_table::<tables::TaskForceMapMotion, _>(
            projection,
            self.motion.outcome,
            &self.motion.rows,
            |r| u128::from(r.id),
            |r, prev| {
                let alternate = r.ordinary_start + r.ordinary_len;
                prev.task_force == r.id
                    && prev.target == r.target
                    && prev.combat_role == r.combat_role
                    && prev.path.as_slice() == &paths[r.ordinary_start..alternate]
                    && prev.alternate_path.as_slice() == &paths[alternate..alternate + r.alternate_len]
                    && prev.movement_numerator == Recorded::Value(r.movement_numerator)
                    && prev.retreat == Recorded::Value(r.retreat)
                    && prev.withdrawal == Recorded::Value(r.withdrawal)
                    && prev.naval_transfer == Recorded::Value(r.naval_transfer)
                    && prev.combat_links == Recorded::Value(r.combat_links)
                    && prev.fresh
                        == Recorded::Value(r.fresh.map(|fresh| FreshTaskForceCounterEta {
                            sample_hour: replay_data::rows::PacketHour::Host,
                            base_speed: fresh.base_speed.ok(),
                            speed_modifier: fresh.speed_modifier.ok(),
                            terrain_class: fresh.terrain_class.ok(),
                            modified_range: fresh.modified_range.ok(),
                            exiled: fresh.exiled.ok(),
                            strategic_redeployment: fresh.strategic_redeployment.ok(),
                        }))
            },
            |r| {
                let alternate = r.ordinary_start + r.ordinary_len;
                TaskForceMapMotionRow {
                    task_force: r.id,
                    target: r.target,
                    combat_role: r.combat_role,
                    path: owned_vec(copy_vec(&paths[r.ordinary_start..alternate])),
                    alternate_path: owned_vec(copy_vec(
                        &paths[alternate..alternate + r.alternate_len],
                    )),
                    movement_numerator: Recorded::Value(r.movement_numerator),
                    retreat: Recorded::Value(r.retreat),
                    withdrawal: Recorded::Value(r.withdrawal),
                    naval_transfer: Recorded::Value(r.naval_transfer),
                    combat_links: Recorded::Value(r.combat_links),
                    fresh: Recorded::Value(r.fresh.map(|fresh| FreshTaskForceCounterEta {
                        sample_hour: replay_data::rows::PacketHour::Host,
                        base_speed: fresh.base_speed.ok(),
                        speed_modifier: fresh.speed_modifier.ok(),
                        terrain_class: fresh.terrain_class.ok(),
                        modified_range: fresh.modified_range.ok(),
                        exiled: fresh.exiled.ok(),
                        strategic_redeployment: fresh.strategic_redeployment.ok(),
                    })),
                }
            },
        )
    }

    fn motion_table(&self) -> TableView {
        match self.motion_input(None) {
            replay_frame::frame::TableInput::Sampled(view) => view,
            _ => unreachable!("no projection supplied"),
        }
    }
}

fn task(
    r: &ctask_force::CounterRow,
    names: Option<&[u8]>,
    origins: Option<&[engine_native_parts::cunit_supply_inputs::Origin]>,
    port_mission: Option<NavalPortMissionInputs>,
) -> TaskForceCounterInputRow {
    TaskForceCounterInputRow {
        task_force: r.id,
        is_in_regions: r.is_in_regions,
        running_away: r.running_away,
        engagement_rule: r.engagement_rule,
        mission_region_count: r.mission_region_count,
        bombardment_region: r.bombardment_region,
        repair_parent: r.repair_parent,
        detached_activity: r.detached_activity,
        repair_last_mission: r.repair_last_mission,
        received_supply_ratio: r.received_supply_ratio,
        attached_headquarters: r.attached_headquarters,
        name: Recorded::Value(r.name.and_then(|(start, len)| {
            names?
                .get(start..start.checked_add(len)?)
                .map(|bytes| owned_vec(copy_vec(bytes)))
        })),
        supply: Recorded::Value(super::supply_inputs::project(r.supply, origins)),
        port_mission: Recorded::Value(port_mission),
    }
}
