use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use app_details::details::game_text;
use app_details::details::reading::Handle;
use content_reader_defines::defines;
use content_reader_key_names::equipment::Database;
use content_reader_key_names::key_name_products::{key_names_source, shared_key_names};
use content_reader_layers::ResolvedLayers;
use content_reader_layers::content::{GatherOptions, ResolvedContent, gather};
use content_reader_localisation::localisation::{self, Argument, Localisation};
use content_reader_military::industrial_organisations::{policies, read_policies};
use content_reader_military::mio_traits;
use content_reader_parser::parser::{Item, Kind, Operator, Value, parse_unclosed};
use content_reader_politics::occupation_laws;
use content_reader_script::scripted_keys::{Case, ScriptedKey};
use dashboard_text::catalogue::{Catalogue, View};
use dashboard_text::flag_choices::{self, Choices, RulingGroups};
use dashboard_text::identity::{CivilWars, NamingCountry, built_template_in};
use dashboard_text::scripted_text::{EventObject, EventScope, EventScopes, Link, ScopeName, ScriptedContent, ScriptedText};
use dashboard_text::scripted_text::scoped::{self, Evaluation, Request};
use dashboard_text::triggers::{self, Evaluator, Scopes, World, description};
use dashboard_text::variant_names::{self, Tags};
use dashboard_text::table_access::TokenNames;
use dashboard_text::{cryptology, division_history, modifier_text, naval_battle_name, occupation_law, organisation_quote, subunit_files, subunit_requirements, template_facts, unit_names};
use recorder_forms::recorded::open_immediate;
use replay::campaign::recorded::Threads;
use content_reader_regions::regions::StrategicRegion;
use content_reader_states::states::StateDefinition;
use replay_data::rows::{CharacterRow, LexicalTokenRow, ModifierBreakdownNode, NameOperands, Recorded, TableId, TemplateDisplayNameParts, tables};
use replay_frame::frame::{DecodedFrame, DivisionName, HourFrame, RecordedSource as _, Rowset};

use crate::out::Out;
use crate::{answers, hours};

const STACK: usize = 256 << 20;
const ASKINGS: usize = 9;

pub struct Wanted<'a> {
    pub recording: &'a Path,
    pub hours: &'a Path,
    pub game: PathBuf,
    pub user: PathBuf,
    pub cache: PathBuf,
    pub stack: Option<PathBuf>,
    pub language: Option<String>,
    pub groups: String,
    pub only: Option<BTreeSet<String>>,
    pub threads: usize,
}

fn text(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}

fn hash(words: &str) -> u64 {
    words.bytes().fold(0xcbf2_9ce4_8422_2325, |held, byte| (held ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3))
}

fn spread<T: Copy>(all: &[T], many: usize) -> Vec<T> {
    let mut places: Vec<usize> = (0..many).map(|at| if many < 2 { all.len() / 2 } else { at * all.len().saturating_sub(1) / (many - 1) }).collect();
    places.dedup();
    places.into_iter().filter_map(|at| all.get(at)).copied().collect()
}

const WORDS: [&str; 78] = [
    "GetName", "GetNameDef", "GetNameDefCap", "GetAdjective", "GetAdjectiveCap", "GetTag", "GetFlag", "GetNameWithFlag", "GetNonIdeologyName", "GetNonIdeologyNameDef", "GetNonIdeologyNameDefCap",
    "GetNonIdeologyAdjective", "GetNonIdeologyAdjectiveCap", "GetRulingIdeology", "GetRulingIdeologyNoun", "GetRulingParty", "GetRulingPartyLong", "GetOldName", "GetOldNameDef", "GetOldNameDefCap",
    "GetOldAdjective", "GetOldAdjectiveCap", "GetLeader", "GetCommunistLeader", "GetDemocraticLeader", "GetFascistLeader", "GetNeutralLeader", "GetCommunistParty", "GetDemocraticParty", "GetFascistParty",
    "GetNeutralParty", "GetPartySupport", "GetLastElection", "GetSheHe", "GetSheHeCap", "GetHerHim", "GetHerHimCap", "GetHerHis", "GetHerHisCap", "GetHersHis", "GetHersHisCap", "GetHerselfHimself",
    "GetHerselfHimselfCap", "GetManpower", "GetAgency", "GetFactionName", "GetPowerBalanceName", "GetPowerBalanceModDesc", "GetLeftSideName", "GetRightSideName", "GetActiveSideName", "GetTrendingSideName",
    "GetActiveRangeName", "GetActiveRangeModDesc", "GetActiveRangeRuleDesc", "GetActiveRangeActivationEffect", "GetActiveRangeDeactivationEffect", "GetChangeRateDesc", "GetBopTrendTextIcon", "GetID",
    "GetCapitalVictoryPointName", "GetContinent", "GetDateText", "GetDate", "GetYear", "GetMonth", "GetIdeology", "GetIdeologyGroup", "getname", "GETTAG", "GetNothing", "GetMadeParty", "getmadeleader", "GetParty",
    "", "(GetName)", "GetName ", "?GetName",
];
const WAYS: [&str; 46] = [
    "", "THIS.", "Root.", "From.", "Prev.", "from.owner.", "Prev.Owner.", "Prev.Controller.", "Prev.Occupied.", "Root.Capital.", "Root.OriginalCapital.", "Root.Capital.Owner.", "Root.Capital.Controller.",
    "Root.Capital.Occupied.", "Root.Overlord.", "Root.FactionLeader.", "Player.", "Player.Capital.", "From.From.", "Prev.Prev.", "Prev.From.", "Root.Root.", "GER.", "SPR.", "ENG.Capital.", "SOV.FactionLeader.", "D01.",
    "XXX.", "42.", "165.", "+42.Owner.", "-5.", "0.", "99999.", "sender.", "sender.Capital.", "guest.", "nobody.", "GER.Country.", "Country.", "State.", "Faction.", "Faction.Leader.", "Province.", "Root.Capital.State.",
    "Root.GER_adolf_hitler.",
];
const NUMBERS: [&str; 64] = [
    "?political_power", "?GER.political_power|.1", "?ROOT.stability|%0", "?PREV.PREV.manpower|H", "?FROM.num_of_factories|+0", "?global.year", "?global.num_days", "?GER.GetName", "?ROOT.GetNameDef", "?PREV.GetName",
    "?FROM.GetLeader|H", "?ROOT.GetActiveRangeName", "?ROOT.GetPowerBalanceName", "?ROOT.capital.GetName", "?ROOT.GetNothing", "?made_flag:days", "?made_flag:days_left", "?GER_made:days", "?var:made", "?temp_var:made_temp",
    "?made_temp|3", "?made_temp|=+2", "?made^0", "?ROOT.made^num", "?ROOT.made@GER", "?GER.made?5", "?1.5|2", "?-7|R", "?12345.678|*", "?12345678|^", "?0|%%1", "?random", "?ai_random", "?mtth:made", "?token:infantry",
    "?mio:made", "?sp:made", "?XXX.made", "?XXX.GetName", "?42.GetName", "?GER.GER_adolf_hitler", "?GER_adolf_hitler", "?made:x", "?made.made.made", "?ROOT.party_popularity@fascism|%1", "?ROOT.resource@oil|0", "?ROOT.building_level@dockyard|0",
    "?ROOT.max_manpower|Y0", "?ROOT.num_divisions|G", "?ROOT.opinion@ENG", "?ROOT.overlord.GetName", "?ROOT.faction_leader.GetName", "?FROM.id", "?PREV.id", "?PREV.owner.GetTag", "?PREV.controller", "?PREV.state_population_k|0",
    "?global.date", "?global.date.GetDateText", "?", "?|", "?.", "?ROOT.", "?\u{12}GER",
];

struct Texts {
    names: Vec<String>,
    texts: Vec<String>,
}

const GROUPS: [char; 3] = ['l', 'm', 'd'];

/// The texts that are asked: every one of the language with a bracket, one of each kind; brackets of every word on every way; and every name that scripts define, on some of them.
fn asked_texts(layers: &ResolvedLayers, words: &Localisation) -> Result<[Texts; 3], String> {
    let mut found = [(); 3].map(|()| Texts { names: Vec::new(), texts: Vec::new() });
    let mut known = HashSet::new();
    for (key, raw) in words.iter().filter(|(_, raw)| raw.contains('[')) {
        if known.insert(raw.to_owned()) {
            found[0].names.push(key.to_owned());
            found[0].texts.push(raw.to_owned());
        }
    }
    let mut add = |group: usize, name: String, text: String| {
        found[group].names.push(name);
        found[group].texts.push(text);
    };
    for way in WAYS {
        for word in WORDS {
            add(1, format!("{way}{word}"), format!("a [{way}{word}] b"));
        }
    }
    for number in NUMBERS {
        add(1, number.to_owned(), format!("[{number}]"));
    }
    for (name, text) in [("open", "a [GetName"), ("twice", "[GetName][GetTag]"), ("inner", "[[GetName]]"), ("nothing", ""), ("plain", "no bracket"), ("closing", "a ] b [GetTag] c ]")] {
        add(1, name.to_owned(), text.to_owned());
    }
    let mut paths: Vec<Vec<u8>> = layers.paths().map_err(|why| why.to_string())?.map(<[u8]>::to_vec).filter(|path| path.starts_with(b"common/scripted_localisation/") && path.ends_with(b".txt")).collect();
    paths.sort();
    paths.dedup();
    let mut defined = BTreeSet::new();
    for path in paths {
        let bytes = layers.read_path(&path).map_err(|why| why.to_string())?;
        let Ok((document, _)) = parse_unclosed(&bytes) else { continue };
        for item in document.items.iter().filter(|item| item.keyword_is("defined_text")) {
            let name = item.value.items().into_iter().flatten().filter(|field| field.keyword_is("name")).filter_map(|field| field.value.scalar_str()).next_back();
            defined.extend(name.map(str::to_owned));
        }
    }
    for name in defined {
        for way in ["", "Root.", "From.", "Prev.", "42.", "Root.Capital.Owner."] {
            add(2, format!("{way}{name}"), format!("[{way}{name}]"));
        }
    }
    Ok(found)
}

struct Hour<'a> {
    frame: &'a DecodedFrame,
    countries: Vec<u32>,
    states: Vec<u32>,
    others: Vec<EventObject>,
    factions: Vec<u64>,
    turn: usize,
}

impl<'a> Hour<'a> {
    fn of(frame: &'a DecodedFrame) -> Self {
        let mut slots: Vec<u32> = frame.complete::<tables::CountryLinks>().map(|rows| rows.iter().map(|row| row.canonical_slot).collect()).unwrap_or_default();
        slots.sort_unstable();
        slots.dedup();
        let states: Vec<u32> = frame.complete::<tables::States>().map(|rows| rows.iter().map(|row| row.id).collect()).unwrap_or_default();
        let mut others = vec![EventObject::Province(300), EventObject::Combat, EventObject::State(0), EventObject::Raid(77), EventObject::Unit(5), EventObject::Project { owner: 1, id: 2 }, EventObject::UnitLeader(1)];
        if let Ok(rows) = frame.complete::<tables::Characters>() {
            let all: Vec<u32> = rows.iter().map(|row| row.id).collect();
            others.extend(spread(&all, 5).into_iter().map(EventObject::Character));
        }
        if let Ok(rows) = frame.complete::<tables::UnitLeaders>() {
            let all: Vec<u64> = rows.iter().map(|row| u64::from(row.id) << 32 | u64::from(row.reference_type)).collect();
            others.extend(spread(&all, 3).into_iter().map(EventObject::UnitLeader));
            others.extend(spread(&all, 2).into_iter().map(|leader| EventObject::CountryUnitLeader { country: 1, leader }));
        }
        if let Ok(rows) = frame.complete::<tables::IndustrialOrganisations>() {
            let all: Vec<u64> = rows.iter().map(|row| row.organisation).collect();
            others.extend(spread(&all, 2).into_iter().map(EventObject::IndustrialOrganisation));
        }
        let factions = frame.complete::<tables::Factions>().map(|rows| rows.iter().map(|row| row.id).collect()).unwrap_or_default();
        Self { frame, countries: spread(&slots, 24), states: spread(&states, 24), others, factions, turn: frame.hour.unsigned_abs() as usize }
    }

    fn country(&self, at: usize) -> u32 {
        if self.countries.is_empty() { 1 } else { self.countries[at % self.countries.len()] }
    }

    fn state(&self, at: usize) -> u32 {
        if self.states.is_empty() { 1 } else { self.states[at % self.states.len()] }
    }
}

fn graph(this: EventObject, from: EventObject, prev: EventObject) -> EventScopes {
    let mut graph = EventScopes::new(vec![EventScope::of(this), EventScope::of(from), EventScope::of(prev)]);
    graph.scopes[0].from = Link::Scope(1);
    graph.scopes[0].prev = Link::Scope(2);
    graph.scopes[1].prev = Link::Scope(0);
    graph.scopes[2].root = Link::Scope(0);
    graph.scopes[2].from = Link::Unknown;
    graph
}

fn told(out: &mut String, answer: Result<String, String>) -> char {
    let (mark, words) = match answer {
        Ok(words) => ('S', words),
        Err(why) => ('R', why),
    };
    let _ = writeln!(out, "  {mark} {words:?}");
    mark
}

fn ask<'a>(text: &ScriptedText<'a>, world: &World<'a>, hour: &Hour<'a>, asking: usize, at: usize, raw: &str, said: &mut String) -> char {
    let (a, b, s) = (hour.country(at / ASKINGS + hour.turn), hour.country(at / 7 + hour.turn / 24 + 5), hour.state(at / 5 + hour.turn));
    let _ = writeln!(said, " {asking} {a} {b} {s}");
    let own = |country: u32| ScriptedText::new(hour.frame, text.localisation(), text.content(), country);
    match asking {
        0 => told(said, own(a).expand(raw)),
        1 => told(said, own(b).viewing(a).expand(raw)),
        2 => {
            let mut graph = graph(EventObject::Country(a), EventObject::Country(b), EventObject::State(s));
            graph.saved_targets.insert(1, vec![(b"sender".to_vec(), EventObject::Country(b)), (b"guest".to_vec(), EventObject::State(s))]);
            told(said, own(a).expand_in(raw, &graph))
        }
        3 => told(said, own(b).expand_in(raw, &graph(EventObject::State(s), EventObject::State(hour.state(at + 1)), EventObject::Country(a)))),
        4 => {
            let this = if at.is_multiple_of(3) { EventObject::CountryState { country: a, state: s } } else { hour.others[(at + hour.turn) % hour.others.len()] };
            told(said, own(a).expand_in(raw, &graph(this, EventObject::Country(b), this)))
        }
        5 => {
            let faction = if hour.factions.is_empty() || at.is_multiple_of(5) { None } else { Some(hour.factions[(at + hour.turn) % hour.factions.len()]) };
            let scopes = EventScopes::new(vec![EventScope::of(EventObject::Country(a))]);
            told(said, own(a).expand_in_description(raw, &scopes, 0, None, None, Some(faction)).0)
        }
        6 => {
            let names = [["Old Name", "the Old Name", "Old"].map(|name| name.as_bytes().to_vec()), ["", "", ""].map(|name| name.as_bytes().to_vec())];
            let mut scopes = graph(EventObject::Country(a), EventObject::Country(b), EventObject::State(s));
            scopes.scopes[0].random_seed_refusal = Some("the random values an event's text draws are not recorded");
            let [first, second] = names;
            let from = if at.is_multiple_of(4) { ScopeName::Unproven("nobody knows who it was".to_owned()) } else { ScopeName::Recorded(second) };
            told(said, own(a).expand_in(raw, &EventScopes::occurrence(scopes.scopes, vec![ScopeName::Recorded(first), from, ScopeName::Hour])))
        }
        7 => told(said, own(a).expand_in_without_random_seed(raw, &graph(EventObject::Country(a), EventObject::Country(b), EventObject::State(s)), "no seed is known here")),
        _ => {
            let evaluator = Evaluator::new(world, None);
            let set = [("made_temp", "3"), ("made", "7.5")].map(|(name, value)| Item {
                key: Some(b"set_temp_variable".to_vec()),
                key_quoted: false,
                operator: Operator::Equals,
                value: Value::Block(vec![Item { key: Some(name.as_bytes().to_vec()), key_quoted: false, operator: Operator::Equals, value: Value::Scalar(value.into()), kind: Kind::Bare }]),
                kind: Kind::Open,
            });
            let _ = evaluator.evaluate(&set, Scopes::of(triggers::Scope::Country(a)));
            let mark = told(said, own(a).expand_in_session(raw, &graph(EventObject::Country(a), EventObject::Country(b), EventObject::State(s)), 0, &evaluator));
            for name in ["made_temp", "made", "made_other"] {
                let _ = writeln!(said, "  {name} {:?}", evaluator.temp_value(name.as_bytes()).map(|value| value.map_err(|why| why.to_string())));
            }
            mark
        }
    }
}

fn texts_told<'a>(group: usize, texts: &Texts, wanted: &Wanted<'_>, text: &ScriptedText<'a>, world: &World<'a>, hour: &Hour<'a>, out: &mut String) {
    let asked = if group == 1 { ASKINGS } else { 3 };
    for (at, raw) in texts.texts.iter().enumerate() {
        let id = format!("{}{at}", GROUPS[group]);
        if wanted.only.as_ref().is_some_and(|only| !only.contains(&id)) {
            continue;
        }
        let (mut marks, mut said) = (String::new(), String::new());
        for asking in (0..ASKINGS).filter(|asking| (asking + at + hour.turn) % ASKINGS < asked) {
            marks.push(ask(text, world, hour, asking, at, raw, &mut said));
        }
        line(wanted, out, &id, &marks, &texts.names[at], &said);
    }
}

fn line(wanted: &Wanted<'_>, out: &mut String, id: &str, marks: &str, name: &str, said: &str) {
    let marks = if marks.is_empty() { "-" } else { marks };
    let _ = if wanted.only.is_some() { writeln!(out, "{id} {marks} {name}\n{said}") } else { writeln!(out, "{id} {marks} {:016x}", hash(said)) };
}

const TAGS: [&str; 5] = ["GER", "SOV", "XXX", "D01", "ger"];

/// Texts for whoever shows them outside the game's windows, and keys that a condition chooses.
fn outside_told<'a>(made: &Made, wanted: &Wanted<'_>, text: &ScriptedText<'a>, world: &World<'a>, hour: &Hour<'a>, out: &mut String) {
    let mut frame = hour.frame.clone();
    let mut read = |_: &[TableId], _: &mut DecodedFrame| Ok(());
    let only = |id: &str| wanted.only.as_ref().is_some_and(|only| !only.contains(id));
    for (at, raw) in made.texts[0].texts.iter().enumerate().filter(|(at, _)| (at + hour.turn) % 5 == 0) {
        let (id, place) = (format!("o{at}"), (at / 5 + hour.turn) % 7);
        if only(&id) {
            continue;
        }
        let (a, b, s) = (hour.country(at / 5 + hour.turn), hour.country(at / 11), hour.state(at / 5));
        let mut held = graph(EventObject::Country(a), EventObject::Country(b), EventObject::State(s));
        if place == 5 {
            held.scopes[0].root = Link::Scope(if at % 2 == 0 { 1 } else { 2 });
        }
        let occurrence = EventScopes::occurrence(held.scopes, vec![ScopeName::Hour, if at % 3 == 0 { ScopeName::Unproven("nobody knows".to_owned()) } else { ScopeName::Hour }, ScopeName::Hour]);
        let scope = match place {
            0 => scoped::Scope::Empty,
            1 => scoped::Scope::Country(a),
            2 => scoped::Scope::Tag(TAGS[at / 7 % TAGS.len()]),
            3 => scoped::Scope::State(s),
            4 if !hour.factions.is_empty() => scoped::Scope::Faction(hour.factions[at / 5 % hour.factions.len()]),
            _ => scoped::Scope::Occurrence(&occurrence),
        };
        let key = &made.texts[0].names[at];
        let asked = Evaluation { localisation: text.localisation(), content: text.content(), scope, key, text: raw };
        let answer = scoped::expand(&mut frame, asked, &mut |_, expand| (Vec::new(), expand()), &mut read).unwrap_or_else(|why| Err(format!("the frame was not read: {why}")));
        let mut said = format!(" {place}\n");
        let mark = told(&mut said, answer);
        line(wanted, out, &id, &mark.to_string(), key, &said);
    }
    for (at, (key, raw)) in made.shown.localisation.iter().enumerate().filter(|(at, _)| at % 97 == hour.turn / 24 % 97) {
        let id = format!("p{at}");
        if only(&id) {
            continue;
        }
        let mut said = String::new();
        let raw = if at % 3 == 0 { format!("{raw}[") } else { raw.to_owned() };
        let asked = Evaluation { localisation: text.localisation(), content: text.content(), scope: scoped::Scope::Country(hour.country(at)), key, text: &raw };
        let mark = told(&mut said, scoped::expand(&mut frame, asked, &mut |_, expand| (Vec::new(), expand()), &mut read).unwrap_or_else(|why| Err(why.to_string())));
        line(wanted, out, &id, &mark.to_string(), key, &said);
    }
    for (at, pair) in made.blocks.windows(2).enumerate().filter(|(at, _)| (at + hour.turn) % 11 == 0) {
        let id = format!("i{at}");
        if only(&id) {
            continue;
        }
        let icons = ScriptedKey { cases: vec![Case { key: "first".to_owned(), trigger: Some(pair[0].1.clone()) }, Case { key: "second".to_owned(), trigger: Some(pair[1].1.clone()) }] };
        let asked = Request::FocusIcon { localisation: text.localisation(), content: text.content(), tag: TAGS[at / 11 % TAGS.len()], icons: &icons };
        let mut said = String::new();
        let mark = told(&mut said, scoped::expand_captured(&mut frame, asked, &mut read).map_or_else(|why| Err(why.to_string()), |answer| answer.0));
        line(wanted, out, &id, &mark.to_string(), &pair[0].0, &said);
    }
    if let Ok(rows) = hour.frame.complete::<tables::Raids>() {
        let mut wings: Vec<u64> = rows.iter().map(|row| row.air_wing).chain([0, 1]).collect();
        wings.sort_unstable();
        wings.dedup();
        for wing in wings {
            Named { wanted, out, kind: "nx" }.put(format!("{wing:x}"), vec![world.raid_wing_name(wing).map(|name| String::from_utf8_lossy(&name).into_owned()).map_err(|why| why.to_string())]);
        }
    }
}

/// One line for each thing that has a name, all words of it in one hash.
struct Named<'a, 'b> {
    wanted: &'a Wanted<'b>,
    out: &'a mut String,
    kind: &'a str,
}

impl Named<'_, '_> {
    fn put(&mut self, id: impl std::fmt::Display, answers: Vec<Result<String, String>>) {
        let id = format!("{}{id}", self.kind);
        if self.wanted.only.as_ref().is_some_and(|only| !only.contains(&id)) {
            return;
        }
        let mut said = String::new();
        let marks: String = answers.into_iter().map(|answer| told(&mut said, answer)).collect();
        line(self.wanted, self.out, &id, &marks, "", &said);
    }
}

struct Beside {
    units: Result<subunit_requirements::Content, String>,
    keys: Result<BTreeSet<String>, String>,
    traits: Result<mio_traits::Catalog, String>,
    policies: Result<policies::Catalog, String>,
    laws: Result<occupation_laws::Laws, String>,
    names: Result<content_reader_division_names::division_names::Database, String>,
}

impl Beside {
    fn read(layers: &ResolvedLayers) -> Self {
        let source = || key_names_source(defines::read);
        Self {
            units: subunit_requirements::Content::load(layers).map_err(|why| why.to_string()),
            keys: subunit_files::subunit_keys(layers).map_err(|why| why.to_string()),
            traits: mio_traits::read(layers).map_err(|why| why.to_string()),
            policies: shared_key_names(layers, defines::read).and_then(|names| read_policies(layers, &names, &mut Vec::new())).map_err(|why| why.to_string()),
            laws: occupation_laws::read(layers).map_err(|why| why.to_string()),
            names: content_reader_division_names::division_names::read::<content_reader_parser::Diagnostic>(layers, &source()).map(|(names, _)| names).map_err(|why| why.to_string()),
        }
    }
}

fn ok(text: impl ToString) -> Result<String, String> {
    Ok(text.to_string())
}

fn names_told<'a>(wanted: &Wanted<'_>, shown: &Catalogue, beside: &Beside, text: &ScriptedText<'a>, world: &World<'a>, hour: &Hour<'a>, out: &mut String) {
    let frame = hour.frame;
    let words = &*shown.localisation;
    let language = &shown.recorded_language;
    let mut put = |kind: &str, id: String, answers: Vec<Result<String, String>>| Named { wanted, out, kind }.put(id, answers);
    let mut slots: Vec<u32> = frame.complete::<tables::CountryLinks>().map(|rows| rows.iter().map(|row| row.canonical_slot).collect()).unwrap_or_default();
    slots.sort_unstable();
    slots.dedup();
    for &slot in &slots {
        put("nc", slot.to_string(), vec![text.country_name(slot, false), text.country_name(slot, true), text.country_adjective(slot), text.country_tag(slot).map(str::to_owned), text.country_marked_name(slot)]);
    }
    if let Ok(rows) = frame.complete::<tables::States>() {
        for row in rows.iter() {
            put("ns", row.id.to_string(), vec![text.state_name(row.id)]);
        }
    }
    if let Ok(rows) = frame.complete::<tables::Provinces>() {
        for (at, row) in rows.iter().enumerate() {
            if row.victory_points > 0 || (at + hour.turn).is_multiple_of(40) {
                put("np", row.id.to_string(), vec![text.province_display_name(row.id)]);
            }
        }
    }
    if let Ok(rows) = frame.complete::<tables::Factions>() {
        for row in rows.iter() {
            put("nf", row.id.to_string(), vec![text.faction_name_by_id(row.id)]);
        }
    }
    if let Ok(rows) = frame.complete::<tables::PoliticalParties>() {
        for row in rows.iter() {
            put("ny", format!("{}.{}", row.country, row.id), vec![text.party_name(row, "XYZ", false), text.party_name(row, "XYZ", true)]);
        }
    }
    if let Ok(rows) = frame.complete::<tables::IndustrialOrganisations>() {
        for row in rows.iter() {
            let template = text.organisation_template(row.organisation);
            let filled = template.as_ref().map_err(Clone::clone).and_then(|(template, scopes)| text.expand_in(template, scopes));
            put("no", format!("{:x}", row.organisation), vec![template.map(|(template, _)| template), filled]);
        }
    }
    put("nd", "0".to_owned(), [0, 43_800_000, frame.hour, frame.hour - 5000, -7, i32::MIN, i32::MAX].map(|hour| text.date_text(hour)).to_vec());
    let view = HourFrame::from(frame);
    let designs = Tags::from_tables(view, true).and_then(|tags| {
        let units = beside.units.as_ref().map_err(Clone::clone)?;
        let rows = frame.complete::<tables::VariantDefinitions>().map_err(|why| why.to_string())?;
        Ok((tags, units, rows))
    });
    match &designs {
        Err(why) => put("nv", "0".to_owned(), vec![Err(why.clone())]),
        Ok((tags, units, rows)) => {
            let database: &Database = units.equipment_content();
            let mut orders = Vec::new();
            for row in rows.iter() {
                let raw = variant_names::raw_variant(row, frame.hour, tags, frame.lexical_rows());
                let (name, kind) = variant_names::variant_names(&raw, Some(shown));
                let own = raw.own_name(Some(shown));
                let order = database.get(&raw.token).ok_or_else(|| "no such equipment".to_owned()).and_then(|index| Ok((variant_names::variant_order(database, index, row, frame)?, variant_names::enabled_module_slots(database, index, frame)?)));
                let shape = order.as_ref().map(|(order, slots)| format!("{} {} {} {} {} {} {slots}", order.archetype_ordinal, order.parent_depth, order.upgrade_sum, order.creator_reference, order.creator_slot, order.id)).map_err(Clone::clone);
                put(
                    "nv",
                    format!("{:x}", row.id),
                    vec![
                        name.ok_or_else(|| "no name".to_owned()),
                        kind.ok_or_else(|| "no type".to_owned()),
                        own.map(|own| format!("{own:?}")),
                        ok(format!("{:?} {:?} {:?} {:?} {:?} {:?} {:?}", raw.token, raw.display_name, raw.suffix, raw.append, raw.name_tag, raw.type_tag, raw.refusals)),
                        ok(format!("{:?}", tags.tag_of(row.creator_link))),
                        shape,
                        TokenNames::new(frame).map_err(|why| why.to_string()).and_then(|tokens| units.equipment_key(&tokens, row).map(str::to_owned)),
                    ],
                );
                orders.extend(order.ok().map(|(order, _)| order));
            }
            for owner in [1, 5] {
                let mut sorted = orders.clone();
                sorted.sort_by(|left, right| variant_names::compare_variants(owner, owner, *left, *right).then(left.id.cmp(&right.id)));
                put("nw", owner.to_string(), vec![ok(sorted.iter().map(|order| order.id.to_string()).collect::<Vec<_>>().join(" "))]);
            }
        }
    }
    let objection = |text: &str| if text.contains('x') && text.len() % 5 == 0 { Err(format!("the font lacks {text}")) } else { Ok(()) };
    let rendered = |made: Result<template_facts::Rendered, String>| match made {
        Ok(made) => vec![Ok(made.text), ok(format!("{:?}", made.refused))],
        Err(why) => vec![Err(why)],
    };
    if let Ok(rows) = frame.complete::<tables::DivisionTemplateIcons>() {
        let sources = subunit_requirements::Sources::read(frame).map_err(|why| why.to_string());
        for row in rows.iter() {
            let mut answers = vec![template_facts::display_name(frame, row.template, words)];
            answers.extend(rendered(template_facts::template_with(frame, row.template, words, &objection)));
            answers.push(sources.as_ref().map_err(Clone::clone).and_then(|sources| {
                let units = beside.units.as_ref().map_err(Clone::clone)?;
                let made = units.template(row, sources).map_err(|why| why.to_string())?;
                let group = |group: &subunit_requirements::Group<'_>| format!("{:?} {} {} {:?}", group.identity, group.subunit.key, group.count, group.requirements);
                Ok(format!("{:?} {:?}", made.representative.as_ref().map(group), made.groups.iter().map(group).collect::<Vec<_>>()))
            }));
            put("nt", format!("{:x}", row.template), answers);
        }
    }
    let links = frame.complete::<tables::CountryLinks>().map(<[_]>::to_vec).unwrap_or_default();
    let canonical = |raw: u32| links.iter().find(|link| link.id == raw).map(|link| link.canonical_slot).ok_or_else(|| format!("country {raw} has no country links row"));
    let wars = CivilWars::new(frame);
    let looks = frame.complete::<tables::CountryAppearance>().map(<[_]>::to_vec).unwrap_or_default();
    let countries = frame.complete::<tables::Countries>().map(<[_]>::to_vec).unwrap_or_default();
    for row in &countries {
        let slot = row.canonical_slot;
        let mut answers = vec![
            wars.as_ref().map_err(Clone::clone).and_then(|wars| wars.holds(slot)).map(|held| held.to_string()),
            wars.as_ref().map_err(Clone::clone).and_then(|wars| wars.exists(slot)).map(|held| held.to_string()),
            ok(format!("{:?}", NamingCountry::read_with_appearance(frame, row, looks.iter().find(|look| look.country == row.id)).look.map(|look| (look.name_tag, look.original_or_own_tag, look.cosmetic_tag, look.civil_war)))),
        ];
        answers.extend(rendered(template_facts::country_with(frame, slot, words, canonical, &objection)));
        put("nk", slot.to_string(), answers);
    }
    match flag_choices::choices(frame) {
        Err(why) => put("ng", "0".to_owned(), vec![Err(why.to_string())]),
        Ok(Choices::Unavailable(why)) => put("ng", "0".to_owned(), vec![Err(why)]),
        Ok(Choices::Available { choices, incomplete }) => {
            put("ng", "0".to_owned(), vec![ok(format!("{incomplete:?}"))]);
            for choice in choices {
                put("ng", choice.raw.to_string(), vec![ok(format!("{} {:?} {:?}", choice.tag, choice.candidates, choice.refusal)), choice.key(|key| key.len() == 3).map(str::to_owned)]);
            }
        }
    }
    match flag_choices::ruling_groups(frame) {
        Err(why) => put("nr", "0".to_owned(), vec![Err(why.to_string())]),
        Ok(RulingGroups::Unavailable(why)) => put("nr", "0".to_owned(), vec![Err(why)]),
        Ok(RulingGroups::Available { groups, incomplete }) => put(
            "nr",
            "0".to_owned(),
            [ok(format!("{incomplete:?}"))].into_iter().chain(groups.into_iter().map(|(id, group)| group.map(|group| format!("{id} {}", group.unwrap_or_default())))).collect(),
        ),
    }
    if let Ok(rows) = frame.complete::<tables::OrdersGroupCounterInputs>() {
        for row in rows.iter() {
            put("nh", format!("{:x}", row.group), rendered(template_facts::hq_with(frame, row.group, words, &objection)));
        }
    }
    if let Ok(rows) = frame.complete::<tables::DivisionStatus>() {
        for row in rows.iter() {
            put("na", format!("{:x}", row.division), vec![unit_names::army_name(row, words, language, || beside.names.as_ref().map_err(Clone::clone))]);
        }
    }
    if let Ok(rows) = frame.complete::<tables::TaskForceCounterInputs>() {
        for row in rows.iter() {
            put("nu", format!("{:x}", row.task_force), vec![unit_names::task_force_name(row, words, language)]);
        }
    }
    if let Ok(rows) = frame.complete::<tables::DivisionHistory>() {
        for row in rows.iter().filter(|row| row.division % 7 == (hour.turn % 7) as u64) {
            let key = division_history::event_key(row);
            let date = division_history::date(row.hour);
            let arguments = division_history::arguments(row, "Somebody", "Somewhere", "Some place", &date);
            let told = key.as_ref().map_err(Clone::clone).and_then(|key| words.localise_with(key, &arguments).map_err(|why| why.to_string()));
            put("ne", format!("{:x}.{}.{}", row.division, row.list, row.ordinal), vec![key.map(|key| String::from_utf8_lossy(key).into_owned()), Ok(date.clone()), told]);
        }
    }
    let token = |key: &[u8], arguments: &[(&str, Argument<'_>)]| words.localise_with(key, arguments).map_err(|why| why.to_string());
    put("ne", "0".to_owned(), (0..5).map(|count| division_history::province_list(&["Alpha", "Beta", "Gamma", "Delta"][..count].iter().map(|name| (*name).to_owned()).collect::<Vec<_>>(), token)).collect());
    if let (Ok(rows), Ok(details)) = (frame.complete::<tables::IndustrialOrganisations>(), frame.complete::<tables::IndustrialOrganisationDetails>()) {
        for (row, details) in rows.iter().zip(details.iter()) {
            let cost = match (&beside.traits, &beside.policies) {
                (Ok(traits), Ok(policies)) => organisation_quote::policy_cost(frame, row, details, traits, policies, Ok(world)).map_err(|why| match why {
                    triggers::Undecided::Unknown(why) => why,
                    triggers::Undecided::Diverged(why) => format!("the game never returns: {why}"),
                }),
                (Err(why), _) | (_, Err(why)) => Err(why.clone()),
            };
            let owner = organisation_quote::owner_country(frame, row).map(|country| country.id.to_string());
            put("nq", format!("{:x}", row.organisation), vec![cost.as_ref().map(|cost| format!("{} {} {:?}", cost.local, cost.country, [0, 1, 50, 100, -3, 1000].map(|base| cost.quote(base)))).map_err(Clone::clone), owner]);
        }
    }
    match &beside.laws {
        Err(why) => put("nl", "0".to_owned(), vec![Err(why.clone())]),
        Ok(laws) => {
            for law in laws.definitions.values() {
                let pairs = [(0, 0), (0, 1), (3, 3), (4, 9)].map(|(a, b)| (hour.country(a + hour.turn), hour.country(b + hour.turn)));
                put("nl", law.token.clone(), pairs.map(|(a, b)| occupation_law::admitted(world, law, a, b).map(|held| held.to_string())).to_vec());
            }
        }
    }
}

/// Texts about what is there at the hour: flags and variables that are set, people by the word that scripts have for them, saved targets, and
/// states of which one country owns what another controls.
fn texts_of_hour(hour: &Hour<'_>, world: &World<'_>) -> Vec<(u32, String)> {
    let frame = hour.frame;
    let mut out = Vec::new();
    let links: BTreeMap<u32, u32> = frame.complete::<tables::CountryLinks>().map(|rows| rows.iter().map(|row| (row.id, row.canonical_slot)).collect()).unwrap_or_default();
    let literals: BTreeMap<u32, String> = frame.complete::<tables::LexicalTokens>().map(|rows| rows.iter().filter_map(|row| Some((row.token, String::from_utf8(row.literal.clone()).ok()?))).collect()).unwrap_or_default();
    let plain = |word: &str| !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
    let _ = world;
    if let Ok(rows) = frame.complete::<tables::ScriptFlags>() {
        for at in spread(&(0..rows.len()).collect::<Vec<_>>(), 300) {
            let row = &rows[at];
            let Some(word) = literals.get(&row.token).filter(|word| plain(word)) else { continue };
            let country = links.get(&row.scope_id).copied().unwrap_or(1);
            out.push((country, format!("[?{word}:days] [?{word}:days_left|1] [?{}.{word}:days]", row.scope_id)));
            out.push((country, format!("[?{word}:days_left]")));
        }
    }
    if let Ok(rows) = frame.complete::<tables::ScriptVariableNames>() {
        for at in spread(&(0..rows.len()).collect::<Vec<_>>(), 400) {
            let Ok(name) = std::str::from_utf8(&rows[at].name) else { continue };
            let a = hour.country(at);
            out.push((a, format!("[?{name}|2]")));
            out.push((a, format!("[?global.{name}] [?ROOT.{name}|%1]")));
            out.push((a, format!("[?ROOT.{name}.GetName]")));
        }
    }
    if let Ok(rows) = frame.complete::<tables::Characters>() {
        for at in spread(&(0..rows.len()).collect::<Vec<_>>(), 300) {
            let row = &rows[at];
            let word = u32::try_from(row.name_token_id).ok().and_then(|token| literals.get(&token));
            let Some(word) = word.filter(|word| plain(word)) else { continue };
            let country = links.get(&row.country).copied().unwrap_or(1);
            out.push((country, format!("[{word}.GetName], [Root.{word}.GetSheHe]")));
            out.push((country, format!("[?{word}.GetName]")));
        }
    }
    if let Ok(rows) = frame.complete::<tables::GlobalSavedEventTargets>() {
        for (at, row) in rows.iter().enumerate() {
            let Ok(name) = std::str::from_utf8(&row.name) else { continue };
            out.push((hour.country(at), format!("[{name}.GetName] [{name}.Owner.GetTag]")));
            out.push((hour.country(at), format!("[{name}.Capital.GetCapitalVictoryPointName]")));
        }
    }
    if let Ok(rows) = frame.complete::<tables::States>() {
        for (at, row) in rows.iter().enumerate().filter(|(at, row)| row.owner != row.controller || at % 9 == 0) {
            out.push((hour.country(at), format!("[{0}.GetName] [{0}.Owner.GetTag] [{0}.Controller.GetTag] [{0}.GetCapitalVictoryPointName] [{0}.GetContinent]", row.id)));
            out.push((hour.country(at), format!("[{}.Occupied.GetName]", row.id)));
        }
    }
    out.retain(|(_, text)| !text.contains(['\n', '\t', '\r']));
    out
}

fn hour_told<'a>(asked: &[(u32, String)], made: &Made, wanted: &Wanted<'_>, text: &ScriptedText<'a>, world: &World<'a>, hour: &Hour<'a>, out: &mut String) {
    for (at, (country, raw)) in asked.iter().enumerate() {
        let id = format!("y{at}");
        if wanted.only.as_ref().is_some_and(|only| !only.contains(&id)) {
            continue;
        }
        let mut said = String::new();
        let own = ScriptedText::new(hour.frame, text.localisation(), text.content(), *country);
        let marks: String = [own.expand(raw), own.expand_in(raw, &graph(EventObject::State(hour.state(at)), EventObject::Country(*country), EventObject::Country(hour.country(at))))].into_iter().map(|answer| told(&mut said, answer)).collect();
        line(wanted, out, &id, &marks, raw, &said);
    }
    if let Ok(laws) = &made.beside.laws {
        for law in laws.definitions.values() {
            let pairs = (0..40).map(|at| (hour.country(at / 2), hour.country(if at % 2 == 0 { at / 2 } else { at * 5 })));
            Named { wanted, out, kind: "yl" }.put(law.token.clone(), pairs.map(|(a, b)| occupation_law::admitted(world, law, a, b).map(|held| held.to_string())).collect());
        }
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThread() -> isize;
    fn GetCurrentProcess() -> isize;
    fn GetThreadTimes(thread: isize, created: *mut u64, exited: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
    fn GetProcessTimes(process: isize, created: *mut u64, exited: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
}

fn thread_ns() -> u64 {
    let (mut created, mut exited, mut kernel, mut user) = (0, 0, 0, 0);
    unsafe { GetThreadTimes(GetCurrentThread(), &mut created, &mut exited, &mut kernel, &mut user) };
    (kernel + user) * 100
}

fn process_ns() -> u64 {
    let (mut created, mut exited, mut kernel, mut user) = (0, 0, 0, 0);
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut created, &mut exited, &mut kernel, &mut user) };
    (kernel + user) * 100
}

const ROUNDS: usize = 5;
const ROUND_NS: u128 = 150_000_000;

/// The same work in five rounds after a first time, each long enough for the system's clock of the thread, which counts in steps of ten
/// milliseconds and is slow to ask. How much of it there was shows that both programs did the same.
fn measured(hour: i32, what: &str, mut work: impl FnMut() -> (usize, usize)) {
    let begun = std::time::Instant::now();
    let done = work();
    let first = begun.elapsed().as_nanos();
    let (begun, mut times) = (std::time::Instant::now(), 0);
    while begun.elapsed().as_nanos() < ROUND_NS / 10 {
        work();
        times += 1;
    }
    let times = u64::try_from(times * ROUND_NS / begun.elapsed().as_nanos()).unwrap_or(1).max(1);
    let mut costs: Vec<u64> = (0..ROUNDS)
        .map(|_| {
            let begun = thread_ns();
            for _ in 0..times {
                work();
            }
            (thread_ns() - begun) / times
        })
        .collect();
    costs.sort_unstable();
    eprintln!("cost {hour} | {what} | {} things {} letters | first {first} | {} {} {}", done.0, done.1, costs[0], costs[ROUNDS / 2], costs[ROUNDS - 1]);
}

fn letters(answers: impl IntoIterator<Item = Result<String, String>>) -> (usize, usize) {
    answers.into_iter().fold((0, 0), |(things, letters), answer| (things + 1, letters + answer.map_or_else(|why| why.len(), |own| own.len())))
}

/// What the work of an hour costs. Every round begins as a new hour does: with nothing worked out of the frame.
fn costs_told(made: &Made, frame: &DecodedFrame) {
    let hour = Hour::of(frame);
    let (words, scripted) = (&*made.shown.localisation, &made.scripted);
    let fresh = |country: u32| ScriptedText::new(frame, words, scripted, country);
    let raw = &made.texts[0].texts;
    let a = hour.country(hour.turn);
    measured(frame.hour, "one text", || letters([fresh(a).expand("[Root.GetName]")]));
    measured(frame.hour, "a hundred texts", || {
        let text = fresh(a);
        letters(raw.iter().step_by(raw.len() / 100).take(100).map(|raw| text.expand(raw)))
    });
    measured(frame.hour, "every text of the language", || {
        let text = fresh(a);
        letters(raw.iter().map(|raw| text.expand(raw)))
    });
    let mut slots: Vec<u32> = frame.complete::<tables::CountryLinks>().map(|rows| rows.iter().map(|row| row.canonical_slot).collect()).unwrap_or_default();
    slots.sort_unstable();
    slots.dedup();
    measured(frame.hour, "names of all countries", || {
        let text = fresh(a);
        letters(slots.iter().flat_map(|&slot| [text.country_name(slot, false), text.country_adjective(slot), text.country_marked_name(slot)]))
    });
    if let Ok(rows) = frame.complete::<tables::Provinces>() {
        measured(frame.hour, "names of provinces with victory points", || {
            let text = fresh(a);
            letters(rows.iter().filter(|row| row.victory_points > 0).map(|row| text.province_display_name(row.id)))
        });
    }
    if let (Ok(rows), Ok(units)) = (frame.complete::<tables::VariantDefinitions>(), &made.beside.units) {
        measured(frame.hour, "names of all designs", || match Tags::from_tables(HourFrame::from(frame), true) {
            Err(why) => (0, why.len()),
            Ok(tags) => letters(rows.iter().map(|row| {
                let (name, kind) = variant_names::variant_names(&variant_names::raw_variant(row, frame.hour, &tags, frame.lexical_rows()), Some(&made.shown));
                Ok(format!("{}{}", name.unwrap_or_default(), kind.unwrap_or_default()))
            })),
        });
        let database: &Database = units.equipment_content();
        measured(frame.hour, "order of all designs", || {
            let lexical = frame.lexical_rows();
            let mut orders: Vec<_> = rows
                .iter()
                .filter_map(|row| {
                    let at = lexical.binary_search_by_key(&row.equipment_token, |own| own.token).ok()?;
                    variant_names::variant_order(database, database.get(&lexical[at].literal[..])?, row, frame).ok()
                })
                .collect();
            orders.sort_by(|left, right| variant_names::compare_variants(1, 1, *left, *right).then(left.id.cmp(&right.id)));
            (orders.len(), 0)
        });
        if let Ok(rows) = frame.complete::<tables::DivisionTemplateIcons>() {
            measured(frame.hour, "needs of all division templates", || match subunit_requirements::Sources::read(frame) {
                Err(why) => (0, why.to_string().len()),
                Ok(sources) => rows.iter().fold((0, 0), |(things, groups), row| units.template(row, &sources).map_or((things, groups), |made| (things + 1, groups + made.groups.len()))),
            });
            let objection = |_: &str| Ok(());
            measured(frame.hour, "sheets of all division templates", || letters(rows.iter().map(|row| template_facts::template_with(frame, row.template, words, &objection).map(|made| made.text))));
            measured(frame.hour, "sheet of one division template", || letters(rows.iter().take(1).map(|row| template_facts::template_with(frame, row.template, words, &objection).map(|made| made.text))));
        }
    }
    if let Ok(rows) = frame.complete::<tables::DivisionStatus>() {
        measured(frame.hour, "names of all divisions", || letters(rows.iter().map(|row| unit_names::army_name(row, words, &made.shown.recorded_language, || made.beside.names.as_ref().map_err(Clone::clone)))));
    }
    let looks = frame.complete::<tables::CountryAppearance>().map(<[_]>::to_vec).unwrap_or_default();
    let countries = frame.complete::<tables::Countries>().map(<[_]>::to_vec).unwrap_or_default();
    measured(frame.hour, "civil wars and looks of all countries", || {
        let wars = CivilWars::new(frame);
        letters(countries.iter().map(|row| {
            let held = wars.as_ref().map_err(Clone::clone).and_then(|wars| wars.holds(row.canonical_slot));
            let look = NamingCountry::read_with_appearance(frame, row, looks.iter().find(|look| look.country == row.id)).look;
            Ok(format!("{held:?}{}", look.map_or(0, |look| look.name_tag.len())))
        }))
    });
    measured(frame.hour, "flags of all countries", || match flag_choices::choices(frame) {
        Ok(Choices::Available { choices, .. }) => letters(choices.into_iter().map(|own| Ok(own.candidates.concat()))),
        _ => (0, 0),
    });
    if let (Ok(rows), Ok(details), Ok(traits), Ok(policies)) = (frame.complete::<tables::IndustrialOrganisations>(), frame.complete::<tables::IndustrialOrganisationDetails>(), &made.beside.traits, &made.beside.policies) {
        measured(frame.hour, "costs of policies of all organisations", || {
            let text = fresh(a);
            let world = text.trigger_world();
            letters(rows.iter().zip(details.iter()).map(|(row, details)| world.as_ref().map_err(|why| (*why).to_string()).and_then(|world| organisation_quote::policy_cost(frame, row, details, traits, policies, Ok(world)).map(|cost| cost.quote(100).to_string()).map_err(|_| String::new()))))
        });
    }
    let no_tactic = |_: &[u8]| -> Result<Vec<u8>, String> { Err("no tactic is told here".to_owned()) };
    measured(frame.hour, "five hundred blocks of conditions in words", || {
        let text = fresh(a);
        let Ok(world) = text.trigger_world() else { return (0, 0) };
        let mut refusals = BTreeMap::new();
        letters(made.blocks.iter().step_by(made.blocks.len() / 500).take(500).map(|(_, items)| {
            let evaluator = Evaluator::new(world, None);
            let scopes = evaluator.fresh_country_scope(Some(a), None).map_err(|why| why.to_string())?;
            description::describe(items, &evaluator, &text, words, scopes, &[], &no_tactic, &mut refusals)
        }))
    });
}

/// What a trigger's description says with the names and texts of the hour.
fn conditions_told<'a>(blocks: &[(String, Vec<Item>)], wanted: &Wanted<'_>, text: &ScriptedText<'a>, world: &World<'a>, hour: &Hour<'a>, out: &mut String) {
    let no_tactic = |_: &[u8]| -> Result<Vec<u8>, String> { Err("no tactic is told here".to_owned()) };
    for (at, (name, items)) in blocks.iter().enumerate() {
        let id = format!("c{at}");
        if wanted.only.as_ref().is_some_and(|only| !only.contains(&id)) {
            continue;
        }
        let a = hour.country(at + hour.turn);
        let own = ScriptedText::new(hour.frame, text.localisation(), text.content(), a);
        let mut said = String::new();
        let mut marks = String::new();
        let evaluator = Evaluator::new(world, None);
        let mut refusals = BTreeMap::new();
        if let Ok(scopes) = evaluator.fresh_country_scope(Some(a), None) {
            let answer = description::describe(items, &evaluator, &own, text.localisation(), scopes, &[], &no_tactic, &mut refusals);
            marks.push(told(&mut said, answer));
            let evaluator = Evaluator::new(world, None).with_event_scopes(std::rc::Rc::new(std::cell::RefCell::new(graph(EventObject::Country(a), EventObject::Country(hour.country(at)), EventObject::State(hour.state(at))))));
            if let Ok(scopes) = evaluator.event_scopes(0) {
                let answer = description::describe(items, &evaluator, &own, text.localisation(), scopes, &[], &no_tactic, &mut refusals);
                marks.push(told(&mut said, answer));
            }
        }
        for (why, count) in refusals {
            let _ = writeln!(said, "  {count} {why}");
        }
        line(wanted, out, &id, &marks, name, &said);
    }
}

fn conditions(layers: &ResolvedLayers) -> Result<Vec<(String, Vec<Item>)>, String> {
    fn gather(path: &str, items: &[Item], known: &mut HashSet<String>, found: &mut Vec<(String, Vec<Item>)>) {
        for item in items {
            let Some(inside) = item.value.items() else { continue };
            let condition = item.key.as_deref().is_some_and(|key| ["available", "visible", "allowed", "trigger", "limit", "bypass"].iter().any(|name| key.eq_ignore_ascii_case(name.as_bytes())));
            if condition && !inside.is_empty() {
                if known.insert(format!("{inside:?}")) {
                    found.push((format!("{path} {}", found.len()), inside.to_vec()));
                }
            } else {
                gather(path, inside, known, found);
            }
        }
    }
    let mut paths: Vec<Vec<u8>> = layers.paths().map_err(|why| why.to_string())?.map(<[u8]>::to_vec).collect();
    paths.retain(|path| ["common/decisions/", "common/national_focus/", "common/occupation_laws/", "common/ideas/"].iter().any(|folder| path.starts_with(folder.as_bytes())) && path.ends_with(b".txt"));
    paths.sort();
    paths.dedup();
    let (mut known, mut found) = (HashSet::new(), Vec::new());
    for path in paths {
        let bytes = layers.read_path(&path).map_err(|why| why.to_string())?;
        if let Ok((document, _)) = parse_unclosed(&bytes) {
            gather(&String::from_utf8_lossy(&path), &document.items, &mut known, &mut found);
        }
    }
    Ok(found)
}

fn write_items(out: &mut Vec<u8>, items: &[Item]) {
    out.extend_from_slice(&(items.len() as u32).to_le_bytes());
    for item in items {
        out.push(u8::from(item.key.is_some()));
        text(out, item.key.as_deref().unwrap_or_default());
        out.push(u8::from(item.key_quoted));
        out.push(match item.operator {
            Operator::Equals => 0,
            Operator::Less => 1,
            Operator::Greater => 2,
        });
        out.push([Kind::Bare, Kind::Quoted, Kind::Equals, Kind::Less, Kind::Greater, Kind::Open, Kind::Close, Kind::Other, Kind::End, Kind::Comment, Kind::Code].iter().position(|kind| *kind == item.kind).unwrap_or(0) as u8);
        match &item.value {
            Value::Scalar(bytes) => {
                out.push(0);
                text(out, bytes);
            }
            Value::Block(inner) => {
                out.push(1);
                write_items(out, inner);
            }
            Value::Tagged { tag, items } => {
                out.push(2);
                text(out, tag);
                write_items(out, items);
            }
        }
    }
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 20
    }
    fn number(&mut self) -> i64 {
        let raw = self.next();
        let value = (self.next() << 24 ^ self.next()) as i64;
        match raw % 12 {
            0 => 0,
            1 => i64::MAX,
            2 => i64::MIN,
            3 => i64::MIN + 1,
            4 => -100_000,
            5 => 100_000,
            6 => value,
            7 => -value,
            _ => value % 5_000_000 - 1_000_000,
        }
    }
}

/// Rules that need no hour, with made-up numbers. A line holds what goes in and what comes out.
fn vectors(shown: &Catalogue, beside: &Beside) -> String {
    let mut out = String::new();
    let mut r = Random(20_261_225);
    for _ in 0..4000 {
        let (amount, active, threshold, strength, base, upgrade) = (r.number(), r.next() % 2, r.number(), r.number(), r.number(), r.number());
        let rule = cryptology::Defines { base, upgrade };
        let _ = writeln!(out, "code {amount} {active} {threshold} {strength} {base} {upgrade} = {} {:?} {:?}", cryptology::threshold(strength, rule), cryptology::fully_decrypted(amount, active as u8, Some(threshold)), cryptology::fully_decrypted(amount, active as u8, None));
    }
    let _ = writeln!(out, "codes = {:?}", shown.defines().and_then(cryptology::Defines::read).map(|own| (own.base, own.upgrade)));
    for _ in 0..4000 {
        let places: Vec<(u32, i32, i32, i32)> = (0..r.next() % 6).map(|_| ((r.next() % 9) as u32, (r.next() % 6000) as i32 - 200, (r.next() % 2200) as i32, (r.next() % 60) as i32 - 5)).collect();
        let (width, factor, cutoff, battle) = ((r.next() % 6000) as i32, r.number(), r.number() % 100_000_000, (r.next() % 9) as u32);
        let own = (battle, (r.next() % 5600) as i32, (r.next() % 2000) as i32);
        let position = |id: u32| places.iter().find(|place| place.0 == id).map_or([own.1, own.2], |place| [place.1, place.2]);
        let points = |id: u32| places.iter().find(|place| place.0 == id).filter(|place| place.3 != -5).map(|place| place.3).ok_or_else(|| format!("no points of {id}"));
        let picker = naval_battle_name::Picker { width, factor, cutoff, position: &position, victory_points: &points };
        let list: Vec<String> = places.iter().map(|place| format!("{}:{}:{}:{}", place.0, place.1, place.2, place.3)).collect();
        let _ = writeln!(out, "battle {width} {factor} {cutoff} {battle} {} {} {} = {:?}", own.1, own.2, if list.is_empty() { "-".to_owned() } else { list.join(",") }, picker.pick(battle, &places.iter().map(|place| place.0).collect::<Vec<_>>()));
    }
    for _ in 0..3000 {
        let pick = |r: &mut Random| ["-", "made_law", "other_law", "third_law"][(r.next() % 4) as usize];
        let (state, group, default, fallback) = (pick(&mut r), ["missing", "none", "unknown", "made_law", "group_law"][(r.next() % 5) as usize], pick(&mut r), pick(&mut r));
        let (resolved, missing, counts) = (!r.next().is_multiple_of(6), r.next().is_multiple_of(5), !r.next().is_multiple_of(3));
        let some = |text: &'static str| (text != "-").then_some(text.as_bytes());
        let input = occupation_law::LawInputs {
            state: some(state),
            key_resolved: resolved,
            overrides_missing: missing.then(|| "rows are missing".to_owned()),
            group: match group {
                "missing" => occupation_law::GroupLaw::Missing,
                "none" => occupation_law::GroupLaw::Law(None),
                "unknown" => occupation_law::GroupLaw::Unknown("the group is not known".to_owned()),
                law => occupation_law::GroupLaw::Law(Some(law.as_bytes())),
            },
            default: some(default).map(|law| (counts, law)),
            fallback: some(fallback).ok_or_else(|| "no fallback".to_owned()),
        };
        let valid = |law: &str| match law { "made_law" => Ok(true), "other_law" => Ok(false), _ => Err(format!("{law} is not known")) };
        let _ = writeln!(out, "law {state} {resolved} {missing} {group} {default} {counts} {fallback} = {:?}", occupation_law::law_for(input, valid));
    }
    for _ in 0..4000 {
        let count = r.next() % 7;
        let nodes: Vec<ModifierBreakdownNode> = (0..=count).map(|_| ModifierBreakdownNode { children: (r.next() % 3) as u32, value: r.number() % 3, name: format!("n{}", r.next() % 9).into_bytes() }).collect();
        let depth = (r.next() % 4) as i32 - 1;
        let leaf = |node: &ModifierBreakdownNode| if node.value == -2 { Err("a leaf refuses".to_owned()) } else { Ok(format!(" {}={}\n\n", String::from_utf8_lossy(&node.name), node.value)) };
        let list: Vec<String> = nodes.iter().map(|node| format!("{}:{}:{}", node.children, node.value, String::from_utf8_lossy(&node.name))).collect();
        let _ = writeln!(out, "tree {depth} {} = {:?}", list.join(","), modifier_text::breakdown(&nodes, modifier_text::Breakdown { depth, prefix: "<", suffix: ">" }, leaf));
    }
    for _ in 0..4000 {
        let row = replay_data::rows::ModifierDefinitionRow { flags: (r.next() % 512) as u32, precision: (r.next() % 7) as i32 - 1, postfix_key: if r.next().is_multiple_of(3) { b"DAY".to_vec() } else { Vec::new() }, ..Default::default() };
        let (value, precision, plus, invert) = (r.number(), (r.next() % 6) as i32 - 1, r.next().is_multiple_of(2), r.next().is_multiple_of(2));
        let made = modifier_text::value_text(&row, value, precision, plus, invert, |key, required| if required && key == b"NO" { Err("no NO".to_owned()) } else { Ok(format!("<{}{required}>", String::from_utf8_lossy(key))) });
        let _ = writeln!(out, "value {} {} {} {value} {precision} {plus} {invert} = {made:?}", row.flags, row.precision, if row.postfix_key.is_empty() { "-" } else { "DAY" });
    }
    for _ in 0..2000 {
        let list = |r: &mut Random, most: u64| -> Vec<u32> { (0..r.next() % most).map(|_| (r.next() % 30) as u32).collect() };
        let some: Vec<(u32, Vec<u32>)> = (0..r.next() % 5).map(|at| (at as u32 * 3 + 1, list(&mut r, 9))).collect();
        let others: Vec<(u32, Vec<u32>)> = (0..r.next() % 7).map(|at| (at as u32 * 2, list(&mut r, 6))).collect();
        let regions = some.iter().map(|(id, provinces)| (*id, StrategicRegion { provinces: provinces.clone(), ..Default::default() })).collect();
        let states = others.iter().map(|(id, provinces)| (*id, StateDefinition { provinces: provinces.clone(), ..Default::default() })).collect();
        let told = |all: &[(u32, Vec<u32>)]| if all.is_empty() { "-".to_owned() } else { all.iter().map(|(id, own)| format!("{id}:{}", own.iter().map(u32::to_string).collect::<Vec<_>>().join("."))).collect::<Vec<_>>().join(",") };
        let _ = writeln!(out, "places {} {} = {:?}", told(&some), told(&others), naval_battle_name::battle_name_candidates(&regions, &states, &|province| province % 7 != 3));
    }
    for literal in ["-", "Panzer", "\u{e9}t\u{e9}"] {
        for key in ["none", "-", "MADE_KEY"] {
            for country in [-1, 0, 7] {
                let parts = TemplateDisplayNameParts { literal: if literal == "-" { b"" } else { literal.as_bytes() }, fallback_key: match key { "none" => None, "-" => Some(b""), own => Some(own.as_bytes()) } };
                let _ = writeln!(out, "named {literal} {key} {country} = {:?}", unit_names::template_name(parts, country, |country, key| Ok(format!("<{country}:{}>", String::from_utf8_lossy(key)))));
            }
        }
    }
    for quote in [-5, 0, 1, 50] {
        for attached in [false, true] {
            let _ = writeln!(out, "price {quote} {attached} = {}", organisation_quote::shows_attach_cost(quote, attached));
        }
    }
    for custom in ["-", "Own_Name"] {
        for group in ["-", "GER_INF_01", "ger_inf_01", "SOV_INF_01", "ENG_ARM_01", "USA_Mar_01", "Nobody"] {
            for (order, ordered, programmatic, kind) in [(1, 1, 1, 0), (0, 1, 1, 0), (17, 1, 0, 0), (300, 1, 1, 0), (2, 0, 1, 0), (90, 0, 1, 0), (-4, 1, 1, 0), (1, 1, 1, 2), (3, 0, 0, 0)] {
                let bytes = |text: &str| if text == "-" { Vec::new() } else { text.as_bytes().to_vec() };
                let naming = Recorded::Value(Some(NameOperands { kind, order, ordered, programmatic, custom: bytes(custom), group: bytes(group) }));
                let name = DivisionName { division: 7, name: &Recorded::NotRecorded, naming: &naming, country_ordinal: &Recorded::NotRecorded };
                let told = unit_names::army_name(name, &shown.localisation, &shown.recorded_language, || beside.names.as_ref().map_err(Clone::clone));
                let _ = writeln!(out, "army {custom} {group} {order} {ordered} {programmatic} {kind} = {told:?}");
            }
        }
    }
    let words = [LexicalTokenRow { token: 5, literal: b"GER_made".to_vec(), ..Default::default() }];
    for (present, tag, line, generated) in [(0, 5, 1, 0), (1, 5, 12, 0), (1, 5, -1, 1), (1, 6, 3, 0), (1, 0, 3, 1)] {
        for spelled in [true, false] {
            let row = CharacterRow { id: 9, template_present: present, template_tag: tag, template_file: b"common/characters/made.txt".to_vec(), template_line: line, template_generated: generated, ..Default::default() };
            let told = built_template_in(&row, spelled.then_some(Rowset::Decoded(&words[..])));
            let _ = writeln!(out, "built {present} {tag} {line} {generated} {spelled} = {:?}", told.map(|own| (own.tag, String::from_utf8_lossy(&own.file).into_owned(), own.line, own.generated)));
        }
    }
    for (at, (key, _)) in shown.localisation.iter().enumerate().filter(|(at, _)| at % 40 == 0) {
        let _ = writeln!(out, "shown {key} {} = {:?}", at % 80 == 0, shown.localised(key, if at % 80 == 0 { View::Plain } else { View::Scripted }));
    }
    match &beside.keys {
        Ok(keys) => _ = writeln!(out, "keys = {keys:?}"),
        Err(why) => _ = writeln!(out, "keys = {why}"),
    }
    match &beside.units {
        Err(why) => _ = writeln!(out, "units = {why}"),
        Ok(units) => {
            let _ = writeln!(out, "dropped = {} {:?}", units.len(), units.dropped);
            for key in beside.keys.iter().flatten() {
                let _ = match units.subunit(key) {
                    None => writeln!(out, "unit {key} = none"),
                    Some(unit) => writeln!(out, "unit {key} = {} {:?} {} {:?} {:?} {:?} {:?}", unit.key, unit.sprite, unit.category, unit.model_priority, unit.can_be_parachuted, unit.sheet, ["Forest", "river", "nothing"].map(|name| unit.sheet.adjuster(name))),
                };
            }
            for equipment in &units.equipment.equipment {
                let key = String::from_utf8_lossy(&equipment.name).into_owned();
                let model = units.equipment_model(&key).map(|model| format!("{} {} {} {} {} {:?} {} {:?} {:?}", model.archetype, model.archetype_ordinal, model.family, model.model_priority, model.visual_level, model.model, model.depth, String::from_utf8_lossy(model.derived_variant_name), String::from_utf8_lossy(model.variant_name)));
                let whose = units.archetype_subunits(&key).map(|found| found.iter().map(|unit| unit.key.clone()).collect::<Vec<_>>().join(" "));
                let _ = writeln!(out, "equipment {key} = {} | {} | {:?}", model.unwrap_or_else(|why| why.to_string()), whose.unwrap_or_else(|why| why.to_string()), units.has_enabled_module_slots(&key, u64::MAX).ok());
            }
        }
    }
    out
}

struct Made {
    shown: Catalogue,
    scripted: ScriptedContent,
    beside: Beside,
    texts: [Texts; 3],
    blocks: Vec<(String, Vec<Item>)>,
}

fn make(wanted: &Wanted<'_>, recorded: &Catalogue) -> Result<Made, String> {
    let content = match &wanted.stack {
        None => Arc::clone(&recorded.content),
        Some(user) => {
            let gathered = gather(&GatherOptions { game_dir: wanted.game.clone(), user_dir: user.clone(), cache_dir: wanted.cache.join("stack"), dlc_order: None }).map_err(|why| why.to_string())?;
            Arc::new(ResolvedContent { layers: gathered.layers, stats: gathered.stats, changed: gathered.changed, notes: gathered.notes })
        }
    };
    let words = localisation::read(&content.layers, wanted.language.as_deref().unwrap_or(&recorded.recorded_language)).map_err(|why| why.to_string())?;
    let texts = asked_texts(&content.layers, &words)?;
    let language = recorded.recorded_language.clone();
    Ok(Made {
        beside: Beside::read(&content.layers),
        blocks: conditions(&content.layers)?,
        scripted: ScriptedContent::read(Arc::clone(&content), language.clone())?,
        shown: Catalogue::from_parts(content, dashboard_core::presentation::Presentation::default(), Arc::new(words), content_reader_gfx::gfx::SpriteSet::default(), Vec::new(), Vec::new(), language, Err("no pictures here".to_owned()), None),
        texts,
    })
}

fn written(made: &Made) -> Vec<u8> {
    let mut out = Vec::new();
    for group in &made.texts {
        out.extend_from_slice(&(group.texts.len() as u32).to_le_bytes());
        for (name, raw) in group.names.iter().zip(&group.texts) {
            text(&mut out, name.as_bytes());
            text(&mut out, raw.as_bytes());
        }
    }
    out.extend_from_slice(&(made.blocks.len() as u32).to_le_bytes());
    for (name, items) in &made.blocks {
        text(&mut out, name.as_bytes());
        write_items(&mut out, items);
    }
    out
}

pub fn write(out: &Out, wanted: &Wanted<'_>) -> Result<(), String> {
    content_reader_layers::set_install_dirs(wanted.game.clone(), wanted.user.clone());
    content_reader_layers::content::set_hash_cache_dir(wanted.cache.join("hashes"));
    let (_, reader) = app_details::io::open(wanted.recording, &app_state::session::Joins::new())?;
    let viewed = open_immediate(wanted.recording, Threads::Global, None).map_err(|error| error.to_string())?;
    let histories = answers::histories(viewed.recorded.reader(), &hours::read(wanted.hours)?)?;
    drop(viewed);
    let every: Vec<TableId> = TableId::ALL.into_iter().collect();
    let mut kept: Option<Made> = None;
    let mut done: BTreeSet<i32> = BTreeSet::new();
    for (branch, hours) in histories {
        let hours: Vec<i32> = hours.into_iter().filter(|hour| done.insert(*hour)).collect();
        if hours.is_empty() {
            continue;
        }
        let handle = Handle::over(&*reader.live(branch)?);
        let own = game_text::of(handle.facts())?;
        let first = kept.is_none();
        let made = match kept.take() {
            Some(made) => made,
            None => game_text::scoped(&own, || make(wanted, &own.catalogue))?,
        };
        if first {
            out.put("texts.bin", written(&made)).map_err(|error| error.to_string())?;
            out.put("language.txt", &made.shown.recorded_language).map_err(|error| error.to_string())?;
            if wanted.groups.contains('$') {
                game_text::scoped(&own, || -> Result<(), String> {
                    let begun = process_ns();
                    let read = ScriptedContent::read(Arc::clone(&made.shown.content), made.shown.recorded_language.clone())?;
                    let named = process_ns();
                    let frame = handle.rows(&[(hours[0], &every)]).pop().ok_or("the hour was not read")?.map_err(|why| format!("{why:?}"))?;
                    let ready = process_ns();
                    let done = triggers::inputs::unrecorded(|| {
                        let text = ScriptedText::new(&frame, &made.shown.localisation, &read, 1);
                        letters(made.texts[0].texts.iter().map(|raw| text.expand(raw)))
                    });
                    eprintln!("opening | {} things {} letters | {} ns of all threads to read, {} for every text of the language the first time", done.0, done.1, named - begun, process_ns() - ready);
                    Ok(())
                })?;
            }
            if wanted.groups.contains('v') {
                out.put("vectors.txt", game_text::scoped(&own, || vectors(&made.shown, &made.beside))).map_err(|error| error.to_string())?;
            }
        }
        if wanted.groups.contains('$') {
            for &hour in &hours {
                let frame = handle.rows(&[(hour, &every)]).pop().ok_or("the hour was not read")?.map_err(|why| format!("{why:?}"))?;
                game_text::scoped(&own, || triggers::inputs::unrecorded(|| costs_told(&made, &frame)));
            }
            kept = Some(made);
            continue;
        }
        let (next, failed) = (AtomicUsize::new(0), Mutex::new(None));
        std::thread::scope(|scope| {
            for _ in 0..wanted.threads.min(hours.len()) {
                let work = || {
                    while let Some(&hour) = hours.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let told = (|| {
                            let frame = handle.rows(&[(hour, &every)]).pop().ok_or("the hour was not read")?.map_err(|why| format!("{why:?}"))?;
                            let said = game_text::scoped(&own, || {
                                triggers::inputs::unrecorded(|| {
                                    let at = Hour::of(&frame);
                                    let text = ScriptedText::new(&frame, &made.shown.localisation, &made.scripted, at.country(at.turn));
                                    let world = text.trigger_world()?;
                                    let mut said = String::new();
                                    for (group, texts) in made.texts.iter().enumerate() {
                                        if wanted.groups.contains(GROUPS[group]) {
                                            texts_told(group, texts, wanted, &text, world, &at, &mut said);
                                        }
                                    }
                                    if wanted.groups.contains('n') {
                                        names_told(wanted, &made.shown, &made.beside, &text, world, &at, &mut said);
                                    }
                                    if wanted.groups.contains('o') {
                                        outside_told(&made, wanted, &text, world, &at, &mut said);
                                    }
                                    if wanted.groups.contains('y') {
                                        let asked = texts_of_hour(&at, world);
                                        out.put(&format!("asked-{hour}.tsv"), asked.iter().map(|(country, raw)| format!("{country}\t{raw}\n")).collect::<String>()).map_err(|error| error.to_string())?;
                                        hour_told(&asked, &made, wanted, &text, world, &at, &mut said);
                                    }
                                    if wanted.groups.contains('c') {
                                        conditions_told(&made.blocks, wanted, &text, world, &at, &mut said);
                                    }
                                    Ok::<_, String>(said)
                                })
                            })?;
                            out.put(&format!("{hour}.txt"), said).map_err(|error| error.to_string())
                        })();
                        if let Err(why) = told {
                            *failed.lock().unwrap_or_else(PoisonError::into_inner) = Some(format!("hour {hour} of branch {branch}: {why}"));
                            return;
                        }
                    }
                };
                let started = std::thread::Builder::new().name("texts".into()).stack_size(STACK).spawn_scoped(scope, work);
                if let Err(why) = started {
                    *failed.lock().unwrap_or_else(PoisonError::into_inner) = Some(why.to_string());
                }
            }
        });
        if let Some(why) = failed.into_inner().unwrap_or_else(PoisonError::into_inner) {
            return Err(why);
        }
        kept = Some(made);
    }
    Ok(())
}
