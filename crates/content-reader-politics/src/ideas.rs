use content_reader_key_names::key_name_products::KeyNamesExt as _;
use content_reader_script::idea_fields::{RuleNode, ledger, ledger_shape, rule_field};

use content_reader_layers::{ResolvedLayers, script_files};
use content_reader_key_names::characters::{self, Characters};
use content_reader_parser::{coverage::{Coverage, Gap}, crt::{Scanned, scan_i32}, parser::{Item, Kind, Unheld}, tokens::Token};
use content_reader_script::{key_names::{KeyNames, Point}, modifiers::{self, EquipmentBonus, Modifier, Modifiers, TargetedModifier}, native::{self, Field, Shape}, scope::ScopeKind};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct IdeaCategory {
    pub name: String,
    pub slots: Vec<String>,
    pub character_slots: Vec<String>,
    pub kind: Option<String>,
    pub hidden: bool,
    pub politics_tab: bool,
    pub ledger: u32,
    pub cost: Option<f64>,
    pub removal_cost: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct IdeaTags {
    categories: Vec<IdeaCategory>,
    cut: Option<(usize, Gap)>,
}

impl IdeaTags {
    pub fn resolve(&self, name: &str) -> Result<Option<&IdeaCategory>, &Gap> {
        for (index, category) in self.categories.iter().enumerate() {
            if let Some((known, gap)) = &self.cut
                && index >= *known
            {
                return Err(gap);
            }
            if category.name == name
                || category.slots.iter().any(|slot| slot == name)
                || category.character_slots.iter().any(|slot| slot == name)
            {
                return Ok(Some(category));
            }
        }
        match &self.cut {
            Some((_, gap)) => Err(gap),
            None => Ok(None),
        }
    }

    pub fn categories(&self) -> (&[IdeaCategory], Option<&Gap>) {
        (&self.categories, self.cut.as_ref().map(|(_, gap)| gap))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Idea {
    pub token: String,
    pub group: String,
    pub law: bool,
    pub designer: bool,
    pub default: bool,
    pub name: Option<String>,
    pub picture: Option<String>,
    pub modifiers: Modifiers,
    pub targeted: Vec<TargetedModifier>,
    pub equipment_bonuses: Vec<EquipmentBonus>,
    pub research_bonuses: Vec<Modifier>,
    pub traits: Vec<String>,
    pub rules: IdeaRules,
    pub cost: Option<f64>,
    pub removal_cost: Option<f64>,
    pub ledger: u32,
    pub level: i32,
    pub position: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdeaRules {
    pub values: Result<Vec<bool>, String>,
    pub description: String,
    pub overrides: BTreeMap<usize, String>,
}

impl Default for IdeaRules {
    fn default() -> Self {
        Self {
            values: crate::power_balance::rules().map(|rules| rules.iter().map(|rule| rule.2).collect()),
            description: String::new(),
            overrides: BTreeMap::new(),
        }
    }
}

impl IdeaRules {
    fn read_all(&mut self, fields: &[Item]) -> Result<(), String> {
        for field in fields {
            if field.keyword_is("desc") {
                self.description = field
                    .value
                    .read_str()
                    .map_err(|why| why.to_string())?
                    .to_owned();
            } else if field.keyword_is("override") {
                for entry in field.value.items().unwrap_or_default() {
                    let raw = content_reader_parser::fixed5::decimal_i32(entry.key.as_deref().unwrap_or_default());
                    let stored = self.values.as_ref().map_err(Clone::clone)?.len();
                    let index = usize::try_from(raw)
                        .ok()
                        .filter(|&index| index < stored)
                        .ok_or_else(|| {
                            format!("rule override index {raw} writes outside rule storage")
                        })?;
                    self.overrides.insert(
                        index,
                        entry
                            .value
                            .c_str()
                            .map_err(|why| why.to_string())?
                            .to_owned(),
                    );
                }
            } else if let Some(index) = crate::power_balance::rules()?
                .iter()
                .position(|rule| field.keyword_is(rule.0))
            {
                let values = self.values.as_mut().map_err(|why| why.clone())?;
                values[index] = field
                    .value
                    .scalar()
                    .and_then(content_reader_parser::parser::read_bool)
                    .unwrap_or(false);
            }
        }
        Ok(())
    }
}

impl Idea {
    pub fn sprite(&self) -> String {
        format!(
            "GFX_idea_{}",
            self.picture.as_deref().unwrap_or(&self.token)
        )
    }
    pub fn sprite_candidates(&self, tag: Option<&str>) -> Vec<String> {
        let own = format!("GFX_idea_{}", self.token);
        let picture = self.sprite();
        let mut candidates = if picture == own {
            vec![own]
        } else {
            vec![own, picture.clone()]
        };
        if let Some(tag) = tag {
            candidates.push(format!("{picture}_{tag}"));
        }
        candidates
    }
}

fn bool_token(item: &Item) -> Option<bool> {
    item.value.scalar().and_then(content_reader_parser::parser::read_bool)
}

fn fixed5_number(item: &Item) -> Option<f64> {
    modifiers::read_fixed5(item).map(|raw| raw as f64 / 100_000.0)
}

fn int32(item: &Item) -> Option<f64> {
    match scan_i32(item.value.scalar()?) {
        Scanned::Stored(value) => Some(f64::from(value)),
        Scanned::End | Scanned::NoMatch => None,
    }
}

fn keyword(item: &Item) -> Option<Vec<u8>> {
    item.keyword().map(|keyword| keyword.folded())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Loader {
    Tags,
    Ideas,
}

fn identity(name: &[u8]) -> Option<Vec<u8>> {
    (!matches!(name.first(), Some(b'0'..=b'9' | b'-'))).then(|| name.to_ascii_lowercase())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Path {
    New { officers: bool },
    Again,
}

#[derive(Clone, Debug)]
struct Groups<'a> {
    loader: Loader,
    officers: &'a [String],
    known: BTreeSet<Vec<u8>>,
    unknown: Option<String>,
}

impl Groups<'_> {
    fn path(&mut self, key: &[u8], quoted: bool) -> Result<Path, String> {
        let identity = identity(key);
        let held = identity.as_ref().is_some_and(|id| self.known.contains(id));
        if !held && let Some(unknown) = &self.unknown {
            return Err(format!(
                "group {} may be one the unknown rest of an earlier file registers ({unknown}), which changes how it is read",
                key.escape_ascii()
            ));
        }
        let path = if self.loader == Loader::Ideas && held && content_reader_parser::parser::looked_up(key, quoted)
        {
            Path::Again
        } else {
            Path::New {
                officers: self.officers.iter().any(|name| name.as_bytes() == key),
            }
        };
        self.known.extend(identity);
        Ok(path)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Node {
    Top,
    Categories,
    Category,
    Ledgers,
    Groups,
    Group(Path),
    Idea,
    Advisor,
    Rule(RuleNode),
    Mtth,
    Modifier(modifiers::Node),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Stop {
    ideas: usize,
    categories: usize,
    cause: String,
}

impl Stop {
    fn first(stop: Option<Self>, other: Self) -> Self {
        match stop {
            Some(stop) if (stop.ideas, stop.categories) <= (other.ideas, other.categories) => stop,
            _ => other,
        }
    }
}

struct Reading<'a> {
    groups: Groups<'a>,
    ideas: usize,
    categories: usize,
    group_start: usize,
    undecided: Vec<modifiers::Undecided>,
    stop: Option<Stop>,
}

impl Reading<'_> {
    fn stop(&mut self, cause: String) {
        self.stop.get_or_insert(Stop {
            ideas: self.group_start,
            categories: self.categories,
            cause,
        });
    }

    fn shape(&mut self, node: Node, field: &Field<'_>) -> Shape<Node> {
        let keyword = field.keyword();
        let keyword = keyword.as_deref();
        let shape = match node {
            Node::Top => match keyword {
                Some(b"idea_categories") => Shape::Object(Node::Categories),
                Some(b"ideas") => Shape::Object(Node::Groups),
                Some(b"slot_ledgers") if self.groups.loader == Loader::Tags => {
                    Shape::Object(Node::Ledgers)
                }
                _ => Shape::Skip,
            },
            Node::Categories => {
                self.categories += 1;
                Shape::Object(Node::Category)
            }
            Node::Category => match keyword {
                Some(
                    b"slot" | b"character_slot" | b"politics_tab" | b"hidden" | b"cost"
                    | b"removal_cost" | b"type",
                ) => Shape::One,
                Some(b"ledger") => ledger_shape(field),
                _ => Shape::Skip,
            },
            Node::Ledgers => ledger_shape(field),
            Node::Groups => {
                self.group_start = self.ideas;
                match self
                    .groups
                    .path(&field.key.text, field.key.kind == Kind::Quoted)
                {
                    Ok(path) => Shape::Object(Node::Group(path)),
                    Err(cause) => {
                        self.stop(cause);
                        Shape::Object(Node::Group(Path::New { officers: false }))
                    }
                }
            }
            Node::Group(Path::New { officers }) => match keyword {
                Some(b"law" | b"designer" | b"use_list_view") => Shape::One,
                _ if field.opens() => {
                    self.ideas += 1;
                    Shape::Object(if officers { Node::Advisor } else { Node::Idea })
                }
                _ => Shape::Skip,
            },
            Node::Group(Path::Again) => match keyword {
                Some(b"law" | b"designer") => Shape::One,
                _ => {
                    self.ideas += 1;
                    Shape::Object(Node::Idea)
                }
            },
            Node::Idea => match keyword {
                Some(
                    b"available" | b"cancel" | b"visible" | b"allowed" | b"allowed_civil_war"
                    | b"allowed_to_remove" | b"do_effect",
                ) => Shape::Trigger,
                Some(b"on_add" | b"on_remove") => Shape::EffectIn(ScopeKind::Country.bit()),
                Some(
                    b"cost" | b"removal_cost" | b"name" | b"picture" | b"level" | b"default"
                    | b"cancel_if_invalid" | b"is_good" | b"category",
                ) => Shape::One,
                Some(b"ledger") => ledger_shape(field),
                Some(b"modifier") => Shape::Object(Node::Modifier(modifiers::Node::Modifier)),
                Some(b"ai_will_do") => Shape::Object(Node::Mtth),
                Some(b"rule") => Shape::Object(Node::Rule(RuleNode::Rule)),
                Some(b"targeted_modifier") => {
                    Shape::Object(Node::Modifier(modifiers::Node::Targeted))
                }
                Some(b"research_bonus") => {
                    Shape::Object(Node::Modifier(modifiers::Node::ResearchBonus))
                }
                Some(b"equipment_bonus") => {
                    Shape::Object(Node::Modifier(modifiers::Node::EquipmentBonuses))
                }
                Some(b"traits") => Shape::List,
                _ => Shape::Skip,
            },
            Node::Advisor => characters::advisor_field(field).map(|role| match role {
                characters::Role::Modifier(modifier) => Node::Modifier(modifier),
                characters::Role::Mtth => Node::Mtth,
            }),
            Node::Rule(rule) => rule_field(rule, field).map(Node::Rule),
            Node::Mtth => native::mean_time_to_happen(field),
            Node::Modifier(modifier) => {
                modifiers::shape(modifier, field, modifiers::UNKNOWN, &mut self.undecided)
                    .map(Node::Modifier)
            }
        };
        if self.stop.is_none()
            && let Some(first) = self.undecided.first()
        {
            let cause = first.to_string();
            self.stop(cause);
        }
        shape
    }
}

fn read_category(name: &Item) -> Result<IdeaCategory, String> {
    let mut unheld = Unheld::default();
    let mut category = IdeaCategory {
        name: unheld
            .keep("a category's name", name.key_str())
            .unwrap_or_default()
            .to_owned(),
        politics_tab: true,
        ..IdeaCategory::default()
    };
    for field in name.value.items().unwrap_or_default() {
        match keyword(field).as_deref() {
            Some(b"slot") => category.slots.extend(
                unheld
                    .keep("a slot", field.value.c_str())
                    .map(str::to_owned),
            ),
            Some(b"character_slot") => category.character_slots.extend(
                unheld
                    .keep("a character slot", field.value.c_str())
                    .map(str::to_owned),
            ),
            Some(b"type") => {
                category.kind = field.value_keyword().filter(|kind| {
                    matches!(
                        kind.as_str(),
                        "national_spirit" | "army_spirit" | "navy_spirit" | "air_spirit"
                    )
                });
            }
            Some(b"hidden") => category.hidden = bool_token(field).unwrap_or(category.hidden),
            Some(b"politics_tab") => {
                category.politics_tab = bool_token(field).unwrap_or(category.politics_tab);
            }
            Some(b"ledger") => category.ledger = ledger(category.ledger, field),
            Some(b"cost") => category.cost = int32(field).or(category.cost),
            Some(b"removal_cost") => {
                category.removal_cost = int32(field).or(category.removal_cost);
            }
            _ => {}
        }
    }
    match unheld.cause() {
        Some(cause) => Err(format!("category {}: {cause}", category.name)),
        None => Ok(category),
    }
}

fn read_idea(token: &Item, group: &str, fields: &[Item]) -> Result<Idea, String> {
    let mut unheld = Unheld::default();
    let mut idea = Idea {
        token: unheld
            .keep("an idea's token", token.key_str())
            .unwrap_or_default()
            .to_owned(),
        group: group.to_owned(),
        level: -1,
        ..Idea::default()
    };
    for field in fields {
        match keyword(field).as_deref() {
            Some(b"default") => {
                idea.default = bool_token(field).unwrap_or(idea.default);
            }
            Some(b"name") => {
                idea.name = unheld
                    .keep("its name", field.value.read_str())
                    .map(str::to_owned);
            }
            Some(b"picture") => {
                idea.picture = unheld
                    .keep("its picture", field.value.read_str())
                    .map(str::to_owned);
            }
            Some(b"cost") => idea.cost = fixed5_number(field).or(idea.cost),
            Some(b"removal_cost") => idea.removal_cost = fixed5_number(field).or(idea.removal_cost),
            Some(b"level") => {
                if let Some(Scanned::Stored(level)) = field.value.scalar().map(scan_i32) {
                    idea.level = level;
                }
            }
            Some(b"ledger") => idea.ledger = ledger(idea.ledger, field),
            Some(b"modifier") => idea
                .modifiers
                .read_all(field.value.items().unwrap_or_default()),
            Some(b"targeted_modifier") => {
                let targeted = modifiers::targeted(field.value.items().unwrap_or_default());
                unheld.absorb(&targeted.modifiers.unheld);
                idea.targeted.push(targeted);
            }
            Some(b"equipment_bonus") => idea.equipment_bonuses.extend(
                modifiers::equipment_bonuses(field.value.items().unwrap_or_default(), &mut unheld),
            ),
            Some(b"research_bonus") => idea.research_bonuses.extend(modifiers::research_bonuses(
                field.value.items().unwrap_or_default(),
                &mut unheld,
            )),
            Some(b"traits") => {
                for entry in field.value.items().unwrap_or_default() {
                    idea.traits.extend(
                        unheld
                            .keep("a trait", entry.value.read_str())
                            .map(str::to_owned),
                    );
                }
            }
            Some(b"rule") => idea
                .rules
                .read_all(field.value.items().unwrap_or_default())
                .map_err(|why| format!("idea {}: {why}", idea.token))?,
            _ => {}
        }
    }
    unheld.absorb(&idea.modifiers.unheld);
    match unheld.cause() {
        Some(cause) => Err(format!("idea {}: {cause}", idea.token)),
        None => Ok(idea),
    }
}

struct Occurrence {
    name: String,
    identity: Option<Vec<u8>>,
    path: Path,
    law: Option<bool>,
    designer: Option<bool>,
    start: usize,
    ideas: Vec<Idea>,
    advisors: Vec<Characters>,
}

enum Declared {
    Category(IdeaCategory),
    Group(Occurrence),
}

struct FileRead {
    declared: Vec<Declared>,
    refused_tokens: Vec<String>,
    stop: Option<Stop>,
    notes: Vec<content_reader_parser::Diagnostic>,
}

fn read_file(input: &[u8], groups: Groups<'_>, names: &KeyNames) -> FileRead {
    let mut reading = Reading {
        groups: groups.clone(),
        ideas: 0,
        categories: 0,
        group_start: 0,
        undecided: Vec::new(),
        stop: None,
    };
    let read = native::read(
        input,
        native::Mode::KeepMark,
        native::Top::File(Node::Top),
        Some(names),
        &mut |node, field| reading.shape(node, field),
    );
    let mut stop = reading.stop.or_else(|| {
        read.unsettled.as_ref().map(|unsettled| Stop {
            ideas: reading.group_start,
            categories: reading.categories,
            cause: format!("{unsettled}; any idea the rest of the file defines is unknown"),
        })
    });
    let mut groups = groups;
    let (mut ideas, mut categories) = (0, 0);
    let mut declared = Vec::new();
    let mut tokens = Vec::new();
    let mut scans = modifiers::ScanFailures::default();
    for root in &read.items {
        match keyword(root).as_deref() {
            Some(b"idea_categories") => {
                for item in root.value.items().unwrap_or_default() {
                    for field in item.value.items().unwrap_or_default() {
                        if field.keyword_is("cost") || field.keyword_is("removal_cost") {
                            scans.int32(item.key_str().unwrap_or("<non-text key>"), field);
                        }
                    }
                    match read_category(item) {
                        Ok(category) => declared.push(Declared::Category(category)),
                        Err(cause) => {
                            stop = Some(Stop::first(
                                stop,
                                Stop {
                                    ideas,
                                    categories,
                                    cause,
                                },
                            ));
                        }
                    }
                    categories += 1;
                }
            }
            Some(b"ideas") => {
                for group in root.value.items().unwrap_or_default() {
                    let key = group.key.as_deref().unwrap_or_default();
                    let path = groups
                        .path(key, group.key_quoted)
                        .unwrap_or(Path::New { officers: false });
                    let mut occurrence = Occurrence {
                        name: String::new(),
                        identity: identity(key),
                        path,
                        law: None,
                        designer: None,
                        start: ideas,
                        ideas: Vec::new(),
                        advisors: Vec::new(),
                    };
                    let mut failed = match group.key_str() {
                        Ok(name) => {
                            occurrence.name = name.to_owned();
                            None
                        }
                        Err(refused) => Some(format!("a group's name is {refused}")),
                    };
                    for entry in group.value.items().unwrap_or_default() {
                        let is = |name: &str| entry.keyword_is(name);
                        match path {
                            _ if is("law") => {
                                occurrence.law = bool_token(entry).or(occurrence.law);
                                continue;
                            }
                            _ if is("designer") => {
                                occurrence.designer = bool_token(entry).or(occurrence.designer);
                                continue;
                            }
                            Path::New { .. } if is("use_list_view") => continue,
                            Path::New { .. } if entry.kind != Kind::Open => continue,
                            _ => {}
                        }
                        tokens.push(match entry.key_str() {
                            Ok(token) => token.to_owned(),
                            Err(_) => entry
                                .key
                                .as_deref()
                                .unwrap_or_default()
                                .escape_ascii()
                                .to_string(),
                        });
                        ideas += 1;
                        let body = entry.value.items().unwrap_or_default();
                        for field in body {
                            if field.keyword_is("cost") || field.keyword_is("removal_cost") {
                                scans.fixed5(entry.key_str().unwrap_or("<non-text key>"), field);
                            }
                        }
                        let read = match path {
                            Path::New { officers: true } => entry
                                .key_str()
                                .map_err(|refused| format!("an advisor's token is {refused}"))
                                .and_then(|token| {
                                    characters::officer_template(token, &occurrence.name, body)
                                })
                                .map(|advisor| occurrence.advisors.push(advisor)),
                            _ => read_idea(entry, &occurrence.name, body).map(|idea| {
                                scans.idea_modifiers(&idea.token, &idea.modifiers, names);
                                for group in &idea.targeted {
                                    scans.idea_modifiers(&idea.token, &group.modifiers, names);
                                }
                                for bonus in &idea.equipment_bonuses {
                                    scans.scan(&idea.token, &bonus.values);
                                }
                                scans.scan(&idea.token, &idea.research_bonuses);
                                occurrence.ideas.push(idea);
                            }),
                        };
                        if let Err(cause) = read {
                            failed.get_or_insert(cause);
                        }
                    }
                    if let Some(cause) = failed {
                        stop = Some(Stop::first(
                            stop,
                            Stop {
                                ideas: occurrence.start,
                                categories,
                                cause,
                            },
                        ));
                    }
                    declared.push(Declared::Group(occurrence));
                }
            }
            _ => {}
        }
    }
    let refused_tokens = match &stop {
        Some(stop) => tokens.split_off(stop.ideas.min(tokens.len())),
        None => Vec::new(),
    };
    if let Some(stop) = &stop {
        let mut categories = 0;
        declared.retain(|declared| match declared {
            Declared::Category(_) => {
                categories += 1;
                categories <= stop.categories
            }
            Declared::Group(occurrence) => {
                occurrence.start < stop.ideas
                    && occurrence.start + occurrence.ideas.len() + occurrence.advisors.len()
                        <= stop.ideas
            }
        });
    }
    let scan_notes = scans.warning();
    FileRead {
        declared,
        refused_tokens,
        stop,
        notes: read
            .misreads
            .iter()
            .map(|note| (note.kind, note.to_string()))
            .chain(scan_notes.map(|note| (content_reader_parser::DiagnosticKind::Misread, note)))
            .collect(),
    }
}

#[derive(Clone, Debug)]
struct Group {
    name: String,
    identity: Option<Vec<u8>>,
    law: bool,
    designer: bool,
    ideas: Vec<usize>,
}

#[derive(Clone, Debug, Default)]
struct Database {
    tags: IdeaTags,
    groups: Vec<Group>,
    ideas: Vec<Idea>,
    unknown: Option<String>,
}

impl Database {
    fn groups<'a>(&self, loader: Loader, officers: &'a [String]) -> Groups<'a> {
        Groups {
            loader,
            officers,
            known: self
                .groups
                .iter()
                .filter_map(|group| group.identity.clone())
                .collect(),
            unknown: self.unknown.clone(),
        }
    }

    fn register(&mut self, mut idea: Idea, group: usize) -> usize {
        idea.position = i32::try_from(self.ideas.len() + 1).unwrap_or(i32::MAX);
        idea.group.clone_from(&self.groups[group].name);
        self.ideas.push(idea);
        let index = self.ideas.len() - 1;
        self.groups[group].ideas.push(index);
        index
    }

    fn apply(&mut self, declared: Vec<Declared>) -> (Vec<usize>, Characters) {
        let mut defined = Vec::new();
        let mut advisors = Characters::default();
        for declared in declared {
            let occurrence = match declared {
                Declared::Category(category) => {
                    self.tags.categories.push(category);
                    continue;
                }
                Declared::Group(occurrence) => occurrence,
            };
            for advisor in occurrence.advisors {
                advisors.merge(advisor);
            }
            let existing = occurrence.identity.as_ref().and_then(|identity| {
                self.groups
                    .iter()
                    .position(|group| group.identity.as_ref() == Some(identity))
            });
            match (occurrence.path, existing) {
                (Path::Again, Some(group)) => {
                    let held = &mut self.groups[group];
                    held.law = occurrence.law.unwrap_or(held.law);
                    held.designer = occurrence.designer.unwrap_or(held.designer);
                    for mut idea in occurrence.ideas {
                        idea.group.clone_from(&self.groups[group].name);
                        let same = self.groups[group].ideas.iter().copied().find(|index| {
                            self.ideas[*index].token.eq_ignore_ascii_case(&idea.token)
                        });
                        match same {
                            Some(index) => {
                                self.ideas[index] = idea;
                                defined.push(index);
                            }
                            None => {
                                self.ideas.push(idea);
                                let index = self.ideas.len() - 1;
                                self.groups[group].ideas.push(index);
                                defined.push(index);
                            }
                        }
                    }
                    for (place, index) in self.groups[group].ideas.iter().enumerate() {
                        self.ideas[*index].position = i32::try_from(place).unwrap_or(i32::MAX);
                    }
                }
                (_, Some(group)) => {
                    for idea in occurrence.ideas {
                        defined.push(self.register(idea, group));
                    }
                }
                (_, None) => {
                    self.groups.push(Group {
                        name: occurrence.name,
                        identity: occurrence.identity,
                        law: occurrence.law.unwrap_or(false),
                        designer: occurrence.designer.unwrap_or(false),
                        ideas: Vec::new(),
                    });
                    let group = self.groups.len() - 1;
                    for idea in occurrence.ideas {
                        defined.push(self.register(idea, group));
                    }
                }
            }
        }
        (defined, advisors)
    }

    fn finish(mut self) -> (IdeaTags, Vec<Idea>) {
        for group in &self.groups {
            for index in &group.ideas {
                self.ideas[*index].law = group.law;
                self.ideas[*index].designer = group.designer;
            }
        }
        (self.tags, self.ideas)
    }
}




#[derive(Clone, Debug, Default)]
pub struct IdeaContent {
    pub tags: IdeaTags,
    ideas: Vec<Idea>,
    by_token: BTreeMap<Token, usize>,
    order: Vec<String>,
    laws_by_slot: BTreeMap<String, Vec<usize>>,
    coverage: Coverage,
    first_files: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaticIdea {
    pub token: Box<str>,
    pub group: u16,
    pub name: Option<Box<str>>,
    pub picture: Option<Box<str>>,
    pub law: bool,
    pub designer: bool,
    pub level: i32,
    pub position: i32,
    index: u32,
    first_file: u32,
}

impl StaticIdea {
    pub fn sprite(&self) -> String {
        format!("GFX_idea_{}", self.picture.as_deref().unwrap_or(&self.token))
    }

    pub fn sprite_candidates(&self, tag: Option<&str>) -> Vec<String> {
        let own = format!("GFX_idea_{}", self.token);
        let picture = self.sprite();
        let mut candidates = if picture == own {
            vec![own]
        } else {
            vec![own, picture.clone()]
        };
        if let Some(tag) = tag {
            candidates.push(format!("{picture}_{tag}"));
        }
        candidates
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StaticIdeas {
    pub tags: IdeaTags,
    groups: Vec<Box<str>>,
    by_token: Vec<(Option<Box<[u8]>>, StaticIdea)>,
    coverage: Coverage,
}

impl StaticIdeas {
    pub fn group_of(&self, idea: &StaticIdea) -> &str {
        self.groups.get(usize::from(idea.group)).map(Box::as_ref).unwrap_or("")
    }

    pub fn idea(&self, token: &str) -> Result<Option<&StaticIdea>, &Gap> {
        let needle = match Token::c_str(token.as_bytes()) {
            Token::Rejected => None,
            Token::Name(bytes) => Some(bytes),
        };
        let found = self
            .by_token
            .binary_search_by(|(key, _)| match (key.as_deref(), needle.as_deref()) {
                (None, None) => std::cmp::Ordering::Equal,
                (None, Some(_)) => std::cmp::Ordering::Less,
                (Some(_), None) => std::cmp::Ordering::Greater,
                (Some(a), Some(b)) => a.cmp(b),
            })
            .ok()
            .map(|at| &self.by_token[at].1);
        if let Some(idea) = found
            && idea.first_file != u32::MAX
            && let Some(gap) = self.coverage.gap_before(idea.first_file as usize)
        {
            return Err(gap);
        }
        if let Some(gap) = self
            .coverage
            .unknown(&found.map_or_else(String::new, |idea| idea.index.to_string()))
        {
            return Err(gap);
        }
        Ok(found)
    }
}

impl IdeaContent {
    pub fn to_static_lookup(&self) -> StaticIdeas {
        let mut groups: Vec<Box<str>> = Vec::new();
        let mut group_idx: BTreeMap<&str, u16> = BTreeMap::new();
        let mut by_token = Vec::with_capacity(self.by_token.len());
        for (tok, &index) in &self.by_token {
            let idea = &self.ideas[index];
            let group = match group_idx.get(idea.group.as_str()) {
                Some(&id) => id,
                None => {
                    let id = u16::try_from(groups.len()).expect("fewer than 65536 idea groups");
                    groups.push(idea.group.as_str().into());
                    group_idx.insert(idea.group.as_str(), id);
                    id
                }
            };
            let key = match tok {
                Token::Rejected => None,
                Token::Name(bytes) => Some(bytes.as_slice().into()),
            };
            let first_file = self
                .first_files
                .get(index)
                .and_then(|&file| u32::try_from(file).ok())
                .unwrap_or(u32::MAX);
            by_token.push((
                key,
                StaticIdea {
                    token: idea.token.as_str().into(),
                    group,
                    name: idea.name.as_deref().map(Box::from),
                    picture: idea.picture.as_deref().map(Box::from),
                    law: idea.law,
                    designer: idea.designer,
                    level: idea.level,
                    position: idea.position,
                    index: u32::try_from(index).expect("fewer than 2^32 ideas"),
                    first_file,
                },
            ));
        }
        StaticIdeas {
            tags: self.tags.clone(),
            groups,
            by_token,
            coverage: self.coverage.clone(),
        }
    }


    pub fn tokens(&self) -> (impl Iterator<Item = &str>, Option<&Gap>) {
        (
            self.order.iter().map(String::as_str),
            self.coverage.any_gap(),
        )
    }
    fn new(tags: IdeaTags, ideas: Vec<Idea>, coverage: Coverage, first_files: Vec<usize>) -> Self {
        let mut by_token = BTreeMap::new();
        let mut order = Vec::new();
        for (index, idea) in ideas.iter().enumerate() {
            if let std::collections::btree_map::Entry::Vacant(entry) =
                by_token.entry(Token::c_str(idea.token.as_bytes()))
            {
                entry.insert(index);
                order.push(idea.token.clone());
            }
        }
        let mut laws_by_slot: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for token in &order {
            let index = by_token[&Token::c_str(token.as_bytes())];
            let idea = &ideas[index];
            if idea.law {
                laws_by_slot
                    .entry(idea.group.clone())
                    .or_default()
                    .push(index);
            }
        }
        Self {
            tags,
            ideas,
            by_token,
            order,
            laws_by_slot,
            coverage,
            first_files,
        }
    }


    pub fn idea(&self, token: &str) -> Result<Option<&Idea>, &Gap> {
        let index = self.by_token.get(&Token::c_str(token.as_bytes()));
        if let Some(gap) = index
            .and_then(|index| self.first_files.get(*index))
            .and_then(|file| self.coverage.gap_before(*file))
        {
            return Err(gap);
        }
        if let Some(gap) = self
            .coverage
            .unknown(&index.map_or_else(String::new, ToString::to_string))
        {
            return Err(gap);
        }
        Ok(index.map(|index| &self.ideas[*index]))
    }

    pub fn laws(&self, slot: &str) -> (Vec<&Idea>, Option<&Gap>) {
        let laws = self
            .laws_by_slot
            .get(slot)
            .into_iter()
            .flatten()
            .map(|index| &self.ideas[*index])
            .collect();
        (laws, self.coverage.any_gap())
    }
}

pub struct IdeaCatalogue {
    pub ideas: Arc<IdeaContent>,
    pub advisors: Arc<Characters>,
    pub warnings: Vec<content_reader_parser::Diagnostic>,
}

pub struct CharacterCatalogue {
    pub characters: Arc<Characters>,
    pub warnings: Vec<content_reader_parser::Diagnostic>,
}

fn officer_key(officers: &[String]) -> Vec<u8> {
    let mut key = Vec::new();
    content_reader_layers::kept::put_texts(&mut key, officers);
    key
}

pub fn read_tags(layers: &ResolvedLayers) -> io::Result<IdeaTags> {
    let mut database = Database::default();
    let names = layers.key_names(content_reader_defines::defines::read)?;
    let names = names.at(Point::IdeaTags);
    for path in script_files::paths(layers, "common/idea_tags/", Some(".txt"))? {
        let read = read_file(&path.read(layers)?, database.groups(Loader::Tags, &[]), &names);
        let known = database.tags.categories.len();
        database.apply(read.declared);
        if let Some(stop) = read.stop
            && database.tags.cut.is_none()
        {
            database.tags.cut = Some((
                known + stop.categories,
                Gap {
                    path: path.to_string(),
                    cause: stop.cause,
                },
            ));
        }
    }
    Ok(database.finish().0)
}

pub fn catalogue(layers: &ResolvedLayers, officers: &[String]) -> io::Result<Arc<IdeaCatalogue>> {
    layers.retained_product("political ideas and advisor templates", 1, &officer_key(officers), |layers| {
        let (ideas, advisors, warnings) = read(layers, officers)?;
        Ok(IdeaCatalogue { ideas: Arc::new(ideas), advisors: Arc::new(advisors), warnings })
    })
}

pub fn characters(layers: &ResolvedLayers, officers: &[String]) -> io::Result<Arc<CharacterCatalogue>> {
    layers.retained_product("characters with political advisor templates", 1, &officer_key(officers), |layers| {
        let (ideas, per_file) = std::thread::scope(|scope| {
            let ideas_task = content_reader_layers::parallel::spawn(scope, || catalogue(layers, officers));
            let per_file = characters::read_files(layers, content_reader_defines::defines::read);
            let ideas = content_reader_layers::parallel::join(ideas_task);
            (ideas, per_file)
        });
        let ideas = ideas?;
        let per_file = per_file?;
        let (characters, warnings) = characters::merge_files((*ideas.advisors).clone(), per_file);
        Ok(CharacterCatalogue { characters: Arc::new(characters), warnings })
    })
}

fn scan_group_identities(input: &[u8], names: &KeyNames) -> Vec<Vec<u8>> {
    #[derive(Clone, Copy)]
    enum Scan {
        Top,
        Groups,
    }
    let read = native::read(
        input,
        native::Mode::KeepMark,
        native::Top::File(Scan::Top),
        Some(names),
        &mut |node, field| match node {
            Scan::Top if field.keyword().as_deref() == Some(b"ideas") => {
                Shape::Object(Scan::Groups)
            }
            Scan::Top => Shape::Skip,
            Scan::Groups => Shape::SkipIfOpen,
        },
    );
    let mut ids = Vec::new();
    for root in &read.items {
        if keyword(root).as_deref() == Some(b"ideas") {
            for group in root.value.items().unwrap_or_default() {
                if let Some(id) = identity(group.key.as_deref().unwrap_or_default()) {
                    ids.push(id);
                }
            }
        }
    }
    ids
}

fn encode_static_ideas(ideas: &StaticIdeas) -> Option<Vec<u8>> {
    use content_reader_layers::kept::{put_bytes, put_texts};
    if ideas.coverage.any_gap().is_some() || ideas.tags.cut.is_some() {
        return None;
    }
    let mut out = Vec::with_capacity(ideas.by_token.len() * 64);
    out.extend((ideas.tags.categories.len() as u64).to_le_bytes());
    for cat in &ideas.tags.categories {
        put_bytes(&mut out, cat.name.as_bytes());
        put_texts(&mut out, &cat.slots);
        put_texts(&mut out, &cat.character_slots);
        match &cat.kind {
            Some(kind) => { out.push(1); put_bytes(&mut out, kind.as_bytes()); }
            None => out.push(0),
        }
        out.push((u8::from(cat.hidden)) | (u8::from(cat.politics_tab) << 1));
        out.extend(cat.ledger.to_le_bytes());
        match cat.cost {
            Some(v) => { out.push(1); out.extend(v.to_le_bytes()); }
            None => out.push(0),
        }
        match cat.removal_cost {
            Some(v) => { out.push(1); out.extend(v.to_le_bytes()); }
            None => out.push(0),
        }
    }
    out.extend((ideas.groups.len() as u64).to_le_bytes());
    for group in &ideas.groups {
        put_bytes(&mut out, group.as_bytes());
    }
    out.extend((ideas.by_token.len() as u64).to_le_bytes());
    for (key, idea) in &ideas.by_token {
        match key {
            Some(bytes) => { out.push(1); put_bytes(&mut out, bytes); }
            None => out.push(0),
        }
        put_bytes(&mut out, idea.token.as_bytes());
        out.extend(idea.group.to_le_bytes());
        match &idea.name {
            Some(name) => { out.push(1); put_bytes(&mut out, name.as_bytes()); }
            None => out.push(0),
        }
        match &idea.picture {
            Some(pic) => { out.push(1); put_bytes(&mut out, pic.as_bytes()); }
            None => out.push(0),
        }
        out.push((u8::from(idea.law)) | (u8::from(idea.designer) << 1));
        out.extend(idea.level.to_le_bytes());
        out.extend(idea.position.to_le_bytes());
        out.extend(idea.index.to_le_bytes());
        out.extend(idea.first_file.to_le_bytes());
    }
    Some(out)
}

fn decode_static_ideas(bytes: &[u8]) -> Option<StaticIdeas> {
    use content_reader_layers::kept::Input;
    let mut input = Input::new(bytes, 0);
    let cat_count = usize::try_from(input.u64().ok()?).ok()?;
    let mut categories = Vec::with_capacity(cat_count);
    for _ in 0..cat_count {
        let name = input.text().ok()?;
        let slots = input.texts().ok()?;
        let character_slots = input.texts().ok()?;
        let kind = match input.take(1).ok()?[0] {
            0 => None,
            1 => Some(input.text().ok()?),
            _ => return None,
        };
        let flags = input.take(1).ok()?[0];
        let ledger = u32::from_le_bytes(input.take(4).ok()?.try_into().ok()?);
        let cost = match input.take(1).ok()?[0] {
            0 => None,
            1 => Some(f64::from_le_bytes(input.take(8).ok()?.try_into().ok()?)),
            _ => return None,
        };
        let removal_cost = match input.take(1).ok()?[0] {
            0 => None,
            1 => Some(f64::from_le_bytes(input.take(8).ok()?.try_into().ok()?)),
            _ => return None,
        };
        categories.push(IdeaCategory {
            name,
            slots,
            character_slots,
            kind,
            hidden: flags & 1 != 0,
            politics_tab: flags & 2 != 0,
            ledger,
            cost,
            removal_cost,
        });
    }
    let group_count = usize::try_from(input.u64().ok()?).ok()?;
    let mut groups: Vec<Box<str>> = Vec::with_capacity(group_count);
    for _ in 0..group_count {
        groups.push(input.text().ok()?.into_boxed_str());
    }
    let token_count = usize::try_from(input.u64().ok()?).ok()?;
    let mut by_token = Vec::with_capacity(token_count);
    for _ in 0..token_count {
        let key = match input.take(1).ok()?[0] {
            0 => None,
            1 => Some(Box::<[u8]>::from(input.bytes().ok()?)),
            _ => return None,
        };
        let token = input.text().ok()?.into_boxed_str();
        let group = u16::from_le_bytes(input.take(2).ok()?.try_into().ok()?);
        let name = match input.take(1).ok()?[0] {
            0 => None,
            1 => Some(input.text().ok()?.into_boxed_str()),
            _ => return None,
        };
        let picture = match input.take(1).ok()?[0] {
            0 => None,
            1 => Some(input.text().ok()?.into_boxed_str()),
            _ => return None,
        };
        let flags = input.take(1).ok()?[0];
        let level = i32::from_le_bytes(input.take(4).ok()?.try_into().ok()?);
        let position = i32::from_le_bytes(input.take(4).ok()?.try_into().ok()?);
        let index = u32::from_le_bytes(input.take(4).ok()?.try_into().ok()?);
        let first_file = u32::from_le_bytes(input.take(4).ok()?.try_into().ok()?);
        by_token.push((
            key,
            StaticIdea {
                token,
                group,
                name,
                picture,
                law: flags & 1 != 0,
                designer: flags & 2 != 0,
                level,
                position,
                index,
                first_file,
            },
        ));
    }
    if input.at() != bytes.len() {
        return None;
    }
    Some(StaticIdeas {
        tags: IdeaTags { categories, cut: None },
        groups,
        by_token,
        coverage: Coverage::default(),
    })
}

pub fn read_static(layers: &ResolvedLayers, officers: &[String]) -> io::Result<StaticIdeas> {
    let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
    hasher.update_str("static_ideas/v1");
    hasher.update_fixed(&layers.context_digest());
    hasher.update_bytes(&officer_key(officers));
    let key = hasher.finish();
    layers.cached_bytes(
        "politics",
        "static_ideas",
        1,
        key,
        |layers| {
            let (ideas, _, _) = read(layers, officers)?;
            Ok(ideas.to_static_lookup())
        },
        encode_static_ideas,
        decode_static_ideas,
    )
}

pub fn read(
    layers: &ResolvedLayers,
    officers: &[String],
) -> io::Result<(IdeaContent, Characters, Vec<content_reader_parser::Diagnostic>)> {
    let mut database = Database::default();
    let mut coverage = Coverage::default();
    let mut first_files = Vec::new();
    let mut advisors = Characters::default();
    let mut warnings = Vec::new();
    let names = layers.key_names(content_reader_defines::defines::read)?;
    for (loader, folder, what, names) in [
        (
            Loader::Tags,
            "common/idea_tags/",
            "Idea categories",
            names.at(Point::IdeaTags),
        ),
        (
            Loader::Ideas,
            "common/ideas/",
            "Ideas",
            names.at(Point::Late),
        ),
    ] {
        let paths = script_files::paths(layers, folder, Some(".txt"))?;
        let pre_parsed: Option<Vec<(content_reader_layers::content::Bytes, BTreeSet<Vec<u8>>, FileRead)>> =
            if loader == Loader::Ideas && paths.len() > 1 {
                let scanned: Vec<io::Result<(content_reader_layers::content::Bytes, Vec<Vec<u8>>)>> =
                    content_reader_layers::parallel::map(&paths, |path| {
                        let bytes = path.read(layers)?;
                        let ids = scan_group_identities(&bytes, &names);
                        Ok((bytes, ids))
                    });
                let mut running_known = database.groups(loader, officers).known;
                let mut work = Vec::with_capacity(paths.len());
                for item in scanned {
                    let (bytes, ids) = item?;
                    let before = running_known.clone();
                    running_known.extend(ids);
                    work.push((bytes, before));
                }
                let initial_unknown = database.unknown.clone();
                let parsed: Vec<FileRead> =
                    content_reader_layers::parallel::map(&work, |(bytes, known)| {
                        read_file(
                            bytes,
                            Groups {
                                loader,
                                officers,
                                known: known.clone(),
                                unknown: initial_unknown.clone(),
                            },
                            &names,
                        )
                    });
                Some(
                    work.into_iter()
                        .zip(parsed)
                        .map(|((bytes, known), read)| (bytes, known, read))
                        .collect(),
                )
            } else {
                None
            };
        let initial_unknown = database.unknown.clone();
        let mut pre_iter = pre_parsed.into_iter().flatten();
        for path in paths {
            coverage.next_file();
            advisors.next_file();
            let read = match pre_iter.next() {
                Some((bytes, expected_known, parsed)) => {
                    let current = database.groups(loader, officers);
                    if current.unknown == initial_unknown && current.known == expected_known {
                        parsed
                    } else {
                        read_file(&bytes, current, &names)
                    }
                }
                None => read_file(&path.read(layers)?, database.groups(loader, officers), &names),
            };
            warnings.extend(
                read.notes
                    .iter()
                    .map(|(kind, note)| (*kind, format!("{what} in {path}: {note}."))),
            );
            let known = database.tags.categories.len();
            let (defined, file_advisors) = database.apply(read.declared);
            first_files.resize(database.ideas.len(), coverage.file());
            for index in defined {
                coverage.replace(&index.to_string());
            }
            advisors.register(&file_advisors);
            advisors.merge(file_advisors);
            if let Some(stop) = read.stop {
                coverage.gap(&path.text(), stop.cause.clone());
                advisors.gap(&path.text(), &stop.cause);
                if database.tags.cut.is_none() {
                    database.tags.cut = Some((
                        known + stop.categories,
                        Gap {
                            path: path.to_string(),
                            cause: stop.cause.clone(),
                        },
                    ));
                }
                database
                    .unknown
                    .get_or_insert_with(|| format!("{path}: {}", stop.cause));
                warnings.push((content_reader_parser::DiagnosticKind::Unsettled, format!(
                    "{what} unavailable in {path}: {}, so the rest of the file cannot be determined; refused ideas and advisors: {}",
                    stop.cause,
                    if read.refused_tokens.is_empty() {
                        "none".to_owned()
                    } else {
                        read.refused_tokens.join(", ")
                    }
                )));
            }
        }
    }
    let (tags, ideas) = database.finish();
    let content = IdeaContent::new(tags, ideas, coverage, first_files);
    let repeated = content.ideas.len() - content.by_token.len();
    if repeated > 0 {
        warnings.push((
            content_reader_parser::DiagnosticKind::Warning,
            format!("{repeated} ideas share a lexer token; the first database entry is used."),
        ));
    }
    Ok((content, advisors, warnings))
}
