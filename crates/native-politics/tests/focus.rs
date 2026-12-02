use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{self, DefinitionSource, Definitions};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Arg, Facts, Identities, Identity, NameSource, Names, Registration, State};
use native_politics::focus::{self, DATASET, FOCUS};
use native_politics::national_focus;
use replay_data::rows::{CompletedFocusRow, FocusRow, TableId, TagNameRow};
use timeline::Span;
use views::{Beside, OptionValue, Population, Program, Side};
use widget_card::col;
use widget_core::model::{Cell, Paint, RowKey};
use widget_core::{Text, TextValue};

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
        Ok(self.0.get(key).map(|text| (*text).to_owned()))
    }

    fn format(&self, key: &str, _: &[(&str, Arg<'_>)]) -> Result<Option<String>, String> {
        self.lookup(key)
    }

    fn digest(&self, _: &mut definitions::Hasher) {}
}

struct Content;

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

    fn digest(&self, _: &mut definitions::Hasher) {}
}

fn token(text: &str) -> Option<Vec<u8>> {
    Some(text.as_bytes().to_vec())
}

fn done(country: u32, ordinal: u32, text: &str) -> CompletedFocusRow {
    CompletedFocusRow { country, ordinal, token: text.as_bytes().to_vec() }
}

fn campaign() -> Campaign {
    let rec = recording(1, |s, ord| {
        let h = i64::from(ord);
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
        let krr = match ord {
            0..=2 => FocusRow { country: KRR, tree: token("synth_tree"), current: token("synth_focus_charter"), continuous: None, progress: (h + 1) * 100_000, paused: 0, completed_count: 1 },
            3..=5 => FocusRow { country: KRR, tree: token("synth_tree"), current: token("synth_focus_bridge"), continuous: None, progress: (h - 2) * 100_000, paused: 0, completed_count: 2 },
            _ => FocusRow { country: KRR, tree: token("synth_tree"), current: None, continuous: None, progress: 0, paused: 0, completed_count: 3 },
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
    });
    Campaign {
        recording: rec,
        stretches: vec![(0, 0, 7), (0, 10, 13)],
        span: Span::new(0, 13).unwrap(),
        facts: Facts {
            identities: Arc::new(identities()),
            names: Arc::new(Names::with_source(Arc::new(Localised(BTreeMap::from([("synth_focus_charter_title", "Grand Charter"), ("synth_focus_bridge_title", "Bridge Plan")]))))),
            definitions: Arc::new(Definitions::with_source(Arc::new(Content))),
            ..Facts::default()
        },
        witnessed: BTreeMap::new(),
    }
}

fn states(campaign: &Campaign) -> BTreeMap<i32, State> {
    bake::testing::states(campaign, Registration::Chain(&DATASET), &FOCUS.instance(FOCUS.defaults()))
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
    let at4 = &states[&4];
    assert_eq!(words(cell(at4, "KRR#0/current", focus::NAME_AT)).as_deref(), Some("Bridge Plan"), "named through the recording's focus definitions");
    assert_eq!(number(cell(at4, "KRR#0/current", focus::ROLE_AT)), Some(focus::CURRENT));
    assert_eq!(number(cell(at4, "KRR#0/current", focus::PROGRESS_AT)), Some(2), "days of progress as recorded");
    assert_eq!(number(cell(at4, "KRR#0/current", focus::LISTED_AT)), Some(2));
    assert_eq!(number(cell(at4, "KRR#0/done/1", focus::COMPLETED_AT)), Some(3), "a focus first listed after a list read the hour before was completed by that hour");
    assert_eq!(why(cell(at4, "KRR#0/done/0", focus::COMPLETED_AT)).as_deref(), Some(focus::UNDATED), "a focus complete when the list was first read has no date");
    assert_eq!(words(cell(at4, "KRR#0/done/0", focus::NAME_AT)).as_deref(), Some("synth_focus_start"), "a focus not in the definitions is shown by its key");
    assert!(states[&5].missing.as_deref().is_some_and(|why| why.starts_with("National focuses are not known at this hour")), "an unread hour is refused, naming why");
    let at6 = &states[&6];
    assert_eq!(why(cell(at6, "KRR#0/done/2", focus::COMPLETED_AT)).as_deref(), Some(focus::UNDATED), "a focus completed while the list was not read has no date");
    assert_eq!(number(cell(at6, "KRR#0/done/1", focus::COMPLETED_AT)), Some(3), "a date read before an unread hour is kept");
    assert_eq!(why(cell(at6, "KRR#0/current", focus::NAME_AT)).as_deref(), Some(focus::NONE_IN_PROGRESS));
    assert_eq!(number(cell(at4, "MNN#1/current", focus::ROLE_AT)), Some(focus::CONTINUOUS));
    assert_eq!(why(cell(at4, "MNN#1/current", focus::LISTED_AT)).as_deref(), Some(focus::INCOMPLETE), "a list shorter than its count is not given");
    assert!(at4.table.position(&RowKey::from("MNN#1/done/0")).is_none());
    assert_eq!(states[&10].missing, None, "the first recorded hour after a session gap is not refused");
    assert_eq!(why(cell(&states[&10], "KRR#0/done/1", focus::COMPLETED_AT)).as_deref(), Some(focus::UNDATED), "a new stretch does not carry dates across the session gap");
}

fn card(campaign: &Campaign, tag: Option<&str>, hour: i32) -> Result<widget_core::model::Valid<widget_card::CardModel>, String> {
    let view = &national_focus::DEFAULT;
    let options = view.options(tag.map(|tag| ("country".to_owned(), OptionValue::Country(Some(Arc::from(tag)))))).unwrap();
    let countries = bake::testing::states(campaign, Registration::Chain(&dataset::countries::DATASET), &dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults()));
    let sides = [Side::Read(Arc::new(countries[&hour].clone()))];
    let beside = Beside::new(view.beside(), &sides);
    let Program::Stamped(views::Stamped::Card(card)) = view.program else { panic!("a card program") };
    card(&options, &states(campaign)[&hour], &Population::default(), &beside, hour)
}

#[test]
fn national_focus_card_shows_the_focus_in_progress_then_completed_focuses_newest_first() {
    assert_eq!(national_focus::DEFAULT.hosted(), Ok(()));
    let campaign = campaign();
    assert_eq!(card(&campaign, None, 4).err().as_deref(), Some(national_focus::CHOOSE));
    let model = card(&campaign, Some("KRR"), 4).unwrap();
    let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
    let at = |key: &str, column: &str| model.rows.cell(model.rows.position(&RowKey::from(key)).unwrap_or_else(|| panic!("no row {key}: {keys:?}")), model.rows.column(column).unwrap()).clone();
    assert_eq!(words(&at("KRR#0/current", col::TITLE)).as_deref(), Some("Bridge Plan"));
    assert_eq!(words(&at("KRR#0/current", col::STATE)).as_deref(), Some("In progress"));
    assert_eq!(words(&at("KRR#0/current", col::DETAIL)).as_deref(), Some("Day 3"));
    assert_eq!(why(&at("KRR#0/current", col::FIGURE)).as_deref(), Some(national_focus::NO_DURATION), "days left need the focus's duration");
    let charter = keys.iter().position(|k| *k == "KRR#0/done/1").unwrap();
    let start = keys.iter().position(|k| *k == "KRR#0/done/0").unwrap();
    let undated = keys.iter().position(|k| *k == "undated").expect("a section for undated focuses");
    assert!(charter < undated && undated < start, "dated focuses first, then the undated section: {keys:?}");
    assert_eq!(at("KRR#0/done/1", col::DATE), Cell::Int(3));

    let continuous = card(&campaign, Some("MNN"), 4).unwrap();
    let at = |key: &str, column: &str| continuous.rows.cell(continuous.rows.position(&RowKey::from(key)).unwrap(), continuous.rows.column(column).unwrap()).clone();
    assert_eq!(words(&at("MNN#1/current", col::STATE)).as_deref(), Some("Continuous focus"));
    assert_eq!(why(&at("completed", col::NONE)).as_deref(), Some(focus::INCOMPLETE), "a list not recorded whole is said, not shown empty");
    assert!(card(&campaign, Some("KRR"), 5).err().is_some_and(|why| why.starts_with("National focuses are not known")));
}

#[test]
fn politics_focus_holds_the_bakes_property_and_its_pin() {
    let campaign = campaign();
    let instance = FOCUS.instance(FOCUS.defaults());
    bake::testing::check_dataset(&campaign, Registration::Chain(&DATASET), &instance, &[4, 11]).unwrap();
    bake::carried::check_dataset(&campaign, Registration::Chain(&DATASET), &instance, &[4, 11]).unwrap();
    bake::testing::assert_pin(&campaign, Registration::Chain(&DATASET), &instance, &[4, 11], 1, "5418 bytes 8e38d29a9dc15553ec6b028b53fa5e149cbb1f588b8254d029b7ee7d4b0a324d");
}
