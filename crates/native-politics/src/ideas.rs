use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::{Definitions, IdeaName, IdeaNameQuery, NOT_OPENED};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holding, Hour, In, Input, Seed, Stored};
use dataset::handover;
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::rows::{Population, reason};
use dataset::stream::Dark;
use dataset::stream_out::HistoryOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Names, Scope, Scripted, Shape, Shown, State, Stream, StreamDataset};
use replay_data::rows::TableId;
use widget_data::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
use widget_data::{Art, Bound, Fixed, Format, Text, TextValue, Value};

pub const LAW: &str = "Law";
pub const ADVISOR: &str = "Advisor";
pub const SLOTTED: &str = "Idea";
pub const SPIRIT: &str = "National spirit";
pub const OTHER: &str = "Other idea";

pub const SPIRIT_TYPE_UNREAD: &str = "The recording's game content does not give this idea's category a type, so it is listed as a national spirit";
pub const NOT_IN_CONTENT: &str = "The idea is not defined in the recording's content, so its category is not known";
pub const NAMED_BY_COUNTRY: &str = "This idea is named through its country, which is not known here, so its game name is shown";
pub const ADVISOR_NAME: &str = "The character in this advisor seat was not found in the recording, so the idea's game name is shown";
pub const NO_SLOT: &str = "This idea fills no seat";
pub const UNCATEGORISED: &str = "No idea category in the recording's game content has this seat";
pub const SHARED_KEY: &str = "Two ideas share one name in the recording, so neither is named";
pub const NOT_UTF8: &str = "This idea's name could not be read from the recording";
pub const BLANK: &str = "The recorded text is blank";

const IDEA_FIELDS: [&str; 1] = ["token"];
const ADVISOR_FIELDS: [&str; 3] = ["character", "idea", "slot"];
const APPEARANCE_FIELDS: [&str; 3] = ["cosmetic_tag", "name_tag", "original_tag"];
const CHARACTER_FIELDS: [&str; 2] = ["token", "name_token_id"];
const LEXICAL_FIELDS: [&str; 1] = ["literal"];

const RUN_INPUTS: [Input; 4] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::ActiveIdeas, columns: &IDEA_FIELDS, keyed: false },
    Input { table: TableId::HiredAdvisors, columns: &ADVISOR_FIELDS, keyed: false },
];

const TABLE_INPUTS: [Input; 7] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::ActiveIdeas, columns: &IDEA_FIELDS, keyed: false },
    Input { table: TableId::HiredAdvisors, columns: &ADVISOR_FIELDS, keyed: false },
    Input { table: TableId::CountryAppearance, columns: &APPEARANCE_FIELDS, keyed: true },
    Input { table: TableId::Characters, columns: &CHARACTER_FIELDS, keyed: true },
    Input { table: TableId::LexicalTokens, columns: &LEXICAL_FIELDS, keyed: true },
];

const IDEAS_IN: usize = 2;
const ADVISORS_IN: usize = 3;
const APPEARANCE_IN: usize = 4;
const CHARACTERS_IN: usize = 5;
const LEXICAL_IN: usize = 6;

pub static IDEAS: Descriptor = Descriptor {
    name: "politics.ideas",
    version: 3,
    title: "Ideas held over time",
    shape: Shape::History,
    key: "A run for every idea a holder slot held: key (slot << 32) | idea, the idea being the deterministic hash of its token that keys politics.idea-names; lane the holder slot; id character_id + 1 on hired advisors so character swaps split runs, else 0",
    columns: &[],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour is dark, naming why, while who holds each tag, ActiveIdeas or HiredAdvisors is not complete, and through hours no session recorded; a run open on both sides of a dark stretch is ended and begun again, the second as held before; an idea whose start was not seen is held before",
};

pub static DATASET: StreamDataset = StreamDataset { descriptor: &IDEAS, inputs: &RUN_INPUTS, kind: Kind::History, seed: Seed::HourBefore, open: open_runs };

pub const KIND: ColumnSpec = ColumnSpec::new("kind", CellKind::Text, "Law, Advisor, Idea (an idea filling a slot of an idea category), National spirit (from an authored national_spirit category) or Other idea; not recorded naming why where the recording's content does not define the idea or its category").label("Kind");
pub const CATEGORY: ColumnSpec = ColumnSpec::new("category", CellKind::Text, "The localised name of the idea category holding the idea's slot or advisor seat; not recorded naming why").label("Category");
pub const SLOT: ColumnSpec = ColumnSpec::new("slot", CellKind::Text, "The localised name of the slot or advisor seat the idea fills, as the recording's content names the idea's group or the recording names the seat; not applicable for an idea filling no slot").label("Slot");
pub const ART: ColumnSpec = ColumnSpec::new("art", CellKind::Art, "The idea's sprite or advisor's small portrait from the recording's own content; empty where none is declared").label("Icon");
pub const CATEGORY_KEY: ColumnSpec = ColumnSpec::new("category-key", CellKind::Text, "The authored idea-category token holding the idea or advisor seat; not recorded naming why").label("Category Key");
pub const SLOT_KEY: ColumnSpec = ColumnSpec::new("slot-key", CellKind::Text, "The authored slot or advisor-seat token the idea fills; not applicable for an idea filling no slot").label("Slot Key");
pub const DESCRIPTION: ColumnSpec = ColumnSpec::new("description", CellKind::Text, "The localised description of the idea from the recording's own content; empty where none is authored").label("Description");

pub static NAMES: Descriptor = Descriptor {
    name: "politics.idea-names",
    version: 3,
    title: "Idea names",
    shape: Shape::Table,
    key: "#<idea> for the canonical entry, plus <TAG>/<idea> or <TAG>/<idea>@<character> where the holding country's look, art or advisor character differs from the canonical row",
    columns: &[
        ColumnSpec::new("name", CellKind::Text, "The idea's or advisor character's name from the recording's own content, country appearance, characters and localisation; partial with the key naming why where required tables are missing"),
        KIND,
        CATEGORY,
        SLOT,
        ART,
        CATEGORY_KEY,
        SLOT_KEY,
        DESCRIPTION,
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "Rows gather along the whole line, across gaps and loads, so an hour whose ideas are not complete adds none and keeps every name read before it; two tokens sharing one key are both not recorded naming why",
};

pub static NAMES_DATASET: Dataset = Dataset {
    descriptor: &NAMES,
    inputs: &TABLE_INPUTS,
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(IdeaTable::new(Mode::Names, facts), facts, NAMES_DATASET.inputs),
};

pub const SINCE: ColumnSpec = ColumnSpec::new("since", CellKind::Value, "The game hour the country was first seen holding the idea, unbroken by a session gap, and carried across a load that missed no hours").label("Since");
pub const HELD_BEFORE: ColumnSpec = ColumnSpec::new("held-before", CellKind::Value, "1 where the holding's start was not seen, because the country already held the idea at the stretch's first hour or when its ideas were first read after hours they were not, so it was held before its since hour; else 0").label("Held Before");

pub static ACTIVE: Descriptor = Descriptor {
    name: "politics.active-ideas",
    version: 3,
    title: "Ideas held",
    shape: Shape::Table,
    key: "The holder's TAG#slot, then /<idea>, the deterministic hash of the idea's token that keys politics.idea-names: one row for every idea the country holds at the hour",
    columns: &[NAMES.columns[0], KIND, CATEGORY, SLOT, SINCE, HELD_BEFORE, ART, CATEGORY_KEY, SLOT_KEY, DESCRIPTION],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag, ActiveIdeas or HiredAdvisors is not complete; an idea held across such hours keeps its since hour, as the game does not end it unseen; a session gap, or a load that missed hours, begins every holding again as held before; a load that missed none carries each holding's since hour",
};

pub static ACTIVE_DATASET: Dataset = Dataset {
    descriptor: &ACTIVE,
    inputs: &TABLE_INPUTS,
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(IdeaTable::new(Mode::Held, facts), facts, ACTIVE_DATASET.inputs),
};

pub static CATEGORIES: Descriptor = Descriptor {
    name: "politics.idea-categories",
    version: 2,
    title: "Idea categories",
    shape: Shape::Table,
    key: "<category> for each political-screen idea category with slots, and <category>/<ordinal> for each authored slot in that category",
    columns: &[
        ColumnSpec::new("name", CellKind::Text, "The localised name of the idea category on category rows; empty on slot rows so choices list only categories").label("Category"),
        ColumnSpec::new("parent", CellKind::Text, "The parent category token on slot rows; empty on category rows").label("Parent"),
        ColumnSpec::new("slot", CellKind::Text, "The authored slot token on slot rows; empty on category rows").label("Slot Key"),
        ColumnSpec::new("slot-name", CellKind::Text, "The localised name of the slot on slot rows; empty on category rows").label("Slot"),
        ColumnSpec::new("character", CellKind::Value, "1 on character-advisor slots, 0 on ordinary idea slots; empty on category rows").label("Character Slot"),
        ColumnSpec::new("seats", CellKind::Value, "Number of authored seats in this slot on slot rows; empty on category rows").label("Seats"),
        ColumnSpec::new("order", CellKind::Value, "Declaration order within the recording's content").label("Order"),
        dataset::NAME_NOTE,
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "Refused, naming why, when the recording's content definitions are unavailable or fail to read idea categories",
};

pub static CATEGORIES_DATASET: Dataset = Dataset {
    descriptor: &CATEGORIES,
    inputs: &[],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| Box::new(IdeaCategoriesFold::new(facts)),
};

pub const NAME_AT: usize = 0;
pub const KIND_AT: usize = 1;
pub const CATEGORY_AT: usize = 2;
pub const SLOT_AT: usize = 3;
pub const NAMES_ART_AT: usize = 4;
pub const NAMES_CATEGORY_KEY_AT: usize = 5;
pub const NAMES_SLOT_KEY_AT: usize = 6;
pub const NAMES_DESCRIPTION_AT: usize = 7;

pub const SINCE_AT: usize = 4;
pub const HELD_BEFORE_AT: usize = 5;
pub const ACTIVE_ART_AT: usize = 6;
pub const ACTIVE_CATEGORY_KEY_AT: usize = 7;
pub const ACTIVE_SLOT_KEY_AT: usize = 8;
pub const ACTIVE_DESCRIPTION_AT: usize = 9;

pub const CAT_NAME_AT: usize = 0;
pub const CAT_PARENT_AT: usize = 1;
pub const CAT_SLOT_AT: usize = 2;
pub const CAT_SLOT_NAME_AT: usize = 3;
pub const CAT_CHARACTER_AT: usize = 4;
pub const CAT_SEATS_AT: usize = 5;
pub const CAT_ORDER_AT: usize = 6;
pub const CAT_NOTE_AT: usize = 7;


pub fn idea_of(token: &str) -> u32 {
    crate::parties::part_of(token.as_bytes())
}

pub const fn run_key(slot: u32, idea: u32) -> u64 {
    (slot as u64) << 32 | idea as u64
}

pub const fn run_slot(key: u64) -> u32 {
    (key >> 32) as u32
}

pub const fn run_idea(key: u64) -> u32 {
    key as u32
}

pub const fn advisor_character_id(run_id: i64) -> Option<u32> {
    if run_id > 0 && run_id <= (u32::MAX as i64) + 1 {
        Some((run_id - 1) as u32)
    } else {
        None
    }
}

pub fn is_spirit(kind: &TextValue) -> bool {
    match kind {
        TextValue::Known(text) | TextValue::Partial { text, .. } => text.as_str() == SPIRIT,
        TextValue::NotRecorded(_) | TextValue::NotApplicable(_) | TextValue::Pending(_) => true,
    }
}

fn known(text: &str) -> TextValue {
    Text::new(text).map_or_else(|_| TextValue::NotRecorded(reason(BLANK)), TextValue::Known)
}

fn partial(text: &str, why: &str) -> TextValue {
    match Text::new(text) {
        Ok(text) => TextValue::Partial { text, reason: reason(why), bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason(why)),
    }
}

fn utf8_nonempty(raw: Option<&[u8]>) -> Result<Option<&str>, &'static str> {
    match raw {
        None | Some([]) => Ok(None),
        Some(bytes) => std::str::from_utf8(bytes).map(|text| (!text.is_empty()).then_some(text)).map_err(|_| NOT_UTF8),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    pub name: TextValue,
    pub kind: TextValue,
    pub category: TextValue,
    pub slot: TextValue,
    pub art: Option<Art>,
    pub category_key: TextValue,
    pub slot_key: TextValue,
    pub description: Option<TextValue>,
    pub scripted: bool,
}

#[derive(Clone, Copy)]
struct Naming<'a> {
    names: &'a Names,
    definitions: &'a Definitions,
    scripted: &'a Scripted,
    hour: i32,
}

impl Naming<'_> {
    fn text(&self, key: &str, country: Option<&CountryCtx>) -> TextValue {
        match country {
            Some(ctx) => self.names.text_in(key, self.scripted, Scope::Tag(&ctx.tag), self.hour),
            None => self.names.text(key),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seat<'a> {
    pub character: Option<u32>,
    pub slot: &'a str,
}

#[derive(Clone)]
struct CountryCtx {
    slot: u32,
    tag: String,
    appearance: Result<(String, String, String), String>,
}

struct Aux<'a> {
    characters: (&'a In<'a>, [usize; 2]),
    tokens: (&'a In<'a>, usize),
}

fn description_of(names: &Names, definitions: &Definitions, token: &str) -> Option<TextValue> {
    let key = match definitions.idea_description_key(token) {
        Ok(key) => key?,
        Err(why) => return Some(TextValue::NotRecorded(reason(&why))),
    };
    if names.is_withheld(&key) {
        return Some(names.text(&key));
    }
    let text = names.get(&key).ok().flatten()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    Text::new(trimmed).ok().map(TextValue::Known)
}

fn resolve_category(names: &Names, definitions: &Definitions, slot: &str) -> (Option<dataset::definitions::IdeaCategory>, TextValue, TextValue, bool) {
    match definitions.idea_category_info(slot) {
        Ok(Some(cat)) => {
            let label = names.text(&cat.token);
            let key = known(&cat.token);
            (Some(cat), label, key, true)
        }
        Ok(None) => (None, TextValue::NotRecorded(reason(UNCATEGORISED)), TextValue::NotRecorded(reason(UNCATEGORISED)), true),
        Err(why) if why == NOT_OPENED => match definitions.idea_category(slot) {
            Ok(Some(key)) => (None, names.text(&key), known(&key), false),
            Ok(None) => (None, TextValue::NotRecorded(reason(UNCATEGORISED)), TextValue::NotRecorded(reason(UNCATEGORISED)), false),
            Err(why) => {
                let why = reason(&why);
                (None, TextValue::NotRecorded(why.clone()), TextValue::NotRecorded(why), false)
            }
        },
        Err(why) => {
            let why = reason(&why);
            (None, TextValue::NotRecorded(why.clone()), TextValue::NotRecorded(why), true)
        }
    }
}

fn character_name_from_info(naming: Naming<'_>, script_token: &str, country: Option<&CountryCtx>) -> (TextValue, bool) {
    let key = match naming.definitions.character_info(script_token) {
        Ok(Some(info)) => match info.name_key {
            Ok(Some(key)) => key,
            Ok(None) => script_token.to_owned(),
            Err(why) => return (partial(script_token, &why), false),
        },
        Ok(None) => script_token.to_owned(),
        Err(why) if why == NOT_OPENED => script_token.to_owned(),
        Err(why) => return (partial(script_token, &why), false),
    };
    (naming.text(&key, country), naming.names.is_scripted(&key))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct AuxRead {
    saved: Option<String>,
    literal: Option<String>,
    chars_refusal: Option<String>,
    tokens_refusal: Option<String>,
}

fn aux_read(seat: Option<Seat<'_>>, aux: Option<&Aux<'_>>) -> AuxRead {
    let mut read = AuxRead::default();
    if let (Some(cid), Some(aux)) = (seat.and_then(|seat| seat.character), aux) {
        let (chars, cfields) = aux.characters;
        if !chars.complete() {
            read.chars_refusal = Some(format!("Advisor name needs Characters ({})", chars.refusal()));
        } else if let Some(row) = chars.find(u128::from(cid)) {
            if let Ok(Some(saved)) = utf8_nonempty(chars.text(cfields[0], row)) {
                read.saved = Some(saved.to_owned());
            }
            if let Some(tid) = chars.number(cfields[1], row).and_then(|v| u32::try_from(v).ok()).filter(|&v| v != 0) {
                let (lex, lfield) = aux.tokens;
                if !lex.complete() {
                    read.tokens_refusal = Some((lex.refused("Advisor names are")).to_string());
                } else if let Some(lrow) = lex.find(u128::from(tid))
                    && let Ok(Some(literal)) = utf8_nonempty(lex.text(lfield, lrow))
                {
                    read.literal = Some(literal.to_owned());
                }
            }
        }
    }
    read
}

fn look_of(naming: Naming<'_>, token: &str, seat: Option<&str>, read: &AuxRead, country: Option<&CountryCtx>) -> Look {
    let Naming { names, definitions, .. } = naming;
    let tag = country.map(|c| c.tag.as_str());
    let description = description_of(names, definitions, token);
    if let Some(seat_slot) = seat {
        let (_, category, category_key, _) = resolve_category(names, definitions, seat_slot);
        let resolved_name: Option<(TextValue, bool)> = read.saved.as_deref().filter(|saved| !saved.trim().is_empty()).and_then(|saved| match names.get(saved) {
            Ok(Some(localised)) if localised.trim().is_empty() => None,
            Ok(Some(localised)) => Some((known(&localised), false)),
            Ok(None) => Some((known(saved), false)),
            Err(_) if names.is_scripted(saved) => Some((naming.text(saved, country), true)),
            Err(why) => Some((partial(saved, &why), false)),
        });
        let mut script_token: Option<String> = read.literal.clone();
        let (chars_refusal, tokens_refusal) = (read.chars_refusal.clone(), read.tokens_refusal.clone());
        if script_token.is_none()
            && let Ok(Some(role)) = definitions.advisor_character(token)
        {
            script_token = Some(role.character);
        }
        let (name, scripted) = if let Some(name) = resolved_name {
            name
        } else if let Some(script) = script_token.as_deref() {
            character_name_from_info(naming, script, country)
        } else if let Ok(Some(idea)) = definitions.idea(token)
            && let Some(key) = idea.name_key.as_deref()
        {
            (naming.text(key, country), names.is_scripted(key))
        } else if let Some(why) = chars_refusal.or(tokens_refusal) {
            (partial(token, &why), false)
        } else {
            (partial(token, ADVISOR_NAME), false)
        };
        let short = name.text().map(|t| t.as_str()).unwrap_or(token);
        let art = idea_art(definitions, token, script_token.as_deref(), tag, short);
        return Look { name, kind: known(ADVISOR), category, slot: names.text(seat_slot), art, category_key, slot_key: known(seat_slot), description, scripted };
    }
    match definitions.idea(token) {
        Ok(Some(idea)) => {
            let mut scripted = false;
            let mut named = |key: &str| {
                scripted = names.is_scripted(key);
                naming.text(key, country)
            };
            let name = match idea.name_key.as_deref() {
                Some(key) => named(key),
                None => match country {
                    Some(ctx) => match &ctx.appearance {
                        Ok((cosmetic, name_tag, original)) => {
                            let query = IdeaNameQuery {
                                token,
                                tag: &ctx.tag,
                                slot: ctx.slot,
                                cosmetic_tag: cosmetic,
                                name_tag,
                                original_or_own_tag: original,
                                civil_war: None,
                            };
                            match definitions.idea_name(query) {
                                Ok(Some(IdeaName::Key(key))) => named(&key),
                                Ok(Some(IdeaName::Generated(text))) if !text.trim().is_empty() => known(&text),
                                Ok(Some(IdeaName::Generated(_)) | None) => named(token),
                                Err(why) if why == NOT_OPENED => partial(token, NAMED_BY_COUNTRY),
                                Err(why) => partial(token, &why),
                            }
                        }
                        Err(why) => partial(token, &format!("Country appearance is unavailable ({why})")),
                    },
                    None => partial(token, NAMED_BY_COUNTRY),
                },
            };
            let (cat, category, category_key, has_type) = resolve_category(names, definitions, &idea.slot);
            let (kind, category, category_key, slot, slot_key) = if let Some(cat) = cat {
                if cat.kind.as_deref() == Some("national_spirit") {
                    (known(SPIRIT), category, category_key, TextValue::NotApplicable(reason(NO_SLOT)), TextValue::NotApplicable(reason(NO_SLOT)))
                } else if idea.law {
                    (known(LAW), category, category_key, names.text(&idea.slot), known(&idea.slot))
                } else if !cat.slots.is_empty() {
                    (known(SLOTTED), category, category_key, names.text(&idea.slot), known(&idea.slot))
                } else {
                    (known(OTHER), category, category_key, TextValue::NotApplicable(reason(NO_SLOT)), TextValue::NotApplicable(reason(NO_SLOT)))
                }
            } else if !has_type {
                let slotted = !idea.slot.is_empty() && !matches!(category_key, TextValue::NotRecorded(_));
                if idea.law {
                    (known(LAW), category, category_key, names.text(&idea.slot), known(&idea.slot))
                } else if slotted {
                    (known(SLOTTED), category, category_key, names.text(&idea.slot), known(&idea.slot))
                } else {
                    (
                        partial(SPIRIT, SPIRIT_TYPE_UNREAD),
                        TextValue::NotApplicable(reason(NO_SLOT)),
                        TextValue::NotApplicable(reason(NO_SLOT)),
                        TextValue::NotApplicable(reason(NO_SLOT)),
                        TextValue::NotApplicable(reason(NO_SLOT)),
                    )
                }
            } else if idea.law {
                (known(LAW), category, category_key, names.text(&idea.slot), known(&idea.slot))
            } else {
                let (slot, slot_key) = if idea.slot.is_empty() {
                    (TextValue::NotApplicable(reason(NO_SLOT)), TextValue::NotApplicable(reason(NO_SLOT)))
                } else {
                    (names.text(&idea.slot), known(&idea.slot))
                };
                (TextValue::NotRecorded(reason(UNCATEGORISED)), category, category_key, slot, slot_key)
            };
            let short = name.text().map(|t| t.as_str()).unwrap_or(token);
            let art = idea_art(definitions, token, None, tag, short);
            Look { name, kind, category, slot, art, category_key, slot_key, description, scripted }
        }
        Ok(None) => Look {
            name: names.text(token),
            scripted: false,
            kind: TextValue::NotRecorded(reason(NOT_IN_CONTENT)),
            category: TextValue::NotRecorded(reason(NOT_IN_CONTENT)),
            slot: TextValue::NotRecorded(reason(NOT_IN_CONTENT)),
            art: Some(dataset::art::sprite(dataset::art::IDEA_UNKNOWN, token)),
            category_key: TextValue::NotRecorded(reason(NOT_IN_CONTENT)),
            slot_key: TextValue::NotRecorded(reason(NOT_IN_CONTENT)),
            description,
        },
        Err(refusal) => {
            let why = reason(&refusal);
            Look {
                name: partial(token, &refusal),
                scripted: false,
                kind: TextValue::NotRecorded(why.clone()),
                category: TextValue::NotRecorded(why.clone()),
                slot: TextValue::NotRecorded(why.clone()),
                art: None,
                category_key: TextValue::NotRecorded(why.clone()),
                slot_key: TextValue::NotRecorded(why),
                description,
            }
        }
    }
}

fn idea_art(definitions: &Definitions, token: &str, character: Option<&str>, tag: Option<&str>, short: &str) -> Option<widget_data::Art> {
    match definitions.idea_icon(token, character, tag) {
        Ok(Some(asset)) => Some(dataset::art::standing_in(dataset::art::IDEA_UNKNOWN, asset.art(short))),
        Ok(None) => Some(dataset::art::sprite(dataset::art::IDEA_UNKNOWN, short)),
        Err(why) => Some(dataset::art::unknown(dataset::art::IDEA_UNKNOWN, short, &why)),
    }
}

fn token_of(rows: &In<'_>, column: usize, slot: u32) -> Option<String> {
    let raw = rows.text(column, slot)?;
    if raw.is_empty() {
        return None;
    }
    Some(String::from_utf8_lossy(raw).into_owned())
}

#[derive(Default)]
struct Changed {
    all: bool,
    countries: BTreeSet<u32>,
}

impl Changed {
    fn any(&self) -> bool {
        self.all || !self.countries.is_empty()
    }
}

pub struct Book {
    fields: [usize; 4],
    ideas: BTreeMap<u128, String>,
    advisors: BTreeMap<u128, (Option<u32>, String, String)>,
    seats: HashMap<String, BTreeSet<u128>>,
    holding: HashMap<String, BTreeSet<u128>>,
    moved: BTreeSet<String>,
    stale: bool,
}

impl Default for Book {
    fn default() -> Self {
        Self::new()
    }
}

impl Book {
    pub fn new() -> Self {
        Self {
            fields: [
                fold::column(TableId::ActiveIdeas, IDEA_FIELDS[0]),
                fold::column(TableId::HiredAdvisors, ADVISOR_FIELDS[0]),
                fold::column(TableId::HiredAdvisors, ADVISOR_FIELDS[1]),
                fold::column(TableId::HiredAdvisors, ADVISOR_FIELDS[2]),
            ],
            ideas: BTreeMap::new(),
            advisors: BTreeMap::new(),
            seats: HashMap::new(),
            holding: HashMap::new(),
            moved: BTreeSet::new(),
            stale: true,
        }
    }

    fn forget(&mut self) {
        self.ideas.clear();
        self.advisors.clear();
        self.seats.clear();
        self.holding.clear();
        self.moved.clear();
        self.stale = true;
    }

    fn unseat(&mut self, key: u128, token: &str) {
        if let Some(keys) = self.seats.get_mut(token) {
            keys.remove(&key);
            if keys.is_empty() {
                self.seats.remove(token);
            }
        }
        self.moved.insert(token.to_owned());
    }

    fn seat(&mut self, key: u128, token: &str) {
        self.seats.entry(token.to_owned()).or_default().insert(key);
        self.moved.insert(token.to_owned());
    }

    fn release(&mut self, key: u128, token: &str) {
        if let Some(keys) = self.holding.get_mut(token) {
            keys.remove(&key);
            if keys.is_empty() {
                self.holding.remove(token);
            }
        }
        self.moved.insert(token.to_owned());
    }

    fn take_up(&mut self, key: u128, token: &str) {
        self.holding.entry(token.to_owned()).or_default().insert(key);
        self.moved.insert(token.to_owned());
    }

    fn first_holder(&self, token: &str) -> Option<(u32, Option<Seat<'_>>)> {
        let seated = self.seats.get(token).and_then(BTreeSet::first);
        let held = self.holding.get(token).and_then(BTreeSet::first);
        let key = *seated.into_iter().chain(held).min()?;
        let seat = self.advisors.get(&key).filter(|_| seated == Some(&key)).map(|(character, _, slot)| Seat { character: *character, slot: slot.as_str() });
        Some(((key >> 32) as u32, seat))
    }

    fn holders(&self, token: &str) -> impl Iterator<Item = u32> + '_ {
        self.seats.get(token).into_iter().chain(self.holding.get(token)).flatten().map(|key| (key >> 32) as u32)
    }

    fn holding_ideas(&self, ideas: &BTreeSet<u32>) -> BTreeSet<u32> {
        let held = self.ideas.iter().map(|(key, token)| (key, token.as_str()));
        held.chain(self.advisors.iter().map(|(key, (_, token, _))| (key, token.as_str()))).filter(|(_, token)| ideas.contains(&idea_of(token))).map(|(key, _)| (key >> 32) as u32).collect()
    }

    fn refusal(ideas: &In<'_>, advisors: &In<'_>) -> Option<widget_data::missing::Missing> {
        if !ideas.complete() {
            return Some(ideas.refused("Ideas are"));
        }
        if !advisors.complete() {
            return Some(advisors.refused("Hired advisors are"));
        }
        None
    }

    fn read(&mut self, ideas: &In<'_>, advisors: &In<'_>) -> Changed {
        let mut changed = Changed::default();
        self.moved.clear();
        let [token, character, idea, seat] = self.fields;
        if self.stale || ideas.whole {
            let next: BTreeMap<u128, String> = ideas.rows().into_iter().filter_map(|(at, key)| Some((key, token_of(ideas, token, at)?))).collect();
            if next != self.ideas {
                changed.all = true;
                self.holding.clear();
                for (&key, token) in &next {
                    self.holding.entry(token.clone()).or_default().insert(key);
                }
                self.ideas = next;
            }
        } else {
            for &(_, key) in ideas.deleted() {
                if let Some(was) = self.ideas.remove(&key) {
                    self.release(key, &was);
                    changed.countries.insert((key >> 32) as u32);
                }
            }
            for (at, key) in ideas.touched() {
                let next = token_of(ideas, token, at);
                let was = match &next {
                    Some(next) => self.ideas.insert(key, next.clone()),
                    None => self.ideas.remove(&key),
                };
                if was == next {
                    continue;
                }
                if let Some(was) = was {
                    self.release(key, &was);
                }
                if let Some(next) = next {
                    self.take_up(key, &next);
                }
                changed.countries.insert((key >> 32) as u32);
            }
        }
        let read_advisor = |at: u32| {
            let idea_tok = token_of(advisors, idea, at)?;
            let seat_tok = token_of(advisors, seat, at)?;
            let char_id = advisors.number(character, at).and_then(|v| u32::try_from(v).ok());
            Some((char_id, idea_tok, seat_tok))
        };
        if self.stale || advisors.whole {
            let next: BTreeMap<u128, (Option<u32>, String, String)> = advisors.rows().into_iter().filter_map(|(at, key)| Some((key, read_advisor(at)?))).collect();
            if next != self.advisors {
                changed.all = true;
                self.seats.clear();
                for (&key, (_, token, _)) in &next {
                    self.seats.entry(token.clone()).or_default().insert(key);
                }
                self.advisors = next;
            }
        } else {
            for &(_, key) in advisors.deleted() {
                if let Some((_, token, _)) = self.advisors.remove(&key) {
                    self.unseat(key, &token);
                    changed.countries.insert((key >> 32) as u32);
                }
            }
            for (at, key) in advisors.touched() {
                let next = read_advisor(at);
                let was = match &next {
                    Some(next) => self.advisors.insert(key, next.clone()),
                    None => self.advisors.remove(&key),
                };
                if was == next {
                    continue;
                }
                if let Some((_, token, _)) = was {
                    self.unseat(key, &token);
                }
                if let Some((_, token, _)) = next {
                    self.seat(key, &token);
                }
                changed.countries.insert((key >> 32) as u32);
            }
        }
        if std::mem::take(&mut self.stale) {
            changed.all = true;
        }
        changed
    }

    pub fn held(&self, country: u32) -> BTreeMap<&str, Option<Seat<'_>>> {
        let range = (u128::from(country) << 32)..(u128::from(country) + 1) << 32;
        let mut held: BTreeMap<&str, Option<Seat<'_>>> = self.ideas.range(range.clone()).map(|(_, token)| (token.as_str(), None)).collect();
        for (_, (char_id, token, seat)) in self.advisors.range(range) {
            held.insert(token.as_str(), Some(Seat { character: *char_id, slot: seat.as_str() }));
        }
        held
    }

    fn characters(&self, country: u32) -> impl Iterator<Item = u32> + '_ {
        let range = (u128::from(country) << 32)..(u128::from(country) + 1) << 32;
        self.advisors.range(range).filter_map(|(_, (character, _, _))| *character)
    }

    fn countries(&self) -> BTreeSet<u32> {
        self.ideas.keys().chain(self.advisors.keys()).map(|key| (key >> 32) as u32).collect()
    }

    fn has(&self, country: u32) -> bool {
        let range = (u128::from(country) << 32)..(u128::from(country) + 1) << 32;
        self.ideas.range(range.clone()).next().is_some() || self.advisors.range(range).next().is_some()
    }
}

fn affected(holding: &Holding, book: &Book, changed: &Changed, all: bool) -> BTreeSet<u32> {
    if all || changed.all {
        return book.countries().into_iter().flat_map(|id| holding.slots_of_id(id).collect::<Vec<_>>()).chain(holding.slots()).collect();
    }
    changed.countries.iter().flat_map(|&id| holding.slots_of_id(id).collect::<Vec<_>>()).collect()
}

fn ideas_of_slot(holding: &Holding, book: &Book, slot: u32) -> BTreeMap<u64, i64> {
    if !holding.held(slot) {
        return BTreeMap::new();
    }
    let mut out = BTreeMap::new();
    for id in holding.ids_of_slot(slot) {
        for (token, advisor) in book.held(id) {
            let run_id = match advisor {
                Some(Seat { character: Some(char_id), .. }) => i64::from(char_id) + 1,
                _ => 0,
            };
            out.insert(run_key(slot, idea_of(token)), run_id);
        }
    }
    out
}

fn open_runs(_: &Instance, _: &Facts) -> Box<dyn Stream> {
    Box::new(IdeaRuns::default())
}

#[derive(Default)]
pub struct IdeaRuns {
    out: HistoryOut,
    holding: Holding,
    book: Book,
    seen: u64,
    placed: BTreeMap<u32, BTreeMap<u64, i64>>,
}

impl IdeaRuns {
    fn dark(&mut self, dark: Dark) {
        self.placed.clear();
        self.book.stale = true;
        self.out.dark(dark);
    }
}

impl Stream for IdeaRuns {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        if at.fresh {
            self.holding = Holding::default();
            self.book.forget();
            self.placed.clear();
            self.seen = u64::MAX;
        }
        self.holding.update(&at.input(0), &at.input(1));
        if let Some(why) = self.holding.refused() {
            let why = Arc::from(why);
            self.dark(Dark::Blind(why));
            return;
        }
        let (ideas, advisors) = (at.input(IDEAS_IN), at.input(ADVISORS_IN));
        if let Some(why) = Book::refusal(&ideas, &advisors) {
            self.dark(Dark::Blind(Arc::from(why)));
            return;
        }
        let changed = self.book.read(&ideas, &advisors);
        let was_dark = self.out.lit();
        let holders_changed = self.holding.version() != self.seen;
        self.seen = self.holding.version();
        if !was_dark && !holders_changed && !changed.any() {
            return;
        }
        let slots = affected(&self.holding, &self.book, &changed, was_dark || holders_changed);
        let slots: BTreeSet<u32> = if was_dark || holders_changed { slots.into_iter().chain(self.placed.keys().copied()).collect() } else { slots };
        for slot in slots {
            let next = ideas_of_slot(&self.holding, &self.book, slot);
            let before = self.placed.remove(&slot).unwrap_or_default();
            for &gone in before.keys().filter(|k| !next.contains_key(*k)) {
                self.out.absent(gone);
            }
            for (&key, &run_id) in &next {
                let same = before.get(&key) == Some(&run_id);
                self.out.present(key, u64::from(slot), run_id, !was_dark && !same);
            }
            if !next.is_empty() {
                self.placed.insert(slot, next);
            }
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.holding = Holding::default();
        self.book.forget();
        self.seen = u64::MAX;
        self.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.out.export(handover::HISTORY, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::HISTORY])?;
        self.out.import(handover::HISTORY, records)?;
        for (key, presence) in self.out.open() {
            let slot = u32::try_from(presence.lane).map_err(|_| format!("a handed-over idea run {key:#x} names no holder slot"))?;
            self.placed.entry(slot).or_default().insert(key, presence.id);
        }
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.out.changed(handover::HISTORY, out)
    }

    fn next_wake(&self) -> Option<i32> {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Names,
    Held,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum NameRowKey {
    Canonical(u32),
    Country { tag: [u8; 16], hash: u32, idea: u32, character: Option<u32> },
}

impl NameRowKey {
    fn idea(self) -> u32 {
        match self {
            NameRowKey::Canonical(idea) | NameRowKey::Country { idea, .. } => idea,
        }
    }
}

impl handover::StateKey for NameRowKey {
    fn put(self, w: &mut Writer) {
        match self {
            NameRowKey::Canonical(idea) => {
                w.u8(0);
                idea.put(w);
            }
            NameRowKey::Country { tag, hash, idea, character } => {
                w.u8(1);
                for byte in tag {
                    w.u8(byte);
                }
                (hash, idea).put(w);
                w.opt(&character, |w, &character| character.put(w));
            }
        }
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(match r.u8()? {
            0 => NameRowKey::Canonical(u32::take(r)?),
            1 => {
                let mut tag = [0u8; 16];
                for byte in &mut tag {
                    *byte = r.u8()?;
                }
                let (hash, idea) = <(u32, u32)>::take(r)?;
                let character = r.opt(|r| u32::take(r))?;
                NameRowKey::Country { tag, hash, idea, character }
            }
            tag => return Err(CodecError::BadTag(tag)),
        })
    }
}

fn tag_key(tag: &str) -> ([u8; 16], u32) {
    let mut fixed = [0u8; 16];
    let bytes = tag.as_bytes();
    let len = bytes.len().min(fixed.len());
    fixed[..len].copy_from_slice(&bytes[..len]);
    (fixed, crate::parties::part_of(bytes))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Holdings {
    since: i32,
    before: bool,
}

const HEADER: u128 = (handover::OWN as u128) << 120;
const SINCE_RECORD: u128 = (handover::OWN as u128 + 1) << 120;

const TOKEN_RECORD: u128 = (handover::OWN as u128 + 2) << 120;

fn since_key(id: u32, idea: u32) -> u128 {
    SINCE_RECORD | u128::from(id) << 32 | u128::from(idea)
}

fn token_key(idea: u32) -> u128 {
    TOKEN_RECORD | u128::from(idea)
}

#[derive(Default)]
struct Records {
    reset: bool,
    dirty: BTreeSet<u128>,
}

#[derive(Default)]
struct Reads {
    characters: Vec<u32>,
    tokens: Vec<u32>,
}

fn relink(index: &mut HashMap<u32, BTreeSet<u32>>, slot: u32, old: &[u32], new: &[u32]) {
    for key in old {
        if let Some(slots) = index.get_mut(key) {
            slots.remove(&slot);
            if slots.is_empty() {
                index.remove(key);
            }
        }
    }
    for &key in new {
        index.entry(key).or_default().insert(slot);
    }
}

fn read_character_token(aux: &Aux<'_>, character: u32) -> Option<u32> {
    let (chars, fields) = aux.characters;
    if !chars.complete() {
        return None;
    }
    let row = chars.find(u128::from(character))?;
    chars.number(fields[1], row).and_then(|v| u32::try_from(v).ok()).filter(|&v| v != 0)
}

fn unreadable(_: CodecError) -> String {
    "Ideas could not be read from the recording".to_owned()
}

pub struct IdeaTable {
    mode: Mode,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    scripted: Arc<Scripted>,
    show_hidden: bool,
    shown_names: Shown<NameRowKey>,
    shown_held: Shown<(u32, u32)>,
    book: Book,
    appearance_fields: [usize; 3],
    character_fields: [usize; 2],
    lexical_field: usize,
    aux_ready: [Option<String>; 3],
    canonical: HashMap<u32, Look>,
    tokens: HashMap<u32, String>,
    shared: BTreeSet<u32>,
    newly_shared: BTreeSet<u32>,
    overrides: BTreeSet<NameRowKey>,
    written: BTreeSet<NameRowKey>,
    named: BTreeSet<u32>,
    tagged: HashMap<u32, String>,
    by_tag: HashMap<String, BTreeSet<u32>>,
    since: BTreeMap<u32, BTreeMap<String, Holdings>>,
    opening: bool,
    refused: Option<widget_data::missing::Missing>,
    seen: u64,
    rows: BTreeMap<u32, BTreeSet<u32>>,
    reads: HashMap<u32, Reads>,
    by_character: HashMap<u32, BTreeSet<u32>>,
    by_token: HashMap<u32, BTreeSet<u32>>,
    members: HashMap<u32, Vec<u32>>,
    unplaced: BTreeSet<u32>,
    records: Records,
    rebuilding: bool,
    keyed: Keyed,
}

fn columns(descriptor: &Descriptor) -> Vec<Column> {
    descriptor
        .columns
        .iter()
        .map(|c| match c.kind {
            CellKind::Value => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

fn country_ctx(appearance: &In<'_>, fields: [usize; 3], id: u32, slot: u32, tag: &str) -> CountryCtx {
    let app = if !appearance.complete() {
        Err(appearance.refusal().to_string())
    } else if let Some(row) = appearance.find(u128::from(id)) {
        let cosmetic = utf8_nonempty(appearance.text(fields[0], row)).ok().flatten().unwrap_or_default().to_owned();
        let name_tag = utf8_nonempty(appearance.text(fields[1], row)).ok().flatten().unwrap_or_default().to_owned();
        let original = appearance
            .opaque::<Option<Vec<u8>>>(fields[2], row)
            .and_then(Result::ok)
            .flatten()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| tag.to_owned());
        Ok((cosmetic, name_tag, original))
    } else {
        Ok((String::new(), String::new(), tag.to_owned()))
    };
    CountryCtx { slot, tag: tag.to_owned(), appearance: app }
}

fn held_tag(holders: &fold::Holders, id: u32) -> Option<(u32, String)> {
    let holding = holders.holding();
    let slot = holding.slots_of_id(id).find(|&slot| holding.held(slot))?;
    let tag = holders.country(slot)?.key.as_str().split('#').next().filter(|tag| !tag.is_empty())?;
    Some((slot, tag.to_owned()))
}

fn shared_look() -> Look {
    let why = || TextValue::NotRecorded(reason(SHARED_KEY));
    Look { name: why(), kind: why(), category: why(), slot: why(), art: None, category_key: why(), slot_key: why(), description: None, scripted: false }
}

const SHARED_ROW: u8 = 0;
const LOOK_ROW: u8 = 1;
const NONE: u8 = 0;
const APPEARANCE_READ: u8 = 0;
const APPEARANCE_UNREAD: u8 = 1;

fn text_key(text: Option<&str>) -> NameKey {
    text.map_or(NameKey::Code(NONE), |text| NameKey::Recorded(Arc::from(text)))
}

fn look_key(token: &str, seat: Option<&str>, read: &AuxRead, country: Option<&CountryCtx>, shared: bool, hour: Option<i32>) -> NameKey {
    let seat = seat.map_or(NameKey::Code(NONE), |slot| {
        NameKey::List(vec![
            NameKey::Spelling(Arc::from(slot)),
            text_key(read.saved.as_deref()),
            text_key(read.literal.as_deref()),
            text_key(read.chars_refusal.as_deref()),
            text_key(read.tokens_refusal.as_deref()),
        ])
    });
    let country = country.map_or(NameKey::Code(NONE), |ctx| {
        let appearance = match &ctx.appearance {
            Ok((cosmetic, name_tag, original)) => NameKey::List(vec![
                NameKey::Code(APPEARANCE_READ),
                NameKey::Recorded(Arc::from(cosmetic.as_str())),
                NameKey::Recorded(Arc::from(name_tag.as_str())),
                NameKey::Recorded(Arc::from(original.as_str())),
            ]),
            Err(why) => NameKey::List(vec![NameKey::Code(APPEARANCE_UNREAD), NameKey::Recorded(Arc::from(why.as_str()))]),
        };
        NameKey::List(vec![NameKey::Id(u64::from(ctx.slot)), NameKey::Recorded(Arc::from(ctx.tag.as_str())), appearance])
    });
    let hour = hour.map_or(NameKey::Code(NONE), NameKey::Hour);
    NameKey::List(vec![NameKey::Code(LOOK_ROW), NameKey::Spelling(Arc::from(token)), seat, country, NameKey::Code(u8::from(shared)), hour])
}

fn noted_hour(key: &NameKey) -> Option<i32> {
    match key.list() {
        [NameKey::Code(LOOK_ROW), .., NameKey::Hour(hour)] => Some(*hour),
        _ => None,
    }
}

fn kept_text(key: &NameKey) -> Option<Option<String>> {
    match key {
        NameKey::Code(NONE) => Some(None),
        NameKey::Recorded(text) => Some(Some(text.to_string())),
        _ => None,
    }
}

fn keyed_look(facts: &Facts, key: &NameKey, asked: i32) -> Option<(TextValue, Look)> {
    match key.list() {
        [NameKey::Code(SHARED_ROW)] => Some((TextValue::NotRecorded(reason(SHARED_KEY)), shared_look())),
        [NameKey::Code(LOOK_ROW), NameKey::Spelling(token), seat, country, NameKey::Code(shared), noted @ ..] => {
            let hour = match noted {
                [] | [NameKey::Code(NONE)] => asked,
                [NameKey::Hour(hour)] => *hour,
                _ => return None,
            };
            let (seat, read) = match seat {
                NameKey::Code(NONE) => (None, AuxRead::default()),
                NameKey::List(parts) => match parts.as_slice() {
                    [NameKey::Spelling(slot), saved, literal, chars, tokens] => (
                        Some(slot.as_ref()),
                        AuxRead { saved: kept_text(saved)?, literal: kept_text(literal)?, chars_refusal: kept_text(chars)?, tokens_refusal: kept_text(tokens)? },
                    ),
                    _ => return None,
                },
                _ => return None,
            };
            let country = match country {
                NameKey::Code(NONE) => None,
                NameKey::List(parts) => match parts.as_slice() {
                    [NameKey::Id(slot), NameKey::Recorded(tag), appearance] => {
                        let appearance = match appearance.list() {
                            [NameKey::Code(APPEARANCE_READ), NameKey::Recorded(cosmetic), NameKey::Recorded(name_tag), NameKey::Recorded(original)] => {
                                Ok((cosmetic.to_string(), name_tag.to_string(), original.to_string()))
                            }
                            [NameKey::Code(APPEARANCE_UNREAD), NameKey::Recorded(why)] => Err(why.to_string()),
                            _ => return None,
                        };
                        Some(CountryCtx { slot: u32::try_from(*slot).ok()?, tag: tag.to_string(), appearance })
                    }
                    _ => return None,
                },
                _ => return None,
            };
            let naming = Naming { names: &facts.names, definitions: &facts.definitions, scripted: &facts.scripted, hour };
            let look = look_of(naming, token, seat, &read, country.as_ref());
            let name = if *shared != 0 { TextValue::NotRecorded(reason(SHARED_KEY)) } else { look.name.clone() };
            Some((name, look))
        }
        _ => None,
    }
}

fn category_hidden(definitions: &Definitions, token: &str, seat: Option<&str>) -> bool {
    let slot = match seat {
        Some(seat) => Some(seat.to_owned()),
        None => definitions.idea(token).ok().flatten().map(|idea| idea.slot),
    };
    slot.is_some_and(|slot| matches!(definitions.idea_category_info(&slot), Ok(Some(category)) if category.hidden))
}

pub fn hidden(facts: &Facts, key: &NameKey) -> bool {
    let [NameKey::Code(LOOK_ROW), NameKey::Spelling(token), seat, ..] = key.list() else { return false };
    let seat = match seat {
        NameKey::List(parts) => match parts.first() {
            Some(NameKey::Spelling(slot)) => Some(slot.as_ref()),
            _ => return false,
        },
        _ => None,
    };
    category_hidden(&facts.definitions, token, seat)
}

pub const ACTIVE_IDEAS_STATIC_CACHE: &str = "politics.active-ideas.static";

pub fn resolve_active_idea(facts: &Facts, key: &NameKey, asked: i32) -> Option<(Vec<Cell>, bool)> {
    let (name, look) = keyed_look(facts, key, asked)?;
    let cells = vec![
        Cell::Text(name),
        look.art.map_or(Cell::Empty, Cell::Art),
        Cell::Text(look.category),
        Cell::Text(look.slot),
        look.description.map_or(Cell::Empty, Cell::Text),
    ];
    Some((cells, look.scripted))
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, asked: i32) -> Option<Named> {
    let key = key?;
    if let Some(cached) = facts.resolved.cells(ACTIVE_IDEAS_STATIC_CACHE, key, || {
        let (cells, scripted) = resolve_active_idea(facts, key, asked)?;
        (!scripted).then_some(cells)
    }) {
        return Some(Named::Cells(cached.to_vec()));
    }
    let (cells, _) = resolve_active_idea(facts, key, asked)?;
    Some(Named::Cells(cells))
}

fn name_cells(name: TextValue, look: &Look) -> Vec<Cell> {
    vec![
        Cell::Text(name),
        Cell::Text(look.kind.clone()),
        Cell::Text(look.category.clone()),
        Cell::Text(look.slot.clone()),
        look.art.clone().map_or(Cell::Empty, Cell::Art),
        Cell::Text(look.category_key.clone()),
        Cell::Text(look.slot_key.clone()),
        look.description.clone().map_or(Cell::Empty, Cell::Text),
    ]
}

impl IdeaTable {
    fn unseen() -> [Option<String>; 3] {
        std::array::from_fn(|_| Some(String::new()))
    }

    fn new(mode: Mode, facts: &Facts) -> Self {
        Self {
            mode,
            names: Arc::clone(&facts.names),
            definitions: Arc::clone(&facts.definitions),
            scripted: Arc::clone(&facts.scripted),
            show_hidden: facts.show_hidden,
            shown_names: Shown::compact(columns(&NAMES)),
            shown_held: Shown::compact(columns(&ACTIVE)),
            book: Book::new(),
            appearance_fields: APPEARANCE_FIELDS.map(|f| fold::column(TableId::CountryAppearance, f)),
            character_fields: CHARACTER_FIELDS.map(|f| fold::column(TableId::Characters, f)),
            lexical_field: fold::column(TableId::LexicalTokens, LEXICAL_FIELDS[0]),
            aux_ready: Self::unseen(),
            canonical: HashMap::new(),
            tokens: HashMap::new(),
            shared: BTreeSet::new(),
            newly_shared: BTreeSet::new(),
            overrides: BTreeSet::new(),
            written: BTreeSet::new(),
            named: BTreeSet::new(),
            tagged: HashMap::new(),
            by_tag: HashMap::new(),
            since: BTreeMap::new(),
            opening: true,
            refused: None,
            seen: u64::MAX,
            rows: BTreeMap::new(),
            reads: HashMap::new(),
            by_character: HashMap::new(),
            by_token: HashMap::new(),
            members: HashMap::new(),
            unplaced: BTreeSet::new(),
            records: Records { reset: true, dirty: BTreeSet::new() },
            rebuilding: false,
            keyed: Keyed::default(),
        }
    }

    fn reset(&mut self) {
        let mode = self.mode;
        if mode == Mode::Held {
            self.tokens.clear();
            self.shared.clear();
            self.overrides.clear();
            self.keyed.retain(|_| false);
        }
        self.shown_held.clear();
        self.shown_held.refuse(None);
        self.book.forget();
        self.aux_ready = Self::unseen();
        self.newly_shared.clear();
        self.written.clear();
        self.named.clear();
        self.tagged.clear();
        self.by_tag.clear();
        self.since.clear();
        self.opening = true;
        self.refused = None;
        self.seen = u64::MAX;
        self.rows.clear();
        self.reads.clear();
        self.by_character.clear();
        self.by_token.clear();
        self.members.clear();
        self.unplaced.clear();
        self.records = Records { reset: true, dirty: BTreeSet::new() };
        self.mode = mode;
    }

    fn rejoin(&mut self) {
        if self.mode != Mode::Held {
            self.reset();
            return;
        }
        let since = std::mem::take(&mut self.since);
        let opening = self.opening;
        let tokens = std::mem::take(&mut self.tokens);
        let shared = std::mem::take(&mut self.shared);
        let keyed = std::mem::take(&mut self.keyed);
        self.reset();
        (self.since, self.opening, self.tokens, self.shared, self.keyed) = (since, opening, tokens, shared, keyed);
    }

    fn naming(&self, hour: i32) -> Naming<'_> {
        Naming { names: &self.names, definitions: &self.definitions, scripted: &self.scripted, hour }
    }

    fn noted(&mut self, row: &RowKey, key_at: impl Fn(Option<i32>) -> NameKey, hour: i32) -> i32 {
        if let Some(held) = self.keyed.get(row).as_ref().and_then(noted_hour)
            && self.keyed.matches(row, &key_at(Some(held)))
        {
            return held;
        }
        self.keyed.set(row, key_at(Some(hour)));
        hour
    }

    fn name_canonical(&mut self, token: &str, holders: &fold::Holders, appearance: &In<'_>, aux: &Aux<'_>, hour: i32) {
        let idea = idea_of(token);
        if !self.named.insert(idea) {
            return;
        }
        let row = RowKey::new(format!("#{idea}"));
        if self.shared.contains(&idea) {
            let cells = name_cells(TextValue::NotRecorded(reason(SHARED_KEY)), &shared_look());
            self.keyed.set(&row, NameKey::List(vec![NameKey::Code(SHARED_ROW)]));
            self.shown_names.set(NameRowKey::Canonical(idea), row, cells);
            return;
        }
        let Some((id, seat)) = self.book.first_holder(token) else { return };
        let ctx = held_tag(holders, id).map(|(slot, tag)| country_ctx(appearance, self.appearance_fields, id, slot, &tag));
        let seat = seat.map(|seat| (seat.character, seat.slot.to_owned()));
        let seat = seat.as_ref().map(|(character, slot)| Seat { character: *character, slot: slot.as_str() });
        let read = aux_read(seat, Some(aux));
        let slot = seat.map(|seat| seat.slot);
        let at = self.noted(&row, |noted| look_key(token, slot, &read, ctx.as_ref(), false, noted), hour);
        let look = look_of(self.naming(at), token, slot, &read, ctx.as_ref());
        self.shown_names.set(NameRowKey::Canonical(idea), row, name_cells(look.name.clone(), &look));
        self.canonical.insert(idea, look);
    }

    fn name_of(&self, idea: u32, look: &Look) -> TextValue {
        if self.shared.contains(&idea) { TextValue::NotRecorded(reason(SHARED_KEY)) } else { look.name.clone() }
    }

    fn note(&mut self, token: &str, seat: Option<Seat<'_>>, ctx: Option<&CountryCtx>, at: (&fold::Holders, &In<'_>, &Aux<'_>, i32)) {
        let (holders, appearance, aux, hour) = at;
        let idea = idea_of(token);
        let first = match self.tokens.get(&idea) {
            None => true,
            Some(held) if held != token => {
                let lower = token < held.as_str();
                if self.shared.insert(idea) {
                    self.newly_shared.insert(idea);
                    self.records.dirty.insert(token_key(idea));
                }
                if lower {
                    self.tokens.insert(idea, token.to_owned());
                    self.records.dirty.insert(token_key(idea));
                }
                false
            }
            Some(_) => false,
        };
        if first {
            self.tokens.insert(idea, token.to_owned());
            self.records.dirty.insert(token_key(idea));
        }
        self.name_canonical(token, holders, appearance, aux, hour);
        if let Some(ctx) = ctx {
            let char_id = seat.and_then(|s| s.character);
            let (tag, hash) = tag_key(&ctx.tag);
            let key = NameRowKey::Country { tag, hash, idea, character: char_id };
            if !self.written.insert(key) {
                return;
            }
            let read = aux_read(seat, Some(aux));
            let slot = seat.map(|seat| seat.slot);
            let specific = look_of(self.naming(hour), token, slot, &read, Some(ctx));
            if char_id.is_some() || specific.scripted || self.canonical.get(&idea) != Some(&specific) || self.overrides.contains(&key) {
                let row_key = match char_id {
                    None => RowKey::new(format!("{}/{idea}", ctx.tag)),
                    Some(cid) => RowKey::new(format!("{}/{idea}@{cid}", ctx.tag)),
                };
                let shared = self.shared.contains(&idea);
                let at = self.noted(&row_key, |noted| look_key(token, slot, &read, Some(ctx), shared, noted), hour);
                let specific = if at == hour { specific } else { look_of(self.naming(at), token, slot, &read, Some(ctx)) };
                let cells = name_cells(self.name_of(idea, &specific), &specific);
                self.shown_names.set(key, row_key, cells);
                self.overrides.insert(key);
            }
        }
    }

    fn retag(&mut self, id: u32, tag: Option<&str>) {
        let old = match tag {
            Some(tag) => self.tagged.insert(id, tag.to_owned()),
            None => self.tagged.remove(&id),
        };
        if old.as_deref() == tag {
            return;
        }
        if let Some(old) = old
            && let Some(ids) = self.by_tag.get_mut(&old)
        {
            ids.remove(&id);
            if ids.is_empty() {
                self.by_tag.remove(&old);
            }
        }
        if let Some(tag) = tag {
            self.by_tag.entry(tag.to_owned()).or_default().insert(id);
        }
    }

    fn name_country(&mut self, id: u32, holders: &fold::Holders, appearance: &In<'_>, aux: &Aux<'_>, hour: i32) {
        let ctx = held_tag(holders, id).map(|(slot, tag)| country_ctx(appearance, self.appearance_fields, id, slot, &tag));
        self.retag(id, ctx.as_ref().map(|ctx| ctx.tag.as_str()));
        let held: Vec<(String, Option<(Option<u32>, String)>)> = self.book.held(id).into_iter().map(|(t, s)| (t.to_owned(), s.map(|seat| (seat.character, seat.slot.to_owned())))).collect();
        let characters: Vec<u32> = self.book.characters(id).collect();
        let tokens = characters.iter().filter_map(|&character| read_character_token(aux, character)).collect();
        self.read(id, Reads { characters, tokens });
        for (token, seat) in held {
            let seat_ref = seat.as_ref().map(|(character, slot)| Seat { character: *character, slot: slot.as_str() });
            self.note(&token, seat_ref, ctx.as_ref(), (holders, appearance, aux, hour));
        }
    }

    fn note_country_tokens(&mut self, id: u32, tokens: &BTreeSet<String>, holders: &fold::Holders, appearance: &In<'_>, aux: &Aux<'_>, hour: i32) {
        let ctx = held_tag(holders, id).map(|(slot, tag)| country_ctx(appearance, self.appearance_fields, id, slot, &tag));
        let held: Vec<(String, Option<(Option<u32>, String)>)> = self
            .book
            .held(id)
            .into_iter()
            .filter(|(t, _)| tokens.contains(*t))
            .map(|(t, s)| (t.to_owned(), s.map(|seat| (seat.character, seat.slot.to_owned()))))
            .collect();
        for (token, seat) in held {
            let seat_ref = seat.as_ref().map(|(character, slot)| Seat { character: *character, slot: slot.as_str() });
            self.note(&token, seat_ref, ctx.as_ref(), (holders, appearance, aux, hour));
        }
    }

    fn note_country_ideas(&mut self, id: u32, ideas: &BTreeSet<u32>, holders: &fold::Holders, appearance: &In<'_>, aux: &Aux<'_>, hour: i32) {
        let ctx = held_tag(holders, id).map(|(slot, tag)| country_ctx(appearance, self.appearance_fields, id, slot, &tag));
        let held: Vec<(String, Option<(Option<u32>, String)>)> = self
            .book
            .held(id)
            .into_iter()
            .filter(|(t, _)| ideas.contains(&idea_of(t)))
            .map(|(t, s)| (t.to_owned(), s.map(|seat| (seat.character, seat.slot.to_owned()))))
            .collect();
        for (token, seat) in held {
            let seat_ref = seat.as_ref().map(|(character, slot)| Seat { character: *character, slot: slot.as_str() });
            self.note(&token, seat_ref, ctx.as_ref(), (holders, appearance, aux, hour));
        }
    }

    fn names_hour(&mut self, holders: &fold::Holders, appearance: &In<'_>, aux: &Aux<'_>, changed: &Changed, all: bool, reread: BTreeSet<u32>, hour: i32) {
        let mut countries: BTreeSet<u32> = if all { self.book.countries() } else { changed.countries.clone() };
        if all {
            self.tagged.clear();
            self.by_tag.clear();
            self.reads.clear();
            self.by_character.clear();
            self.by_token.clear();
        } else {
            countries.extend(reread);
            let tags: BTreeSet<String> = countries.iter().filter_map(|&id| held_tag(holders, id)).map(|(_, tag)| tag).collect();
            for tag in tags {
                countries.extend(self.by_tag.get(&tag).into_iter().flatten().copied());
            }
        }
        self.written.clear();
        self.named.clear();
        let moved_tokens: Vec<String> = if all { Vec::new() } else { self.book.moved.iter().cloned().collect() };
        let prev_canon: Vec<Option<Look>> = moved_tokens.iter().map(|tok| self.canonical.get(&idea_of(tok)).cloned()).collect();
        for id in &countries {
            self.name_country(*id, holders, appearance, aux, hour);
        }
        if !moved_tokens.is_empty() {
            let mut recanon_tokens: BTreeSet<String> = BTreeSet::new();
            for (tok, prev) in moved_tokens.into_iter().zip(prev_canon) {
                self.name_canonical(&tok, holders, appearance, aux, hour);
                let now = self.canonical.get(&idea_of(&tok));
                if now != prev.as_ref() {
                    recanon_tokens.insert(tok);
                }
            }
            if !recanon_tokens.is_empty() {
                let mut affected: BTreeSet<u32> = BTreeSet::new();
                for tok in &recanon_tokens {
                    affected.extend(self.book.holders(tok));
                }
                let tags: BTreeSet<String> = affected.iter().filter_map(|&id| held_tag(holders, id)).map(|(_, tag)| tag).collect();
                for tag in tags {
                    affected.extend(self.by_tag.get(&tag).into_iter().flatten().copied());
                }
                for id in affected {
                    if !countries.contains(&id) {
                        self.note_country_tokens(id, &recanon_tokens, holders, appearance, aux, hour);
                    }
                }
            }
        }
        loop {
            let shared = std::mem::take(&mut self.newly_shared);
            if shared.is_empty() {
                break;
            }
            self.written.retain(|key| !shared.contains(&key.idea()));
            self.named.retain(|idea| !shared.contains(idea));
            for id in self.book.holding_ideas(&shared) {
                self.note_country_ideas(id, &shared, holders, appearance, aux, hour);
            }
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        if self.mode == Mode::Names {
            return;
        }
        if self.refused.as_ref() == Some(why) {
            return;
        }
        self.shown_held.clear();
        self.rows.clear();
        self.shown_held.populate(Population::default());
        self.shown_held.refuse(Some(widget_data::missing::Missing::from(why)));
        self.opening = true;
        self.refused = Some(why.clone());
        self.records.dirty.insert(HEADER);
    }

    fn held_rows(&mut self, holders: &fold::Holders, slots: BTreeSet<u32>, hour: i32, appearance: &In<'_>, aux: &Aux<'_>) {
        let holding = holders.holding();
        for slot in slots {
            let mut next: BTreeSet<u32> = BTreeSet::new();
            let mut reads = Reads::default();
            if let Some(country) = holders.country(slot).filter(|_| holding.held(slot)).cloned() {
                let tag = country.key.as_str().split('#').next().unwrap_or("");
                let ids: Vec<u32> = holding.ids_of_slot(slot).collect();
                for id in ids {
                    let ctx = country_ctx(appearance, self.appearance_fields, id, slot, tag);
                    let held: Vec<(String, Option<(Option<u32>, String)>)> = self
                        .book
                        .held(id)
                        .into_iter()
                        .map(|(t, s)| (t.to_owned(), s.map(|seat| (seat.character, seat.slot.to_owned()))))
                        .collect();
                    for (token, seat) in held {
                        if let Some((Some(character), _)) = &seat {
                            reads.characters.push(*character);
                            reads.tokens.extend(read_character_token(aux, *character));
                        }
                        let idea = idea_of(&token);
                        let seat_ref = seat.as_ref().map(|(character, slot)| Seat { character: *character, slot: slot.as_str() });
                        let read = aux_read(seat_ref, Some(aux));
                        if !self.show_hidden && category_hidden(&self.definitions, &token, seat_ref.map(|seat| seat.slot)) {
                            continue;
                        }
                        let look = look_of(self.naming(hour), &token, seat_ref.map(|seat| seat.slot), &read, Some(&ctx));
                        let name_key = look_key(&token, seat_ref.map(|seat| seat.slot), &read, Some(&ctx), self.shared.contains(&idea), None);
                        let opening = self.opening;
                        let records = &mut self.records;
                        let held_since = *self.since.entry(id).or_default().entry(token).or_insert_with(|| {
                            records.dirty.insert(since_key(id, idea));
                            Holdings { since: hour, before: opening }
                        });
                        let cells = vec![
                            Cell::Text(self.name_of(idea, &look)),
                            Cell::Text(look.kind),
                            Cell::Text(look.category),
                            Cell::Text(look.slot),
                            Cell::Value(Value::known(Fixed::from(i64::from(held_since.since)))),
                            Cell::Value(Value::known(Fixed::from(i64::from(held_since.before)))),
                            look.art.map_or(Cell::Empty, Cell::Art),
                            Cell::Text(look.category_key),
                            Cell::Text(look.slot_key),
                            look.description.map_or(Cell::Empty, Cell::Text),
                        ];
                        next.insert(idea);
                        let row = RowKey::new(format!("{}/{idea}", country.key.as_str()));
                        self.keyed.set(&row, name_key);
                        self.shown_held.set((slot, idea), row, cells);
                    }
                }
            }
            for &gone in self.rows.get(&slot).map(|before| before.difference(&next).copied().collect::<Vec<_>>()).unwrap_or_default().iter() {
                self.shown_held.remove((slot, gone));
            }
            if next.is_empty() {
                self.rows.remove(&slot);
            } else {
                self.rows.insert(slot, next);
            }
            self.read(slot, reads);
        }
    }

    fn read(&mut self, slot: u32, mut reads: Reads) {
        reads.characters.sort_unstable();
        reads.characters.dedup();
        reads.tokens.sort_unstable();
        reads.tokens.dedup();
        let old = self.reads.remove(&slot).unwrap_or_default();
        relink(&mut self.by_character, slot, &old.characters, &reads.characters);
        relink(&mut self.by_token, slot, &old.tokens, &reads.tokens);
        if !reads.characters.is_empty() || !reads.tokens.is_empty() {
            self.reads.insert(slot, reads);
        }
    }

    fn drop_ended(&mut self, ids: Vec<u32>) {
        for id in ids {
            let Some(tokens) = self.since.get_mut(&id) else { continue };
            let held = self.book.held(id);
            let records = &mut self.records;
            tokens.retain(|token, _| {
                let kept = held.contains_key(token.as_str());
                if !kept {
                    records.dirty.insert(since_key(id, idea_of(token)));
                }
                kept
            });
            if tokens.is_empty() {
                self.since.remove(&id);
            }
        }
    }

    fn placed(&mut self, holding: &Holding, id: u32) {
        if self.book.has(id) && holding.slots_of_id(id).all(|slot| !holding.held(slot)) {
            self.unplaced.insert(id);
        } else {
            self.unplaced.remove(&id);
        }
    }

    fn held_hour(&mut self, at: &Hour<'_>, changed: &Changed, whole: bool, reread: BTreeSet<u32>) {
        let holders = at.holders();
        let holding = holders.holding();
        let (appearance, characters, tokens) = (at.input(APPEARANCE_IN), at.input(CHARACTERS_IN), at.input(LEXICAL_IN));
        let aux = Aux { characters: (&characters, self.character_fields), tokens: (&tokens, self.lexical_field) };
        let mut slots: BTreeSet<u32> = holders.changed().clone();
        if whole {
            self.drop_ended(self.since.keys().copied().collect());
            let countries = self.book.countries();
            slots.extend(countries.iter().flat_map(|&id| holding.slots_of_id(id).collect::<Vec<_>>()));
            slots.extend(holding.slots());
            slots.extend(self.rows.keys().copied());
            self.reads.clear();
            self.by_character.clear();
            self.by_token.clear();
            self.members = holding.slots().map(|slot| (slot, holding.ids_of_slot(slot).collect())).collect();
            self.unplaced.clear();
            for id in countries {
                self.placed(holding, id);
            }
        } else {
            self.drop_ended(changed.countries.iter().copied().collect());
            slots.extend(changed.countries.iter().flat_map(|&id| holding.slots_of_id(id).collect::<Vec<_>>()));
            slots.extend(reread);
            let mut ids: BTreeSet<u32> = changed.countries.clone();
            for &slot in holders.changed() {
                let now: Vec<u32> = holding.ids_of_slot(slot).collect();
                ids.extend(self.members.remove(&slot).unwrap_or_default());
                ids.extend(now.iter().copied());
                if !now.is_empty() {
                    self.members.insert(slot, now);
                }
            }
            for id in ids {
                self.placed(holding, id);
            }
        }
        self.held_rows(holders, slots, at.hour, &appearance, &aux);
        let unplaced = u32::try_from(self.unplaced.len()).unwrap_or(u32::MAX);
        let refused = holding.unresolved().map(|why| reason(&why)).or_else(|| (unplaced > 0).then(|| reason("Some countries' ideas could not be placed on a country at this hour")));
        self.shown_held.populate(Population { refused, unplaced, breakdown: None });
        if self.opening {
            self.opening = false;
            self.records.dirty.insert(HEADER);
        }
    }

    fn header(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.bool(self.opening);
        dataset::put_missing(&mut w, self.refused.as_ref());
        w.bytes
    }

    fn token_bytes(&self, idea: u32) -> Option<Vec<u8>> {
        let token = self.tokens.get(&idea)?;
        let mut w = Writer::default();
        w.str(token);
        w.bool(self.shared.contains(&idea));
        Some(w.bytes)
    }

    fn record(&self, key: u128) -> Option<Vec<u8>> {
        match key & (0xff << 120) {
            HEADER => Some(self.header()),
            SINCE_RECORD => self.since_bytes((key >> 32) as u32, key as u32),
            TOKEN_RECORD => self.token_bytes(key as u32),
            _ => None,
        }
    }

    fn since_bytes(&self, id: u32, idea: u32) -> Option<Vec<u8>> {
        let held: Vec<(&String, &Holdings)> = self.since.get(&id)?.iter().filter(|(token, _)| idea_of(token) == idea).collect();
        if held.is_empty() {
            return None;
        }
        let mut w = Writer::default();
        w.list(&held, |w, (token, holdings)| {
            w.str(token);
            w.i64(i64::from(holdings.since));
            w.bool(holdings.before);
        });
        Some(w.bytes)
    }

    fn load(&mut self, key: u128, bytes: &[u8]) -> Result<(), CodecError> {
        let mut r = Reader::new(bytes);
        match key & (0xff << 120) {
            HEADER => {
                let opening = r.bool()?;
                if let Some(why) = dataset::take_missing(&mut r)? {
                    self.refuse(why);
                }
                self.opening = opening;
            }
            TOKEN_RECORD => {
                let idea = key as u32;
                self.tokens.insert(idea, r.str()?.to_string());
                if r.bool()? {
                    self.shared.insert(idea);
                }
            }
            SINCE_RECORD => {
                let id = (key >> 32) as u32;
                let held = r.list(|r| {
                    let token = r.str()?.to_string();
                    let since = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
                    Ok((token, Holdings { since, before: r.bool()? }))
                })?;
                self.since.entry(id).or_default().extend(held);
            }
            _ => return Err(CodecError::BadTag((key >> 120) as u8)),
        }
        if r.is_done() { Ok(()) } else { Err(CodecError::BadNumber) }
    }
}

impl Fold for IdeaTable {
    fn hour(&mut self, at: &Hour<'_>) {
        let rebuilding = std::mem::take(&mut self.rebuilding);
        let saved_opening = self.opening;
        if rebuilding {
            self.refused = None;
        }
        if at.fresh {
            self.rejoin();
        }
        let holders = at.holders();
        let holding = holders.holding();
        if let Some(why) = holding.refused() {
            self.book.stale = true;
            self.refuse(why.to_owned());
            if rebuilding {
                self.opening = saved_opening;
                self.records = Records::default();
            }
            return;
        }
        let (ideas, advisors) = (at.input(IDEAS_IN), at.input(ADVISORS_IN));
        if let Some(why) = Book::refusal(&ideas, &advisors) {
            self.book.stale = true;
            self.refuse(why);
            if rebuilding {
                self.opening = saved_opening;
                self.records = Records::default();
            }
            return;
        }
        let mut changed = self.book.read(&ideas, &advisors);
        let appearance = at.input(APPEARANCE_IN);
        let characters = at.input(CHARACTERS_IN);
        let tokens = at.input(LEXICAL_IN);
        let aux_now = [&appearance, &characters, &tokens].map(|table| (!table.complete()).then(|| table.refusal().to_string()));
        if appearance.whole || aux_now[0] != self.aux_ready[0] {
            changed.all = true;
        } else {
            for &(_, key) in appearance.deleted() {
                changed.countries.insert(key as u32);
            }
            for (_, key) in appearance.touched() {
                changed.countries.insert(key as u32);
            }
        }
        let character_keys: Vec<u32> = characters.touched().into_iter().map(|(_, key)| key as u32).chain(characters.deleted().iter().map(|&(_, key)| key as u32)).collect();
        let token_keys: Vec<u32> = tokens.touched().into_iter().map(|(_, key)| key as u32).chain(tokens.deleted().iter().map(|&(_, key)| key as u32)).collect();
        let characters_moved = characters.whole || aux_now[1] != self.aux_ready[1];
        let tokens_moved = tokens.whole || aux_now[2] != self.aux_ready[2];
        let mut reread: BTreeSet<u32> = BTreeSet::new();
        changed.all |= characters_moved || tokens_moved;
        for character in &character_keys {
            reread.extend(self.by_character.get(character).into_iter().flatten().copied());
        }
        for token in &token_keys {
            reread.extend(self.by_token.get(token).into_iter().flatten().copied());
        }
        self.aux_ready = aux_now;
        let was_refused = self.refused.take().is_some();
        if was_refused && self.mode == Mode::Held {
            self.shown_held.refuse(None);
            self.records.dirty.insert(HEADER);
        }
        let holders_changed = holding.version() != self.seen || holders.renamed() || holders.whole();
        self.seen = holding.version();
        if !rebuilding && !changed.any() && !holders_changed && !was_refused && reread.is_empty() {
            return;
        }
        match self.mode {
            Mode::Names => {
                let aux = Aux { characters: (&characters, self.character_fields), tokens: (&tokens, self.lexical_field) };
                self.names_hour(holders, &appearance, &aux, &changed, changed.all || holders_changed, reread, at.hour);
            }
            Mode::Held => {
                let whole = rebuilding || changed.all || was_refused || holders.renamed() || holders.whole();
                self.held_hour(at, &changed, whole, reread);
                if rebuilding {
                    self.opening = saved_opening;
                    self.records = Records::default();
                }
            }
        }
    }

    fn gap(&mut self, why: &str) {
        self.reset();
        if self.mode == Mode::Held {
            self.refuse(why.to_owned());
        }
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.keyed.settle();
        match self.mode {
            Mode::Names => self.shown_names.take(out),
            Mode::Held => self.shown_held.take(out),
        }
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.keyed.settle();
        match self.mode {
            Mode::Names => self.shown_names.take_changed(out),
            Mode::Held => self.shown_held.take_changed(out),
        }
    }

    fn settle(&mut self) -> bool {
        self.keyed.settle();
        match self.mode {
            Mode::Names => self.shown_names.settle(),
            Mode::Held => self.shown_held.settle(),
        }
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        match self.mode {
            Mode::Names => self.shown_names.take_day(out),
            Mode::Held => self.shown_held.take_day(out),
        }
    }

    fn settle_day(&mut self) {
        match self.mode {
            Mode::Names => self.shown_names.settle_day(),
            Mode::Held => self.shown_held.settle_day(),
        }
    }

    fn fault(&self) -> Option<&str> {
        match self.mode {
            Mode::Names => self.shown_names.fault(),
            Mode::Held => self.shown_held.fault(),
        }
    }

    fn shown(&self) -> &State {
        match self.mode {
            Mode::Names => self.shown_names.shown(),
            Mode::Held => self.shown_held.shown(),
        }
    }

    fn shown_view(&self) -> dataset::ShownView<'_> {
        match self.mode {
            Mode::Names => self.shown_names.view(),
            Mode::Held => self.shown_held.view(),
        }
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        let shown = match self.mode {
            Mode::Names => self.shown_names.export(handover::SHOWN, out),
            Mode::Held => self.shown_held.export(handover::SHOWN, out),
        };
        if !shown {
            return false;
        }
        out(HEADER, &self.header());
        let ideas: BTreeSet<u32> = self.tokens.keys().copied().collect();
        for idea in ideas {
            if let Some(bytes) = self.token_bytes(idea) {
                out(token_key(idea), &bytes);
            }
        }
        for (&id, tokens) in &self.since {
            let ideas: BTreeSet<u32> = tokens.keys().map(|token| idea_of(token)).collect();
            for idea in ideas {
                if let Some(bytes) = self.since_bytes(id, idea) {
                    out(since_key(id, idea), &bytes);
                }
            }
        }
        self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SHOWN, handover::OWN, handover::OWN + 1, handover::OWN + 2, handover::KEYS])?;
        match self.mode {
            Mode::Names => {
                self.shown_names.import(handover::SHOWN, records)?;
                let ids: Vec<NameRowKey> = self.shown_names.ids().collect();
                self.overrides.extend(ids.into_iter().filter(|id| matches!(id, NameRowKey::Country { .. })));
            }
            Mode::Held => {
                self.shown_held.import(handover::SHOWN, records)?;
                let ids: Vec<(u32, u32)> = self.shown_held.ids().collect();
                for (slot, idea) in ids {
                    self.rows.entry(slot).or_default().insert(idea);
                }
            }
        }
        for (key, bytes) in records.iter().filter(|(key, _)| ![handover::SHOWN, handover::KEYS].contains(&handover::part(*key))) {
            self.load(*key, bytes).map_err(unreadable)?;
        }
        self.keyed.import(records)?;
        self.records = Records::default();
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let shown = match self.mode {
            Mode::Names => self.shown_names.changed(handover::SHOWN, out),
            Mode::Held => self.shown_held.changed(handover::SHOWN, out),
        };
        let keyed = self.keyed.changed(out);
        if std::mem::take(&mut self.records.reset) {
            self.records.dirty.clear();
            return false;
        }
        for key in std::mem::take(&mut self.records.dirty) {
            out(key, self.record(key).as_deref());
        }
        shown && keyed
    }

    fn reach(&self) -> Option<u32> {
        (self.mode == Mode::Held).then_some(1)
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        if self.mode != Mode::Held {
            return self.export(out);
        }
        out(HEADER, &self.header());
        let ideas: BTreeSet<u32> = self.tokens.keys().copied().collect();
        for idea in ideas {
            if let Some(bytes) = self.token_bytes(idea) {
                out(token_key(idea), &bytes);
            }
        }
        for (&id, tokens) in &self.since {
            let ideas: BTreeSet<u32> = tokens.keys().map(|token| idea_of(token)).collect();
            for idea in ideas {
                if let Some(bytes) = self.since_bytes(id, idea) {
                    out(since_key(id, idea), &bytes);
                }
            }
        }
        true
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        if self.mode != Mode::Held {
            return self.import(records);
        }
        handover::claimed(records, &[handover::OWN, handover::OWN + 1, handover::OWN + 2])?;
        for (key, bytes) in records {
            self.load(*key, bytes).map_err(unreadable)?;
        }
        self.records = Records::default();
        self.book.stale = true;
        self.rebuilding = true;
        Ok(())
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        if self.mode != Mode::Held {
            return self.changed(out);
        }
        if std::mem::take(&mut self.records.reset) {
            self.records.dirty.clear();
            return false;
        }
        for key in std::mem::take(&mut self.records.dirty) {
            out(key, self.record(key).as_deref());
        }
        true
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}

pub struct IdeaCategoriesFold {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    shown: Shown<u32>,
    populated: bool,
}

impl IdeaCategoriesFold {
    fn new(facts: &Facts) -> Self {
        Self { names: Arc::clone(&facts.names), definitions: Arc::clone(&facts.definitions), shown: Shown::new(columns(&CATEGORIES)), populated: false }
    }
}

impl Fold for IdeaCategoriesFold {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
            self.shown.clear();
            self.shown.refuse(None);
            self.populated = false;
        }
        if self.populated {
            return;
        }
        self.shown.refuse(None);
        self.populated = true;
        match self.definitions.idea_categories() {
            Ok(cats) => {
                let mut row_id: u32 = 0;
                let mut cat_order: i64 = 0;
                for cat in cats.categories.iter().filter(|c| c.politics_tab && !c.hidden && !c.slots.is_empty()) {
                    let named = self.names.grouping(&cat.token, None);
                    let cells = vec![
                        Cell::Text(named.name),
                        Cell::Empty,
                        Cell::Empty,
                        Cell::Empty,
                        Cell::Empty,
                        Cell::Empty,
                        Cell::Value(Value::known(Fixed::from(cat_order))),
                        Cell::Text(named.note),
                    ];
                    self.shown.set(row_id, RowKey::new(cat.token.clone()), cells);
                    row_id = row_id.saturating_add(1);
                    cat_order = cat_order.saturating_add(1);
                    for (slot_ord, slot) in cat.slots.iter().enumerate() {
                        let cells = vec![
                            Cell::Empty,
                            Cell::Text(known(&cat.token)),
                            Cell::Text(known(&slot.token)),
                            Cell::Text(self.names.text(&slot.token)),
                            Cell::Value(Value::known(Fixed::from(i64::from(slot.character)))),
                            Cell::Value(Value::known(Fixed::from(i64::from(slot.seats.max(1))))),
                            Cell::Value(Value::known(Fixed::from(i64::try_from(slot_ord).unwrap_or(i64::MAX)))),
                            Cell::Empty,
                        ];
                        self.shown.set(row_id, RowKey::new(format!("{}/{slot_ord}", cat.token)), cells);
                        row_id = row_id.saturating_add(1);
                    }
                }
                if row_id == 0
                    && let Some(why) = cats.gap
                {
                    self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
                    return;
                }
                let refused = cats.gap.as_deref().map(reason);
                self.shown.populate(Population { refused, unplaced: 0, breakdown: None });
            }
            Err(why) => {
                self.shown.clear();
                self.shown.populate(Population::default());
                self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
            }
        }
    }

    fn gap(&mut self, why: &str) {
        self.shown.clear();
        self.populated = false;
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.shown.take_changed(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn settle_day(&mut self) {
        self.shown.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn shown_view(&self) -> dataset::ShownView<'_> {
        self.shown.view()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }

    fn next_wake(&self) -> Option<i32> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dataset::definitions::{self, DefinitionSource};
    use dataset::{Arg, NameSource, ScriptedSource};

    struct Held;

    impl NameSource for Held {
        fn lookup(&self, key: &str) -> Result<Option<String>, String> {
            Err(format!("localisation {key} holds the scripted expression \"[ROOT.GetAdjective]\""))
        }

        fn scripted(&self, _: &str, _: &[(&str, Arg<'_>)]) -> Option<String> {
            Some("[ROOT.GetAdjective] Artillery".to_owned())
        }

        fn digest(&self, _: &mut definitions::Hasher) {}
    }

    struct Dated;

    impl ScriptedSource for Dated {
        fn expand(&self, scope: Scope<'_>, hour: i32, _: &str, text: &str) -> Result<String, String> {
            Ok(text.replace("[ROOT.GetAdjective]", &format!("{scope:?} at {hour}")))
        }
    }

    struct Content;

    impl DefinitionSource for Content {
        fn idea(&self, _: &str) -> Result<Option<definitions::Idea>, String> {
            Ok(Some(definitions::Idea { name_key: Some("zz_artillery".to_owned()), law: false, slot: String::new() }))
        }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> {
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
        fn idea_description_key(&self, token: &str) -> Result<Option<String>, String> {
            Ok(Some(format!("{token}_desc")))
        }
        fn digest(&self, _: &mut definitions::Hasher) {}
    }

    struct Dropped;

    const DROPPED: &str = "ideas: Utility replaced common/ideas/base.txt, and what it dropped is not recorded";

    impl DefinitionSource for Dropped {
        fn idea(&self, _: &str) -> Result<Option<definitions::Idea>, String> {
            Err(DROPPED.to_owned())
        }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> {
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
        fn idea_description_key(&self, _: &str) -> Result<Option<String>, String> {
            Err(DROPPED.to_owned())
        }
        fn digest(&self, _: &mut definitions::Hasher) {}
    }

    #[test]
    fn a_spirit_whose_definition_is_refused_never_shows_a_known_name_or_no_description() {
        let mut names = Names::default();
        names.insert("zz_dropped", "Dropped Spirit");
        let definitions = Definitions::with_source(Arc::new(Dropped));
        let scripted = Scripted::with_source(Arc::new(Dated));
        let read = AuxRead { saved: None, literal: None, chars_refusal: None, tokens_refusal: None };
        let look = look_of(Naming { names: &names, definitions: &definitions, scripted: &scripted, hour: 0 }, "zz_dropped", None, &read, None);
        assert!(matches!(&look.name, TextValue::Partial { reason, .. } if reason.as_str().contains("not recorded")), "the token's text is not the spirit's known name: {:?}", look.name);
        assert!(matches!(&look.description, Some(TextValue::NotRecorded(reason)) if reason.as_str().contains("not recorded")), "a refused description is not an empty one: {:?}", look.description);
    }

    #[test]
    fn a_withheld_spirit_description_keeps_its_hover_as_a_named_state() {
        let names = dataset::testing::withholding_names(&[], &[("zz_spirit_desc", "the text zz_spirit_desc is withheld: mod Utility defines it")]);
        let definitions = Definitions::with_source(Arc::new(Content));
        assert!(matches!(description_of(&names, &definitions, "zz_spirit"), Some(TextValue::NotRecorded(_))));
    }

    #[test]
    fn a_names_log_row_is_named_at_the_hour_it_was_noted_and_a_held_row_at_the_hour_asked() {
        let facts = Facts {
            names: Arc::new(Names::with_source(Arc::new(Held))),
            definitions: Arc::new(Definitions::with_source(Arc::new(Content))),
            scripted: Arc::new(Scripted::with_source(Arc::new(Dated))),
            ..Facts::default()
        };
        let ctx = CountryCtx { slot: 3, tag: "ZZQ".to_owned(), appearance: Ok((String::new(), String::new(), "ZZQ".to_owned())) };
        let name = |key: &NameKey| match named(&facts, "", Some(key), 20) {
            Some(Named::Cells(cells)) => cells[0].text().and_then(TextValue::text).map(|text| text.as_str().to_owned()),
            _ => None,
        };
        let noted = look_key("zz_idea", None, &AuxRead::default(), Some(&ctx), false, Some(4));
        assert_eq!(name(&noted).as_deref(), Some("Tag(\"ZZQ\") at 4 Artillery"), "a names log row is read for the hour its holder was seen holding it");
        let held = look_key("zz_idea", None, &AuxRead::default(), Some(&ctx), false, None);
        assert_eq!(name(&held).as_deref(), Some("Tag(\"ZZQ\") at 20 Artillery"), "a held idea is read for the hour asked");
        let kept = NameKey::List(held.list()[..5].to_vec());
        assert_eq!(name(&kept).as_deref(), Some("Tag(\"ZZQ\") at 20 Artillery"), "a key a form kept before it carried an hour is read for the hour asked");
    }
}
