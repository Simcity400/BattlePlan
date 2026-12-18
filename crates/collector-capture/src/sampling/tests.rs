use super::*;
use engine_native_memory::{test_memory::TestMemory};

struct NoDivisionReads;
impl engine_native_memory::Memory for NoDivisionReads {
    fn copy(&self, address: usize, _: &mut [u8]) -> bool {
        panic!("division handoff retried native input at {address:#x}");
    }
}

struct NoRosterRetry<'a>(&'a [u8]);
impl engine_native_memory::Memory for NoRosterRetry<'_> {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        use super::divisions_test_kit as kit;
        assert!(
            ![kit::C0 + ccountry::DIVISIONS, kit::C1 + ccountry::DIVISIONS].contains(&address),
            "dependent worker retried the original division roster"
        );
        assert!(
            !(kit::A1..kit::A3 + 0x1000).contains(&address),
            "dependent worker retried original unit inputs at {address:#x}"
        );
        kit::memory(self.0).copy(address, output)
    }
}


#[test]
fn a_slow_loan_dropped_by_an_unwinding_capture_leaves_the_doctrine_observer_store_alive() {
    let shared =
    // SAFETY: The caller owns the session or isolated fixture state required by this constructor.
    unsafe { Shared::new(0, 0, 1) };
    let bound = collector_observers::doctrine_changes::bound_context();
    let stores = unsafe { lend_slow_stores(&shared) };
    let lent = stores
        .doctrines
        .as_deref()
        .map(|store| std::ptr::from_ref(store) as usize);
    assert_eq!(lent, Some(bound));
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _stores = stores;
        panic!("slow capture unwinds with its stores on loan");
    }));
    assert!(unwound.is_err());
    assert_eq!(
        engine_allocation::SharedBox::as_ptr(&shared.doctrine_store) as usize,
        bound
    );
    assert_eq!(
        engine_allocation::SharedBox::strong_count(&shared.doctrine_store),
        1
    );
    assert!(shared.doctrine_store.lock().is_ok());
}


#[test]
fn failed_division_inputs_keep_the_original_roster_fault_through_core_and_decode() {
    use super::divisions_test_kit as kit;
    struct FirstRosterFault<'a> {
        bytes: &'a [u8],
        attempts: std::cell::Cell<usize>,
    }
    impl engine_native_memory::Memory for FirstRosterFault<'_> {
        fn copy(&self, address: usize, output: &mut [u8]) -> bool {
            if address == kit::C0 + ccountry::DIVISIONS {
                self.attempts.set(self.attempts.get() + 1);
                if self.attempts.get() == 1 {
                    return false;
                }
            }
            kit::memory(self.bytes).copy(address, output)
        }
    }
    let bytes = kit::fixture();
    let memory = FirstRosterFault {
        bytes: &bytes,
        attempts: Default::default(),
    };
    let context = DivisionsCopyContext {
        base: kit::BASE,
        game_state: kit::GAME_STATE,
        ..Default::default()
    };
    let mut job = DivisionsJob::new_worker();
    assert!(copy_divisions_inputs_refresh(&memory, context, &mut job));
    let reason = "division roster unreadable or invalid";
    let unavailable = Outcome::Unavailable { reason };
    let owner = engine_allocation::SharedBox::clone(job.census.unit_inputs().unwrap());
    assert_eq!(owner.outcome(), unavailable);
    assert_eq!(owner.intel_sources().outcome, unavailable);
    assert_eq!(memory.attempts.get(), 1);
    let report = copy_divisions_core_refresh(&NoDivisionReads, context, &mut job);
    assert!(report.raw_ok);
    assert_eq!(job.source_outcome(), unavailable);
    assert_eq!(job.details.outcomes(), [unavailable; 5]);
    assert!(engine_allocation::SharedBox::ptr_eq(
        &owner,
        job.census.unit_inputs().unwrap()
    ));
    let repeated = copy_divisions_core_refresh(&NoDivisionReads, context, &mut job);
    assert_eq!(repeated.copy_ticks, report.copy_ticks);
    assert_eq!(memory.attempts.get(), 1);
    let mut frame =
    // SAFETY: The caller owns the session or isolated fixture state required by this constructor.
    unsafe { Captured::new() };
    decode_divisions_payload(&mut frame, kit::BASE, &mut job, &mut [0; 6]);
    assert_eq!(frame.divisions_result, unavailable);
    for table in crate::decode::DIVISIONS.into_iter().skip(1) {
        assert_eq!(frame.extended.outcomes()[table.index()], unavailable);
    }
    assert_eq!(memory.attempts.get(), 1);
}

#[test]
fn missing_and_short_original_unit_packets_refuse_every_dependent_worker() {
    use super::divisions_test_kit as kit;
    use collector_divisions::division_census::UnitInputs;
    let bytes = kit::fixture();
    let memory = NoRosterRetry(&bytes);
    let countries = engine_allocation::shared(Cache::try_with_capacity(0).unwrap()).unwrap();
    let seed = carmy::DivisionSeed {
        pointer: kit::A1,
        roster_owner: Some(1),
        ..Default::default()
    };
    for inputs in [
        None,
        Some(
            engine_allocation::shared(UnitInputs::fixture(vec![seed], Outcome::Rows { len: 2 }))
                .unwrap(),
        ),
        Some(
            engine_allocation::shared(UnitInputs::fixture(
                vec![seed],
                Outcome::Truncated {
                    len: 1,
                    unread_rows: 1,
                },
            ))
            .unwrap(),
        ),
        Some(
            engine_allocation::shared(UnitInputs::fixture(
                Vec::new(),
                Outcome::Unavailable {
                    reason: "original division input read failed",
                },
            ))
            .unwrap(),
        ),
    ] {
        let mut request = acquisition::PresentationRequest {
            dispatch: Default::default(),
            countries: engine_allocation::SharedBox::clone(&countries),
            context: collector_divisions::extended::division_presentation::CaptureContext {
                base: kit::BASE,
                game_state: kit::GAME_STATE,
                hour: 0,
            },
            captured: collector_divisions::extended::division_presentation::Captured::vacant(),
            inputs: inputs.clone(),
            army_stats: None,
        };
        let mut movement = acquisition::Job::PresentationMovement(request.take_movement());
        let mut presentation = acquisition::Job::Presentation(request);
        let acquisition::Report::Presentation(report) =
            acquisition::run_for_test(&mut presentation, &TestMemory::new(&memory))
        else {
            panic!("Presentation report type")
        };
        let acquisition::Report::PresentationMovement(movement_ticks) =
            acquisition::run_for_test(&mut movement, &TestMemory::new(&memory))
        else {
            panic!("PresentationMovement report type")
        };
        let acquisition::Job::Presentation(mut presentation) = presentation else {
            unreachable!()
        };
        let acquisition::Job::PresentationMovement(movement) = movement else {
            unreachable!()
        };
        assert!(
            presentation
                .restore_movement(movement, Ok(movement_ticks), Ok(report))
                .is_ok()
        );
        assert!(
            presentation
                .captured
                .outcomes()
                .iter()
                .all(|outcome| matches!(outcome, Outcome::Unavailable { .. }))
        );

        let mut intel = acquisition::Job::Intel(acquisition::IntelRequest {
            countries: engine_allocation::SharedBox::clone(&countries),
            context: collector_air::extended::fog::IntelCopyContext {
                base: kit::BASE,
                game_state: kit::GAME_STATE,
                row_limit: 0,
            },
            payload: Default::default(),
            inputs: inputs,
            input_failure: None,
        });
        assert!(matches!(
            acquisition::run_for_test(&mut intel, &TestMemory::new(&memory)),
            acquisition::Report::Intel(_)
        ));
        let acquisition::Job::Intel(intel) = intel else {
            unreachable!()
        };
        let mut fog = collector_air::extended::fog::Captured::vacant();
        fog.decode_intel_payload(&intel.payload, &mut [0; 1]);
        assert!(matches!(fog.outcomes()[4], Outcome::Unavailable { .. }));
    }
}

#[test]
fn the_daily_hour_stores_both_id_counters_and_later_hours_compare_by_handle_type() {
    use collector_new_divisions::new_divisions::{Counters, Mark};
    struct Counterset(i32, u32);
    impl Memory for Counterset {
        fn copy(&self, address: usize, output: &mut [u8]) -> bool {
            let bytes = if address == engine_native_memory::save_allocation_counters::NEXT_ID_RVA.0 {
                self.0.to_le_bytes()
            } else if address == engine_native_memory::save_allocation_counters::ID_COUNTER_RVA.0 {
                self.1.to_le_bytes()
            } else {
                return false;
            };
            if output.len() != 4 {
                return false;
            }
            output.copy_from_slice(&bytes);
            true
        }
    }
    let shared =
    // SAFETY: The caller owns the session or isolated fixture state required by this constructor.
    unsafe { Shared::new(0, 0, 1) };
    assert_eq!(
        new_division_mark(&shared, &Counterset(9, 9), false),
        Mark::Unknown
    );
    assert_eq!(
        new_division_mark(&shared, &Counterset(40, 7_000), true),
        Mark::Daily
    );
    let Mark::Above(counters) = new_division_mark(&shared, &Counterset(99, 99), false) else {
        panic!("a daily walk stores its counters");
    };
    assert_eq!(
        counters,
        Counters {
            unit: 40,
            registry: 7_000
        }
    );
    assert!(counters.minted_after((7_001 << 32) | 0x1268));
    assert!(!counters.minted_after((41 << 32) | 0x1268));
    assert!(!counters.minted_after((39 << 32) | u64::from(engine_native::cship::HANDLE_TYPE)));
    assert!(counters.minted_after((40 << 32) | u64::from(engine_native::cship::HANDLE_TYPE)));
    struct Unreadable;
    impl Memory for Unreadable {
        fn copy(&self, _: usize, _: &mut [u8]) -> bool {
            false
        }
    }
    new_division_mark(&shared, &Unreadable, true);
    assert_eq!(
        new_division_mark(&shared, &Counterset(1, 1), false),
        Mark::Unknown
    );
}

#[test]
fn a_dropped_frame_invalidates_its_sliced_reads_and_a_clockless_one_does_not() {
    use collector_certificates::slicing::{RESEARCH, SliceSelection};
    let shared =
    // SAFETY: The caller owns the session or isolated fixture state required by this constructor.
    unsafe { Shared::new(0, 0, 1) };
    let store = || {
        unsafe { &mut *shared.slice_fingerprints[RESEARCH].get() }
            .as_mut()
            .unwrap()
    };
    let owners = [(7, Some(1)), (9, Some(1))];
    let early_at = |hour: i32| {
        let mut next = SliceSelection::for_test(hour, false, &[]);
        for (owner, value) in owners {
            next.scan(store(), owner, value);
        }
        store().finish_scan();
        [7, 9].map(|owner| next.contains(owner))
    };
    early_at(0);
    assert_eq!(early_at(1), [false, false]);
    for (clock, expected) in [(Some(clock(7, 1)), [true, false]), (None, [false, false])] {
        let index =
        // SAFETY: This consumer owns the queue removal for the named pool.
        unsafe { shared.frames.pop() }.expect("pooled buffer");
        let frame = unsafe { &mut *shared.frames[index].load(Ordering::Acquire) };
        frame.extended.prepare_hour(7, false);
        frame.clock = clock;
        drop_owned_frame(&shared, frame, index);
        assert_eq!(
            early_at(8),
            expected,
            "clock {:?}",
            frame.clock.as_ref().map(|c| c.hour)
        );
    }
}

#[test]
fn a_family_the_spool_could_not_publish_is_read_in_full_next_hour() {
    use collector_certificates::slicing::{RAID_STATE, RESEARCH, SliceSelection};
    let shared =
    // SAFETY: The caller owns the session or isolated fixture state required by this constructor.
    unsafe { Shared::new(0, 0, 1) };
    let store = |family: usize| {
        unsafe { &mut *shared.slice_fingerprints[family].get() }
            .as_mut()
            .unwrap()
    };
    let early_at = |family: usize, hour: i32| {
        let mut next = SliceSelection::for_test(hour, false, &[]);
        for owner in [7, 9] {
            next.scan(store(family), owner, Some(1));
        }
        store(family).finish_scan();
        next.early_count
    };
    for family in [RESEARCH, RAID_STATE] {
        early_at(family, 0);
        assert_eq!(early_at(family, 1), 0);
    }
    shared
        .forget_families
        .fetch_or(1 << RESEARCH, Ordering::Release);
    forget_unpublished_families(&shared);
    assert_eq!(early_at(RESEARCH, 2), 2);
    assert_eq!(early_at(RAID_STATE, 2), 0);
    forget_unpublished_families(&shared);
    assert_eq!(early_at(RESEARCH, 3), 0);
}

#[test]
fn a_refused_hand_off_records_its_hour_and_returns_the_frame() {
    let shared =
    // SAFETY: The caller owns the session or isolated fixture state required by this constructor.
    unsafe { Shared::new(0, 0, 1) };
    let index =
    // SAFETY: This consumer owns the queue removal for the named pool.
    unsafe { shared.frames.pop() }.expect("pooled frame");
    shared.frame_priority.claim();
    let frame = unsafe { &mut *shared.frames[index].load(Ordering::Acquire) };
    frame.clock = Some(clock(42, 7));
    let dropped_before = shared.dropped.load(Ordering::Relaxed);
    drop_owned_frame(&shared, frame, index);
    assert_eq!(shared.dropped.load(Ordering::Relaxed), dropped_before + 1);
    assert!(shared.frames.ready_is_empty());
    assert_eq!(shared.frames.len(), BUFFERS);
    let pending = unsafe { &*shared.pending.get() };
    let runs: Vec<_> = pending.iter().collect();
    assert_eq!(runs.len(), 1);
    assert_eq!(
        (runs[0].first_hour, runs[0].last_hour, runs[0].count),
        (42, 42, 1)
    );
    assert_eq!(runs[0].loaded_hour, Some(42));
}

#[test]
fn a_stalled_spool_never_holds_the_game_and_the_pool_returns_to_its_steady_frames() {
    use std::{collections::HashSet, sync::mpsc};
    let shared = Arc::new(
        // SAFETY: The caller owns the session or isolated fixture state required by this constructor.
        unsafe { Shared::new(0, 0, 1) },
    );
    let hours = crate::frame_pool::MAX_LIVE_FRAMES;
    let (send, taken) = mpsc::channel();
    let producer = {
        let shared = Arc::clone(&shared);
        std::thread::spawn(move || {
            for hour in 0..hours {
                let mut grow_ns = u64::MAX;
                let index =
                // SAFETY: This fixture owns its frame and worker state and runs without a live
                // attachment.
                unsafe { shared
                    .take_frame(&mut grow_ns) }
                    .expect("a frame for every hour");
                unsafe { (*shared.frames[index].load(Ordering::Acquire)).qpc = hour as i64 };
                // SAFETY: The producer owns this slot and its initialized decode job.
                unsafe { shared.frames.push_decode(index) };
                send.send((index, grow_ns)).unwrap();
            }
        })
    };
    let mut indices = Vec::new();
    for hour in 0..hours {
        let (index, grow_ns) = taken
            .recv_timeout(collector_test_support::TEST_HANG_GUARD)
            .unwrap_or_else(|_| panic!("the game thread waited for a frame at hour {hour}"));
        assert_eq!(
            grow_ns == 0,
            hour < BUFFERS,
            "hour {hour} grew {grow_ns} ns"
        );
        indices.push(index);
    }
    producer.join().unwrap();
    let mut over_cap_grow_ns = u64::MAX;
    assert_eq!(
        // SAFETY: This fixture owns its frame and worker state and runs without a live attachment.
        unsafe { shared.take_frame(&mut over_cap_grow_ns) },
        None
    );
    assert_eq!(indices.iter().collect::<HashSet<_>>().len(), hours);
    let backlog = shared.frames.gauge();
    assert_eq!(backlog.live, hours);
    assert_eq!(backlog.in_flight, hours);
    assert_eq!(backlog.grown, (hours - BUFFERS) as u64);
    assert_eq!(backlog.dropped_limit, 1);
    assert_eq!(backlog.dropped_stalled, 0);
    assert!(backlog.in_flight_bytes > 0);
    for (hour, &expected) in indices.iter().enumerate() {
        let index =
        // SAFETY: The sole decode consumer owns this queue and takes responsibility for the slot.
        unsafe { shared.frames.pop_decode() }.expect("every queued hour");
        assert_eq!(index, expected, "hour {hour} out of order");
        assert_eq!(
            unsafe { (*shared.frames[index].load(Ordering::Acquire)).qpc },
            hour as i64
        );
        // SAFETY: This fixture owns its frame and worker state and runs without a live attachment.
        unsafe { shared.recycle_frame(index) };
    }
    assert_eq!(
        // SAFETY: The sole decode consumer owns this queue and takes responsibility for the slot.
        unsafe { shared.frames.pop_decode() },
        None
    );
    shared.idle_until_steady();
    let caught_up = shared.frames.gauge();
    assert_eq!(
        (caught_up.live, caught_up.free, caught_up.in_flight),
        (BUFFERS, BUFFERS, 0)
    );
    assert_eq!(caught_up.freed, (hours - BUFFERS) as u64);
    assert_eq!(caught_up.in_flight_bytes, 0);
    let mut grow_ns = u64::MAX;
    let index =
    // SAFETY: This fixture owns its frame and worker state and runs without a live attachment.
    unsafe { shared.take_frame(&mut grow_ns) }.unwrap();
    assert_eq!(grow_ns, 0);
    // SAFETY: This fixture owns its frame and worker state and runs without a live attachment.
    unsafe { shared.recycle_frame(index) };
}




#[test]
fn acquisition_panic_stops_admission_and_preserves_losses_without_waiting() {
    use std::sync::atomic::AtomicUsize;

    struct PanicOnDrop;
    impl Drop for PanicOnDrop {
        fn drop(&mut self) {
            panic!("panic payload must not be dropped across the callback boundary");
        }
    }

    let shared =
    // SAFETY: The caller owns the session or isolated fixture state required by this constructor.
    unsafe { Shared::new(0, 0, 1) };
    let index =
    // SAFETY: This fixture owns its frame and worker state and runs without a live attachment.
    unsafe { shared.take_frame(&mut 0) }.unwrap();
    unsafe { (&mut *shared.pending.get()).push(Some(clock(40, 7).borrowed())) };
    let acquisitions = AtomicUsize::new(0);
    let completed = unsafe {
        guarded_acquisition(&shared, Some(clock(41, 7).borrowed()), || {
            acquisitions.fetch_add(1, Ordering::Relaxed);
            std::panic::panic_any(PanicOnDrop);
        })
    };
    assert!(!completed);
    assert!(shared.acquisition_failed());
    assert_eq!(shared.acquisition_panics.load(Ordering::Acquire), 1);
    assert_eq!(shared.frames.len(), BUFFERS - 1);
    assert_eq!(
        // SAFETY: This fixture owns its frame and worker state and runs without a live attachment.
        unsafe { shared.take_frame(&mut 0) },
        None
    );
    assert_eq!(shared.frames.live(), BUFFERS);

    assert!(!unsafe {
        guarded_acquisition(&shared, Some(clock(42, 7).borrowed()), || {
            acquisitions.fetch_add(1, Ordering::Relaxed);
        })
    });
    assert_eq!(acquisitions.load(Ordering::Relaxed), 1);
    assert_eq!(shared.acquisition_panics.load(Ordering::Acquire), 1);
    assert_eq!(shared.dropped.load(Ordering::Relaxed), 2);
    let losses = unsafe { &*shared.pending.get() };
    let run = losses.iter().next().unwrap();
    assert_eq!((run.first_hour, run.last_hour, run.count), (40, 42, 3));

    while
    // SAFETY: This consumer owns the queue removal for the named pool.
    unsafe { shared.frames.pop() }.is_some() {}
    assert_eq!(
        // SAFETY: This fixture owns its frame and worker state and runs without a live attachment.
        unsafe { shared.take_frame(&mut 0) },
        None
    );
    assert_eq!(
        shared.frames.slot(index).completed.load(Ordering::Acquire),
        0
    );
}

fn clock(hour: i32, signal: i64) -> Clock {
    Clock {
        game_state: 1,
        hour,
        play_time: 0,
        play_session_started_at: signal,
        seed: 1,
        campaign_id: Owned::default(),
        speed: 4,
        tick_busy: 0,
        start: None,
    }
}

#[test]
fn lost_ranges_preserve_reload_origins_and_never_bridge_discontinuities() {
    let mut batch = LossBatch::default();
    batch.push(Some(clock(10, 1).borrowed()));
    batch.push(Some(clock(11, 1).borrowed()));
    batch.push(Some(clock(5, 2).borrowed()));
    batch.push(Some(clock(8, 2).borrowed()));
    let runs: Vec<_> = batch.iter().collect();
    assert_eq!(runs.len(), 3);
    assert_eq!(
        (runs[0].first_hour, runs[0].last_hour, runs[0].count),
        (10, 11, 2)
    );
    assert_eq!(runs[1].loaded_hour, Some(5));
    batch.push(None);
    assert_eq!(batch.unknown_count, 1);
}

#[test]
fn losses_after_the_update_record_the_hour_it_ended_as_the_lost_and_loaded_hour() {
    assert_eq!(
        SAMPLE_BOUNDARY,
        replay_data::identity::SampleBoundary::AfterHourlyUpdate
    );
    let mut batch = LossBatch::default();
    batch.push(Some(clock(20, 3).borrowed()));
    batch.push(Some(clock(21, 3).borrowed()));
    let runs: Vec<_> = batch.iter().collect();
    assert_eq!(runs.len(), 1);
    assert_eq!(
        (runs[0].first_hour, runs[0].last_hour, runs[0].loaded_hour),
        (20, 21, Some(20))
    );
}

fn cadence_clock(hour: i32, signal: i64) -> Clock {
    let mut clock = clock(hour, signal);
    clock.campaign_id = Owned {
        bytes: b"campaign".to_vec(),
        len: 8,
    };
    clock
}

fn prepared_cadence() -> CadenceState {
    let mut cadence = CadenceState::default();
    cadence.prev_campaign.prepare(8).unwrap();
    cadence
}

#[test]
fn native_world_change_forces_full_acquisition_with_matching_clock_fields() {
    let mut cadence = prepared_cadence();
    assert!(cadence.force_full(&cadence_clock(100, 1).borrowed()));
    cadence.prev_world = collector_lifetime::world_lifetime::generation() + 1;
    assert!(!cadence.continuous(&cadence_clock(101, 1).borrowed()));
    assert!(cadence.force_full(&cadence_clock(101, 1).borrowed()));
    assert!(cadence.continuous(&cadence_clock(102, 1).borrowed()));
    assert!(!cadence.force_full(&cadence_clock(102, 1).borrowed()));
}

#[test]
fn branch_starts_loads_and_gaps_force_full_refresh_but_keyframes_do_not() {
    let mut cadence = prepared_cadence();
    assert!(cadence.force_full(&cadence_clock(100, 1).borrowed()));
    assert!(!cadence.force_full(&cadence_clock(101, 1).borrowed()));
    assert!(!cadence.force_full(&cadence_clock(102, 1).borrowed()));
    assert!(cadence.force_full(&cadence_clock(103, 2).borrowed()));
    assert!(cadence.force_full(&cadence_clock(500, 2).borrowed()));
    for hour in 501..=500 + 2 * 720 {
        assert!(
            !cadence.force_full(&cadence_clock(hour, 2).borrowed()),
            "hour {hour}"
        );
    }
    let mut fresh = prepared_cadence();
    assert!(fresh.force_full(&cadence_clock(10, 1).borrowed()));
    let mut changed = cadence_clock(11, 1);
    changed.campaign_id.bytes[0] ^= 1;
    assert!(fresh.force_full(&changed.borrowed()));
}

#[test]
fn periodic_keyframe_keeps_observation_continuous_but_load_gap_and_campaign_do_not() {
    let mut cadence = prepared_cadence();
    assert!(!cadence.continuous(&cadence_clock(100, 1).borrowed()));
    cadence.force_full(&cadence_clock(100, 1).borrowed());
    for hour in 101..=820 {
        let clock = cadence_clock(hour, 1);
        assert!(cadence.continuous(&clock.borrowed()));
        assert!(!cadence.force_full(&clock.borrowed()));
    }
    assert!(!cadence.continuous(&cadence_clock(822, 1).borrowed()));
    assert!(!cadence.continuous(&cadence_clock(821, 2).borrowed()));
    let mut changed = cadence_clock(821, 1);
    changed.campaign_id.bytes[0] ^= 1;
    assert!(!cadence.continuous(&changed.borrowed()));
}

#[test]
fn table_retry_preserves_admitted_politics_mutations() {
    use collector_politics::politics_changes::{
        self as politics, Event, LaneCursor, StagingFixture,
    };
    let _serial = politics::staging_test();
    let memory = engine_native_memory::memory::SliceMemory {
        base: 0,
        bytes: &[],
    };
    let fixture = StagingFixture::new(1, 1);
    fixture.observe(
        Event {
            country: 5_000,
            before: 100,
            after: 73,
            ..Default::default()
        },
        &memory,
    );
    let mut cursors = vec![LaneCursor::default()];
    // SAFETY: `fixture` stays alive and unmoved on the stack through `handoff.drain` below.
    let handoff = unsafe { fixture.handoff(&mut cursors) }.unwrap();
    // SAFETY: The caller owns the isolated fixture state required by this constructor.
    let shared = unsafe { Shared::new(0, 0, 1) };
    let mut cadence = prepared_cadence();
    cadence.force_full(&cadence_clock(61320026, 1).borrowed());
    // SAFETY: The spool requests recovery after unpublished output in the current session.
    unsafe { shared.request_retry_full() };
    let clock = cadence_clock(61320027, 1);
    let continuous = cadence.continuous(&clock.borrowed());
    let recovery = shared.force_next.swap(false, Ordering::AcqRel);
    let refresh = shared.refresh_next.swap(false, Ordering::AcqRel);
    assert!(cadence.force_full(&clock.borrowed()) | recovery | refresh);
    if !continuous || recovery {
        // SAFETY: Test owns its isolated politics fixture and exercises recovery invalidation.
        unsafe { politics::invalidate() };
    }
    let mut events = [Event::default()];
    let mut bytes = [0; 128];
    // SAFETY: `fixture` is still alive and `cursors` came from `fixture.handoff` above.
    let drained = unsafe { handoff.drain(&cursors, &mut events, &mut bytes) }.unwrap();
    assert_eq!(drained.copied, 1);
    assert_eq!(
        (events[0].country, events[0].before, events[0].after),
        (5_000, 100, 73)
    );
    assert!(!shared.force_next.load(Ordering::Acquire));
    assert!(!shared.refresh_next.load(Ordering::Acquire));
}

#[test]
fn wars_typed_walk_preserves_primary_native_rows() {
    use collector_states::wars_test_kit as kit;
    let bytes = kit::fixture();
    let memory = kit::memory(&bytes);
    let split = kit::direct(&memory, 64);
    assert_eq!(split.owned_outcome, Outcome::Rows { len: 2 });
    assert_eq!(split.owned[0].first_country, 1);
    assert_eq!(split.owned[0].second_country, 2);
    assert_eq!(split.owned[0].start_hour, i32::MIN);
    assert_eq!(split.owned[0].first_casualties, i64::MAX);
    assert_eq!(split.owned[1].first_country, 3);
    assert_eq!(split.owned[1].second_country, 1);
    assert_eq!(split.owned[1].first_casualties, 11);
}

#[test]
fn divisions_split_copy_matches_direct_walk() {
    use super::divisions_test_kit as kit;
    let bytes = kit::fixture();
    let memory = kit::memory(&bytes);
    let direct = kit::direct(&memory, [64; 6]);
    let (split, report, _) =
    // SAFETY: This isolated fixture owns its Divisions read accounting.
    unsafe { kit::split(&memory, [64; 6]) };
    assert!(report.raw_ok);
    kit::assert_matches_direct(&split, &direct);
    assert_eq!(split.divisions_outcome, Outcome::Rows { len: 3 });
    assert_eq!(split.divisions[0].id, 101);
    assert_eq!(split.divisions[0].province, 1);
    assert_eq!(split.divisions[0].hit_points, 100_000);
    assert_eq!(split.divisions[1].province, 0);
    assert_eq!(split.divisions[2].template, 0);
    assert_eq!(split.equipment_outcome, Outcome::Rows { len: 3 });
    assert_eq!(split.equipment[1].amount_raw, -50);
    assert_eq!(split.groups_outcome, Outcome::Rows { len: 3 });
    assert_eq!(split.groups[0].priority, 3);
    assert_eq!(split.requests_outcome, Outcome::Rows { len: 2 });
    assert_eq!(split.deliveries_outcome, Outcome::Rows { len: 1 });
    assert_eq!(split.deliveries[0].progress_raw, Some(300));
    assert_eq!(split.produced_outcome, Outcome::Rows { len: 1 });
    assert_eq!(split.produced[0].amount_raw, 9);
}

fn divisions_presentation_memory() -> impl engine_native_memory::Memory {
    use super::divisions_test_kit as kit;
    use engine_native_parts::csub_unit_definition as stats;
    struct Memory(Vec<u8>);
    impl engine_native_memory::Memory for Memory {
        fn copy(&self, address: usize, output: &mut [u8]) -> bool {
            if address == carmy::COUNTER_ATTRITION_THRESHOLD_RVA.0 && output.len() == 8 {
                output.copy_from_slice(&500_i64.to_le_bytes());
                return true;
            }
            kit::memory(&self.0).copy(address, output)
        }
    }
    let mut bytes = kit::fixture();
    let stats = 0x65000_usize;
    bytes[stats..stats + 8].copy_from_slice(&(stats::VTABLE_RVA.0 as u64).to_le_bytes());
    bytes[stats + stats::MAXIMUM_STRENGTH..stats + stats::MAXIMUM_STRENGTH + 8]
        .copy_from_slice(&500_000_i64.to_le_bytes());
    bytes[stats + stats::MAXIMUM_ORGANISATION..stats + stats::MAXIMUM_ORGANISATION + 8]
        .copy_from_slice(&700_000_i64.to_le_bytes());
    for army in [kit::A1, kit::A2, kit::A3] {
        bytes[army + cunit::STAT_BLOCK..army + cunit::STAT_BLOCK + 8]
            .copy_from_slice(&(stats as u64).to_le_bytes());
        let acclimatization = army + carmy::ACCLIMATIZATION;
        bytes[acclimatization..acclimatization + 8].copy_from_slice(
            &(engine_native_parts::acclimatization_data::VTABLE_RVA.0 as u64).to_le_bytes(),
        );
    }
    Memory(bytes)
}

#[test]
fn divisions_owned_success_supplies_both_live_companions_before_decode_without_erasing_them() {
    use super::divisions_test_kit as kit;
    use replay_data::{rows::TableId, rows::TableRows};
    use replay_frame::frame::TableView;
    let memory = divisions_presentation_memory();
    let ctx = DivisionsCopyContext {
        base: kit::BASE,
        game_state: kit::GAME_STATE,
        ..Default::default()
    };
    let mut first = DivisionsJob::new();
    let report =
    // SAFETY: The isolated fixture owns the Divisions read accounting for this copy.
    unsafe { copy_divisions_refresh(&memory, ctx, &mut first) };
    assert!(report.raw_ok);
    assert_eq!(first.source_outcome(), Outcome::Rows { len: 3 });
    let (first_sources, _) = first.census.sources();
    assert_eq!(first_sources[0].division, 101);
    assert_eq!(first_sources[0].template, 0x3455_0000_0034);
    assert_eq!(first_sources[0].country, 1);
    let mut frame =
    // SAFETY: The caller owns the session or isolated fixture state required by this constructor.
    unsafe { Captured::new() };
    first.supply_sources(&mut frame.extended, None);
    frame
        .extended
        .install_unit_inputs(first.census.unit_inputs().cloned());
    frame.extended.set_divisions_raw_mode(true);
    let ticks = frame
        .extended
        .capture(&TestMemory::new(&memory), 0, kit::GAME_STATE, 0, false);
    for table in [TableId::DivisionMovement, TableId::DivisionStatus] {
        assert!(ticks[table.index()] > 0);
        assert_eq!(
            frame.extended.outcomes()[table.index()],
            Outcome::Rows { len: 3 }
        );
    }
    frame.extended.release_unit_inputs();
    frame.extended.decode_division_presentation_inputs();
    let before = frame.extended.test_division_presentation_tables();
    let [
        TableView::Complete(TableRows::DivisionMovement(movement)),
        TableView::Complete(TableRows::DivisionStatus(status)),
        ..,
    ] = &before
    else {
        panic!("complete presentation tables");
    };
    assert_eq!(
        movement.iter().map(|r| r.division).collect::<Vec<_>>(),
        [101, 102, 103]
    );
    assert_eq!(
        status.iter().map(|r| r.division).collect::<Vec<_>>(),
        [101, 102, 103]
    );
    frame.extended.set_divisions_raw_mode(true);
    decode_divisions_payload(&mut frame, 0, &mut first, &mut [0; 6]);
    assert_eq!(frame.divisions_result, Outcome::Rows { len: 3 });
    assert_eq!(
        frame
            .extended
            .test_division_detail()
            .division_equipment
            .outcome,
        Outcome::Rows { len: 3 }
    );
    assert_eq!(frame.extended.test_division_presentation_tables(), before);
}

#[test]
fn divisions_copied_sources_distinguish_semantic_faults_and_empty_census() {
    use super::divisions_test_kit as kit;
    let ctx = DivisionsCopyContext {
        base: 0,
        game_state: kit::GAME_STATE,
        ..Default::default()
    };
    for fault in [
        kit::A2,
        kit::A2 + carmy::STANDARD_TEMPLATE,
        0x41000,
        0x41008,
    ] {
        let mut bytes = kit::fixture();
        bytes[fault..fault + 8].fill(0xff);
        let mut first = DivisionsJob::new();
        let report =
        // SAFETY: The isolated fixture owns the Divisions read accounting for this copy.
        unsafe { copy_divisions_refresh(&kit::memory(&bytes), ctx, &mut first) };
        assert!(report.raw_ok);
        assert!(matches!(
            first.source_outcome(),
            Outcome::Unavailable { .. }
        ));
    }
    let mut bytes = kit::fixture();
    for address in [kit::CTAB + 8, kit::CTAB + 16, kit::CTAB + 24] {
        bytes[address..address + 8].fill(0);
    }
    let mut first = DivisionsJob::new();
    let report =
    // SAFETY: The isolated fixture owns the Divisions read accounting for this copy.
    unsafe { copy_divisions_refresh(&kit::memory(&bytes), ctx, &mut first) };
    assert!(report.raw_ok);
    assert!(matches!(
        first.source_outcome(),
        Outcome::Unavailable { .. }
    ));
    assert_eq!(first.census.census_outcome(), Outcome::Rows { len: 0 });
    let mut bytes = kit::fixture();
    for country in [kit::C0, kit::C1] {
        bytes[country + ccountry::DIVISIONS..country + ccountry::DIVISIONS + 16].fill(0);
    }
    // SAFETY: The isolated fixture owns the Divisions read accounting for this copy.
    unsafe { copy_divisions_refresh(&kit::memory(&bytes), ctx, &mut first) };
    assert_eq!(first.source_outcome(), Outcome::Rows { len: 0 });
    assert!(first.census.sources().0.is_empty());
}

#[test]
fn divisions_owned_batch_does_not_retry_a_failed_field_into_success() {
    use super::divisions_test_kit as kit;
    struct OnceFault<'a> {
        bytes: &'a [u8],
        pending: std::cell::Cell<bool>,
    }
    impl engine_native_memory::Memory for OnceFault<'_> {
        fn copy(&self, address: usize, output: &mut [u8]) -> bool {
            let fault = kit::A1 + carmy::STRENGTH;
            if address <= fault
                && address.saturating_add(output.len()) > fault
                && self.pending.replace(false)
            {
                return false;
            }
            kit::memory(self.bytes).copy(address, output)
        }
    }
    let bytes = kit::fixture();
    let memory = OnceFault {
        bytes: &bytes,
        pending: std::cell::Cell::new(true),
    };
    let direct = kit::direct(&memory, [64; 6]);
    assert_eq!(
        direct.divisions_outcome,
        Outcome::Unavailable {
            reason: "division hit points unreadable"
        }
    );
    memory.pending.set(true);
    let mut census = collector_divisions::division_census::Census::new();
    census.capture(&memory, kit::BASE, kit::GAME_STATE);
    assert_eq!(census.rows().1, direct.divisions_outcome);
}

fn run_naval_observer_test_in_child(test: &str) -> bool {
    const CHILD: &str = "BATTLEPLAN_NAVAL_ACQUISITION_TEST";
    if std::env::var_os(CHILD).is_some() {
        return false;
    }
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env(CHILD, "1")
        .status()
        .unwrap();
    assert!(status.success());
    true
}

#[test]
fn no_frame_acquisition_marks_naval_sources_unavailable_before_reuse() {
    use collector_naval_results::{
        naval_result_sources as sources,
        naval_result_sources::{Entry, tests::Observation},
    };
    if run_naval_observer_test_in_child(
        "sampling::tests::no_frame_acquisition_marks_naval_sources_unavailable_before_reuse",
    ) {
        return;
    }
    let _observation = Observation::new();
    sources::tests::setup(1, 0);
    sources::boundary(Some(clock(40, 7).with_campaign_id(0)));
    sources::boundary(Some(clock(41, 7).with_campaign_id(0)));
    let shared =
    // SAFETY: The caller owns the session or isolated fixture state required by this constructor.
    unsafe { Shared::new(0, 0, 1) };
    shared.roster_ready.store(true, Ordering::Release);
    let index = None;
    unsafe {
        acquire(
            &shared,
            Dispatch {
                world_generation: collector_lifetime::world_lifetime::generation(),
                campaign_epoch: 1,
                index,
                entry: Some(clock(41, 7).borrowed()),
                entry_ticks: 0,
                dispatched: 0,
                phases: HourPhases::default(),
                full: false,
            },
        );
    }
    let mut entries = vec![Entry::default(); 1];
    assert_eq!(
        sources::drain(&mut entries).unwrap_err(),
        "naval result sources lost observation; interval unavailable"
    );
    let held =
    // SAFETY: This fixture owns its frame and worker state and runs without a live attachment.
    unsafe { shared.take_frame(&mut 0) }.unwrap();
    sources::boundary(Some(clock(42, 7).with_campaign_id(0)));
    assert_eq!(
        sources::drain(&mut entries).unwrap_err(),
        "naval result sources recovery interval is partial"
    );
    sources::boundary(Some(clock(43, 7).with_campaign_id(0)));
    assert_eq!(sources::drain(&mut entries).unwrap(), 0);
    assert_eq!(shared.dropped.load(Ordering::Relaxed), 1);
    let losses = unsafe { &*shared.pending.get() };
    let run = losses.iter().next().unwrap();
    assert_eq!((run.first_hour, run.last_hour, run.count), (41, 41, 1));
    // SAFETY: This fixture owns its frame and worker state and runs without a live attachment.
    unsafe { shared.recycle_frame(held) };
}

struct CampaignClockMemory {
    bytes: Vec<u8>,
}
impl engine_native_memory::Memory for CampaignClockMemory {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        if address == cgame_state::SINGLETON_RVA.0 && output.len() == 8 {
            output.copy_from_slice(&0x1000_u64.to_le_bytes());
            true
        } else if address == cgame_state::PLAY_SESSION_STARTED_AT_RVA.0 && output.len() == 8 {
            output.copy_from_slice(&7_i64.to_le_bytes());
            true
        } else {
            engine_native_memory::memory::SliceMemory {
                base: 0x1000,
                bytes: &self.bytes,
            }
            .copy(address, output)
        }
    }
}
fn campaign_clock_memory(len: usize) -> CampaignClockMemory {
    let mut bytes = vec![0; 0x2001 + len];
    bytes[cgame_state::CURRENT_HOUR..cgame_state::CURRENT_HOUR + 4]
        .copy_from_slice(&42_i32.to_le_bytes());
    let campaign = cgame_state::CAMPAIGN_ID;
    let payload = if len <= 15 { campaign } else { 0x2000 };
    bytes[payload..payload + len].fill(b'a');
    if len > 15 {
        bytes[campaign..campaign + 8].copy_from_slice(&0x3000_u64.to_le_bytes());
    }
    bytes[campaign + 16..campaign + 24].copy_from_slice(&(len as u64).to_le_bytes());
    bytes[campaign + 24..campaign + 32].copy_from_slice(&(len.max(15) as u64).to_le_bytes());
    CampaignClockMemory { bytes }
}
fn campaign_shared() -> Shared {
    // SAFETY: This is unpublished attach or isolated fixture state, with no competing observer
    // boundary or detach.
    unsafe { Shared::with_fixture_sizing(0, 0, 1, &crate::country_scale::Sizing::for_slots(0), 0) }.unwrap()
}

#[test]
fn an_hour_needing_a_longer_clock_never_waits_for_the_spool_s_clock_preparation() {
    use std::sync::mpsc;
    let short = campaign_clock_memory(1);
    let long = Arc::new(campaign_clock_memory(5_001));
    let mut shared = campaign_shared();
    // SAFETY: This fixture owns its frame and worker state and runs without a live attachment.
    unsafe { shared.prepare_clock_capture(&short) };
    let (holding, held) = mpsc::channel::<()>();
    let (release, released) = mpsc::channel::<()>();
    let released = Mutex::new(released);
    let installed = shared.clock_frame_seam.set(Box::new(move || {
        let _ = holding.send(());
        let _ = released
            .lock()
            .unwrap()
            .recv_timeout(collector_test_support::TEST_HANG_GUARD);
    }));
    assert!(installed.is_ok());
    let shared = Arc::new(shared);
    let watching = Arc::clone(&shared);
    collector_test_support::watched(
        move || format!("{:?}", watching.frames.gauge()),
        move |steps| {
            let release = release;
            let spool = {
                let (shared, long) = (Arc::clone(&shared), Arc::clone(&long));
                collector_test_support::spawn_ending(move ||
                // SAFETY: This fixture owns its frame and worker state and runs without a live
                // attachment.
                unsafe { shared.prepare_frame_clocks(&*long) })
            };
            steps.at("waiting for the spool's clock preparation to hold a frame");
            held.recv_timeout(collector_test_support::TEST_HANG_GUARD)
                .unwrap_or_else(|_| panic!("the spool's clock preparation never held a frame"));
            let hour = {
                let (shared, long) = (Arc::clone(&shared), Arc::clone(&long));
                collector_test_support::spawn_ending(move || {
                    let capture = unsafe { shared.prepared_clock_capture(&*long) };
                    let index =
                    // SAFETY: This fixture owns its frame and worker state and runs without a live
                    // attachment.
                    unsafe { shared.take_frame(&mut 0) };
                    let read = capture.read(&*long, 0);
                    match (index, read) {
                        (Some(index), Ok((entry, epoch))) => {
                            let frame =
                                unsafe { &mut *shared.frames[index].load(Ordering::Acquire) };
                            frame.set_clock(Some(entry));
                            let clock = frame.clock.as_ref().unwrap();
                            Ok((
                                index,
                                clock.hour,
                                clock.campaign_id.as_bytes().to_vec(),
                                epoch,
                            ))
                        }
                        (index, read) => Err(format!("frame {index:?}, read {:?}", read.err())),
                    }
                })
            };
            steps.at("the hour, while the spool's preparation is held");
            let (index, hour, campaign_id, epoch) = hour
                .end(|| "the hour, waiting for the spool's clock preparation,".into())
                .unwrap_or_else(|failure| panic!("the hour's clock failed: {failure}"));
            assert!(
                !spool.is_finished(),
                "the spool's preparation ended before the hour did"
            );
            drop(release);
            steps.at("the spool's preparation, released");
            spool.end(|| "the spool's clock preparation, released,".into());
            assert_eq!((hour, epoch), (42, 1));
            assert_eq!(campaign_id, vec![b'a'; 5_001]);
            // SAFETY: This fixture owns its frame and worker state and runs without a live
            // attachment.
            unsafe { shared.recycle_frame(index) };
        },
    );
}

#[test]
fn callback_priority_raises_the_acquisition_and_restores_the_game_priority() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_NORMAL, THREAD_PRIORITY_TIME_CRITICAL,
    };
    let current = || unsafe { GetThreadPriority(GetCurrentThread()) };
    let set = |priority| {
        assert_ne!(
            unsafe { SetThreadPriority(GetCurrentThread(), priority) },
            0
        );
    };
    for game in [THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_NORMAL] {
        set(game);
        {
            let _raised = CallbackPriority::raise();
            assert_eq!(current(), THREAD_PRIORITY_HIGHEST);
        }
        assert_eq!(current(), game);
    }
    for game in [THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_TIME_CRITICAL] {
        set(game);
        {
            let raised = CallbackPriority::raise();
            assert!(raised.0.is_none());
            assert_eq!(current(), game);
        }
        assert_eq!(current(), game);
    }
    set(THREAD_PRIORITY_NORMAL);
    let result = std::panic::catch_unwind(|| {
        let _raised = CallbackPriority::raise();
        panic!("fixture acquisition panic");
    });
    assert!(result.is_err());
    assert_eq!(current(), THREAD_PRIORITY_NORMAL);
}

#[test]
fn a_parked_spool_wakes_on_a_ready_buffer_without_waiting_for_its_deadline() {
    use std::sync::mpsc;
    for wake_before_park in [false, true] {
        let shared = Arc::new(
            // SAFETY: The caller owns the session or isolated fixture state required by this
            // constructor.
            unsafe { Shared::new(0, 0, 1) },
        );
        shared.wake_spool();
        let (admitted_tx, admitted) = mpsc::channel();
        let release = Arc::new(std::sync::Barrier::new(2));
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let spool = {
            let shared = Arc::clone(&shared);
            let release = Arc::clone(&release);
            let cancel = Arc::clone(&cancel);
            collector_test_support::spawn_ending(move || {
                shared.spool_waker.set(std::thread::current()).unwrap();
                while shared.frames.ready_is_empty() && !cancel.load(Ordering::Acquire) {
                    admitted_tx.send(()).unwrap();
                    if wake_before_park {
                        release.wait();
                    }
                    std::thread::park();
                }
            })
        };
        admitted.recv().unwrap();
        crate::decode::hand_ready(&shared, 1, 1);
        if wake_before_park {
            release.wait();
        }
        if spool
            .done
            .recv_timeout(collector_test_support::TEST_HANG_GUARD)
            .is_err()
        {
            let finished = spool.is_finished();
            cancel.store(true, Ordering::Release);
            spool.thread().unpark();
            let joined = spool.thread.join();
            if let Err(panic) = joined {
                std::panic::resume_unwind(panic);
            }
            assert!(
                finished,
                "the ready handoff did not wake the spool (woken before park: {wake_before_park})"
            );
        } else {
            spool.thread.join().unwrap();
        }
    }
}

#[test]
fn buffer_return_runs_on_a_small_stack() {
    const SMALL_STACK: usize = 256 * 1024;
    const _: () = assert!(SMALL_STACK * 32 <= collector_workers::priority::BACKGROUND_STACK_BYTES);
    let shared = std::sync::Arc::new(campaign_shared());
    let held: Vec<_> = (0..=BUFFERS)
        .map(|_|
        // SAFETY: This fixture owns its frame and worker state and runs without a live
        // attachment.
        unsafe { shared.take_frame(&mut 0) }.unwrap())
        .collect();
    let worker = std::sync::Arc::clone(&shared);
    let returned = std::thread::Builder::new()
        .stack_size(SMALL_STACK)
        .spawn(move || {
            for index in held {
                // SAFETY: This fixture owns its frame and worker state and runs without a live
                // attachment.
                unsafe { worker.recycle_frame_prepared(index) };
            }
            let reused =
            // SAFETY: This fixture owns its frame and worker state and runs without a live
            // attachment.
            unsafe { worker.take_frame(&mut 0) }.unwrap();
            // SAFETY: This fixture owns its frame and worker state and runs without a live
            // attachment.
            unsafe { worker.recycle_frame_prepared(reused) };
            worker.frames.len()
        })
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(returned, BUFFERS + 1, "the surplus frame waits for its idle streak");
}
