use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use dataset::definitions::{Definitions, LEXICON, Lexicon, NamingLook};
use dataset::fold::{self, Dataset, Facts, Fold, Holder, Holders, Hour, Input, Seed, Stored};
use dataset::handover::{self, Kept, Scalars, StateKey};
use dataset::keyed::{self, Keyed, NameKey};
use dataset::rows::{Population, reason};
use dataset::stream::{Dark, Kind, Stream, StreamDataset};
use dataset::stream_out::HistoryOut;
use dataset::{ART, Arg, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, Shown, State, TAG};
use game_model::war_overview::{self, Capitulated, GoalCountry, NameArguments, NameKeys, WarGoal};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Codec, CodecError, Column, Reader as WireReader, RowKey, Writer};
use widget_data::{Fixed, Text, TextValue, Value};

use crate::casualty_totals::{hour_of, number_of, one_record};
use crate::contributions::WAR;
use crate::war_view::{self, Follow, Reader, RelationKey, Seen, War, WarId};

pub static PARTICIPANTS: Descriptor = Descriptor {
    name: "wars.participants",
    version: 2,
    title: "War participants",
    shape: Shape::History,
    key: "The war's index among the wars followed on the branch and the participant's canonical holder slot (index << 32 | slot) as key; the war as lane (its hour.number as a 64-bit rank, named by wars.war-labels); the side as id: 0 the recording client's side of the war, 1 the opposing side",
    columns: &[],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "An hour the war overview cannot be read (a war table not complete, an unresolved country, no viewpoint) is blind and a recording gap is a gap: either ends every run unseen; a war seen after it, or after a load, that holds a war relation (the same two countries, the same start hour) a war held when last seen is that war, and one holding none is a new war",
};

pub static HISTORY: StreamDataset = StreamDataset {
    descriptor: &PARTICIPANTS,
    inputs: &war_view::INPUTS,
    kind: Kind::History,
    seed: Seed::BranchStart,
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
.label("Recording Client Attacks");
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
    version: 2,
    title: "War labels",
    shape: Shape::Table,
    key: "w:hour.number for a war's own row; c:hour.number:TAG#slot@hour for a country that capitulated during the war, at the hour it capitulated; every war the recording client's viewpoint was in since the branch began keeps its row, and a war fought across a gap or a load is one war, as wars.participants follows it",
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
        self.follow.step(&self.reader, at)
    }

    pub fn world(&self, at: &Hour<'_>) -> Result<(war_overview::World, HashMap<u32, u32>), String> {
        self.reader.world(at)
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

const NAMING_TABLES: [usize; 10] = [
    war_view::LINKS,
    OWNED_INPUT,
    RULES_INPUT,
    GOALS_INPUT,
    TOKENS_INPUT,
    STATES_INPUT,
    APPEARANCE_INPUT,
    POLITICS_INPUT,
    PARTIES_INPUT,
    AUTONOMY_INPUT,
];

#[derive(Clone, PartialEq, Eq)]
struct Named {
    representative: Option<RelationKey>,
    allied: [Result<bool, Arc<str>>; 2],
    label: TextValue,
    key: NameKey,
}

type Identity = (u32, Arc<str>);

#[derive(Default)]
struct Capitulations {
    since: Kept<u32, (u32, Arc<str>, i32)>,
    seen: Kept<(u32, i32), Vec<Arc<str>>>,
}

impl Capitulations {
    fn forget_identities(&mut self) {
        self.since.clear();
    }

    fn identities(&mut self, held: impl IntoIterator<Item = (u32, Identity)>, hour: i32, restart: bool) {
        let held: HashMap<u32, Identity> = held.into_iter().collect();
        self.since.retain(|raw, _| held.contains_key(raw));
        for (raw, (slot, key)) in held {
            if !restart && self.since.get(&raw).is_some_and(|(held_slot, held_key, _)| *held_slot == slot && *held_key == key) {
                continue;
            }
            let next = (slot, key, hour);
            if self.since.get(&raw) != Some(&next) {
                self.since.insert(raw, next);
            }
        }
    }

    fn see(&mut self, raw: u32, capitulated: i32, hour: i32) -> Capitulated<Identity> {
        let Some((slot, key, since)) = self.since.get(&raw).cloned() else { return Capitulated::Unknown };
        if capitulated < since || capitulated > hour {
            return Capitulated::Unobserved;
        }
        if self.seen.get(&(slot, capitulated)).is_some_and(|keys| keys.contains(&key)) {
            return Capitulated::Again;
        }
        self.seen.get_or_insert_with((slot, capitulated), Vec::new).push(Arc::clone(&key));
        Capitulated::New((slot, key), capitulated)
    }

    fn settle(&mut self) {
        self.since.settle();
        self.seen.settle();
    }
}

const LABELS_FIELDS_PART: u8 = handover::OWN;
const LABELS_WATCH_PART: u8 = handover::OWN + 1;
const NAMED_PART: u8 = handover::OWN + 3;
const SPANS_PART: u8 = handover::OWN + 4;
const SINCE_PART: u8 = handover::OWN + 5;
const SEEN_PART: u8 = handover::OWN + 6;
const ROWS_PART: u8 = handover::OWN + 7;

fn put_named(named: &Named, w: &mut Writer) {
    w.opt(&named.representative, |w, &key| key.put(w));
    for allied in &named.allied {
        match allied {
            Ok(allied) => {
                w.u8(0);
                w.bool(*allied);
            }
            Err(why) => {
                w.u8(1);
                w.str(why);
            }
        }
    }
    named.label.encode(w);
    named.key.put(w);
}

fn allied_of(r: &mut WireReader<'_>) -> Result<Result<bool, Arc<str>>, CodecError> {
    Ok(match r.u8()? {
        0 => Ok(r.bool()?),
        1 => Err(r.str()?),
        tag => return Err(CodecError::BadTag(tag)),
    })
}

fn named_of(r: &mut WireReader<'_>) -> Result<Named, CodecError> {
    let representative = r.opt(|r| <RelationKey as StateKey>::take(r))?;
    let allied = [allied_of(r)?, allied_of(r)?];
    Ok(Named { representative, allied, label: TextValue::decode(r)?, key: NameKey::take(r)? })
}

fn put_spans(spans: &BTreeMap<u32, Vec<(i32, i32)>>, w: &mut Writer) {
    w.usize(spans.len());
    for (&slot, runs) in spans {
        w.u64(u64::from(slot));
        w.list(runs, |w, &(first, last)| {
            w.i64(i64::from(first));
            w.i64(i64::from(last));
        });
    }
}

fn spans_of(r: &mut WireReader<'_>) -> Result<BTreeMap<u32, Vec<(i32, i32)>>, CodecError> {
    let mut spans = BTreeMap::new();
    for _ in 0..r.usize()? {
        let slot = number_of(r)?;
        spans.insert(slot, r.list(|r| Ok((hour_of(r)?, hour_of(r)?)))?);
    }
    Ok(spans)
}

fn put_since(since: &(u32, Arc<str>, i32), w: &mut Writer) {
    w.u64(u64::from(since.0));
    w.str(&since.1);
    w.i64(i64::from(since.2));
}

fn since_of(r: &mut WireReader<'_>) -> Result<(u32, Arc<str>, i32), CodecError> {
    Ok((number_of(r)?, r.str()?, hour_of(r)?))
}

fn put_keys(keys: &Vec<Arc<str>>, w: &mut Writer) {
    w.list(keys, |w, key| w.str(key));
}

fn keys_of(r: &mut WireReader<'_>) -> Result<Vec<Arc<str>>, CodecError> {
    r.list(|r| r.str())
}

pub struct Labeller {
    fields: Fields,
    lexicon: Lexicon,
    names: Arc<dataset::Names>,
    definitions: Arc<Definitions>,
    named: Kept<WarId, Named>,
}

impl Labeller {
    pub fn new(facts: &Facts) -> Self {
        Self { fields: Fields::new(), lexicon: Lexicon::default(), names: Arc::clone(&facts.names), definitions: Arc::clone(&facts.definitions), named: Kept::new() }
    }

    pub fn hour(&mut self, at: &Hour<'_>) {
        self.lexicon.hour(&at.input(TOKENS_INPUT));
    }

    pub fn quiet(at: &Hour<'_>, previous: Option<i32>) -> bool {
        let held = at.holders();
        NAMING_TABLES.iter().all(|&index| {
            let input = at.input(index);
            input.quiet() && !input.moved
        }) && held.changed().is_empty()
            && !held.renamed()
            && previous.is_some_and(|previous| previous.checked_add(1) == Some(at.hour))
    }

    pub fn retain(&mut self, seen: &Seen) {
        let open: HashSet<WarId> = seen.wars.iter().map(|war| war.id).collect();
        self.named.retain(|war, _| open.contains(war));
    }

    pub fn settle(&mut self) {
        self.named.settle();
    }

    pub fn export(&self, part: u8, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.named.export(part, out, put_named)
    }

    pub fn import(&mut self, part: u8, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.named.import(part, records, named_of)
    }

    pub fn changed(&mut self, part: u8, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.named.changed(part, out, put_named)
    }

    fn tag(held: &Holders, slot: u32) -> Result<&str, String> {
        match held.holding().holder(slot) {
            Some(Holder::One { tag, .. }) => Ok(tag),
            Some(Holder::Many(_)) => Err(format!("Not recorded: several tags hold slot {slot} at this hour")),
            None => Err("This country was not held at this hour".to_owned()),
        }
    }

    fn look(&self, at: &Hour<'_>, held: &Holders, slot: u32, canonical: usize) -> Result<(NamingLook, Option<u32>), String> {
        let f = self.fields;
        let tag = Self::tag(held, slot)?.to_owned();
        let (appearance, politics, parties, autonomy) = (at.input(APPEARANCE_INPUT), at.input(POLITICS_INPUT), at.input(PARTIES_INPUT), at.input(AUTONOMY_INPUT));
        for id in held.holding().ids_of_slot(slot) {
            let Some(row) = appearance.find(u128::from(id)) else { continue };
            let overlord = appearance.number(f.appearance[3], row).unwrap_or(0);
            let politics_row = politics.find(u128::from(id)).ok_or("Not recorded because this country's politics were not recorded")?;
            let ruling_group = match politics.number(f.ruling_party, politics_row) {
                Some(party) => {
                    let key = u128::from(id) << 32 | u128::from(party as u32);
                    let party_row = parties.find(key).ok_or("Not recorded because the ruling party was not recorded")?;
                    Some(parties.text(f.party_token, party_row).unwrap_or_default().to_vec())
                }
                None if politics.recorded(f.ruling_party, politics_row) => None,
                None => return Err("Not recorded: the country's ruling party".to_owned()),
            };
            let overlord_slot = if overlord > 0 { Some(war_view::resolve(&at.input(war_view::LINKS), canonical, held, overlord as u32)?) } else { None };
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

    fn chain(&self, at: &Hour<'_>, held: &Holders, slot: u32, canonical: usize) -> Result<NameKey, String> {
        let mut chain = Vec::new();
        let mut visited = HashSet::new();
        let mut next = Some(slot);
        while let Some(slot) = next {
            if !visited.insert(slot) {
                return Err(OVERLORD_LOOP.to_owned());
            }
            let (look, overlord) = self.look(at, held, slot, canonical)?;
            chain.push(look_key(&look));
            next = overlord;
        }
        Ok(step(STEP_ADJECTIVE, [NameKey::List(chain)]))
    }

    fn country_name_step(held: &Holders, slot: u32) -> Result<NameKey, String> {
        match held.holding().holder(slot) {
            Some(Holder::One { tag, .. }) => Ok(step(STEP_COUNTRY_NAME, [slot_key(slot), recorded(tag)])),
            _ => Err(country_text(held.country(slot).map(|country| &country.cells[0])).err().unwrap_or_else(|| "This country's name was not recorded".to_owned())),
        }
    }

    fn label_steps(&self, at: &Hour<'_>, seen: &Seen, war: &War, steps: &mut Vec<NameKey>, canonical: usize) -> Result<(), String> {
        let held = at.holders();
        for index in NAMING_TABLES {
            complete(at, index)?;
        }
        let first = war.groups.first().map(|&g| &seen.groups[g]).ok_or(NO_REPRESENTATIVE)?;
        let (pair, _) = first.representative.ok_or(NO_REPRESENTATIVE)?;
        let world = &seen.read.world;
        let (instigator, defender, side) = war_overview::naming_sides(&world.relations[&pair]);
        let (owner, ordinal, first_goals, second_goals) = self.owned(at, pair, canonical)?;
        let goal = if war_overview::goal_count(first_goals, second_goals, side) == 0 { None } else { Some(self.goal(at, war_overview::goal_key(owner, ordinal, side))?) }.filter(WarGoal::names);
        let rules = at.input(RULES_INPUT);
        let prefix = rules.rows().into_iter().find(|&(_, key)| key == 0).and_then(|(row, _)| rules.text(self.fields.prefix, row)).ok_or(NO_PREFIX)?;
        let prefix = std::str::from_utf8(prefix).map_err(|_| "This war's name could not be read from the recording".to_owned())?;
        let token = match goal {
            Some(goal) => Some(self.lexicon.spelling(&at.input(TOKENS_INPUT), goal.type_token)?.ok_or("This war goal's name was not recorded")?),
            None => None,
        };
        steps.push(step(STEP_PREFIX, [recorded(prefix), optional_key(token.map(recorded))]));
        let view = seen.read.view;
        let (instigator_tag, defender_tag) = (Self::tag(held, instigator)?, Self::tag(held, defender)?);
        steps.push(step(
            STEP_SIDES,
            [slot_key(instigator), recorded(instigator_tag), slot_key(defender), recorded(defender_tag), allied_key(world.allied(view, Some(view), instigator)), allied_key(world.allied(view, Some(view), defender))],
        ));
        steps.push(match goal.map(|goal| goal.state()) {
            None => step(STEP_NO_GOAL, []),
            Some(None) => step(STEP_BLANK_STATE, []),
            Some(Some(state)) => {
                let states = at.input(STATES_INPUT);
                let (custom, owner) = states.find(u128::from(state)).map_or((None, None), |row| (states.text(self.fields.custom_name, row), states.text(self.fields.owner_name, row)));
                step(STEP_STATE, [slot_key(state), optional_key(custom.map(bytes_key)), optional_key(owner.map(bytes_key))])
            }
        });
        match goal.and_then(|goal| goal.country()) {
            None => {}
            Some(GoalCountry::Reserved) => return Err(RESERVED_GOAL.to_owned()),
            Some(GoalCountry::Raw(raw)) => {
                let slot = war_view::resolve(&at.input(war_view::LINKS), canonical, held, raw)?;
                steps.push(Self::country_name_step(held, slot)?);
                steps.push(self.chain(at, held, slot, canonical)?);
            }
        }
        steps.push(self.chain(at, held, instigator, canonical)?);
        steps.push(self.chain(at, held, defender, canonical)?);
        steps.push(step(STEP_NAMES, []));
        Ok(())
    }

    fn label_key(&self, at: &Hour<'_>, seen: &Seen, war: &War, canonical: usize) -> NameKey {
        let mut steps = vec![NameKey::Code(LABEL_KEY), NameKey::Hour(at.hour)];
        if let Err(why) = self.label_steps(at, seen, war, &mut steps, canonical) {
            steps.push(step(STEP_FAILED, [recorded(&why)]));
        }
        NameKey::List(steps)
    }

    fn owned(&self, at: &Hour<'_>, pair: war_overview::Pair, canonical: usize) -> Result<(u32, u32, u32, u32), String> {
        let f = self.fields;
        let links = at.input(war_view::LINKS);
        let owned = at.input(OWNED_INPUT);
        let held = at.holders();
        let slot = |raw: u32| war_view::resolve(&links, canonical, held, raw);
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

    pub fn label(&mut self, at: &Hour<'_>, seen: &Seen, war: &War, quiet: bool, canonical: usize) -> (TextValue, NameKey) {
        let first = war.groups.first().map(|&g| &seen.groups[g]);
        let representative = first.and_then(|group| group.representative).map(|(_, key)| key);
        let view = seen.read.view;
        let world = &seen.read.world;
        let allied = first.and_then(|group| group.representative).map_or([Ok(false), Ok(false)], |(pair, _)| {
            let (instigator, defender, _) = war_overview::naming_sides(&world.relations[&pair]);
            [world.allied(view, Some(view), instigator), world.allied(view, Some(view), defender)]
        });
        let allied = allied.map(|allied| allied.map_err(Arc::<str>::from));
        if quiet && let Some(held) = self.named.get(&war.id).filter(|held| held.representative == representative && held.allied == allied) {
            return (held.label.clone(), held.key.clone());
        }
        let key = self.label_key(at, seen, war, canonical);
        let held = at.holders();
        let label = war_label(&self.names, &self.definitions, &key, &mut |slot, _, _| held.country(slot).map(|country| country.cells[0].clone())).expect("a war label key the fold just made reads");
        let key = match self.named.get(&war.id) {
            Some(held) if held.label == label && label_steps_of(&held.key) == label_steps_of(&key) => held.key.clone(),
            _ => key,
        };
        let named = Named { representative, allied, label: label.clone(), key: key.clone() };
        if self.named.get(&war.id) != Some(&named) {
            self.named.insert(war.id, named);
        }
        (label, key)
    }

}

pub struct WarLabels {
    shown: Shown<u64>,
    watch: Watch,
    fields: Fields,
    labeller: Labeller,
    spans: Kept<WarId, BTreeMap<u32, Vec<(i32, i32)>>>,
    capitulations: Capitulations,
    capitulation_ids: HashMap<String, u64>,
    capitulation_rows: Kept<u64, Arc<str>>,
    previous: Option<i32>,
    told: Scalars,
    keyed: Keyed,
}

pub fn named(facts: &Facts, row: &str, key: Option<&NameKey>, _: i32) -> Option<keyed::Named> {
    if row.starts_with("w:") {
        let label = recorded_label(facts, key?)?;
        return Some(keyed::Named::Cells(vec![Cell::Text(label), Cell::Empty, Cell::Empty, Cell::Empty]));
    }
    let (_, country) = row.strip_prefix("c:")?.split_once(':')?;
    let (part, _) = country.rsplit_once('@')?;
    Some(keyed::Named::CountryAt { part: part.to_owned(), hour: key?.hour()?, cells: vec![Cell::Empty] })
}

pub(crate) fn recorded_label(facts: &Facts, key: &NameKey) -> Option<TextValue> {
    war_label(&facts.names, &facts.definitions, key, &mut |slot, tag, made| Some(Cell::Text(facts.identities.at_slot(tag, slot, made).name)))
}

fn war_label(names: &dataset::Names, definitions: &Definitions, key: &NameKey, country: &mut CountryCell<'_>) -> Option<TextValue> {
    label_of(names, definitions, key, country).map(label_value)
}

const LABEL_KEY: u8 = 0;
const STEP_FAILED: u8 = 0;
const STEP_PREFIX: u8 = 1;
const STEP_SIDES: u8 = 2;
const STEP_NO_GOAL: u8 = 3;
const STEP_BLANK_STATE: u8 = 4;
const STEP_STATE: u8 = 5;
const STEP_COUNTRY_NAME: u8 = 6;
const STEP_ADJECTIVE: u8 = 7;
const STEP_NAMES: u8 = 8;
const ABSENT: u8 = 0;
const OK: u8 = 0;
const ERR: u8 = 1;

type CountryCell<'c> = dyn FnMut(u32, &str, i32) -> Option<Cell> + 'c;

fn recorded(text: &str) -> NameKey {
    NameKey::Recorded(Arc::from(text))
}

fn step(code: u8, operands: impl IntoIterator<Item = NameKey>) -> NameKey {
    NameKey::List(std::iter::once(NameKey::Code(code)).chain(operands).collect())
}

fn optional_key(key: Option<NameKey>) -> NameKey {
    key.map_or(NameKey::Code(ABSENT), |key| NameKey::List(vec![key]))
}

fn optional_of(key: &NameKey) -> Option<Option<&NameKey>> {
    match key {
        NameKey::Code(ABSENT) => Some(None),
        NameKey::List(held) => match held.as_slice() {
            [held] => Some(Some(held)),
            _ => None,
        },
        _ => None,
    }
}

fn bytes_key(bytes: &[u8]) -> NameKey {
    NameKey::Bytes(Arc::from(bytes))
}

fn slot_key(slot: u32) -> NameKey {
    NameKey::Id(u64::from(slot))
}

fn slot_of_key(key: &NameKey) -> Option<u32> {
    key.id().and_then(|id| u32::try_from(id).ok())
}

fn allied_key(allied: Result<bool, &'static str>) -> NameKey {
    match allied {
        Ok(allied) => NameKey::List(vec![NameKey::Code(OK), NameKey::Code(u8::from(allied))]),
        Err(why) => NameKey::List(vec![NameKey::Code(ERR), recorded(why)]),
    }
}

fn allied_of_key(key: &NameKey) -> Option<Result<bool, String>> {
    match key.list() {
        [NameKey::Code(OK), NameKey::Code(allied)] => Some(Ok(*allied != 0)),
        [NameKey::Code(ERR), why] => Some(Err(why.text()?.to_owned())),
        _ => None,
    }
}

fn look_key(look: &NamingLook) -> NameKey {
    let optional = |bytes: &Option<Vec<u8>>| optional_key(bytes.as_deref().map(bytes_key));
    NameKey::List(vec![recorded(&look.tag), bytes_key(&look.name_tag), bytes_key(&look.cosmetic_tag), bytes_key(&look.leader_ideology), optional(&look.ruling_group), optional(&look.autonomy)])
}

fn look_of_key(key: &NameKey) -> Option<NamingLook> {
    let optional = |key: &NameKey| -> Option<Option<Vec<u8>>> { optional_of(key)?.map(|bytes| bytes.bytes_of().map(<[u8]>::to_vec)).map_or(Some(None), |bytes| bytes.map(Some)) };
    let [tag, name_tag, cosmetic_tag, leader_ideology, ruling_group, autonomy] = key.list() else { return None };
    Some(NamingLook {
        tag: tag.text()?.to_owned(),
        name_tag: name_tag.bytes_of()?.to_vec(),
        cosmetic_tag: cosmetic_tag.bytes_of()?.to_vec(),
        leader_ideology: leader_ideology.bytes_of()?.to_vec(),
        ruling_group: optional(ruling_group)?,
        autonomy: optional(autonomy)?,
    })
}

fn country_text(cell: Option<&Cell>) -> Result<String, String> {
    match cell {
        None => Err("This country was not held at this hour".to_owned()),
        Some(Cell::Text(TextValue::Known(name))) => Ok(name.as_str().to_owned()),
        Some(Cell::Text(TextValue::Partial { reason, .. } | TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) | TextValue::Pending(reason))) => Err(reason.as_str().to_owned()),
        Some(_) => Err("This country's name was not recorded".to_owned()),
    }
}

fn state_text(state: u32, custom: Option<&[u8]>, owner: Option<&[u8]>, names: &dataset::Names, definitions: &Definitions) -> Result<String, String> {
    match dataset::definitions::state_name(state, custom, owner, names, definitions) {
        TextValue::Known(text) => Ok(text.as_str().to_owned()),
        TextValue::Partial { reason, .. } | TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) | TextValue::Pending(reason) => Err(reason.as_str().to_owned()),
    }
}

fn exists(names: &dataset::Names, key: &str) -> Result<bool, String> {
    if names.holds(key) {
        return Ok(true);
    }
    if names.is_withheld(key) {
        return Ok(false);
    }
    names.get(key).map(|found| found.is_some())
}

fn chosen_key(names: &dataset::Names, keys: &NameKeys, allied: &[Result<bool, String>; 2], instigator: u32, defender: u32) -> Result<String, String> {
    let extra = war_overview::extra_name(exists(names, &keys.extra)?, |target| allied[usize::from(target != instigator)].clone(), instigator, defender)?;
    Ok(keys.chosen(extra, exists(names, &keys.pair)?).to_owned())
}

#[derive(Default)]
struct Walk<'k> {
    prefix: Option<(&'k str, Option<String>)>,
    sides: Option<((u32, &'k str), (u32, &'k str))>,
    key: Option<String>,
    state: Option<String>,
    country: Option<String>,
    adjectives: Vec<String>,
}

fn walked(names: &dataset::Names, walk: &mut Walk<'_>, made: i32, country: &mut CountryCell<'_>) -> Option<Result<String, String>> {
    let ((instigator, instigator_tag), (defender, defender_tag)) = walk.sides?;
    let key = walk.key.take()?;
    let mut adjectives = std::mem::take(&mut walk.adjectives).into_iter();
    let goal_country = match walk.country.take() {
        Some(name) => Some((name, adjectives.next()?)),
        None => None,
    };
    let (first, second) = (adjectives.next()?, adjectives.next()?);
    let first_country = match country_text(country(instigator, instigator_tag, made).as_ref()) {
        Ok(name) => name,
        Err(why) => return Some(Err(why)),
    };
    let second_country = match country_text(country(defender, defender_tag, made).as_ref()) {
        Ok(name) => name,
        Err(why) => return Some(Err(why)),
    };
    let arguments = NameArguments { first, second, first_country, second_country, state: walk.state.take(), country: goal_country };
    let pairs: Vec<(&str, Arg<'_>)> = arguments.pairs().into_iter().map(|(name, text)| (name, Arg::Text(text))).collect();
    Some(names.format(&key, &pairs).map(|named| named.unwrap_or_else(|| key.clone())))
}

fn label_of(names: &dataset::Names, definitions: &Definitions, key: &NameKey, country: &mut CountryCell<'_>) -> Option<Result<String, String>> {
    let [NameKey::Code(LABEL_KEY), NameKey::Hour(made), steps @ ..] = key.list() else { return None };
    let mut walk = Walk::default();
    for held in steps {
        let failed = match held.list() {
            [NameKey::Code(STEP_FAILED), why] => Some(why.text()?.to_owned()),
            [NameKey::Code(STEP_PREFIX), prefix, goal] => match optional_of(goal)?.map(|token| token.text().map(|token| definitions.war_goal_name_prefix(token))) {
                None => {
                    walk.prefix = Some((prefix.text()?, None));
                    None
                }
                Some(None) => return None,
                Some(Some(Ok(override_key))) => {
                    walk.prefix = Some((prefix.text()?, Some(override_key)));
                    None
                }
                Some(Some(Err(why))) => Some(why),
            },
            [NameKey::Code(STEP_SIDES), instigator, instigator_tag, defender, defender_tag, instigator_allied, defender_allied] => {
                let (instigator, defender) = (slot_of_key(instigator)?, slot_of_key(defender)?);
                let (instigator_tag, defender_tag) = (instigator_tag.text()?, defender_tag.text()?);
                let allied = [allied_of_key(instigator_allied)?, allied_of_key(defender_allied)?];
                let (prefix, override_key) = walk.prefix.as_ref()?;
                let keys = NameKeys::new(prefix, override_key.as_deref(), instigator_tag, defender_tag);
                walk.sides = Some(((instigator, instigator_tag), (defender, defender_tag)));
                match chosen_key(names, &keys, &allied, instigator, defender) {
                    Ok(chosen) => {
                        walk.key = Some(chosen);
                        None
                    }
                    Err(why) => Some(why),
                }
            }
            [NameKey::Code(STEP_NO_GOAL)] => {
                walk.state = None;
                None
            }
            [NameKey::Code(STEP_BLANK_STATE)] => {
                walk.state = Some(String::new());
                None
            }
            [NameKey::Code(STEP_STATE), state, custom, owner] => {
                let (custom, owner) = (optional_of(custom)?.map(NameKey::bytes_of), optional_of(owner)?.map(NameKey::bytes_of));
                if custom.is_some_and(|bytes| bytes.is_none()) || owner.is_some_and(|bytes| bytes.is_none()) {
                    return None;
                }
                match state_text(slot_of_key(state)?, custom.flatten(), owner.flatten(), names, definitions) {
                    Ok(name) => {
                        walk.state = Some(name);
                        None
                    }
                    Err(why) => Some(why),
                }
            }
            [NameKey::Code(STEP_COUNTRY_NAME), slot, tag] => {
                let slot = slot_of_key(slot)?;
                match country_text(country(slot, tag.text()?, *made).as_ref()) {
                    Ok(name) => {
                        walk.country = Some(name);
                        None
                    }
                    Err(why) => Some(why),
                }
            }
            [NameKey::Code(STEP_ADJECTIVE), NameKey::List(chain)] => {
                let chain = chain.iter().map(look_of_key).collect::<Option<Vec<NamingLook>>>()?;
                match definitions.country_name_with(&chain, war_overview::ADJECTIVE) {
                    Ok(adjective) => {
                        walk.adjectives.push(adjective);
                        None
                    }
                    Err(why) => Some(why),
                }
            }
            [NameKey::Code(STEP_NAMES)] => return walked(names, &mut walk, *made, country),
            _ => return None,
        };
        if let Some(why) = failed {
            return Some(Err(why));
        }
    }
    None
}

fn label_steps_of(key: &NameKey) -> &[NameKey] {
    key.list().get(2..).unwrap_or_default()
}

fn label_value(label: Result<String, String>) -> TextValue {
    match label {
        Ok(name) => Text::new(name).map_or_else(|_| TextValue::NotRecorded(reason("The recording's war name is empty")), TextValue::Known),
        Err(why) => TextValue::NotRecorded(reason(&why)),
    }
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

fn complete(at: &Hour<'_>, index: usize) -> Result<(), widget_data::missing::Missing> {
    let input = at.input(index);
    if input.complete() { Ok(()) } else { Err(input.refusal()) }
}

impl WarLabels {
    pub fn new(facts: &Facts) -> Self {
        Self {
            shown: Shown::new(columns()),
            watch: Watch::default(),
            fields: Fields::new(),
            labeller: Labeller::new(facts),
            spans: Kept::new(),
            capitulations: Capitulations::default(),
            capitulation_ids: HashMap::new(),
            capitulation_rows: Kept::new(),
            previous: None,
            told: Scalars::default(),
            keyed: Keyed::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.opt(&self.previous, |w, &hour| w.i64(i64::from(hour))))
    }

    fn settle_kept(&mut self) {
        self.keyed.settle();
        self.watch.settle();
        self.labeller.settle();
        self.spans.settle();
        self.capitulations.settle();
        self.capitulation_rows.settle();
    }

    fn war_row(&mut self, at: &Hour<'_>, seen: &Seen, war: &War, quiet: bool) {
        let (label, key) = self.labeller.label(at, seen, war, quiet, self.watch.canonical());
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
        let row = RowKey::from(format!("w:{}", war.id.text()).as_str());
        self.keyed.set(&row, key);
        self.shown.set(lane(war.id), row, cells);
    }

    fn follow_spans(&mut self, seen: &Seen, hour: i32) {
        for war in &seen.wars {
            let spans = self.spans.get_or_insert_with(war.id, BTreeMap::new);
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
            let mut listed = rows.rows();
            listed.sort_unstable_by_key(|&(_, key)| key);
            listed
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
                if id == next {
                    self.capitulation_rows.insert(id, Arc::from(row.as_str()));
                }
                let mut cells = vec![text(CAPITULATION_ROW), text(&war.text()), Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty];
                cells.extend(country.cells.iter().cloned());
                cells.push(integer(slot));
                cells.push(integer(hour));
                let row = RowKey::from(row.as_str());
                self.keyed.set(&row, NameKey::Hour(at.hour));
                self.shown.set(id, row, cells);
            }
        }
    }

    fn unseen(&mut self) {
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
        self.labeller.hour(at);
        match self.watch.hour(at) {
            Ok(seen) => {
                let quiet = Labeller::quiet(at, self.previous);
                self.follow_spans(&seen, at.hour);
                for war in &seen.wars {
                    self.war_row(at, &seen, war, quiet);
                }
                self.labeller.retain(&seen);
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
        self.settle_kept();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.settle_kept();
        self.shown.take_changed(out)
    }


    fn settle(&mut self) -> bool {

        self.settle_kept();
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

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(LABELS_FIELDS_PART, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out)
            && self.watch.export(LABELS_WATCH_PART, out)
            && self.labeller.export(NAMED_PART, out)
            && self.spans.export(SPANS_PART, out, put_spans)
            && self.capitulations.since.export(SINCE_PART, out, put_since)
            && self.capitulations.seen.export(SEEN_PART, out, put_keys)
            && self.capitulation_rows.export(ROWS_PART, out, |row, w| w.str(row))
            && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let mut parts = vec![handover::SHOWN, LABELS_FIELDS_PART, NAMED_PART, SPANS_PART, SINCE_PART, SEEN_PART, ROWS_PART, handover::KEYS];
        parts.extend(Watch::parts(LABELS_WATCH_PART));
        handover::claimed(records, &parts)?;
        self.previous = one_record(records, LABELS_FIELDS_PART, "war labels' fields", |r| r.opt(hour_of))?;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.watch.import(LABELS_WATCH_PART, records)?;
        self.labeller.import(NAMED_PART, records)?;
        self.spans.import(SPANS_PART, records, spans_of)?;
        self.capitulations.since.import(SINCE_PART, records, since_of)?;
        self.capitulations.seen.import(SEEN_PART, records, keys_of)?;
        self.capitulation_rows.import(ROWS_PART, records, |r| r.str())?;
        self.keyed.import(records)?;
        self.capitulation_ids = self.capitulation_rows.iter().map(|(&id, row)| (row.to_string(), id)).collect();
        if self.capitulation_ids.len() != self.capitulation_rows.len() || self.capitulation_rows.keys().enumerate().any(|(at, &id)| id != at as u64) {
            return Err("the handed-over capitulation rows are not numbered from zero without a gap, each once".to_owned());
        }
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(LABELS_FIELDS_PART, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let watch = self.watch.changed(LABELS_WATCH_PART, out);
        let named = self.labeller.changed(NAMED_PART, out);
        let spans = self.spans.changed(SPANS_PART, out, put_spans);
        let since = self.capitulations.since.changed(SINCE_PART, out, put_since);
        let seen = self.capitulations.seen.changed(SEEN_PART, out, put_keys);
        let rows = self.capitulation_rows.changed(ROWS_PART, out, |row, w| w.str(row));
        let keyed = self.keyed.changed(out);
        scalars && shown && watch && named && spans && since && seen && rows && keyed
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}

#[cfg(test)]
mod withheld_tests {
    #[test]
    fn a_war_key_present_in_the_recording_is_chosen_even_when_its_text_reaches_a_withheld_one() {
        let names = dataset::testing::withholding_names(&[("WAR_NAME_PAIR", "$FIRST$ against $SECOND$")], &[("FIRST", "withheld")]);
        assert_eq!(super::exists(&names, "WAR_NAME_PAIR"), Ok(true));
        assert_eq!(super::exists(&names, "WAR_NAME_ABSENT"), Ok(false));
        let names = dataset::testing::missing_names(&[("WAR_NAME_GENERIC", "The War")], "the text is not recorded: Utility replaced localisation/english/war_names_l_english.yml, and what it dropped is not recorded");
        assert_eq!(super::exists(&names, "WAR_NAME_AAA_BBB"), Ok(false), "a country-pair title a mod might have dropped falls back to the generic one");
        assert_eq!(super::exists(&names, "WAR_NAME_GENERIC"), Ok(true));
    }
}
