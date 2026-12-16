use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::Facts;
use dataset::rows::{Population, reason};
use dataset::uncounted::Uncounted;
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Shape, Shown, State};
use game_model::leader_career::{KIND_ARMY, KIND_NAVY, LeaderRank, components_sum, leader_rank_cmp};
use replay_data::rows::TableId;
use views::{Choices, Followed, OptionKind, OptionSpec, Unset};
use widget_data::model::{Cell, Codec, CodecError, Column, Reader, RowKey, Writer};
use widget_data::{Fixed, Format, TextValue, Value};

use crate::leaders::{BattleBank, COMBAT_SIDES, LEADER_FIELDS, Leader, Person, Standing, read_leader, battle_columns, battle_counts, battles_joined, hold_battles, person, person_of, portrait_key, portrait_of, side_columns};

pub const COUNTRY: ColumnSpec = ColumnSpec::new("country", CellKind::Text, "The tag of the country the commander last served").label("Country");
pub const KIND: ColumnSpec = ColumnSpec::new("kind", CellKind::Value, "1 for an army commander, 2 for a navy commander").label("Force");
pub const SERVING: ColumnSpec = ColumnSpec::new("serving", CellKind::Value, "1 while serving and shown by the game: its role has no visible trigger, or an empty one, or it commands a formation; 2 while present in UnitLeaders but withheld because its role's visible trigger decides whether the game shows it, its visibility was not recorded, or no slot holds its country, 0 when no longer serving").label("Serving");
pub const SKILL: ColumnSpec = ColumnSpec::new("skill", CellKind::Value, "The commander's skill level at this hour").label("Skill");
pub const WON: ColumnSpec = ColumnSpec::new("won", CellKind::Value, "Battles won since the branch began, across loads: LeaderBattleTotals.won of this run added to what earlier runs handed over at each carried join, at least, naming the hours, when a join missed hours or the run's first hour").label("Won");
pub const FOUGHT: ColumnSpec = ColumnSpec::new("fought", CellKind::Value, "Battles fought since the branch began, across loads: LeaderBattleTotals.fought of this run added to what earlier runs handed over at each carried join, and to the land and naval combats the commander led when the branch began, at least, naming the hours, when a join missed hours or the run's first hour").label("Fought");
pub const COMPONENTS_SUM: ColumnSpec = ColumnSpec::new("components-sum", CellKind::Value, "Sum of the commander's four skill components").label("Components");

pub const CHARACTER: ColumnSpec = ColumnSpec::new("character", CellKind::Value, "The commander's character id (UnitLeaders.character_id), as Characters, AdvisorRoles and politics.advisor-modifiers key the character");

pub const COLUMNS: [ColumnSpec; 10] = [NAME, ART, COUNTRY, KIND, SERVING, SKILL, WON, FOUGHT, COMPONENTS_SUM, CHARACTER];

pub static LEADER_CHOICES: Descriptor = Descriptor {
    name: "land.leader-choices",
    version: 6,
    title: "Commander choices",
    shape: Shape::Table,
    key: "One row per army or navy commander observed up to this hour, keyed by its recorded 64-bit leader reference, carrying its latest name, portrait, country tag, serving state and ranking figures",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while UnitLeaders is not complete or who holds each tag is not known; missing Characters, CharacterPortraits or LeaderBattleTotals withholds only the name, portrait or battle counts",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &LEADER_CHOICES,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::UnitLeaders, columns: &LEADER_FIELDS, keyed: true },
        Input { table: TableId::Characters, columns: &crate::leaders::CHARACTER_FIELDS, keyed: true },
        Input { table: TableId::CharacterPortraits, columns: &["portraits"], keyed: true },
        Input { table: TableId::LeaderBattleTotals, columns: &["fought", "won", "lost"], keyed: true },
        COMBAT_SIDES[0],
        COMBAT_SIDES[1],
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
    label: "Commander",
    kind: OptionKind::Row(&COMMANDER_CHOICES),
};

fn base_tag(text: &str) -> &str {
    text.split_once('#').map_or(text, |(tag, _)| tag)
}

fn whole_i64(cell: &Cell) -> Option<i64> {
    cell.value().and_then(Value::measured).and_then(|f| i64::try_from(f.trunc()).ok())
}

pub const NO_COMMANDER: &str = "No Serving Army Commander";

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
    Ok(best.map_or_else(|| Followed::Absent(widget_data::body::Why::phrase(NO_COMMANDER)), |(_, key)| Followed::Row(key.to_owned())))
}

fn integer(n: i64) -> Value {
    Value::known(Fixed::integer(i128::from(n)))
}

const NOT_SERVING: &str = "This commander is not serving at this hour";
const SKILL_MISSING: &str = "The commander's skill was not recorded at this hour";
const NO_OWNER: &str = "This commander's country is not known at this hour";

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
const DEAD_KEYED: u8 = handover::OWN + 5;
const REFUSED_ALIVE: u8 = handover::OWN + 6;
const UNCOUNTED: u8 = handover::OWN + 7;

fn put_name_key(key: &NameKey, w: &mut Writer) {
    key.put(w);
}

fn name_key_of(r: &mut Reader<'_>) -> Result<NameKey, CodecError> {
    NameKey::take(r)
}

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
    character: [usize; 2],
    portraits: usize,
    battles: [usize; 3],
    sides: [usize; 2],
    bank: BattleBank,
    uncounted: Uncounted,
    refused: bool,
    seen: u64,
    told: handover::Scalars,
    keyed: Keyed,
    dead_keyed: Kept<u64, NameKey>,
    unread_look: bool,
    kept_alive: bool,
}

const NO_CHARACTER_KEY: u8 = 0;
pub(crate) const NO_PORTRAIT: u8 = 1;
const UNKEPT: u8 = 2;
const UNREAD: u8 = 3;
const STORED: u8 = 4;

pub(crate) fn token_key(character: Option<Person<'_>>) -> NameKey {
    match character {
        None => NameKey::Code(NO_CHARACTER_KEY),
        Some(Person { name, .. }) if !name.is_empty() => NameKey::List(vec![NameKey::Code(STORED), NameKey::Bytes(name.into())]),
        Some(Person { token, .. }) => NameKey::Bytes(token.into()),
    }
}

pub(crate) fn unread_name(why: &str) -> (TextValue, NameKey) {
    (TextValue::NotRecorded(reason(why)), NameKey::List(vec![NameKey::Code(UNREAD), NameKey::Recorded(Arc::from(why))]))
}

pub fn commander_name(names: &Names, key: &NameKey) -> Option<TextValue> {
    match key {
        NameKey::Code(NO_CHARACTER_KEY) => Some(person(names, None)),
        NameKey::Bytes(token) => Some(person(names, Some(Person { name: &[], token }))),
        NameKey::List(unread) => match unread.as_slice() {
            [NameKey::Code(UNREAD), NameKey::Recorded(why)] => Some(TextValue::NotRecorded(reason(why))),
            [NameKey::Code(STORED), NameKey::Bytes(name)] => Some(person(names, Some(Person { name, token: &[] }))),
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
            shown: Shown::compact(columns),
            active: HashMap::new(),
            by_character: HashMap::new(),
            remembered: Kept::new(),
            fields: LEADER_FIELDS.map(|f| fold::column(TableId::UnitLeaders, f)),
            character: crate::leaders::character_columns(),
            portraits: fold::column(TableId::CharacterPortraits, "portraits"),
            battles: battle_columns(),
            sides: side_columns(),
            bank: BattleBank::default(),
            uncounted: Uncounted::new(),
            refused: false,
            seen: u64::MAX,
            told: handover::Scalars::default(),
            keyed: Keyed::default(),
            dead_keyed: Kept::new(),
            unread_look: false,
            kept_alive: false,
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.bool(self.refused))
    }

    fn alive_blob(&self) -> Vec<u8> {
        let alive: Vec<(u64, &Remembered, Option<std::borrow::Cow<'_, [u8]>>)> = self
            .remembered
            .iter()
            .filter(|(_, r)| r.serving != 0)
            .map(|(&id, r)| (id, r, self.keyed.get_bytes(&RowKey::new(id.to_string()))))
            .collect();
        handover::bytes(|w| {
            w.usize(alive.len());
            for (id, r, key) in alive {
                w.u64(id);
                put_remembered(r, w);
                w.opt(&key, |w, k| w.bytes.extend_from_slice(k.as_ref()));
            }
        })
    }

    fn read(&self, table: &In<'_>, slot: u32) -> Leader {
        read_leader(table, &self.fields, slot)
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
            let row = RowKey::new(handle.to_string());
            if let Some(key) = self.keyed.get(&row)
                && self.dead_keyed.get(&handle) != Some(&key)
            {
                self.dead_keyed.insert(handle, key);
            }
            if (changed || force_write)
                && let Some(prev) = self.remembered.get(&handle)
            {
                self.shown.set(handle, row, prev.cells());
            }
            return;
        };
        if leader.kind != KIND_ARMY && leader.kind != KIND_NAVY {
            return;
        }
        if leader.owner == fold::ZERO_COUNTRY {
            if self.remembered.remove(&handle).is_some() {
                self.shown.remove(handle);
            }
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
            let character = person_of(&characters, self.character, leader.character);
            (person(&self.names, character), token_key(character))
        } else if let Some(prev) = self.remembered.get(&handle) {
            (prev.name.clone(), kept_part(0))
        } else {
            unread_name(&characters.refused("The commander's name is"))
        };
        let (art, art_key) = match portrait_key(&at.input(4), self.portraits, leader.character, leader.kind) {
            Some(key) => (portrait_of(&key, "LD"), key),
            None => match self.remembered.get(&handle) {
                Some(prev) => (prev.art.clone(), kept_part(1)),
                None => (Cell::Empty, NameKey::Code(NO_PORTRAIT)),
            },
        };

        let [fought, won, _] = battle_counts(&self.bank, &self.uncounted, &at.input(5), self.battles, handle);
        let skill = leader.skill.map_or_else(|| Value::NotRecorded(reason(SKILL_MISSING)), integer);
        let comp = integer(components_sum(leader.components.map(|v| i32::try_from(v).unwrap_or(0))));
        let next = Remembered { name, art, country, kind: leader.kind, serving, skill, won, fought, components_sum: comp, character: leader.character };
        let changed = self.remembered.get(&handle) != Some(&next);
        self.keyed.set(&row, NameKey::List(vec![name_key, art_key]));
        self.dead_keyed.remove(&handle);
        if changed || force_write {
            self.shown.set(handle, row, next.cells());
            self.remembered.insert(handle, next);
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = true;
    }
}

impl Fold for LeaderChoices {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let (holders, leaders, characters, portraits, battles) = (at.input(0), at.input(2), at.input(3), at.input(4), at.input(5));
        self.unread_look = !characters.complete() || !portraits.complete();
        hold_battles(&mut self.bank, &battles, self.battles, (&at.input(6), &at.input(7), self.sides));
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
        let why = holding.refused().cloned().or_else(|| (!leaders.complete()).then(|| leaders.refused("Commanders are")));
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
        self.dead_keyed.settle();
        self.bank.settle();
        self.uncounted.settle();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.remembered.settle();
        self.keyed.settle();
        self.dead_keyed.settle();
        self.bank.settle();
        self.uncounted.settle();
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.remembered.settle();
        self.keyed.settle();
        self.dead_keyed.settle();
        self.bank.settle();
        self.uncounted.settle();
        self.shown.settle()
    }

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        battles_joined(&mut self.bank, &mut self.uncounted, seam);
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

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out) && self.remembered.export(REMEMBERED, out, put_remembered) && self.bank.export(BANK, out) && self.uncounted.export(UNCOUNTED, out) && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::SHOWN, REMEMBERED, BANK, BANK + 1, BANK + 2, UNCOUNTED, UNCOUNTED + 1, handover::KEYS])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the commander choices' loose fields are not one record".to_owned());
        };
        self.refused = handover::read("commander choices' fields", bytes, |r| r.bool())?;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.remembered.import(REMEMBERED, records, remembered_of)?;
        self.bank.import(BANK, records)?;
        self.uncounted.import(UNCOUNTED, records)?;
        self.keyed.import(records)?;
        self.dead_keyed.clear();
        for (&id, r) in self.remembered.iter() {
            if r.serving == 0
                && let Some(key) = self.keyed.get(&RowKey::new(id.to_string()))
            {
                self.dead_keyed.insert(id, key);
            }
        }
        self.dead_keyed.settle();
        self.kept_alive = self.refused || self.unread_look;
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let remembered = self.remembered.changed(REMEMBERED, out, put_remembered);
        let bank = self.bank.changed(BANK, out);
        let uncounted = self.uncounted.changed(UNCOUNTED, out);
        let keyed = self.keyed.changed(out);
        scalars && shown && remembered && bank && uncounted && keyed
    }

    fn reach(&self) -> Option<u32> {
        Some(1)
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        if self.refused || self.unread_look {
            out(handover::key(REFUSED_ALIVE, 0), self.alive_blob().as_slice());
        }
        self.remembered.export_by_key_where(REMEMBERED, out, put_remembered, |_, r| r.serving == 0)
            && self.dead_keyed.export_by_key(DEAD_KEYED, out, put_name_key)
            && self.bank.export_kept(BANK, out)
            && self.uncounted.export_packed(UNCOUNTED, out)
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[REMEMBERED, DEAD_KEYED, REFUSED_ALIVE, BANK, BANK + 1, BANK + 2, UNCOUNTED, UNCOUNTED + 1])?;
        self.remembered.import_by_key(REMEMBERED, records, remembered_of)?;
        self.dead_keyed.import_by_key(DEAD_KEYED, records, name_key_of)?;
        self.bank.import_kept(BANK, records)?;
        self.uncounted.import_packed(UNCOUNTED, records)?;
        for (&id, key) in self.dead_keyed.iter() {
            self.keyed.set(&RowKey::new(id.to_string()), key.clone());
        }
        let mut had_alive = false;
        for (_, bytes) in handover::of(records, REFUSED_ALIVE) {
            had_alive = true;
            let alive = handover::read("commander choices' alive state", bytes, |r| {
                let count = r.usize()?;
                let mut alive = Vec::with_capacity(count.min(4096));
                for _ in 0..count {
                    let id = r.u64()?;
                    let row = remembered_of(r)?;
                    let key = r.opt(name_key_of)?;
                    alive.push((id, row, key));
                }
                Ok(alive)
            })?;
            for (id, row, key) in alive {
                self.remembered.insert(id, row);
                if let Some(key) = key {
                    self.keyed.set(&RowKey::new(id.to_string()), key);
                }
            }
        }
        self.remembered.settle();
        self.keyed.settle();
        self.refused = true;
        self.kept_alive = had_alive;
        Ok(())
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let remembered = self.remembered.changed_by_key_where(REMEMBERED, out, put_remembered, |_, r| r.serving == 0);
        let dead_keyed = self.dead_keyed.changed_by_key(DEAD_KEYED, out, put_name_key);
        let bank = self.bank.changed_kept(BANK, out);
        let uncounted = self.uncounted.changed_packed(UNCOUNTED, out);
        let keep_alive = self.refused || self.unread_look;
        let was = std::mem::replace(&mut self.kept_alive, keep_alive);
        if !(remembered && dead_keyed && bank && uncounted) {
            return false;
        }
        if keep_alive {
            out(handover::key(REFUSED_ALIVE, 0), Some(self.alive_blob().as_slice()));
        } else if was {
            out(handover::key(REFUSED_ALIVE, 0), None);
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
