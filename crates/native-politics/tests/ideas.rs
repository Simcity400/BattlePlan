use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{self, DefinitionSource, Definitions};
use dataset::stream::{Dark, Decoder};
use dataset::stream_out::HistoryOut;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Arg, Facts, Identities, Identity, NameSource, Names, Registration, State};
use native_politics::idea_timelines::{IDEA_TIMELINE, SPIRIT_HISTORY};
use native_politics::ideas::{self, ACTIVE, ACTIVE_DATASET, DATASET, IDEAS, NAMES, NAMES_DATASET, idea_of, run_key};
use native_politics::national_spirits;
use replay_data::rows::{ActiveIdeaRow, HiredAdvisorRow, TableId, TagHolderRow, TagNameRow};
use timeline::Span;
use views::{Beside, Gain, OptionValue, Population, Program, Side, Slice, Window};
use widget_card::col;
use widget_core::model::{Cell, Paint, RowKey};
use widget_core::{Text, TextValue};
use widget_timeline::{L, R, Since, kind_of};

const KRR: u32 = 100;
const MNN: u32 = 101;
const QRR: u32 = 106;

fn identities() -> Identities {
    let mut ids = Identities::default();
    ids.known(0, 100);
    for (tag, name, index) in [("KRR", "Korr Republic", 0), ("MNN", "Menn Directorate", 1), ("QRR", "Qorr Union", 2)] {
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

fn names() -> Names {
    Names::with_source(Arc::new(Localised(BTreeMap::from([
        ("synth_law_open_name", "Open Ledger"),
        ("synth_spirit_rain_name", "Rain Spirit"),
        ("synth_spirit_dawn_name", "Dawn Spirit"),
        ("synth_design_name", "Design Bureau"),
        ("synth_cat_laws", "Ledger Laws"),
        ("synth_slot_ledger", "Ledger"),
        ("synth_cat_design", "Bureaus"),
        ("synth_slot_design", "Design Seat"),
        ("synth_cat_council", "Council"),
        ("synth_seat_civic", "Civic Seat"),
    ]))))
}

struct Content;

impl DefinitionSource for Content {
    fn idea(&self, token: &str) -> Result<Option<definitions::Idea>, String> {
        let idea = |name_key: Option<&str>, law, slot: &str| Ok(Some(definitions::Idea { name_key: name_key.map(str::to_owned), law, slot: slot.to_owned() }));
        match token {
            "synth_law_open" => idea(Some("synth_law_open_name"), true, "synth_slot_ledger"),
            "synth_spirit_rain" => idea(Some("synth_spirit_rain_name"), false, "synth_country"),
            "synth_spirit_dawn" => idea(Some("synth_spirit_dawn_name"), false, "synth_country"),
            "synth_spirit_mill" => idea(None, false, "synth_country"),
            "synth_idea_design" => idea(Some("synth_design_name"), false, "synth_slot_design"),
            _ => Ok(None),
        }
    }

    fn idea_category(&self, slot: &str) -> Result<Option<String>, String> {
        Ok(match slot {
            "synth_slot_ledger" => Some("synth_cat_laws".to_owned()),
            "synth_slot_design" => Some("synth_cat_design".to_owned()),
            "synth_seat_civic" => Some("synth_cat_council".to_owned()),
            _ => None,
        })
    }

    fn decision(&self, _: &str) -> Result<Option<definitions::Decision>, String> {
        Ok(None)
    }

    fn focus(&self, _: &str) -> Result<Option<definitions::Focus>, String> {
        Ok(None)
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

fn held(country: u32, ordinal: u32, token: &str) -> ActiveIdeaRow {
    ActiveIdeaRow { country, ordinal, token: token.as_bytes().to_vec() }
}

fn ideas_at(hour: u32) -> Vec<ActiveIdeaRow> {
    let mut rows = vec![held(KRR, 0, "synth_law_open"), held(KRR, 3, "synth_mystery"), held(MNN, 0, "synth_idea_design")];
    if hour < 5 {
        rows.push(held(KRR, 1, "synth_spirit_rain"));
    }
    if hour >= 3 {
        rows.push(held(KRR, 2, "synth_spirit_mill"));
    }
    if hour >= 7 {
        rows.push(held(KRR, 4, "synth_spirit_dawn"));
    }
    if hour >= 12 {
        rows.retain(|row| row.country != KRR);
        rows.push(held(QRR, 0, "synth_spirit_rain"));
    }
    rows
}

fn campaign() -> Campaign {
    let rec = recording(1, |s, ord| {
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }, TagNameRow { number: 2, tag: b"QRR".to_vec() }]);
        let slot0 = if ord >= 12 { holder("QRR", 2, 0, QRR) } else { holder("KRR", 0, 0, KRR) };
        let holders: Vec<TagHolderRow> = vec![slot0, holder("MNN", 1, 1, MNN)];
        snapshot(s, TableId::TagHolders, &holders);
        if ord != 6 {
            snapshot(s, TableId::ActiveIdeas, &ideas_at(ord));
        }
        let advisors = if (2..12).contains(&ord) { vec![HiredAdvisorRow { country: KRR, ordinal: 0, character: 7, idea: b"synth_adv_kestrel".to_vec(), slot: b"synth_seat_civic".to_vec() }] } else { Vec::new() };
        snapshot(s, TableId::HiredAdvisors, &advisors);
    });
    let stretches = vec![(0, 0, 7), (0, 10, 13)];
    let tenures = dataset::tenures::Tenures::read(&rec, &stretches);
    Campaign {
        recording: rec,
        stretches,
        span: Span::new(0, 13).unwrap(),
        facts: Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(Content))), tenures: Arc::new(tenures), ..Facts::default() },
        witnessed: BTreeMap::new(),
    }
}

fn states(campaign: &Campaign, registration: Registration, descriptor: &'static dataset::Descriptor) -> BTreeMap<i32, State> {
    bake::testing::states(campaign, registration, &descriptor.instance(descriptor.defaults()))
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

fn key(slot: u32, token: &str) -> u64 {
    run_key(slot, idea_of(token))
}

#[test]
fn politics_ideas_run_per_holder_slot_and_idea_through_ends_blind_hours_gaps_and_a_new_holder() {
    let campaign = campaign();
    let history = bake::testing::history(&campaign, Registration::Stream(&DATASET), &IDEAS.instance(IDEAS.defaults()));
    let open = |hour: i32| history.at(hour).open.iter().map(|run| run.key).collect::<std::collections::BTreeSet<_>>();
    let at4 = open(4);
    for token in ["synth_law_open", "synth_spirit_rain", "synth_spirit_mill", "synth_mystery", "synth_adv_kestrel"] {
        assert!(at4.contains(&key(0, token)), "{token} is a run of slot 0 at hour 4");
    }
    assert!(at4.contains(&key(1, "synth_idea_design")), "an idea of another slot is its own run");
    let mill = history.at(4).open.iter().find(|run| run.key == key(0, "synth_spirit_mill")).unwrap();
    assert_eq!((mill.start, mill.held_before, mill.lane), (3, false, 0), "a run begins at the hour its idea is first held, laned by the holder slot");
    let rain = history.at(4).open.iter().find(|run| run.key == key(0, "synth_spirit_rain")).unwrap();
    assert!(rain.held_before, "an idea held at the first hour was held before it");
    assert!(!open(5).contains(&key(0, "synth_spirit_rain")), "an idea no longer held ends its run");
    assert!(matches!(history.at(6).dark, Some(Dark::Blind(ref why)) if why.contains("Ideas are not known at this hour")), "an hour whose ideas are not complete is dark, naming why: {:?}", history.at(6).dark);
    assert!(matches!(history.at(8).dark, Some(Dark::Gap(_))), "an hour no session recorded is a gap");
    let at13 = open(13);
    assert!(at13.contains(&key(0, "synth_spirit_rain")), "the slot's new holder's idea is a run of the same slot");
    assert!(!at13.contains(&key(0, "synth_law_open")), "the old holder's ideas end with its holding");
}

#[test]
fn politics_idea_names_and_active_ideas_name_classify_and_date_each_holding() {
    let campaign = campaign();
    let named = states(&campaign, Registration::Chain(&NAMES_DATASET), &NAMES);
    let at4 = &named[&4];
    let row = |token: &str| format!("#{}", idea_of(token));
    assert_eq!(words(cell(at4, &row("synth_law_open"), ideas::NAME_AT)).as_deref(), Some("Open Ledger"));
    assert_eq!(words(cell(at4, &row("synth_law_open"), ideas::KIND_AT)).as_deref(), Some(ideas::LAW));
    assert_eq!(words(cell(at4, &row("synth_law_open"), ideas::CATEGORY_AT)).as_deref(), Some("Ledger Laws"));
    assert_eq!(words(cell(at4, &row("synth_law_open"), ideas::SLOT_AT)).as_deref(), Some("Ledger"));
    assert_eq!(words(cell(at4, &row("synth_spirit_rain"), ideas::KIND_AT)).as_deref(), Some(ideas::SPIRIT));
    assert_eq!(why(cell(at4, &row("synth_spirit_rain"), ideas::KIND_AT)).as_deref(), Some(ideas::SPIRIT_TYPE_UNREAD), "a spirit is partial while category types are not read");
    assert_eq!(words(cell(at4, &row("synth_spirit_mill"), ideas::NAME_AT)).as_deref(), Some("synth_spirit_mill"));
    assert_eq!(why(cell(at4, &row("synth_spirit_mill"), ideas::NAME_AT)).as_deref(), Some(ideas::NAMED_BY_COUNTRY), "a name the holder's look decides is the key, partial");
    assert_eq!(why(cell(at4, &row("synth_mystery"), ideas::KIND_AT)).as_deref(), Some(ideas::NOT_IN_CONTENT));
    assert_eq!(words(cell(at4, &row("synth_adv_kestrel"), ideas::KIND_AT)).as_deref(), Some(ideas::ADVISOR));
    assert_eq!(words(cell(at4, &row("synth_adv_kestrel"), ideas::SLOT_AT)).as_deref(), Some("Civic Seat"));
    assert_eq!(why(cell(at4, &row("synth_adv_kestrel"), ideas::NAME_AT)).as_deref(), Some(ideas::ADVISOR_NAME));
    assert_eq!(words(cell(at4, &row("synth_idea_design"), ideas::KIND_AT)).as_deref(), Some(ideas::SLOTTED));
    assert!(named[&6].table.position(&RowKey::from(row("synth_spirit_rain").as_str())).is_some(), "a name read once stays through an unread hour and after the idea ends");
    assert!(named[&6].missing.is_none());

    let active = states(&campaign, Registration::Chain(&ACTIVE_DATASET), &ACTIVE);
    let held = |hour: i32, token: &str| format!("{}#0/{}", if hour >= 12 { "QRR" } else { "KRR" }, idea_of(token));
    assert_eq!((number(cell(&active[&4], &held(4, "synth_spirit_rain"), ideas::SINCE_AT)), number(cell(&active[&4], &held(4, "synth_spirit_rain"), ideas::HELD_BEFORE_AT))), (Some(0), Some(1)));
    assert_eq!((number(cell(&active[&4], &held(4, "synth_spirit_mill"), ideas::SINCE_AT)), number(cell(&active[&4], &held(4, "synth_spirit_mill"), ideas::HELD_BEFORE_AT))), (Some(3), Some(0)));
    assert!(active[&5].table.position(&RowKey::from(held(5, "synth_spirit_rain").as_str())).is_none(), "an idea no longer held has no row");
    assert!(active[&6].missing.as_deref().is_some_and(|why| why.starts_with("Ideas are not known at this hour")), "an unread hour is refused, naming why");
    assert_eq!(number(cell(&active[&7], &held(7, "synth_spirit_mill"), ideas::SINCE_AT)), Some(3), "a holding read on both sides of an unread hour keeps its start");
    assert_eq!((number(cell(&active[&7], &held(7, "synth_spirit_dawn"), ideas::SINCE_AT)), number(cell(&active[&7], &held(7, "synth_spirit_dawn"), ideas::HELD_BEFORE_AT))), (Some(7), Some(1)), "an idea first seen after an unread hour was held before");
    assert_eq!(active[&10].missing, None, "the first recorded hour after a session gap is not refused");
    assert_eq!(number(cell(&active[&10], &held(10, "synth_spirit_mill"), ideas::HELD_BEFORE_AT)), Some(1), "a new stretch begins every holding as held before");
    assert_eq!(number(cell(&active[&13], &held(13, "synth_spirit_rain"), ideas::SINCE_AT)), Some(12), "the slot's new holder's idea is its own holding");
    assert!(active[&13].table.rows().iter().all(|row| !row.key.as_str().starts_with("KRR")), "the old holder's ideas leave with it");
}

fn countries(campaign: &Campaign, hour: i32) -> State {
    states(campaign, Registration::Chain(&dataset::countries::DATASET), &dataset::countries::COUNTRIES)[&hour].clone()
}

fn card(campaign: &Campaign, tag: Option<&str>, hour: i32) -> Result<widget_core::model::Valid<widget_card::CardModel>, String> {
    let active = states(campaign, Registration::Chain(&ACTIVE_DATASET), &ACTIVE);
    let view = &national_spirits::DEFAULT;
    let options = view.options(tag.map(|tag| ("country".to_owned(), OptionValue::Country(Some(Arc::from(tag)))))).unwrap();
    let sides = [Side::Read(Arc::new(countries(campaign, hour)))];
    let beside = Beside::new(view.beside(), &sides);
    let Program::Stamped(views::Stamped::Card(card)) = view.program else { panic!("a card program") };
    card(&options, &active[&hour], &Population::default(), &beside, hour)
}

#[test]
fn national_spirits_card_lists_the_chosen_countrys_spirits_with_since_and_keeps_partial_reasons() {
    assert_eq!(national_spirits::DEFAULT.hosted(), Ok(()));
    let campaign = campaign();
    assert_eq!(card(&campaign, None, 4).err().as_deref(), Some(national_spirits::CHOOSE));
    let model = card(&campaign, Some("KRR"), 4).unwrap();
    let keys: Vec<String> = model.rows.rows().iter().map(|r| r.key.as_str().to_owned()).collect();
    let id = |token: &str| format!("KRR#0/{}", idea_of(token));
    let rain = keys.iter().position(|k| *k == id("synth_spirit_rain")).expect("the spirit held at the first hour");
    let mill = keys.iter().position(|k| *k == id("synth_spirit_mill")).expect("the spirit taken at hour 3");
    assert!(keys.contains(&id("synth_mystery")), "an idea whose category is not known is listed, as the old view did");
    assert!(!keys.contains(&id("synth_law_open")) && !keys.contains(&id("synth_adv_kestrel")), "laws and advisors are not spirits: {keys:?}");
    assert!(rain < mill, "the earliest begun first");
    let at = |key: &str, column: &str| model.rows.cell(model.rows.position(&RowKey::from(key)).unwrap(), model.rows.column(column).unwrap()).clone();
    assert_eq!(words(&at(&id("synth_spirit_rain"), col::TITLE)).as_deref(), Some("Rain Spirit"));
    assert!(words(&at(&id("synth_spirit_rain"), col::FIGURE)).is_some_and(|f| f.starts_with("Held before")));
    assert!(words(&at(&id("synth_spirit_mill"), col::FIGURE)).is_some_and(|f| f.starts_with("Active since")));
    assert_eq!(why(&at(&id("synth_spirit_mill"), col::TITLE)).as_deref(), Some(ideas::NAMED_BY_COUNTRY));
    assert_eq!(why(&at(&id("synth_spirit_rain"), col::SUB)).as_deref(), Some(ideas::SPIRIT_TYPE_UNREAD), "the reason a spirit is listed as one is kept");
    let none = card(&campaign, Some("MNN"), 4).unwrap();
    assert_eq!(words(&none.rows.cell(none.rows.position(&RowKey::from("none")).unwrap(), none.rows.column(col::NONE).unwrap()).clone()).as_deref(), Some(national_spirits::NONE));
    assert!(card(&campaign, Some("KRR"), 6).err().is_some_and(|why| why.starts_with("Ideas are not known at this hour")));
    assert_eq!(card(&campaign, Some("KZZ"), 4).err().as_deref(), Some("No country holds KZZ at this hour."));
}

fn slot_tokens(hour: i32) -> std::collections::BTreeSet<(u32, String)> {
    let mut tokens: std::collections::BTreeSet<(u32, String)> = ideas_at(u32::try_from(hour).unwrap()).iter().map(|row| (u32::from(row.country == MNN), String::from_utf8(row.token.clone()).unwrap())).collect();
    if (2..12).contains(&hour) {
        tokens.insert((0, "synth_adv_kestrel".to_owned()));
    }
    tokens
}

fn gains() -> Vec<(i32, Gain)> {
    let mut out = HistoryOut::new();
    let mut decoder = Decoder::default();
    let mut before: std::collections::BTreeSet<(u32, String)> = std::collections::BTreeSet::new();
    (0..=13)
        .map(|hour| {
            out.begin(hour);
            if hour == 6 || (8..=9).contains(&hour) {
                out.dark(if hour == 6 { Dark::Blind(Arc::from("Ideas are not known at this hour: synthetic")) } else { Dark::Gap(Arc::from("no session")) });
                before.clear();
            } else {
                let was_dark = out.lit();
                let now = slot_tokens(hour);
                for (slot, token) in before.difference(&now) {
                    out.absent(key(*slot, token));
                }
                for (slot, token) in &now {
                    out.present(key(*slot, token), u64::from(*slot), 0, !was_dark && !before.contains(&(*slot, token.clone())));
                }
                before = now;
            }
            let mut bytes = Vec::new();
            if hour == 0 {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, Gain::History { hour, records: decoder.hour(hour, &bytes).unwrap() })
        })
        .collect()
}

fn timeline(campaign: &Campaign, view: &'static views::View, tag: &str, hour: i32) -> (widget_core::model::Valid<widget_timeline::TimelineModel>, views::Options, Vec<Side>) {
    let holders = states(campaign, Registration::Chain(&dataset::holders::DATASET), &dataset::holders::HOLDERS);
    let names = states(campaign, Registration::Chain(&NAMES_DATASET), &NAMES);
    let sides = vec![Side::Read(Arc::new(holders[&hour].clone())), Side::Read(Arc::new(names[&hour].clone()))];
    let options = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from(tag))))]).unwrap();
    let window = Window::new(views::Base::History { from: 0 }, 0, 13, gains());
    let beside = Beside::new(view.beside(), &sides);
    let Program::Timeline(stepping) = view.program else { panic!("a timeline program") };
    let model = (stepping.project)(&options, &Slice { window, through: hour }, &beside, hour).unwrap();
    (model, options, sides)
}

fn lane_name(model: &widget_timeline::TimelineModel, key: &str) -> Option<String> {
    let at = model.lanes.position(&RowKey::from(key)).unwrap_or_else(|| panic!("no lane {key}; have {:?}", model.lanes.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>()));
    words(model.lanes.cell(at, L::Name.at()))
}

#[test]
fn spirit_history_follows_the_chosen_country_through_its_slot_and_names_ended_spirits() {
    assert_eq!(SPIRIT_HISTORY.hosted(), Ok(()));
    let campaign = campaign();
    let (model, options, sides) = timeline(&campaign, &SPIRIT_HISTORY, "KRR", 13);
    let lanes: Vec<&str> = model.lanes.rows().iter().map(|r| r.key.as_str()).collect();
    let rain = format!("idea:{}", idea_of("synth_spirit_rain"));
    assert_eq!(lane_name(&model, &rain).as_deref(), Some("Rain Spirit"), "an ended spirit is named: {lanes:?}");
    assert!(lanes.contains(&format!("idea:{}", idea_of("synth_spirit_mill")).as_str()));
    assert!(!lanes.contains(&format!("idea:{}", idea_of("synth_law_open")).as_str()), "a law is no spirit");
    let rain_runs: Vec<_> = model.runs.rows().filter(|row| row.cells[R::Lane.at()] == Cell::Key(RowKey::from(rain.as_str()))).collect();
    assert_eq!(rain_runs.len(), 1, "the new holder's rain spirit in the same slot is not the chosen country's");
    assert_eq!(rain_runs[0].cells[R::End.at()], Cell::Int(4), "the spirit ended when it was no longer held");
    assert_eq!(rain_runs[0].cells[R::Since.at()], Cell::Int(widget_timeline::tag(widget_timeline::SINCES, &Since::HeldBefore)));
    assert!(model.spec.0.gaps.iter().any(|g| g.first == 12 && g.reason.as_str().contains("KRR held no slot")), "the hours the country held no slot are a named gap");
    assert!(model.spec.0.gaps.iter().any(|g| g.first == 6 && g.last == Some(6)), "the unread hour is a gap");

    let beside = Beside::new(SPIRIT_HISTORY.beside(), &sides);
    let Program::Timeline(stepping) = SPIRIT_HISTORY.program else { panic!("a timeline program") };
    let window = Window::new(views::Base::History { from: 0 }, 0, 13, gains());
    let mut stepped = (stepping.project)(&options, &Slice { window: Arc::clone(&window), through: 11 }, &beside, 11).unwrap();
    (stepping.step)(&options, &Slice { window, through: 13 }, &beside, &mut stepped, &gains(), 13).unwrap();
    assert_eq!(*stepped, *model, "stepping matches projection");
}

#[test]
fn idea_timeline_groups_laws_advisors_and_slotted_ideas_by_category_and_slot() {
    assert_eq!(IDEA_TIMELINE.hosted(), Ok(()));
    let campaign = campaign();
    let (model, ..) = timeline(&campaign, &IDEA_TIMELINE, "KRR", 7);
    assert_eq!(lane_name(&model, "category:Ledger Laws").as_deref(), Some("Ledger Laws"));
    assert_eq!(kind_of(&model.lanes.rows()[model.lanes.position(&RowKey::from("category:Ledger Laws")).unwrap()]), Some(widget_timeline::Kind::Group));
    assert_eq!(lane_name(&model, "slot:Ledger Laws/Ledger#0").as_deref(), Some("Ledger"));
    assert_eq!(lane_name(&model, "slot:Council/Civic Seat#0").as_deref(), Some("Civic Seat"), "an advisor fills its seat");
    assert!(model.lanes.rows().iter().all(|row| !row.key.as_str().contains("idea:")), "spirits are not in the idea timeline");
    let law = model.runs.rows().find(|row| row.cells[R::Lane.at()] == Cell::Key(RowKey::from("slot:Ledger Laws/Ledger#0"))).expect("the law's run");
    assert_eq!(words(&law.cells[R::Label.at()]).as_deref(), Some("Open Ledger"));
    let advisor = model.runs.rows().find(|row| row.cells[R::Lane.at()] == Cell::Key(RowKey::from("slot:Council/Civic Seat#0"))).expect("the advisor's run");
    assert_eq!(advisor.cells[R::Start.at()], Cell::Int(2));
}

#[test]
fn politics_ideas_holds_the_bakes_property_and_its_pin() {
    let campaign = campaign();
    let instance = IDEAS.instance(IDEAS.defaults());
    bake::testing::check_dataset(&campaign, Registration::Stream(&DATASET), &instance, &[4, 11]).unwrap();
    bake::testing::assert_pin(&campaign, Registration::Stream(&DATASET), &instance, &[4, 11], 1, "958 bytes 5eb1e97c967cba80f03dd3b3b6ae85d46c55e042d5a5ca15a7265a9d31e4499f");
}

#[test]
fn politics_idea_names_holds_the_bakes_property_and_its_pin() {
    let campaign = campaign();
    let instance = NAMES.instance(NAMES.defaults());
    bake::testing::check_dataset(&campaign, Registration::Chain(&NAMES_DATASET), &instance, &[4, 11]).unwrap();
    bake::carried::check_dataset(&campaign, Registration::Chain(&NAMES_DATASET), &instance, &[4, 11]).unwrap();
    bake::testing::assert_pin(&campaign, Registration::Chain(&NAMES_DATASET), &instance, &[4, 11], 1, "9042 bytes d395f961282710472592091e0642b71922c4c358cdca2a594ecb50ca061e35a8");
}

#[test]
fn politics_active_ideas_holds_the_bakes_property_and_its_pin() {
    let campaign = campaign();
    let instance = ACTIVE.instance(ACTIVE.defaults());
    bake::testing::check_dataset(&campaign, Registration::Chain(&ACTIVE_DATASET), &instance, &[4, 11]).unwrap();
    bake::carried::check_dataset(&campaign, Registration::Chain(&ACTIVE_DATASET), &instance, &[4, 11]).unwrap();
    bake::testing::assert_pin(&campaign, Registration::Chain(&ACTIVE_DATASET), &instance, &[4, 11], 1, "10557 bytes 11a3290ebb7285e68412c24ce84bddf9bb0cea465e9051b0cac290efe2d390f3");
}
