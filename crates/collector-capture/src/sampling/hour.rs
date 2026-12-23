use super::*;

macro_rules! queue {
    ($hour:expr, $job:expr) => {{
        let job = || $job;
        // SAFETY: the hour's batch drains all accepted work before the capture returns.
        unsafe { queue_acquisition($hour.shared, &mut $hour.batch, job) }
    }};
}

macro_rules! collected {
    ($hour:expr, $pending:expr, $variant:ident) => {{
        let pending = $pending;
        // SAFETY: this thread still owns the live acquisition boundary.
        unsafe {
            $hour
                .presentation
                .wait_for($hour.shared, &mut $hour.batch, Some(&pending));
            join_job!($hour.shared, &mut $hour.batch, pending, $variant)
        }
    }};
}

macro_rules! completed {
    ($hour:expr, $pending:expr, $variant:ident) => {{
        let (request, report) = collected!($hour, $pending, $variant);
        let failure = report
            .as_ref()
            .err()
            .copied()
            .map(acquisition_failure_reason);
        (request, report.unwrap_or_default(), failure)
    }};
}

mod boundary;
mod order;
mod queueing;
mod reports;
mod settling;
mod steps;

pub use order::EarlyStep;
pub(super) use reports::{Reports, Settled};

use boundary::{finish_observer_boundary, submit_observer_boundary};
use collector_certificates::slicing;
use collector_extended_support::outcomes::NOT_RECORDED;
use order::*;
use reports::Failures;

type Queued = Option<PendingAcquisition>;
type Refusal = Option<&'static str>;

const DIVISION_PARTS: usize = collector_divisions::division_census::MAX_PARTS - 1;
const ORDER_PARTS: usize = collector_divisions::orders_parts::MAX_PARTS - 1;
const PRODUCTION_PARTS: usize = collector_production_daily::production_modifiers::MAX_PARTS - 1;
const SHIP_PARTS: usize = collector_ship_models::ship_models::MAX_PARTS;
const WING_PARTS: usize = collector_air::extended::air::WING_PARTS - 1;

#[derive(Default)]
struct Jobs {
    air_bases: Queued,
    air_histories: [Queued; AIR_HISTORY_PARTS],
    air_missions: Queued,
    air_relations: [Queued; AIR_RELATION_PARTS],
    air_stats: Queued,
    air_supply: Queued,
    air_wing_parts: [Queued; WING_PARTS],
    air_wings: Queued,
    army_icons: Queued,
    buildings: Queued,
    capitulation: Queued,
    character_inputs: Queued,
    character_portraits: [Queued; PORTRAIT_PARTS],
    characters: [Queued; CHARACTER_PARTS],
    child_fronts: Queued,
    combats: Queued,
    countries: Queued,
    division_details: Queued,
    division_input_parts: [Queued; DIVISION_PARTS],
    division_inputs: Queued,
    divisions: Queued,
    economy: Queued,
    event_feed_seal: Queued,
    factions: Queued,
    final_inputs: Queued,
    fronts: Queued,
    fuel_demand: Queued,
    gated: Queued,
    gated_projects: Queued,
    governance: Queued,
    industrial_organisations: Queued,
    intel: Queued,
    intel_residual: Queued,
    intel_residual_aux: Queued,
    late: Queued,
    lexical: Queued,
    model_inputs: Queued,
    movement: Queued,
    naval: Queued,
    order_parts: [Queued; ORDER_PARTS],
    order_roots: Queued,
    orders: Queued,
    ordinary: Queued,
    ordinary_parts: [Queued; extended::ORDINARY_PARTS],
    players: Queued,
    production_daily: Queued,
    production_parts: [Queued; PRODUCTION_PARTS],
    projects: Queued,
    projects_rest: Option<[PendingAcquisition; 3]>,
    province_unit_order: Queued,
    provinces: Queued,
    radar: Queued,
    raid_launch: Queued,
    raid_state: Queued,
    raid_state_inputs: Queued,
    raid_targets: Queued,
    rails: Queued,
    relations: Queued,
    research: Queued,
    scores_rails: Queued,
    script_variables: Queued,
    session: Queued,
    ship_details: [Queued; SHIP_PARTS],
    ship_models: Queued,
    slow: Queued,
    speed_terms: Queued,
    stability: Queued,
    states: Queued,
    stitch: Queued,
    sunk: Queued,
    supply_trains: [Queued; SUPPLY_PARTS],
    supremacy: Queued,
    templates: Queued,
    variants: Queued,
    war_overview: Queued,
    wars: Queued,
    weather: Queued,
    world: Queued,
}

#[derive(Default)]
struct Done {
    characters: bool,
    child_fronts: bool,
    countries: bool,
    divisions: bool,
    final_inputs_armed: bool,
    final_sources: bool,
    icons: bool,
    inputs: bool,
    map: bool,
    missions: bool,
    naval: bool,
    ships: bool,
    verdicts: bool,
    wings: bool,
}

struct Schedule {
    character_tables: [bool; collector_characters::extended::characters::N],
    characters: bool,
    division_details: bool,
    fronts: bool,
    intel: bool,
    lexical: bool,
    production_daily: bool,
    projects: bool,
    radar: bool,
    relation_tables: [bool; 2],
    relations: bool,
    status: bool,
    world: (bool, bool),
}

#[derive(Default)]
struct Costs {
    cache_prepare_ticks: i64,
    map_ticks: [u64; collector_map_capture::map_capture::MAP_TABLES],
    naval_install_ticks: u64,
    naval_ns: [u64; 3],
    orders_ns: u64,
}

struct Hour<'a, M: Memory> {
    shared: &'a Shared,
    memory: &'a M,
    frame: &'a mut Captured,
    payloads: &'a mut decode::DecodeJob,
    reports: &'a mut Reports,
    phases: &'a mut HourPhases,
    pool: &'a acquisition::Pool,
    batch: acquisition::Batch<'a>,
    countries: engine_allocation::SharedBox<Cache>,
    clock: Clock<&'a [u8]>,
    state: usize,
    force_full: bool,
    schedule: Schedule,
    segment_began: i64,
    jobs: Jobs,
    done: Done,
    failures: Failures,
    costs: Costs,
    presentation: PresentationPending,
    final_inputs: Arc<acquisition::FinalInputsDispatch>,
    stitch_failure: StitchFailureBarrier,
    stitched_orders: Option<acquisition::Ticket>,
    unit_inputs: Option<
        engine_allocation::SharedBox<collector_divisions::division_census::UnitInputs>,
    >,
    division_split: usize,
    radar_context: collector_air::extended::fog::RadarCopyContext,
    intel_context: collector_air::extended::fog::IntelCopyContext,
    air_stats_joined: bool,
    air_verdicts_installed: bool,
    ticks: [u64; TABLE_COUNT],
}

/// # Safety
/// As [`acquire_with_memory`], whose frame and decode slot these are.
#[inline(never)]
#[expect(
    clippy::too_many_arguments,
    reason = "each borrow outlives the hour separately in the capture that owns it"
)]
pub(super) unsafe fn read_hour<M: Memory>(
    shared: &Shared,
    memory: &M,
    frame: &mut Captured,
    payloads: &mut decode::DecodeJob,
    reports: &mut Reports,
    phases: &mut HourPhases,
    clock: Clock<&[u8]>,
    campaign_epoch: u64,
    requested: bool,
) -> Settled {
    check_fixed_layout(shared, memory, frame);
    let mut hour = unsafe {
        Hour::open(
            shared,
            memory,
            frame,
            payloads,
            reports,
            phases,
            clock,
            campaign_epoch,
            requested,
        )
    };
    let setup_ended = hour.segment_began;
    let presentation_inputs = hour.queue_jobs();
    hour.segment(0);
    hour.run_steps(&presentation_inputs);
    hour.segment(1);
    hour.settle();
    hour.finish(setup_ended)
}

#[inline(never)]
fn check_fixed_layout(shared: &Shared, memory: &impl Memory, frame: &mut Captured) {
    frame.fixed_layout = Some(match shared.fixed_layout.get() {
        Some(report) => Ok(*report),
        None => {
            let buffer = unsafe { &mut *shared.fixed_layout_buffer.get() };
            let checked = engine_native::fixed_layout::check(memory, shared.base, buffer);
            if let Ok(report) = &checked {
                let _ = shared.fixed_layout.set(*report);
                *buffer = Vec::new();
            }
            checked
        }
    });
}

fn invalidate_observers() {
    collector_characters::portrait_changes::invalidate();
    collector_characters::advisor_changes::invalidate();
    collector_observers::opinion_changes::invalidate();
    // SAFETY: Capture discontinuity recovery owns invalidating live observer epochs.
    unsafe {
        collector_operation_outcomes::operation_outcomes::invalidate();
        collector_politics::politics_changes::invalidate();
        collector_map_events::interval::invalidate();
    }
    collector_intel::intel::forget_relation_opinions();
}

fn queued(pending: &mut Queued) -> PendingAcquisition {
    pending.take().expect("job queued this hour")
}

fn raw_request<J, C>(
    countries: &engine_allocation::SharedBox<Cache>,
    context: C,
    payload: J,
) -> acquisition::RawRequest<J, C> {
    acquisition::RawRequest {
        countries: engine_allocation::SharedBox::clone(countries),
        context,
        payload,
    }
}

fn keep_copy<J>(
    payload: J,
    raw_ok: bool,
    failure: Refusal,
    incomplete: &'static str,
    kept: &mut Option<J>,
    recycle: impl FnOnce(J),
) -> Refusal {
    let failure = failure.or((!raw_ok).then_some(incomplete));
    if failure.is_none() {
        *kept = Some(payload);
    } else {
        recycle(payload);
    }
    failure
}

impl<'a, M: Memory> Hour<'a, M> {
    /// # Safety
    /// As [`read_hour`].
    #[expect(
        clippy::too_many_arguments,
        reason = "each borrow outlives the hour separately in the capture that owns it"
    )]
    unsafe fn open(
        shared: &'a Shared,
        memory: &'a M,
        frame: &'a mut Captured,
        payloads: &'a mut decode::DecodeJob,
        reports: &'a mut Reports,
        phases: &'a mut HourPhases,
        clock: Clock<&'a [u8]>,
        campaign_epoch: u64,
        requested: bool,
    ) -> Self {
        let cadence = unsafe { &mut *shared.cadence.get() };
        let continuous = cadence.continuous(&clock);
        let recovery = shared.force_next.swap(false, Ordering::AcqRel);
        let refresh = shared.refresh_next.swap(false, Ordering::AcqRel) | requested;
        forget_unpublished_families(shared);
        phases.full_reasons = cadence.full_reasons(&clock)
            | u8::from(recovery) * FULL_RECOVERY
            | u8::from(refresh) * FULL_REFRESH;
        let force_full = phases.full_reasons != 0;
        if refresh {
            // SAFETY: This admitted capture consumes its session's spool retry cause.
            phases.retry_cause = unsafe { collector_workers::spool_phases::retry_cause() }
                .swap(0, Ordering::Relaxed);
        }
        if !continuous || recovery {
            invalidate_observers();
        }
        frame.extended.seal_map_events(clock.hour);
        let pool = shared.acquisition.get().expect("initialized before hook");
        let mut batch = acquisition::Batch::new(pool);
        let final_inputs = batch.final_inputs();
        let mut boundary_request = frame
            .extended
            .take_observer_boundary_request(clock.hour, continuous, recovery);
        boundary_request.market_clock = Some(clock.with_campaign_id(campaign_epoch));
        boundary_request.market_refresh = force_full;
        // SAFETY: the capture's write boundary holds through the boundary job: the game is held,
        // or observed command-batch writers wait at the capture gate, and the batch drains the job before
        // the capture ends and the gate reopens.
        let boundary_pending =
            unsafe { submit_observer_boundary(shared, &mut batch, boundary_request) };
        let state = clock.game_state as usize;
        let cache_began = qpc();
        shared.install_offered_country_cache();
        let countries = collector_memory::read_accounting::with_table(TableId::Countries, || {
            Cache::prepare_shared(
                unsafe { &mut *shared.country_cache.get() },
                memory,
                shared.base,
                state,
            )
        })
        .expect("every country snapshot lease returned before the next callback");
        frame
            .extended
            .set_load_signal(clock.play_session_started_at);
        frame.extended.set_capture_mode(shared.capture_mode);
        frame.extended.prepare_hour(clock.hour, force_full);
        if let Some(store) = &shared.army_stat_store {
            store.prepare_hour(clock.hour, force_full);
        }
        let cached = countries.view(memory);
        frame.country_cache_status = cached.seed_status();
        frame.country_cache_entries = cached.cached_entries();
        let costs = Costs {
            cache_prepare_ticks: qpc() - cache_began,
            ..Costs::default()
        };
        let walks = |table| replay_data::cadence::should_walk(table, clock.hour, force_full);
        let schedule = Schedule {
            character_tables: decode::CHARACTERS.map(walks),
            characters: decode::characters_refresh_hour(clock.hour, force_full),
            division_details: walks(TableId::DivisionEquipment),
            fronts: frame.extended.records_any(&[TableId::Fronts]),
            intel: frame.extended.records_any(&decode::INTEL),
            lexical: lexical_due(shared, memory, clock.hour, force_full),
            production_daily: extended::ProductionDailyPacks::due(clock.hour, force_full)
                && extended::ProductionDailyPacks::recorded(shared.capture_mode),
            projects: decode::projects_refresh_hour(clock.hour, force_full),
            radar: walks(TableId::RadarCoverage),
            relation_tables: [false; 2],
            relations: decode::relations_refresh_hour(clock.hour, force_full),
            status: frame.extended.records_any(
                &collector_divisions::extended::division_presentation::STATUS_TABLES,
            ),
            world: world_schedule(clock.hour, force_full),
        };
        frame
            .extended
            .set_modifier_definitions_moved(modifier_table_moved(shared, memory));
        frame.extended.set_new_division_mark(new_division_mark(
            shared,
            memory,
            schedule.division_details,
        ));
        unsafe { finish_observer_boundary(shared, &mut batch, frame, boundary_pending) };
        let segment_began = qpc();
        let radar_context = frame.extended.radar_pilot().radar_copy_context(
            shared.base,
            state,
            clock.hour,
            force_full,
        );
        let intel_context = frame
            .extended
            .intel_pilot()
            .intel_copy_context(shared.base, state);
        Self {
            shared,
            memory,
            frame,
            payloads,
            reports,
            phases,
            pool,
            batch,
            countries,
            clock,
            state,
            force_full,
            schedule,
            segment_began,
            jobs: Jobs::default(),
            done: Done::default(),
            failures: Failures::default(),
            costs,
            presentation: PresentationPending::default(),
            final_inputs,
            stitch_failure: StitchFailureBarrier::default(),
            stitched_orders: None,
            unit_inputs: None,
            division_split: 0,
            radar_context,
            intel_context,
            air_stats_joined: false,
            air_verdicts_installed: false,
            ticks: [0; TABLE_COUNT],
        }
    }

    fn segment(&mut self, index: usize) {
        let now = qpc();
        let ns = self.shared.ns(now - self.segment_began);
        self.phases.segments_ns[index] += ns;
        #[cfg(feature = "callback_profile")]
        self.shared.profile.segments[index].fetch_add(ns, Ordering::Relaxed);
        self.segment_began = now;
    }

    fn at(&self) -> (usize, usize, i32, bool) {
        (
            self.shared.base,
            self.state,
            self.clock.hour,
            self.force_full,
        )
    }

    fn walks(&self, table: TableId) -> bool {
        replay_data::cadence::should_walk(table, self.clock.hour, self.force_full)
    }

    fn records_any(&self, tables: &[TableId]) -> bool {
        self.frame.extended.records_any(tables)
    }

    fn intel_context(&self) -> collector_intel::intel::CaptureContext {
        collector_intel::intel::CaptureContext {
            base: self.shared.base,
            game_state: self.state,
            hour: self.clock.hour,
            force_full: self.force_full,
        }
    }

    fn character_part(
        &self,
        part: usize,
    ) -> [bool; collector_characters::extended::characters::N] {
        std::array::from_fn(|index| {
            self.schedule.character_tables[index]
                && collector_characters::extended::characters::PART_MASKS[part][index]
        })
    }

    fn mark_characters_raw(
        &mut self,
        tables: [bool; collector_characters::extended::characters::N],
    ) {
        let raw = &mut self.frame.extended.characters_pilot().raw_active;
        for (raw, active) in raw.iter_mut().zip(tables) {
            *raw |= active;
        }
    }
}

fn lexical_due(shared: &Shared, memory: &impl Memory, hour: i32, force_full: bool) -> bool {
    let newest = engine_sites::at(shared.base, engine_native::cpdx_lexer::MAX_TOKEN_ID_RVA)
        .and_then(|at| engine_native_memory::read::<i32>(memory, at))
        .unwrap_or(-1);
    let due = decode::lexical_refresh_hour(hour, force_full)
        || newest != shared.lexical_max.load(Ordering::Relaxed);
    if due {
        shared.lexical_max.store(newest, Ordering::Relaxed);
    }
    due
}
