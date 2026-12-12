use dataset_fixtures::{
    command_actor, command_campaign, command_packet,
    command_session, command_span, states,
};
use dataset_fixtures::command_packet::{ClockAction, Control};
use native_players::clock_changes;
use native_players::clock_log::{self, NO_PLAYER};
use dataset::{Registration, State};
use native_players::campaign_clock::DEFAULT;
use native_players::clock::{
    CLOCK, COVERAGE, DATASET, NO_CLOCK_YET_REASON, NO_COMMANDS_REASON,
    OVERLAP_REASON, PAUSED, PAUSES, PAUSE_UNKNOWN_REASON, PLAYING, RECORDED, SPEED_CHANGES,
};
use views::{Beside, Population, Program};
use widget_data::format::format_shown;
use widget_data::model::{Cell, RowKey};
use widget_data::{Fixed, Format, TextValue, Value};
use widget_models::table::TableCell;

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

fn clock_fixture() -> (
    Vec<(i32, i32)>,
    Vec<dataset_fixtures::SessionStart>,
    Vec<dataset_fixtures::ControlRecord>,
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
                    command_actor(1, 300, "KRR", "Vexil", 0),
                    command_actor(2, 300, "KRR", "Toren", 0),
                ];
                batch.spans[2].speed = Some(2);
                batch.spans[3].speed = Some(2);
                batch.clock = vec![
                    ClockAction { qpc: 600, control: Control::Pause, actor: 1, player: 1, kind: 1 },
                    ClockAction { qpc: 1205, control: Control::Speed, actor: 9, player: 9, kind: 1 },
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
fn players_clock_accumulates_command_time_and_resets_at_a_new_stretch() {
    let (stretches, sessions, controls) = clock_fixture();
    let campaign = command_campaign(&stretches, |_| Some(vec![(300, 5)]), &sessions, &controls, 4);
    let inst = instance();
    dataset_fixtures::shapes::property(&campaign, Registration::Chain(&DATASET), &inst, 16).unwrap();

    let decoded = states(&campaign, Registration::Chain(&DATASET), &inst);

    for (hour, row, recorded, playing, paused, pauses, speeds) in [
        (10, "10", 120, 60, 60, 1, 0),
        (11, "10", 180, 120, 60, 1, 1),
        (12, "10", 240, 120, 120, 2, 1),
        (17, "17", 18, 18, 0, 0, 0),
        (18, "17", 36, 18, 18, 1, 0),
        (19, "17", 96, 78, 18, 1, 0),
        (20, "17", 156, 78, 78, 2, 0),
    ] {
        let state = &decoded[&hour];
        assert_eq!(state.missing, None, "hour {hour}");
        for (column, expected) in [(RECORDED.key, recorded), (PLAYING.key, playing), (PAUSED.key, paused), (PAUSES.key, pauses), (SPEED_CHANGES.key, speeds)] {
            assert_eq!(measured_whole_seconds(cell(state, row, column)), Some(expected), "hour {hour}, {column}");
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
    assert_eq!((DEFAULT.kind, DEFAULT.view, DEFAULT.title, DEFAULT.group, DEFAULT.label), ("campaign-clock", "default", "Campaign Clock", "Overview", "Table"));
    assert_eq!(DEFAULT.hosted(), Ok(()));
    let Program::Stamped(views::Stamped::Table(project)) = DEFAULT.program else {
        panic!("campaign-clock/default must be a table view");
    };
    let options = DEFAULT.options(Vec::new()).unwrap();

    let (stretches, sessions, controls) = clock_fixture();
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
    assert!(!gap_err.to_string().is_empty());
}

#[test]
fn every_pause_and_speed_change_is_listed_with_its_real_time_and_the_player_who_made_it() {
    let (stretches, sessions, controls) = clock_fixture();
    let campaign = command_campaign(&stretches, |_| Some(vec![(300, 5)]), &sessions, &controls, 4);
    let decoded = states(&campaign, Registration::Chain(&clock_log::DATASET), &clock_log::CLOCK_CHANGES.instance(clock_log::CLOCK_CHANGES.defaults()));
    let state = &decoded[&12];
    assert_eq!(state.missing, None);
    let text = |cell: &Cell| match cell {
        Cell::Text(TextValue::Known(text)) => text.as_str().to_owned(),
        Cell::Text(TextValue::NotRecorded(why)) => format!("not recorded: {}", why.as_str()),
        other => format!("{other:?}"),
    };
    let column = |key: &str| state.table.column(key).unwrap();
    let rows: Vec<_> = (0..state.table.len())
        .map(|row| {
            let cell = |key: &str| state.table.cell(row, column(key));
            (measured_whole_seconds(cell(clock_log::DATE.key)), measured_whole_seconds(cell(clock_log::TIME.key)), text(cell(clock_log::CHANGE.key)), text(cell(clock_log::PLAYER.key)), measured_whole_seconds(cell(clock_log::SLOT.key)))
        })
        .collect();
    assert_eq!(
        rows,
        [
            (Some(12), Some(180), "Paused".to_owned(), format!("not recorded: {NO_PLAYER}"), None),
            (Some(11), Some(120), "Speed 3".to_owned(), "not recorded: The player who made this change was not on the recorded player roster.".to_owned(), None),
            (Some(11), Some(120), "Unpaused".to_owned(), format!("not recorded: {NO_PLAYER}"), None),
            (Some(10), Some(60), "Paused".to_owned(), "Vexil".to_owned(), Some(5)),
        ],
        "newest first; real time counts from the session's first recorded moment at ten ticks a second"
    );
    let after_gap = &decoded[&14];
    assert_eq!(after_gap.table.len(), 4, "a change in the unrecorded time before hour 14 is never listed");
    assert!(after_gap.population.refused.is_some(), "the unrecorded hour leaves a warning, not a guess");
    let long = command_campaign(&[(0, clock_log::WINDOW + 2)], |_| Some(vec![]), &[command_session(7, 1)], &[command_packet(4, 7, 1, 1, 0, vec![command_span(0, 60, 0, false), command_span(60, 120, 0, true), command_span(120, 180, 1, true), command_span(180, 240, clock_log::WINDOW + 2, false)], |_| {})], 4);
    let long = states(&long, Registration::Chain(&clock_log::DATASET), &clock_log::CLOCK_CHANGES.instance(clock_log::CLOCK_CHANGES.defaults()));
    assert_eq!(long[&(clock_log::WINDOW - 1)].table.len(), 1, "the pause at hour 0 is shown for seven days");
    assert_eq!(long[&clock_log::WINDOW].table.len(), 0, "and then leaves the list");
    assert_eq!(long[&(clock_log::WINDOW + 2)].table.len(), 1, "a later change still lists");
    assert!(decoded[&17].table.is_empty(), "a new stretch starts its own list");

    assert_eq!((clock_changes::DEFAULT.kind, clock_changes::DEFAULT.title, clock_changes::DEFAULT.group), ("clock-changes", "Pauses & Speed", "Overview"));
    assert_eq!(clock_changes::DEFAULT.hosted(), Ok(()));
    let options = clock_changes::DEFAULT.options(Vec::new()).unwrap();
    let model = clock_changes::clock_table(&options, state, &Population::default(), &Beside::NONE, 12).unwrap();
    assert_eq!(model.len(), 4);
    assert_eq!(model.columns()[model.column(clock_log::TIME.key).unwrap()].format, Format::ClockSeconds);

    let quiet = &decoded[&17];
    let empty = |refused: Option<String>| {
        let population = Population { refused: refused.map(|why| dataset::rows::reason(&why)), ..Population::default() };
        let model = clock_changes::clock_table(&options, quiet, &population, &Beside::NONE, 17).unwrap();
        let said = model.spec().empty.clone().unwrap();
        (said.message.to_string(), said.why.map(|w| w.to_string()))
    };
    assert_eq!(empty(None), (clock_changes::EMPTY.to_owned(), Some(clock_changes::EMPTY_DETAIL.to_owned())), "seven fully recorded days with no change say so");
    let speedless = clock_log::coverage(clock_log::Trouble::Speedless, [5, 6, 7].into_iter());
    assert_eq!(empty(Some(speedless.clone())), (clock_changes::NO_PAUSES.to_owned(), Some(speedless.clone())), "where only game speed went unrecorded, the pauses are known and said, and the span speed was not recorded for is named");
    assert!(speedless.starts_with(clock_log::SPEED_UNRECORDED) && speedless.contains(&widget_data::date::format_hour_span(5, 7)), "{speedless}");
    let missed = clock_log::coverage(clock_log::Trouble::Missed, [5, 9].into_iter());
    assert_eq!(empty(Some(missed.clone())), ("Nothing Seen".to_owned(), Some(missed)), "where pause and speed went unrecorded, no change is asserted");

    let mut earlier = dataset_fixtures::command_packet::test_support::earlier_control();
    let dataset_fixtures::ControlRecord::PlayerCommands { packet, .. } = &mut earlier else { unreachable!() };
    packet.lost = 1;
    let partial = command_campaign(&[(100, 100)], |_| Some(vec![(3, 5)]), &[command_session(7, 1)], &[earlier], 4);
    let changes = states(&partial, Registration::Chain(&clock_log::DATASET), &clock_log::CLOCK_CHANGES.instance(clock_log::CLOCK_CHANGES.defaults()));
    let warning = changes[&100].population.refused.as_ref().unwrap().as_str();
    assert!(warning.contains(clock_log::SPEED_UNRECORDED), "{warning}");
    assert_eq!(empty(Some(warning.to_owned())).0, "Nothing Seen", "incomplete pause coverage cannot establish that no pauses occurred: {warning}");
}

#[test]
fn a_recording_from_before_game_speed_keeps_its_clock_eapm_and_pauses() {
    use dataset_fixtures::command_packet::test_support::earlier_control;
    use native_players::clock::SPEED_UNRECORDED_REASON;
    let campaign = command_campaign(&[(100, 100)], |_| Some(vec![(3, 5)]), &[command_session(7, 1)], &[earlier_control()], 4);

    let clock = states(&campaign, Registration::Chain(&DATASET), &instance());
    let state = &clock[&100];
    assert_eq!(state.missing, None);
    for (column, expected) in [(RECORDED.key, 120), (PLAYING.key, 50), (PAUSED.key, 70), (PAUSES.key, 1)] {
        assert_eq!(measured_whole_seconds(cell(state, "100", column)), Some(expected), "{column}");
    }
    assert!(matches!(cell(state, "100", SPEED_CHANGES.key), Cell::Value(Value::NotRecorded(why)) if why.as_str() == SPEED_UNRECORDED_REASON), "a stretch with no hour of recorded game speed has no speed change count");

    let apm = states(&campaign, Registration::Chain(&native_players::apm::DATASET), &native_players::apm::APM.instance(native_players::apm::APM.defaults()));
    let eapm = apm[&100].table.column(native_players::apm::EAPM.key).unwrap();
    assert_eq!(apm[&100].table.len(), 1);
    assert_eq!(apm[&100].table.cell(0, eapm).value().and_then(Value::measured), Some(Fixed::new(12, 1).unwrap()), "one order in fifty unpaused seconds");

    let changes = states(&campaign, Registration::Chain(&clock_log::DATASET), &clock_log::CLOCK_CHANGES.instance(clock_log::CLOCK_CHANGES.defaults()));
    let table = &changes[&100].table;
    assert_eq!(table.len(), 1);
    assert!(matches!(table.cell(0, table.column(clock_log::CHANGE.key).unwrap()), Cell::Text(TextValue::Known(word)) if word.as_str() == "Paused"));
    assert!(matches!(table.cell(0, table.column(clock_log::PLAYER.key).unwrap()), Cell::Text(TextValue::NotRecorded(why)) if why.as_str() == clock_log::EARLIER));
    assert!(changes[&100].population.refused.as_ref().is_some_and(|why| why.as_str().starts_with(clock_log::SPEED_UNRECORDED)));
}
