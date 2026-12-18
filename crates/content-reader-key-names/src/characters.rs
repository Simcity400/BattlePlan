use crate::key_name_products::{DefinesRead, KeyNamesExt as _};

use content_reader_layers::{ResolvedLayers, script_files::ScriptPath};
use content_reader_parser::{coverage::{Coverage, Gap}, parser::{self, Item, Unheld, Value}};
use content_reader_script::{key_names::KeyNames, modifiers::{self, Modifier, Modifiers}, native::{self, Field, Shape}, scope::ScopeKind, triggers::{self, Triggers}};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

pub const PORTRAIT_ROLES: [&str; 6] = ["civilian", "army", "navy", "air", "operative", "scientist"];

pub const PORTRAIT_SIZES: [&str; 2] = ["small", "large"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Authored {
    Missing,
    Asset(String),
    Ambiguous(BTreeSet<String>),
    Unknown(String),
}

impl Authored {
    pub fn names(&self) -> BTreeSet<String> {
        match self {
            Self::Missing | Self::Unknown(_) => BTreeSet::new(),
            Self::Asset(name) => BTreeSet::from([name.clone()]),
            Self::Ambiguous(names) => names.clone(),
        }
    }

    pub fn agree(&mut self, other: Self) {
        match (&*self, other) {
            (Self::Unknown(_), _) => {}
            (_, other @ Self::Unknown(_)) => *self = other,
            (current, other) if *current == other => {}
            (current, other) => {
                let mut names = current.names();
                names.extend(other.names());
                *self = Self::Ambiguous(names);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Modifier(modifiers::Node),
    Mtth,
}

pub fn advisor_field(field: &Field<'_>) -> Shape<Role> {
    match field.keyword().as_deref() {
        Some(b"available" | b"visible" | b"allowed" | b"do_effect") => Shape::Trigger,
        Some(b"on_add" | b"on_remove") => Shape::EffectIn(ScopeKind::Character.bit()),
        Some(b"name" | b"slot" | b"idea_token") => Shape::Current,
        Some(
            b"desc"
            | b"picture"
            | b"cost"
            | b"removal_cost"
            | b"command_power"
            | b"always_show_on_actions_tooltip"
            | b"can_be_fired",
        ) => Shape::One,
        Some(b"ledger") => content_reader_script::idea_fields::ledger_shape(field),
        Some(b"modifier") => Shape::Object(Role::Modifier(modifiers::Node::Modifier)),
        Some(b"ai_will_do") => Shape::Object(Role::Mtth),
        Some(b"traits") => Shape::ListOrSkip,
        Some(b"research_bonus") => {
            Shape::ObjectOrSkip(Role::Modifier(modifiers::Node::ResearchBonus))
        }
        _ => Shape::Skip,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Node {
    Top,
    Table,
    Body,
    Instance,
    Portraits,
    Sizes,
    Leader,
    Advisor,
    Role(Role),
    Military,
    Scientist,
    ScientistSkills,
}

#[derive(Default)]
struct Reading {
    owner: String,
    skipped_portraits: Vec<native::Misread>,
    undecided: Vec<modifiers::Undecided>,
    body_first: bool,
    instance_first: bool,
    instances: bool,
    characters: usize,
    stop: Option<(usize, String)>,
}

impl Reading {
    fn stop(&mut self, line: u32, what: String) {
        if self.stop.is_none() {
            self.stop = Some((
                self.characters.saturating_sub(1),
                format!("line {line}: {what}"),
            ));
        }
    }

    fn skip_portrait_key(&mut self, what: &str, field: &Field<'_>) {
        self.skipped_portraits.push(native::Misread {
            kind: content_reader_parser::DiagnosticKind::Misread,
            count: None,
            line: field.key.line,
            what: format!(
                "{}: portrait {what} `{}` is not one the game reads; it reports the key and \
                 skips its value",
                self.owner,
                String::from_utf8_lossy(&field.key.text)
            ),
        });
    }

    fn shape(&mut self, node: Node, field: &Field<'_>) -> Shape<Node> {
        let keyword = field.keyword();
        let keyword = keyword.as_deref();
        let shape = match node {
            Node::Top if keyword == Some(b"characters") => Shape::Object(Node::Table),
            Node::Top => Shape::Skip,
            Node::Table => {
                self.characters += 1;
                self.owner = String::from_utf8_lossy(&field.key.text).into_owned();
                self.body_first = true;
                self.instances = false;
                Shape::Object(Node::Body)
            }
            Node::Body => {
                let first = std::mem::take(&mut self.body_first);
                if keyword == Some(b"instance") && (first || self.instances) {
                    self.instances = true;
                    self.instance_first = true;
                    Shape::Object(Node::Instance)
                } else if self.instances {
                    self.stop(
                        field.key.line,
                        format!(
                            "{} follows a character's instances, where the character-body reader reads the body's end",
                            String::from_utf8_lossy(&field.key.text)
                        ),
                    );
                    Shape::Skip
                } else {
                    template_field(field)
                }
            }
            Node::Instance if std::mem::take(&mut self.instance_first) => {
                if keyword == Some(b"allowed") {
                    Shape::Trigger
                } else {
                    self.stop(
                        field.key.line,
                        "an instance that does not start with `allowed`, which the character-body reader skips through block skipping".to_owned(),
                    );
                    Shape::Skip
                }
            }
            Node::Instance => template_field(field),
            Node::Portraits => match keyword {
                Some(role) if PORTRAIT_ROLES.iter().any(|known| role == known.as_bytes()) => {
                    Shape::ObjectIfOpen(Node::Sizes)
                }
                _ => {
                    self.skip_portrait_key("role", field);
                    Shape::Skip
                }
            },
            Node::Sizes => match keyword {
                Some(size) if PORTRAIT_SIZES.iter().any(|known| size == known.as_bytes()) => {
                    Shape::One
                }
                _ => {
                    self.skip_portrait_key("size", field);
                    Shape::Skip
                }
            },
            Node::Leader => match keyword {
                Some(b"id" | b"desc" | b"expire") => Shape::One,
                Some(b"ideology") => Shape::Current,
                Some(b"traits") => Shape::ListOrSkip,
                _ => Shape::Skip,
            },
            Node::Advisor => advisor_field(field).map(Node::Role),
            Node::Role(Role::Mtth) => native::mean_time_to_happen(field),
            Node::Role(Role::Modifier(modifier)) => {
                modifiers::shape(modifier, field, modifiers::UNKNOWN, &mut self.undecided)
                    .map(|modifier| Node::Role(Role::Modifier(modifier)))
            }
            Node::Military => match keyword {
                Some(
                    b"skill"
                    | b"attack_skill"
                    | b"defense_skill"
                    | b"planning_skill"
                    | b"logistics_skill"
                    | b"maneuvering_skill"
                    | b"coordination_skill"
                    | b"legacy_id"
                    | b"desc",
                ) => Shape::One,
                Some(b"visible") => Shape::Trigger,
                Some(b"traits") => Shape::ListOrSkip,
                _ => Shape::Skip,
            },
            Node::Scientist => match keyword {
                Some(b"desc") => Shape::One,
                Some(b"visible") => Shape::Trigger,
                Some(b"traits") => Shape::List,
                Some(b"skills") => Shape::Object(Node::ScientistSkills),
                _ => Shape::Skip,
            },
            Node::ScientistSkills => Shape::One,
        };
        if self.stop.is_none()
            && let Some(first) = self.undecided.first()
        {
            self.stop = Some((self.characters.saturating_sub(1), first.to_string()));
        }
        shape
    }
}

fn template_field(field: &Field<'_>) -> Shape<Node> {
    match field.keyword().as_deref() {
        Some(b"available" | b"allowed_civil_war" | b"remove") => Shape::Trigger,
        Some(b"name" | b"nationality" | b"can_be_captured" | b"generic") => Shape::One,
        Some(b"gender") => Shape::Skip,
        Some(b"portraits") => Shape::Object(Node::Portraits),
        Some(b"advisor") => Shape::Object(Node::Advisor),
        Some(b"country_leader") => Shape::Object(Node::Leader),
        Some(b"navy_leader" | b"field_marshal" | b"corps_commander") => {
            Shape::Object(Node::Military)
        }
        Some(b"scientist") => Shape::Object(Node::Scientist),
        _ => Shape::Skip,
    }
}

pub fn read_file(input: &[u8], names: &KeyNames) -> (native::Read, Option<(usize, String)>) {
    let mut reading = Reading::default();
    let mut read = native::read(
        input,
        native::Mode::SkipMark,
        native::Top::File(Node::Top),
        Some(names),
        &mut |node, field| reading.shape(node, field),
    );
    let stop = reading.stop.or_else(|| {
        read.unsettled.as_ref().map(|unsettled| {
            (
                reading.characters.saturating_sub(1),
                format!("{unsettled}; any character the rest of the file defines is unknown"),
            )
        })
    });
    read.misreads.append(&mut reading.skipped_portraits);
    read.misreads.sort_by_key(|misread| misread.line);
    (read, stop)
}

struct Body<'a> {
    own: &'a [Item],
    instances: Vec<&'a [Item]>,
}

impl<'a> Body<'a> {
    fn new(items: &'a [Item]) -> Self {
        match items.first() {
            Some(first) if first.keyword_is("instance") => Self {
                own: &[],
                instances: items
                    .iter()
                    .filter(|item| item.keyword_is("instance"))
                    .map(|item| item.value.items().unwrap_or_default())
                    .collect(),
            },
            _ => Self {
                own: items,
                instances: Vec::new(),
            },
        }
    }

    fn alternatives(&self) -> Vec<Template> {
        if self.instances.is_empty() {
            let mut template = Template::read(self.own);
            template.unconditional_startup = true;
            vec![template]
        } else {
            self.instances
                .iter()
                .map(|items| {
                    let mut template = Template::read(items);
                    template.unconditional_startup = items.first().is_some_and(|allowed| {
                        allowed.keyword_is("allowed")
                            && allowed.value.items().is_some_and(<[Item]>::is_empty)
                    });
                    template
                })
                .collect()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AdvisorFields {
    pub slot: Option<String>,
    pub idea_token: Option<String>,
    pub name: Option<String>,
    pub traits: Vec<String>,
    pub cost: Option<i64>,
    pub ledger: u32,
    pub modifiers: Modifiers,
    pub research_bonuses: Vec<Modifier>,
    pub unheld: Unheld,
}

impl AdvisorFields {
    pub(crate) fn apply(&mut self, fields: &[Item]) {
        for field in fields {
            match field.keyword().map(|keyword| keyword.folded()).as_deref() {
                Some(b"slot") => {
                    self.slot = self
                        .unheld
                        .keep("an advisor's slot", field.value.c_str())
                        .map(str::to_owned);
                }
                Some(b"idea_token") => {
                    self.idea_token = self
                        .unheld
                        .keep("an advisor's idea token", field.value.c_str())
                        .map(str::to_owned);
                }
                Some(b"name") => {
                    self.name = self
                        .unheld
                        .keep("an advisor's name", field.value.c_str())
                        .map(str::to_owned);
                }
                Some(b"cost") => self.cost = modifiers::read_fixed5(field).or(self.cost),
                Some(b"ledger") => self.ledger = content_reader_script::idea_fields::ledger(self.ledger, field),
                Some(b"traits") => self.traits.extend(strings(&field.value, &mut self.unheld)),
                Some(b"modifier") => self
                    .modifiers
                    .read_all(field.value.items().unwrap_or_default()),
                Some(b"research_bonus") => {
                    self.research_bonuses.extend(modifiers::research_bonuses(
                        field.value.items().unwrap_or_default(),
                        &mut self.unheld,
                    ));
                }
                _ => {}
            }
        }
        self.unheld.absorb(&self.modifiers.unheld);
    }
}

fn strings(value: &Value, unheld: &mut Unheld) -> Vec<String> {
    value
        .items()
        .unwrap_or_default()
        .iter()
        .filter_map(|item| {
            unheld
                .keep("a trait", item.value.read_str())
                .map(str::to_owned)
        })
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Template {
    unconditional_startup: bool,
    name: Option<String>,
    portraits: BTreeMap<(String, String), String>,
    advisors: Vec<AdvisorFields>,
    leaders: Vec<(Option<String>, Vec<String>)>,
    unheld: Unheld,
}

impl Template {
    fn read(fields: &[Item]) -> Self {
        let mut template = Self::default();
        for field in fields {
            match field.keyword().map(|keyword| keyword.folded()).as_deref() {
                Some(b"name") => {
                    template.name = template
                        .unheld
                        .keep("its name", field.value.read_str())
                        .map(str::to_owned);
                }
                Some(b"portraits") => {
                    for portrait in field.value.items().unwrap_or_default() {
                        template.portrait(portrait);
                    }
                }
                Some(b"advisor") => {
                    let mut advisor = AdvisorFields::default();
                    advisor.apply(field.value.items().unwrap_or_default());
                    template.unheld.absorb(&advisor.unheld);
                    template.advisors.push(advisor);
                }
                Some(b"country_leader") => {
                    template.leader(field.value.items().unwrap_or_default());
                }
                _ => {}
            }
        }
        template
    }

    fn leader(&mut self, fields: &[Item]) {
        let mut ideology = None;
        let mut traits = Vec::new();
        for field in fields {
            match field.keyword().map(|keyword| keyword.folded()).as_deref() {
                Some(b"ideology") => {
                    ideology = self
                        .unheld
                        .keep("a leader's ideology", field.value.c_str())
                        .map(str::to_owned);
                }
                Some(b"traits") => traits.extend(strings(&field.value, &mut self.unheld)),
                _ => {}
            }
        }
        self.leaders.push((ideology, traits));
    }

    fn portrait(&mut self, field: &Item) {
        let Some(kind) = field.keyword().map(|keyword| keyword.folded()) else {
            return;
        };
        let kind = String::from_utf8_lossy(&kind).into_owned();
        match field.value.items() {
            Some(sizes) => {
                for size in sizes {
                    let Some(name) = size.keyword().map(|keyword| keyword.folded()) else {
                        continue;
                    };
                    if let Some(text) = self.unheld.keep("a portrait", size.value.read_str()) {
                        self.portraits.insert(
                            (kind.clone(), String::from_utf8_lossy(&name).into_owned()),
                            text.to_owned(),
                        );
                    }
                }
            }
            None => {
                if let Some(text) = self.unheld.keep("a portrait", field.value.read_str()) {
                    self.portraits
                        .insert((kind, "large".to_owned()), text.to_owned());
                }
            }
        }
    }

    fn portrait_of(&self, category: &str, size: &str) -> Authored {
        self.portraits
            .get(&(category.to_owned(), size.to_owned()))
            .map_or(Authored::Missing, |name| Authored::Asset(name.clone()))
    }
}

fn agreed(alternatives: &[Template], value: impl Fn(&Template) -> Authored) -> Authored {
    let mut values = alternatives.iter().map(value);
    let Some(mut result) = values.next() else {
        return Authored::Missing;
    };
    for alternative in values {
        result.agree(alternative);
    }
    result
}

type Declared = (Vec<(String, Vec<Template>)>, Option<(usize, String)>);

fn characters_of(items: &[Item], stop: Option<(usize, String)>) -> Declared {
    let mut stop = stop;
    let mut result = Vec::new();
    let characters = items
        .iter()
        .filter(|item| item.keyword_is("characters"))
        .flat_map(|root| root.value.items().unwrap_or_default());
    for (index, character) in characters.enumerate() {
        let alternatives = Body::new(character.value.items().unwrap_or_default()).alternatives();
        let (token, failed) = match character.key_str() {
            Ok(token) => (
                token.to_owned(),
                alternatives
                    .iter()
                    .find_map(|template| template.unheld.cause())
                    .map(|cause| format!("character {token}: {cause}")),
            ),
            Err(refused) => (
                character
                    .key
                    .as_deref()
                    .unwrap_or_default()
                    .escape_ascii()
                    .to_string(),
                Some(format!("a character's token is {refused}")),
            ),
        };
        if let Some(cause) = failed
            && stop.as_ref().is_none_or(|(at, _)| index < *at)
        {
            stop = Some((index, cause));
        }
        result.push((token, alternatives));
    }
    (result, stop)
}

pub fn portraits(
    input: &[u8],
    names: &KeyNames,
    category: &str,
    size: &str,
) -> io::Result<(BTreeMap<String, Authored>, Option<String>)> {
    let (read, stop) = read_file(input, names);
    let (declared, stop) = characters_of(&read.items, stop);
    let mut characters = BTreeMap::<String, Authored>::new();
    for (index, (token, alternatives)) in declared.into_iter().enumerate() {
        let portrait = match &stop {
            Some((at, cause)) if index >= *at => Authored::Unknown(cause.clone()),
            _ => agreed(&alternatives, |template| {
                template.portrait_of(category, size)
            }),
        };
        characters
            .entry(token)
            .and_modify(|previous| previous.agree(portrait.clone()))
            .or_insert(portrait);
    }
    Ok((characters, stop.map(|(_, cause)| cause)))
}

#[derive(Clone, Debug, Eq)]
pub struct AdvisorRole {
    pub character: String,
    pub slot: String,
    pub idea_token: String,
    pub traits: Vec<String>,
    pub cost: Option<i64>,
    pub ledger: u32,
    pub modifiers: Modifiers,
    pub research_bonuses: Vec<Modifier>,
}

impl PartialEq for AdvisorRole {
    fn eq(&self, other: &Self) -> bool {
        self.character.eq_ignore_ascii_case(&other.character)
            && self.slot.eq_ignore_ascii_case(&other.slot)
            && self.idea_token.eq_ignore_ascii_case(&other.idea_token)
            && self.traits.len() == other.traits.len()
            && self.traits.iter().zip(&other.traits).all(|(a, b)| {
                content_reader_parser::tokens::Token::c_str(a.as_bytes())
                    == content_reader_parser::tokens::Token::c_str(b.as_bytes())
            })
            && self.cost == other.cost
            && self.ledger == other.ledger
            && self.modifiers == other.modifiers
            && self.research_bonuses == other.research_bonuses
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeaderRole {
    pub character: String,
    pub ideology: String,
    pub traits: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Characters {
    advisors: BTreeMap<String, AdvisorRole>,
    advisor_spellings: BTreeMap<String, String>,
    ambiguous_advisors: BTreeSet<String>,
    leaders: BTreeMap<(String, String), LeaderRole>,
    ambiguous_leaders: BTreeSet<(String, String)>,
    leader_sets: BTreeMap<String, Vec<LeaderRole>>,
    ambiguous_leader_sets: BTreeSet<String>,
    names: BTreeMap<String, Authored>,
    unconditional_startup: BTreeSet<String>,
    portraits: BTreeMap<String, BTreeMap<(String, String), Authored>>,
    built: BTreeMap<(Vec<u8>, u32), Vec<TaggedRoles>>,
    unplaced: BTreeMap<Vec<u8>, String>,
    pub(crate) advisor_coverage: Coverage,
    pub(crate) character_coverage: Coverage,
    pub notes: Vec<content_reader_parser::Diagnostic>,
}

#[derive(
    Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, replay_spool::Spooled,
)]
pub struct BuiltTemplate {
    pub tag: String,
    pub file: Vec<u8>,
    pub line: i32,
    pub generated: bool,
}

pub type Lookup<'a, T> = Result<Option<&'a T>, &'a Gap>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaticAdvisor {
    pub character: Box<str>,
    pub slot: Box<str>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StaticCharacters {
    advisors: Vec<(Box<str>, StaticAdvisor)>,
    names: Vec<(Box<str>, Authored)>,
    small_portraits: Vec<(Box<str>, Box<[(u8, Authored)]>)>,
    advisor_coverage: Coverage,
    character_coverage: Coverage,
}

impl StaticCharacters {
    pub fn advisor(&self, idea_token: &str) -> Lookup<'_, StaticAdvisor> {
        let identity = idea_token.to_ascii_lowercase();
        match self
            .advisor_coverage
            .unknown(&identity)
            .or_else(|| self.advisor_coverage.before_first(&identity))
        {
            Some(gap) => Err(gap),
            None => Ok(self
                .advisors
                .binary_search_by(|(k, _)| k.as_ref().cmp(identity.as_str()))
                .ok()
                .map(|at| &self.advisors[at].1)),
        }
    }

    pub fn name(&self, character: &str) -> Lookup<'_, Authored> {
        match self.character_coverage.unknown(character) {
            Some(gap) => Err(gap),
            None => Ok(self
                .names
                .binary_search_by(|(k, _)| k.as_ref().cmp(character))
                .ok()
                .map(|at| &self.names[at].1)),
        }
    }

    pub fn small_portraits(&self, character: &str) -> Lookup<'_, [(u8, Authored)]> {
        match self.character_coverage.unknown(character) {
            Some(gap) => Err(gap),
            None => Ok(self
                .small_portraits
                .binary_search_by(|(k, _)| k.as_ref().cmp(character))
                .ok()
                .map(|at| self.small_portraits[at].1.as_ref())),
        }
    }
}

impl Characters {
    pub fn to_static_lookup(&self) -> StaticCharacters {
        let advisors = self
            .advisors
            .iter()
            .map(|(k, role)| {
                (
                    k.as_str().into(),
                    StaticAdvisor {
                        character: role.character.as_str().into(),
                        slot: role.slot.as_str().into(),
                    },
                )
            })
            .collect();
        let names = self
            .names
            .iter()
            .map(|(k, authored)| (k.as_str().into(), authored.clone()))
            .collect();
        let mut small_portraits = Vec::new();
        for (k, sizes) in &self.portraits {
            let mut entries: Vec<(u8, Authored)> = Vec::new();
            for (role_idx, role) in PORTRAIT_ROLES.iter().enumerate() {
                if let Some(authored) = sizes.get(&((*role).to_owned(), PORTRAIT_SIZES[0].to_owned())) {
                    entries.push((role_idx as u8, authored.clone()));
                }
            }
            if !entries.is_empty() {
                small_portraits.push((k.as_str().into(), entries.into_boxed_slice()));
            }
        }
        StaticCharacters {
            advisors,
            names,
            small_portraits,
            advisor_coverage: self.advisor_coverage.clone(),
            character_coverage: self.character_coverage.clone(),
        }
    }



    pub fn advisor_tokens(&self) -> (impl Iterator<Item = &str>, Option<&Gap>) {
        (
            self.advisor_spellings.values().map(String::as_str),
            self.advisor_coverage.any_gap(),
        )
    }
    pub fn advisor(&self, idea_token: &str) -> Lookup<'_, AdvisorRole> {
        let identity = idea_token.to_ascii_lowercase();
        match self
            .advisor_coverage
            .unknown(&identity)
            .or_else(|| self.advisor_coverage.before_first(&identity))
        {
            Some(gap) => Err(gap),
            None => Ok(self.advisors.get(&identity)),
        }
    }

    pub fn ambiguous_advisor(&self, idea_token: &str) -> bool {
        self.ambiguous_advisors
            .contains(&idea_token.to_ascii_lowercase())
    }

    pub fn held_advisor(
        &self,
        idea_token: &str,
        built: Result<&BuiltTemplate, &str>,
    ) -> Result<Option<&AdvisorRole>, String> {
        if let Some(role) = self.advisor(idea_token).map_err(ToString::to_string)? {
            return Ok(Some(role));
        }
        if !self.ambiguous_advisor(idea_token) {
            return Ok(None);
        }
        let disagree = format!(
            "advisor {idea_token}: its character's alternatives define it differently, so its role is that of the template its holder was built from"
        );
        let built = built.map_err(|reason| format!("{disagree}, and {reason}"))?;
        let at = format!(
            "{} at {}:{}",
            built.tag,
            String::from_utf8_lossy(&built.file),
            built.line
        );
        if built.generated {
            return Err(format!(
                "{disagree}, and template {at} was made by generate_character, whose roles content does not define"
            ));
        }
        let file = String::from_utf8_lossy(&built.file).into_owned();
        let candidates: Vec<&Vec<AdvisorRole>> = u32::try_from(built.line)
            .ok()
            .and_then(|line| self.built.get(&(built.file.clone(), line)))
            .into_iter()
            .flatten()
            .filter(|roles| roles.tag.eq_ignore_ascii_case(&built.tag))
            .map(|roles| &roles.advisors)
            .collect();
        let roles = match candidates.as_slice() {
            [roles] => roles,
            [] => {
                return Err(match self.unplaced.get(&built.file) {
                    Some(reason) => format!(
                        "{disagree}, and the templates of {file} cannot be placed by line: {reason}"
                    ),
                    None => format!(
                        "{disagree}, and no content character template with an advisor role is {at}"
                    ),
                });
            }
            _ => {
                return Err(format!(
                    "{disagree}, and several content character templates are {at}"
                ));
            }
        };
        let mut matching = roles
            .iter()
            .filter(|role| role.idea_token.eq_ignore_ascii_case(idea_token));
        let Some(first) = matching.next() else {
            return Err(format!(
                "{disagree}, and template {at} has no advisor role {idea_token}"
            ));
        };
        if matching.any(|role| role != first) {
            return Err(format!(
                "{disagree}, and template {at} defines advisor role {idea_token} more than once, differently"
            ));
        }
        Ok(Some(first))
    }

    pub fn leader(&self, character: &str, ideology: &str) -> Lookup<'_, LeaderRole> {
        match self.character_coverage.unknown(character) {
            Some(gap) => Err(gap),
            None => Ok(self
                .leaders
                .get(&(character.to_owned(), ideology.to_owned()))),
        }
    }

    pub fn leader_roles(&self, character: &str) -> Result<Option<&Vec<LeaderRole>>, String> {
        if let Some(gap) = self.character_coverage.unknown(character) {
            return Err(gap.to_string());
        }
        if self.ambiguous_leader_sets.contains(character) {
            return Err(format!(
                "character {character}: different template roles need the unrecorded template tag-map winner"
            ));
        }
        Ok(self.leader_sets.get(character))
    }

    pub fn template_has_unconditional_startup(&self, character: &str) -> bool {
        self.unconditional_startup.contains(character)
    }

    pub fn name(&self, character: &str) -> Lookup<'_, Authored> {
        match self.character_coverage.unknown(character) {
            Some(gap) => Err(gap),
            None => Ok(self.names.get(character)),
        }
    }

    pub fn portraits(&self, character: &str) -> Lookup<'_, BTreeMap<(String, String), Authored>> {
        match self.character_coverage.unknown(character) {
            Some(gap) => Err(gap),
            None => Ok(self.portraits.get(character)),
        }
    }
}

pub fn parse(input: &[u8], names: &KeyNames) -> io::Result<Characters> {
    parse_file(input, names).map(|(characters, _, _)| characters)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TaggedRoles {
    tag: String,
    advisors: Vec<AdvisorRole>,
}

type TemplateRoles = Vec<(String, Vec<TaggedRoles>)>;

pub fn country_leader_role(character: &str, fields: &[Item]) -> Result<LeaderRole, String> {
    let mut template = Template::default();
    template.leader(fields);
    if let Some(why) = template.unheld.cause() {
        return Err(format!("country-leader role: {why}"));
    }
    Ok(leader_roles(character, &template).remove(0))
}

pub fn advisor_role(character: &str, fields: &[Item]) -> Result<AdvisorRole, String> {
    let mut advisor = AdvisorFields::default();
    advisor.apply(fields);
    if let Some(why) = advisor.unheld.cause() {
        return Err(format!("advisor role: {why}"));
    }
    Ok(advisor_roles(
        character,
        &Template {
            advisors: vec![advisor],
            ..Template::default()
        },
    )
    .remove(0))
}

fn leader_roles(character: &str, template: &Template) -> Vec<LeaderRole> {
    let mut roles = BTreeMap::new();
    for (ideology, traits) in &template.leaders {
        let ideology = ideology.clone().unwrap_or_default();
        roles.insert(
            ideology.to_ascii_lowercase(),
            LeaderRole {
                character: character.to_owned(),
                ideology,
                traits: traits.clone(),
            },
        );
    }
    roles.into_values().collect()
}

fn advisor_roles(token: &str, template: &Template) -> Vec<AdvisorRole> {
    template
        .advisors
        .iter()
        .map(|advisor| AdvisorRole {
            character: token.to_owned(),
            slot: advisor.slot.clone().unwrap_or_default(),
            idea_token: advisor.idea_token.clone().unwrap_or_default(),
            traits: advisor.traits.clone(),
            cost: advisor.cost,
            ledger: advisor.ledger,
            modifiers: advisor.modifiers.clone(),
            research_bonuses: advisor.research_bonuses.clone(),
        })
        .collect()
}

fn parse_file(
    input: &[u8],
    names: &KeyNames,
) -> io::Result<(Characters, Option<String>, TemplateRoles)> {
    let (read, stop) = read_file(input, names);
    let mut result = Characters {
        notes: read
            .misreads
            .iter()
            .map(|note| (note.kind, note.to_string()))
            .collect(),
        ..Characters::default()
    };
    let (characters, stop) = characters_of(&read.items, stop);
    if let Some((at, reason)) = &stop {
        let refused: Vec<&str> = characters[(*at).min(characters.len())..]
            .iter()
            .map(|(token, _)| token.as_str())
            .collect();
        result.notes.push((
            content_reader_parser::DiagnosticKind::Unsettled,
            format!(
                "{reason}; the rest of the file cannot be determined; refused characters: {}",
                if refused.is_empty() {
                    "none".to_owned()
                } else {
                    refused.join(", ")
                }
            ),
        ));
    }
    let known = stop.as_ref().map_or(characters.len(), |(at, _)| *at);
    let mut roles = TemplateRoles::new();
    let mut defaulted = BTreeSet::new();
    let mut scans = modifiers::ScanFailures::distinct();
    for (token, alternatives) in characters.into_iter().take(known) {
        let token = token.as_str();
        if alternatives
            .iter()
            .any(|template| template.unconditional_startup)
        {
            result.unconditional_startup.insert(token.to_owned());
        }
        let mut advisors = BTreeMap::new();
        let mut ambiguous = BTreeSet::new();
        let mut leaders = BTreeMap::new();
        let mut ambiguous_leaders = BTreeSet::new();
        let mut alternative_roles = Vec::with_capacity(alternatives.len());
        for template in &alternatives {
            for advisor in &template.advisors {
                if advisor.idea_token.is_none() || advisor.slot.is_none() {
                    defaulted.insert(format!("{token}: advisor idea_token or slot missing"));
                }
                scans.modifiers(token, &advisor.modifiers);
                scans.scan(token, &advisor.research_bonuses);
            }
            let template_roles = advisor_roles(token, template);
            for role in &template_roles {
                if role.idea_token.is_empty() || role.slot.is_empty() {
                    continue;
                }
                let identity = role.idea_token.to_ascii_lowercase();
                result
                    .advisor_spellings
                    .entry(identity.clone())
                    .or_insert_with(|| role.idea_token.clone());
                agree_role(&mut advisors, &mut ambiguous, identity, role.clone());
            }
            let template_leaders = leader_roles(token, template);
            agree_role(
                &mut result.leader_sets,
                &mut result.ambiguous_leader_sets,
                token.to_owned(),
                template_leaders.clone(),
            );
            alternative_roles.push(TaggedRoles {
                tag: token.to_owned(),
                advisors: template_roles,
            });
            for role in template_leaders {
                if role.ideology.is_empty() {
                    defaulted.insert(format!(
                        "{token}: country_leader ideology missing (native logs an invalid ideology)"
                    ));
                    agree_role(
                        &mut leaders,
                        &mut ambiguous_leaders,
                        (token.to_owned(), String::new()),
                        role,
                    );
                    continue;
                }
                let key = (token.to_owned(), role.ideology.clone());
                agree_role(&mut leaders, &mut ambiguous_leaders, key, role);
            }
        }
        merge(
            &mut result.advisors,
            &mut result.ambiguous_advisors,
            advisors,
            ambiguous,
        );
        merge(
            &mut result.leaders,
            &mut result.ambiguous_leaders,
            leaders,
            ambiguous_leaders,
        );
        let name = agreed(&alternatives, |template| {
            template
                .name
                .clone()
                .map_or(Authored::Missing, Authored::Asset)
        });
        result
            .names
            .entry(token.to_owned())
            .and_modify(|previous| previous.agree(name.clone()))
            .or_insert(name);
        let portraits = result.portraits.entry(token.to_owned()).or_default();
        for category in PORTRAIT_ROLES {
            for size in PORTRAIT_SIZES {
                let portrait = agreed(&alternatives, |template| {
                    template.portrait_of(category, size)
                });
                portraits
                    .entry((category.to_owned(), size.to_owned()))
                    .and_modify(|previous| previous.agree(portrait.clone()))
                    .or_insert(portrait);
            }
        }
        roles.push((token.to_owned(), alternative_roles));
    }
    if !defaulted.is_empty() {
        result.notes.push((
            content_reader_parser::DiagnosticKind::Warning,
            format!(
                "{} character roles kept with native role defaults: {}",
                defaulted.len(),
                defaulted.into_iter().collect::<Vec<_>>().join("; ")
            ),
        ));
    }
    if let Some(warning) = scans.warning() {
        result.notes.push((content_reader_parser::DiagnosticKind::Misread, warning));
    }
    Ok((result, stop.map(|(_, cause)| cause), roles))
}

fn agree_role<K: Ord, R: PartialEq>(
    found: &mut BTreeMap<K, R>,
    ambiguous: &mut BTreeSet<K>,
    key: K,
    role: R,
) {
    if ambiguous.contains(&key) {
        return;
    }
    match found.get(&key) {
        Some(existing) if *existing != role => {
            found.remove(&key);
            ambiguous.insert(key);
        }
        Some(_) => {}
        None => {
            found.insert(key, role);
        }
    }
}

fn merge<K: Ord + Clone, R: PartialEq>(
    found: &mut BTreeMap<K, R>,
    ambiguous: &mut BTreeSet<K>,
    more: BTreeMap<K, R>,
    more_ambiguous: BTreeSet<K>,
) {
    for (key, value) in more {
        if ambiguous.contains(&key) {
            continue;
        }
        match found.get(&key) {
            Some(existing) if *existing != value => {
                found.remove(&key);
                ambiguous.insert(key);
            }
            Some(_) => {}
            None => {
                found.insert(key, value);
            }
        }
    }
    for key in more_ambiguous {
        found.remove(&key);
        ambiguous.insert(key);
    }
}

fn scan_character_tokens_fast(bytes: &[u8]) -> Option<Vec<Vec<u8>>> {
    let mut found = Vec::new();
    let len = bytes.len();
    let mut i = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) { 3 } else { 0 };
    let mut depth = 0u32;
    let mut in_characters = false;
    let mut pending_characters = false;
    while i < len {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'#' {
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'{' {
            depth += 1;
            if depth == 1 && pending_characters {
                in_characters = true;
                pending_characters = false;
            }
            i += 1;
            continue;
        }
        if b == b'}' {
            if depth == 1 {
                in_characters = false;
            }
            depth = depth.saturating_sub(1);
            pending_characters = false;
            i += 1;
            continue;
        }
        if b == b'"' {
            let start = i + 1;
            i = start;
            let mut has_escape = false;
            while i < len && bytes[i] != b'"' {
                if bytes[i] == b'\\' && i + 1 < len {
                    has_escape = true;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            let raw = &bytes[start..i];
            if i < len {
                i += 1;
            }
            if depth == 1 && in_characters {
                if has_escape {
                    return None;
                }
                let mut j = i;
                while j < len && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < len && bytes[j] == b'=' {
                    found.push(parser::c_string(raw).to_ascii_lowercase());
                    i = j + 1;
                }
            }
            continue;
        }
        if depth >= 2 {
            i += 1;
            while i < len && !matches!(bytes[i], b'{' | b'}' | b'#' | b'"') {
                i += 1;
            }
            continue;
        }
        if b == b'@' && depth == 1 && in_characters {
            return None;
        }
        if b == b'=' {
            i += 1;
            continue;
        }
        let start = i;
        while i < len && !bytes[i].is_ascii_whitespace() && !matches!(bytes[i], b'{' | b'}' | b'#' | b'"' | b'=') {
            i += 1;
        }
        let token = &bytes[start..i];
        if depth == 0 {
            if token.eq_ignore_ascii_case(b"characters") {
                let mut j = i;
                while j < len && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < len && bytes[j] == b'=' {
                    pending_characters = true;
                    i = j + 1;
                }
            } else {
                pending_characters = false;
            }
        } else if depth == 1 && in_characters {
            let mut j = i;
            while j < len && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < len && bytes[j] == b'=' {
                found.push(parser::c_string(token).to_ascii_lowercase());
                i = j + 1;
            }
        }
    }
    Some(found)
}

fn scan_character_tokens(bytes: &[u8]) -> Vec<Vec<u8>> {
    if let Some(found) = scan_character_tokens_fast(bytes) {
        return found;
    }
    let read = native::read(
        bytes,
        native::Mode::SkipMark,
        native::Top::File(false),
        None,
        &mut |table, field| match table {
            true => Shape::SkipIfOpen,
            false if field.keyword_is("characters") => Shape::Object(true),
            false => Shape::Skip,
        },
    );
    let mut found = Vec::new();
    for table in read
        .items
        .iter()
        .filter(|item| item.keyword_is("characters"))
    {
        found.extend(table.value.items().unwrap_or_default().iter().map(|item| {
            parser::c_string(item.key.as_deref().unwrap_or_default()).to_ascii_lowercase()
        }));
    }
    found
}

pub fn tokens(layers: &ResolvedLayers) -> io::Result<BTreeSet<Vec<u8>>> {
    let paths = paths(layers)?;
    let raw_paths: Vec<Vec<u8>> = paths.iter().map(|p| p.as_bytes().to_vec()).collect();
    let per_file = layers.scan_paths(&raw_paths, scan_character_tokens)?;
    let mut tokens = BTreeSet::new();
    for found in per_file {
        tokens.extend(found);
    }
    Ok(tokens)
}

pub fn paths(layers: &ResolvedLayers) -> io::Result<Vec<content_reader_layers::script_files::ScriptPath>> {
    content_reader_layers::script_files::paths(layers, "common/characters/", Some(".txt"))
}

impl Characters {
    pub fn register(&mut self, other: &Characters) {
        for token in other.names.keys() {
            self.character_coverage.add(token);
        }
        for idea in other.advisors.keys().chain(&other.ambiguous_advisors) {
            self.advisor_coverage.add(idea);
        }
    }

    pub fn next_file(&mut self) {
        self.advisor_coverage.next_file();
        self.character_coverage.next_file();
    }

    pub fn gap(&mut self, path: &str, cause: &str) {
        self.advisor_coverage.gap(path, cause);
        self.character_coverage.gap(path, cause);
    }

    pub fn merge(&mut self, other: Characters) {
        for (identity, spelling) in other.advisor_spellings {
            self.advisor_spellings.entry(identity).or_insert(spelling);
        }
        self.unconditional_startup
            .extend(other.unconditional_startup);
        merge(
            &mut self.advisors,
            &mut self.ambiguous_advisors,
            other.advisors,
            other.ambiguous_advisors,
        );
        merge(
            &mut self.leaders,
            &mut self.ambiguous_leaders,
            other.leaders,
            other.ambiguous_leaders,
        );
        merge(
            &mut self.leader_sets,
            &mut self.ambiguous_leader_sets,
            other.leader_sets,
            other.ambiguous_leader_sets,
        );
        for (token, name) in other.names {
            self.names
                .entry(token)
                .and_modify(|previous| previous.agree(name.clone()))
                .or_insert(name);
        }
        for (token, portraits) in other.portraits {
            let entry = self.portraits.entry(token).or_default();
            for (key, portrait) in portraits {
                entry
                    .entry(key)
                    .and_modify(|previous| previous.agree(portrait.clone()))
                    .or_insert(portrait);
            }
        }
        for (site, templates) in other.built {
            self.built.entry(site).or_default().extend(templates);
        }
        self.unplaced.extend(other.unplaced);
    }

    fn place(&mut self, path: &ScriptPath, input: &[u8], roles: TemplateRoles) {
        let templates = match parse_leader_templates(path, input) {
            Ok(templates) => templates,
            Err(error) => {
                self.unplaced.insert(
                    path.as_bytes().to_vec(),
                    format!("its lines cannot be read: {error}"),
                );
                return;
            }
        };
        let mut templates = templates.into_iter();
        for (token, alternatives) in roles {
            for template_roles in alternatives {
                let site = templates.next();
                let line = match &site {
                    Some(site) if site.tag == token => site.line,
                    other => {
                        self.unplaced.insert(
                            path.as_bytes().to_vec(),
                            format!(
                                "character {token}'s template is read as {} in the database's order",
                                other.as_ref().map_or("none".to_owned(), |site| format!(
                                    "character {}'s",
                                    site.tag
                                ))
                            ),
                        );
                        return;
                    }
                };
                match line {
                    Some(line) => self
                        .built
                        .entry((path.as_bytes().to_vec(), line))
                        .or_default()
                        .push(template_roles),
                    None => {
                        self.unplaced.insert(
                            path.as_bytes().to_vec(),
                            format!("character {token} has a template the database never reads"),
                        );
                        return;
                    }
                }
            }
        }
    }
}

pub fn officer_template(
    token: &str,
    group: &str,
    fields: &[Item],
) -> Result<Characters, String> {
    let mut advisor = AdvisorFields {
        slot: Some(group.to_owned()),
        ..AdvisorFields::default()
    };
    advisor.apply(fields);
    if let Some(cause) = advisor.unheld.cause() {
        return Err(format!("advisor {token}: {cause}"));
    }
    let name = advisor
        .name
        .take()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| token.to_owned());
    let portrait = format!("GFX_idea_{name}");
    let mut template = Characters::default();
    template.advisors.insert(
        token.to_ascii_lowercase(),
        AdvisorRole {
            character: token.to_owned(),
            slot: advisor.slot.unwrap_or_default(),
            idea_token: token.to_owned(),
            traits: advisor.traits,
            cost: advisor.cost,
            ledger: advisor.ledger,
            modifiers: advisor.modifiers,
            research_bonuses: advisor.research_bonuses,
        },
    );
    template
        .advisor_spellings
        .insert(token.to_ascii_lowercase(), token.to_owned());
    template
        .names
        .insert(token.to_owned(), Authored::Asset(name));
    template.portraits.insert(
        token.to_owned(),
        BTreeMap::from([(
            ("army".to_owned(), "small".to_owned()),
            Authored::Asset(portrait),
        )]),
    );
    Ok(template)
}

pub type ParsedFile = (String, std::sync::Arc<Result<(Characters, Option<String>), String>>);

pub fn read_files(layers: &ResolvedLayers, defines: DefinesRead) -> io::Result<Vec<ParsedFile>> {
    let names = layers.key_names(defines)?;
    let listed_paths = paths(layers)?;
    let per_file: Vec<io::Result<ParsedFile>> =
        content_reader_layers::parallel::map(&listed_paths, |listed| {
            let path = listed.to_string();
            let parsed =
                layers.recorded_product("character file templates", 1, listed.as_bytes(), |layers| {
                    let input = listed.read(layers)?;
                    Ok(parse_file(&input, &names)
                        .map(|(mut file, stop, roles)| {
                            file.place(listed, &input, roles);
                            (file, stop)
                        })
                        .map_err(|error| error.to_string()))
                })?;
            Ok((path, parsed))
        });
    per_file.into_iter().collect()
}

pub fn merge_files(
    templates: Characters,
    per_file: Vec<ParsedFile>,
) -> (Characters, Vec<content_reader_parser::Diagnostic>) {
    let mut result = templates;
    let mut warnings = Vec::new();
    for (path, parsed) in per_file {
        result.next_file();
        match parsed.as_ref() {
            Ok((file, stop)) => {
                let mut file = file.clone();
                warnings.extend(
                    std::mem::take(&mut file.notes)
                        .into_iter()
                        .map(|(kind, note)| (kind, format!("Characters in {path}: {note}."))),
                );
                result.register(&file);
                if let Some(cause) = stop {
                    result.gap(&path, cause);
                }
                result.merge(file);
            }
            Err(error) => {
                warnings.push((
                    content_reader_parser::DiagnosticKind::Refused,
                    format!("Characters unavailable in {path}: {error}"),
                ));
                result.gap(&path, &error.to_string());
            }
        }
    }
    (result, warnings)
}

pub fn read(
    layers: &ResolvedLayers,
    defines: DefinesRead,
    templates: Characters,
) -> io::Result<(Characters, Vec<content_reader_parser::Diagnostic>)> {
    let per_file = read_files(layers, defines)?;
    Ok(merge_files(templates, per_file))
}

const UNIT_LEADER_ROLES: [&str; 3] = ["corps_commander", "field_marshal", "navy_leader"];
const UNIT_LEADER_ROLE_BLOCKS: [&str; 6] = [
    "corps_commander",
    "field_marshal",
    "navy_leader",
    "add_corps_commander_role",
    "add_field_marshal_role",
    "add_naval_commander_role",
];

fn is_key(item: &Item, key: &str) -> bool {
    item.keyword_is(key)
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LeaderTemplate {
    pub path: ScriptPath,
    pub tag: String,
    pub line: Option<u32>,
    pub role: Result<Option<Triggers>, String>,
}

fn character_templates(
    path: &ScriptPath,
    tag: &str,
    value: &Value,
    lines: &BTreeMap<*const Value, parser::BlockLines>,
    roles: &[&str],
) -> Vec<LeaderTemplate> {
    let template = |line: Option<u32>, role| LeaderTemplate {
        path: path.clone(),
        tag: tag.to_owned(),
        line,
        role,
    };
    let Some(items) = value.items() else {
        return Vec::new();
    };
    let leading = items
        .iter()
        .take_while(|item| is_key(item, "instance"))
        .count();
    if leading == 0 {
        let body: Vec<Item> = items
            .iter()
            .filter(|item| !is_key(item, "instance"))
            .cloned()
            .collect();
        let line = lines
            .get(&std::ptr::from_ref::<Value>(value))
            .map(|lines| lines.first_token);
        return vec![template(line, template_role_for(&body, roles))];
    }
    let trailing = leading < items.len();
    items[..leading]
        .iter()
        .map(|item| {
            if trailing {
                return template(None, Err("keys follow its instance blocks".into()));
            }
            let Some(body) = item.value.items() else {
                return template(None, Err("an instance is not a block".into()));
            };
            match body.split_first() {
                Some((allowed, rest)) if is_key(allowed, "allowed") => {
                    let line = lines
                        .get(&(&raw const allowed.value))
                        .map(|lines| lines.close);
                    match line {
                        Some(line) => template(Some(line), template_role_for(rest, roles)),
                        None => template(None, Err("its allowed is not a block".into())),
                    }
                }
                _ => template(None, Ok(None)),
            }
        })
        .collect()
}

fn template_role_for(items: &[Item], roles: &[&str]) -> Result<Option<Triggers>, String> {
    let Some(role) = items
        .iter()
        .rfind(|item| roles.iter().any(|key| is_key(item, key)))
    else {
        return Ok(None);
    };
    let role = role.value.items().ok_or_else(|| {
        if roles != ["scientist"] {
            "its unit leader role is not a block".to_owned()
        } else {
            "its scientist role is not a block".to_owned()
        }
    })?;
    let mut visible = Vec::new();
    for item in role.iter().filter(|item| is_key(item, "visible")) {
        let block = triggers::body(&item.value).ok_or_else(|| {
            if roles != ["scientist"] {
                "its unit leader role's visible is not a block".to_owned()
            } else {
                "its scientist role's visible is not a block".to_owned()
            }
        })?;
        visible.extend(block);
    }
    Ok(Some(visible))
}

fn index_lines(
    items: &[Item],
    spans: &[parser::BlockLines],
    next: &mut usize,
    out: &mut BTreeMap<*const Value, parser::BlockLines>,
) {
    for item in items {
        if let Some(children) = item.value.items() {
            if let Some(&span) = spans.get(*next) {
                out.insert(&raw const item.value, span);
            }
            *next += 1;
            index_lines(children, spans, next, out);
        }
    }
}

pub fn parse_leader_templates(path: &ScriptPath, input: &[u8]) -> io::Result<Vec<LeaderTemplate>> {
    parse_visibility_templates(path, input, &UNIT_LEADER_ROLES)
}
fn parse_visibility_templates(
    path: &ScriptPath,
    input: &[u8],
    roles: &[&str],
) -> io::Result<Vec<LeaderTemplate>> {
    let (document, spans, _) = parser::parse_unclosed_lines(input)?;
    let mut lines = BTreeMap::new();
    let mut next = 0;
    index_lines(&document.items, &spans, &mut next, &mut lines);
    if next != spans.len() {
        return Err(content_reader_parser::fields::invalid(format!(
            "{path}: {next} blocks but {} spans",
            spans.len()
        )));
    }
    let mut templates = Vec::new();
    for root in document
        .items
        .iter()
        .filter(|item| is_key(item, "characters"))
    {
        let Some(characters) = root.value.items() else {
            continue;
        };
        for character in characters {
            let Some(tag) = character.key.as_deref() else {
                continue;
            };
            let tag = String::from_utf8_lossy(tag);
            templates.extend(character_templates(
                path,
                &tag,
                &character.value,
                &lines,
                roles,
            ));
        }
    }
    Ok(templates)
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScientistVisibilityTemplate {
    pub line: u32,
    pub triggers: Result<Triggers, String>,
}

pub fn parse_scientist_visibility_templates(
    input: &[u8],
) -> io::Result<Vec<ScientistVisibilityTemplate>> {
    parse_role_visibility_templates(input, &["scientist"])
}

pub fn parse_leader_visibility_templates(
    input: &[u8],
) -> io::Result<Vec<ScientistVisibilityTemplate>> {
    parse_role_visibility_templates(input, &UNIT_LEADER_ROLE_BLOCKS)
}

fn parse_role_visibility_templates(
    input: &[u8],
    roles: &[&str],
) -> io::Result<Vec<ScientistVisibilityTemplate>> {
    let (document, spans, _) = parser::parse_unclosed_lines(input)?;
    let mut lines = BTreeMap::new();
    let mut next = 0;
    index_lines(&document.items, &spans, &mut next, &mut lines);
    if next != spans.len() {
        return Err(content_reader_parser::fields::invalid(
            "role visibility block lines differ",
        ));
    }
    fn visit(
        items: &[Item],
        roles: &[&str],
        lines: &BTreeMap<*const Value, parser::BlockLines>,
        out: &mut Vec<ScientistVisibilityTemplate>,
    ) {
        for item in items {
            let Some(body) = item.value.items() else {
                continue;
            };
            if roles.iter().any(|role| is_key(item, role))
                && let Some(last) = body.iter().rfind(|item| is_key(item, "visible"))
                && let Some(line) = lines.get(&(&raw const last.value))
            {
                out.push(ScientistVisibilityTemplate {
                    line: line.open,
                    triggers: template_role_for(std::slice::from_ref(item), roles)
                        .and_then(|role| role.ok_or_else(|| "role missing".into()))
                        .and_then(|visible| {
                            if uses_constant(&visible) {
                                Err("its visible uses a file-local @ constant, which is not read".into())
                            } else {
                                Ok(visible)
                            }
                        }),
                });
            }
            visit(body, roles, lines, out);
        }
    }
    let mut out = Vec::new();
    visit(&document.items, roles, &lines, &mut out);
    Ok(out)
}

fn uses_constant(items: &[Item]) -> bool {
    items.iter().any(|item| {
        (!item.key_quoted && item.key.as_deref().is_some_and(|key| key.starts_with(b"@")))
            || (!item.quoted() && item.value.scalar().is_some_and(|value| value.starts_with(b"@")))
            || item.value.items().is_some_and(uses_constant)
    })
}

pub fn leader_templates(layers: &ResolvedLayers) -> Result<Vec<LeaderTemplate>, String> {
    layers.cached_content("raids", "leader_templates", 1, |layers| {
        visibility_templates(layers, &UNIT_LEADER_ROLES).map_err(io::Error::other)
    })
    .map_err(|error| error.to_string())
}
fn visibility_templates(
    layers: &ResolvedLayers,
    roles: &[&str],
) -> Result<Vec<LeaderTemplate>, String> {
    let paths = layers
        .directory_files("common/characters", ".txt")
        .map_err(|error| format!("common/characters cannot be listed: {error}"))?;
    let parsed: Vec<Result<Vec<LeaderTemplate>, String>> =
        content_reader_layers::parallel::map(&paths, |path| {
            let bytes = path
                .read_uncovered(layers)
                .map_err(|error| format!("{path} cannot be read: {error}"))?;
            parse_visibility_templates(path, &bytes, roles)
                .map_err(|error| format!("{path} cannot be parsed: {error}"))
        });
    let mut templates = Vec::new();
    for item in parsed {
        templates.extend(item?);
    }
    Ok(templates)
}
