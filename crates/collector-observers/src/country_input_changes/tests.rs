use super::*;
use std::cell::Cell;

fn take(domain: &Domain, table: Table) -> (Option<u64>, Vec<usize>) {
    let mut ids = Vec::new();
    let epoch = domain.take(table, &mut |id| ids.push(id));
    (epoch, ids)
}

fn site(name: &str) -> usize {
    MUTATIONS
        .iter()
        .position(|(site, _, _)| site.name == name)
        .unwrap()
}

fn put(bytes: &mut [u8], at: usize, value: u64) {
    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn country(id: u32) -> Box<[u8; 0x1000]> {
    let mut bytes = Box::new([0_u8; 0x1000]);
    put_u32(&mut bytes[..], engine_native::ccountry::ID, id);
    bytes
}

#[test]
fn a_site_marks_its_country_in_the_tables_it_reaches() {
    let domain = Domain::enabled(64);
    let country = country(5);
    let first = country.as_ptr() as usize;
    let stability = take(&domain, Table::Stability).0;
    let research = take(&domain, Table::Research).0;
    assert!(stability.is_some() && research.is_some());
    drop(domain.notify(site("add_stability"), first, 0));
    assert_eq!(take(&domain, Table::Stability), (stability, vec![5]));
    assert_eq!(take(&domain, Table::Research), (research, vec![]));
    let technologies = take(&domain, Table::Technologies).0;
    drop(domain.notify(site("recalculate_modifiers"), first, 0));
    assert_eq!(take(&domain, Table::Stability), (stability, vec![5]));
    assert_eq!(take(&domain, Table::Research), (research, vec![5]));
    assert_eq!(take(&domain, Table::Technologies), (technologies, vec![]));
    drop(domain.notify(site("add_air_statistic"), first, 3));
    assert_eq!(take(&domain, Table::Stability), (stability, vec![]));
    drop(domain.notify(site("add_air_statistic"), first, 1));
    assert_eq!(take(&domain, Table::Stability), (stability, vec![5]));
    assert_eq!(take(&domain, Table::Stability), (stability, vec![]));
    assert_eq!(domain.calls.total(site("add_air_statistic")), 2);
}

#[test]
fn a_writer_naming_no_country_moves_the_epoch_of_its_tables_only() {
    let domain = Domain::enabled(64);
    let stability = take(&domain, Table::Stability).0;
    let research = take(&domain, Table::Research).0;
    drop(domain.notify(site("add_war_support"), 0, 0));
    assert_eq!(domain.unnamed.load(Ordering::Relaxed), 1);
    let moved = take(&domain, Table::Stability).0;
    assert!(moved.is_some() && moved != stability);
    assert_eq!(take(&domain, Table::Research).0, research);
    drop(domain.notify(site("become_exiled"), 0, 0));
    assert_ne!(take(&domain, Table::Stability).0, moved);
    drop(domain.notify(site("register_license"), 0, 0));
    assert_ne!(take(&domain, Table::Research).0, research);
    assert_eq!(domain.unnamed.load(Ordering::Relaxed), 1);
}

#[test]
fn a_shared_level_marks_every_country_sharing_research_over_its_call() {
    let domain = Domain::enabled(64);
    let mut own = country(9);
    let member = country(11);
    let mut diplomacy = Box::new([0_u8; 0x400]);
    let mut faction = Box::new([0_u8; 0x100]);
    let members = Box::new([own.as_ptr() as u64, member.as_ptr() as u64]);
    let mut status = Box::new([0_u8; 0x200]);
    put(
        &mut own[..],
        engine_native::ccountry::DIPLOMACY_STATUS,
        diplomacy.as_ptr() as u64,
    );
    put(
        &mut diplomacy[..],
        engine_native_parts::cdiplomacy_status_layout::FACTION,
        faction.as_ptr() as u64,
    );
    put(
        &mut faction[..],
        engine_native::cfaction::MEMBERS,
        members.as_ptr() as u64,
    );
    put_u32(&mut faction[..], engine_native::cfaction::MEMBERS + 8, 2);
    put_u32(&mut faction[..], engine_native::cfaction::MEMBERS + 12, 2);
    put(
        &mut status[..],
        engine_research::ctechnology_status::COUNTRY,
        own.as_ptr() as u64,
    );
    let epoch = take(&domain, Table::Research).0;
    let technologies = take(&domain, Table::Technologies).0;
    let running = domain.notify(site("research_completed"), status.as_ptr() as usize, 0);
    assert_eq!(take(&domain, Table::Research), (None, vec![]));
    assert_eq!(take(&domain, Table::Technologies), (None, vec![]));
    drop(running);
    assert_eq!(take(&domain, Table::Research), (epoch, vec![9, 11]));
    assert_eq!(take(&domain, Table::Technologies), (technologies, vec![9]));
    assert_eq!(take(&domain, Table::Stability).1, Vec::<usize>::new());
    put(
        &mut diplomacy[..],
        engine_native_parts::cdiplomacy_status_layout::FACTION,
        0,
    );
    drop(domain.notify(site("research_completed"), status.as_ptr() as usize, 0));
    assert_eq!(take(&domain, Table::Research), (epoch, vec![9]));
    drop((own, member, diplomacy, faction, members, status));
}

#[test]
fn slot_sync_marks_only_a_changed_roster() {
    let domain = Domain::enabled(64);
    let own = country(3);
    let mut status = Box::new([0_u8; 0x200]);
    put(
        &mut status[..],
        engine_research::ctechnology_status::COUNTRY,
        own.as_ptr() as u64,
    );
    let address = status.as_ptr() as usize;
    let epoch = take(&domain, Table::Research).0;
    let roster = Cell::new(Some([1_u8; 16]));
    assert_eq!(domain.sync(address, &|_: usize| roster.get(), || 7), 7);
    assert_eq!(take(&domain, Table::Research), (epoch, vec![]));
    domain.sync(address, &|_: usize| roster.get(), || {
        roster.set(Some([2; 16]));
        0
    });
    assert_eq!(take(&domain, Table::Research), (epoch, vec![3]));
    roster.set(None);
    domain.sync(address, &|_: usize| roster.get(), || 0);
    assert_eq!(take(&domain, Table::Research), (epoch, vec![3]));
    assert_eq!(domain.resynced.load(Ordering::Relaxed), 1);
    assert_eq!(domain.calls.total(SYNC_RESEARCH_SLOTS), 3);
    drop((own, status));
}

#[test]
fn the_domain_observes_only_with_its_hooks_and_every_forwarder() {
    let domain = Domain::new();
    for set in &domain.sets {
        set.offer(64);
        set.boundary(false);
    }
    domain.hooks.store(true, Ordering::SeqCst);
    for forwarder in &domain.forwarders[1..] {
        forwarder.store(true, Ordering::SeqCst);
    }
    domain.apply();
    assert_eq!(take(&domain, Table::Stability).0, None);
    domain.forwarders[0].store(true, Ordering::SeqCst);
    domain.apply();
    assert!(take(&domain, Table::Stability).0.is_some());
    domain.hooks.store(false, Ordering::SeqCst);
    domain.apply();
    assert_eq!(take(&domain, Table::Research).0, None);
}

#[test]
fn intel_network_writes_count_while_politics_forwards_the_reset() {
    let domain = Domain::enabled(64);
    let country = country(5);
    let first = country.as_ptr() as usize;
    assert_eq!(domain.intel_network_writes(), Some(0));
    assert_eq!(domain.intel_network_resets(), Some(0));
    drop(domain.forward(Forward::ResetCountry, first, 0));
    drop(domain.forward(Forward::Ideas, 0, 0));
    assert_eq!(domain.intel_network_writes(), Some(1));
    assert_eq!(domain.intel_network_resets(), Some(1));
    let running = std::cell::Cell::new(None);
    assert_eq!(
        domain.grow_intel_network(|| {
            running.set(domain.intel_network_writes());
            7
        }),
        7
    );
    assert_eq!(running.get(), Some(2));
    assert_eq!(domain.intel_network_writes(), Some(3));
    assert_eq!(domain.intel_network_resets(), Some(1));
    domain.forwarders[Forwarder::Politics as usize].store(false, Ordering::SeqCst);
    assert_eq!(domain.intel_network_writes(), None);
    assert_eq!(domain.intel_network_resets(), None);
}

#[test]
fn appearance_counter_and_visibility_writers_mark_only_their_set() {
    let domain = Domain::enabled(64);
    let country = country(4);
    let first = country.as_ptr() as usize;
    let tables = [
        Table::Stability,
        Table::Research,
        Table::Technologies,
        Table::Focus,
        Table::Projects,
        Table::Appearance,
        Table::Counters,
        Table::Visibility,
        Table::UnitSpeeds,
    ];
    let epochs: Vec<Option<u64>> = tables.iter().map(|&table| take(&domain, table).0).collect();
    assert!(epochs.iter().all(Option::is_some));
    let marked = |expected: &[Table]| {
        for (&table, &epoch) in tables.iter().zip(&epochs) {
            let ids = if expected.contains(&table) {
                vec![4]
            } else {
                vec![]
            };
            assert_eq!(take(&domain, table), (epoch, ids), "{table:?}");
        }
    };
    domain.write(Table::Appearance, 4);
    marked(&[Table::Appearance]);
    domain.write(Table::Counters, 4);
    marked(&[Table::Counters]);
    for name in [
        "set_cosmetic_tag",
        "copy_country_colors",
        "resolve_graphical_culture",
        "resolve_graphical_culture_2d",
        "rebuild_localized_name",
    ] {
        drop(domain.notify(site(name), first, 0));
        marked(&[Table::Appearance]);
    }
    domain.write(Table::UnitSpeeds, 4);
    marked(&[Table::UnitSpeeds]);
    for name in ["add_army", "remove_army", "refresh_neighbors"] {
        drop(domain.notify(site(name), first, 0));
        marked(&[Table::Counters, Table::UnitSpeeds]);
    }
    drop(domain.notify(site("recalculate_modifiers"), first, 0));
    marked(&[
        Table::Stability,
        Table::Research,
        Table::Counters,
        Table::Visibility,
        Table::UnitSpeeds,
    ]);
    drop(domain.forward(Forward::ResetCountry, first, 0));
    marked(&tables);
    drop(domain.notify(site("reload_mio_policies"), 0, 0));
    for (&table, &epoch) in tables.iter().zip(&epochs) {
        let moved = take(&domain, table).0 != epoch;
        assert_eq!(
            moved,
            matches!(table, Table::Counters | Table::UnitSpeeds),
            "{table:?}"
        );
    }
    domain.write_every(Table::Appearance);
    assert_ne!(take(&domain, Table::Appearance).0, epochs[5]);
    assert_eq!(take(&domain, Table::Counters).1, Vec::<usize>::new());
    drop(country);
}

#[test]
fn the_subject_rebuild_names_its_new_overlord_on_return() {
    let domain = Domain::enabled(64);
    let country = country(8);
    let mut diplomacy = Box::new([0_u8; 0x400]);
    put(
        &mut diplomacy[..],
        engine_native_parts::cdiplomacy_status_layout::COUNTRY,
        country.as_ptr() as u64,
    );
    let receiver = diplomacy.as_ptr() as usize;
    let epoch = take(&domain, Table::Appearance).0;
    drop(domain.notify(site("rebuild_subjects"), receiver, 0));
    assert_eq!(take(&domain, Table::Appearance), (epoch, vec![8]));
    let running = domain.notify(site("rebuild_subjects"), receiver, 0);
    assert_eq!(take(&domain, Table::Appearance), (None, vec![]));
    put_u32(
        &mut diplomacy[..],
        engine_native_parts::cdiplomacy_status_layout::OVERLORD,
        7,
    );
    drop(running);
    let (moved, ids) = take(&domain, Table::Appearance);
    assert!(moved.is_some() && moved != epoch);
    assert_eq!(ids, vec![8]);
    assert_eq!(take(&domain, Table::Counters).1, Vec::<usize>::new());
    drop((country, diplomacy));
}

#[test]
fn only_an_effects_progress_marks_its_country() {
    let domain = Domain::enabled(64);
    let owner = country(7);
    let mut status = Box::new([0_u8; 0x200]);
    put(
        &mut status[..],
        engine_research::ctechnology_status::COUNTRY,
        owner.as_ptr() as u64,
    );
    let mut technology = Box::new([0_u8; 0x200]);
    put(
        &mut technology[..],
        engine_research::ctechnology::STATUS,
        status.as_ptr() as u64,
    );
    let first = technology.as_ptr() as usize;
    let epoch = take(&domain, Table::Technologies).0;
    for source in [0, 1] {
        assert_eq!(domain.research_progress(first, source, || 17), 17);
    }
    assert_eq!(take(&domain, Table::Technologies), (epoch, vec![]));
    domain.research_progress(first, 2, || 0);
    assert_eq!(take(&domain, Table::Technologies), (epoch, vec![7]));
    assert_eq!(domain.calls.total(sites::RESEARCH_PROGRESS), 1);
    drop((owner, status, technology));
}

#[test]
fn faction_accumulator_certificates_cover_recalculation_and_reset_without_consuming_visibility() {
    let domain = Domain::enabled(64);
    let country = country(5);
    let pointer = country.as_ptr() as usize;
    let before = domain.accumulator.sequence(pointer).unwrap();
    let marks = domain.notify(site("recalculate_modifiers"), pointer, 0);
    assert!(domain.accumulator.sequence(pointer).is_none());
    drop(marks);
    let changed = domain.accumulator.sequence(pointer).unwrap();
    assert_ne!(before, changed);
    let marks = domain.forward(Forward::ResetCountry, pointer, 0);
    assert!(domain.accumulator.quiet().is_none());
    drop(marks);
    assert_ne!(domain.accumulator.sequence(pointer), Some(changed));
    let _ = domain.accumulator.sequence(pointer);
    assert_eq!(take(&domain, Table::Visibility).1, vec![5]);
    domain.forwarders[Forwarder::Politics as usize].store(false, Ordering::SeqCst);
    domain.apply();
    assert!(domain.accumulator.quiet().is_none());
}

#[test]
fn startup_country_offer_keeps_the_seed_epoch_and_observes_writes_at_scale() {
    let domain = Domain::new();
    domain.hooks.store(true, Ordering::SeqCst);
    for forwarder in &domain.forwarders {
        forwarder.store(true, Ordering::SeqCst);
    }
    domain.apply();
    assert_eq!(take(&domain, Table::Technologies).0, None);
    domain.offer_countries(1_501);
    domain.boundary(true);
    for table in [
        Table::Technologies,
        Table::Projects,
        Table::Research,
        Table::Focus,
    ] {
        use collector_certificates::slicing::{
            Changed, SliceFingerprints, SliceSelection, select_changed,
        };
        let first = take(&domain, table).0.expect("seed epoch");
        let mut store = SliceFingerprints::new();
        let mut selection = SliceSelection::new();
        let mut changed = Changed::default();
        selection.reset(10, true);
        select_changed(
            &mut selection,
            &mut store,
            &mut changed,
            |visit| domain.take(table, visit),
            0,
        );
        assert!(!changed.certified && selection.force_full);
        domain.boundary(false);
        domain.write(table, 1_500);
        selection.reset(11, false);
        select_changed(
            &mut selection,
            &mut store,
            &mut changed,
            |visit| domain.take(table, visit),
            0,
        );
        assert!(changed.certified && !selection.force_full);
        assert_eq!(changed.marked(), 1);
        assert!(selection.contains(1_500));
        assert_eq!(take(&domain, table), (Some(first), vec![]));
        domain.offer_countries(3_001);
        domain.boundary(false);
        assert_eq!(take(&domain, table), (Some(first), vec![]));
        domain.write(table, 9_000);
        assert_ne!(take(&domain, table).0, Some(first));
    }
}

#[test]
fn scalar_stability_writes_leave_stability_lines_unmarked_while_modifier_writers_mark_both() {
    let domain = Domain::enabled(64);
    let country = country(4);
    let first = country.as_ptr() as usize;
    let stability = take(&domain, Table::Stability).0;
    let lines = take(&domain, Table::StabilityLines).0;
    assert!(stability.is_some() && lines.is_some());
    for name in [
        "add_stability",
        "add_war_support",
        "set_stability",
        "set_war_support",
    ] {
        drop(domain.notify(site(name), first, 0));
        assert_eq!(take(&domain, Table::Stability), (stability, vec![4]), "{name}");
        assert_eq!(take(&domain, Table::StabilityLines), (lines, vec![]), "{name}");
    }
    for name in ["recalculate_modifiers", "weekly_update"] {
        drop(domain.notify(site(name), first, 0));
        assert_eq!(take(&domain, Table::Stability), (stability, vec![4]), "{name}");
        assert_eq!(
            take(&domain, Table::StabilityLines),
            (lines, vec![4]),
            "{name}"
        );
    }
    drop(domain.forward(Forward::ResetCountry, first, 0));
    assert_eq!(take(&domain, Table::Stability), (stability, vec![4]));
    assert_eq!(take(&domain, Table::StabilityLines), (lines, vec![4]));
    drop(country);
}
