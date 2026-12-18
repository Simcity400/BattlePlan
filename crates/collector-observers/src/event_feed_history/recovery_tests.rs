use super::*;
use crate::event_feed_history::recovery::PreparedOwner;
use engine_decisions::{cdecision, cdecision_cooldown, cdecision_status, decision_runtime};

fn populated_cohort(countries: usize) -> (WarImage, Vec<engine_native_memory::country_identity::Country>) {
    let mut image = owners_image(1);
    let roster = 0x2000000;
    let links = 0x2100000;
    let definition = 0x2200000;
    let text = 0x2210000;
    image.array(GAME + cgame_state::COUNTRIES, roster, countries as u32 + 1);
    image.array(
        GAME + cgame_state::COUNTRY_LINKS,
        links,
        countries as u32 + 1,
    );
    image.q(roster, 0x10000);
    image.d(links, 0);
    image.q(definition, BASE + cdecision::VTABLE_RVA.0);
    image.bytes(definition + decision_runtime::PERMANENT, &[1]);
    let token = b"synthetic_definition_with_owned_worker_side_token_payload";
    image.bytes(text, token);
    image.bytes(text + token.len(), &[0]);
    let mut header = [0; 32];
    header[..8].copy_from_slice(&(text as u64).to_le_bytes());
    header[16..24].copy_from_slice(&(token.len() as u64).to_le_bytes());
    header[24..32].copy_from_slice(&(token.len() as u64).to_le_bytes());
    image.bytes(definition + cdecision::TOKEN, &header);
    let mut owners = Vec::with_capacity(countries);
    for slot in 0..countries {
        let id = slot as u32 + 1;
        let pointer = 0x3000000 + slot * 0x4000;
        let status = pointer + 0x2000;
        image.q(roster + id as usize * 8, pointer);
        image.d(links + id as usize * 4, id);
        image.q(pointer, BASE + ccountry::VTABLE_RVA.0);
        image.d(pointer + ccountry::ID, id);
        image.d(pointer + ccountry::SURRENDER_TARGET, id + 1000);
        image.decisions(pointer, status);
        image.array(pointer + ccountry::DELAYED_EVENTS, 0, 0);
        image.array(
            status + cdecision_status::DECISIONS_TAKEN,
            pointer + 0x2600,
            8,
        );
        for n in 0..8 {
            image.q(pointer + 0x2600 + n * 8, definition);
        }
        image.array(status + cdecision_status::RE_ENABLE, pointer + 0x2640, 2);
        for n in 0..2 {
            let member = pointer + 0x3000 + n * 0x40;
            image.q(pointer + 0x2640 + n * 8, member);
            image.q(member, BASE + cdecision_cooldown::VTABLE_RVA.0);
            image.q(member + cdecision_cooldown::DEFINITION, definition);
            image.d(
                member + cdecision_cooldown::DAYS,
                (-7_i32 - n as i32) as u32,
            );
        }
        if slot < 258 {
            let item = pointer + 0x2800;
            match slot % 3 {
                0 => {
                    image.array(status + cdecision_status::RANDOM_ITEMS, item, 1);
                    image.q(item + cdecision_status::RANDOM_ITEM_DEFINITION, definition);
                    image.d(item + cdecision_status::RANDOM_ITEM_TARGET, 1);
                    image.d(item + cdecision_status::RANDOM_ITEM_SEED, 17);
                }
                1 => {
                    image.array(status + decision_runtime::CANDIDATE_HEADERS[0], item, 1);
                    image.q(item + decision_runtime::CANDIDATE_DEFINITION, definition);
                    image.d(item, 1);
                    image.d(item + decision_runtime::CANDIDATE_ROOT, 1);
                }
                _ => {
                    image.array(pointer + decision_runtime::IGNORED_TOKENS, item, 1);
                    image.bytes(item, &header);
                }
            }
        }
        if slot < 3 {
            let timer = pointer + 0x2b00;
            image.array(pointer + ccountry::DELAYED_EVENTS, pointer + 0x2a00, 1);
            image.q(pointer + 0x2a00, timer);
            delayed_timer(&mut image, timer, -9);
        }
        owners.push(engine_native_memory::country_identity::Country {
            pointer,
            canonical_slot: id,
            id,
        });
    }
    (image, owners)
}

fn populated_recovery(countries: usize) {
    let _globals = crate::event_feed_observer::test_globals();
    collector_primitives::country_slots::note_slots(countries + 1);
    let (image, owners) = populated_cohort(countries);
    let mut store = census_store(4096);
    store
        .prepare_boundary(boundary(7, 1), Some((&image, BASE)))
        .unwrap();
    let epoch = store.begin_recovery(7, GAME).unwrap();
    let mut all_labels = std::collections::BTreeSet::new();
    for (slot, country) in owners.iter().copied().enumerate() {
        let work = store.owner_work(&image, BASE, 7, GAME, 1, country);
        assert_eq!(work, [true; 2]);
        let before = store.entries.len();
        let emissions = 13 + usize::from(slot < 258) + 2 * usize::from(slot < 3);
        for registry in [OwnerRegistry::Decisions, OwnerRegistry::Delayed] {
            let mut selected = [false; 2];
            selected[registry as usize] = true;
            let mut plan =
                PreparedOwner::read(&image, BASE, 7, GAME, 1, country, selected).unwrap();
            let preceding = store.entries.len();
            let demand = store.prepare_owner_demand(&plan);
            assert!(demand[0] > preceding);
            crate::event_feed_observer::presize_owner_for_test(&mut store, &plan);
            crate::test_support::with_allocations_denied(|| {
                store
                    .publish_owner(&NoReads, BASE, 7, 1, &mut plan)
                    .unwrap();
            });
            assert!(store.entry_demand > store.entries.len());
        }
        assert_eq!(store.entries.len(), before + emissions);
        assert_eq!(store.counts.rejected, 0);
        assert!(store.failure.is_none());
        for entry in &store.entries[before..] {
            let script = entry.event.script.unwrap();
            if matches!(script.change, Some(EventFeedScriptChange::Decision(change)) if change.operation == replay_data::event_feed_rows::decisions::Operation::Store)
            {
                assert!(all_labels.insert(script.instance.unwrap()));
            }
        }
    }
    store.finish_recovery(7, epoch, true);
    assert!(!crate::event_feed_observer::recovery_pending());
    let row = sealed_row(&mut store, 1);
    let expected = 6 + 13 * countries + countries.min(258) + 2 * countries.min(3);
    assert_eq!(row.row().events.len(), expected);
    if countries == 439 {
        assert_eq!(expected, 5977);
    }
    assert!(expected > 4096);
    assert_eq!(row.row().coverage, EventFeedCoverage::Complete);
    assert_eq!(certifying_markers(row.row()), (countries, countries));
    let mut state = replay_data::event_feed_rows::ScriptEventState::default();
    state.observe(row.row()).unwrap();
    for (slot, country) in owners.iter().enumerate() {
        let owner = EventFeedCountry {
            reference: country.id,
            id: country.id,
            instance: country.id + 1000,
        };
        let decisions = state.decisions(owner).unwrap();
        assert_eq!(decisions.members(0).unwrap().len(), 8);
        assert_eq!(decisions.members(1).unwrap().len(), 2);
        assert_eq!(state.delayed(owner).unwrap().len(), usize::from(slot < 3));
    }
    assert_eq!(all_labels.len(), 10 * countries);
}

#[test]
fn prepared_owner_recovery_covers_the_live_439_owner_5977_emission_cohort() {
    populated_recovery(439);
}

