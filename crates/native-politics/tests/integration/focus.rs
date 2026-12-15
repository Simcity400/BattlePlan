use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{self, DefinitionSource, Definitions};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Arg, Facts, Identities, Identity, NameSource, Names, Registration, State};
use native_politics::focus::{self, DATASET, FOCUS};
use native_politics::national_focus;
use replay_data::rows::{CampaignRow, CompletedFocusRow, FocusRow, TableId, TagNameRow};
use timeline::Span;
use views::{Beside, OptionValue, Population, Program, Side};
use widget_models::card::col;
use widget_data::model::{Cell, Paint, RowKey};
use widget_data::{Text, TextValue};

const KRR: u32 = 100;
const MNN: u32 = 101;

fn identities() -> Identities {
    let mut ids = Identities::default();
    ids.known(0, 100);
    for (tag, name, index) in [("KRR", "Korr Republic", 0), ("MNN", "Menn Directorate", 1)] {
        ids.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: Some(dataset::art::flag([tag], tag)) });
    }
    ids
}

struct Localised(BTreeMap<&'static str, &'static str>);

impl NameSource for Localised {
    fn lookup(&self, key: &str) -> Result<Option<String>, String> {
        match self.0.get(key) {
            Some(text) if text.contains('[') => Err(format!("localisation {key} holds the scripted expression {text:?}")),
            held => Ok(held.map(|text| (*text).to_owned())),
        }
    }

    fn scripted(&self, key: &str, _: &[(&str, Arg<'_>)]) -> Option<String> {
        self.0.get(key).filter(|text| text.contains('[')).map(|text| (*text).to_owned())
    }

    fn format(&self, key: &str, _: &[(&str, Arg<'_>)]) -> Result<Option<String>, String> {
        self.lookup(key)
    }

    fn digest(&self, _: &mut definitions::Hasher) {}
}

struct Content(Option<i32>);

impl DefinitionSource for Content {
    fn idea(&self, _: &str) -> Result<Option<definitions::Idea>, String> {
        Ok(None)
    }

    fn idea_category(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn decision(&self, _: &str) -> Result<Option<definitions::Decision>, String> {
        Ok(None)
    }

    fn focus(&self, token: &str) -> Result<Option<definitions::Focus>, String> {
        Ok(match token {
            "synth_focus_charter" => Some(definitions::Focus { name_key: "synth_focus_charter_title".to_owned() }),
            "synth_focus_bridge" => Some(definitions::Focus { name_key: "synth_focus_bridge_title".to_owned() }),
            _ => None,
        })
    }

    fn focus_details(&self, token: &str, continuous: bool, tag: Option<&str>) -> Result<Option<definitions::FocusDetails>, String> {
        if continuous {
            return Ok(match token {
                "synth_focus_cont" => Some(definitions::FocusDetails {
                    name_key: "synth_focus_cont_title".to_owned(),
                    duration_fixed5: Ok(None),
                    icon: Ok(Some("GFX_goal_synth_cont".to_owned())),
                }),
                _ => None,
            });
        }
        Ok(match token {
            "synth_focus_charter" => Some(definitions::FocusDetails {
                name_key: "synth_focus_charter_title".to_owned(),
                duration_fixed5: Ok(Some(7_000_000)),
                icon: Ok(Some("GFX_goal_synth_charter".to_owned())),
            }),
            "synth_focus_bridge" => Some(definitions::FocusDetails {
                name_key: "synth_focus_bridge_title".to_owned(),
                duration_fixed5: Ok(Some(1_000_000)),
                icon: Ok(Some(if tag == Some("KRR") { "GFX_KRR_synth_bridge" } else { "GFX_goal_synth_bridge" }.to_owned())),
            }),
            _ => None,
        })
    }

    fn faction_template(&self, _: &str, _: &mut definitions::TokenOf<'_>) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn faction_goal(&self, _: &str, _: &mut definitions::TokenOf<'_>) -> Result<Option<definitions::Goal>, String> {
        Ok(None)
    }

    fn leader_trait(&self, _: u32) -> Result<Option<definitions::LeaderTrait>, String> {
        Ok(None)
    }

    fn operation(&self, _: &str) -> Result<Option<definitions::Operation>, String> {
        Ok(None)
    }

    fn game_start(&self) -> Result<i32, String> {
        self.0.ok_or_else(|| "no game start in this fixture".to_owned())
    }

    fn digest(&self, _: &mut definitions::Hasher) {}
}

fn token(text: &str) -> Option<Vec<u8>> {
    Some(text.as_bytes().to_vec())
}

fn done(country: u32, ordinal: u32, text: &str) -> CompletedFocusRow {
    CompletedFocusRow { country, ordinal, token: text.as_bytes().to_vec() }
}

fn campaign() -> Campaign {
    let rec = recording(1, write_campaign_hour);
    Campaign {
        recording: rec,
        stretches: vec![(0, 0, 7), (0, 10, 13)],
        span: Span::new(0, 13).unwrap(),
        facts: Facts {
            identities: Arc::new(identities()),
            names: Arc::new(Names::with_source(Arc::new(Localised(BTreeMap::from([
                ("synth_focus_charter_title", "Grand Charter"),
                ("synth_focus_bridge_title", "Bridge Plan"),
                ("synth_focus_cont_title", "Continuous Industry"),
            ]))))),
            definitions: Arc::new(Definitions::with_source(Arc::new(Content(None)))),
            ..Facts::default()
        },
        witnessed: BTreeMap::new(),
    }
}

fn write_campaign_hour(s: &mut replay_journal::synthetic::Synthetic, ord: u32) {
    {
        let h = i64::from(ord);
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
        let krr = match ord {
            0..=2 => FocusRow { country: KRR, tree: token("synth_tree"), current: token("synth_focus_charter"), continuous: None, progress: (h + 1) * 100_000, paused: 0, completed_count: 1 },
            3..=5 => FocusRow { country: KRR, tree: token("synth_tree"), current: token("synth_focus_bridge"), continuous: None, progress: (h - 2) * 100_000, paused: 0, completed_count: 2 },
            _ => FocusRow { country: KRR, tree: token("synth_tree"), current: None, continuous: None, progress: 1_275_000, paused: 0, completed_count: 3 },
        };
        let mnn = FocusRow { country: MNN, tree: token("synth_tree"), current: None, continuous: token("synth_focus_cont"), progress: 0, paused: 0, completed_count: 2 };
        if ord != 5 {
            snapshot(s, TableId::Focus, &[krr, mnn]);
        }
        let mut list = vec![done(KRR, 0, "synth_focus_start"), done(MNN, 0, "synth_focus_old")];
        if ord >= 3 {
            list.push(done(KRR, 1, "synth_focus_charter"));
        }
        if ord >= 6 {
            list.push(done(KRR, 2, "synth_focus_bridge"));
        }
        snapshot(s, TableId::CompletedFocuses, &list);
    }
}

struct Adjectives;

impl dataset::ScriptedSource for Adjectives {
    fn expand(&self, scope: dataset::Scope<'_>, hour: i32, key: &str, text: &str) -> Result<String, String> {
        match scope {
            dataset::Scope::Tag("KRR") => Ok(text.replace("[ROOT.GetAdjective]", &format!("Korran ({hour})"))),
            _ => Err(format!("localisation {key}: {scope:?} is not held")),
        }
    }
}

#[test]
fn a_scripted_focus_name_is_evaluated_for_the_country_whose_tree_holds_it() {
    let mut campaign = campaign();
    campaign.facts.names = Arc::new(Names::with_source(Arc::new(Localised(BTreeMap::from([
        ("synth_focus_charter_title", "Grand Charter"),
        ("synth_focus_bridge_title", "[ROOT.GetAdjective] Bridge"),
        ("synth_focus_cont_title", "Continuous Industry"),
    ])))));
    campaign.facts.scripted = Arc::new(dataset::Scripted::with_source(Arc::new(Adjectives)));
    let states = states(&campaign);
    assert_eq!(words(cell(&states[&4], "KRR#0/current", focus::NAME_AT)).as_deref(), Some("Korran (4) Bridge"));
    assert_eq!(words(cell(&states[&6], "KRR#0/done/2", focus::NAME_AT)).as_deref(), Some("Korran (6) Bridge"), "a scripted name is evaluated at the hour it is read");
}

fn states(campaign: &Campaign) -> BTreeMap<i32, State> {
    dataset_fixtures::states(campaign, Registration::Chain(&DATASET), &FOCUS.instance(FOCUS.defaults()))
}

fn cell<'a>(state: &'a State, key: &str, at: usize) -> &'a Cell {
    let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("row {key} missing; have {:?}", state.table.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>()));
    state.table.cell(row, at)
}

fn words(cell: &Cell) -> Option<String> {
    cell.text().and_then(TextValue::text).map(|t| t.as_str().to_owned())
}

fn why(cell: &Cell) -> Option<String> {
    match cell {
        Cell::Text(TextValue::NotRecorded(why) | TextValue::NotApplicable(why) | TextValue::Partial { reason: why, .. }) => Some(why.as_str().to_owned()),
        Cell::Value(value) => value.reason().map(|why| why.as_str().to_owned()),
        _ => None,
    }
}

fn number(cell: &Cell) -> Option<i64> {
    match cell {
        Cell::Value(value) => value.exact().and_then(|fixed| i64::try_from(fixed.trunc()).ok()),
        _ => None,
    }
}

#[test]
fn politics_focus_dates_completions_seen_hour_by_hour_and_names_each_focus() {
    let campaign = campaign();
    let states = states(&campaign);
    dataset_fixtures::read_again_at_a_load(&campaign, Registration::Chain(&DATASET), &FOCUS.instance(FOCUS.defaults()), (0, 0), 3, 7);
    let at3 = &states[&3];
    assert_eq!(number(cell(at3, "KRR#0/current", focus::DURATION_AT)), Some(10));
    assert_eq!(why(cell(at3, "KRR#0/current", focus::GAIN_AT)).as_deref(), Some(focus::NO_GAIN), "no daily gain before the first progress step on the new focus");
    let at4 = &states[&4];
    assert_eq!(words(cell(at4, "KRR#0/current", focus::NAME_AT)).as_deref(), Some("Bridge Plan"), "named through the recording's focus definitions");
    assert_eq!(number(cell(at4, "KRR#0/current", focus::ROLE_AT)), Some(focus::CURRENT));
    assert_eq!(number(cell(at4, "KRR#0/current", focus::PROGRESS_AT)), Some(2), "days of progress as recorded");
    assert_eq!(number(cell(at4, "KRR#0/current", focus::DURATION_AT)), Some(10), "duration from focus cost and defines");
    assert_eq!(number(cell(at4, "KRR#0/current", focus::GAIN_AT)), Some(1), "daily gain observed from contiguous progress step");
    assert_eq!(cell(at4, "KRR#0/current", focus::ART_AT), &Cell::Art(dataset::art::standing_in(dataset::art::GOAL_UNKNOWN, dataset::art::sprite("GFX_KRR_synth_bridge", "Bridge Plan"))));
    assert_eq!(number(cell(at4, "KRR#0/current", focus::LISTED_AT)), Some(2));
    assert_eq!(number(cell(at4, "KRR#0/done/1", focus::COMPLETED_AT)), Some(3), "a focus first listed after a list read the hour before was completed by that hour");
    assert_eq!(cell(at4, "KRR#0/done/1", focus::ART_AT), &Cell::Art(dataset::art::standing_in(dataset::art::GOAL_UNKNOWN, dataset::art::sprite("GFX_goal_synth_charter", "Grand Charter"))));
    assert_eq!(number(cell(at4, "KRR#0/done/0", focus::COMPLETED_AT)), Some(0), "a focus already complete when the recording began is complete by the recording's first hour");
    assert_eq!(words(cell(at4, "KRR#0/done/0", focus::NAME_AT)).as_deref(), Some("synth_focus_start"), "a focus not in the definitions shows its key");
    assert_eq!(cell(at4, "KRR#0/done/0", focus::ART_AT), &Cell::Art(dataset::art::sprite(dataset::art::GOAL_UNKNOWN, "synth_focus_start")), "and draws the game's focus placeholder");
    assert!(states[&5].missing.as_deref().is_some_and(|why| why.starts_with("National focuses are")), "an unread hour is refused, naming why");
    let at6 = &states[&6];
    assert_eq!(why(cell(at6, "KRR#0/done/2", focus::COMPLETED_AT)).as_deref(), Some(focus::UNDATED), "a focus completed while the list was not read has no date");
    assert_eq!(number(cell(at6, "KRR#0/done/1", focus::COMPLETED_AT)), Some(3), "a date read before an unread hour is kept");
    assert_eq!(why(cell(at6, "KRR#0/current", focus::NAME_AT)).as_deref(), Some(focus::NONE_IN_PROGRESS));
    assert_eq!(number(cell(at4, "MNN#1/current", focus::ROLE_AT)), Some(focus::CONTINUOUS));
    assert_eq!(words(cell(at4, "MNN#1/current", focus::NAME_AT)).as_deref(), Some("Continuous Industry"));
    assert_eq!(cell(at4, "MNN#1/current", focus::ART_AT), &Cell::Art(dataset::art::standing_in(dataset::art::GOAL_UNKNOWN, dataset::art::sprite("GFX_goal_synth_cont", "Continuous Industry"))));
    assert_eq!(why(cell(at4, "MNN#1/current", focus::LISTED_AT)).as_deref(), Some(focus::INCOMPLETE), "a list shorter than its count is not given");
    assert!(at4.table.position(&RowKey::from("MNN#1/done/0")).is_none());
    assert_eq!(states[&10].missing, None, "the first recorded hour after a session gap is not refused");
    assert_eq!(number(cell(&states[&10], "KRR#0/done/1", focus::COMPLETED_AT)), Some(3), "a focus completed before the session gap keeps the date it was seen by");
    assert_eq!(why(cell(&states[&10], "KRR#0/done/2", focus::COMPLETED_AT)).as_deref(), Some(focus::UNDATED), "one first seen after hours not read stays undated");
}

#[test]
fn a_focus_complete_when_the_campaign_began_is_complete_as_of_its_first_hour() {
    let mut defined = campaign();
    defined.facts.definitions = Arc::new(Definitions::with_source(Arc::new(Content(Some(0)))));
    let mut bookmark = campaign();
    bookmark.recording = dataset::testing::recording(1, |s, ord| {
        write_campaign_hour(s, ord);
        snapshot(s, TableId::Campaign, &[CampaignRow { id: b"campaign".to_vec(), start: Some(0).into() }]);
    });
    for (label, began) in [("NGame.START_DATE in a recording without the campaign's start", defined), ("the campaign's own start date, a bookmark after NGame.START_DATE", bookmark)] {
        let states = states(&began);
        let at4 = &states[&4];
        assert_eq!(number(cell(at4, "KRR#0/done/0", focus::COMPLETED_AT)), Some(0), "{label}: a focus already complete at the campaign's first hour is complete as of that hour, never undated");
        assert_eq!(number(cell(at4, "KRR#0/done/1", focus::COMPLETED_AT)), Some(3), "{label}: a focus completed in play keeps its date");
        assert_eq!(why(cell(&states[&6], "KRR#0/done/2", focus::COMPLETED_AT)).as_deref(), Some(focus::UNDATED), "{label}: one completed while the list was not read is still undated");
    }
}

#[test]
fn politics_focus_carries_completion_dates_across_a_load() {
    let mut loaded = campaign();
    loaded.stretches = vec![(0, 0, 4), (1, 5, 9)];
    loaded.recording = dataset::testing::recording_runs(&[(0, 5), (5, 5)], |s, run, at| {
        let ord = run * 5 + at;
        let h = i64::from(ord);
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
        let count = if ord >= 7 { 3 } else if ord >= 3 { 2 } else { 1 };
        snapshot(s, TableId::Focus, &[FocusRow { country: KRR, tree: token("synth_tree"), current: token("synth_focus_bridge"), continuous: None, progress: h * 100_000, paused: 0, completed_count: count }]);
        let mut list = vec![done(KRR, 0, "synth_focus_start")];
        if ord >= 3 {
            list.push(done(KRR, 1, "synth_focus_charter"));
        }
        if ord >= 7 {
            list.push(done(KRR, 2, "synth_focus_bridge"));
        }
        snapshot(s, TableId::CompletedFocuses, &list);
    });
    let states = states(&loaded);
    assert_eq!(number(cell(&states[&6], "KRR#0/done/1", focus::COMPLETED_AT)), Some(3), "a focus completed before the load keeps its date after it");
    assert_eq!(number(cell(&states[&8], "KRR#0/done/2", focus::COMPLETED_AT)), Some(7), "one completed after the load is dated by the hour it was seen");
}

fn card(campaign: &Campaign, tag: Option<&str>, hour: i32) -> Result<widget_data::model::Valid<widget_models::card::CardModel>, views::Blocked> {
    let view = &national_focus::DEFAULT;
    let options = view.options(tag.map(|tag| ("country".to_owned(), OptionValue::Country(Some(Arc::from(tag)))))).unwrap();
    let countries = dataset_fixtures::states(campaign, Registration::Chain(&dataset::countries::DATASET), &dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults()));
    let sides = [Side::Read(Arc::new(countries[&hour].clone()))];
    let beside = Beside::new(view.beside(), &sides);
    let Program::Card(card) = view.program else { panic!("an hourly card program") };
    card(&options, &states(campaign)[&hour], &Population::default(), &beside, hour)
}

#[test]
fn national_focus_card_leads_with_the_focus_in_progress_then_completed_focuses_newest_first() {
    assert_eq!(national_focus::DEFAULT.hosted(), Ok(()));
    let campaign = campaign();
    assert_eq!(card(&campaign, None, 4).err(), Some(views::common::choose_country()));
    let before_step = card(&campaign, Some("KRR"), 3).unwrap();
    let at3 = |key: &str, column: &str| before_step.rows.cell(before_step.rows.position(&RowKey::from(key)).unwrap(), before_step.rows.column(column).unwrap()).clone();
    assert_eq!(words(&at3("KRR#0/done/2", col::SUB)).as_deref(), Some("Day 2 Of 10"), "no due date before the first progress step");

    let model = card(&campaign, Some("KRR"), 4).unwrap();
    let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
    let at = |key: &str, column: &str| model.rows.cell(model.rows.position(&RowKey::from(key)).unwrap_or_else(|| panic!("no row {key}: {keys:?}")), model.rows.column(column).unwrap()).clone();
    assert_eq!(words(&at("KRR#0/done/2", col::TITLE)).as_deref(), Some("Bridge Plan"));
    assert_eq!(at("KRR#0/done/2", col::LOOK), Cell::Int(widget_models::card::ItemLook::Lead.code()), "the focus in progress is the card's lead, keyed as the completed focus it becomes so it moves into Completed rather than leaving and entering");
    assert_eq!(words(&at("KRR#0/done/2", col::SUB)).as_deref(), Some(&format!("Day 3 Of 10 · Due {}", widget_data::date::format_day(4 + 8 * 24))[..]));
    assert_eq!(at("KRR#0/done/2", col::FIGURE), Cell::Empty, "the lead's figure is its meter");
    assert_eq!(at("KRR#0/done/2", col::ART), Cell::Art(dataset::art::standing_in(dataset::art::GOAL_UNKNOWN, dataset::art::sprite("GFX_KRR_synth_bridge", "Bridge Plan"))));
    assert_eq!(at("KRR#0/done/1", col::ART), Cell::Art(dataset::art::standing_in(dataset::art::GOAL_UNKNOWN, dataset::art::sprite("GFX_goal_synth_charter", "Grand Charter"))));
    let meter = model.meters.rows.position(&RowKey::from("KRR#0/done/2")).expect("meter row");
    assert_eq!(
        model.meters.rows.cell(meter, model.meters.rows.column(widget_models::meter::col::VALUE).unwrap()),
        &Cell::Value(widget_data::Value::known(widget_data::Fixed::new(2000, 4).unwrap()))
    );
    let charter = keys.iter().position(|k| *k == "KRR#0/done/1").unwrap();
    let start = keys.iter().position(|k| *k == "KRR#0/done/0").unwrap();
    let section = keys.iter().position(|k| *k == national_focus::COMPLETED_SECTION).expect("a Completed section");
    assert!(section < charter && charter < start, "one Completed section, dated focuses first: {keys:?}");
    assert_eq!(words(&at(national_focus::COMPLETED_SECTION, col::COUNT)).as_deref(), Some("2"));
    assert_eq!(at("KRR#0/done/1", col::DATE), Cell::Int(3));
    assert_eq!(at("KRR#0/done/0", col::DATE), Cell::Int(0), "a focus already complete when the recording began is dated by the recording's first hour, never undated");

    let idle = card(&campaign, Some("KRR"), 6).unwrap();
    let first = &idle.rows.rows()[0];
    assert_eq!(first.key.as_str(), "KRR#0/current", "the current slot stays above completed focuses between choices");
    assert_eq!(words(&first.cells[idle.rows.column(col::SUB).unwrap()]).as_deref(), Some("12.75 Days Banked"));

    let continuous = card(&campaign, Some("MNN"), 4).unwrap();
    let at = |key: &str, column: &str| continuous.rows.cell(continuous.rows.position(&RowKey::from(key)).unwrap(), continuous.rows.column(column).unwrap()).clone();
    assert_eq!(words(&at("MNN#1/current", col::TITLE)).as_deref(), Some("Continuous Industry"));
    assert_eq!(at("MNN#1/current", col::ART), Cell::Art(dataset::art::standing_in(dataset::art::GOAL_UNKNOWN, dataset::art::sprite("GFX_goal_synth_cont", "Continuous Industry"))));
    assert_eq!(words(&at("MNN#1/current", col::STATE)).as_deref(), Some("Continuous Focus"));
    assert_eq!(why(&at("completed-unread", col::NONE)).as_deref(), Some(focus::INCOMPLETE), "a list not recorded whole is said, not shown empty");
    assert!(card(&campaign, Some("KRR"), 5).err().is_some_and(|why| why.to_string().starts_with("National focuses are")));
}

#[test]
fn national_focus_card_handles_paused_one_day_left_and_missing_duration() {
    let rec = recording(1, |s, ord| {
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
        let krr = match ord {
            0 => FocusRow { country: KRR, tree: token("synth_tree"), current: token("synth_focus_bridge"), continuous: None, progress: 800_000, paused: 0, completed_count: 0 },
            1 => FocusRow { country: KRR, tree: token("synth_tree"), current: token("synth_focus_bridge"), continuous: None, progress: 900_000, paused: 0, completed_count: 0 },
            _ => FocusRow { country: KRR, tree: token("synth_tree"), current: token("synth_focus_bridge"), continuous: None, progress: 900_000, paused: 1, completed_count: 0 },
        };
        let mnn = FocusRow { country: MNN, tree: token("synth_tree"), current: token("synth_focus_nodur"), continuous: None, progress: 200_000, paused: 0, completed_count: 0 };
        snapshot(s, TableId::Focus, &[krr, mnn]);
        snapshot::<CompletedFocusRow>(s, TableId::CompletedFocuses, &[]);
    });
    let camp = Campaign {
        recording: rec,
        stretches: vec![(0, 0, 2)],
        span: Span::new(0, 2).unwrap(),
        facts: Facts {
            identities: Arc::new(identities()),
            names: Arc::new(Names::with_source(Arc::new(Localised(BTreeMap::from([("synth_focus_bridge_title", "Bridge Plan")]))))),
            definitions: Arc::new(Definitions::with_source(Arc::new(Content(None)))),
            ..Facts::default()
        },
        witnessed: BTreeMap::new(),
    };
    let one_left = card(&camp, Some("KRR"), 1).unwrap();
    let at1 = |col_name: &str| one_left.rows.cell(one_left.rows.position(&RowKey::from("KRR#0/done/0")).unwrap(), one_left.rows.column(col_name).unwrap()).clone();
    assert_eq!(words(&at1(col::SUB)).as_deref(), Some(&format!("Day 10 Of 10 · Due {}", widget_data::date::format_day(1 + 24))[..]), "one day left is due a day later");

    let paused = card(&camp, Some("KRR"), 2).unwrap();
    let at2 = |col_name: &str| paused.rows.cell(paused.rows.position(&RowKey::from("KRR#0/done/0")).unwrap(), paused.rows.column(col_name).unwrap()).clone();
    assert_eq!(words(&at2(col::SUB)).as_deref(), Some("Day 10 Of 10 · Paused"));

    let no_dur = card(&camp, Some("MNN"), 1).unwrap();
    let atm = |col_name: &str| no_dur.rows.cell(no_dur.rows.position(&RowKey::from("MNN#1/done/0")).unwrap(), no_dur.rows.column(col_name).unwrap()).clone();
    assert_eq!(words(&atm(col::SUB)).as_deref(), Some("Day 3"));
    let meter = no_dur.meters.rows.position(&RowKey::from("MNN#1/done/0")).expect("meter row");
    assert!(matches!(no_dur.meters.rows.cell(meter, no_dur.meters.rows.column(widget_models::meter::col::VALUE).unwrap()), Cell::Value(widget_data::Value::NotRecorded(why)) if why.as_str() == national_focus::NO_DURATION), "a focus whose duration was not read has no fill, naming why");
}

#[test]
fn a_focus_whose_progress_stands_still_through_a_day_gains_nothing_a_day() {
    let start = widget_data::date::first_hour_of_month(1940, 12).unwrap() - 3;
    let rec = dataset::testing::recording_runs(&[(start, 41)], |s, _, ord| {
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR)]);
        let progress = match ord {
            0..=2 => 400_000,
            3..=26 => 500_000,
            _ => 600_000,
        };
        snapshot(s, TableId::Focus, &[FocusRow { country: KRR, tree: token("synth_tree"), current: token("synth_focus_bridge"), continuous: None, progress, paused: 0, completed_count: 0 }]);
        snapshot::<CompletedFocusRow>(s, TableId::CompletedFocuses, &[]);
    });
    let mut ids = identities();
    ids.known(start, start + 40);
    let camp = Campaign {
        recording: rec,
        stretches: vec![(0, start, start + 40)],
        span: Span::new(start, start + 40).unwrap(),
        facts: Facts { identities: Arc::new(ids), definitions: Arc::new(Definitions::with_source(Arc::new(Content(None)))), ..Facts::default() },
        witnessed: BTreeMap::new(),
    };
    let by_hour = states(&camp);
    assert_eq!(number(cell(&by_hour[&(start + 3)], "KRR#0/current", focus::GAIN_AT)), Some(1), "the step seen is the daily gain");
    assert_eq!(number(cell(&by_hour[&(start + 26)], "KRR#0/current", focus::GAIN_AT)), Some(1), "a gain stands until the next daily step");
    for (offset, day) in [(3, 6), (25, 6), (26, 6), (27, 7)] {
        let model = card(&camp, Some("KRR"), start + offset).unwrap();
        let sub = model.rows.cell(0, model.rows.column(col::SUB).unwrap());
        assert_eq!(words(sub), Some(format!("Day {day} Of 10 · Due 6 Dec 1940")), "the clock reaches midnight before focus progress ticks");
    }
    let still = rec_still();
    assert_eq!(why(cell(&still[&23], "KRR#0/current", focus::GAIN_AT)).as_deref(), Some(focus::NO_GAIN), "no daily step seen yet");
    assert_eq!(number(cell(&still[&24], "KRR#0/current", focus::GAIN_AT)), Some(0), "progress that stood still through a whole day gained nothing that day: {:?}", cell(&still[&24], "KRR#0/current", focus::GAIN_AT));
}

fn rec_still() -> BTreeMap<i32, State> {
    let rec = recording(1, |s, _| {
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR)]);
        snapshot(s, TableId::Focus, &[FocusRow { country: KRR, tree: token("synth_tree"), current: token("synth_focus_bridge"), continuous: None, progress: 400_000, paused: 0, completed_count: 0 }]);
        snapshot::<CompletedFocusRow>(s, TableId::CompletedFocuses, &[]);
    });
    states(&Campaign { recording: rec, stretches: vec![(0, 0, 30)], span: Span::new(0, 30).unwrap(), facts: Facts { identities: Arc::new(identities()), definitions: Arc::new(Definitions::with_source(Arc::new(Content(None)))), ..Facts::default() }, witnessed: BTreeMap::new() })
}

#[test]
fn politics_focus_holds_the_bakes_property_and_its_pin() {
    let campaign = campaign();
    let instance = FOCUS.instance(FOCUS.defaults());
    dataset_fixtures::shapes::property(&campaign, Registration::Chain(&DATASET), &instance, 16).unwrap();
}

#[test]
fn a_repeatable_focus_completed_twice_before_the_recording_is_dated_like_any_other_held_focus() {
    let mut repeated = campaign();
    repeated.recording = dataset::testing::recording(1, |s, _| {
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR)]);
        snapshot(s, TableId::Focus, &[FocusRow { country: KRR, tree: token("synth_tree"), current: None, continuous: None, progress: 0, paused: 0, completed_count: 2 }]);
        snapshot(s, TableId::CompletedFocuses, &[done(KRR, 0, "synth_focus_swamps"), done(KRR, 1, "synth_focus_swamps")]);
        snapshot(s, TableId::Campaign, &[CampaignRow { id: b"campaign".to_vec(), start: Some(0).into() }]);
    });
    let states = states(&repeated);
    for ordinal in 0..2 {
        assert_eq!(number(cell(&states[&4], &format!("KRR#0/done/{ordinal}"), focus::COMPLETED_AT)), Some(0), "both completions of a repeatable focus held at the first read are complete as of that hour");
    }
}
