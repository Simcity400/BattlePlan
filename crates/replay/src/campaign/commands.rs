use replay_capture_spool::commands::analyze;
use super::recorded::Recorded;
use replay_capture_spool::commands::test_support::{control, session};
use replay_recording::{command_packet::{Batch, Origin, Packet, Phase, Span, test_support::{actor, batch, event}}, control::ControlRecord};

#[test]
fn phase_declares_a_campaign_branch_without_recording_an_hour() {
    use replay_frame::branches::{BranchReason, BranchStart, Parentage};
    use replay_capture_spool::spool::Record;
    let campaign = *b"21b7cc84-3028-4f65-8e0d-adf2f37ca1a6";
    let mut entry = control(&batch(), 0);
    let ControlRecord::PlayerCommands { packet, .. } = &mut entry else {
        unreachable!()
    };
    packet.phase = Some(Phase {
        start: BranchStart {
            id: 4,
            session: 7,
            loaded_hour: None,
            first_hour: 100,
            parent: Parentage::Unknown,
            reason: BranchReason::SessionStart,
        },
        campaign,
        qpc: 221,
        hour: 100,
        load_signal: 19,
    });
    let records = vec![
        Record::SessionStart(session()),
        Record::Control(entry.clone()),
    ];
    let replay = Recorded::from_records(recorder_derive::writers(), campaign.to_vec(), &[records]).unwrap();
    assert_eq!(replay.branches.len(), 1);
    assert!(replay.index.is_empty());
    let history = replay.into_history().unwrap();
    let tail = history.session_tail(7).unwrap();
    assert_eq!(tail.hour, 100);
    assert!(!tail.recorded);
    for hour in [100, 101] {
        let mut tracker = history.tracker_for(&session()).unwrap();
        assert!(tracker.record_hour(4, 100).is_err());
        assert!(
            tracker
                .observe(Some(hour), hour, Some(19), &[])
                .unwrap()
                .start
                .is_none()
        );
    }
    let ControlRecord::PlayerCommands { packet, .. } = &mut entry else {
        unreachable!()
    };
    packet.phase.as_mut().unwrap().campaign[0] = b'f';
    let Err(refused) = Recorded::from_records(recorder_derive::writers(), campaign.to_vec(), &[vec![Record::SessionStart(session()), Record::Control(entry)]]) else {
        panic!("a command phase naming another campaign is written")
    };
    assert!(refused.to_string().contains("command phase has conflicting campaign or branch context"), "{refused}");
}

#[test]
fn branches_share_capture_metadata_without_importing_future_updates_or_other_lifetimes() {
    use replay_frame::branches::{BranchReason, BranchStart, Gap, Parentage};
    use replay_capture_spool::spool::Record;

    let first = control(&batch(), 0);
    let mut action = event(2, 20, 230);
    action.hour = 100;
    action.origin = Origin::Unresolved;
    let second = ControlRecord::PlayerCommands {
        session: 7,
        packet: Box::new(Packet::pack(
            5,
            1,
            2,
            1,
            220,
            260,
            0,
            &Batch {
                events: vec![action],
                spans: vec![Span {
                    paused: false,
                    hour: 100,
                    from_qpc: 220,
                    to_qpc: 260,
                    complete: true,
                }],
                ..Default::default()
            },
        )
        .unwrap()),
    };
    let mut renamed = actor(2, 20, 130);
    renamed.name = b"later name".to_vec();
    renamed.at_qpc = 260;
    let third = ControlRecord::PlayerCommands {
        session: 7,
        packet: Box::new(Packet::pack(
            6,
            1,
            2,
            2,
            260,
            280,
            0,
            &Batch {
                actors: vec![renamed],
                spans: vec![Span {
                    paused: false,
                    hour: 100,
                    from_qpc: 260,
                    to_qpc: 280,
                    complete: true,
                }],
                ..Default::default()
            },
        )
        .unwrap()),
    };
    let controls = vec![first.clone(), second.clone(), third.clone()];
    let expected = analyze(&[session()], &controls, 5).unwrap();
    assert_eq!(expected.unattributed_commands, 0);
    assert_eq!(expected.players.len(), 3);
    assert_eq!(expected.players[0].actor.id, 2);
    assert_eq!(expected.players[0].actor.name, b"same");
    assert_eq!(expected.players[0].commands, 1);
    assert_eq!(expected.players[0].unresolved_commands, 1);
    assert_eq!(expected.players[0].observed_minutes, Some(40.0 / 60.0));
    assert!(expected.players[0].apm.is_none());
    assert!(
        expected
            .players
            .iter()
            .all(|player| player.coverage_complete)
    );
    assert_eq!(
        analyze(&[session()], &controls, 6).unwrap().players[0]
            .actor
            .name,
        b"later name"
    );

    let mut records = vec![Record::SessionStart(session())];
    for (id, hour, control) in [(4, 100, first), (5, 220, second.clone()), (6, 260, third)] {
        records.push(Record::BranchStart(BranchStart {
            id,
            session: 7,
            loaded_hour: None,
            first_hour: hour,
            parent: Parentage::Unknown,
            reason: BranchReason::HourDiscontinuity,
        }));
        records.push(Record::Gap(Gap {
            branch: id,
            first_hour: hour,
            last_hour: hour,
            reason: "frames omitted in this test".into(),
        }));
        records.push(Record::Control(control));
    }
    let rows = Recorded::from_records(recorder_derive::writers(), b"synthetic".to_vec(), &[records]).unwrap();
    let actual = analyze(&rows.sessions, &rows.controls, 5).unwrap();
    assert_eq!(serde_json::to_value(actual).unwrap(), serde_json::to_value(expected).unwrap());
    let mut missing_prefix = second;
    let ControlRecord::PlayerCommands { packet, .. } = &mut missing_prefix else {
        unreachable!()
    };
    packet.capture = 9;
    let missing = analyze(&[session()], &[controls[0].clone(), missing_prefix], 5).unwrap();
    assert_eq!(missing.unattributed_commands, 1);
    assert!(missing.players.is_empty());
    let mut lost_prefix = controls;
    let ControlRecord::PlayerCommands { packet, .. } = &mut lost_prefix[0] else {
        unreachable!()
    };
    packet.lost = 1;
    let lost = analyze(&[session()], &lost_prefix, 5).unwrap();
    assert!(
        lost.players
            .iter()
            .all(|player| !player.coverage_complete && player.apm.is_none())
    );
}

#[test]
fn paused_commands_before_native_load_marker_resume_into_the_first_hour() {
    use replay_frame::branches::{BranchReason, BranchStart, Parentage};
    use replay_capture_spool::spool::Record;
    let campaign = *b"21b7cc84-3028-4f65-8e0d-adf2f37ca1a6";
    let mut entry = control(&batch(), 0);
    let ControlRecord::PlayerCommands { packet, .. } = &mut entry else {
        unreachable!()
    };
    packet.phase = Some(Phase {
        start: BranchStart {
            id: 4,
            session: 7,
            loaded_hour: None,
            first_hour: 100,
            parent: Parentage::Unknown,
            reason: BranchReason::SessionStart,
        },
        campaign,
        qpc: 221,
        hour: 100,
        load_signal: 0,
    });
    let replay = Recorded::from_records(
        recorder_derive::writers(),
        campaign.to_vec(),
        &[vec![
            Record::SessionStart(session()),
            Record::Control(entry),
        ]],
    )
    .unwrap();
    let history = replay.into_history().unwrap();
    assert_eq!(history.session_tail(7).unwrap().load_signal, None);
    let mut tracker = history.tracker_for(&session()).unwrap();
    let first = tracker.observe(Some(100), 100, Some(19), &[]).unwrap();
    assert_eq!(first.branch, 4);
    assert!(first.start.is_none());
    tracker.record_hour(4, 100).unwrap();
    let loaded = tracker.observe(Some(100), 101, Some(20), &[]).unwrap();
    assert_eq!(loaded.start.unwrap().reason, BranchReason::LoadSignal);
}

#[test]
fn index_pieces_clips_timelines_and_names_players_by_shared_rules() {
    use replay_capture_spool::commands::{index_line, player_id, player_name};
    use replay_capture_spool::commands::LinePiece;
    use replay_recording::command_packet::{Actor, Category, Kind};

    let make_actor = |id: u64, at_qpc: u64, name: &[u8]| Actor {
        id,
        player: id as i32,
        country: 100,
        since_qpc: 0,
        at_qpc,
        name: name.to_vec(),
        tag: b"KRR".to_vec(),
    };
    let batch_a = Batch {
        kinds: vec![Kind { id: 1, token: 1, name: "synthetic order".into(), category: Category::Army }],
        actors: vec![
            make_actor(1, 0, b"Vexil"),
            make_actor(1, 130, b"Vexil Later"),
            make_actor(2, 0, b"   "),
        ],
        spans: vec![
            Span { from_qpc: 0, to_qpc: 60, complete: true, hour: 100, paused: false },
            Span { from_qpc: 60, to_qpc: 120, complete: true, hour: 101, paused: false },
            Span { from_qpc: 120, to_qpc: 180, complete: true, hour: 102, paused: false },
        ],
        ..Default::default()
    };
    let batch_b = Batch {
        kinds: vec![Kind { id: 1, token: 1, name: "synthetic order".into(), category: Category::Army }],
        actors: vec![make_actor(3, 0, &[0xff, 0xfe]), make_actor(4, 0, b"Twin"), make_actor(5, 0, b"Twin")],
        spans: vec![
            Span { from_qpc: 0, to_qpc: 60, complete: true, hour: 102, paused: false },
        ],
        ..Default::default()
    };
    let controls = vec![
        ControlRecord::PlayerCommands {
            session: 7,
            packet: Box::new(Packet::pack(10, 1, 1, 0, 0, 180, 0, &batch_a).unwrap()),
        },
        ControlRecord::PlayerCommands {
            session: 7,
            packet: Box::new(Packet::pack(11, 2, 2, 0, 0, 60, 0, &batch_b).unwrap()),
        },
    ];
    let pieces = vec![
        LinePiece { segment: 10, first_hour: 100, last_hour: 102, declared: 100 },
        LinePiece { segment: 11, first_hour: 102, last_hour: 102, declared: 102 },
    ];
    let idx = index_line(&[session()], &controls, &pieces, 11, || Ok(())).unwrap();
    assert!(idx.analysis.recorded);
    assert_eq!(idx.timelines.len(), 2);
    assert_eq!(idx.timelines[0].hours, (100, 101));
    assert_eq!(idx.timelines[0].actors[&1].len(), 1);
    assert_eq!(player_id(&idx.timelines[0], 1, &idx.timelines[0].actors[&1]), "name:566578696c");
    assert_eq!(player_name(&idx.timelines[0].actors[&1][0]).as_deref(), Ok("Vexil"));
    assert_eq!(player_id(&idx.timelines[0], 2, &idx.timelines[0].actors[&2]), "lifetime:7:1:1:2");
    assert_eq!(player_name(&idx.timelines[0].actors[&2][0]).unwrap_err(), "Player name was not recorded.");
    assert_eq!(idx.timelines[1].hours, (102, 102));
    assert_eq!(player_name(&idx.timelines[1].actors[&3][0]).unwrap_err(), "Player name is not valid UTF-8.");
    assert_eq!(player_id(&idx.timelines[1], 3, &idx.timelines[1].actors[&3]), "name:fffe");
    for twin in [4, 5] {
        assert!(player_id(&idx.timelines[1], twin, &idx.timelines[1].actors[&twin]).starts_with("lifetime:"));
    }

    let fallback = index_line(&[session()], &controls, &[], 11, || Ok(())).unwrap();
    assert_eq!(fallback.timelines.len(), 1);
    assert_eq!(fallback.timelines[0].hours, (i32::MIN, i32::MAX));
}
