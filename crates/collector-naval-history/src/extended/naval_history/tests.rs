use super::*;

#[test]
fn railway_optional_projection_status_and_failed_growth_keep_their_domains() {
    use crailway_manager::fresh_inputs::{RailwayBuildingRow, RailwayBuildingState};
    let mut captured = Captured::vacant();
    captured.cooldowns.rows = vec![
        cprovince_railway_info::Row {
            province: 7,
            cooldown_ticks: 9,
            building_bound: true,
        },
        cprovince_railway_info::Row {
            province: 3,
            cooldown_ticks: 0,
            building_bound: false,
        },
        cprovince_railway_info::Row {
            province: 1,
            cooldown_ticks: -1,
            building_bound: true,
        },
    ];
    captured.cooldowns.outcome = Outcome::Rows { len: 3 };
    captured.rail_buildings.rows = vec![
        RailwayBuildingRow {
            province: 1,
            building: Err("rail health unreadable"),
            ..Default::default()
        },
        RailwayBuildingRow {
            province: 3,
            building: Ok(Some(RailwayBuildingState { building: None })),
            ..Default::default()
        },
        RailwayBuildingRow {
            province: 7,
            building: Ok(None),
            ..Default::default()
        },
    ];
    captured.rail_buildings.outcome = Outcome::Rows { len: 3 };
    captured.rail_buildings_required = 5;
    let tables = captured.tables();
    let TableView::Complete(TableRows::RailCooldowns(cooldowns)) = &tables[2] else {
        panic!("cooldowns were denied by an optional field");
    };
    assert_eq!(
        cooldowns.iter().map(|row| row.province).collect::<Vec<_>>(),
        [1, 3, 7]
    );
    assert_eq!(cooldowns[0].cooldown_ticks, -1);
    assert_eq!(cooldowns[0].building, rows::Recorded::Value(None));
    assert_eq!(
        cooldowns[1].building,
        rows::Recorded::Value(Some(rows::RailwayBuildingState { building: None }))
    );
    assert_eq!(cooldowns[2].building, rows::Recorded::Value(None));
    assert_eq!(
        cooldowns.iter().map(|row| row.building_bound).collect::<Vec<_>>(),
        [true, false, true].map(|bound| rows::Recorded::Value(Some(bound)))
    );
    captured.fail_late_capture(0, false, "late worker failed");
    assert_eq!(captured.rail_buildings_required, 5);
    assert_eq!(captured.railway_building(3), None);
    let mut capacity = Capacities {
        rows: [0; N],
        theatre_names: 0,
        sunk_names: 0,
        orders_sources: 0,
        wing_sources: 0,
        roster_scratch: 0,
        rail_levels: 0,
    };
    captured.grow(&mut capacity);
    assert!(capacity.rows[2] >= 5);
    assert_eq!(captured.cooldowns.rows.len(), capacity.rows[2]);
    assert_eq!(captured.rail_buildings.rows.len(), capacity.rows[2]);
    captured.reset();
    assert_eq!(captured.rail_buildings_required, 0);
    assert_eq!(captured.railway_building(3), None);
}

fn owned_failure_fixture() -> Captured {
    Captured::with_capacities(&Capacities {
        rows: [1; N],
        theatre_names: 8,
        sunk_names: 8,
        orders_sources: 1,
        wing_sources: 1,
        roster_scratch: 8,
        rail_levels: 0,
    })
}

#[test]
fn oob_theatre_dedup_keeps_first_occurrences_in_root_order() {
    let first_seen = |values: &[usize]| {
        let mut seen = Vec::new();
        for &value in values {
            if !seen.contains(&value) {
                seen.push(value);
            }
        }
        seen
    };
    for values in [
        vec![],
        vec![7],
        vec![7, 7, 7],
        vec![0x30, 0x10, 0x30, 0x20, 0x10, 0x40, 0x20],
        vec![5, 4, 3, 2, 1, 1, 2, 3, 4, 5],
        (0..500).map(|i| (i * 7919) % 97 * 0x40).collect(),
    ] {
        let mut deduped = values.clone();
        let mut positions = Vec::with_capacity(values.len());
        let capacity = positions.capacity();
        dedup_first_seen(&mut deduped, &mut positions);
        assert_eq!(deduped, first_seen(&values));
        assert_eq!(positions.capacity(), capacity);
    }
}

#[test]
fn owned_supremacy_and_sunk_failures_are_table_local() {
    let mut captured = owned_failure_fixture();
    captured.raw_mode = true;
    captured.supremacy_raw_mode = true;
    captured.sunk_raw_mode = true;
    captured.supremacy.outcome = Outcome::Rows { len: 1 };
    captured.sunk.outcome = Outcome::Rows { len: 1 };
    captured.convoys.outcome = Outcome::Rows { len: 1 };
    captured.sunk_names.len = 4;
    captured.sunk_names.required = 9;
    let bytes = captured.allocated_bytes();
    captured.fail_supremacy_capture("supremacy worker failed");
    assert_eq!(
        captured.supremacy.outcome,
        Outcome::Unavailable {
            reason: "supremacy worker failed"
        }
    );
    assert!(!captured.supremacy_raw_mode);
    assert!(captured.sunk_raw_mode && captured.raw_mode);
    assert_eq!(captured.sunk.outcome, Outcome::Rows { len: 1 });
    captured.fail_sunk_capture("sunk worker failed");
    assert_eq!(
        captured.sunk.outcome,
        Outcome::Unavailable {
            reason: "sunk worker failed"
        }
    );
    assert_eq!(
        (captured.sunk_names.len, captured.sunk_names.required),
        (0, 0)
    );
    assert!(!captured.sunk_raw_mode && captured.raw_mode);
    assert_eq!(captured.convoys.outcome, Outcome::Rows { len: 1 });
    assert_eq!(captured.allocated_bytes(), bytes);
}

fn small() -> Captured {
    Captured::with_capacities(&Capacities {
        rows: [2; N],
        theatre_names: 32,
        sunk_names: 32,
        orders_sources: 2,
        wing_sources: 2,
        roster_scratch: 8,
        rail_levels: 0,
    })
}

#[test]
fn primary_membership_rejects_omissions_duplicates_and_incomplete_censuses() {
    let link = |row: &(u64, u64)| *row;
    let first_id = 0x1234_5678_0000_0035;
    let second_id = 0x9abc_def0_0000_0035;
    let group = 0xfedc_ba98_0000_004e;
    let rows = [(second_id, group), (first_id, group)];
    let sources = [(first_id, group), (42, 0), (second_id, group)];
    let full = Outcome::Rows { len: 2 };
    let census = Outcome::Rows { len: 3 };
    assert!(membership_issue(full, &rows, link, census, &sources, link).is_none());
    for bad in [
        vec![(first_id, group)],
        vec![(first_id, group), (first_id, group)],
        vec![(first_id, group), (second_id, group ^ (1_u64 << 32))],
    ] {
        let outcome = Outcome::Rows { len: bad.len() };
        assert!(membership_issue(outcome, &bad, link, census, &sources, link).is_some());
    }
    let partial = Outcome::Truncated {
        len: 2,
        unread_rows: 1,
    };
    assert!(membership_issue(full, &rows, link, partial, &sources, link).is_some());
    assert!(
        membership_issue(full, &rows, link, Outcome::Rows { len: 4 }, &sources, link).is_some()
    );
}

#[test]
fn primary_name_ranges_preserve_bytes_and_refuse_invalid_extents() {
    let mut rows = CaptureRows::<ctheater_group::Row>::new(1);
    rows.outcome = Outcome::Rows { len: 1 };
    rows.rows[0] = ctheater_group::Row {
        id: u64::MAX,
        priority: -1,
        name_start: 0,
        name_len: 2,
        ..Default::default()
    };
    let name = |row: &ctheater_group::Row| (row.name_start, row.name_len);
    assert!(valid_named(rows.outcome, &rows.rows, Some(b"ab"), name));
    assert!(!valid_named(rows.outcome, &rows.rows, Some(b"a"), name));
    rows.rows[0].name_start = usize::MAX;
    assert!(!valid_named(rows.outcome, &rows.rows, Some(b"ab"), name));
}

#[test]
fn sunk_history_preserves_duplicate_records_and_never_publishes_a_prefix() {
    let mut captured = small();
    captured.sunk.outcome = Outcome::Rows { len: 2 };
    captured.sunk_names.first[..2].copy_from_slice(&[0xff, 0]);
    captured.sunk_names.len = 2;
    captured.sunk_names.required = 2;
    captured.sunk.rows[0].ship_name = csunk_ship_info::TextRange { start: 0, len: 2 };
    captured.sunk.rows[0].victim_equipment_variant = u64::MAX;
    captured.sunk.rows[1] = captured.sunk.rows[0];
    let TableView::Complete(TableRows::SunkShips(rows)) = captured.sunk_table() else {
        panic!("complete sequence expected");
    };
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].entries.len(), 2);
    assert_eq!(rows[0].entries[0], rows[0].entries[1]);
    assert_eq!(rows[0].entries[0].ship_name, [0xff, 0]);
    captured.sunk.outcome = Outcome::Truncated {
        len: 2,
        unread_rows: 1,
    };
    assert_eq!(
        captured.outcomes()[13],
        Outcome::Truncated {
            len: 0,
            unread_rows: 1
        }
    );
    assert_eq!(
        captured.sunk_table(),
        TableView::Truncated {
            rows: TableRows::SunkShips(Vec::new()),
            missing: 1
        }
    );
    captured.sunk.outcome = Outcome::Rows { len: 2 };
    captured.sunk.rows[0].ship_name.start = usize::MAX;
    assert!(matches!(
        captured.sunk_table(),
        TableView::Unavailable { .. }
    ));
}

#[test]
fn hourly_land_theatre_headers_need_no_daily_details_or_wing_storage() {
    use super::naval_test_kit as kit;
    struct NoTheatreDetails<'a>(engine_native_memory::memory::SliceMemory<'a>);
    impl Memory for NoTheatreDetails<'_> {
        fn copy(&self, address: usize, bytes: &mut [u8]) -> bool {
            assert_ne!(address, kit::THEATRE + ctheatre::THEATER_GROUP_DATA);
            assert_ne!(address, kit::C0 + engine_native::ccountry::AIR_THEATRES);
            self.0.copy(address, bytes)
        }
    }
    let bytes = kit::fixture();
    let expected = kit::direct(&kit::memory(&bytes));
    let memory = NoTheatreDetails(kit::memory(&bytes));
    let mut job = NavalJob::fixture();
    job.wing_sources = Vec::new();
    let mut captured = Captured::with_capacities(&Capacities {
        rows: [8; N],
        theatre_names: 0,
        sunk_names: 0,
        orders_sources: 0,
        wing_sources: 0,
        roster_scratch: 0,
        rail_levels: 0,
    });
    for hour in (0..24).filter(|hour| *hour != 13) {
        job.clear();
        captured.prepare_hour(hour, false);
        let copy = copy_naval_refresh(
            &memory,
            NavalCopyContext {
                base: kit::BASE,
                game_state: kit::GAME_STATE,
                hour,
                force_full: false,
            },
            &mut job,
        );
        assert!(copy.raw_ok && !job.grow_for_next());
        let mut ticks = [0; NAVAL_PACK_N];
        decode_naval_payload(&mut captured, kit::BASE, &job, &mut ticks);
        assert_eq!(captured.land.outcome, expected.land_outcome);
        assert_eq!(
            &captured.land.rows[..captured.land.outcome.len()],
            &expected.land[..expected.land_outcome.len()]
        );
        assert_eq!(&captured.outcomes()[5..10], &[SKIPPED; 5]);
        assert_eq!(captured.wing_sources.outcome, SKIPPED);
        assert_eq!(captured.groups.outcome, expected.oob_groups_outcome);
        assert_eq!(captured.group_members.outcome, expected.oob_members_outcome);
        assert_eq!(
            captured.group_children.outcome,
            expected.oob_children_outcome
        );
        let len = captured.groups.outcome.len();
        assert_eq!(&captured.groups.rows[..len], &expected.oob_groups[..len]);
        captured.fail_naval_capture("worker failed");
        assert_eq!(
            captured.land.outcome,
            Outcome::Unavailable {
                reason: "worker failed"
            }
        );
        assert_eq!(&captured.outcomes()[5..10], &[SKIPPED; 5]);
        assert_eq!(
            captured.groups.outcome,
            Outcome::Unavailable {
                reason: "worker failed"
            }
        );
    }
}

#[test]
fn hourly_land_theatre_owner_fault_does_not_publish_a_header() {
    use super::naval_test_kit as kit;
    let mut bytes = kit::fixture();
    bytes[kit::THEATRE + ctheatre::OWNER..kit::THEATRE + ctheatre::OWNER + 4].fill(0);
    let memory = kit::memory(&bytes);
    let mut job = NavalJob::fixture();
    let copy = copy_naval_refresh(
        &memory,
        NavalCopyContext {
            base: kit::BASE,
            game_state: kit::GAME_STATE,
            hour: 1,
            force_full: false,
        },
        &mut job,
    );
    assert!(copy.raw_ok);
    let mut captured = Captured::with_capacities(&Capacities::fixture());
    captured.prepare_hour(1, false);
    decode_naval_payload(&mut captured, kit::BASE, &job, &mut [0; NAVAL_PACK_N]);
    assert!(matches!(captured.land.outcome, Outcome::Unavailable { .. }));
    assert_eq!(&captured.outcomes()[5..10], &[SKIPPED; 5]);
}

#[test]
fn naval_split_copy_matches_direct_walk() {
    use super::naval_test_kit as kit;
    let bytes = kit::fixture();
    let memory = kit::memory(&bytes);
    let direct = kit::direct(&memory);
    let (split, report, _) = kit::split(&memory);
    assert!(report.raw_ok);
    kit::assert_matches_direct(&split, &direct);
    assert_eq!(split.land_outcome, Outcome::Rows { len: 1 });
    assert_eq!(split.members_outcome, Outcome::Rows { len: 2 });
    assert_eq!(split.groups_outcome, Outcome::Rows { len: 1 });
}

#[test]
fn supremacy_split_copy_matches_direct_walk() {
    use super::supremacy_test_kit as kit;
    use engine_native_memory::memory::{CountedMemory, ReadCounts};
    let bytes = kit::fixture();
    let memory = kit::memory(&bytes);
    let direct = kit::direct(&memory);
    let memory = CountedMemory::new(memory);
    let capture = read_accounting::Capture::new();
    let (split, report, mut job) = kit::split(&memory);
    let counts = capture.finish();
    assert!(report.raw_ok);
    kit::assert_matches_direct(&split, &direct);
    assert_eq!(split.outcome, Outcome::Rows { len: 2 });
    assert_eq!(split.rows[0].country, u32::MAX);
    assert_eq!(split.rows[0].current, 1000);
    assert_eq!(split.rows[1].country, 1);
    let anchor = TableId::NavalSupremacy;
    let mut expected = read_accounting::ZERO;
    expected[anchor.index()] = ReadCounts {
        copy_calls: 2,
        record_calls: 3,
        spans: 9,
        bytes: 260,
        ..ReadCounts::ZERO
    };
    assert_eq!(counts, expected);
    let mut refreshes = 0;
    for hour in 0..24 {
        if replay_data::cadence::is_refresh(anchor, hour) {
            refreshes += 1;
            continue;
        }
        let capture = read_accounting::Capture::new();
        let skipped = copy_supremacy_refresh(
            &memory,
            SupremacyCopyContext {
                base: kit::BASE,
                game_state: kit::GAME_STATE,
                hour,
                force_full: false,
            },
            &mut job,
        );
        assert_eq!(capture.finish(), read_accounting::ZERO);
        assert!(!skipped.raw_ok && !job.grow_for_next());
        assert_eq!(skipped.copy_ticks, [0]);
    }
    assert_eq!(refreshes, 1);
    let measured = counts[anchor.index()];
    let per_refresh = [
        measured.copy_calls,
        measured.scattered_calls,
        measured.record_calls,
        measured.plan_calls,
        measured.spans,
        measured.bytes,
    ];
    println!(
        "daily_fixture cohort=supremacy_split_copy_matches_direct_walk anchor={anchor:?} counters=[copy,scattered,records,plans,spans,bytes] per_refresh={per_refresh:?} before_24h={:?} after_24h={per_refresh:?} basis=unchanged_refresh_x_24_legacy_hourly_vs_1_daily",
        per_refresh.map(|value| value * 24)
    );
}

#[test]
fn sunk_split_copy_matches_direct_walk() {
    use super::sunk_test_kit as kit;
    use engine_native_memory::memory::{CountedMemory, ReadCounts};
    let bytes = kit::fixture();
    let memory = kit::memory(&bytes);
    let direct = kit::direct(&memory);
    let memory = CountedMemory::new(memory);
    let capture = read_accounting::Capture::new();
    let (split, report, mut job) = kit::split(&memory);
    let counts = capture.finish();
    assert!(report.raw_ok);
    kit::assert_matches_direct(&split, &direct);
    assert_eq!(split.outcome, Outcome::Rows { len: 2 });
    assert_eq!(split.rows[0].victim_country, 3);
    assert_eq!(split.rows[0].province, 77);
    assert_eq!(split.rows[0].attribution_class_present, 1);
    assert_eq!(split.rows[1].victim_country, 5);
    assert_eq!(split.rows[1].province_present, 0);
    assert_eq!(split.rows[1].attribution_class_present, 0);
    let anchor = TableId::SunkShips;
    let mut expected = read_accounting::ZERO;
    expected[anchor.index()] = ReadCounts {
        copy_calls: 24,
        spans: 24,
        bytes: 585,
        ..ReadCounts::ZERO
    };
    assert_eq!(counts, expected);
    let mut refreshes = 0;
    for hour in kit::HOUR..kit::HOUR + 24 {
        if replay_data::cadence::is_refresh(anchor, hour) {
            refreshes += 1;
            continue;
        }
        let capture = read_accounting::Capture::new();
        let skipped = copy_sunk_refresh(
            &memory,
            SunkCopyContext {
                base: kit::BASE,
                game_state: kit::GAME_STATE,
                hour,
                force_full: false,
            },
            &mut job,
        );
        assert_eq!(capture.finish(), read_accounting::ZERO);
        assert!(!skipped.raw_ok && !job.grow_for_next());
        assert_eq!(skipped.copy_ticks, [0]);
    }
    assert_eq!(refreshes, 1);
    let measured = counts[anchor.index()];
    let per_refresh = [
        measured.copy_calls,
        measured.scattered_calls,
        measured.record_calls,
        measured.plan_calls,
        measured.spans,
        measured.bytes,
    ];
    println!(
        "daily_fixture cohort=sunk_split_copy_matches_direct_walk anchor={anchor:?} counters=[copy,scattered,records,plans,spans,bytes] per_refresh={per_refresh:?} before_24h={:?} after_24h={per_refresh:?} basis=unchanged_refresh_x_24_legacy_hourly_vs_1_daily",
        per_refresh.map(|value| value * 24)
    );
}
