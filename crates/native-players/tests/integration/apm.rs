use std::sync::Arc;

use dataset_fixtures::{
    ControlRecord, Held, SessionStart, command_actor, command_campaign, command_packet, command_session,
    command_span, series, states,
};
use dataset_fixtures::command_packet::{Event, Origin};
use dataset::testing::Campaign;
use dataset::{Registration, State};
use native_players::apm::{
    APM, BELOW, DATASET, EAPM, GAP, HOUR_UNKNOWN, NOT_RECORDED, ORDERS, ORDERS_UNKNOWN, PAUSED, PAUSED_UNKNOWN, PLAYED, PLAYER, PLAYER_APM, PLAYER_DATASET,
    PRESENT, RATE_UNKNOWN, SERIES_DECIMALS, UNPAUSED, unattributed,
};
use native_players::eapm::{GRAPH, INCLUDE_PAUSED, PLAYERS, TABLE, TIME};
use views::OptionValue;
use views::{Beside, Population, Program, Side};
use widget_data::model::{Cell, Column, Paint, RowKey, Table};
use widget_data::{Bound, Fixed, Reason, Text, TextValue, Value};

const KRR: u64 = 5;
const QRL: u64 = 6;

fn instance() -> dataset::Instance {
    APM.instance(APM.defaults())
}

fn instance_with(descriptor: &'static dataset::Descriptor, params: &[(&str, &str)]) -> dataset::Instance {
    descriptor.instance(descriptor.params(params.iter().copied()).unwrap())
}

fn order(qpc: u64, hour: i32, actor: u64, origin: Origin, paused: bool, kind: u32) -> Event {
    Event {
        qpc,
        hour,
        actor,
        player: i32::try_from(actor).unwrap(),
        kind,
        command_country: Some(300),
        origin,
        sequence: u32::try_from(qpc).unwrap(),
        paused,
    }
}

fn played(qpc: u64, hour: i32, actor: u64) -> Event {
    order(qpc, hour, actor, Origin::PlayerOrder, false, 1)
}

const STRETCHES: [(i32, i32); 2] = [(10, 15), (18, 20)];

fn fixture() -> (Vec<SessionStart>, Vec<ControlRecord>) {
    fixture_naming("Toren")
}

fn fixture_naming(toren: &str) -> (Vec<SessionStart>, Vec<ControlRecord>) {
    let sessions = vec![command_session(7, 10)];
    let first = command_packet(
        4,
        7,
        1,
        1,
        0,
        vec![
            command_span(0, 300, 10, false),
            command_span(300, 600, 10, true),
            command_span(600, 1200, 11, false),
            command_span(1800, 2100, 13, false),
            command_span(2100, 2400, 13, true),
            command_span(2400, 2700, 14, true),
            command_span(2700, 3300, 15, false),
        ],
        |batch| {
            batch.actors = vec![
                command_actor(1, 300, "KRR", "Vexil", 0),
                command_actor(2, 300, "KRR", toren, 0),
                command_actor(3, 301, "QRL", "Mirel", 0),
                command_actor(4, 9999, "ZZX", "Ghost", 0),
                command_actor(5, 0, "", "Watcher", 0),
            ];
            batch.events = vec![
                played(10, 10, 1),
                played(20, 10, 1),
                played(50, 10, 2),
                played(100, 10, 3),
                played(150, 10, 4),
                order(400, 10, 1, Origin::PlayerOrder, true, 1),
                played(700, 11, 1),
                played(800, 11, 3),
                played(900, 11, 3),
                played(1900, 13, 2),
                order(2200, 13, 1, Origin::PlayerOrder, true, 99),
            ];
        },
    );
    let second = command_packet(
        4,
        7,
        2,
        1,
        0,
        vec![command_span(5000, 5300, 18, false), command_span(5300, 5600, 19, false), command_span(5600, 5900, 20, false)],
        |batch| {
            batch.actors = vec![command_actor(1, 300, "KRR", "Vexil", 5000), command_actor(3, 301, "QRL", "Mirel", 5000)];
            batch.events = vec![played(5100, 18, 1), played(5400, 19, 3), played(5450, 19, 3), order(5700, 20, 3, Origin::Unresolved, false, 1)];
        },
    );
    (sessions, vec![first, second])
}

fn campaign() -> Campaign {
    let (sessions, controls) = fixture();
    command_campaign(&STRETCHES, |_| Some(vec![(300, 5), (301, 6)]), &sessions, &controls, 4)
}

fn cell<'a>(state: &'a State, slot: u64, column: &str) -> &'a Cell {
    let row = state.table.position(&RowKey::new(format!("#{slot}"))).unwrap_or_else(|| panic!("no row for slot {slot}"));
    state.table.cell(row, state.table.column(column).unwrap())
}

fn value(state: &State, slot: u64, column: &str) -> Value {
    cell(state, slot, column).value().cloned().unwrap()
}

fn fixed(units: i128, scale: u8) -> Fixed {
    Fixed::new(units, scale).unwrap()
}

fn gap(value: Fixed) -> Value {
    Value::partial(value, dataset::rows::reason(GAP), Bound::Partial)
}

#[test]
fn players_apm_keeps_running_totals_per_country_and_a_rate_over_the_last_unpaused_minute() {
    let campaign = campaign();
    let inst = instance();
    let decoded = states(&campaign, Registration::Chain(&DATASET), &inst);
    let lines = series(&campaign, Registration::Chain(&DATASET), &inst);

    let ten = &decoded[&10];
    assert_eq!(ten.missing, None);
    assert_eq!(ten.table.len(), 2, "two placed countries; the observer has no row and the unplaced country is counted, not shown");
    assert_eq!(value(ten, KRR, EAPM.key), Value::known(Fixed::integer(6)), "three orders by two co-op players in half an unpaused minute counted once");
    assert_eq!(value(ten, KRR, ORDERS.key), Value::known(Fixed::integer(3)));
    assert_eq!(value(ten, KRR, PAUSED.key), Value::known(Fixed::integer(1)));
    assert_eq!(value(ten, KRR, PLAYED.key), Value::known(Fixed::integer(30)));
    assert_eq!(value(ten, QRL, EAPM.key), Value::known(Fixed::integer(2)));
    assert_eq!(lines.at(10, KRR), Held::Missing(Arc::from(UNPAUSED.window_short)), "half a minute of play is not yet a whole minute behind the point");
    assert_eq!(lines.at(10, QRL), Held::Missing(Arc::from(UNPAUSED.window_short)));

    let eleven = &decoded[&11];
    assert_eq!(value(eleven, KRR, EAPM.key), Value::known(fixed(2_666_666, 6)), "four orders in one and a half minutes, cut, never rounded");
    assert_eq!(value(eleven, KRR, PLAYED.key), Value::known(Fixed::integer(90)));
    assert_eq!(lines.at(11, KRR), Held::Value(1_000), "the last unpaused minute is hour 11 alone, holding one order");
    assert_eq!(lines.at(11, QRL), Held::Value(2_000));

    assert!(lines.dark(12).is_some_and(|dark| dark.reason().as_ref() == GAP), "no capture observed hour 12");
    let twelve = &decoded[&12];
    assert_eq!(value(twelve, KRR, EAPM.key), gap(fixed(2_666_666, 6)), "a period with an unobserved hour keeps its totals as partial, never zero");

    let thirteen = &decoded[&13];
    assert!(matches!(value(thirteen, KRR, PAUSED.key), Value::NotRecorded(why) if why.as_str() == PAUSED_UNKNOWN));
    assert!(
        matches!(value(thirteen, KRR, ORDERS.key), Value::NotRecorded(why) if why.as_str() == ORDERS_UNKNOWN),
        "the capture's clock jumped from hour 11 to 13 while KRR was playing, so the period's orders and time are not whole"
    );
    assert!(matches!(value(thirteen, KRR, EAPM.key), Value::NotRecorded(why) if why.as_str() == RATE_UNKNOWN));
    assert_eq!(lines.at(13, KRR), Held::Missing(Arc::from(UNPAUSED.window_short)), "the unobserved hour 12 and the clock's jump start the minute again");

    assert_eq!(lines.at(14, KRR), Held::Missing(Arc::from(UNPAUSED.hour_no_time)), "a paused hour has no rate, not a zero");

    assert!(lines.dark(15).is_some(), "the seam between two captures is not observed");

    let nineteen = &decoded[&19];
    assert_eq!(value(nineteen, QRL, ORDERS.key), gap(Fixed::integer(2)), "a new stretch starts its totals again");
    assert_eq!(value(nineteen, KRR, ORDERS.key), gap(Fixed::integer(1)), "the seam hour 18 is unobserved, so the new stretch is partial");
    assert_eq!(lines.at(19, QRL), Held::Missing(Arc::from(UNPAUSED.window_short)), "a new stretch starts its minute again");
    let unclear = format!("{GAP} {}", unattributed(1));
    assert!(
        matches!(value(&decoded[&20], QRL, EAPM.key), Value::Partial { reason, bound: Bound::Partial, .. } if reason.as_str() == unclear),
        "an unresolved order leaves the rate shown, named as a bound, not withheld"
    );
    assert_eq!(value(&decoded[&20], QRL, ORDERS.key), Value::partial(Fixed::integer(2), dataset::rows::reason(&unclear), Bound::Partial));
    assert_eq!(lines.at(20, QRL), Held::AtLeast(2_000, Arc::from(unattributed(1))), "two orders in the last unpaused minute, and one more that may count");
    assert_eq!(lines.at(20, KRR), Held::Value(0), "a player present without orders has a rate of zero");
    assert_eq!(SERIES_DECIMALS, 3);
}

#[test]
fn players_apm_withholds_without_commands_and_names_tiny_rates_as_bounds() {
    let inst = instance();
    let empty = command_campaign(&[(0, 2)], |_| Some(vec![]), &[command_session(7, 1)], &[], 4);
    let held = states(&empty, Registration::Chain(&DATASET), &inst);
    for hour in 0..=2 {
        assert_eq!(held[&hour].missing.as_deref(), Some(NOT_RECORDED));
    }
    let lines = series(&empty, Registration::Chain(&DATASET), &inst);
    assert!(lines.dark(1).is_some_and(|dark| dark.reason().as_ref() == NOT_RECORDED));

    let clock = command_packet(4, 7, 1, 1, 0, vec![command_span(0, 600, 1, false)], |batch| {
        batch.kinds.clear();
        batch.spans[0].complete = false;
        batch.spans[0].speed = Some(2);
    });
    let sampled = command_campaign(&[(1, 1)], |_| Some(vec![]), &[command_session(7, 1)], &[clock], 4);
    for (data, query) in [(&DATASET, instance()), (&PLAYER_DATASET, PLAYER_APM.instance(PLAYER_APM.defaults()))] {
        let sampled_states = states(&sampled, Registration::Chain(data), &query);
        assert_eq!(sampled_states[&1].missing.as_deref(), Some(NOT_RECORDED));
    }
    let lines = series(&sampled, Registration::Chain(&DATASET), &inst);
    assert!(lines.dark(1).is_some_and(|dark| dark.reason().as_ref() == NOT_RECORDED));

    let slow = vec![command_packet(4, 7, 1, 1, 0, vec![command_span(0, 3_000_000_000, 0, false)], |batch| {
        batch.actors = vec![command_actor(1, 300, "KRR", "Vexil", 0)];
        batch.events = vec![played(10, 0, 1)];
    })];
    let tiny = command_campaign(&[(0, 0)], |_| Some(vec![(300, 5)]), &[command_session(7, 1)], &slow, 4);
    let tiny_states = states(&tiny, Registration::Chain(&DATASET), &inst);
    assert_eq!(value(&tiny_states[&0], KRR, EAPM.key), Value::partial(Fixed::ZERO, dataset::rows::reason(BELOW), Bound::AtLeast));
    assert_eq!(series(&tiny, Registration::Chain(&DATASET), &inst).at(0, KRR), Held::Missing(Arc::from(BELOW)));
}

fn labels() -> Arc<State> {
    let mut t = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    for (key, name, paint) in [("KRR#5", "Karran", 2), ("QRL#6", "Querel", 3)] {
        let tag = key.split_once('#').map_or(key, |(tag, _)| tag);
        let known = TextValue::from_option(Some(name), Reason::new("not recorded").unwrap());
        let art = Cell::Art(widget_data::Art::new(format!("flag-chain/1/{tag}"), tag));
        t.push(RowKey::from(key), vec![Cell::Text(known), Cell::Paint(Paint::Series(paint)), art, Cell::Text(TextValue::from_option(Some(tag), Reason::new("x").unwrap()))]).unwrap();
    }
    Arc::new(State::new(t))
}

#[test]
fn eapm_is_one_widget_with_a_graph_and_a_table_named_through_world_countries() {
    for (view, id, label) in [(&GRAPH, "graph", "Graph"), (&TABLE, "table", "Table"), (&PLAYERS, "players", "Players")] {
        assert_eq!((view.kind, view.view, view.title, view.group, view.label), ("eapm", id, "eAPM", "Overview", label));
        assert_eq!(view.hosted(), Ok(()));
        let named = if id == "graph" { "world.holders" } else { "world.countries" };
        assert_eq!(view.reads[1].dataset.name, named, "countries are named beside the dataset; the graph over time by who held each slot when");
    }
    let Program::Stamped(views::Stamped::Table(project)) = TABLE.program else { panic!("eapm/table is a table") };
    let decoded = states(&campaign(), Registration::Chain(&DATASET), &instance());
    let sides = [Side::Read(labels())];
    let beside = Beside::new(TABLE.beside(), &sides);
    let model = project(&TABLE.options(Vec::new()).unwrap(), &decoded[&11], &Population::default(), &beside, 11).unwrap();
    assert_eq!(model.len(), 2);
    let mut keys: Vec<&str> = (0..model.len()).map(|row| model.rows().key(row).as_str()).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["KRR#5", "QRL#6"], "rows are keyed by world.countries");
    for column in [EAPM.key, ORDERS.key, PAUSED.key, PLAYED.key] {
        let at = model.column(column).unwrap_or_else(|| panic!("the table shows {column}, the paused actions included"));
        assert!(model.spec().looks[at].hint.is_some(), "{column} explains itself in its header");
    }
    let head = |m: &widget_models::table::TableModel| m.columns()[m.column(EAPM.key).unwrap()].label.to_string();
    assert_eq!((head(&model), model.spec().foot_unit.as_deref()), ("eAPM".to_owned(), Some("eAPM Since The Stretch Began")), "the table ranks the rate since the stretch began and says so beside it");
    let paused_on = || vec![(INCLUDE_PAUSED.name.to_owned(), OptionValue::Toggle(true))];
    let counted = project(&TABLE.options(paused_on()).unwrap(), &decoded[&11], &Population::default(), &beside, 11).unwrap();
    assert_eq!((head(&counted), counted.spec().foot_unit.as_deref()), ("APM".to_owned(), Some("APM Since The Stretch Began")), "with paused orders counted it is plain APM, at the head and in the foot");
    let graph = |given: Vec<(String, OptionValue)>| native_players::eapm::graph_basis(&GRAPH.options(given).unwrap());
    assert_eq!(graph(Vec::new()), "eAPM \u{b7} Rate Over The Last Minute Of Play", "the graph plots a rolling minute on real time");
    assert_eq!(graph(vec![(TIME.name.to_owned(), OptionValue::Choice("game".into()))]), "eAPM \u{b7} Each Game Hour's Own Rate");
    assert_eq!(graph(paused_on()), "APM \u{b7} Rate Over The Last Minute Of Play");
    let Program::Stamped(views::Stamped::Table(players)) = PLAYERS.program else { panic!("eapm/players is a table") };
    let by_player = states(&campaign(), Registration::Chain(&PLAYER_DATASET), &PLAYER_APM.instance(PLAYER_APM.defaults()));
    let model = players(&PLAYERS.options(Vec::new()).unwrap(), &by_player[&11], &Population::default(), &beside, 11).unwrap();
    let mut keys: Vec<&str> = (0..model.len()).map(|row| model.rows().key(row).as_str()).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["KRR#5:0", "KRR#5:1", "QRL#6:2"], "each player of a co-op country has a row");
    let at = model.column(PLAYER.key).expect("the players table names each player");
    assert!(model.spec().looks[at].hint.is_some());
    assert!(!model.spec().looks[at].hideable, "co-op players share a country, so the player's name is part of what tells rows apart and never hides for room");
    assert!(project(&TABLE.options(Vec::new()).unwrap(), &states(&command_campaign(&[(0, 0)], |_| Some(vec![]), &[command_session(7, 1)], &[], 4), Registration::Chain(&DATASET), &instance())[&0], &Population::default(), &beside, 0).is_err());
}

#[test]
fn players_apm_pin_v2() {
    dataset_fixtures::shapes::property(&campaign(), Registration::Chain(&DATASET), &instance(), 16).unwrap();
    dataset_fixtures::shapes::property(&campaign(), Registration::Chain(&PLAYER_DATASET), &PLAYER_APM.instance(PLAYER_APM.defaults()), 16).unwrap();
    dataset_fixtures::shapes::property(&paced(&steady_with_pause()), Registration::Chain(&DATASET), &instance(), 16).unwrap();
    dataset_fixtures::shapes::property(&campaign(), Registration::Chain(&DATASET), &instance_with(&APM, &[("paused", "counted"), ("axis", "game")]), 16).unwrap();
}

fn paced(hours: &[(u64, bool, u64, u64)]) -> Campaign {
    let (mut spans, mut events, mut qpc) = (Vec::new(), Vec::new(), 0);
    for (hour, &(ticks, paused, orders, unresolved)) in (0..).zip(hours) {
        spans.push(command_span(qpc, qpc + ticks, hour, paused));
        events.extend((0..orders).map(|n| order(qpc + 1 + n, hour, 1, Origin::PlayerOrder, false, 1)));
        events.extend((0..unresolved).map(|n| order(qpc + 1 + orders + n, hour, 1, Origin::Unresolved, false, 1)));
        qpc += ticks;
    }
    let last = i32::try_from(hours.len()).unwrap() - 1;
    let packet = command_packet(4, 7, 1, 1, 0, spans, |batch| {
        batch.actors = vec![command_actor(1, 300, "KRR", "Vexil", 0)];
        batch.events = events;
    });
    command_campaign(&[(0, last)], |_| Some(vec![(300, 5)]), &[command_session(7, 10)], &[packet], 4)
}

#[test]
fn the_eapm_line_reads_the_same_at_every_game_speed() {
    let inst = instance();
    let slow = series(&paced(&[(600, false, 6, 0); 4]), Registration::Chain(&DATASET), &inst);
    let fast_hours: Vec<_> = (0..24).map(|hour| (100, false, if hour % 2 == 0 { 2 } else { 0 }, 0)).collect();
    let fast = series(&paced(&fast_hours), Registration::Chain(&DATASET), &inst);
    for hour in 0..4 {
        assert_eq!(slow.at(hour, KRR), Held::Value(6_000), "a slow hour is a whole unpaused minute of six orders");
    }
    for hour in 0..5 {
        assert_eq!(fast.at(hour, KRR), Held::Missing(Arc::from(UNPAUSED.window_short)), "ten-second hours fill a minute only at hour 5");
    }
    for hour in 5..24 {
        assert_eq!(fast.at(hour, KRR), Held::Value(6_000), "ten-second hours alternating two orders and none read six a minute at hour {hour}, never twelve or zero");
    }
}

fn steady_with_pause() -> Vec<(u64, bool, u64, u64)> {
    (0..17).map(|hour| if hour == 8 { (100, true, 0, 0) } else { (100, false, 1, u64::from(hour == 10)) }).collect()
}

#[test]
fn the_eapm_line_keeps_its_minute_across_a_pause_and_bounds_it_while_an_unattributed_order_is_in_it() {
    let inst = instance();
    let campaign = paced(&steady_with_pause());
    let lines = series(&campaign, Registration::Chain(&DATASET), &inst);
    assert_eq!(lines.at(7, KRR), Held::Value(6_000));
    assert_eq!(lines.at(8, KRR), Held::Missing(Arc::from(UNPAUSED.hour_no_time)), "a paused hour has no rate, not a zero");
    assert_eq!(lines.at(9, KRR), Held::Value(6_000), "the minute behind hour 9 reaches back past the pause");
    for hour in 10..16 {
        assert_eq!(lines.at(hour, KRR), Held::AtLeast(6_000, Arc::from(unattributed(1))), "hour 10's unresolved order is in the minute at hour {hour}");
    }
    assert_eq!(lines.at(16, KRR), Held::Value(6_000), "the unresolved order has left the minute");
    let last = &states(&campaign, Registration::Chain(&DATASET), &inst)[&16];
    let bound = |figure: Fixed| Value::partial(figure, dataset::rows::reason(&unattributed(1)), Bound::AtLeast);
    assert_eq!(value(last, KRR, EAPM.key), bound(Fixed::integer(6)), "sixteen orders in 160 unpaused seconds, and one more that may count");
    assert_eq!(value(last, KRR, ORDERS.key), bound(Fixed::integer(16)));
    assert_eq!(value(last, KRR, PLAYED.key), Value::known(Fixed::integer(160)));
}

#[test]
fn include_paused_counts_every_order_over_all_time_present_and_refuses_paused_orders_it_cannot_attribute() {
    let counted = instance_with(&APM, &[("paused", "counted")]);
    let decoded = states(&campaign(), Registration::Chain(&DATASET), &counted);
    let ten = &decoded[&10];
    assert_eq!(ten.table.columns()[ten.table.column(EAPM.key).unwrap()].label.as_ref(), "APM");
    assert_eq!(ten.table.columns()[ten.table.column(PLAYED.key).unwrap()].label.as_ref(), "Present");
    assert_eq!(value(ten, KRR, EAPM.key), Value::known(Fixed::integer(4)), "three unpaused orders and one paused in a whole minute present");
    assert_eq!(value(ten, KRR, ORDERS.key), Value::known(Fixed::integer(4)));
    assert_eq!(value(ten, KRR, PLAYED.key), Value::known(Fixed::integer(60)), "the paused half minute counts as time present");
    let lines = series(&campaign(), Registration::Chain(&DATASET), &counted);
    assert_eq!(lines.at(10, KRR), Held::Value(4_000), "a whole minute present lies behind hour 10 once paused time counts");
    assert_eq!(lines.at(11, KRR), Held::Value(1_000));
    assert_eq!(lines.at(13, KRR), Held::Missing(Arc::from(HOUR_UNKNOWN)), "a paused order of an unknown kind leaves the hour's orders unproven");
    assert_eq!(lines.at(14, KRR), Held::Missing(Arc::from(PRESENT.window_short)), "a paused hour holds time present, so it is no longer an hour without time");

    let by_player = states(&campaign(), Registration::Chain(&PLAYER_DATASET), &instance_with(&PLAYER_APM, &[("paused", "counted")]));
    let at = |key: &str| by_player[&10].table.position(&RowKey::new(key)).unwrap();
    let rate = |key: &str| by_player[&10].table.cell(at(key), by_player[&10].table.column(EAPM.key).unwrap()).value().cloned().unwrap();
    assert_eq!(rate("#5:0"), Value::known(Fixed::integer(3)), "Vexil's two unpaused orders and one paused in a minute present");
    assert_eq!(rate("#5:1"), Value::known(Fixed::integer(1)));
}

#[test]
fn the_game_time_axis_keeps_each_game_hours_own_rate() {
    let game = instance_with(&APM, &[("axis", "game")]);
    let lines = series(&campaign(), Registration::Chain(&DATASET), &game);
    assert_eq!(lines.at(10, KRR), Held::Value(6_000), "three orders in the hour's half unpaused minute");
    assert_eq!(lines.at(11, KRR), Held::Value(1_000));
    assert_eq!(lines.at(14, KRR), Held::Missing(Arc::from(UNPAUSED.hour_no_time)));
    assert_eq!(lines.at(20, QRL), Held::AtLeast(0, Arc::from(unattributed(1))), "the hour's only order is unresolved, so its rate is at least zero");
    let fast_hours: Vec<_> = (0..8).map(|hour| (100, false, if hour % 2 == 0 { 2 } else { 0 }, 0)).collect();
    let fast = series(&paced(&fast_hours), Registration::Chain(&DATASET), &game);
    assert_eq!((fast.at(6, KRR), fast.at(7, KRR)), (Held::Value(12_000), Held::Value(0)), "game time shows each ten-second hour as it was");
    let table = &states(&campaign(), Registration::Chain(&DATASET), &game)[&11];
    assert_eq!(value(table, KRR, EAPM.key), Value::known(fixed(2_666_666, 6)), "the axis changes only the graph");
}

#[test]
fn the_eapm_options_pick_the_counted_time_and_the_graph_axis() {
    let chosen = |view: &'static views::View, given: Vec<(String, OptionValue)>| view.sources(&view.options(given).unwrap()).unwrap().remove(0);
    assert_eq!(chosen(&GRAPH, Vec::new()), instance(), "real time and paused left out by default");
    let both = vec![(TIME.name.to_owned(), OptionValue::Choice("game".into())), (INCLUDE_PAUSED.name.to_owned(), OptionValue::Toggle(true))];
    assert_eq!(chosen(&GRAPH, both), instance_with(&APM, &[("paused", "counted"), ("axis", "game")]));
    let paused = || vec![(INCLUDE_PAUSED.name.to_owned(), OptionValue::Toggle(true))];
    assert_eq!(chosen(&TABLE, paused()), instance_with(&APM, &[("paused", "counted")]));
    assert_eq!(chosen(&PLAYERS, paused()), instance_with(&PLAYER_APM, &[("paused", "counted")]));
}

#[test]
fn players_player_apm_labels_a_player_without_a_name_by_player_number() {
    let (sessions, controls) = fixture_naming("");
    let campaign = command_campaign(&STRETCHES, |_| Some(vec![(300, 5), (301, 6)]), &sessions, &controls, 4);
    let decoded = states(&campaign, Registration::Chain(&PLAYER_DATASET), &PLAYER_APM.instance(PLAYER_APM.defaults()));
    let ten = &decoded[&10];
    let at = ten.table.position(&RowKey::new("#5:1")).unwrap();
    assert_eq!(
        ten.table.cell(at, ten.table.column(PLAYER.key).unwrap()),
        &Cell::Text(TextValue::Known(Text::new("Player 2 (name not set)").unwrap()))
    );
}

#[test]
fn players_player_apm_keeps_each_co_op_players_own_rate_by_name() {
    for (other, expected) in [
        ("Toren", ["Vexil", "Toren", "Mirel"]),
        ("Vexil", ["Vexil (1)", "Vexil (2)", "Mirel"]),
    ] {
        let (sessions, controls) = fixture_naming(other);
        let campaign = command_campaign(&STRETCHES, |_| Some(vec![(300, 5), (301, 6)]), &sessions, &controls, 4);
        check_co_op_rates(&campaign, expected);
    }
}

fn check_co_op_rates(campaign: &Campaign, expected: [&str; 3]) {
    let instance = PLAYER_APM.instance(PLAYER_APM.defaults());
    dataset_fixtures::hands_over(campaign, Registration::Chain(&PLAYER_DATASET), &instance).unwrap();
    let decoded = states(campaign, Registration::Chain(&PLAYER_DATASET), &instance);
    let ten = &decoded[&10];
    assert_eq!(ten.missing, None);
    assert_eq!(ten.table.len(), 3, "the observer and the player on an unplaced country have no row");
    let row = |key: &str, column: &str| {
        let at = ten.table.position(&RowKey::new(key)).unwrap_or_else(|| panic!("no row {key}"));
        ten.table.cell(at, ten.table.column(column).unwrap()).clone()
    };
    let name = |key: &str| match row(key, PLAYER.key) {
        Cell::Text(TextValue::Known(name)) => name.as_str().to_owned(),
        other => panic!("{key} holds no name: {other:?}"),
    };
    assert_eq!([name("#5:0"), name("#5:1"), name("#6:2")], expected);
    let figure = |key: &str, column: &str| row(key, column).value().cloned().unwrap();
    assert_eq!(figure("#5:0", EAPM.key), Value::known(Fixed::integer(4)), "the first player's two orders in half a minute");
    assert_eq!(figure("#5:1", EAPM.key), Value::known(Fixed::integer(2)), "the second player's one order in half a minute");
    assert_eq!(figure("#5:0", PAUSED.key), Value::known(Fixed::integer(1)));
    assert_eq!(figure("#5:1", PLAYED.key), Value::known(Fixed::integer(30)));
    assert_eq!(figure("#6:2", EAPM.key), Value::known(Fixed::integer(2)));
}
