use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use dataset::definitions::{LEXICON, Lexicon, NamingLook};
use dataset::fold::{self, Dataset, Facts, Fold, Holder, Holders, Hour, Input, Seed, Stored};
use dataset::handover::{self, Kept};
use dataset::rows::{Population, reason};
use dataset::stream::{Dark, Kind, Stream, StreamDataset};
use dataset::stream_out::HistoryOut;
use dataset::{ART, Arg, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, Shown, State, TAG};
use game_model::war_overview::{self, Capitulated, Capitulations, GoalCountry, NameArguments, NameKeys, WarGoal};
use replay_data::rows::TableId;
use widget_core::model::{Cell, CodecError, Column, Reader as WireReader, RowKey, Writer};
use widget_core::{Fixed, Text, TextValue, Value};

use crate::contributions::WAR;
use crate::war_view::{self, Follow, Reader, RelationKey, Seen, War, WarId};

pub static PARTICIPANTS: Descriptor = Descriptor {
    name: "wars.participants",
    version: 1,
    title: "War participants",
    shape: Shape::History,
    key: "The war's index among the wars followed in the stretch and the participant's canonical holder slot (index << 32 | slot) as key; the war as lane (its hour.number as a 64-bit rank, named by wars.war-labels); the side as id: 0 the recording client's side of the war, 1 the opposing side",
    columns: &[],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "An hour the war overview cannot be read (a war table not complete, an unresolved country, no viewpoint) is blind and a recording gap is a gap: either ends every run unseen, and a war seen again after it is a new war, never invented history",
};

pub static HISTORY: StreamDataset = StreamDataset {
    descriptor: &PARTICIPANTS,
    inputs: &war_view::INPUTS,
    kind: Kind::History,
    seed: Seed::RunStart,
    open: |_, _| Box::new(WarParticipants::default()),
};

pub const KIND: ColumnSpec = ColumnSpec::new("kind", CellKind::Text, "war for a war's own row; capitulation for a country that capitulated while taking part in the war").label("Row");
pub const LABEL: ColumnSpec = ColumnSpec::new(
    "label",
    CellKind::Text,
    "War rows: the war's name as the game builds it from the war relation it is represented by, the instigator's war goal type and the countries' names and adjectives, read through the recorded content",
)
.label("War");
pub const VIEWPOINT: ColumnSpec = ColumnSpec::new("viewpoint", CellKind::Value, "War rows: the canonical holder slot of the recording client's country, whose side is side 0").label("Viewpoint");
pub const VIEWPOINT_ATTACKS: ColumnSpec = ColumnSpec::new(
    "viewpoint-attacks",
    CellKind::Value,
    "War rows: 1 when the recording client's side holds the instigator of the war relation the war is represented by, 0 when it defends",
)
.label("Recording client attacks");
pub const INSTIGATOR: ColumnSpec = ColumnSpec::new("instigator", CellKind::Value, "War rows: the canonical holder slot of the instigator of the war relation the war is represented by").label("Instigator");
pub const DEFENDER: ColumnSpec = ColumnSpec::new("defender", CellKind::Value, "War rows: the canonical holder slot of the other country of the war relation the war is represented by").label("Defender");
pub const SLOT: ColumnSpec = ColumnSpec::new("slot", CellKind::Value, "Capitulation rows: the capitulated country's canonical holder slot").label("Slot");
pub const HOUR: ColumnSpec = ColumnSpec::new("hour", CellKind::Value, "Capitulation rows: the game hour the country capitulated, as recorded").label("Capitulated");

pub const WAR_ROW: &str = "war";
pub const CAPITULATION_ROW: &str = "capitulation";

pub const COLUMNS: [ColumnSpec; 12] = [KIND, WAR, LABEL, VIEWPOINT, VIEWPOINT_ATTACKS, INSTIGATOR, DEFENDER, NAME, PAINT, ART, TAG, SLOT];
const LAST_COLUMNS: [ColumnSpec; 1] = [HOUR];

pub static WAR_LABELS: Descriptor = Descriptor {
    name: "wars.war-labels",
    version: 1,
    title: "War labels",
    shape: Shape::Table,
    key: "w:hour.number for a war's own row; c:hour.number:TAG#slot@hour for a country that capitulated during the war, at the hour it capitulated; every war the recording client's viewpoint was in since the branch began keeps its row",
    columns: &[KIND, WAR, LABEL, VIEWPOINT, VIEWPOINT_ATTACKS, INSTIGATOR, DEFENDER, NAME, PAINT, ART, TAG, SLOT, HOUR],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A war's name is not recorded, naming why, while what it is built from is not read: the war relation it is represented by, the instigator's first war goal and its type, the war name prefix, a country's name or naming operands, a state's name, or the recording's content; a goal naming the reserved country is refused by name; which side attacks is not recorded while the war relation it is represented by is not known; a capitulation dated before its country's identity was seen, or by an identity not followed, is not shown; a war keeps the label it was last given after it ends",
};

const CAPITULATION_INPUT: usize = war_view::FIRST_FREE;
const GOALS_INPUT: usize = war_view::FIRST_FREE + 1;
const TOKENS_INPUT: usize = war_view::FIRST_FREE + 2;
const STATES_INPUT: usize = war_view::FIRST_FREE + 3;
const APPEARANCE_INPUT: usize = war_view::FIRST_FREE + 4;
const POLITICS_INPUT: usize = war_view::FIRST_FREE + 5;
const PARTIES_INPUT: usize = war_view::FIRST_FREE + 6;
const AUTONOMY_INPUT: usize = war_view::FIRST_FREE + 7;
const OWNED_INPUT: usize = 4;
const RULES_INPUT: usize = 7;

const OWNED_COLUMNS: [&str; 5] = ["first_country", "second_country", "retired", "first_goal_count", "second_goal_count"];
const GOAL_COLUMNS: [&str; 6] = ["resolved", "type_token", "state_count", "first_state", "country_count", "first_country"];
const APPEARANCE_COLUMNS: [&str; 4] = ["name_tag", "cosmetic_tag", "leader_ideology", "overlord"];

pub const LABEL_INPUTS: [Input; 17] = [
    war_view::INPUTS[0],
    war_view::INPUTS[1],
    war_view::INPUTS[2],
    war_view::INPUTS[3],
    Input { table: TableId::WarOwnedRelations, columns: &OWNED_COLUMNS, keyed: false },
    war_view::INPUTS[5],
    war_view::INPUTS[6],
    Input { table: TableId::WarNameRules, columns: &["prefix", "viewpoint"], keyed: false },
    war_view::INPUTS[8],
    Input { table: TableId::Capitulation, columns: &["capitulated", "capitulated_hour"], keyed: false },
    Input { table: TableId::WarRelationGoals, columns: &GOAL_COLUMNS, keyed: true },
    LEXICON,
    Input { table: TableId::States, columns: &["custom_name", "owner_name"], keyed: true },
    Input { table: TableId::CountryAppearance, columns: &APPEARANCE_COLUMNS, keyed: true },
    Input { table: TableId::Politics, columns: &["ruling_party"], keyed: true },
    Input { table: TableId::PoliticalParties, columns: &["token"], keyed: true },
    Input { table: TableId::Autonomy, columns: &["state"], keyed: true },
];

pub static LABELS: Dataset = Dataset {
    descriptor: &WAR_LABELS,
    inputs: &LABEL_INPUTS,
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(WarLabels::new(facts), facts, &LABEL_INPUTS),
};

pub const NO_REPRESENTATIVE: &str = "The war relation this war is represented by is not known (a member's war overview score is not recorded), so its name is not recorded";
pub const NO_OWNED_GOALS: &str = "Not recorded: the representative relation's owned goal list";
pub const NO_GOAL: &str = "Not recorded: the instigator's first war goal";
pub const NO_PREFIX: &str = "Not recorded: the war name prefix";
pub const RESERVED_GOAL: &str = "The war goal names the reserved country, whose name this label does not read";
pub const OVERLORD_LOOP: &str = "The country's overlords lead back to the country itself";

pub fn lane(id: WarId) -> u64 {
    id.rank()
}

pub fn war_of(lane: u64) -> WarId {
    WarId { first_hour: ((lane >> 32) as u32 ^ 0x8000_0000).cast_signed(), number: lane as u32 }
}

pub fn run_key(war: &War, slot: u32) -> u64 {
    (war.index as u64) << 32 | u64::from(slot)
}

pub fn run_slot(key: u64) -> u32 {
    key as u32
}

#[derive(Default)]
pub struct Watch {
    reader: Reader,
    follow: Follow,
}

impl Watch {
    pub fn hour(&mut self, at: &Hour<'_>) -> Result<Seen, String> {
        if at.fresh {
            self.follow.restart();
        }
        match self.reader.read(at) {
            Ok(read) => Ok(self.follow.see(read, at.hour)),
            Err(why) => {
                self.follow.reset();
                Err(why)
            }
        }
    }

    pub fn gap(&mut self) {
        self.follow.restart();
    }

    pub fn parts(first: u8) -> [u8; 2] {
        Follow::parts(first)
    }

    pub fn settle(&mut self) {
        self.follow.settle();
    }

    pub fn export(&self, first: u8, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.follow.export(first, out)
    }

    pub fn import(&mut self, first: u8, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.follow.import(first, records)
    }

    pub fn changed(&mut self, first: u8, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.follow.changed(first, out)
    }

    pub fn canonical(&self) -> usize {
        self.reader.canonical()
    }
}

fn sides(war: &War) -> [(i64, &[u32]); 2] {
    [(0, war.viewpoint.as_slice()), (1, war.opposing.as_slice())]
}

#[derive(Default)]
pub struct WarParticipants {
    out: HistoryOut,
    watch: Watch,
    placed: Kept<u64, (u64, i64)>,
}

const PLACED_PART: u8 = handover::OWN;
const PARTICIPANTS_WATCH_PART: u8 = handover::OWN + 1;

fn put_placed(placed: &(u64, i64), w: &mut Writer) {
    w.u64(placed.0);
    w.i64(placed.1);
}

fn placed_of(r: &mut WireReader<'_>) -> Result<(u64, i64), CodecError> {
    Ok((r.u64()?, r.i64()?))
}

impl WarParticipants {
    fn dark(&mut self, dark: Dark) {
        self.placed.clear();
        self.out.dark(dark);
    }
}

impl Stream for WarParticipants {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        let seen = match self.watch.hour(at) {
            Ok(seen) => seen,
            Err(why) => return self.dark(Dark::Blind(Arc::from(why))),
        };
        let was_dark = self.out.lit();
        let mut next: BTreeMap<u64, (u64, i64)> = BTreeMap::new();
        for war in &seen.wars {
            for (side, members) in sides(war) {
                for &slot in members {
                    next.entry(run_key(war, slot)).or_insert((lane(war.id), side));
                }
            }
        }
        let gone: Vec<u64> = self.placed.keys().filter(|key| !next.contains_key(key)).copied().collect();
        for &key in &gone {
            self.out.absent(key);
        }
        for (&key, &(war, side)) in &next {
            let began = !was_dark && self.placed.get(&key) != Some(&(war, side));
            self.out.present(key, war, side, began);
        }
        for key in gone {
            self.placed.remove(&key);
        }
        for (key, placed) in next {
            if self.placed.get(&key) != Some(&placed) {
                self.placed.insert(key, placed);
            }
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.watch.gap();
        self.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.placed.settle();
        self.watch.settle();
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.out.export(handover::HISTORY, out) && self.placed.export(PLACED_PART, out, put_placed) && self.watch.export(PARTICIPANTS_WATCH_PART, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let mut parts = vec![handover::HISTORY, PLACED_PART];
        parts.extend(Watch::parts(PARTICIPANTS_WATCH_PART));
        handover::claimed(records, &parts)?;
        self.out.import(handover::HISTORY, records)?;
        self.placed.import(PLACED_PART, records, placed_of)?;
        self.watch.import(PARTICIPANTS_WATCH_PART, records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let history = self.out.changed(handover::HISTORY, out);
        let placed = self.placed.changed(PLACED_PART, out, put_placed);
        let watch = self.watch.changed(PARTICIPANTS_WATCH_PART, out);
        history && placed && watch
    }
}

#[derive(Clone, Copy)]
struct Fields {
    owned_first: usize,
    owned_second: usize,
    retired: usize,
    first_goals: usize,
    second_goals: usize,
    prefix: usize,
    capitulated: usize,
    capitulated_hour: usize,
    goal: [usize; 6],
    custom_name: usize,
    owner_name: usize,
    appearance: [usize; 4],
    ruling_party: usize,
    party_token: usize,
    autonomy: usize,
}

impl Fields {
    fn new() -> Self {
        let c = fold::column;
        Self {
            owned_first: c(TableId::WarOwnedRelations, "first_country"),
            owned_second: c(TableId::WarOwnedRelations, "second_country"),
            retired: c(TableId::WarOwnedRelations, "retired"),
            first_goals: c(TableId::WarOwnedRelations, "first_goal_count"),
            second_goals: c(TableId::WarOwnedRelations, "second_goal_count"),
            prefix: c(TableId::WarNameRules, "prefix"),
            capitulated: c(TableId::Capitulation, "capitulated"),
            capitulated_hour: c(TableId::Capitulation, "capitulated_hour"),
            goal: GOAL_COLUMNS.map(|name| c(TableId::WarRelationGoals, name)),
            custom_name: c(TableId::States, "custom_name"),
            owner_name: c(TableId::States, "owner_name"),
            appearance: APPEARANCE_COLUMNS.map(|name| c(TableId::CountryAppearance, name)),
            ruling_party: c(TableId::Politics, "ruling_party"),
            party_token: c(TableId::PoliticalParties, "token"),
            autonomy: c(TableId::Autonomy, "state"),
        }
    }
}

const NAMING_TABLES: [(usize, TableId); 10] = [
    (war_view::LINKS, TableId::CountryLinks),
    (OWNED_INPUT, TableId::WarOwnedRelations),
    (RULES_INPUT, TableId::WarNameRules),
    (GOALS_INPUT, TableId::WarRelationGoals),
    (TOKENS_INPUT, TableId::LexicalTokens),
    (STATES_INPUT, TableId::States),
    (APPEARANCE_INPUT, TableId::CountryAppearance),
    (POLITICS_INPUT, TableId::Politics),
    (PARTIES_INPUT, TableId::PoliticalParties),
    (AUTONOMY_INPUT, TableId::Autonomy),
];

#[derive(Clone, PartialEq, Eq)]
struct Named {
    representative: Option<RelationKey>,
    allied: [Result<bool, &'static str>; 2],
    label: TextValue,
}

type Identity = (u32, Arc<str>);

pub struct WarLabels {
    shown: Shown<u64>,
    watch: Watch,
    fields: Fields,
    lexicon: Lexicon,
    names: Arc<dataset::Names>,
    definitions: Arc<dataset::definitions::Definitions>,
    named: HashMap<WarId, Named>,
    spans: HashMap<WarId, HashMap<u32, Vec<(i32, i32)>>>,
    capitulations: Capitulations<Identity>,
    capitulation_ids: HashMap<String, u64>,
    previous: Option<i32>,
}

fn columns() -> Vec<Column> {
    COLUMNS.iter().chain(&LAST_COLUMNS).map(|c| Column::new(c.key, c.label)).collect()
}

fn integer<T: Into<i128>>(value: T) -> Cell {
    Cell::Value(Value::known(Fixed::integer(value.into())))
}

fn text(value: &str) -> Cell {
    Cell::Text(Text::new(value).map_or_else(|_| TextValue::NotRecorded(reason("The text is empty")), TextValue::Known))
}

fn complete(at: &Hour<'_>, index: usize, table: TableId) -> Result<(), String> {
    let input = at.input(index);
    if input.complete() { Ok(()) } else { Err(format!("Not recorded: {}", input.refusal(table))) }
}

impl WarLabels {
    pub fn new(facts: &Facts) -> Self {
        Self {
            shown: Shown::new(columns()),
            watch: Watch::default(),
            fields: Fields::new(),
            lexicon: Lexicon::default(),
            names: Arc::clone(&facts.names),
            definitions: Arc::clone(&facts.definitions),
            named: HashMap::new(),
            spans: HashMap::new(),
            capitulations: Capitulations::default(),
            capitulation_ids: HashMap::new(),
            previous: None,
        }
    }

    fn tag(held: &Holders, slot: u32) -> Result<&str, String> {
        match held.holding().holder(slot) {
            Some(Holder::One { tag, .. }) => Ok(tag),
            Some(Holder::Many(_)) => Err(format!("Not recorded: several tags hold slot {slot} at this hour")),
            None => Err(format!("Not recorded: the country in slot {slot} holds no tag at this hour")),
        }
    }

    fn name(held: &Holders, slot: u32) -> Result<String, String> {
        let country = held.country(slot).ok_or_else(|| format!("Not recorded: the country in slot {slot} holds no tag at this hour"))?;
        match &country.cells[0] {
            Cell::Text(TextValue::Known(name)) => Ok(name.as_str().to_owned()),
            Cell::Text(TextValue::Partial { reason, .. } | TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) | TextValue::Pending(reason)) => Err(reason.as_str().to_owned()),
            _ => Err(format!("Not recorded: the name of the country in slot {slot}")),
        }
    }

    fn look(&self, at: &Hour<'_>, held: &Holders, slot: u32) -> Result<(NamingLook, Option<u32>), String> {
        let f = self.fields;
        let tag = Self::tag(held, slot)?.to_owned();
        let (appearance, politics, parties, autonomy) = (at.input(APPEARANCE_INPUT), at.input(POLITICS_INPUT), at.input(PARTIES_INPUT), at.input(AUTONOMY_INPUT));
        for id in held.holding().ids_of_slot(slot) {
            let Some(row) = appearance.find(u128::from(id)) else { continue };
            let overlord = appearance.number(f.appearance[3], row).unwrap_or(0);
            let politics_row = politics.find(u128::from(id)).ok_or("Not recorded: no politics row recorded for the country")?;
            let ruling_group = match politics.number(f.ruling_party, politics_row) {
                Some(party) => {
                    let key = u128::from(id) << 32 | u128::from(party as u32);
                    let party_row = parties.find(key).ok_or("Not recorded: the ruling party has no recorded row")?;
                    Some(parties.text(f.party_token, party_row).unwrap_or_default().to_vec())
                }
                None if politics.recorded(f.ruling_party, politics_row) => None,
                None => return Err("Not recorded: the country's ruling party".to_owned()),
            };
            let overlord_slot = if overlord > 0 { Some(war_view::resolve(&at.input(war_view::LINKS), self.watch.canonical(), held, overlord as u32)?) } else { None };
            let look = NamingLook {
                tag,
                name_tag: appearance.text(f.appearance[0], row).unwrap_or_default().to_vec(),
                cosmetic_tag: appearance.text(f.appearance[1], row).unwrap_or_default().to_vec(),
                leader_ideology: appearance.text(f.appearance[2], row).unwrap_or_default().to_vec(),
                ruling_group,
                autonomy: overlord_slot.and_then(|_| autonomy.find(u128::from(id))).map(|row| autonomy.text(f.autonomy, row).unwrap_or_default().to_vec()),
            };
            return Ok((look, overlord_slot));
        }
        Err("Not recorded: no naming operands recorded for the country".to_owned())
    }

    fn adjective(&self, at: &Hour<'_>, held: &Holders, slot: u32) -> Result<String, String> {
        let mut chain = Vec::new();
        let mut visited = HashSet::new();
        let mut next = Some(slot);
        while let Some(slot) = next {
            if !visited.insert(slot) {
                return Err(OVERLORD_LOOP.to_owned());
            }
            let (look, overlord) = self.look(at, held, slot)?;
            chain.push(look);
            next = overlord;
        }
        self.definitions.country_name_with(&chain, war_overview::ADJECTIVE)
    }

    fn owned(&self, at: &Hour<'_>, pair: war_overview::Pair) -> Result<(u32, u32, u32, u32), String> {
        let f = self.fields;
        let links = at.input(war_view::LINKS);
        let owned = at.input(OWNED_INPUT);
        let held = at.holders();
        let slot = |raw: u32| war_view::resolve(&links, self.watch.canonical(), held, raw);
        let mut found = None;
        for (row, key) in owned.rows() {
            let number = |column: usize| owned.number(column, row).ok_or(war_view::CELL_NOT_RECORDED);
            if number(f.retired)? != 0 {
                continue;
            }
            let (owner_raw, ordinal) = ((key >> 32) as u32, key as u32);
            let (owner, first, second) = (slot(owner_raw)?, slot(number(f.owned_first)? as u32)?, slot(number(f.owned_second)? as u32)?);
            if owner != first || war_overview::pair(first, second) != pair {
                continue;
            }
            if found.replace((owner_raw, ordinal, number(f.first_goals)? as u32, number(f.second_goals)? as u32)).is_some() {
                return Err("Not recorded: multiple live owned war occurrences for one pair".to_owned());
            }
        }
        found.ok_or_else(|| NO_OWNED_GOALS.to_owned())
    }

    fn goal(&self, at: &Hour<'_>, key: u128) -> Result<WarGoal, String> {
        let f = self.fields.goal;
        let goals = at.input(GOALS_INPUT);
        let row = goals.find(key).ok_or(NO_GOAL)?;
        let n = |column: usize| goals.number(column, row).ok_or("Not recorded: a cell of the instigator's first war goal");
        Ok(WarGoal {
            resolved: n(f[0])? as u8,
            type_token: n(f[1])? as u32,
            state_count: n(f[2])? as u32,
            first_state: n(f[3])? as u32,
            country_count: n(f[4])? as u32,
            first_country: n(f[5])? as u32,
        })
    }

    fn state_name(&self, at: &Hour<'_>, state: u32) -> Result<String, String> {
        let states = at.input(STATES_INPUT);
        let (custom, owner) = states.find(u128::from(state)).map_or((None, None), |row| (states.text(self.fields.custom_name, row), states.text(self.fields.owner_name, row)));
        let name = dataset::definitions::state_name(state, custom, owner, &self.names, &self.definitions);
        match name {
            TextValue::Known(text) => Ok(text.as_str().to_owned()),
            TextValue::Partial { reason, .. } | TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) | TextValue::Pending(reason) => Err(reason.as_str().to_owned()),
        }
    }

    fn label(&self, at: &Hour<'_>, seen: &Seen, war: &War) -> Result<String, String> {
        let held = at.holders();
        for (index, table) in NAMING_TABLES {
            complete(at, index, table)?;
        }
        let first = war.groups.first().map(|&g| &seen.groups[g]).ok_or(NO_REPRESENTATIVE)?;
        let (pair, _) = first.representative.ok_or(NO_REPRESENTATIVE)?;
        let world = &seen.read.world;
        let (instigator, defender, side) = war_overview::naming_sides(&world.relations[&pair]);
        let (owner, ordinal, first_goals, second_goals) = self.owned(at, pair)?;
        let goal = if war_overview::goal_count(first_goals, second_goals, side) == 0 { None } else { Some(self.goal(at, war_overview::goal_key(owner, ordinal, side))?) }.filter(WarGoal::names);
        let rules = at.input(RULES_INPUT);
        let prefix = rules.rows().into_iter().find(|&(_, key)| key == 0).and_then(|(row, _)| rules.text(self.fields.prefix, row)).ok_or(NO_PREFIX)?;
        let prefix = std::str::from_utf8(prefix).map_err(|_| "The war name prefix is not UTF-8".to_owned())?;
        let override_key = match goal {
            Some(goal) => {
                let token = self.lexicon.spelling(&at.input(TOKENS_INPUT), goal.type_token)?.ok_or("Not recorded: the war goal type token")?;
                Some(self.definitions.war_goal_name_prefix(token)?)
            }
            None => None,
        };
        let keys = NameKeys::new(prefix, override_key.as_deref(), Self::tag(held, instigator)?, Self::tag(held, defender)?);
        let exists = |key: &str| self.names.get(key).map(|found| found.is_some());
        let view = seen.read.view;
        let extra = war_overview::extra_name(exists(&keys.extra)?, |target| world.allied(view, Some(view), target), instigator, defender)?;
        let key = keys.chosen(extra, exists(&keys.pair)?);
        let state = match goal {
            Some(goal) => Some(match goal.state() {
                Some(state) => self.state_name(at, state)?,
                None => String::new(),
            }),
            None => None,
        };
        let country = match goal.and_then(|goal| goal.country()) {
            None => None,
            Some(GoalCountry::Reserved) => return Err(RESERVED_GOAL.to_owned()),
            Some(GoalCountry::Raw(raw)) => {
                let slot = war_view::resolve(&at.input(war_view::LINKS), self.watch.canonical(), held, raw)?;
                Some((Self::name(held, slot)?, self.adjective(at, held, slot)?))
            }
        };
        let arguments = NameArguments {
            first: self.adjective(at, held, instigator)?,
            second: self.adjective(at, held, defender)?,
            first_country: Self::name(held, instigator)?,
            second_country: Self::name(held, defender)?,
            state,
            country,
        };
        let pairs: Vec<(&str, Arg<'_>)> = arguments.pairs().into_iter().map(|(name, text)| (name, Arg::Text(text))).collect();
        self.names.format(key, &pairs)?.ok_or_else(|| format!("The recording holds no localised war name for {key}"))
    }

    fn named(&mut self, at: &Hour<'_>, seen: &Seen, war: &War, quiet: bool) -> TextValue {
        let first = war.groups.first().map(|&g| &seen.groups[g]);
        let representative = first.and_then(|group| group.representative).map(|(_, key)| key);
        let view = seen.read.view;
        let world = &seen.read.world;
        let allied = first.and_then(|group| group.representative).map_or([Ok(false), Ok(false)], |(pair, _)| {
            let (instigator, defender, _) = war_overview::naming_sides(&world.relations[&pair]);
            [world.allied(view, Some(view), instigator), world.allied(view, Some(view), defender)]
        });
        if quiet && let Some(held) = self.named.get(&war.id).filter(|held| held.representative == representative && held.allied == allied) {
            return held.label.clone();
        }
        let label = match self.label(at, seen, war) {
            Ok(name) => Text::new(name).map_or_else(|_| TextValue::NotRecorded(reason("The recording's war name is empty")), TextValue::Known),
            Err(why) => TextValue::NotRecorded(reason(&why)),
        };
        self.named.insert(war.id, Named { representative, allied, label: label.clone() });
        label
    }

    fn war_row(&mut self, at: &Hour<'_>, seen: &Seen, war: &War, quiet: bool) {
        let label = self.named(at, seen, war, quiet);
        let first = war.groups.first().map(|&g| &seen.groups[g]);
        let ends = first.and_then(|group| group.representative).map(|(pair, _)| war_overview::naming_sides(&seen.read.world.relations[&pair]));
        let slot = |value: Option<u32>| value.map_or_else(|| Cell::Value(Value::NotRecorded(reason(crate::contributions::NO_ORIENTATION))), integer);
        let attacks = match war.viewpoint_attacks {
            Some(attacks) => integer(i64::from(attacks)),
            None => Cell::Value(Value::NotRecorded(reason(crate::contributions::NO_ORIENTATION))),
        };
        let cells = vec![
            text(WAR_ROW),
            text(&war.id.text()),
            Cell::Text(label),
            integer(seen.read.view),
            attacks,
            slot(ends.map(|(instigator, _, _)| instigator)),
            slot(ends.map(|(_, defender, _)| defender)),
            Cell::Empty,
            Cell::Empty,
            Cell::Empty,
            Cell::Empty,
            Cell::Empty,
            Cell::Empty,
        ];
        self.shown.set(lane(war.id), RowKey::from(format!("w:{}", war.id.text()).as_str()), cells);
    }

    fn follow_spans(&mut self, seen: &Seen, hour: i32) {
        for war in &seen.wars {
            let spans = self.spans.entry(war.id).or_default();
            for (_, members) in sides(war) {
                for &slot in members {
                    let runs = spans.entry(slot).or_default();
                    match runs.last_mut() {
                        Some(run) if run.1 == hour => {}
                        Some(run) if run.1.checked_add(1) == Some(hour) => run.1 = hour,
                        _ => runs.push((hour, hour)),
                    }
                }
            }
        }
    }

    fn capitulations(&mut self, at: &Hour<'_>, seen: &Seen) {
        let held = at.holders();
        let links = at.input(war_view::LINKS);
        let canonical = self.watch.canonical();
        let rows = at.input(CAPITULATION_INPUT);
        let f = self.fields;
        let identity = |raw: u32| -> Option<Identity> {
            let slot = war_view::resolve(&links, canonical, held, raw).ok()?;
            Some((slot, Arc::from(held.country(slot)?.key.as_str())))
        };
        let capitulated: Vec<(u32, i32)> = if rows.complete() {
            rows.rows()
                .into_iter()
                .filter(|&(row, _)| rows.number(f.capitulated, row).is_some_and(|flag| flag != 0))
                .filter_map(|(row, key)| Some((key as u32, rows.number(f.capitulated_hour, row)? as i32)))
                .collect()
        } else {
            Vec::new()
        };
        let mut raws: Vec<u32> = seen.read.ids.values().copied().collect();
        raws.extend(capitulated.iter().map(|&(raw, _)| raw));
        let known: Vec<(u32, Identity)> = raws.into_iter().filter_map(|raw| Some((raw, identity(raw)?))).collect();
        let restart = self.previous.is_none_or(|previous| previous.checked_add(1) != Some(at.hour));
        self.capitulations.identities(known, at.hour, restart);
        for (raw, hour) in capitulated {
            let Capitulated::New((slot, key), hour) = self.capitulations.see(raw, hour, at.hour) else { continue };
            let Some(country) = held.country(slot) else { continue };
            let mut wars: Vec<WarId> = self
                .spans
                .iter()
                .filter(|(_, slots)| slots.get(&slot).is_some_and(|runs| runs.iter().any(|&(first, last)| war_overview::capitulated_during(first, last, hour))))
                .map(|(&war, _)| war)
                .collect();
            wars.sort_unstable();
            for war in wars {
                let row = format!("c:{}:{key}@{hour}", war.text());
                let next = self.capitulation_ids.len() as u64;
                let id = *self.capitulation_ids.entry(row.clone()).or_insert(next);
                let mut cells = vec![text(CAPITULATION_ROW), text(&war.text()), Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty];
                cells.extend(country.cells.iter().cloned());
                cells.push(integer(slot));
                cells.push(integer(hour));
                self.shown.set(id, RowKey::from(row.as_str()), cells);
            }
        }
    }

    fn unseen(&mut self) {
        self.watch.gap();
        self.capitulations.forget_identities();
        self.previous = None;
    }
}

impl Fold for WarLabels {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
            self.previous = None;
            self.capitulations.forget_identities();
        }
        self.lexicon.hour(&at.input(TOKENS_INPUT));
        match self.watch.hour(at) {
            Ok(seen) => {
                let held = at.holders();
                let quiet = NAMING_TABLES.iter().all(|&(index, _)| {
                    let input = at.input(index);
                    input.quiet() && !input.moved
                }) && held.changed().is_empty()
                    && !held.renamed()
                    && self.previous.is_some_and(|previous| previous.checked_add(1) == Some(at.hour));
                self.follow_spans(&seen, at.hour);
                for war in &seen.wars {
                    self.war_row(at, &seen, war, quiet);
                }
                self.capitulations(at, &seen);
                self.previous = Some(at.hour);
            }
            Err(_) => self.unseen(),
        }
        self.shown.populate(Population::default());
    }

    fn gap(&mut self, _why: &str) {
        self.unseen();
        self.shown.populate(Population::default());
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
}
