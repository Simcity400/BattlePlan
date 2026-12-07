use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::{Definitions, IdeaName, IdeaNameQuery, NOT_OPENED};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holding, Hour, In, Input, Seed, Stored};
use dataset::handover;
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::rows::{Population, reason};
use dataset::stream::Dark;
use dataset::stream_out::HistoryOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Names, Shape, Shown, State, Stream, StreamDataset};
use replay_data::rows::TableId;
use widget_core::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
use widget_core::{Art, Bound, Fixed, Format, Text, TextValue, Value};

pub const LAW: &str = "Law";
pub const ADVISOR: &str = "Advisor";
pub const SLOTTED: &str = "Idea";
pub const SPIRIT: &str = "National spirit";
pub const OTHER: &str = "Other idea";

pub const SPIRIT_TYPE_UNREAD: &str = "The recording's content definitions do not give an idea category's type yet; this idea is no law, no advisor and fills no slot, so it is listed as a national spirit";
pub const NOT_IN_CONTENT: &str = "The idea is not defined in the recording's content, so its category is not known";
pub const NAMED_BY_COUNTRY: &str = "An idea without a name of its own is named through the holding country's tag and look; shown by its key";
pub const ADVISOR_NAME: &str = "An advisor is named by the character holding the seat, which was not found in the recording; shown by the idea's key";
pub const NO_SLOT: &str = "The idea fills no slot";
pub const UNCATEGORISED: &str = "No idea category of the recording's content holds this slot";
pub const SHARED_KEY: &str = "Two idea tokens share one key in this dataset, so neither is named";
pub const NOT_UTF8: &str = "A held idea's token is not valid UTF-8";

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
    version: 1,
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
pub const CATEGORY_KEY: ColumnSpec = ColumnSpec::new("category-key", CellKind::Text, "The authored idea-category token holding the idea or advisor seat; not recorded naming why").label("Category key");
pub const SLOT_KEY: ColumnSpec = ColumnSpec::new("slot-key", CellKind::Text, "The authored slot or advisor-seat token the idea fills; not applicable for an idea filling no slot").label("Slot key");
pub const DESCRIPTION: ColumnSpec = ColumnSpec::new("description", CellKind::Text, "The localised description of the idea from the recording's own content; empty where none is authored").label("Description");

pub static NAMES: Descriptor = Descriptor {
    name: "politics.idea-names",
    version: 1,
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
    missing: "Rows only gather within a stretch, so an hour whose ideas are not complete adds none and keeps every name read before it; an idea held only in an earlier stretch is not named; two tokens sharing one key are both not recorded naming why",
};

pub static NAMES_DATASET: Dataset = Dataset {
    descriptor: &NAMES,
    inputs: &TABLE_INPUTS,
    stored: Stored::Chain,
    seed: Seed::RunStart,
    series: false,
    open: |_, facts| fold::lent(IdeaTable::new(Mode::Names, facts), facts, NAMES_DATASET.inputs),
};

pub const SINCE: ColumnSpec = ColumnSpec::new("since", CellKind::Value, "The game hour the country was first seen holding the idea, unbroken by a session gap").label("Since");
pub const HELD_BEFORE: ColumnSpec = ColumnSpec::new("held-before", CellKind::Value, "1 where the holding's start was not seen, because the country already held the idea at the stretch's first hour or when its ideas were first read after hours they were not, so it was held before its since hour; else 0").label("Held before");

pub static ACTIVE: Descriptor = Descriptor {
    name: "politics.active-ideas",
    version: 1,
    title: "Ideas held",
    shape: Shape::Table,
    key: "The holder's TAG#slot, then /<idea>, the deterministic hash of the idea's token that keys politics.idea-names: one row for every idea the country holds at the hour",
    columns: &[NAMES.columns[0], KIND, CATEGORY, SLOT, SINCE, HELD_BEFORE, ART, CATEGORY_KEY, SLOT_KEY, DESCRIPTION],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag, ActiveIdeas or HiredAdvisors is not complete; an idea held across such hours keeps its since hour, as the game does not end it unseen; a session gap begins every holding again as held before",
};

pub static ACTIVE_DATASET: Dataset = Dataset {
    descriptor: &ACTIVE,
    inputs: &TABLE_INPUTS,
    stored: Stored::Chain,
    seed: Seed::RunStart,
    series: false,
    open: |_, facts| fold::lent(IdeaTable::new(Mode::Held, facts), facts, ACTIVE_DATASET.inputs),
};

pub static CATEGORIES: Descriptor = Descriptor {
    name: "politics.idea-categories",
    version: 1,
    title: "Idea categories",
    shape: Shape::Table,
    key: "<category> for each political-screen idea category with slots, and <category>/<ordinal> for each authored slot in that category",
    columns: &[
        ColumnSpec::new("name", CellKind::Text, "The localised name of the idea category on category rows; empty on slot rows so choices list only categories").label("Category"),
        ColumnSpec::new("parent", CellKind::Text, "The parent category token on slot rows; empty on category rows").label("Parent"),
        ColumnSpec::new("slot", CellKind::Text, "The authored slot token on slot rows; empty on category rows").label("Slot key"),
        ColumnSpec::new("slot-name", CellKind::Text, "The localised name of the slot on slot rows; empty on category rows").label("Slot"),
        ColumnSpec::new("character", CellKind::Value, "1 on character-advisor slots, 0 on ordinary idea slots; empty on category rows").label("Character slot"),
        ColumnSpec::new("seats", CellKind::Value, "Number of authored seats in this slot on slot rows; empty on category rows").label("Seats"),
        ColumnSpec::new("order", CellKind::Value, "Declaration order within the recording's content").label("Order"),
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
    Text::new(text).map_or_else(|_| TextValue::NotRecorded(reason(NOT_UTF8)), TextValue::Known)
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seat<'a> {
    pub character: Option<u32>,
    pub slot: &'a str,
}

#[derive(Clone, PartialEq, Eq)]
struct CountryCtx {
    slot: u32,
    tag: String,
    appearance: Result<(String, String, String), String>,
}

#[derive(Clone, PartialEq, Eq)]
struct CountryNoteInput {
    token: String,
    seat: Option<String>,
    first_seat: Option<String>,
    read: AuxRead,
    ctx: CountryCtx,
    shared: bool,
}

impl CountryNoteInput {
    fn matches(&self, token: &str, seat: Option<&str>, first_seat: Option<&str>, read: &AuxRead, ctx: &CountryCtx, shared: bool) -> bool {
        self.shared == shared
            && self.token == token
            && self.seat.as_deref() == seat
            && self.first_seat.as_deref() == first_seat
            && self.read == *read
            && self.ctx == *ctx
    }
}

struct Aux<'a> {
    characters: (&'a In<'a>, [usize; 2]),
    tokens: (&'a In<'a>, usize),
}

fn description_of(names: &Names, definitions: &Definitions, token: &str) -> Option<TextValue> {
    let key = definitions.idea_description_key(token).ok().flatten()?;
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

fn character_name_from_info(names: &Names, definitions: &Definitions, script_token: &str) -> TextValue {
    match definitions.character_info(script_token) {
        Ok(Some(info)) => match info.name_key {
            Ok(Some(key)) => names.text(&key),
            Ok(None) => names.text(script_token),
            Err(why) => partial(script_token, &why),
        },
        Ok(None) => names.text(script_token),
        Err(why) if why == NOT_OPENED => names.text(script_token),
        Err(why) => partial(script_token, &why),
    }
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
            read.chars_refusal = Some(format!("Advisor name needs Characters ({})", chars.refusal(TableId::Characters)));
        } else if let Some(row) = chars.find(u128::from(cid)) {
            if let Ok(Some(saved)) = utf8_nonempty(chars.text(cfields[0], row)) {
                read.saved = Some(saved.to_owned());
            }
            if let Some(tid) = chars.number(cfields[1], row).and_then(|v| u32::try_from(v).ok()).filter(|&v| v != 0) {
                let (lex, lfield) = aux.tokens;
                if !lex.complete() {
                    read.tokens_refusal = Some(format!("Advisor name needs LexicalTokens ({})", lex.refusal(TableId::LexicalTokens)));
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

fn look_with(names: &Names, definitions: &Definitions, token: &str, seat: Option<Seat<'_>>, country: Option<&CountryCtx>, aux: Option<&Aux<'_>>) -> Look {
    look_of(names, definitions, token, seat.map(|seat| seat.slot), &aux_read(seat, aux), country)
}

fn look_of(names: &Names, definitions: &Definitions, token: &str, seat: Option<&str>, read: &AuxRead, country: Option<&CountryCtx>) -> Look {
    let tag = country.map(|c| c.tag.as_str());
    let description = description_of(names, definitions, token);
    if let Some(seat_slot) = seat {
        let (_, category, category_key, _) = resolve_category(names, definitions, seat_slot);
        let resolved_name: Option<TextValue> = read.saved.as_deref().map(|saved| match names.get(saved) {
            Ok(Some(localised)) => known(&localised),
            Ok(None) => known(saved),
            Err(why) => partial(saved, &why),
        });
        let mut script_token: Option<String> = read.literal.clone();
        let (chars_refusal, tokens_refusal) = (read.chars_refusal.clone(), read.tokens_refusal.clone());
        if script_token.is_none()
            && let Ok(Some(role)) = definitions.advisor_character(token)
        {
            script_token = Some(role.character);
        }
        let name = if let Some(name) = resolved_name {
            name
        } else if let Some(script) = script_token.as_deref() {
            character_name_from_info(names, definitions, script)
        } else if let Ok(Some(idea)) = definitions.idea(token)
            && let Some(key) = idea.name_key.as_deref()
        {
            names.text(key)
        } else if let Some(why) = chars_refusal.or(tokens_refusal) {
            partial(token, &why)
        } else {
            partial(token, ADVISOR_NAME)
        };
        let short = name.text().map(|t| t.as_str()).unwrap_or(token);
        let art = definitions.idea_icon(token, script_token.as_deref(), tag).ok().flatten().map(|asset| asset.art(short));
        return Look { name, kind: known(ADVISOR), category, slot: names.text(seat_slot), art, category_key, slot_key: known(seat_slot), description };
    }
    match definitions.idea(token) {
        Ok(Some(idea)) => {
            let name = match idea.name_key.as_deref() {
                Some(key) => names.text(key),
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
                                Ok(Some(IdeaName::Key(key))) => names.text(&key),
                                Ok(Some(IdeaName::Generated(text))) => known(&text),
                                Ok(None) => names.text(token),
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
            let art = definitions.idea_icon(token, None, tag).ok().flatten().map(|asset| asset.art(short));
            Look { name, kind, category, slot, art, category_key, slot_key, description }
        }
        Ok(None) => Look {
            name: names.text(token),
            kind: TextValue::NotRecorded(reason(NOT_IN_CONTENT)),
            category: TextValue::NotRecorded(reason(NOT_IN_CONTENT)),
            slot: TextValue::NotRecorded(reason(NOT_IN_CONTENT)),
            art: None,
            category_key: TextValue::NotRecorded(reason(NOT_IN_CONTENT)),
            slot_key: TextValue::NotRecorded(reason(NOT_IN_CONTENT)),
            description,
        },
        Err(why) => {
            let why = reason(&why);
            Look {
                name: names.text(token),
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

pub fn look(names: &Names, definitions: &Definitions, token: &str, seat: Option<&str>) -> Look {
    look_with(names, definitions, token, seat.map(|slot| Seat { character: None, slot }), None, None)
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
            moved: BTreeSet::new(),
            stale: true,
        }
    }

    fn forget(&mut self) {
        self.ideas.clear();
        self.advisors.clear();
        self.seats.clear();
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

    fn first_seat(&self, token: &str) -> Option<&str> {
        let key = self.seats.get(token)?.first()?;
        self.advisors.get(key).map(|(_, _, seat)| seat.as_str())
    }

    fn seated(&self, token: &str) -> impl Iterator<Item = u32> + '_ {
        self.seats.get(token).into_iter().flatten().map(|key| (key >> 32) as u32)
    }

    fn holding_ideas(&self, ideas: &BTreeSet<u32>) -> BTreeSet<u32> {
        let held = self.ideas.iter().map(|(key, token)| (key, token.as_str()));
        held.chain(self.advisors.iter().map(|(key, (_, token, _))| (key, token.as_str()))).filter(|(_, token)| ideas.contains(&idea_of(token))).map(|(key, _)| (key >> 32) as u32).collect()
    }

    fn refusal(ideas: &In<'_>, advisors: &In<'_>) -> Option<String> {
        if !ideas.complete() {
            return Some(format!("Ideas are not known at this hour: {}", ideas.refusal(TableId::ActiveIdeas)));
        }
        if !advisors.complete() {
            return Some(format!("Hired advisors are not known at this hour: {}", advisors.refusal(TableId::HiredAdvisors)));
        }
        None
    }

    fn read(&mut self, ideas: &In<'_>, advisors: &In<'_>) -> Changed {
        let mut changed = Changed::default();
        self.moved.clear();
        let [token, character, idea, seat] = self.fields;
        if self.stale || ideas.whole {
            let next: BTreeMap<u128, String> = ideas.rows().into_iter().filter_map(|(at, key)| Some((key, token_of(ideas, token, at)?))).collect();
            changed.all |= next != self.ideas;
            self.ideas = next;
        } else {
            for &(_, key) in ideas.deleted() {
                if self.ideas.remove(&key).is_some() {
                    changed.countries.insert((key >> 32) as u32);
                }
            }
            for (at, key) in ideas.touched() {
                let next = token_of(ideas, token, at);
                let same = match next {
                    Some(next) => self.ideas.insert(key, next.clone()).is_some_and(|was| was == next),
                    None => self.ideas.remove(&key).is_none(),
                };
                if !same {
                    changed.countries.insert((key >> 32) as u32);
                }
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Names,
    Held,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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

fn unreadable(why: CodecError) -> String {
    format!("The held ideas state does not read: {why}")
}

pub struct IdeaTable {
    mode: Mode,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    shown_names: Shown<NameRowKey>,
    shown_held: Shown<(u32, u32)>,
    book: Book,
    appearance_fields: [usize; 3],
    character_fields: [usize; 2],
    lexical_field: usize,
    aux_ready: [bool; 3],
    looks: HashMap<(String, Option<String>), Arc<Look>>,
    canonical_written: HashMap<u32, (bool, Option<String>)>,
    country_seen: HashMap<NameRowKey, CountryNoteInput>,
    tokens: HashMap<u32, String>,
    shared: BTreeSet<u32>,
    newly_shared: BTreeSet<u32>,
    overrides: BTreeSet<NameRowKey>,
    written: BTreeSet<NameRowKey>,
    tagged: HashMap<u32, String>,
    by_tag: HashMap<String, BTreeSet<u32>>,
    since: BTreeMap<u32, BTreeMap<String, Holdings>>,
    opening: bool,
    refused: Option<String>,
    seen: u64,
    rows: BTreeMap<u32, BTreeSet<u32>>,
    reads: HashMap<u32, Reads>,
    by_character: HashMap<u32, BTreeSet<u32>>,
    by_token: HashMap<u32, BTreeSet<u32>>,
    members: HashMap<u32, Vec<u32>>,
    unplaced: BTreeSet<u32>,
    records: Records,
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
        Err(appearance.refusal(TableId::CountryAppearance))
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
    Look { name: why(), kind: why(), category: why(), slot: why(), art: None, category_key: why(), slot_key: why(), description: None }
}

const SHARED_ROW: u8 = 0;
const LOOK_ROW: u8 = 1;
const NONE: u8 = 0;
const APPEARANCE_READ: u8 = 0;
const APPEARANCE_UNREAD: u8 = 1;

fn text_key(text: Option<&str>) -> NameKey {
    text.map_or(NameKey::Code(NONE), |text| NameKey::Recorded(Arc::from(text)))
}

fn look_key(token: &str, seat: Option<&str>, read: &AuxRead, country: Option<&CountryCtx>, shared: bool) -> NameKey {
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
    NameKey::List(vec![NameKey::Code(LOOK_ROW), NameKey::Spelling(Arc::from(token)), seat, country, NameKey::Code(u8::from(shared))])
}

fn kept_text(key: &NameKey) -> Option<Option<String>> {
    match key {
        NameKey::Code(NONE) => Some(None),
        NameKey::Recorded(text) => Some(Some(text.to_string())),
        _ => None,
    }
}

fn keyed_look(names: &Names, definitions: &Definitions, key: &NameKey) -> Option<(TextValue, Look)> {
    match key.list() {
        [NameKey::Code(SHARED_ROW)] => Some((TextValue::NotRecorded(reason(SHARED_KEY)), shared_look())),
        [NameKey::Code(LOOK_ROW), NameKey::Spelling(token), seat, country, NameKey::Code(shared)] => {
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
            let look = look_of(names, definitions, token, seat, &read, country.as_ref());
            let name = if *shared != 0 { TextValue::NotRecorded(reason(SHARED_KEY)) } else { look.name.clone() };
            Some((name, look))
        }
        _ => None,
    }
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let (name, look) = keyed_look(&facts.names, &facts.definitions, key?)?;
    Some(Named::Cells(vec![
        Cell::Text(name),
        look.art.map_or(Cell::Empty, Cell::Art),
        Cell::Text(look.category),
        Cell::Text(look.slot),
        look.description.map_or(Cell::Empty, Cell::Text),
    ]))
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
    fn new(mode: Mode, facts: &Facts) -> Self {
        Self {
            mode,
            names: Arc::clone(&facts.names),
            definitions: Arc::clone(&facts.definitions),
            shown_names: Shown::new(columns(&NAMES)),
            shown_held: Shown::new(columns(&ACTIVE)),
            book: Book::new(),
            appearance_fields: APPEARANCE_FIELDS.map(|f| fold::column(TableId::CountryAppearance, f)),
            character_fields: CHARACTER_FIELDS.map(|f| fold::column(TableId::Characters, f)),
            lexical_field: fold::column(TableId::LexicalTokens, LEXICAL_FIELDS[0]),
            aux_ready: [false; 3],
            looks: HashMap::new(),
            canonical_written: HashMap::new(),
            country_seen: HashMap::new(),
            tokens: HashMap::new(),
            shared: BTreeSet::new(),
            newly_shared: BTreeSet::new(),
            overrides: BTreeSet::new(),
            written: BTreeSet::new(),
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
            keyed: Keyed::default(),
        }
    }

    fn reset(&mut self) {
        let mode = self.mode;
        self.shown_names.clear();
        self.shown_held.clear();
        self.shown_held.refuse(None);
        self.book.forget();
        self.aux_ready = [false; 3];
        self.canonical_written.clear();
        self.country_seen.clear();
        self.tokens.clear();
        self.shared.clear();
        self.newly_shared.clear();
        self.overrides.clear();
        self.written.clear();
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
        self.keyed.retain(|_| false);
        self.mode = mode;
    }

    fn canonical_look(&mut self, token: &str, seat: Option<&str>) -> Arc<Look> {
        let key = (token.to_owned(), seat.map(str::to_owned));
        if let Some(found) = self.looks.get(&key) {
            return Arc::clone(found);
        }
        let found = Arc::new(look(&self.names, &self.definitions, token, seat));
        self.looks.insert(key, Arc::clone(&found));
        found
    }

    fn name_of(&self, idea: u32, look: &Look) -> TextValue {
        if self.shared.contains(&idea) { TextValue::NotRecorded(reason(SHARED_KEY)) } else { look.name.clone() }
    }

    fn note(&mut self, token: &str, seat: Option<Seat<'_>>, ctx: Option<&CountryCtx>, aux: &Aux<'_>) {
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
        let is_shared = self.shared.contains(&idea);
        let first_seat = seat.and_then(|_| self.book.first_seat(token)).map(str::to_owned);
        let mut canonical_cached: Option<Arc<Look>> = None;
        if is_shared {
            if !matches!(self.canonical_written.get(&idea), Some((true, _))) {
                let cells = name_cells(TextValue::NotRecorded(reason(SHARED_KEY)), &shared_look());
                let row = RowKey::new(format!("#{idea}"));
                self.keyed.set(&row, NameKey::List(vec![NameKey::Code(SHARED_ROW)]));
                self.shown_names.set(NameRowKey::Canonical(idea), row, cells);
                self.canonical_written.insert(idea, (true, None));
            }
        } else if first || seat.is_some() {
            let already = matches!(
                self.canonical_written.get(&idea),
                Some((false, was_seat)) if was_seat.as_deref() == first_seat.as_deref()
            );
            if !already {
                let canonical = self.canonical_look(token, first_seat.as_deref());
                let cells = name_cells(canonical.name.clone(), &canonical);
                let row = RowKey::new(format!("#{idea}"));
                self.keyed.set(&row, look_key(token, first_seat.as_deref(), &AuxRead::default(), None, false));
                self.shown_names.set(NameRowKey::Canonical(idea), row, cells);
                self.canonical_written.insert(idea, (false, first_seat.clone()));
                canonical_cached = Some(canonical);
            }
        }
        if let Some(ctx) = ctx {
            let char_id = seat.and_then(|s| s.character);
            let seat_slot = seat.map(|s| s.slot);
            let (tag, hash) = tag_key(&ctx.tag);
            let key = NameRowKey::Country { tag, hash, idea, character: char_id };
            if !self.written.insert(key) {
                return;
            }
            let read = aux_read(seat, Some(aux));
            if self.country_seen.get(&key).is_some_and(|seen| seen.matches(token, seat_slot, first_seat.as_deref(), &read, ctx, is_shared)) {
                return;
            }
            let canonical = canonical_cached.unwrap_or_else(|| self.canonical_look(token, first_seat.as_deref()));
            let specific = look_of(&self.names, &self.definitions, token, seat_slot, &read, Some(ctx));
            if specific != *canonical || self.overrides.contains(&key) {
                let row_key = match char_id {
                    None => RowKey::new(format!("{}/{idea}", ctx.tag)),
                    Some(cid) => RowKey::new(format!("{}/{idea}@{cid}", ctx.tag)),
                };
                let cells = name_cells(self.name_of(idea, &specific), &specific);
                self.keyed.set(&row_key, look_key(token, seat_slot, &read, Some(ctx), is_shared));
                self.shown_names.set(key, row_key, cells);
                self.overrides.insert(key);
            }
            self.country_seen.insert(
                key,
                CountryNoteInput {
                    token: token.to_owned(),
                    seat: seat_slot.map(str::to_owned),
                    first_seat,
                    read,
                    ctx: ctx.clone(),
                    shared: is_shared,
                },
            );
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

    fn name_country(&mut self, id: u32, holders: &fold::Holders, appearance: &In<'_>, aux: &Aux<'_>) {
        let ctx = held_tag(holders, id).map(|(slot, tag)| country_ctx(appearance, self.appearance_fields, id, slot, &tag));
        self.retag(id, ctx.as_ref().map(|ctx| ctx.tag.as_str()));
        let held: Vec<(String, Option<(Option<u32>, String)>)> = self.book.held(id).into_iter().map(|(t, s)| (t.to_owned(), s.map(|seat| (seat.character, seat.slot.to_owned())))).collect();
        let mut reads = Reads::default();
        for (token, seat) in held {
            if let Some((Some(character), _)) = &seat {
                reads.characters.push(*character);
                if let Some(tok) = read_character_token(aux, *character) {
                    reads.tokens.push(tok);
                }
            }
            let seat_ref = seat.as_ref().map(|(character, slot)| Seat { character: *character, slot: slot.as_str() });
            self.note(&token, seat_ref, ctx.as_ref(), aux);
        }
        self.read(id, reads);
    }

    fn names_hour(&mut self, holders: &fold::Holders, appearance: &In<'_>, aux: &Aux<'_>, changed: &Changed, all: bool, reread: BTreeSet<u32>) {
        let mut countries: BTreeSet<u32> = if all { self.book.countries() } else { changed.countries.clone() };
        if all {
            self.tagged.clear();
            self.by_tag.clear();
            self.reads.clear();
            self.by_character.clear();
            self.by_token.clear();
        } else {
            countries.extend(reread);
            for token in &self.book.moved {
                countries.extend(self.book.seated(token));
            }
            let mut tags: BTreeSet<String> = countries.iter().filter_map(|&id| held_tag(holders, id)).map(|(_, tag)| tag).collect();
            for &id in &countries {
                if let Some(old_tag) = self.tagged.get(&id) {
                    tags.insert(old_tag.clone());
                }
            }
            for tag in tags {
                countries.extend(self.by_tag.get(&tag).into_iter().flatten().copied());
            }
        }
        self.written.clear();
        for id in countries {
            self.name_country(id, holders, appearance, aux);
        }
        loop {
            let shared = std::mem::take(&mut self.newly_shared);
            if shared.is_empty() {
                break;
            }
            self.written.retain(|key| !shared.contains(&key.idea()));
            for id in self.book.holding_ideas(&shared) {
                self.name_country(id, holders, appearance, aux);
            }
        }
    }

    fn refuse(&mut self, why: String) {
        if self.mode == Mode::Names {
            return;
        }
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown_held.clear();
        self.rows.clear();
        self.shown_held.populate(Population::default());
        self.shown_held.refuse(Some(Arc::from(why.as_str())));
        self.opening = true;
        self.refused = Some(why);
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
                        let look = look_of(&self.names, &self.definitions, &token, seat_ref.map(|seat| seat.slot), &read, Some(&ctx));
                        let name_key = look_key(&token, seat_ref.map(|seat| seat.slot), &read, Some(&ctx), self.shared.contains(&idea));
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
        let refused = holding.unresolved().map(|why| reason(&why)).or_else(|| (unplaced > 0).then(|| reason("Some countries' ideas could not be placed on a holder slot at this hour")));
        self.shown_held.populate(Population { refused, unplaced, breakdown: None });
        if self.opening {
            self.opening = false;
            self.records.dirty.insert(HEADER);
        }
    }

    fn header(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.bool(self.opening);
        w.opt(&self.refused, |w, why| w.str(why));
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
                if let Some(why) = r.opt(|r| r.str())? {
                    self.refuse(why.to_string());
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
        if at.fresh {
            self.reset();
        }
        let holders = at.holders();
        let holding = holders.holding();
        if let Some(why) = holding.refused() {
            self.book.stale = true;
            self.refuse(why.to_owned());
            return;
        }
        let (ideas, advisors) = (at.input(IDEAS_IN), at.input(ADVISORS_IN));
        if let Some(why) = Book::refusal(&ideas, &advisors) {
            self.book.stale = true;
            self.refuse(why);
            return;
        }
        let mut changed = self.book.read(&ideas, &advisors);
        let appearance = at.input(APPEARANCE_IN);
        let characters = at.input(CHARACTERS_IN);
        let tokens = at.input(LEXICAL_IN);
        let aux_now = [appearance.complete(), characters.complete(), tokens.complete()];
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
        let holders_whole = holders.whole() || (holders.renamed() && holders.changed().is_empty());
        let holders_changed = holding.version() != self.seen || holders.renamed() || holders.whole() || !holders.changed().is_empty();
        self.seen = holding.version();
        if !changed.any() && !holders_changed && !was_refused && reread.is_empty() {
            return;
        }
        match self.mode {
            Mode::Names => {
                let all = changed.all || holders_whole;
                if !all && holders_changed {
                    for &slot in holders.changed() {
                        reread.extend(holding.ids_of_slot(slot));
                    }
                    for (&id, old_tag) in &self.tagged {
                        if held_tag(holders, id).as_ref().map(|(_, t)| t.as_str()) != Some(old_tag.as_str()) {
                            reread.insert(id);
                        }
                    }
                }
                let aux = Aux { characters: (&characters, self.character_fields), tokens: (&tokens, self.lexical_field) };
                self.names_hour(holders, &appearance, &aux, &changed, all, reread);
            }
            Mode::Held => {
                let whole = changed.all || was_refused || holders_whole;
                self.held_hour(at, &changed, whole, reread);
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

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        match self.mode {
            Mode::Names => self.shown_names.take_day(out),
            Mode::Held => self.shown_held.take_day(out),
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
                    let cells = vec![
                        Cell::Text(self.names.text(&cat.token)),
                        Cell::Empty,
                        Cell::Empty,
                        Cell::Empty,
                        Cell::Empty,
                        Cell::Empty,
                        Cell::Value(Value::known(Fixed::from(cat_order))),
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
                        ];
                        self.shown.set(row_id, RowKey::new(format!("{}/{slot_ord}", cat.token)), cells);
                        row_id = row_id.saturating_add(1);
                    }
                }
                if row_id == 0
                    && let Some(why) = cats.gap
                {
                    self.shown.refuse(Some(Arc::from(why)));
                    return;
                }
                let refused = cats.gap.as_deref().map(reason);
                self.shown.populate(Population { refused, unplaced: 0, breakdown: None });
            }
            Err(why) => {
                self.shown.clear();
                self.shown.populate(Population::default());
                self.shown.refuse(Some(Arc::from(why)));
            }
        }
    }

    fn gap(&mut self, why: &str) {
        self.shown.clear();
        self.populated = false;
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}
