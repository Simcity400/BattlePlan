use std::collections::BTreeMap;
use std::sync::Arc;

use bake::testing::{Dark, Held};
use dataset::level::LEVELS;
use dataset::stream::Reading;
use dataset::stream_out::SeriesOut;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Registration, State};
use native_land::experience::{ABSENT, AIR_PART, ARMY_PART, DATASET, EXPERIENCE, NAVY_PART, q15_to_points};
use native_land::experience_view;
use replay_data::rows::{CountryExperienceRow, TableId, TagHolderRow, TagNameRow};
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
        if hour != 16 {
            let army0 = if hour == 6 { i64::MAX } else { 32_768 * (10 + i64::from(hour)) + 16_384 };
            let mut rows = vec![
                CountryExperienceRow {
                    country: id0,
                    army_raw: army0,
                    navy_raw: 32_768 * 5 + 983,
                    air_raw: 32_768 * (2 + i64::from(hour) / 2),
                    ..CountryExperienceRow::default()
                },
                CountryExperienceRow {
                    country: 102,
                    army_raw: 32_768 * 42,
                    navy_raw: 32_768 * 17,
                    air_raw: 1,
                    ..CountryExperienceRow::default()
                },
                CountryExperienceRow {
                    country: 999,
                    army_raw: 32_768 * 99,
                    navy_raw: 32_768 * 88,
                    air_raw: 32_768 * 77,
                    ..CountryExperienceRow::default()
                },
            ];
            if !(25..=27).contains(&hour) {
                rows.push(CountryExperienceRow {
                    country: 101,
                    army_raw: 32_768 * 25 + 8_192,
                    navy_raw: 32_768 * 12,
                    air_raw: 32_768 * 8,
                    ..CountryExperienceRow::default()
                });
            }
            snapshot(synthetic, TableId::CountryExperience, &rows);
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

#[test]
fn q15_experience_converts_by_truncating_to_saved_fixed5_matching_exact_rational() {
    assert_eq!(q15_to_points(0), Some(0));
    assert_eq!(q15_to_points(1), Some(3));
    assert_eq!(q15_to_points(983), Some(2_999));
    assert_eq!(q15_to_points(16_384), Some(50_000));
    assert_eq!(q15_to_points(32_768 * 150 + 8_192), Some(15_025_000));
    assert_eq!(q15_to_points(i64::MAX), None);
}

#[test]
fn land_experience_tracks_army_navy_and_air_parts_per_holder_slot_with_overflow_refusal_gap_and_rekey() {
    let campaign = synthetic_campaign();
    let reg = Registration::Stream(&DATASET);
    let instance = EXPERIENCE.instance(EXPERIENCE.defaults());
    let read = bake::testing::series(&campaign, reg, &instance);
    let key = views::series::part_key;

    assert_eq!(read.at(0, key(0, ARMY_PART)), Held::Value(1_050_000));
    assert_eq!(read.at(0, key(0, NAVY_PART)), Held::Value(502_999));
    assert_eq!(read.at(0, key(0, AIR_PART)), Held::Value(200_000));
    assert_eq!(read.at(0, key(2, AIR_PART)), Held::Value(3));
    assert!(!read.keys(0).contains_key(&key(9, ARMY_PART)));

    assert!(matches!(read.at(6, key(0, ARMY_PART)), Held::Missing(why) if why.contains("overflow") || why.contains("range")));
    assert_eq!(read.at(6, key(0, NAVY_PART)), Held::Value(502_999));

    assert!(matches!(read.dark(16), Some(Dark::Blind(why)) if why.contains("Country experience")));
    assert!(matches!(read.dark(18), Some(Dark::Blind(_))));
    assert!(matches!(read.dark(21), Some(Dark::Gap(_))));

    assert_eq!(read.at(26, key(1, ARMY_PART)), Held::Absent);
    assert_eq!(read.at(26, key(1, NAVY_PART)), Held::Absent);
    assert_eq!(read.at(26, key(1, AIR_PART)), Held::Absent);

    assert_eq!(read.at(35, key(0, ARMY_PART)), Held::Value(4_550_000));
    assert_eq!(read.at(35, key(0, AIR_PART)), Held::Value(1_900_000));
}

#[test]
fn land_experience_stored_bytes_and_version_pin() {
    let ordinary = synthetic_campaign();
    let reg = Registration::Stream(&DATASET);
    let instance = EXPERIENCE.instance(EXPERIENCE.defaults());
    bake::testing::check_dataset(&ordinary, reg, &instance, &CUTS).unwrap();
    bake::testing::check_dataset(&bake::testing::fixed_campaign(), reg, &instance, &[50, 120]).unwrap();
    bake::testing::assert_pin(&ordinary, reg, &instance, &CUTS, 1, "4314 bytes dfad752c45ecfc3c37988fd86ff547d3fe044ebd70cab87df567cf299eac4d4f");
}

#[test]
fn experience_view_shows_chosen_countrys_three_branch_lines_and_steps() {
    let view: &View = &experience_view::DEFAULT;
    assert_eq!((view.kind, view.view, view.title, view.group, view.label), ("experience", "default", "Experience", "Army", "Lines"));
    let Program::TimeChart(stepping) = view.program else { panic!("experience is a time chart") };

    let mut out = SeriesOut::new(ABSENT);
    let hours: Vec<(i32, Vec<u8>)> = (0..=10)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            let key = views::series::part_key;
            if hour == 4 {
                out.set(key(0, ARMY_PART), Reading::Missing(Arc::from("Army experience was not recorded at this hour")));
            } else {
                out.set(key(0, ARMY_PART), Reading::Value(1_000_000 + i64::from(hour) * 50_000));
            }
            out.set(key(0, NAVY_PART), Reading::Value(500_000 + i64::from(hour) * 25_000));
            out.set(key(0, AIR_PART), Reading::Value(200_000 + i64::from(hour) * 10_000));
            out.set(key(1, ARMY_PART), Reading::Value(3_000_000));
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

    let chosen = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR"))))]).unwrap();
    let model = (stepping.project)(&chosen, &slice_full, &beside, 10).unwrap();
    let roles: Vec<(String, Role)> = model.keys().map(|k| (k.as_str().to_owned(), model.role(k))).collect();
    assert_eq!(roles, [("part0".to_owned(), Role::Primary), ("part1".to_owned(), Role::Primary), ("part2".to_owned(), Role::Primary)]);
    assert_eq!(model.name(&RowKey::new("part0")).and_then(TextValue::text).map(|t| t.as_str()), Some("Army"));
    assert_eq!(model.name(&RowKey::new("part1")).and_then(TextValue::text).map(|t| t.as_str()), Some("Navy"));
    assert_eq!(model.name(&RowKey::new("part2")).and_then(TextValue::text).map(|t| t.as_str()), Some("Air"));
    for (line, sprite, label) in [("part0", "GFX_army_experience", "Army"), ("part1", "GFX_navy_experience", "Navy"), ("part2", "GFX_air_experience", "Air")] {
        assert_eq!(model.art(&RowKey::new(line)), Some(&dataset::art::sprite(sprite, label)), "each branch line carries its experience icon");
    }
    assert_eq!(
        match model.answer(&RowKey::new("part0"), 10) {
            Some(Answer::At { value, .. }) => value.measured(),
            other => panic!("expected reading: {other:?}"),
        },
        Some(Fixed::new(1_500_000, 5).unwrap())
    );
    assert_eq!(
        match model.answer(&RowKey::new("part1"), 10) {
            Some(Answer::At { value, .. }) => value.measured(),
            other => panic!("expected reading: {other:?}"),
        },
        Some(Fixed::new(750_000, 5).unwrap())
    );
    assert_eq!(
        match model.answer(&RowKey::new("part2"), 10) {
            Some(Answer::At { value, .. }) => value.measured(),
            other => panic!("expected reading: {other:?}"),
        },
        Some(Fixed::new(300_000, 5).unwrap())
    );
    assert!(matches!(
        model.answer(&RowKey::new("part0"), 4),
        Some(Answer::Listed { value: widget_core::Value::NotRecorded(why), .. }) if why.as_str().contains("Army")
    ));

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
