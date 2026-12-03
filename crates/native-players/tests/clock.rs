use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bake::testing::{
    ControlRecord, SessionStart, assert_pin, check_dataset, command_actor, command_campaign, command_packet,
    command_session, command_span, dir, states,
};
use dashboard_players::products::campaign_clock::{CampaignClockParams, CampaignClockReply};
use dataset::testing::{recording_bytes, snapshot};
use dataset::{Registration, State};
use native_players::campaign_clock::DEFAULT;
use native_players::clock::{
    CLOCK, COVERAGE, DATASET, INCOMPLETE_WARNING, NO_CLOCK_YET_REASON, NO_COMMANDS_REASON,
    OVERLAP_REASON, PAUSED, PAUSE_UNKNOWN_REASON, PLAYING, RECORDED,
};
use views::{Beside, Population, Program};
use widget_core::format::format_shown;
use widget_core::model::{Cell, RowKey};
use widget_core::{Fixed, Format, TextValue, Value};
use replay_data::rows::{CampaignRow, TableId};
use widget_table::TableCell;

fn instance() -> dataset::Instance {
    CLOCK.instance(CLOCK.defaults())
}

fn cell<'a>(state: &'a State, row_key: &str, col_key: &str) -> &'a Cell {
    let row = state
        .table
        .position(&RowKey::from(row_key))
        .unwrap_or_else(|| panic!("row {row_key} missing from {:?}", state.table.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>()));
    let col = state.table.column(col_key).unwrap_or_else(|| panic!("column {col_key} missing"));
    state.table.cell(row, col)
}

fn measured_whole_seconds(cell: &Cell) -> Option<i128> {
    cell.value().and_then(Value::measured).map(Fixed::trunc)
}

fn oracle_fixture() -> (
    Vec<(i32, i32)>,
    Vec<bake::testing::SessionStart>,
    Vec<bake::testing::ControlRecord>,
) {
    let stretches = vec![(10, 14), (17, 20)];
    let sessions = vec![command_session(7, 10), command_session(8, 3)];
    let controls = vec![
        command_packet(
            4,
            7,
            1,
            1,
            0,
            vec![
                command_span(0, 600, 10, false),
                command_span(600, 1205, 10, true),
                command_span(1205, 1805, 11, false),
                command_span(1805, 2400, 12, true),
                command_span(3000, 3600, 14, false),
            ],
            |batch| {
                batch.actors = vec![
                    command_actor(1, 300, "KRR", "Vexil", b"vex", 0),
                    command_actor(2, 300, "KRR", "Toren", b"tor", 0),
                ];
            },
        ),
        command_packet(
            4,
            7,
            2,
            1,
            0,
            vec![
                command_span(100, 280, 17, false),
                command_span(280, 460, 18, true),
            ],
            |_| {},
        ),
        command_packet(
            4,
            8,
            3,
            2,
            0,
            vec![
                command_span(0, 180, 19, false),
                command_span(180, 360, 20, true),
            ],
            |_| {},
        ),
    ];
    (stretches, sessions, controls)
}

#[test]
fn players_clock_matches_old_campaign_clock_to_the_second_across_every_hour() {
    let (stretches, sessions, controls) = oracle_fixture();
    let campaign = command_campaign(&stretches, |_| Some(vec![(300, 5)]), &sessions, &controls, 4);
    let inst = instance();
    check_dataset(&campaign, Registration::Chain(&DATASET), &inst, &[2, 5, 8]).unwrap();
    bake::carried::check_dataset(&campaign, Registration::Chain(&DATASET), &inst, &[2, 5, 8]).unwrap();
    bake::shapes::property(&campaign, Registration::Chain(&DATASET), &inst, 16).unwrap();

    let decoded = states(&campaign, Registration::Chain(&DATASET), &inst);

    for &(stretch_first, stretch_last) in &stretches {
        for hour in stretch_first..=stretch_last {
            let state = &decoded[&hour];
            let old = campaign_clock_oracle(&stretches, &sessions, &controls, 4, stretch_first, hour);
            assert!(old.available, "hour {hour}: old reply should be available");
            assert_eq!(state.missing, None, "hour {hour}: native state should not be withheld");
            let row_key = stretch_first.to_string();
            let rec = measured_whole_seconds(cell(state, &row_key, RECORDED.key)).unwrap();
            let play = measured_whole_seconds(cell(state, &row_key, PLAYING.key)).unwrap();
            let pause = measured_whole_seconds(cell(state, &row_key, PAUSED.key)).unwrap();

            assert_eq!(rec, old.recorded_seconds.unwrap().trunc() as i128, "hour {hour} recorded seconds");
            assert_eq!(play, old.playing_seconds.unwrap().trunc() as i128, "hour {hour} playing seconds");
            assert_eq!(pause, old.paused_seconds.unwrap().trunc() as i128, "hour {hour} paused seconds");

            match cell(state, &row_key, COVERAGE.key) {
                Cell::Text(TextValue::Known(text)) => {
                    assert!(old.complete, "hour {hour}: native says Complete while old says incomplete");
                    assert_eq!(text.as_str(), "Complete");
                }
                Cell::Text(TextValue::Partial { text, reason, .. }) => {
                    assert!(!old.complete, "hour {hour}: native says Incomplete while old says complete");
                    assert_eq!(text.as_str(), "Incomplete");
                    assert_eq!(reason.as_str(), INCOMPLETE_WARNING);
                }
                other => panic!("hour {hour}: unexpected coverage cell {other:?}"),
            }
        }
    }

    for gap_hour in 15..=16 {
        assert!(decoded[&gap_hour].missing.is_some(), "gap hour {gap_hour} must be withheld");
        assert!(decoded[&gap_hour].table.is_empty());
    }
}

#[test]
fn players_clock_handles_fractional_ticks_unknown_pause_overlaps_and_absent_commands() {
    let inst = instance();

    let empty = command_campaign(&[(0, 2)], |_| Some(vec![]), &[command_session(7, 1)], &[], 4);
    let empty_states = states(&empty, Registration::Chain(&DATASET), &inst);
    for hour in 0..=2 {
        assert_eq!(empty_states[&hour].missing.as_deref(), Some(NO_COMMANDS_REASON));
    }

    let leading_gap_controls = vec![command_packet(4, 7, 1, 1, 0, vec![command_span(0, 60, 2, false)], |_| {})];
    let leading_gap = command_campaign(&[(0, 2)], |_| Some(vec![]), &[command_session(7, 1)], &leading_gap_controls, 4);
    let leading_states = states(&leading_gap, Registration::Chain(&DATASET), &inst);
    assert_eq!(leading_states[&0].missing.as_deref(), Some(NO_CLOCK_YET_REASON));
    assert_eq!(leading_states[&1].missing.as_deref(), Some(NO_CLOCK_YET_REASON));
    assert_eq!(leading_states[&2].missing, None);
    assert_eq!(measured_whole_seconds(cell(&leading_states[&2], "0", RECORDED.key)), Some(60));
    assert!(matches!(cell(&leading_states[&2], "0", COVERAGE.key), Cell::Text(TextValue::Partial { text, .. }) if text.as_str() == "Incomplete"));

    let frac_controls: Vec<_> = (0..10)
        .map(|i| command_packet(4, 7, i + 1, 1, 0, vec![command_span(i, i + 1, 0, i % 2 == 0)], |_| {}))
        .collect();
    let frac = command_campaign(&[(0, 0)], |_| Some(vec![]), &[command_session(7, 10)], &frac_controls, 4);
    let frac_states = states(&frac, Registration::Chain(&DATASET), &inst);
    assert_eq!(cell(&frac_states[&0], "0", RECORDED.key).value().and_then(Value::measured), Some(Fixed::integer(1)));
    assert_eq!(cell(&frac_states[&0], "0", PLAYING.key).value().and_then(Value::measured), Some(Fixed::new(5, 1).unwrap()));
    assert_eq!(cell(&frac_states[&0], "0", PAUSED.key).value().and_then(Value::measured), Some(Fixed::new(5, 1).unwrap()));

    let mut unknown_span = command_span(0, 90, 0, false);
    unknown_span.complete = false;
    let unknown_controls = vec![command_packet(4, 7, 1, 1, 0, vec![unknown_span], |_| {})];
    let unknown = command_campaign(&[(0, 0)], |_| Some(vec![]), &[command_session(7, 1)], &unknown_controls, 4);
    let unknown_states = states(&unknown, Registration::Chain(&DATASET), &inst);
    assert_eq!(unknown_states[&0].missing, None);
    assert_eq!(measured_whole_seconds(cell(&unknown_states[&0], "0", RECORDED.key)), Some(90));
    assert!(matches!(
        cell(&unknown_states[&0], "0", PLAYING.key),
        Cell::Value(Value::NotRecorded(why)) if why.as_str() == PAUSE_UNKNOWN_REASON
    ));
    assert!(matches!(
        cell(&unknown_states[&0], "0", PAUSED.key),
        Cell::Value(Value::NotRecorded(why)) if why.as_str() == PAUSE_UNKNOWN_REASON
    ));
    assert!(matches!(
        cell(&unknown_states[&0], "0", COVERAGE.key),
        Cell::Text(TextValue::Partial { text, .. }) if text.as_str() == "Incomplete"
    ));

    for second_session in [7u64, 8u64] {
        let overlap_controls = vec![
            command_packet(4, 7, 1, 1, 0, vec![command_span(0, 60, 0, false)], |_| {}),
            command_packet(4, second_session, 2, 1, 0, vec![command_span(30, 90, 0, true)], |_| {}),
        ];
        let overlap = command_campaign(
            &[(0, 0)],
            |_| Some(vec![]),
            &[command_session(7, 1), command_session(8, 1)],
            &overlap_controls,
            4,
        );
        let overlap_states = states(&overlap, Registration::Chain(&DATASET), &inst);
        assert_eq!(overlap_states[&0].missing.as_deref(), Some(OVERLAP_REASON));
        assert!(overlap_states[&0].table.is_empty());
    }
}

#[test]
fn campaign_clock_view_projects_formatted_table_and_refuses_withheld_hours() {
    assert_eq!((DEFAULT.kind, DEFAULT.view, DEFAULT.title, DEFAULT.group, DEFAULT.label), ("campaign-clock", "default", "Campaign clock", "Overview", "Table"));
    assert_eq!(DEFAULT.hosted(), Ok(()));
    let Program::Stamped(views::Stamped::Table(project)) = DEFAULT.program else {
        panic!("campaign-clock/default must be a table view");
    };
    let options = DEFAULT.options(Vec::new()).unwrap();

    let (stretches, sessions, controls) = oracle_fixture();
    let campaign = command_campaign(&stretches, |_| Some(vec![(300, 5)]), &sessions, &controls, 4);
    let decoded = states(&campaign, Registration::Chain(&DATASET), &instance());

    let state = &decoded[&12];
    let model = project(&options, state, &Population::default(), &Beside::NONE, 12).unwrap();
    assert_eq!(model.len(), 1);
    let rec_col = model.column(RECORDED.key).unwrap();
    let play_col = model.column(PLAYING.key).unwrap();
    let pause_col = model.column(PAUSED.key).unwrap();
    let cov_col = model.column(COVERAGE.key).unwrap();
    assert_eq!(model.columns()[rec_col].format, Format::ClockSeconds);
    assert_eq!(format_shown(model.rows().cell(0, rec_col).value().unwrap().measured().unwrap(), &Format::ClockSeconds).unwrap(), "0:04:00");
    assert_eq!(format_shown(model.rows().cell(0, play_col).value().unwrap().measured().unwrap(), &Format::ClockSeconds).unwrap(), "0:02:00");
    assert_eq!(format_shown(model.rows().cell(0, pause_col).value().unwrap().measured().unwrap(), &Format::ClockSeconds).unwrap(), "0:02:00");
    assert!(matches!(model.rows().cell(0, cov_col), TableCell::Text(TextValue::Known(t), _) if t.as_str() == "Complete"));

    let gap_err = project(&options, &decoded[&15], &Population::default(), &Beside::NONE, 15).unwrap_err();
    assert!(!gap_err.is_empty());
}

#[test]
fn players_clock_pin_v1() {
    let (stretches, sessions, controls) = oracle_fixture();
    let campaign = command_campaign(&stretches, |_| Some(vec![(300, 5)]), &sessions, &controls, 4);
    let inst = instance();
    assert_pin(
        &campaign,
        Registration::Chain(&DATASET),
        &inst,
        &[3, 6],
        1,
        "3105 bytes 6230007863436f94a97d34c952dcf62da3d8cde57f0e5de5de6785454a7b76f7",
    );
}

fn campaign_clock_oracle(
    stretches: &[(i32, i32)],
    sessions: &[SessionStart],
    controls: &[ControlRecord],
    branch: u64,
    first_hour: i32,
    last_hour: i32,
) -> CampaignClockReply {
    use replay_data::identity::IdentityCodec;
    let max_hour = stretches.iter().map(|s| s.1).max().unwrap_or(0).max(last_hour).max(0);
    let units = u32::try_from(max_hour + 1).unwrap().div_ceil(720).max(1);
    let default_session = command_session(1, 1);
    let identity = sessions.first().map_or(&default_session.identity, |s| &s.identity);
    let mut content = Vec::new();
    identity.encode(&mut content).unwrap();
    let bytes = recording_bytes(units, content, |synthetic, ordinal| {
        let hour = i32::try_from(ordinal).unwrap();
        if stretches.iter().any(|&(a, b)| a <= hour && hour <= b) {
            snapshot(synthetic, TableId::Campaign, &[CampaignRow { id: b"fold tests".to_vec() }]);
        }
    });
    let root = dir();
    std::fs::create_dir_all(&root.0).unwrap();
    let path = root.0.join("oracle.battleplan");
    std::fs::write(&path, &bytes).unwrap();
    let rec = replay_recording::columnar_frames::Recording::open_path(&path).unwrap();
    let kept_sessions = if sessions.is_empty() { vec![default_session] } else { sessions.to_vec() };
    let records = replay_recording::records::Records {
        sessions: kept_sessions,
        ..Default::default()
    };
    replay::campaign::writer::revise(
        &path,
        &rec,
        &replay::campaign::writer::Addition { records: Some(&records), facts: None },
        true,
        1,
    )
    .unwrap();
    drop(rec);
    let mut replay = replay::campaign::Replay::open_path(&path).unwrap();
    replay.controls = controls.to_vec();
    replay.index = (0..units)
        .map(|page| replay::campaign::BlockIndex {
            branch,
            first_hour: i32::try_from(page * 720).unwrap(),
            last_hour: i32::try_from((page + 1) * 720 - 1).unwrap(),
            run: 0,
            page,
        })
        .collect();
    let cancelled = AtomicBool::new(false);
    let source = dashboard_base::Source::from_replay(
        dashboard_base::SourceKey { source_id: "oracle".into(), revision: "1".into() },
        PathBuf::from("synthetic.battleplan"),
        Arc::new(replay),
        &cancelled,
    )
    .unwrap();
    let index = replay::campaign::commands::index_branch(source.replay_ref(), branch, || Ok(())).unwrap();
    let coverage = dashboard_players::products::campaign_clock::RecordedCoverage::for_branch(&source, branch, &cancelled).unwrap();
    dashboard_players::products::campaign_clock::query(
        &index,
        &coverage,
        &CampaignClockParams { branch_id: branch.to_string(), first_hour, last_hour },
        &cancelled,
    )
    .unwrap()
}
