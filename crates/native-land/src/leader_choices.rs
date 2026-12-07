use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::Facts;
use dataset::rows::{Population, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Shape, Shown, State};
use game_model::leader_career::{KIND_ARMY, KIND_NAVY, LeaderRank, components_sum, leader_rank_cmp};
use replay_data::rows::TableId;
use views::{Choices, Followed, OptionKind, OptionSpec, Unset};
use widget_core::model::{Cell, Codec, CodecError, Column, Reader, RowKey, Writer};
use widget_core::{Fixed, Format, TextValue, Value};

use crate::leaders::{BattleBank, Leader, Standing, battle_columns, battle_counts, hold_battles, person, portrait_key, portrait_of};

pub const COUNTRY: ColumnSpec = ColumnSpec::new("country", CellKind::Text, "The tag of the country the commander last served").label("Country");
pub const KIND: ColumnSpec = ColumnSpec::new("kind", CellKind::Value, "1 for an army commander, 2 for a navy commander").label("Force");
pub const SERVING: ColumnSpec = ColumnSpec::new("serving", CellKind::Value, "1 while serving and eligible for automatic top-general selection, 2 while present in UnitLeaders but withheld from automatic selection, 0 when no longer serving").label("Serving");
pub const SKILL: ColumnSpec = ColumnSpec::new("skill", CellKind::Value, "The commander's skill level at this hour").label("Skill");
pub const WON: ColumnSpec = ColumnSpec::new("won", CellKind::Value, "Battles won since the branch began, across loads: LeaderBattleTotals.won of this run added to what earlier runs handed over at each carried join, at least when a join missed hours").label("Won");
pub const FOUGHT: ColumnSpec = ColumnSpec::new("fought", CellKind::Value, "Battles fought since the branch began, across loads: LeaderBattleTotals.fought of this run added to what earlier runs handed over at each carried join, at least when a join missed hours").label("Fought");
pub const COMPONENTS_SUM: ColumnSpec = ColumnSpec::new("components-sum", CellKind::Value, "Sum of the commander's four skill components").label("Components");

pub const CHARACTER: ColumnSpec = ColumnSpec::new("character", CellKind::Value, "The commander's character id (UnitLeaders.character_id), as Characters, AdvisorRoles and politics.advisor-modifiers key the character");

pub const COLUMNS: [ColumnSpec; 10] = [NAME, ART, COUNTRY, KIND, SERVING, SKILL, WON, FOUGHT, COMPONENTS_SUM, CHARACTER];

pub static LEADER_CHOICES: Descriptor = Descriptor {
    name: "land.leader-choices",
    version: 3,
    title: "Commander choices",
    shape: Shape::Table,
    key: "One row per army or navy commander observed up to this hour, keyed by its recorded 64-bit leader reference, carrying its latest name, portrait, country tag, serving state and ranking figures",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while UnitLeaders is not complete or who holds each tag is not known; missing Characters, CharacterPortraits or LeaderBattleTotals withholds only the name, portrait or battle counts",
};

const LEADER_FIELDS: [&str; 13] = [
    "owner",
    "kind",
    "category",
    "captured",
    "character_id",
    "skill_valid",
    "skill_level",
    "components[0]",
    "components[1]",
    "components[2]",
    "components[3]",
    "visibility_choice",
    "template_visibility",
];

pub static DATASET: Dataset = Dataset {
    descriptor: &LEADER_CHOICES,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::UnitLeaders, columns: &LEADER_FIELDS, keyed: true },
        Input { table: TableId::Characters, columns: &["token"], keyed: true },
        Input { table: TableId::CharacterPortraits, columns: &["portraits"], keyed: true },
        Input { table: TableId::LeaderBattleTotals, columns: &["fought", "won", "lost"], keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(LeaderChoices::new(Arc::clone(&facts.names)), facts, DATASET.inputs),
};

pub static COMMANDER_CHOICES: Choices = Choices {
    dataset: &LEADER_CHOICES,
    key: "",
    label: NAME.key,
    art: Some(ART.key),
    group: Some(COUNTRY.key),
    choose: "Choose A Commander",
    find: "Find A Commander",
    every: None,
    unset: Unset::Follow(top_commander_of),
};

pub const COMMANDER_OPTION: OptionSpec = OptionSpec {
    name: "leader",
    label: "Leader",
    kind: OptionKind::Row(&COMMANDER_CHOICES),
};

fn base_tag(text: &str) -> &str {
    text.split_once('#').map_or(text, |(tag, _)| tag)
}

fn whole_i64(cell: &Cell) -> Option<i64> {
    cell.value().and_then(Value::measured).and_then(|f| i64::try_from(f.trunc()).ok())
}

pub const NO_COMMANDER: &str = "No serving army commander at this date.";

pub fn top_commander_of(country: &str, state: &State) -> Result<Followed<String>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let t = &state.table;
    let at = |k: &str| t.column(k).ok_or_else(|| format!("land.leader-choices holds no {k} column"));
    let (name_c, country_c, kind_c, serving_c, skill_c, won_c, fought_c, sum_c) = (
        at(NAME.key)?,
        at(COUNTRY.key)?,
        at(KIND.key)?,
        at(SERVING.key)?,
        at(SKILL.key)?,
        at(WON.key)?,
        at(FOUGHT.key)?,
        at(COMPONENTS_SUM.key)?,
    );
    let wanted = base_tag(country);
    let mut best: Option<(LeaderRank<'_>, &str)> = None;
    for row in 0..t.len() {
        let Some(tag) = t.cell(row, country_c).text().and_then(TextValue::text).map(|text| base_tag(text.as_str())) else {
            continue;
        };
        if tag != wanted {
            continue;
        }
        if whole_i64(t.cell(row, kind_c)) != Some(i64::from(KIND_ARMY)) {
            continue;
        }
        if whole_i64(t.cell(row, serving_c)) != Some(1) {
            continue;
        }
        let key = t.rows()[row].key.as_str();
        let Ok(handle) = key.parse::<u64>() else { continue };
        let candidate = LeaderRank {
            skill: whole_i64(t.cell(row, skill_c)).and_then(|v| i32::try_from(v).ok()),
            won: whole_i64(t.cell(row, won_c)).and_then(|v| u64::try_from(v).ok()).unwrap_or(0),
            fought: whole_i64(t.cell(row, fought_c)).and_then(|v| u64::try_from(v).ok()).unwrap_or(0),
            components_sum: whole_i64(t.cell(row, sum_c)).unwrap_or(0),
            name: t.cell(row, name_c).text().and_then(TextValue::text).map(|text| text.as_str()),
            handle,
        };
        if best.is_none_or(|(held, _)| leader_rank_cmp(candidate, held).is_lt()) {
            best = Some((candidate, key));
        }
    }
    Ok(best.map_or_else(|| Followed::Absent(NO_COMMANDER.to_owned()), |(_, key)| Followed::Row(key.to_owned())))
}

fn integer(n: i64) -> Value {
    Value::known(Fixed::integer(i128::from(n)))
}

const NOT_SERVING: &str = "This commander is not serving at this hour";
const SKILL_MISSING: &str = "The commander's skill was not recorded at this hour";
const NO_OWNER: &str = "No slot holds the commander's country at this hour";

#[derive(Clone, Debug, PartialEq)]
struct Remembered {
    name: TextValue,
    art: Cell,
    country: TextValue,
    kind: u8,
    serving: i64,
    skill: Value,
    won: Value,
    fought: Value,
    components_sum: Value,
    character: u32,
}

impl Remembered {
    fn cells(&self) -> Vec<Cell> {
        vec![
            Cell::Text(self.name.clone()),
            self.art.clone(),
            Cell::Text(self.country.clone()),
            Cell::Value(integer(i64::from(self.kind))),
            Cell::Value(integer(self.serving)),
            Cell::Value(self.skill.clone()),
            Cell::Value(self.won.clone()),
            Cell::Value(self.fought.clone()),
            Cell::Value(self.components_sum.clone()),
            Cell::Value(integer(i64::from(self.character))),
        ]
    }
}

const SCALARS: u8 = handover::OWN;
const REMEMBERED: u8 = handover::OWN + 1;
const BANK: u8 = handover::OWN + 2;

fn put_remembered(row: &Remembered, w: &mut Writer) {
    row.name.encode(w);
    row.art.encode(w);
    row.country.encode(w);
    w.u8(row.kind);
    w.i64(row.serving);
    row.skill.encode(w);
    row.won.encode(w);
    row.fought.encode(w);
    row.components_sum.encode(w);
    w.u64(u64::from(row.character));
}

fn remembered_of(r: &mut Reader<'_>) -> Result<Remembered, CodecError> {
    Ok(Remembered {
        name: TextValue::decode(r)?,
        art: Cell::decode(r)?,
        country: TextValue::decode(r)?,
        kind: r.u8()?,
        serving: r.i64()?,
        skill: Value::decode(r)?,
        won: Value::decode(r)?,
        fought: Value::decode(r)?,
        components_sum: Value::decode(r)?,
        character: u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?,
    })
}

pub struct LeaderChoices {
    names: Arc<Names>,
    shown: Shown<u64>,
    active: HashMap<u64, Leader>,
    by_character: HashMap<u32, BTreeSet<u64>>,
    remembered: Kept<u64, Remembered>,
    fields: [usize; 13],
    character: usize,
    portraits: usize,
    battles: [usize; 3],
    bank: BattleBank,
    refused: bool,
    seen: u64,
    told: handover::Scalars,
    keyed: Keyed,
}

const NO_CHARACTER_KEY: u8 = 0;
pub(crate) const NO_PORTRAIT: u8 = 1;
const UNKEPT: u8 = 2;
const UNREAD: u8 = 3;

pub(crate) fn token_key(token: Option<&[u8]>) -> NameKey {
    token.map_or(NameKey::Code(NO_CHARACTER_KEY), |token| NameKey::Bytes(token.into()))
}

pub(crate) fn unread_name(why: &str) -> (TextValue, NameKey) {
    (TextValue::NotRecorded(reason(why)), NameKey::List(vec![NameKey::Code(UNREAD), NameKey::Recorded(Arc::from(why))]))
}

pub fn commander_name(names: &Names, key: &NameKey) -> Option<TextValue> {
    match key {
        NameKey::Code(NO_CHARACTER_KEY) => Some(person(names, None)),
        NameKey::Bytes(token) => Some(person(names, Some(token))),
        NameKey::List(unread) => match unread.as_slice() {
            [NameKey::Code(UNREAD), NameKey::Recorded(why)] => Some(TextValue::NotRecorded(reason(why))),
            _ => None,
        },
        _ => None,
    }
}

pub fn commander_art(key: &NameKey) -> Option<Cell> {
    match key {
        NameKey::Code(NO_PORTRAIT) => Some(Cell::Empty),
        NameKey::List(_) => Some(portrait_of(key, "LD")),
        _ => None,
    }
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let [name, art] = key?.list() else { return None };
    Some(Named::Cells(vec![Cell::Text(commander_name(&facts.names, name)?), commander_art(art)?]))
}

impl LeaderChoices {
    pub fn new(names: Arc<Names>) -> Self {
        let columns = COLUMNS
            .iter()
            .map(|c| match c.kind {
                CellKind::Value => Column::new(c.key, c.label).format(Format::Integer),
                _ => Column::new(c.key, c.label),
            })
            .collect();
        Self {
            names,
            shown: Shown::new(columns),
            active: HashMap::new(),
            by_character: HashMap::new(),
            remembered: Kept::new(),
            fields: LEADER_FIELDS.map(|f| fold::column(TableId::UnitLeaders, f)),
            character: fold::column(TableId::Characters, "token"),
            portraits: fold::column(TableId::CharacterPortraits, "portraits"),
            battles: battle_columns(),
            bank: BattleBank::default(),
            refused: false,
            seen: u64::MAX,
            told: handover::Scalars::default(),
            keyed: Keyed::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.bool(self.refused))
    }

    fn read(&self, table: &In<'_>, slot: u32) -> Leader {
        let n = |at: usize| table.number(self.fields[at], slot).unwrap_or(0);
        Leader {
            owner: u32::try_from(n(0)).unwrap_or(0),
            kind: u8::try_from(n(1)).unwrap_or(0),
            category: i32::try_from(n(2)).unwrap_or(-1),
            captured: n(3) != 0,
            character: u32::try_from(n(4)).unwrap_or(0),
            skill: (n(5) != 0).then(|| n(6)),
            components: [n(7), n(8), n(9), n(10)],
            scripted: n(11) != 0 || n(12) != 0,
        }
    }

    fn insert(&mut self, handle: u64, leader: Leader) -> bool {
        match self.active.insert(handle, leader) {
            Some(old) if old == leader => false,
            Some(old) => {
                if old.character != leader.character {
                    self.unindex(handle, old.character);
                    self.by_character.entry(leader.character).or_default().insert(handle);
                }
                true
            }
            None => {
                self.by_character.entry(leader.character).or_default().insert(handle);
                true
            }
        }
    }

    fn unindex(&mut self, handle: u64, character: u32) {
        if let Some(set) = self.by_character.get_mut(&character) {
            set.remove(&handle);
            if set.is_empty() {
                self.by_character.remove(&character);
            }
        }
    }

    fn update_row(&mut self, handle: u64, held: &Holders, at: &Hour<'_>, force_write: bool) {
        let Some(leader) = self.active.get(&handle).copied() else {
            let Some(prev) = self.remembered.get(&handle) else {
                return;
            };
            let not_serving = Value::NotRecorded(reason(NOT_SERVING));
            let changed = prev.serving != 0 || prev.skill != not_serving;
            if changed && let Some(prev) = self.remembered.get_mut(&handle) {
                prev.serving = 0;
                prev.skill = not_serving;
            }
            if (changed || force_write)
                && let Some(prev) = self.remembered.get(&handle)
            {
                self.shown.set(handle, RowKey::new(handle.to_string()), prev.cells());
            }
            return;
        };
        if leader.kind != KIND_ARMY && leader.kind != KIND_NAVY {
            return;
        }
        let holding = held.holding();
        let placed = holding.slots_of_id(leader.owner).filter(|&slot| holding.held(slot)).find_map(|slot| held.country(slot));
        let country = match placed {
            Some(country) => match &country.cells[3] {
                Cell::Text(tv) => tv.clone(),
                _ => TextValue::NotRecorded(reason(NO_OWNER)),
            },
            None => TextValue::NotRecorded(reason(NO_OWNER)),
        };
        let standing = leader.shown(leader.kind);
        let serving = if standing == Standing::Shown && placed.is_some() { 1 } else { 2 };
        let characters = at.input(3);
        let row = RowKey::new(handle.to_string());
        let kept = self.keyed.get(&row).map(|key| key.list().to_vec()).filter(|parts| parts.len() == 2);
        let kept_part = |at: usize| kept.as_ref().map_or(NameKey::Code(UNKEPT), |parts| parts[at].clone());
        let (name, name_key) = if characters.complete() {
            let token = characters.find(u128::from(leader.character)).map(|slot| characters.text(self.character, slot).unwrap_or_default());
            (person(&self.names, token), token_key(token))
        } else if let Some(prev) = self.remembered.get(&handle) {
            (prev.name.clone(), kept_part(0))
        } else {
            unread_name(&format!("The commander's name is not known at this hour: {}", characters.refusal(TableId::Characters)))
        };
        let (art, art_key) = match portrait_key(&at.input(4), self.portraits, leader.character, leader.kind) {
            Some(key) => (portrait_of(&key, "LD"), key),
            None => match self.remembered.get(&handle) {
                Some(prev) => (prev.art.clone(), kept_part(1)),
                None => (Cell::Empty, NameKey::Code(NO_PORTRAIT)),
            },
        };

        let [fought, won, _] = battle_counts(&self.bank, &at.input(5), self.battles, handle);
        let skill = leader.skill.map_or_else(|| Value::NotRecorded(reason(SKILL_MISSING)), integer);
        let comp = integer(components_sum(leader.components.map(|v| i32::try_from(v).unwrap_or(0))));
        let next = Remembered { name, art, country, kind: leader.kind, serving, skill, won, fought, components_sum: comp, character: leader.character };
        let changed = self.remembered.get(&handle) != Some(&next);
        self.keyed.set(&row, NameKey::List(vec![name_key, art_key]));
        if changed || force_write {
            self.shown.set(handle, row, next.cells());
            self.remembered.insert(handle, next);
        }
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }
}

impl Fold for LeaderChoices {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let (holders, leaders, characters, portraits, battles) = (at.input(0), at.input(2), at.input(3), at.input(4), at.input(5));
        hold_battles(&mut self.bank, &battles, self.battles);
        let mut dirty: BTreeSet<u64> = BTreeSet::new();
        if leaders.whole {
            self.active.clear();
            self.by_character.clear();
            for (slot, key) in leaders.rows() {
                let leader = self.read(&leaders, slot);
                self.insert(key as u64, leader);
            }
        } else {
            for &(_, key) in leaders.deleted() {
                if let Some(old) = self.active.remove(&(key as u64)) {
                    self.unindex(key as u64, old.character);
                    dirty.insert(key as u64);
                }
            }
            for (slot, key) in leaders.touched() {
                let leader = self.read(&leaders, slot);
                if self.insert(key as u64, leader) {
                    dirty.insert(key as u64);
                }
            }
        }
        for (_, key) in characters.touched().into_iter().chain(characters.deleted().iter().copied()) {
            dirty.extend(self.by_character.get(&(key as u32)).into_iter().flatten().copied());
        }
        for (_, key) in portraits.touched().into_iter().chain(portraits.deleted().iter().copied()) {
            dirty.extend(self.by_character.get(&(key as u32)).into_iter().flatten().copied());
        }
        for (_, key) in battles.touched().into_iter().chain(battles.deleted().iter().copied()) {
            dirty.insert(key as u64);
        }
        let why = holding.refused().map(str::to_owned).or_else(|| (!leaders.complete()).then(|| format!("Commanders are not known at this hour: {}", leaders.refusal(TableId::UnitLeaders))));
        if let Some(why) = why {
            if !self.refused || leaders.moved || holders.moved {
                self.refuse(&why);
            }
            return;
        }
        let was_refused = self.refused;
        let all = was_refused
            || leaders.whole
            || characters.whole
            || characters.moved
            || portraits.whole
            || portraits.moved
            || battles.whole
            || battles.moved
            || held.renamed()
            || holding.version() != self.seen;
        self.seen = holding.version();
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        if all {
            dirty.extend(self.active.keys().copied());
            dirty.extend(self.remembered.keys().copied());
            dirty.extend(self.bank.banked_keys().copied());
        }
        for handle in dirty {
            self.update_row(handle, held, at, was_refused);
        }
        self.shown.populate(Population::default());
    }

    fn gap(&mut self, why: &str) {
        self.active.clear();
        self.by_character.clear();
        self.seen = u64::MAX;
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.remembered.settle();
        self.keyed.settle();
        self.bank.settle();
        self.shown.take(out)
    }

    fn settle(&mut self) -> bool {
        self.remembered.settle();
        self.keyed.settle();
        self.bank.settle();
        self.shown.settle()
    }

    fn joined(&mut self, missed: bool) {
        self.bank.joined(missed);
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

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out) && self.remembered.export(REMEMBERED, out, put_remembered) && self.bank.export(BANK, out) && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::SHOWN, REMEMBERED, BANK, BANK + 1, BANK + 2, handover::KEYS])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the commander choices' loose fields are not one record".to_owned());
        };
        self.refused = handover::read("commander choices' fields", bytes, |r| r.bool())?;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.remembered.import(REMEMBERED, records, remembered_of)?;
        self.bank.import(BANK, records)?;
        self.keyed.import(records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let remembered = self.remembered.changed(REMEMBERED, out, put_remembered);
        let bank = self.bank.changed(BANK, out);
        let keyed = self.keyed.changed(out);
        scalars && shown && remembered && bank && keyed
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}
