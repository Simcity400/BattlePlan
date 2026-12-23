use super::*;
use replay_capture_spool::spool::Record;
use replay_data::rows::TableRows;
use replay_recording::identity::{CaptureMode, SampleBoundary, Verification};
use std::io::Read as _;

fn see_every_hour(numbers: &mut Numbers, replay: &Recorded, span: &Span, table: TableId) {
    for hour in span.first_hour..=span.last_hour {
        let frame = replay.frame(span, hour, &[table]).unwrap();
        let (TableView::Complete(rows) | TableView::Truncated { rows, .. }) =
            &*frame.tables[table.index()]
        else {
            continue;
        };
        macro_rules! events {
            ($table:ident) => {
                rows.rows::<tables::$table>()
                    .unwrap()
                    .iter()
                    .for_each(|row| numbers.see_event(table, row.key() as u64))
            };
        }
        macro_rules! epochs {
            ($table:ident) => {
                for row in rows.rows::<tables::$table>().unwrap() {
                    numbers.politics_epoch = numbers.politics_epoch.max(row.epoch);
                }
            };
        }
        match table {
            TableId::OperationCompletions => events!(OperationCompletions),
            TableId::NavalResultSources => events!(NavalResultSources),
            TableId::AirLossEvents => events!(AirLossEvents),
            TableId::BuildingBombingDamage => events!(BuildingBombingDamage),
            TableId::NuclearStrikes => events!(NuclearStrikes),
            TableId::MarketEvents => events!(MarketEvents),
            TableId::CountryPowerDaily => epochs!(CountryPowerDaily),
            TableId::CountryPowerChanges => epochs!(CountryPowerChanges),
            TableId::CountryPowerDailyCosts => epochs!(CountryPowerDailyCosts),
            TableId::GovernmentChanges => epochs!(GovernmentChanges),
            TableId::PoliticsCaptureCoverage => epochs!(PoliticsCaptureCoverage),
            TableId::MapEvents => {
                for row in rows.rows::<tables::MapEvents>().unwrap() {
                    let next = row.next_sequence.saturating_sub(1);
                    let (epoch, last) = numbers.map_events;
                    numbers.map_events = (epoch.max(row.epoch), last.max(next));
                }
            }
            _ => unreachable!("the event feed is always read hour by hour"),
        }
    }
}

fn both_ways(replay: &Recorded) -> Numbers {
    let columns = Numbers::of(replay).unwrap();
    let mut hours = Numbers::default();
    for span in &replay.index {
        for table in numbered() {
            if table == TableId::EventFeedHistory {
                hours.see(replay, span, table).unwrap();
            } else {
                see_every_hour(&mut hours, replay, span, table);
            }
        }
    }
    assert_eq!(columns, hours, "the columns and every hour give different numbers");
    columns
}

#[test]
fn a_damaged_recording_gives_its_true_numbers_or_its_campaign_starts_a_new_file() {
    let name = "01234567-89ab-cdef-0123-456789abcdef";
    let id = name.as_bytes();
    let whole = loaded_back_in_time(id).bytes().to_vec();
    let numbers = Numbers::of(&Recorded::from_bytes(whole.clone(), id.to_vec()).unwrap()).unwrap();
    let (mut judged, mut refused) = (0, Vec::new());
    for at in (0..400).map(|step| step * 149 % 400 * whole.len() / 400) {
        if judged >= 24 && !refused.is_empty() {
            break;
        }
        let mut damaged = whole.clone();
        damaged[at] ^= 0x5a;
        let Ok(opened) = Recorded::from_bytes(damaged.clone(), id.to_vec()) else { continue };
        if !opened.warnings.is_empty() {
            continue;
        }
        judged += 1;
        match Numbers::of(&opened) {
            Ok(read) => assert_eq!(read, numbers, "byte {at} of {}", whole.len()),
            Err(error) => {
                assert!(!read_failed(&error), "byte {at}: {error}");
                refused.push(damaged);
            }
        }
    }
    let damaged = refused.pop().expect("no damaged byte reached the numbers, which proves nothing");
    let root = std::env::temp_dir().join(format!("hoi4_history_damaged_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let beside = root.join(format!("{name} (2)"));
    fs::create_dir_all(&beside).unwrap();
    let recording = root.join("Germany 1936.battleplan");
    fs::write(&recording, &damaged).unwrap();
    let session = SessionStart { id: 9, ..session() };
    let mut prepared = PreparedCampaigns::load(&root, &session, |_| Ok(())).unwrap();
    let error = prepared.take(name, &session).err().unwrap();
    let refused = NotContinued::of(&error).unwrap();
    assert_eq!((refused.campaign.as_str(), refused.new_file), (name, true));
    assert!(refused.reason.contains("Germany 1936.battleplan"), "{refused}");
    let mut anew = PreparedCampaigns::load(&beside, &session, |_| Ok(())).unwrap();
    let (tracker, lease) = anew.take(name, &session).unwrap();
    assert!(lease.is_none() && tracker.last_observation().is_none());
    assert_eq!(fs::read(&recording).unwrap(), damaged);
    drop(prepared);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn another_language_or_game_version_starts_a_new_file_and_says_why() {
    let name = "01234567-89ab-cdef-0123-456789abcdef";
    let root = std::env::temp_dir().join(format!("hoi4_history_unlike_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("Germany 1936.battleplan"), loaded_back_in_time(name.as_bytes()).bytes()).unwrap();
    let mut translated = SessionStart { id: 9, ..session() };
    translated.identity.language = "l_german".into();
    let mut updated = SessionStart { id: 9, ..session() };
    updated.identity.game_version = "after an update".into();
    for unlike in [translated, updated] {
        let mut prepared = PreparedCampaigns::load(&root, &unlike, |_| Ok(())).unwrap();
        let error = prepared.take(name, &unlike).err().unwrap();
        let refused = NotContinued::of(&error).unwrap();
        assert!(refused.new_file && refused.reason.contains("different content"), "{refused}");
    }
    let same = SessionStart { id: 9, ..session() };
    PreparedCampaigns::load(&root, &same, |_| Ok(())).unwrap().take(name, &same).unwrap();
    fs::remove_dir_all(&root).unwrap();
}

struct Drive {
    file: Vec<u8>,
    reads_left: std::sync::atomic::AtomicUsize,
}

impl recording_format::ReadAt for Drive {
    fn len(&self) -> io::Result<u64> {
        Ok(self.file.len() as u64)
    }

    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        const NETWORK_GONE: i32 = 64;
        use std::sync::atomic::Ordering::Relaxed;
        if self.reads_left.try_update(Relaxed, Relaxed, |left| left.checked_sub(1)).is_err() {
            return Err(io::Error::from_raw_os_error(NETWORK_GONE));
        }
        self.file.as_slice().read_at(at, out)
    }
}

#[test]
fn a_drive_that_fails_while_the_numbers_are_read_never_starts_a_new_file() {
    let id = b"01234567-89ab-cdef-0123-456789abcdef";
    let whole = loaded_back_in_time(id).bytes().to_vec();
    let numbers = Numbers::of(&Recorded::from_bytes(whole.clone(), id.to_vec()).unwrap()).unwrap();
    let mut failed = 0;
    for reads in 0.. {
        let drive = std::sync::Arc::new(Drive { file: whole.clone(), reads_left: reads.into() });
        match Recorded::from_source(drive, id.to_vec()).and_then(|replay| Numbers::of(&replay)) {
            Ok(read) => {
                assert_eq!(read, numbers);
                break;
            }
            Err(error) => {
                assert!(read_failed(&error), "after {reads} reads: {error}");
                failed += 1;
            }
        }
    }
    assert!(failed > 4, "the drive failed at {failed} reads only, which proves little");
}

#[test]
fn a_file_nothing_can_be_read_in_belongs_to_no_campaign_and_stops_no_other() {
    let name = "01234567-89ab-cdef-0123-456789abcdef";
    let root = std::env::temp_dir().join(format!("hoi4_history_unread_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let garbage = root.join(format!("{name}.battleplan"));
    fs::write(&garbage, b"these are not the bytes of a recording").unwrap();
    let session = SessionStart { id: 9, ..session() };
    let mut prepared = PreparedCampaigns::load(&root, &session, |_| Ok(())).unwrap();
    let (tracker, lease) = prepared.take(name, &session).unwrap();
    assert!(lease.is_none() && tracker.last_observation().is_none(), "the campaign starts afresh");
    assert_eq!(fs::read(&garbage).unwrap(), b"these are not the bytes of a recording");
    drop(prepared);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn numbers_come_from_every_run_of_a_campaign_loaded_back_in_time() {
    let replay = loaded_back_in_time(b"01234567-89ab-cdef-0123-456789abcdef");
    assert_eq!(replay.index.len(), 3);
    let numbers = both_ways(&replay);
    assert_eq!(numbers.politics_epoch, 9);
    assert_eq!(numbers.map_events, (9, 899));
    assert_eq!(numbers.event_ledger_sequences, [None; 4]);
}

fn loaded_back_in_time(id: &[u8]) -> replay_live::fixtures::Written {
    use replay_data::{
        politics::PoliticsCaptureCoverageRow, rows::CampaignRow, rows::MapEventsRow,
    };
    use replay_frame::{frame::DecodedFrame, frame::FrameEncoder, frame::Metrics};
    use replay_recording::branches::{BranchReason, BranchStart, Parentage};
    let mut records = vec![Record::SessionStart(session())];
    for (branch, first, last, epochs) in [
        (1, 100, 112, [4, 9]),
        (2, 90, 95, [2, 3]),
        (3, 101, 130, [5, 6]),
    ] {
        records.push(Record::BranchStart(BranchStart {
            id: branch,
            session: 1,
            loaded_hour: None,
            first_hour: first,
            parent: Parentage::Unknown,
            reason: if branch == 1 {
                BranchReason::SessionStart
            } else {
                BranchReason::HourDiscontinuity
            },
        }));
        let mut encoder = FrameEncoder::new();
        for hour in first..=last {
            let epoch = epochs[usize::from(hour >= first + 3)];
            let mut tables = std::array::from_fn(|_| TableView::Unavailable {
                reason: "fixture".into(),
            });
            tables[TableId::Campaign.index()] =
                TableView::Complete(TableRows::Campaign(vec![CampaignRow {
                    id: id.to_vec(),
                    start: Default::default(),
                }]));
            if hour < first + 5 {
                tables[TableId::PoliticsCaptureCoverage.index()] = TableView::Complete(
                    TableRows::PoliticsCaptureCoverage(vec![PoliticsCaptureCoverageRow {
                        country: 5000,
                        instance: 7,
                        epoch,
                        since_hour: first,
                        through_hour: hour,
                        streams: PoliticsCaptureCoverageRow::ALL_STREAMS,
                    }]),
                );
                tables[TableId::MapEvents.index()] =
                    TableView::Complete(TableRows::MapEvents(vec![MapEventsRow {
                        epoch,
                        from_hour: hour - 1,
                        to_hour: hour,
                        first_sequence: epoch * 100,
                        next_sequence: epoch * 100,
                        ..Default::default()
                    }]));
            }
            let frame = DecodedFrame {
                branch,
                hour,
                tables: tables.map(Into::into),
                metrics: Metrics::default(),
            };
            records.push(Record::Frame(encoder.encode(frame, hour == first).unwrap()));
        }
    }
    replay_live::fixtures::written(recorder_derive::writers(), id.to_vec(), &[records]).unwrap()
}

fn event_feed(
    numbers: &Numbers,
) -> (
    Option<u64>,
    Option<u64>,
    replay_data::event_feed_rows::EventFeedCounts,
) {
    (
        numbers.event_feed_sequence,
        numbers.event_feed_generation,
        numbers.event_feed_counts,
    )
}

#[test]
fn event_feed_history_seeds_sequence_generation_and_counts_from_retained_rows() {
    use replay_data::{
        event_feed_rows::EventFeedCountry, event_feed_rows::EventFeedCounts,
        event_feed_rows::EventFeedCoverage, event_feed_rows::EventFeedEvent,
        event_feed_rows::EventFeedHistoryRow, event_feed_rows::EventFeedSource, rows::CampaignRow,
        rows::TableId, rows::TableRows,
    };
    use replay_recording::branches::{BranchReason, BranchStart, Parentage};
    use replay_frame::{
        frame::DecodedFrame, frame::FrameEncoder, frame::Metrics, frame::TableUpdate,
        frame::TableView,
    };
    let id = b"01234567-89ab-cdef-0123-456789abcdef";
    let mut records = vec![Record::SessionStart(session())];
    for (branch, first, sequence, truncated) in [(1, 100, 99, true), (2, 50, 3, false)] {
        records.push(Record::BranchStart(BranchStart {
            id: branch,
            session: 1,
            loaded_hour: None,
            first_hour: first - 1,
            parent: Parentage::Unknown,
            reason: if branch == 1 {
                BranchReason::SessionStart
            } else {
                BranchReason::HourDiscontinuity
            },
        }));
        let mut encoder = FrameEncoder::new();
        for hour in [first - 1, first, first + 1] {
            let country = EventFeedCountry {
                reference: 5000,
                id: 4999,
                instance: 7,
            };
            let mut row = EventFeedHistoryRow {
                script_refusals: 0,
                script_tokens: Vec::new(),
                script_scopes: Vec::new(),
                generation: branch,
                read_hour: hour,
                coverage: EventFeedCoverage::Complete,
                counts: Some(EventFeedCounts {
                    acquired: 1,
                    settled: 1,
                    ..Default::default()
                }),
                outstanding: 0,
                failure: None,
                events: if hour == first {
                    vec![EventFeedEvent {
                        script: None,
                        sequence,
                        generation: branch,
                        hour,
                        source: EventFeedSource::Annex,
                        actor: country,
                        target: country,
                        cause: Default::default(),
                    }]
                } else {
                    Vec::new()
                },
                windows: Default::default(),
            };
            if branch == 2 && hour > first {
                row.coverage = EventFeedCoverage::Unavailable;
                row.counts = None;
                row.failure = Some(b"fixture unknown accounting".to_vec());
            }
            let mut tables = std::array::from_fn(|_| TableView::Unavailable {
                reason: "fixture".into(),
            });
            tables[TableId::Campaign.index()] =
                TableView::Complete(TableRows::Campaign(vec![CampaignRow { id: id.to_vec(), start: Default::default() }]));
            let rows = TableRows::EventFeedHistory(vec![row]);
            tables[TableId::EventFeedHistory.index()] = if truncated && hour == first {
                TableView::Truncated { rows, missing: 1 }
            } else {
                TableView::Complete(rows)
            };
            let frame = encoder
                .encode(
                    DecodedFrame {
                        branch,
                        hour,
                        tables: tables.map(Into::into),
                        metrics: Metrics::default(),
                    },
                    hour == first - 1,
                )
                .unwrap();
            if truncated && hour == first {
                assert!(!frame.keyframe);
                assert!(matches!(
                    &frame.tables[TableId::EventFeedHistory.index()],
                    TableUpdate::Truncated { rows, missing: 1 } if rows.len() == 1
                ));
            }
            records.push(Record::Frame(frame));
        }
    }
    let replay = replay_live::fixtures::written(recorder_derive::writers(), id.to_vec(), &[records]).unwrap();
    let expected = (
        Some(99),
        Some(2),
        EventFeedCounts {
            acquired: 1,
            settled: 1,
            ..Default::default()
        },
    );
    assert_eq!(event_feed(&both_ways(&replay)), expected);
    let reopened = Recorded::from_bytes(replay.bytes().to_vec(), id.to_vec()).unwrap();
    assert_eq!(event_feed(&both_ways(&reopened)), expected);
}

#[test]
fn an_older_layout_recording_is_left_as_it_is_and_the_campaign_records_anew() {
    let id = "01234567-89ab-cdef-0123-456789abcdef";
    let root =
        std::env::temp_dir().join(format!("hoi4_history_compatibility_{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let session = session();
    let replay =
        replay_live::fixtures::written(recorder_derive::writers(), id.into(), &[opened(session.clone())]).unwrap();
    let session = SessionStart { id: 2, ..session };
    let path = root.join(format!("{id}.battleplan"));
    let older = [b"H4RP".as_slice(), &94_u16.to_le_bytes(), id.as_bytes()].concat();
    fs::write(&path, &older).unwrap();
    let mut prepared = PreparedCampaigns::load(&root, &session, |_| Ok(())).unwrap();
    assert!(prepared.take(id, &session).unwrap().1.is_none());
    assert_eq!(fs::read(&path).unwrap(), older);
    drop(prepared);
    fs::remove_file(&path).unwrap();
    let mut prepared = PreparedCampaigns::load(&root, &session, |_| Ok(())).unwrap();
    assert!(prepared.take(id, &session).unwrap().1.is_none());
    fs::write(&path, replay.bytes()).unwrap();
    let mut prepared = PreparedCampaigns::load(&root, &session, |_| Ok(())).unwrap();
    assert!(prepared.take(id, &session).unwrap().1.is_some());
    drop(prepared);
    let header = &replay.bytes()[..recording_format::header::HEADER_BYTES];
    fs::write(&path, [header, b"not a recording"].concat()).unwrap();
    let mut prepared = PreparedCampaigns::load(&root, &session, |_| Ok(())).unwrap();
    prepared.without_history(id);
    let (tracker, lease) = prepared.take(id, &session).unwrap();
    assert!(lease.is_none() && tracker.last_observation().is_none());
    drop(prepared);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_campaigns_recording_is_found_by_its_header_whatever_its_name() {
    let id = "01234567-89ab-cdef-0123-456789abcdef";
    let root = std::env::temp_dir().join(format!("hoi4_history_named_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let session = session();
    let replay =
        replay_live::fixtures::written(recorder_derive::writers(), id.into(), &[opened(session.clone())]).unwrap();
    let session = SessionStart { id: 2, ..session };
    let mut prepared = PreparedCampaigns::load(&root, &session, |_| Ok(())).unwrap();
    fs::write(root.join("Germany 1936.battleplan"), replay.bytes()).unwrap();
    let error = prepared.take(id, &session).err().unwrap().to_string();
    assert!(
        error.contains("appeared after history preparation"),
        "{error}"
    );
    let mut prepared = PreparedCampaigns::load(&root, &session, |_| Ok(())).unwrap();
    let (_, lease) = prepared.take(id, &session).unwrap();
    assert!(lease.is_some());
    drop((lease, prepared));
    fs::write(root.join("Germany 1936 - Copy.battleplan"), replay.bytes()).unwrap();
    let mut prepared = PreparedCampaigns::load(&root, &session, |_| Ok(())).unwrap();
    let error = prepared.take(id, &session).err().unwrap().to_string();
    assert!(error.contains("more than one recording"), "{error}");
    drop(prepared);
    fs::remove_file(root.join("Germany 1936 - Copy.battleplan")).unwrap();
    fs::write(root.join("Damaged.battleplan"), b"junk").unwrap();
    let mut prepared = PreparedCampaigns::load(&root, &session, |_| Ok(())).unwrap();
    assert!(prepared.take(id, &session).unwrap().1.is_some());
    assert_eq!(fs::read(root.join("Damaged.battleplan")).unwrap(), b"junk");
    drop(prepared);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn only_a_campaigns_own_unambiguous_unsaved_recording_stands_in_for_its_saved_one() {
    let id = "01234567-89ab-cdef-0123-456789abcdef";
    let other = "11234567-89ab-cdef-0123-456789abcdef";
    let root = std::env::temp_dir().join(format!("hoi4_history_unsaved_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let session = session();
    let recording = |campaign: &str| {
        replay_live::fixtures::written(
            recorder_derive::writers(),
            campaign.into(),
            &[opened(session.clone())],
        )
        .unwrap()
    };
    let replay = recording(id);
    let session = SessionStart {
        id: 2,
        ..session.clone()
    };
    fs::write(root.join("Germany 1936.battleplan"), replay.bytes()).unwrap();
    let unsaved = replay_settings::publication::unsaved_path(&root, id);
    fs::create_dir_all(unsaved.parent().unwrap()).unwrap();
    fs::write(&unsaved, replay.bytes()).unwrap();
    let mut prepared = PreparedCampaigns::load(&root, &session, |_| Ok(())).unwrap();
    assert_eq!(prepared.history_path(id).unwrap(), Some(unsaved.clone()));
    assert_eq!(
        recording_files::unsaved_recording(&root, id.as_bytes()).unwrap(),
        Some(unsaved.clone())
    );
    let (_, lease) = prepared.take(id, &session).unwrap();
    assert!(lease.is_some());
    drop((lease, prepared));
    let copy = unsaved.with_file_name("Copy.battleplan");
    fs::write(&copy, replay.bytes()).unwrap();
    let refused = |campaign: &str| {
        let mut prepared = PreparedCampaigns::load(&root, &session, |_| Ok(())).unwrap();
        let error = prepared.take(campaign, &session).err().unwrap().to_string();
        assert!(error.contains("is ambiguous"), "{error}");
        assert!(prepared.history_path(campaign).is_err());
        assert!(recording_files::unsaved_recording(&root, campaign.as_bytes()).is_err());
    };
    refused(id);
    fs::remove_file(&unsaved).unwrap();
    refused(id);
    fs::remove_file(&copy).unwrap();
    fs::write(&unsaved, recording(other).bytes()).unwrap();
    refused(id);
    refused(other);
    fs::remove_file(&unsaved).unwrap();
    let fresh = replay_settings::publication::unsaved_path(&root, other);
    let bytes = recording(other).bytes().to_vec();
    fs::write(
        &fresh,
        &bytes[..recording_format::header::HEADER_BYTES],
    )
    .unwrap();
    let mut prepared = PreparedCampaigns::load(&root, &session, |_| Ok(())).unwrap();
    assert!(prepared.take(id, &session).is_ok());
    let error = prepared.take(other, &session).err().unwrap();
    let refused = NotContinued::of(&error).unwrap();
    assert!(refused.reason.contains(&fresh.display().to_string()), "{refused}");
    assert!(!refused.new_file, "a file without its first revision is still being written, or was interrupted: {refused}");
    fs::remove_dir_all(&root).unwrap();
}

fn opened(session: SessionStart) -> Vec<Record> {
    use replay_recording::branches::{BranchReason, BranchStart, Parentage};
    let branch = BranchStart {
        id: 1,
        session: session.id,
        loaded_hour: None,
        first_hour: 100,
        parent: Parentage::Unknown,
        reason: BranchReason::SessionStart,
    };
    vec![Record::SessionStart(session), Record::BranchStart(branch)]
}

fn session() -> SessionStart {
    SessionStart {
        id: 1,
        process_id: 1,
        process_start_time: 1,
        qpc_frequency: 1,
        sample_boundary: SampleBoundary::EndOfHour,
        capture_mode: CaptureMode::Full,
        identity: Identity {
            game_version: "synthetic".into(),
            exe_hash: [1; 32],
            exe_size: 1,
            vanilla_hash: [2; 32],
            dlc: Vec::new(),
            mods: Vec::new(),
            coverage_policy: replay_recording::identity::COVERAGE_POLICY_VERSION,
            language: "l_english".into(),
            recorder_version: "synthetic".into(),
            collector_hash: [3; 32],
            verification: Verification::Unchecked,
        },
    }
}

#[test]
fn completion_sequence_seed_keeps_finalized_keys_across_reattach_and_branches() {
    use replay_data::{
        rows::CampaignRow, rows::OperationCompletionRow, rows::TableId, rows::TableRows,
    };
    use replay_recording::branches::{BranchReason, BranchStart, Parentage};
    use replay_frame::{
        frame::DecodedFrame, frame::FrameEncoder, frame::Metrics, frame::TableView,
    };
    let id = b"01234567-89ab-cdef-0123-456789abcdef";
    let frame = |branch, hour, sequence| {
        let mut tables = std::array::from_fn(|_| TableView::Unavailable {
            reason: "fixture".into(),
        });
        tables[TableId::Campaign.index()] =
            TableView::Complete(TableRows::Campaign(vec![CampaignRow { id: id.to_vec(), start: Default::default() }]));
        tables[TableId::OperationCompletions.index()] =
            TableView::Complete(TableRows::OperationCompletions(vec![
                OperationCompletionRow {
                    owner: 5000,
                    sequence,
                    id: 7,
                    target: 4999,
                    definition_token: 42,
                    completion_hour: hour,
                    terminal: 1,
                    ..Default::default()
                },
            ]));
        DecodedFrame {
            branch,
            hour,
            tables: tables.map(Into::into),
            metrics: Metrics::default(),
        }
    };
    let branch = |id, first_hour| {
        Record::BranchStart(BranchStart {
            id,
            session: 1,
            loaded_hour: None,
            first_hour,
            parent: Parentage::Unknown,
            reason: if id == 1 {
                BranchReason::SessionStart
            } else {
                BranchReason::HourDiscontinuity
            },
        })
    };
    let mut first = FrameEncoder::new();
    let mut second = FrameEncoder::new();
    let replay = replay_live::fixtures::written(
        recorder_derive::writers(),
        id.to_vec(),
        &[
            vec![
                Record::SessionStart(session()),
                branch(1, 100),
                Record::Frame(first.encode(frame(1, 100, 99), false).unwrap()),
            ],
            vec![
                Record::SessionStart(session()),
                branch(2, 50),
                Record::Frame(second.encode(frame(2, 50, 3), false).unwrap()),
            ],
        ],
    )
    .unwrap();
    assert_eq!(both_ways(&replay).completion_sequence, 99);
    let reopened = Recorded::from_bytes(replay.bytes().to_vec(), id.to_vec()).unwrap();
    assert_eq!(both_ways(&reopened).completion_sequence, 99);
}

#[test]
fn resumed_politics_epoch_includes_observed_rows_when_coverage_is_unavailable() {
    use replay_data::{
        rows::CampaignRow, rows::ClockRow, rows::CountryPowerChangeRow, rows::TableId,
        rows::TableRows,
    };
    use replay_recording::branches::{BranchReason, BranchStart, Parentage};
    use replay_frame::{
        frame::DecodedFrame, frame::FrameEncoder, frame::Metrics, frame::TableView,
    };
    let session = session();
    let mut tables = std::array::from_fn(|_| TableView::Unavailable {
        reason: "synthetic unavailable census".into(),
    });
    tables[TableId::Clock.index()] = TableView::Complete(TableRows::Clock(vec![ClockRow {
        hour: 1,
        ..Default::default()
    }]));
    tables[TableId::Campaign.index()] =
        TableView::Complete(TableRows::Campaign(vec![CampaignRow {
            id: b"politics-history".to_vec(),
            start: Default::default(),
        }]));
    tables[TableId::CountryPowerChanges.index()] =
        TableView::Complete(TableRows::CountryPowerChanges(vec![
            CountryPowerChangeRow {
                country: 5_000,
                instance: 7,
                sequence: 3,
                epoch: 99,
                hour: 1,
                ..Default::default()
            },
        ]));
    let frame = FrameEncoder::new()
        .encode(
            DecodedFrame {
                branch: 1,
                hour: 1,
                metrics: Metrics::default(),
                tables: tables.map(Into::into),
            },
            true,
        )
        .unwrap();
    let replay = replay_live::fixtures::written(
        recorder_derive::writers(),
        b"politics-history".to_vec(),
        &[vec![
            Record::SessionStart(session),
            Record::BranchStart(BranchStart {
                id: 1,
                session: 1,
                loaded_hour: Some(0),
                first_hour: 1,
                parent: Parentage::Unknown,
                reason: BranchReason::SessionStart,
            }),
            Record::Frame(frame),
        ]],
    )
    .unwrap();
    assert_eq!(both_ways(&replay).politics_epoch, 99);
}

#[test]
fn naval_sequence_prepares_every_retained_branch_before_resuming_same_process() {
    use replay_data::{
        rows::CampaignRow, rows::ClockRow, rows::NavalResultSourceRow, rows::TableId,
        rows::TableRows,
    };
    use replay_recording::branches::{BranchReason, BranchStart, Parentage};
    use replay_frame::{
        frame::Frame, frame::Metrics, frame::TableUpdate,
    };
    let id = "01234567-89ab-cdef-0123-456789abcdef";
    let other_id = "11234567-89ab-cdef-0123-456789abcdef";
    let root = std::env::temp_dir().join(format!(
        "hoi4_history_naval_sequence_{}",
        std::process::id()
    ));
    fs::create_dir_all(&root).unwrap();
    let session = session();
    let replay = |campaign: &str, branches: &[(u64, i32, &[u64])]| {
        let mut records = vec![Record::SessionStart(session.clone())];
        for (branch, first, ids) in branches {
            records.push(Record::BranchStart(BranchStart {
                id: *branch,
                session: session.id,
                loaded_hour: Some(*first - 1),
                first_hour: *first,
                parent: Parentage::Unknown,
                reason: if *branch == 1 {
                    BranchReason::SessionStart
                } else {
                    BranchReason::LoadSignal
                },
            }));
            for hour in [*first, *first + 1] {
                records.push(Record::Frame(Frame {
                    branch: *branch,
                    hour,
                    keyframe: true,
                    metrics: Metrics::default(),
                    tables: std::array::from_fn(|index| {
                        let table = TableId::ALL[index];
                        if !matches!(
                            table,
                            TableId::Clock | TableId::Campaign | TableId::NavalResultSources
                        ) {
                            return TableUpdate::Unavailable {
                                reason: "outside naval history fixture".into(),
                            };
                        }
                        TableUpdate::Snapshot(match table {
                            TableId::Clock => TableRows::Clock(vec![ClockRow {
                                hour,
                                play_session_started_at: *branch as i64,
                                ..Default::default()
                            }]),
                            TableId::Campaign => TableRows::Campaign(vec![CampaignRow {
                                id: campaign.as_bytes().to_vec(),
                                start: Default::default(),
                            }]),
                            TableId::NavalResultSources => {
                                TableRows::NavalResultSources(if hour == *first {
                                    ids.iter()
                                        .map(|id| NavalResultSourceRow {
                                            id: *id,
                                            game_hour: hour,
                                            result: *id << 32 | 0x46,
                                            combat: *id << 32 | 0x45,
                                            ..Default::default()
                                        })
                                        .collect()
                                } else {
                                    vec![]
                                })
                            }
                            table => TableRows::empty(table),
                        })
                    }),
                }));
            }
        }
        replay_live::fixtures::written(recorder_derive::writers(), campaign.as_bytes().to_vec(), &[records]).unwrap()
    };
    let retained = replay(id, &[(1, 10, &[3, 80]), (2, 5, &[7])]);
    assert_eq!(both_ways(&retained).naval_result_sequence, 80);
    let older = replay(other_id, &[(1, 10, &[150])]);
    fs::write(root.join(format!("{id}.battleplan")), retained.bytes()).unwrap();
    fs::write(root.join(format!("{other_id}.battleplan")), older.bytes()).unwrap();
    let mut prepared = PreparedCampaigns::load(&root, &session, |_| Ok(())).unwrap();
    assert_eq!(prepared.naval_result_sequence(), 150);
    let (mut tracker, lease) = prepared.take(id, &session).unwrap();
    assert!(lease.is_some());
    let continued = tracker.observe(Some(6), 7, Some(2), &[]).unwrap();
    assert_eq!(continued.branch, 2);
    assert!(
        continued.start.is_none(),
        "reattachment resumes the existing branch"
    );
    assert_eq!(
        prepared.naval_result_sequence(),
        150,
        "taking a campaign cannot rewind the bootstrap seed"
    );
    drop(lease);
    drop(prepared);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn market_and_other_event_ledger_sequences_restore_all_retained_prefixes_before_same_process_resume()
 {
    use collector_observers::event_ledger::EventLedger;
    use replay_data::{
        rows::AirLossEventRow, rows::BuildingBombingDamageRow, rows::CampaignRow, rows::ClockRow,
        rows::MarketEventRow, rows::NuclearStrikeRow, rows::TableId, rows::TableRows,
    };
    use replay_recording::branches::{BranchReason, BranchStart, Parentage};
    use replay_frame::{
        frame::Frame, frame::Metrics, frame::TableUpdate,
    };
    let id = "21234567-89ab-cdef-0123-456789abcdef";
    let other_id = "31234567-89ab-cdef-0123-456789abcdef";
    let root =
        std::env::temp_dir().join(format!("hoi4_history_air_sequence_{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let session = session();
    let replay = |campaign: &str, branches: &[(u64, i32, u64, u64, u64, bool)]| {
        let segments: Vec<_> = branches
            .iter()
            .map(
                |&(branch, first, loss_id, bombing_id, nuclear_id, partial)| {
                    let mut records = vec![
                        Record::SessionStart(session.clone()),
                        Record::BranchStart(BranchStart {
                            id: branch,
                            session: session.id,
                            loaded_hour: Some(first - 2),
                            first_hour: first - 1,
                            parent: Parentage::Unknown,
                            reason: if branch == 1 {
                                BranchReason::SessionStart
                            } else {
                                BranchReason::LoadSignal
                            },
                        }),
                    ];
                    for hour in [first - 1, first, first + 1] {
                        records.push(Record::Frame(Frame {
                            branch,
                            hour,
                            keyframe: hour == first - 1,
                            metrics: Metrics::default(),
                            tables: std::array::from_fn(|index| {
                                let table = TableId::ALL[index];
                                if !matches!(
                                    table,
                                    TableId::Clock
                                        | TableId::Campaign
                                        | TableId::AirLossEvents
                                        | TableId::BuildingBombingDamage
                                        | TableId::NuclearStrikes
                                        | TableId::MarketEvents
                                ) {
                                    return TableUpdate::Unavailable {
                                        reason: "outside air history fixture".into(),
                                    };
                                }
                                let rows = match table {
                                    TableId::Clock => TableRows::Clock(vec![ClockRow {
                                        hour,
                                        play_session_started_at: branch as i64,
                                        ..Default::default()
                                    }]),
                                    TableId::Campaign => TableRows::Campaign(vec![CampaignRow {
                                        id: campaign.as_bytes().to_vec(),
                                        start: Default::default(),
                                    }]),
                                    TableId::AirLossEvents if hour == first => {
                                        TableRows::AirLossEvents(vec![AirLossEventRow {
                                            id: loss_id,
                                            game_hour: hour,
                                            country: 5000,
                                            region: 71,
                                            family_base: 3,
                                            native_cause: 1,
                                            amount_raw: -100_000,
                                            ..Default::default()
                                        }])
                                    }
                                    TableId::BuildingBombingDamage if hour == first => {
                                        TableRows::BuildingBombingDamage(vec![
                                            BuildingBombingDamageRow {
                                                id: bombing_id,
                                                game_hour: hour,
                                                amount_raw: 10_000_000,
                                                ..Default::default()
                                            },
                                        ])
                                    }
                                    TableId::NuclearStrikes if hour == first => {
                                        TableRows::NuclearStrikes(vec![NuclearStrikeRow {
                                            id: nuclear_id,
                                            hour,
                                            ..Default::default()
                                        }])
                                    }
                                    TableId::MarketEvents if hour == first => {
                                        TableRows::MarketEvents(vec![MarketEventRow {
                                            id: loss_id + 100,
                                            hour,
                                            kind: 6,
                                            ..Default::default()
                                        }])
                                    }
                                    table => TableRows::empty(table),
                                };
                                if partial
                                    && hour == first
                                    && matches!(
                                        table,
                                        TableId::AirLossEvents
                                            | TableId::BuildingBombingDamage
                                            | TableId::NuclearStrikes
                                            | TableId::MarketEvents
                                    )
                                {
                                    TableUpdate::Truncated { rows, missing: 1 }
                                } else {
                                    TableUpdate::Snapshot(rows)
                                }
                            }),
                        }));
                    }
                    records
                },
            )
            .collect();
        replay_live::fixtures::written(recorder_derive::writers(), campaign.as_bytes().to_vec(), &segments).unwrap()
    };
    let retained = replay(id, &[(1, 10, 0, 5, 3, false), (2, 5, 80, 9, 0, true)]);
    assert!(retained.index.len() >= 2);
    assert_eq!(
        both_ways(&retained).event_ledger_sequences,
        [Some(80), Some(9), Some(3), Some(180)]
    );
    let older = replay(other_id, &[(1, 2, 5, 150, 40, true)]);
    fs::write(root.join(format!("{id}.battleplan")), retained.bytes()).unwrap();
    fs::write(root.join(format!("{other_id}.battleplan")), older.bytes()).unwrap();
    let mut prepared = PreparedCampaigns::load(&root, &session, |_| Ok(())).unwrap();
    let seeds = prepared.event_ledger_sequences();
    assert_eq!(seeds, [Some(80), Some(150), Some(40), Some(180)]);
    let (mut tracker, lease) = prepared.take(id, &session).unwrap();
    let continued = tracker.observe(Some(6), 7, Some(2), &[]).unwrap();
    assert_eq!(continued.branch, 2);
    assert!(continued.start.is_none());
    assert_eq!(prepared.event_ledger_sequences(), seeds);

    let losses = EventLedger::<collector_observers::air_losses::Entry>::new();
    let bombing = EventLedger::<collector_observers::building_bombing::Entry>::new();
    let market = EventLedger::<MarketEventRow>::new();
    market.restore_sequence(seeds[3]).unwrap();
    losses.restore_sequence(seeds[0]).unwrap();
    bombing.restore_sequence(seeds[1]).unwrap();
    market.prepare(1);
    assert!(unsafe { market.drain(&mut Vec::new()) }.is_err());
    losses.prepare(1);
    bombing.prepare(1);
    assert!(unsafe { losses.drain(&mut Vec::new()) }.is_err());
    assert!(unsafe { bombing.drain(&mut Vec::new()) }.is_err());
    let clock = |hour| {
        Some(engine_native::cgame_state::Clock {
            hour,
            play_session_started_at: 2,
            game_state: 0,
            play_time: 0,
            seed: 0,
            campaign_id: Default::default(),
            speed: 0,
            tick_busy: 0,
            start: None,
        })
    };
    for hour in [6, 7] {
        unsafe {
            market.boundary(clock(hour));
            losses.boundary(clock(hour));
            bombing.boundary(clock(hour));
        }
    }
    let token = losses.claim((5000, 71)).unwrap();
    losses
        .complete(
            token,
            Ok(Some(collector_observers::air_losses::Entry {
                amount_raw: -100_000,
                ..Default::default()
            })),
        )
        .unwrap();
    let token = bombing.claim((5000, 72)).unwrap();
    bombing
        .complete(
            token,
            Ok(Some(collector_observers::building_bombing::Entry {
                amount_raw: 10_000_000,
                ..Default::default()
            })),
        )
        .unwrap();
    let token = market.claim((5000, 17)).unwrap();
    market
        .complete(
            token,
            Ok(Some(MarketEventRow {
                kind: 6,
                ..Default::default()
            })),
        )
        .unwrap();
    let mut market_rows = Vec::with_capacity(1);
    unsafe { market.drain(&mut market_rows) }.unwrap();
    assert_eq!(market_rows[0].id, 181);
    let mut loss_rows = Vec::with_capacity(1);
    let mut damage_rows = Vec::with_capacity(1);
    unsafe { losses.drain(&mut loss_rows) }.unwrap();
    unsafe { bombing.drain(&mut damage_rows) }.unwrap();
    assert_eq!(loss_rows[0].id, 81);
    assert_eq!(damage_rows[0].id, 151);
    assert_eq!(
        PreparedCampaigns::default().event_ledger_sequences(),
        [None, None, None, None]
    );
    drop(lease);
    drop(prepared);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn resident_history_lease_never_blocks_recorder_append_or_rollback() {
    use std::io::Write;
    let root = std::env::temp_dir().join(format!("hoi4_history_shared_{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let path = root.join("history.bin");
    fs::write(&path, b"resident snapshot").unwrap();
    let mut resident = lease(&path).unwrap();
    let mut writer = OpenOptions::new().append(true).open(&path).unwrap();
    writer.write_all(b" appended").unwrap();
    writer.sync_data().unwrap();
    drop(writer);
    let replacement = root.join("replacement.bin");
    fs::write(&replacement, b"rolled back").unwrap();
    replay_settings::publication::replace_file(&replacement, &path).unwrap();
    let mut bytes = Vec::new();
    resident.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, b"resident snapshot appended");
    assert_eq!(fs::read(&path).unwrap(), b"rolled back");
    drop(resident);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_history_load_leaves_no_thread_it_started_running() {
    use replay::campaign::recorded::Threads;
    use replay_data::{
        politics::PoliticsCaptureCoverageRow, rows::CampaignRow, rows::TableId,
        rows::TableRows,
    };
    use replay_recording::branches::{BranchReason, BranchStart, Parentage};
    use replay_frame::{
        frame::DecodedFrame, frame::FrameEncoder, frame::Metrics, frame::TableView,
    };
    const CHILD: &str = "BATTLEPLAN_HISTORY_LOAD_THREADS";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "history::tests::the_history_load_leaves_no_thread_it_started_running",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "history load child failed: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let module =
        unsafe { windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null()) };
    let census = || collector_workers::module_threads::started_in(module).unwrap();
    let (started, id) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let thread = std::thread::spawn(move || {
        started
            .send(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() })
            .unwrap();
        let _ = released.recv();
    });
    let id = id.recv().unwrap();
    assert!(census().contains(&id));
    drop(release);
    thread.join().unwrap();
    assert!(!census().contains(&id));

    let campaign = "01234567-89ab-cdef-0123-456789abcdef";
    let root = std::env::temp_dir().join(format!("hoi4_history_threads_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let mut records = vec![
        Record::SessionStart(session()),
        Record::BranchStart(BranchStart {
            id: 1,
            session: 1,
            loaded_hour: None,
            first_hour: 100,
            parent: Parentage::Unknown,
            reason: BranchReason::SessionStart,
        }),
    ];
    let mut encoder = FrameEncoder::new();
    for hour in 100..110 {
        let mut tables = std::array::from_fn(|_| TableView::Unavailable {
            reason: "fixture".into(),
        });
        tables[TableId::Campaign.index()] =
            TableView::Complete(TableRows::Campaign(vec![CampaignRow {
                id: campaign.into(),
                start: Default::default(),
            }]));
        tables[TableId::PoliticsCaptureCoverage.index()] = TableView::Complete(
            TableRows::PoliticsCaptureCoverage(
                (1..=3_000)
                    .map(|country| PoliticsCaptureCoverageRow {
                        country,
                        instance: 1,
                        epoch: u64::from(country) + hour as u64,
                        since_hour: 100,
                        through_hour: hour,
                        streams: PoliticsCaptureCoverageRow::ALL_STREAMS,
                    })
                    .collect(),
            ),
        );
        let frame = DecodedFrame {
            branch: 1,
            hour,
            tables: tables.map(Into::into),
            metrics: Metrics::default(),
        };
        records.push(Record::Frame(encoder.encode(frame, false).unwrap()));
    }
    let replay =
        replay_live::fixtures::written(recorder_derive::writers(), campaign.into(), &[records])
            .unwrap();
    assert!(!replay.index.is_empty());
    let unsaved = replay_settings::publication::unsaved_path(&root, campaign);
    fs::create_dir_all(unsaved.parent().unwrap()).unwrap();
    fs::write(&unsaved, replay.bytes()).unwrap();
    let session = SessionStart { id: 2, ..session() };

    let before = census();
    let mut prepared = PreparedCampaigns::load(&root, &session, |_| Ok(())).unwrap();
    let opened = Recorded::open_newest_with(&unsaved, Threads::Inline).unwrap();
    for span in &opened.index {
        let table = TableId::PoliticsCaptureCoverage;
        see_every_hour(&mut Numbers::default(), &opened, span, table);
    }
    let left: Vec<_> = census()
        .into_iter()
        .filter(|id| !before.contains(id))
        .collect();
    assert!(
        left.is_empty(),
        "{} threads the load started are still running",
        left.len()
    );
    let (_, lease) = prepared.take(campaign, &session).unwrap();
    assert!(lease.is_some());
    drop((lease, prepared));
    fs::remove_dir_all(&root).unwrap();
}
