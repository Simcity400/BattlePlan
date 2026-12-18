use super::*;
use engine_native::{
    ccountry,
    cgame_state,
    crelation::{self, status as crelation_status},
    cwar_relation,
};
use std::collections::BTreeMap;

struct NoReads;
impl Memory for NoReads {
    fn copy(&self, _: usize, _: &mut [u8]) -> bool {
        panic!("owned event publication must not reread native operands")
    }
}

fn operands(hour: i32, actor: u32) -> native::Operands {
    native::Operands {
        source: native::Source::Annex,
        hour,
        actor: native::CountryIdentity {
            reference: actor + 1,
            id: actor,
            instance: 44,
        },
        target: native::CountryIdentity {
            reference: 0,
            id: 0,
            instance: 11,
        },
    }
}

fn boundary(generation: u64, hour: i32) -> OwnerBoundary {
    OwnerBoundary {
        generation,
        read_hour: hour,
        coverage: EventFeedCoverage::Complete,
        failure: None,
    }
}

fn pack(store: &mut Store, boundary: OwnerBoundary) -> Prepared {
    let mut snapshot = Snapshot::new(store.capacity());
    store.snapshot(&mut snapshot, boundary).unwrap();
    snapshot.prepare_pack().unwrap()
}

fn ready(capacity: usize) -> Store {
    let mut store = Store::new(None).unwrap();
    store.prepare_capacity(capacity).unwrap();
    let first = pack(&mut store, boundary(7, 0));
    assert_eq!(first.row().coverage, EventFeedCoverage::Partial);
    store.acknowledged(first.publication());
    store
}

fn script_fact(frame: usize, scope: usize, option: Option<i32>) -> ScriptFact {
    let mut header = [0; 32];
    header[..11].copy_from_slice(b"synthetic.1");
    header[16..24].copy_from_slice(&11_u64.to_le_bytes());
    header[24..32].copy_from_slice(&15_u64.to_le_bytes());
    ScriptFact {
        source: if option.is_some() {
            EventFeedSource::EventOption
        } else {
            EventFeedSource::ScriptEvent
        },
        actor: operands(0, 1).actor,
        target: operands(0, 2).actor,
        token: engine_native_memory::msvc_string::Descriptor::from_header(&NoReads, 0, header).unwrap(),
        scope: Some(scope),
        dispatch_frame: frame,
        dispatch_definition: 123,
        cause: Default::default(),
        script: EventFeedScript {
            native_event: Some(replay_data::event_feed_rows::EventFeedEventIdentity {
                kind: 99,
                id: 123,
            }),
            option,
            ..Default::default()
        },
    }
}

fn script_image() -> WarImage {
    let mut image = WarImage::default();
    let scope = 0x80000;
    image.bytes(scope, &[0; engine_events::cevent_scope::SIZE]);
    image.q(scope, BASE + engine_events::cevent_scope::VTABLE_RVA.0);
    for offset in [
        engine_events::cevent_scope::ROOT,
        engine_events::cevent_scope::FROM,
        engine_events::cevent_scope::PREV,
    ] {
        image.q(scope + offset, scope);
    }
    image
}

#[test]
fn script_reentrant_instances_and_options_share_receipts_without_losing_repeats() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut store = ready(8);
    store.prepare_scripts(128, 8, 1).unwrap();
    let image = script_image();
    store
        .script_known(&image, BASE, 7, 1, script_fact(100, 0x80000, None))
        .unwrap();
    store
        .script_known(&image, BASE, 7, 1, script_fact(200, 0x80000, None))
        .unwrap();
    store.registered_instance(7, 0x80000, 123, 91);
    store.script_instance(7, 100, 90);
    store
        .script_known(&image, BASE, 7, 1, script_fact(0, 0x80000, Some(-1)))
        .unwrap();
    let mut snapshot = Snapshot::new(0);
    store
        .snapshot(&mut snapshot, boundary(7, 2))
        .unwrap();
    let first = snapshot.prepare_pack().unwrap();
    let row = first.row();
    assert_eq!(row.events.len(), 3);
    assert_eq!(row.events[0].script.unwrap().instance, Some(90));
    assert_eq!(row.events[1].script.unwrap().instance, Some(91));
    assert_eq!(row.events[2].script.unwrap().option, Some(-1));
    assert_eq!(row.script_scopes.len(), 3);
    assert!(
        row.script_scopes
            .iter()
            .all(|scope| scope.bindings == [0; 3])
    );
    assert_eq!(row.counts.unwrap().settled, 3);
    assert_eq!(store.tokens_used, 33);
    assert_eq!(row.script_tokens, b"synthetic.1");
    assert!(row.events.iter().all(|event| {
        let script = event.script.unwrap();
        (script.token_start, script.token_len) == (0, 11)
    }));
    store.acknowledged(first.publication());
    store
        .snapshot(&mut snapshot, boundary(7, 3))
        .unwrap();
    assert!(snapshot.prepare_pack().unwrap().row().events.is_empty());
    assert_eq!(store.tokens_used, 0);
    assert_eq!(store.scopes_used, 0);
    store
        .script_known(&image, BASE, 7, 3, script_fact(300, 0x80000, None))
        .unwrap();
    assert_eq!(first.row().events[2].script.unwrap().option, Some(-1));
    assert_eq!(first.row().script_scopes[0].country, 0);
}

#[test]
fn script_scopes_record_the_native_country_and_names_each_reference_resolved_to() {
    let _globals = crate::event_feed_observer::test_globals();
    use engine_events::cevent_scope::{COUNTRY_TAG, FROM, PREV, ROOT, SIZE, VTABLE_RVA};
    crate::country_input_changes::observe_names();
    let mut store = ready(4);
    store.prepare_scripts(64, 6, 2).unwrap();
    let mut image = WarImage::new();
    for (offset, text) in [
        (ccountry::NAME, "Reich"),
        (ccountry::DEFINITE_NAME, "the Reich"),
        (ccountry::ADJECTIVE, "German"),
    ] {
        image.bytes(ACTOR + offset, &[0; 32]);
        image.bytes(ACTOR + offset, text.as_bytes());
        image.q(ACTOR + offset + 16, text.len());
        image.q(ACTOR + offset + 24, 15);
    }
    let (this, from) = (0x80000, 0x81000);
    for (scope, country, links) in [(this, 3, [this, from, this]), (from, 1, [from; 3])] {
        image.bytes(scope, &[0; SIZE]);
        image.q(scope, BASE + VTABLE_RVA.0);
        image.d(scope + COUNTRY_TAG, country);
        for (offset, link) in [ROOT, FROM, PREV].into_iter().zip(links) {
            image.q(scope + offset, link);
        }
    }
    store
        .script_known(&image, BASE, 7, 1, script_fact(100, this, None))
        .unwrap();
    image.d(this + COUNTRY_TAG, 9);
    store
        .script_known(&image, BASE, 7, 1, script_fact(200, this, None))
        .unwrap();
    image.d(this + COUNTRY_TAG, 1);
    let rebuild = crate::country_input_changes::rebuilding_name();
    store
        .script_known(&image, BASE, 7, 1, script_fact(300, this, None))
        .unwrap();
    drop(rebuild);
    let mut snapshot = Snapshot::new(0);
    store
        .snapshot(&mut snapshot, boundary(7, 2))
        .unwrap();
    let packed = snapshot.prepare_pack().unwrap();
    let names = |scope: &EventFeedScope| {
        scope
            .country_names
            .map(|texts| texts.map(|text| String::from_utf8(text.as_bytes().to_vec()).unwrap()))
    };
    let reich = Some(["Reich", "the Reich", "German"].map(String::from));
    assert_eq!(
        packed
            .row()
            .script_scopes
            .iter()
            .map(|scope| (scope.country, scope.country_id, names(scope)))
            .collect::<Vec<_>>(),
        [
            (3, Some(2), None),
            (1, Some(1), reich.clone()),
            (9, None, None),
            (1, Some(1), reich),
            (1, Some(1), None),
            (1, Some(1), None)
        ]
    );
    assert!(
        packed
            .row()
            .script_scopes
            .iter()
            .all(|scope| scope.country_attempted)
    );
}

#[test]
fn script_delayed_baseline_reads_only_first_seen_census_owners_and_carries_empty() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut store = ready(8);
    store.prepare_delayed(5001).unwrap();
    store.registry_state = Some(GAME);
    let country = engine_native_memory::country_identity::Country {
        pointer: 0x80000,
        canonical_slot: 4999,
        id: 5000,
    };
    let mut image = WarImage::default();
    image.bytes(
        country.pointer + engine_native::ccountry::DELAYED_EVENTS,
        &[0; 16],
    );
    image.d(
        country.pointer + engine_native::ccountry::SURRENDER_TARGET,
        88,
    );
    store.recover_delayed(&image, BASE, 7, GAME, 1, country);
    store.recover_delayed(&NoReads, BASE, 7, GAME, 1, country);
    let mut snapshot = Snapshot::new(8);
    store
        .snapshot(&mut snapshot, boundary(7, 2))
        .unwrap();
    let pack = snapshot.prepare_pack().unwrap();
    assert_eq!(pack.row().events.len(), 1);
    assert_eq!(
        pack.row().events[0].script.unwrap().change,
        Some(replay_data::event_feed_rows::EventFeedScriptChange::DelayedEmpty)
    );
    assert_eq!(pack.row().events[0].target.instance, 88);
}

#[test]
fn a_refused_interval_baselines_the_registry_at_its_own_boundary_for_the_next_row() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut store = ready(8);
    store.reject("synthetic pre-observation refusal");
    let mut image = WarImage::new();
    image.bytes(GAME + cgame_state::PENDING_EVENTS, &[0; 16]);
    image.bytes(GAME + cgame_state::FIRED_EVENTS, &[0; 16]);
    image.d(GAME + cgame_state::CURRENT_HOUR, 1);
    let mut snapshot = Snapshot::new(8);
    store
        .snapshot_with_registry(&mut snapshot, boundary(7, 1), &image, BASE)
        .unwrap();
    let refused = snapshot.prepare_pack().unwrap();
    assert_eq!(refused.row().coverage, EventFeedCoverage::Unavailable);
    assert!(refused.row().events.is_empty());
    let mut state = replay_data::event_feed_rows::ScriptEventState::default();
    state.observe(refused.row()).unwrap();

    store
        .snapshot_with_registry(&mut snapshot, boundary(7, 2), &NoReads, BASE)
        .unwrap();
    let next = snapshot.prepare_pack().unwrap();
    assert_eq!(next.row().coverage, EventFeedCoverage::Complete);
    state.observe(next.row()).unwrap();
    assert!(state.pending().unwrap().is_empty());
    assert!(state.fired().unwrap().is_empty());

    store
        .snapshot_with_registry(&mut snapshot, boundary(7, 3), &NoReads, BASE)
        .unwrap();
    assert!(snapshot.events.is_empty());
}

fn retained_registry_image(hour: i32) -> WarImage {
    let mut image = WarImage::new();
    image.0.extend(script_image().0);
    image.d(GAME + cgame_state::CURRENT_HOUR, hour as u32);
    let definition = 0x90000;
    image.q(definition, BASE + engine_decisions::cevent::VTABLE_RVA.0);
    image.d(definition + engine_decisions::cevent::REFERENCE, 99);
    image.d(definition + engine_decisions::cevent::REFERENCE + 4, 123);
    let mut token = [0; 32];
    token[..11].copy_from_slice(b"synthetic.1");
    token[16..24].copy_from_slice(&11_u64.to_le_bytes());
    token[24..32].copy_from_slice(&15_u64.to_le_bytes());
    image.bytes(definition + engine_decisions::cevent::TOKEN, &token);
    let pending = 0xa0000;
    image.array(GAME + cgame_state::PENDING_EVENTS, pending, 1);
    image.bytes(
        pending,
        &[0; engine_events::script_event_registry::PENDING_STRIDE],
    );
    image.d(pending, 11);
    image.q(
        pending + engine_events::script_event_registry::PENDING_DEFINITION,
        definition,
    );
    image.q(
        pending + engine_events::script_event_registry::PENDING_SCOPE,
        0x80000,
    );
    image.d(
        pending + engine_events::script_event_registry::PENDING_ORIGINATOR,
        1,
    );
    image.d(
        pending + engine_events::script_event_registry::PENDING_DUE,
        40,
    );
    image.d(GAME + cgame_state::FIRED_EVENTS, 1);
    image.d(GAME + cgame_state::FIRED_EVENTS + 4, 1);
    image.q(GAME + cgame_state::FIRED_EVENTS + 8, 0xb0000);
    image.q(0xb0000, 0xb1000);
    image.q(0xb1000, definition);
    image.q(0xb1008, 0);
    image
}

#[test]
fn an_in_game_reload_is_complete_from_the_hour_after_its_join_without_waiting_for_receipts() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut store = ready(8);
    let mut snapshot = Snapshot::new(0);
    store
        .snapshot_with_registry(&mut snapshot, boundary(7, 1), &retained_registry_image(1), BASE)
        .unwrap();
    store.acknowledged(snapshot.publication());
    let played = acquire(&mut store, 2, 3);
    settle(&mut store, played);
    store
        .snapshot_with_registry(&mut snapshot, boundary(7, 2), &NoReads, BASE)
        .unwrap();
    let before_load = snapshot.prepare_pack().unwrap();
    assert_eq!(before_load.row().coverage, EventFeedCoverage::Complete);
    assert_eq!(before_load.row().events.len(), 1);
    let abandoned = acquire(&mut store, 3, 4);
    settle(&mut store, abandoned);
    store.invalidate("Event feed world observation unavailable");
    store.reject("Event feed world observation unavailable");

    let mut loaded = retained_registry_image(40);
    loaded.d(0xa0000, 55);
    store
        .prepare_boundary(boundary(8, 40), Some((&loaded, BASE)))
        .unwrap();
    let mut discontinuous = boundary(8, 40);
    discontinuous.coverage = EventFeedCoverage::Partial;
    store.seal(&mut snapshot, discontinuous).unwrap();
    let join = snapshot.prepare_pack().unwrap();
    assert_eq!(join.row().generation, 8);
    assert_eq!(join.row().coverage, EventFeedCoverage::Unavailable);
    assert!(join.row().events.is_empty());
    let mut branch = replay_data::event_feed_rows::ScriptEventState::default();
    branch.observe(join.row()).unwrap();

    let after = store
        .acquire(
            8,
            |sequence| event(sequence, 8, operands(41, 6), Default::default()),
            Some(Proof::Annex),
        )
        .unwrap();
    unsafe { store.normal_returned(after, 8, &NoReads, 0).unwrap() };
    store
        .snapshot_with_registry(&mut snapshot, boundary(8, 41), &NoReads, BASE)
        .unwrap();
    let next = snapshot.prepare_pack().unwrap();
    assert_eq!(next.row().coverage, EventFeedCoverage::Complete);
    assert_eq!(next.row().failure, None);
    assert!(next.row().events.iter().all(|event| event.generation == 8));
    assert_eq!(next.row().events.last().unwrap().actor.id, 6);
    branch.observe(next.row()).unwrap();
    assert_eq!(branch.pending().unwrap()[0].instance, 55);

    for receipt in [before_load, join, next] {
        store.acknowledged(receipt.publication());
    }
    store
        .snapshot_with_registry(&mut snapshot, boundary(8, 42), &NoReads, BASE)
        .unwrap();
    assert_eq!(
        snapshot.prepare_pack().unwrap().row().coverage,
        EventFeedCoverage::Complete
    );
}

#[test]
fn unsupported_registry_baseline_remains_refused_without_periodic_retries() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut store = ready(8);
    let mut image = retained_registry_image(1);
    image
        .0
        .remove(&(0x80000 + engine_events::cevent_scope::COUNTRY_TAG));
    let mut snapshot = Snapshot::new(0);
    store
        .snapshot_with_registry(&mut snapshot, boundary(7, 1), &image, BASE)
        .unwrap();
    let failed = snapshot.prepare_pack().unwrap();
    assert_eq!(failed.row().coverage, EventFeedCoverage::Unavailable);
    assert_eq!(
        failed.row().failure.as_deref(),
        Some(b"pending event scope country unreadable".as_slice())
    );
    assert_eq!(failed.row().counts.unwrap().rejected, 1);
    store.acknowledged(failed.publication());
    store
        .snapshot_with_registry(&mut snapshot, boundary(7, 2), &NoReads, BASE)
        .unwrap();
    let next = snapshot.prepare_pack().unwrap();
    let mut state = replay_data::event_feed_rows::ScriptEventState::default();
    state.observe(failed.row()).unwrap();
    state.observe(next.row()).unwrap();
    assert!(next.row().events.is_empty());
    assert!(state.pending().is_err());
    assert_eq!(next.row().counts.unwrap().rejected, 1);
}

#[test]
fn partial_boundary_stays_partial_and_reseeds_at_the_next_complete_boundary() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut store = Store::new(None).unwrap();
    let mut image = retained_registry_image(1);
    let mut snapshot = Snapshot::new(0);
    let mut state = replay_data::event_feed_rows::ScriptEventState::default();
    store
        .snapshot_with_registry(&mut snapshot, boundary(7, 1), &image, BASE)
        .unwrap();
    let first = snapshot.prepare_pack().unwrap();
    assert_eq!(first.row().coverage, EventFeedCoverage::Partial);
    state.observe(first.row()).unwrap();
    assert_eq!(state.pending().unwrap()[0].instance, 11);
    assert_eq!(state.fired().unwrap().len(), 1);
    store
        .snapshot_with_registry(&mut snapshot, boundary(7, 2), &NoReads, BASE)
        .unwrap();
    let quiet = snapshot.prepare_pack().unwrap();
    assert_eq!(quiet.row().coverage, EventFeedCoverage::Complete);
    assert!(quiet.row().events.is_empty());
    state.observe(quiet.row()).unwrap();

    let mut partial = boundary(7, 3);
    partial.coverage = EventFeedCoverage::Partial;
    store
        .snapshot_with_registry(&mut snapshot, partial, &NoReads, BASE)
        .unwrap();
    let refused = snapshot.prepare_pack().unwrap();
    assert_eq!(refused.row().coverage, EventFeedCoverage::Partial);
    assert!(refused.row().failure.is_none());
    assert_eq!(refused.row().counts.unwrap().rejected, 0);
    state.observe(refused.row()).unwrap();
    assert!(state.pending().is_err());
    assert!(state.fired().is_err());

    partial.read_hour = 4;
    store
        .snapshot_with_registry(&mut snapshot, partial, &NoReads, BASE)
        .unwrap();
    let still_partial = snapshot.prepare_pack().unwrap();
    state.observe(still_partial.row()).unwrap();
    assert_eq!(still_partial.row().coverage, EventFeedCoverage::Partial);
    assert!(still_partial.row().events.is_empty());

    image.d(GAME + cgame_state::CURRENT_HOUR, 5);
    image.d(0xa0000, 22);
    image.d(
        0xa0000 + engine_events::script_event_registry::PENDING_DUE,
        80,
    );
    store
        .snapshot_with_registry(&mut snapshot, boundary(7, 5), &image, BASE)
        .unwrap();
    let recovered = snapshot.prepare_pack().unwrap();
    state.observe(recovered.row()).unwrap();
    assert_eq!(state.pending().unwrap()[0].instance, 22);
    assert_eq!(state.pending().unwrap()[0].due_hour, 80);
    assert_eq!(state.fired().unwrap().len(), 1);
    assert_eq!(recovered.row().counts.unwrap().rejected, 0);
    store
        .snapshot_with_registry(&mut snapshot, boundary(7, 6), &NoReads, BASE)
        .unwrap();
    let quiet = snapshot.prepare_pack().unwrap();
    state.observe(quiet.row()).unwrap();
    assert_eq!(quiet.row().coverage, EventFeedCoverage::Complete);
    assert!(quiet.row().events.is_empty());
    assert_eq!(state.pending().unwrap()[0].instance, 22);
}

#[test]
fn a_failed_delayed_baseline_recovers_an_empty_queue_after_native_removal() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut image = owners_image(1);
    image.array(TARGET + ccountry::DELAYED_EVENTS, 0xc0000, 1);
    image.q(0xc0000, 0);
    let mut store = census_store(64);
    let mut state = replay_data::event_feed_rows::ScriptEventState::default();
    let refused = census_hour(&mut store, &image, 1, &CENSUS);
    assert_eq!(refusal_markers(refused.row()), (1, 0));
    state.observe(refused.row()).unwrap();
    assert!(state.delayed(TARGET_OWNER).is_err());
    store.acknowledged(refused.publication());
    assert!(crate::event_feed_observer::recovery_pending());
    let world = native::provenance::World::new(&image, BASE).unwrap();
    store
        .delayed_removed(&world, &image, BASE, 7, 0xc1000, Some((TARGET, 7)), false)
        .unwrap();
    image.array(TARGET + ccountry::DELAYED_EVENTS, 0, 0);
    image.d(GAME + cgame_state::CURRENT_HOUR, 2);
    let recovered = census_hour(&mut store, &image, 2, &CENSUS);
    assert_eq!(certifying_markers(recovered.row()), (1, 0));
    assert_eq!(refusal_markers(recovered.row()), (0, 0));
    state.observe(recovered.row()).unwrap();
    assert!(state.delayed(TARGET_OWNER).unwrap().is_empty());
    assert!(state.decisions(TARGET_OWNER).is_ok());
    assert!(!crate::event_feed_observer::recovery_pending());
}

fn delayed_timer(image: &mut WarImage, pointer: usize, remaining: i32) {
    use engine_events::{cevent_scope, script_event_registry as registry};
    image.q(pointer, BASE + registry::DELAYED_VTABLE_RVA.0);
    image.q(pointer + registry::DELAYED_DEFINITION, 0x90000);
    let scope = pointer + registry::DELAYED_SCOPE;
    image.bytes(scope, &[0; cevent_scope::SIZE]);
    image.q(scope, BASE + cevent_scope::VTABLE_RVA.0);
    for offset in [cevent_scope::ROOT, cevent_scope::FROM, cevent_scope::PREV] {
        image.q(scope + offset, scope);
    }
    image.d(pointer + registry::DELAYED_ORIGINATOR, 1);
    image.d(pointer + registry::DELAYED_REMAINING, remaining as u32);
}

fn delayed_queue(image: &mut WarImage, timers: &[usize]) {
    image.array(
        TARGET + ccountry::DELAYED_EVENTS,
        0xc0000,
        timers.len() as u32,
    );
    for (ordinal, timer) in timers.iter().enumerate() {
        image.q(0xc0000 + ordinal * 8, *timer);
    }
}

fn schedule_delayed(store: &mut Store, image: &WarImage, hour: i32) {
    use engine_events::script_event_registry as registry;
    let world = native::provenance::World::new(image, BASE).unwrap();
    let owner = world.country_object(TARGET).unwrap();
    let array = registry::delayed_array(image, TARGET).unwrap();
    let row = registry::delayed_at(image, BASE, array, array.count - 1).unwrap();
    store
        .delayed_stored(&world, image, BASE, 7, hour, owner, row)
        .unwrap();
}

fn delayed_labels(row: &EventFeedHistoryRow) -> Vec<(EventFeedScriptChange, Option<u32>)> {
    row.events
        .iter()
        .filter_map(|event| event.script)
        .filter_map(|script| Some((script.change?, script.instance)))
        .filter(|(change, _)| {
            matches!(
                change,
                EventFeedScriptChange::DelayedBaseline
                    | EventFeedScriptChange::DelayedStored { .. }
                    | EventFeedScriptChange::DelayedReady
            )
        })
        .collect()
}

#[test]
fn delayed_labels_never_alias_across_an_overlap_and_the_owner_waits_for_its_census() {
    let _globals = crate::event_feed_observer::test_globals();
    use EventFeedScriptChange::{DelayedBaseline, DelayedReady, DelayedStored};
    let owner = EventFeedCountry {
        reference: 2,
        id: 2,
        instance: 55,
    };
    let census = engine_native_memory::country_identity::Country {
        pointer: TARGET,
        canonical_slot: 2,
        id: 2,
    };
    let (first, second) = (0xd0000, 0xd1000);
    let mut image = retained_registry_image(1);
    delayed_timer(&mut image, first, 360);
    delayed_timer(&mut image, second, 1);
    let mut store = ready(8);
    store.prepare_scripts(256, 16, 4).unwrap();
    store.prepare_delayed(8).unwrap();
    let mut snapshot = Snapshot::new(0);
    let mut state = replay_data::event_feed_rows::ScriptEventState::default();

    delayed_queue(&mut image, &[first]);
    schedule_delayed(&mut store, &image, 1);
    store
        .snapshot_with_registry(&mut snapshot, boundary(7, 1), &image, BASE)
        .unwrap();
    let scheduled = snapshot.prepare_pack().unwrap();
    assert_eq!(
        delayed_labels(scheduled.row()),
        [(DelayedStored { remaining: 360 }, Some(1))]
    );
    state.observe(scheduled.row()).unwrap();
    assert!(state.pending().is_ok());
    assert!(state.delayed(owner).is_err());
    store.acknowledged(scheduled.publication());

    store.invalidate(crate::event_feed_observer::OBSERVATION_OVERLAP);
    store.reject_many(crate::event_feed_observer::OBSERVATION_OVERLAP, 1);
    image.d(GAME + cgame_state::CURRENT_HOUR, 2);
    store
        .snapshot_with_registry(&mut snapshot, boundary(7, 2), &image, BASE)
        .unwrap();
    let refused = snapshot.prepare_pack().unwrap();
    assert_eq!(refused.row().coverage, EventFeedCoverage::Unavailable);
    assert!(refused.row().events.is_empty());
    state.observe(refused.row()).unwrap();

    image.d(GAME + cgame_state::CURRENT_HOUR, 3);
    delayed_queue(&mut image, &[first, second]);
    schedule_delayed(&mut store, &image, 3);
    store
        .snapshot_with_registry(&mut snapshot, boundary(7, 3), &NoReads, BASE)
        .unwrap();
    let reseeded = snapshot.prepare_pack().unwrap();
    assert_eq!(reseeded.row().coverage, EventFeedCoverage::Complete);
    assert_eq!(
        delayed_labels(reseeded.row()),
        [(DelayedStored { remaining: 1 }, Some(2))]
    );
    state.observe(reseeded.row()).unwrap();
    assert!(state.pending().is_ok());
    assert!(state.delayed(owner).is_err());

    image.d(GAME + cgame_state::CURRENT_HOUR, 4);
    delayed_timer(&mut image, first, 24);
    delayed_queue(&mut image, &[second, first]);
    schedule_delayed(&mut store, &image, 4);
    store
        .snapshot_with_registry(&mut snapshot, boundary(7, 4), &NoReads, BASE)
        .unwrap();
    let rescheduled = snapshot.prepare_pack().unwrap();
    assert_eq!(rescheduled.row().coverage, EventFeedCoverage::Complete);
    assert_eq!(
        delayed_labels(rescheduled.row()),
        [(DelayedStored { remaining: 24 }, Some(3))]
    );
    state.observe(rescheduled.row()).unwrap();
    assert!(state.delayed(owner).is_err());

    store.recover_delayed(&image, BASE, 7, GAME, 4, census);
    store
        .snapshot_with_registry(&mut snapshot, boundary(7, 5), &NoReads, BASE)
        .unwrap();
    let recovered = snapshot.prepare_pack().unwrap();
    assert_eq!(recovered.row().coverage, EventFeedCoverage::Complete);
    assert_eq!(
        delayed_labels(recovered.row()),
        [
            (DelayedBaseline, None),
            (DelayedStored { remaining: 1 }, Some(2)),
            (DelayedStored { remaining: 24 }, Some(3)),
            (DelayedReady, None),
        ]
    );
    state.observe(recovered.row()).unwrap();
    assert_eq!(
        state
            .delayed(owner)
            .unwrap()
            .iter()
            .map(|timer| (timer.instance, timer.remaining))
            .collect::<Vec<_>>(),
        [(2, 1), (3, 24)]
    );
    assert_eq!(store.counts.rejected, 1);
}

fn acquire(store: &mut Store, hour: i32, actor: u32) -> Ticket {
    store
        .acquire(
            7,
            |sequence| event(sequence, 7, operands(hour, actor), Default::default()),
            Some(Proof::Annex),
        )
        .unwrap()
}

fn settle(store: &mut Store, ticket: Ticket) {
    unsafe { store.normal_returned(ticket, 7, &NoReads, 0).unwrap() };
}

#[test]
fn repeated_same_hour_pair_has_distinct_acquisitions_and_later_visibility() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut store = ready(2);
    let first = acquire(&mut store, -17, 2);
    let second = acquire(&mut store, -17, 2);
    settle(&mut store, second);
    settle(&mut store, first);
    let packed = pack(&mut store, boundary(7, 8));
    assert_eq!(packed.row().coverage, EventFeedCoverage::Complete);
    assert_eq!(packed.row().read_hour, 8);
    let events = &packed.row().events;
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].sequence, 0);
    assert_eq!(events[1].sequence, 1);
    assert_eq!(events[0].hour, -17);
    assert_eq!(events[0].actor.reference, 3);
    assert_eq!(events[0].actor.id, 2);
    assert_eq!(events[0].actor.instance, 44);
    assert_eq!(events[0].target.id, 0);
    store.acknowledged(packed.publication());
    store.acknowledged(packed.publication());
    assert_eq!(store.unacknowledged(), 0);
    let empty = pack(&mut store, boundary(7, 9));
    assert!(empty.row().events.is_empty());
    assert_eq!(empty.row().coverage, EventFeedCoverage::Complete);
    assert_eq!(empty.row().counts.unwrap().settled, 2);
}

#[test]
fn uncertain_normal_return_cannot_recertify_or_clear_a_claim() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut store = ready(1);
    let ticket = acquire(&mut store, 2, 4);
    store.uncertain(&ticket, "native dispatcher escaped");
    let retained = unsafe { store.normal_returned(ticket, 7, &NoReads, 0) }.unwrap_err();
    assert_eq!(
        retained.reason,
        "Event feed native completion remains uncertain"
    );
    assert_eq!(store.outstanding(), 1);
    assert_eq!(store.counts.settled, 0);
    assert_eq!(store.entry(&retained.ticket).unwrap().event.actor.id, 4);
    let packed = pack(&mut store, boundary(7, 3));
    assert_eq!(packed.row().coverage, EventFeedCoverage::Unavailable);
    assert_eq!(packed.row().events.len(), 1);
    assert_eq!(packed.row().events[0].source, EventFeedSource::Annex);
    assert_eq!(packed.row().counts.unwrap().settled, 0);
}

#[test]
fn a_callback_burst_past_the_prepared_store_keeps_every_event() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut store = ready(1);
    let prepared = store.entries.capacity();
    let burst = prepared * 4 + 3;
    let ticket = acquire(&mut store, 1, 3);
    for _ in 1..burst {
        let other = acquire(&mut store, 1, 3);
        settle(&mut store, other);
    }
    settle(&mut store, ticket);
    assert!(store.entries.capacity() >= burst);
    let packed = pack(&mut store, boundary(7, 2));
    assert_eq!(packed.row().coverage, EventFeedCoverage::Complete);
    assert_eq!(packed.row().events.len(), burst);
    assert_eq!(packed.row().counts.unwrap().acquired, burst as u64);
    assert_eq!(packed.row().counts.unwrap().rejected, 0);
}

#[test]
fn stale_prepared_pack_never_removes_a_later_acquisition() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut store = ready(2);
    let first = acquire(&mut store, 1, 3);
    settle(&mut store, first);
    let prepared = pack(&mut store, boundary(7, 2));
    let second = acquire(&mut store, 2, 4);
    store.acknowledged(prepared.publication());
    assert_eq!(prepared.row().events.len(), 1);
    assert_eq!(store.outstanding(), 1);
    assert_eq!(store.entries[0].state, State::Published);
    assert_eq!(store.entry(&second).unwrap().event.actor.id, 4);
}

#[test]
fn missing_owner_observation_never_reads_native_identity_or_certifies_empty() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut store = ready(1);
    store.invalidate("country provider association unavailable");
    assert_eq!(
        store
            .annex_before(
                &NoReads,
                0,
                7,
                native::AnnexFrame {
                    rbp: 0,
                    r8: 0,
                    r9: 0
                },
                Default::default()
            )
            .err(),
        Some("Event feed world observation unavailable")
    );
    let packed = pack(&mut store, boundary(7, 1));
    assert_eq!(packed.row().coverage, EventFeedCoverage::Unavailable);
    assert!(packed.row().events.is_empty());
    assert_eq!(packed.row().counts.unwrap().rejected, 1);
}

#[test]
fn sequence_seed_and_cumulative_accounting_survive_a_genuine_generation_change() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut store = Store::new(Some(40)).unwrap();
    store.prepare_capacity(1).unwrap();
    let initial = pack(&mut store, boundary(7, 0));
    store.acknowledged(initial.publication());
    let first = acquire(&mut store, 6, 4);
    settle(&mut store, first);
    let packed = pack(&mut store, boundary(7, 6));
    assert_eq!(packed.row().events[0].sequence, 41);
    store.acknowledged(packed.publication());
    store.invalidate("world writer entered");
    let refused = pack(&mut store, boundary(7, 6));
    assert_eq!(refused.row().coverage, EventFeedCoverage::Unavailable);
    store.acknowledged(refused.publication());
    let changed = pack(&mut store, boundary(8, 6));
    assert_eq!(changed.row().coverage, EventFeedCoverage::Partial);
    store.acknowledged(changed.publication());
    let second = store
        .acquire(
            8,
            |sequence| event(sequence, 8, operands(6, 4), Default::default()),
            Some(Proof::Annex),
        )
        .unwrap();
    unsafe { store.normal_returned(second, 8, &NoReads, 0).unwrap() };
    let packed = pack(&mut store, boundary(8, 6));
    assert_eq!(packed.row().coverage, EventFeedCoverage::Complete);
    assert_eq!(packed.row().events[0].sequence, 42);
    assert_eq!(packed.row().counts.unwrap().acquired, 2);
}

#[test]
fn accepted_unsettled_interval_requires_partial_after_healthy_later_return() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut store = ready(1);
    let ticket = acquire(&mut store, 1, 2);
    let unavailable = pack(&mut store, boundary(7, 2));
    assert_eq!(unavailable.row().coverage, EventFeedCoverage::Unavailable);
    assert_eq!(unavailable.row().outstanding, 1);
    assert_eq!(unavailable.row().events.len(), 1);
    store.acknowledged(unavailable.publication());
    settle(&mut store, ticket);
    let recovery = pack(&mut store, boundary(7, 3));
    assert_eq!(recovery.row().coverage, EventFeedCoverage::Partial);
    assert!(recovery.row().events.is_empty());
    store.acknowledged(recovery.publication());
    let complete = pack(&mut store, boundary(7, 4));
    assert_eq!(complete.row().coverage, EventFeedCoverage::Complete);
}

#[test]
fn escaping_annex_fact_is_owned_once_without_settling_or_losing_its_ticket() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut store = ready(1);
    let ticket = acquire(&mut store, -17, 4);
    store.uncertain(&ticket, "native dispatcher escaped");
    let prepared = pack(&mut store, boundary(7, 9));
    assert_eq!(prepared.row().coverage, EventFeedCoverage::Unavailable);
    assert_eq!(prepared.row().events[0].hour, -17);
    assert_eq!(prepared.row().counts.unwrap().acquired, 1);
    assert_eq!(prepared.row().counts.unwrap().settled, 0);
    assert_eq!(prepared.row().outstanding, 1);
    store.acknowledged(prepared.publication());
    assert_eq!(store.outstanding(), 1);
    assert_eq!(store.entry(&ticket).unwrap().state, State::PublishedPending);
    assert!(store.entry(&ticket).unwrap().proof.is_some());
    let next = pack(&mut store, boundary(7, 10));
    assert!(next.row().events.is_empty());
    assert_eq!(next.row().outstanding, 1);
    let mut snapshot = Snapshot::new(1);
    assert!(store.snapshot(&mut snapshot, boundary(8, 10)).is_err());
}

#[test]
fn pending_war_is_never_a_fact_before_same_invocation_normal_postproof() {
    let _globals = crate::event_feed_observer::test_globals();
    let image = WarImage::new();
    let mut store = ready(1);
    let ticket = store
        .war_before(&image, BASE, 7, WarImage::frame(), Default::default())
        .unwrap();
    let prepared = pack(&mut store, boundary(7, 9));
    assert!(prepared.row().events.is_empty());
    assert_eq!(prepared.row().outstanding, 1);
    assert_eq!(prepared.row().counts.unwrap().settled, 0);
    store.acknowledged(prepared.publication());
    assert_eq!(store.entry(&ticket).unwrap().state, State::Pending);
    assert!(store.entry(&ticket).unwrap().proof.is_some());
}

#[test]
fn rejected_empty_interval_cannot_lose_old_refusal_on_generation_observation() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut store = ready(1);
    store.reject("observed identity read failed");
    store.invalidate("world writer entered");
    assert!(store.entries.is_empty());
    let diagnostic = pack(&mut store, boundary(8, 1));
    assert_eq!(diagnostic.row().generation, 8);
    assert_eq!(diagnostic.row().coverage, EventFeedCoverage::Unavailable);
    assert_eq!(
        diagnostic.row().failure.as_deref(),
        Some(b"observed identity read failed".as_slice())
    );
    assert_eq!(diagnostic.row().counts.unwrap().rejected, 1);
    let next = pack(&mut store, boundary(8, 2));
    assert_eq!(next.row().coverage, EventFeedCoverage::Complete);
    assert_eq!(next.row().counts.unwrap().rejected, 1);
}

#[test]
fn a_world_change_drops_unacknowledged_prior_output_whose_discard_stays_in_its_world() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut store = ready(4);
    let first = acquire(&mut store, 1, 3);
    settle(&mut store, first);
    let mut first = Snapshot::new(4);
    store.snapshot(&mut first, boundary(7, 2)).unwrap();
    let first_pack = first.prepare_pack().unwrap();
    let later = acquire(&mut store, 2, 4);
    settle(&mut store, later);
    let mut later = Snapshot::new(4);
    store.snapshot(&mut later, boundary(7, 3)).unwrap();
    let later_pack = later.prepare_pack().unwrap();
    assert_eq!(first_pack.row().events[0].sequence, 0);
    assert_eq!(later_pack.row().events[0].sequence, 1);
    store.acknowledged(later_pack.publication());
    assert_eq!(store.unacknowledged(), 1);
    store.snapshot(&mut later, boundary(8, 3)).unwrap();
    let next = later.prepare_pack().unwrap();
    assert_eq!(next.row().coverage, EventFeedCoverage::Partial);
    assert!(next.row().events.is_empty());
    assert_eq!(next.row().counts.unwrap().settled, 2);
    assert_eq!(store.unacknowledged(), 0);
    store.discarded(first_pack.publication());
    store.snapshot(&mut later, boundary(8, 4)).unwrap();
    let after = later.prepare_pack().unwrap();
    assert_eq!(after.row().coverage, EventFeedCoverage::Complete);
    assert!(after.row().events.is_empty());
    store.acknowledged(next.publication());
    store.acknowledged(after.publication());
    assert_eq!(store.detach_losses().unwrap().failed_batches, 1);
}

#[test]
fn invalidated_normal_return_settles_without_reading_the_old_war_proof() {
    let _globals = crate::event_feed_observer::test_globals();
    let image = WarImage::new();
    let mut store = ready(1);
    let ticket = store
        .war_before(&image, BASE, 7, WarImage::frame(), Default::default())
        .unwrap();
    store.invalidate("native reset reached");
    store.world_returned(ticket).unwrap();
    assert_eq!(store.outstanding(), 0);
    assert_eq!((store.counts.settled, store.counts.failed), (1, 1));
    assert!(store.entries[0].proof.is_none());
    assert!(store.retained.is_none());
    let mut snapshot = Snapshot::new(1);
    store.snapshot(&mut snapshot, boundary(8, 9)).unwrap();
    let packed = snapshot.prepare_pack().unwrap();
    assert!(packed.row().events.is_empty());
    assert_eq!(packed.row().generation, 8);
    assert_eq!(packed.row().coverage, EventFeedCoverage::Unavailable);
    assert_eq!(packed.row().counts.unwrap().failed, 1);
}

#[test]
fn reattachment_restores_counts_without_guessing_unsettled_history() {
    let _globals = crate::event_feed_observer::test_globals();
    let counts = EventFeedCounts {
        acquired: 20,
        settled: 20,
        failed: 2,
        rejected: 3,
    };
    let mut store = Store::new(Some(40)).unwrap();
    store.restore_counts(counts);
    store.prepare_capacity(1).unwrap();
    let first = pack(&mut store, boundary(7, 0));
    assert_eq!(first.row().counts, Some(counts));
    assert_eq!(first.row().coverage, EventFeedCoverage::Partial);
    store.acknowledged(first.publication());
    let ticket = acquire(&mut store, 1, 2);
    settle(&mut store, ticket);
    let next = pack(&mut store, boundary(7, 2));
    assert_eq!(next.row().events[0].sequence, 41);
    assert_eq!(next.row().counts.unwrap().settled, 21);

    let mut store = Store::new(None).unwrap();
    store.restore_counts(EventFeedCounts {
        acquired: 1,
        ..Default::default()
    });
    let refused = pack(&mut store, boundary(7, 0));
    assert_eq!(refused.row().counts, None);
    assert_eq!(refused.row().coverage, EventFeedCoverage::Unavailable);
    assert!(
        store
            .annex_before(
                &NoReads,
                0,
                7,
                native::AnnexFrame {
                    rbp: 0,
                    r8: 0,
                    r9: 0
                },
                Default::default()
            )
            .is_err()
    );
}

#[path = "recovery_tests.rs"]
mod recovery_tests;

#[test]
fn a_post_release_seal_decline_refuses_its_own_row_and_the_next_recovers_partially() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut store = ready(4);
    pack(&mut store, boundary(7, 1));
    let sealed = pack(&mut store, boundary(7, 2));
    store.seal_declined(sealed.publication(), 1);
    assert!(store.failure.is_some());
    let recovered = pack(&mut store, boundary(7, 3));
    assert_eq!(recovered.row().coverage, EventFeedCoverage::Partial);
    assert!(recovered.row().failure.is_none());
    let complete = pack(&mut store, boundary(7, 4));
    assert_eq!(complete.row().coverage, EventFeedCoverage::Complete);
}

#[test]
fn final_facts_remain_unaccepted_until_a_successful_output_receipt() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut store = ready(1);
    let ticket = acquire(&mut store, 1, 3);
    settle(&mut store, ticket);
    assert!(store.unaccepted_output());
    let prepared = pack(&mut store, boundary(7, 2));
    assert!(store.unaccepted_output());
    store.acknowledged(prepared.publication());
    assert!(!store.unaccepted_output());
}

#[test]
fn discarded_snapshot_can_be_retried_or_retired_at_a_world_change() {
    let _globals = crate::event_feed_observer::test_globals();
    for world_changed in [false, true] {
        let mut store = ready(1);
        let ticket = acquire(&mut store, 1, 3);
        settle(&mut store, ticket);
        let failed = pack(&mut store, boundary(7, 2));
        store.discarded(failed.publication());
        let next = pack(&mut store, boundary(if world_changed { 8 } else { 7 }, 3));
        assert_eq!(next.row().coverage, EventFeedCoverage::Unavailable);
        assert_eq!(next.row().events.len(), usize::from(!world_changed));
        assert_eq!(
            next.row().counts.unwrap().rejected,
            u64::from(world_changed)
        );
        store.acknowledged(next.publication());
        assert_eq!(store.unacknowledged(), 0);
        let recovered = pack(&mut store, boundary(if world_changed { 8 } else { 7 }, 4));
        assert_eq!(recovered.row().coverage, EventFeedCoverage::Complete);
    }
}

const BASE: usize = 0x140000000;
const GAME: usize = 0x1000;
const ACTOR: usize = 0x20000;
const TARGET: usize = 0x30000;
const SELECTED: usize = 0x23000;
const RECIPROCAL: usize = 0x33000;
const CANDIDATE: usize = 0x50000;
const STACK: usize = 0x70000;

#[derive(Default)]
struct WarImage(BTreeMap<usize, u8>);
impl WarImage {
    fn bytes(&mut self, address: usize, bytes: &[u8]) {
        for (offset, byte) in bytes.iter().enumerate() {
            self.0.insert(address + offset, *byte);
        }
    }
    fn q(&mut self, address: usize, value: usize) {
        self.bytes(address, &(value as u64).to_le_bytes());
    }
    fn d(&mut self, address: usize, value: u32) {
        self.bytes(address, &value.to_le_bytes());
    }
    fn array(&mut self, address: usize, data: usize, count: u32) {
        self.q(address, data);
        self.d(address + 8, count);
        self.d(address + 12, count);
    }
    fn country(&mut self, pointer: usize, id: u32, instance: u32, diplomacy: usize, matrix: usize) {
        self.q(pointer, BASE + ccountry::VTABLE_RVA.0);
        self.d(pointer + ccountry::ID, id);
        self.d(pointer + ccountry::SURRENDER_TARGET, instance);
        self.q(pointer + ccountry::DIPLOMACY_STATUS, diplomacy);
        self.q(diplomacy, BASE + engine_native_parts::cdiplomacy_status_layout::VTABLE_RVA.0);
        self.q(diplomacy + engine_native_parts::cdiplomacy_status_layout::COUNTRY, pointer);
        self.array(diplomacy + engine_native_parts::cdiplomacy_status_layout::RELATIONS, matrix, 4);
    }
    fn status(&mut self, pointer: usize, diplomacy: usize, target: u32) {
        self.q(pointer, BASE + crelation_status::VTABLE_RVA.0);
        self.q(pointer + crelation_status::DIPLOMACY_STATUS, diplomacy);
        self.d(pointer + crelation_status::TARGET_COUNTRY, target);
        self.q(pointer + crelation_status::WAR_RELATION, 0);
    }
    fn new() -> Self {
        let mut image = Self::default();
        image.q(BASE + cgame_state::SINGLETON_RVA.0, GAME);
        image.d(GAME + cgame_state::CURRENT_HOUR, (-17_i32) as u32);
        image.array(GAME + cgame_state::COUNTRIES, 0x4000, 4);
        image.array(GAME + cgame_state::COUNTRY_LINKS, 0x5000, 4);
        for (slot, country) in [0x10000, ACTOR, TARGET, TARGET].into_iter().enumerate() {
            image.q(0x4000 + slot * 8, country);
        }
        for (raw, canonical) in [0, 1, 2, 2].into_iter().enumerate() {
            image.d(0x5000 + raw * 4, canonical);
        }
        image.country(0x10000, 0, 11, 0x11000, 0x12000);
        image.country(ACTOR, 1, 44, 0x21000, 0x22000);
        image.country(TARGET, 2, 55, 0x31000, 0x32000);
        image.q(0x22000 + 2 * 8, SELECTED);
        image.q(0x32000 + 8, RECIPROCAL);
        image.status(SELECTED, 0x21000, 3);
        image.status(RECIPROCAL, 0x31000, 1);
        image.q(CANDIDATE, BASE + cwar_relation::VTABLE_RVA.0);
        image.d(CANDIDATE + crelation::TYPE_ID, engine_sites::FixedToken::WarRelation.id());
        image.d(CANDIDATE + crelation::FIRST_COUNTRY, 1);
        image.d(CANDIDATE + crelation::SECOND_COUNTRY, 2);
        image.bytes(CANDIDATE + crelation::CANCEL, &[0, 0]);
        image.q(STACK + 0x1d8, BASE + 0x00d8_1bff);
        image.q(STACK + 0x448, BASE + 0x00d8_167d);
        image.q(STACK + 0x438, SELECTED);
        image.q(STACK + 0x4a8, BASE + 0x00d9_8a1e);
        image.bytes(BASE + 0x00d8_1bf9, &[0xff, 0x90, 0xa8, 0, 0, 0]);
        image.bytes(BASE + 0x00d8_1678, &[0xe8, 0x03, 0x05, 0, 0]);
        image.bytes(BASE + 0x00d9_8a19, &[0xe8, 0xb2, 0x8a, 0xfe, 0xff]);
        image
    }
    fn attach(&mut self) {
        self.q(SELECTED + crelation_status::WAR_RELATION, CANDIDATE);
        self.q(RECIPROCAL + crelation_status::WAR_RELATION, CANDIDATE);
    }
    fn frame() -> native::WarFrame {
        native::WarFrame {
            rsp_before_call: STACK,
            rcx: SELECTED,
            rdx: CANDIDATE,
            rdi: CANDIDATE,
        }
    }
}
impl Memory for WarImage {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        for (offset, destination) in output.iter_mut().enumerate() {
            let Some(byte) = address
                .checked_add(offset)
                .and_then(|address| self.0.get(&address))
            else {
                return false;
            };
            *destination = *byte;
        }
        true
    }
}

#[test]
fn guarded_war_acquisition_owns_opaque_proof_and_needs_fresh_reciprocal_return() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut image = WarImage::new();
    let mut store = ready(1);
    let ticket = store
        .war_before(&image, BASE, 7, WarImage::frame(), Default::default())
        .unwrap();
    assert!(matches!(
        store.entry(&ticket).unwrap().proof.as_ref(),
        Some(Proof::War(_))
    ));
    assert_eq!(store.outstanding(), 1);
    image.attach();
    image.d(GAME + cgame_state::CURRENT_HOUR, 9);
    unsafe { store.normal_returned(ticket, 7, &image, BASE).unwrap() };
    assert_eq!(store.outstanding(), 0);
    assert!(store.entries[0].proof.is_none());
    let packed = pack(&mut store, boundary(7, 10));
    assert_eq!(packed.row().coverage, EventFeedCoverage::Complete);
    let event = &packed.row().events[0];
    assert_eq!(event.source, EventFeedSource::Declaration);
    assert_eq!(event.hour, -17);
    assert_eq!(event.target.reference, 3);
    assert_eq!(event.target.id, 2);
    assert_eq!(event.target.instance, 55);
    assert_eq!(packed.row().counts.unwrap().settled, 1);
}

#[test]
fn guarded_war_failed_postproof_consumes_once_without_recording_a_fact() {
    let _globals = crate::event_feed_observer::test_globals();
    for invalidate_identity in [false, true] {
        let mut image = WarImage::new();
        let mut store = ready(1);
        let ticket = store
            .war_before(&image, BASE, 7, WarImage::frame(), Default::default())
            .unwrap();
        if invalidate_identity {
            image.attach();
            image.d(TARGET + ccountry::ID, 3);
        }
        unsafe { store.normal_returned(ticket, 7, &image, BASE).unwrap() };
        assert_eq!(store.outstanding(), 0);
        assert_eq!(store.entries[0].state, State::Failed);
        assert!(store.entries[0].proof.is_none());
        assert_eq!(store.counts.settled, 1);
        assert_eq!(store.counts.failed, 1);
        let packed = pack(&mut store, boundary(7, 2));
        assert_eq!(packed.row().coverage, EventFeedCoverage::Unavailable);
        assert!(packed.row().events.is_empty());
        let expected = if invalidate_identity {
            "event feed country identity changed during native operation"
        } else {
            "event feed candidate reciprocal attachment not proved"
        };
        assert_eq!(packed.row().failure.as_deref(), Some(expected.as_bytes()));
        let recovery = pack(&mut store, boundary(7, 3));
        assert_eq!(recovery.row().coverage, EventFeedCoverage::Complete);
        assert_eq!(recovery.row().counts.unwrap().settled, 1);
    }
}


impl WarImage {
    fn decisions(&mut self, country: usize, status: usize) {
        use engine_decisions::{cdecision_status, decision_runtime};
        self.q(country + ccountry::POLITICAL_STATUS, 0);
        self.q(country + ccountry::DECISION_STATUS, status);
        self.array(country + decision_runtime::IGNORED_TOKENS, 0, 0);
        self.q(status, BASE + cdecision_status::VTABLE_RVA.0);
        self.q(status + cdecision_status::COUNTRY, country);
        for offset in decision_runtime::HEADERS
            .into_iter()
            .chain(decision_runtime::CANDIDATE_HEADERS)
            .chain([cdecision_status::RANDOM_ITEMS])
        {
            self.array(status + offset, 0, 0);
        }
    }
}

const ACTOR_STATUS: usize = 0x24000;
const TARGET_STATUS: usize = 0x34000;
const ACTOR_OWNER: EventFeedCountry = EventFeedCountry {
    reference: 1,
    id: 1,
    instance: 44,
};
const TARGET_OWNER: EventFeedCountry = EventFeedCountry {
    reference: 2,
    id: 2,
    instance: 55,
};
const CENSUS: [engine_native_memory::country_identity::Country; 2] = [
    engine_native_memory::country_identity::Country {
        pointer: ACTOR,
        canonical_slot: 1,
        id: 1,
    },
    engine_native_memory::country_identity::Country {
        pointer: TARGET,
        canonical_slot: 2,
        id: 2,
    },
];

fn owners_image(hour: i32) -> WarImage {
    let mut image = retained_registry_image(hour);
    for (country, status) in [(ACTOR, ACTOR_STATUS), (TARGET, TARGET_STATUS)] {
        image.decisions(country, status);
        image.bytes(country + ccountry::DELAYED_EVENTS, &[0; 16]);
    }
    image
}

struct QueueReads {
    image: WarImage,
    reads: std::cell::RefCell<BTreeMap<usize, usize>>,
}
impl QueueReads {
    fn new(image: WarImage) -> Self {
        Self {
            image,
            reads: Default::default(),
        }
    }
    fn count(&self, address: usize) -> usize {
        self.reads.borrow().get(&address).copied().unwrap_or(0)
    }
    fn hour(&mut self, hour: i32) {
        self.image.d(GAME + cgame_state::CURRENT_HOUR, hour as u32);
    }
}
impl Memory for QueueReads {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        if [ACTOR, TARGET].into_iter().any(|country| {
            address == country + ccountry::DELAYED_EVENTS
                || address == country + ccountry::DECISION_STATUS
        }) {
            *self.reads.borrow_mut().entry(address).or_default() += 1;
        }
        self.image.copy(address, output)
    }
}


fn census_store(capacity: usize) -> Store {
    let mut store = ready(capacity);
    store.prepare_scripts(4096, 256, 64).unwrap();
    store.prepare_delayed(16).unwrap();
    store.prepare_decisions(16).unwrap();
    store
}

fn census_hour(
    store: &mut Store,
    memory: &impl Memory,
    hour: i32,
    owners: &[engine_native_memory::country_identity::Country],
) -> Prepared {
    let mut snapshot = Snapshot::new(0);
    store
        .prepare_boundary(boundary(7, hour), Some((memory, BASE)))
        .unwrap();
    if let Some(epoch) = store.begin_recovery(7, GAME) {
        for country in owners {
            store.recover_owner(memory, BASE, 7, GAME, hour, *country);
        }
        store.finish_recovery(7, epoch, true);
    }
    store.seal(&mut snapshot, boundary(7, hour)).unwrap();
    snapshot.prepare_pack().unwrap()
}

fn owner_refusals(row: &EventFeedHistoryRow) -> Vec<(EventFeedCountry, Vec<u8>)> {
    row.events
        .iter()
        .filter_map(|event| {
            let script = event.script?;
            let owner = match script.change? {
                EventFeedScriptChange::DelayedRefused => event.target,
                EventFeedScriptChange::Decision(change)
                    if change.operation
                        == replay_data::event_feed_rows::decisions::Operation::Refused =>
                {
                    event.actor
                }
                _ => return None,
            };
            let start = script.token_start as usize;
            let token = &row.script_tokens[start..start + script.token_len as usize];
            Some((owner, token.to_vec()))
        })
        .collect()
}

fn assert_certified(state: &replay_data::event_feed_rows::ScriptEventState) {
    assert!(state.pending().is_ok());
    assert!(state.fired().is_ok());
    for owner in [ACTOR_OWNER, TARGET_OWNER] {
        assert!(state.decisions(owner).is_ok());
        assert!(state.delayed(owner).unwrap().is_empty());
    }
}

#[test]
fn an_overlap_loss_recovers_registry_and_owners_at_its_own_boundary_for_the_next_row() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut memory = QueueReads::new(owners_image(1));
    let actor = ACTOR + ccountry::DELAYED_EVENTS;
    let target = TARGET + ccountry::DELAYED_EVENTS;
    let mut store = census_store(64);
    let mut state = replay_data::event_feed_rows::ScriptEventState::default();
    let certified = census_hour(&mut store, &memory, 1, &CENSUS);
    state.observe(certified.row()).unwrap();
    assert_certified(&state);
    store.acknowledged(certified.publication());
    assert_eq!((memory.count(actor), memory.count(target)), (1, 1));

    let overlap = |store: &mut Store| {
        store.invalidate(crate::event_feed_observer::OBSERVATION_OVERLAP);
        store.reject_many(crate::event_feed_observer::OBSERVATION_OVERLAP, 1);
    };
    overlap(&mut store);
    memory.hour(2);
    let lost = census_hour(&mut store, &memory, 2, &CENSUS);
    assert_eq!(lost.row().coverage, EventFeedCoverage::Unavailable);
    assert!(lost.row().events.is_empty());
    state.observe(lost.row()).unwrap();
    assert!(state.pending().is_err());
    assert!(state.decisions(ACTOR_OWNER).is_err());
    assert_eq!((memory.count(actor), memory.count(target)), (2, 2));
    memory.hour(3);
    let recovered = census_hour(&mut store, &memory, 3, &CENSUS);
    assert_eq!(recovered.row().coverage, EventFeedCoverage::Complete);
    state.observe(recovered.row()).unwrap();
    assert_certified(&state);
    assert_eq!((memory.count(actor), memory.count(target)), (2, 2));
    memory.hour(4);
    let quiet = census_hour(&mut store, &memory, 4, &CENSUS);
    assert_eq!(quiet.row().coverage, EventFeedCoverage::Complete);
    assert!(quiet.row().events.is_empty());
    state.observe(quiet.row()).unwrap();
    assert_certified(&state);
    assert_eq!((memory.count(actor), memory.count(target)), (2, 2));

    overlap(&mut store);
    memory.hour(5);
    store
        .prepare_boundary(boundary(7, 5), Some((&memory, BASE)))
        .unwrap();
    let epoch = store.begin_recovery(7, GAME).unwrap();
    store.recover_owner(&memory, BASE, 7, GAME, 5, CENSUS[0]);
    overlap(&mut store);
    store.recover_owner(&memory, BASE, 7, GAME, 5, CENSUS[1]);
    store.finish_recovery(7, epoch, true);
    assert!(crate::event_feed_observer::recovery_pending());
    let mut snapshot = Snapshot::new(0);
    store.seal(&mut snapshot, boundary(7, 5)).unwrap();
    let interrupted = snapshot.prepare_pack().unwrap();
    assert_eq!(interrupted.row().coverage, EventFeedCoverage::Unavailable);
    state.observe(interrupted.row()).unwrap();
    assert!(state.decisions(ACTOR_OWNER).is_err());
    assert_eq!((memory.count(actor), memory.count(target)), (3, 2));
    memory.hour(6);
    let recovered = census_hour(&mut store, &memory, 6, &CENSUS);
    assert_eq!(recovered.row().coverage, EventFeedCoverage::Partial);
    state.observe(recovered.row()).unwrap();
    assert_certified(&state);
    assert_eq!((memory.count(actor), memory.count(target)), (4, 3));
    assert!(!crate::event_feed_observer::recovery_pending());
}

#[test]
fn an_unsupported_decision_owner_retries_until_an_exact_baseline_recovers() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut image = owners_image(1);
    image.q(TARGET_STATUS, BASE + 1);
    let mut memory = QueueReads::new(image);
    let status = TARGET + ccountry::DECISION_STATUS;
    let mut store = census_store(64);
    let mut state = replay_data::event_feed_rows::ScriptEventState::default();
    for hour in [1, 2] {
        memory.hour(hour);
        let row = census_hour(&mut store, &memory, hour, &CENSUS);
        assert_eq!(refusal_markers(row.row()), (0, usize::from(hour == 1)));
        state.observe(row.row()).unwrap();
        assert!(state.decisions(TARGET_OWNER).is_err());
        assert!(state.delayed(TARGET_OWNER).unwrap().is_empty());
        store.acknowledged(row.publication());
        assert!(crate::event_feed_observer::recovery_pending());
    }
    assert_eq!(memory.count(status), 2);
    memory.image.q(
        TARGET_STATUS,
        BASE + engine_decisions::cdecision_status::VTABLE_RVA.0,
    );
    memory.hour(3);
    let recovered = census_hour(&mut store, &memory, 3, &CENSUS);
    assert_eq!(certifying_markers(recovered.row()), (0, 1));
    assert_eq!(refusal_markers(recovered.row()), (0, 0));
    state.observe(recovered.row()).unwrap();
    assert!(state.decisions(TARGET_OWNER).is_ok());
    assert!(!crate::event_feed_observer::recovery_pending());
}

fn decision_member(image: &mut WarImage, pointer: usize, definition: usize) {
    use engine_decisions::{cdecision, cdecision_cooldown as cooldown, decision_runtime};
    image.q(pointer, BASE + cooldown::VTABLE_RVA.0);
    image.q(pointer + cooldown::DEFINITION, definition);
    image.d(pointer + cooldown::DAYS, 5);
    image.q(definition, BASE + cdecision::VTABLE_RVA.0);
    image.bytes(definition + decision_runtime::PERMANENT, &[0]);
    let mut token = [0; 32];
    token[..10].copy_from_slice(b"cooldown_0");
    token[16..24].copy_from_slice(&10_u64.to_le_bytes());
    token[24..32].copy_from_slice(&15_u64.to_le_bytes());
    image.bytes(definition + cdecision::TOKEN, &token);
}

fn refusal_markers(row: &EventFeedHistoryRow) -> (usize, usize) {
    use replay_data::event_feed_rows::decisions::Operation;
    let mut markers = (0, 0);
    for event in &row.events {
        match event.script.and_then(|script| script.change) {
            Some(EventFeedScriptChange::DelayedRefused) => markers.0 += 1,
            Some(EventFeedScriptChange::Decision(change))
                if change.operation == Operation::Refused =>
            {
                markers.1 += 1
            }
            _ => {}
        }
    }
    markers
}

fn crossed(sample: usize) -> u64 {
    CROSSED_SAMPLES[sample].load(Ordering::Relaxed)
}

fn certifying_markers(row: &EventFeedHistoryRow) -> (usize, usize) {
    use replay_data::event_feed_rows::decisions::Operation;
    let mut markers = (0, 0);
    for event in &row.events {
        match event.script.and_then(|script| script.change) {
            Some(EventFeedScriptChange::DelayedEmpty | EventFeedScriptChange::DelayedReady) => {
                markers.0 += 1
            }
            Some(EventFeedScriptChange::Decision(change))
                if change.operation == Operation::Ready =>
            {
                markers.1 += 1
            }
            _ => {}
        }
    }
    markers
}

struct CrossingReads {
    image: WarImage,
    at: usize,
    crossed: std::cell::Cell<bool>,
}
impl CrossingReads {
    fn new(image: WarImage, at: usize) -> Self {
        Self {
            image,
            at,
            crossed: Default::default(),
        }
    }
}
impl Memory for CrossingReads {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        if address == self.at && !self.crossed.replace(true) {
            crate::event_feed_observer::writer_moved();
        }
        self.image.copy(address, output)
    }
}

#[test]
fn a_native_original_in_flight_crosses_owner_samples_which_are_retried_when_quiet() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut image = owners_image(1);
    let mut store = census_store(64);
    let mut state = replay_data::event_feed_rows::ScriptEventState::default();
    let delayed = crossed(OwnerRegistry::Delayed as usize);
    let decisions = crossed(OwnerRegistry::Decisions as usize);
    let mut snapshot = Snapshot::new(0);
    store
        .prepare_boundary(boundary(7, 1), Some((&image, BASE)))
        .unwrap();
    let mut flight = crate::script_event_observer::Flight::enter();
    let epoch = store.begin_recovery(7, GAME).unwrap();
    store.recover_owner(&image, BASE, 7, GAME, 1, CENSUS[0]);
    store.finish_recovery(7, epoch, true);
    flight.returned();
    drop(flight);
    store.seal(&mut snapshot, boundary(7, 1)).unwrap();
    let row = snapshot.prepare_pack().unwrap();
    assert_eq!(certifying_markers(row.row()), (0, 0));
    assert_eq!(refusal_markers(row.row()), (1, 1));
    assert_eq!(
        owner_refusals(row.row()),
        [
            (ACTOR_OWNER, OWNER_CROSSED.as_bytes().to_vec()),
            (ACTOR_OWNER, OWNER_CROSSED.as_bytes().to_vec()),
        ]
    );
    assert!(row.row().failure.is_none());
    assert_eq!(crossed(OwnerRegistry::Delayed as usize), delayed + 1);
    assert_eq!(crossed(OwnerRegistry::Decisions as usize), decisions + 1);
    state.observe(row.row()).unwrap();
    assert!(state.pending().is_ok());
    assert!(state.decisions(ACTOR_OWNER).is_err());
    assert!(state.delayed(ACTOR_OWNER).is_err());
    store.acknowledged(row.publication());
    assert!(crate::event_feed_observer::recovery_pending());
    image.d(GAME + cgame_state::CURRENT_HOUR, 2);
    let quiet = census_hour(&mut store, &image, 2, &CENSUS[..1]);
    assert_eq!(certifying_markers(quiet.row()), (1, 1));
    state.observe(quiet.row()).unwrap();
    assert!(state.decisions(ACTOR_OWNER).is_ok());
    assert!(state.delayed(ACTOR_OWNER).unwrap().is_empty());
    assert!(!crate::event_feed_observer::recovery_pending());
}

#[test]
fn a_crossed_registry_sample_certifies_nothing_and_retries_at_the_next_boundary() {
    let _globals = crate::event_feed_observer::test_globals();
    let registry = crossed(REGISTRY_SAMPLE);
    let memory = CrossingReads::new(
        retained_registry_image(1),
        GAME + cgame_state::PENDING_EVENTS,
    );
    let mut store = ready(8);
    store.prepare_scripts(256, 16, 4).unwrap();
    let mut state = replay_data::event_feed_rows::ScriptEventState::default();
    let mut snapshot = Snapshot::new(0);
    store
        .snapshot_with_registry(&mut snapshot, boundary(7, 1), &memory, BASE)
        .unwrap();
    let crossed_row = snapshot.prepare_pack().unwrap();
    let changes = |row: &EventFeedHistoryRow| -> Vec<_> {
        row.events
            .iter()
            .filter_map(|event| event.script.and_then(|script| script.change))
            .collect()
    };
    assert!(!changes(crossed_row.row()).contains(&EventFeedScriptChange::PendingReady));
    assert!(!changes(crossed_row.row()).contains(&EventFeedScriptChange::FiredReady));
    assert!(crossed_row.row().failure.is_none());
    assert_eq!(crossed_row.row().counts.unwrap().rejected, 0);
    assert_eq!(crossed(REGISTRY_SAMPLE), registry + 1);
    state.observe(crossed_row.row()).unwrap();
    assert!(state.pending().is_err());
    store.acknowledged(crossed_row.publication());
    let mut image = memory.image;
    image.d(GAME + cgame_state::CURRENT_HOUR, 2);
    store
        .snapshot_with_registry(&mut snapshot, boundary(7, 2), &image, BASE)
        .unwrap();
    let retried = snapshot.prepare_pack().unwrap();
    assert!(changes(retried.row()).contains(&EventFeedScriptChange::PendingReady));
    assert!(changes(retried.row()).contains(&EventFeedScriptChange::FiredReady));
    state.observe(retried.row()).unwrap();
    assert!(state.pending().is_ok());
    assert!(state.fired().is_ok());
}

struct FlightReads {
    image: WarImage,
    at: usize,
    fail_always: bool,
    reads: std::cell::Cell<usize>,
    flight: std::cell::RefCell<Option<crate::script_event_observer::Flight>>,
}
impl FlightReads {
    fn new(image: WarImage, at: usize) -> Self {
        Self {
            image,
            at,
            fail_always: false,
            reads: Default::default(),
            flight: Default::default(),
        }
    }
    fn stable(image: WarImage, at: usize) -> Self {
        Self {
            fail_always: true,
            ..Self::new(image, at)
        }
    }
}
impl Memory for FlightReads {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        if address == self.at {
            self.reads.set(self.reads.get() + 1);
            if self.fail_always {
                return false;
            }
            if self.reads.get() == 1 {
                *self.flight.borrow_mut() = Some(crate::script_event_observer::Flight::enter());
                return false;
            }
        }
        self.image.copy(address, output)
    }
}

fn member_image(hour: i32) -> WarImage {
    use engine_decisions::decision_runtime;
    let mut image = owners_image(hour);
    let header = TARGET_STATUS
        + decision_runtime::HEADERS[replay_data::event_feed_rows::decisions::REENABLE as usize];
    image.array(header, 0xe8000, 1);
    image.q(0xe8000, 0xf0000);
    decision_member(&mut image, 0xf0000, 0xf1000);
    image
}
const MEMBER_DEFINITION: usize = 0xf0000 + engine_decisions::cdecision_cooldown::DEFINITION;

#[test]
fn a_queue_header_changed_by_a_writer_during_acquisition_is_crossed_not_failed() {
    let _globals = crate::event_feed_observer::test_globals();
    struct Appending {
        image: std::cell::RefCell<WarImage>,
        reads: std::cell::Cell<usize>,
    }
    impl Memory for Appending {
        fn copy(&self, address: usize, output: &mut [u8]) -> bool {
            if address == TARGET + ccountry::DELAYED_EVENTS {
                self.reads.set(self.reads.get() + 1);
                if self.reads.get() == 2 {
                    crate::event_feed_observer::writer_moved();
                    delayed_queue(&mut self.image.borrow_mut(), &[0xd0000, 0xd1000]);
                }
            }
            self.image.borrow().copy(address, output)
        }
    }
    let mut image = owners_image(1);
    delayed_timer(&mut image, 0xd0000, 30);
    delayed_timer(&mut image, 0xd1000, 40);
    delayed_queue(&mut image, &[0xd0000]);
    let memory = Appending {
        image: std::cell::RefCell::new(image),
        reads: Default::default(),
    };
    let mut store = census_store(64);
    let mut state = replay_data::event_feed_rows::ScriptEventState::default();
    let delayed = crossed(OwnerRegistry::Delayed as usize);
    let row = census_hour(&mut store, &memory, 1, &CENSUS[1..]);
    assert_eq!(certifying_markers(row.row()), (0, 1));
    assert_eq!(
        owner_refusals(row.row()),
        [(TARGET_OWNER, OWNER_CROSSED.as_bytes().to_vec())]
    );
    assert_eq!(crossed(OwnerRegistry::Delayed as usize), delayed + 1);
    state.observe(row.row()).unwrap();
    assert!(state.delayed(TARGET_OWNER).is_err());
    store.acknowledged(row.publication());
    assert!(crate::event_feed_observer::recovery_pending());
    memory
        .image
        .borrow_mut()
        .d(GAME + cgame_state::CURRENT_HOUR, 2);
    let quiet = census_hour(&mut store, &memory, 2, &CENSUS[1..]);
    assert_eq!(certifying_markers(quiet.row()), (1, 0));
    state.observe(quiet.row()).unwrap();
    assert_eq!(state.delayed(TARGET_OWNER).unwrap().len(), 2);
}

#[test]
fn a_read_error_under_an_unbroken_cut_is_retried_with_its_original_reason() {
    let _globals = crate::event_feed_observer::test_globals();
    let memory = FlightReads::stable(member_image(1), MEMBER_DEFINITION);
    let mut store = census_store(64);
    let mut state = replay_data::event_feed_rows::ScriptEventState::default();
    let decisions = crossed(OwnerRegistry::Decisions as usize);
    let row = census_hour(&mut store, &memory, 1, &CENSUS[1..]);
    let refusals = owner_refusals(row.row());
    assert_eq!(refusals.len(), 1);
    assert_eq!(refusals[0].0, TARGET_OWNER);
    assert_ne!(refusals[0].1, OWNER_CROSSED.as_bytes());
    assert_ne!(refusals[0].1, OWNER_STORAGE.as_bytes());
    assert_eq!(crossed(OwnerRegistry::Decisions as usize), decisions);
    state.observe(row.row()).unwrap();
    store.acknowledged(row.publication());
    assert_eq!(memory.reads.get(), 1);
    let mut image = memory.image;
    image.d(GAME + cgame_state::CURRENT_HOUR, 2);
    let memory = FlightReads::stable(image, MEMBER_DEFINITION);
    let quiet = census_hour(&mut store, &memory, 2, &CENSUS[1..]);
    assert_eq!(memory.reads.get(), 1);
    assert!(owner_refusals(quiet.row()).is_empty());
}

fn sealed_row(store: &mut Store, hour: i32) -> Prepared {
    let mut snapshot = Snapshot::new(0);
    store.seal(&mut snapshot, boundary(7, hour)).unwrap();
    snapshot.prepare_pack().unwrap()
}

fn token(thread: u32, seq: u32) -> u64 {
    (u64::from(thread) << 32) | u64::from(seq)
}

#[test]
fn abandoned_detour_witnesses_are_dropped_and_refused_at_the_next_boundary() {
    let _globals = crate::event_feed_observer::test_globals();
    use crate::script_event_observer::staging::Witness;
    let mut store = ready(8);
    store.prepare_decisions(4).unwrap();
    store
        .stage_witness(token(1, 1), Witness::Selected { instance: 1 })
        .unwrap();
    assert_eq!(store.staged_live(), 1);
    let row = pack(&mut store, boundary(7, 1));
    assert_eq!(store.staged_live(), 0);
    assert_eq!(
        row.row().failure.as_deref(),
        Some(WITNESS_ABANDONED.as_bytes())
    );
    assert_eq!(row.row().counts.unwrap().rejected, 1);
    store.acknowledged(row.publication());
    store
        .stage_witness(token(2, 1), Witness::Selected { instance: 2 })
        .unwrap();
    assert_eq!(
        store.take_staged(token(2, 1), None),
        Ok(Some(Witness::Selected { instance: 2 }))
    );
    let clean = pack(&mut store, boundary(7, 2));
    assert!(clean.row().failure.is_none());
}

#[test]
fn published_removals_and_refusals_read_the_current_recipient_not_the_baseline_metadata() {
    let _globals = crate::event_feed_observer::test_globals();
    let mut image = owners_image(1);
    delayed_timer(&mut image, 0xd0000, 1);
    delayed_queue(&mut image, &[0xd0000]);
    let mut store = census_store(64);
    let baseline = census_hour(&mut store, &image, 1, &CENSUS);
    let timer = baseline
        .row()
        .events
        .iter()
        .find(|event| {
            matches!(
                event.script.and_then(|script| script.change),
                Some(EventFeedScriptChange::DelayedStored { .. })
            )
        })
        .unwrap();
    assert_eq!(timer.target.instance, TARGET_OWNER.instance);
    let label = timer.script.unwrap().instance;
    store.acknowledged(baseline.publication());
    image.d(GAME + cgame_state::CURRENT_HOUR, 2);
    image.d(TARGET + ccountry::SURRENDER_TARGET, 99);
    image.q(TARGET_STATUS, BASE + 1);
    let world = native::provenance::World::new(&image, BASE).unwrap();
    store
        .script_known(
            &image,
            BASE,
            7,
            2,
            delayed::step(&world, &image, TARGET, 1, false).unwrap(),
        )
        .unwrap();
    store
        .delayed_removed(&world, &image, BASE, 7, 0xd0000, Some((TARGET, 7)), true)
        .unwrap();
    store
        .script_known(
            &image,
            BASE,
            7,
            2,
            delayed::step(&world, &image, TARGET, 0, true).unwrap(),
        )
        .unwrap();
    delayed_queue(&mut image, &[]);
    store.decisions.revoke();
    let published = census_hour(&mut store, &image, 2, &CENSUS);
    let removal = published
        .row()
        .events
        .iter()
        .find(|event| {
            matches!(
                event.script.and_then(|script| script.change),
                Some(EventFeedScriptChange::DelayedRemoved { .. })
            )
        })
        .unwrap();
    assert_eq!(removal.target.instance, 99);
    assert_eq!(removal.script.unwrap().instance, label);
    assert_eq!(owner_refusals(published.row())[0].0.instance, 99);
    assert_eq!(timer.target.instance, TARGET_OWNER.instance);
    let mut state = replay_data::event_feed_rows::ScriptEventState::default();
    state.observe(baseline.row()).unwrap();
    state.observe(published.row()).unwrap();
    assert!(state.delayed(TARGET_OWNER).unwrap().is_empty());
    assert!(state.decisions(TARGET_OWNER).is_err());
}
