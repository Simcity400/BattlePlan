use super::*;
use std::sync::atomic::Ordering;

fn process_test_job(shared: &Shared, job: &mut DecodeJob, memo: &mut AirBasesMemo) {
    process_job(shared, job, memo, failure::stage);
    if !collector_memory::terminal::failed() {
        shared.frames.push_ready(job.index);
        shared
            .frames
            .slot(job.index)
            .completed
            .store(job.game_elapsed.max(1), Ordering::Release);
    }
}

fn copy_divisions_worker_refresh(
    memory: &impl engine_native_memory::Memory,
    ctx: crate::sampling::DivisionsCopyContext,
    payload: &mut crate::sampling::DivisionsJob,
) -> crate::sampling::DivisionsCopyReport {
    crate::sampling::copy_divisions_inputs_refresh(memory, ctx, payload);
    crate::sampling::copy_divisions_core_refresh(memory, ctx, payload)
}

static TEST_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn the_economy_rest_is_its_own_job_and_each_failure_refuses_only_its_tables() {
    use collector_economy::economy;
    use collector_production::production;
    use engine_native_memory::walk::Outcome;

    let _guard = TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reset_for_test();
    let retired = unsafe { &*RETIRED_PAYLOADS.load(Ordering::Acquire) };
    let countries = engine_allocation::shared(
        engine_native_intelligence::country_memory::Cache::try_with_capacity(16).unwrap(),
    )
    .unwrap();
    let reason = "acquisition worker panicked";
    let world_tables = || PRODUCTION_REST.into_iter().chain(CONSTRUCTION_REST);
    for (world_failed, economy_failed) in
        [(false, false), (true, false), (false, true), (true, true)]
    {
        assert!(retired.is_empty());
        let mut captured =
            crate::extended::Captured::with_capacities(&crate::extended::Capacities::default());
        let world = sampling::acquire_world_request(&countries, 0, 0, 0, true);
        let economy_request = sampling::acquire_economy_request(
            &countries,
            0,
            0,
            captured.economy_rest_pilot(),
            0,
            true,
        );
        let before = captured.outcomes();
        let mut world_report = crate::acquisition_jobs::WorldReport {
            production: production::ProductionRestCopyReport {
                raw_ok: true,
                copy_ticks: [7; 8],
                ..Default::default()
            },
            construction: collector_construction::construction::ConstructionRestCopyReport {
                raw_ok: true,
                copy_ticks: [7; 10],
                ..Default::default()
            },
            ticks: 0,
        };
        let mut economy_report = economy::EconomyRestCopyReport {
            raw_ok: true,
            copy_ticks: [9; economy::N],
            ..Default::default()
        };
        let world_failure = world_failed.then_some(reason);
        let economy_failure = economy_failed.then_some(reason);
        let (mut production_payload, mut construction_payload, mut economy_payload) =
            (None, None, None);
        captured.construction_rest_pilot().rest_raw_mode = world.construction.is_some();
        let active = sampling::settle_world(
            &mut captured,
            world,
            &mut world_report,
            world_failure,
            &mut production_payload,
            &mut construction_payload,
        );
        sampling::settle_economy(
            captured.economy_rest_pilot(),
            economy_request,
            &mut economy_report,
            economy_failure,
            &mut economy_payload,
        );
        assert_eq!(active, (true, true));
        assert_eq!(production_payload.is_some(), !world_failed);
        assert_eq!(construction_payload.is_some(), !world_failed);
        assert_eq!(economy_payload.is_some(), !economy_failed);
        assert_eq!(
            retired.len(),
            2 * usize::from(world_failed) + usize::from(economy_failed)
        );
        assert_eq!(world_report.production.raw_ok, !world_failed);
        assert_eq!(world_report.construction.raw_ok, !world_failed);
        assert_eq!(economy_report.raw_ok, !economy_failed);
        let mut ticks = [0; replay_data::rows::TABLE_COUNT];
        sampling::refuse_world_rest(
            &mut captured,
            active,
            &world_report,
            world_failure,
            &mut ticks,
        );
        sampling::refuse_economy_rest(
            captured.economy_rest_pilot(),
            &economy_report,
            economy_failure,
            &mut ticks,
        );
        let outcomes = captured.outcomes();
        let refused = Outcome::Unavailable { reason };
        for table in world_tables() {
            let index = table.index();
            if world_failed {
                assert_eq!(outcomes[index], refused, "{table:?}");
                assert_eq!(ticks[index], 7, "{table:?}");
            } else {
                assert_eq!(outcomes[index], before[index], "{table:?}");
                assert_eq!(ticks[index], 0, "{table:?}");
            }
        }
        for table in ECONOMY_REST {
            let index = table.index();
            if economy_failed {
                assert_eq!(outcomes[index], refused, "{table:?}");
                assert_eq!(ticks[index], 9, "{table:?}");
            } else {
                assert_eq!(outcomes[index], before[index], "{table:?}");
                assert_eq!(ticks[index], 0, "{table:?}");
            }
        }
        assert_eq!(
            captured.production_rest_pilot().rest_raw_mode,
            !world_failed
        );
        assert_eq!(
            captured.construction_rest_pilot().rest_raw_mode,
            !world_failed
        );
        assert_eq!(captured.economy_rest_pilot().rest_raw_mode, !economy_failed);
        if let Some(job) = production_payload {
            recycle_production_rest_job(job);
        }
        if let Some(job) = construction_payload {
            recycle_construction_rest_job(job);
        }
        if let Some(job) = economy_payload {
            recycle_economy_rest_job(job);
        }
        assert_eq!(retired.len(), 3);
        reclaim_payloads();
        assert_eq!(engine_allocation::SharedBox::strong_count(&countries), 1);
    }
    assert!(retired.is_empty());
}

#[test]
fn missing_declared_payloads_fail_only_the_frozen_active_tables() {
    use engine_native_memory::walk::Outcome;

    let _guard = TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reset_for_test();
    let shared =
    // SAFETY: The caller owns the session or isolated fixture state required by this constructor.
    unsafe { Shared::new(0, 0, 1) };
    let index =
    // SAFETY: This consumer owns the queue removal for the named pool.
    unsafe { shared.frames.pop() }.expect("pooled buffer");
    let frame = unsafe { &mut *shared.frames[index].load(Ordering::Acquire) };
    let characters = [true, false, false, true, false, true];
    let relations = [false, true];
    frame
        .extended
        .characters_pilot()
        .set_character_activity(characters);
    frame
        .extended
        .relations_pilot()
        .set_relation_activity(relations);
    frame.extended.air_bases_pilot().prepare_hour(0, false);
    frame.extended.naval_pilot().prepare_hour(0, false);
    frame.extended.radar_pilot().prepare_hour(0, false);
    let mut job = bare_job(
        index,
        // SAFETY: Only the admitted hour advances this session's decode sequence.
        unsafe { next_seq() },
        21,
        37,
    );
    job.force_full = true;
    job.characters_refresh = [true, false, false, false];
    job.relations_refresh = true;
    job.air_wing_refresh = true;
    job.air_bases_refresh = true;
    job.naval_refresh = true;
    process_owned_job(&shared, job, &mut AirBasesMemo::default());
    assert_eq!(
        // SAFETY: The sole spool consumer takes responsibility for the decoded slot until recycle.
        unsafe { shared.frames.pop_ready() },
        Some(index)
    );
    assert_eq!(
        // SAFETY: The sole spool consumer takes responsibility for the decoded slot until recycle.
        unsafe { shared.frames.pop_ready() },
        None
    );
    assert_eq!(
        shared.frames.slot(index).completed.load(Ordering::Acquire),
        37
    );
    let frame = unsafe { &mut *shared.frames[index].load(Ordering::Acquire) };
    let missing = Outcome::Unavailable {
        reason: MISSING_PAYLOAD_REASON,
    };
    let skipped = Outcome::Unavailable {
        reason: replay_data::cadence::SKIPPED_REASON,
    };
    for (active, outcome) in characters
        .into_iter()
        .zip(frame.extended.characters_pilot().outcomes())
    {
        assert_eq!(outcome, if active { missing } else { skipped });
    }
    assert_eq!(
        frame.extended.relations_pilot().outcomes()[13..15],
        [skipped, missing]
    );
    let air = frame.extended.air_bases_pilot().outcomes();
    assert_eq!(
        [
            air[0],
            air[1],
            air[2],
            air[air_slot(replay_data::rows::TableId::AirAces)]
        ],
        [missing, missing, skipped, skipped]
    );
    assert_eq!(frame.extended.radar_pilot().outcomes()[5], missing);
    let naval = frame.extended.naval_pilot().outcomes();
    assert_eq!(naval[4], missing);
    assert_eq!(naval[5..10], [skipped; 5]);
    assert_eq!(naval[14..17], [missing; 3]);
}

#[test]
fn fifo_hands_off_every_frame_in_production_order_without_reorder() {
    let shared =
    // SAFETY: The caller owns the session or isolated fixture state required by this constructor.
    unsafe { Shared::new(0, 0, 1) };
    let mut indices = Vec::new();
    for _ in 0..4 {
        indices.push(
            // SAFETY: This test owns the fixture pool and claims four distinct slots without a live hook.
            unsafe { shared.take_frame(&mut 0) }.expect("pooled buffer"),
        );
    }
    for (order, index) in indices.iter().enumerate() {
        shared
            .frames
            .slot(*index)
            .completed
            .store(0, Ordering::Relaxed);
        let job = DecodeJob {
            queued_qpc: 0,
            index: *index,
            seq: 100 + order as u64,
            hour: 200 + order as i32,
            relations_refresh: false,
            characters_refresh: [false; CHARACTER_PARTS],
            projects_refresh: false,
            lexical_refresh: false,
            divisions_refresh: false,
            air_wing_refresh: false,
            air_stats_refresh: false,
            naval_refresh: false,
            players_refresh: false,
            session_refresh: false,
            production_rest_refresh: false,
            construction_rest_refresh: false,
            economy_rest_refresh: false,
            air_bases_refresh: false,
            supremacy_refresh: false,
            sunk_refresh: false,
            radar_refresh: false,
            intel_refresh: false,
            weather_refresh: false,
            capitulation_refresh: false,
            force_full: false,
            game_elapsed: 7,
            relations_payload: None,
            characters_payload: [const { None }; CHARACTER_PARTS],
            projects_payload: None,
            lexical_payload: None,
            divisions_payload: None,
            air_wing_payload: None,
            air_stats_payload: None,
            naval_payload: None,
            players_payload: None,
            session_payload: None,
            production_rest_payload: None,
            construction_rest_payload: None,
            economy_rest_payload: None,
            air_bases_payload: None,
            supremacy_payload: None,
            sunk_payload: None,
            radar_payload: None,
            intel_payload: None,
            weather_payload: None,
            capitulation_payload: None,
        };
        // SAFETY: The decode consumer is returning a job for its original slot before releasing
        // the slot.
        unsafe { push(&shared, job) };
    }
    let mut handed = Vec::new();
    while let Some(job) =
        // SAFETY: This consumer owns the queue removal for the named pool.
        unsafe { pop(&shared) }
    {
        let index = job.index;
        process_owned_job(&shared, job, &mut AirBasesMemo::default());
        handed.push(index);
    }
    assert_eq!(handed, indices);
    for index in indices {
        assert_eq!(
            // SAFETY: The sole spool consumer takes responsibility for the decoded slot until recycle.
            unsafe { shared.frames.pop_ready() },
            Some(index)
        );
        assert_eq!(
            shared.frames.slot(index).completed.load(Ordering::Acquire),
            7
        );
    }
    assert!(
        // SAFETY: The sole spool consumer takes responsibility for the decoded slot until recycle.
        unsafe { shared.frames.pop_ready() }.is_none()
    );
}

#[test]
fn worker_preserves_already_typed_wars_rows() {
    use collector_states::wars_test_kit;
    let _guard = TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reset_for_test();
    let bytes = wars_test_kit::fixture();
    let memory = wars_test_kit::memory(&bytes);
    let shared =
    // SAFETY: The caller owns the session or isolated fixture state required by this constructor.
    unsafe { Shared::new(wars_test_kit::BASE, 0, 1) };
    let index =
    // SAFETY: This consumer owns the queue removal for the named pool.
    unsafe { shared.frames.pop() }.expect("pooled buffer");
    let direct = wars_test_kit::direct(&memory, 2);
    {
        let frame = unsafe { &mut *shared.frames[index].load(Ordering::Acquire) };
        frame.wars_result = direct.owned_outcome;
        frame.wars.clone_from(&direct.owned);
        frame.table_ns[TableId::WarRelations.index()] = 601;
    }
    shared
        .frames
        .slot(index)
        .completed
        .store(0, Ordering::Relaxed);
    let mut job = DecodeJob {
        queued_qpc: 0,
        index,
        seq:
        // SAFETY: Only the admitted hour advances this session's decode sequence.
        unsafe { next_seq() },
        hour: 41,
        relations_refresh: false,
        characters_refresh: [false; CHARACTER_PARTS],
        projects_refresh: false,
        lexical_refresh: false,
        divisions_refresh: false,
        air_wing_refresh: false,
        air_stats_refresh: false,
        naval_refresh: false,
        players_refresh: false,
        session_refresh: false,
        production_rest_refresh: false,
        construction_rest_refresh: false,
        economy_rest_refresh: false,
        air_bases_refresh: false,
        supremacy_refresh: false,
        sunk_refresh: false,
        radar_refresh: false,
        intel_refresh: false,
        weather_refresh: false,
        capitulation_refresh: false,
        force_full: false,
        game_elapsed: 43,
        relations_payload: None,
        characters_payload: [const { None }; CHARACTER_PARTS],
        projects_payload: None,
        lexical_payload: None,
        divisions_payload: None,
        air_wing_payload: None,
        air_stats_payload: None,
        naval_payload: None,
        players_payload: None,
        session_payload: None,
        production_rest_payload: None,
        construction_rest_payload: None,
        economy_rest_payload: None,
        air_bases_payload: None,
        supremacy_payload: None,
        sunk_payload: None,
        radar_payload: None,
        intel_payload: None,
        weather_payload: None,
        capitulation_payload: None,
    };
    process_test_job(&shared, &mut job, &mut AirBasesMemo::default());
    assert_eq!(
        // SAFETY: The sole spool consumer takes responsibility for the decoded slot until recycle.
        unsafe { shared.frames.pop_ready() },
        Some(index)
    );
    assert_eq!(
        shared.frames.slot(index).completed.load(Ordering::Acquire),
        43
    );
    let frame = unsafe { &mut *shared.frames[index].load(Ordering::Acquire) };
    assert_eq!(frame.wars_result, direct.owned_outcome);
    assert_eq!(&frame.wars[..direct.owned.len()], &direct.owned[..]);
    assert_eq!(frame.table_ns[TableId::WarRelations.index()], 601);
}

#[test]
fn worker_decodes_a_divisions_refresh_payload_into_the_same_typed_rows() {
    use crate::sampling::{DivisionsCopyContext, DivisionsJob, divisions_test_kit};
    let _guard = TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reset_for_test();
    let bytes = divisions_test_kit::fixture();
    let memory = divisions_test_kit::memory(&bytes);
    let shared =
    // SAFETY: The caller owns the session or isolated fixture state required by this constructor.
    unsafe { Shared::new(divisions_test_kit::BASE, 0, 1) };
    let index =
    // SAFETY: This consumer owns the queue removal for the named pool.
    unsafe { shared.frames.pop() }.expect("pooled buffer");
    let direct = divisions_test_kit::direct(&memory, [64; 6]);
    let ctx = DivisionsCopyContext {
        base: divisions_test_kit::BASE,
        game_state: divisions_test_kit::GAME_STATE,
        source_capacity: 64,
        detail_capacities: [64, 0, 64, 64, 64],
        details_active: true,
    };
    let mut first = DivisionsJob::new();
    let report = copy_divisions_worker_refresh(&memory, ctx, &mut first);
    assert!(report.raw_ok);
    let frame = unsafe { &mut *shared.frames[index].load(Ordering::Acquire) };
    frame.extended.test_division_detail().groups.rows = Vec::new();
    let before_bytes = frame.allocated_bytes();
    shared.set_frame_bytes(index, before_bytes as u64);
    let pool_before = shared.pool_owned();
    shared
        .frames
        .slot(index)
        .completed
        .store(0, Ordering::Relaxed);
    let mut job = DecodeJob {
        queued_qpc: 0,
        index,
        seq:
        // SAFETY: Only the admitted hour advances this session's decode sequence.
        unsafe { next_seq() },
        hour: 42,
        relations_refresh: false,
        characters_refresh: [false; CHARACTER_PARTS],
        projects_refresh: false,
        lexical_refresh: false,
        divisions_refresh: true,
        air_wing_refresh: false,
        air_stats_refresh: false,
        naval_refresh: false,
        players_refresh: false,
        session_refresh: false,
        production_rest_refresh: false,
        construction_rest_refresh: false,
        economy_rest_refresh: false,
        air_bases_refresh: false,
        supremacy_refresh: false,
        sunk_refresh: false,
        radar_refresh: false,
        intel_refresh: false,
        weather_refresh: false,
        capitulation_refresh: false,
        force_full: false,
        game_elapsed: 47,
        relations_payload: None,
        characters_payload: [const { None }; CHARACTER_PARTS],
        projects_payload: None,
        lexical_payload: None,
        divisions_payload: Some(first),
        air_wing_payload: None,
        air_stats_payload: None,
        naval_payload: None,
        players_payload: None,
        session_payload: None,
        production_rest_payload: None,
        construction_rest_payload: None,
        economy_rest_payload: None,
        air_bases_payload: None,
        supremacy_payload: None,
        sunk_payload: None,
        radar_payload: None,
        intel_payload: None,
        weather_payload: None,
        capitulation_payload: None,
    };
    process_test_job(&shared, &mut job, &mut AirBasesMemo::default());
    assert_eq!(
        // SAFETY: The sole spool consumer takes responsibility for the decoded slot until recycle.
        unsafe { shared.frames.pop_ready() },
        Some(index)
    );
    assert_eq!(
        shared.frames.slot(index).completed.load(Ordering::Acquire),
        47
    );
    let frame = unsafe { &mut *shared.frames[index].load(Ordering::Acquire) };
    let after_bytes = frame.allocated_bytes();
    shared.set_frame_bytes(index, after_bytes as u64);
    assert_eq!(
        shared.pool_owned(),
        pool_before + (after_bytes - before_bytes) as u64
    );
    assert_eq!(frame.divisions_result, direct.divisions_outcome);
    assert_eq!(
        &frame.divisions[..direct.divisions_outcome.len()],
        &direct.divisions[..direct.divisions_outcome.len()]
    );
    let detail = frame.extended.test_division_detail();
    assert_eq!(detail.division_equipment.outcome, direct.equipment_outcome);
    assert_eq!(
        &detail.division_equipment.rows[..direct.equipment_outcome.len()],
        &direct.equipment[..direct.equipment_outcome.len()]
    );
    assert_eq!(detail.groups.outcome, direct.groups_outcome);
    assert_eq!(
        &detail.groups.rows[..direct.groups_outcome.len()],
        &direct.groups[..direct.groups_outcome.len()]
    );
    assert_eq!(detail.requests.outcome, direct.requests_outcome);
    assert_eq!(
        &detail.requests.rows[..direct.requests_outcome.len()],
        &direct.requests[..direct.requests_outcome.len()]
    );
    assert_eq!(detail.deliveries.outcome, direct.deliveries_outcome);
    assert_eq!(
        &detail.deliveries.rows[..direct.deliveries_outcome.len()],
        &direct.deliveries[..direct.deliveries_outcome.len()]
    );
    assert_eq!(detail.produced.outcome, direct.produced_outcome);
    assert_eq!(
        &detail.produced.rows[..direct.produced_outcome.len()],
        &direct.produced[..direct.produced_outcome.len()]
    );
    assert!(!detail.divisions_raw_mode);
    assert_eq!(
        DIVISIONS,
        [
            TableId::Divisions,
            TableId::DivisionEquipment,
            TableId::ArmyUpgradeGroups,
            TableId::ArmyUpgradeRequests,
            TableId::ArmyUpgradeDeliveries,
            TableId::ArmyUpgradeProduced,
        ]
    );
}

#[test]
fn worker_decodes_two_payloads_in_one_job_with_copy_only_table_ns() {
    use collector_air::extended::air::{AirWingCopyContext, wing_test_kit as air_kit};
    use collector_naval_history::extended::naval_history::{
        NavalCopyContext, naval_test_kit as naval_kit,
    };
    let _guard = TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reset_for_test();
    let air_bytes = air_kit::fixture();
    let air_memory = air_kit::memory(&air_bytes);
    let air_direct = air_kit::direct(&air_memory);
    let air_ctx = AirWingCopyContext {
        base: air_kit::BASE,
        game_state: air_kit::GAME_STATE,
        hour: 0,
        force_full: true,
        limits: [1024, 8192, 4096],
        game_score: false,
    };
    let mut air_job = acquire_air_wing_job();
    let air_report =
        collector_air::extended::air::copy_air_refresh(&air_memory, air_ctx, &mut air_job);
    assert!(air_report.raw_ok);
    let naval_bytes = naval_kit::fixture();
    let naval_memory = naval_kit::memory(&naval_bytes);
    let naval_direct = naval_kit::direct(&naval_memory);
    let naval_ctx = NavalCopyContext {
        base: naval_kit::BASE,
        game_state: naval_kit::GAME_STATE,
        hour: 0,
        force_full: true,
    };
    let mut naval_job = acquire_naval_job();
    let mut naval_wings = collector_air::extended::air::AirWingJob::fixture();
    let naval_wing_ctx = AirWingCopyContext {
        hour: 0,
        force_full: true,
        base: naval_kit::BASE,
        game_state: naval_kit::GAME_STATE,
        limits: [0; 3],
        game_score: false,
    };
    assert!(
        collector_air::extended::air::copy_air_refresh(
            &naval_memory,
            naval_wing_ctx,
            &mut naval_wings
        )
        .raw_ok
    );
    naval_job.install_wings(crate::sampling::wing_memberships(&mut naval_wings));
    let naval_report = collector_naval_history::extended::naval_history::copy_naval_refresh(
        &naval_memory,
        naval_ctx,
        &mut naval_job,
    );
    assert!(naval_report.raw_ok);
    assert_eq!(air_kit::BASE, naval_kit::BASE);
    let shared =
    // SAFETY: The caller owns the session or isolated fixture state required by this constructor.
    unsafe { Shared::new(air_kit::BASE, 0, 1) };
    let index =
    // SAFETY: This consumer owns the queue removal for the named pool.
    unsafe { shared.frames.pop() }.expect("pooled buffer");
    shared
        .frames
        .slot(index)
        .completed
        .store(0, Ordering::Relaxed);
    let mut job = DecodeJob {
        queued_qpc: 0,
        index,
        seq:
        // SAFETY: Only the admitted hour advances this session's decode sequence.
        unsafe { next_seq() },
        hour: 9,
        relations_refresh: false,
        characters_refresh: [false; CHARACTER_PARTS],
        projects_refresh: false,
        lexical_refresh: false,
        divisions_refresh: false,
        air_wing_refresh: true,
        air_stats_refresh: false,
        naval_refresh: true,
        players_refresh: false,
        session_refresh: false,
        production_rest_refresh: false,
        construction_rest_refresh: false,
        economy_rest_refresh: false,
        air_bases_refresh: false,
        supremacy_refresh: false,
        sunk_refresh: false,
        radar_refresh: false,
        intel_refresh: false,
        weather_refresh: false,
        capitulation_refresh: false,
        force_full: false,
        game_elapsed: 53,
        relations_payload: None,
        characters_payload: [const { None }; CHARACTER_PARTS],
        projects_payload: None,
        lexical_payload: None,
        divisions_payload: None,
        air_wing_payload: Some(air_job),
        air_stats_payload: None,
        naval_payload: Some(naval_job),
        players_payload: None,
        session_payload: None,
        production_rest_payload: None,
        construction_rest_payload: None,
        economy_rest_payload: None,
        air_bases_payload: None,
        supremacy_payload: None,
        sunk_payload: None,
        radar_payload: None,
        intel_payload: None,
        weather_payload: None,
        capitulation_payload: None,
    };
    process_test_job(&shared, &mut job, &mut AirBasesMemo::default());
    assert_eq!(
        // SAFETY: The sole spool consumer takes responsibility for the decoded slot until recycle.
        unsafe { shared.frames.pop_ready() },
        Some(index)
    );
    assert_eq!(
        shared.frames.slot(index).completed.load(Ordering::Acquire),
        53
    );
    let frame = unsafe { &mut *shared.frames[index].load(Ordering::Acquire) };
    air_kit::assert_captured_matches_direct(frame.extended.air_wing_pilot(), &air_direct);
    naval_kit::assert_captured_matches_direct(frame.extended.naval_pilot(), &naval_direct);
    for table in AIR_WING.iter().chain(NAVAL_ORDER.iter()) {
        assert_eq!(
            frame.table_ns[table.index()],
            0,
            "table_ns for {table:?} must stay copy-only"
        );
    }
    recycle_air_wing_job(job.air_wing_payload.unwrap());
    recycle_naval_job(job.naval_payload.unwrap());
}

fn bare_job(index: usize, seq: u64, hour: i32, game_elapsed: i64) -> DecodeJob {
    DecodeJob {
        queued_qpc: 0,
        index,
        seq,
        hour,
        relations_refresh: false,
        characters_refresh: [false; CHARACTER_PARTS],
        projects_refresh: false,
        lexical_refresh: false,
        divisions_refresh: false,
        air_wing_refresh: false,
        air_stats_refresh: false,
        naval_refresh: false,
        players_refresh: false,
        session_refresh: false,
        production_rest_refresh: false,
        construction_rest_refresh: false,
        economy_rest_refresh: false,
        air_bases_refresh: false,
        supremacy_refresh: false,
        sunk_refresh: false,
        radar_refresh: false,
        intel_refresh: false,
        weather_refresh: false,
        capitulation_refresh: false,
        force_full: false,
        game_elapsed,
        relations_payload: None,
        characters_payload: [const { None }; CHARACTER_PARTS],
        projects_payload: None,
        lexical_payload: None,
        divisions_payload: None,
        air_wing_payload: None,
        air_stats_payload: None,
        naval_payload: None,
        players_payload: None,
        session_payload: None,
        production_rest_payload: None,
        construction_rest_payload: None,
        economy_rest_payload: None,
        air_bases_payload: None,
        supremacy_payload: None,
        sunk_payload: None,
        radar_payload: None,
        intel_payload: None,
        weather_payload: None,
        capitulation_payload: None,
    }
}

#[test]
fn worker_air_bases_memo_invalidates_on_skip_missing_payload_and_ace_mask_changes() {
    use collector_air::extended::air::{
        AirBasesCopyContext, Capacities, Captured, air_bases_test_kit as kit,
    };
    use engine_native_memory::walk::Outcome;
    let _guard = TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reset_for_test();
    let bytes = kit::fixture();
    let shared =
    // SAFETY: The caller owns the session or isolated fixture state required by this constructor.
    unsafe { Shared::new(kit::BASE, 0, 1) };
    let index =
    // SAFETY: This consumer owns the queue removal for the named pool.
    unsafe { shared.frames.pop() }.expect("pooled buffer");
    let reference = kit::direct(&kit::memory(&bytes));
    let mut capacities = Capacities::default();
    capacities.rows[1] = reference.bases_outcome.len();
    capacities.rows[air_slot(replay_data::rows::TableId::AirAces)] = reference.aces_outcome.len();
    capacities.ace_names = reference.ace_names.len();
    let frame = unsafe { &mut *shared.frames[index].load(Ordering::Acquire) };
    *frame.extended.air_bases_pilot() = Captured::with_capacities(&capacities);
    let mut memo = AirBasesMemo::default();
    for step in 1..=12 {
        let mut job = bare_job(index, step, step as i32 + 100, 41);
        job.air_bases_refresh = step != 3;
        if step != 3 && step != 6 {
            let frame = unsafe { &mut *shared.frames[index].load(Ordering::Acquire) };
            let mut payload = AirBasesJob::new();
            let ctx = AirBasesCopyContext {
                base: kit::BASE,
                game_state: kit::GAME_STATE,
                hour: if (9..=10).contains(&step) { 21 } else { 0 },
                force_full: false,
            };
            let report = collector_air::extended::air::copy_air_bases_fixture(
                &kit::memory(&bytes),
                ctx,
                &mut payload,
            );
            assert!(report.raw_ok);
            if !(9..=10).contains(&step) {
                assert_eq!(report.copy_ticks[2], 0);
            }
            frame.extended.air_bases_pilot().bases_raw_mode = true;
            frame.extended.radar_pilot().registrations_raw_mode = true;
            job.air_bases_payload = Some(payload);
        }
        process_test_job(&shared, &mut job, &mut memo);
        assert_eq!(
            // SAFETY: The sole spool consumer takes responsibility for the decoded slot until recycle.
            unsafe { shared.frames.pop_ready() },
            Some(index)
        );
        assert_eq!(
            shared.frames.slot(index).completed.load(Ordering::Acquire),
            41
        );
        let frame = unsafe { &mut *shared.frames[index].load(Ordering::Acquire) };
        if !(9..=10).contains(&step) {
            assert_eq!(
                frame.extended.air_bases_pilot().outcomes()
                    [air_slot(replay_data::rows::TableId::AirAces)],
                Outcome::Unavailable {
                    reason: replay_data::cadence::SKIPPED_REASON,
                }
            );
        }
        if step == 6 {
            let missing = Outcome::Unavailable {
                reason: MISSING_PAYLOAD_REASON,
            };
            assert_eq!(frame.extended.air_bases_pilot().outcomes()[1], missing);
            assert_eq!(frame.extended.radar_pilot().outcomes()[5], missing);
        }
    }
}


fn air_slot(table: replay_data::rows::TableId) -> usize {
    collector_air::extended::air::TABLES
        .iter()
        .position(|&candidate| candidate == table)
        .expect("an air pack table")
}
