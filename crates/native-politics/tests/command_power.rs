use std::collections::BTreeMap;
use std::sync::Arc;

use bake::testing::{Dark, Held};
use dataset::level::LEVELS;
use dataset::stream::Reading;
use dataset::stream_out::SeriesOut;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Registration, State};
use native_politics::command_power::{ABSENT, CEILING_PART, COMMAND_POWER, DATASET, VALUE_PART};
use native_politics::command_power_view;
use replay_data::rows::{CountryRow, CountryStabilityRow, Recorded, TableId, TagHolderRow, TagNameRow};
use timeline::Span;
use views::{Beside, OptionValue, Program, Side, Slice, View, Window};
use widget_core::model::{Cell, Column, Paint, RowKey, Table};
use widget_core::{Fixed, Reason, TextValue};
use widget_time_chart::{Answer, Role};

const CUTS: [i32; 2] = [12, 27];

fn synthetic_campaign() -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        let names = vec![
            TagNameRow { number: 0, tag: b"KRR".to_vec() },
            TagNameRow { number: 1, tag: b"MNN".to_vec() },
            TagNameRow { number: 2, tag: b"PQQ".to_vec() },
            TagNameRow { number: 3, tag: b"QRR".to_vec() },
        ];
        snapshot(synthetic, TableId::TagNames, &names);
        if hour != 18 {
            let slot0 = if hour >= 30 { holder("QRR", 3, 0, 200) } else { holder("KRR", 0, 0, 100) };
            let holders: Vec<TagHolderRow> = vec![slot0, holder("MNN", 1, 1, 101), holder("PQQ", 2, 2, 102)];
            snapshot(synthetic, TableId::TagHolders, &holders);
        }
        let id0 = if hour >= 30 { 200 } else { 100 };
        if hour != 16 && hour != 17 {
            let mut countries = vec![
                CountryRow { id: id0, canonical_slot: 0, tag: if hour >= 30 { b"QRR".to_vec() } else { b"KRR".to_vec() }, command_power_raw: 12_500_000 + i64::from(hour) * 100_000, ..Default::default() },
                CountryRow { id: 102, canonical_slot: 2, tag: b"PQQ".to_vec(), command_power_raw: 5_000_000, ..Default::default() },
                CountryRow { id: 999, canonical_slot: 9, tag: b"ZXX".to_vec(), command_power_raw: 42_000_000, ..Default::default() },
            ];
            if !(25..=27).contains(&hour) {
                countries.push(CountryRow { id: 101, canonical_slot: 1, tag: b"MNN".to_vec(), command_power_raw: 8_000_000 + i64::from(hour) * 50_000, ..Default::default() });
            }
            snapshot(synthetic, TableId::Countries, &countries);
        }
        if hour != 15 && hour != 17 {
            let max0 = if (5..=6).contains(&hour) { Recorded::NotRecorded } else { Recorded::Value(20_000_000) };
            let mut stability = vec![
                CountryStabilityRow { country: id0, stability: Recorded::Value(50_000), war_support: Recorded::Value(40_000), max_command_power: max0 },
                CountryStabilityRow { country: 102, stability: Recorded::Value(60_000), war_support: Recorded::Value(30_000), max_command_power: Recorded::Value(25_000_000) },
                CountryStabilityRow { country: 999, stability: Recorded::Value(70_000), war_support: Recorded::Value(20_000), max_command_power: Recorded::Value(30_000_000) },
            ];
            if !(10..=12).contains(&hour) && !(25..=27).contains(&hour) {
                stability.push(CountryStabilityRow { country: 101, stability: Recorded::Value(55_000), war_support: Recorded::Value(45_000), max_command_power: Recorded::Value(22_000_000) });
            }
            snapshot(synthetic, TableId::CountryStability, &stability);
        }
    });
    Campaign { facts: Facts::default(), recording, stretches: vec![(0, 0, 19), (0, 23, 40)], span: Span::new(0, 40).unwrap(), witnessed: BTreeMap::new() }
}

struct Hours {
    chunks: Vec<Span>,
    hours: Vec<(i32, Vec<u8>)>,
    levels: [Vec<(i32, Vec<u8>)>; LEVELS.len()],
}

impl dataset::chart_read::Source for Hours {
    fn chunks(&self) -> &[Span] {
        &self.chunks
    }

    fn hours(&mut self, _: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        let shows = through.min(self.chunks[0].last());
        self.hours.iter().filter(|(at, _)| (from..=shows).contains(at)).for_each(|(at, bytes)| each(*at, bytes));
        Ok(shows)
    }

    fn level(&mut self, level: usize, _: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        let span = dataset::level::level_span(self.chunks[0], LEVELS[level]);
        let shows = through.min(span.last());
        self.levels[level].iter().filter(|(at, _)| (from..=shows).contains(at)).for_each(|(at, bytes)| each(*at, bytes));
        Ok(shows)
    }
}

fn known(text: &str) -> TextValue {
    TextValue::from_option(Some(text), Reason::new("not recorded").unwrap())
}

fn country_labels() -> Arc<State> {
    let mut t = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    for (key, name, paint) in [("KRR#0", "Korr Republic", 0), ("MNN#1", "Menn Directorate", 1)] {
        let tag = key.split_once('#').map_or(key, |(tag, _)| tag);
        let art = Cell::Art(dataset::art::flag([tag], tag));
        t.push(RowKey::from(key), vec![Cell::Text(known(name)), Cell::Paint(Paint::Series(paint)), art, Cell::Text(known(tag))]).unwrap();
    }
    Arc::new(State::new(t))
}

fn line(slot: u64, part: u32) -> String {
    let _ = slot;
    format!("part{part}")
}

#[test]
fn politics_command_power_tracks_balance_and_ceiling_per_holder_slot_with_missing_refusal_gap_and_rekey() {
    let campaign = synthetic_campaign();
    let reg = Registration::Stream(&DATASET);
    let instance = COMMAND_POWER.instance(COMMAND_POWER.defaults());
    let read = bake::testing::series(&campaign, reg, &instance);
    let key = views::series::part_key;

    assert_eq!(read.at(0, key(0, VALUE_PART)), Held::Value(12_500_000));
    assert_eq!(read.at(0, key(0, CEILING_PART)), Held::Value(20_000_000));
    assert!(!read.keys(0).contains_key(&key(9, VALUE_PART)));
    assert!(!read.keys(0).contains_key(&key(9, CEILING_PART)));

    assert_eq!(read.at(5, key(0, VALUE_PART)), Held::Value(13_000_000));
    assert!(matches!(read.at(5, key(0, CEILING_PART)), Held::Missing(why) if why.contains("Maximum command power")));

    assert_eq!(read.at(11, key(1, VALUE_PART)), Held::Value(8_550_000));
    assert_eq!(read.at(11, key(1, CEILING_PART)), Held::Absent);

    assert_eq!(read.at(15, key(0, VALUE_PART)), Held::Value(14_000_000));
    assert!(matches!(read.at(15, key(0, CEILING_PART)), Held::Missing(why) if why.contains("Country stability")));

    assert!(matches!(read.at(16, key(0, VALUE_PART)), Held::Missing(why) if why.contains("Countries")));
    assert_eq!(read.at(16, key(0, CEILING_PART)), Held::Value(20_000_000));

    assert!(matches!(read.dark(17), Some(Dark::Blind(_))));
    assert!(matches!(read.dark(18), Some(Dark::Blind(_))));
    assert!(matches!(read.dark(21), Some(Dark::Gap(_))));

    assert_eq!(read.at(26, key(1, VALUE_PART)), Held::Absent);
    assert_eq!(read.at(26, key(1, CEILING_PART)), Held::Absent);

    assert_eq!(read.at(35, key(0, VALUE_PART)), Held::Value(16_000_000));
    assert_eq!(read.at(35, key(0, CEILING_PART)), Held::Value(20_000_000));
}

#[test]
fn politics_command_power_stored_bytes_and_version_pin() {
    let ordinary = synthetic_campaign();
    let reg = Registration::Stream(&DATASET);
    let instance = COMMAND_POWER.instance(COMMAND_POWER.defaults());
    bake::testing::check_dataset(&ordinary, reg, &instance, &CUTS).unwrap();
    bake::testing::check_dataset(&bake::testing::fixed_campaign(), reg, &instance, &[50, 120]).unwrap();
    bake::testing::assert_pin(&ordinary, reg, &instance, &CUTS, 1, "4534 bytes a798b72ce135ff504ad31f29792e2c6713bb922af10f8ef49b9a61cd585a27ca");
}

#[test]
fn command_power_view_shows_chosen_countrys_value_and_ceiling_roles_and_steps() {
    let view: &View = &command_power_view::DEFAULT;
    assert_eq!((view.kind, view.view, view.title, view.group, view.label), ("command-power", "default", "Command power", "Politics", "Lines"));
    let Program::TimeChart(stepping) = view.program else { panic!("command power is a time chart") };

    let mut out = SeriesOut::new(ABSENT);
    let hours: Vec<(i32, Vec<u8>)> = (0..=10)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            let key = views::series::part_key;
            out.set(key(0, VALUE_PART), Reading::Value(10_000_000 + i64::from(hour) * 200_000));
            if hour == 5 {
                out.set(key(0, CEILING_PART), Reading::Missing(Arc::from("Maximum command power was not recorded at this hour")));
            } else {
                out.set(key(0, CEILING_PART), Reading::Value(20_000_000));
            }
            out.set(key(1, VALUE_PART), Reading::Value(7_000_000));
            out.set(key(1, CEILING_PART), Reading::Value(22_000_000));
            let mut bytes = Vec::new();
            if hour == 0 {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, bytes)
        })
        .collect();
    let chunk = Span::new(0, 10).unwrap();
    let levels = dataset::level::build(chunk, &hours).unwrap();
    let mut source = Hours { chunks: vec![chunk], hours, levels };
    let sides = [Side::Read(Arc::new(dataset::testing::holders_of(&country_labels(), 0)))];
    let beside = Beside::new(view.beside(), &sides);

    let mut read_full = dataset::chart_read::read(&mut source, None, 0, 10, 0).unwrap();
    let full_gains: Vec<(i32, views::Gain)> = std::mem::take(&mut read_full.gains)
        .into_iter()
        .map(|g| {
            let at = match &g {
                dataset::chart_read::Gain::Hour { hour, .. } => *hour,
                dataset::chart_read::Gain::Closed { bucket } => i32::try_from(*bucket + 1).unwrap_or(i32::MAX),
            };
            (at, views::Gain::Series(g))
        })
        .collect();
    let slice_full = Slice { window: Window::new(views::Base::Series(Box::new(read_full)), 0, 10, full_gains), through: 10 };

    let none = view.options(Vec::new()).unwrap();
    assert!((stepping.project)(&none, &slice_full, &beside, 10).is_err());

    let unknown = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("ZZZ"))))]).unwrap();
    assert!((stepping.project)(&unknown, &slice_full, &beside, 10).is_err_and(|why| why.contains("ZZZ")));

    let chosen = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR"))))]).unwrap();
    let model = (stepping.project)(&chosen, &slice_full, &beside, 10).unwrap();
    let roles: Vec<(String, Role)> = model.keys().map(|k| (k.as_str().to_owned(), model.role(k))).collect();
    assert_eq!(roles, [(line(0, VALUE_PART), Role::Primary), (line(0, CEILING_PART), Role::Ceiling)]);
    assert_eq!(model.name(&RowKey::new(line(0, VALUE_PART))).and_then(TextValue::text).map(|t| t.as_str()), Some("Command power"));
    assert_eq!(model.name(&RowKey::new(line(0, CEILING_PART))).and_then(TextValue::text).map(|t| t.as_str()), Some("Maximum"));
    assert_eq!(
        match model.answer(&RowKey::new(line(0, VALUE_PART)), 10) {
            Some(Answer::At { value, .. }) => value.measured(),
            other => panic!("expected reading: {other:?}"),
        },
        Some(Fixed::new(12_000_000, 5).unwrap())
    );
    assert!(matches!(
        model.answer(&RowKey::new(line(0, CEILING_PART)), 5),
        Some(Answer::Listed { value: widget_core::Value::NotRecorded(why), .. }) if why.as_str().contains("Maximum command power")
    ));

    let compared = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KRR"), Arc::from("MNN")])), ("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR"))))]).unwrap();
    let comparison = (stepping.project)(&compared, &slice_full, &beside, 10).unwrap();
    let drawn: Vec<(String, Option<String>, Role, Paint)> = comparison.keys().map(|k| (k.as_str().to_owned(), comparison.name(k).and_then(TextValue::text).map(|t| t.as_str().to_owned()), comparison.role(k), comparison.paint(k))).collect();
    assert_eq!(
        drawn,
        [
            ("KRR~part0".to_owned(), Some("Korr Republic · Command power".to_owned()), Role::Primary, Paint::Series(0)),
            ("KRR~part1".to_owned(), Some("Korr Republic · Maximum".to_owned()), Role::Ceiling, Paint::Series(0)),
            ("MNN~part0".to_owned(), Some("Menn Directorate · Command power".to_owned()), Role::Primary, Paint::Series(1)),
            ("MNN~part1".to_owned(), Some("Menn Directorate · Maximum".to_owned()), Role::Ceiling, Paint::Series(1)),
        ],
        "chosen countries are compared, each with its command power and its ceiling in its own colour"
    );
    assert!(matches!(
        comparison.answer(&RowKey::new("MNN~part0"), 10),
        Some(Answer::At { value, .. }) if value.measured() == Some(Fixed::new(7_000_000, 5).unwrap())
    ));
    assert!(model.spec().area && !comparison.spec().area, "one country's command power is shaded by default; several are lines");
    assert_eq!(model.spec().format, widget_core::Format::Number(widget_core::NumberFormat::new(0)), "whole points by default, as the old chart showed");

    let without_maximum = view
        .options([
            ("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR")))),
            ("ceiling".to_owned(), OptionValue::Toggle(false)),
            ("area".to_owned(), OptionValue::Toggle(false)),
            ("decimals".to_owned(), OptionValue::Count(Some(3))),
        ])
        .unwrap();
    let plain = (stepping.project)(&without_maximum, &slice_full, &beside, 10).unwrap();
    assert_eq!(plain.keys().map(|k| k.as_str().to_owned()).collect::<Vec<_>>(), [line(0, VALUE_PART)], "Maximum switched off leaves the balance alone");
    assert!(!plain.spec().area, "Area fill switched off");
    assert_eq!(plain.spec().format, widget_core::Format::Number(widget_core::NumberFormat::new(3)));

    assert_eq!((stepping.trailing)(&chosen), None, "the old chart grew to now by default");
    assert!(chosen.choice(views::chart::PLAYBACK) == views::chart::GROW && model.spec().span == widget_time_chart::Span::All && model.spec().end_labels && !model.spec().log);
    let charted = view
        .options([
            ("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR")))),
            (views::chart::PLAYBACK.to_owned(), OptionValue::Choice(Arc::from(views::chart::RECENT))),
            (views::chart::days(0).name.to_owned(), OptionValue::Count(Some(7))),
            (views::chart::END_LABELS.name.to_owned(), OptionValue::Toggle(false)),
            (views::chart::LOG.name.to_owned(), OptionValue::Toggle(true)),
            (views::chart::FROM.name.to_owned(), OptionValue::Number(Some(1))),
            (views::chart::TO.name.to_owned(), OptionValue::Number(Some(300))),
        ])
        .unwrap();
    assert_eq!((stepping.trailing)(&charted), Some(7 * 24), "a recent window of seven days reads its own hours");
    let spec = (stepping.project)(&charted, &slice_full, &beside, 10).unwrap().spec().clone();
    assert_eq!(spec.span, widget_time_chart::Span::Trailing { hours: 7 * 24 });
    assert!(!spec.end_labels && spec.log, "{spec:?}");
    assert_eq!((spec.axis.min, spec.axis.max), (Some(Fixed::integer(1)), Some(Fixed::integer(300))));

    let mut read_early = dataset::chart_read::read(&mut source, None, 0, 6, 0).unwrap();
    let early_gains: Vec<(i32, views::Gain)> = std::mem::take(&mut read_early.gains)
        .into_iter()
        .map(|g| {
            let at = match &g {
                dataset::chart_read::Gain::Hour { hour, .. } => *hour,
                dataset::chart_read::Gain::Closed { bucket } => i32::try_from(*bucket + 1).unwrap_or(i32::MAX),
            };
            (at, views::Gain::Series(g))
        })
        .collect();
    let mut edge = read_early.edge.clone();
    let window = Window::new(views::Base::Series(Box::new(read_early)), 0, 6, early_gains);
    let mut stepped = (stepping.project)(&chosen, &Slice { window: Arc::clone(&window), through: 6 }, &beside, 6).unwrap();
    let appended = edge.append(&mut source, 10);
    assert_eq!(appended.failed, None);
    let gains: Vec<(i32, views::Gain)> = appended
        .gains
        .into_iter()
        .map(|g| {
            let at = match &g {
                dataset::chart_read::Gain::Hour { hour, .. } => *hour,
                dataset::chart_read::Gain::Closed { bucket } => i32::try_from(*bucket + 1).unwrap_or(i32::MAX),
            };
            (at, views::Gain::Series(g))
        })
        .collect();
    assert!(window.extend(10, gains.clone()));
    (stepping.step)(&chosen, &Slice { window, through: 10 }, &beside, &mut stepped, &gains, 10).unwrap();
    assert_eq!(*stepped, *model);
}
