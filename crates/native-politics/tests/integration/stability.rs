use std::collections::BTreeMap;
use std::sync::Arc;

use dataset_fixtures::{Dark, Held};
use dataset::level::LEVELS;
use dataset::stream::{Decoder, Reading};
use dataset::stream_out::{HistoryOut, SeriesOut};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Registration, State};
use native_politics::stability::{ABSENT, DATASET, STABILITY, STABILITY_PART, WAR_SUPPORT_PART};
use native_politics::{focus, ideas, stability_markers, stability_view};
use replay_data::rows::{CountryStabilityRow, Recorded, TableId, TagHolderRow, TagNameRow};
use timeline::Span;
use views::{Beside, OptionValue, Program, Read, Side, Slice, View, Window, WindowSide};
use widget_data::model::{Cell, Column, Paint, RowKey, Table};
use widget_data::{Fixed, Reason, Text, TextValue, Value};
use widget_models::time_chart::{Answer, Role};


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

const LAW_KEPT: u64 = 11;
const LAW_NEW: u64 = 12;
const ADVISOR: u64 = 13;
const SPIRIT: u64 = 14;
const FACTION: u64 = 77;

fn runs(each: impl Fn(i32) -> Vec<(u64, u64, i64)>) -> Vec<(i32, views::Gain)> {
    let mut out = HistoryOut::new();
    let mut decoder = Decoder::default();
    let mut before: Vec<(u64, u64, i64)> = Vec::new();
    (0..=10)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            let now = each(hour);
            for (key, ..) in before.iter().filter(|held| !now.contains(held)) {
                out.absent(*key);
            }
            for held in &now {
                out.present(held.0, held.1, held.2, hour > 0 && !before.contains(held));
            }
            before = now;
            let mut bytes = Vec::new();
            if hour == 0 {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, views::Gain::History { hour, records: decoder.hour(hour, &bytes).unwrap() })
        })
        .collect()
}

fn idea_runs(hour: i32) -> Vec<(u64, u64, i64)> {
    let mut held = vec![(LAW_KEPT, 0, 0)];
    if hour >= 3 {
        held.push((LAW_NEW, 0, 0));
    }
    if hour >= 4 {
        held.push((SPIRIT, 0, 0));
    }
    if hour >= 5 {
        held.push((ADVISOR, 0, 8));
    }
    if hour >= 6 {
        held.push((LAW_NEW, 1, 0));
    }
    held.into_iter().map(|(idea, slot, id)| ((slot << 32) | idea, slot, id)).collect()
}

fn faction_runs(hour: i32) -> Vec<(u64, u64, i64)> {
    let mut held = Vec::new();
    if (7..9).contains(&hour) {
        held.push((0, FACTION, 1));
    }
    if hour >= 8 {
        held.push((1, FACTION, if hour >= 9 { 1 } else { 0 }));
    }
    held
}

fn text(t: &str) -> Cell {
    Cell::Text(TextValue::Known(Text::new(t).unwrap()))
}

fn number(n: i64) -> Cell {
    Cell::Value(Value::known(Fixed::from(n)))
}

fn idea_names() -> Arc<State> {
    let mut t = Table::new(ideas::NAMES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    for (idea, name, kind) in [(LAW_KEPT, "Free Trade", ideas::LAW), (LAW_NEW, "War Economy", ideas::LAW), (ADVISOR, "Kestrel Vance", ideas::ADVISOR), (SPIRIT, "Rain Spirit", ideas::SPIRIT)] {
        let mut cells = vec![Cell::Empty; ideas::NAMES.columns.len()];
        cells[ideas::NAME_AT] = text(name);
        cells[ideas::KIND_AT] = text(kind);
        t.push(RowKey::new(format!("#{idea}")), cells).unwrap();
    }
    Arc::new(State::new(t))
}

fn focuses() -> Arc<State> {
    let mut t = Table::new(focus::FOCUS.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let row = |name: &str, completed: Cell, listed: Cell| {
        let mut cells = vec![Cell::Empty; focus::FOCUS.columns.len()];
        cells[focus::NAME_AT] = text(name);
        cells[focus::COMPLETED_AT] = completed;
        cells[focus::LISTED_AT] = listed;
        cells
    };
    t.push(RowKey::from("KRR#0/current"), row("Navy Reform", Cell::Empty, number(2))).unwrap();
    t.push(RowKey::from("KRR#0/done/0"), row("Army Reform", number(2), Cell::Empty)).unwrap();
    t.push(RowKey::from("KRR#0/done/1"), row("Old Reform", Cell::Value(Value::NotRecorded(Reason::new(focus::UNDATED).unwrap())), Cell::Empty)).unwrap();
    Arc::new(State::new(t))
}

fn faction_names() -> Arc<State> {
    let columns = &dataset::factions::FACTION_NAMES.columns;
    let mut t = Table::new(columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let key = format!("faction#{FACTION}");
    t.push(RowKey::new(key.clone()), vec![text("Axis of Korr"), text(&key), Cell::Empty]).unwrap();
    t.push(RowKey::new(format!("{key}/at/0")), vec![text("Korr Pact"), text(&key), number(7)]).unwrap();
    t.push(RowKey::new(format!("{key}/at/1")), vec![text("Axis of Korr"), text(&key), number(9)]).unwrap();
    Arc::new(State::new(t))
}

const MARKER_TABLES: [Read; 4] = [views::series::HOLDERS, stability_markers::READS[2], stability_markers::READS[3], stability_markers::READS[4]];
const MARKER_WINDOWS: [Read; 2] = [stability_markers::READS[0], stability_markers::READS[1]];

fn marker_sides() -> Vec<Side> {
    vec![Side::Read(Arc::new(dataset::testing::holders_of(&country_labels(), 0))), Side::Read(idea_names()), Side::Read(focuses()), Side::Read(faction_names())]
}

fn marker_windows(read: i32, through: i32) -> Vec<WindowSide> {
    let history = |gains: Vec<(i32, views::Gain)>| WindowSide::Read(Slice { window: Window::new(views::Base::History { from: 0 }, 0, read, gains.into_iter().filter(|(at, _)| *at <= through).collect()), through });
    vec![history(runs(idea_runs)), history(runs(faction_runs))]
}

fn marked(model: &widget_models::time_chart::TimeChartModel) -> Vec<(i32, String, Option<String>)> {
    let words = |cell: &Cell| cell.text().and_then(TextValue::text).map(|t| t.as_str().to_owned());
    let mut out: Vec<(i32, String, Option<String>)> = model.markers.rows().map(|row| (i32::try_from(row.cells[0].int().unwrap()).unwrap(), words(&row.cells[1]).unwrap_or_default(), words(&row.cells[2]))).collect();
    out.sort();
    out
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
    let read = dataset_fixtures::series(&campaign, reg, &instance);
    let key = views::series::part_key;

    assert_eq!(read.at(0, key(0, STABILITY_PART)), Held::Value(50_000));
    assert_eq!(read.at(0, key(0, WAR_SUPPORT_PART)), Held::Value(35_000));
    assert!(!read.keys(0).contains_key(&key(9, STABILITY_PART)));
    assert!(!read.keys(0).contains_key(&key(9, WAR_SUPPORT_PART)));

    assert!(matches!(read.at(5, key(0, STABILITY_PART)), Held::Missing(why) if why.contains("Stability")));
    assert_eq!(read.at(5, key(0, WAR_SUPPORT_PART)), Held::Value(36_250));

    assert_eq!(read.at(8, key(0, STABILITY_PART)), Held::Value(54_000));
    assert!(matches!(read.at(8, key(0, WAR_SUPPORT_PART)), Held::Missing(why) if why.contains("War support")));

    assert!(matches!(read.dark(16), Some(Dark::Blind(why)) if why.ends_with("at this hour")));
    assert!(matches!(read.dark(18), Some(Dark::Blind(_))));
    assert!(matches!(read.dark(21), Some(Dark::Gap(_))));

    assert_eq!(read.at(26, key(1, STABILITY_PART)), Held::Absent);
    assert_eq!(read.at(26, key(1, WAR_SUPPORT_PART)), Held::Absent);

    assert_eq!(read.at(35, key(0, STABILITY_PART)), Held::Value(67_500));
    assert_eq!(read.at(35, key(0, WAR_SUPPORT_PART)), Held::Value(43_750));
}

#[test]
fn stability_view_shows_chosen_countrys_stability_and_war_support_in_percent_and_steps() {
    let view: &View = &stability_view::DEFAULT;
    assert_eq!((view.kind, view.view, view.title, view.group, view.label), ("stability", "default", "Stability & War Support", "Politics", "Lines"));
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
    assert_eq!(model.name(&RowKey::new(line(0, WAR_SUPPORT_PART))).and_then(TextValue::text).map(|t| t.as_str()), Some("War Support"));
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
        Some(Answer::Listed { value: widget_data::Value::NotRecorded(why), .. }) if why.as_str().contains("Stability")
    ));

    assert_eq!(model.spec().point, Some(widget_data::drill::Sibling::new("factors", &[])), "a point on one country's chart opens what made up its stability and war support at that hour");
    let axis = &model.spec().axis;
    assert_eq!((axis.min.map(Fixed::approx_f64), axis.max.map(Fixed::approx_f64)), (Some(0.0), Some(100.0)), "stability and war support run 0 to 100%");
    let compared = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KRR"), Arc::from("MNN")]))]).unwrap();
    let comparison = (stepping.project)(&compared, &slice_full, &beside, 10).unwrap();
    let drawn: Vec<(String, Option<String>, Role, Paint)> = comparison.keys().map(|k| (k.as_str().to_owned(), comparison.name(k).and_then(TextValue::text).map(|t| t.as_str().to_owned()), comparison.role(k), comparison.paint(k))).collect();
    assert_eq!(
        drawn,
        [
            ("KRR~part0".to_owned(), Some("Korr Republic · Stability".to_owned()), Role::Primary, Paint::Series(0)),
            ("KRR~part1".to_owned(), Some("Korr Republic · War Support".to_owned()), Role::Comparison, Paint::Series(0)),
            ("MNN~part0".to_owned(), Some("Menn Directorate · Stability".to_owned()), Role::Primary, Paint::Series(1)),
            ("MNN~part1".to_owned(), Some("Menn Directorate · War Support".to_owned()), Role::Comparison, Paint::Series(1)),
        ],
        "chosen countries are compared, each with stability and war support in its own colour, war support drawn as its comparison"
    );
    assert_eq!(comparison.spec().point, None, "a comparison has no one country to open");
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
    let lines = |model: &widget_models::time_chart::TimeChartModel| model.keys().map(|k| k.as_str().to_owned()).collect::<Vec<String>>();
    assert_eq!(lines(&switched(true, false, "fixed")), [line(0, STABILITY_PART)], "War support switched off leaves stability alone");
    assert_eq!(lines(&switched(false, true, "fixed")), [line(0, WAR_SUPPORT_PART)], "Stability switched off leaves war support alone");
    let neither = switched(false, false, "fixed");
    assert!(lines(&neither).is_empty());
    assert_eq!(neither.spec().empty.as_ref().map(|e| e.label()), Some(stability_view::BOTH_OFF), "with both lines off the chart says so, as the old one did");
    let zoomed = switched(true, true, "zoom");
    assert_eq!((zoomed.spec().axis.min, zoomed.spec().axis.max), (None, None), "Zoom fits the axis to the data");
    assert_eq!(lines(&zoomed), lines(&model), "the scale never changes what is drawn");

    assert_eq!(chosen.choice(views::chart::WINDOW.name), views::chart::START, "a new chart grows from the campaign start");
    assert_eq!((stepping.trailing)(&chosen), None);
    assert_eq!(model.spec().span, widget_models::time_chart::Span::All);
    let windowed = view
        .options([
            ("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR")))),
            (views::chart::WINDOW.name.to_owned(), OptionValue::Choice(Arc::from(views::chart::QUARTER))),
        ])
        .unwrap();
    assert_eq!((stepping.trailing)(&windowed), Some(92 * 24), "Last 3 Months reads its own hours");
    assert_eq!((stepping.project)(&windowed, &slice_full, &beside, 10).unwrap().spec().span, widget_models::time_chart::Span::Trailing { hours: 92 * 24 });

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

    let tables = marker_sides();
    let windows = marker_windows(10, 10);
    let marked_beside = Beside::with_windows(&MARKER_TABLES, &tables, &MARKER_WINDOWS, &windows);
    let with_markers = (stepping.project)(&chosen, &slice_full, &marked_beside, 10).unwrap();
    let known = |hour: i32, title: &str, detail: &str| (hour, title.to_owned(), Some(detail.to_owned()));
    assert_eq!(
        marked(&with_markers),
        [
            known(2, "Focus: Army Reform", stability_markers::FOCUS_COMPLETED),
            known(3, "Law: War Economy", stability_markers::LAW_ADOPTED),
            known(5, "Advisor: Kestrel Vance", stability_markers::ADVISOR_APPOINTED),
            known(7, "Founded Korr Pact", stability_markers::FACTION_FOUNDED),
            known(9, "Left Korr Pact", stability_markers::FACTION_LEFT),
        ],
        "the chosen country's own focus, law, advisor and faction founding and leaving, each at its dated hour and named as the faction was named then: a law held from the first hour, a national spirit, an undated focus and the other country's events are not marked"
    );
    assert!(with_markers.marker_gap_spans().is_empty(), "every marker source is read at every hour");
    assert_eq!(*(stepping.project)(&chosen, &slice_full, &beside, 10).unwrap(), *model, "a recording that offers no marker reads draws the chart as before");

    let other = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("MNN"))))]).unwrap();
    assert_eq!(
        marked(&(stepping.project)(&other, &slice_full, &marked_beside, 10).unwrap()),
        [
            known(6, "Law: War Economy", stability_markers::LAW_ADOPTED),
            known(8, "Joined Korr Pact", stability_markers::FACTION_JOINED),
        ],
        "a member that joins, then leads, an existing faction joined it, and its leadership is not a founding"
    );
    assert!(marked(&(stepping.project)(&compared, &slice_full, &marked_beside, 10).unwrap()).is_empty(), "two countries compared carry no markers");
    assert_eq!(stability_markers::REFUSED, [stability_markers::ENEMY_CAPITULATION, stability_markers::WARS]);

    let unread = [Side::Read(Arc::new(dataset::testing::holders_of(&country_labels(), 0))), Side::Without(Arc::from("Ideas are not known at this hour")), Side::Without(Arc::from("Focus is not known at this hour")), Side::Without(Arc::from("Factions are not known at this hour"))];
    let blind = (stepping.project)(&chosen, &slice_full, &Beside::with_windows(&MARKER_TABLES, &unread, &MARKER_WINDOWS, &windows), 10).unwrap();
    assert_eq!(
        marked(&blind),
        [(7, String::new(), Some(stability_markers::FACTION_FOUNDED.to_owned())), (9, String::new(), Some(stability_markers::FACTION_LEFT.to_owned()))],
        "an idea whose names are not read cannot be told a law or an advisor, and a faction whose names are not read is not named"
    );
    assert_eq!(blind.marker_gap_spans().iter().map(|g| (g.first, g.last)).collect::<Vec<_>>(), [(0, None)], "an unread name or focus list leaves the whole lane a gap");

    let mut read_nine = dataset::chart_read::read(&mut source, None, 0, 9, 0).unwrap();
    let nine_gains: Vec<(i32, views::Gain)> = std::mem::take(&mut read_nine.gains)
        .into_iter()
        .map(|g| {
            let at = match &g {
                dataset::chart_read::Gain::Hour { hour, .. } => *hour,
                dataset::chart_read::Gain::Closed { bucket } => i32::try_from(*bucket + 1).unwrap_or(i32::MAX),
            };
            (at, views::Gain::Series(g))
        })
        .collect();
    let mut nine_edge = read_nine.edge.clone();
    let nine = Window::new(views::Base::Series(Box::new(read_nine)), 0, 9, nine_gains);
    let at_nine = marker_windows(9, 9);
    let mut marked_step = (stepping.project)(&chosen, &Slice { window: Arc::clone(&nine), through: 9 }, &Beside::with_windows(&MARKER_TABLES, &tables, &MARKER_WINDOWS, &at_nine), 9).unwrap();
    let ten: Vec<(i32, views::Gain)> = nine_edge
        .append(&mut source, 10)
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
    assert!(nine.extend(10, ten.clone()));
    let extended = marker_windows(9, 10);
    (stepping.step)(&chosen, &Slice { window: Arc::clone(&nine), through: 10 }, &Beside::with_windows(&MARKER_TABLES, &tables, &MARKER_WINDOWS, &extended), &mut marked_step, &ten, 10).unwrap();
    assert_eq!(*marked_step, *with_markers, "an hour no marker source changes for the chosen country steps to the projection");

    let mut read_six = dataset::chart_read::read(&mut source, None, 0, 6, 0).unwrap();
    let six_gains = std::mem::take(&mut read_six.gains).into_iter().map(|g| (match &g {
        dataset::chart_read::Gain::Hour { hour, .. } => *hour,
        dataset::chart_read::Gain::Closed { bucket } => i32::try_from(*bucket + 1).unwrap_or(i32::MAX),
    }, views::Gain::Series(g))).collect();
    let six = Window::new(views::Base::Series(Box::new(read_six)), 0, 6, six_gains);
    let mut early_marked = (stepping.project)(&chosen, &Slice { window: Arc::clone(&six), through: 6 }, &Beside::with_windows(&MARKER_TABLES, &tables, &MARKER_WINDOWS, &marker_windows(6, 6)), 6).unwrap();
    assert!(
        (stepping.step)(&chosen, &Slice { window: six, through: 10 }, &Beside::with_windows(&MARKER_TABLES, &tables, &MARKER_WINDOWS, &marker_windows(6, 10)), &mut early_marked, &ten, 10).is_err(),
        "a faction run of the chosen country opening between the hours sends the chart back to be projected again"
    );
}

#[test]
fn stability_factors_group_each_measures_parts_under_its_total_largest_effect_first() {
    use native_politics::stability_parts::{self, STABILITY_PARTS};
    use widget_models::bars::col;

    let view: &View = &stability_view::FACTORS;
    let Program::Stamped(views::Stamped::Bars(program)) = view.program else { panic!("stability/factors is a per-hour bars view") };
    let mut table = Table::new(STABILITY_PARTS.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let effect = |raw: i128| Cell::Value(Value::known(Fixed::new(raw, 4).unwrap()));
    let parts = [
        ("0/0/term:base", "Base value", 1, effect(4_330)),
        ("0/0/line:party", "Party popularity", 0, effect(928)),
        ("0/0/total", "Total", stability_parts::TOTAL, effect(5_258)),
        ("0/1/term:base", "Base value", 1, effect(10_000)),
        ("0/1/line:tension", "World tension", 0, effect(2_762)),
        ("0/1/clamp", "Range Limit", 3, effect(-3_262)),
        ("0/1/total", "Total", stability_parts::TOTAL, effect(10_000)),
        ("1/0/total", "Total", stability_parts::TOTAL, Cell::Value(Value::NotRecorded(Reason::label(stability_parts::UNRECORDED).unwrap()))),
    ];
    for (key, name, kind, value) in parts {
        let measure = if key.as_bytes()[2] == b'0' { 0 } else { 1 };
        let whole = |n: i64| Cell::Value(Value::known(Fixed::integer(i128::from(n))));
        table.push(RowKey::from(key), vec![text(name), whole(measure), whole(kind), text(key), value]).unwrap();
    }
    let state = State::new(table);
    let sides = [Side::Read(country_labels())];
    let beside = Beside::new(view.beside(), &sides);
    let of = |tag: &str| program(&view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from(tag))))]).unwrap(), &state, &state.population, &beside, 0).unwrap();

    let model = of("KRR");
    let name = model.rows.column(col::NAME).unwrap();
    let rows: Vec<(&str, Option<&str>)> = model.rows.rows().iter().enumerate().map(|(at, row)| (row.key.as_str(), model.rows.cell(at, name).text().and_then(TextValue::text).map(|t| t.as_str()))).collect();
    assert_eq!(
        rows,
        [
            ("Stability", Some("Stability \u{b7} 52.58%")),
            ("0/0/term:base", Some("Base value")),
            ("0/0/line:party", Some("Party popularity")),
            ("War Support", Some("War Support \u{b7} 100%")),
            ("0/1/term:base", Some("Base value")),
            ("0/1/clamp", Some("Range Limit")),
            ("0/1/line:tension", Some("World tension")),
        ],
        "each measure is headed by its total, then its factors, the largest effect either way first"
    );
    let clamp = model.rows.cell(5, model.rows.column(col::VALUE).unwrap()).value().and_then(Value::measured);
    assert_eq!(clamp, Some(Fixed::new(-3_262, 4).unwrap()), "an effect keeps its sign");

    let unread = of("MNN");
    let keys: Vec<&str> = unread.rows.rows().iter().map(|row| row.key.as_str()).collect();
    assert_eq!(keys, ["Stability", "1/0/total"], "a measure whose factors were not recorded keeps one row that says so");
    assert!(matches!(unread.rows.cell(1, unread.rows.column(col::VALUE).unwrap()).value(), Some(Value::NotRecorded(why)) if why.as_str() == stability_parts::UNRECORDED));
}
