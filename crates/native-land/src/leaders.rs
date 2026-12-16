use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::banked::Banked;
use dataset::definitions::Definitions;
use dataset::keyed::NameKey;
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::uncounted::Uncounted;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, ParamSpec, Shape, Shown, State};
use game_model::leader_career::{GAIN_GAINED, LAND_SKILL_ICONS, NAVY_SKILL_ICONS, fold_trait_date, portrait_category};
use replay_data::rows::{CharacterPortrait, LandCombatSideDetails, NavalCombatSideDetails, PORTRAIT_LARGE, Recorded, TableId, UnitLeaderRow, portrait_entry};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Art, Fixed, Format, TextValue, Value};

pub const ARMY: u8 = game_model::leader_career::KIND_ARMY;
pub const NAVY: u8 = game_model::leader_career::KIND_NAVY;
pub const SKILL_PARENT: &str = "__skill";
pub const SKILL_KEYS: [&str; 5] = ["skill", "attack", "defense", "third", "fourth"];

pub const PARENT: ColumnSpec = ColumnSpec::new("parent", CellKind::Text, "Empty on a commander's row; on a trait row, the key of the commander holding the trait; __skill on a skill-sprite row");
pub const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "The commander's name, the trait's name, or the skill column key on a skill-sprite row, from the recording's own localisation; the key with the reason when the recording names neither").label("Commander");
pub const ART: ColumnSpec = ColumnSpec::new("art", CellKind::Art, "On a commander's row, the character's recorded portrait when set; on a trait row, the trait's sprite (GFX_trait_ and the recorded trait token); on a skill-sprite row, the recorded interface sprite");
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

pub const TRAIT_DATE: ColumnSpec = figure("trait-date", "Trait Date", "On a trait row, the hour the trait was gained, or the first hour it was seen held, from the recorded trait dates; empty when the recording dates it nowhere");
pub const TRAIT_GAIN: ColumnSpec = figure("trait-gain", "Trait Gained", "On a trait row, how the trait date was read: 0 held before it, 1 gained at it, 2 first observed at it; empty when the recording dates the trait nowhere");

pub const COLUMNS: [ColumnSpec; 14] = [PARENT, NAME, ART, RANK, COUNTRY, FLAG, TRAITS, SKILL, ATTACK, DEFENSE, THIRD, FOURTH, TRAIT_DATE, TRAIT_GAIN];

pub static LEADERS: Descriptor = Descriptor {
    name: "land.leaders",
    version: 2,
    title: "Commanders by country",
    shape: Shape::Table,
    key: "A commander's row is keyed by its recorded leader reference; each trait it holds is a row keyed by that reference and the trait's place in its list, with the commander's key as its parent. One commander row for every army (or navy) leader of a country the recording names, that is not a captured army leader and whose visibility needs no scripted condition, or that commands a formation (the game shows no hidden commander at the head of an army)",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[ParamSpec { name: "force", choices: &["army", "navy"], default: "army", meaning: "Whether the table holds the army's generals and field marshals or the navy's admirals" }],
    missing: "Battle counts are not in this table: they run across loads, and land.leader-career carries them. A skill, name or rank the recording does not hold is not recorded with its reason, never zero; a commander whose visibility depends on a scripted condition and that commands no formation, or whose country no slot holds, is withheld and counted as not placed; the hour is refused, naming why, while UnitLeaders is not complete or who holds each tag is not known",
};

pub(crate) const LEADER_FIELDS: [&str; 13] = ["owner", "kind", "category", "captured", "character_id", "skill_valid", "skill_level", "components[0]", "components[1]", "components[2]", "components[3]", "visible_state", "formation_reference"];
const BATTLE_FIELDS: [&str; 3] = ["fought", "won", "lost"];
const TRAIT_DATE_FIELDS: [&str; 4] = ["first_hour", "first_class", "gained_hour", "spelling"];

pub static DATASET: Dataset = Dataset {
    descriptor: &LEADERS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::UnitLeaders, columns: &LEADER_FIELDS, keyed: true },
        Input { table: TableId::Characters, columns: &CHARACTER_FIELDS, keyed: true },
        Input { table: TableId::UnitLeaderTraits, columns: &["token"], keyed: false },
        Input { table: TableId::CharacterPortraits, columns: &["portraits"], keyed: true },
        Input { table: TableId::LeaderTraitDates, columns: &TRAIT_DATE_FIELDS, keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::Hour,
    series: false,
    open: |instance, facts| {
        let force = if instance.params.get("force") == Some("navy") { NAVY } else { ARMY };
        fold::lent(Leaders::with_definitions(force, Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs)
    },
};

pub const HIDDEN_VISIBILITY: &str = "Some commanders are not shown because whether the game shows them depends on a scripted condition";
pub const UNPLACED_OWNER: &str = "Some commanders are not shown because their country is not known at this hour";
const SKILL_MISSING: &str = "The commander's skill was not recorded at this hour";
const NO_CHARACTER: &str = "The commander's character is not recorded at this hour";
const AUTHORED_NAME: &str = "The commander's name comes from its character's definition, which the recording's names do not hold";
const BAD_TOKEN: &str = "This trait's name could not be read from the recording";
pub const MISSED_AT_LOAD: &str = "Battles in hours the recording missed at a load are not counted";

pub(crate) type BattleBank = Banked<u64, 3>;

pub(crate) fn battle_columns() -> [usize; 3] {
    BATTLE_FIELDS.map(|f| fold::column(TableId::LeaderBattleTotals, f))
}

fn battles_of(battles: &In<'_>, columns: [usize; 3], slot: u32) -> [i64; 3] {
    columns.map(|column| battles.number(column, slot).unwrap_or(0))
}

pub(crate) const COMBAT_SIDES: [Input; 2] = [
    Input { table: TableId::LandCombatDetails, columns: &["sides"], keyed: false },
    Input { table: TableId::NavalCombatDetails, columns: &["sides"], keyed: false },
];

pub(crate) fn side_columns() -> [usize; 2] {
    [fold::column(TableId::LandCombatDetails, "sides"), fold::column(TableId::NavalCombatDetails, "sides")]
}

fn commanding(land: &In<'_>, naval: &In<'_>, columns: [usize; 2]) -> Option<BTreeMap<u64, [i64; 3]>> {
    if !land.complete() || !naval.complete() {
        return None;
    }
    let mut fought: BTreeMap<u64, [i64; 3]> = BTreeMap::new();
    let mut count = |sides: [u64; 2]| {
        for (at, leader) in sides.into_iter().enumerate() {
            if leader != 0 && !sides[..at].contains(&leader) {
                fought.entry(leader).or_default()[0] += 1;
            }
        }
    };
    for (slot, _) in land.rows() {
        count(land.opaque::<[LandCombatSideDetails; 2]>(columns[0], slot)?.ok()?.map(|side| side.commander));
    }
    for (slot, _) in naval.rows() {
        count(naval.opaque::<[NavalCombatSideDetails; 2]>(columns[1], slot)?.ok()?.map(|side| side.commander));
    }
    Some(fought)
}

pub(crate) fn hold_battles(bank: &mut BattleBank, battles: &In<'_>, columns: [usize; 3], (land, naval, sides): (&In<'_>, &In<'_>, [usize; 2])) {
    if !bank.begun() {
        bank.begin(commanding(land, naval, sides).unwrap_or_default());
    }
    bank.read(battles, |key| key as u64, |slot| battles_of(battles, columns, slot));
}

pub(crate) fn battles_joined(bank: &mut BattleBank, uncounted: &mut Uncounted, seam: fold::Seam) {
    bank.begin([]);
    let lost = uncounted.restarted(seam, bank.is_stale());
    bank.joined(lost);
}

pub(crate) fn battle_counts(bank: &BattleBank, uncounted: &Uncounted, battles: &In<'_>, columns: [usize; 3], handle: u64) -> [Value; 3] {
    if !battles.complete() {
        let why = reason(&battles.refused("Battle counts are"));
        return [Value::NotRecorded(why.clone()), Value::NotRecorded(why.clone()), Value::NotRecorded(why)];
    }
    let now = battles.find(u128::from(handle)).map_or([0; 3], |slot| battles_of(battles, columns, slot));
    let missed = reason(&bank.missed().then(|| uncounted.reason()).flatten().unwrap_or_else(|| MISSED_AT_LOAD.to_owned()));
    bank.total(&handle, now).map(|count| bank.value(Fixed::integer(i128::from(count)), &missed))
}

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
    pub commanding: bool,
}

pub(crate) fn read_leader(table: &In<'_>, fields: &[usize; 13], slot: u32) -> Leader {
    let n = |at: usize| table.number(fields[at], slot).unwrap_or(0);
    let shown_unconditionally = matches!(
        table.opaque::<Recorded<Option<u8>>>(fields[11], slot),
        Some(Ok(Recorded::Value(Some(UnitLeaderRow::NO_ROLE | UnitLeaderRow::EMPTY_VISIBLE))))
    );
    Leader {
        owner: u32::try_from(n(0)).unwrap_or(0),
        kind: u8::try_from(n(1)).unwrap_or(0),
        category: i32::try_from(n(2)).unwrap_or(-1),
        captured: n(3) != 0,
        character: u32::try_from(n(4)).unwrap_or(0),
        skill: (n(5) != 0).then(|| n(6)),
        components: [n(7), n(8), n(9), n(10)],
        scripted: !shown_unconditionally,
        commanding: table.number(fields[12], slot).is_some_and(|formation| formation != 0),
    }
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
        } else if self.scripted && !self.commanding {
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
        None => TextValue::NotRecorded(reason("This rank is not one the game names")),
    }
}

pub const CHARACTER_FIELDS: [&str; 2] = ["name", "token"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Person<'a> {
    pub name: &'a [u8],
    pub token: &'a [u8],
}

pub fn character_columns() -> [usize; 2] {
    CHARACTER_FIELDS.map(|field| fold::column(TableId::Characters, field))
}

pub fn person_of<'a>(characters: &In<'a>, columns: [usize; 2], character: u32) -> Option<Person<'a>> {
    let slot = characters.find(u128::from(character))?;
    Some(Person { name: characters.text(columns[0], slot).unwrap_or_default(), token: characters.text(columns[1], slot).unwrap_or_default() })
}

pub fn person(names: &Names, character: Option<Person<'_>>) -> TextValue {
    match character {
        None => TextValue::NotRecorded(reason(NO_CHARACTER)),
        Some(Person { name, .. }) if !name.is_empty() => match std::str::from_utf8(name) {
            Ok(text) => widget_data::Text::new(text.trim()).map_or_else(|_| TextValue::NotRecorded(reason("The character's stored name is blank")), TextValue::Known),
            Err(_) => TextValue::NotRecorded(reason("The character's stored name is not text")),
        },
        Some(Person { token: [], .. }) => TextValue::NotRecorded(reason(AUTHORED_NAME)),
        Some(Person { token, .. }) => match std::str::from_utf8(token) {
            Ok(key) => names.text(key),
            Err(_) => TextValue::NotRecorded(reason("This name could not be read from the recording")),
        },
    }
}

pub fn dated_trait_cells(names: &Names, token: &[u8], parent: &str, date: Option<(i32, u8)>) -> Vec<Cell> {
    let mut cells = trait_cells(names, token, parent);
    if let Some((hour, class)) = date {
        cells[12] = Cell::Value(integer(i64::from(hour)));
        cells[13] = Cell::Value(integer(i64::from(class)));
    }
    cells
}

pub fn trait_cells(names: &Names, token: &[u8], parent: &str) -> Vec<Cell> {
    let text = |t: &str| Cell::Text(TextValue::from_option(Some(t), reason("The recording gives no key")));
    let (name, art) = match std::str::from_utf8(token) {
        Ok(key) if !key.is_empty() => (Cell::Text(names.text(key)), Cell::Art(dataset::art::leader_trait(key))),
        _ => (Cell::Text(TextValue::NotRecorded(reason(BAD_TOKEN))), Cell::Empty),
    };
    let mut cells = vec![Cell::Empty; COLUMNS.len()];
    cells[0] = text(parent);
    cells[1] = name;
    cells[2] = art;
    cells
}

pub fn portrait_key(portraits: &In<'_>, col: usize, character: u32, kind: u8) -> Option<NameKey> {
    if !portraits.complete() {
        return None;
    }
    let slot = portraits.find(u128::from(character))?;
    let Some(Ok(list)) = portraits.opaque::<Vec<CharacterPortrait>>(col, slot) else { return None };
    match portrait_entry(&list, portrait_category(kind), PORTRAIT_LARGE) {
        Some(entry) if entry.is_set != 0 => match std::str::from_utf8(&entry.identity) {
            Ok(identity) if !identity.is_empty() => Some(NameKey::List(vec![NameKey::Id(u64::from(entry.kind)), NameKey::Spelling(Arc::from(identity))])),
            _ => None,
        },
        _ => None,
    }
}

pub fn portrait_of(key: &NameKey, short: &str) -> Cell {
    match key.list() {
        [NameKey::Id(kind), NameKey::Spelling(identity)] => u32::try_from(*kind).map_or(Cell::Empty, |kind| Cell::Art(dataset::art::portrait(kind, identity, short))),
        _ => Cell::Empty,
    }
}

pub fn portrait_cell(portraits: &In<'_>, col: usize, character: u32, kind: u8, short: &str) -> Cell {
    portrait_key(portraits, col, character, kind).map_or(Cell::Empty, |key| portrait_of(&key, short))
}

fn skill_icons(force: u8, definitions: &Definitions) -> [Option<Art>; 5] {
    let specs = if force == NAVY { NAVY_SKILL_ICONS } else { LAND_SKILL_ICONS };
    let labels = if force == NAVY { ["Skill", "Attack", "Defense", "Maneuvering", "Coordination"] } else { ["Skill", "Attack", "Defense", "Planning", "Logistics"] };
    let lookup = |at: usize| {
        let (window, icon) = specs[at];
        definitions
            .gui_icon_sprite(window, icon)
            .ok()
            .flatten()
            .filter(|sprite| !sprite.is_empty())
            .map(|sprite| dataset::art::sprite(&sprite, labels[at]))
    };
    let (first, rest) = std::thread::scope(|scope| {
        let h0 = scope.spawn(|| lookup(0));
        let rest: [Option<Art>; 4] = std::array::from_fn(|i| lookup(i + 1));
        (h0.join().unwrap_or(None), rest)
    });
    let [a, b, c, d] = rest;
    [first, a, b, c, d]
}

fn skill_row_cells(key: &str, art: Art) -> Vec<Cell> {
    let text = |t: &str| Cell::Text(TextValue::from_option(Some(t), reason("The recording gives no key")));
    let mut cells = vec![Cell::Empty; COLUMNS.len()];
    cells[0] = text(SKILL_PARENT);
    cells[1] = text(key);
    cells[2] = Cell::Art(art);
    cells
}

fn integer(n: i64) -> Value {
    Value::known(Fixed::integer(i128::from(n)))
}

pub struct Leaders {
    force: u8,
    names: Arc<Names>,
    shown: Shown<(u8, u64, u64)>,
    leaders: HashMap<u64, Leader>,
    by_character: HashMap<u32, BTreeSet<u64>>,
    traits: BTreeMap<(u64, u32), Vec<u8>>,
    trait_dates: HashMap<u64, HashMap<Vec<u8>, (i32, u8)>>,
    listed: HashMap<u64, Vec<u32>>,
    withheld: BTreeMap<u64, Standing>,
    skill_icons: [Option<Art>; 5],
    skills_written: bool,
    fields: [usize; 13],
    character: [usize; 2],
    token: usize,
    portraits: usize,
    trait_date_fields: [usize; 4],
    refused: bool,
    seen: u64,
}

impl Leaders {
    pub fn new(force: u8, names: Arc<Names>) -> Self {
        Self::with_definitions(force, names, Arc::new(Definitions::default()))
    }

    pub fn with_definitions(force: u8, names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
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
        let prof_t0 = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").map(|_| std::time::Instant::now());
        let skill_icons = skill_icons(force, &definitions);
        if let Some(t0) = prof_t0 {
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            if ms >= 5.0 {
                eprintln!("[PROF leaders-open] skill_icons={:.1}ms force={}", ms, force);
            }
        }
        Self {
            force,
            names,
            shown: Shown::new(columns.collect()),
            leaders: HashMap::new(),
            by_character: HashMap::new(),
            traits: BTreeMap::new(),
            trait_dates: HashMap::new(),
            listed: HashMap::new(),
            withheld: BTreeMap::new(),
            skill_icons,
            skills_written: false,
            fields: LEADER_FIELDS.map(|f| fold::column(TableId::UnitLeaders, f)),
            character: character_columns(),
            token: fold::column(TableId::UnitLeaderTraits, "token"),
            portraits: fold::column(TableId::CharacterPortraits, "portraits"),
            trait_date_fields: TRAIT_DATE_FIELDS.map(|f| fold::column(TableId::LeaderTraitDates, f)),
            refused: false,
            seen: u64::MAX,
        }
    }

    fn read(&self, table: &In<'_>, slot: u32) -> Leader {
        read_leader(table, &self.fields, slot)
    }

    fn absorb_trait_dates(&mut self, dates: &In<'_>, dirty: &mut BTreeSet<u64>) {
        if !dates.complete() {
            return;
        }
        let rows: Vec<(u32, u128)> = if (dates.whole && !dates.resumed) || dates.moved { dates.rows() } else { dates.touched() };
        let mut read: Vec<((bool, i64, u128), u128, Vec<u8>, i64, i64, Option<i64>)> = Vec::with_capacity(rows.len());
        for (slot, key) in rows {
            let Some(spelling) = dates.text(self.trait_date_fields[3], slot).filter(|b| !b.is_empty()) else { continue };
            let (Some(first_hour), Some(first_class)) = (dates.number(self.trait_date_fields[0], slot), dates.number(self.trait_date_fields[1], slot)) else { continue };
            let gained = dates.number(self.trait_date_fields[2], slot);
            let order = match gained.or((first_class == i64::from(GAIN_GAINED)).then_some(first_hour)) {
                Some(gain) => (true, gain, u128::MAX - key),
                None => (false, first_hour, key),
            };
            read.push((order, key, spelling.to_vec(), first_hour, first_class, gained));
        }
        read.sort_unstable_by_key(|row| row.0);
        for (_, key, spelling, first_hour, first_class, gained) in read {
            let leader = (key >> 32) as u64;
            let entry = self.trait_dates.entry(leader).or_default();
            let mut next = fold_trait_date(entry.get(&spelling).copied(), first_hour as i32, first_class as u8);
            if let Some(gained) = gained {
                next = fold_trait_date(Some(next), gained as i32, GAIN_GAINED);
            }
            if entry.insert(spelling, next) != Some(next) {
                dirty.insert(leader);
            }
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
        self.shown.remove((1, handle, 0));
        for ordinal in self.listed.remove(&handle).unwrap_or_default() {
            self.shown.remove((1, handle, u64::from(ordinal) + 1));
        }
    }

    fn write_skill_icons(&mut self) {
        if self.skills_written {
            return;
        }
        for (at, icon) in self.skill_icons.iter().enumerate() {
            if let Some(art) = icon {
                let row_key = RowKey::new(format!("{SKILL_PARENT}/{at}"));
                self.shown.set((0, 0, at as u64), row_key, skill_row_cells(SKILL_KEYS[at], art.clone()));
            }
        }
        self.skills_written = true;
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
            person(&self.names, person_of(&characters, self.character, leader.character))
        } else {
            TextValue::NotRecorded(reason(&characters.refused("The commander's name is")))
        };
        let traits = at.input(4);
        let portrait = portrait_cell(&at.input(5), self.portraits, leader.character, leader.kind, "LD");
        let [_, _, flag, tag] = country.cells.clone();
        let key = handle.to_string();
        let mut cells = vec![
            Cell::Empty,
            Cell::Text(name),
            portrait,
            Cell::Text(rank(&self.names, leader.kind, leader.category)),
            tag,
            flag,
            if traits.complete() { Cell::Empty } else { Cell::Text(TextValue::NotRecorded(reason(&traits.refused("The commander's traits are")))) },
            Cell::Value(leader.skill.map_or_else(|| Value::NotRecorded(reason(SKILL_MISSING)), integer)),
        ];
        cells.extend(leader.components.map(|n| Cell::Value(integer(n))));
        cells.extend([Cell::Empty, Cell::Empty]);
        self.shown.set((1, handle, 0), RowKey::new(key.clone()), cells);
        let held_traits: Vec<(u32, Vec<u8>)> = if traits.complete() { self.traits.range((handle, 0)..=(handle, u32::MAX)).map(|(&(_, ordinal), token)| (ordinal, token.clone())).collect() } else { Vec::new() };
        let ordinals: Vec<u32> = held_traits.iter().map(|(ordinal, _)| *ordinal).collect();
        for ordinal in self.listed.remove(&handle).unwrap_or_default() {
            if !ordinals.contains(&ordinal) {
                self.shown.remove((1, handle, u64::from(ordinal) + 1));
            }
        }
        for (ordinal, token) in held_traits {
            let date = self.trait_dates.get(&handle).and_then(|m| m.get(token.as_slice())).copied();
            self.shown.set((1, handle, u64::from(ordinal) + 1), RowKey::new(format!("{key}/{ordinal}")), dated_trait_cells(&self.names, &token, &key, date));
        }
        if !ordinals.is_empty() {
            self.listed.insert(handle, ordinals);
        }
    }

    fn rebuild_all(&mut self, held: &Holders, at: &Hour<'_>) {
        let holding = held.holding();
        let characters = at.input(3);
        let traits_in = at.input(4);
        let portraits = at.input(5);
        let traits_complete = traits_in.complete();
        let chars_complete = characters.complete();
        let chars_refused = (!chars_complete).then(|| TextValue::NotRecorded(reason(&characters.refused("The commander's name is"))));
        let traits_refused = (!traits_complete).then(|| Cell::Text(TextValue::NotRecorded(reason(&traits_in.refused("The commander's traits are")))));

        // Pre-populate small caches for unique rank labels (3) and unique trait (name, art) (~50).
        let rank_fm = rank(&self.names, ARMY, 0);
        let rank_cc = rank(&self.names, ARMY, 1);
        let rank_navy = rank(&self.names, NAVY, 2);
        let mut trait_cache: HashMap<Vec<u8>, (Cell, Cell)> = HashMap::new();
        if traits_complete {
            for token in self.traits.values() {
                if !trait_cache.contains_key(token) {
                    let pair = match std::str::from_utf8(token) {
                        Ok(key) if !key.is_empty() => (Cell::Text(self.names.text(key)), Cell::Art(dataset::art::leader_trait(key))),
                        _ => (Cell::Text(TextValue::NotRecorded(reason(BAD_TOKEN))), Cell::Empty),
                    };
                    trait_cache.insert(token.clone(), pair);
                }
            }
        }

        // Partition leaders into shown (sorted by handle) vs withheld.
        self.withheld.clear();
        self.listed.clear();
        let mut shown_leaders: Vec<(u64, Leader, u32)> = Vec::with_capacity(self.leaders.len());
        for (&handle, &leader) in &self.leaders {
            let slot = match leader.shown(self.force) {
                Standing::Shown => holding.slots_of_id(leader.owner).find(|&s| holding.held(s) && held.country(s).is_some()),
                _ => None,
            };
            match slot {
                Some(country_slot) => shown_leaders.push((handle, leader, country_slot)),
                None => match leader.shown(self.force) {
                    Standing::Hidden => {}
                    Standing::Scripted => {
                        self.withheld.insert(handle, Standing::Scripted);
                    }
                    _ => {
                        self.withheld.insert(handle, Standing::Unplaced);
                    }
                },
            }
        }
        shown_leaders.sort_unstable_by_key(|&(handle, _, _)| handle);

        // Pre-collect per-leader traits slice offsets for lock-free parallel building.
        let mut rows: Vec<((u8, u64, u64), RowKey, Vec<Cell>)> = Vec::with_capacity(shown_leaders.len() * 3 + 4);
        for (at_idx, icon) in self.skill_icons.iter().enumerate() {
            if let Some(art) = icon {
                let row_key = RowKey::new(format!("{SKILL_PARENT}/{at_idx}"));
                rows.push(((0, 0, at_idx as u64), row_key, skill_row_cells(SKILL_KEYS[at_idx], art.clone())));
            }
        }
        self.skills_written = true;

        let names_ref = &self.names;
        let char_cols = self.character;
        let portraits_col = self.portraits;
        let traits_map = &self.traits;
        let trait_dates_map = &self.trait_dates;
        let trait_cache_ref = &trait_cache;
        let chars_ref = &characters;
        let portraits_ref = &portraits;
        let chars_refused_ref = &chars_refused;
        let traits_refused_ref = &traits_refused;
        let rank_fm_ref = &rank_fm;
        let rank_cc_ref = &rank_cc;
        let rank_navy_ref = &rank_navy;

        let build_slice = |slice: &[(u64, Leader, u32)]| -> (Vec<((u8, u64, u64), RowKey, Vec<Cell>)>, Vec<(u64, Vec<u32>)>) {
            let mut out_rows = Vec::with_capacity(slice.len() * 3);
            let mut out_listed = Vec::with_capacity(slice.len());
            for &(handle, leader, country_slot) in slice {
                let Some(country) = held.country(country_slot) else { continue };
                let name = match chars_refused_ref {
                    None => person(names_ref, person_of(chars_ref, char_cols, leader.character)),
                    Some(err) => err.clone(),
                };
                let portrait = portrait_cell(portraits_ref, portraits_col, leader.character, leader.kind, "LD");
                let rank_val = match (leader.kind, leader.category) {
                    (ARMY, 0) => rank_fm_ref.clone(),
                    (ARMY, 1) => rank_cc_ref.clone(),
                    (NAVY, 2) => rank_navy_ref.clone(),
                    _ => rank(names_ref, leader.kind, leader.category),
                };
                let key = handle.to_string();
                let mut cells = Vec::with_capacity(COLUMNS.len());
                cells.push(Cell::Empty);
                cells.push(Cell::Text(name));
                cells.push(portrait);
                cells.push(Cell::Text(rank_val));
                cells.push(country.cells[3].clone());
                cells.push(country.cells[2].clone());
                cells.push(traits_refused_ref.clone().unwrap_or(Cell::Empty));
                cells.push(Cell::Value(leader.skill.map_or_else(|| Value::NotRecorded(reason(SKILL_MISSING)), integer)));
                for n in leader.components {
                    cells.push(Cell::Value(integer(n)));
                }
                cells.push(Cell::Empty);
                cells.push(Cell::Empty);
                out_rows.push(((1, handle, 0), RowKey::new(key.clone()), cells));
                if traits_complete {
                    let parent_cell = Cell::Text(TextValue::from_option(Some(key.as_str()), reason("The recording gives no key")));
                    let mut ordinals = Vec::new();
                    for (&(_, ordinal), token) in traits_map.range((handle, 0)..=(handle, u32::MAX)) {
                        ordinals.push(ordinal);
                        let (t_name, t_art) = trait_cache_ref
                            .get(token)
                            .cloned()
                            .unwrap_or_else(|| (Cell::Text(TextValue::NotRecorded(reason(BAD_TOKEN))), Cell::Empty));
                        let mut t_cells = vec![Cell::Empty; COLUMNS.len()];
                        t_cells[0] = parent_cell.clone();
                        t_cells[1] = t_name;
                        t_cells[2] = t_art;
                        if let Some((hour, class)) = trait_dates_map.get(&handle).and_then(|m| m.get(token.as_slice())).copied() {
                            t_cells[12] = Cell::Value(integer(i64::from(hour)));
                            t_cells[13] = Cell::Value(integer(i64::from(class)));
                        }
                        out_rows.push(((1, handle, u64::from(ordinal) + 1), RowKey::new(format!("{key}/{ordinal}")), t_cells));
                    }
                    if !ordinals.is_empty() {
                        out_listed.push((handle, ordinals));
                    }
                }
            }
            (out_rows, out_listed)
        };

        if shown_leaders.len() >= 64 {
            let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(4).min(shown_leaders.len());
            let chunk = shown_leaders.len().div_ceil(threads);
            let chunks: Vec<_> = std::thread::scope(|scope| {
                let handles: Vec<_> = shown_leaders
                    .chunks(chunk)
                    .map(|slice| scope.spawn(move || build_slice(slice)))
                    .collect();
                handles.into_iter().map(|h| h.join().expect("leaders rebuild worker panicked")).collect()
            });
            for (part_rows, part_listed) in chunks {
                rows.extend(part_rows);
                for (handle, ordinals) in part_listed {
                    self.listed.insert(handle, ordinals);
                }
            }
        } else {
            let (part_rows, part_listed) = build_slice(&shown_leaders);
            rows.extend(part_rows);
            for (handle, ordinals) in part_listed {
                self.listed.insert(handle, ordinals);
            }
        }

        self.shown.clear();
        self.shown.set_sorted(rows);
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.listed.clear();
        self.withheld.clear();
        self.skills_written = false;
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = true;
    }
}

impl Fold for Leaders {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let (holders, leaders, characters, traits, portraits) = (at.input(0), at.input(2), at.input(3), at.input(4), at.input(5));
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
        for (_, key) in portraits.touched().into_iter().chain(portraits.deleted().iter().copied()) {
            dirty.extend(self.by_character.get(&(key as u32)).into_iter().flatten().copied());
        }
        self.absorb_trait_dates(&at.input(6), &mut dirty);
        let why = holding.refused().cloned().or_else(|| (!leaders.complete()).then(|| leaders.refused("Commanders are")));
        if let Some(why) = why {
            if !self.refused || leaders.moved || holders.moved {
                self.refuse(&why);
            }
            return;
        }
        let all = self.refused
            || leaders.whole
            || traits.whole
            || traits.moved
            || characters.whole
            || characters.moved
            || portraits.whole
            || portraits.moved
            || held.renamed()
            || holding.version() != self.seen;
        self.seen = holding.version();
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        if all {
            self.rebuild_all(held, at);
        } else {
            self.write_skill_icons();
            for handle in dirty {
                self.row(handle, held, at);
            }
        }
        let population = self.population();
        self.shown.populate(population);
    }

    fn gap(&mut self, why: &str) {
        self.leaders.clear();
        self.by_character.clear();
        self.traits.clear();
        self.trait_dates.clear();
        self.seen = u64::MAX;
        self.refuse(why);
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

    fn pure_snapshot(&self) -> bool {
        true
    }

    fn direct_snapshot(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{ARMY, Leader, Standing};

    #[test]
    fn a_commander_shown_on_a_condition_counts_as_shown_while_it_commands_a_formation() {
        let leader = Leader { owner: 1, kind: ARMY, category: 0, captured: false, character: 1, skill: Some(3), components: [1; 4], scripted: true, commanding: false };
        assert_eq!(leader.shown(ARMY), Standing::Scripted, "a role whose visible trigger decides is withheld");
        assert_eq!(Leader { commanding: true, ..leader }.shown(ARMY), Standing::Shown, "the game shows no hidden commander at the head of an army");
        assert_eq!(Leader { scripted: false, ..leader }.shown(ARMY), Standing::Shown);
        assert_eq!(Leader { captured: true, commanding: true, ..leader }.shown(ARMY), Standing::Hidden, "a captured field marshal or general stays hidden");
    }
}
