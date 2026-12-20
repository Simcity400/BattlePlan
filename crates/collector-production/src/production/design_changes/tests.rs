use super::super::production_rest_test_kit as kit;
use super::*;

pub(super) fn with_store_contended<R: Send>(callback: impl FnOnce() -> R + Send) -> R {
    static WAIT: OnceLock<std::sync::Barrier> = OnceLock::new();
    fn waiting() {
        WAIT.get().unwrap().wait();
    }
    let pause = WAIT.get_or_init(|| std::sync::Barrier::new(2));
    let store = STORE.get().unwrap().lock().unwrap();
    std::thread::scope(|threads| {
        let writer = threads.spawn(|| {
            BEFORE_STORE_WAIT.set(Some(waiting));
            collector_test_support::with_allocations_denied(callback)
        });
        pause.wait();
        drop(store);
        writer.join().unwrap()
    })
}

#[test]
fn a_new_fog_refusal_withdraws_the_earlier_daily_snapshot() {
    let mut capture = super::super::Captured::with_capacities(&Capacities::default());
    capture.variants.definitions.outcome = Outcome::Rows { len: 0 };
    capture.variants.fog.snapshot = Some(std::sync::Arc::new(
        rows::TableRows::DesignObserverContext(vec![rows::DesignObserverContextRow { fog: 1 }]),
    ));
    assert!(capture.design_fog().is_some());
    capture.changes.context_acquired = true;
    capture.changes.fog.snapshot = None;
    capture.changes.fog.order = 2;
    assert!(capture.design_fog().is_none());
    capture.variants.fog.order = 3;
    assert!(capture.design_fog().is_some());
}

#[test]
fn a_skipped_daily_census_keeps_the_hourly_organisation_observation() {
    let mut capture = super::super::Captured::vacant();
    let hour = replay_data::cadence::refresh_slot(TableId::VariantDefinitions).unwrap() as i32;
    let authors = rows::TableRows::DesignOrganisationLiveness(vec![
        rows::DesignOrganisationLivenessRow {
            organisation: 79,
            live: true,
        },
    ]);
    capture.changes.liveness = liveness::Observation {
        admitted: true,
        snapshot: Some(std::sync::Arc::new(authors)),
        ..liveness::Observation::refused()
    };
    capture
        .variants
        .fail(replay_data::cadence::SKIPPED_REASON, hour, false);
    assert!(capture.design_liveness().is_some());

    capture
        .variants
        .fail("variant acquisition failed", hour, false);
    assert!(capture.design_liveness().is_none());
}

pub(super) fn fixture() -> Vec<u8> {
    let mut bytes = kit::fixture();
    for offset in [
        native::DISPLAY_NAME,
        native::VARIANT_NAME,
        native::EXPLICIT_ENTITY,
        native::ICON_OVERRIDE_TOKEN,
    ] {
        let start = kit::VARIANT - kit::BASE + offset;
        bytes[start..start + 32].fill(0);
        bytes[start + 24..start + 32].copy_from_slice(&15_u64.to_le_bytes());
    }
    let at = kit::VARIANT - kit::BASE + native::UPGRADES;
    bytes[at..at + 8].copy_from_slice(
        &(engine_equipment::cequipment_upgrades_instance::VTABLE_RVA.0 as u64).to_le_bytes(),
    );
    bytes
}
#[test]
fn variant_named_sources_keep_country_scope_duplicates_and_owned_values() {
    let mut bytes = fixture();
    let put = |bytes: &mut [u8], address: usize, value: &[u8]| {
        bytes[address - kit::BASE..address - kit::BASE + value.len()].copy_from_slice(value);
    };
    let array = |bytes: &mut [u8], address: usize, data: usize, count: u32| {
        put(bytes, address, &(data as u64).to_le_bytes());
        put(bytes, address + 8, &count.to_le_bytes());
        put(bytes, address + 12, &count.to_le_bytes());
    };
    put(
        &mut bytes,
        kit::VARIANT + native::CREATOR_LINK,
        &2_u32.to_le_bytes(),
    );
    put(
        &mut bytes,
        kit::VARIANT + native::ORIGIN_LINK,
        &2_u32.to_le_bytes(),
    );
    array(&mut bytes, kit::VARIANT + native::NAMED_BONUSES, 0x9000, 4);
    for (index, handle) in [17_u32, 7, u32::MAX, 7].iter().enumerate() {
        put(&mut bytes, 0x9000 + index * 4, &handle.to_le_bytes());
    }
    array(
        &mut bytes,
        0x10000 + native::COUNTRY_NAMED_BONUSES,
        0x9100,
        1,
    );
    put(
        &mut bytes,
        0x9100,
        &(native::NAMED_BONUS_VTABLE_RVA.0 as u64).to_le_bytes(),
    );
    put(
        &mut bytes,
        0x9108,
        &(native::SPECIFIC_BONUS_VTABLE_RVA.0 as u64).to_le_bytes(),
    );
    put(
        &mut bytes,
        0x9100 + native::NAMED_BONUS_HANDLE,
        &7_u32.to_le_bytes(),
    );
    for (offset, text) in [
        (native::NAMED_BONUS_NAME, b"name".as_slice()),
        (native::NAMED_BONUS_DESCRIPTION, b"description".as_slice()),
    ] {
        put(&mut bytes, 0x9100 + offset, text);
        put(
            &mut bytes,
            0x9100 + offset + 16,
            &(text.len() as u64).to_le_bytes(),
        );
        put(&mut bytes, 0x9100 + offset + 24, &15_u64.to_le_bytes());
    }
    array(&mut bytes, 0x9108 + native::BONUS_STATS, 0x9300, 1);
    put(&mut bytes, 0x9300, &5_u32.to_le_bytes());
    put(&mut bytes, 0x9308, &27_000_i64.to_le_bytes());
    struct World<'a>(&'a [u8]);
    impl Memory for World<'_> {
        fn copy(&self, address: usize, output: &mut [u8]) -> bool {
            if address == cgame_state::SINGLETON_RVA.0 && output.len() == 8 {
                output.copy_from_slice(&(kit::BASE as u64).to_le_bytes());
                true
            } else {
                engine_native_memory::memory::SliceMemory {
                    base: kit::BASE,
                    bytes: self.0,
                }
                .copy(address, output)
            }
        }
    }
    let value = snapshot(&World(&bytes), 0, 7, kit::VARIANT, false).unwrap();
    put(&mut bytes, 0x9308, &99_000_i64.to_le_bytes());
    let state = value.definition.design.require("design").unwrap();
    assert_eq!(state.named_bonuses, [17, 7, u32::MAX, 7]);
    assert_eq!(state.named_sources.len(), 2);
    assert_eq!(state.named_sources[0], state.named_sources[1]);
    let dictionary = super::super::bonus_snapshots::snapshot().unwrap().unwrap();
    let source = &dictionary
        .rows::<tables::VariantBonusSnapshots>()
        .unwrap()
        .iter()
        .find(|r| r.id == state.named_sources[0])
        .unwrap()
        .source;
    assert_eq!(
        source.stats,
        [rows::VariantStatEntry {
            index: 5,
            value: 27_000
        }]
    );
    let named = source.named.as_ref().unwrap();
    assert_eq!((named.owner, named.handle), (2, 7));
    assert_eq!(named.name, b"name");
    assert_eq!(named.description, b"description");
}

fn input(hour: i32) -> replay_frame::frame::FrameInput {
    replay_frame::frame::FrameInput {
        branch: 1,
        hour,
        tables: std::array::from_fn(|_| unavailable("fixture table").into()),
        metrics: replay_frame::frame::Metrics::default(),
    }
}

#[test]
fn cold_and_post_gap_keyframes_publish_fresh_designs_or_named_refusals() {
    use std::sync::Arc;
    let bytes = fixture();
    let memory = engine_native_memory::memory::SliceMemory {
        base: kit::BASE,
        bytes: &bytes,
    };
    let registry = [native::RegistryRow::read(&memory, 0, kit::VARIANT).unwrap()];
    let mut captured = super::super::Captured::with_capacities(&kit::capacities());
    let mut encoder = replay_frame::frame::FrameEncoder::new();
    let mut decoder = replay_frame::frame::FrameDecoder::new();
    for hour in [7, 9] {
        captured.variants.reset();
        captured.changes.outcome = Outcome::Unavailable {
            reason: "variant change observer not prepared",
        };
        assert!(matches!(
            captured.design_changes_outcome(),
            Outcome::Unavailable { .. }
        ));
        captured.variants.capture(
            &memory,
            0,
            Sources {
                rows: &registry,
                outcome: Outcome::Rows { len: 1 },
            },
            hour,
            true,
        );
        let mut refused = input(hour);
        for (table, value) in TABLES.into_iter().zip(captured.table_inputs(None)) {
            refused.tables[table.index()] = value;
        }
        replay_frame::frame::FrameEncoder::new()
            .encode_input(refused, true)
            .unwrap();

        captured.variants.baseline_admitted = true;
        captured.variants.dictionary =
            Some(Arc::new(rows::TableRows::VariantBonusSnapshots(vec![
                rows::VariantBonusSnapshotRow::new(1, Default::default()),
            ])));
        captured.variants.fog.snapshot =
            Some(Arc::new(rows::TableRows::DesignObserverContext(vec![
                rows::DesignObserverContextRow { fog: 1 },
            ])));
        captured.variants.liveness = liveness::Observation {
            order: u64::MAX,
            admitted: true,
            snapshot: Some(Arc::new(rows::TableRows::DesignOrganisationLiveness(vec![
                rows::DesignOrganisationLivenessRow {
                    organisation: 79,
                    live: true,
                },
            ]))),
        };
        let mut fresh = input(hour);
        for (table, value) in TABLES.into_iter().zip(captured.table_inputs(None)) {
            fresh.tables[table.index()] = value;
        }
        let wire = encoder.encode_input(fresh, true).unwrap();
        let frame = decoder.apply(&wire).unwrap();
        for table in [
            TableId::VariantDefinitions,
            TableId::VariantModules,
            TableId::VariantStats,
            TableId::VariantUpgrades,
            TableId::VariantChanges,
            TableId::VariantBonusSnapshots,
            TableId::DesignObserverContext,
            TableId::DesignOrganisationLiveness,
        ] {
            assert!(
                matches!(&*frame.tables[table.index()], TableView::Complete(_)),
                "{hour}: {table:?}"
            );
        }
        assert_eq!(
            frame
                .complete::<tables::VariantDefinitions>()
                .unwrap()
                .len(),
            1
        );
        assert!(
            frame
                .complete::<tables::VariantChanges>()
                .unwrap()
                .is_empty()
        );
    }
}

mod concurrency;

#[test]
fn variant_membership_projection_keeps_terminal_rows_and_checks_every_occurrence() {
    let baseline: Vec<_> = (1..=5_000)
        .map(|variant| rows::VariantUpgradeRow {
            variant,
            source_ordinal: 0,
            definition_token: 17,
            level: 1,
        })
        .collect();
    let mut encoder = replay_frame::frame::FrameEncoder::new();
    let mut first = input(0);
    first.tables[TableId::VariantUpgrades.index()] =
        TableView::Complete(rows::TableRows::VariantUpgrades(baseline.clone())).into();
    encoder.encode_input(first, false).unwrap();
    let event = |variant, levels: &[u8]| rows::VariantChangeRow {
        variant,
        snapshot: Some(rows::VariantSnapshot {
            definition: rows::VariantDefinitionRow {
                id: variant,
                ..Default::default()
            }
            .into(),
            upgrades: levels
                .iter()
                .enumerate()
                .map(|(index, &level)| rows::VariantSnapshotUpgrade {
                    ordinal: index as u32,
                    definition_token: 17,
                    level,
                })
                .collect(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let history = [
        event(37, &[2, 3]),
        rows::VariantChangeRow {
            variant: 3,
            removed: true,
            ..Default::default()
        },
        event(37, &[4]),
        event(5_001, &[5, 6]),
        event(2, &[]),
        event(3, &[7]),
    ];
    let make = |snapshot: &rows::VariantSnapshot| {
        engine_allocation::collect_vec(snapshot.upgrades.iter().map(|row| {
            rows::VariantUpgradeRow {
                variant: snapshot.definition.id,
                source_ordinal: row.ordinal,
                definition_token: row.definition_token,
                level: row.level,
            }
        }))
    };
    let mut expected = baseline;
    for event in &history {
        expected.retain(|row| row.variant != event.variant);
        if !event.removed {
            expected.extend(make(event.snapshot.as_ref().unwrap()).unwrap());
        }
    }
    expected.sort_unstable_by_key(rows::RowCodec::key);
    let scratch = crate::projection::ProjectionScratch::default();
    for force in [false, true] {
        let projection = Projection::new(&encoder, 1, 1, force, &scratch);
        let result = apply::<tables::VariantUpgrades>(
            snapshots::History::from_rows(&history),
            Some(&projection),
            |row| row.variant,
            make,
        );
        assert!(
            matches!(result, TableInput::Sampled(TableView::Complete(ref rows))
            if rows.rows::<tables::VariantUpgrades>() == Some(expected.as_slice()))
        );
    }
    let projection = Projection::new(&encoder, 1, 1, true, &scratch);
    let bad = [
        rows::VariantChangeRow {
            variant: 37,
            ..Default::default()
        },
        rows::VariantChangeRow {
            variant: 37,
            removed: true,
            ..Default::default()
        },
    ];
    assert!(
        matches!(apply::<tables::VariantUpgrades>(snapshots::History::from_rows(&bad), Some(&projection), |row| row.variant, make),
        TableInput::Sampled(TableView::Unavailable { reason })
        if reason == "variant changes have an incomplete observation")
    );
}

#[test]
fn reused_definition_edits_keep_intermediate_validation_refusals() {
    let mut encoder = replay_frame::frame::FrameEncoder::new();
    let mut first = input(0);
    first.tables[TableId::VariantDefinitions.index()] =
        TableView::Complete(rows::TableRows::VariantDefinitions(vec![
            rows::VariantDefinitionRow {
                id: 37,
                design: rows::Recorded::Value(std::sync::Arc::new(rows::VariantDesignState::default())),
                ..Default::default()
            },
        ]))
        .into();
    encoder.encode_input(first, false).unwrap();
    let source = |direct| rows::VariantChangeRow {
        variant: 37,
        sources: Some(rows::VariantSourceReferences {
            direct,
            named: Vec::new(),
        }),
        ..Default::default()
    };
    let scratch = crate::projection::ProjectionScratch::default();
    let projection = Projection::new(&encoder, 1, 1, false, &scratch);
    for next in [
        rows::VariantChangeRow {
            variant: 37,
            scalar: Some(Default::default()),
            ..Default::default()
        },
        source(vec![1]),
    ] {
        let scalar = next.scalar.is_some();
        let result = project_definitions(
            snapshots::History::from_rows(&[source(vec![0]), next, source(vec![1])]),
            Some(&projection),
        );
        let expected = if scalar {
            "variant scalar projection allocation failed"
        } else {
            "variant source change allocation failed"
        };
        assert!(
            matches!(result, TableInput::Sampled(TableView::Unavailable { reason })
            if reason == expected)
        );
    }
}

fn burst_definition(id: u64, name: &[u8]) -> rows::VariantDefinitionRow {
    rows::VariantDefinitionRow {
        id,
        display_name: name.to_vec(),
        design: rows::Recorded::Value(std::sync::Arc::new(rows::VariantDesignState::default())),
        ..Default::default()
    }
}

#[test]
fn a_flags_row_naming_flags_its_design_holds_stays_out_of_the_table() {
    let mut baseline: Vec<_> = (1..=3).map(|id| burst_definition(id, b"base")).collect();
    let state = std::sync::Arc::make_mut(baseline[0].design.require_mut("fixture").unwrap());
    [
        state.can_upgrade_type,
        state.can_upgrade_variant,
        state.can_upgrade_modules,
    ] = [1, 0, 1];
    let mut encoder = replay_frame::frame::FrameEncoder::new();
    let mut first = input(0);
    first.tables[TableId::VariantDefinitions.index()] =
        TableView::Complete(rows::TableRows::VariantDefinitions(baseline)).into();
    encoder.encode_input(first, false).unwrap();
    let touch = |variant, held| rows::VariantChangeRow {
        variant,
        flags: Some(held),
        ..Default::default()
    };
    let mut history = vec![
        touch(1, [1, 0, 1]),
        touch(1, [1, 1, 1]),
        touch(1, [1, 1, 1]),
        rows::VariantChangeRow {
            variant: 2,
            snapshot: Some(rows::VariantSnapshot {
                definition: burst_definition(2, b"new").into(),
                stats: vec![Some(0); 10],
                ..Default::default()
            }),
            ..Default::default()
        },
        touch(2, [0, 0, 0]),
        touch(3, [1, 0, 1]),
    ];
    for (index, row) in history.iter_mut().enumerate() {
        row.sequence = index as u64 + 1;
        row.hour = 1;
    }
    let mut captured = Captured::vacant();
    captured.rows = history.clone();
    captured.outcome = Outcome::Rows { len: history.len() };
    let scratch = crate::projection::ProjectionScratch::default();
    let projection = Projection::new(&encoder, 1, 1, false, &scratch);
    for (projection, kept) in [(Some(&projection), &[1, 3, 5][..]), (None, &[0, 1, 3, 5][..])] {
        let kept: Vec<_> = kept.iter().map(|&at: &usize| history[at].clone()).collect();
        assert!(
            matches!(captured.table_input(projection), TableInput::Sampled(TableView::Complete(rows))
            if rows.rows::<tables::VariantChanges>() == Some(kept.as_slice()))
        );
    }
}

#[test]
fn membership_projection_refuses_intermediate_unknown_and_incomplete_occurrences() {
    let mut encoder = replay_frame::frame::FrameEncoder::new();
    let mut first = input(0);
    first.tables[TableId::VariantDefinitions.index()] = TableView::Complete(
        rows::TableRows::VariantDefinitions(vec![burst_definition(1, b"base")]),
    )
    .into();
    encoder.encode_input(first, false).unwrap();
    let snapshot = |id| rows::VariantChangeRow {
        variant: id,
        snapshot: Some(rows::VariantSnapshot {
            definition: burst_definition(id, b"new").into(),
            stats: vec![Some(0); 10],
            ..Default::default()
        }),
        ..Default::default()
    };
    let scratch = crate::projection::ProjectionScratch::default();
    for force in [false, true] {
        let projection = Projection::new(&encoder, 1, 1, force, &scratch);
        for (bad, reason) in [
            (
                rows::VariantChangeRow {
                    variant: 1,
                    scalar: Some(rows::VariantScalarChange {
                        obsolete: Some(1),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                "variant scalar names an unknown design",
            ),
            (
                rows::VariantChangeRow {
                    variant: 1,
                    sources: Some(Default::default()),
                    ..Default::default()
                },
                "variant sources name an unknown design",
            ),
            (
                rows::VariantChangeRow {
                    variant: 1,
                    flags: Some([1, 0, 1]),
                    ..Default::default()
                },
                "variant flags name an unknown design",
            ),
            (
                rows::VariantChangeRow {
                    variant: 1,
                    ..Default::default()
                },
                "variant changes have an incomplete observation",
            ),
        ] {
            let history = [
                snapshot(2),
                rows::VariantChangeRow {
                    variant: 1,
                    removed: true,
                    ..Default::default()
                },
                bad,
                snapshot(1),
            ];
            assert!(
                matches!(project_definitions(snapshots::History::from_rows(&history), Some(&projection)),
                TableInput::Sampled(TableView::Unavailable { reason: actual }) if actual == reason)
            );
        }
    }
}

#[test]
fn stat_timing_quiet_refuses_when_design_hooks_are_disabled() {
    if !isolated() {
        return;
    }
    ENABLED.store(false, Ordering::Release);
    assert_eq!(active(), 0);
    assert_eq!(
        stat_timing_quiet(),
        Err("variant stat writer hooks disabled")
    );
    let mut witness = StatLaneWitness::default();
    native::StatWitness::record_withheld(&mut witness, 4, "variant stat writer hooks disabled");
    drop(witness);
    let reported = stat_witness_snapshot();
    assert_eq!(reported.last_lane, Some("maximum_speed"));
    assert_eq!(
        reported.last_reason,
        Some("variant stat writer hooks disabled")
    );
    assert!(reported.by_lane[4] >= 1);
    assert!(reported.total_withheld >= 1);
}

#[test]
fn stat_timing_quiet_detects_design_mio_read_between_and_during_reads() {
    if !isolated() {
        return;
    }
    static DURING_WAS_QUIET: AtomicBool = AtomicBool::new(false);
    unsafe extern "system-unwind" fn original(_: usize, _: usize, _: usize, _: usize) -> usize {
        DURING_WAS_QUIET.store(stat_timing_quiet().is_ok(), Ordering::SeqCst);
        0
    }
    ENABLED.store(true, Ordering::Release);
    assert_eq!(active(), 0);
    collector_observers::world_input_changes::set_design_watch_enabled_for_test(true);
    let callback = collector_observers::world_input_changes::design_mio_read_for_test(original);
    let before = stat_timing_quiet().expect("quiet before design_mio_read");
    DURING_WAS_QUIET.store(true, Ordering::SeqCst);
    unsafe { callback(0x1000, 0, 0, 0) };
    let after = stat_timing_quiet().expect("quiet after design_mio_read");
    ENABLED.store(false, Ordering::Release);
    collector_observers::world_input_changes::set_design_watch_enabled_for_test(false);
    assert!(!DURING_WAS_QUIET.load(Ordering::SeqCst));
    assert_ne!(before, after);
}
