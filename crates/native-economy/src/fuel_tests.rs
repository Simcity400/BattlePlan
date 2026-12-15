use std::sync::Arc;

use dataset::level::Held;
use dataset::stream::{Dark, Reading};
use dataset::testing::{Campaign, recording, snapshot};
use dataset::{Facts, Names, Registration};
use replay_data::rows::{CountryFuelConsumerRow, TableId};
use timeline::Span;
use views::series::part_key;
use views::{Beside, OptionValue, Program, Side};
use widget_models::bars::col as bars_col;
use widget_data::model::{Cell, RowKey};
use widget_data::{Fixed, TextValue, Value};

use crate::fuel_branches::{self, FUEL_BRANCHES, NO_REQUEST, received_share};
use crate::fuel_branches_view::{BARS_VIEW, NONE_REQUESTED, PROMPT, TIME_VIEW};
use crate::fuel_consumers::{self, BEYOND, FUEL_CONSUMERS, PRIORITY, RECEIVED, REQUESTED};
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
    CountryFuelConsumerRow { country, index, priority: i32::try_from(index).unwrap() + 1, requested_raw, received_raw }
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
    let series = dataset_fixtures::series(&campaign, Registration::Stream(&fuel_branches::DATASET), &FUEL_BRANCHES.instance(FUEL_BRANCHES.defaults()));
    assert_eq!(series.at(0, part_key(0, 0)), Held::Value(800_000));
    assert_eq!(series.at(0, part_key(0, 1)), Held::Value(1_000_000));
    assert_eq!(series.at(0, part_key(0, 2)), Held::Absent, "a branch that requested no fuel has no share to receive: it is not applicable, never zero and never missing");
    assert_eq!(series.at(0, part_key(0, 4)), Held::Value(333_333));
    assert_eq!(series.at(0, part_key(1, 0)), Held::Value(250_000));
    assert_eq!(series.at(0, part_key(1, 1)), Held::Absent);
    assert_eq!(series.keys(0).len(), 4, "the unheld country's consumer is on no slot, and a branch that requested nothing has no share");
    assert_eq!(series.at(i32::try_from(MOVED).unwrap(), part_key(0, 0)), Held::Value(1_000_000));
    assert!(matches!(series.dark(i32::try_from(CONSUMERS_GONE).unwrap()), Some(Dark::Blind(why)) if why.contains("Fuel consumers are")));
    assert_eq!(series.at(i32::try_from(HANDOVER).unwrap(), part_key(1, 0)), Held::Value(250_000));
    assert!(matches!(series.dark(21), Some(Dark::Gap(_))));

    let states = dataset_fixtures::states(&campaign, Registration::Chain(&fuel_consumers::DATASET), &FUEL_CONSUMERS.instance(FUEL_CONSUMERS.defaults()));
    let h0 = at(&states, 0);
    let keys: Vec<&str> = h0.table.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["0/0", "0/1", "0/2", "0/4", "1/0", "branch#0", "branch#1", "branch#2", "branch#4"]);
    assert_eq!(cell(h0, "branch#0", "name"), &known("Zeqq land arm"));
    assert_eq!(cell(h0, "branch#2", "name"), &known("TOPBAR_NAVY"), "a branch the localisation does not name shows its key");
    assert!(says(cell(h0, "branch#4", "name"), BEYOND));
    assert_eq!(cell(h0, "0/0", REQUESTED), &value(24_000_000, 5), "the game shows a branch's hourly request over 24 hours as its fuel a day");
    assert_eq!(cell(h0, "0/0", RECEIVED), &value(19_200_000, 5));
    assert_eq!(cell(h0, "0/4", PRIORITY), &value(5, 0), "each consumer keeps the priority the game holds for it");
    assert_eq!(h0.population.unplaced, 1);
    assert!(at(&states, CONSUMERS_GONE).missing.as_ref().is_some_and(|why| why.contains("Fuel consumers are")));
}

#[test]
fn fuel_by_branch_bars_set_each_branchs_receipt_against_its_request() {
    let campaign = campaign();
    let states = dataset_fixtures::states(&campaign, Registration::Chain(&fuel_consumers::DATASET), &FUEL_CONSUMERS.instance(FUEL_CONSUMERS.defaults()));
    let countries = baked_countries(&campaign);
    BARS_VIEW.hosted().unwrap();
    let Program::Stamped(views::Stamped::Bars(program)) = BARS_VIEW.program else { panic!("fuel-branches/bars is a per-hour bars view") };
    let h0 = at(&states, 0);
    let sides = [Side::Read(Arc::new(at(&countries, 0).clone()))];
    let beside = Beside::new(BARS_VIEW.beside(), &sides);
    assert_eq!(program(&country(&BARS_VIEW, None), h0, &h0.population, &beside, 0).unwrap_err(), views::common::choose_country());

    let model = program(&country(&BARS_VIEW, Some("KRR")), h0, &h0.population, &beside, 0).unwrap();
    let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
    let slot = keys[0].split_once('/').map(|(slot, _)| slot.to_owned()).expect("a bar is keyed by its consumer row, slot/index");
    assert_eq!(keys, ["0", "1", "2", "4"].map(|index| format!("{slot}/{index}")), "KRR's branches in consumer order, each keyed by KRR's consumer row");
    let of = |key: &str, col: &str| model.rows.cell(model.rows.position(&RowKey::from(format!("{slot}/{key}").as_str())).unwrap(), model.rows.column(col).unwrap()).clone();
    assert_eq!(of("0", bars_col::VALUE), value(19_200_000, 5));
    assert_eq!(of("0", bars_col::TARGET), value(24_000_000, 5), "the request is the bar's target");
    assert_eq!(of("2", bars_col::VALUE), Cell::Value(Value::known(Fixed::ZERO)));
    assert!(!matches!(of("2", bars_col::TARGET), Cell::Value(Value::Known(_))), "a branch that requested nothing has no target");
    assert_eq!(of("0", bars_col::NAME), known("Zeqq land arm"));
    assert_eq!((of("0", bars_col::READOUT), of("0", bars_col::READOUT_NOTE)), (known("192"), known("Need 240")), "each branch names what it used and what it needed");
    assert_eq!(of("2", bars_col::READOUT_NOTE), known("Need 0"), "a branch that requested nothing shows its zero request, as the game's fuel tooltip prints it");
    assert_eq!(&*model.rows.columns()[model.rows.column(&bars_col::fact(0)).unwrap()].label, "Priority", "each branch's hover names the priority the game gives it");
    assert_eq!(of("4", &bars_col::fact(0)), value(5, 0));
    assert!(model.spec.0.tracks && model.spec.0.axis == widget_models::bars::AxisChoice::Off, "use is drawn on its need track, not against a value axis");
    let opened = model.spec.0.drill.as_ref().and_then(|drill| drill.part(&format!("{slot}/0"))).expect("a branch's bar drills");
    assert_eq!((&*opened.name, opened.view.clone()), ("Over Time", Some(widget_data::drill::Sibling::new("time", &[("country", "KRR")]))), "a branch's bar opens the country's branches over time, named as all of them, since every branch is drawn there");
    assert_eq!(model.spec.0.caption.as_ref().and_then(TextValue::text).map(|t| t.as_str()), Some("Korr Republic"));
    assert_eq!(model.spec.0.axis_format, widget_data::Format::Integer, "whole fuel by default, as the old app showed");
    let chosen = BARS_VIEW.options([("country".to_owned(), views::OptionValue::Country(Some(Arc::from("KRR")))), ("fuelDecimals".to_owned(), views::OptionValue::Count(Some(2)))]).unwrap();
    let two = program(&chosen, h0, &h0.population, &beside, 0).unwrap();
    assert_eq!(two.spec.0.axis_format, widget_data::Format::Number(widget_data::NumberFormat::new(2)), "Fuel decimals sets the places fuel is printed to");
    assert_eq!(two.rows.cell(two.rows.position(&RowKey::from(format!("{slot}/0").as_str())).unwrap(), two.rows.column(bars_col::VALUE).unwrap()), &value(19_200_000, 5), "never the amount");

    let none = program(&country(&BARS_VIEW, Some("PQQ")), h0, &h0.population, &beside, 0).unwrap();
    assert_eq!(none.rows.len(), 0);
    assert_eq!(none.spec.0.caption_right.as_deref(), Some(NONE_REQUESTED));
    let refused = at(&states, CONSUMERS_GONE);
    assert!(program(&country(&BARS_VIEW, Some("KRR")), refused, &refused.population, &beside, i32::try_from(CONSUMERS_GONE).unwrap()).is_err());
    assert_eq!((BARS_VIEW.kind, BARS_VIEW.view, BARS_VIEW.title, BARS_VIEW.label), ("fuel-branches", "bars", "Fuel By Branch", "Bars"));
}

#[test]
fn fuel_by_branch_over_time_draws_one_countrys_received_share_per_branch() {
    let campaign = campaign();
    let states = dataset_fixtures::states(&campaign, Registration::Chain(&fuel_consumers::DATASET), &FUEL_CONSUMERS.instance(FUEL_CONSUMERS.defaults()));
    let countries = baked_countries(&campaign);
    TIME_VIEW.hosted().unwrap();
    let Program::TimeChart(stepping) = TIME_VIEW.program else { panic!("fuel-branches/time is a line chart") };
    let mut source = series_source(fuel_branches::ABSENT, 8, |hour| {
        vec![
            (part_key(0, 0), Reading::Value(if hour >= 4 { 1_000_000 } else { 800_000 })),
            (part_key(0, 1), Reading::Value(1_000_000)),
            (part_key(1, 0), Reading::Value(250_000)),
        ]
    });
    let read = slice(&mut source, 8);
    let sides = [Side::Read(Arc::new(dataset::testing::holders_of(at(&countries, 0), 0))), Side::Read(Arc::new(at(&states, 0).clone()))];
    let beside = Beside::new(TIME_VIEW.beside(), &sides);
    assert_eq!(TIME_VIEW.unbound(&country(&TIME_VIEW, None)).map(|choose| choose.prompt), Some(PROMPT));
    let model = (stepping.project)(&country(&TIME_VIEW, Some("KRR")), &read, &beside, 8).unwrap();
    let keys: Vec<String> = model.keys().map(|k| k.as_str().to_owned()).collect();
    assert_eq!(keys, ["part0", "part1"], "KRR's branches with a share, none of MNN's");
    assert_eq!(line_name(&model, "part0").as_deref(), Some("Zeqq land arm"));
    assert_eq!(line_name(&model, "part1").as_deref(), Some("Zeqq sky arm"));
    assert_eq!(line_value(&model, "part0", 8), Value::known(Fixed::new(1_000_000, 4).unwrap()), "a hundred percent, to four places");
    assert_eq!((TIME_VIEW.kind, TIME_VIEW.view, TIME_VIEW.title, TIME_VIEW.label), ("fuel-branches", "time", "Fuel By Branch", "Over Time"));
}

const FUEL_GONE: u32 = 11;
const STOCK_A: i64 = 50_000 * 32_768 + 1;
const STOCK_B: i64 = 250_000 * 32_768 + 32_767;
const STOCK_HUGE: i64 = 1_000_000 * 32_768 + 5;
const CAP_A: i64 = 300_000 * 32_768 + 16_384;
const CAP_B: i64 = i64::MAX;

fn fuel_row(country: u32, current_raw: i64, maximum_raw: i64) -> replay_data::rows::CountryFuelRow {
    replay_data::rows::CountryFuelRow { country, current_raw, maximum_raw, ..Default::default() }
}

fn fuel_day_row(country: u32) -> replay_data::rows::FuelDayRow {
    use replay_data::rows::Recorded::Value as Read;
    replay_data::rows::FuelDayRow {
        country,
        read_hour: 0,
        gained: Read(200_000),
        burned: Read(98_304),
        received_army: Read(150_000),
        received_air: Read(50_000),
        received_navy: Read(0),
        other: Read(16_384),
        gain_base: Read(100_000),
        gain_states: Read(60_000),
        gain_oil: Read(40_000),
        gain_negative_cost: Read(0),
        own_gain_quantity: Read(65_536),
        incoming: Read(8_192),
        outgoing: Read(4_096),
        flat: Read(4_096),
        ..Default::default()
    }
}

fn leftover_day_row(country: u32) -> replay_data::rows::FuelDayRow {
    use replay_data::rows::Recorded::Value as Read;
    replay_data::rows::FuelDayRow { burned: Read(32_768), received_army: Read(100_001), received_air: Read(0), received_navy: Read(0), outgoing: Read(0), ..fuel_day_row(country) }
}

#[test]
fn a_fuel_day_draws_what_it_gained_and_burned_and_leaves_out_what_was_nothing() {
    use crate::fuel_day::{self, FUEL_DAY};
    use crate::fuel_view::DAY;

    let campaign = fuel_stock_campaign();
    let states = dataset_fixtures::states(&campaign, Registration::Chain(&fuel_day::DATASET), &FUEL_DAY.instance(FUEL_DAY.defaults()));
    let countries = baked_countries(&campaign);
    DAY.hosted().unwrap();
    let Program::Stamped(views::Stamped::Bars(program)) = DAY.program else { panic!("fuel/day is a per-hour bars view") };
    let h0 = at(&states, 0);
    let sides = [Side::Read(Arc::new(at(&countries, 0).clone()))];
    let beside = Beside::new(DAY.beside(), &sides);
    assert_eq!(program(&country(&DAY, None), h0, &h0.population, &beside, 0).unwrap_err(), views::common::choose_country());

    let model = program(&country(&DAY, Some("KRR")), h0, &h0.population, &beside, 0).unwrap();
    let rows: Vec<(&str, Option<Fixed>)> = model.rows.rows().iter().enumerate().map(|(row, held)| (held.key.as_str(), model.rows.cell(row, model.rows.column(bars_col::VALUE).unwrap()).value().and_then(Value::measured))).collect();
    let fuel = |raw: i128, scale: i128| Fixed::from_ratio(raw, scale);
    assert_eq!(
        rows,
        [
            ("Gained", None),
            ("Gained/gain-base", fuel(1, 1)),
            ("Gained/gain-states", fuel(6, 10)),
            ("Gained/gain-oil", fuel(4, 10)),
            ("Gained/incoming", fuel(1, 4)),
            ("Burned", None),
            ("Burned/received-army", fuel(3, 2)),
            ("Burned/received-air", fuel(1, 2)),
            ("Burned/outgoing", fuel(1, 8)),
            ("Burned/burned-other", fuel(7, 8)),
        ],
        "each source and each use the day held, in fuel a day; a source or use of nothing is left out"
    );
    assert_eq!(model.spec.0.caption_right.as_deref(), Some("Net \u{2212}<1"), "the caption carries the day's balance, under one whole fuel in whole figures");
    let decimals = DAY.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR")))), ("decimals".to_owned(), OptionValue::Count(Some(2)))]).unwrap();
    let exact = program(&decimals, h0, &h0.population, &beside, 0).unwrap();
    assert_eq!(
        exact.spec.0.caption_right.as_deref(),
        Some("Net \u{2212}0.75"),
        "the caption is what the pane draws: Base 1 + States 0.6 + Oil 0.4 + Lend-Lease 0.25 gained less 3 burned, the lend-lease received counted as the game's Daily Gain counts it"
    );

    let none = program(&country(&DAY, Some("MNN")), h0, &h0.population, &beside, 0).unwrap();
    let missing = none.rows.cell(1, none.rows.column(bars_col::VALUE).unwrap()).value().cloned();
    assert!(matches!(&missing, Some(Value::NotRecorded(why)) if why.as_str() == fuel_day::NO_DAY), "a country with no day read says so in every figure: {missing:?}");
    assert_eq!(none.spec.0.caption_right, None, "and has no balance to show");

    let h23 = at(&states, 23);
    let sides23 = [Side::Read(Arc::new(at(&countries, 23).clone()))];
    let beside23 = Beside::new(DAY.beside(), &sides23);
    let (slot, _) = views::common::chosen_slot(&country(&DAY, Some("KRR")), &beside23).unwrap();
    let rest = h23.table.column(fuel_day::REST).map(|at| h23.table.cell(h23.table.position(&fuel_day::country_key(u32::try_from(slot).unwrap())).unwrap(), at).value().and_then(Value::measured));
    assert_eq!(rest, Some(fuel(-1, 100_000)), "the dataset keeps the exact remainder: the branches' receipts, on the game's 100,000 scale, pass the burn on its 32,768 scale by what the hourly conversion leaves");
    let leftover = program(&country(&DAY, Some("KRR")), h23, &h23.population, &beside23, 23).expect("a conversion leftover never stops the day from drawing");
    let keys: Vec<&str> = leftover.rows.rows().iter().map(|row| row.key.as_str()).collect();
    assert!(keys.contains(&"Burned/received-army") && !keys.contains(&"Burned/burned-other"), "a remainder below nothing burned nothing else, so Other is left out: {keys:?}");
}

fn fuel_stock_campaign() -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &tag_names());
        snapshot(synthetic, TableId::TagHolders, &holders(hour));
        if hour != FUEL_GONE {
            let krr_fuel = if hour >= MOVED { STOCK_B } else { STOCK_A };
            let krr_cap = if hour >= 23 { CAP_B } else { CAP_A };
            snapshot(synthetic, TableId::CountryFuel, &[
                fuel_row(KRR, krr_fuel, krr_cap),
                fuel_row(MNN, 0, 100_000 * 32_768 + 7),
                fuel_row(UNLINKED, STOCK_HUGE, CAP_A),
            ]);
            snapshot(synthetic, TableId::FuelDays, &[if hour >= 23 { leftover_day_row(KRR) } else { fuel_day_row(KRR) }]);
        }
    });
    Campaign { facts: fuel_facts(), recording, stretches: vec![(0, 0, 19), (0, 23, 29)], span: Span::new(0, 29).unwrap(), witnessed: Default::default() }
}

#[test]
fn fuel_dataset_carries_exact_binary_scaled_stock_and_capacity_above_the_old_overflow_point() {
    use crate::fuel::{self, CAPACITY_PART, FUEL, FUEL_PART, FUEL_SCALE};

    let campaign = fuel_stock_campaign();
    let instance = FUEL.instance(FUEL.defaults());
    let registration = Registration::Stream(&fuel::DATASET);
    let series = dataset_fixtures::series(&campaign, registration, &instance);

    assert_eq!(series.at(0, part_key(0, FUEL_PART)), Held::Value(STOCK_A));
    assert_eq!(series.at(0, part_key(0, CAPACITY_PART)), Held::Value(CAP_A));
    assert_eq!(series.at(0, part_key(0, FUEL_PART)).scaled_by(FUEL_SCALE), Fixed::from_ratio(i128::from(STOCK_A), 32_768));
    assert_eq!(series.at(0, part_key(0, CAPACITY_PART)).scaled_by(FUEL_SCALE), Fixed::from_ratio(i128::from(CAP_A), 32_768));
    assert_eq!(series.at(0, part_key(1, FUEL_PART)), Held::Value(0));
    assert_eq!(series.at(0, part_key(1, CAPACITY_PART)), Held::Value(100_000 * 32_768 + 7));
    assert_eq!(series.keys(0).len(), 4, "the unheld country's fuel row is on no slot");

    let moved = i32::try_from(MOVED).unwrap();
    assert_eq!(series.at(moved, part_key(0, FUEL_PART)), Held::Value(STOCK_B));
    assert_eq!(series.at(moved, part_key(0, FUEL_PART)).scaled_by(FUEL_SCALE), Fixed::from_ratio(i128::from(STOCK_B), 32_768));

    assert!(matches!(series.dark(i32::try_from(FUEL_GONE).unwrap()), Some(Dark::Blind(why)) if why.contains("CountryFuel") || why.contains("not recorded")));
    assert_eq!(series.at(i32::try_from(HANDOVER).unwrap(), part_key(1, FUEL_PART)), Held::Value(0));
    assert!(matches!(series.dark(21), Some(Dark::Gap(_))));
    assert_eq!(series.at(23, part_key(0, CAPACITY_PART)), Held::Value(CAP_B));
    assert_eq!(series.at(23, part_key(0, CAPACITY_PART)).scaled_by(FUEL_SCALE), Fixed::from_ratio(i128::from(CAP_B), 32_768));
}

#[test]
fn fuel_default_view_draws_exact_stock_with_capacity_ceiling_area_fill_options_and_coarse_zoom() {
    use crate::fuel::{self, CAPACITY_PART, FUEL_PART};
    use crate::fuel_view::{AREA, CAPACITY, DECIMALS, DEFAULT, PROMPT};
    use views::OptionValue;
    use widget_models::time_chart::{Answer, Interpolation, Role};

    let campaign = fuel_stock_campaign();
    let countries = baked_countries(&campaign);
    DEFAULT.hosted().unwrap();
    let Program::TimeChart(stepping) = DEFAULT.program else { panic!("fuel/default is a time chart") };
    assert_eq!(DEFAULT.unbound(&country(&DEFAULT, None)).map(|choose| choose.prompt), Some(PROMPT));

    let mut source = series_source(fuel::ABSENT, 35, |hour| {
        let krr_fuel = match hour {
            0..8 => STOCK_A,
            8..32 => STOCK_B,
            _ => STOCK_HUGE,
        };
        let krr_cap = if hour >= 32 { CAP_B } else { CAP_A };
        vec![
            (part_key(0, FUEL_PART), Reading::Value(krr_fuel)),
            (part_key(0, CAPACITY_PART), Reading::Value(krr_cap)),
            (part_key(1, FUEL_PART), Reading::Value(10_000 * 32_768 + 3)),
            (part_key(1, CAPACITY_PART), Reading::Value(20_000 * 32_768)),
        ]
    });
    let sides = [Side::Read(Arc::new(dataset::testing::holders_of(at(&countries, 0), 0)))];
    let beside = Beside::new(DEFAULT.beside(), &sides);

    let opts = country(&DEFAULT, Some("KRR"));
    let mut read = dataset::chart_read::read(&mut source, None, 0, 31, 0).unwrap();
    let window = views::Window::new(views::Base::Series(Box::new(read.clone())), 0, 31, Vec::new());
    let slice_31 = views::Slice { window: Arc::clone(&window), through: 31 };
    let mut model = (stepping.project)(&opts, &slice_31, &beside, 31).unwrap();
    let keys: Vec<String> = model.keys().map(|k| k.as_str().to_owned()).collect();
    assert_eq!(keys, ["part0", "part1"]);
    assert_eq!(model.spec().point, Some(widget_data::drill::Sibling::new("day", &[])), "a point on one country's fuel opens that day's gains and burns");
    let two = DEFAULT.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KRR"), Arc::from("MNN")]))]).unwrap();
    assert_eq!((stepping.project)(&two, &slice_31, &beside, 31).unwrap().spec().point, None, "a chart of several countries has no one day to open");
    assert_eq!(line_name(&model, "part0").as_deref(), Some("Fuel"));
    assert_eq!(line_name(&model, "part1").as_deref(), Some("Capacity"));
    assert_eq!(model.role(&RowKey::from("part0")), Role::Primary);
    assert_eq!(model.role(&RowKey::from("part1")), Role::Ceiling);
    assert!(model.spec().area);
    assert_eq!(model.spec().interpolation, Interpolation::Linear);
    assert_eq!(model.spec().axis.min, Some(Fixed::ZERO));
    assert_eq!(line_value(&model, "part0", 0), Value::known(Fixed::from_ratio(i128::from(STOCK_A), 32_768).unwrap()));
    assert_eq!(line_value(&model, "part0", 20), Value::known(Fixed::from_ratio(i128::from(STOCK_B), 32_768).unwrap()));
    assert_eq!(line_value(&model, "part1", 20), Value::known(Fixed::from_ratio(i128::from(CAP_A), 32_768).unwrap()));

    let appended = read.edge.append(&mut source, 35);
    assert!(appended.failed.is_none());
    let gains: Vec<(i32, views::Gain)> = appended
        .gains
        .into_iter()
        .map(|g| {
            let h = match &g {
                dataset::chart_read::Gain::Hour { hour, .. } => *hour,
                dataset::chart_read::Gain::Closed { bucket } => i32::try_from(dataset::level::bucket_start(bucket + 1, 0)).unwrap(),
            };
            (h, views::Gain::Series(g))
        })
        .collect();
    assert!(window.extend(35, gains.clone()));
    let slice_35 = views::Slice { window: Arc::clone(&window), through: 35 };
    (stepping.step)(&opts, &slice_35, &beside, &mut model, &gains, 35).unwrap();
    assert_eq!(line_value(&model, "part0", 35), Value::known(Fixed::from_ratio(i128::from(STOCK_HUGE), 32_768).unwrap()));
    assert_eq!(line_value(&model, "part1", 35), Value::known(Fixed::from_ratio(i128::from(CAP_B), 32_768).unwrap()));

    let no_cap_opts = DEFAULT
        .options([
            ("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR")))),
            (CAPACITY.name.to_owned(), OptionValue::Toggle(false)),
            (AREA.name.to_owned(), OptionValue::Toggle(false)),
            (DECIMALS.name.to_owned(), OptionValue::Count(Some(2))),
        ])
        .unwrap();
    let no_cap = (stepping.project)(&no_cap_opts, &slice(&mut source, 35), &beside, 35).unwrap();
    let no_cap_keys: Vec<String> = no_cap.keys().map(|k| k.as_str().to_owned()).collect();
    assert_eq!(no_cap_keys, ["part0"]);
    assert!(!no_cap.spec().area);
    let fmt_dec = widget_data::format_value(&line_value(&no_cap, "part0", 0), &no_cap.spec().format, &widget_data::FormatOptions::default()).unwrap();
    assert_eq!(fmt_dec.drawn, "50,000");
    assert_eq!(fmt_dec.exact, "50,000.000030517578125");

    let compare_opts = DEFAULT
        .options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KRR"), Arc::from("MNN")]))])
        .unwrap();
    let compared = (stepping.project)(&compare_opts, &slice(&mut source, 35), &beside, 35).unwrap();
    let compare_keys: Vec<String> = compared.keys().map(|k| k.as_str().to_owned()).collect();
    assert_eq!(compare_keys, ["KRR~part0", "KRR~part1", "MNN~part0", "MNN~part1"]);

    let coarse_read = dataset::chart_read::read(&mut source, None, 0, 35, 4).unwrap();
    let coarse_slice = views::Slice { window: views::Window::new(views::Base::Series(Box::new(coarse_read)), 0, 35, Vec::new()), through: 35 };
    let coarse = (stepping.project)(&opts, &coarse_slice, &beside, 35).unwrap();
    match coarse.answer(&RowKey::from("part0"), 0) {
        Some(Answer::Held { exact: Some((lo, hi)), .. }) => {
            assert_eq!(lo, Fixed::from_ratio(i128::from(STOCK_A), 32_768).unwrap());
            assert_eq!(hi, Fixed::from_ratio(i128::from(STOCK_B), 32_768).unwrap());
            let fmt = &coarse.spec().format;
            assert_eq!(widget_data::format_value(&Value::known(lo), fmt, &widget_data::FormatOptions::default()).unwrap().exact, "50,000.000030517578125");
            assert_eq!(widget_data::format_value(&Value::known(hi), fmt, &widget_data::FormatOptions::default()).unwrap().exact, "250,000.999969482421875");
        }
        other => panic!("unexpected coarse fuel answer: {other:?}"),
    }

    assert_eq!((DEFAULT.kind, DEFAULT.view, DEFAULT.title, DEFAULT.group, DEFAULT.label), ("fuel", "default", "Fuel", "Economy", "Lines"));
}

#[test]
fn fuel_stock_dataset_stored_bytes_and_version_pin() {
    use crate::fuel::{self, FUEL};

    let campaign = fuel_stock_campaign();
    let registration = Registration::Stream(&fuel::DATASET);
    let instance = FUEL.instance(FUEL.defaults());
    dataset_fixtures::shapes::property(&campaign, registration, &instance, 16).unwrap();
}
