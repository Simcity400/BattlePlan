use std::sync::Arc;
#[macro_use]
mod jobs;
mod divisions;
mod hour;
mod presentation;
mod stores;
use divisions::fail_divisions_capture;
pub use hour::EarlyStep;
use hour::{Reports, Settled, read_hour};
use jobs::*;
pub(crate) use jobs::acquisition_failure_reason;
use presentation::PresentationPending;
use stores::{HeldStore, charge};
pub(crate) use divisions::{DivisionsCopyContext, DivisionsJob};
pub(crate) use divisions::decode_divisions_payload;
pub(crate) use divisions::{
    DivisionsCopyReport, copy_divisions_core_without_details, copy_divisions_inputs_refresh,
};
#[cfg(test)]
pub(crate) use divisions::{copy_divisions_core_refresh, copy_divisions_refresh};
#[cfg(any(test, feature = "test-support"))]
pub use divisions::divisions_test_kit;

use crate::acquisition_factions;
use crate::acquisition_jobs as acquisition;
use crate::decode;
use crate::extended;
pub use collector_extended_support::hourly::BUFFERS;
use collector_extended_support::hourly;
use collector_map_capture::map_capture::MapCapacities;
use collector_map_capture::map_capture::MapCaptured;
use collector_map_capture::map_capture::ShipCensus;
use collector_metadata::roster::Roster;
use collector_primitives::clock::qpc;
use collector_primitives::table_capture::grow_capacity;
use collector_states::{acquisition_states, acquisition_wars};
#[cfg(test)]
use engine_native::cunit;
use engine_native_memory::{
    Memory,
    capture_text::Owned,
    memory::LiveMemory,
    walk::Outcome,
};
use engine_native::save_allocation_counters::{self, AllocationCounters};
use engine_native::{
    carmy,
    ccountry,
    cfaction::{self, system as cfaction_system},
    cgame_state::{self, Clock},
    cprovince,
    cstate,
    cwar_relation,
};
use engine_native_intelligence::country_memory::{Cache, SeedStatus};
use replay_data::rows::TABLE_COUNT;
use replay_data::rows::TableId;
use std::{
    cell::UnsafeCell,
    mem::size_of,
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicPtr, AtomicU64, AtomicUsize, Ordering},
    },
};

use collector_workers::SEGMENTS;

const SUPPLY_PARTS: usize = collector_supply_trains::supply_trains::PARTS;
const CHARACTER_PARTS: usize = collector_characters::extended::characters::PARTS;
const AIR_RELATION_PARTS: usize = collector_air_relations::air_relations::PARTS;
const AIR_HISTORY_PARTS: usize = collector_air_histories::air_histories::PARTS;
const PORTRAIT_PARTS: usize = collector_characters::extended::character_portraits::PARTS;
pub(crate) const INITIAL_CAPACITIES: [usize; 12] = [0; 12];

pub(crate) fn raise_for_countries(core: &mut [usize; 12], slots: usize) {
    let rows = collector_primitives::country_slots::rows(slots, 1);
    for index in [0, 2, 7] {
        collector_primitives::country_slots::raise(&mut core[index], rows);
    }
}
pub const SAMPLE_BOUNDARY: replay_identity::SampleBoundary =
    replay_identity::SampleBoundary::AfterHourlyUpdate;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Placement {
    Held,
    Beside(Option<u32>),
}
const LOSS_RUNS: usize = 64;
pub static SHARED: SharedSlot = SharedSlot(AtomicPtr::new(ptr::null_mut()));

#[derive(Default)]
pub struct SharedSlot(AtomicPtr<Shared>);

impl SharedSlot {
    pub fn is_published(&self) -> bool {
        !self.load(Ordering::Acquire).is_null()
    }

    #[doc = "# Safety"]
    #[doc = "Keep the shared state alive until the slot is cleared and all users have quiesced."]
    pub unsafe fn publish(&self, shared: &Shared) {
        self.0
            .store(std::ptr::from_ref(shared).cast_mut(), Ordering::Release);
    }

    /// # Safety
    /// Only the owning runtime may unpublish the live slot, after restoring hooks and waiting for
    /// every callback and worker to stop borrowing Shared.
    pub unsafe fn clear(&self) {
        self.0.store(ptr::null_mut(), Ordering::Release);
    }

    #[doc = "# Safety"]
    #[doc = "The shared state must remain alive for the lifetime of the returned reference."]
    pub unsafe fn current(&self) -> Option<&Shared> {
        unsafe { self.load(Ordering::Acquire).as_ref() }
    }

    pub(crate) fn load(&self, order: Ordering) -> *mut Shared {
        self.0.load(order)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn retained_for_test() -> Self {
        Self(AtomicPtr::new(
            std::ptr::NonNull::<Shared>::dangling().as_ptr(),
        ))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn identity_for_test(&self) -> SharedIdentity {
        SharedIdentity(self.load(Ordering::Acquire))
    }
}
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Eq, PartialEq)]
pub struct SharedIdentity(*mut Shared);

#[cfg(any(test, feature = "test-support"))]
impl SharedIdentity {
    pub fn is_null(&self) -> bool {
        self.0.is_null()
    }
}

pub(crate) static ACTIVE: AtomicUsize = AtomicUsize::new(0);

pub fn active() -> usize {
    ACTIVE.load(Ordering::SeqCst)
}
#[derive(Debug, Default)]
struct CadenceState {
    initialized: bool,
    prev_hour: i32,
    prev_signal: i64,
    prev_campaign: Owned,
    prev_world: u64,
}

impl CadenceState {
    fn continuous(&self, clock: &Clock<&[u8]>) -> bool {
        self.initialized
            && self.prev_hour.checked_add(1) == Some(clock.hour)
            && self.prev_signal == clock.play_session_started_at
            && self.prev_campaign.as_bytes() == clock.campaign_id
            && self.prev_world == collector_primitives::world_lifetime::generation()
    }
    #[cfg(test)]
    fn force_full(&mut self, clock: &Clock<&[u8]>) -> bool {
        self.full_reasons(clock) != 0
    }

    fn full_reasons(&mut self, clock: &Clock<&[u8]>) -> u8 {
        if !self.initialized {
            self.initialized = true;
            self.prev_hour = clock.hour;
            self.prev_signal = clock.play_session_started_at;
            self.prev_campaign
                .copy_prepared(clock.campaign_id)
                .expect("campaign prepared before callback");
            self.prev_world = collector_primitives::world_lifetime::generation();
            return FULL_FIRST;
        }
        let force = u8::from(self.prev_signal != clock.play_session_started_at) * FULL_SIGNAL
            | u8::from(self.prev_campaign.as_bytes() != clock.campaign_id) * FULL_CAMPAIGN
            | u8::from(self.prev_hour.checked_add(1) != Some(clock.hour)) * FULL_GAP
            | u8::from(self.prev_world != collector_primitives::world_lifetime::generation())
                * FULL_WORLD;
        self.prev_hour = clock.hour;
        self.prev_signal = clock.play_session_started_at;
        self.prev_campaign
            .copy_prepared(clock.campaign_id)
            .expect("campaign prepared before callback");
        self.prev_world = collector_primitives::world_lifetime::generation();
        force
    }
}

pub const FULL_FIRST: u8 = 1;
pub const FULL_SIGNAL: u8 = 2;
pub const FULL_CAMPAIGN: u8 = 4;
pub const FULL_GAP: u8 = 8;
pub const FULL_WORLD: u8 = 16;
pub const FULL_RECOVERY: u8 = 32;
pub const FULL_REFRESH: u8 = 64;

#[derive(Clone, Debug, Default)]
pub struct LostObservation {
    pub campaign_id: Owned,
    pub first_hour: i32,
    pub last_hour: i32,
    pub loaded_hour: Option<i32>,
    pub load_signal: Option<i64>,
    pub count: u64,
}

pub struct LossBatch {
    items: [LostObservation; LOSS_RUNS],
    len: usize,
    pub unknown_count: u64,
}

impl Default for LossBatch {
    fn default() -> Self {
        Self {
            items: std::array::from_fn(|_| LostObservation::default()),
            len: 0,
            unknown_count: 0,
        }
    }
}

impl LossBatch {
    fn prepare(&mut self, len: usize) -> std::io::Result<()> {
        for item in &mut self.items {
            item.campaign_id.prepare(len)?;
        }
        Ok(())
    }
    fn clear(&mut self) {
        self.len = 0;
        self.unknown_count = 0;
    }
    fn allocated_bytes(&self) -> usize {
        self.items
            .iter()
            .map(|item| item.campaign_id.allocated_bytes())
            .sum()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, LostObservation> {
        self.items[..self.len].iter()
    }

    fn push(&mut self, clock: Option<Clock<&[u8]>>) {
        let Some(clock) = clock else {
            self.unknown_count += 1;
            return;
        };
        if let Some(last) = self.items[..self.len].last_mut()
            && last.campaign_id.as_bytes() == clock.campaign_id
            && last.load_signal == Some(clock.play_session_started_at)
            && last.last_hour.checked_add(1) == Some(clock.hour)
        {
            last.last_hour = clock.hour;
            last.count += 1;
            return;
        }
        if self.len == LOSS_RUNS {
            self.unknown_count += 1;
            return;
        }
        let item = &mut self.items[self.len];
        if item.campaign_id.copy_prepared(clock.campaign_id).is_err() {
            self.unknown_count += 1;
            return;
        }
        item.first_hour = clock.hour;
        item.last_hour = clock.hour;
        item.loaded_hour = Some(clock.hour);
        item.load_signal = Some(clock.play_session_started_at);
        item.count = 1;
        self.len += 1;
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct HourPhases {
    pub entry_ns: u64,
    pub frame_grow_ns: u64,
    pub free_frames: u32,
    pub setup_ns: u64,
    pub parallel_ns: u64,
    pub residual_ns: u64,
    pub segments_ns: [u64; SEGMENTS],
    pub slowest_join: Option<(usize, u64)>,
    pub slowest_ready: Option<(EarlyStep, u64)>,
    pub slowest_step: Option<(EarlyStep, u64)>,
    pub heap_calls: u64,
    pub heap_ns: u64,
    pub page_calls: u64,
    pub page_ns: u64,
    pub force_full: bool,
    pub full_reasons: u8,
    pub retry_cause: u16,
    pub holders: Option<Holders>,
    pub cycles: Option<u64>,
    pub variant_drain_ns: u64,
    pub variant: collector_production::production::design_changes::DrainProfile,
}

#[derive(Clone, Copy, Debug)]
pub struct Holders {
    pub stages: [(u32, u64); crate::frame_pool::FramePool::STAGES.len()],
    pub spool: collector_workers::spool_phases::Phase,
    pub helper: collector_workers::spool_phases::Phase,
    pub sizing: collector_workers::spool_phases::Phase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildAhead {
    Starting,
    Free,
    Parking,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameStage {
    Free,
    Callback,
    Queued,
    Decoding,
    Ready,
    Spool,
    Recycle,
}

fn holders(shared: &Shared) -> Holders {
    Holders {
        stages: shared
            .frames
            .stages(qpc() as u64)
            .map(|(frames, ticks)| (frames, shared.ns(ticks as i64))),
        spool: collector_workers::spool_phases::SPOOL.current(),
        helper: collector_workers::spool_phases::HELPER.current(),
        sizing: collector_workers::spool_phases::SIZING.current(),
    }
}

thread_local! {
    static SLOWEST_JOIN: std::cell::Cell<Option<(usize, u64)>> = const { std::cell::Cell::new(None) };
}

pub struct Captured {
    pub world_generation: u64,
    pub fixed_layout: Option<collector_metadata::fixed_layout::Layout>,
    pub capture_seq: u64,
    pub map: MapCaptured,
    pub extended: extended::Captured,
    pub country_cache_status: SeedStatus,
    pub(crate) country_cache_entries: usize,
    pub(crate) country_cache_ns: u64,
    pub clock: Option<Clock>,
    clock_spare: Owned,
    pub counters: Option<AllocationCounters>,
    pub countries: Vec<ccountry::Row>,
    pub provinces: cprovince::Capture,
    pub states: Vec<cstate::Row>,
    pub state_inputs: acquisition_states::Inputs,
    pub state_names: Vec<u8>,
    pub state_names_len: usize,
    pub(crate) state_names_required: usize,
    pub divisions: Vec<carmy::Row>,
    pub wars: Vec<cwar_relation::Row>,
    pub(crate) wars_snapshot: cwar_relation::OwnedSnapshotScratch,
    pub(crate) wars_snapshot_sampled: bool,
    pub factions: Vec<cfaction::Row>,
    pub faction_names: Vec<u8>,
    pub faction_goals: collector_factions::faction_goals::Captured,
    pub faction_companions: collector_factions::faction_companions::Captured,
    pub faction_names_len: usize,
    pub(crate) faction_names_required: usize,
    pub faction_members: Vec<cfaction_system::MemberRow>,
    pub links: Vec<ccountry::LinkRow>,
    pub countries_result: Outcome,
    pub provinces_result: Outcome,
    pub states_result: Outcome,
    pub divisions_result: Outcome,
    pub wars_result: Outcome,
    pub factions_result: Outcome,
    pub faction_members_result: Outcome,
    pub links_result: Outcome,
    pub table_ns: [u64; TABLE_COUNT],
    pub phases: HourPhases,
    pub total_ns: u64,
    pub force_full: bool,
    pub qpc: i64,
    pub pool_bytes: u64,
    pub dropped_frames: u64,
    pub dropped_before: LossBatch,
    verdicts_reset: bool,
}

impl Captured {
    pub(crate) fn reset_verdicts(&mut self) {
        let unavailable = Outcome::Unavailable {
            reason: "clock unavailable",
        };
        self.table_ns = [0; TABLE_COUNT];
        self.force_full = false;
        self.countries_result = unavailable;
        self.provinces_result = unavailable;
        self.provinces.conflict_walk = cprovince::ConflictWalk::default();
        self.states_result = unavailable;
        self.state_inputs.reset();
        self.state_names_len = 0;
        self.state_names_required = 0;
        self.divisions_result = unavailable;
        self.wars_result = unavailable;
        self.wars_snapshot_sampled = false;
        self.factions_result = unavailable;
        self.faction_goals = Default::default();
        self.faction_companions = Default::default();
        self.faction_names_len = 0;
        self.faction_names_required = 0;
        self.faction_members_result = unavailable;
        self.links_result = unavailable;
        self.map.reset();
        self.extended.reset_keeping_country_intel();
        self.country_cache_status = SeedStatus::Unavailable {
            reason: "clock unavailable",
        };
        self.country_cache_entries = 0;
        self.country_cache_ns = 0;
        self.fixed_layout = None;
    }

    #[cfg(any(test, feature = "test-support"))]
    /// # Safety
    /// Allocate only in the session's attach, sizing or capture sequence, or in an isolated
    /// fixture. Keep live observer stores active and exclude conflicting sizing or teardown while
    /// creating packs.
    pub unsafe fn new() -> Self {
        let packs = extended::Capacities::default();
        let mut frame =
            // SAFETY: The session or isolated fixture owns this frame's observer allocations and
            // excludes teardown.
            unsafe { Self::with_capacities(&INITIAL_CAPACITIES, &MapCapacities::default(), &packs) }.unwrap();
        frame
            .extended
            .share_homes(&extended::Homes::new(&packs).unwrap());
        frame
    }

    /// # Safety
    /// Allocate only in the session's attach, sizing or capture sequence, or in an isolated
    /// fixture. Keep live observer stores active and exclude conflicting sizing or teardown while
    /// creating packs.
    pub unsafe fn with_capacities(
        capacities: &[usize; 12],
        map_capacities: &MapCapacities,
        extended_capacities: &extended::Capacities,
    ) -> std::io::Result<Self> {
        // SAFETY: Caller guarantees live observer storage and exclusive frame preparation.
        unsafe { Self::with_capacities_mode(capacities, map_capacities, extended_capacities, false) }
    }

    /// # Safety
    /// Allocate only in the session's attach, sizing or capture sequence, or in an isolated
    /// fixture. Keep live observer stores active and exclude conflicting sizing or teardown while
    /// creating packs.
    pub(crate) unsafe fn with_capacities_mode(
        capacities: &[usize; 12],
        map_capacities: &MapCapacities,
        extended_capacities: &extended::Capacities,
        parked: bool,
    ) -> std::io::Result<Self> {
        let unavailable = Outcome::Unavailable {
            reason: "clock unavailable",
        };
        let extended = if parked {
            // SAFETY: This frame or slot belongs to the current admitted capture or the sole spool
            // consuming it.
            unsafe { extended::Captured::frame_parked(extended_capacities) }
        } else {
            // SAFETY: This frame or slot belongs to the current admitted capture or the sole spool
            // consuming it.
            unsafe { extended::Captured::frame(extended_capacities) }
        };
        let core_caps = if parked {
            &INITIAL_CAPACITIES
        } else {
            capacities
        };
        let empty_map = MapCapacities::default();
        let map_caps = if parked { &empty_map } else { map_capacities };
        let frame = Self {
            world_generation: collector_primitives::world_lifetime::generation(),
            capture_seq: 0,
            fixed_layout: None,
            map:
            // SAFETY: These are session-measured map capacities or capacities owned by an isolated
            // fixture.
            unsafe { MapCaptured::with_capacities(map_caps) },
            extended,
            country_cache_status: SeedStatus::Unavailable {
                reason: "clock unavailable",
            },
            country_cache_entries: 0,
            country_cache_ns: 0,
            clock: None,
            clock_spare: Owned::default(),
            counters: None,
            countries: engine_allocation::default_vec::<ccountry::Row>(core_caps[0])?,
            provinces: cprovince::Capture::try_with_capacity(
                core_caps[1],
                core_caps[9],
                core_caps[10],
            )?,
            states: engine_allocation::default_vec::<cstate::Row>(core_caps[3])?,
            state_inputs: acquisition_states::Inputs::with_capacity(core_caps[3])?,
            state_names: engine_allocation::default_vec(core_caps[11])?,
            state_names_len: 0,
            state_names_required: 0,
            divisions: engine_allocation::default_vec::<carmy::Row>(core_caps[4])?,
            wars: engine_allocation::default_vec::<cwar_relation::Row>(core_caps[5])?,
            wars_snapshot: cwar_relation::OwnedSnapshotScratch::try_with_capacity(core_caps[0])?,
            wars_snapshot_sampled: false,
            factions: engine_allocation::default_vec::<cfaction::Row>(core_caps[6])?,
            faction_names: engine_allocation::default_vec(core_caps[8])?,
            faction_goals: Default::default(),
            faction_companions: Default::default(),
            faction_names_len: 0,
            faction_names_required: 0,
            faction_members: engine_allocation::default_vec::<cfaction_system::MemberRow>(
                core_caps[7],
            )?,
            links: engine_allocation::default_vec::<ccountry::LinkRow>(core_caps[2])?,
            countries_result: unavailable,
            provinces_result: unavailable,
            states_result: unavailable,
            divisions_result: unavailable,
            wars_result: unavailable,
            factions_result: unavailable,
            faction_members_result: unavailable,
            links_result: unavailable,
            table_ns: [0; TABLE_COUNT],
            phases: HourPhases::default(),
            total_ns: 0,
            force_full: false,
            qpc: 0,
            pool_bytes: 0,
            dropped_frames: 0,
            dropped_before: LossBatch::default(),
            verdicts_reset: false,
        };
        if collector_memory::terminal::failed() {
            return Err(std::io::ErrorKind::OutOfMemory.into());
        }
        Ok(frame)
    }

    pub(crate) fn prepare_clock(&mut self, len: usize) -> std::io::Result<()> {
        if let Some(clock) = &mut self.clock {
            clock.campaign_id.prepare(len)?;
        } else {
            self.clock_spare.prepare(len)?;
        }
        self.dropped_before.prepare(len)
    }
    fn set_clock(&mut self, entry: Option<Clock<&[u8]>>) {
        if let Some(previous) = self.clock.take() {
            self.clock_spare = previous.campaign_id;
        }
        self.clock = entry.map(|clock| {
            self.clock_spare
                .copy_prepared(clock.campaign_id)
                .expect("frame campaign prepared before callback");
            clock.with_campaign_id(std::mem::take(&mut self.clock_spare))
        });
    }
    fn clock_bytes(&self) -> usize {
        self.clock
            .as_ref()
            .map_or(0, |clock| clock.campaign_id.allocated_bytes())
            + self.clock_spare.allocated_bytes()
            + self.dropped_before.allocated_bytes()
    }
    pub fn allocated_bytes(&self) -> usize {
        self.core_allocated_bytes() + self.map.allocated_bytes() + self.extended.allocated_bytes()
    }

    pub(crate) fn core_allocated_bytes(&self) -> usize {
        size_of::<Self>()
            + self.clock_bytes()
            + self.wars_snapshot.allocated_bytes()
            + self.countries.capacity() * size_of::<ccountry::Row>()
            + self.provinces.allocated_bytes()
            + self.states.capacity() * size_of::<cstate::Row>()
            + self.state_inputs.allocated_bytes()
            + self.state_names.capacity()
            + self.divisions.capacity() * size_of::<carmy::Row>()
            + self.wars.capacity() * size_of::<cwar_relation::Row>()
            + self.factions.capacity() * size_of::<cfaction::Row>()
            + self.faction_names.capacity()
            + self.faction_members.capacity() * size_of::<cfaction_system::MemberRow>()
            + self.links.capacity() * size_of::<ccountry::LinkRow>()
    }

    pub fn take_states_request(
        &mut self,
        base: usize,
        game_state: usize,
    ) -> acquisition_states::Request {
        acquisition_states::Request {
            census: collector_states::acquisition_gather::Request::take(
                base,
                game_state,
                &mut self.states,
            ),
            names: acquisition_states::Names::take(&mut self.state_names),
            visitor: self.extended.take_state_visitor(),
            inputs: std::mem::take(&mut self.state_inputs),
            store: None,
            countries: None,
            occupation_store: None,
        }
    }

    pub fn restore_states_request(
        &mut self,
        mut request: acquisition_states::Request,
        report: acquisition_states::Report,
        failure: Option<&'static str>,
    ) -> acquisition_states::Report {
        let report = failure.map_or(report, |reason| {
            request
                .inputs
                .retain_required(request.visitor.completed_sources().2);
            request.visitor.fail_sources(reason);
            request.inputs.fail(reason);
            acquisition_states::Report::failed(reason)
        });
        request.census.restore(&mut self.states);
        (self.state_names_len, self.state_names_required) =
            request.names.restore(&mut self.state_names);
        self.extended.restore_state_visitor(request.visitor);
        self.state_inputs = request.inputs;
        self.states_result = report.census.result;
        report
    }

    pub(crate) fn take_wars_request(
        &mut self,
        countries: &engine_allocation::SharedBox<Cache>,
        base: usize,
        game_state: usize,
    ) -> acquisition_wars::Request {
        acquisition_wars::Request {
            countries: engine_allocation::SharedBox::clone(countries),
            table: collector_states::acquisition_gather::Request::take(
                base,
                game_state,
                &mut self.wars,
            ),
            snapshot: std::mem::take(&mut self.wars_snapshot),
            snapshot_sampled: false,
            store: None,
        }
    }

    pub(crate) fn restore_wars_request(
        &mut self,
        request: acquisition_wars::Request,
        report: acquisition_wars::Report,
        failure: Option<&'static str>,
    ) -> acquisition_wars::Report {
        let report = failure.map_or(report, acquisition_wars::Report::failed);
        request.table.restore(&mut self.wars);
        self.wars_snapshot = request.snapshot;
        self.wars_snapshot_sampled = request.snapshot_sampled;
        self.wars_result = report.table.result;
        report
    }

    pub fn grow(&mut self, capacities: &mut [usize; 12]) {
        engine_allocation::advisory(|| self.grow_hints(capacities));
    }

    fn park_core_buffers(&mut self) {
        self.countries = Vec::new();
        self.provinces.park_buffers();
        self.states = Vec::new();
        if let Ok(empty) = acquisition_states::Inputs::with_capacity(0) {
            self.state_inputs = empty;
        }
        self.state_names = Vec::new();
        self.divisions = Vec::new();
        self.wars = Vec::new();
        if let Ok(empty) = cwar_relation::OwnedSnapshotScratch::try_with_capacity(0) {
            self.wars_snapshot = empty;
        }
        self.factions = Vec::new();
        self.faction_names = Vec::new();
        self.faction_members = Vec::new();
        self.links = Vec::new();
    }

    fn grow_hints(&mut self, capacities: &mut [usize; 12]) {
        if self.extended.is_parked() {
            return;
        }
        fn resize<T: Default + Clone>(rows: &mut Vec<T>, outcome: Outcome, capacity: &mut usize) {
            match outcome {
                Outcome::Rows { len } => grow_capacity(capacity, len),
                Outcome::Truncated { len, unread_rows } => {
                    grow_capacity(capacity, len.saturating_add(unread_rows as usize));
                }
                Outcome::Unavailable { .. } => {}
            }
            if rows.len() < *capacity {
                collector_primitives::table_capture::grow_vec(rows, *capacity);
            }
        }
        resize(
            &mut self.countries,
            self.countries_result,
            &mut capacities[0],
        );
        resize(
            &mut self.provinces.rows,
            self.provinces_result,
            &mut capacities[1],
        );
        let conflicts = self.provinces.conflict_walk;
        resize(
            &mut self.provinces.conflicts,
            conflicts.outcome,
            &mut capacities[9],
        );
        grow_capacity(&mut capacities[10], conflicts.required_groups);
        if self.provinces.groups.len() < capacities[10] {
            collector_primitives::table_capture::grow_vec(
                &mut self.provinces.groups,
                capacities[10],
            );
        }
        resize(&mut self.links, self.links_result, &mut capacities[2]);
        if self.wars_snapshot.grow(capacities[0]).is_err() {
            return;
        }
        grow_capacity(&mut capacities[3], self.state_inputs.required());
        resize(&mut self.states, self.states_result, &mut capacities[3]);
        self.state_inputs.grow(capacities[3]);
        resize(
            &mut self.divisions,
            self.divisions_result,
            &mut capacities[4],
        );
        resize(&mut self.wars, self.wars_result, &mut capacities[5]);
        resize(&mut self.factions, self.factions_result, &mut capacities[6]);
        resize(
            &mut self.faction_members,
            self.faction_members_result,
            &mut capacities[7],
        );
        grow_capacity(&mut capacities[8], self.faction_names_required);
        collector_primitives::table_capture::grow_vec(&mut self.faction_names, capacities[8]);
        grow_capacity(&mut capacities[11], self.state_names_required);
        collector_primitives::table_capture::grow_vec(&mut self.state_names, capacities[11]);
    }
}

#[cfg(feature = "callback_profile")]
pub(crate) struct ProfilePhases {
    pub frame_grow_ns: AtomicU64,
    pub setup_ns: AtomicU64,
    pub parallel_ns: AtomicU64,
    pub residual_ns: AtomicU64,
    pub calls: AtomicU64,
    pub(crate) dispatch_ns: AtomicU64,
    pub segments: [AtomicU64; SEGMENTS],
    pub(crate) join_wait: [AtomicU64; collector_workers::roles::ROLE_COUNT],
}

#[cfg(feature = "callback_profile")]
impl ProfilePhases {
    fn new() -> Self {
        Self {
            frame_grow_ns: AtomicU64::new(0),
            setup_ns: AtomicU64::new(0),
            parallel_ns: AtomicU64::new(0),
            residual_ns: AtomicU64::new(0),
            calls: AtomicU64::new(0),
            dispatch_ns: AtomicU64::new(0),
            segments: std::array::from_fn(|_| AtomicU64::new(0)),
            join_wait: std::array::from_fn(|_| AtomicU64::new(0)),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FrameCapacities {
    pub core: [usize; 12],
    pub map: MapCapacities,
    pub extended: extended::Capacities,
}

struct WaitCounter {
    calls: AtomicU64,
    ns: AtomicU64,
    max_ns: AtomicU64,
}

impl WaitCounter {
    pub const fn new() -> Self {
        Self {
            calls: AtomicU64::new(0),
            ns: AtomicU64::new(0),
            max_ns: AtomicU64::new(0),
        }
    }

    pub fn add(&self, ns: u64) {
        if ns == 0 {
            return;
        }
        self.calls.fetch_add(1, Ordering::Relaxed);
        self.ns.fetch_add(ns, Ordering::Relaxed);
        self.max_ns.fetch_max(ns, Ordering::Relaxed);
    }

    pub fn read(&self) -> [u64; 3] {
        [&self.calls, &self.ns, &self.max_ns].map(|value| value.load(Ordering::Relaxed))
    }
}

pub struct Shared {
    pub(crate) acquisition: OnceLock<acquisition::Pool>,
    pub(crate) acquisition_panics: AtomicU64,
    #[cfg(feature = "callback_profile")]
    pub(crate) profile: ProfilePhases,
    pub(crate) native_tick_ns: AtomicU64,
    pub(crate) native_tick_calls: AtomicU64,
    pub base: usize,
    trampoline: usize,
    pub frequency: u64,
    pub game_score_enabled: bool,
    pub capture_mode: replay_data::scope::CaptureMode,
    pub(crate) tick_idle: Option<collector_workers::event::Event>,
    pub(crate) frames: crate::frame_pool::FramePool,
    pub(crate) frame_capacities: engine_allocation::SharedBox<crate::frame_capacities::Capacities>,
    pub(crate) history_frames: collector_workers::frame_fence::Frames,
    heap_waits: WaitCounter,
    pub(crate) frame_priority:
        engine_allocation::SharedBox<collector_workers::frame_priority::Pipeline>,
    pub(crate) dropped: AtomicU64,
    pub(crate) pool_bytes: engine_allocation::SharedBox<AtomicU64>,
    pub(crate) recording: AtomicBool,
    pub(crate) stop_spool: AtomicBool,
    pub(crate) spool_waker: OnceLock<std::thread::Thread>,
    pub(crate) decode_waker: OnceLock<std::thread::Thread>,
    pub(crate) roster: UnsafeCell<Option<Box<Roster>>>,
    pub(crate) roster_ready: AtomicBool,
    roster_sampling: AtomicBool,
    pub(crate) pending: UnsafeCell<LossBatch>,
    clock_capture: UnsafeCell<ClockCapture>,
    clock_required: AtomicUsize,
    clock_frames: AtomicUsize,
    cadence: UnsafeCell<CadenceState>,
    slice_fingerprints: [UnsafeCell<
        Option<Box<collector_certificates::slicing::SliceFingerprints>>,
    >; collector_certificates::slicing::FAMILIES.len()],
    project_runtime_store: UnsafeCell<Option<Box<collector_projects::projects::ProjectRuntimeStore>>>,
    country_cache: UnsafeCell<engine_allocation::SharedBox<Cache>>,
    weather_carry: UnsafeCell<Option<Box<collector_weather::weather::carry::WeatherCarry>>>,
    raid_air_scores: HeldStore<engine_raid_inputs::raid_air_scores::Held>,
    character_role_store:
        HeldStore<collector_characters::extended::character_inputs::RoleStore>,
    script_flag_store: HeldStore<collector_intel::intel::FlagStore>,
    script_variable_store: HeldStore<collector_intel::intel::VariableStore>,
    faction_goal_store: HeldStore<collector_factions::faction_goals::Store>,
    faction_companion_store: HeldStore<collector_factions::faction_companions::Store>,
    building_store: HeldStore<collector_construction::construction::BuildingStore>,
    leader_store: HeldStore<collector_governance::governance::LeaderStore>,
    party_store: HeldStore<collector_governance::governance::PartyStore>,
    wing_store: HeldStore<collector_air::extended::air::WingStore>,
    wing_map_flags: UnsafeCell<collector_air::extended::air::WingMapFlagsStore>,
    air_wing_parts: UnsafeCell<
        [collector_air::extended::air::AirWingJob; collector_air::extended::air::WING_PARTS - 1],
    >,
    air_wing_part_starts: UnsafeCell<([u32; collector_air::extended::air::WING_PARTS - 1], usize)>,
    production_part_starts: UnsafeCell<(
        [u32; collector_production_daily::production_modifiers::MAX_PARTS - 1],
        usize,
    )>,
    air_base_store: HeldStore<collector_air::extended::air::RegistrationStore>,
    mission_store: HeldStore<collector_air::extended::air::MissionStore>,
    rail_store:
        HeldStore<collector_naval_history::extended::naval_history::RailStore>,
    state_store: HeldStore<acquisition_states::StateStore>,
    occupation_store: HeldStore<acquisition_states::OccupationStore>,
    war_store: HeldStore<acquisition_wars::WarStore>,
    army_stat_store: Option<collector_divisions::extended::division_presentation::held_store::Slot>,
    army_stat_store_bytes: AtomicU64,
    division_parts: UnsafeCell<
        [Option<Box<collector_divisions::division_census::Census>>;
            collector_divisions::division_census::MAX_PARTS - 1],
    >,
    division_part_starts: UnsafeCell<(
        [u32; collector_divisions::division_census::MAX_PARTS - 1],
        usize,
    )>,
    order_split: UnsafeCell<collector_divisions::orders_parts::Split>,
    division_join_capacity: UnsafeCell<collector_divisions::division_census::JoinCapacity>,
    province_unit_store: HeldStore<collector_divisions::extended::province_unit_order::ProvinceUnitStore>,
    area_store: HeldStore<engine_native::cprovince::controller_areas::Store>,
    province_store: HeldStore<engine_native::cprovince::carry::RowStore>,
    advisor_store: HeldStore<collector_advisors::hired_advisors::AdvisorStore>,
    local_subunit_store: HeldStore<collector_model_inputs::model_inputs::LocalStore>,
    doctrine_store: engine_allocation::SharedBox<Mutex<collector_slow_tables::doctrines::Store>>,
    doctrine_store_bytes: AtomicU64,
    counter_store:
        HeldStore<collector_country_counters::country_counters::CounterStore>,
    appearance_store:
        HeldStore<collector_country_counters::country_appearance::AppearanceStore>,
    pub(crate) force_next: AtomicBool,
    pub(crate) refresh_next: AtomicBool,
    pub(crate) forget_families: std::sync::atomic::AtomicU32,
    pub(crate) lexical_max: AtomicI32,
    pub(crate) fixed_layout: OnceLock<engine_native::fixed_layout::Report>,
    pub(crate) fixed_layout_buffer: UnsafeCell<Vec<u8>>,
    pub(crate) modifier_table: [AtomicU64; 2],
    pub(crate) division_mark: AtomicU64,
    pub(crate) country_cache_swap: Mutex<CountryCacheSwap>,
    pub(crate) country_cache_cells: AtomicUsize,
    pub(crate) country_intel: collector_intel::daily_intel::Home,
    pub(crate) template_home: collector_division_templates::extended::division_templates::Home,
    pub(crate) naval_combat_home: collector_naval_details::naval_combat_sources::Home,
    pub(crate) presentation_parts_home:
        collector_divisions::extended::division_presentation::PartsHome,
    pub(crate) stability_parts_home: collector_stability::country_stability::PartsHome,
    pub(crate) weather_temperature: Mutex<collector_weather::weather::temperature::Tracker>,
    parked_packs: Mutex<Vec<Box<extended::ParkedPacks>>>,
    retired_parked: Mutex<Vec<Box<extended::ParkedPacks>>>,
    parked_total_bytes: AtomicU64,
    unparked_frames: AtomicUsize,
    retired_parked_pending: AtomicBool,
    large_frame_pool_latched: AtomicBool,
    pub(crate) builder_waker: OnceLock<std::thread::Thread>,
    #[cfg(test)]
    pub(crate) clock_frame_seam: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

#[derive(Default)]
pub(crate) struct CountryCacheSwap {
    pub next: Option<engine_allocation::SharedBox<Cache>>,
    pub retired: Option<engine_allocation::SharedBox<Cache>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Return {
    Newest,
    Kept,
    Idle,
}

unsafe impl Sync for Shared {}

impl Shared {
    pub fn heap_waits(&self) -> [u64; 3] {
        self.heap_waits.read()
    }

    /// # Safety
    /// Only attach may install the pool, before publication. Only the runtime and its admitted
    /// capture workers may use the installed pool, and only until it has joined at detach.
    pub unsafe fn acquisition(&self) -> &OnceLock<acquisition::Pool> {
        &self.acquisition
    }

    /// # Safety
    /// Only attach may set the idle event, before publishing the shared state.
    pub unsafe fn tick_idle_mut(&mut self) -> &mut Option<collector_workers::event::Event> {
        &mut self.tick_idle
    }

    /// # Safety
    /// Use the live pool only within this session's runtime, acquire, decode and spool sequences.
    /// Respect slot ownership for every frame operation and keep the pool live through detach.
    pub unsafe fn frames(&self) -> &crate::frame_pool::FramePool {
        &self.frames
    }

    /// # Safety
    /// Only the session sizing owner may mutate these capacities. Publish and read them only for
    /// this session's own frames.
    pub unsafe fn frame_capacities(
        &self,
    ) -> &engine_allocation::SharedBox<crate::frame_capacities::Capacities> {
        &self.frame_capacities
    }

    /// # Safety
    /// Use only this session's fence with this session's frame slots. The capture sequence
    /// publishes it and the spool alone checks it for history requests.
    pub unsafe fn history_frames(&self) -> &collector_workers::frame_fence::Frames {
        &self.history_frames
    }

    /// # Safety
    /// Use only the session's priority pipeline, registering only its owned worker threads and
    /// keeping the pipeline live until they join.
    pub unsafe fn frame_priority(
        &self,
    ) -> &engine_allocation::SharedBox<collector_workers::frame_priority::Pipeline> {
        &self.frame_priority
    }

    /// # Safety
    /// Only the capture path may account dropped frames. Runtime and spool status may read this
    /// counter for the active session.
    pub unsafe fn dropped(&self) -> &AtomicU64 {
        &self.dropped
    }

    /// # Safety
    /// Use only to account memory for owners in this session and while the session is live.
    /// Runtime and spool status may read the current total.
    pub unsafe fn pool_bytes(&self) -> &engine_allocation::SharedBox<AtomicU64> {
        &self.pool_bytes
    }

    /// # Safety
    /// Only the runtime or the originating spool may stop recording, in response to terminal
    /// failure or as part of detach.
    pub unsafe fn recording(&self) -> &AtomicBool {
        &self.recording
    }

    /// # Safety
    /// Only the runtime may set this flag, after quiescing capture and arranging for the spool to
    /// drain. Only its spool reads it to decide when to exit.
    pub unsafe fn stop_spool(&self) -> &AtomicBool {
        &self.stop_spool
    }

    /// # Safety
    /// Only the session's spool thread may register itself, once before consuming frames.
    pub unsafe fn spool_waker(&self) -> &OnceLock<std::thread::Thread> {
        &self.spool_waker
    }

    /// # Safety
    /// Only the originating spool or detached fixture may consume the roster, after observing its
    /// ready flag with acquire ordering and only once.
    pub unsafe fn roster(&self) -> &UnsafeCell<Option<Box<Roster>>> {
        &self.roster
    }

    /// # Safety
    /// Use only with the roster from this same session. Only the roster producer may publish
    /// readiness, and the spool must observe readiness before taking the roster.
    pub unsafe fn roster_ready(&self) -> &AtomicBool {
        &self.roster_ready
    }

    /// # Safety
    /// Only the sole spool consumer may take this loss batch, after acquisition is quiescent and
    /// before disposing of capture state.
    pub unsafe fn pending(&self) -> &UnsafeCell<LossBatch> {
        &self.pending
    }

    /// # Safety
    /// Only the isolated retry fixture may inspect or change this flag directly outside capture.
    pub unsafe fn force_next(&self) -> &AtomicBool {
        &self.force_next
    }

    /// # Safety
    /// Only an isolated retry fixture may change this flag directly outside the session capture
    /// and spool.
    pub unsafe fn refresh_next(&self) -> &AtomicBool {
        &self.refresh_next
    }

    /// # Safety
    /// Only the session's spool may change this set, using the families from a failed publication
    /// before capture takes the recovery request.
    pub unsafe fn forget_families(&self) -> &std::sync::atomic::AtomicU32 {
        &self.forget_families
    }

    /// # Safety
    /// Use this home for the originating session's sizing and capture loans. Return each loan
    /// before its frame or session is retired.
    pub unsafe fn country_intel(&self) -> &collector_intel::daily_intel::Home {
        &self.country_intel
    }

    /// # Safety
    /// Use this home only for the originating session's sizing and capture, with no competing
    /// teardown.
    pub unsafe fn template_home(
        &self,
    ) -> &collector_division_templates::extended::division_templates::Home {
        &self.template_home
    }

    /// # Safety
    /// Use this home only for the originating session's sizing and capture, with no competing
    /// teardown.
    pub unsafe fn naval_combat_home(&self) -> &collector_naval_details::naval_combat_sources::Home {
        &self.naval_combat_home
    }

    /// # Safety
    /// Use this home only for the originating session's sizing and capture, with no competing
    /// teardown.
    pub unsafe fn presentation_parts_home(
        &self,
    ) -> &collector_divisions::extended::division_presentation::PartsHome {
        &self.presentation_parts_home
    }

    /// # Safety
    /// Use this home only for the originating session's sizing and capture, with no competing
    /// teardown.
    pub unsafe fn stability_parts_home(&self) -> &collector_stability::country_stability::PartsHome {
        &self.stability_parts_home
    }

    /// # Safety
    /// Only the native callback may advance this counter. The status writer may read it, and
    /// isolated fixtures may seed it before publication.
    pub unsafe fn native_tick_calls(&self) -> &AtomicU64 {
        &self.native_tick_calls
    }

    /// # Safety
    /// Only the native callback may advance this counter. The status writer may read it for the
    /// active session.
    pub unsafe fn native_tick_ns(&self) -> &AtomicU64 {
        &self.native_tick_ns
    }

    /// # Safety
    /// Only the originating spool may request a refresh after unpublished output, while the
    /// session's capture state is live.
    pub unsafe fn request_retry_full(&self) {
        self.refresh_next.store(true, Ordering::Release);
    }

    #[cfg(any(test, feature = "test-support"))]
    /// # Safety
    /// The attaching runtime or isolated fixture must have exclusive use of the global observer
    /// bindings. Keep Shared alive through hook restoration and callback quiescence once its
    /// doctrine store is bound.
    pub unsafe fn new(base: usize, trampoline: usize, frequency: u64) -> Self {
        // SAFETY: This is unpublished attach or isolated fixture state, with no competing observer
        // boundary or detach.
        unsafe {
            Self::with_fixture_sizing(
                base,
                trampoline,
                frequency,
                &crate::country_scale::Sizing::for_slots(0),
                0,
            )
        }
        .expect("synthetic capture buffers")
    }

    /// # Safety
    /// The attaching runtime or isolated fixture must have exclusive use of the global observer
    /// bindings. Keep Shared alive through hook restoration and callback quiescence once its
    /// doctrine store is bound.
    pub unsafe fn with_sizing(
        base: usize,
        trampoline: usize,
        frequency: u64,
        sizing: &crate::country_scale::Sizing,
    ) -> std::io::Result<Self> {
        let shared =
        // SAFETY: This sequence prepares its own attachment with no competing observer boundary.
        unsafe { Self::without_frames(base, trampoline, frequency, sizing) }?;
        shared.publish_steady_frames()?;
        shared.bind_doctrine_observer();
        Ok(shared)
    }

    fn bind_doctrine_observer(&self) {
        // SAFETY: `with_sizing` binds the store and all three handlers before any hook is
        // published. Shared keeps one owner of the store for its whole life, and a slow request
        // only holds another, so no request dropped on any path frees it; Shared itself is dropped
        // only after hook restoration and native callback quiescence.
        unsafe {
            collector_observers::doctrine_changes::bind(
                engine_allocation::SharedBox::as_ptr(&self.doctrine_store) as usize,
                collector_slow_tables::doctrines::observe,
            );
            collector_observers::doctrine_changes::bind_cost_consumption(
                collector_slow_tables::doctrines::observe_cost_consumption,
            );
            collector_observers::doctrine_changes::bind_gain(
                collector_slow_tables::doctrines::observe_gain,
            );
        }
    }

    pub(crate) fn publish_steady_frames(&self) -> std::io::Result<()> {
        for _ in 0..crate::frame_pool::STEADY {
            let frame = self.new_frame()?;
            self.publish_frame(frame, false)?;
        }
        Ok(())
    }

    /// # Safety
    /// Only the attaching runtime or an isolated collector fixture may prime the live observers.
    /// Exclude other observer boundaries, capture and detach from construction.
    pub(crate) unsafe fn without_frames(
        base: usize,
        trampoline: usize,
        frequency: u64,
        sizing: &crate::country_scale::Sizing,
    ) -> std::io::Result<Self> {
        let fixed_layout_bytes = engine_native::fixed_layout::longest_name();
        // SAFETY: The caller excludes competing observer boundaries, capture and detach.
        unsafe { Self::allocate(base, trampoline, frequency, sizing, fixed_layout_bytes) }
    }

    #[cfg(any(test, feature = "test-support"))]
    /// # Safety
    /// The fixture must have exclusive use of the global observer bindings. Keep Shared alive
    /// through callback quiescence once its doctrine store is bound.
    pub(crate) unsafe fn with_fixture_sizing(
        base: usize,
        trampoline: usize,
        frequency: u64,
        sizing: &crate::country_scale::Sizing,
        fixed_layout_bytes: usize,
    ) -> std::io::Result<Self> {
        // SAFETY: The isolated fixture owns these observer bindings.
        let shared = unsafe {
            Self::allocate(base, trampoline, frequency, sizing, fixed_layout_bytes)
        }?;
        shared.publish_steady_frames()?;
        shared.bind_doctrine_observer();
        Ok(shared)
    }

    unsafe fn allocate(
        base: usize,
        trampoline: usize,
        frequency: u64,
        sizing: &crate::country_scale::Sizing,
        fixed_layout_bytes: usize,
    ) -> std::io::Result<Self> {
        let fixed_layout_buffer = engine_allocation::default_vec::<u8>(fixed_layout_bytes)?;
        let roster = engine_allocation::boxed(Roster::with_counts(sizing.content))?;
        let country_cache =
            engine_allocation::shared(Cache::try_with_capacity(sizing.country_cells)?)?;
        let country_cells = country_cache.capacity();
        let extended::Homes {
            country_intel,
            templates: template_home,
            naval_combat: naval_combat_home,
            presentation_parts: presentation_parts_home,
            stability_parts: stability_parts_home,
        } = extended::Homes::new(&sizing.extended)?;
        let air = &sizing.extended.air;
        let mut raid_air_scores =
            engine_allocation::boxed(engine_raid_inputs::raid_air_scores::Held::default())?;
        raid_air_scores.grow(air.scores.regions, air.scores.countries, air.scores.rows)?;
        let raid_air_score_bytes = raid_air_scores.allocated_bytes();
        let pool_bytes = roster.allocated_bytes()
            + country_cache.allocated_bytes()
            + country_intel.allocated_bytes()
            + raid_air_score_bytes
            + fixed_layout_buffer.capacity();
        fn store<T>(new: impl FnOnce() -> T) -> std::io::Result<HeldStore<T>> {
            engine_allocation::boxed(new()).map(|store| HeldStore::new(store, 0))
        }
        let character_role_store = store(collector_characters::extended::character_inputs::RoleStore::new)?;
        let script_flag_store = store(collector_intel::intel::FlagStore::new)?;
        let script_variable_store = store(collector_intel::intel::VariableStore::new)?;
        let faction_goal_store = store(collector_factions::faction_goals::Store::default)?;
        let faction_companion_store = store(collector_factions::faction_companions::Store::default)?;
        let building_store = store(collector_construction::construction::BuildingStore::new)?;
        let leader_store = store(collector_governance::governance::LeaderStore::new)?;
        let party_store = store(collector_governance::governance::PartyStore::new)?;
        let wing_store = store(collector_air::extended::air::WingStore::new)?;
        let air_base_store = store(collector_air::extended::air::RegistrationStore::new)?;
        let mission_store = store(collector_air::extended::air::MissionStore::new)?;
        let rail_store = store(collector_naval_history::extended::naval_history::RailStore::new)?;
        let state_store = store(|| {
            acquisition_states::StateStore::new(&collector_observers::territory_changes::Observer)
        })?;
        let occupation_store =
            HeldStore::new(engine_allocation::boxed(acquisition_states::OccupationStore::new()?)?, 0);
        let war_store = store(acquisition_wars::WarStore::default)?;
        let advisor_store = store(collector_advisors::hired_advisors::AdvisorStore::new)?;
        let local_subunit_store = store(collector_model_inputs::model_inputs::LocalStore::default)?;
        let doctrine_store = engine_allocation::shared(Mutex::new(
            collector_slow_tables::doctrines::Store::default(),
        ))?;
        let counter_store = store(collector_country_counters::country_counters::CounterStore::observed)?;
        let appearance_store = store(collector_country_counters::country_appearance::AppearanceStore::default)?;
        let frame_priority =
            engine_allocation::shared(collector_workers::frame_priority::Pipeline::new())?;
        let army_stat_store = Some(collector_divisions::extended::division_presentation::held_store::Slot::new(
                    engine_allocation::boxed(
                        collector_divisions::attack_stats::ArmyStatStore::new(),
                    )?,
                )?);
        let province_unit_store = store(|| {
            collector_divisions::extended::province_unit_order::ProvinceUnitStore::new(
                &collector_divisions::province_unit_changes::Observer,
            )
        })?;
        let area_store = store(engine_native::cprovince::controller_areas::Store::new)?;
        let province_store = store(engine_native::cprovince::carry::RowStore::new)?;
        let weather_carry =
            engine_allocation::boxed(collector_weather::weather::carry::WeatherCarry::default())?;
        let mut slice_fingerprints = std::array::from_fn(|_| UnsafeCell::new(None));
        for (family, cell) in slice_fingerprints.iter_mut().enumerate() {
            if !matches!(
                family,
                collector_certificates::slicing::AIR_RELATIONS
                    | collector_certificates::slicing::AIR_HISTORIES
            ) {
                *cell.get_mut() = Some(engine_allocation::boxed(
                    collector_certificates::slicing::SliceFingerprints::new(),
                )?);
            }
        }
        let mut division_parts: [_; collector_divisions::division_census::MAX_PARTS - 1] =
            std::array::from_fn(|_| None);
        for part in &mut division_parts {
            *part = Some(engine_allocation::boxed(
                collector_divisions::division_census::Census::new_worker(),
            )?);
        }
        let frame_capacities =
            engine_allocation::shared(crate::frame_capacities::Capacities::new(FrameCapacities {
                core: sizing.core,
                map: sizing.map,
                extended: sizing.extended,
            }))?;
        let pool_bytes = engine_allocation::shared(AtomicU64::new(
            (pool_bytes
                + engine_allocation::SharedBox::<AtomicU64>::BYTES
                + engine_allocation::SharedBox::<collector_workers::frame_priority::Pipeline>::BYTES
                + engine_allocation::SharedBox::<crate::frame_capacities::Capacities>::BYTES)
                as u64,
        ))?;
        let air_wing_parts =
            std::array::from_fn(|_| collector_air::extended::air::AirWingJob::part());
        // SAFETY: `Shared::without_frames` runs during attach or an isolated fixture, priming
        // faction watches before capture or concurrent boundaries can observe them.
        unsafe {
            collector_factions::faction_goal_changes::prime();
            collector_factions::faction_companion_changes::prime();
        }
        if collector_memory::terminal::failed() {
            return Err(std::io::ErrorKind::OutOfMemory.into());
        }
        let shared = Self {
            acquisition: OnceLock::new(),
            acquisition_panics: AtomicU64::new(0),
            #[cfg(feature = "callback_profile")]
            profile: ProfilePhases::new(),
            native_tick_ns: AtomicU64::new(0),
            native_tick_calls: AtomicU64::new(0),
            base,
            trampoline,
            frequency,
            game_score_enabled: sizing.extended.game_score.enabled,
            capture_mode: replay_data::scope::CaptureMode::Full,
            tick_idle: None,
            frames: crate::frame_pool::FramePool::new(),
            frame_capacities,
            history_frames: collector_workers::frame_fence::Frames::default(),
            heap_waits: WaitCounter::new(),
            frame_priority,
            dropped: AtomicU64::new(0),
            pool_bytes,
            recording: AtomicBool::new(true),
            stop_spool: AtomicBool::new(false),
            spool_waker: OnceLock::new(),
            decode_waker: OnceLock::new(),
            roster: UnsafeCell::new(Some(roster)),
            roster_ready: AtomicBool::new(false),
            roster_sampling: AtomicBool::new(false),
            pending: UnsafeCell::new(LossBatch::default()),
            clock_capture: UnsafeCell::new(ClockCapture::default()),
            clock_required: AtomicUsize::new(0),
            clock_frames: AtomicUsize::new(0),
            cadence: UnsafeCell::new(CadenceState::default()),
            slice_fingerprints,
            project_runtime_store: UnsafeCell::new(Some(engine_allocation::boxed(
                collector_projects::projects::ProjectRuntimeStore::default(),
            )?)),
            country_cache: UnsafeCell::new(country_cache),
            raid_air_scores: HeldStore::new(raid_air_scores, raid_air_score_bytes),
            weather_carry: UnsafeCell::new(Some(weather_carry)),
            character_role_store,
            script_flag_store,
            script_variable_store,
            faction_goal_store,
            faction_companion_store,
            building_store,
            leader_store,
            party_store,
            wing_store,
            wing_map_flags: UnsafeCell::new(Default::default()),
            air_wing_parts: UnsafeCell::new(air_wing_parts),
            air_wing_part_starts: UnsafeCell::new((
                [0; collector_air::extended::air::WING_PARTS - 1],
                0,
            )),
            production_part_starts: UnsafeCell::new((
                [0; collector_production_daily::production_modifiers::MAX_PARTS - 1],
                0,
            )),
            air_base_store,
            mission_store,
            rail_store,
            state_store,
            occupation_store,
            war_store,
            army_stat_store,
            army_stat_store_bytes: AtomicU64::new(0),
            division_parts: UnsafeCell::new(division_parts),
            division_part_starts: UnsafeCell::new((
                [0; collector_divisions::division_census::MAX_PARTS - 1],
                0,
            )),
            order_split: UnsafeCell::new(collector_divisions::orders_parts::Split::default()),
            division_join_capacity: UnsafeCell::new(Default::default()),
            province_unit_store,
            area_store,
            province_store,
            advisor_store,
            local_subunit_store,
            doctrine_store,
            doctrine_store_bytes: AtomicU64::new(0),
            counter_store,
            appearance_store,
            force_next: AtomicBool::new(false),
            refresh_next: AtomicBool::new(false),
            forget_families: std::sync::atomic::AtomicU32::new(0),
            lexical_max: AtomicI32::new(-1),
            fixed_layout: OnceLock::new(),
            fixed_layout_buffer: UnsafeCell::new(fixed_layout_buffer),
            modifier_table: [AtomicU64::new(u64::MAX), AtomicU64::new(u64::MAX)],
            division_mark: AtomicU64::new(collector_new_divisions::new_divisions::UNKNOWN),
            country_cache_swap: Mutex::new(CountryCacheSwap::default()),
            country_cache_cells: AtomicUsize::new(country_cells),
            country_intel,
            template_home,
            naval_combat_home,
            presentation_parts_home,
            stability_parts_home,
            weather_temperature: Mutex::new(Default::default()),
            parked_packs: Mutex::new(Vec::new()),
            retired_parked: Mutex::new(Vec::new()),
            parked_total_bytes: AtomicU64::new(0),
            unparked_frames: AtomicUsize::new(0),
            retired_parked_pending: AtomicBool::new(false),
            large_frame_pool_latched: AtomicBool::new(false),
            builder_waker: OnceLock::new(),
                    #[cfg(test)]
            clock_frame_seam: OnceLock::new(),
                };
        Ok(shared)
    }

    /// # Safety
    /// Only the originating session's sizing pass may replace the pending cache. Keep the session
    /// live and exclude competing presizers and teardown.
    pub unsafe fn offer_country_cache(&self, cells: usize) {
        let Ok(mut swap) = self.country_cache_swap.lock() else {
            return;
        };
        if let Some(retired) = swap.retired.take() {
            self.pool_bytes
                .fetch_sub(retired.allocated_bytes() as u64, Ordering::Relaxed);
            drop(retired);
        }
        let installed = self.country_cache_cells.load(Ordering::Acquire);
        let offered = swap.next.as_ref().map_or(0, |next| next.capacity());
        if cells > installed && cells > offered {
            if let Some(previous) = swap.next.take() {
                self.pool_bytes
                    .fetch_sub(previous.allocated_bytes() as u64, Ordering::Relaxed);
            }
            let Ok(next) = Cache::try_with_capacity(cells).and_then(engine_allocation::shared)
            else {
                return;
            };
            self.pool_bytes
                .fetch_add(next.allocated_bytes() as u64, Ordering::Relaxed);
            swap.next = Some(next);
        }
    }

    pub(crate) fn install_offered_country_cache(&self) {
        let Ok(mut swap) = self.country_cache_swap.try_lock() else {
            return;
        };
        if swap.retired.is_some() {
            return;
        }
        let Some(next) = swap.next.take() else {
            return;
        };
        let cells = next.capacity();
        let current = unsafe { &mut *self.country_cache.get() };
        swap.retired = Some(std::mem::replace(current, next));
        self.country_cache_cells.store(cells, Ordering::Release);
    }

    fn publish_frame(&self, frame: Box<Captured>, ahead: bool) -> std::io::Result<()> {
        let unparked = !frame.extended.is_parked();
        let index = self.frames.vacant()?;
        if unparked {
            self.unparked_frames.fetch_add(1, Ordering::AcqRel);
        }
        self.frames.install(index, frame);
        if !unparked {
            self.frames.set_parked(index, true);
        }
        if ahead {
            self.frames.built_ahead(index);
        }
        self.frame_priority.publish();
        let published = self.frames.push(index);
        debug_assert!(published.is_ok());
        Ok(())
    }

    fn install_ready_frame(
        &self,
        claim: crate::frame_pool::GrowthClaim<'_>,
    ) -> std::io::Result<usize> {
        let index = self.frames.vacant()?;
        let built = match self.take_parked_pack() {
            Some((parked, bytes)) => match self.new_frame_parked() {
                Ok(mut frame) => {
                    self.unpark_with(&mut frame, parked);
                    self.parked_total_bytes.fetch_sub(bytes, Ordering::Relaxed);
                    Ok((frame, bytes))
                }
                Err(error) => {
                    self.park_pack_with_prior(parked, bytes);
                    Err(error)
                }
            },
            None => self.new_frame().map(|frame| (frame, 0)),
        };
        let (frame, credit) = built.inspect_err(|_| self.frames.abandon(index))?;
        self.unparked_frames.fetch_add(1, Ordering::AcqRel);
        self.frames.install_claimed_with_credit(index, frame, claim, credit);
        Ok(index)
    }

    pub fn parked_bytes(&self) -> u64 {
        self.parked_total_bytes.load(Ordering::Relaxed)
    }

    fn at_frame_limit(&self) -> bool {
        self.frames.at_limit()
    }

    fn try_claim_frame_growth(&self) -> Option<crate::frame_pool::GrowthClaim<'_>> {
        self.frames.try_claim_growth(
            crate::frame_pool::MAX_LIVE_FRAMES,
            crate::frame_pool::MAX_LIVE_BYTES,
        )
    }

    #[inline(never)]
    pub(crate) fn new_frame(&self) -> std::io::Result<Box<Captured>> {
        self.frame_for(&self.frame_capacities.published(), false)
    }

    #[inline(never)]
    pub(crate) fn new_frame_parked(&self) -> std::io::Result<Box<Captured>> {
        self.frame_for(&self.frame_capacities.published(), true)
    }

    fn frame_for(&self, capacities: &FrameCapacities, parked: bool) -> std::io::Result<Box<Captured>> {
        let mut frame = engine_allocation::boxed(
            // SAFETY: The session or isolated fixture owns this frame's observer allocations and
            // excludes teardown.
            unsafe {
                Captured::with_capacities_mode(
                    &capacities.core,
                    &capacities.map,
                    &capacities.extended,
                    parked,
                )
            }?,
        )?;
        if !parked {
            frame.extended.release_transient();
            frame.extended.share_country_intel(&self.country_intel);
            frame.extended.share_template_home(&self.template_home);
            frame
                .extended
                .share_presentation_parts_home(&self.presentation_parts_home);
            frame
                .extended
                .share_stability_parts_home(&self.stability_parts_home);
        }
        frame
            .extended
            .share_naval_combat_home(&self.naval_combat_home);
        frame.prepare_clock(self.clock_required())?;
        if collector_memory::terminal::failed() {
            return Err(std::io::ErrorKind::OutOfMemory.into());
        }
        Ok(frame)
    }

    /// # Safety
    /// Only the session frame builder or isolated fixture may prepare a spare. Ensure the observer
    /// stores remain live throughout its preparation.
    pub(crate) unsafe fn build_frame_ahead(&self) -> std::io::Result<()> {
        if self.frames.spool_stalled() {
            return Ok(());
        }
        let Some(claim) = self.try_claim_frame_growth() else {
            return Ok(());
        };
        let index = self.install_ready_frame(claim)?;
        self.frames.built_ahead(index);
        self.frame_priority.publish();
        let published = self.frames.push(index);
        debug_assert!(published.is_ok());
        Ok(())
    }

    /// # Safety
    /// The ownership and lifetime requirements of build_ahead_until apply.
    pub unsafe fn build_ahead_until_with_grace(
        &self,
        stop: &AtomicBool,
        grace: std::time::Duration,
        mut follow: impl FnMut(),
        mut observe: impl FnMut(BuildAhead),
    ) -> std::io::Result<()> {
        let _ = self.builder_waker.set(std::thread::current());
        loop {
            follow();
            if stop.load(Ordering::Acquire) || self.acquisition_failed() {
                return Ok(());
            }
            let needs_ahead = || {
                let free = self.frames.free_unparked();
                let can_reuse = self.frames.len() > free;
                let need_growth = free == 0 || self.frames.live() < crate::frame_pool::SURPLUS_CAP;
                crate::frame_pool::builds_ahead(free, self.frames.spool_stalled())
                    && (can_reuse || (need_growth && !self.at_frame_limit()))
            };
            if needs_ahead() {
                if !grace.is_zero()
                    && self.frames.live() >= crate::frame_pool::STEADY
                    && self.frames.free_unparked() > 0
                {
                    let deadline = std::time::Instant::now() + grace;
                    loop {
                        let Some(remaining) =
                            deadline.checked_duration_since(std::time::Instant::now())
                        else {
                            break;
                        };
                        if remaining.is_zero() {
                            break;
                        }
                        std::thread::park_timeout(remaining);
                        if stop.load(Ordering::Acquire) || self.acquisition_failed() {
                            return Ok(());
                        }
                        if self.frames.free_unparked() == 0 || !needs_ahead() {
                            break;
                        }
                    }
                    follow();
                    if stop.load(Ordering::Acquire) || self.acquisition_failed() {
                        return Ok(());
                    }
                    if !needs_ahead() {
                        continue;
                    }
                }
                if let Some(parked_index) = self.frames.take_parked_free() {
                    observe(BuildAhead::Starting);
                    let ok = self.ensure_parked_packs(parked_index);
                    let restored = self.frames.restore(parked_index);
                    debug_assert!(restored.is_ok());
                    if !ok {
                        return Err(engine_allocation::oom());
                    }
                    observe(BuildAhead::Free);
                    continue;
                }
                if needs_ahead() {
                    observe(BuildAhead::Starting);
                    // SAFETY: The dedicated builder or owning fixture prepares a spare while observers
                    // remain live.
                    unsafe { self.build_frame_ahead() }?;
                    observe(BuildAhead::Free);
                    continue;
                }
            }
            observe(BuildAhead::Parking);
            std::thread::park();
        }
    }

    /// # Safety
    /// Take an hour's frame only during admitted capture or an isolated fixture. Settle the unique
    /// slot claim before another owner can recycle it.
    pub unsafe fn take_frame(&self, grow_ns: &mut u64) -> Option<usize> {
        *grow_ns = 0;
        if self.acquisition_failed() {
            return None;
        }
        use crate::frame_pool::HourFrame;
        let finish_free = |index: usize| -> Option<usize> {
            self.frames.taken(index);
            self.frame_priority.claim();
            // SAFETY: This stage owns the installed frame slot.
            unsafe { self.frame_stage(index, FrameStage::Callback) };
            let free_unparked = self.frames.free_unparked();
            if free_unparked < crate::frame_pool::AHEAD
                && (self.frames.len() > free_unparked || !self.at_frame_limit())
            {
                self.wake_builder();
            }
            if !self.hold_clock(index) {
                self.return_frame(index, Return::Idle);
                return None;
            }
            if !self.ensure_parked_packs(index) {
                self.return_frame(index, Return::Idle);
                return None;
            }
            Some(index)
        };
        let wait_for_pipeline = || -> Option<usize> {
            if !self.frames.has_pipeline_work() {
                return None;
            }
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(2_000);
            while !self.acquisition_failed() && !self.frames.spool_stalled() {
                // SAFETY: This consumer owns the queue removal for the named pool.
                if let Some(index) = unsafe { self.frames.pop() } {
                    return Some(index);
                }
                let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                if remaining.is_zero() || !self.frames.has_pipeline_work() {
                    break;
                }
                self.frames.wait_for_free(remaining.min(std::time::Duration::from_millis(50)));
            }
            None
        };
        match crate::frame_pool::hour_frame(
            // SAFETY: This consumer owns the queue removal for the named pool.
            unsafe { self.frames.pop() },
            self.frames.spool_stalled(),
            self.at_frame_limit(),
        ) {
            HourFrame::Free(index) => {
                if self.frames.is_parked(index)
                    && self.unparked_frames.load(Ordering::Acquire) >= 1
                    && let Some(hot) = self.frames.pop_unparked()
                {
                    let restored = self.frames.restore(index);
                    debug_assert!(restored.is_ok());
                    return finish_free(hot);
                }
                return finish_free(index);
            }
            HourFrame::DropStalled => {
                self.frames.drop_stalled();
                return None;
            }
            HourFrame::DropLimit => {
                if let Some(index) = wait_for_pipeline() {
                    return finish_free(index);
                }
                if self.frames.spool_stalled() {
                    self.frames.drop_stalled();
                } else {
                    self.frames.drop_limit();
                }
                return None;
            }
            HourFrame::Grow => {}
        }
        let Some(claim) = self.try_claim_frame_growth() else {
            if let Some(index) = wait_for_pipeline() {
                return finish_free(index);
            }
            if self.frames.spool_stalled() {
                self.frames.drop_stalled();
            } else {
                self.frames.drop_limit();
            }
            return None;
        };
        self.wake_builder();
        let started = qpc();
        let index = self.install_ready_frame(claim).ok()?;
        let elapsed = self.ns(qpc() - started);
        self.frames.grew(elapsed);
        #[cfg(feature = "callback_profile")]
        self.profile
            .frame_grow_ns
            .fetch_add(elapsed, Ordering::Relaxed);
        *grow_ns = elapsed;
        // SAFETY: This stage owns the installed frame slot.
        unsafe { self.frame_stage(index, FrameStage::Callback) };
        self.frame_priority.refresh();
        Some(index)
    }

    fn adjust_parked_bytes(&self, before: u64, after: u64) {
        if after != before {
            let delta = after.wrapping_sub(before);
            self.parked_total_bytes.fetch_add(delta, Ordering::Relaxed);
            self.frames.adjust_live_bytes(before, after);
        }
    }

    pub(crate) const MAX_PARKED_PACKS: usize = 4;
    const LARGE_PARKED_DIRECT_RETIRE_BYTES: u64 = 256 * 1024 * 1024;

    fn park_pack_from_frame(
        &self,
        index: usize,
        frame_after: u64,
        parked: Box<extended::ParkedPacks>,
    ) {
        const MAX_RETIRED_PARKED: usize = 1;
        let parked_bytes = parked.allocated_bytes() as u64;
        let retired = if parked_bytes >= Self::LARGE_PARKED_DIRECT_RETIRE_BYTES {
            Some(parked)
        } else if let Ok(mut slots) = self.parked_packs.lock() {
            if slots.len() < Self::MAX_PARKED_PACKS && engine_allocation::reserve(&mut slots, 1).is_ok() {
                slots.push(parked);
                self.parked_total_bytes
                    .fetch_add(parked_bytes, Ordering::Relaxed);
                self.frames
                    .transfer_slot_bytes(index, frame_after, parked_bytes);
                None
            } else {
                Some(parked)
            }
        } else {
            Some(parked)
        };
        let Some(retired) = retired else {
            return;
        };
        let overflow = if let Ok(mut queue) = self.retired_parked.lock() {
            if queue.len() < MAX_RETIRED_PARKED && engine_allocation::reserve(&mut queue, 1).is_ok()
            {
                queue.push(retired);
                self.parked_total_bytes
                    .fetch_add(parked_bytes, Ordering::Relaxed);
                self.frames
                    .transfer_slot_bytes(index, frame_after, parked_bytes);
                self.retired_parked_pending.store(true, Ordering::Release);
                None
            } else {
                Some(retired)
            }
        } else {
            Some(retired)
        };
        if let Some(overflow) = overflow {
            drop(overflow);
            self.set_frame_bytes(index, frame_after);
        }
    }

    fn park_pack_with_prior(&self, parked: Box<extended::ParkedPacks>, prior_bytes: u64) {
        let after = parked.allocated_bytes() as u64;
        let retired = if after >= Self::LARGE_PARKED_DIRECT_RETIRE_BYTES {
            Some(parked)
        } else if let Ok(mut slots) = self.parked_packs.lock() {
            if slots.len() < Self::MAX_PARKED_PACKS && engine_allocation::reserve(&mut slots, 1).is_ok() {
                slots.push(parked);
                self.adjust_parked_bytes(prior_bytes, after);
                None
            } else {
                Some(parked)
            }
        } else {
            Some(parked)
        };
        if let Some(retired) = retired {
            self.retire_parked_pack_with_prior(retired, prior_bytes);
        }
    }

    fn retire_parked_pack_with_prior(
        &self,
        retired: Box<extended::ParkedPacks>,
        prior_bytes: u64,
    ) {
        const MAX_RETIRED_PARKED: usize = 1;
        let after = retired.allocated_bytes() as u64;
        let overflow = if let Ok(mut queue) = self.retired_parked.lock() {
            if queue.len() < MAX_RETIRED_PARKED && engine_allocation::reserve(&mut queue, 1).is_ok()
            {
                queue.push(retired);
                self.adjust_parked_bytes(prior_bytes, after);
                self.retired_parked_pending.store(true, Ordering::Release);
                None
            } else {
                Some(retired)
            }
        } else {
            Some(retired)
        };
        if let Some(overflow) = overflow {
            drop(overflow);
            self.adjust_parked_bytes(prior_bytes, 0);
        }
    }

    pub fn has_retired_parked(&self) -> bool {
        self.retired_parked_pending.load(Ordering::Acquire)
    }

    const LARGE_FRAME_PARK_BYTES: u64 = 160 * 1024 * 1024;

    pub fn large_frame_pool(&self) -> bool {
        if self.large_frame_pool_latched.load(Ordering::Relaxed) {
            return true;
        }
        if self.frames.max_slot_bytes() >= Self::LARGE_FRAME_PARK_BYTES {
            self.large_frame_pool_latched.store(true, Ordering::Relaxed);
            return true;
        }
        false
    }

    pub(crate) fn steady_frame_target(&self) -> usize {
        crate::frame_pool::STEADY
    }

    pub fn needs_steady_park(&self) -> bool {
        self.unparked_frames.load(Ordering::Acquire) >= crate::frame_pool::STEADY
            && self.frames.steady_park_ready()
    }

    pub fn detach_idle_steady_frame(&self) -> bool {
        if !self.needs_steady_park() {
            return false;
        }
        let keep = crate::frame_pool::AHEAD;
        let Some(index) = self.frames.take_oldest_idle(keep) else {
            return false;
        };
        // SAFETY: `take_oldest_idle` claimed exclusive `HELD` ownership of this frame slot.
        let frame = unsafe { &mut *self.frames[index].load(Ordering::Acquire) };
        let parked = frame.extended.take_parked_packs();
        if parked.is_some() {
            frame.park_core_buffers();
            // SAFETY: `take_oldest_idle` holds exclusive ownership of this parked slot.
            unsafe { frame.map.park_buffers() };
            self.unparked_frames.fetch_sub(1, Ordering::AcqRel);
            self.frames.set_parked(index, true);
            self.set_frame_bytes(index, frame.allocated_bytes() as u64);
        }
        let restored = self.frames.restore(index);
        debug_assert!(restored.is_ok());
        if let Some(parked) = parked {
            self.retire_parked_pack_with_prior(parked, 0);
            return true;
        }
        false
    }

    pub fn park_idle_steady_frame(&self) -> bool {
        if self.unparked_frames.load(Ordering::Acquire) < crate::frame_pool::STEADY
            || !self.frames.steady_idle()
        {
            return false;
        }
        let Some(index) = self.frames.take_oldest_idle(crate::frame_pool::AHEAD) else {
            return false;
        };
        // SAFETY: `take_oldest_idle` claimed exclusive `HELD` ownership of this frame slot.
        let frame = unsafe { &mut *self.frames[index].load(Ordering::Acquire) };
        let freed = frame.extended.discard_parked_packs();
        if freed {
            self.unparked_frames.fetch_sub(1, Ordering::AcqRel);
            self.frames.set_parked(index, true);
            self.set_frame_bytes(index, frame.allocated_bytes() as u64);
        }
        let restored = self.frames.restore(index);
        debug_assert!(restored.is_ok());
        freed
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn idle_until_steady(&self) {
        let steady = crate::frame_pool::STEADY;
        let bound = self.frames.live().saturating_sub(steady) * crate::frame_pool::SURPLUS_STREAK as usize;
        for _ in 0..=bound {
            if self.frames.live() <= steady {
                return;
            }
            // SAFETY: Tests call this only while they hold no frame of this fixture.
            let slot = unsafe { self.take_frame(&mut 0) }.expect("an idle frame");
            // SAFETY: The frame was just taken and nothing else uses it.
            unsafe { self.recycle_frame_prepared(slot) };
        }
        panic!("surplus frames leave after their idle streak");
    }

    pub fn drain_surplus_parked(&self) -> bool {
        if self.frames.live() > crate::frame_pool::STEADY {
            return false;
        }
        let steady_idle = self.frames.steady_idle();
        let unparked = self.unparked_frames.load(Ordering::Acquire);
        if !steady_idle && unparked < crate::frame_pool::STEADY {
            return false;
        }
        let drained = match self.parked_packs.lock() {
            Ok(mut slots) => {
                if slots.is_empty()
                    || self.frames.live() > crate::frame_pool::STEADY
                    || (!self.frames.steady_idle()
                        && self.unparked_frames.load(Ordering::Acquire)
                            < crate::frame_pool::STEADY)
                {
                    return false;
                }
                std::mem::take(&mut *slots)
            }
            Err(_) => return false,
        };
        let bytes: u64 = drained
            .iter()
            .map(|entry| entry.allocated_bytes() as u64)
            .sum();
        drop(drained);
        self.adjust_parked_bytes(bytes, 0);
        true
    }

    pub fn drain_retired_parked(&self) -> bool {
        let drained = match self.retired_parked.lock() {
            Ok(mut queue) => {
                self.retired_parked_pending.store(false, Ordering::Release);
                std::mem::take(&mut *queue)
            }
            Err(_) => return false,
        };
        if drained.is_empty() {
            return false;
        }
        let bytes: u64 = drained
            .iter()
            .map(|entry| entry.allocated_bytes() as u64)
            .sum();
        drop(drained);
        self.adjust_parked_bytes(bytes, 0);
        true
    }

    fn unpark_with(&self, frame: &mut Captured, parked: Box<extended::ParkedPacks>) {
        frame.extended.install_parked_packs(parked);
        let mut capacities = self.frame_capacities.published();
        frame.grow(&mut capacities.core);
        // SAFETY: the caller exclusively owns this frame while observer storage stays live.
        unsafe { frame.map.grow(&mut capacities.map) };
    }

    fn take_parked_pack(&self) -> Option<(Box<extended::ParkedPacks>, u64)> {
        self.parked_packs.lock().ok().and_then(|mut slots| {
            let parked = slots.pop()?;
            let bytes = parked.allocated_bytes() as u64;
            Some((parked, bytes))
        })
    }

    fn ensure_parked_packs(&self, index: usize) -> bool {
        // SAFETY: caller exclusively owns the frame slot just taken for capture.
        let frame = unsafe { &mut *self.frames[index].load(Ordering::Acquire) };
        if !frame.extended.is_parked() {
            return true;
        }
        if let Some((parked, bytes)) = self.take_parked_pack() {
            self.unpark_with(frame, parked);
            self.unparked_frames.fetch_add(1, Ordering::AcqRel);
            self.frames.set_parked(index, false);
            let after = frame.allocated_bytes() as u64;
            self.parked_total_bytes.fetch_sub(bytes, Ordering::Relaxed);
            self.frames
                .transfer_slot_bytes(index, after, 0_u64.wrapping_sub(bytes));
            !collector_memory::terminal::failed()
        } else {
            let mut capacities = self.frame_capacities.published();
            frame.extended.hydrate_parked_packs(&capacities.extended);
            frame.grow(&mut capacities.core);
            // SAFETY: caller exclusively owns this frame while observer storage stays live.
            unsafe { frame.map.grow(&mut capacities.map) };
            frame.extended.share_country_intel(&self.country_intel);
            frame.extended.share_template_home(&self.template_home);
            frame
                .extended
                .share_presentation_parts_home(&self.presentation_parts_home);
            frame
                .extended
                .share_stability_parts_home(&self.stability_parts_home);
            if !frame.extended.is_parked() {
                self.unparked_frames.fetch_add(1, Ordering::AcqRel);
                self.frames.set_parked(index, false);
            }
            self.set_frame_bytes(index, frame.allocated_bytes() as u64);
            !collector_memory::terminal::failed()
        }
    }

    pub fn grow_parked_packs(&self, capacities: &mut extended::Capacities) {
        struct PriorCharge<'a> {
            shared: &'a Shared,
            bytes: u64,
        }
        impl PriorCharge<'_> {
            fn take(mut self) -> u64 {
                let bytes = self.bytes;
                self.bytes = 0;
                bytes
            }
        }
        impl Drop for PriorCharge<'_> {
            fn drop(&mut self) {
                if self.bytes != 0 {
                    self.shared.adjust_parked_bytes(self.bytes, 0);
                }
            }
        }
        let mut grown = 0usize;
        loop {
            let (mut parked, charge) = match self.parked_packs.lock() {
                Ok(mut slots) => {
                    if grown >= slots.len() {
                        break;
                    }
                    let parked = slots.remove(0);
                    let bytes = parked.allocated_bytes() as u64;
                    (parked, PriorCharge { shared: self, bytes })
                }
                Err(_) => break,
            };
            parked.grow(capacities);
            self.park_pack_with_prior(parked, charge.take());
            grown += 1;
        }
    }

    /// # Safety
    /// Only this frame pool's spool consumer may publish its stall status and wake the builder.
    pub unsafe fn spool_stalled(&self, stalled: bool) {
        self.frames.set_spool_stalled(stalled);
        if !stalled {
            self.wake_builder();
        }
    }

    fn wake_builder(&self) {
        if let Some(builder) = self.builder_waker.get() {
            builder.unpark();
        }
    }

    fn hold_clock(&self, index: usize) -> bool {
        let frame = unsafe { &mut *self.frames[index].load(Ordering::Acquire) };
        let before = frame.clock_bytes();
        let held = frame.prepare_clock(self.clock_required()).is_ok();
        if frame.clock_bytes() != before {
            self.set_frame_bytes(index, frame.allocated_bytes() as u64);
        }
        held
    }

    /// # Safety
    /// Update the stage only for the installed frame that the current pipeline stage owns.
    pub unsafe fn frame_stage(&self, index: usize, stage: FrameStage) {
        self.frames.stage(index, stage, qpc() as u64);
    }

    /// # Safety
    /// Only the active sizing owner may take an idle frame to grow it. Return the slot exactly once
    /// before releasing the sizing pass.
    pub unsafe fn take_idle_frame_for_growth(&self, index: usize) -> bool {
        if !self.frames.is_parked(index)
            && self.unparked_frames.load(Ordering::Acquire) <= crate::frame_pool::AHEAD
        {
            return false;
        }
        if !self.frames.take(index, crate::frame_pool::AHEAD) {
            return false;
        }
        self.frame_priority.claim();
        true
    }

    pub fn wake_spool(&self) {
        if let Some(spool) = self.spool_waker.get() {
            spool.unpark();
        }
    }

    pub fn buffers_backlogged(&self) -> bool {
        self.frames.len() <= 1
    }

    pub fn acquisition_failed(&self) -> bool {
        collector_memory::terminal::failed() || self.acquisition_panics.load(Ordering::Acquire) != 0
    }

    pub fn set_frame_bytes(&self, index: usize, bytes: u64) {
        self.frames.set_slot_bytes(index, bytes);
    }

    pub(crate) fn pool_owned(&self) -> u64 {
        self.pool_bytes
            .load(Ordering::Relaxed)
            .wrapping_add(self.frames.slot_bytes())
            .wrapping_add(self.frames.live_bytes())
    }

    pub fn pool_total(&self) -> u64 {
        self.pool_owned()
            .wrapping_add(collector_air_histories::air_histories::retained_bytes() as u64)
            .wrapping_add(
                self.army_stat_store
                    .as_ref()
                    .map_or(0, |slot| slot.spare_bytes()),
            )
    }

    /// # Safety
    /// The caller must exclusively own the installed slot at index, with no outstanding decode,
    /// spool, sizing or helper borrow, and give up that claim on return to the pool.
    pub(crate) unsafe fn prepare_frame_for_reuse(&self, index: usize) {
        // SAFETY: Caller satisfies the same exclusive-ownership contract for this slot.
        unsafe { self.prepare_frame_for_reuse_steady(index, true) };
    }

    /// # Safety
    /// The caller must exclusively own the installed slot at index, with no outstanding decode,
    /// spool, sizing or helper borrow, and give up that claim on return to the pool.
    pub unsafe fn prepare_frame_for_reuse_steady(&self, index: usize, recount: bool) {
        let frame = unsafe { &mut *self.frames[index].load(Ordering::Acquire) };
        let before = self.frames.slot(index).bytes.load(Ordering::Relaxed);
        frame.reset_verdicts();
        frame.verdicts_reset = true;
        frame.extended.release_transient();
        let keep_unparked = crate::frame_pool::STEADY;
        let parked = if !frame.extended.is_parked()
            && self.frames.free_unparked() >= crate::frame_pool::AHEAD
            && self
                .unparked_frames
                .try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                    (count > keep_unparked).then_some(count - 1)
                })
                .is_ok()
        {
            match frame.extended.take_parked_packs() {
                Some(parked) => {
                    frame.park_core_buffers();
                    // SAFETY: Caller exclusively owns this frame slot during reuse preparation.
                    unsafe { frame.map.park_buffers() };
                    self.frames.set_parked(index, true);
                    Some(parked)
                }
                None => {
                    self.unparked_frames.fetch_add(1, Ordering::AcqRel);
                    None
                }
            }
        } else {
            None
        };
        let result = frame.prepare_clock(self.clock_required());
        if let Some(parked) = parked {
            let after = frame.allocated_bytes() as u64;
            self.park_pack_from_frame(index, after, parked);
        } else if recount || before == 0 {
            let after = frame.allocated_bytes() as u64;
            if after != before || before == 0 {
                self.set_frame_bytes(index, after);
            }
        }
        collector_workers::private_heap::PRIVATE_HEAP.maybe_flush_thread_cache();
        if result.is_err() {
            self.recording.store(false, Ordering::Release);
        }
    }

    fn recycle_frame_kept(&self, index: usize) {
        self.return_frame(index, Return::Kept);
    }

    /// # Safety
    /// The caller must exclusively own the installed slot at index, with no outstanding decode,
    /// spool, sizing or helper borrow, and give up that claim on return to the pool.
    pub unsafe fn recycle_frame_prepared(&self, index: usize) {
        // SAFETY: This owner has finished using the frame and no other stage or helper borrows it.
        unsafe { self.prepare_frame_for_reuse(index) };
        // SAFETY: This is the last owner of the installed slot and all other uses have ended.
        unsafe { self.recycle_frame(index) };
    }

    /// # Safety
    /// The caller must exclusively own the installed slot at index, with no outstanding decode,
    /// spool, sizing or helper borrow, and give up that claim on return to the pool.
    pub unsafe fn restore_idle_frame_prepared(&self, index: usize) {
        // SAFETY: This owner has finished using the frame and no other stage or helper borrows it.
        unsafe { self.prepare_frame_for_reuse(index) };
        self.return_frame(index, Return::Idle);
    }

    /// # Safety
    /// The caller must exclusively own the installed slot at index, with no outstanding decode,
    /// spool, sizing or helper borrow, and give up that claim on return to the pool.
    pub unsafe fn recycle_frame(&self, index: usize) {
        // SAFETY: The frame was removed from its slot after every previous use ended.
        unsafe {
            self.free_surplus(
                // SAFETY: This is the last owner of the installed slot and all other uses have ended.
                self.recycle_frame_unfreed(index),
            )
        };
    }

    #[must_use]
    /// # Safety
    /// The caller must exclusively own the installed slot at index, with no outstanding decode,
    /// spool, sizing or helper borrow, and give up that claim on return to the pool.
    pub unsafe fn recycle_frame_unfreed(&self, index: usize) -> Option<Box<Captured>> {
        self.return_frame(index, Return::Newest)
    }

    /// # Safety
    /// Drop only this session's retired frame outside its owning slot, after any users of that
    /// frame have joined.
    pub unsafe fn free_surplus(&self, frame: Option<Box<Captured>>) {
        drop(frame);
    }

    fn return_frame(&self, index: usize, how: Return) -> Option<Box<Captured>> {
        // SAFETY: The spool or refusing capture is the last owner of this frame slot.
        unsafe { self.history_frames.recycle(&self.frames.slot(index).fence) };
        unsafe {
            (&mut *self.frames[index].load(Ordering::Acquire))
                .dropped_before
                .clear();
        }
        // SAFETY: This stage owns the installed frame slot.
        unsafe { self.frame_stage(index, FrameStage::Free) };
        if how == Return::Newest && self.frames.surplus_for(self.steady_frame_target()) {
            // SAFETY: This caller exclusively owns the frame slot before vacating or returning it.
            let is_parked = unsafe { (*self.frames[index].load(Ordering::Acquire)).extended.is_parked() };
            if !is_parked
                && let Some(parked_index) = self.frames.take_parked_free()
            {
                // SAFETY: `take_parked_free` claimed exclusive ownership of the parked slot.
                let evicted = unsafe { self.frames.vacate(parked_index) };
                if !evicted.extended.is_parked() {
                    self.unparked_frames.fetch_sub(1, Ordering::AcqRel);
                }
                let published = self.frames.push(index);
                debug_assert!(published.is_ok());
                self.frame_priority.refresh();
                return Some(evicted);
            }
            // SAFETY: The caller owns the installed slot and all other frame users are finished.
            let evicted = unsafe { self.frames.vacate(index) };
            if !evicted.extended.is_parked() {
                self.unparked_frames.fetch_sub(1, Ordering::AcqRel);
            }
            return Some(evicted);
        }
        self.frame_priority.publish();
        let published = if how == Return::Idle {
            self.frames.restore(index)
        } else {
            self.frames.push(index)
        };
        debug_assert!(published.is_ok());
        self.frame_priority.refresh();
        None
    }

    fn take_army_stat_store(
        &self,
    ) -> Option<collector_divisions::extended::division_presentation::held_store::Loan> {
        self.army_stat_store.as_ref().and_then(|slot| slot.take())
    }

    pub(crate) fn return_army_stat_store(
        &self,
        mut store: collector_divisions::extended::division_presentation::held_store::Loan,
    ) {
        store.prepare_return();
        charge(
            &self.pool_bytes,
            &self.army_stat_store_bytes,
            store.allocated_bytes() as u64,
        );
        drop(store);
    }

    pub fn ns(&self, ticks: i64) -> u64 {
        ((ticks.max(0) as u128 * 1_000_000_000) / self.frequency as u128) as u64
    }

    /// # Safety
    /// Prepare only unpublished attach state or isolated fixture state using its own image, before
    /// publishing a callback that can use these buffers.
    pub unsafe fn prepare_clock_capture(&mut self, memory: &impl engine_native_memory::Memory) {
        let native = cgame_state::campaign_id_len(memory, self.base).unwrap_or(0);
        self.prepare_clock_len(native);
    }

    pub(crate) fn prepare_clock_len(&mut self, len: usize) {
        let capture = std::ptr::from_mut::<ClockCapture>(self.clock_capture.get_mut());
        // SAFETY: `&mut self`: no hook runs and nothing else holds the clock buffers.
        let _ = engine_allocation::advisory(|| unsafe { self.grow_own_clock(&mut *capture, len) });
        self.grow_free_clocks(len, 0);
        *self.clock_frames.get_mut() = len;
    }

    /// # Safety
    /// Only the spool's exclusive sizing pass may prepare this session's frames while respecting
    /// every slot claim.
    pub unsafe fn prepare_frame_clocks(&self, memory: &impl engine_native_memory::Memory) {
        let native = cgame_state::campaign_id_len(memory, self.base).unwrap_or(0);
        let required = native.max(self.clock_required());
        if required > self.clock_frames.load(Ordering::Acquire) {
            self.grow_free_clocks(required, crate::frame_pool::AHEAD);
            self.clock_frames.store(required, Ordering::Release);
        }
    }

    fn grow_free_clocks(&self, required: usize, keep: usize) {
        for index in 0..self.frames.made() {
            if !self.frames.take(index, keep) {
                continue;
            }
            self.frame_priority.claim();
            #[cfg(test)]
            if let Some(seam) = self.clock_frame_seam.get() {
                seam();
            }
            let frame = unsafe { &mut *self.frames[index].load(Ordering::Acquire) };
            let before = frame.clock_bytes();
            let _ = engine_allocation::advisory(|| frame.prepare_clock(required));
            if frame.clock_bytes() != before {
                self.set_frame_bytes(index, frame.allocated_bytes() as u64);
            }
            self.return_frame(index, Return::Idle);
        }
    }

    /// The capture's own clock buffers grown to hold a `required`-byte campaign id. Each
    /// buffer is checked rather than a remembered length: the loss witnesses trade places with
    /// the frames' as hours pass.
    ///
    /// # Safety
    /// The caller is the running capture, or holds `&mut self`.
    unsafe fn grow_own_clock(
        &self,
        capture: &mut ClockCapture,
        required: usize,
    ) -> std::io::Result<()> {
        let cadence = unsafe { &mut *self.cadence.get() };
        let pending = unsafe { &mut *self.pending.get() };
        let bytes = |capture: &ClockCapture, cadence: &CadenceState, pending: &LossBatch| {
            capture.allocated_bytes()
                + cadence.prev_campaign.allocated_bytes()
                + pending.allocated_bytes()
        };
        let before = bytes(capture, cadence, pending);
        let result = (|| {
            capture.entry.prepare(required)?;
            capture.previous.prepare(required)?;
            cadence.prev_campaign.prepare(required)?;
            pending.prepare(required)
        })();
        self.pool_bytes.fetch_add(
            (bytes(capture, cadence, pending) - before) as u64,
            Ordering::Relaxed,
        );
        result?;
        capture.prepared = capture.prepared.max(required);
        Ok(())
    }

    /// The capture's clock destination, its own buffers grown first when the game holds a
    /// longer campaign id than they do. It takes no lock and waits for nothing: these buffers
    /// are the running capture's alone, and the frame it takes is grown by [`Self::take_frame`]. A
    /// refused growth is the collector's allocation failure; the hour's clock read then fails.
    ///
    /// # Safety
    /// The running capture, which makes no other borrow of the clock buffers while this one lives;
    /// the borrow ends with the hour.
    #[expect(clippy::mut_from_ref, reason = "the running capture owns the clock buffers alone")]
    unsafe fn prepared_clock_capture(
        &self,
        memory: &impl engine_native_memory::Memory,
    ) -> &mut ClockCapture {
        let required = cgame_state::campaign_id_len(memory, self.base).unwrap_or(0);
        self.clock_required.fetch_max(required, Ordering::Release);
        let capture = unsafe { &mut *self.clock_capture.get() };
        if !collector_memory::terminal::failed() {
            let _ = unsafe { self.grow_own_clock(capture, required) };
        }
        capture
    }

    pub(crate) fn clock_required(&self) -> usize {
        self.clock_required.load(Ordering::Acquire)
    }

    /// # Safety
    /// Prepare only unpublished attach state or isolated fixture state using its own image, before
    /// publishing a callback that can use these buffers.
    pub unsafe fn prepare_roster(&mut self, memory: &impl engine_native_memory::Memory) {
        let roster = self
            .roster
            .get_mut()
            .as_mut()
            .expect("roster before publication");
        let before = roster.allocated_bytes();
        roster.prepare(memory, self.base);
        self.pool_bytes.fetch_add(
            (roster.allocated_bytes() - before) as u64,
            Ordering::Relaxed,
        );
    }

    /// # Safety
    /// Captures only: the capture gate keeps observed command-batch writers out of the roster
    /// `memory` reads; after an unproven hook publication, a batch already running then is not
    /// observed. Portrait writers may still run, so a portrait read here would need the capture's
    /// pre-images.
    unsafe fn sample_roster(
        &self,
        memory: &impl engine_native_memory::Memory,
        clock: Option<Clock<&[u8]>>,
    ) {
        self.sample_content_roster(memory, clock.map(|clock| clock.hour));
    }

    pub(crate) fn sample_content_roster(&self, memory: &impl Memory, hour: Option<i32>) {
        if hour.is_none()
            || self.roster_ready.load(Ordering::Acquire)
            || self
                .roster_sampling
                .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
                .is_err()
        {
            return;
        }
        if !self.roster_ready.load(Ordering::Acquire) {
            let _reads =
                collector_memory::read_accounting::table(replay_data::rows::TableId::Players);
            let roster = unsafe { (&mut *self.roster.get()).as_mut().unwrap() };
            roster.sample(memory, self.base, hour);
            self.roster_ready.store(roster.sampled(), Ordering::Release);
        }
        self.roster_sampling.store(false, Ordering::Release);
        self.wake_spool();
    }
}

pub fn completed_callback_ticks(base: &AtomicI64, tail: &AtomicI64) -> Option<i64> {
    let base = base.load(Ordering::Acquire);
    let tail = tail.load(Ordering::Acquire);
    (base > 0 && tail > 0).then(|| base.saturating_add(tail))
}

fn forget_unpublished_families(shared: &Shared) {
    let families = shared.forget_families.swap(0, Ordering::AcqRel);
    if families & (1 << collector_certificates::slicing::COMBAT_LOG) != 0 {
        collector_combat_log::combat_log::forget_reads();
    }
    for (family, store) in shared.slice_fingerprints.iter().enumerate() {
        if families & (1 << family) != 0 {
            // SAFETY: one capture at a time, between captures' loans.
            if let Some(store) = unsafe { &mut *store.get() }.as_mut() {
                store.forget();
            }
        }
    }
}

/// Take a sliced family's fingerprint store for this hour's job.
///
/// # Safety
/// Captures only, and the previous capture returned the store.
unsafe fn take_slice_store(
    shared: &Shared,
    family: usize,
) -> Box<collector_certificates::slicing::SliceFingerprints> {
    unsafe { lend_slice(shared, family) }
        .expect("sliced family store returned by the previous callback")
}

/// As [`take_slice_store`], for a family whose job may run without one.
///
/// # Safety
/// As [`take_slice_store`].
unsafe fn lend_slice(
    shared: &Shared,
    family: usize,
) -> Option<Box<collector_certificates::slicing::SliceFingerprints>> {
    unsafe { &mut *shared.slice_fingerprints[family].get() }.take()
}

/// Lend the slow job its stores for this hour.
///
/// # Safety
/// Captures only, and the previous capture's slow job returned its stores.
unsafe fn lend_slow_stores(shared: &Shared) -> crate::extended::SlowStores {
    unsafe {
        crate::extended::SlowStores {
            available: lend_slice(
                shared,
                collector_certificates::slicing::AVAILABLE_ADVISORS,
            ),
            advisors: shared.advisor_store.lend(),
            local_subunits: shared.local_subunit_store.lend(),
            doctrine_bytes: None,
            doctrines: Some(shared.doctrine_store.clone()),
        }
    }
}

/// Return a store [`take_slice_store`] lent.
///
/// # Safety
/// Captures only, in the capture that took it.
unsafe fn return_slice_store(
    shared: &Shared,
    family: usize,
    store: Box<collector_certificates::slicing::SliceFingerprints>,
) {
    unsafe { *shared.slice_fingerprints[family].get() = Some(store) };
}

fn lost_observer_interval() {
    collector_equipment_destruction::equipment_destruction::lost_drain();
    collector_naval_results::naval_result_sources::lost_drain();
    collector_experience_gains::experience_gains::lost_drain();
    // SAFETY: Capture recovery owns recording lost observer intervals for the active session.
    unsafe {
        collector_observers::event_feed_observer::lost_drain();
        collector_operation_outcomes::operation_outcomes::lost_drain();
        collector_politics::politics_changes::invalidate();
        collector_land_events::land_events::fail();
        collector_observers::air_losses::lost_drain();
        collector_observers::building_bombing::lost_drain();
        collector_observers::combat_engagement_refreshes::lost_drain();
        collector_observers::nuclear_strikes::lost_drain();
        collector_observers::market_changes::lost_drain();
        collector_map_events::interval::lost_output();
    }
}

fn drop_owned_frame(shared: &Shared, frame: &mut Captured, index: usize) {
    // SAFETY: The spool settled this frame's event-feed handoff before returning the slot.
    unsafe { frame.extended.discard_event_feed() };
    // SAFETY: This frame's owner is returning its outstanding naval loan before reuse.
    unsafe { frame.map.naval.discard_owned() };
    frame.extended.discard_owned_censuses();
    if let Some(store) = frame.extended.take_settled_army_store() {
        shared.return_army_stat_store(store);
    }
    lost_observer_interval();
    let read = frame.clock.is_some();
    if read {
        collector_combat_log::combat_log::forget_reads();
    }
    frame.extended.drop_air_copies();
    for (family, fingerprints) in shared
        .slice_fingerprints
        .iter()
        .enumerate()
        .filter(|_| read)
    {
        // SAFETY: one capture at a time; every store was returned by this capture.
        if let Some(fingerprints) = unsafe { &mut *fingerprints.get() }.as_mut() {
            frame
                .extended
                .family_selection(family)
                .invalidate(fingerprints);
        }
    }
    unsafe {
        std::ptr::swap(shared.pending.get(), &raw mut frame.dropped_before);
        (&mut *shared.pending.get()).push(frame.clock.as_ref().map(Clock::borrowed));
    }
    shared.dropped.fetch_add(1, Ordering::Relaxed);
    shared.recycle_frame_kept(index);
}

#[derive(Default)]
struct ClockCapture {
    entry: Owned,
    previous: Owned,
    initialized: bool,
    epoch: u64,
    prepared: usize,
}
impl ClockCapture {
    fn allocated_bytes(&self) -> usize {
        self.entry.allocated_bytes() + self.previous.allocated_bytes()
    }
    fn read(
        &mut self,
        memory: &impl engine_native_memory::Memory,
        base: usize,
    ) -> Result<(Clock<&[u8]>, u64), &'static str> {
        let clock = cgame_state::read_clock_prepared(memory, base, &mut self.entry)?;
        if !self.initialized || self.previous.as_bytes() != clock.campaign_id {
            let epoch = self
                .epoch
                .checked_add(1)
                .ok_or("clock campaign epoch overflow")?;
            self.previous.copy_prepared(clock.campaign_id)?;
            self.epoch = epoch;
            self.initialized = true;
        }
        Ok((clock, self.epoch))
    }
}

struct Dispatch<'a> {
    world_generation: u64,
    campaign_epoch: u64,
    index: Option<usize>,
    entry: Option<Clock<&'a [u8]>>,
    entry_ticks: i64,
    dispatched: i64,
    phases: HourPhases,
    full: bool,
}

#[cfg(feature = "callback_profile")]
fn callback_profile_counters(shared: &Shared) -> collector_workers::callback_profile::Sample {
    let load = |value: &AtomicU64| value.load(Ordering::Relaxed);
    let profile = &shared.profile;
    collector_workers::callback_profile::Sample {
        frame_grow_ns: load(&profile.frame_grow_ns),
        setup_ns: load(&profile.setup_ns),
        parallel_ns: load(&profile.parallel_ns),
        residual_ns: load(&profile.residual_ns),
        dispatch_ns: load(&profile.dispatch_ns),
        phase_calls: load(&profile.calls),
        segments_ns: profile.segments.each_ref().map(load),
        join_wait_ns: profile.join_wait.each_ref().map(load),
        ..Default::default()
    }
}

/// Contain callback failures without reusing partially restored capture storage.
/// Once a callback panics, subsequent hours record losses until the loader
/// restores the hook; they must not consume more buffers or wait for the lost one.
///
/// # Safety
/// Only the running capture may mutate the pending loss batch.
unsafe fn guarded_acquisition(
    shared: &Shared,
    entry: Option<Clock<&[u8]>>,
    acquire: impl FnOnce(),
) -> bool {
    if collector_memory::terminal::failed() {
        shared.recording.store(false, Ordering::Release);
        return false;
    }
    if !shared.acquisition_failed() {
        match catch_unwind(AssertUnwindSafe(acquire)) {
            Ok(()) if !collector_memory::terminal::failed() => return true,
            Ok(()) => {
                shared.recording.store(false, Ordering::Release);
                return false;
            }
            Err(payload) => {
                std::mem::forget(payload);
                shared.acquisition_panics.fetch_add(1, Ordering::Release);
            }
        }
    }
    lost_observer_interval();
    unsafe { (&mut *shared.pending.get()).push(entry) };
    shared.dropped.fetch_add(1, Ordering::Relaxed);
    false
}

/// Reads one hour, every scheduled table when `full`. The caller guarantees that no observed
/// command batch writes the simulation until it returns: the game thread is held, or every
/// command-batch writer waits at the capture gate. False when hourly captures are not admitted, so nothing was read; an admitted
/// hour that is not recorded (recording stopped, or the collector's allocation failed) is
/// consumed.
///
/// # Safety
/// One capture at a time, on the game thread or the capture thread. The caller holds the capture
/// gate at the admitted write boundary and excludes every observed command batch for the whole
/// native read. After an unproven publication, a batch already running when the hook was published
/// is not observed; `publication_status` reports that mode, which accepts the gap.
/// Portrait writers are not excluded: the caller holds a `PreImagesCapture` for the whole read, and
/// the portrait reader reads live bytes, then accepts, replaces or withholds them by that log, so
/// live portrait storage is never treated as fixed.
pub(crate) unsafe fn capture(placement: Placement, full: bool) -> bool {
    let hook_entry = qpc();
    let shared = SHARED.load(Ordering::Acquire);
    if shared.is_null() {
        return false;
    }
    // SAFETY: published before any hook is installed and withdrawn after the last capture.
    let shared = unsafe { &*shared };
    let Some(admission) = crate::hourly_admission::admit_hourly_capture() else {
        return false;
    };
    unsafe { record_lost(shared, crate::capture_point::account()) };
    let recording =
        shared.recording.load(Ordering::Acquire) && !collector_memory::terminal::failed();
    if recording {
        if let Some(pool) = shared.acquisition.get() {
            match placement {
                Placement::Held =>
                // SAFETY: Only this session's acquisition scheduling owner changes its policy
                // here.
                unsafe { pool.hold_pace() },
                Placement::Beside(game) => {
                    // SAFETY: Only this session's acquisition scheduling owner changes its policy
                    // here.
                    unsafe {
                        pool.beside_pace(crate::capture_point::beside_readers(), game)
                    };
                    if crate::capture_point::hurried() {
                        // SAFETY: Only this session's acquisition scheduling owner changes its
                        // policy here.
                        unsafe { pool.hold_pace() };
                    }
                }
            }
        }
        unsafe { capture_body(shared, hook_entry, placement, full) };
    }
    drop(admission);
    true
}

/// # Safety
/// Call only for the active session's capture, while its capture resources are live.
pub(crate) unsafe fn hurry() {
    let shared = SHARED.load(Ordering::Acquire);
    if !shared.is_null()
        && let Some(pool) = unsafe { &*shared }.acquisition.get()
    {
        // SAFETY: Only this session's acquisition scheduling owner changes its policy here.
        unsafe { pool.hold_pace() };
    }
}

/// Hours that ended and were never read, recorded as lost before whatever frame comes next.
///
/// # Safety
/// The running capture, or no capture can run.
pub unsafe fn record_lost(shared: &Shared, hours: u32) {
    let pending = unsafe { &mut *shared.pending.get() };
    for _ in 0..hours {
        pending.push(None);
        shared.dropped.fetch_add(1, Ordering::Relaxed);
    }
}

/// # Safety
/// As [`capture`], and `shared` is the published runtime state.
unsafe fn capture_body(shared: &Shared, hook_entry: i64, placement: Placement, full: bool) {
    let _quiescent = collector_primitives::asymmetric::begin_capture_quiescence(|| {
        !collector_timing::hook_timing::any_other_in_flight()
    });
    let history_capture =
    // SAFETY: The admitted capture or its fixture owns this frame's observer sequencing.
    unsafe { shared.history_frames.capture() };
    let _frame_priority = shared.frame_priority.callback();
    let _phase = collector_memory::terminal::enter(collector_memory::terminal::Phase::Callback);
    let _reads = collector_memory::read_accounting::Scope::new();
    let memory = unsafe { LiveMemory::new() };
    let world_generation = collector_primitives::world_lifetime::generation();
    let clock_start = qpc();
    let clock_capture = unsafe { shared.prepared_clock_capture(&memory) };
    let (entry, campaign_epoch) = match clock_capture.read(&memory, shared.base) {
        Ok(value) => (Some(value.0), value.1),
        Err(_) => (None, 0),
    };
    let entry = entry.filter(|_| {
        world_generation != u64::MAX
            && world_generation == collector_primitives::world_lifetime::generation()
    });
    collector_primitives::world_lifetime::boundary(world_generation, entry.is_some());
    collector_memory::terminal::set_context(collector_memory::terminal::Context {
        campaign_id: entry.and_then(|clock| clock.campaign_id.try_into().ok()),
        branch: None,
        load_signal: entry.map(|clock| clock.play_session_started_at),
        failed_hour: entry.map(|clock| clock.hour),
    });
    collector_equipment_destruction::equipment_destruction::boundary(
        entry.map(|clock| clock.with_campaign_id(campaign_epoch)),
    );
    collector_naval_results::naval_result_sources::boundary(
        entry.map(|clock| clock.with_campaign_id(campaign_epoch)),
    );
    collector_experience_gains::experience_gains::boundary(
        entry.map(|clock| clock.with_campaign_id(campaign_epoch)),
    );
    // SAFETY: Admitted hourly capture boundary advances air-loss, bombing, and nuclear ledgers.
    unsafe {
        collector_observers::air_losses::boundary(
            entry.map(|clock| clock.with_campaign_id(campaign_epoch)),
        );
    }
    collector_fuel_awards::fuel_awards::boundary();
    // SAFETY: Admitted hourly capture boundary advances bombing, engagement-refresh, and nuclear ledgers.
    unsafe {
        collector_observers::building_bombing::boundary(
            entry.map(|clock| clock.with_campaign_id(campaign_epoch)),
        );
        collector_observers::combat_engagement_refreshes::boundary(
            entry.map(|clock| clock.with_campaign_id(campaign_epoch)),
        );
        collector_observers::nuclear_strikes::boundary(
            entry.map(|clock| clock.with_campaign_id(campaign_epoch)),
        );
    }
    let entry_ticks = qpc() - clock_start;
    #[cfg(feature = "callback_profile")]
    let profile_before = callback_profile_counters(shared);
    #[cfg(feature = "callback_profile")]
    collector_workers::callback_profile_state::reset_join();
    #[cfg(feature = "callback_profile")]
    let profile_stamp = collector_workers::callback_profile::Stamp::start();
    let dispatched = qpc();
    collector_workers::hour_stages::begin(dispatched);
    let mut phases = HourPhases {
        entry_ns: shared.ns(dispatched - hook_entry),
        ..HourPhases::default()
    };
    phases.free_frames = u32::try_from(shared.frames.len()).unwrap_or(u32::MAX);
    if phases.free_frames == 0 {
        phases.holders = Some(holders(shared));
    }
    let index =
    // SAFETY: This is the admitted hour or isolated fixture taking exclusive ownership of an
    // installed slot.
    unsafe { shared.take_frame(&mut phases.frame_grow_ns) };
    if let Some(index) = index {
        let slot = shared.frames.slot(index);
        // SAFETY: This frame or slot belongs to the current admitted capture or the sole spool
        // consuming it.
        unsafe { history_capture.frame(&slot.fence) };
        slot.completed.store(0, Ordering::Relaxed);
        slot.callback_tail.store(0, Ordering::Relaxed);
    }
    let job = Dispatch {
        world_generation,
        campaign_epoch,
        index,
        entry,
        entry_ticks,
        dispatched,
        phases,
        full,
    };
    let priority = (placement == Placement::Held).then(CallbackPriority::raise);
    if unsafe { guarded_acquisition(shared, entry, || acquire(shared, job)) }
        && let Some(index) = index
    {
        shared
            .frames
            .slot(index)
            .callback_tail
            .store(1, Ordering::Release);
    }
    drop(priority);
    collector_memory::terminal::attempted_hour(None);
    #[cfg(feature = "callback_profile")]
    {
        let mut sample = profile_stamp.finish(shared.frequency);
        let after = callback_profile_counters(shared);
        sample.hour = entry.map(|clock| clock.hour);
        sample.frame_grow_ns = after
            .frame_grow_ns
            .saturating_sub(profile_before.frame_grow_ns);
        sample.setup_ns = after.setup_ns.saturating_sub(profile_before.setup_ns);
        sample.parallel_ns = after.parallel_ns.saturating_sub(profile_before.parallel_ns);
        sample.residual_ns = after.residual_ns.saturating_sub(profile_before.residual_ns);
        sample.dispatch_ns = after.dispatch_ns.saturating_sub(profile_before.dispatch_ns);
        sample.phase_calls = after.phase_calls.saturating_sub(profile_before.phase_calls);
        sample.segments_ns = std::array::from_fn(|i| {
            after.segments_ns[i].saturating_sub(profile_before.segments_ns[i])
        });
        sample.join_wait_ns = std::array::from_fn(|i| {
            after.join_wait_ns[i].saturating_sub(profile_before.join_wait_ns[i])
        });
        sample.join = collector_workers::callback_profile_state::take_join();
        // SAFETY: The current admitted callback has completed this sample's measurement.
        unsafe { collector_workers::callback_profile::record(sample) };
    }
}

/// # Safety
/// Only the hourly update's detour calls this, on the game thread, with that call's arguments,
/// once attach has published the runtime state.
pub unsafe extern "system" fn tick(state: usize, commands: usize) {
    #[cfg(feature = "worker_sampler")]
    let sampler_callback =
    // SAFETY: Only the current capture callback publishes its own sampler observation.
    unsafe { collector_workers::worker_sampler::callback() };
    let timing =
        collector_timing::hook_timing::enter(collector_timing::hook_timing::Family::Hourly);
    ACTIVE.fetch_add(1, Ordering::SeqCst);
    let shared = unsafe { &*SHARED.load(Ordering::Acquire) };
    let opened = crate::hourly_admission::HOURLY_ADMISSION.has_opened();
    let recording =
        opened && shared.recording.load(Ordering::Acquire) && !collector_memory::terminal::failed();
    let update = if opened {
        crate::capture_point::update_entered()
    } else {
        crate::capture_point::Update::AfterAccount
    };
    #[cfg(feature = "worker_sampler")]
    drop(sampler_callback);
    let original_begin = qpc();
    let original: unsafe extern "system" fn(usize, usize) =
        unsafe { std::mem::transmute(shared.trampoline) };
    let _tick_guard = hourly::enter_tick();
    // SAFETY: This is the admitted callback's live gate entry, paired with its native tick or
    // hourly exit.
    unsafe { collector_workers::tick_gate::enter(shared.tick_idle.as_ref()) };
    shared.frame_priority.tick(Some(main_processor()));
    timing.original(|| unsafe { original(state, commands) });
    shared.frame_priority.tick(None);
    // SAFETY: This is the matching native tick exit, with the same live idle event.
    unsafe { collector_workers::tick_gate::leave(shared.tick_idle.as_ref()) };
    drop(_tick_guard);
    let original_end = qpc();
    if recording {
        shared
            .native_tick_ns
            .fetch_add(shared.ns(original_end - original_begin), Ordering::Relaxed);
        shared.native_tick_calls.fetch_add(1, Ordering::Relaxed);
    }
    crate::capture_point::hour_ended(update);
    drop(timing);
    ACTIVE.fetch_sub(1, Ordering::SeqCst);
}

pub(crate) fn main_processor() -> Option<u32> {
    use windows_sys::Win32::System::Threading::{
        GetActiveProcessorGroupCount, GetCurrentProcessorNumber,
    };
    unsafe { (GetActiveProcessorGroupCount() == 1).then(|| GetCurrentProcessorNumber()) }
}

struct CallbackPriority(Option<i32>);
impl CallbackPriority {
    fn raise() -> Self {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
        };
        const UNKNOWN: i32 = i32::MAX;
        let previous = unsafe { GetThreadPriority(GetCurrentThread()) };
        let raised = previous != UNKNOWN
            && previous < THREAD_PRIORITY_HIGHEST
            && unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) } != 0;
        Self(raised.then_some(previous))
    }
}
impl Drop for CallbackPriority {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority};
        if let Some(previous) = self.0 {
            unsafe { SetThreadPriority(GetCurrentThread(), previous) };
        }
    }
}

/// # Safety
/// The requirements of [`acquire_with_memory`] apply, and the callback holds the live acquisition
/// boundary: no observed command batch writes the simulation until this returns, because the game
/// thread is held in its callback or the capture runs beside it with every command-batch writer
/// waiting at the capture gate. A batch running when an unproven hook was published is not
/// observed. Portrait writers may proceed; the
/// capture's `PreImagesCapture` keeps their pre-images, and the portrait reader validates the live
/// bytes it reads against them.
unsafe fn acquire(shared: &Shared, dispatch: Dispatch<'_>) {
    let memory = unsafe { LiveMemory::new() };
    unsafe { acquire_with_memory(shared, dispatch, memory) };
}

/// # Safety
/// This is the only capture running against `shared`, so its capture-only state (the cadence,
/// clocks and stores) has one user. Every frame index in `dispatch` names a live frame this capture
/// holds exclusively, taken with [`Shared::take_frame`], and `memory` stays valid for every read,
/// the workers' included, until this returns. Reading the live game, the boundary requirement of
/// [`acquire`] applies as well.
unsafe fn acquire_with_memory(shared: &Shared, dispatch: Dispatch<'_>, memory: impl Memory) {
    let Dispatch {
        world_generation,
        campaign_epoch,
        index,
        entry,
        entry_ticks,
        dispatched,
        mut phases,
        full: requested,
    } = dispatch;
    let allocator_begin = collector_workers::private_heap::PRIVATE_HEAP.hold();
    let cycles_begin = collector_workers::spool_phases::thread_cycles();
    SLOWEST_JOIN.set(None);

    let Some(index) = index else {
        unsafe {
            shared.sample_roster(&memory, entry);
            (&mut *shared.pending.get()).push(entry);
        }
        lost_observer_interval();
        shared.dropped.fetch_add(1, Ordering::Relaxed);
        return;
    };
    let frame = unsafe { &mut *shared.frames[index].load(Ordering::Acquire) };
    if !std::mem::take(&mut frame.verdicts_reset) {
        frame.reset_verdicts();
    }
    frame.extended.release_country_intel();
    frame.world_generation = world_generation;
    frame.set_clock(entry);
    frame.qpc = dispatched;
    let before = qpc();
    frame.counters = frame.clock.as_ref().map(|clock| {
        save_allocation_counters::read_counters(&memory, shared.base, clock.game_state as usize)
    });
    let clock_ticks = entry_ticks + (qpc() - before);
    let mut decode_slot =
    // SAFETY: The capture path holds this installed slot exclusively before publishing its
    // decode job.
    unsafe { decode::reserve(shared, index) };
    let mut reports = Reports::default();
    let settled = match entry {
        // SAFETY: the caller's contract, with this hour's own frame and decode slot.
        Some(clock) => unsafe {
            read_hour(
                shared,
                &memory,
                frame,
                decode_slot.job(),
                &mut reports,
                &mut phases,
                clock,
                campaign_epoch,
                requested,
            )
        },
        None => Settled {
            hour: 0,
            force_full: false,
            setup_ended: dispatched,
            jobs_ended: dispatched,
        },
    };
    unsafe {
        shared.sample_roster(&memory, frame.clock.as_ref().map(Clock::borrowed));
    }
    frame.table_ns[0] = shared.ns(clock_ticks);
    if frame.world_generation != collector_primitives::world_lifetime::generation() {
        // SAFETY: The spool settled this frame's event-feed handoff before returning the slot.
        unsafe { frame.extended.discard_event_feed() };
        lost_observer_interval();
        frame.set_clock(None);
        shared.force_next.store(true, Ordering::Release);
    }
    unsafe {
        std::ptr::swap(&raw mut frame.dropped_before, shared.pending.get());
    }
    frame.pool_bytes = shared.pool_total();
    frame.dropped_frames = shared.dropped.load(Ordering::Relaxed);
    let slot = shared.frames.slot(index);
    slot.completed.store(0, Ordering::Relaxed);
    slot.callback_tail.store(0, Ordering::Relaxed);
    let game_elapsed = (qpc() - dispatched).max(1);
    frame.force_full = frame.clock.is_some() && settled.force_full;
    phases.force_full = frame.force_full;
    settled.time(shared, &mut phases, dispatched, game_elapsed);
    let allocator = collector_workers::private_heap::PRIVATE_HEAP
        .hold()
        .since(allocator_begin);
    phases.heap_calls = allocator.heap.calls;
    phases.heap_ns = shared.ns(allocator.heap.ticks as i64);
    phases.page_calls = allocator.pages.calls;
    phases.page_ns = shared.ns(allocator.pages.ticks as i64);
    shared.heap_waits.add(phases.heap_ns);
    phases.cycles = collector_workers::spool_phases::cycles_since(cycles_begin);
    collector_workers::hour_stages::keep(
        frame.clock.as_ref().map(|clock| clock.hour),
        phases.entry_ns.saturating_add(shared.ns(game_elapsed)),
        frame.force_full,
        &|ticks| shared.ns(ticks),
    );
    frame.phases = phases;
    frame.capture_seq =
    // SAFETY: Only the admitted hour advances this session's decode sequence.
    unsafe { decode::next_seq() };
    let job = decode_slot.job();
    job.index = index;
    job.seq = frame.capture_seq;
    job.hour = settled.hour;
    job.force_full = settled.force_full;
    job.game_elapsed = game_elapsed;
    reports.admit(job);
    // SAFETY: This stage owns the installed frame slot.
    unsafe { shared.frame_stage(index, FrameStage::Queued) };
    if
    // SAFETY: This unpublished decode job belongs to the capture's owned frame.
    unsafe { decode::enqueue_reserved(shared, decode_slot) } {
        unsafe { (&mut *shared.pending.get()).clear() }
    } else {
        drop_owned_frame(shared, frame, index);
    }
}

pub(crate) fn wing_memberships(
    job: &mut collector_air::extended::air::AirWingJob,
) -> collector_naval_history::extended::naval_history::WingMemberships<'_> {
    collector_naval_history::extended::naval_history::WingMemberships {
        theatres_active: job.theatres_active,
        outcome: job.naval_membership_outcome,
        memberships: &mut job.naval_memberships,
        required: job.required_memberships,
    }
}

pub(crate) fn acquire_world_request(
    countries: &engine_allocation::SharedBox<Cache>,
    base: usize,
    game_state: usize,
    hour: i32,
    force_full: bool,
) -> acquisition::WorldRequest {
    let (production, construction) = world_schedule(hour, force_full);
    acquisition::WorldRequest {
        workers: Default::default(),
        countries: engine_allocation::SharedBox::clone(countries),
        production: production.then(|| acquisition::WorldPart {
            context: collector_production::production::ProductionRestCopyContext {
                base,
                game_state,
            },
            payload: decode::acquire_production_rest_job(),
        }),
        construction: construction.then(|| acquisition::WorldPart {
            context: collector_construction::construction::ConstructionRestCopyContext {
                base,
                game_state,
            },
            payload: decode::acquire_construction_rest_job(),
        }),
    }
}

fn world_schedule(hour: i32, force_full: bool) -> (bool, bool) {
    (
        replay_data::cadence::should_walk(TableId::ProductionLines, hour, force_full),
        replay_data::cadence::should_walk(TableId::StateBaseResources, hour, force_full),
    )
}

pub(crate) fn acquire_economy_request(
    countries: &engine_allocation::SharedBox<Cache>,
    base: usize,
    game_state: usize,
    economy: &mut collector_economy::economy::Captured,
    hour: i32,
    force_full: bool,
) -> acquisition::EconomyRequest {
    acquisition::EconomyRequest {
        countries: engine_allocation::SharedBox::clone(countries),
        context: economy.resource_copy_context(base, game_state, hour, force_full),
        payload: decode::acquire_economy_rest_job(),
    }
}

pub(crate) fn settle_world(
    extended: &mut extended::Captured,
    world: acquisition::WorldRequest,
    report: &mut acquisition::WorldReport,
    failure: Option<&'static str>,
    production_payload: &mut Option<collector_production::production::ProductionRestJob>,
    construction_payload: &mut Option<collector_construction::construction::ConstructionRestJob>,
) -> (bool, bool) {
    let production_active = world.production.is_some();
    let construction_active = world.construction.is_some();
    let terminal = failure.is_some();
    extended.production_rest_pilot().rest_raw_mode = production_active;
    if let Some(part) = world.production {
        if report.production.raw_ok && !terminal && !report.production.plan_failed {
            *production_payload = Some(part.payload);
        } else {
            decode::recycle_production_rest_job(part.payload);
        }
    }
    if let Some(part) = world.construction {
        if report.construction.raw_ok && !terminal {
            *construction_payload = Some(part.payload);
        } else {
            decode::recycle_construction_rest_job(part.payload);
        }
    }
    if terminal {
        report.production.raw_ok = false;
        report.construction.raw_ok = false;
    }
    (production_active, construction_active)
}

pub(crate) fn settle_economy(
    economy: &mut collector_economy::economy::Captured,
    request: acquisition::EconomyRequest,
    report: &mut collector_economy::economy::EconomyRestCopyReport,
    failure: Option<&'static str>,
    payload: &mut Option<collector_economy::economy::EconomyRestJob>,
) {
    economy.rest_raw_mode = true;
    if report.raw_ok && failure.is_none() {
        *payload = Some(request.payload);
    } else {
        decode::recycle_economy_rest_job(request.payload);
    }
    if failure.is_some() {
        report.raw_ok = false;
    }
}

pub(crate) fn refuse_world_rest(
    extended: &mut extended::Captured,
    (production_active, construction_active): (bool, bool),
    report: &acquisition::WorldReport,
    failure: Option<&'static str>,
    ticks: &mut [u64; TABLE_COUNT],
) {
    if production_active && (report.production.plan_failed || !report.production.raw_ok) {
        extended
            .production_rest_pilot()
            .fail_production_rest_capture("production acquisition plan could not complete safely");
        for (table, cost) in decode::PRODUCTION_REST
            .into_iter()
            .zip(report.production.copy_ticks)
        {
            ticks[table.index()] = cost;
        }
    }
    if construction_active && !report.construction.raw_ok && failure.is_none() {
        extended
            .construction_rest_pilot()
            .fail_construction_rest_capture("construction original acquisition could not complete");
    }
    if let Some(reason) = failure {
        if production_active {
            extended
                .production_rest_pilot()
                .fail_production_rest_capture(reason);
        }
        if construction_active {
            extended
                .construction_rest_pilot()
                .fail_construction_rest_capture(reason);
        }
        for (table, cost) in decode::PRODUCTION_REST
            .into_iter()
            .zip(report.production.copy_ticks)
            .chain(
                decode::CONSTRUCTION_REST
                    .into_iter()
                    .zip(report.construction.copy_ticks),
            )
        {
            ticks[table.index()] = cost;
        }
    }
}

pub(crate) fn refuse_economy_rest(
    economy: &mut collector_economy::economy::Captured,
    report: &collector_economy::economy::EconomyRestCopyReport,
    failure: Option<&'static str>,
    ticks: &mut [u64; TABLE_COUNT],
) {
    if let Some(reason) = failure {
        economy.fail_economy_rest_capture(reason);
        for (table, cost) in decode::ECONOMY_REST.into_iter().zip(report.copy_ticks) {
            ticks[table.index()] = cost;
        }
    } else if !report.raw_ok {
        economy.fail_economy_rest_capture("economy original acquisition could not complete");
    }
}

fn elapsed(begin: i64) -> u64 {
    qpc().saturating_sub(begin).max(0) as u64
}

fn modifier_table_moved(shared: &Shared, memory: &impl engine_native_memory::Memory) -> bool {
    let observed = engine_native::modifier_definition::table(memory, shared.base)
        .map_or([0, u64::MAX], |table| {
            [table.data as u64, u64::from(table.count)]
        });
    let moved = shared
        .modifier_table
        .iter()
        .zip(observed)
        .any(|(held, value)| held.load(Ordering::Relaxed) != value);
    if moved {
        for (held, value) in shared.modifier_table.iter().zip(observed) {
            held.store(value, Ordering::Relaxed);
        }
    }
    moved
}

fn new_division_mark(
    shared: &Shared,
    memory: &impl Memory,
    daily: bool,
) -> collector_new_divisions::new_divisions::Mark {
    collector_new_divisions::new_divisions::next_mark(
        &shared.division_mark,
        daily,
        engine_sites::at(shared.base, engine_native::save_allocation_counters::NEXT_ID_RVA)
            .and_then(|at| engine_native_memory::read::<i32>(memory, at)),
        engine_sites::at(
            shared.base,
            engine_native::save_allocation_counters::ID_COUNTER_RVA,
        )
        .and_then(|at| engine_native_memory::read::<u32>(memory, at)),
    )
}

fn exported_table_ticks(table: replay_data::rows::TableId, walk: bool, ticks: u64) -> Option<u64> {
    (walk || (table == replay_data::rows::TableId::CountryIntel && ticks != 0)).then_some(ticks)
}

#[cfg(test)]
mod tests;

#[cfg(any(test, feature = "test-support"))]
pub mod capture_scope_test_kit;

/// # Safety
/// Only the installed player-command callback for this attachment may invoke this function. Shared
/// and its roster storage must remain live until this invocation returns.
pub unsafe fn sample_command_roster(memory: &LiveMemory, state: usize) {
    let shared = SHARED.load(Ordering::Acquire);
    if !shared.is_null() {
        let shared = unsafe { &*shared };
        if !shared.roster_ready.load(Ordering::Acquire) {
            let hour = engine_native_memory::read(memory, state + cgame_state::CURRENT_HOUR);
            shared.sample_content_roster(memory, hour);
        }
    }
}
