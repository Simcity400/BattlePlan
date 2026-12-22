use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, OnceLock};

use dataset::definitions::{self, Definitions, Lexicon};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, handover};
use dataset::keyed::{Keyed, NameKey, Named, Spelled};
use dataset::Facts;
use dataset::rows::{Population, reason};
use dataset::uncounted::Uncounted;
use game_model::leader_career::{
    GAIN_FIRST_OBSERVED, GAIN_GAINED, GAIN_HELD_BEFORE, KIND_ARMY, KIND_NAVY, PriorLeaders, ServiceStart, TraitExperienceKind, classify_service_start,
    fold_trait_date, maximum_skill, required_experience_raw, step_service_start, trait_experience_kind,
};
use replay_data::rows::TableId;
use widget_data::model::{Cell, CodecError, Column, Reader, RowKey, Table, Writer};
use widget_data::{Format, TextValue, Value};

use crate::leader_choices::{NO_PORTRAIT, commander_art, commander_name, token_key, unread_name};
use crate::leaders::{BattleBank, COMBAT_SIDES, battle_columns, battle_counts, battles_joined, hold_battles, integer, person, portrait_key, rank, side_columns};

pub const ROW_LEADER: &str = "leader";
pub const ROW_TRAIT: &str = "trait";
pub const ROW_TRAINING: &str = "training";

pub const SERVICE_SINCE: &str = "since";
pub const SERVICE_BEFORE: &str = "before";
pub const SERVICE_UNKNOWN: &str = "unknown";

pub const TRAIT_HELD_BEFORE: &str = "held-before";
pub const TRAIT_GAINED: &str = "gained";
pub const TRAIT_FIRST_OBSERVED: &str = "first-observed";

pub const PARENT: ColumnSpec = ColumnSpec::new("parent", CellKind::Text, "Empty on a commander row; the commander's 64-bit reference on trait and training rows");
pub const ROW_KIND: ColumnSpec = ColumnSpec::new("row-kind", CellKind::Text, "leader, trait, or training");
pub const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "Commander name, held trait name, or trait-in-training name").label("Name");
pub const ART: ColumnSpec = ColumnSpec::new("art", CellKind::Art, "Commander portrait on a leader row; trait sprite on a trait or training row");
pub const RANK: ColumnSpec = ColumnSpec::new("rank", CellKind::Text, "Commander rank text from the recording's localisation").label("Rank");
pub const COUNTRY: ColumnSpec = ColumnSpec::new("country", CellKind::Text, "Country tag served by the commander").label("Country");
pub const FLAG: ColumnSpec = ColumnSpec::new("flag", CellKind::Art, "Country flag").label("Flag");
pub const LEADER_KIND: ColumnSpec = ColumnSpec::new("leader-kind", CellKind::Value, "1 for army, 2 for navy").label("Force");
pub const SKILL: ColumnSpec = ColumnSpec::new("skill", CellKind::Value, "Commander skill level").label("Skill");
pub const MAX_SKILL: ColumnSpec = ColumnSpec::new("max-skill", CellKind::Value, "Maximum skill level from recorded skill definitions").label("Max Skill");
pub const ATTACK: ColumnSpec = ColumnSpec::new("attack", CellKind::Value, "Attack skill").label("Attack");
pub const DEFENSE: ColumnSpec = ColumnSpec::new("defense", CellKind::Value, "Defense skill").label("Defense");
pub const THIRD: ColumnSpec = ColumnSpec::new("third", CellKind::Value, "Planning (army) or maneuvering (navy)").label("Third");
pub const FOURTH: ColumnSpec = ColumnSpec::new("fourth", CellKind::Value, "Logistics (army) or coordination (navy)").label("Fourth");
pub const EXPERIENCE: ColumnSpec = ColumnSpec::new("experience", CellKind::Value, "Commander or trait-training raw fixed5 experience").label("Experience");
pub const REQUIRED: ColumnSpec = ColumnSpec::new("required", CellKind::Value, "Required raw fixed5 experience for the next skill level or trait").label("Required");
pub const FOUGHT: ColumnSpec = ColumnSpec::new("fought", CellKind::Value, "Battles fought since the branch began, across loads: LeaderBattleTotals.fought of this run added to what earlier runs handed over at each carried join, and to the land and naval combats the commander led when the branch began, at least, naming the hours, when a join missed hours or the run's first hour").label("Fought");
pub const WON: ColumnSpec = ColumnSpec::new("won", CellKind::Value, "Battles won since the branch began, across loads: LeaderBattleTotals.won of this run added to what earlier runs handed over at each carried join, at least, naming the hours, when a join missed hours or the run's first hour").label("Won");
pub const LOST: ColumnSpec = ColumnSpec::new("lost", CellKind::Value, "Battles lost since the branch began, across loads: LeaderBattleTotals.lost of this run added to what earlier runs handed over at each carried join, at least, naming the hours, when a join missed hours or the run's first hour").label("Lost");
pub const DATE_KIND: ColumnSpec = ColumnSpec::new("date-kind", CellKind::Text, "On a leader row: since, before, or unknown; on a trait row: held-before, gained, or first-observed");
pub const DATE_HOUR: ColumnSpec = ColumnSpec::new("date-hour", CellKind::Value, "Service-start hour on a leader row, or trait date hour on a trait row").label("Date");
pub const TRAITS_STATUS: ColumnSpec = ColumnSpec::new("traits-status", CellKind::Text, "Empty when UnitLeaderTraits is complete; otherwise the refusal reason");
pub const TRAINING_STATUS: ColumnSpec = ColumnSpec::new("training-status", CellKind::Text, "Empty when UnitLeaderTraitExperience is complete; otherwise the refusal reason");
pub const CHARACTER: ColumnSpec = ColumnSpec::new("character", CellKind::Value, "On a leader row, the commander's character id (UnitLeaders.character_id), as Characters, AdvisorRoles and politics.advisor-modifiers key the character");
pub const CATEGORY: ColumnSpec = ColumnSpec::new("category", CellKind::Value, "On a leader row, the commander's leader category (UnitLeaders.category): 0 field marshal, 1 corps commander, 2 navy, as land.leader-skill-values keys its skill tables");

pub const COLUMNS: [ColumnSpec; 25] = [
    PARENT,
    ROW_KIND,
    NAME,
    ART,
    RANK,
    COUNTRY,
    FLAG,
    LEADER_KIND,
    SKILL,
    MAX_SKILL,
    ATTACK,
    DEFENSE,
    THIRD,
    FOURTH,
    EXPERIENCE,
    REQUIRED,
    FOUGHT,
    WON,
    LOST,
    DATE_KIND,
    DATE_HOUR,
    TRAITS_STATUS,
    TRAINING_STATUS,
    CHARACTER,
    CATEGORY,
];

pub static LEADER_CAREER: Descriptor = Descriptor {
    name: "land.leader-career",
    version: 7,
    title: "Commander career snapshot",
    shape: Shape::Table,
    key: "One leader row per army or navy commander serving at the hour keyed by its 64-bit reference, plus held trait rows (<ref>/t/<ordinal>) and trait-training rows (<ref>/x/<ordinal>)",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while UnitLeaders is not complete or who holds each tag is not known; missing Characters, CharacterPortraits, UnitLeaderTraits, LeaderTraitDates, UnitLeaderTraitExperience, LeaderBattleTotals, LexicalTokens or content definitions withhold only the fields they supply",
};

const LEADER_FIELDS: [&str; 12] = [
    "owner",
    "kind",
    "category",
    "character_id",
    "skill_valid",
    "skill_level",
    "components[0]",
    "components[1]",
    "components[2]",
    "components[3]",
    "experience",
    "captured",
];

const TRAIT_DATE_FIELDS: [&str; 4] = ["first_hour", "first_class", "gained_hour", "spelling"];
const TRAIT_EXP_FIELDS: [&str; 2] = ["token_id", "experience"];
const BATTLE_FIELDS: [&str; 3] = ["fought", "won", "lost"];

pub static DATASET: Dataset = Dataset {
    descriptor: &LEADER_CAREER,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::UnitLeaders, columns: &LEADER_FIELDS, keyed: true },
        Input { table: TableId::Characters, columns: &crate::leaders::CHARACTER_FIELDS, keyed: true },
        Input { table: TableId::CharacterPortraits, columns: &["portraits"], keyed: true },
        Input { table: TableId::UnitLeaderTraits, columns: &["token"], keyed: false },
        Input { table: TableId::LeaderTraitDates, columns: &TRAIT_DATE_FIELDS, keyed: false },
        Input { table: TableId::UnitLeaderTraitExperience, columns: &TRAIT_EXP_FIELDS, keyed: false },
        Input { table: TableId::LeaderBattleTotals, columns: &BATTLE_FIELDS, keyed: true },
        definitions::LEXICON,
        COMBAT_SIDES[0],
        COMBAT_SIDES[1],
    ],
    stored: Stored::Form(dataset::form::Form::new(dataset::form::Shape::Points, dataset::form::Carry::None, dataset::form::Served::Hours).display(&["rank"])),
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(LeaderCareerFold::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

const SKILL_MISSING: &str = "The commander's skill was not recorded at this hour";
const NO_OWNER: &str = "This commander's country is not known at this hour";
const BAD_TOKEN: &str = "This trait's name could not be read from the recording";
const TRAIT_DATE_MISSING: &str = "When this trait was acquired was not recorded";
const MAX_SKILL_MISSING: &str = "Maximum skill level is not available from recorded definitions";
const AT_MAX_SKILL: &str = "At the highest skill level";
const TRAIT_REQ_ABSENT: &str = "The experience this trait needs is not recorded in content definitions";

const DIRTY_LEADER: u8 = 1;
const DIRTY_TRAITS: u8 = 2;
const DIRTY_TRAINING: u8 = 4;
const DIRTY_EXP_ONLY: u8 = 8;
const DIRTY_ALL: u8 = DIRTY_LEADER | DIRTY_TRAITS | DIRTY_TRAINING;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CareerLeader {
    owner: u32,
    kind: u8,
    category: i32,
    character: u32,
    skill: Option<i64>,
    components: [i64; 4],
    experience: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TrainingEntry {
    token_id: i32,
    experience: i64,
}

fn known_text(text: &str) -> Cell {
    static FIXED: OnceLock<[Cell; 9]> = OnceLock::new();
    let fixed = FIXED.get_or_init(|| {
        [
            ROW_LEADER,
            ROW_TRAIT,
            ROW_TRAINING,
            SERVICE_SINCE,
            SERVICE_BEFORE,
            SERVICE_UNKNOWN,
            TRAIT_HELD_BEFORE,
            TRAIT_GAINED,
            TRAIT_FIRST_OBSERVED,
        ]
        .map(|label| Cell::Text(TextValue::from_option(Some(label), reason("The recording gives no text"))))
    });
    match text {
        ROW_LEADER => fixed[0].clone(),
        ROW_TRAIT => fixed[1].clone(),
        ROW_TRAINING => fixed[2].clone(),
        SERVICE_SINCE => fixed[3].clone(),
        SERVICE_BEFORE => fixed[4].clone(),
        SERVICE_UNKNOWN => fixed[5].clone(),
        TRAIT_HELD_BEFORE => fixed[6].clone(),
        TRAIT_GAINED => fixed[7].clone(),
        TRAIT_FIRST_OBSERVED => fixed[8].clone(),
        other => Cell::Text(TextValue::from_option(Some(other), reason("The recording gives no text"))),
    }
}

fn prior_of(leaders: &In<'_>) -> PriorLeaders {
    if leaders.in_part() {
        PriorLeaders::Truncated
    } else if leaders.unavailable() {
        PriorLeaders::Unavailable
    } else {
        PriorLeaders::NotRecorded
    }
}

fn date_class_text(class: u8) -> &'static str {
    match class {
        GAIN_HELD_BEFORE => TRAIT_HELD_BEFORE,
        GAIN_GAINED => TRAIT_GAINED,
        GAIN_FIRST_OBSERVED => TRAIT_FIRST_OBSERVED,
        _ => TRAIT_FIRST_OBSERVED,
    }
}

fn trait_name(names: &Names, definitions: &Definitions, token: &str, tag: Option<&str>) -> TextValue {
    if let Some(tag) = tag
        && let Ok(Some(key)) = definitions.leader_trait_name_key(token, tag)
    {
        return names.text(&key);
    }
    names.text(token)
}

const HEADER: u128 = (handover::OWN as u128) << 120;
const LEADER_RECORD: u128 = (handover::OWN as u128 + 1) << 120;
const BANK: u8 = handover::OWN + 2;
const UNCOUNTED: u8 = handover::OWN + 5;

const PRIORS: [PriorLeaders; 7] = [
    PriorLeaders::BranchStart,
    PriorLeaders::Gap,
    PriorLeaders::Withheld,
    PriorLeaders::Complete,
    PriorLeaders::Truncated,
    PriorLeaders::Unavailable,
    PriorLeaders::NotRecorded,
];

fn prior_index(prior: PriorLeaders) -> u8 {
    PRIORS.iter().position(|&p| p == prior).and_then(|at| u8::try_from(at).ok()).unwrap_or(0)
}

fn prior_at(index: u8) -> Result<PriorLeaders, CodecError> {
    PRIORS.get(usize::from(index)).copied().ok_or(CodecError::BadTag(index))
}

fn put_start(w: &mut Writer, start: ServiceStart) {
    match start {
        ServiceStart::Since { hour } => {
            w.u8(0);
            w.i64(i64::from(hour));
        }
        ServiceStart::Before { hour } => {
            w.u8(1);
            w.i64(i64::from(hour));
        }
        ServiceStart::Unknown { reason } => {
            w.u8(2);
            let index = PRIORS.iter().position(|&p| classify_service_start(0, p) == ServiceStart::Unknown { reason });
            w.u8(index.and_then(|at| u8::try_from(at).ok()).unwrap_or(u8::MAX));
        }
    }
}

fn get_hour(r: &mut Reader<'_>) -> Result<i32, CodecError> {
    i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
}

fn get_start(r: &mut Reader<'_>) -> Result<ServiceStart, CodecError> {
    match r.u8()? {
        0 => Ok(ServiceStart::Since { hour: get_hour(r)? }),
        1 => Ok(ServiceStart::Before { hour: get_hour(r)? }),
        2 => {
            let index = r.u8()?;
            match classify_service_start(0, prior_at(index)?) {
                unknown @ ServiceStart::Unknown { .. } => Ok(unknown),
                _ => Err(CodecError::BadTag(index)),
            }
        }
        tag => Err(CodecError::BadTag(tag)),
    }
}

fn unreadable(_: CodecError) -> String {
    "Commander careers could not be read from the recording".to_owned()
}

fn push_unique(vec: &mut Vec<u64>, handle: u64) {
    if let Err(idx) = vec.binary_search(&handle) {
        vec.insert(idx, handle);
    }
}

fn remove_unique(vec: &mut Vec<u64>, handle: u64) {
    if let Ok(idx) = vec.binary_search(&handle) {
        vec.remove(idx);
    }
}

fn relink(index: &mut HashMap<u32, Vec<u64>>, handle: u64, old: &[u32], new: &[u32]) {
    for key in old {
        if let Some(handles) = index.get_mut(key) {
            remove_unique(handles, handle);
            if handles.is_empty() {
                index.remove(key);
            }
        }
    }
    for &key in new {
        push_unique(index.entry(key).or_default(), handle);
    }
}

pub struct LeaderCareerFold {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    lexicon: Lexicon,
    shown: Shown<(u64, u8, u32)>,
    leaders: HashMap<u64, CareerLeader>,
    by_character: HashMap<u32, Vec<u64>>,
    by_owner: HashMap<u32, Vec<u64>>,
    trait_tokens: Vec<Box<[u8]>>,
    trait_token_idx: HashMap<Box<[u8]>, u16>,
    traits: BTreeMap<(u64, u32), u16>,
    training: BTreeMap<(u64, u32), TrainingEntry>,
    trait_dates: BTreeMap<(u64, u16), (i32, u8)>,
    listed_traits: HashMap<u64, Vec<u32>>,
    listed_training: HashMap<u64, Vec<u32>>,
    reads: HashMap<u64, Vec<u32>>,
    by_token: HashMap<u32, Vec<u64>>,
    members: HashMap<u32, Vec<u32>>,
    prior: PriorLeaders,
    service_starts: HashMap<u64, ServiceStart>,
    fields: [usize; 12],
    character: [usize; 2],
    portraits: usize,
    trait_token: usize,
    trait_date_fields: [usize; 4],
    trait_exp_fields: [usize; 2],
    battles: [usize; 3],
    sides: [usize; 2],
    bank: BattleBank,
    uncounted: Uncounted,
    refused: bool,
    why: Option<widget_data::missing::Missing>,
    whole: bool,
    from_import: bool,
    records: BTreeSet<u128>,
    keyed: Keyed,
}

const LEADER_ROW: u8 = 0;
const TRAIT_ROW: u8 = 1;
const TRAINING_ROW: u8 = 2;
const NO_FLAG: u8 = 0;
const NO_TAG: u8 = 0;
const NO_TOKEN: u8 = 1;
const UNSPELLED_TRAINING: &str = "This trait's name was not recorded";

pub fn rows_below(table: &Table, leader: usize) -> impl Iterator<Item = usize> {
    let key = table.rows()[leader].key.as_str();
    (leader + 1..table.len()).take_while(move |&row| table.rows()[row].key.as_str().strip_prefix(key).is_some_and(|rest| rest.starts_with('/')))
}

fn tag_key(tag: Option<&str>) -> NameKey {
    tag.map_or(NameKey::Code(NO_TAG), |tag| NameKey::Recorded(Arc::from(tag)))
}

fn held_trait_cells(names: &Names, definitions: &Definitions, token: &[u8], tag: Option<&str>) -> (Cell, Cell) {
    match std::str::from_utf8(token) {
        Ok(spelling) if !spelling.is_empty() => (Cell::Text(trait_name(names, definitions, spelling, tag)), Cell::Art(dataset::art::leader_trait(spelling))),
        _ => (Cell::Text(TextValue::NotRecorded(reason(BAD_TOKEN))), Cell::Empty),
    }
}

fn training_name(names: &Names, definitions: &Definitions, spelled: Option<Spelled<'_>>, tag: Option<&str>) -> TextValue {
    match spelled {
        Some(Spelled::Spelling(spelling)) => trait_name(names, definitions, spelling, tag),
        Some(Spelled::Unspelled(_)) | None => TextValue::NotRecorded(reason(UNSPELLED_TRAINING)),
        Some(Spelled::Unread(why)) => TextValue::NotRecorded(reason(why)),
    }
}

fn training_art(spelled: Option<Spelled<'_>>) -> Cell {
    match spelled {
        Some(Spelled::Spelling(spelling)) if !spelling.is_empty() => Cell::Art(dataset::art::leader_trait(spelling)),
        _ => Cell::Empty,
    }
}

fn flag_cell(identities: &dataset::Identities, key: &NameKey, hour: i32) -> Option<Cell> {
    match key {
        NameKey::Code(NO_FLAG) => Some(Cell::Empty),
        NameKey::Recorded(tag) => {
            let [_, _, art] = identities.at(tag, hour).cells();
            Some(art)
        }
        _ => None,
    }
}

pub fn is_pure_key(key: &NameKey) -> bool {
    matches!(key.list(), [NameKey::Code(TRAIT_ROW | TRAINING_ROW), ..])
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, asked: i32) -> Option<Named> {
    let (names, definitions) = (&*facts.names, &*facts.definitions);
    let cells = match key?.list() {
        [NameKey::Code(LEADER_ROW), name, art, NameKey::Id(kind), NameKey::Id(category), flag] => {
            let category = u32::try_from(*category).ok()? as i32;
            vec![Cell::Text(commander_name(names, name)?), commander_art(art)?, Cell::Text(rank(names, u8::try_from(*kind).ok()?, category)), flag_cell(&facts.identities, flag, asked)?]
        }
        [NameKey::Code(TRAIT_ROW), NameKey::Bytes(token), tag] => {
            let (name, art) = held_trait_cells(names, definitions, token, tag.text());
            vec![name, art, Cell::Empty, Cell::Empty]
        }
        [NameKey::Code(TRAINING_ROW), token, tag] => {
            let spelled = match token {
                NameKey::Code(NO_TOKEN) => None,
                other => Some(other.spelled()?),
            };
            vec![Cell::Text(training_name(names, definitions, spelled, tag.text())), training_art(spelled), Cell::Empty, Cell::Empty]
        }
        _ => return None,
    };
    Some(Named::Cells(cells))
}

impl LeaderCareerFold {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let columns = COLUMNS
            .iter()
            .map(|c| match c.kind {
                CellKind::Value => Column::new(c.key, c.label).format(Format::Integer),
                _ => Column::new(c.key, c.label),
            })
            .collect();
        Self {
            names,
            definitions,
            lexicon: Lexicon::default(),
            shown: Shown::compact(columns),
            leaders: HashMap::new(),
            by_character: HashMap::new(),
            by_owner: HashMap::new(),
            trait_tokens: Vec::new(),
            trait_token_idx: HashMap::new(),
            traits: BTreeMap::new(),
            training: BTreeMap::new(),
            trait_dates: BTreeMap::new(),
            listed_traits: HashMap::new(),
            listed_training: HashMap::new(),
            reads: HashMap::new(),
            by_token: HashMap::new(),
            members: HashMap::new(),
            prior: PriorLeaders::BranchStart,
            service_starts: HashMap::new(),
            fields: LEADER_FIELDS.map(|f| fold::column(TableId::UnitLeaders, f)),
            character: crate::leaders::character_columns(),
            portraits: fold::column(TableId::CharacterPortraits, "portraits"),
            trait_token: fold::column(TableId::UnitLeaderTraits, "token"),
            trait_date_fields: TRAIT_DATE_FIELDS.map(|f| fold::column(TableId::LeaderTraitDates, f)),
            trait_exp_fields: TRAIT_EXP_FIELDS.map(|f| fold::column(TableId::UnitLeaderTraitExperience, f)),
            battles: battle_columns(),
            sides: side_columns(),
            bank: BattleBank::default(),
            uncounted: Uncounted::new(),
            refused: false,
            why: None,
            whole: false,
            from_import: false,
            records: BTreeSet::new(),
            keyed: Keyed::default(),
        }
    }

    fn read_leader(&self, table: &In<'_>, slot: u32) -> CareerLeader {
        let n = |at: usize| table.number(self.fields[at], slot).unwrap_or(0);
        CareerLeader {
            owner: u32::try_from(n(0)).unwrap_or(0),
            kind: u8::try_from(n(1)).unwrap_or(0),
            category: i32::try_from(n(2)).unwrap_or(-1),
            character: u32::try_from(n(3)).unwrap_or(0),
            skill: (n(4) != 0).then(|| n(5)),
            components: [n(6), n(7), n(8), n(9)],
            experience: n(10),
        }
    }

    fn insert_leader(&mut self, handle: u64, leader: CareerLeader) -> u8 {
        match self.leaders.insert(handle, leader) {
            Some(old) if old == leader => 0,
            Some(old) => {
                if old.owner == leader.owner
                    && old.kind == leader.kind
                    && old.category == leader.category
                    && old.character == leader.character
                    && old.skill == leader.skill
                    && old.components == leader.components
                {
                    return DIRTY_EXP_ONLY;
                }
                self.unindex(handle, &old);
                self.index(handle, &leader);
                if old.owner == leader.owner && old.kind == leader.kind {
                    DIRTY_LEADER
                } else {
                    DIRTY_ALL
                }
            }
            None => {
                self.index(handle, &leader);
                DIRTY_ALL
            }
        }
    }

    fn intern_trait(&mut self, bytes: &[u8]) -> u16 {
        if let Some(&id) = self.trait_token_idx.get(bytes) {
            return id;
        }
        let id = u16::try_from(self.trait_tokens.len()).expect("distinct trait tokens fit u16");
        let boxed: Box<[u8]> = bytes.into();
        self.trait_tokens.push(boxed.clone());
        self.trait_token_idx.insert(boxed, id);
        id
    }

    fn trait_bytes(&self, id: u16) -> &[u8] {
        &self.trait_tokens[usize::from(id)]
    }

    fn index(&mut self, handle: u64, leader: &CareerLeader) {
        push_unique(self.by_character.entry(leader.character).or_default(), handle);
        push_unique(self.by_owner.entry(leader.owner).or_default(), handle);
    }

    fn unindex(&mut self, handle: u64, leader: &CareerLeader) {
        for (index, key) in [(&mut self.by_character, leader.character), (&mut self.by_owner, leader.owner)] {
            if let Some(set) = index.get_mut(&key) {
                remove_unique(set, handle);
                if set.is_empty() {
                    index.remove(&key);
                }
            }
        }
    }

    fn forget_leaders(&mut self) {
        self.leaders.clear();
        self.by_character.clear();
        self.by_owner.clear();
    }

    fn drop_rows(&mut self, handle: u64) {
        self.shown.remove((handle, 0, 0));
        self.keyed.forget(&RowKey::new(handle.to_string()));
        for ordinal in self.listed_traits.remove(&handle).unwrap_or_default() {
            self.shown.remove((handle, 1, ordinal));
            self.keyed.forget(&RowKey::new(format!("{handle}/t/{ordinal}")));
        }
        for ordinal in self.listed_training.remove(&handle).unwrap_or_default() {
            self.shown.remove((handle, 2, ordinal));
            self.keyed.forget(&RowKey::new(format!("{handle}/x/{ordinal}")));
        }
        self.read(handle, Vec::new());
    }

    fn read(&mut self, handle: u64, mut tokens: Vec<u32>) {
        tokens.sort_unstable();
        tokens.dedup();
        let old = self.reads.remove(&handle).unwrap_or_default();
        relink(&mut self.by_token, handle, &old, &tokens);
        if !tokens.is_empty() {
            self.reads.insert(handle, tokens);
        }
    }

    fn set_start(&mut self, handle: u64, start: Option<ServiceStart>) {
        let was = match start {
            Some(start) => self.service_starts.insert(handle, start),
            None => self.service_starts.remove(&handle),
        };
        if was != start {
            self.records.insert(LEADER_RECORD | u128::from(handle));
        }
    }

    fn forget_starts(&mut self) {
        let handles: Vec<u64> = self.service_starts.keys().copied().collect();
        for handle in handles {
            self.set_start(handle, None);
        }
    }

    fn step_starts(&mut self, hour: i32, dirty: &mut BTreeMap<u64, u8>, deleted: &[u64], touched: &[u64], whole: bool) {
        let prior = self.prior;
        if whole || prior != PriorLeaders::Complete {
            let mut gone: Vec<u64> = self.service_starts.keys().copied().filter(|handle| !self.leaders.contains_key(handle)).collect();
            gone.sort_unstable();
            for handle in gone {
                self.set_start(handle, None);
            }
            let mut handles: Vec<u64> = self.leaders.keys().copied().collect();
            handles.sort_unstable();
            for handle in handles {
                let prev = self.service_starts.get(&handle).copied();
                let start = step_service_start(hour, prior, prev);
                if prev != Some(start) {
                    *dirty.entry(handle).or_default() |= DIRTY_LEADER;
                }
                self.set_start(handle, Some(start));
            }
            return;
        }
        for &handle in deleted {
            if !self.leaders.contains_key(&handle) {
                self.set_start(handle, None);
            }
        }
        for &handle in touched {
            if self.leaders.contains_key(&handle) && !self.service_starts.contains_key(&handle) {
                *dirty.entry(handle).or_default() |= DIRTY_LEADER;
                self.set_start(handle, Some(step_service_start(hour, prior, None)));
            }
        }
    }

    fn set_prior(&mut self, prior: PriorLeaders) {
        if self.prior != prior {
            self.prior = prior;
            self.records.insert(HEADER);
        }
    }

    fn absorb_trait_dates(&mut self, dates: &In<'_>, dirty: &mut BTreeMap<u64, u8>) {
        if !dates.complete() {
            return;
        }
        let rows: Vec<(u32, u128)> = if (dates.whole && !dates.resumed) || dates.moved { dates.rows() } else { dates.touched() };
        let mut read: Vec<((bool, i64, u128), u128, &[u8], i64, i64, Option<i64>)> = Vec::with_capacity(rows.len());
        for (slot, key) in rows {
            let Some(spelling) = dates.text(self.trait_date_fields[3], slot).filter(|b| !b.is_empty()) else {
                continue;
            };
            let (Some(first_hour), Some(first_class)) = (dates.number(self.trait_date_fields[0], slot), dates.number(self.trait_date_fields[1], slot)) else {
                continue;
            };
            let gained = dates.number(self.trait_date_fields[2], slot);
            let order = match gained.or((first_class == i64::from(GAIN_GAINED)).then_some(first_hour)) {
                Some(gain) => (true, gain, u128::MAX - key),
                None => (false, first_hour, key),
            };
            read.push((order, key, spelling, first_hour, first_class, gained));
        }
        read.sort_unstable_by_key(|row| row.0);
        for (_, key, spelling, first_hour, first_class, gained) in read {
            let leader = (key >> 32) as u64;
            let tok_id = self.intern_trait(spelling);
            let date_key = (leader, tok_id);
            let mut next = fold_trait_date(self.trait_dates.get(&date_key).copied(), first_hour as i32, first_class as u8);
            if let Some(gained) = gained {
                next = fold_trait_date(Some(next), gained as i32, GAIN_GAINED);
            }
            if self.trait_dates.insert(date_key, next) != Some(next) {
                *dirty.entry(leader).or_default() |= DIRTY_TRAITS;
                self.records.insert(LEADER_RECORD | u128::from(leader));
            }
        }
    }

    fn write_leader(&mut self, handle: u64, flags: u8, held: &Holders, at: &Hour<'_>) {
        let Some(leader) = self.leaders.get(&handle).copied() else {
            return self.drop_rows(handle);
        };
        if leader.kind != KIND_ARMY && leader.kind != KIND_NAVY || leader.owner == fold::ZERO_COUNTRY {
            return self.drop_rows(handle);
        }
        let holding = held.holding();
        let placed = holding.slots_of_id(leader.owner).filter(|&slot| holding.held(slot)).find_map(|slot| held.country(slot));
        let key = handle.to_string();
        let plain_tag = if (flags & (DIRTY_TRAITS | DIRTY_TRAINING)) != 0 {
            placed.and_then(|country| {
                country.cells[3]
                    .text()
                    .and_then(TextValue::text)
                    .map(|t| t.as_str().split_once('#').map_or(t.as_str(), |(a, _)| a).to_owned())
            })
        } else {
            None
        };
        if (flags & DIRTY_LEADER) != 0 {
            let (flag, tag_cell, flag_key) = match placed {
                Some(country) => {
                    let tag_cell = country.cells[3].clone();
                    let flag_key = match country.key.as_str().split_once('#') {
                        Some((tag, _)) if !tag.is_empty() => NameKey::Recorded(Arc::from(tag)),
                        _ => NameKey::Code(NO_FLAG),
                    };
                    (country.cells[2].clone(), tag_cell, flag_key)
                }
                None => (Cell::Empty, Cell::Text(TextValue::NotRecorded(reason(NO_OWNER))), NameKey::Code(NO_FLAG)),
            };
            let characters = at.input(3);
            let (name, name_key) = if characters.complete() {
                let character = crate::leaders::person_of(&characters, self.character, leader.character);
                (person(&self.names, character), token_key(character))
            } else {
                unread_name(&characters.refused("The commander's name is"))
            };
            let art_key = portrait_key(&at.input(4), self.portraits, leader.character, leader.kind).unwrap_or(NameKey::Code(NO_PORTRAIT));
            let portrait = commander_art(&art_key).unwrap_or(Cell::Empty);
            let (skill_val, max_skill_val, next_req_val) = match leader.skill {
                None => {
                    let why = reason(SKILL_MISSING);
                    (Value::NotRecorded(why.clone()), Value::NotRecorded(why.clone()), Value::NotRecorded(why))
                }
                Some(level) => {
                    let lvl = i32::try_from(level).unwrap_or(-1);
                    let max_val = match maximum_skill(lvl, |l| self.definitions.leader_skill_cost(l, leader.category).ok()) {
                        Some(ceiling) => integer(i64::from(ceiling)),
                        None => match self.definitions.leader_skill_cost(lvl, leader.category) {
                            Err(why) => Value::NotRecorded(reason(&why)),
                            Ok(_) => Value::NotRecorded(reason(MAX_SKILL_MISSING)),
                        },
                    };
                    let req_val = match self.definitions.leader_skill_cost(lvl, leader.category) {
                        Ok(Some(pts)) => integer(required_experience_raw(pts)),
                        Ok(None) => Value::NotApplicable(reason(AT_MAX_SKILL)),
                        Err(why) => Value::NotRecorded(reason(&why)),
                    };
                    (integer(level), max_val, req_val)
                }
            };
            let [fought, won, lost] = battle_counts(&self.bank, &self.uncounted, &at.input(8), self.battles, handle);
            let (service_kind, service_hour) = match self.service_starts.get(&handle).copied() {
                Some(ServiceStart::Since { hour }) => (known_text(SERVICE_SINCE), Cell::Value(integer(i64::from(hour)))),
                Some(ServiceStart::Before { hour }) => (known_text(SERVICE_BEFORE), Cell::Value(integer(i64::from(hour)))),
                Some(ServiceStart::Unknown { reason: why }) => (known_text(SERVICE_UNKNOWN), Cell::Value(Value::NotRecorded(reason(why)))),
                None => (known_text(SERVICE_UNKNOWN), Cell::Value(Value::NotRecorded(reason("Service start was not recorded")))),
            };
            let traits = at.input(5);
            let traits_status = if traits.complete() {
                Cell::Empty
            } else {
                Cell::Text(TextValue::NotRecorded(reason(&traits.refused("The commander's traits are"))))
            };
            let training_in = at.input(7);
            let training_status = if training_in.complete() {
                Cell::Empty
            } else {
                Cell::Text(TextValue::NotRecorded(reason(&training_in.refused("Trait training is"))))
            };
            let leader_key = NameKey::List(vec![
                NameKey::Code(LEADER_ROW),
                name_key,
                art_key,
                NameKey::Id(u64::from(leader.kind)),
                NameKey::Id(u64::from(leader.category as u32)),
                flag_key,
            ]);
            let cells = vec![
                Cell::Empty,
                known_text(ROW_LEADER),
                Cell::Text(name),
                portrait,
                Cell::Text(rank(&self.names, leader.kind, leader.category)),
                tag_cell,
                flag,
                Cell::Value(integer(i64::from(leader.kind))),
                Cell::Value(skill_val),
                Cell::Value(max_skill_val),
                Cell::Value(integer(leader.components[0])),
                Cell::Value(integer(leader.components[1])),
                Cell::Value(integer(leader.components[2])),
                Cell::Value(integer(leader.components[3])),
                Cell::Value(integer(leader.experience)),
                Cell::Value(next_req_val),
                Cell::Value(fought),
                Cell::Value(won),
                Cell::Value(lost),
                service_kind,
                service_hour,
                traits_status,
                training_status,
                Cell::Value(integer(i64::from(leader.character))),
                Cell::Value(integer(i64::from(leader.category))),
            ];
            let row = RowKey::new(key.clone());
            self.keyed.set(&row, leader_key);
            self.shown.set((handle, 0, 0), row, cells);
        }

        if (flags & DIRTY_TRAITS) != 0 {
            let traits = at.input(5);
            let held_traits: Vec<(u32, u16)> = if traits.complete() {
                self.traits.range((handle, 0)..=(handle, u32::MAX)).map(|(&(_, ord), &tok_id)| (ord, tok_id)).collect()
            } else {
                Vec::new()
            };
            let trait_ords: Vec<u32> = held_traits.iter().map(|(ord, _)| *ord).collect();
            for old_ord in self.listed_traits.remove(&handle).unwrap_or_default() {
                if !trait_ords.contains(&old_ord) {
                    self.shown.remove((handle, 1, old_ord));
                    self.keyed.forget(&RowKey::new(format!("{key}/t/{old_ord}")));
                }
            }
            for (ord, tok_id) in held_traits {
                let tok = self.trait_bytes(tok_id);
                let (tname, tart) = held_trait_cells(&self.names, &self.definitions, tok, plain_tag.as_deref());
                let trait_key = NameKey::List(vec![NameKey::Code(TRAIT_ROW), NameKey::Bytes(tok.into()), tag_key(plain_tag.as_deref())]);
                let (dkind, dhour) = match self.trait_dates.get(&(handle, tok_id)).copied() {
                    Some((h, class)) => (known_text(date_class_text(class)), Cell::Value(integer(i64::from(h)))),
                    None => (Cell::Empty, Cell::Value(Value::NotRecorded(reason(TRAIT_DATE_MISSING)))),
                };
                let mut row = vec![Cell::Empty; COLUMNS.len()];
                row[0] = known_text(&key);
                row[1] = known_text(ROW_TRAIT);
                row[2] = tname;
                row[3] = tart;
                row[19] = dkind;
                row[20] = dhour;
                let trait_row = RowKey::new(format!("{key}/t/{ord}"));
                self.keyed.set(&trait_row, trait_key);
                self.shown.set((handle, 1, ord), trait_row, row);
            }
            if !trait_ords.is_empty() {
                self.listed_traits.insert(handle, trait_ords);
            }
        }

        if (flags & DIRTY_TRAINING) != 0 {
            let training_in = at.input(7);
            let held_training: Vec<(u32, TrainingEntry)> = if training_in.complete() {
                self.training.range((handle, 0)..=(handle, u32::MAX)).map(|(&(_, ord), &entry)| (ord, entry)).collect()
            } else {
                Vec::new()
            };
            let train_ords: Vec<u32> = held_training.iter().map(|(ord, _)| *ord).collect();
            for old_ord in self.listed_training.remove(&handle).unwrap_or_default() {
                if !train_ords.contains(&old_ord) {
                    self.shown.remove((handle, 2, old_ord));
                    self.keyed.forget(&RowKey::new(format!("{key}/x/{old_ord}")));
                }
            }
            let tokens_in = at.input(9);
            let mut read_tokens = Vec::new();
            for (ord, entry) in held_training {
                let token = u32::try_from(entry.token_id).ok();
                read_tokens.extend(token);
                let found = token.map(|id| self.lexicon.spelling(&tokens_in, id));
                let spelled = token.zip(found.as_ref()).map(|(id, found)| Spelled::of(found, id));
                let tname = training_name(&self.names, &self.definitions, spelled, plain_tag.as_deref());
                let req = match spelled {
                    Some(Spelled::Spelling(spelling)) => match self.definitions.leader_trait_required(spelling) {
                        Ok(Some(pts)) => integer(required_experience_raw(pts)),
                        Ok(None) => Value::NotRecorded(reason(TRAIT_REQ_ABSENT)),
                        Err(why) => Value::NotRecorded(reason(&why)),
                    },
                    Some(Spelled::Unspelled(_)) | None => Value::NotRecorded(reason(UNSPELLED_TRAINING)),
                    Some(Spelled::Unread(why)) => Value::NotRecorded(reason(why)),
                };
                let training_key = NameKey::List(vec![NameKey::Code(TRAINING_ROW), spelled.map_or(NameKey::Code(NO_TOKEN), |spelled| spelled.key()), tag_key(plain_tag.as_deref())]);
                let mut row = vec![Cell::Empty; COLUMNS.len()];
                row[0] = known_text(&key);
                row[1] = known_text(ROW_TRAINING);
                row[2] = Cell::Text(tname);
                row[3] = training_art(spelled);
                row[14] = Cell::Value(integer(entry.experience));
                row[15] = Cell::Value(req);
                let training_row = RowKey::new(format!("{key}/x/{ord}"));
                self.keyed.set(&training_row, training_key);
                self.shown.set((handle, 2, ord), training_row, row);
            }
            if !train_ords.is_empty() {
                self.listed_training.insert(handle, train_ords);
            }
            self.read(handle, read_tokens);
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.listed_traits.clear();
        self.listed_training.clear();
        self.reads.clear();
        self.by_token.clear();
        self.keyed.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(why.clone()));
        self.refused = true;
        if self.why.as_ref() != Some(why) {
            self.why = Some(why.clone());
            self.records.insert(HEADER);
        }
    }

    fn owners_moved(&mut self, held: &Holders, dirty: &mut BTreeMap<u64, u8>) {
        let holding = held.holding();
        let mut owners: BTreeSet<u32> = BTreeSet::new();
        for &slot in held.changed() {
            let now: Vec<u32> = holding.ids_of_slot(slot).collect();
            owners.extend(self.members.remove(&slot).unwrap_or_default());
            owners.extend(now.iter().copied());
            if !now.is_empty() {
                self.members.insert(slot, now);
            }
        }
        for owner in owners {
            for &handle in self.by_owner.get(&owner).into_iter().flatten() {
                *dirty.entry(handle).or_default() |= DIRTY_ALL;
            }
        }
    }

    fn header(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.u8(prior_index(self.prior));
        dataset::put_missing(&mut w, self.why.as_ref());
        w.bytes
    }

    fn leader_bytes(&self, handle: u64) -> Option<Vec<u8>> {
        let start = self.service_starts.get(&handle).copied();
        let mut dates: Vec<(&[u8], (i32, u8))> = self
            .trait_dates
            .range((handle, 0)..=(handle, u16::MAX))
            .map(|(&(_, tok_id), &date)| (self.trait_bytes(tok_id), date))
            .collect();
        dates.sort_unstable_by(|a, b| a.0.cmp(b.0));
        if start.is_none() && dates.is_empty() {
            return None;
        }
        let mut w = Writer::default();
        w.opt(&start, |w, start| put_start(w, *start));
        w.list(&dates, |w, (spelling, (hour, class))| {
            w.list(spelling, |w, byte| w.u8(*byte));
            w.i64(i64::from(*hour));
            w.u8(*class);
        });
        Some(w.bytes)
    }

    fn load(&mut self, key: u128, bytes: &[u8]) -> Result<(), CodecError> {
        let mut r = Reader::new(bytes);
        match key & (0xff << 120) {
            HEADER => {
                self.prior = prior_at(r.u8()?)?;
                if let Some(why) = dataset::take_missing(&mut r)? {
                    self.refuse(why);
                }
            }
            LEADER_RECORD => {
                let handle = key as u64;
                if let Some(start) = r.opt(get_start)? {
                    self.service_starts.insert(handle, start);
                }
                let dates = r.list(|r| {
                    let spelling = r.list(|r| r.u8())?;
                    let hour = get_hour(r)?;
                    Ok((spelling, (hour, r.u8()?)))
                })?;
                for (spelling, date) in dates {
                    let tok_id = self.intern_trait(&spelling);
                    self.trait_dates.insert((handle, tok_id), date);
                }
            }
            _ => return Err(CodecError::BadTag((key >> 120) as u8)),
        }
        if r.is_done() { Ok(()) } else { Err(CodecError::BadNumber) }
    }
}

impl Fold for LeaderCareerFold {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let (holders, leaders, characters, portraits, traits, trait_dates, training, battles, tokens) = (
            at.input(0),
            at.input(2),
            at.input(3),
            at.input(4),
            at.input(5),
            at.input(6),
            at.input(7),
            at.input(8),
            at.input(9),
        );
        self.lexicon.hour(&tokens);
        hold_battles(&mut self.bank, &battles, self.battles, (&at.input(10), &at.input(11), self.sides));
        let reread = std::mem::take(&mut self.whole);
        let from_import = std::mem::take(&mut self.from_import);
        let fast_import = from_import
            && !self.refused
            && !at.fresh
            && leaders.complete()
            && leaders.resumed
            && !leaders.moved
            && (!characters.whole || characters.resumed)
            && !characters.moved
            && (!portraits.whole || portraits.resumed)
            && !portraits.moved
            && (!traits.whole || traits.resumed)
            && !traits.moved
            && (!trait_dates.whole || trait_dates.resumed)
            && !trait_dates.moved
            && (!training.whole || training.resumed)
            && !training.moved
            && (!battles.whole || battles.resumed)
            && !battles.moved
            && (!tokens.whole || tokens.resumed)
            && !tokens.moved
            && !held.renamed()
            && !held.whole()
            && held.changed().is_empty()
            && self.prior == PriorLeaders::Complete;

        let mut dirty: BTreeMap<u64, u8> = BTreeMap::new();
        if leaders.complete() {
            let whole = leaders.whole || leaders.moved || reread;
            let mut deleted = Vec::new();
            let mut touched = Vec::new();
            if whole {
                self.forget_leaders();
                for (slot, key) in leaders.rows() {
                    let leader = self.read_leader(&leaders, slot);
                    self.insert_leader(key as u64, leader);
                }
                if fast_import {
                    for &(_, key) in leaders.deleted() {
                        *dirty.entry(key as u64).or_default() |= DIRTY_ALL;
                        deleted.push(key as u64);
                    }
                    for (_, key) in leaders.touched() {
                        *dirty.entry(key as u64).or_default() |= DIRTY_ALL;
                        touched.push(key as u64);
                    }
                }
            } else {
                for &(_, key) in leaders.deleted() {
                    if let Some(old) = self.leaders.remove(&(key as u64)) {
                        self.unindex(key as u64, &old);
                        *dirty.entry(key as u64).or_default() |= DIRTY_ALL;
                    }
                    deleted.push(key as u64);
                }
                for (slot, key) in leaders.touched() {
                    let leader = self.read_leader(&leaders, slot);
                    let flags = self.insert_leader(key as u64, leader);
                    if flags != 0 {
                        *dirty.entry(key as u64).or_default() |= flags;
                    }
                    touched.push(key as u64);
                }
            }
            self.step_starts(at.hour, &mut dirty, &deleted, &touched, whole && !fast_import);
            self.set_prior(PriorLeaders::Complete);
        } else {
            self.set_prior(prior_of(&leaders));
            self.forget_starts();
            self.forget_leaders();
        }

        if traits.whole || traits.moved || reread {
            self.traits.clear();
            if traits.complete() {
                for (slot, key) in traits.rows() {
                    let tok_id = self.intern_trait(traits.text(self.trait_token, slot).unwrap_or_default());
                    self.traits.insert(((key >> 32) as u64, key as u32), tok_id);
                }
                if fast_import {
                    for &(_, key) in traits.deleted() {
                        *dirty.entry((key >> 32) as u64).or_default() |= DIRTY_TRAITS;
                    }
                    for (_, key) in traits.touched() {
                        *dirty.entry((key >> 32) as u64).or_default() |= DIRTY_TRAITS;
                    }
                }
            }
        } else if traits.complete() {
            for &(_, key) in traits.deleted() {
                self.traits.remove(&((key >> 32) as u64, key as u32));
                *dirty.entry((key >> 32) as u64).or_default() |= DIRTY_TRAITS;
            }
            for (slot, key) in traits.touched() {
                let tok_id = self.intern_trait(traits.text(self.trait_token, slot).unwrap_or_default());
                self.traits.insert(((key >> 32) as u64, key as u32), tok_id);
                *dirty.entry((key >> 32) as u64).or_default() |= DIRTY_TRAITS;
            }
        }

        self.absorb_trait_dates(&trait_dates, &mut dirty);

        let mut exp_only_training: Vec<(u64, u32, i64)> = Vec::new();
        if training.whole || training.moved || reread {
            self.training.clear();
            if training.complete() {
                for (slot, key) in training.rows() {
                    let list = ((key >> 32) & 1) as u8;
                    if trait_experience_kind(list) != TraitExperienceKind::Training {
                        continue;
                    }
                    let leader = (key >> 33) as u64;
                    let ord = key as u32;
                    let token_id = training.number(self.trait_exp_fields[0], slot).unwrap_or(-1) as i32;
                    let experience = training.number(self.trait_exp_fields[1], slot).unwrap_or(0);
                    self.training.insert((leader, ord), TrainingEntry { token_id, experience });
                }
                if fast_import {
                    self.reads.clear();
                    self.by_token.clear();
                    let mut by_leader: HashMap<u64, Vec<u32>> = HashMap::new();
                    for (&(leader, _), entry) in &self.training {
                        if let Ok(tok) = u32::try_from(entry.token_id) {
                            by_leader.entry(leader).or_default().push(tok);
                        }
                    }
                    for (leader, toks) in by_leader {
                        self.read(leader, toks);
                    }
                    for &(_, key) in training.deleted() {
                        if trait_experience_kind(((key >> 32) & 1) as u8) == TraitExperienceKind::Training {
                            *dirty.entry((key >> 33) as u64).or_default() |= DIRTY_TRAINING;
                        }
                    }
                    for (_, key) in training.touched() {
                        if trait_experience_kind(((key >> 32) & 1) as u8) == TraitExperienceKind::Training {
                            *dirty.entry((key >> 33) as u64).or_default() |= DIRTY_TRAINING;
                        }
                    }
                }
            }
        } else if training.complete() {
            for &(_, key) in training.deleted() {
                let list = ((key >> 32) & 1) as u8;
                if trait_experience_kind(list) == TraitExperienceKind::Training {
                    let leader = (key >> 33) as u64;
                    self.training.remove(&(leader, key as u32));
                    *dirty.entry(leader).or_default() |= DIRTY_TRAINING;
                }
            }
            for (slot, key) in training.touched() {
                let list = ((key >> 32) & 1) as u8;
                if trait_experience_kind(list) != TraitExperienceKind::Training {
                    continue;
                }
                let leader = (key >> 33) as u64;
                let ord = key as u32;
                let token_id = training.number(self.trait_exp_fields[0], slot).unwrap_or(-1) as i32;
                let experience = training.number(self.trait_exp_fields[1], slot).unwrap_or(0);
                let entry = TrainingEntry { token_id, experience };
                match self.training.insert((leader, ord), entry) {
                    Some(prev) if prev == entry => {}
                    Some(prev) if prev.token_id == entry.token_id => {
                        exp_only_training.push((leader, ord, experience));
                    }
                    _ => {
                        *dirty.entry(leader).or_default() |= DIRTY_TRAINING;
                    }
                }
            }
        }

        for (_, key) in characters.touched().into_iter().chain(characters.deleted().iter().copied()) {
            for &handle in self.by_character.get(&(key as u32)).into_iter().flatten() {
                *dirty.entry(handle).or_default() |= DIRTY_LEADER;
            }
        }
        for (_, key) in portraits.touched().into_iter().chain(portraits.deleted().iter().copied()) {
            for &handle in self.by_character.get(&(key as u32)).into_iter().flatten() {
                *dirty.entry(handle).or_default() |= DIRTY_LEADER;
            }
        }
        for (_, key) in battles.touched().into_iter().chain(battles.deleted().iter().copied()) {
            *dirty.entry(key as u64).or_default() |= DIRTY_LEADER;
        }

        let why = holding
            .refused()
            .cloned()
            .or_else(|| (!leaders.complete()).then(|| leaders.refused("Commanders are")));
        if let Some(why) = why {
            if !self.refused || leaders.moved || holders.moved {
                self.refuse(&why);
            }
            return;
        }

        let all = !fast_import
            && (self.refused
                || reread
                || leaders.whole
                || characters.whole
                || characters.moved
                || portraits.whole
                || portraits.moved
                || traits.whole
                || traits.moved
                || trait_dates.whole
                || trait_dates.moved
                || training.whole
                || training.moved
                || battles.whole
                || battles.moved
                || tokens.whole
                || tokens.moved
                || held.renamed()
                || held.whole());
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
            self.why = None;
            self.records.insert(HEADER);
        }
        if all {
            for &handle in self.leaders.keys() {
                dirty.insert(handle, DIRTY_ALL);
            }
            for &handle in self.listed_traits.keys() {
                dirty.insert(handle, DIRTY_ALL);
            }
            for &handle in self.listed_training.keys() {
                dirty.insert(handle, DIRTY_ALL);
            }
            for (handle, ..) in self.shown.ids() {
                dirty.insert(handle, DIRTY_ALL);
            }
            self.members = holding.slots().map(|slot| (slot, holding.ids_of_slot(slot).collect())).collect();
        } else {
            if fast_import {
                self.members = holding.slots().map(|slot| (slot, holding.ids_of_slot(slot).collect())).collect();
            }
            for (_, key) in tokens.touched().into_iter().chain(tokens.deleted().iter().copied()) {
                for &handle in self.by_token.get(&(key as u32)).into_iter().flatten() {
                    *dirty.entry(handle).or_default() |= DIRTY_TRAINING;
                }
            }
            self.owners_moved(held, &mut dirty);
        }
        for (&handle, &flags) in &dirty {
            if flags == DIRTY_EXP_ONLY {
                if let Some(&leader) = self.leaders.get(&handle)
                    && (leader.kind == KIND_ARMY || leader.kind == KIND_NAVY)
                    && leader.owner != fold::ZERO_COUNTRY
                    && self.shown.has((handle, 0, 0))
                {
                    self.shown.set_cell((handle, 0, 0), 14, Cell::Value(integer(leader.experience)));
                    continue;
                }
                self.write_leader(handle, DIRTY_LEADER, held, at);
            } else {
                let effective = if (flags & DIRTY_EXP_ONLY) != 0 { (flags & !DIRTY_EXP_ONLY) | DIRTY_LEADER } else { flags };
                self.write_leader(handle, effective, held, at);
            }
        }
        if !all && !exp_only_training.is_empty() {
            let mut rebuild_training: BTreeSet<u64> = BTreeSet::new();
            for (leader, ord, experience) in exp_only_training {
                if dirty.get(&leader).is_some_and(|&f| (f & DIRTY_TRAINING) != 0) || rebuild_training.contains(&leader) {
                    continue;
                }
                if self.shown.has((leader, 2, ord)) {
                    self.shown.set_cell((leader, 2, ord), 14, Cell::Value(integer(experience)));
                } else {
                    rebuild_training.insert(leader);
                }
            }
            for leader in rebuild_training {
                self.write_leader(leader, DIRTY_TRAINING, held, at);
            }
        }
        self.shown.populate(Population::default());
    }

    fn gap(&mut self, why: &str) {
        self.set_prior(PriorLeaders::Gap);
        self.forget_starts();
        self.forget_leaders();
        self.traits.clear();
        self.training.clear();
        self.lexicon.forget();
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.keyed.settle();
        self.bank.settle();
        self.uncounted.settle();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.keyed.settle();
        self.bank.settle();
        self.uncounted.settle();
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.keyed.settle();
        self.bank.settle();
        self.uncounted.settle();
        self.shown.settle()
    }

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        battles_joined(&mut self.bank, &mut self.uncounted, seam);
        self.whole = true;
        self.from_import = false;
    }

    fn table(&self) -> &dyn dataset::ShownOut {
        &self.shown
    }

    fn table_mut(&mut self) -> &mut dyn dataset::ShownOut {
        &mut self.shown
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        if !self.shown.export(handover::SHOWN, out) {
            return false;
        }
        out(HEADER, &self.header());
        let handles: BTreeSet<u64> = self.service_starts.keys().copied().chain(self.trait_dates.keys().map(|&(handle, _)| handle)).collect();
        for handle in handles {
            if let Some(bytes) = self.leader_bytes(handle) {
                out(LEADER_RECORD | u128::from(handle), &bytes);
            }
        }
        self.bank.export(BANK, out) && self.uncounted.export(UNCOUNTED, out) && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SHOWN, handover::OWN, handover::OWN + 1, BANK, BANK + 1, BANK + 2, UNCOUNTED, UNCOUNTED + 1, handover::KEYS])?;
        self.shown.import(handover::SHOWN, records)?;
        let ids: Vec<(u64, u8, u32)> = self.shown.ids().collect();
        for (handle, kind, ordinal) in ids {
            match kind {
                1 => self.listed_traits.entry(handle).or_default().push(ordinal),
                2 => self.listed_training.entry(handle).or_default().push(ordinal),
                _ => {}
            }
        }
        for (key, bytes) in records.iter().filter(|(key, _)| [handover::OWN, handover::OWN + 1].contains(&handover::part(*key))) {
            self.load(*key, bytes).map_err(unreadable)?;
        }
        self.bank.import(BANK, records)?;
        self.uncounted.import(UNCOUNTED, records)?;
        self.keyed.import(records)?;
        self.whole = true;
        self.from_import = true;
        self.records.clear();
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let records = std::mem::take(&mut self.records);
        let keyed = self.keyed.changed(out);
        let bank = self.bank.changed(BANK, out) & self.uncounted.changed(UNCOUNTED, out);
        if !self.shown.changed(handover::SHOWN, out) {
            return false;
        }
        for key in records {
            let bytes = if key == HEADER { Some(self.header()) } else { self.leader_bytes(key as u64) };
            out(key, bytes.as_deref());
        }
        keyed && bank
    }

    fn reach(&self) -> Option<u32> {
        Some(1)
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(HEADER, &self.header());
        let handles: BTreeSet<u64> = self.service_starts.keys().copied().chain(self.trait_dates.keys().map(|&(handle, _)| handle)).collect();
        for handle in handles {
            if let Some(bytes) = self.leader_bytes(handle) {
                out(LEADER_RECORD | u128::from(handle), &bytes);
            }
        }
        self.bank.export_kept(BANK, out) && self.uncounted.export_packed(UNCOUNTED, out)
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::OWN, handover::OWN + 1, BANK, BANK + 1, BANK + 2, UNCOUNTED, UNCOUNTED + 1])?;
        for (key, bytes) in records.iter().filter(|(key, _)| [handover::OWN, handover::OWN + 1].contains(&handover::part(*key))) {
            self.load(*key, bytes).map_err(unreadable)?;
        }
        self.bank.import_kept(BANK, records)?;
        self.uncounted.import_packed(UNCOUNTED, records)?;
        self.whole = true;
        self.from_import = true;
        self.records.clear();
        Ok(())
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let records = std::mem::take(&mut self.records);
        let bank = self.bank.changed_kept(BANK, out) & self.uncounted.changed_packed(UNCOUNTED, out);
        for key in records {
            let bytes = if key == HEADER { Some(self.header()) } else { self.leader_bytes(key as u64) };
            out(key, bytes.as_deref());
        }
        bank
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}
