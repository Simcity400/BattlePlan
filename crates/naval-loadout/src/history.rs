use crate::admirals::{self, Admiral};
use crate::spirits;
use content_reader_defines::defines;
use content_reader_key_names::{
    country_tags,
    equipment::Database as Equipment,
    key_name_products::KeyNamesExt as _,
    scripted_effects::{self, ScriptedEffects},
    scripted_triggers,
};
use content_reader_layers::{
    ResolvedLayers,
    script_files::{self, ScriptPath},
};
use content_reader_parser::{
    fields::invalid,
    fixed5::{decimal_i32, script_fixed5},
    parser::{self, Item, Kind, Operator, Value},
};
use content_reader_politics::ideas::{self, IdeaCatalogue};
use content_reader_script::scripted_trigger_grammar::{Lookup, ScriptedTriggers};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
};

pub type Date = (u16, u8, u8);

const COUNTRIES: &str = "history/countries/";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Start {
    pub tag: String,
    pub date: Date,
    pub capital: Option<u32>,
    pub cosmetic_tag: Option<String>,
    pub ruling_party: Option<String>,
    pub technologies: BTreeSet<String>,
    pub ideas: Vec<String>,
    pub bonuses: BTreeMap<String, BTreeMap<String, i64>>,
    pub focuses: Vec<String>,
    pub grand_doctrine: Option<String>,
    pub subdoctrines: Vec<String>,
    pub mastery: BTreeMap<String, i64>,
    pub designs: Vec<StartDesign>,
    pub fleets: Vec<Fleet>,
    pub admirals: Vec<String>,
    pub created_admirals: Vec<Admiral>,
    pub skipped: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartDesign {
    pub name: String,
    pub hull: String,
    pub modules: BTreeMap<String, String>,
    pub upgrades: BTreeMap<String, u8>,
    pub maker: Option<String>,
    pub role_icon: Option<i32>,
    pub obsolete: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fleet {
    pub name: String,
    pub naval_base: Option<u32>,
    pub forces: Vec<Force>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Force {
    pub name: String,
    pub location: Option<u32>,
    pub ships: Vec<StartShip>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartShip {
    pub name: String,
    pub class: String,
    pub hull: String,
    pub design: Option<String>,
    pub designer: String,
    pub experience: Option<i64>,
    pub pride: bool,
}

impl Start {
    pub fn ships(&self) -> impl Iterator<Item = &StartShip> {
        self.fleets.iter().flat_map(|fleet| &fleet.forces).flat_map(|force| &force.ships)
    }

    pub fn design(&self, hull: &str, name: &str) -> Option<&StartDesign> {
        self.designs.iter().rev().find(|design| design.hull.eq_ignore_ascii_case(hull) && design.name == name)
    }
}

pub fn countries(layers: &ResolvedLayers) -> io::Result<Vec<(String, String)>> {
    Ok(Library::shared(layers)?.files.iter().map(|(tag, path)| (tag.clone(), path.to_string())).collect())
}

pub fn has_navy(layers: &ResolvedLayers, tag: &str, date: Date) -> io::Result<bool> {
    let library = Library::shared(layers)?;
    let mut reader = Reader::new(layers, &library, tag, date);
    reader.history()?;
    reader.fleets()?;
    Ok(reader.start.ships().next().is_some())
}

pub fn read(layers: &ResolvedLayers, tag: &str, date: Date) -> io::Result<Start> {
    let library = Library::shared(layers)?;
    let mut reader = Reader::new(layers, &library, tag, date);
    reader.history()?;
    reader.fleets()?;
    let Reader { mut start, recruits, tracks, variables, spirits, .. } = reader;
    let dynamics = spirits::dynamics(layers)?;
    for token in spirits {
        match dynamics.find(&token) {
            Ok(Some(held)) if spirits::naval(held) => {
                let set = |_, name: &[u8]| variables.get(&String::from_utf8_lossy(name).to_ascii_lowercase()).copied().unwrap_or(0);
                let values = spirits::valued(held, set);
                if !values.is_empty() {
                    start.bonuses.insert(token, values);
                }
            }
            Ok(_) => {}
            Err(why) => start.skipped.push(why),
        }
    }
    let roster = admirals::roster(layers)?;
    start.subdoctrines = tracks.into_values().collect();
    start.admirals = recruits.into_iter().filter(|token| roster.admirals.contains_key(token)).collect();
    start.skipped.extend(roster.unread.iter().cloned());
    Ok(start)
}

pub(crate) fn field<'a>(items: &'a [Item], key: &str) -> Option<&'a Value> {
    items.iter().rev().find(|item| item.keyword_is(key)).map(|item| &item.value)
}

pub(crate) fn word(value: &Value) -> Option<String> {
    value.read_string().map(|text| String::from_utf8_lossy(text).into_owned())
}

pub(crate) fn words(value: &Value) -> Vec<String> {
    match value.items() {
        Some(items) => items.iter().filter(|item| item.key.is_none()).filter_map(|item| word(&item.value)).collect(),
        None => word(value).into_iter().collect(),
    }
}

pub(crate) fn script(items: &[Item]) -> String {
    let texts: Vec<String> = items
        .iter()
        .map(|item| {
            let value = match &item.value {
                Value::Scalar(text) if item.kind == Kind::Quoted => format!("\"{}\"", String::from_utf8_lossy(text)),
                Value::Scalar(text) => String::from_utf8_lossy(text).into_owned(),
                Value::Block(items) => format!("{{ {} }}", script(items)),
                Value::Tagged { tag, items } => format!("{} {{ {} }}", String::from_utf8_lossy(tag), script(items)),
            };
            match &item.key {
                Some(key) => {
                    format!("{} {} {value}", String::from_utf8_lossy(key), String::from_utf8_lossy(item.operator.text()))
                }
                None => value,
            }
        })
        .collect();
    texts.join(" ")
}

fn number(value: &Value) -> Option<u32> {
    u32::try_from(decimal_i32(value.scalar()?)).ok()
}

fn children(item: &Item) -> &[Item] {
    item.value.items().unwrap_or_default()
}

fn yes(item: &Item) -> Option<bool> {
    parser::read_bool(item.value.scalar()?)
}

fn dated(text: &[u8]) -> Option<Date> {
    let mut parts = std::str::from_utf8(text).ok()?.split('.');
    let date = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    let hour = parts.next().is_none_or(|hour| hour.parse::<u8>().is_ok());
    (hour && parts.next().is_none()).then_some(date)
}

fn document(layers: &ResolvedLayers, path: &ScriptPath) -> io::Result<Vec<Item>> {
    let bytes = path.read(layers).map_err(|error| io::Error::new(error.kind(), format!("{path}: {error}")))?;
    let (document, _) = parser::parse_unclosed(&bytes).map_err(|error| invalid(format!("{path}: {error}")))?;
    Ok(document.items)
}

struct Grand {
    folder: String,
    naval: bool,
    tracks: Vec<String>,
}

#[derive(Default)]
struct Doctrines {
    grand: BTreeMap<String, Grand>,
    tracks: BTreeMap<String, String>,
}

impl Doctrines {
    fn read(layers: &ResolvedLayers) -> io::Result<Self> {
        let definitions = |folder: &str| -> io::Result<Vec<(String, Vec<Item>)>> {
            let mut found = Vec::new();
            let listed = layers.listed_layer_paths(folder.as_bytes())?;
            for path in script_files::load_order_paths(folder.as_bytes(), b".txt", listed.iter().map(Vec::as_slice)) {
                for item in document(layers, &ScriptPath::new(path))? {
                    if let (Some(key), Value::Block(items)) = (&item.key, item.value) {
                        found.push((String::from_utf8_lossy(key).to_ascii_lowercase(), items));
                    }
                }
            }
            Ok(found)
        };
        let naval: BTreeSet<String> = definitions("common/doctrines/folders/")?
            .into_iter()
            .filter(|(_, items)| field(items, "ledger").and_then(word).is_some_and(|ledger| ledger.eq_ignore_ascii_case("navy")))
            .map(|(token, _)| token)
            .collect();
        let mut doctrines = Self::default();
        for (token, items) in definitions("common/doctrines/grand_doctrines/")? {
            let folder = field(&items, "folder").and_then(word).unwrap_or_default().to_ascii_lowercase();
            let tracks = field(&items, "tracks").map(words).unwrap_or_default();
            doctrines.grand.insert(
                token,
                Grand {
                    naval: naval.contains(&folder),
                    folder,
                    tracks: tracks.iter().map(|track| track.to_ascii_lowercase()).collect(),
                },
            );
        }
        for (token, items) in definitions("common/doctrines/subdoctrines/")? {
            if let Some(track) = field(&items, "track").and_then(word) {
                doctrines.tracks.insert(token, track.to_ascii_lowercase());
            }
        }
        Ok(doctrines)
    }

    fn grand(&self, name: Option<&String>) -> Option<&Grand> {
        self.grand.get(&name?.to_ascii_lowercase())
    }
}

pub(crate) struct Library {
    dlc: BTreeSet<String>,
    triggers: ScriptedTriggers,
    effects: ScriptedEffects,
    equipment: Arc<Equipment>,
    ideas: Arc<IdeaCatalogue>,
    doctrines: Doctrines,
    files: Vec<(String, ScriptPath)>,
}

const NESTING: usize = 64;

type Leaf<'a> = &'a dyn Fn(&Item) -> Option<bool>;

impl Library {
    pub(crate) fn shared(layers: &ResolvedLayers) -> io::Result<Arc<Self>> {
        layers.retained_recorded_product("naval history library", 2, b"", |layers| {
            let names = layers.key_names(defines::read)?;
            let known = country_tags::read_definitions(layers)?;
            let files = script_files::database_paths(layers, COUNTRIES)?
                .into_iter()
                .filter_map(|path| {
                    let tag = path.text().get(COUNTRIES.len()..COUNTRIES.len() + 3)?.to_ascii_uppercase();
                    known.contains_key(&tag).then_some((tag, path))
                })
                .collect();
            Ok(Self {
                dlc: layers.dlc_names()?,
                triggers: scripted_triggers::read(layers, defines::read)?,
                effects: scripted_effects::read(layers, &names)?,
                equipment: Equipment::shared_complete(layers, defines::read)?,
                ideas: ideas::catalogue(layers, &[])?,
                doctrines: Doctrines::read(layers)?,
                files,
            })
        })
    }

    pub(crate) fn holds(&self, items: &[Item], leaf: Leaf<'_>) -> Option<bool> {
        self.all(items, NESTING, leaf)
    }

    fn all(&self, items: &[Item], depth: usize, leaf: Leaf<'_>) -> Option<bool> {
        let mut held = Some(true);
        for item in items {
            match self.one(item, depth, leaf) {
                Some(true) => {}
                Some(false) => return Some(false),
                None => held = None,
            }
        }
        held
    }

    fn any(&self, items: &[Item], depth: usize, leaf: Leaf<'_>) -> Option<bool> {
        let mut held = Some(false);
        for item in items {
            match self.one(item, depth, leaf) {
                Some(true) => return Some(true),
                Some(false) => {}
                None => held = None,
            }
        }
        held
    }

    fn one(&self, item: &Item, depth: usize, leaf: Leaf<'_>) -> Option<bool> {
        let depth = depth.checked_sub(1)?;
        let key = item.keyword()?.folded();
        match key.as_slice() {
            b"and" | b"hidden_trigger" => self.all(item.value.items()?, depth, leaf),
            b"or" => self.any(item.value.items()?, depth, leaf),
            b"not" => self.any(item.value.items()?, depth, leaf).map(|held| !held),
            b"always" => yes(item),
            b"has_dlc" => word(&item.value).map(|name| self.dlc.contains(&name)),
            _ => match self.triggers.lookup(&key) {
                Lookup::Template(template) => {
                    let held = self.all(template.body.as_deref().ok()?, depth, leaf)?;
                    yes(item).map(|wanted| held == wanted)
                }
                Lookup::Missing => leaf(item),
            },
        }
    }

    fn stock(&self, hull: &str) -> Result<BTreeMap<String, String>, String> {
        let equipment = self.equipment.named(hull).ok_or_else(|| format!("{hull} is not equipment in these files"))?;
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        Ok(self.equipment.default_modules(equipment)?.into_iter().map(|(slot, module)| (text(slot), text(module))).collect())
    }
}

const READ: [&str; 25] = [
    "capital",
    "set_capital",
    "set_cosmetic_tag",
    "set_politics",
    "set_technology",
    "add_ideas",
    "remove_ideas",
    "add_timed_idea",
    "swap_ideas",
    "add_dynamic_modifier",
    "remove_dynamic_modifier",
    "create_equipment_variant",
    "recruit_character",
    "retire_character",
    "generate_character",
    "create_navy_leader",
    "add_naval_commander_role",
    "oob",
    "set_oob",
    "set_naval_oob",
    "load_oob",
    "set_grand_doctrine",
    "set_sub_doctrine",
    "add_mastery",
    "complete_national_focus",
];

fn commands(items: &[Item], found: &mut BTreeSet<String>) {
    for item in items {
        if let Some(name) = READ.into_iter().find(|name| item.keyword_is(name)) {
            found.insert(name.to_owned());
        } else {
            commands(children(item), found);
        }
    }
}

fn is_branch(item: &Item) -> bool {
    item.keyword_is("else") || item.keyword_is("else_if")
}

struct Reader<'a> {
    layers: &'a ResolvedLayers,
    library: &'a Library,
    source: String,
    start: Start,
    recruits: Vec<String>,
    tracks: BTreeMap<usize, String>,
    variables: BTreeMap<String, i64>,
    spirits: BTreeSet<String>,
    land_oob: Option<String>,
    naval_oob: Option<String>,
    loaded: Vec<String>,
    running: Vec<Vec<u8>>,
}

impl<'a> Reader<'a> {
    fn new(layers: &'a ResolvedLayers, library: &'a Library, tag: &str, date: Date) -> Self {
        Self {
            layers,
            library,
            source: String::new(),
            start: Start { tag: tag.to_owned(), date, ..Start::default() },
            recruits: Vec::new(),
            tracks: BTreeMap::new(),
            variables: BTreeMap::new(),
            spirits: BTreeSet::new(),
            land_oob: None,
            naval_oob: None,
            loaded: Vec::new(),
            running: Vec::new(),
        }
    }

    fn skip(&mut self, what: &str) {
        let note = format!("{}: {what}", self.source);
        if !self.start.skipped.contains(&note) {
            self.start.skipped.push(note);
        }
    }

    fn history(&mut self) -> io::Result<()> {
        let library = self.library;
        let mut entries = Vec::new();
        for (_, path) in library.files.iter().filter(|(tag, _)| *tag == self.start.tag) {
            for item in document(self.layers, path)? {
                let date = item.key.as_deref().and_then(dated);
                if date.is_none_or(|date| date <= self.start.date) {
                    entries.push((date, path, item));
                }
            }
        }
        if entries.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("{} has no history file in history/countries", self.start.tag),
            ));
        }
        entries.sort_by_key(|(date, ..)| *date);
        for block in entries.chunk_by(|a, b| a.0.is_none() && b.0.is_none() && a.1 == b.1) {
            let Some((date, path, first)) = block.first() else { continue };
            self.source = path.to_string();
            if date.is_some() {
                self.apply(&children(first).iter().collect::<Vec<_>>());
            } else {
                self.apply(&block.iter().map(|(_, _, item)| item).collect::<Vec<_>>());
            }
        }
        Ok(())
    }

    fn apply(&mut self, items: &[&Item]) {
        let mut rest = items;
        while let Some((item, after)) = rest.split_first() {
            rest = after;
            if item.keyword_is("if") {
                let branches = after.iter().take_while(|item| is_branch(item)).count();
                let (branches, after) = after.split_at(branches);
                rest = after;
                self.choose(item, branches);
            } else if is_branch(item) {
                self.skip(&format!("a branch follows no if: {}", script(std::slice::from_ref(*item))));
            } else {
                self.effect(item);
            }
        }
    }

    fn choose(&mut self, item: &Item, after: &[&Item]) {
        let mut limit: &[Item] = &[];
        let mut effects: Vec<&Item> = Vec::new();
        let mut branches: Vec<&Item> = Vec::new();
        for child in children(item) {
            if child.keyword_is("limit") {
                if limit.is_empty() {
                    limit = children(child);
                }
            } else if is_branch(child) && !effects.iter().rev().find(|held| !is_branch(held)).is_some_and(|held| held.keyword_is("if")) {
                branches.push(child);
            } else {
                effects.push(child);
            }
        }
        branches.extend(after);
        let held = if item.keyword_is("else") { Some(true) } else { self.library.holds(limit, &|item| self.trigger(item)) };
        match (held, branches.split_first()) {
            (Some(true), _) => self.apply(&effects),
            (Some(false), Some((next, after))) => self.choose(next, after),
            (Some(false), None) => {}
            (None, _) => {
                let mut lost = BTreeSet::new();
                commands(children(item), &mut lost);
                for branch in &branches {
                    commands(children(branch), &mut lost);
                }
                if lost.is_empty() && !self.source.starts_with(COUNTRIES) {
                    return;
                }
                let lost = if lost.is_empty() { "nothing this reads".to_owned() } else { lost.into_iter().collect::<Vec<_>>().join(", ") };
                self.skip(&format!("a block under {{ {} }}, which holds {lost}", script(limit)));
            }
        }
    }

    fn trigger(&self, item: &Item) -> Option<bool> {
        let value = word(&item.value)?;
        let absent = |held: bool| (held || self.start.focuses.is_empty()).then_some(held);
        match item.keyword()?.folded().as_slice() {
            b"tag" | b"original_tag" => Some(value == self.start.tag),
            b"has_idea" => absent(self.start.ideas.contains(&value)),
            b"has_tech" => absent(self.start.technologies.contains(&value.to_ascii_lowercase())),
            b"has_start_date" | b"date" => {
                let date = dated(value.as_bytes()).filter(|date| *date != self.start.date)?;
                Some(match item.operator {
                    Operator::Less => self.start.date < date,
                    Operator::Greater => self.start.date > date,
                    Operator::Equals => false,
                })
            }
            _ => None,
        }
    }

    fn effect(&mut self, item: &Item) {
        let Some(key) = item.keyword().map(|key| key.folded()) else { return };
        let value = &item.value;
        let items = children(item);
        match key.as_slice() {
            b"capital" => self.start.capital = number(value),
            b"set_capital" => self.start.capital = field(items, "state").and_then(number).or_else(|| number(value)),
            b"set_cosmetic_tag" => self.start.cosmetic_tag = word(value),
            b"drop_cosmetic_tag" => self.start.cosmetic_tag = None,
            b"set_politics" => {
                if let Some(party) = field(items, "ruling_party").and_then(word) {
                    self.start.ruling_party = Some(party);
                }
            }
            b"set_technology" => {
                for level in items {
                    let Some(token) = level.keyword().filter(|_| level.number()) else { continue };
                    let token = String::from_utf8_lossy(&token.folded()).into_owned();
                    if level.value.scalar().map_or(0, decimal_i32) > 0 {
                        self.start.technologies.insert(token);
                    } else {
                        self.start.technologies.remove(&token);
                    }
                }
            }
            b"add_ideas" => words(value).into_iter().for_each(|idea| self.add_idea(idea)),
            b"add_timed_idea" => field(items, "idea").and_then(word).into_iter().for_each(|idea| self.add_idea(idea)),
            b"remove_ideas" => {
                let gone = words(value);
                self.start.ideas.retain(|idea| !gone.contains(idea));
            }
            b"swap_ideas" => {
                let gone = field(items, "remove_idea").and_then(word);
                self.start.ideas.retain(|idea| Some(idea) != gone.as_ref());
                field(items, "add_idea").and_then(word).into_iter().for_each(|idea| self.add_idea(idea));
            }
            b"set_variable" => {
                let named = field(items, "var").and_then(word).zip(field(items, "value"));
                let plain = items.iter().find_map(|item| Some((item.key_str().ok()?.to_owned(), &item.value)));
                if let Some((name, value)) = named.or(plain) {
                    let text = value.scalar().unwrap_or_default();
                    let copied = self.variables.get(&String::from_utf8_lossy(text).to_ascii_lowercase()).copied();
                    self.variables.insert(name.to_ascii_lowercase(), copied.or_else(|| script_fixed5(text)).unwrap_or(0));
                }
            }
            b"add_dynamic_modifier" => self.spirits.extend(field(items, "modifier").and_then(word)),
            b"remove_dynamic_modifier" => {
                if let Some(gone) = field(items, "modifier").and_then(word) {
                    self.spirits.remove(&gone);
                }
            }
            b"create_equipment_variant" => self.design(items),
            b"recruit_character" => {
                if let Some(token) = word(value).filter(|token| !self.recruits.contains(token)) {
                    self.recruits.push(token);
                }
            }
            b"retire_character" => {
                let gone = word(value);
                self.recruits.retain(|token| Some(token) != gone.as_ref());
            }
            b"create_navy_leader" | b"add_naval_commander_role" => {
                match ["character", "name"].into_iter().find_map(|key| field(items, key).and_then(word)) {
                    Some(token) => self.start.created_admirals.push(admirals::commander(token, items)),
                    None => self.skip(&format!("an unnamed admiral: {}", script(items))),
                }
            }
            b"generate_character" => {
                let token = field(items, "token_base").and_then(word).unwrap_or_default();
                self.start.created_admirals.extend(admirals::character(self.library, token, items));
            }
            b"oob" | b"set_oob" => self.land_oob = word(value),
            b"set_naval_oob" => self.naval_oob = word(value),
            b"load_oob" => self.loaded.extend(word(value)),
            b"set_grand_doctrine" => self.grand_doctrine(value),
            b"set_sub_doctrine" => self.subdoctrine(value),
            b"add_mastery" => self.mastery(items),
            b"complete_national_focus" => self.start.focuses.extend(words(value)),
            b"hidden_effect" | b"root" | b"this" => self.apply(&items.iter().collect::<Vec<_>>()),
            b"effect_tooltip" | b"custom_effect_tooltip" => {}
            _ if key.eq_ignore_ascii_case(self.start.tag.as_bytes()) => self.apply(&items.iter().collect::<Vec<_>>()),
            _ => self.other(&key, item),
        }
    }

    fn other(&mut self, key: &[u8], item: &Item) {
        let library = self.library;
        let name = String::from_utf8_lossy(key).into_owned();
        match library.effects.bodies.get(key) {
            Some(Ok(_)) if self.running.iter().any(|running| running == key) => {
                self.skip(&format!("the scripted effect {name} runs itself"));
            }
            Some(Ok(body)) => {
                self.running.push(key.to_vec());
                let source = std::mem::replace(&mut self.source, format!("scripted effect {name}"));
                self.apply(&body.iter().collect::<Vec<_>>());
                self.source = source;
                self.running.pop();
            }
            Some(Err(why)) => self.skip(&format!("the scripted effect {name}: {why}")),
            None => {
                let mut lost = BTreeSet::new();
                commands(children(item), &mut lost);
                if !lost.is_empty() {
                    let lost: Vec<String> = lost.into_iter().collect();
                    let scope = String::from_utf8_lossy(item.key.as_deref().unwrap_or_default()).into_owned();
                    self.skip(&format!("{} inside {scope}", lost.join(", ")));
                }
            }
        }
    }

    fn add_idea(&mut self, token: String) {
        let ideas = &self.library.ideas.ideas;
        let law = |token: &str| ideas.idea(token).ok().flatten().filter(|idea| idea.law).map(|idea| &idea.group);
        if let Some(group) = law(&token) {
            self.start.ideas.retain(|held| law(held) != Some(group));
        }
        if !self.start.ideas.contains(&token) {
            self.start.ideas.push(token);
        }
    }

    fn design(&mut self, items: &[Item]) {
        let Some(hull) = field(items, "type").and_then(word) else {
            self.skip(&format!("a design without a type: {}", script(items)));
            return;
        };
        let name = field(items, "name").and_then(word).unwrap_or_else(|| hull.clone());
        let parent = field(items, "parent_version")
            .and_then(number)
            .and_then(|version| usize::try_from(version).ok()?.checked_sub(1))
            .and_then(|at| self.start.designs.iter().filter(|design| design.hull == hull).nth(at));
        let mut design = match parent {
            Some(parent) => StartDesign { modules: parent.modules.clone(), upgrades: parent.upgrades.clone(), ..StartDesign::default() },
            None => match self.library.stock(&hull) {
                Ok(modules) => StartDesign { modules, ..StartDesign::default() },
                Err(why) => {
                    self.skip(&format!("the design {name}: {why}"));
                    return;
                }
            },
        };
        for fitted in field(items, "modules").and_then(Value::items).unwrap_or_default() {
            match (fitted.key_str(), word(&fitted.value)) {
                (Ok(slot), Some(module)) if module.eq_ignore_ascii_case("empty") => {
                    design.modules.remove(slot);
                }
                (Ok(slot), Some(module)) => {
                    design.modules.insert(slot.to_owned(), module);
                }
                _ => self.skip(&format!("the design {name}: {}", script(std::slice::from_ref(fitted)))),
            }
        }
        for raised in field(items, "upgrades").and_then(Value::items).unwrap_or_default() {
            match (raised.key_str(), raised.value.scalar().map(decimal_i32).map(u8::try_from)) {
                (Ok(upgrade), Some(Ok(level))) => {
                    design.upgrades.insert(upgrade.to_owned(), level);
                }
                _ => self.skip(&format!("the design {name}: {}", script(std::slice::from_ref(raised)))),
            }
        }
        let modular = self.library.equipment.named(&hull).is_some_and(|equipment| !equipment.module_slots.is_empty());
        if modular && parser::read_bool_field(items, "mark_older_equipment_obsolete", false) {
            self.skip(&format!("the design {name} marks older designs of its kind obsolete"));
        }
        design.maker = field(items, "design_team")
            .and_then(word)
            .map(|maker| maker.strip_prefix("mio:").map(str::to_owned).unwrap_or(maker));
        design.role_icon = field(items, "role_icon_index").and_then(Value::scalar).map(decimal_i32);
        design.obsolete = parser::read_bool_field(items, "obsolete", false);
        design.name = name;
        design.hull = hull;
        self.start.designs.push(design);
    }

    fn grand_doctrine(&mut self, value: &Value) {
        let Some(name) = word(value) else { return };
        let library = self.library;
        match library.doctrines.grand(Some(&name)) {
            Some(grand) if grand.naval => {
                self.tracks.retain(|index, held| {
                    grand.tracks.get(*index) == library.doctrines.tracks.get(&held.to_ascii_lowercase())
                });
                self.start.grand_doctrine = Some(name);
            }
            Some(_) => {}
            None => self.skip(&format!("the grand doctrine {name} is not in these files")),
        }
    }

    fn subdoctrine(&mut self, value: &Value) {
        let items = value.items().unwrap_or_default();
        let Some(name) = field(items, "sub_doctrine").or(Some(value)).and_then(word) else { return };
        let library = self.library;
        let Some(track) = library.doctrines.tracks.get(&name.to_ascii_lowercase()) else {
            self.skip(&format!("the subdoctrine {name} is not in these files"));
            return;
        };
        let folder = field(items, "folder").and_then(word);
        let naval = library.doctrines.grand.values().any(|grand| {
            grand.naval && grand.tracks.contains(track) && folder.as_ref().is_none_or(|folder| folder.eq_ignore_ascii_case(&grand.folder))
        });
        if !naval {
            return;
        }
        let index = library.doctrines.grand(self.start.grand_doctrine.as_ref()).and_then(|grand| {
            match field(items, "track").and_then(number) {
                Some(index) => usize::try_from(index).ok().filter(|index| grand.tracks.get(*index) == Some(track)),
                None => grand.tracks.iter().position(|held| held == track),
            }
        });
        match index {
            Some(index) => {
                self.tracks.insert(index, name);
            }
            None => self.skip(&format!("the subdoctrine {name} has no track in the active naval doctrine")),
        }
    }

    fn mastery(&mut self, items: &[Item]) {
        let library = self.library;
        let Some(grand) = library.doctrines.grand(self.start.grand_doctrine.as_ref()) else { return };
        let Some(amount) = field(items, "amount").and_then(Value::scalar).and_then(script_fixed5) else {
            self.skip(&format!("mastery without an amount: {}", script(items)));
            return;
        };
        let wanted = |key: &str, held: &str| field(items, key).and_then(word).is_none_or(|name| name.eq_ignore_ascii_case(held));
        if !wanted("folder", &grand.folder) || !wanted("grand_doctrine", self.start.grand_doctrine.as_deref().unwrap_or_default()) {
            return;
        }
        let index = field(items, "index").and_then(number);
        for (at, name) in &self.tracks {
            let track = grand.tracks.get(*at).map(String::as_str).unwrap_or_default();
            if wanted("sub_doctrine", name) && wanted("track", track) && index.is_none_or(|index| usize::try_from(index) == Ok(*at)) {
                *self.start.mastery.entry(name.clone()).or_default() += amount;
            }
        }
    }

    fn fleets(&mut self) -> io::Result<()> {
        let mut names = std::mem::take(&mut self.loaded);
        names.extend(self.land_oob.take());
        names.extend(self.naval_oob.take());
        for name in names {
            let path = ScriptPath::from(format!("history/units/{name}.txt").as_str());
            self.source = path.to_string();
            if !self.layers.has_path(path.as_bytes())? {
                self.skip("the file is not installed");
                continue;
            }
            for item in document(self.layers, &path)? {
                if item.keyword_is("units") {
                    for fleet in children(&item).iter().filter(|item| item.keyword_is("fleet")) {
                        self.fleet(children(fleet));
                    }
                } else if item.keyword_is("instant_effect") {
                    self.apply(&children(&item).iter().collect::<Vec<_>>());
                }
            }
        }
        Ok(())
    }

    fn fleet(&mut self, items: &[Item]) {
        let mut fleet = Fleet {
            name: field(items, "name").and_then(word).unwrap_or_default(),
            naval_base: field(items, "naval_base").and_then(number),
            forces: Vec::new(),
        };
        for force in items.iter().filter(|item| item.keyword_is("task_force")).map(children) {
            let ships = force.iter().filter(|item| item.keyword_is("ship")).filter_map(|item| self.ship(children(item))).collect();
            fleet.forces.push(Force {
                name: field(force, "name").and_then(word).unwrap_or_default(),
                location: field(force, "location").and_then(number),
                ships,
            });
        }
        self.start.fleets.push(fleet);
    }

    fn ship(&mut self, items: &[Item]) -> Option<StartShip> {
        let equipment = field(items, "equipment").and_then(Value::items).unwrap_or_default();
        let held = equipment.first().and_then(|item| Some((item.key_str().ok()?.to_owned(), children(item))));
        let (Some(class), Some((hull, built))) = (field(items, "definition").and_then(word), held) else {
            self.skip(&format!("a ship without a type or hull: {}", script(items)));
            return None;
        };
        Some(StartShip {
            name: field(items, "name").and_then(word).unwrap_or_default(),
            class,
            hull,
            design: field(built, "version_name").and_then(word),
            designer: ["creator", "owner"]
                .into_iter()
                .find_map(|key| field(built, key).and_then(word))
                .unwrap_or_else(|| self.start.tag.clone()),
            experience: field(items, "start_experience_factor").and_then(Value::scalar).and_then(script_fixed5),
            pride: parser::read_bool_field(items, "pride_of_the_fleet", false),
        })
    }
}
