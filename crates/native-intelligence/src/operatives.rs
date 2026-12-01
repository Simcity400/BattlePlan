use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use game_model::operatives::{ACTIVE_ROSTER, CAPTURED, COOLDOWN, MISSION, OPERATION, OPERATIVE_CATEGORY, OPERATIVE_ROLE, cooldown_key, mission_key, terminal};
use replay_data::rows::{CharacterPortrait, PORTRAIT_LARGE, TableId, portrait_entry};
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Bound, Fixed, Format, Text, TextValue, Value};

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
            "mission",
            CellKind::Text,
            "The operative's mission or cooldown, from the recording's names; not recorded naming why where the text needs formatting, content definitions or a value the recording lacks",
        )
        .label("Mission"),
        ColumnSpec::new("target", CellKind::Text, "The country the operative works in, as the census records it; empty where none is known").label("Target"),
        ColumnSpec::new("target-art", CellKind::Art, "The target country's recorded flag chain"),
        ColumnSpec::new("state", CellKind::Text, "Captured, Cooling down, On mission or In operation, from the recorded assignment").label("State"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or OperativeMemberships is not complete; portraits are empty while CharacterOperatives or CharacterPortraits is not complete; operatives whose roster country no slot holds are counted as not placed",
};

const MEMBER_FIELDS: [&str; 6] = ["assignment", "skill", "action_variant", "target_country", "name", "cooldown_kind"];
const CHARACTER_FIELDS: [&str; 3] = ["reference", "resolved", "category"];
const PORTRAIT_FIELDS: [&str; 1] = ["portraits"];

pub static DATASET: Dataset = Dataset {
    descriptor: &OPERATIVES,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::OperativeMemberships, columns: &MEMBER_FIELDS, keyed: false },
        Input { table: TableId::CharacterOperatives, columns: &CHARACTER_FIELDS, keyed: false },
        Input { table: TableId::CharacterPortraits, columns: &PORTRAIT_FIELDS, keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Operatives::new(Arc::clone(&facts.names)), facts, DATASET.inputs),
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
}

fn columns() -> Vec<Column> {
    OPERATIVES
        .columns
        .iter()
        .map(|c| match c.kind {
            CellKind::Value => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

fn text(value: &str) -> TextValue {
    Text::new(value).map_or_else(|_| TextValue::NotRecorded(reason(NAME_NOT_RECORDED)), TextValue::Known)
}

fn operative_name(raw: Option<&[u8]>, names: &Names) -> TextValue {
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
    shown: Shown<u128>,
    members: BTreeMap<u128, Member>,
    links: HashMap<u64, BTreeSet<u32>>,
    characters: HashMap<u32, u64>,
    member_fields: [usize; 6],
    character_fields: [usize; 3],
    portrait_field: usize,
    portraits_refusal: Option<String>,
    refused: bool,
    seen: u64,
    counted: bool,
}

impl Operatives {
    pub fn new(names: Arc<Names>) -> Self {
        Self {
            names,
            shown: Shown::new(columns()),
            members: BTreeMap::new(),
            links: HashMap::new(),
            characters: HashMap::new(),
            member_fields: MEMBER_FIELDS.map(|f| fold::column(TableId::OperativeMemberships, f)),
            character_fields: CHARACTER_FIELDS.map(|f| fold::column(TableId::CharacterOperatives, f)),
            portrait_field: fold::column(TableId::CharacterPortraits, PORTRAIT_FIELDS[0]),
            portraits_refusal: None,
            refused: false,
            seen: u64::MAX,
            counted: false,
        }
    }

    fn read_member(&self, at: &In<'_>, slot: u32, key: u128) -> Option<Member> {
        let [assignment, skill, variant, target, name, cooldown] = self.member_fields;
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
        })
    }

    fn link(&mut self, character: u32, reference: Option<u64>, dirty: &mut BTreeSet<u64>) {
        if let Some(old) = self.characters.remove(&character) {
            if let Some(set) = self.links.get_mut(&old) {
                set.remove(&character);
                if set.is_empty() {
                    self.links.remove(&old);
                }
            }
            dirty.insert(old);
        }
        if let Some(reference) = reference {
            self.characters.insert(character, reference);
            self.links.entry(reference).or_default().insert(character);
            dirty.insert(reference);
        }
    }

    fn read_link(&self, at: &In<'_>, slot: u32) -> Option<u64> {
        let [reference, resolved, category] = self.character_fields;
        let resolved = at.number(resolved, slot).is_some_and(|v| v != 0);
        let operative = at.number(category, slot).is_some_and(|v| v == i64::from(OPERATIVE_CATEGORY));
        (resolved && operative).then(|| at.number(reference, slot).map(|v| v as u64)).flatten()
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

    fn target(holders: &Holders, raw: Option<u32>) -> (Cell, Cell) {
        let Some(raw) = raw else { return (Cell::Empty, Cell::Empty) };
        let holding = holders.holding();
        match holding.slots_of_id(raw).find(|&s| holding.held(s)).and_then(|slot| holders.country(slot)) {
            Some(country) => (country.cells[0].clone(), country.cells[2].clone()),
            None => (Cell::Text(TextValue::NotRecorded(reason(TARGET_UNHELD))), Cell::Empty),
        }
    }

    fn roster_slot(holders: &Holders, roster: u32) -> Option<u32> {
        let holding = holders.holding();
        holding.slots_of_id(roster).find(|&s| holding.held(s))
    }

    fn row(&mut self, key: u128, holders: &Holders, portraits: &In<'_>) {
        let Some(member) = self.members.get(&key) else {
            self.shown.remove(key);
            return;
        };
        let Some(country) = Self::roster_slot(holders, member.roster).and_then(|slot| holders.country(slot)) else {
            self.shown.remove(key);
            return;
        };
        let (target, target_art) = Self::target(holders, member.target);
        let cells = vec![
            Cell::Text(member.name.clone()),
            self.portrait(member.id, portraits),
            Cell::Value(match member.skill {
                Some(v) => Value::known(Fixed::from(v)),
                None => Value::NotRecorded(reason(SKILL_NOT_RECORDED)),
            }),
            Cell::Text(mission(member.assignment, member.variant, member.cooldown, &self.names)),
            target,
            target_art,
            Cell::Text(state(member.assignment)),
        ];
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
        let (holders, members, characters, portraits) = (at.input(0), at.input(2), at.input(3), at.input(4));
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
                for (slot, key) in characters.rows() {
                    let reference = self.read_link(&characters, slot);
                    self.link(key as u32, reference, &mut linked);
                }
                all = true;
            } else {
                for &(_, key) in characters.deleted() {
                    self.link(key as u32, None, &mut linked);
                }
                for (slot, key) in characters.touched() {
                    let reference = self.read_link(&characters, slot);
                    if self.characters.get(&(key as u32)) != reference.as_ref() {
                        self.link(key as u32, reference, &mut linked);
                    }
                }
            }
        } else if characters.moved {
            self.links.clear();
            self.characters.clear();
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
        } else if !linked.is_empty() {
            dirty.extend(self.members.iter().filter(|(_, m)| linked.contains(&m.id)).map(|(&k, _)| k));
        }
        for key in dirty {
            self.row(key, held, &portraits);
        }
    }

    fn gap(&mut self, why: &str) {
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        *self = Operatives::new(Arc::clone(&self.names));
        shown.clear();
        shown.populate(Population::default());
        shown.refuse(Some(Arc::from(why)));
        self.shown = shown;
        self.refused = true;
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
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
}
