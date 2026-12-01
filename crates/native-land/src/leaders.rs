use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, ParamSpec, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Fixed, Format, TextValue, Value};

pub const ARMY: u8 = 1;
pub const NAVY: u8 = 2;

pub const PARENT: ColumnSpec = ColumnSpec::new("parent", CellKind::Text, "Empty on a commander's row; on a trait row, the key of the commander holding the trait");
pub const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "The commander's name, or the trait's name, from the recording's own localisation; the key with the reason when the recording names neither").label("Commander");
pub const ART: ColumnSpec = ColumnSpec::new("art", CellKind::Art, "On a trait row, the trait's sprite (GFX_trait_ and the recorded trait token), drawn from the installed game; empty on a commander's row");
pub const RANK: ColumnSpec = ColumnSpec::new("rank", CellKind::Text, "The commander's rank as the recording's localisation names it: field marshal, general or admiral").label("Rank");
pub const COUNTRY: ColumnSpec = ColumnSpec::new("country", CellKind::Text, "The tag of the country the commander serves, as world.countries shows it (TAG, or TAG#slot where a tag is held by more than one slot)").label("Country");
pub const FLAG: ColumnSpec = ColumnSpec::new("flag", CellKind::Art, "The flag of the country the commander serves").label("Flag");
pub const TRAITS: ColumnSpec = ColumnSpec::new("traits", CellKind::Text, "Empty when the commander's traits are the trait rows beneath it; the reason when the recording does not hold its traits at the hour").label("Traits");

const fn figure(key: &'static str, label: &'static str, meaning: &'static str) -> ColumnSpec {
    ColumnSpec::new(key, CellKind::Value, meaning).label(label)
}

pub const SKILL: ColumnSpec = figure("skill", "Skill", "The commander's skill level as the game shows it");
pub const ATTACK: ColumnSpec = figure("attack", "Attack", "The commander's attack skill");
pub const DEFENSE: ColumnSpec = figure("defense", "Defense", "The commander's defense skill");
pub const THIRD: ColumnSpec = figure("third", "Planning", "The third skill: planning for an army commander, maneuvering for a navy commander");
pub const FOURTH: ColumnSpec = figure("fourth", "Logistics", "The fourth skill: logistics for an army commander, coordination for a navy commander");
pub const WON: ColumnSpec = figure("won", "Battles won", "Battles the commander won among those the recorder saw it fight in this run of the recording, counted from the run's first hour").unit("battles");
pub const LOST: ColumnSpec = figure("lost", "Battles lost", "Battles the commander lost among those the recorder saw it fight in this run of the recording, counted from the run's first hour").unit("battles");

pub const COLUMNS: [ColumnSpec; 14] = [PARENT, NAME, ART, RANK, COUNTRY, FLAG, TRAITS, SKILL, ATTACK, DEFENSE, THIRD, FOURTH, WON, LOST];

pub static LEADERS: Descriptor = Descriptor {
    name: "land.leaders",
    version: 1,
    title: "Commanders by country",
    shape: Shape::Table,
    key: "A commander's row is keyed by its recorded leader reference; each trait it holds is a row keyed by that reference and the trait's place in its list, with the commander's key as its parent. One commander row for every army (or navy) leader of a country the recording names, that is not a captured army leader and whose visibility needs no scripted condition",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[ParamSpec { name: "force", choices: &["army", "navy"], default: "army", meaning: "Whether the table holds the army's generals and field marshals or the navy's admirals" }],
    missing: "A skill, name, rank or battle count the recording does not hold is not recorded with its reason, never zero; a commander whose visibility depends on a scripted condition, or whose country no slot holds, is withheld and counted as not placed; the hour is refused, naming why, while UnitLeaders is not complete or who holds each tag is not known",
};

const LEADER_FIELDS: [&str; 13] = ["owner", "kind", "category", "captured", "character_id", "skill_valid", "skill_level", "components[0]", "components[1]", "components[2]", "components[3]", "visibility_choice", "template_visibility"];
const BATTLE_FIELDS: [&str; 2] = ["won", "lost"];

pub static DATASET: Dataset = Dataset {
    descriptor: &LEADERS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::UnitLeaders, columns: &LEADER_FIELDS, keyed: true },
        Input { table: TableId::Characters, columns: &["token"], keyed: true },
        Input { table: TableId::UnitLeaderTraits, columns: &["token"], keyed: false },
        Input { table: TableId::LeaderBattleTotals, columns: &BATTLE_FIELDS, keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |instance, facts| {
        let force = if instance.params.get("force") == Some("navy") { NAVY } else { ARMY };
        fold::lent(Leaders::new(force, Arc::clone(&facts.names)), facts, DATASET.inputs)
    },
};

pub const HIDDEN_VISIBILITY: &str = "Some commanders are not shown: whether the game shows them depends on a scripted condition this table does not evaluate";
pub const UNPLACED_OWNER: &str = "Some commanders are not shown because no slot holds their country at this hour";
const SKILL_MISSING: &str = "The commander's skill was not recorded at this hour";
const NO_CHARACTER: &str = "The commander's character is not recorded at this hour";
const AUTHORED_NAME: &str = "The commander's name comes from its character's definition, which the recording's names do not hold";
const BAD_TOKEN: &str = "The recorded trait token is not text";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Leader {
    pub owner: u32,
    pub kind: u8,
    pub category: i32,
    pub captured: bool,
    pub character: u32,
    pub skill: Option<i64>,
    pub components: [i64; 4],
    pub scripted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Shown,
    Hidden,
    Scripted,
    Unplaced,
}

impl Leader {
    pub fn shown(&self, force: u8) -> Standing {
        if self.kind != force || self.owner == 0 || (self.kind == ARMY && self.category < 2 && self.captured) {
            Standing::Hidden
        } else if self.scripted {
            Standing::Scripted
        } else {
            Standing::Shown
        }
    }
}

pub fn rank_key(kind: u8, category: i32) -> Option<&'static str> {
    match (kind, category) {
        (ARMY, 0) => Some("fm_leader"),
        (ARMY, 1) => Some("cc_leader"),
        (NAVY, 2) => Some("navy_leader"),
        _ => None,
    }
}

pub fn rank(names: &Names, kind: u8, category: i32) -> TextValue {
    match rank_key(kind, category) {
        Some(key) => names.text(key),
        None => TextValue::NotRecorded(reason(&format!("Rank category {category} is not one this table names"))),
    }
}

pub fn person(names: &Names, token: Option<&[u8]>) -> TextValue {
    match token {
        None => TextValue::NotRecorded(reason(NO_CHARACTER)),
        Some([]) => TextValue::NotRecorded(reason(AUTHORED_NAME)),
        Some(token) => match std::str::from_utf8(token) {
            Ok(key) => names.text(key),
            Err(_) => TextValue::NotRecorded(reason("The character's recorded name key is not text")),
        },
    }
}

pub fn trait_cells(names: &Names, token: &[u8], parent: &str) -> Vec<Cell> {
    let text = |t: &str| Cell::Text(TextValue::from_option(Some(t), reason("The recording gives no key")));
    let (name, art) = match std::str::from_utf8(token) {
        Ok(key) if !key.is_empty() => (Cell::Text(names.text(key)), Cell::Art(dataset::art::sprite(&format!("GFX_trait_{key}"), key))),
        _ => (Cell::Text(TextValue::NotRecorded(reason(BAD_TOKEN))), Cell::Empty),
    };
    let mut cells = vec![Cell::Empty; COLUMNS.len()];
    cells[0] = text(parent);
    cells[1] = name;
    cells[2] = art;
    cells
}

fn integer(n: i64) -> Value {
    Value::known(Fixed::integer(i128::from(n)))
}

pub struct Leaders {
    force: u8,
    names: Arc<Names>,
    shown: Shown<(u64, u64)>,
    leaders: HashMap<u64, Leader>,
    by_character: HashMap<u32, BTreeSet<u64>>,
    traits: BTreeMap<(u64, u32), Vec<u8>>,
    listed: HashMap<u64, Vec<u32>>,
    withheld: BTreeMap<u64, Standing>,
    fields: [usize; 13],
    character: usize,
    token: usize,
    battles: [usize; 2],
    refused: bool,
    seen: u64,
}

impl Leaders {
    pub fn new(force: u8, names: Arc<Names>) -> Self {
        let (third, fourth) = if force == NAVY { ("Maneuvering", "Coordination") } else { ("Planning", "Logistics") };
        let columns = COLUMNS.iter().map(|c| {
            let label = match c.key {
                "third" => third,
                "fourth" => fourth,
                _ => c.label,
            };
            match c.kind {
                CellKind::Value => Column::new(c.key, label).format(Format::Integer),
                _ => Column::new(c.key, label),
            }
        });
        Self {
            force,
            names,
            shown: Shown::new(columns.collect()),
            leaders: HashMap::new(),
            by_character: HashMap::new(),
            traits: BTreeMap::new(),
            listed: HashMap::new(),
            withheld: BTreeMap::new(),
            fields: LEADER_FIELDS.map(|f| fold::column(TableId::UnitLeaders, f)),
            character: fold::column(TableId::Characters, "token"),
            token: fold::column(TableId::UnitLeaderTraits, "token"),
            battles: BATTLE_FIELDS.map(|f| fold::column(TableId::LeaderBattleTotals, f)),
            refused: false,
            seen: u64::MAX,
        }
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
        match self.leaders.insert(handle, leader) {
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

    fn drop_rows(&mut self, handle: u64) {
        self.shown.remove((handle, 0));
        for ordinal in self.listed.remove(&handle).unwrap_or_default() {
            self.shown.remove((handle, u64::from(ordinal) + 1));
        }
    }

    fn population(&self) -> Population {
        let unplaced = u32::try_from(self.withheld.len()).unwrap_or(u32::MAX);
        let why = if self.withheld.values().any(|w| *w == Standing::Scripted) { HIDDEN_VISIBILITY } else { UNPLACED_OWNER };
        Population { refused: (unplaced > 0).then(|| reason(why)), unplaced, breakdown: None }
    }

    fn row(&mut self, handle: u64, held: &Holders, at: &Hour<'_>) {
        let Some(leader) = self.leaders.get(&handle).copied() else {
            self.withheld.remove(&handle);
            return self.drop_rows(handle);
        };
        let holding = held.holding();
        let country = match leader.shown(self.force) {
            Standing::Shown => holding.slots_of_id(leader.owner).filter(|&slot| holding.held(slot)).find_map(|slot| held.country(slot)),
            _ => None,
        };
        let Some(country) = country else {
            match leader.shown(self.force) {
                Standing::Hidden => self.withheld.remove(&handle),
                Standing::Scripted => self.withheld.insert(handle, Standing::Scripted),
                _ => self.withheld.insert(handle, Standing::Unplaced),
            };
            return self.drop_rows(handle);
        };
        self.withheld.remove(&handle);
        let characters = at.input(3);
        let name = if characters.complete() {
            person(&self.names, characters.find(u128::from(leader.character)).map(|slot| characters.text(self.character, slot).unwrap_or_default()))
        } else {
            TextValue::NotRecorded(reason(&format!("The commander's name is not known at this hour: {}", characters.refusal(TableId::Characters))))
        };
        let traits = at.input(4);
        let battles = at.input(5);
        let counts: [Value; 2] = if battles.complete() {
            let slot = battles.find(u128::from(handle));
            std::array::from_fn(|at| integer(slot.and_then(|slot| battles.number(self.battles[at], slot)).unwrap_or(0)))
        } else {
            let why = reason(&format!("Battle counts are not known at this hour: {}", battles.refusal(TableId::LeaderBattleTotals)));
            [Value::NotRecorded(why.clone()), Value::NotRecorded(why)]
        };
        let [_, _, flag, tag] = country.cells.clone();
        let key = handle.to_string();
        let mut cells = vec![
            Cell::Empty,
            Cell::Text(name),
            Cell::Empty,
            Cell::Text(rank(&self.names, leader.kind, leader.category)),
            tag,
            flag,
            if traits.complete() { Cell::Empty } else { Cell::Text(TextValue::NotRecorded(reason(&format!("The commander's traits are not known at this hour: {}", traits.refusal(TableId::UnitLeaderTraits))))) },
            Cell::Value(leader.skill.map_or_else(|| Value::NotRecorded(reason(SKILL_MISSING)), integer)),
        ];
        cells.extend(leader.components.map(|n| Cell::Value(integer(n))));
        cells.extend(counts.map(Cell::Value));
        self.shown.set((handle, 0), RowKey::new(key.clone()), cells);
        let held_traits: Vec<(u32, Vec<u8>)> = if traits.complete() { self.traits.range((handle, 0)..=(handle, u32::MAX)).map(|(&(_, ordinal), token)| (ordinal, token.clone())).collect() } else { Vec::new() };
        let ordinals: Vec<u32> = held_traits.iter().map(|(ordinal, _)| *ordinal).collect();
        for ordinal in self.listed.remove(&handle).unwrap_or_default() {
            if !ordinals.contains(&ordinal) {
                self.shown.remove((handle, u64::from(ordinal) + 1));
            }
        }
        for (ordinal, token) in held_traits {
            self.shown.set((handle, u64::from(ordinal) + 1), RowKey::new(format!("{key}/{ordinal}")), trait_cells(&self.names, &token, &key));
        }
        if !ordinals.is_empty() {
            self.listed.insert(handle, ordinals);
        }
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.listed.clear();
        self.withheld.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }
}

impl Fold for Leaders {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let (holders, leaders, characters, traits, battles) = (at.input(0), at.input(2), at.input(3), at.input(4), at.input(5));
        let mut dirty: BTreeSet<u64> = BTreeSet::new();
        if leaders.whole {
            self.leaders.clear();
            self.by_character.clear();
            for (slot, key) in leaders.rows() {
                let leader = self.read(&leaders, slot);
                self.insert(key as u64, leader);
            }
        } else {
            for &(_, key) in leaders.deleted() {
                if let Some(old) = self.leaders.remove(&(key as u64)) {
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
        if traits.whole {
            self.traits = traits.rows().into_iter().map(|(slot, key)| (((key >> 32) as u64, key as u32), traits.text(self.token, slot).unwrap_or_default().to_vec())).collect();
        } else {
            for &(_, key) in traits.deleted() {
                self.traits.remove(&((key >> 32) as u64, key as u32));
                dirty.insert((key >> 32) as u64);
            }
            for (slot, key) in traits.touched() {
                self.traits.insert(((key >> 32) as u64, key as u32), traits.text(self.token, slot).unwrap_or_default().to_vec());
                dirty.insert((key >> 32) as u64);
            }
        }
        for (_, key) in characters.touched().into_iter().chain(characters.deleted().iter().copied()) {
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
        let all = self.refused || leaders.whole || traits.whole || traits.moved || characters.whole || characters.moved || battles.whole || battles.moved || held.renamed() || holding.version() != self.seen;
        self.seen = holding.version();
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        if all {
            dirty.extend(self.leaders.keys().copied());
            dirty.extend(self.listed.keys().copied());
            dirty.extend(self.withheld.keys().copied());
            dirty.extend(self.shown.ids().map(|(handle, _)| handle));
        }
        for handle in dirty {
            self.row(handle, held, at);
        }
        let population = self.population();
        self.shown.populate(population);
    }

    fn gap(&mut self, why: &str) {
        self.leaders.clear();
        self.by_character.clear();
        self.traits.clear();
        self.seen = u64::MAX;
        self.refuse(why);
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
