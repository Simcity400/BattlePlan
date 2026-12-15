use std::collections::BTreeMap;
use std::sync::Arc;

use dataset_fixtures::{Dark, Held};
use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, PowerBalance, PowerBalanceRange, TokenOf};
use dataset::level::LEVELS;
use dataset::stream::Reading;
use dataset::stream_out::SeriesOut;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Names, Registration, State};
use native_politics::balance_of_power_view;
use native_politics::power_balance::{ABSENT, DATASET, LEFT, MAX, MIN, POWER_BALANCE, RANGES, RIGHT, UNNAMED_PART, part_of};
use replay_data::rows::{PowerBalanceMemberRow, PowerBalanceRow, TableId, TagHolderRow, TagNameRow};
use timeline::Span;
use views::{Beside, OptionValue, Program, Side, Slice, View, Window};
use widget_data::model::{Cell, Column, Paint, RowKey, Table};
use widget_data::{Fixed, Reason, TextValue, Value};
use widget_models::time_chart::{Answer, Form};


struct BalanceDefs;

impl DefinitionSource for BalanceDefs {
    fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
    fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
    fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
    fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
    fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
    fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
    fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
    fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }
    fn power_balance(&self, token: &str) -> Result<Option<PowerBalance>, String> {
        Ok((token == "krr_council_bop").then(|| PowerBalance {
            left: Some("krr_left_guild".to_owned()),
            right: Some("krr_right_crown".to_owned()),
            ranges: vec![
                PowerBalanceRange { id: "krr_range_left".to_owned(), min: -120_000, max: -10_000 },
                PowerBalanceRange { id: "krr_range_mid".to_owned(), min: -10_000, max: 10_000 },
                PowerBalanceRange { id: "krr_range_right".to_owned(), min: 10_000, max: 100_000 },
            ],
        }))
    }
    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"balance-defs/v1");
    }
}

fn names() -> Names {
    let mut names = Names::default();
    names.insert("krr_council_bop", "Korr Council Balance");
    names.insert("mnn_guild_bop", "Menn Guild Balance");
    names.insert("krr_left_guild", "Guild Assembly");
    names.insert("krr_right_crown", "Crown Directorate");
    names.insert("krr_range_left", "Guild Ascendant");
    names.insert("krr_range_mid", "Even Hold");
    names.insert("krr_range_right", "Crown Ascendant");
    names
}

fn synthetic_campaign() -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        let tag_names = vec![
            TagNameRow { number: 0, tag: b"KRR".to_vec() },
            TagNameRow { number: 1, tag: b"MNN".to_vec() },
            TagNameRow { number: 2, tag: b"PQQ".to_vec() },
            TagNameRow { number: 3, tag: b"QRR".to_vec() },
        ];
        snapshot(synthetic, TableId::TagNames, &tag_names);
        if hour != 18 {
            let slot0 = if hour >= 30 { holder("QRR", 3, 0, 200) } else { holder("KRR", 0, 0, 100) };
            let holders: Vec<TagHolderRow> = vec![slot0, holder("MNN", 1, 1, 101), holder("PQQ", 2, 2, 102)];
            snapshot(synthetic, TableId::TagHolders, &holders);
        }
        let id0 = if hour >= 30 { 200 } else { 100 };
        if hour != 15 {
            let mut balances = vec![
                PowerBalanceRow { ordinal: 0, value_raw: -25_000 + i64::from(hour) * 2_000, balance: b"krr_council_bop".to_vec(), ..Default::default() },
                PowerBalanceRow { ordinal: 1, value_raw: 75_000, balance: b"krr_council_bop".to_vec(), ..Default::default() },
                PowerBalanceRow { ordinal: 2, value_raw: -60_000, balance: if hour == 10 { Vec::new() } else { b"vxx_mod_bop".to_vec() }, ..Default::default() },
                PowerBalanceRow { ordinal: 3, value_raw: 10_000, balance: b"mnn_guild_bop".to_vec(), ..Default::default() },
            ];
            if hour == 11 {
                balances.retain(|row| row.ordinal != 2);
            }
            snapshot(synthetic, TableId::PowerBalances, &balances);
        }
        if hour != 16 {
            let mut members = vec![
                PowerBalanceMemberRow { record: 0, ordinal: 0, country: id0, ..Default::default() },
                PowerBalanceMemberRow { record: 1, ordinal: 0, country: id0, ..Default::default() },
                PowerBalanceMemberRow { record: 3, ordinal: 0, country: 999, ..Default::default() },
            ];
            if !(25..=27).contains(&hour) {
                members.push(PowerBalanceMemberRow { record: 2, ordinal: 0, country: 101, ..Default::default() });
            }
            snapshot(synthetic, TableId::PowerBalanceMembers, &members);
        }
    });
    Campaign {
        facts: Facts { names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(BalanceDefs))), ..Facts::default() },
        recording,
        stretches: vec![(0, 0, 19), (0, 23, 40)],
        span: Span::new(0, 40).unwrap(),
        witnessed: BTreeMap::new(),
    }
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
    for (key, name, paint) in [("KRR#0", "Korr Republic", 0), ("PQQ#2", "Peqq Freeholds", 2)] {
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
fn politics_power_balance_joins_members_picks_earliest_record_and_handles_missing_refusal_gap_and_rekey() {
    let campaign = synthetic_campaign();
    let reg = Registration::Chain(&DATASET);
    let instance = POWER_BALANCE.instance(POWER_BALANCE.defaults());
    let states = dataset_fixtures::states(&campaign, reg, &instance);
    let series = dataset_fixtures::series(&campaign, reg, &instance);
    let key = views::series::part_key;

    let council = part_of(b"krr_council_bop");
    let mod_bop = part_of(b"vxx_mod_bop");
    let guild = part_of(b"mnn_guild_bop");

    assert_eq!(series.at(0, key(0, council)), Held::Value(-25_000));
    assert_eq!(series.at(0, key(1, mod_bop)), Held::Value(-60_000));
    assert_eq!(series.at(0, key(2, council)), Held::Absent);
    assert!(!series.keys(0).contains_key(&key(9, guild)));

    let s0 = &states[&0];
    assert_eq!(s0.missing, None);
    let name_col = s0.table.column(dataset::NAME.key).unwrap();
    let left_col = s0.table.column(LEFT.key).unwrap();
    let right_col = s0.table.column(RIGHT.key).unwrap();
    let min_col = s0.table.column(MIN.key).unwrap();
    let max_col = s0.table.column(MAX.key).unwrap();
    let ranges_col = s0.table.column(RANGES.key).unwrap();
    let council_row = s0.table.position(&RowKey::new(format!("#{council}"))).unwrap();
    assert_eq!(s0.table.cell(council_row, name_col), &Cell::Text(known("Korr Council Balance")));
    assert_eq!(s0.table.cell(council_row, left_col), &Cell::Text(known("Guild Assembly")));
    assert_eq!(s0.table.cell(council_row, right_col), &Cell::Text(known("Crown Directorate")));
    assert_eq!(s0.table.cell(council_row, min_col), &Cell::Value(Value::known(Fixed::from_i64(-120_000, 5).unwrap())));
    assert_eq!(s0.table.cell(council_row, max_col), &Cell::Value(Value::known(Fixed::from_i64(100_000, 5).unwrap())));
    assert!(matches!(s0.table.cell(council_row, ranges_col), Cell::Text(TextValue::Known(t)) if t.as_str().contains("Crown Ascendant")));
    let mod_row = s0.table.position(&RowKey::new(format!("#{mod_bop}"))).unwrap();
    assert_eq!(s0.table.cell(mod_row, name_col), &Cell::Text(known("vxx_mod_bop")));
    assert!(matches!(s0.table.cell(mod_row, left_col), Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("not in the recording's game content")));

    assert!(matches!(series.at(10, key(1, UNNAMED_PART)), Held::Missing(why) if why.contains("name was not recorded")));
    assert!(matches!(series.at(11, key(1, UNNAMED_PART)), Held::Missing(why) if why.contains("balance of power was not recorded")));

    assert!(matches!(series.dark(15), Some(Dark::Blind(why)) if why.ends_with("at this hour")));
    assert!(states[&15].missing.as_deref().is_some_and(|why| why.ends_with("at this hour")));
    assert!(states[&15].table.rows().is_empty());

    assert!(matches!(series.dark(16), Some(Dark::Blind(why)) if why.ends_with("at this hour")));
    assert!(states[&16].missing.as_deref().is_some_and(|why| why.ends_with("at this hour")));

    assert!(matches!(series.dark(18), Some(Dark::Blind(_))));
    assert!(matches!(series.dark(21), Some(Dark::Gap(_))));
    assert!(states[&21].missing.is_some());
    assert!(states[&21].table.rows().is_empty());

    assert_eq!(series.at(26, key(1, mod_bop)), Held::Absent);
    assert_eq!(series.at(35, key(0, council)), Held::Value(45_000));
}

#[test]
fn balance_of_power_view_shows_signed_balance_named_from_content_empty_for_country_without_balance_and_steps() {
    let view: &View = &balance_of_power_view::DEFAULT;
    assert_eq!((view.kind, view.view, view.title, view.group, view.label), ("balance-of-power", "default", "Balance Of Power", "Politics", "Lines"));
    let Program::TimeChart(stepping) = view.program else { panic!("balance of power is a time chart") };

    let council = part_of(b"krr_council_bop");

    let mut out = SeriesOut::new(ABSENT);
    let hours: Vec<(i32, Vec<u8>)> = (0..=10)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            let key = views::series::part_key;
            out.set(key(0, council), Reading::Value(-30_000 + i64::from(hour) * 5_000));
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

    let mut labels_table = Table::new(POWER_BALANCE.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    labels_table
        .push(
            RowKey::new(format!("#{council}")),
            vec![
                Cell::Text(known("Korr Council Balance")),
                Cell::Empty,
                Cell::Empty,
                Cell::Text(known("krr_council_bop")),
                Cell::Text(known("Guild Assembly")),
                Cell::Text(known("Crown Directorate")),
                Cell::Value(Value::known(Fixed::from_i64(-120_000, 5).unwrap())),
                Cell::Value(Value::known(Fixed::from_i64(100_000, 5).unwrap())),
                Cell::Text(known("-120000..-10000=Guild Ascendant\n-10000..10000=Even Hold\n10000..100000=Crown Ascendant")),
            ],
        )
        .unwrap();
    let balance_labels = Arc::new(State::new(labels_table));

    let sides = [Side::Read(Arc::new(dataset::testing::holders_of(&country_labels(), 0))), Side::Read(balance_labels)];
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

    let no_balance = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("PQQ"))))]).unwrap();
    let empty_model = (stepping.project)(&no_balance, &slice_full, &beside, 10).unwrap();
    assert_eq!(empty_model.keys().count(), 0);

    let chosen = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR"))))]).unwrap();
    let model = (stepping.project)(&chosen, &slice_full, &beside, 10).unwrap();
    assert_eq!(model.spec().form, Form::Lines);
    assert_eq!(model.spec().axis.min, Some(Fixed::from_i64(-120_000, 5).unwrap()));
    assert_eq!(model.spec().axis.max, Some(Fixed::from_i64(100_000, 5).unwrap()));
    assert_eq!(&*model.spec().measure, "Guild Assembly \u{2194} Crown Directorate \u{b7} Crown Ascendant");
    assert_eq!(model.spec().bands.len(), 3, "every authored range is a range band");
    assert_eq!(model.spec().bands[0].label.as_deref(), Some("Guild Ascendant"));
    assert_eq!(model.spec().bands[1].label.as_deref(), Some("Even Hold"));
    assert_eq!(model.spec().bands[2].label.as_deref(), Some("Crown Ascendant"));
    assert_eq!(model.spec().thresholds.len(), 5, "interior thresholds (-0.1, 0, 0.1) plus left/right side labels");
    assert!(model.spec().thresholds.iter().any(|t| t.label.as_deref() == Some("Guild Assembly")));
    assert!(model.spec().thresholds.iter().any(|t| t.label.as_deref() == Some("Crown Directorate")));
    assert_eq!(model.name(&RowKey::new(line(0, council))).and_then(TextValue::text).map(|t| t.as_str()), Some("Korr Council Balance"));
    assert_eq!(
        match model.answer(&RowKey::new(line(0, council)), 0) {
            Some(Answer::At { value, .. }) => value.measured(),
            other => panic!("expected reading: {other:?}"),
        },
        Some(Fixed::new(-30_000, 5).unwrap())
    );
    assert_eq!(
        match model.answer(&RowKey::new(line(0, council)), 10) {
            Some(Answer::At { value, .. }) => value.measured(),
            other => panic!("expected reading: {other:?}"),
        },
        Some(Fixed::new(20_000, 5).unwrap())
    );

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

    let mut missing_table = Table::new(POWER_BALANCE.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    missing_table
        .push(
            RowKey::new(format!("#{council}")),
            vec![
                Cell::Text(known("Korr Council Balance")),
                Cell::Empty,
                Cell::Empty,
                Cell::Text(known("krr_council_bop")),
                Cell::Text(TextValue::NotRecorded(dataset::rows::reason("Balance definitions not recorded"))),
                Cell::Text(TextValue::NotRecorded(dataset::rows::reason("Balance definitions not recorded"))),
                Cell::Empty,
                Cell::Empty,
                Cell::Text(TextValue::NotRecorded(dataset::rows::reason("Balance definitions not recorded"))),
            ],
        )
        .unwrap();
    let missing_sides = [Side::Read(Arc::new(dataset::testing::holders_of(&country_labels(), 0))), Side::Read(Arc::new(State::new(missing_table)))];
    let missing_beside = Beside::new(view.beside(), &missing_sides);
    let missing_model = (stepping.project)(&chosen, &slice_full, &missing_beside, 10).unwrap();
    assert_eq!(missing_model.spec().bands.len(), 0);
    assert!(missing_model.marker_gap_spans().is_empty(), "unrecorded balance ranges are not a gap in the recording, so the marker lane draws none");
}

struct Scripted(Names);

impl dataset::NameSource for Scripted {
    fn lookup(&self, key: &str) -> Result<Option<String>, String> {
        match key {
            "krr_left_guild" => Err("localisation krr_left_guild holds the scripted expression \"[KRR.GetLeader]\"".to_owned()),
            _ => self.0.get(key),
        }
    }

    fn scripted(&self, key: &str, _: &[(&str, dataset::Arg<'_>)]) -> Option<String> {
        (key == "krr_left_guild").then(|| "Trust in [KRR.GetLeader]".to_owned())
    }

    fn digest(&self, _: &mut Hasher) {}
}

struct Leaders;

impl dataset::ScriptedSource for Leaders {
    fn expand(&self, scope: dataset::Scope<'_>, hour: i32, key: &str, text: &str) -> Result<String, String> {
        match scope {
            dataset::Scope::Tag("KRR") => Ok(text.replace("[KRR.GetLeader]", if hour < 10 { "Vessa Korr" } else { "Arn Korr" })),
            _ => Err(format!("localisation {key}: {scope:?} holds no balance here")),
        }
    }
}

#[test]
fn a_scripted_balance_side_is_evaluated_for_the_balance_holder_at_each_hour() {
    let mut campaign = synthetic_campaign();
    campaign.facts.names = Arc::new(Names::with_source(Arc::new(Scripted(names()))));
    campaign.facts.scripted = Arc::new(dataset::Scripted::with_source(Arc::new(Leaders)));
    let states = dataset_fixtures::states(&campaign, Registration::Chain(&DATASET), &POWER_BALANCE.instance(POWER_BALANCE.defaults()));
    let left = |hour: i32| {
        let state = &states[&hour];
        let row = state.table.position(&RowKey::new(format!("#{}", part_of(b"krr_council_bop")))).unwrap();
        state.table.cell(row, state.table.column(LEFT.key).unwrap()).clone()
    };
    assert_eq!(left(0), Cell::Text(known("Trust in Vessa Korr")));
    assert_eq!(left(12), Cell::Text(known("Trust in Arn Korr")), "the side is evaluated again as the hour moves");
}
