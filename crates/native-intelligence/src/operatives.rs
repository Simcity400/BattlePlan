use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::{Definitions, LEXICON, Lexicon};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Arg, Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use game_model::calendar::{HOUR_EPOCH, HOURS_PER_DAY};
use game_model::operatives::{
    ACTIVE_ROSTER, CAPTURED, COOLDOWN, MISSION, NULL_CAPTURE_HOUR, OPERATION, OPERATIVE_CATEGORY, OPERATIVE_ROLE, capture_progress, cooldown_key, cooldown_remaining, mission_key,
    skill_progress, terminal,
};
use replay_data::rows::{CharacterPortrait, PORTRAIT_LARGE, TableId, portrait_entry};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Bound, Fixed, Format, Text, TextValue, Value};

pub static OPERATIVES: Descriptor = Descriptor {
    name: "intelligence.operatives",
    version: 1,
    title: "Operatives",
    shape: Shape::Table,
    key: "The roster country's TAG#slot and the operative's recorded id (TAG#slot/id); one row for every operative on a country's active roster at the hour that is neither disbanded nor killed",
    columns: &[
        ColumnSpec::new(
            "name",
            CellKind::Text,
            "The operative's recorded name, localised through the recording's names where the stored text is a key; Unnamed operative where the game saved it empty; not recorded naming why",
        )
        .label("Operative"),
        ColumnSpec::new(
            "art",
            CellKind::Art,
            "The operative's recorded large portrait, found through the character the recording links to it; empty where no character is linked or no portrait is set",
        ),
        ColumnSpec::new("skill", CellKind::Value, "The operative's skill level as recorded; not recorded naming why").label("Skill"),
        ColumnSpec::new(
            "progress",
            CellKind::Value,
            "Percent of the way to the next skill level: the recorded experience over the experience the recording's leader skill levels require of an operative at its skill, divided as the game divides it; not applicable at the highest level; not recorded naming why",
        )
        .label("Next Skill"),
        ColumnSpec::new(
            "experience",
            CellKind::Text,
            "The game's skill line, LEADER_SKILL_WITH_PROGRESS with the skill and its progress, or LEADER_SKILL_AT_CAP at the highest level, from the recording's names; not recorded naming why",
        )
        .label("Experience"),
        ColumnSpec::new(
            "traits",
            CellKind::Text,
            "The operative's localised leader traits from CharacterOperatives.trait_definitions, joined with commas; not applicable when a linked character has none; not recorded naming why",
        )
        .label("Traits"),
        ColumnSpec::new(
            "mission",
            CellKind::Text,
            "The operative's mission, operation, capture status with remaining duration, or cooldown, from the recording's definitions and names; partial or not recorded naming why",
        )
        .label("Mission"),
        ColumnSpec::new("target", CellKind::Text, "The country the operative works in, as the census records it; empty where none is known").label("Target"),
        ColumnSpec::new("target-art", CellKind::Art, "The target country's recorded flag chain"),
        ColumnSpec::new("state", CellKind::Text, "Captured, Cooling down, On mission or In operation, from the recorded assignment").label("State"),
        ColumnSpec::new("captor", CellKind::Text, "The name of the country holding a captured operative, from OperativeMemberships.capturer_country; empty for an operative not captured; not recorded naming why").label("Captured By"),
        ColumnSpec::new("captured-on", CellKind::Text, "The day a captured operative was captured, from OperativeMemberships.captured_hour; empty for an operative not captured; not recorded naming why").label("Captured On"),
        ColumnSpec::new(
            "days-left",
            CellKind::Text,
            "A captivity's or cooldown's remaining days through DURATION_DAYS: a captivity counts from its recorded capture day over the recording's capture duration, a cooldown to its recorded end; empty for an operative on a mission or in an operation; not recorded naming why",
        )
        .label("Days Left"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or OperativeMemberships is not complete; portraits are empty and traits are not recorded naming why while CharacterOperatives or CharacterPortraits is not complete; operations and capture durations are partial or not recorded naming why when Operations, LexicalTokens, definitions or formatted names are missing; operatives whose roster country no slot holds are counted as not placed",
};

const MEMBER_FIELDS: [&str; 12] = [
    "assignment",
    "skill",
    "action_variant",
    "target_country",
    "name",
    "cooldown_kind",
    "capturer_country",
    "captured_hour",
    "operation",
    "experience_raw",
    "cooldown_start_hour",
    "cooldown_end_hour",
];
const CHARACTER_FIELDS: [&str; 4] = ["reference", "resolved", "category", "trait_definitions"];
const PORTRAIT_FIELDS: [&str; 1] = ["portraits"];
const OPERATION_FIELDS: [&str; 1] = ["definition_token"];

pub static DATASET: Dataset = Dataset {
    descriptor: &OPERATIVES,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::OperativeMemberships, columns: &MEMBER_FIELDS, keyed: false },
        Input { table: TableId::CharacterOperatives, columns: &CHARACTER_FIELDS, keyed: false },
        Input { table: TableId::CharacterPortraits, columns: &PORTRAIT_FIELDS, keyed: true },
        Input { table: TableId::Operations, columns: &OPERATION_FIELDS, keyed: true },
        LEXICON,
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Operatives::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

const UNPLACED_WHY: &str = "Some operatives could not be placed on their roster country because no slot holds it at this hour";
const NAME_NOT_RECORDED: &str = "The operative's name was not recorded at this hour";
const NAME_NOT_TEXT: &str = "The stored operative name has bytes that are not text";
const NAME_CONTROL: &str = "The stored operative name holds control codes that plain text cannot show";
const UNNAMED: &str = "Unnamed operative";
const SKILL_NOT_RECORDED: &str = "The operative's skill was not recorded at this hour";
const CAPTURE_TEXT: &str = "The capture line formats the capturer's name into OPERATIVE_CAPTURED_BY, which the recording's names cannot format";
const OPERATION_TEXT: &str = "The operation's name comes from its definition in the content, which the recording's facts do not hold";
const COOLDOWN_NOT_RECORDED: &str = "The cooldown's kind was not recorded at this hour";
const NO_COOLDOWN_TEXT: &str = "This cooldown has no status text";
const TARGET_UNHELD: &str = "No slot holds the target country at this hour";
const NO_LINKED_CHARACTER: &str = "No character is linked to this operative at this hour";
const MULTIPLE_CHARACTERS: &str = "Multiple characters are linked to this operative at this hour";
const NO_TRAITS: &str = "No traits";
const NO_OPERATION_ID: &str = "The operation id was not recorded for this operative at this hour";
const NO_CAPTURE_DATE: &str = "Captured duration has no recorded capture date";
const CAPTURER_NOT_RECORDED: &str = "The capturer country was not recorded at this hour";
const CAPTURER_UNHELD: &str = "No slot holds the capturer country at this hour";
const AT_HIGHEST_SKILL: &str = "The operative is at the highest skill level";
const EXPERIENCE_NOT_RECORDED: &str = "The operative's experience was not recorded at this hour";
const SKILL_LINE_ABSENT: &str = "The skill line is absent from recorded names";
const COOLDOWN_DATES_NOT_RECORDED: &str = "The cooldown's kind or dates were not recorded at this hour";

#[derive(Clone, Debug, PartialEq, Eq)]
struct Member {
    id: u64,
    roster: u32,
    assignment: u32,
    skill: Option<i64>,
    variant: Option<i64>,
    target: Option<u32>,
    name: TextValue,
    cooldown: Option<i64>,
    capturer: Option<u32>,
    captured_hour: Option<i32>,
    operation: Option<u64>,
    experience: Option<i64>,
    cooldown_dates: Option<(i32, i32)>,
}

fn columns() -> Vec<Column> {
    OPERATIVES
        .columns
        .iter()
        .map(|c| match c.kind {
            CellKind::Value if c.key == "progress" => Column::new(c.key, c.label).format(Format::Progress),
            CellKind::Value => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

fn text(value: &str) -> TextValue {
    Text::new(value).map_or_else(|_| TextValue::NotRecorded(reason(NAME_NOT_RECORDED)), TextValue::Known)
}

pub(crate) fn operative_name(raw: Option<&[u8]>, names: &Names) -> TextValue {
    let Some(bytes) = raw else {
        return TextValue::NotRecorded(reason(NAME_NOT_RECORDED));
    };
    let head = bytes.split(|&b| b == 0).next().unwrap_or(bytes);
    let Ok(stored) = std::str::from_utf8(head) else {
        return TextValue::NotRecorded(reason(NAME_NOT_TEXT));
    };
    if stored.chars().any(char::is_control) {
        return TextValue::NotRecorded(reason(NAME_CONTROL));
    }
    if stored.trim().is_empty() {
        return text(UNNAMED);
    }
    match names.get(stored) {
        Ok(Some(localised)) if !localised.trim().is_empty() => text(&localised),
        Ok(_) => text(stored),
        Err(why) => match Text::new(stored) {
            Ok(shown) => TextValue::Partial { text: shown, reason: reason(&why), bound: Bound::Partial },
            Err(_) => TextValue::NotRecorded(reason(&why)),
        },
    }
}

pub fn mission(assignment: u32, variant: Option<i64>, cooldown: Option<i64>, names: &Names) -> TextValue {
    match assignment {
        MISSION => {
            let variant = variant.unwrap_or(0);
            match u32::try_from(variant).ok().and_then(mission_key) {
                Some(key) => names.text(&format!("{key}_TITLE")),
                None => TextValue::NotRecorded(reason(&format!("Operative mission {variant} is not one this app knows"))),
            }
        }
        OPERATION => TextValue::NotRecorded(reason(OPERATION_TEXT)),
        CAPTURED => TextValue::NotRecorded(reason(CAPTURE_TEXT)),
        COOLDOWN => match cooldown {
            None => TextValue::NotRecorded(reason(COOLDOWN_NOT_RECORDED)),
            Some(kind) => match u32::try_from(kind).ok().and_then(cooldown_key) {
                Some(key) => names.text(key),
                None => TextValue::NotApplicable(reason(NO_COOLDOWN_TEXT)),
            },
        },
        other => TextValue::NotRecorded(reason(&format!("Operative assignment {other} is not one this app knows"))),
    }
}

pub fn state(assignment: u32) -> TextValue {
    match assignment {
        CAPTURED => text("Captured"),
        COOLDOWN => text("Cooling down"),
        MISSION => text("On mission"),
        OPERATION => text("In operation"),
        other => TextValue::NotRecorded(reason(&format!("Operative assignment {other} is not one this app knows"))),
    }
}

pub struct Operatives {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    shown: Shown<u128>,
    members: BTreeMap<u128, Member>,
    links: HashMap<u64, BTreeSet<u32>>,
    characters: HashMap<u32, u64>,
    character_traits: HashMap<u32, Result<Vec<u32>, String>>,
    member_fields: [usize; 12],
    character_fields: [usize; 4],
    portrait_field: usize,
    operation_field: usize,
    lexicon: Lexicon,
    capture_days: Option<Result<i32, String>>,
    last_capture_day: Option<i32>,
    characters_refusal: Option<String>,
    portraits_refusal: Option<String>,
    operations_refusal: Option<String>,
    refused: bool,
    seen: u64,
    counted: bool,
}

impl Operatives {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self {
            names,
            definitions,
            shown: Shown::new(columns()),
            members: BTreeMap::new(),
            links: HashMap::new(),
            characters: HashMap::new(),
            character_traits: HashMap::new(),
            member_fields: MEMBER_FIELDS.map(|f| fold::column(TableId::OperativeMemberships, f)),
            character_fields: CHARACTER_FIELDS.map(|f| fold::column(TableId::CharacterOperatives, f)),
            portrait_field: fold::column(TableId::CharacterPortraits, PORTRAIT_FIELDS[0]),
            operation_field: fold::column(TableId::Operations, OPERATION_FIELDS[0]),
            lexicon: Lexicon::default(),
            capture_days: None,
            last_capture_day: None,
            characters_refusal: None,
            portraits_refusal: None,
            operations_refusal: None,
            refused: false,
            seen: u64::MAX,
            counted: false,
        }
    }

    fn read_member(&self, at: &In<'_>, slot: u32, key: u128) -> Option<Member> {
        let [assignment, skill, variant, target, name, cooldown, capturer, captured_hour, operation, experience, cooldown_start, cooldown_end] = self.member_fields;
        let roster_kind = key as u8;
        let assignment = at.number(assignment, slot).map(|v| v as u32)?;
        if roster_kind != ACTIVE_ROSTER || terminal(assignment) {
            return None;
        }
        Some(Member {
            id: (key >> 40) as u64,
            roster: (key >> 8) as u32,
            assignment,
            skill: at.number(skill, slot),
            variant: at.number(variant, slot),
            target: at.number(target, slot).map(|v| v as u32),
            name: operative_name(at.text(name, slot), &self.names),
            cooldown: at.number(cooldown, slot),
            capturer: at.number(capturer, slot).map(|v| v as u32),
            captured_hour: at.number(captured_hour, slot).map(|v| v as i32),
            operation: at.number(operation, slot).map(|v| v as u64),
            experience: at.number(experience, slot),
            cooldown_dates: at.number(cooldown_start, slot).zip(at.number(cooldown_end, slot)).map(|(start, end)| (start as i32, end as i32)),
        })
    }

    fn link(&mut self, character: u32, entry: Option<(u64, Result<Vec<u32>, String>)>, dirty: &mut BTreeSet<u64>) {
        if let Some(old) = self.characters.remove(&character) {
            if let Some(set) = self.links.get_mut(&old) {
                set.remove(&character);
                if set.is_empty() {
                    self.links.remove(&old);
                }
            }
            dirty.insert(old);
        }
        self.character_traits.remove(&character);
        if let Some((reference, traits)) = entry {
            self.characters.insert(character, reference);
            self.character_traits.insert(character, traits);
            self.links.entry(reference).or_default().insert(character);
            dirty.insert(reference);
        }
    }

    fn read_link(&self, at: &In<'_>, slot: u32) -> Option<(u64, Result<Vec<u32>, String>)> {
        let [reference, resolved, category, traits] = self.character_fields;
        let resolved = at.number(resolved, slot).is_some_and(|v| v != 0);
        let operative = at.number(category, slot).is_some_and(|v| v == i64::from(OPERATIVE_CATEGORY));
        if !(resolved && operative) {
            return None;
        }
        let reference = at.number(reference, slot).map(|v| v as u64)?;
        let traits = match at.u32s(traits, slot) {
            Some(Ok(list)) => Ok(list),
            Some(Err(err)) => Err(format!("Character trait definitions could not be decoded: {err}")),
            None => Ok(Vec::new()),
        };
        Some((reference, traits))
    }

    fn portrait(&self, id: u64, portraits: &In<'_>) -> Cell {
        if self.portraits_refusal.is_some() {
            return Cell::Empty;
        }
        let Some(characters) = self.links.get(&id) else { return Cell::Empty };
        let [character] = characters.iter().copied().collect::<Vec<_>>()[..] else { return Cell::Empty };
        let Some(slot) = portraits.find(u128::from(character)) else { return Cell::Empty };
        let Some(Ok(list)) = portraits.opaque::<Vec<CharacterPortrait>>(self.portrait_field, slot) else { return Cell::Empty };
        match portrait_entry(&list, OPERATIVE_ROLE, PORTRAIT_LARGE) {
            Some(entry) if entry.is_set != 0 => match std::str::from_utf8(&entry.identity) {
                Ok(identity) if !identity.is_empty() => Cell::Art(dataset::art::portrait(entry.kind, identity, "OP")),
                _ => Cell::Empty,
            },
            _ => Cell::Empty,
        }
    }

    fn traits(&self, id: u64) -> Cell {
        if let Some(why) = &self.characters_refusal {
            return Cell::Text(TextValue::NotRecorded(reason(why)));
        }
        let Some(characters) = self.links.get(&id) else {
            return Cell::Text(TextValue::NotRecorded(reason(NO_LINKED_CHARACTER)));
        };
        if characters.len() != 1 {
            return Cell::Text(TextValue::NotRecorded(reason(MULTIPLE_CHARACTERS)));
        }
        let character = *characters.iter().next().expect("single linked character");
        let ordinals = match self.character_traits.get(&character) {
            Some(Ok(list)) if !list.is_empty() => list,
            Some(Ok(_)) | None => return Cell::Text(TextValue::NotApplicable(reason(NO_TRAITS))),
            Some(Err(why)) => return Cell::Text(TextValue::NotRecorded(reason(why))),
        };
        let mut shown = Vec::with_capacity(ordinals.len());
        let mut first_why: Option<String> = None;
        for &ordinal in ordinals {
            match self.definitions.leader_trait(ordinal) {
                Ok(Some(tr)) => match self.names.text(&tr.token) {
                    TextValue::Known(t) => shown.push(t.as_str().to_owned()),
                    TextValue::Partial { text, reason, .. } => {
                        shown.push(text.as_str().to_owned());
                        first_why.get_or_insert_with(|| reason.as_str().to_owned());
                    }
                    TextValue::NotRecorded(why) | TextValue::NotApplicable(why) | TextValue::Pending(why) => {
                        first_why.get_or_insert_with(|| why.as_str().to_owned());
                    }
                },
                Ok(None) => {
                    first_why.get_or_insert_with(|| format!("Trait {ordinal} is absent from recorded leader traits"));
                }
                Err(why) => {
                    first_why.get_or_insert(why);
                }
            }
        }
        let joined = shown.join(", ");
        match (Text::new(joined.as_str()), first_why) {
            (Ok(text), None) => Cell::Text(TextValue::Known(text)),
            (Ok(text), Some(why)) => Cell::Text(TextValue::Partial { text, reason: reason(&why), bound: Bound::Partial }),
            (Err(_), Some(why)) => Cell::Text(TextValue::NotRecorded(reason(&why))),
            (Err(_), None) => Cell::Text(TextValue::NotApplicable(reason(NO_TRAITS))),
        }
    }

    fn operation_name(&self, operation: Option<u64>, operations: &In<'_>, tokens: &In<'_>) -> TextValue {
        let Some(op_id) = operation.filter(|&id| id != 0) else {
            return TextValue::NotRecorded(reason(NO_OPERATION_ID));
        };
        if let Some(why) = &self.operations_refusal {
            return TextValue::NotRecorded(reason(why));
        }
        let Some(slot) = operations.find(u128::from(op_id)) else {
            return TextValue::NotRecorded(reason(&format!("Operations lacks operation {op_id} at this hour")));
        };
        let Some(def_token) = operations.number(self.operation_field, slot).and_then(|v| u32::try_from(v).ok()) else {
            return TextValue::NotRecorded(reason(&format!("Operation {op_id} has no recorded definition token")));
        };
        match self.lexicon.spelling(tokens, def_token) {
            Ok(Some(spelling)) => match self.definitions.operation(spelling) {
                Ok(Some(def)) => self.names.text(&def.name_key),
                Ok(None) => TextValue::NotRecorded(reason(&format!("Operation {spelling} is absent from recorded content"))),
                Err(why) => TextValue::NotRecorded(reason(&why)),
            },
            Ok(None) => TextValue::NotRecorded(reason(&format!("Lexical tokens lack operation definition token {def_token}"))),
            Err(why) => TextValue::NotRecorded(reason(&why)),
        }
    }

    fn captured_name(&mut self, capturer: Option<u32>, captured_hour: Option<i32>, at_hour: i32, holders: &Holders) -> TextValue {
        let capturer_text: Result<(String, Option<String>), String> = match capturer {
            None => Err(CAPTURER_NOT_RECORDED.to_owned()),
            Some(id) => match Self::roster_slot(holders, id).and_then(|slot| holders.country(slot)) {
                Some(country) => match &country.cells[0] {
                    Cell::Text(TextValue::Known(t)) => Ok((t.as_str().to_owned(), None)),
                    Cell::Text(TextValue::Partial { text, reason, .. }) => Ok((text.as_str().to_owned(), Some(reason.as_str().to_owned()))),
                    _ => Err(CAPTURER_UNHELD.to_owned()),
                },
                None => Err(CAPTURER_UNHELD.to_owned()),
            },
        };
        let mut partial_why: Option<String> = None;
        let line: Result<String, String> = capturer_text.and_then(|(name, why)| {
            partial_why = why;
            match self.names.format("OPERATIVE_CAPTURED_BY", &[("CAPTURER", Arg::Text(&name))]) {
                Ok(Some(rendered)) if !rendered.trim().is_empty() => Ok(rendered),
                Ok(_) => Err("OPERATIVE_CAPTURED_BY is absent from recorded names".to_owned()),
                Err(err) => Err(err),
            }
        });
        let duration: Result<String, String> = match captured_hour {
            None | Some(NULL_CAPTURE_HOUR) => Err(NO_CAPTURE_DATE.to_owned()),
            Some(captured_hour) => {
                let days = self.capture_days.get_or_insert_with(|| self.definitions.define_i32("NOperatives", "OPERATIVE_CAPTURE_DURATION_IN_DAYS"));
                match days {
                    Ok(days) => {
                        let (remaining, _) = capture_progress(captured_hour, at_hour, *days);
                        match self.names.format("DURATION_DAYS", &[("NUM", Arg::Int(remaining))]) {
                            Ok(Some(rendered)) if !rendered.trim().is_empty() => Ok(rendered),
                            Ok(_) => Err("DURATION_DAYS is absent from recorded names".to_owned()),
                            Err(err) => Err(err),
                        }
                    }
                    Err(why) => Err(why.clone()),
                }
            }
        };
        match (line, duration) {
            (Ok(line), Ok(dur)) => {
                let combined = format!("{line} ({dur})");
                match (Text::new(combined.as_str()), partial_why) {
                    (Ok(text), None) => TextValue::Known(text),
                    (Ok(text), Some(why)) => TextValue::Partial { text, reason: reason(&why), bound: Bound::Partial },
                    (Err(_), _) => TextValue::NotRecorded(reason(CAPTURE_TEXT)),
                }
            }
            (Ok(line), Err(dur_why)) => match Text::new(line.as_str()) {
                Ok(text) => TextValue::Partial { text, reason: reason(&dur_why), bound: Bound::Partial },
                Err(_) => TextValue::NotRecorded(reason(&dur_why)),
            },
            (Err(line_why), Ok(dur)) => match Text::new(dur.as_str()) {
                Ok(text) => TextValue::Partial { text, reason: reason(&line_why), bound: Bound::Partial },
                Err(_) => TextValue::NotRecorded(reason(&line_why)),
            },
            (Err(line_why), Err(dur_why)) => TextValue::NotRecorded(reason(&format!("{line_why}; {dur_why}"))),
        }
    }

    fn mission_cell(&mut self, member: &Member, at_hour: i32, holders: &Holders, operations: &In<'_>, tokens: &In<'_>) -> TextValue {
        match member.assignment {
            OPERATION => self.operation_name(member.operation, operations, tokens),
            CAPTURED => self.captured_name(member.capturer, member.captured_hour, at_hour, holders),
            _ => mission(member.assignment, member.variant, member.cooldown, &self.names),
        }
    }

    fn target(holders: &Holders, raw: Option<u32>) -> (Cell, Cell) {
        let Some(raw) = raw else { return (Cell::Empty, Cell::Empty) };
        let holding = holders.holding();
        match holding.slots_of_id(raw).find(|&s| holding.held(s)).and_then(|slot| holders.country(slot)) {
            Some(country) => (country.cells[0].clone(), country.cells[2].clone()),
            None => (Cell::Text(TextValue::NotRecorded(reason(TARGET_UNHELD))), Cell::Empty),
        }
    }

    fn capture(member: &Member, holders: &Holders) -> [Cell; 2] {
        if member.assignment != CAPTURED {
            return [Cell::Empty, Cell::Empty];
        }
        let not = |why: &str| Cell::Text(TextValue::NotRecorded(reason(why)));
        let captor = match member.capturer {
            None => not(CAPTURER_NOT_RECORDED),
            Some(id) => Self::roster_slot(holders, id).and_then(|slot| holders.country(slot)).map_or_else(|| not(CAPTURER_UNHELD), |country| country.cells[0].clone()),
        };
        let day = match member.captured_hour {
            None | Some(NULL_CAPTURE_HOUR) => not(NO_CAPTURE_DATE),
            Some(hour) => Text::new(widget_data::date::format_day(hour).as_str()).map_or_else(|_| not(NO_CAPTURE_DATE), |day| Cell::Text(TextValue::Known(day))),
        };
        [captor, day]
    }

    fn skill_cells(&self, member: &Member) -> [Cell; 2] {
        let not = |why: &str| [Cell::Value(Value::NotRecorded(reason(why))), Cell::Text(TextValue::NotRecorded(reason(why)))];
        let Some(skill) = member.skill.and_then(|skill| i32::try_from(skill).ok()) else {
            return not(SKILL_NOT_RECORDED);
        };
        let (progress, line) = match self.definitions.leader_skill_cost(skill, OPERATIVE_CATEGORY) {
            Err(why) => return not(&why),
            Ok(Some(cost)) => {
                let Some(raw) = member.experience else { return not(EXPERIENCE_NOT_RECORDED) };
                let progress = skill_progress(raw, cost);
                let shown = Fixed::new(i128::from(progress), 3).map_or_else(|_| Value::NotRecorded(reason(EXPERIENCE_NOT_RECORDED)), Value::known);
                (shown, self.names.format("LEADER_SKILL_WITH_PROGRESS", &[("SKILL", Arg::Int(skill)), ("PROGRESS", Arg::Fixed5(progress))]))
            }
            Ok(None) => (Value::NotApplicable(reason(AT_HIGHEST_SKILL)), self.names.format("LEADER_SKILL_AT_CAP", &[("SKILL", Arg::Int(skill))])),
        };
        let line = match line {
            Ok(Some(line)) if !line.trim().is_empty() => text(&line),
            Ok(_) => TextValue::NotRecorded(reason(SKILL_LINE_ABSENT)),
            Err(why) => TextValue::NotRecorded(reason(&why)),
        };
        [Cell::Value(progress), Cell::Text(line)]
    }

    fn days_left(&mut self, member: &Member, at_hour: i32) -> Cell {
        let remaining = match member.assignment {
            CAPTURED => match member.captured_hour {
                None | Some(NULL_CAPTURE_HOUR) => Err(NO_CAPTURE_DATE.to_owned()),
                Some(captured_hour) => match self.capture_days.get_or_insert_with(|| self.definitions.define_i32("NOperatives", "OPERATIVE_CAPTURE_DURATION_IN_DAYS")) {
                    Ok(days) => Ok(capture_progress(captured_hour, at_hour, *days).0),
                    Err(why) => Err(why.clone()),
                },
            },
            COOLDOWN => match (member.cooldown.and_then(|kind| u32::try_from(kind).ok()), member.cooldown_dates) {
                (Some(kind), Some((_, end))) => Ok(cooldown_remaining(kind, end, at_hour)),
                _ => Err(COOLDOWN_DATES_NOT_RECORDED.to_owned()),
            },
            _ => return Cell::Empty,
        };
        let shown = remaining.and_then(|days| match self.names.format("DURATION_DAYS", &[("NUM", Arg::Int(days))]) {
            Ok(Some(rendered)) if !rendered.trim().is_empty() => Ok(rendered),
            Ok(_) => Err("DURATION_DAYS is absent from recorded names".to_owned()),
            Err(why) => Err(why),
        });
        Cell::Text(shown.map_or_else(|why| TextValue::NotRecorded(reason(&why)), |days| text(&days)))
    }

    fn roster_slot(holders: &Holders, roster: u32) -> Option<u32> {

        let holding = holders.holding();
        holding.slots_of_id(roster).find(|&s| holding.held(s))
    }

    fn row(&mut self, key: u128, at_hour: i32, holders: &Holders, portraits: &In<'_>, operations: &In<'_>, tokens: &In<'_>) {
        let Some(member) = self.members.get(&key).cloned() else {
            self.shown.remove(key);
            return;
        };
        let Some(country) = Self::roster_slot(holders, member.roster).and_then(|slot| holders.country(slot)) else {
            self.shown.remove(key);
            return;
        };
        let (target, target_art) = Self::target(holders, member.target);
        let traits = self.traits(member.id);
        let mission_text = self.mission_cell(&member, at_hour, holders, operations, tokens);
        let [progress, experience] = self.skill_cells(&member);
        let mut cells = vec![
            Cell::Text(member.name.clone()),
            self.portrait(member.id, portraits),
            Cell::Value(match member.skill {
                Some(v) => Value::known(Fixed::from(v)),
                None => Value::NotRecorded(reason(SKILL_NOT_RECORDED)),
            }),
            progress,
            experience,
            traits,
            Cell::Text(mission_text),
            target,
            target_art,
            Cell::Text(state(member.assignment)),
        ];
        cells.extend(Self::capture(&member, holders));
        cells.push(self.days_left(&member, at_hour));
        self.shown.set(key, RowKey::new(format!("{}/{}", country.key.as_str(), member.id)), cells);
    }

    fn population(&self, holders: &Holders) -> Population {
        let unplaced = self.members.values().filter(|m| Self::roster_slot(holders, m.roster).is_none()).count();
        Population { refused: (unplaced > 0).then(|| reason(UNPLACED_WHY)), unplaced: u32::try_from(unplaced).unwrap_or(u32::MAX), breakdown: None }
    }
}

impl Fold for Operatives {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let (holders, members, characters, portraits, operations, tokens) = (at.input(0), at.input(2), at.input(3), at.input(4), at.input(5), at.input(6));
        self.lexicon.hour(&tokens);
        let mut dirty: BTreeSet<u128> = BTreeSet::new();
        let mut linked: BTreeSet<u64> = BTreeSet::new();
        let mut all = held.renamed() || held.whole() || members.moved || holding.version() != self.seen;
        self.seen = holding.version();

        if members.complete() {
            if members.whole || members.moved {
                self.members = members.rows().into_iter().filter_map(|(slot, key)| Some((key, self.read_member(&members, slot, key)?))).collect();
                all = true;
            } else {
                for &(_, key) in members.deleted() {
                    if self.members.remove(&key).is_some() {
                        dirty.insert(key);
                    }
                }
                for (slot, key) in members.touched() {
                    let next = self.read_member(&members, slot, key);
                    if self.members.get(&key) != next.as_ref() {
                        match next {
                            Some(member) => self.members.insert(key, member),
                            None => self.members.remove(&key),
                        };
                        dirty.insert(key);
                    }
                }
            }
        }

        if characters.complete() {
            if characters.whole || characters.moved {
                self.links.clear();
                self.characters.clear();
                self.character_traits.clear();
                for (slot, key) in characters.rows() {
                    let entry = self.read_link(&characters, slot);
                    self.link(key as u32, entry, &mut linked);
                }
                all = true;
            } else {
                for &(_, key) in characters.deleted() {
                    self.link(key as u32, None, &mut linked);
                }
                for (slot, key) in characters.touched() {
                    let entry = self.read_link(&characters, slot);
                    let prev_ref = self.characters.get(&(key as u32)).copied();
                    let prev_traits = self.character_traits.get(&(key as u32));
                    let same = match (&entry, prev_ref, prev_traits) {
                        (Some((r, t)), Some(pr), Some(pt)) => *r == pr && t == pt,
                        (None, None, None) => true,
                        _ => false,
                    };
                    if !same {
                        self.link(key as u32, entry, &mut linked);
                    }
                }
            }
        } else if characters.moved {
            self.links.clear();
            self.characters.clear();
            self.character_traits.clear();
            all = true;
        }

        let characters_refusal = (!characters.complete()).then(|| characters.refusal(TableId::CharacterOperatives));
        if characters_refusal != self.characters_refusal {
            self.characters_refusal = characters_refusal;
            all = true;
        }
        let refusal = if !characters.complete() {
            Some(characters.refusal(TableId::CharacterOperatives))
        } else if !portraits.complete() {
            Some(portraits.refusal(TableId::CharacterPortraits))
        } else {
            None
        };
        if refusal != self.portraits_refusal {
            self.portraits_refusal = refusal;
            all = true;
        }
        let ops_refusal = (!operations.complete()).then(|| operations.refusal(TableId::Operations));
        let ops_changed = ops_refusal != self.operations_refusal || !operations.quiet() || operations.moved || !tokens.quiet() || tokens.moved;
        self.operations_refusal = ops_refusal;

        let capture_day = at.hour.wrapping_sub(HOUR_EPOCH) / HOURS_PER_DAY;
        let capture_day_changed = self.last_capture_day != Some(capture_day);
        self.last_capture_day = Some(capture_day);

        if !all && portraits.complete() {
            let touched: BTreeSet<u32> = portraits.touched().into_iter().chain(portraits.deleted().iter().copied()).map(|(_, key)| key as u32).collect();
            linked.extend(touched.iter().filter_map(|c| self.characters.get(c)));
        }

        let why = holding
            .refused()
            .map(str::to_owned)
            .or_else(|| (!members.complete()).then(|| format!("Operatives are not known at this hour: {}", members.refusal(TableId::OperativeMemberships))));
        if let Some(why) = why {
            if !self.refused || members.moved || holders.moved {
                self.shown.clear();
                self.shown.populate(Population::default());
                self.shown.refuse(Some(Arc::from(why)));
                self.refused = true;
                self.counted = false;
            }
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
            all = true;
        }
        if all || !dirty.is_empty() || !self.counted {
            let population = self.population(held);
            self.shown.populate(population);
            self.counted = true;
        }
        if all {
            dirty.extend(self.shown.ids());
            dirty.extend(self.members.keys().copied());
        } else {
            if !linked.is_empty() {
                dirty.extend(self.members.iter().filter(|(_, m)| linked.contains(&m.id)).map(|(&k, _)| k));
            }
            if ops_changed {
                dirty.extend(self.members.iter().filter(|(_, m)| m.assignment == OPERATION).map(|(&k, _)| k));
            }
            if capture_day_changed {
                dirty.extend(self.members.iter().filter(|(_, m)| m.assignment == CAPTURED).map(|(&k, _)| k));
            }
            dirty.extend(self.members.iter().filter(|(_, m)| m.assignment == COOLDOWN).map(|(&k, _)| k));
        }
        for key in dirty {
            self.row(key, at.hour, held, &portraits, &operations, &tokens);
        }
    }

    fn gap(&mut self, why: &str) {
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        *self = Operatives::new(Arc::clone(&self.names), Arc::clone(&self.definitions));
        shown.clear();
        shown.populate(Population::default());
        shown.refuse(Some(Arc::from(why)));
        self.shown = shown;
        self.refused = true;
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
}
