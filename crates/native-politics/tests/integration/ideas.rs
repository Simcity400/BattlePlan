use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{self, DefinitionSource, Definitions};
use dataset::stream::{Dark, Decoder};
use dataset::stream_out::HistoryOut;
use dataset::testing::{Campaign, holder, recording, snapshot, snapshot_in_part};
use dataset::{Arg, Dataset, Facts, Fold, Hour, Identities, Identity, Instance, NameSource, Names, Registration, State};
use native_politics::advisor_modifiers::{self, ADVISOR_MODIFIERS};
use native_politics::idea_timelines::{CATEGORY_CHOICES, IDEA_TIMELINE, SPIRIT_HISTORY};
use native_politics::ideas::{self, ACTIVE, ACTIVE_DATASET, CATEGORIES, CATEGORIES_DATASET, DATASET, IDEAS, NAMES, NAMES_DATASET, idea_of, run_key};
use native_politics::national_spirits;
use replay_data::rows::{
    ActiveIdeaRow, AdvisorModifierCache, AdvisorRoleRow, CachedModifier, CharacterRow, CountryAppearanceRow, HiredAdvisorRow, LexicalTokenRow, ModifierDefinitionRow, Recorded,
    SimulationFeatureRow, TableId, TagHolderRow, TagNameRow,
};
use timeline::Span;
use views::{Beside, Gain, OptionValue, Population, Program, Side, Slice, Window};
use widget_models::card::col;
use widget_data::model::{Cell, Paint, RowKey};
use widget_data::{Text, TextValue};
use widget_models::timeline::{L, R, Since, kind_of};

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

fn names() -> Names {
    Names::with_source(Arc::new(Localised(BTreeMap::from([
        ("synth_law_open_name", "Open Ledger"),
        ("synth_spirit_rain_name", "Rain Spirit"),
        ("synth_spirit_rain_desc", "Keeps the reservoirs full."),
        ("synth_spirit_dawn_name", "[ROOT.GetAdjective] Dawn"),
        ("KRR_REFORM_synth_spirit_mill", "Korr Mill Charter"),
        ("synth_design_name", "Design Bureau"),
        ("synth_hidden_flag_name", "Hidden Flag"),
        ("KRR_kestrel_name", "Kestrel Vance"),
        ("synth_country", "National Spirits"),
        ("synth_hidden_cat", "Hidden"),
        ("synth_cat_laws", "Ledger Laws"),
        ("synth_slot_ledger", "Ledger"),
        ("synth_slot_trade", "Trade"),
        ("synth_cat_design", "Bureaus"),
        ("synth_slot_design", "Design Seat"),
        ("synth_cat_council", "Council"),
        ("synth_seat_civic", "Civic Seat"),
        ("MODIFIER_ZPLANNING", "Planning Speed"),
        ("synth_hc_tip", "Commands from the rear"),
    ]))))
}

struct Adjectives;

impl dataset::ScriptedSource for Adjectives {
    fn expand(&self, scope: dataset::Scope<'_>, hour: i32, key: &str, text: &str) -> Result<String, String> {
        let adjective = match scope {
            dataset::Scope::Tag("KRR") => "Korran",
            dataset::Scope::Tag("QRR") => "Qorran",
            dataset::Scope::Tag("MNN") if hour < 9 => "Mennish",
            _ => return Err(format!("localisation {key}: no country holds {scope:?} at hour {hour}")),
        };
        Ok(text.replace("[ROOT.GetAdjective]", adjective))
    }
}

struct Content;

impl Content {
    fn categories() -> Vec<definitions::IdeaCategory> {
        vec![
            definitions::IdeaCategory {
                token: "synth_country".to_owned(),
                kind: Some("national_spirit".to_owned()),
                hidden: false,
                politics_tab: true,
                slots: Vec::new(),
            },
            definitions::IdeaCategory {
                token: "synth_hidden_cat".to_owned(),
                kind: None,
                hidden: true,
                politics_tab: false,
                slots: Vec::new(),
            },
            definitions::IdeaCategory {
                token: "synth_cat_laws".to_owned(),
                kind: None,
                hidden: false,
                politics_tab: true,
                slots: vec![
                    definitions::IdeaSlot { token: "synth_slot_ledger".to_owned(), character: false, seats: 1 },
                    definitions::IdeaSlot { token: "synth_slot_trade".to_owned(), character: false, seats: 1 },
                ],
            },
            definitions::IdeaCategory {
                token: "synth_cat_design".to_owned(),
                kind: None,
                hidden: false,
                politics_tab: true,
                slots: vec![definitions::IdeaSlot { token: "synth_slot_design".to_owned(), character: false, seats: 1 }],
            },
            definitions::IdeaCategory {
                token: "synth_cat_council".to_owned(),
                kind: None,
                hidden: false,
                politics_tab: true,
                slots: vec![definitions::IdeaSlot { token: "synth_seat_civic".to_owned(), character: true, seats: 2 }],
            },
            definitions::IdeaCategory {
                token: "synth_cat_untold".to_owned(),
                kind: None,
                hidden: false,
                politics_tab: true,
                slots: vec![definitions::IdeaSlot { token: "synth_slot_untold".to_owned(), character: false, seats: 1 }],
            },
        ]
    }
}

impl DefinitionSource for Content {
    fn idea(&self, token: &str) -> Result<Option<definitions::Idea>, String> {
        let idea = |name_key: Option<&str>, law, slot: &str| Ok(Some(definitions::Idea { name_key: name_key.map(str::to_owned), law, slot: slot.to_owned() }));
        match token {
            "synth_law_open" => idea(Some("synth_law_open_name"), true, "synth_slot_ledger"),
            "synth_spirit_rain" => idea(Some("synth_spirit_rain_name"), false, "synth_country"),
            "synth_spirit_dawn" => idea(Some("synth_spirit_dawn_name"), false, "synth_country"),
            "synth_spirit_mill" => idea(None, false, "synth_country"),
            "synth_hidden_flag" => idea(Some("synth_hidden_flag_name"), false, "synth_hidden_cat"),
            "synth_idea_design" => idea(Some("synth_design_name"), false, "synth_slot_design"),
            "synth_hidden_unnamed" => idea(None, false, "synth_hidden_cat"),
            _ => Ok(None),
        }
    }

    fn idea_category(&self, slot: &str) -> Result<Option<String>, String> {
        Ok(match slot {
            "synth_slot_ledger" | "synth_slot_trade" => Some("synth_cat_laws".to_owned()),
            "synth_slot_design" => Some("synth_cat_design".to_owned()),
            "synth_seat_civic" => Some("synth_cat_council".to_owned()),
            _ => None,
        })
    }

    fn idea_name(&self, query: definitions::IdeaNameQuery<'_>) -> Result<Option<definitions::IdeaName>, String> {
        if query.token == "synth_spirit_mill" && query.cosmetic_tag == "KRR_REFORM" {
            return Ok(Some(definitions::IdeaName::Key("KRR_REFORM_synth_spirit_mill".to_owned())));
        }
        if query.token == "synth_hidden_unnamed" {
            return Ok(Some(definitions::IdeaName::Generated(String::new())));
        }
        Ok(None)
    }

    fn idea_categories(&self) -> Result<definitions::IdeaCategories, String> {
        Ok(definitions::IdeaCategories { categories: Self::categories(), gap: None })
    }

    fn idea_category_info(&self, name: &str) -> Result<Option<definitions::IdeaCategory>, String> {
        Ok(Self::categories().into_iter().find(|cat| cat.token == name || cat.slots.iter().any(|s| s.token == name)))
    }

    fn idea_icon(&self, token: &str, character: Option<&str>, _tag: Option<&str>) -> Result<Option<definitions::IconAsset>, String> {
        if character == Some("KRR_kestrel") {
            return Ok(Some(definitions::IconAsset::Texture("gfx/leaders/KRR/kestrel_small.dds".to_owned())));
        }
        Ok(match token {
            "synth_spirit_rain" => Some(definitions::IconAsset::Sprite("GFX_idea_synth_rain".to_owned())),
            "synth_law_open" => Some(definitions::IconAsset::Sprite("GFX_idea_synth_law_open".to_owned())),
            _ => None,
        })
    }

    fn idea_description_key(&self, token: &str) -> Result<Option<String>, String> {
        Ok(match token {
            "synth_spirit_rain" => Some("synth_spirit_rain_desc".to_owned()),
            _ => None,
        })
    }

    fn character_info(&self, script_token: &str) -> Result<Option<definitions::CharacterInfo>, String> {
        if script_token == "KRR_kestrel" {
            return Ok(Some(definitions::CharacterInfo {
                name_key: Ok(Some("KRR_kestrel_name".to_owned())),
                small_portrait: Ok(Some(definitions::IconAsset::Texture("gfx/leaders/KRR/kestrel_small.dds".to_owned()))),
            }));
        }
        Ok(None)
    }

    fn advisor_character(&self, _idea_token: &str) -> Result<Option<definitions::AdvisorRole>, String> {
        Ok(None)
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
    let mut rows = vec![
        held(KRR, 0, "synth_law_open"),
        held(KRR, 3, "synth_mystery"),
        held(KRR, 5, "synth_hidden_flag"),
        held(KRR, 6, "synth_hidden_unnamed"),
        held(MNN, 0, "synth_idea_design"),
    ];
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
    campaign_with(false)
}

fn campaign_with(renaming: bool) -> Campaign {
    campaign_of(renaming, None)
}

fn campaign_of(renaming: bool, tie: Option<bool>) -> Campaign {
    campaign_reading(renaming, tie, false)
}

fn campaign_reading(renaming: bool, tie: Option<bool>, hour_six_in_part: bool) -> Campaign {
    let rec = recording(1, |s, ord| {
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }, TagNameRow { number: 2, tag: b"QRR".to_vec() }]);
        let slot0 = if ord >= 12 { holder("QRR", 2, 0, QRR) } else { holder("KRR", 0, 0, KRR) };
        let holders: Vec<TagHolderRow> = vec![slot0, holder("MNN", 1, 1, MNN)];
        snapshot(s, TableId::TagHolders, &holders);
        snapshot(
            s,
            TableId::CountryAppearance,
            &[
                CountryAppearanceRow { country: KRR, cosmetic_tag: b"KRR_REFORM".to_vec(), ..CountryAppearanceRow::default() },
                CountryAppearanceRow { country: MNN, ..CountryAppearanceRow::default() },
                CountryAppearanceRow { country: QRR, ..CountryAppearanceRow::default() },
            ],
        );
        let mut characters = vec![CharacterRow { id: 7, country: KRR, name_token_id: if renaming && ord >= 4 { 43 } else { 42 }, token: Vec::new(), ..CharacterRow::default() }];
        let mut tokens = vec![LexicalTokenRow { token: 42, literal: b"KRR_kestrel".to_vec() }];
        if renaming && ord >= 4 {
            tokens.push(LexicalTokenRow { token: 43, literal: if ord >= 9 { b"KRR_osprey".to_vec() } else { b"KRR_falcon".to_vec() } });
        }
        if renaming && ord >= 5 {
            characters.push(CharacterRow { id: 9, country: MNN, name_token_id: 44, token: b"Unhired Name".to_vec(), ..CharacterRow::default() });
            tokens.push(LexicalTokenRow { token: 44, literal: b"MNN_heron".to_vec() });
        }
        snapshot(s, TableId::Characters, &characters);
        snapshot(s, TableId::LexicalTokens, &tokens);
        if ord != 6 {
            snapshot(s, TableId::ActiveIdeas, &ideas_at(ord));
        } else if hour_six_in_part {
            snapshot_in_part(s, TableId::ActiveIdeas, &ideas_at(ord));
        }
        let mut advisors = if (2..12).contains(&ord) { vec![HiredAdvisorRow { country: KRR, ordinal: 0, character: 7, idea: b"synth_adv_kestrel".to_vec(), slot: b"synth_seat_civic".to_vec() }] } else { Vec::new() };
        if let Some(reversed) = tie {
            advisors.push(HiredAdvisorRow { country: MNN, ordinal: 0, character: 8, idea: b"synth_adv_kestrel".to_vec(), slot: b"synth_slot_design".to_vec() });
            if reversed {
                advisors.reverse();
            }
        }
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
    dataset_fixtures::states(campaign, registration, &descriptor.instance(descriptor.defaults()))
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
    let history = dataset_fixtures::history(&campaign, Registration::Stream(&DATASET), &IDEAS.instance(IDEAS.defaults()));
    let open = |hour: i32| history.at(hour).open.iter().map(|run| run.key).collect::<std::collections::BTreeSet<_>>();
    let at4 = open(4);
    for token in ["synth_law_open", "synth_spirit_rain", "synth_spirit_mill", "synth_mystery", "synth_hidden_flag", "synth_adv_kestrel"] {
        assert!(at4.contains(&key(0, token)), "{token} is a run of slot 0 at hour 4");
    }
    assert!(at4.contains(&key(1, "synth_idea_design")), "an idea of another slot is its own run");
    let adv = history.at(4).open.iter().find(|run| run.key == key(0, "synth_adv_kestrel")).unwrap();
    assert_eq!(ideas::advisor_character_id(adv.id), Some(7), "advisor run carries its character id");
    let mill = history.at(4).open.iter().find(|run| run.key == key(0, "synth_spirit_mill")).unwrap();
    assert_eq!((mill.start, mill.held_before, mill.lane), (3, false, 0), "a run begins at the hour its idea is first held, laned by the holder slot");
    let rain = history.at(4).open.iter().find(|run| run.key == key(0, "synth_spirit_rain")).unwrap();
    assert!(rain.held_before, "an idea held at the first hour was held before it");
    assert!(!open(5).contains(&key(0, "synth_spirit_rain")), "an idea no longer held ends its run");
    assert!(matches!(history.at(6).dark, Some(Dark::Blind(ref why)) if why.contains("Ideas are")), "an hour whose ideas are not complete is dark, naming why: {:?}", history.at(6).dark);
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
    assert_eq!(words(cell(&named[&11], &row("synth_spirit_rain"), ideas::NAME_AT)).as_deref(), Some("Rain Spirit"), "a spirit that ended before a gap keeps its name, so a history can still name it");
    assert_eq!(words(cell(at4, &row("synth_law_open"), ideas::NAME_AT)).as_deref(), Some("Open Ledger"));
    assert_eq!(words(cell(at4, &row("synth_law_open"), ideas::KIND_AT)).as_deref(), Some(ideas::LAW));
    assert_eq!(words(cell(at4, &row("synth_law_open"), ideas::CATEGORY_AT)).as_deref(), Some("Ledger Laws"));
    assert_eq!(words(cell(at4, &row("synth_law_open"), ideas::SLOT_AT)).as_deref(), Some("Ledger"));
    assert_eq!(cell(at4, &row("synth_law_open"), ideas::NAMES_ART_AT), &Cell::Art(dataset::art::standing_in(dataset::art::IDEA_UNKNOWN, dataset::art::sprite("GFX_idea_synth_law_open", "Open Ledger"))));

    assert_eq!(words(cell(at4, &row("synth_spirit_rain"), ideas::KIND_AT)).as_deref(), Some(ideas::SPIRIT));
    assert_eq!(why(cell(at4, &row("synth_spirit_rain"), ideas::KIND_AT)), None, "authored national_spirit category is Known, not partial");
    assert_eq!(cell(at4, &row("synth_spirit_rain"), ideas::NAMES_ART_AT), &Cell::Art(dataset::art::standing_in(dataset::art::IDEA_UNKNOWN, dataset::art::sprite("GFX_idea_synth_rain", "Rain Spirit"))));
    assert_eq!(words(cell(at4, &row("synth_spirit_rain"), ideas::NAMES_DESCRIPTION_AT)).as_deref(), Some("Keeps the reservoirs full."));

    assert_eq!(words(cell(at4, &row("synth_hidden_flag"), ideas::KIND_AT)).as_deref(), Some(ideas::OTHER), "the names other views read keep a hidden idea, as a hidden non-spirit category");

    assert_eq!(words(cell(at4, &row("synth_spirit_mill"), ideas::NAME_AT)).as_deref(), Some("Korr Mill Charter"), "an idea named through its holder's tag and look is named by its first holder, resolved through CountryAppearance");
    assert_eq!(why(cell(at4, &row("synth_spirit_mill"), ideas::NAME_AT)), None);

    assert_eq!(why(cell(at4, &row("synth_mystery"), ideas::KIND_AT)).as_deref(), Some(ideas::NOT_IN_CONTENT));
    assert_eq!(words(cell(at4, &row("synth_adv_kestrel"), ideas::KIND_AT)).as_deref(), Some(ideas::ADVISOR));
    assert_eq!(words(cell(at4, &row("synth_adv_kestrel"), ideas::SLOT_AT)).as_deref(), Some("Civic Seat"));
    assert_eq!(words(cell(at4, &row("synth_adv_kestrel"), ideas::NAME_AT)).as_deref(), Some("Kestrel Vance"), "an advisor is named by the character holding its first seat");
    assert_eq!(cell(at4, &row("synth_adv_kestrel"), ideas::NAMES_ART_AT), &Cell::Art(dataset::art::standing_in(dataset::art::IDEA_UNKNOWN, dataset::art::portrait(1, "gfx/leaders/KRR/kestrel_small.dds", "Kestrel Vance"))));
    let krr_adv = format!("KRR/{}@7", idea_of("synth_adv_kestrel"));
    assert_eq!(words(cell(at4, &krr_adv, ideas::NAME_AT)).as_deref(), Some("Kestrel Vance"), "advisor named by its character");
    assert!(at4.table.rows().iter().all(|row| why(&row.cells[ideas::NAME_AT]).is_none_or(|why| why != ideas::NAMED_BY_COUNTRY && why != ideas::ADVISOR_NAME)), "no row is left unnamed for want of its holder");

    assert_eq!(words(cell(at4, &row("synth_idea_design"), ideas::KIND_AT)).as_deref(), Some(ideas::SLOTTED));
    assert!(named[&6].table.position(&RowKey::from(row("synth_spirit_rain").as_str())).is_some(), "a name read once stays through an unread hour and after the idea ends");
    assert!(named[&6].missing.is_none());

    let active = states(&campaign, Registration::Chain(&ACTIVE_DATASET), &ACTIVE);
    let held = |hour: i32, token: &str| format!("{}#0/{}", if hour >= 12 { "QRR" } else { "KRR" }, idea_of(token));
    assert_eq!(words(cell(&active[&4], &held(4, "synth_spirit_mill"), ideas::NAME_AT)).as_deref(), Some("Korr Mill Charter"));
    assert_eq!(words(cell(&active[&4], &held(4, "synth_adv_kestrel"), ideas::NAME_AT)).as_deref(), Some("Kestrel Vance"));
    let mut shown = campaign_with(false);
    shown.facts.show_hidden = true;
    let shown = states(&shown, Registration::Chain(&ACTIVE_DATASET), &ACTIVE);
    let unnamed = cell(&shown[&4], &held(4, "synth_hidden_unnamed"), ideas::NAME_AT);
    assert_eq!((words(unnamed).as_deref(), why(unnamed)), (Some("synth_hidden_unnamed"), None), "an idea the game names blank is shown by its key, as the game shows an unlocalised key");
    assert_eq!((number(cell(&active[&4], &held(4, "synth_spirit_rain"), ideas::SINCE_AT)), number(cell(&active[&4], &held(4, "synth_spirit_rain"), ideas::HELD_BEFORE_AT))), (Some(0), Some(1)));
    assert_eq!((number(cell(&active[&4], &held(4, "synth_spirit_mill"), ideas::SINCE_AT)), number(cell(&active[&4], &held(4, "synth_spirit_mill"), ideas::HELD_BEFORE_AT))), (Some(3), Some(0)));
    assert!(active[&5].table.position(&RowKey::from(held(5, "synth_spirit_rain").as_str())).is_none(), "an idea no longer held has no row");
    assert!(active[&6].missing.as_deref().is_some_and(|why| why.starts_with("Ideas are")), "an unread hour is refused, naming why");
    assert!(active[&6].missing.as_ref().is_some_and(|why| !why.in_part()), "and refused whole");
    let in_part = states(&campaign_reading(false, None, true), Registration::Chain(&ACTIVE_DATASET), &ACTIVE);
    assert!(in_part[&6].missing.as_ref().is_some_and(|why| why.in_part()), "an hour whose ideas were read in part is refused in part: {:?}", in_part[&6].missing);
    assert_eq!(number(cell(&active[&7], &held(7, "synth_spirit_mill"), ideas::SINCE_AT)), Some(3), "a holding read on both sides of an unread hour keeps its start");
    assert_eq!((number(cell(&active[&7], &held(7, "synth_spirit_dawn"), ideas::SINCE_AT)), number(cell(&active[&7], &held(7, "synth_spirit_dawn"), ideas::HELD_BEFORE_AT))), (Some(7), Some(1)), "an idea first seen after an unread hour was held before");
    assert_eq!(active[&10].missing, None, "the first recorded hour after a session gap is not refused");
    assert_eq!(number(cell(&active[&10], &held(10, "synth_spirit_mill"), ideas::HELD_BEFORE_AT)), Some(1), "a new stretch begins every holding as held before");
    assert_eq!(number(cell(&active[&13], &held(13, "synth_spirit_rain"), ideas::SINCE_AT)), Some(12), "the slot's new holder's idea is its own holding");
    assert!(active[&13].table.rows().iter().all(|row| !row.key.as_str().starts_with("KRR")), "the old holder's ideas leave with it");

    let categories = states(&campaign, Registration::Chain(&CATEGORIES_DATASET), &CATEGORIES);
    let listed = views::choices::listed(&CATEGORY_CHOICES, &categories[&0]);
    let listed_keys: Vec<&str> = listed.iter().map(|c| c.key.as_str()).collect();
    assert_eq!(listed_keys, ["synth_cat_design", "synth_cat_council", "synth_cat_laws", "synth_cat_untold"], "only political-screen categories with slots are listed as choices");
    let category = |key: &str, at: usize| categories[&0].table.cell(categories[&0].table.position(&RowKey::from(key)).unwrap(), at).clone();
    assert_eq!(category("synth_cat_untold", ideas::CAT_NAME_AT), Cell::Text(TextValue::Known(Text::new("Unnamed Idea Category").unwrap())), "a category the game has no name for is named in the app's words, never by its key");
    assert_eq!(category("synth_cat_untold", ideas::CAT_NOTE_AT), Cell::Text(TextValue::Known(Text::new("The game has no name for this idea category; its key is synth_cat_untold").unwrap())));
    assert!(matches!(category("synth_cat_laws", ideas::CAT_NOTE_AT), Cell::Text(TextValue::NotApplicable(_))), "a category the game names needs no note");
}

#[test]
fn active_ideas_carry_each_holding_s_since_hour_across_a_load() {
    let rec = dataset::testing::recording_runs(&[(0, 8), (8, 6)], |s, run, at| {
        let ord = run * 8 + at;
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
        let mut rows = vec![held(KRR, 0, "synth_law_open")];
        if ord >= 3 {
            rows.push(held(KRR, 2, "synth_spirit_mill"));
        }
        if ord >= 10 {
            rows.push(held(KRR, 4, "synth_spirit_dawn"));
        }
        snapshot(s, TableId::ActiveIdeas, &rows);
        snapshot(s, TableId::HiredAdvisors, &Vec::<HiredAdvisorRow>::new());
    });
    let stretches = vec![(0, 0, 7), (1, 8, 13)];
    let tenures = dataset::tenures::Tenures::read(&rec, &stretches);
    let loaded = Campaign {
        recording: rec,
        stretches,
        span: Span::new(0, 13).unwrap(),
        facts: Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(Content))), tenures: Arc::new(tenures), ..Facts::default() },
        witnessed: BTreeMap::new(),
    };
    let active = states(&loaded, Registration::Chain(&ACTIVE_DATASET), &ACTIVE);
    let key = |token: &str| format!("KRR#0/{}", idea_of(token));
    let holding = |hour: i32, token: &str| (number(cell(&active[&hour], &key(token), ideas::SINCE_AT)), number(cell(&active[&hour], &key(token), ideas::HELD_BEFORE_AT)));
    assert_eq!(holding(9, "synth_spirit_mill"), (Some(3), Some(0)), "an idea adopted before a load that missed no hours keeps its since hour after it");
    assert_eq!(holding(9, "synth_law_open"), (Some(0), Some(1)), "one held when the branch began stays held before its first hour");
    assert_eq!(holding(11, "synth_spirit_dawn"), (Some(10), Some(0)), "one adopted after the load is dated by its hour");
}

fn countries(campaign: &Campaign, hour: i32) -> State {
    states(campaign, Registration::Chain(&dataset::countries::DATASET), &dataset::countries::COUNTRIES)[&hour].clone()
}

fn card(campaign: &Campaign, tag: Option<&str>, hour: i32) -> Result<widget_data::model::Valid<widget_models::card::CardModel>, views::Blocked> {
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
    assert_eq!(card(&campaign, None, 4).err(), Some(views::common::choose_country()));
    let model = card(&campaign, Some("KRR"), 4).unwrap();
    let keys: Vec<String> = model.rows.rows().iter().map(|r| r.key.as_str().to_owned()).collect();
    let id = |token: &str| format!("KRR#0/{}", idea_of(token));
    let rain = keys.iter().position(|k| *k == id("synth_spirit_rain")).expect("the spirit held at the first hour");
    let mill = keys.iter().position(|k| *k == id("synth_spirit_mill")).expect("the spirit taken at hour 3");
    assert!(keys.contains(&id("synth_mystery")), "an idea whose category is not known is listed, as the old view did");
    assert!(!keys.contains(&id("synth_hidden_flag")), "a hidden non-spirit idea is not listed as a national spirit: {keys:?}");
    assert!(!keys.contains(&id("synth_law_open")) && !keys.contains(&id("synth_adv_kestrel")), "laws and advisors are not spirits: {keys:?}");
    assert!(rain < mill, "the earliest begun first");
    let at = |key: &str, column: &str| model.rows.cell(model.rows.position(&RowKey::from(key)).unwrap(), model.rows.column(column).unwrap()).clone();
    assert_eq!(words(&at(&id("synth_spirit_rain"), col::TITLE)).as_deref(), Some("Rain Spirit"));
    assert_eq!(words(&at(&id("synth_spirit_rain"), col::TIP)).as_deref(), Some("Keeps the reservoirs full."), "the game's description is in the hover card");
    assert_eq!(at(&id("synth_spirit_rain"), col::SUB), Cell::Empty, "a spirit has no data line");
    assert_eq!(words(&at(national_spirits::SECTION, col::COUNT)), Some(keys.iter().filter(|k| k.starts_with("KRR#")).count().to_string()), "the section counts the spirits");
    assert_eq!(at(&id("synth_spirit_rain"), col::ART), Cell::Art(dataset::art::standing_in(dataset::art::IDEA_UNKNOWN, dataset::art::sprite("GFX_idea_synth_rain", "Rain Spirit"))));
    assert_eq!(words(&at(&id("synth_spirit_rain"), col::FIGURE)), Some(widget_data::date::format_day(0)), "by the owner's rule a spirit held at the recording's first read shows that date plain");
    assert_eq!(words(&at(&id("synth_spirit_mill"), col::TITLE)).as_deref(), Some("Korr Mill Charter"));
    assert!(words(&at(&id("synth_spirit_mill"), col::FIGURE)).is_some() && at(&id("synth_spirit_mill"), col::FIGURE_LED) == widget_data::model::Cell::Int(1), "a spirit's day is led by Since");
    assert_eq!(why(&at(&id("synth_mystery"), col::SUB)).as_deref(), Some(ideas::NOT_IN_CONTENT), "an unclassified idea keeps the reason it is listed");
    assert_eq!(at(&id("synth_mystery"), col::TITLE), Cell::Text(TextValue::Known(widget_data::Text::new("synth_mystery").unwrap())), "an idea the localisation does not name shows its raw key, never Not Recorded");
    assert_eq!(at(&id("synth_mystery"), col::ART), Cell::Art(dataset::art::sprite(dataset::art::IDEA_UNKNOWN, "synth_mystery")), "an idea without a picture draws the game's idea placeholder");
    let none = card(&campaign, Some("MNN"), 4).unwrap();
    assert_eq!(words(&none.rows.cell(none.rows.position(&RowKey::from("none")).unwrap(), none.rows.column(col::NONE).unwrap()).clone()).as_deref(), Some(national_spirits::NONE));
    assert!(card(&campaign, Some("KRR"), 6).err().is_some_and(|why| why.to_string().starts_with("Ideas are")));
    assert_eq!(card(&campaign, Some("KZZ"), 4).err(), Some(views::common::country_absent()));
}

fn slot_tokens(hour: i32) -> BTreeMap<(u32, String), i64> {
    let mut tokens: BTreeMap<(u32, String), i64> = ideas_at(u32::try_from(hour).unwrap()).iter().map(|row| ((u32::from(row.country == MNN), String::from_utf8(row.token.clone()).unwrap()), 0)).collect();
    if (2..12).contains(&hour) {
        tokens.insert((0, "synth_adv_kestrel".to_owned()), 8);
    }
    tokens
}

fn gains() -> Vec<(i32, Gain)> {
    let mut out = HistoryOut::new();
    let mut decoder = Decoder::default();
    let mut before: BTreeMap<(u32, String), i64> = BTreeMap::new();
    (0..=13)
        .map(|hour| {
            out.begin(hour);
            if hour == 6 || (8..=9).contains(&hour) {
                out.dark(if hour == 6 { Dark::Blind(Arc::from("Ideas are not known at this hour: synthetic")) } else { Dark::Gap(Arc::from("no session")) });
                before.clear();
            } else {
                let was_dark = out.lit();
                let now = slot_tokens(hour);
                for (slot, token) in before.keys().filter(|k| !now.contains_key(*k)) {
                    out.absent(key(*slot, token));
                }
                for ((slot, token), &run_id) in &now {
                    let same = before.get(&(*slot, token.clone())) == Some(&run_id);
                    out.present(key(*slot, token), u64::from(*slot), run_id, !was_dark && !same);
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

fn timeline(
    campaign: &Campaign,
    view: &'static views::View,
    tag: &str,
    extra: impl IntoIterator<Item = (String, OptionValue)>,
    hour: i32,
) -> (widget_data::model::Valid<widget_models::timeline::TimelineModel>, views::Options, Vec<Side>) {
    let holders = states(campaign, Registration::Chain(&dataset::holders::DATASET), &dataset::holders::HOLDERS);
    let names = states(campaign, Registration::Chain(&NAMES_DATASET), &NAMES);
    let mut sides = vec![Side::Read(Arc::new(holders[&hour].clone())), Side::Read(Arc::new(names[&hour].clone()))];
    if view.beside().iter().any(|r| r.dataset.name == CATEGORIES.name) {
        let categories = states(campaign, Registration::Chain(&CATEGORIES_DATASET), &CATEGORIES);
        sides.push(Side::Read(Arc::new(categories[&hour].clone())));
    }
    let mut given = vec![("country".to_owned(), OptionValue::Country(Some(Arc::from(tag))))];
    given.extend(extra);
    let options = view.options(given).unwrap();
    let window = Window::new(views::Base::History { from: 0 }, 0, 13, gains());
    let beside = Beside::new(view.beside(), &sides);
    let Program::Timeline(stepping) = view.program else { panic!("a timeline program") };
    let model = (stepping.project)(&options, &Slice { window, through: hour }, &beside, hour).unwrap();
    (model, options, sides)
}

fn lane_cell<'a>(model: &'a widget_models::timeline::TimelineModel, key: &str, col: L) -> &'a Cell {
    let at = model.lanes.position(&RowKey::from(key)).unwrap_or_else(|| panic!("no lane {key}; have {:?}", model.lanes.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>()));
    model.lanes.cell(at, col.at())
}

fn lane_name(model: &widget_models::timeline::TimelineModel, key: &str) -> Option<String> {
    words(lane_cell(model, key, L::Name))
}

#[test]
fn spirit_history_follows_the_chosen_country_through_its_slot_and_names_ended_spirits() {
    assert_eq!(SPIRIT_HISTORY.hosted(), Ok(()));
    let campaign = campaign();
    let (model, options, sides) = timeline(&campaign, &SPIRIT_HISTORY, "KRR", [], 13);
    let lanes: Vec<&str> = model.lanes.rows().iter().map(|r| r.key.as_str()).collect();
    let rain = format!("idea:{}", idea_of("synth_spirit_rain"));
    let mill = format!("idea:{}", idea_of("synth_spirit_mill"));
    assert_eq!(lane_name(&model, &rain).as_deref(), Some("Rain Spirit"), "an ended spirit is named: {lanes:?}");
    assert_eq!(lane_cell(&model, &rain, L::Icon), &Cell::Art(dataset::art::standing_in(dataset::art::IDEA_UNKNOWN, dataset::art::sprite("GFX_idea_synth_rain", "Rain Spirit"))));
    assert_eq!(lane_name(&model, &mill).as_deref(), Some("Korr Mill Charter"), "country-specific spirit name resolved on history timeline");
    assert!(!lanes.contains(&format!("idea:{}", idea_of("synth_law_open")).as_str()), "a law is no spirit");
    assert!(!lanes.contains(&format!("idea:{}", idea_of("synth_hidden_flag")).as_str()), "a hidden non-spirit idea is no spirit");
    let rain_runs: Vec<_> = model.runs.rows().filter(|row| row.cells[R::Lane.at()] == Cell::Key(RowKey::from(rain.as_str()))).collect();
    assert_eq!(rain_runs.len(), 1, "the new holder's rain spirit in the same slot is not the chosen country's");
    assert_eq!(rain_runs[0].cells[R::End.at()], Cell::Int(4), "the spirit ended when it was no longer held");
    assert_eq!(rain_runs[0].cells[R::Since.at()], Cell::Int(widget_models::timeline::tag(widget_models::timeline::SINCES, &Since::HeldBefore)));
    assert_eq!(rain_runs[0].cells[R::Icon.at()], Cell::Art(dataset::art::standing_in(dataset::art::IDEA_UNKNOWN, dataset::art::sprite("GFX_idea_synth_rain", "Rain Spirit"))), "the spirit's icon is drawn on its bar by default");
    let (bare, ..) = timeline(&campaign, &SPIRIT_HISTORY, "KRR", [("iconsOnBars".to_owned(), OptionValue::Toggle(false))], 13);
    assert!(bare.runs.rows().all(|row| row.cells[R::Icon.at()] == Cell::Empty), "Icons On Bars switched off leaves the bars plain");
    assert_eq!(lane_cell(&bare, &rain, L::Icon), lane_cell(&model, &rain, L::Icon), "and keeps the lane's icon");
    assert_eq!(words(lane_cell(&model, &rain, L::Blank)).as_deref(), Some(native_politics::idea_timelines::NOT_ACTIVE), "an hour with no holding of the spirit answers Not Active; an unrecorded one is a recording gap");
    let (resumed, ..) = timeline(&campaign, &SPIRIT_HISTORY, "KRR", [], 11);
    let order: Vec<&str> = resumed.lanes.rows().iter().map(|r| r.key.as_str()).collect();
    let in_force = |key: &str| resumed.runs.rows().rfind(|row| row.cells[R::Lane.at()] == Cell::Key(RowKey::from(key))).is_some_and(|row| row.cells[R::End.at()] == Cell::Empty);
    let first_ended = order.iter().position(|k| !in_force(k)).unwrap_or(order.len());
    assert!(first_ended > 0 && order[first_ended..].iter().all(|k| !in_force(k)) && order.contains(&rain.as_str()), "the spirits in force at the hour come first, so a list that cannot show every lane opens on them: {order:?}");
    let mill_sub = words(lane_cell(&resumed, &mill, L::Sub));
    assert!(mill_sub.as_deref().is_some_and(|s| s.starts_with("First seen") && s.ends_with("after a gap")), "a spirit first read after the session gap inside the recording says so, not \"Active since\": {mill_sub:?}");
    assert!(model.spec.0.gaps.iter().any(|g| g.first == 12 && g.reason.as_str().contains("KRR held no slot")), "the hours the country held no slot are a named gap");
    assert!(model.spec.0.gaps.iter().any(|g| g.first == 6 && g.last == Some(6)), "the unread hour is a gap");

    let (active_only, ..) = timeline(&campaign, &SPIRIT_HISTORY, "KRR", [("ended".to_owned(), OptionValue::Choice(Arc::from("hidden")))], 7);
    let active_lanes: Vec<&str> = active_only.lanes.rows().iter().map(|r| r.key.as_str()).collect();
    assert!(!active_lanes.contains(&rain.as_str()), "ended spirits are hidden when requested: {active_lanes:?}");
    assert!(active_lanes.contains(&mill.as_str()), "active spirits remain visible");

    let beside = Beside::new(SPIRIT_HISTORY.beside(), &sides);
    let Program::Timeline(stepping) = SPIRIT_HISTORY.program else { panic!("a timeline program") };
    let window = Window::new(views::Base::History { from: 0 }, 0, 13, gains());
    let mut stepped = (stepping.project)(&options, &Slice { window: Arc::clone(&window), through: 11 }, &beside, 11).unwrap();
    (stepping.step)(&options, &Slice { window, through: 13 }, &beside, &mut stepped, &gains(), 13).unwrap();
    assert_eq!(*stepped, *model, "stepping matches projection");
}

#[test]
fn idea_timeline_groups_laws_advisors_and_slotted_ideas_by_any_chosen_categories_and_slot() {
    assert_eq!(IDEA_TIMELINE.hosted(), Ok(()));
    let campaign = campaign();
    let (default_cat, ..) = timeline(&campaign, &IDEA_TIMELINE, "KRR", [], 7);
    let groups = |model: &widget_models::timeline::TimelineModel| model.lanes.rows().iter().filter(|row| kind_of(row) == Some(widget_models::timeline::Kind::Group)).map(|row| row.key.as_str().to_owned()).collect::<Vec<_>>();
    assert_eq!(groups(&default_cat), ["category:synth_cat_laws", "category:synth_cat_design", "category:synth_cat_council", "category:synth_cat_untold"], "with no choice every category of the recording's own is drawn, each its own group in the recording's order");
    assert_eq!(lane_name(&default_cat, "category:synth_cat_untold").as_deref(), Some("Unnamed Idea Category"));
    assert_eq!(words(lane_cell(&default_cat, "category:synth_cat_untold", L::Note)).as_deref(), Some("The game has no name for this idea category; its key is synth_cat_untold"), "the heading's hover gives the key the game has no name for");
    assert_eq!(lane_name(&default_cat, "category:synth_cat_laws").as_deref(), Some("Ledger Laws"));
    assert_eq!(kind_of(&default_cat.lanes.rows()[default_cat.lanes.position(&RowKey::from("category:synth_cat_laws")).unwrap()]), Some(widget_models::timeline::Kind::Group));
    assert_eq!(lane_name(&default_cat, "slot:synth_cat_laws/synth_slot_ledger#0").as_deref(), Some("Ledger"));
    assert_eq!(words(lane_cell(&default_cat, "slot:synth_cat_laws/synth_slot_ledger#0", L::Sub)).as_deref(), Some("Open Ledger"));
    assert_eq!(lane_cell(&default_cat, "slot:synth_cat_laws/synth_slot_ledger#0", L::SubIcon), &Cell::Art(dataset::art::standing_in(dataset::art::IDEA_UNKNOWN, dataset::art::sprite("GFX_idea_synth_law_open", "Open Ledger"))), "the slot's current idea leads its second line with the game's icon");
    assert_eq!(lane_cell(&default_cat, "slot:synth_cat_laws/synth_slot_ledger#0", L::Icon), &Cell::Empty);
    assert_eq!(lane_name(&default_cat, "slot:synth_cat_laws/synth_slot_trade#0").as_deref(), Some("Trade"), "an unheld slot still has its empty seat lane");
    assert_eq!(words(lane_cell(&default_cat, "slot:synth_cat_laws/synth_slot_trade#0", L::Sub)).as_deref(), Some("Empty"));
    assert_eq!(words(lane_cell(&default_cat, "slot:synth_cat_laws/synth_slot_ledger#0", L::Blank)).as_deref(), Some(native_politics::idea_timelines::EMPTY), "a seat's hour with no holder answers Empty");
    let law = default_cat.runs.rows().find(|row| row.cells[R::Lane.at()] == Cell::Key(RowKey::from("slot:synth_cat_laws/synth_slot_ledger#0"))).expect("the law's run");
    assert_eq!(words(&law.cells[R::Label.at()]).as_deref(), Some("Open Ledger"));

    let (council, ..) = timeline(&campaign, &IDEA_TIMELINE, "KRR", [("categories".to_owned(), OptionValue::Rows(vec![Arc::from("synth_cat_council")]))], 7);
    assert_eq!(groups(&council), ["category:synth_cat_council"], "one chosen category draws only its own slots");
    let (both, ..) = timeline(&campaign, &IDEA_TIMELINE, "KRR", [("categories".to_owned(), OptionValue::Rows(vec![Arc::from("synth_cat_laws"), Arc::from("synth_cat_council")]))], 7);
    assert_eq!(groups(&both), ["category:synth_cat_laws", "category:synth_cat_council"], "any combination draws each chosen category as a collapsible group, in the recording's order");
    assert_eq!(lane_name(&council, "category:synth_cat_council").as_deref(), Some("Council"));
    assert_eq!(lane_name(&council, "slot:synth_cat_council/synth_seat_civic#0").as_deref(), Some("Civic Seat"), "first seat holds the advisor");
    assert_eq!(words(lane_cell(&council, "slot:synth_cat_council/synth_seat_civic#0", L::Sub)).as_deref(), Some("Kestrel Vance"));
    assert_eq!(
        lane_cell(&council, "slot:synth_cat_council/synth_seat_civic#0", L::SubIcon),
        &Cell::Art(dataset::art::standing_in(dataset::art::IDEA_UNKNOWN, dataset::art::portrait(1, "gfx/leaders/KRR/kestrel_small.dds", "Kestrel Vance")))
    );
    assert_eq!(lane_name(&council, "slot:synth_cat_council/synth_seat_civic#1").as_deref(), Some("Civic Seat"), "second seat is shown even while empty");
    assert_eq!(words(lane_cell(&council, "slot:synth_cat_council/synth_seat_civic#1", L::Sub)).as_deref(), Some("Empty"));
    let advisor = council.runs.rows().find(|row| row.cells[R::Lane.at()] == Cell::Key(RowKey::from("slot:synth_cat_council/synth_seat_civic#0"))).expect("the advisor's run");
    assert_eq!(advisor.cells[R::Start.at()], Cell::Int(2));
    assert_eq!(words(&advisor.cells[R::Label.at()]).as_deref(), Some("Kestrel Vance"));
    assert_eq!(advisor.cells[R::Icon.at()], Cell::Art(dataset::art::standing_in(dataset::art::IDEA_UNKNOWN, dataset::art::portrait(1, "gfx/leaders/KRR/kestrel_small.dds", "Kestrel Vance"))), "the holder's own art is on the bar");
    assert_eq!(law.cells[R::Icon.at()], Cell::Art(dataset::art::standing_in(dataset::art::IDEA_UNKNOWN, dataset::art::sprite("GFX_idea_synth_law_open", "Open Ledger"))));
    assert!(council.lanes.rows().iter().all(|row| !row.key.as_str().contains("idea:")), "spirits are not in the idea timeline");
}

#[test]
fn advisor_character_swap_splits_run_and_literal_saved_name_is_known() {
    let rec = recording(1, |s, ord| {
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR)]);
        snapshot::<CountryAppearanceRow>(s, TableId::CountryAppearance, &[]);
        snapshot(
            s,
            TableId::Characters,
            &[
                CharacterRow { id: 7, country: KRR, name_token_id: 42, token: Vec::new(), ..CharacterRow::default() },
                CharacterRow { id: 8, country: KRR, name_token_id: -1, token: b"Alaric Vance".to_vec(), ..CharacterRow::default() },
            ],
        );
        snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: 42, literal: b"KRR_kestrel".to_vec() }]);
        snapshot::<ActiveIdeaRow>(s, TableId::ActiveIdeas, &[]);
        let character = if ord < 2 { 7 } else { 8 };
        snapshot(
            s,
            TableId::HiredAdvisors,
            &[HiredAdvisorRow { country: KRR, ordinal: 0, character, idea: b"synth_adv_kestrel".to_vec(), slot: b"synth_seat_civic".to_vec() }],
        );
    });
    let stretches = vec![(0, 0, 3)];
    let tenures = dataset::tenures::Tenures::read(&rec, &stretches);
    let camp = Campaign {
        recording: rec,
        stretches,
        span: Span::new(0, 3).unwrap(),
        facts: Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(Content))), tenures: Arc::new(tenures), ..Facts::default() },
        witnessed: BTreeMap::new(),
    };
    let history = dataset_fixtures::history(&camp, Registration::Stream(&DATASET), &IDEAS.instance(IDEAS.defaults()));
    let at1 = history.at(1).open.iter().find(|r| r.key == key(0, "synth_adv_kestrel")).unwrap();
    let at2 = history.at(2).open.iter().find(|r| r.key == key(0, "synth_adv_kestrel")).unwrap();
    assert_eq!((at1.start, ideas::advisor_character_id(at1.id)), (0, Some(7)));
    assert_eq!((at2.start, at2.held_before, ideas::advisor_character_id(at2.id)), (2, false, Some(8)), "character swap starts a new run");
    let named = states(&camp, Registration::Chain(&NAMES_DATASET), &NAMES);
    let at3 = &named[&3];
    assert_eq!(words(cell(at3, &format!("KRR/{}@7", idea_of("synth_adv_kestrel")), ideas::NAME_AT)).as_deref(), Some("Kestrel Vance"), "each character that held the seat keeps its own name");
    let alaric = cell(at3, &format!("KRR/{}@8", idea_of("synth_adv_kestrel")), ideas::NAME_AT);
    assert_eq!(words(alaric).as_deref(), Some("Alaric Vance"));
    assert_eq!(why(alaric), None, "literal saved character name is Known, not partial");
}

#[test]
fn hidden_game_content_shows_only_when_asked_for() {
    let mut campaign = campaign();
    let held = |campaign: &Campaign| states(campaign, Registration::Chain(&ACTIVE_DATASET), &ACTIVE);
    let row = format!("KRR#0/{}", idea_of("synth_hidden_flag"));
    let named = format!("#{}", idea_of("synth_hidden_flag"));
    assert!(held(&campaign)[&4].table.position(&RowKey::from(row.as_str())).is_none(), "a held idea of a hidden category is left out by default");
    campaign.facts.show_hidden = true;
    let shown = held(&campaign);
    assert_eq!(words(cell(&shown[&4], &row, ideas::NAME_AT)).as_deref(), Some("Hidden Flag"), "with hidden game content shown, the idea is listed by its name");
    assert_eq!(words(cell(&shown[&4], &row, ideas::KIND_AT)).as_deref(), Some(ideas::OTHER), "a hidden non-spirit category is not classified as a national spirit");
    campaign.facts.show_hidden = false;
    let names = states(&campaign, Registration::Chain(&NAMES_DATASET), &NAMES);
    assert_eq!(words(cell(&names[&4], &named, ideas::NAME_AT)).as_deref(), Some("Hidden Flag"), "the names other views read keep a hidden idea, so they can tell it from an unknown one");
    let hidden = |key: &str| ideas::hidden(&campaign.facts, &dataset::keyed::NameKey::List(vec![dataset::keyed::NameKey::Code(1), dataset::keyed::NameKey::Spelling(key.into()), dataset::keyed::NameKey::Code(0)]));
    assert!(hidden("synth_hidden_flag") && !hidden("synth_law_open"), "a stored row is left out by the same test of its idea's category");
}

#[test]
fn a_scripted_idea_name_is_evaluated_for_its_holder_at_the_hour_it_is_named() {
    let mut campaign = campaign();
    campaign.facts.scripted = Arc::new(dataset::Scripted::with_source(Arc::new(Adjectives)));
    let named = states(&campaign, Registration::Chain(&NAMES_DATASET), &NAMES);
    let dawn = format!("#{}", idea_of("synth_spirit_dawn"));
    assert_eq!(words(cell(&named[&7], &dawn, ideas::NAME_AT)).as_deref(), Some("Korran Dawn"), "the name is evaluated for the country holding it");
    assert_eq!(words(cell(&named[&7], &format!("KRR/{}", idea_of("synth_spirit_dawn")), ideas::NAME_AT)).as_deref(), Some("Korran Dawn"), "a scripted name is kept per country, as it differs by country");

    let held = states(&campaign, Registration::Chain(&ACTIVE_DATASET), &ACTIVE);
    assert_eq!(words(cell(&held[&7], &format!("KRR#0/{}", idea_of("synth_spirit_dawn")), ideas::NAME_AT)).as_deref(), Some("Korran Dawn"), "a held idea is named for its holder at the hour");
}

#[test]
fn politics_idea_names_holds_the_bakes_property_and_its_pin() {
    let campaign = campaign();
    let instance = NAMES.instance(NAMES.defaults());
    dataset_fixtures::shapes::property(&campaign, Registration::Chain(&NAMES_DATASET), &instance, 16).unwrap();
}

#[test]
fn politics_active_ideas_holds_the_bakes_property_and_its_pin() {
    let campaign = campaign();
    let instance = ACTIVE.instance(ACTIVE.defaults());
    dataset_fixtures::shapes::property(&campaign, Registration::Chain(&ACTIVE_DATASET), &instance, 16).unwrap();
}

#[test]
fn politics_idea_categories_holds_the_bakes_property_and_its_pin() {
    let campaign = campaign();
    let instance = CATEGORIES.instance(CATEGORIES.defaults());
    dataset_fixtures::shapes::property(&campaign, Registration::Chain(&CATEGORIES_DATASET), &instance, 16).unwrap();
}

thread_local! {
    static HAND_OVER: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
    static HANDED: std::cell::Cell<&'static Dataset> = const { std::cell::Cell::new(&ACTIVE_DATASET) };
}

struct HandedOver {
    instance: Instance,
    facts: Facts,
    inner: Box<dyn Fold>,
    at: Option<i32>,
    ledger: BTreeMap<u128, Vec<u8>>,
    hour: i32,
}

impl Fold for HandedOver {
    fn hour(&mut self, at: &Hour<'_>) {
        if self.at.is_none_or(|hour| hour == at.hour) {
            let mut records = Vec::new();
            let dataset = HANDED.with(std::cell::Cell::get);
            assert!(self.inner.export(&mut |key, bytes| records.push((key, bytes.to_vec()))), "{} hands over its state", dataset.descriptor.name);
            self.inner = (dataset.open)(&self.instance, &self.facts);
            self.inner.import(&records).unwrap_or_else(|why| panic!("hour {}: {why}", at.hour));
        }
        self.hour = at.hour;
        self.inner.hour(at);
    }

    fn gap(&mut self, why: &str) {
        self.inner.gap(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        let taken = self.inner.take(out);
        let mut exported = BTreeMap::new();
        self.inner.export(&mut |key, bytes| {
            exported.insert(key, bytes.to_vec());
        });
        let mut changed = Vec::new();
        if self.inner.changed(&mut |key, bytes| changed.push((key, bytes.map(<[u8]>::to_vec)))) {
            for (key, bytes) in changed {
                match bytes {
                    Some(bytes) => self.ledger.insert(key, bytes),
                    None => self.ledger.remove(&key),
                };
            }
            assert!(self.ledger == exported, "hour {}: the records the fold says changed do not carry its state forward", self.hour);
        }
        self.ledger = exported;
        taken
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.inner.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.inner.fault()
    }

    fn shown(&self) -> &State {
        self.inner.shown()
    }
}

fn handed_over(at: Option<i32>) -> Registration {
    handed_over_of(&ACTIVE_DATASET, at)
}

fn handed_over_of(of: &'static Dataset, at: Option<i32>) -> Registration {
    HAND_OVER.with(|hour| hour.set(at));
    HANDED.with(|handed| handed.set(of));
    let dataset: &'static Dataset = Box::leak(Box::new(Dataset {
        descriptor: of.descriptor,
        inputs: of.inputs,
        stored: of.stored,
        seed: of.seed,
        series: of.series,
        open: |instance, facts| Box::new(HandedOver { instance: instance.clone(), facts: facts.clone(), inner: (HANDED.with(std::cell::Cell::get).open)(instance, facts), at: HAND_OVER.with(std::cell::Cell::get), ledger: BTreeMap::new(), hour: 0 }),
    }));
    Registration::Chain(dataset)
}

fn active_by_hour(campaign: &Campaign, registration: Registration, instance: &Instance) -> Vec<State> {
    match dataset_fixtures::shapes::fold(campaign, registration, instance, &campaign.stretches, campaign.hours()) {
        dataset_fixtures::shapes::Hours::Chain(states) => states,
        _ => panic!("the dataset folds a table chain"),
    }
}

#[test]
fn politics_active_ideas_folds_what_each_hour_changed_to_the_table_a_whole_rebuild_gives_and_continues_after_a_hand_over() {
    let instance = ACTIVE.instance(ACTIVE.defaults());
    for renaming in [false, true] {
        let campaign = campaign_with(renaming);
        let unbroken = active_by_hour(&campaign, Registration::Chain(&ACTIVE_DATASET), &instance);
        let whole = active_by_hour(&campaign, handed_over(None), &instance);
        for ((hour, kept), rebuilt) in campaign.hours().zip(&unbroken).zip(&whole) {
            assert!(kept == rebuilt, "renaming {renaming} at hour {hour}: the fold differs from one rebuilt whole from its handed-over state");
        }
        for at in campaign.hours() {
            let resumed = active_by_hour(&campaign, handed_over(Some(at)), &instance);
            for ((hour, kept), continued) in campaign.hours().zip(&unbroken).zip(&resumed) {
                assert!(kept == continued, "renaming {renaming}: handed over at hour {at}, the fold differs at hour {hour}");
            }
        }
    }
}

#[test]
fn politics_idea_names_gives_an_advisor_idea_the_seat_of_its_first_recorded_advisor_whichever_countries_an_hour_visits() {
    let instance = NAMES.instance(NAMES.defaults());
    let canonical = format!("#{}", idea_of("synth_adv_kestrel"));
    for reversed in [false, true] {
        let campaign = campaign_of(false, Some(reversed));
        let unbroken = active_by_hour(&campaign, Registration::Chain(&NAMES_DATASET), &instance);
        assert_eq!(words(cell(&unbroken[0], &canonical, ideas::NAMES_SLOT_KEY_AT)).as_deref(), Some("synth_slot_design"), "reversed {reversed}: the only advisor's seat names the idea");
        assert_eq!(words(cell(&unbroken[4], &canonical, ideas::NAMES_SLOT_KEY_AT)).as_deref(), Some("synth_seat_civic"), "reversed {reversed}: of two advisors, the one first by recorded key seats the idea");
        let whole = active_by_hour(&campaign, handed_over_of(&NAMES_DATASET, None), &instance);
        for ((hour, kept), rebuilt) in campaign.hours().zip(&unbroken).zip(&whole) {
            assert!(kept == rebuilt, "reversed {reversed} at hour {hour}: the names differ from those rebuilt whole from their handed-over state");
        }
        for at in campaign.hours() {
            let resumed = active_by_hour(&campaign, handed_over_of(&NAMES_DATASET, Some(at)), &instance);
            for ((hour, kept), continued) in campaign.hours().zip(&unbroken).zip(&resumed) {
                assert!(kept == continued, "reversed {reversed}: handed over at hour {at}, the names differ at hour {hour}");
            }
        }
    }
}

fn loaded(last_before_load: i32) -> Campaign {
    let rec = dataset::testing::recording_runs(&[(0, 5), (5, 5)], |s, run, ordinal| {
        let hour = run * 5 + ordinal;
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR)]);
        snapshot(s, TableId::CountryAppearance, &[CountryAppearanceRow { country: KRR, ..CountryAppearanceRow::default() }]);
        snapshot(s, TableId::Characters, &[CharacterRow { id: 7, country: KRR, name_token_id: 42, ..CharacterRow::default() }]);
        snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: 42, literal: b"KRR_kestrel".to_vec() }]);
        snapshot(s, TableId::ActiveIdeas, &[held(KRR, 0, "synth_law_open")]);
        let seated = if hour >= 2 { vec![HiredAdvisorRow { country: KRR, ordinal: 0, character: 7, idea: b"synth_adv_kestrel".to_vec(), slot: b"synth_seat_civic".to_vec() }] } else { Vec::new() };
        snapshot(s, TableId::HiredAdvisors, &seated);
    });
    let stretches = vec![(0, 0, last_before_load), (1, 5, 9)];
    let tenures = dataset::tenures::Tenures::read(&rec, &stretches);
    Campaign {
        recording: rec,
        stretches,
        span: Span::new(0, 9).unwrap(),
        facts: Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(Content))), tenures: Arc::new(tenures), ..Facts::default() },
        witnessed: BTreeMap::new(),
    }
}

#[test]
fn politics_active_ideas_keep_a_seat_and_its_since_across_a_load_the_recording_carried() {
    let seat = format!("KRR#0/{}", idea_of("synth_adv_kestrel"));
    let since = |states: &BTreeMap<i32, State>, hour: i32| (number(cell(&states[&hour], &seat, ideas::SINCE_AT)), number(cell(&states[&hour], &seat, ideas::HELD_BEFORE_AT)));
    let carried = states(&loaded(4), Registration::Chain(&ACTIVE_DATASET), &ACTIVE);
    assert_eq!(since(&carried, 4), (Some(2), Some(0)), "the seat is filled at hour 2");
    assert_eq!(since(&carried, 9), (Some(2), Some(0)), "a load the recording carried without missing hours does not start the seat again");
    let missed = states(&loaded(3), Registration::Chain(&ACTIVE_DATASET), &ACTIVE);
    assert_eq!(since(&missed, 9), (Some(5), Some(1)), "a load that missed hours may have ended the seat unseen, so it is held before the load's first hour");

    let campaign = loaded(4);
    let instance = ACTIVE.instance(ACTIVE.defaults());
    let mut fold = (ACTIVE_DATASET.open)(&instance, &campaign.facts);
    let mut cursor = campaign.recording.cursor(0, ACTIVE_DATASET.inputs);
    for hour in 0..=4 {
        fold.hour(&cursor.at(hour, hour == 0));
        fold.take(&mut Vec::new());
    }
    let mut records = Vec::new();
    assert!(fold.export(&mut |key, bytes| records.push((key, bytes.to_vec()))));
    let mut next = (ACTIVE_DATASET.open)(&instance, &campaign.facts);
    next.import(&records).expect("the new run's fold takes the hand-over");
    next.joined(dataset::fold::Seam { last: 4, first: 5, handed: 4 });
    let mut cursor = campaign.recording.cursor(1, ACTIVE_DATASET.inputs);
    for hour in 5..=9 {
        next.hour(&cursor.at(hour, hour == 5));
        next.take(&mut Vec::new());
    }
    assert_eq!((number(cell(next.shown(), &seat, ideas::SINCE_AT)), number(cell(next.shown(), &seat, ideas::HELD_BEFORE_AT))), (Some(2), Some(0)), "the recorder's fold, handed the run before and told of the join, keeps the seat's since");
}

#[test]
fn politics_advisor_modifiers_list_each_role_cache_entry_by_its_recorded_definition_and_name_what_was_not_recorded() {
    let rec = recording(1, |s, _| {
        snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: 42, literal: b"KRR_kestrel".to_vec() }]);
        let definition = ModifierDefinitionRow {
            index: 9,
            token: 300,
            name_key: b"MODIFIER_ZPLANNING".to_vec(),
            flags: dataset::modifier_values::flags::PERCENT_TIMES_HUNDRED | dataset::modifier_values::flags::POSITIVE_IS_GOOD,
            precision: 1,
            ..ModifierDefinitionRow::default()
        };
        snapshot(s, TableId::ModifierDefinitions, &[definition]);
        snapshot(s, TableId::SimulationFeatures, &[SimulationFeatureRow::default()]);
        let role = |character, cache: Recorded<Option<AdvisorModifierCache>>| AdvisorRoleRow {
            character,
            country: KRR,
            ordinal: 0,
            key: b"high_command".to_vec(),
            idea: b"synth_adv_kestrel".to_vec(),
            slot: b"high_command".to_vec(),
            modifier_cache: cache,
            tooltip_keys: Recorded::Value(Some(vec![b"synth_hc_tip".to_vec()])),
        };
        let cache = AdvisorModifierCache { entries: vec![CachedModifier { definition: 9, value: 10_000 }, CachedModifier { definition: 77, value: 5_000 }] };
        snapshot(s, TableId::AdvisorRoles, &[role(7, Recorded::Value(Some(cache))), role(8, Recorded::NotRecorded)]);
    });
    let campaign = Campaign {
        recording: rec,
        stretches: vec![(0, 0, 3)],
        span: Span::new(0, 3).unwrap(),
        facts: Facts { names: Arc::new(names()), ..Facts::default() },
        witnessed: BTreeMap::new(),
    };
    let read = states(&campaign, Registration::Chain(&advisor_modifiers::DATASET), &ADVISOR_MODIFIERS);
    let at = &read[&2];
    let column = |key: &str| at.table.column(key).unwrap_or_else(|| panic!("no column {key}"));
    assert_eq!(words(cell(at, "7/0/0", column("name"))).as_deref(), Some("Planning Speed"), "a cached modifier is named by its recorded definition");
    assert_eq!(words(cell(at, "7/0/0", column("text"))).as_deref(), Some("+10.0%"));
    assert_eq!(words(cell(at, "7/0/0", column("slot"))).as_deref(), Some("high_command"));
    assert!(why(cell(at, "7/0/1", column("name"))).is_some_and(|why| why.contains("77")), "a cached modifier whose definition was not recorded says so");
    assert_eq!(words(cell(at, "7/0/2", column("name"))).as_deref(), Some("Commands from the rear"), "the role's tooltip lines follow its modifiers");
    assert!(why(cell(at, "8/0/0", column("name"))).is_some_and(|why| why.contains("not recorded")), "a role whose modifier cache was not recorded is one row naming why");
}
