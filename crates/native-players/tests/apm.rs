use std::sync::Arc;

use bake::testing::{
    ControlRecord, Held, SessionStart, assert_pin, check_dataset, command_actor, command_campaign, command_packet, command_session,
    command_span, series, states,
};
use bake::testing::command_packet::{Event, Origin};
use dataset::testing::Campaign;
use dataset::{Registration, State};
use native_players::apm::{
    APM, BELOW, DATASET, EAPM, GAP, HOUR_NO_TIME, HOUR_UNCLEAR, NOT_RECORDED, ORDERS, ORDERS_UNKNOWN, PAUSED, PAUSED_UNKNOWN, PLAYED, RATE_UNCLEAR,
    RATE_UNKNOWN, SERIES_DECIMALS,
};
use native_players::eapm::{GRAPH, TABLE};
use views::{Beside, Population, Program, Side};
use widget_core::model::{Cell, Column, Paint, RowKey, Table};
use widget_core::{Bound, Fixed, Reason, TextValue, Value};

const KRR: u64 = 5;
const QRL: u64 = 6;

fn instance() -> dataset::Instance {
    APM.instance(APM.defaults())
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
                command_actor(1, 300, "KRR", "Vexil", b"vex", 0),
                command_actor(2, 300, "KRR", "Toren", b"tor", 0),
                command_actor(3, 301, "QRL", "Mirel", b"mir", 0),
                command_actor(4, 9999, "ZZX", "Ghost", b"gho", 0),
                command_actor(5, 0, "", "Watcher", b"obs", 0),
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
            batch.actors = vec![command_actor(1, 300, "KRR", "Vexil", b"vex", 5000), command_actor(3, 301, "QRL", "Mirel", b"mir", 5000)];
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
fn players_apm_keeps_running_totals_per_country_and_each_hours_own_rate() {
    let campaign = campaign();
    let inst = instance();
    check_dataset(&campaign, Registration::Chain(&DATASET), &inst, &[11, 13, 19]).unwrap();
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
    assert_eq!(lines.at(10, KRR), Held::Value(6_000));
    assert_eq!(lines.at(10, QRL), Held::Value(2_000));

    let eleven = &decoded[&11];
    assert_eq!(value(eleven, KRR, EAPM.key), Value::known(fixed(2_666_666, 6)), "four orders in one and a half minutes, cut, never rounded");
    assert_eq!(value(eleven, KRR, PLAYED.key), Value::known(Fixed::integer(90)));
    assert_eq!(lines.at(11, KRR), Held::Value(1_000), "the hour's own rate: one order in one unpaused minute");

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

    assert_eq!(lines.at(14, KRR), Held::Missing(Arc::from(HOUR_NO_TIME)), "a paused hour has no rate, not a zero");

    assert!(lines.dark(15).is_some(), "the seam between two captures is not observed");

    let nineteen = &decoded[&19];
    assert_eq!(value(nineteen, QRL, ORDERS.key), gap(Fixed::integer(2)), "a new stretch starts its totals again");
    assert_eq!(value(nineteen, KRR, ORDERS.key), gap(Fixed::integer(1)), "the seam hour 18 is unobserved, so the new stretch is partial");
    assert_eq!(lines.at(19, QRL), Held::Value(4_000));
    assert_eq!(lines.at(19, KRR), Held::Value(0), "a player present without orders has a rate of zero");
    assert!(matches!(value(&decoded[&20], QRL, EAPM.key), Value::NotRecorded(why) if why.as_str() == RATE_UNCLEAR));
    assert_eq!(lines.at(20, QRL), Held::Missing(Arc::from(HOUR_UNCLEAR)));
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

    let slow = vec![command_packet(4, 7, 1, 1, 0, vec![command_span(0, 3_000_000_000, 0, false)], |batch| {
        batch.actors = vec![command_actor(1, 300, "KRR", "Vexil", b"vex", 0)];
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
        let art = Cell::Art(widget_core::Art::new(format!("flag-chain/1/{tag}"), tag));
        t.push(RowKey::from(key), vec![Cell::Text(known), Cell::Paint(Paint::Series(paint)), art, Cell::Text(TextValue::from_option(Some(tag), Reason::new("x").unwrap()))]).unwrap();
    }
    Arc::new(State::new(t))
}

#[test]
fn eapm_is_one_widget_with_a_graph_and_a_table_named_through_world_countries() {
    for (view, id, label) in [(&GRAPH, "graph", "Graph"), (&TABLE, "table", "Table")] {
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
        assert!(model.column(column).is_some(), "the table shows {column}, the paused actions included");
    }
    assert!(project(&TABLE.options(Vec::new()).unwrap(), &states(&command_campaign(&[(0, 0)], |_| Some(vec![]), &[command_session(7, 1)], &[], 4), Registration::Chain(&DATASET), &instance())[&0], &Population::default(), &beside, 0).is_err());
}

#[test]
fn players_apm_pin_v1() {
    bake::carried::check_dataset(&campaign(), Registration::Chain(&DATASET), &instance(), &[12, 18]).unwrap();
    bake::shapes::property(&campaign(), Registration::Chain(&DATASET), &instance(), 16).unwrap();
    assert_pin(&campaign(), Registration::Chain(&DATASET), &instance(), &[12, 18], 1, "5639 bytes d7d40fd37f7869e3d68fa909e1036409d0c697b28f72b90890a0f9c9e9eb97a4");
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn players_apm_matches_the_old_eapm_product_every_hour() {
    use dashboard_players::products::player_apm::{ApmGroup, ApmParams, ApmValue, query};
    use std::sync::atomic::AtomicBool;

    let (sessions, controls) = fixture();
    let campaign = campaign();
    let inst = instance();
    let decoded = states(&campaign, Registration::Chain(&DATASET), &inst);
    let lines = series(&campaign, Registration::Chain(&DATASET), &inst);
    let index = replay::campaign::commands::index_pieces(&sessions, &controls, &[], 4, || Ok(())).unwrap();
    let ask = |first: i32, last: i32| {
        let params = ApmParams {
            branch_id: "4".into(),
            group: ApmGroup::Country,
            registry: false,
            hour: None,
            first_hour: Some(first),
            last_hour: Some(last),
            tags: None,
            membership: None,
            players: Vec::new(),
            buckets: 1,
        };
        query(&index, &params, &AtomicBool::new(false)).unwrap().series.into_iter().map(|row| (row.id, row.summary)).collect::<std::collections::BTreeMap<_, _>>()
    };
    let cut = |old: &ApmValue, scale: u8, seconds: bool| -> Option<Fixed> {
        let num: u128 = old.unpaused_minutes_num.as_deref()?.parse().ok()?;
        let den: u128 = old.unpaused_minutes_den.as_deref()?.parse().ok()?;
        let lift = 10u128.pow(u32::from(scale));
        let units = if seconds {
            num * 60 * lift / den
        } else {
            old.apm?;
            let orders: u128 = old.orders.as_deref()?.parse().ok()?;
            orders * den * lift / num
        };
        Some(fixed(i128::try_from(units).unwrap(), scale))
    };
    let figure = |value: &Value| value.measured();
    let count = |text: &Option<String>| text.as_deref().map(|t| Fixed::integer(t.parse().unwrap()));
    let mut compared = 0;
    for (first, last) in STRETCHES {
        for hour in first..=last {
            let running = ask(first, hour);
            let state = &decoded[&hour];
            let mut slots: Vec<u64> = running.keys().filter_map(|tag| match tag.as_str() { "KRR" => Some(KRR), "QRL" => Some(QRL), _ => None }).collect();
            slots.sort_unstable();
            let rows: Vec<u64> = (0..state.table.len()).map(|row| state.table.rows()[row].key.as_str().trim_start_matches('#').parse().unwrap()).collect();
            assert_eq!(rows, slots, "hour {hour}: the same countries have rows");
            for (tag, slot) in [("KRR", KRR), ("QRL", QRL)] {
                let Some(old) = running.get(tag) else { continue };
                let gaps = |v: &Value| matches!(v, Value::Partial { bound: Bound::Partial, .. });
                let eapm = value(state, slot, EAPM.key);
                assert_eq!(figure(&eapm), cut(old, 6, false), "hour {hour} {tag}: eAPM {old:?} {eapm:?}");
                assert_eq!(figure(&value(state, slot, ORDERS.key)), count(&old.orders), "hour {hour} {tag}: actions");
                assert_eq!(figure(&value(state, slot, PAUSED.key)), count(&old.paused_orders), "hour {hour} {tag}: paused actions");
                assert_eq!(figure(&value(state, slot, PLAYED.key)), cut(old, 6, true), "hour {hour} {tag}: played");
                if old.apm.is_some() {
                    assert_eq!(gaps(&eapm), old.gaps, "hour {hour} {tag}: gaps");
                }
                compared += 1;
            }
            let own = ask(hour, hour);
            for (tag, slot) in [("KRR", KRR), ("QRL", QRL)] {
                let held = lines.at(hour, slot);
                match own.get(tag) {
                    _ if lines.dark(hour).is_some() => assert!(own.values().all(|v| v.gaps), "hour {hour}: a dark hour is one the old product calls a gap"),
                    None => assert_eq!(held, Held::Absent, "hour {hour} {tag}: no line where the old product has none"),
                    Some(old) => match cut(old, SERIES_DECIMALS, false) {
                        Some(rate) => assert_eq!(held, Held::Value(i64::try_from(rate.units() * 10i128.pow(u32::from(SERIES_DECIMALS - rate.scale()))).unwrap()), "hour {hour} {tag}: the hour's eAPM"),
                        None => assert!(matches!(held, Held::Missing(_)), "hour {hour} {tag}: no rate where the old product has none, got {held:?}"),
                    },
                }
            }
        }
    }
    assert!(compared >= 15, "the comparison covered {compared} country-hours");
}
