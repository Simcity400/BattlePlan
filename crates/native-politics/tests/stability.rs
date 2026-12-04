use std::collections::BTreeMap;
use std::sync::Arc;

use bake::testing::{Dark, Held};
use dataset::level::LEVELS;
use dataset::stream::Reading;
use dataset::stream_out::SeriesOut;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Registration, State};
use native_politics::stability::{ABSENT, DATASET, STABILITY, STABILITY_PART, WAR_SUPPORT_PART};
use native_politics::stability_view;
use replay_data::rows::{CountryStabilityRow, Recorded, TableId, TagHolderRow, TagNameRow};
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
            let stab0 = if (5..=6).contains(&hour) { Recorded::NotRecorded } else { Recorded::Value(50_000 + i64::from(hour) * 500) };
            let war0 = if (8..=9).contains(&hour) { Recorded::NotRecorded } else { Recorded::Value(35_000 + i64::from(hour) * 250) };
            let mut rows = vec![
                CountryStabilityRow { country: id0, stability: stab0, war_support: war0, max_command_power: Recorded::Value(20_000_000) },
                CountryStabilityRow { country: 102, stability: Recorded::Value(80_000), war_support: Recorded::Value(20_000), max_command_power: Recorded::Value(25_000_000) },
                CountryStabilityRow { country: 999, stability: Recorded::Value(90_000), war_support: Recorded::Value(90_000), max_command_power: Recorded::Value(30_000_000) },
            ];
            if !(25..=27).contains(&hour) {
                rows.push(CountryStabilityRow { country: 101, stability: Recorded::Value(62_345), war_support: Recorded::Value(41_250), max_command_power: Recorded::Value(22_000_000) });
            }
            snapshot(synthetic, TableId::CountryStability, &rows);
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
fn politics_stability_tracks_stability_and_war_support_per_holder_slot_with_missing_refusal_gap_and_rekey() {
    let campaign = synthetic_campaign();
    let reg = Registration::Stream(&DATASET);
    let instance = STABILITY.instance(STABILITY.defaults());
    let read = bake::testing::series(&campaign, reg, &instance);
    let key = views::series::part_key;

    assert_eq!(read.at(0, key(0, STABILITY_PART)), Held::Value(50_000));
    assert_eq!(read.at(0, key(0, WAR_SUPPORT_PART)), Held::Value(35_000));
    assert!(!read.keys(0).contains_key(&key(9, STABILITY_PART)));
    assert!(!read.keys(0).contains_key(&key(9, WAR_SUPPORT_PART)));

    assert!(matches!(read.at(5, key(0, STABILITY_PART)), Held::Missing(why) if why.contains("Stability")));
    assert_eq!(read.at(5, key(0, WAR_SUPPORT_PART)), Held::Value(36_250));

    assert_eq!(read.at(8, key(0, STABILITY_PART)), Held::Value(54_000));
    assert!(matches!(read.at(8, key(0, WAR_SUPPORT_PART)), Held::Missing(why) if why.contains("War support")));

    assert!(matches!(read.dark(16), Some(Dark::Blind(why)) if why.contains("Country stability")));
    assert!(matches!(read.dark(18), Some(Dark::Blind(_))));
    assert!(matches!(read.dark(21), Some(Dark::Gap(_))));

    assert_eq!(read.at(26, key(1, STABILITY_PART)), Held::Absent);
    assert_eq!(read.at(26, key(1, WAR_SUPPORT_PART)), Held::Absent);

    assert_eq!(read.at(35, key(0, STABILITY_PART)), Held::Value(67_500));
    assert_eq!(read.at(35, key(0, WAR_SUPPORT_PART)), Held::Value(43_750));
}

#[test]
fn politics_stability_stored_bytes_and_version_pin() {
    let ordinary = synthetic_campaign();
    let reg = Registration::Stream(&DATASET);
    let instance = STABILITY.instance(STABILITY.defaults());
    bake::testing::check_dataset(&ordinary, reg, &instance, &CUTS).unwrap();
    bake::testing::check_dataset(&bake::testing::fixed_campaign(), reg, &instance, &[50, 120]).unwrap();
    bake::testing::assert_pin(&ordinary, reg, &instance, &CUTS, 1, "3651 bytes e33ea931feb6c308426801b40e4122ab7199b10961d210cb1add6955f5a79e90");
}

#[test]
fn stability_view_shows_chosen_countrys_stability_and_war_support_in_percent_and_steps() {
    let view: &View = &stability_view::DEFAULT;
    assert_eq!((view.kind, view.view, view.title, view.group, view.label), ("stability", "default", "Stability & War support", "Politics", "Lines"));
    let Program::TimeChart(stepping) = view.program else { panic!("stability is a time chart") };

    let mut out = SeriesOut::new(ABSENT);
    let hours: Vec<(i32, Vec<u8>)> = (0..=10)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            let key = views::series::part_key;
            if hour == 4 {
                out.set(key(0, STABILITY_PART), Reading::Missing(Arc::from("Stability was not recorded at this hour")));
            } else {
                out.set(key(0, STABILITY_PART), Reading::Value(50_000 + i64::from(hour) * 1_000));
            }
            out.set(key(0, WAR_SUPPORT_PART), Reading::Value(32_500 + i64::from(hour) * 500));
            out.set(key(1, STABILITY_PART), Reading::Value(70_000));
            out.set(key(1, WAR_SUPPORT_PART), Reading::Value(40_000));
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
    assert_eq!(roles, [(line(0, STABILITY_PART), Role::Primary), (line(0, WAR_SUPPORT_PART), Role::Primary)]);
    assert_eq!(model.name(&RowKey::new(line(0, STABILITY_PART))).and_then(TextValue::text).map(|t| t.as_str()), Some("Stability"));
    assert_eq!(model.name(&RowKey::new(line(0, WAR_SUPPORT_PART))).and_then(TextValue::text).map(|t| t.as_str()), Some("War support"));
    assert_eq!(
        match model.answer(&RowKey::new(line(0, STABILITY_PART)), 10) {
            Some(Answer::At { value, .. }) => value.measured(),
            other => panic!("expected reading: {other:?}"),
        },
        Some(Fixed::new(60_000, 3).unwrap())
    );
    assert_eq!(
        match model.answer(&RowKey::new(line(0, WAR_SUPPORT_PART)), 10) {
            Some(Answer::At { value, .. }) => value.measured(),
            other => panic!("expected reading: {other:?}"),
        },
        Some(Fixed::new(37_500, 3).unwrap())
    );
    assert!(matches!(
        model.answer(&RowKey::new(line(0, STABILITY_PART)), 4),
        Some(Answer::Listed { value: widget_core::Value::NotRecorded(why), .. }) if why.as_str().contains("Stability")
    ));

    let axis = &model.spec().axis;
    assert_eq!((axis.min.map(Fixed::approx_f64), axis.max.map(Fixed::approx_f64)), (Some(0.0), Some(100.0)), "stability and war support run 0 to 100%");
    let compared = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KRR"), Arc::from("MNN")]))]).unwrap();
    let comparison = (stepping.project)(&compared, &slice_full, &beside, 10).unwrap();
    let drawn: Vec<(String, Option<String>, Role, Paint)> = comparison.keys().map(|k| (k.as_str().to_owned(), comparison.name(k).and_then(TextValue::text).map(|t| t.as_str().to_owned()), comparison.role(k), comparison.paint(k))).collect();
    assert_eq!(
        drawn,
        [
            ("KRR~part0".to_owned(), Some("Korr Republic · Stability".to_owned()), Role::Primary, Paint::Series(0)),
            ("KRR~part1".to_owned(), Some("Korr Republic · War support".to_owned()), Role::Comparison, Paint::Series(0)),
            ("MNN~part0".to_owned(), Some("Menn Directorate · Stability".to_owned()), Role::Primary, Paint::Series(1)),
            ("MNN~part1".to_owned(), Some("Menn Directorate · War support".to_owned()), Role::Comparison, Paint::Series(1)),
        ],
        "chosen countries are compared, each with stability and war support in its own colour, war support drawn as its comparison"
    );
    let axis = &comparison.spec().axis;
    assert_eq!((axis.min.map(Fixed::approx_f64), axis.max.map(Fixed::approx_f64)), (Some(0.0), Some(100.0)), "a comparison keeps the axis");

    let switched = |stability: bool, war: bool, scale: &str| {
        let options = view
            .options([
                ("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR")))),
                ("stability".to_owned(), OptionValue::Toggle(stability)),
                ("warSupport".to_owned(), OptionValue::Toggle(war)),
                ("scale".to_owned(), OptionValue::Choice(Arc::from(scale))),
            ])
            .unwrap();
        (stepping.project)(&options, &slice_full, &beside, 10).unwrap()
    };
    let lines = |model: &widget_time_chart::TimeChartModel| model.keys().map(|k| k.as_str().to_owned()).collect::<Vec<String>>();
    assert_eq!(lines(&switched(true, false, "fixed")), [line(0, STABILITY_PART)], "War support switched off leaves stability alone");
    assert_eq!(lines(&switched(false, true, "fixed")), [line(0, WAR_SUPPORT_PART)], "Stability switched off leaves war support alone");
    let neither = switched(false, false, "fixed");
    assert!(lines(&neither).is_empty());
    assert_eq!(neither.spec().empty.as_deref(), Some(stability_view::BOTH_OFF), "with both lines off the chart says so, as the old one did");
    let zoomed = switched(true, true, "zoom");
    assert_eq!((zoomed.spec().axis.min, zoomed.spec().axis.max), (None, None), "Zoom fits the axis to the data");
    assert_eq!(lines(&zoomed), lines(&model), "the scale never changes what is drawn");

    assert_eq!(chosen.choice(views::chart::PLAYBACK), views::chart::RECENT, "the old chart followed playback in a recent window");
    assert_eq!((stepping.trailing)(&chosen), Some(21 * 24), "of 21 days by default");
    assert_eq!(model.spec().span, widget_time_chart::Span::Trailing { hours: 21 * 24 });
    let grown = view
        .options([
            ("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR")))),
            (views::chart::PLAYBACK.to_owned(), OptionValue::Choice(Arc::from(views::chart::GROW))),
        ])
        .unwrap();
    assert_eq!((stepping.trailing)(&grown), None, "Grow to now reads every hour");
    assert_eq!((stepping.project)(&grown, &slice_full, &beside, 10).unwrap().spec().span, widget_time_chart::Span::All);
    let longer = view
        .options([
            ("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR")))),
            (views::chart::days(0).name.to_owned(), OptionValue::Count(Some(90))),
        ])
        .unwrap();
    assert_eq!((stepping.trailing)(&longer), Some(90 * 24), "the window length is the user's");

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
