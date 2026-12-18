use super::*;
use collector_extended_support::outcomes::failed_capture;
use engine_native::carmy;
use engine_native_memory::test_memory::TestMemory;

pub(super) fn stage_fixture_acquisitions(
    captured: &mut Captured,
    memory: &TestMemory<'_>,
    base: usize,
    game_state: usize,
    hour: i32,
    force_full: bool,
) {
    let _phase = collector_memory::terminal::enter(collector_memory::terminal::Phase::Extended);
    macro_rules! staggered {
        ($ticks:expr, $($pack:ident),+ $(,)?) => {$(
            scatter(
                &$pack::TABLES,
                captured.$pack.capture(memory, base, game_state, hour, force_full),
                $ticks,
            );
        )+};
    }
    macro_rules! stage {
        ($slot:ident, $($pack:ident),+ $(,)?) => {
            if captured.$slot.is_none() {
                let mut ticks = [0; TABLE_COUNT];
                staggered!(&mut ticks, $($pack),+);
                captured.$slot = Some(ticks);
            }
        };
    }
    if captured.slow_ticks.is_none() {
        let mut ticks = [0; TABLE_COUNT];
        staggered!(
            &mut ticks,
            peace_bids,
            map_names,
            faction_theatres,
            model_inputs,
            modifier_definitions,
            country_tactic_unlocks,
            logistics,
            country_factories,
            state_building_inputs,
            visibility,
        );
        // SAFETY: Fixture staging runs under isolated fixture control, as the sole capture pass.
        let cost = unsafe { captured.hired_advisors.capture(memory, base, game_state, hour, force_full) };
        scatter(&hired_advisors::TABLES, cost, &mut ticks);
        // SAFETY: Fixture staging runs under isolated fixture control, as the sole capture pass.
        let cost = unsafe { captured.combat_log.capture(memory, base, game_state, hour, force_full) };
        scatter(&combat_log::TABLES, cost, &mut ticks);
        captured.slow_ticks = Some(ticks);
    }
    if captured.stability_ticks.is_none() && captured.records_any(&country_stability::TABLES) {
        let mut ticks = [0; TABLE_COUNT];
        scatter(
            &country_stability::TABLES,
            captured
                .country_stability
                .capture(memory, base, game_state, hour, force_full, None),
            &mut ticks,
        );
        captured.stability_ticks = Some(ticks);
    }
    if captured.production_daily_ticks.is_none()
        && ProductionDailyPacks::recorded(captured.capture_mode)
        && ProductionDailyPacks::due(hour, force_full)
    {
        let mut ticks = [0; TABLE_COUNT];
        captured.assemble_production_daily(
            memory, base, game_state, hour, force_full, &mut ticks, true,
        );
        captured.production_daily_ticks = Some(ticks);
    }
    if captured.records_any(&war_overview::TABLES) {
        stage!(war_overview_ticks, war_overview);
    }
    if captured.template_ticks.is_none() {
        // SAFETY: Fixture staging runs under isolated fixture control, as the sole capture pass.
        captured.template_ticks = Some(unsafe {
            captured
                .division_templates
                .capture(memory, base, game_state, hour, force_full)
        });
    }
    if captured.raid_state_ticks.is_none() {
        let mut ticks = [0; TABLE_COUNT];
        staggered!(&mut ticks, raid_state_inputs);
        scatter(
            &resource_map::TABLES,
            captured
                .resource_map
                .capture(memory, base, game_state, hour, force_full, None),
            &mut ticks,
        );
        captured.raid_state_ticks = Some(ticks);
    }
    if captured.records_any(&raid_target_statuses::TABLES) {
        stage!(raid_targets_ticks, raid_target_statuses);
    }
    stage!(raid_launch_ticks, raid_launch_inputs);
    stage!(gated_ticks, fog, construction, projects);
    if captured.character_inputs_ticks.is_none() {
        captured.character_inputs_ticks = Some(
            captured
                .character_inputs
                .capture(memory, base, game_state, hour, force_full),
        );
    }
    if captured.supply_trains_report.is_none() && captured.records_any(&supply_trains::TABLES) {
        let context = supply_trains::CaptureContext {
            base,
            game_state,
            hour,
            force_full,
        };
        captured.supply_trains_report = Some(captured.supply_trains.capture_owned(memory, context));
    }
    if captured.character_portraits_report.is_none() {
        let context = character_portraits::CaptureContext { base, game_state };
        captured.character_portraits_report =
            Some(captured.character_portraits.capture_owned(memory, context));
    }
    if captured.province_unit_order_report.is_none() {
        let context = province_unit_order::CaptureContext { base, game_state };
        captured.province_unit_order_report = Some(
            captured
                .province_unit_order
                .capture_owned(memory, context, None, None),
        );
    }
}

pub(super) fn stage_fixture_late(
    captured: &mut Captured,
    memory: &TestMemory<'_>,
    base: usize,
    game_state: usize,
    hour: i32,
    force_full: bool,
    orders: &mut Orders,
) {
    if captured.late_ticks.is_some() {
        return;
    }
    let _phase = collector_memory::terminal::enter(collector_memory::terminal::Phase::Extended);
    let mut packs = captured.late_spare.take().expect("late spare present");
    captured.swap_late(&mut packs, orders);
    packs.capture(
        memory,
        base,
        game_state,
        hour,
        force_full,
        captured.unit_inputs.as_deref(),
        Some(&captured.divisions),
        Some(&mut engine_raid_inputs::raid_air_scores::Held::default()),
        None,
    );
    packs.ticks[TableId::DivisionMovement.index()] += captured.plans.capture_unit_transports(
        memory,
        base,
        game_state,
        captured
            .unit_inputs
            .as_deref()
            .map_or(&[], collector_divisions::division_census::UnitInputs::seeds),
        captured.unit_inputs.as_deref().map_or(
            collector_extended_support::outcomes::MISSING,
            collector_divisions::division_census::UnitInputs::outcome,
        ),
        &packs.orders,
    );
    captured.late_ticks = Some(packs.ticks);
    captured.swap_late(&mut packs, orders);
    captured.late_spare = Some(packs);
    captured
        .division_presentation
        .install_order_transport(captured.plans.order_execution());
}

#[test]
fn failed_pack_jobs_are_terminal_without_live_retry_or_partial_publication() {
    use engine_native_memory::memory::SliceMemory;
    use replay_frame::frame::TableView;

    let slow = [
        peace_bids::TABLES.as_slice(),
        map_names::TABLES.as_slice(),
        visibility::TABLES.as_slice(),
        faction_theatres::TABLES.as_slice(),
    ]
    .concat();
    let gated = [
        fog::TABLES.as_slice(),
        &construction::TABLES[2..],
        projects::TABLES.as_slice(),
    ]
    .concat()
    .into_iter()
    .filter(|id| *id != TableId::StateResistance)
    .collect::<Vec<_>>();
    let late = [
        leader_portraits::TABLES.as_slice(),
        leader_paths::TABLES.as_slice(),
        air::TABLES.as_slice(),
        naval_history::TABLES.as_slice(),
        army_icon_inputs::TABLES.as_slice(),
    ]
    .concat();
    let countries = engine_allocation::shared(
        engine_native_intelligence::country_memory::Cache::try_with_capacity(0).unwrap(),
    )
    .unwrap();
    let source = SliceMemory {
        base: 0,
        bytes: &[],
    };
    let memory = TestMemory::counted(&source);
    for force_full in [false, true] {
        let hour = 1;
        let mut captured = Captured::with_capacities(&Capacities::default());
        captured.prepare_hour(hour, force_full);
        let bytes = captured.allocated_bytes();
        let mut orders = Orders::vacant();
        let mut request = captured.take_slow_request(
            &countries,
            11,
            0x1000,
            hour,
            force_full,
            SlowStores::default(),
        );
        request.packs.ticks.fill(17);
        captured.restore_slow_request(request, false);
        let mut request =
            captured.take_stability_request(&countries, 11, 0x1000, hour, force_full, None);
        request.packs.ticks.fill(18);
        captured.restore_stability_request(request, false);
        let mut request =
            captured.take_war_overview_request(&countries, 11, 0x1000, hour, force_full);
        request.packs.ticks.fill(20);
        captured.restore_war_overview_request(request, false);
        let state = RaidStateStores::new();
        let mut request =
            captured.take_raid_state_request(&countries, 11, 0x1000, hour, force_full, state);
        request.packs.ticks.fill(19);
        captured.restore_raid_state_request(request, false);
        let launch = Box::new(collector_certificates::slicing::SliceFingerprints::new());
        let mut request =
            captured.take_raid_launch_request(&countries, 11, 0x1000, hour, force_full, launch);
        request.packs.ticks.fill(21);
        captured.restore_raid_launch_request(request, false);
        let mut request =
            captured.take_raid_targets_request(&countries, 11, 0x1000, hour, force_full);
        request.packs.ticks.fill(22);
        captured.restore_raid_targets_request(request, false);
        let mut request = captured.take_gated_request(
            11,
            0x1000,
            hour,
            force_full,
            Box::new(collector_certificates::slicing::SliceFingerprints::new()),
            None,
        );
        request.packs.ticks.fill(23);
        captured.restore_gated_request(request, false);
        let request = captured.take_character_inputs_request(
            11,
            0x1000,
            hour,
            force_full,
            Default::default(),
        );
        captured.restore_character_inputs_request(request, None);
        let mut request = captured.take_late_request(
            &countries,
            &mut orders,
            false,
            11,
            0x1000,
            hour,
            force_full,
        );
        request.packs.ticks.fill(31);
        captured.restore_late_request(request, false, &mut orders);
        assert_eq!(captured.allocated_bytes(), bytes);

        for _ in 0..2 {
            let counted = collector_memory::read_accounting::Capture::new();
            let mut ticks = captured.capture_tables(&memory, 11, 0x1000, hour, force_full);
            captured.capture_tables_late(
                &memory,
                11,
                0x1000,
                hour,
                force_full,
                &mut orders,
                &mut ticks,
            );
            let reads = counted.finish();
            let outcomes = captured.outcomes();
            let mut tables = std::array::from_fn(|_| {
                TableInput::Sampled(collector_projection::table_conversion::unavailable(
                    "fixture",
                ))
            });
            let mut costs = crate::pack_conversion::HourCosts::EMPTY;
            // SAFETY: The spool owns the frame and skips any packs on loan to its joined helpers.
            unsafe {
                captured.insert_tables(
                    hour,
                    &mut tables,
                    &mut crate::pack_conversion::SpoolConversion {
                        variables_baseline: Default::default(),
                        variables_scratch: &mut Default::default(),
                        characters: None,
                        lexical: None,
                        intel: None,
                        projection: None,
                        helper: None,
                    },
                    false,
                    &mut costs,
                )
            };
            for (ids, reason) in [
                (&slow, "slow acquisition failed"),
                (
                    &country_stability::TABLES.to_vec(),
                    "stability acquisition failed",
                ),
                (
                    &war_overview::TABLES.to_vec(),
                    "war overview acquisition failed",
                ),
                (&gated, "gated acquisition failed"),
                (
                    &character_inputs::TABLES.to_vec(),
                    "character inputs acquisition failed",
                ),
                (&late, "late acquisition failed"),
                (
                    &raid_target_statuses::TABLES.to_vec(),
                    "raid target acquisition failed",
                ),
            ] {
                for &id in ids {
                    let expected = failed_capture(id, hour, force_full, reason);
                    assert_eq!(outcomes[id.index()], expected, "{id:?}");
                    assert_eq!(
                        reads[id.index()],
                        engine_native_memory::memory::ReadCounts::ZERO,
                        "retried {id:?}"
                    );
                    assert_eq!(ticks[id.index()], 0, "partial cost for {id:?}");
                    let Outcome::Unavailable { reason } = expected else {
                        unreachable!()
                    };
                    assert_eq!(
                        tables[id.index()],
                        TableInput::Sampled(TableView::Unavailable {
                            reason: reason.into()
                        }),
                        "{id:?}"
                    );
                }
            }
        }
        captured.drop_and_reset();
        let counted = collector_memory::read_accounting::Capture::new();
        stage_fixture_acquisitions(&mut captured, &memory, 11, 0x1000, hour, true);
        let mut ticks = captured.capture_tables(&memory, 11, 0x1000, hour, true);
        stage_fixture_late(&mut captured, &memory, 11, 0x1000, hour, true, &mut orders);
        captured.capture_tables_late(&memory, 11, 0x1000, hour, true, &mut orders, &mut ticks);
        let reads = counted.finish();
        for id in [
            TableId::ProvinceNames,
            TableId::VolunteerHosts,
            TableId::RailCooldowns,
        ] {
            assert!(
                reads[id.index()].copy_calls + reads[id.index()].scattered_calls > 0,
                "control did not read {id:?}"
            );
        }
    }
}

#[derive(Default)]
struct TerminalReadTrace(std::cell::RefCell<Vec<(usize, usize)>>);

impl Memory for TerminalReadTrace {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        self.0.borrow_mut().push((address, output.len()));
        false
    }
}

impl TerminalReadTrace {
    fn assert_only_inline_reads(self, base: usize, state: usize, hour: i32, late: bool) {
        let mut inline = Captured::with_capacities(&Capacities::default());
        let allowed = Self::default();
        inline.state_flags.capture(&allowed, base, state);
        inline.event_feed.capture(&allowed, base, state);
        if late {
            inline.lexical.capture(&allowed, base, state, hour, true);
        }
        let mut allowed = allowed.0.into_inner();
        let mut actual = self.0.into_inner();
        allowed.sort_unstable();
        actual.sort_unstable();
        assert_eq!(actual, allowed, "missing acquisitions must not read memory");
    }
}

#[test]
fn terminal_capture_keeps_missing_worker_results_unavailable() {
    let memory = TerminalReadTrace::default();
    let mut captured = Captured::with_capacities(&Capacities::default());
    captured.supply_trains_report = Some(supply_trains::CaptureReport::default());
    captured.character_portraits_report = Some(character_portraits::CaptureReport::default());
    captured.province_unit_order_report = Some(province_unit_order::CaptureReport::default());
    captured.intel_residual_report = Some(intel::CaptureReport::default());
    let mut ticks = captured.capture_tables(&TestMemory::new(&memory), 11, 0x1000, 1, true);
    captured.capture_tables_late(
        &TestMemory::new(&memory),
        11,
        0x1000,
        1,
        true,
        &mut Orders::vacant(),
        &mut ticks,
    );
    memory.assert_only_inline_reads(11, 0x1000, 1, true);
    let outcomes = captured.outcomes();
    for (table, reason) in [
        (weather::TABLES[0], "weather acquisition not supplied"),
        (peace_bids::TABLES[0], "slow acquisition not supplied"),
        (country_stability::TABLES[0], "stability acquisition not supplied"),
        (war_overview::TABLES[0], "war overview acquisition not supplied"),
        (division_templates::TABLES[0], "template acquisition not supplied"),
        (raid_state_inputs::TABLES[0], "raid_state acquisition not supplied"),
        (raid_target_statuses::TABLES[0], "raid target acquisition not supplied"),
        (raid_launch_inputs::TABLES[0], "raid launch acquisition not supplied"),
        (fog::TABLES[0], "gated acquisition not supplied"),
        (character_inputs::TABLES[0], "character inputs acquisition not supplied"),
        (army_icon_inputs::TABLES[0], "late acquisition not supplied"),
    ] {
        assert_eq!(
            outcomes[table.index()],
            Outcome::Unavailable { reason },
            "{table:?}"
        );
    }
}

#[test]
fn unpublished_raid_slices_are_read_again_at_the_next_hour() {
    use collector_certificates::slicing::{SliceFingerprints, SliceSelection};
    let countries = engine_allocation::shared(
        engine_native_intelligence::country_memory::Cache::try_with_capacity(0).unwrap(),
    )
    .unwrap();
    let memory = engine_native_memory::memory::SliceMemory {
        base: 0,
        bytes: &[],
    };
    let (hour, force_full) = (7, false);
    let seen = |store: &mut SliceFingerprints| {
        let mut selection = SliceSelection::for_test(0, true, &[]);
        selection.scan(store, 7, Some(1));
        store.finish_scan();
    };
    for completed in [true, false] {
        let mut captured = Captured::with_capacities(&Capacities::default());
        captured.prepare_hour(hour, force_full);
        let mut launch = Box::new(collector_certificates::slicing::SliceFingerprints::new());
        let mut state = RaidStateStores::new();
        for store in [&mut launch, &mut state.states, &mut state.buildings] {
            seen(store);
        }
        let mut state_request =
            captured.take_raid_state_request(&countries, 11, 0x1000, hour, force_full, state);
        let mut launch_request =
            captured.take_raid_launch_request(&countries, 11, 0x1000, hour, force_full, launch);
        if completed {
            let mut stores = RaidStateStores {
                states: state_request.states_store.take().unwrap(),
                buildings: state_request.buildings_store.take().unwrap(),
                routes: std::mem::replace(
                    &mut state_request.routes_store,
                    Box::new(collector_certificates::slicing::SliceFingerprints::new()),
                ),
            };
            state_request
                .packs
                .capture(&memory, 11, 0x1000, hour, force_full, &mut stores);
            state_request.states_store = Some(stores.states);
            state_request.buildings_store = Some(stores.buildings);
            state_request.routes_store = stores.routes;
            launch_request.packs.capture(
                &memory,
                11,
                0x1000,
                hour,
                force_full,
                &mut launch_request.store,
            );
        }
        let mut state = captured.restore_raid_state_request(state_request, completed);
        let mut launch = captured.restore_raid_launch_request(launch_request, completed);
        for (family, store) in [
            (collector_certificates::slicing::RAID_LAUNCH, &mut launch),
            (
                collector_certificates::slicing::RAID_STATE,
                &mut state.states,
            ),
            (
                collector_certificates::slicing::RAID_BUILDINGS,
                &mut state.buildings,
            ),
        ] {
            assert_eq!(captured.family_selection(family).hour, hour);
            let mut next = SliceSelection::for_test(hour + 1, false, &[]);
            next.scan(store, 7, Some(1));
            assert!(next.contains(7), "family {family}, completed {completed}");
        }
    }
}

#[test]
fn shared_unit_sources_keep_census_faults_and_release_on_reset() {
    let mut captured = Captured::with_capacities(&Capacities::default());
    assert_eq!(unit_sources(&captured.unit_inputs).outcome, MISSING);
    assert!(unit_sources(&captured.unit_inputs).rows.is_empty());
    let inputs = engine_allocation::shared(UnitInputs::fixture(
        vec![carmy::DivisionSeed {
            pointer: 0x1234,
            ..Default::default()
        }],
        Outcome::Truncated {
            len: 1,
            unread_rows: 7,
        },
    ))
    .unwrap();
    captured.install_unit_inputs(Some(engine_allocation::SharedBox::clone(&inputs)));
    let sources = unit_sources(&captured.unit_inputs);
    assert_eq!(sources.rows, inputs.seeds());
    assert_eq!(sources.rows[0].pointer, 0x1234);
    assert_eq!(
        sources.outcome,
        Outcome::Truncated {
            len: 1,
            unread_rows: 7
        }
    );
    let failed = engine_allocation::shared(UnitInputs::fixture(
        Vec::new(),
        Outcome::Unavailable {
            reason: "current census failed",
        },
    ))
    .unwrap();
    captured.install_unit_inputs(Some(engine_allocation::SharedBox::clone(&failed)));
    assert_eq!(engine_allocation::SharedBox::strong_count(&inputs), 1);
    assert!(unit_sources(&captured.unit_inputs).rows.is_empty());
    assert_eq!(
        unit_sources(&captured.unit_inputs).outcome,
        Outcome::Unavailable {
            reason: "current census failed"
        },
    );
    captured.drop_and_reset();
    assert_eq!(engine_allocation::SharedBox::strong_count(&failed), 1);
    assert_eq!(unit_sources(&captured.unit_inputs).outcome, MISSING);
    assert!(unit_sources(&captured.unit_inputs).rows.is_empty());
}


#[test]
fn ordinary_terminal_outcomes_return_original_naval_store_and_forget_unpublished_fingerprint() {
    use collector_certificates::slicing::{SliceFingerprints, SliceSelection};
    let hour = 9;
    let owner = (1..=32)
        .find(|&owner| !replay_data::cadence::slice_active(owner, hour, false))
        .unwrap();
    let countries = engine_allocation::shared(
        engine_native_intelligence::country_memory::Cache::try_with_capacity(0).unwrap(),
    )
    .unwrap();
    for refused_before_completion in [false, true] {
        let mut captured = Captured::with_capacities(&Capacities::default());
        let mut fingerprints = Box::new(SliceFingerprints::new());
        let mut prior = SliceSelection::new();
        prior.reset(hour, false);
        prior.scan(&mut fingerprints, owner, Some(71));
        assert!(prior.contains(owner));
        prior.reset(hour, false);
        prior.scan(&mut fingerprints, owner, Some(71));
        assert!(
            !prior.contains(owner),
            "control must establish unchanged outside-slice owner"
        );
        let original_store = std::ptr::from_ref(&*fingerprints);
        let parts = captured.take_ordinary_parts(
            &countries,
            11,
            0x1000,
            hour,
            Ok(()),
            crate::extended::NavalMissionLoan {
                force_full: false,
                fingerprints: Some(fingerprints),
            },
        );
        let mut request = captured.take_ordinary_request(&countries, 11, 0x1000, hour);
        let reason = if refused_before_completion {
            request.fail("ordinary worker admission failed");
            None
        } else {
            Some("ordinary worker stopped before completion")
        };
        let mut returned =
            captured.restore_ordinary_request(request, reason, parts.map(|part| (part, None)));
        assert_eq!(
            std::ptr::from_ref(&**returned.fingerprints.as_ref().unwrap()),
            original_store
        );
        assert!(!returned.force_full);
        let mut next = SliceSelection::new();
        next.reset(hour, false);
        next.scan(returned.fingerprints.as_mut().unwrap(), owner, Some(71));
        assert!(
            next.contains(owner),
            "terminal failure must invalidate unchanged-owner freshness"
        );
        for &id in super::ORDINARY_TABLES
            .iter()
            .flat_map(|tables| tables.iter())
        {
            assert!(matches!(
                captured.outcomes()[id.index()],
                Outcome::Unavailable { .. }
            ));
        }
    }
}

#[test]
fn a_split_production_modifier_capture_follows_its_loans_through_assembly() {
    use production_modifiers::{Captured as Modifiers, test_support};
    struct NoRead;
    impl Memory for NoRead {
        fn copy(&self, _: usize, _: &mut [u8]) -> bool {
            false
        }
    }
    #[derive(Clone, Copy, PartialEq)]
    enum Returned {
        Completed,
        Failed,
        Missing,
    }
    let countries = engine_allocation::shared(
        engine_native_intelligence::country_memory::Cache::try_with_capacity(0).unwrap(),
    )
    .unwrap();
    let context = engine_production::production_modifiers::Context {
        start: 17,
        cap: 93,
        gain: -5,
        ..Default::default()
    };
    let rows: Vec<(u32, usize, usize)> = (1..=5_000_u32)
        .filter(|id| !(2_000..2_600).contains(id))
        .map(|id| {
            (
                id,
                0x10_0000 - id as usize * 16,
                if id % 7 == 0 { 3 } else { 1 },
            )
        })
        .collect();
    let range = |first: u32, end: u32| -> Vec<(u32, usize, usize)> {
        rows.iter()
            .copied()
            .filter(|&(id, _, _)| first <= id && id < end)
            .collect()
    };
    let starts = [1_200, 2_000, 2_600];
    let bounds = [1, 1_200, 2_000, 2_600, u32::MAX];
    let tables = |modifiers: &Modifiers| (modifiers.outcomes(), modifiers.tables());
    let whole = tables(&Modifiers::whole(test_support::part(&rows, context)));
    let hour = |captured: &mut Captured,
                parts: [Option<production_modifiers::Part>; 4],
                returned: [Returned; 4],
                daily: bool| {
        captured
            .production_modifiers
            .grow(&mut production_modifiers::Capacities::default());
        assert_eq!(
            captured.prepare_production_modifier_parts(&NoRead, 11, &starts),
            4
        );
        assert_eq!(
            captured.production_modifiers.prepared_slots(),
            bounds
                .windows(2)
                .map(|pair| pair[0]..pair[1])
                .collect::<Vec<_>>()
        );
        let [first, rest @ ..] = parts;
        let mut loans: Vec<_> = (1..4)
            .map(|part| {
                captured.take_production_modifier_part(part, &countries, 11, 0x1000, 8, false)
            })
            .collect();
        for (loan, part) in loans.iter_mut().zip(rest) {
            *loan.captured = part.unwrap();
        }
        let mio = captured.take_industrial_organisations_request(&countries, 11, 0x1000, 8, false);
        let mut request = captured.take_production_daily_request(&countries, 11, 0x1000, 8, false);
        request
            .packs
            .production_modifiers
            .captured_as(first.unwrap());
        captured.restore_industrial_organisations_request(
            mio,
            true,
            [0; industrial_organisations::N],
            &mut request.packs,
        );
        captured.restore_production_daily_request(request, daily);
        for (loan, returned) in loans.into_iter().zip(&returned[1..]) {
            if *returned != Returned::Missing {
                captured.restore_production_modifier_part(
                    loan,
                    *returned == Returned::Completed,
                    0,
                );
            }
        }
        let mut ticks = [0; TABLE_COUNT];
        captured.assemble_production_daily(&TestMemory::new(&NoRead), 11, 0x1000, 8, false, &mut ticks, false);
        let first = tables(&captured.production_modifiers);
        captured.assemble_production_daily(&TestMemory::new(&NoRead), 11, 0x1000, 8, false, &mut ticks, false);
        assert_eq!(tables(&captured.production_modifiers), first);
        first
    };
    let split = |bounds: &[u32]| -> [Option<production_modifiers::Part>; 4] {
        std::array::from_fn(|part| {
            Some(test_support::part(
                &range(bounds[part], bounds[part + 1]),
                context,
            ))
        })
    };
    let all = [Returned::Completed; 4];
    let refused = |reason: &'static str| {
        (
            [Outcome::Unavailable { reason }; production_modifiers::N],
            [
                collector_projection::table_conversion::unavailable(reason),
                collector_projection::table_conversion::unavailable(reason),
            ],
        )
    };
    let mut captured = Captured::with_capacities(&Capacities::default());
    assert_eq!(hour(&mut captured, split(&bounds), all, true), whole);
    for returned in [Returned::Failed, Returned::Missing] {
        let mut captured = Captured::with_capacities(&Capacities::default());
        let mut parts = all;
        parts[2] = returned;
        assert_eq!(
            hour(&mut captured, split(&bounds), parts, true),
            refused("slow acquisition failed")
        );
    }
    let mut parts = split(&bounds);
    parts[1] = Some(test_support::failed("second range's failure"));
    parts[3] = Some(test_support::failed("fourth range's failure"));
    let mut captured = Captured::with_capacities(&Capacities::default());
    assert_eq!(
        hour(&mut captured, parts, all, true),
        refused("second range's failure")
    );
    let mut parts = split(&bounds);
    parts[0] = Some(test_support::part(&[], context));
    let mut captured = Captured::with_capacities(&Capacities::default());
    assert_eq!(
        hour(&mut captured, parts, all, true),
        tables(&Modifiers::whole(test_support::part(
            &range(1_200, u32::MAX),
            context
        )))
    );
    let mut captured = Captured::with_capacities(&Capacities::default());
    assert_eq!(
        hour(&mut captured, split(&bounds), all, false),
        refused("slow acquisition failed")
    );
    captured.reset();
    assert_eq!(
        captured.prepare_production_modifier_parts(&NoRead, 11, &[]),
        1
    );
    captured.reset();
    let mut ticks = [0; TABLE_COUNT];
    captured.assemble_production_daily(&TestMemory::new(&NoRead), 11, 0x1000, 9, false, &mut ticks, false);
    assert_eq!(
        captured.production_modifiers.outcomes(),
        [Outcome::Unavailable {
            reason: replay_data::cadence::SKIPPED_REASON
        }; production_modifiers::N]
    );
    let mut captured = Captured::with_capacities(&Capacities::default());
    captured
        .production_modifiers
        .grow(&mut production_modifiers::Capacities::default());
    assert_eq!(
        captured.prepare_production_modifier_parts(&NoRead, 11, &starts),
        4
    );
    captured.reset();
    let mio = captured.take_industrial_organisations_request(&countries, 11, 0x1000, 8, false);
    let mut request = captured.take_production_daily_request(&countries, 11, 0x1000, 8, false);
    request
        .packs
        .production_modifiers
        .captured_as(test_support::part(&rows, context));
    captured.restore_industrial_organisations_request(
        mio,
        true,
        [0; industrial_organisations::N],
        &mut request.packs,
    );
    captured.restore_production_daily_request(request, true);
    let mut ticks = [0; TABLE_COUNT];
    captured.assemble_production_daily(&TestMemory::new(&NoRead), 11, 0x1000, 8, false, &mut ticks, false);
    assert_eq!(tables(&captured.production_modifiers), whole);
    let hour_at = |captured: &mut Captured, starts: &[u32], captured_first: bool, daily: bool| {
        captured
            .production_modifiers
            .grow(&mut production_modifiers::Capacities::default());
        let parts = captured.prepare_production_modifier_parts(&NoRead, 11, starts);
        assert_eq!(parts, starts.len() + 1);
        let bounds: Vec<u32> = std::iter::once(1)
            .chain(starts.iter().copied())
            .chain(std::iter::once(u32::MAX))
            .collect();
        let slots: Vec<_> = bounds.windows(2).map(|pair| pair[0]..pair[1]).collect();
        assert_eq!(captured.production_modifiers.prepared_slots(), slots);
        let loans: Vec<_> = (1..parts)
            .map(|part| {
                let mut loan =
                    captured.take_production_modifier_part(part, &countries, 11, 0x1000, 8, false);
                assert_eq!(loan.slots, slots[part]);
                *loan.captured =
                    test_support::part(&range(slots[part].start, slots[part].end), context);
                loan
            })
            .collect();
        let mio = captured.take_industrial_organisations_request(&countries, 11, 0x1000, 8, false);
        let mut request = captured.take_production_daily_request(&countries, 11, 0x1000, 8, false);
        if captured_first {
            request
                .packs
                .production_modifiers
                .captured_as(test_support::part(&range(1, slots[0].end), context));
        }
        captured.restore_industrial_organisations_request(
            mio,
            true,
            [0; industrial_organisations::N],
            &mut request.packs,
        );
        captured.restore_production_daily_request(request, daily);
        for loan in loans {
            captured.restore_production_modifier_part(loan, true, 0);
        }
        let mut ticks = [0; TABLE_COUNT];
        captured.assemble_production_daily(&TestMemory::new(&NoRead), 11, 0x1000, 8, false, &mut ticks, false);
        tables(&captured.production_modifiers)
    };
    let mut captured = Captured::with_capacities(&Capacities::default());
    assert_eq!(
        hour_at(&mut captured, &starts, false, false),
        refused("slow acquisition failed")
    );
    assert_eq!(
        captured.production_modifiers.prepared_slots(),
        std::iter::once(1..u32::MAX).collect::<Vec<_>>()
    );
    let mio = captured.take_industrial_organisations_request(&countries, 11, 0x1000, 8, false);
    let mut request = captured.take_production_daily_request(&countries, 11, 0x1000, 8, false);
    request
        .packs
        .production_modifiers
        .captured_as(test_support::part(&rows, context));
    captured.restore_industrial_organisations_request(
        mio,
        true,
        [0; industrial_organisations::N],
        &mut request.packs,
    );
    captured.restore_production_daily_request(request, true);
    let mut ticks = [0; TABLE_COUNT];
    captured.assemble_production_daily(&TestMemory::new(&NoRead), 11, 0x1000, 8, false, &mut ticks, false);
    assert_eq!(tables(&captured.production_modifiers), whole);
    captured.reset();
    captured.assemble_production_daily(&TestMemory::new(&NoRead), 11, 0x1000, 9, false, &mut ticks, false);
    assert_eq!(
        captured.production_modifiers.outcomes(),
        [Outcome::Unavailable {
            reason: replay_data::cadence::SKIPPED_REASON
        }; production_modifiers::N]
    );
    assert_eq!(
        captured.production_modifiers.prepared_slots(),
        std::iter::once(1..u32::MAX).collect::<Vec<_>>()
    );
    let mut captured = Captured::with_capacities(&Capacities::default());
    for starts in [&starts[..], &[2_600][..], &[][..]] {
        assert_eq!(
            hour_at(&mut captured, starts, true, true),
            whole,
            "{starts:?}"
        );
        captured.reset();
    }
}
