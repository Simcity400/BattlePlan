use std::collections::BTreeMap;
use std::sync::Arc;

use dataset_fixtures::{Dark, Held};
use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, Ideology, LeaderTrait, Operation, TokenOf};
use dataset::level::LEVELS;
use dataset::stream::Reading;
use dataset::stream_out::SeriesOut;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Names, Registration, State};
use native_politics::parties::{ABSENT, DATASET, PARTIES, UNNAMED_PART, fallback_part, ordered_part};
use native_politics::ruling_party_view;
use replay_data::rows::{PoliticalPartyRow, TableId, TagHolderRow, TagNameRow};
use timeline::Span;
use views::{Beside, OptionValue, Program, Side, Slice, View, Window};
use widget_data::model::{Cell, Column, Paint, RowKey, Table};
use widget_data::{Fixed, Reason, TextValue};
use widget_models::time_chart::{Answer, Form};


struct PartyDefs;

impl PartyDefs {
    fn group(token: &str) -> Option<Ideology> {
        match token {
            "kral_party" => Some(Ideology { name_key: "kral_party".to_owned(), color: Ok([200, 40, 50]), order: 0 }),
            "velor_party" => Some(Ideology { name_key: "velor_party".to_owned(), color: Ok([40, 90, 210]), order: 1 }),
            "sorn_party" => Some(Ideology { name_key: "sorn_party".to_owned(), color: Err("color was not recorded".to_owned()), order: 2 }),
            _ => None,
        }
    }
}

impl DefinitionSource for PartyDefs {
    fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
    fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
    fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
    fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
    fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
    fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
    fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
    fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }
    fn ideology(&self, token: &str) -> Result<Option<Ideology>, String> {
        Ok(Self::group(token))
    }
    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"party-defs/v1");
    }
}

fn names() -> Names {
    let mut names = Names::default();
    names.insert("velor_party", "Velor Coalition");
    names.insert("kral_party", "Kral Front");
    names.insert("sorn_party", "Sorn Union");
    names
}

fn synthetic_campaign() -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        let tag_names = vec![
            TagNameRow { number: 0, tag: b"KRR".to_vec() },
            TagNameRow { number: 1, tag: b"MNN".to_vec() },
            TagNameRow { number: 2, tag: b"QRR".to_vec() },
        ];
        snapshot(synthetic, TableId::TagNames, &tag_names);
        if hour != 18 {
            let slot0 = if hour >= 30 { holder("QRR", 2, 0, 200) } else { holder("KRR", 0, 0, 100) };
            let holders: Vec<TagHolderRow> = vec![slot0, holder("MNN", 1, 1, 101)];
            snapshot(synthetic, TableId::TagHolders, &holders);
        }
        let id0 = if hour >= 30 { 200 } else { 100 };
        if hour != 16 {
            let reused = hour >= 28;
            let mut rows = vec![
                PoliticalPartyRow {
                    country: id0,
                    id: 1,
                    popularity: 6_000_000 - i64::from(hour) * 50_000,
                    is_ruling: 1,
                    token: if reused { b"sorn_party".to_vec() } else { b"velor_party".to_vec() },
                    tag: id0,
                    name_default: 1,
                    ..Default::default()
                },
                PoliticalPartyRow {
                    country: id0,
                    id: 2,
                    popularity: 4_000_000 + i64::from(hour) * 50_000,
                    is_ruling: 0,
                    token: b"kral_party".to_vec(),
                    tag: id0,
                    name_default: 1,
                    ..Default::default()
                },
                PoliticalPartyRow {
                    country: 999,
                    id: 1,
                    popularity: 10_000_000,
                    is_ruling: 1,
                    token: b"velor_party".to_vec(),
                    tag: 999,
                    name_default: 1,
                    ..Default::default()
                },
            ];
            if !(25..=27).contains(&hour) {
                rows.push(PoliticalPartyRow {
                    country: 101,
                    id: 1,
                    popularity: 7_500_000,
                    is_ruling: 1,
                    token: b"tuv_mod_party".to_vec(),
                    tag: 101,
                    name_default: 1,
                    ..Default::default()
                });
                rows.push(PoliticalPartyRow {
                    country: 101,
                    id: 2,
                    popularity: 2_500_000,
                    is_ruling: 0,
                    token: if hour == 10 { Vec::new() } else { b"kral_party".to_vec() },
                    tag: 101,
                    name_default: 1,
                    ..Default::default()
                });
            }
            snapshot(synthetic, TableId::PoliticalParties, &rows);
        }
    });
    Campaign {
        facts: Facts { names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(PartyDefs))), ..Facts::default() },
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
fn politics_parties_emits_popularity_by_token_part_and_localised_labels_with_missing_refusal_gap_and_rekey() {
    let campaign = synthetic_campaign();
    let reg = Registration::Chain(&DATASET);
    let instance = PARTIES.instance(PARTIES.defaults());
    let states = dataset_fixtures::states(&campaign, reg, &instance);
    let series = dataset_fixtures::series(&campaign, reg, &instance);
    let key = views::series::part_key;

    let kral = ordered_part(0).unwrap();
    let velor = ordered_part(1).unwrap();
    let sorn = ordered_part(2).unwrap();
    let mod_party = fallback_part(b"tuv_mod_party");

    assert_eq!(series.at(0, key(0, velor)), Held::Value(6_000_000));
    assert_eq!(series.at(0, key(0, kral)), Held::Value(4_000_000));
    assert_eq!(series.at(0, key(1, mod_party)), Held::Value(7_500_000));
    assert!(!series.keys(0).contains_key(&key(9, velor)));

    let s0 = &states[&0];
    assert_eq!(s0.missing, None);
    let name_col = s0.table.column(dataset::NAME.key).unwrap();
    let paint_col = s0.table.column(dataset::PAINT.key).unwrap();
    let kral_row = s0.table.position(&RowKey::new(format!("#{kral}"))).unwrap();
    assert_eq!(s0.table.cell(kral_row, name_col), &Cell::Text(known("Kral Front")));
    assert_eq!(s0.table.cell(kral_row, paint_col), &Cell::Paint(PartyDefs::group("kral_party").unwrap().paint().unwrap()));
    let velor_row = s0.table.position(&RowKey::new(format!("#{velor}"))).unwrap();
    assert_eq!(s0.table.cell(velor_row, name_col), &Cell::Text(known("Velor Coalition")));
    assert_eq!(s0.table.cell(velor_row, paint_col), &Cell::Paint(PartyDefs::group("velor_party").unwrap().paint().unwrap()));
    let mod_row = s0.table.position(&RowKey::new(format!("#{mod_party}"))).unwrap();
    assert_eq!(s0.table.cell(mod_row, name_col), &Cell::Text(known("tuv_mod_party")));
    assert_eq!(s0.table.cell(mod_row, paint_col), &Cell::Empty);

    assert!(matches!(series.at(10, key(1, UNNAMED_PART)), Held::Missing(why) if &*why == "This party's name was not recorded at this hour"), "an unnamed party is missing with its reason");
    let s10 = &states[&10];
    let unnamed_row = s10.table.position(&RowKey::new(format!("#{UNNAMED_PART}"))).unwrap();
    assert!(matches!(s10.table.cell(unnamed_row, name_col), Cell::Text(TextValue::NotRecorded(_))));

    assert!(matches!(series.dark(16), Some(Dark::Blind(why)) if AsRef::<str>::as_ref(why) == "This was not recorded at this hour"), "an hour the parties were not read is dark: {:?}", series.dark(16));
    assert_eq!(states[&16].missing.as_deref(), Some("This was not recorded at this hour"));
    assert!(states[&16].table.rows().is_empty());

    assert!(matches!(series.dark(18), Some(Dark::Blind(_))));
    assert!(states[&18].missing.is_some());

    assert!(matches!(series.dark(21), Some(Dark::Gap(_))));
    assert!(states[&21].missing.is_some());
    assert!(states[&21].table.rows().is_empty());

    assert_eq!(series.at(26, key(1, mod_party)), Held::Absent);

    assert_eq!(series.at(28, key(0, velor)), Held::Absent);
    assert_eq!(series.at(28, key(0, sorn)), Held::Value(4_600_000));
    assert_eq!(series.at(35, key(0, sorn)), Held::Value(4_250_000));
    assert_eq!(series.at(35, key(0, kral)), Held::Value(5_750_000));
    let s35 = &states[&35];
    let sorn_row = s35.table.position(&RowKey::new(format!("#{sorn}"))).unwrap();
    assert_eq!(s35.table.cell(sorn_row, name_col), &Cell::Text(known("Sorn Union")));
    assert_eq!(s35.table.cell(sorn_row, paint_col), &Cell::Empty);
}

#[test]
fn ruling_party_view_shows_chosen_countrys_party_shares_named_from_content_and_steps() {
    let view: &View = &ruling_party_view::DEFAULT;
    assert_eq!((view.kind, view.view, view.title, view.group, view.label), ("ruling-party", "default", "Ruling Party", "Politics", "Lines"));
    let Program::TimeChart(stepping) = view.program else { panic!("ruling party is a time chart") };

    let kral = ordered_part(0).unwrap();
    let velor = ordered_part(1).unwrap();
    let kral_paint = PartyDefs::group("kral_party").unwrap().paint().unwrap();
    let velor_paint = PartyDefs::group("velor_party").unwrap().paint().unwrap();

    let mut out = SeriesOut::new(ABSENT);
    let hours: Vec<(i32, Vec<u8>)> = (0..=10)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            let key = views::series::part_key;
            out.set(key(0, velor), Reading::Value(6_000_000 - i64::from(hour) * 100_000));
            out.set(key(0, kral), Reading::Value(4_000_000 + i64::from(hour) * 100_000));
            out.set(key(1, kral), Reading::Value(10_000_000));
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

    let mut labels_table = Table::new(PARTIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    labels_table.push(RowKey::new(format!("#{velor}")), vec![Cell::Text(known("Velor Coalition")), Cell::Paint(velor_paint), Cell::Empty, Cell::Text(known("velor_party"))]).unwrap();
    labels_table.push(RowKey::new(format!("#{kral}")), vec![Cell::Text(known("Kral Front")), Cell::Paint(kral_paint), Cell::Empty, Cell::Text(known("kral_party"))]).unwrap();
    let party_labels = Arc::new(State::new(labels_table));

    let sides = [Side::Read(Arc::new(dataset::testing::holders_of(&country_labels(), 0))), Side::Read(party_labels)];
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
    assert_eq!((model.spec().form, model.spec().area, model.spec().axis.full), (Form::Stacked, true, Some(widget_data::Fixed::integer(100))), "popularity is already a share of 100, so it stacks to 100 and draws no second plot of its values");
    let ordered: Vec<&str> = model.looks.rows().iter().map(|row| row.key.as_str()).collect();
    assert_eq!(ordered, [line(0, kral), line(0, velor)], "ideologies follow authored order");
    let look_paint = widget_models::time_chart::LOOK_COLS.paint;
    assert_eq!(model.looks.cell(0, look_paint), &Cell::Paint(kral_paint));
    assert_eq!(model.looks.cell(1, look_paint), &Cell::Paint(velor_paint));
    assert_eq!(model.name(&RowKey::new(line(0, velor))).and_then(TextValue::text).map(|t| t.as_str()), Some("Velor Coalition"));
    assert_eq!(model.name(&RowKey::new(line(0, kral))).and_then(TextValue::text).map(|t| t.as_str()), Some("Kral Front"));
    assert_eq!(
        match model.answer(&RowKey::new(line(0, velor)), 10) {
            Some(Answer::At { value, .. }) => value.measured(),
            other => panic!("expected reading: {other:?}"),
        },
        Some(Fixed::new(5_000_000, 5).unwrap())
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
    assert!(model.spec().ruled && model.spec().soft, "ideology hues are softened and changes are ruled across the plot");
    assert_eq!((model.markers.len(), model.marker_gap_spans().len()), (0, 0), "a recording without government changes shows no marker and no gap");

    let change = |id: u64, at: i64, slot: i64, token: &str| dataset::log_read::Row {
        position: id,
        occurrence: dataset::log::Occurrence::of(at as i32, dataset::log::Birth { id, index: vec![(1, slot as u64)], cells: vec![Cell::Value(widget_data::Value::known(Fixed::from(at))), Cell::Value(widget_data::Value::known(Fixed::from(slot))), Cell::Text(known(token))], children: Vec::new() }),
    };
    let page = dataset::log_read::Page {
        hour: 10,
        ask: dataset::log_read::Ask { offset: 0, limit: u32::MAX, filter: None, sift: Default::default() },
        total: 3,
        bounded: false,
        rows: vec![change(0, 4, 0, "kral_party"), change(1, 5, 1, "velor_party"), change(2, 8, 0, "zz_unlisted")],
        gaps: Vec::new(),
        light: None,
        cost: dataset::log_read::Cost::default(),
    };
    let win_reads = [views::Read { dataset: &native_politics::government_changes::GOVERNMENT_CHANGES, params: &[] }, views::Read { dataset: &native_politics::ruling_parties::RULING_PARTIES, params: &[] }];
    let ruled = |hour: i32| views::series::part_key(0, ordered_part(if hour < 4 { 1 } else { 0 }).unwrap());
    let mut out = dataset::stream_out::HistoryOut::new();
    let mut decoder = dataset::stream::Decoder::default();
    let ruling_gains: Vec<(i32, views::Gain)> = (0..=10)
        .map(|hour| {
            out.begin(hour);
            let lit = out.lit();
            if hour == 4 {
                out.absent(ruled(3));
            }
            out.present(ruled(hour), 0, 0, !lit && hour == 4);
            let mut bytes = Vec::new();
            if hour == 0 {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, views::Gain::History { hour, records: decoder.hour(hour, &bytes).unwrap() })
        })
        .collect();
    let win_sides = [
        views::WindowSide::Read(Slice { window: Window::new(views::Base::Log(Box::new(page)), 0, 10, Vec::new()), through: 10 }),
        views::WindowSide::Read(Slice { window: Window::new(views::Base::History { from: 0 }, 0, 10, ruling_gains), through: 10 }),
    ];
    let marked = Beside::with_windows(view.beside(), &sides, &win_reads, &win_sides);
    let model = (stepping.project)(&chosen, &slice_full, &marked, 10).unwrap();
    let marker_col = |name: &str| model.markers.column(name).unwrap();
    assert_eq!(model.markers.len(), 3, "only the chosen country's changes are marked, with the party ruling where the chart begins");
    let text = |row: usize, col: &str| model.markers.get(row, marker_col(col)).and_then(Cell::text).and_then(TextValue::text).map(|t| t.as_str().to_owned());
    let titles: Vec<Option<String>> = (0..model.markers.len()).map(|row| text(row, "title")).collect();
    assert_eq!(titles[1..], [Some("Kral Front".to_owned()), Some("zz_unlisted".to_owned())], "a change reads the new party's name, or its token when the parties table lists none");
    assert_eq!((titles[0].as_deref(), text(0, "detail").as_deref()), (Some("Velor Coalition"), Some(ruling_party_view::RULING)), "the party ruling from the chart's first hour is named; its change to Kral Front is the government change's own marker");
    assert_eq!(model.markers.get(1, marker_col("paint")), Some(&Cell::Paint(kral_paint)), "in the new party's colour");
}

#[test]
fn politics_ruling_party_runs_the_party_each_country_marks_ruling_from_where_it_began() {
    use native_politics::ruling_parties::{DATASET as RULING, RULING_PARTIES};
    let campaign = synthetic_campaign();
    let baked = dataset_fixtures::history(&campaign, Registration::Stream(&RULING), &RULING_PARTIES.instance(RULING_PARTIES.defaults()));
    let runs = |slot: u64, part: u32| baked.runs().iter().filter(|run| run.key == views::series::part_key(slot, part)).map(|run| (run.start, run.end, run.held_before)).collect::<Vec<_>>();
    let (velor, sorn) = (ordered_part(1).unwrap(), ordered_part(2).unwrap());
    assert_eq!(runs(0, velor).first(), Some(&(0, Some(15), true)), "the ruling party is held from the first hour read, through the hour before the parties went unread");
    assert_eq!(runs(0, sorn).first().map(|run| (run.0, run.2)), Some((28, false)), "a new ruling party begins where it was first marked ruling");
    assert!(runs(0, ordered_part(0).unwrap()).is_empty(), "a party not marked ruling has no run");
    let modded = runs(1, fallback_part(b"tuv_mod_party"));
    assert!(modded.iter().any(|run| run.1 == Some(24)) && modded.iter().any(|run| run.0 == 28), "hours without the country's parties end the run: {modded:?}");
}

#[test]
fn country_leaders_name_the_ruling_partys_first_leader_their_ideology_and_the_party_as_the_game_does() {
    use native_politics::country_leaders::{COUNTRY_LEADERS, DATASET as LEADERS, IDEOLOGY, LEADER, NO_LEADER, PARTY};
    use replay_data::rows::{CharacterRow, CountryAppearanceRow, CountryLeaderRoleRow, LexicalTokenRow, PartyLeaderRow, Recorded};
    let recording = recording(1, |synthetic, _| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }, TagNameRow { number: 2, tag: b"QRR".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101), holder("QRR", 2, 2, 102)]);
        let party = |country, id, ruling, token: &[u8], name: &[u8]| PoliticalPartyRow { country, id, is_ruling: ruling, token: token.to_vec(), tag: country, name_default: u8::from(name.is_empty()), name: name.to_vec(), ..Default::default() };
        snapshot(synthetic, TableId::PoliticalParties, &[party(100, 1, 1, b"zz_fascism", b""), party(100, 2, 0, b"velor_party", b""), party(101, 1, 1, b"velor_party", b"zz_mnn_party_name"), party(102, 1, 1, b"sorn_party", b"")]);
        let leader = |country, party, ordinal, character| PartyLeaderRow { country, party, ordinal, character: Some(character), leader_id: 0, role: Some(3) };
        snapshot(synthetic, TableId::PartyLeaders, &[leader(100, 1, 1, 501), leader(100, 1, 0, 500), leader(100, 2, 0, 502)]);
        snapshot(synthetic, TableId::Characters, &[CharacterRow { id: 500, name: b"zz_velik_marr".to_vec(), ..Default::default() }, CharacterRow { id: 501, name: b"zz_second".to_vec(), ..Default::default() }]);
        snapshot(synthetic, TableId::CountryLeaderRoles, &[CountryLeaderRoleRow { character: 500, ideology: 3, country: 100, current_ideology: Recorded::Value(Some(Some(77))) }]);
        snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 77, literal: b"zz_despotism".to_vec() }]);
        snapshot(synthetic, TableId::CountryAppearance, &[CountryAppearanceRow { country: 100, original_tag: Recorded::Value(Some(b"KRO".to_vec())), original_tag_reference: Recorded::Value(Some(1)), ..Default::default() }, CountryAppearanceRow { country: 102, original_tag_reference: Recorded::Value(Some(0)), ..Default::default() }]);
    });
    let mut names = names();
    names.insert("zz_velik_marr", "Velik Marr");
    names.insert("zz_despotism", "Despotism");
    names.insert("zz_fascism", "Fascism");
    names.insert("KRO_zz_fascism_party", "Kral Old Guard");
    names.insert("zz_mnn_party_name", "Mennish Union");
    let campaign = Campaign {
        facts: Facts { names: Arc::new(names), definitions: Arc::new(Definitions::with_source(Arc::new(PartyDefs))), ..Facts::default() },
        recording,
        stretches: vec![(0, 0, 0)],
        span: Span::new(0, 0).unwrap(),
        witnessed: BTreeMap::new(),
    };
    let states = dataset_fixtures::states(&campaign, Registration::Chain(&LEADERS), &COUNTRY_LEADERS.instance(COUNTRY_LEADERS.defaults()));
    let state = &states[&0];
    assert_eq!(state.missing, None);
    let text = |key: &str, column: &str| {
        let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("no row {key}"));
        state.table.cell(row, state.table.column(column).unwrap()).text().cloned().unwrap()
    };
    let known = |key: &str, column: &str| text(key, column).text().map(|t| t.as_str().to_owned());
    assert_eq!(known("KRR#0", LEADER).as_deref(), Some("Velik Marr"), "the ruling party's first leader, never a later one or another party's");
    assert_eq!(known("KRR#0", IDEOLOGY).as_deref(), Some("Despotism"), "the leader's own ideology, named through the lexical tokens");
    assert_eq!(known("KRR#0", PARTY).as_deref(), Some("Kral Old Guard"), "a default-named party with no TAG_ideology_party text falls back to the original tag's");
    assert_eq!(known("MNN#1", PARTY).as_deref(), Some("Mennish Union"), "a party the game holds a name for is named by it");
    assert_eq!(known("QRR#2", PARTY).as_deref(), Some("Sorn Union"), "else the ideology's own name");
    assert!(matches!(text("MNN#1", LEADER), TextValue::NotRecorded(why) if why.as_str() == NO_LEADER), "a ruling party listing no leader says so");

    let view: &View = &ruling_party_view::DEFAULT;
    let reads = view.beside();
    let at = reads.iter().position(|read| read.dataset.name == COUNTRY_LEADERS.name).expect("the view reads the country leaders");
    let sides: Vec<Side> = reads.iter().enumerate().map(|(i, _)| if i == at { Side::Read(Arc::new(state.clone())) } else { Side::Without("unread".into()) }).collect();
    let beside = Beside::new(reads, &sides);
    let chosen = |tag: &str| view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from(tag))))]).unwrap();
    assert_eq!(ruling_party_view::summary(&chosen("KRR"), &beside).as_deref(), Some("Velik Marr \u{b7} Despotism \u{b7} Kral Old Guard"), "the summary gives the leader, their ideology and the ruling party");
    assert_eq!(ruling_party_view::summary(&chosen("MNN"), &beside).as_deref(), Some("Mennish Union"), "and leaves out what is not recorded");
}
