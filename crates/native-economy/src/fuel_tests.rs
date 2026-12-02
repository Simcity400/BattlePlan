use std::sync::Arc;

use dataset::level::Held;
use dataset::stream::{Dark, Reading};
use dataset::testing::{Campaign, recording, snapshot};
use dataset::{Facts, Names, Registration};
use replay_data::rows::{CountryFuelConsumerRow, TableId};
use timeline::Span;
use views::series::part_key;
use views::{Beside, Program, Side};
use widget_bars::col as bars_col;
use widget_core::model::{Cell, RowKey};
use widget_core::{Fixed, TextValue, Value};

use crate::fuel_branches::{self, FUEL_BRANCHES, NO_REQUEST, received_share};
use crate::fuel_branches_view::{BARS_VIEW, NONE_REQUESTED, PROMPT, TIME_VIEW};
use crate::fuel_consumers::{self, BEYOND, FUEL_CONSUMERS, RECEIVED, REQUESTED};
use crate::tests::{HANDOVER, KRR, MNN, UNLINKED, at, cell, facts, holders, known, says, tag_names, value};
use crate::trade_aid_tests::{baked_countries, country, line_name, line_value, series_source, slice};

const MOVED: u32 = 5;
const CONSUMERS_GONE: u32 = 10;

fn fuel_facts() -> Facts {
    let mut base = facts();
    let mut names = Names::default();
    names.insert("TOPBAR_ARMY", "Zeqq land arm");
    names.insert("TOPBAR_AIR", "Zeqq sky arm");
    base.names = Arc::new(names);
    base
}

fn consumer(country: u32, index: u32, requested_raw: i64, received_raw: i64) -> CountryFuelConsumerRow {
    CountryFuelConsumerRow { country, index, priority: 0, requested_raw, received_raw }
}

fn campaign() -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &tag_names());
        snapshot(synthetic, TableId::TagHolders, &holders(hour));
        if hour != CONSUMERS_GONE {
            let army = if hour >= MOVED { 1_000_000 } else { 800_000 };
            snapshot(synthetic, TableId::CountryFuelConsumers, &[
                consumer(KRR, 0, 1_000_000, army),
                consumer(KRR, 1, 500_000, 500_000),
                consumer(KRR, 2, 0, 0),
                consumer(KRR, 4, 300_000, 100_000),
                consumer(MNN, 0, 200_000, 50_000),
                consumer(UNLINKED, 0, 100_000, 100_000),
            ]);
        }
    });
    Campaign { facts: fuel_facts(), recording, stretches: vec![(0, 0, 19), (0, 23, 29)], span: Span::new(0, 29).unwrap(), witnessed: Default::default() }
}

#[test]
fn a_branch_received_share_is_received_over_requested_in_percent_to_four_places() {
    assert_eq!(received_share(1_000_000, 800_000), Ok(800_000));
    assert_eq!(received_share(300_000, 100_000), Ok(333_333), "rounded toward zero");
    assert_eq!(received_share(0, 0), Err(NO_REQUEST));
}

#[test]
fn fuel_branches_hold_each_branchs_received_share_and_consumers_their_figures() {
    let campaign = campaign();
    let series = bake::testing::series(&campaign, Registration::Stream(&fuel_branches::DATASET), &FUEL_BRANCHES.instance(FUEL_BRANCHES.defaults()));
    assert_eq!(series.at(0, part_key(0, 0)), Held::Value(800_000));
    assert_eq!(series.at(0, part_key(0, 1)), Held::Value(1_000_000));
    assert_eq!(series.at(0, part_key(0, 2)), Held::Missing(Arc::from(NO_REQUEST)), "no request is no share, never zero");
    assert_eq!(series.at(0, part_key(0, 4)), Held::Value(333_333));
    assert_eq!(series.at(0, part_key(1, 0)), Held::Value(250_000));
    assert_eq!(series.at(0, part_key(1, 1)), Held::Absent);
    assert_eq!(series.keys(0).len(), 5, "the unheld country's consumer is on no slot");
    assert_eq!(series.at(i32::try_from(MOVED).unwrap(), part_key(0, 0)), Held::Value(1_000_000));
    assert!(matches!(series.dark(i32::try_from(CONSUMERS_GONE).unwrap()), Some(Dark::Blind(why)) if why.contains("Fuel consumers are not known")));
    assert_eq!(series.at(i32::try_from(HANDOVER).unwrap(), part_key(1, 0)), Held::Value(250_000));
    assert!(matches!(series.dark(21), Some(Dark::Gap(_))));

    let states = bake::testing::states(&campaign, Registration::Chain(&fuel_consumers::DATASET), &FUEL_CONSUMERS.instance(FUEL_CONSUMERS.defaults()));
    let h0 = at(&states, 0);
    let keys: Vec<&str> = h0.table.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["0/0", "0/1", "0/2", "0/4", "1/0", "branch#0", "branch#1", "branch#2", "branch#4"]);
    assert_eq!(cell(h0, "branch#0", "name"), &known("Zeqq land arm"));
    assert!(!matches!(cell(h0, "branch#2", "name"), Cell::Text(TextValue::Known(_))), "a branch the localisation does not name is not given a name");
    assert!(says(cell(h0, "branch#4", "name"), BEYOND));
    assert_eq!(cell(h0, "0/0", REQUESTED), &value(1_000_000, 5));
    assert_eq!(cell(h0, "0/0", RECEIVED), &value(800_000, 5));
    assert_eq!(h0.population.unplaced, 1);
    assert!(at(&states, CONSUMERS_GONE).missing.as_ref().is_some_and(|why| why.contains("Fuel consumers are not recorded")));
}

#[test]
fn fuel_by_branch_bars_set_each_branchs_receipt_against_its_request() {
    let campaign = campaign();
    let states = bake::testing::states(&campaign, Registration::Chain(&fuel_consumers::DATASET), &FUEL_CONSUMERS.instance(FUEL_CONSUMERS.defaults()));
    let countries = baked_countries(&campaign);
    BARS_VIEW.hosted().unwrap();
    let Program::Stamped(views::Stamped::Bars(program)) = BARS_VIEW.program else { panic!("fuel-branches/bars is a per-hour bars view") };
    let h0 = at(&states, 0);
    let sides = [Side::Read(Arc::new(at(&countries, 0).clone()))];
    let beside = Beside::new(BARS_VIEW.beside(), &sides);
    assert_eq!(program(&country(&BARS_VIEW, None), h0, &h0.population, &beside, 0).unwrap_err(), PROMPT);

    let model = program(&country(&BARS_VIEW, Some("KRR")), h0, &h0.population, &beside, 0).unwrap();
    let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["0", "1", "2", "4"], "KRR's branches in consumer order");
    let of = |key: &str, col: &str| model.rows.cell(model.rows.position(&RowKey::from(key)).unwrap(), model.rows.column(col).unwrap()).clone();
    assert_eq!(of("0", bars_col::VALUE), value(800_000, 5));
    assert_eq!(of("0", bars_col::TARGET), value(1_000_000, 5), "the request is the bar's target");
    assert_eq!(of("2", bars_col::VALUE), Cell::Value(Value::known(Fixed::ZERO)));
    assert!(!matches!(of("2", bars_col::TARGET), Cell::Value(Value::Known(_))), "a branch that requested nothing has no target");
    assert_eq!(model.rows.cell(model.rows.position(&RowKey::from("0")).unwrap(), model.rows.column(bars_col::NAME).unwrap()), &known("Zeqq land arm"));
    assert_eq!(model.spec.0.caption.as_ref().and_then(TextValue::text).map(|t| t.as_str()), Some("Korr Republic"));

    let none = program(&country(&BARS_VIEW, Some("PQQ")), h0, &h0.population, &beside, 0).unwrap();
    assert_eq!(none.rows.len(), 0);
    assert_eq!(none.spec.0.caption_right.as_deref(), Some(NONE_REQUESTED));
    let refused = at(&states, CONSUMERS_GONE);
    assert!(program(&country(&BARS_VIEW, Some("KRR")), refused, &refused.population, &beside, i32::try_from(CONSUMERS_GONE).unwrap()).is_err());
    assert_eq!((BARS_VIEW.kind, BARS_VIEW.view, BARS_VIEW.title, BARS_VIEW.label), ("fuel-branches", "bars", "Fuel by branch", "Bars"));
}

#[test]
fn fuel_by_branch_over_time_draws_one_countrys_received_share_per_branch() {
    let campaign = campaign();
    let states = bake::testing::states(&campaign, Registration::Chain(&fuel_consumers::DATASET), &FUEL_CONSUMERS.instance(FUEL_CONSUMERS.defaults()));
    let countries = baked_countries(&campaign);
    TIME_VIEW.hosted().unwrap();
    let Program::TimeChart(stepping) = TIME_VIEW.program else { panic!("fuel-branches/time is a line chart") };
    let mut source = series_source(fuel_branches::ABSENT, 8, |hour| {
        vec![
            (part_key(0, 0), Reading::Value(if hour >= 4 { 1_000_000 } else { 800_000 })),
            (part_key(0, 1), Reading::Value(1_000_000)),
            (part_key(0, 2), Reading::Missing(Arc::from(NO_REQUEST))),
            (part_key(1, 0), Reading::Value(250_000)),
        ]
    });
    let read = slice(&mut source, 8);
    let sides = [Side::Read(Arc::new(dataset::testing::holders_of(at(&countries, 0), 0))), Side::Read(Arc::new(at(&states, 0).clone()))];
    let beside = Beside::new(TIME_VIEW.beside(), &sides);
    assert_eq!(TIME_VIEW.unbound(&country(&TIME_VIEW, None)).map(|choose| choose.prompt), Some(PROMPT));
    let model = (stepping.project)(&country(&TIME_VIEW, Some("KRR")), &read, &beside, 8).unwrap();
    let keys: Vec<String> = model.keys().map(|k| k.as_str().to_owned()).collect();
    assert_eq!(keys, ["part0", "part1", "part2"], "KRR's branches, none of MNN's");
    assert_eq!(line_name(&model, "part0").as_deref(), Some("Zeqq land arm"));
    assert_eq!(line_name(&model, "part1").as_deref(), Some("Zeqq sky arm"));
    assert_eq!(line_value(&model, "part0", 8), Value::known(Fixed::new(1_000_000, 4).unwrap()), "a hundred percent, to four places");
    assert!(matches!(line_value(&model, "part2", 8), Value::NotRecorded(why) if why.as_str() == NO_REQUEST));
    assert_eq!((TIME_VIEW.kind, TIME_VIEW.view, TIME_VIEW.title, TIME_VIEW.label), ("fuel-branches", "time", "Fuel by branch", "Over time"));
}

#[test]
fn fuel_datasets_stored_bytes_and_version_pins() {
    let campaign = campaign();
    let pins: [(Registration, &str); 2] = [(Registration::Stream(&fuel_branches::DATASET), "3883 bytes f66d2546a4474e0ef32526c88da772689328e958f62b17f1f878a3910da0bb89"), (Registration::Chain(&fuel_consumers::DATASET), "4382 bytes 7b92d2008f28fffc4a535e8c72b1247521528730a48df4746d572e0942032d0b")];
    for (registration, _) in pins {
        let descriptor = registration.descriptor();
        let instance = descriptor.instance(descriptor.defaults());
        bake::testing::check_dataset(&campaign, registration, &instance, &[8, 17]).unwrap();
        println!("{}: {}", descriptor.name, bake::testing::stored_digest(&campaign, registration, &instance, &[8, 17]));
    }
    for (registration, pin) in pins {
        let descriptor = registration.descriptor();
        bake::testing::assert_pin(&campaign, registration, &descriptor.instance(descriptor.defaults()), &[8, 17], 1, pin);
    }
}
