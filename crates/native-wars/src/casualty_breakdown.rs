use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Facts, Fold, Holders, Hour, Input, Seed, Stored};
use dataset::handover::{self, Kept, Scalars, StateKey};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::parts::{ART, NAME, OWNER, PAINT, PARENT, PART, VALUE};
use dataset::rows::{Population, count, reason};
use dataset::{COMPOSITION, Cadence, CellKind, ColumnSpec, Descriptor, Identities, Shape, Shown, State};
use game_model::casualties::{Identity, LabelEntry, Lifetime, disambiguate_labels};
use game_model::war_overview::World;
use replay_data::rows::TableId;
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Program, Read, Side, View};
use views::breakdown::{self, LABELS_ON_BAR, LABELS_ON_RING, Look, Part, Parts, Setup};
use widget_models::breakdown::{BreakdownModel, Detail, Form, Pair, Who};
use widget_data::date::format_day;
use widget_data::model::{Cell, Codec, CodecError, Column, Paint, Reader, RowKey, Table, Valid, Writer};
use widget_data::{Art, Bound, Fixed, Format, Text, TextValue, Value};

use crate::casualty_totals::{IdentityBook, LAST_HOUR, hour_of, identity as total_identity, number_of, one_record, put_why, why_of};
use crate::war_history::{self, Labeller, Watch};
use crate::war_view::{self, WarId, key_of};

pub const TAKEN_VALUE: ColumnSpec = ColumnSpec::new(
    VALUE,
    CellKind::Value,
    "Personnel casualties taken by the owning country, broken down by war and attacking enemy",
)
.label("Casualties Taken")
.unit("Casualties");

pub const COLUMNS: [ColumnSpec; 9] = [OWNER, PART, PARENT, NAME, PAINT, ART, TAKEN_VALUE, COMPOSITION, LAST_HOUR];

pub static CASUALTY_BREAKDOWN: Descriptor = Descriptor {
    name: "wars.casualty-breakdown",
    version: 1,
    title: "Casualties breakdown",
    shape: Shape::Table,
    key: "A parts table per witnessed country identity (owner TAG#slot while live, or TAG#slot@last when departed): whole row, level-1 war rows (hour.number for a war of the recording client's war overview, own:hour.number for a war of the owning country's own war overview, numbered per owner, ~war:not-read, or ~unread), and level-2 attacking-enemy rows under each war; plus a ~status sentinel row when CasualtyTotals is incomplete or CasualtyLifetimes is truncated",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused while holders are unknown or CasualtyLifetimes is unavailable or not recorded; a truncated CasualtyLifetimes hour leaves the whole not recorded and emits an Unread war relations bucket while keeping witnessed enemies inspectable; an unrecorded live or ended lifetime counter leaves its enemy, war and whole not recorded; a country whose CasualtyTotals row was ever partial on the branch, or one of whose relations was live when the recording went dark and was not seen again (or while CasualtyTotals is incomplete), shows witnessed figures as partial; every relation the branch has seen is kept across loads, an ended one at its last recorded count; a relation is placed in the recording client's war that holds it, otherwise in the war its owning country's own war overview holds it, which the game names only for the recording client; a war the game names is named as wars.war-labels names it, and any other war, or one whose name is not recorded, by its costliest enemies; wars of one country that share a name are told apart by the year they began, then by their costliest enemy; a relation stays in the war it was placed in while that war still holds it, and one several wars take at once goes to the war whose oldest relation began first; an hour the war tables are not read keeps every placement, and a relation never placed falls under Not Recorded, naming the hours it was fought",
};

const LIFETIMES_INPUT: usize = war_history::LABEL_INPUTS.len();
const TOTALS_INPUT: usize = LIFETIMES_INPUT + 1;

pub const INPUTS: [Input; 19] = {
    let l = war_history::LABEL_INPUTS;
    [
        l[0],
        l[1],
        l[2],
        l[3],
        l[4],
        l[5],
        l[6],
        l[7],
        l[8],
        l[9],
        l[10],
        l[11],
        l[12],
        l[13],
        l[14],
        l[15],
        l[16],
        Input { table: TableId::CasualtyLifetimes, columns: &["taken_a", "taken_b"], keyed: false },
        Input { table: TableId::CasualtyTotals, columns: &["partial"], keyed: false },
    ]
};

pub static DATASET: Dataset = Dataset {
    descriptor: &CASUALTY_BREAKDOWN,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(CasualtyBreakdownFold::new(facts), facts, &INPUTS),
};

pub const WAR_UNREAD: &str = "~unread";
pub const WAR_NOT_READ: &str = "~war:not-read";
const WAR_BUCKET: &str = "~war:";
pub const OWN_PREFIX: &str = "own:";
pub const OWN_WAR: &str = "Grouped as this country's own war overview groups its wars. The game names a war only in the recording country's war overview, so this one is named by its enemies.";
const OWN_UNNAMED: &str = "The game names a war only in the recording country's war overview, and this war is not in it";
const NOT_READ_NAME: &str = "Not Recorded";
const STATUS_OWNER: &str = "~status";
const STATUS_NAME: &str = "Casualties status";
pub const READ_IN_PART: &str = "The game's war casualty list was read only in part";
pub const COUNTER_NOT_RECORDED: &str = "A war relation's casualties were not recorded at this hour";
pub const ENDED_NOT_RECORDED: &str = "An ended war relation's final casualties were not recorded";
pub const TOO_LARGE: &str = "These casualties pass the largest figure the breakdown holds";
const UNNAMED_ENEMY: &str = "Country not named at this hour";
pub const UNNAMED_OPPONENT: &str = "Unnamed Opponent";
pub const UNNAMED_WAR: &str = "Unnamed War";

fn unnamed_opponent() -> TextValue {
    opponent(TextValue::NotRecorded(reason(UNNAMED_ENEMY)))
}

fn opponent(name: TextValue) -> TextValue {
    match name {
        TextValue::NotRecorded(why) | TextValue::NotApplicable(why) => TextValue::Partial { text: Text::new(UNNAMED_OPPONENT).expect("a fixed name"), reason: why, bound: Bound::Partial },
        named => named,
    }
}
const NO_WAR_LABEL: &str = "The war's name was not recorded at this hour";
const NO_NAME: &str = "The recording holds no name for this part.";
pub const CHOOSE: &str = "Choose a country to see the casualties it took.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum WarBucket {
    Client(WarId),
    Own(WarId),
    NotRead,
    Unread,
}

impl WarBucket {
    fn key(&self) -> String {
        match self {
            Self::Client(id) => id.text(),
            Self::Own(id) => format!("{OWN_PREFIX}{}", id.text()),
            Self::NotRead => WAR_NOT_READ.to_owned(),
            Self::Unread => WAR_UNREAD.to_owned(),
        }
    }
}

type Candidates = Vec<(i32, WarBucket)>;

fn place(previous: WarBucket, client: Option<&[(i32, WarBucket)]>, own: Option<&[(i32, WarBucket)]>) -> WarBucket {
    let pick = |found: &[(i32, WarBucket)]| match found.iter().find(|&&(_, war)| war == previous) {
        Some(_) => previous,
        None => found.iter().min().map_or(previous, |&(_, war)| war),
    };
    match client {
        Some(found) if !found.is_empty() => return pick(found),
        None if matches!(previous, WarBucket::Client(_)) => return previous,
        _ => {}
    }
    match own {
        Some(found) if !found.is_empty() => pick(found),
        _ => previous,
    }
}

fn not_read(first: i32, last: Option<i32>) -> String {
    match last {
        Some(last) => format!("The war tables were not read while these relations were fought, from {} to {}", format_day(first), format_day(last)),
        None => format!("The war tables were not read while these relations were fought, from {}", format_day(first)),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum EnemyId {
    Witnessed(u32, u32),
    Unnamed(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum RowId {
    Status,
    Whole(u32, u32),
    War(u32, u32, WarBucket),
    Enemy(u32, u32, WarBucket, EnemyId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LifeState {
    living: bool,
    taken_a: Option<i64>,
    taken_b: Option<i64>,
    first_hour: i32,
    last_hour: i32,
    placed: [WarBucket; 2],
    unwitnessed_now: bool,
}

impl LifeState {
    fn witnessed(&self) -> bool {
        self.living && !self.unwitnessed_now
    }

    fn kept(self) -> Self {
        if self.witnessed() { LifeState { last_hour: 0, ..self } } else { self }
    }

    fn at(self, lives_hour: Option<i32>) -> Self {
        match lives_hour {
            Some(hour) if self.witnessed() => LifeState { last_hour: hour, ..self },
            _ => self,
        }
    }
}

impl StateKey for WarBucket {
    fn put(self, w: &mut Writer) {
        match self {
            WarBucket::Client(war) => {
                w.u8(0);
                war.put(w);
            }
            WarBucket::Own(war) => {
                w.u8(1);
                war.put(w);
            }
            WarBucket::NotRead => w.u8(2),
            WarBucket::Unread => w.u8(3),
        }
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(match r.u8()? {
            0 => WarBucket::Client(WarId::take(r)?),
            1 => WarBucket::Own(WarId::take(r)?),
            2 => WarBucket::NotRead,
            3 => WarBucket::Unread,
            tag => return Err(CodecError::BadTag(tag)),
        })
    }
}

impl StateKey for EnemyId {
    fn put(self, w: &mut Writer) {
        match self {
            EnemyId::Witnessed(slot, ordinal) => {
                w.u8(0);
                (slot, ordinal).put(w);
            }
            EnemyId::Unnamed(slot) => {
                w.u8(1);
                slot.put(w);
            }
        }
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(match r.u8()? {
            0 => EnemyId::Witnessed(number_of(r)?, number_of(r)?),
            1 => EnemyId::Unnamed(number_of(r)?),
            tag => return Err(CodecError::BadTag(tag)),
        })
    }
}

impl StateKey for RowId {
    fn put(self, w: &mut Writer) {
        match self {
            RowId::Status => w.u8(0),
            RowId::Whole(slot, ordinal) => {
                w.u8(1);
                (slot, ordinal).put(w);
            }
            RowId::War(slot, ordinal, bucket) => {
                w.u8(2);
                (slot, ordinal).put(w);
                bucket.put(w);
            }
            RowId::Enemy(slot, ordinal, bucket, enemy) => {
                w.u8(3);
                (slot, ordinal).put(w);
                bucket.put(w);
                enemy.put(w);
            }
        }
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(match r.u8()? {
            0 => RowId::Status,
            1 => RowId::Whole(number_of(r)?, number_of(r)?),
            2 => RowId::War(number_of(r)?, number_of(r)?, WarBucket::take(r)?),
            3 => RowId::Enemy(number_of(r)?, number_of(r)?, WarBucket::take(r)?, EnemyId::take(r)?),
            tag => return Err(CodecError::BadTag(tag)),
        })
    }
}

fn put_label(label: &(TextValue, NameKey), w: &mut Writer) {
    label.0.encode(w);
    label.1.put(w);
}

fn label_of(r: &mut Reader<'_>) -> Result<(TextValue, NameKey), CodecError> {
    Ok((TextValue::decode(r)?, NameKey::take(r)?))
}

fn put_life(state: &LifeState, w: &mut Writer) {
    w.bool(state.living);
    w.opt(&state.taken_a, |w, &taken| w.i64(taken));
    w.opt(&state.taken_b, |w, &taken| w.i64(taken));
    w.i64(i64::from(state.first_hour));
    w.i64(i64::from(state.last_hour));
    state.placed[0].put(w);
    state.placed[1].put(w);
    w.bool(state.unwitnessed_now);
}

fn life_of(r: &mut Reader<'_>) -> Result<LifeState, CodecError> {
    let living = r.bool()?;
    let taken_a = r.opt(|r| r.i64())?;
    let taken_b = r.opt(|r| r.i64())?;
    let (first_hour, last_hour) = (hour_of(r)?, hour_of(r)?);
    let placed = [WarBucket::take(r)?, WarBucket::take(r)?];
    Ok(LifeState { living, taken_a, taken_b, first_hour, last_hour, placed, unwitnessed_now: r.bool()? })
}

const FIELDS_PART: u8 = handover::OWN;
const LIVES_PART: u8 = handover::OWN + 1;
const WATCH_PART: u8 = handover::OWN + 2;
const BOOK_PART: u8 = handover::OWN + 4;
const PARTIAL_PART: u8 = handover::OWN + 9;
const LABELLER_PART: u8 = handover::OWN + 10;
const LABELS_PART: u8 = handover::OWN + 11;
const STATE: u8 = 2;

pub fn table_columns() -> Vec<Column> {
    COLUMNS
        .iter()
        .map(|c| match c.kind {
            CellKind::Value => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

fn known_text(value: &str) -> TextValue {
    TextValue::from_option(Some(value), reason(NO_NAME))
}

fn text_cell(value: Option<&str>) -> Cell {
    value.map_or(Cell::Empty, |v| Cell::Text(known_text(v)))
}

fn parts_cells(
    owner: &str,
    part: Option<&str>,
    parent: Option<&str>,
    name: TextValue,
    paint: Option<Paint>,
    art: Option<Art>,
    value: Value,
    composition: Option<TextValue>,
    last_hour: Option<i32>,
) -> Vec<Cell> {
    vec![
        text_cell(Some(owner)),
        text_cell(part),
        text_cell(parent),
        Cell::Text(name),
        paint.map_or(Cell::Empty, Cell::Paint),
        art.map_or(Cell::Empty, Cell::Art),
        Cell::Value(value),
        composition.map_or(Cell::Empty, Cell::Text),
        last_hour.map_or(Cell::Empty, |h| count(Some(i64::from(h)), None, None)),
    ]
}

fn war_name(key: &str) -> TextValue {
    match key {
        WAR_NOT_READ => known_text(NOT_READ_NAME),
        WAR_UNREAD => known_text("Unread war relations"),
        own if own.starts_with(OWN_PREFIX) => TextValue::NotRecorded(reason(OWN_UNNAMED)),
        _ => TextValue::NotRecorded(reason(NO_WAR_LABEL)),
    }
}

const LIVE_ENEMY: u8 = 0;
const UNNAMED: u8 = 1;

fn enemy_named(identities: &Identities, key: &NameKey) -> Option<[Cell; 3]> {
    match key.list() {
        [NameKey::Recorded(tag), NameKey::Hour(hour)] => {
            let [name, paint, art] = identities.at(tag, *hour).cells();
            let name = match name {
                Cell::Text(text) => opponent(text),
                _ => unnamed_opponent(),
            };
            Some([Cell::Text(name), paint, art])
        }
        [NameKey::Code(UNNAMED)] => Some([Cell::Text(unnamed_opponent()), Cell::Empty, Cell::Empty]),
        _ => None,
    }
}

pub fn named(facts: &Facts, row: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let name = match row.split('/').collect::<Vec<&str>>().as_slice() {
        [STATUS_OWNER] => known_text(STATUS_NAME),
        [_, war] => match key {
            Some(key) => war_history::war_label(&facts.names, &facts.definitions, key, &mut |_, tag, made| Some(facts.identities.at(tag, made).cells()[0].clone()))?,
            None => war_name(war),
        },
        [_, _, _] => {
            let key = key?;
            if key.code() == Some(LIVE_ENEMY) {
                return Some(Named::Country);
            }
            return enemy_named(&facts.identities, key).map(|cells| Named::Cells(cells.into()));
        }
        _ => return None,
    };
    Some(Named::Cells(vec![Cell::Text(name), Cell::Empty, Cell::Empty]))
}

fn parts_key(owner: &str, part: Option<&str>, parent: Option<&str>) -> RowKey {
    match (part, parent) {
        (None, _) => RowKey::new(owner),
        (Some(part), None) => RowKey::new(format!("{owner}/{part}")),
        (Some(part), Some(parent)) => RowKey::new(format!("{owner}/{parent}/{part}")),
    }
}

pub struct CasualtyBreakdownFold {
    shown: Shown<RowId>,
    identities: Arc<Identities>,
    book: IdentityBook,
    watch: Watch,
    labeller: Labeller,
    labels: Kept<WarId, (TextValue, NameKey)>,
    labelled: Option<i32>,
    life_cols: [usize; 2],
    partial_col: usize,
    lives: Kept<u128, LifeState>,
    own: Option<HashMap<(u128, usize), Candidates>>,
    lives_hour: Option<i32>,
    partial_ids: Kept<Identity, ()>,
    dark: bool,
    totals_refusal: Option<String>,
    truncated: Option<String>,
    emitted: BTreeSet<RowId>,
    owners_ready: bool,
    owner_lives: HashMap<Identity, BTreeSet<u128>>,
    owner_emitted: HashMap<Identity, (BTreeSet<RowId>, HashSet<RowKey>)>,
    refused: Option<String>,
    seen: u64,
    told: Scalars,
    keyed: Keyed,
}

impl CasualtyBreakdownFold {
    pub fn new(facts: &Facts) -> Self {
        Self {
            shown: Shown::new(table_columns()),
            identities: Arc::clone(&facts.identities),
            book: IdentityBook::new(),
            watch: Watch::default(),
            labeller: Labeller::new(facts),
            labels: Kept::new(),
            labelled: None,
            life_cols: [fold::column(TableId::CasualtyLifetimes, "taken_a"), fold::column(TableId::CasualtyLifetimes, "taken_b")],
            partial_col: fold::column(TableId::CasualtyTotals, "partial"),
            lives: Kept::new(),
            own: None,
            lives_hour: None,
            partial_ids: Kept::new(),
            dark: false,
            totals_refusal: None,
            truncated: None,
            emitted: BTreeSet::new(),
            owners_ready: false,
            owner_lives: HashMap::new(),
            owner_emitted: HashMap::new(),
            refused: None,
            seen: u64::MAX,
            told: Scalars::default(),
            keyed: Keyed::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            put_why(&self.refused, w);
            w.opt(&self.lives_hour, |w, &hour| w.i64(i64::from(hour)));
            w.u8(STATE);
            w.bool(self.dark);
            w.opt(&self.labelled, |w, &hour| w.i64(i64::from(hour)));
        })
    }

    fn settle_kept(&mut self) {
        self.lives.settle();
        self.watch.settle();
        self.labeller.settle();
        self.labels.settle();
        self.book.settle();
        self.partial_ids.settle();
        self.keyed.settle();
    }

    fn reset_stretch(&mut self) {
        self.book.close_open();
        self.own = None;
        self.labelled = None;
        self.totals_refusal = None;
        self.truncated = None;
        self.seen = u64::MAX;
        self.owners_ready = false;
        self.owner_lives.clear();
        self.owner_emitted.clear();
    }

    fn refuse(&mut self, why: String) {
        self.dark = true;
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.emitted.clear();
        self.owners_ready = false;
        self.owner_lives.clear();
        self.owner_emitted.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why.as_str())));
        self.refused = Some(why);
    }

    fn update_totals(&mut self, at: &Hour<'_>, reload: bool) -> (bool, BTreeSet<Identity>) {
        let totals = at.input(TOTALS_INPUT);
        let mut dirty_ids = BTreeSet::new();
        if !totals.complete() {
            let why = totals.refusal(TableId::CasualtyTotals);
            let changed = self.totals_refusal.as_deref() != Some(why.as_str());
            self.totals_refusal = Some(why);
            return (changed, dirty_ids);
        }
        let refusal_changed = self.totals_refusal.take().is_some();
        let whole = reload || totals.whole || totals.moved || refusal_changed;
        if !whole && totals.quiet() {
            return (refusal_changed, dirty_ids);
        }
        let listed = if whole { totals.rows() } else { totals.touched() };
        for (slot, key) in listed {
            if totals.number(self.partial_col, slot).is_some_and(|p| p != 0) {
                let id = total_identity(key);
                if self.partial_ids.insert(id, ()).is_none() {
                    dirty_ids.insert(id);
                }
            }
        }
        (refusal_changed, dirty_ids)
    }

    fn client_wars(&mut self, at: &Hour<'_>, relabelled: &mut bool) -> Option<HashMap<u128, Candidates>> {
        self.labeller.hour(at);
        let Ok(seen) = self.watch.hour(at) else {
            self.labelled = None;
            return None;
        };
        let quiet = Labeller::quiet(at, self.labelled);
        let canonical = self.watch.canonical();
        for war in &seen.wars {
            let named = self.labeller.label(at, &seen, war, quiet, canonical);
            if self.labels.get(&war.id) != Some(&named) {
                self.labels.insert(war.id, named);
                *relabelled = true;
            }
        }
        self.labeller.retain(&seen);
        self.labelled = Some(at.hour);
        let mut by_key: HashMap<u128, Candidates> = HashMap::new();
        for war in &seen.wars {
            let relations = || war.groups.iter().flat_map(|&g| seen.groups[g].relations.iter());
            let oldest = relations().map(|relation| relation.4).min().unwrap_or(i32::MAX);
            for &(s1, i1, s2, i2, start) in relations() {
                let held = by_key.entry(Lifetime::canonical((s1, i1), (s2, i2), start).key()).or_default();
                let candidate = (oldest, WarBucket::Client(war.id));
                if !held.contains(&candidate) {
                    held.push(candidate);
                }
            }
        }
        Some(by_key)
    }

    fn own_wars(&self, world: &World, ids: &HashMap<u32, u32>, owners: &BTreeSet<u32>, hour: i32) -> HashMap<(u128, usize), Candidates> {
        let mut open: HashMap<u32, BTreeMap<WarId, HashSet<u128>>> = HashMap::new();
        for (&key, state) in self.lives.iter().filter(|(_, state)| state.living) {
            let life = Lifetime::of(key);
            for (side, end) in [life.a, life.b].into_iter().enumerate() {
                if let WarBucket::Own(war) = state.placed[side] {
                    open.entry(end.0).or_default().entry(war).or_default().insert(key);
                }
            }
        }
        let mut out: HashMap<(u128, usize), Candidates> = HashMap::new();
        for &owner in owners {
            let blobs: Vec<(i32, Vec<(u128, usize)>)> = world
                .grouping(owner)
                .blobs
                .iter()
                .map(|(_, pairs)| {
                    let oldest = pairs.iter().map(|p| world.relations[p].start_hour).min().unwrap_or(i32::MAX);
                    let mine = pairs
                        .iter()
                        .filter(|p| p.0 == owner || p.1 == owner)
                        .map(|&p| {
                            let (s1, i1, s2, i2, start) = key_of(world, ids, p);
                            let life = Lifetime::canonical((s1, i1), (s2, i2), start);
                            (life.key(), usize::from(life.a.0 != owner))
                        })
                        .collect();
                    (oldest, mine)
                })
                .collect();
            let held = open.remove(&owner).unwrap_or_default();
            let mut overlaps: Vec<(usize, usize, WarId)> = Vec::new();
            for (at, (_, mine)) in blobs.iter().enumerate() {
                for (&war, keys) in &held {
                    let shared = mine.iter().filter(|(key, _)| keys.contains(key)).count();
                    if shared > 0 {
                        overlaps.push((shared, at, war));
                    }
                }
            }
            overlaps.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
            let mut wars: Vec<Option<WarId>> = vec![None; blobs.len()];
            let mut taken: HashSet<WarId> = HashSet::new();
            for (_, at, war) in overlaps {
                if wars[at].is_none() && taken.insert(war) {
                    wars[at] = Some(war);
                }
            }
            let mut born = 0;
            for (war, (oldest, mine)) in wars.into_iter().zip(blobs) {
                let war = war.unwrap_or_else(|| {
                    born += 1;
                    WarId { first_hour: hour, number: born - 1 }
                });
                for side in mine {
                    let held = out.entry(side).or_default();
                    if !held.iter().any(|&(_, placed)| placed == WarBucket::Own(war)) {
                        held.push((oldest, WarBucket::Own(war)));
                    }
                }
            }
        }
        out
    }

    fn update_own(&mut self, at: &Hour<'_>, dirty: bool) {
        if !dirty && self.own.is_some() {
            return;
        }
        let input = at.input(LIFETIMES_INPUT);
        let mut owners: BTreeSet<u32> = BTreeSet::new();
        for (&key, _) in self.lives.iter().filter(|(_, state)| state.living) {
            let life = Lifetime::of(key);
            owners.extend([life.a.0, life.b.0]);
        }
        for (slot, key) in input.rows() {
            if input.witnessed(slot) {
                let life = Lifetime::of(key);
                owners.extend([life.a.0, life.b.0]);
            }
        }
        self.own = match self.watch.world(at) {
            Ok((world, ids)) => Some(self.own_wars(&world, &ids, &owners, at.hour)),
            Err(_) => None,
        };
    }

    fn placed(&self, key: u128, previous: [WarBucket; 2], client: Option<&HashMap<u128, Candidates>>) -> [WarBucket; 2] {
        let client = client.map(|wars| wars.get(&key).map_or(&[][..], Vec::as_slice));
        [0, 1].map(|side| place(previous[side], client, self.own.as_ref().map(|wars| wars.get(&(key, side)).map_or(&[][..], Vec::as_slice))))
    }

    fn update_lives(&mut self, at: &Hour<'_>, client: Option<&HashMap<u128, Candidates>>, is_truncated: bool, reload: bool) -> (bool, BTreeSet<Identity>) {
        let input = at.input(LIFETIMES_INPUT);
        let mut changed = reload;
        let mut dirty_owners = BTreeSet::new();
        let before = self.lives_hour;
        let living: Vec<(u128, LifeState)> = self.lives.iter().filter(|(_, state)| state.living).map(|(&key, &state)| (key, state.at(before))).collect();
        if is_truncated || reload || !input.quiet() {
            let mut present: HashMap<u128, (Option<i64>, Option<i64>)> = HashMap::new();
            for (slot, key) in input.rows() {
                if is_truncated && !input.witnessed(slot) {
                    continue;
                }
                present.insert(key, (input.number(self.life_cols[0], slot), input.number(self.life_cols[1], slot)));
            }
            let lost = self.dark && !is_truncated;
            for (key, state) in living {
                let next = if let Some(&(taken_a, taken_b)) = present.get(&key) {
                    let placed = self.placed(key, state.placed, client);
                    let next = LifeState { living: true, taken_a, taken_b, last_hour: at.hour, placed, unwitnessed_now: false, ..state };
                    if state.kept() == next.kept() {
                        continue;
                    }
                    next
                } else if is_truncated {
                    if state.unwitnessed_now {
                        continue;
                    }
                    LifeState { unwitnessed_now: true, ..state }
                } else {
                    if lost {
                        let ends = Lifetime::of(key);
                        for id in [ends.a, ends.b] {
                            self.partial_ids.insert(id, ());
                        }
                    }
                    LifeState { living: false, unwitnessed_now: false, ..state }
                };
                changed = true;
                let kept = next.kept();
                let ends = Lifetime::of(key);
                let both = state.living != next.living || state.unwitnessed_now != next.unwitnessed_now;
                if both || state.taken_a != next.taken_a || state.placed[0] != next.placed[0] {
                    dirty_owners.insert(ends.a);
                }
                if both || state.taken_b != next.taken_b || state.placed[1] != next.placed[1] {
                    dirty_owners.insert(ends.b);
                }
                if self.lives.get(&key) != Some(&kept) {
                    self.lives.insert(key, kept);
                    if self.owners_ready {
                        self.owner_lives.entry(ends.a).or_default().insert(key);
                        self.owner_lives.entry(ends.b).or_default().insert(key);
                    }
                }
            }
            for (key, (taken_a, taken_b)) in present {
                if self.lives.get(&key).is_none_or(|state| !state.living) {
                    let placed = self.placed(key, [WarBucket::NotRead; 2], client);
                    let state = LifeState { living: true, taken_a, taken_b, first_hour: at.hour, last_hour: at.hour, placed, unwitnessed_now: false };
                    self.lives.insert(key, state.kept());
                    let ends = Lifetime::of(key);
                    dirty_owners.extend([ends.a, ends.b]);
                    if self.owners_ready {
                        self.owner_lives.entry(ends.a).or_default().insert(key);
                        self.owner_lives.entry(ends.b).or_default().insert(key);
                    }
                    changed = true;
                }
            }
        } else {
            for (key, state) in living {
                let placed = self.placed(key, state.placed, client);
                if state.placed != placed || state.unwitnessed_now {
                    self.lives.insert(key, LifeState { placed, unwitnessed_now: false, last_hour: at.hour, ..state }.kept());
                    let ends = Lifetime::of(key);
                    dirty_owners.extend([ends.a, ends.b]);
                    changed = true;
                }
            }
        }
        self.lives_hour = Some(at.hour);
        if !is_truncated {
            self.dark = false;
        }
        (changed, dirty_owners)
    }

    fn emit_owner(
        &mut self,
        owner_id: Identity,
        held: &Holders,
        hour: i32,
        next: &mut BTreeSet<RowId>,
        keyed_rows: &mut HashSet<RowKey>,
    ) {
        let Some(owner_rec) = self.book.get(owner_id).cloned() else { return };
        let (Some(owner_key), Some(owner_cells)) = (self.book.row_key(owner_id, held), self.book.cells(owner_id, held, &self.identities, hour)) else {
            return;
        };
        let owner_str = owner_key.as_str().to_owned();
        let owner_name = match &owner_cells[0] {
            Cell::Text(t) => t.clone(),
            _ => TextValue::NotRecorded(reason(NO_NAME)),
        };
        let owner_paint = owner_cells[1].paint();
        let owner_art = owner_cells[2].art().cloned();
        let owner_last = (!owner_rec.live).then_some(owner_rec.last_hour);
        let totals_issue = self.totals_refusal.as_deref().or_else(|| self.partial_ids.contains_key(&owner_id).then_some(READ_IN_PART));

        type PairAcc = (Result<i128, String>, Option<i32>, bool);
        let mut wars: BTreeMap<WarBucket, BTreeMap<Identity, PairAcc>> = BTreeMap::new();
        let mut fought: HashMap<WarBucket, (i32, Option<i32>)> = HashMap::new();
        if let Some(life_keys) = self.owner_lives.get(&owner_id) {
            for &key in life_keys {
                let Some(&state) = self.lives.get(&key) else { continue };
                let life = Lifetime::of(key);
                let (enemy_id, is_a) = if life.a == owner_id { (life.b, true) } else { (life.a, false) };
                let raw = if state.unwitnessed_now {
                    Err(self.truncated.clone().unwrap_or_else(|| COUNTER_NOT_RECORDED.to_owned()))
                } else if state.living {
                    let val = if is_a { state.taken_a } else { state.taken_b };
                    val.ok_or_else(|| COUNTER_NOT_RECORDED.to_owned())
                } else {
                    let val = if is_a { state.taken_a } else { state.taken_b };
                    val.ok_or_else(|| ENDED_NOT_RECORDED.to_owned())
                };
                if matches!(raw, Ok(0)) && totals_issue.is_none() {
                    continue;
                }
                let bucket = state.placed[usize::from(!is_a)];
                let last = (!state.living).then_some(state.last_hour);
                let span = fought.entry(bucket).or_insert((state.first_hour, last));
                *span = (span.0.min(state.first_hour), span.1.zip(last).map(|(a, b)| a.max(b)));
                let enemies = wars.entry(bucket).or_default();
                let entry = enemies.entry(enemy_id).or_insert((Ok(0), None, false));
                match (&mut entry.0, raw) {
                    (Ok(sum), Ok(more)) => match sum.checked_add(i128::from(more)) {
                        Some(added) => *sum = added,
                        None => entry.0 = Err(TOO_LARGE.to_owned()),
                    },
                    (Ok(_), Err(why)) => entry.0 = Err(why),
                    (Err(_), _) => {}
                }
                if state.living {
                    entry.2 = true;
                    entry.1 = None;
                } else if !entry.2 {
                    entry.1 = Some(entry.1.map_or(state.last_hour, |prev| prev.max(state.last_hour)));
                }
            }
        }

        if wars.is_empty() && totals_issue.is_none() && self.truncated.is_none() {
            return;
        }

        let mut whole_sum: Result<i128, String> = Ok(0);
        let mut named_wars: Vec<(RowId, RowKey, Vec<Cell>, WarNaming)> = Vec::with_capacity(wars.len());
        for (bucket, enemies) in &wars {
            let mut naming = WarNaming { key: bucket.key(), name: war_name(&bucket.key()), enemies: Vec::with_capacity(enemies.len()) };
            let war_key = bucket.key();
            let mut war_sum: Result<i128, String> = Ok(0);
            for (&enemy_id, (amount, ended_last, _)) in enemies {
                match (&mut war_sum, amount) {
                    (Ok(sum), Ok(more)) => match sum.checked_add(*more) {
                        Some(added) => *sum = added,
                        None => war_sum = Err(TOO_LARGE.to_owned()),
                    },
                    (Ok(_), Err(why)) => war_sum = Err(why.clone()),
                    (Err(_), _) => {}
                }
                let enemy_val = match amount {
                    Ok(v) => match totals_issue {
                        Some(why) => Value::partial(Fixed::integer(*v), reason(why), Bound::Partial),
                        None => Value::known(Fixed::integer(*v)),
                    },
                    Err(why) => Value::NotRecorded(reason(why)),
                };
                let (enemy_row_id, enemy_part, name_key, [name_cell, paint_cell, art_cell], enemy_last_hour) = match self.book.get(enemy_id) {
                    Some(enemy_rec) => {
                        let enemy_key = self.book.row_key(enemy_id, held).map_or_else(|| format!("#{}", enemy_id.0), |k| k.as_str().to_owned());
                        let at_hour = ended_last.unwrap_or(hour);
                        let (name_key, cells) = if enemy_rec.live && ended_last.is_none() {
                            let cells = match self.book.cells(enemy_id, held, &self.identities, hour) {
                                Some([n, p, a, _]) => [n, p, a],
                                None => self.identities.at(&enemy_rec.tag, at_hour).cells(),
                            };
                            (NameKey::Code(LIVE_ENEMY), cells)
                        } else {
                            let at = at_hour.min(if enemy_rec.live { hour } else { enemy_rec.last_hour });
                            let name_key = NameKey::List(vec![NameKey::Recorded(Arc::from(&*enemy_rec.tag)), NameKey::Hour(at)]);
                            let cells = enemy_named(&self.identities, &name_key).unwrap_or_else(|| self.identities.at(&enemy_rec.tag, at).cells());
                            (name_key, cells)
                        };
                        let departed_hour = (!enemy_rec.live).then_some(enemy_rec.last_hour);
                        (EnemyId::Witnessed(enemy_rec.slot, enemy_rec.ordinal), enemy_key, name_key, cells, departed_hour)
                    }
                    None => {
                        let name_key = NameKey::Code(UNNAMED);
                        let cells = enemy_named(&self.identities, &name_key).unwrap_or([Cell::Empty, Cell::Empty, Cell::Empty]);
                        (EnemyId::Unnamed(enemy_id.0), format!("#{}", enemy_id.0), name_key, cells, *ended_last)
                    }
                };
                let enemy_name = match name_cell {
                    Cell::Text(t) => opponent(t),
                    _ => unnamed_opponent(),
                };
                let (enemy_paint, enemy_art) = (paint_cell.paint(), art_cell.art().cloned());
                let comp = ended_last.map(|h| known_text(&format!("Last fought {}", format_day(h))));
                let rid = RowId::Enemy(owner_rec.slot, owner_rec.ordinal, *bucket, enemy_row_id);
                next.insert(rid);
                naming.enemies.push((enemy_part.clone(), enemy_name.clone(), enemy_val.clone()));
                let cells = parts_cells(&owner_str, Some(&enemy_part), Some(&war_key), enemy_name, enemy_paint, enemy_art, enemy_val, comp, enemy_last_hour);
                let row_key = parts_key(&owner_str, Some(&enemy_part), Some(&war_key));
                self.keyed.set(&row_key, name_key);
                keyed_rows.insert(row_key.clone());
                self.shown.set(rid, row_key, cells);
            }

            match (&mut whole_sum, &war_sum) {
                (Ok(sum), Ok(more)) => match sum.checked_add(*more) {
                    Some(added) => *sum = added,
                    None => whole_sum = Err(TOO_LARGE.to_owned()),
                },
                (Ok(_), Err(why)) => whole_sum = Err(why.clone()),
                (Err(_), _) => {}
            }

            let war_val = match &war_sum {
                Ok(v) => match totals_issue {
                    Some(why) => Value::partial(Fixed::integer(*v), reason(why), Bound::Partial),
                    None => Value::known(Fixed::integer(*v)),
                },
                Err(why) => Value::NotRecorded(reason(why)),
            };
            let war_comp = match bucket {
                WarBucket::Client(_) | WarBucket::Unread => None,
                WarBucket::Own(_) => Some(known_text(OWN_WAR)),
                WarBucket::NotRead => fought.get(bucket).map(|&(first, last)| known_text(&not_read(first, last))),
            };
            let rid = RowId::War(owner_rec.slot, owner_rec.ordinal, *bucket);
            next.insert(rid);
            let row_key = parts_key(&owner_str, Some(&war_key), None);
            if let WarBucket::Client(id) = bucket
                && let Some((label, key)) = self.labels.get(id)
            {
                naming.name = label.clone();
                self.keyed.set(&row_key, key.clone());
                keyed_rows.insert(row_key.clone());
            }
            let cells = parts_cells(&owner_str, Some(&war_key), None, naming.name.clone(), None, None, war_val, war_comp, None);
            named_wars.push((rid, row_key, cells, naming));
        }
        let (placed, namings): (Vec<_>, Vec<_>) = named_wars.into_iter().map(|(rid, row_key, cells, naming)| ((rid, row_key, cells), naming)).unzip();
        for ((rid, row_key, mut cells), name) in placed.into_iter().zip(war_names(namings)) {
            cells[3] = Cell::Text(name);
            self.shown.set(rid, row_key, cells);
        }

        if let Some(why) = &self.truncated {
            let rid = RowId::War(owner_rec.slot, owner_rec.ordinal, WarBucket::Unread);
            next.insert(rid);
            let cells = parts_cells(
                &owner_str,
                Some(WAR_UNREAD),
                None,
                war_name(WAR_UNREAD),
                None,
                None,
                Value::NotRecorded(reason(why)),
                Some(known_text(why)),
                None,
            );
            self.shown.set(rid, parts_key(&owner_str, Some(WAR_UNREAD), None), cells);
        }

        let (whole_val, whole_comp) = if let Some(why) = &self.truncated {
            (Value::NotRecorded(reason(why)), Some(known_text(why)))
        } else {
            match whole_sum {
                Err(why) => (Value::NotRecorded(reason(&why)), Some(known_text(&why))),
                Ok(_) if wars.is_empty() => match totals_issue {
                    Some(why) => (Value::NotRecorded(reason(why)), Some(known_text(why))),
                    None => (Value::Zero, None),
                },
                Ok(sum) => match totals_issue {
                    Some(why) => (Value::partial(Fixed::integer(sum), reason(why), Bound::Partial), Some(known_text(why))),
                    None if sum == 0 => (Value::Zero, None),
                    None => (Value::known(Fixed::integer(sum)), None),
                },
            }
        };
        let rid = RowId::Whole(owner_rec.slot, owner_rec.ordinal);
        next.insert(rid);
        let cells = parts_cells(&owner_str, None, None, owner_name, owner_paint, owner_art, whole_val, whole_comp, owner_last);
        self.shown.set(rid, parts_key(&owner_str, None, None), cells);
    }

    fn rebuild_owner(&mut self, owner_id: Identity, held: &Holders, hour: i32) {
        let mut next_rows = BTreeSet::new();
        let mut next_keys = HashSet::new();
        if self.book.get(owner_id).is_some() {
            self.emit_owner(owner_id, held, hour, &mut next_rows, &mut next_keys);
        }
        if let Some((old_rows, old_keys)) = self.owner_emitted.remove(&owner_id) {
            for rid in old_rows.difference(&next_rows) {
                self.shown.remove(*rid);
                self.emitted.remove(rid);
            }
            for rk in old_keys.difference(&next_keys) {
                self.keyed.forget(rk);
            }
        }
        for &rid in &next_rows {
            self.emitted.insert(rid);
        }
        if !next_rows.is_empty() || !next_keys.is_empty() {
            self.owner_emitted.insert(owner_id, (next_rows, next_keys));
        }
    }

    fn rebuild(&mut self, held: &Holders, hour: i32) {
        let mut next: BTreeSet<RowId> = BTreeSet::new();
        let mut keyed_rows: HashSet<RowKey> = HashSet::new();
        if let Some(why) = self.truncated.as_deref().or(self.totals_refusal.as_deref()) {
            let cells = parts_cells(
                STATUS_OWNER,
                None,
                None,
                known_text(STATUS_NAME),
                None,
                None,
                Value::NotRecorded(reason(why)),
                Some(known_text(why)),
                None,
            );
            self.shown.set(RowId::Status, RowKey::new(STATUS_OWNER), cells);
            next.insert(RowId::Status);
        }

        self.owner_lives.clear();
        let mut owner_set: BTreeSet<Identity> = BTreeSet::new();
        for (&key, _) in self.lives.iter() {
            let life = Lifetime::of(key);
            self.owner_lives.entry(life.a).or_default().insert(key);
            self.owner_lives.entry(life.b).or_default().insert(key);
            if self.book.get(life.a).is_some() {
                owner_set.insert(life.a);
            }
            if self.book.get(life.b).is_some() {
                owner_set.insert(life.b);
            }
        }
        for &id in self.partial_ids.keys() {
            if self.book.get(id).is_some() {
                owner_set.insert(id);
            }
        }

        self.owner_emitted.clear();
        for owner_id in owner_set {
            let mut own_rows = BTreeSet::new();
            let mut own_keys = HashSet::new();
            self.emit_owner(owner_id, held, hour, &mut own_rows, &mut own_keys);
            next.extend(own_rows.iter().copied());
            keyed_rows.extend(own_keys.iter().cloned());
            if !own_rows.is_empty() || !own_keys.is_empty() {
                self.owner_emitted.insert(owner_id, (own_rows, own_keys));
            }
        }

        for &gone in self.emitted.difference(&next) {
            self.shown.remove(gone);
        }
        self.emitted = next;
        self.keyed.retain(|row| keyed_rows.contains(&RowKey::new(row)));
        self.owners_ready = true;
    }
}

impl Fold for CasualtyBreakdownFold {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
            self.reset_stretch();
        }
        let book_dirty = self.book.update(&at.input(0), &at.input(1), at.hour);
        let held = at.holders();
        let holding = held.holding();
        let lifetimes = at.input(LIFETIMES_INPUT);
        let recovering = self.refused.is_some();
        let truncated_now = if lifetimes.complete() {
            None
        } else {
            let refusal = lifetimes.refusal(TableId::CasualtyLifetimes);
            if refusal.contains("read only in part") {
                Some(refusal)
            } else {
                self.refuse(format!("War casualties were not recorded at this hour: {refusal}"));
                return;
            }
        };
        if let Some(why) = holding.refused() {
            self.refuse(why.to_owned());
            return;
        }
        let reload = lifetimes.whole || lifetimes.moved || recovering;
        let truncated_changed = self.truncated != truncated_now;
        self.truncated = truncated_now;
        let mut relabelled = false;
        let client = self.client_wars(at, &mut relabelled);
        let holders_moved = held.whole() || held.renamed() || holding.version() != self.seen;
        let tables_moved = war_view::WORLD.iter().any(|&index| {
            let input = at.input(index);
            !input.complete() || !input.quiet()
        });
        let new_lives = lifetimes.touched().iter().any(|&(_, key)| self.lives.get(&key).is_none_or(|state| !state.living));
        self.update_own(at, at.fresh || reload || holders_moved || tables_moved || new_lives);
        let is_truncated = self.truncated.is_some();
        let (lives_changed, mut dirty_owners) = self.update_lives(at, client.as_ref(), is_truncated, reload);
        let (refusal_changed, dirty_partial) = self.update_totals(at, reload);
        dirty_owners.extend(dirty_partial);
        self.seen = holding.version();
        if recovering {
            self.shown.refuse(None);
            self.refused = None;
        }
        let full = !self.owners_ready || !book_dirty.is_empty() || truncated_changed || recovering || relabelled || holders_moved || refusal_changed || reload;
        if full && (lives_changed || !dirty_owners.is_empty() || !book_dirty.is_empty() || truncated_changed || recovering || relabelled || holders_moved || refusal_changed) {
            self.rebuild(held, at.hour);
            self.shown.populate(Population { refused: holding.unresolved().map(|why| reason(&why)), unplaced: 0, breakdown: None });
        } else if !dirty_owners.is_empty() {
            for owner_id in dirty_owners {
                self.rebuild_owner(owner_id, held, at.hour);
            }
            self.shown.populate(Population { refused: holding.unresolved().map(|why| reason(&why)), unplaced: 0, breakdown: None });
        }
    }

    fn gap(&mut self, why: &str) {
        self.reset_stretch();
        self.refused = None;
        self.refuse(why.to_owned());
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
        out(handover::key(FIELDS_PART, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out)
            && self.lives.export(LIVES_PART, out, put_life)
            && self.watch.export(WATCH_PART, out)
            && self.labeller.export(LABELLER_PART, out)
            && self.labels.export(LABELS_PART, out, put_label)
            && self.book.export(BOOK_PART, out)
            && self.partial_ids.export(PARTIAL_PART, out, |_, _| {})
            && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let mut parts = vec![handover::SHOWN, FIELDS_PART, LIVES_PART, PARTIAL_PART, LABELLER_PART, LABELS_PART, handover::KEYS];
        parts.extend(Watch::parts(WATCH_PART));
        parts.extend(IdentityBook::parts(BOOK_PART));
        handover::claimed(records, &parts)?;
        let (refused, lives_hour, dark, labelled) = one_record(records, FIELDS_PART, "casualty breakdown's fields", |r| {
            let held = (why_of(r)?, r.opt(hour_of)?);
            match r.u8()? {
                STATE => Ok((held.0, held.1, r.bool()?, r.opt(hour_of)?)),
                tag => Err(CodecError::BadTag(tag)),
            }
        })
        .map_err(|why| format!("{why}: the earlier session kept its casualties in an older form that did not carry them across a load"))?;
        self.refused = refused;
        self.lives_hour = lives_hour;
        self.dark = dark;
        self.labelled = labelled;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.lives.import(LIVES_PART, records, life_of)?;
        self.watch.import(WATCH_PART, records)?;
        self.labeller.import(LABELLER_PART, records)?;
        self.labels.import(LABELS_PART, records, label_of)?;
        self.book.import(BOOK_PART, records)?;
        self.partial_ids.import(PARTIAL_PART, records, |_| Ok(()))?;
        self.keyed.import(records)?;
        self.owners_ready = false;
        self.owner_lives.clear();
        self.owner_emitted.clear();
        self.emitted = self.shown.ids().collect();
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(FIELDS_PART, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let lives = self.lives.changed(LIVES_PART, out, put_life);
        let watch = self.watch.changed(WATCH_PART, out);
        let labeller = self.labeller.changed(LABELLER_PART, out);
        let labels = self.labels.changed(LABELS_PART, out, put_label);
        let book = self.book.changed(BOOK_PART, out);
        let partial = self.partial_ids.changed(PARTIAL_PART, out, |_, _| {});
        let keyed = self.keyed.changed(out);
        scalars && shown && lives && watch && labeller && labels && book && partial && keyed
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}

pub const MEASURE: OptionSpec = OptionSpec {
    name: "measure",
    label: views::MEASURE,
    kind: OptionKind::Choice { choices: &[("taken", "Casualties Taken"), ("dealt", "Casualties Dealt")], default: "taken" },
};

pub const SPLIT_BY: OptionSpec = OptionSpec { name: "splitBy", label: "Split By", kind: OptionKind::Choice { choices: &[("war", "War"), ("enemy", "Enemy")], default: "war" } };

const VIEW_READS: &[Read] = &[Read { dataset: &CASUALTY_BREAKDOWN, params: &[] }, Read { dataset: &crate::casualty_pairs::CASUALTY_PAIRS, params: &[] }];

pub const TITLE: &str = "Casualties Breakdown";
pub const RECORDED_BY_ENEMY_ONLY: &str = "Recorded By Enemy Only";

pub fn greyed(kind: &str, option: &str, choice: Option<&str>, chosen: &dyn Fn(&str) -> Option<String>) -> Option<&'static str> {
    (kind == BASE.kind && option == SPLIT_BY.name && choice == Some("war") && chosen(MEASURE.name).as_deref() == Some("dealt")).then_some(RECORDED_BY_ENEMY_ONLY)
}
pub const CASUALTIES: &str = "Casualties";
pub const TAKEN_FROM: &str = "Taken From";
pub const DEALT_TO: &str = "Dealt To";

fn cell_text<'t>(t: &'t Table, row: usize, col: usize) -> Option<&'t str> {
    t.cell(row, col).text().and_then(TextValue::text).map(|s| s.as_str())
}

fn i32_cell(cell: &Cell) -> Option<i32> {
    cell.value().and_then(Value::measured).and_then(|f| i32::try_from(f.trunc()).ok())
}

fn matches_owner_key(owner: &str, want: &str) -> bool {
    if owner == want {
        return true;
    }
    if want.contains('#') {
        return owner.split_once('@').is_some_and(|(base, _)| base == want);
    }
    owner.split_once('#').is_some_and(|(tag, _)| tag == want)
}

fn resolve_owner(t: &Table, owner_col: usize, part_col: usize, last_col: Option<usize>, tag: &str) -> Result<Option<(String, usize)>, String> {
    let mut matched: Vec<(String, usize, Option<i32>)> = Vec::new();
    for row in 0..t.len() {
        if cell_text(t, row, part_col).is_some() {
            continue;
        }
        let Some(owner) = cell_text(t, row, owner_col) else { continue };
        if owner == STATUS_OWNER {
            continue;
        }
        if owner == tag {
            return Ok(Some((owner.to_owned(), row)));
        }
        if matches_owner_key(owner, tag) {
            let last = last_col.and_then(|c| i32_cell(t.cell(row, c)));
            matched.push((owner.to_owned(), row, last));
        }
    }
    if matched.is_empty() {
        return Ok(None);
    }
    let live: Vec<&(String, usize, Option<i32>)> = matched.iter().filter(|m| m.2.is_none()).collect();
    match live.as_slice() {
        [one] => return Ok(Some((one.0.clone(), one.1))),
        many if many.len() > 1 => {
            let names: Vec<&str> = many.iter().map(|m| m.0.as_str()).collect();
            return Err(format!("{tag} is held by {} at this hour; choose one of them", names.join(" and ")));
        }
        _ => {}
    }
    let latest_hour = matched.iter().filter_map(|m| m.2).max();
    let latest: Vec<&(String, usize, Option<i32>)> = matched.iter().filter(|m| m.2 == latest_hour).collect();
    match latest.as_slice() {
        [one] => Ok(Some((one.0.clone(), one.1))),
        many => {
            let names: Vec<&str> = many.iter().map(|m| m.0.as_str()).collect();
            Err(format!("{tag} names {} departed countries; choose one of them", names.join(" and ")))
        }
    }
}

fn with_label(original: &TextValue, shown: String) -> TextValue {
    let Ok(text) = Text::new(shown) else { return original.clone() };
    match original {
        TextValue::Known(_) => TextValue::Known(text),
        TextValue::Partial { reason: why, bound, .. } => TextValue::Partial { text, reason: why.clone(), bound: *bound },
        other => other.clone(),
    }
}

fn sort_key(value: &Value) -> (u8, i128) {
    match value.measured() {
        Some(fixed) => (0, -fixed.trunc()),
        None => (1, 0),
    }
}

struct ChildEntry {
    key: String,
    name: TextValue,
    paint: Option<Paint>,
    art: Option<Art>,
    value: Value,
    note: Option<String>,
    last_hour: Option<i32>,
}

struct WarPart {
    key: String,
    neutral: bool,
    name: TextValue,
    value: Value,
    note: Option<String>,
    children: Vec<ChildEntry>,
}

pub struct WarNaming {
    pub key: String,
    pub name: TextValue,
    pub enemies: Vec<(String, TextValue, Value)>,
}

pub fn war_names(mut wars: Vec<WarNaming>) -> Vec<TextValue> {
    let mut names: Vec<TextValue> = Vec::with_capacity(wars.len());
    let mut quals: Vec<Vec<String>> = Vec::with_capacity(wars.len());
    for war in &mut wars {
        war.enemies.sort_by(|a, b| sort_key(&a.2).cmp(&sort_key(&b.2)).then_with(|| a.0.cmp(&b.0)));
        let key = war.key.as_str();
        let name = if key.starts_with(WAR_BUCKET) {
            enemies_name(&war.enemies, NO_WAR_LABEL)
        } else if key.starts_with('~') {
            Some(war.name.clone()).filter(|name| name.text().is_some()).unwrap_or_else(|| TextValue::NotRecorded(reason(NO_NAME)))
        } else if key.starts_with(OWN_PREFIX) {
            enemies_name(&war.enemies, OWN_UNNAMED)
        } else if war.name.text().is_some() {
            war.name.clone()
        } else {
            let why = match &war.name {
                TextValue::NotRecorded(why) => why.as_str().to_owned(),
                _ => NO_WAR_LABEL.to_owned(),
            };
            enemies_name(&war.enemies, &why)
        };
        let first = war.enemies.first().map(|(_, name, _)| named_text(name, UNNAMED_OPPONENT));
        quals.push(if key.starts_with('~') { Vec::new() } else { [war_year(key), first].into_iter().flatten().collect() });
        names.push(name);
    }
    let mut shown: Vec<Option<String>> = names.iter().map(|name| name.text().map(|text| text.as_str().to_owned())).collect();
    for depth in 0..quals.iter().map(Vec::len).max().unwrap_or(0) {
        let mut by: HashMap<&str, usize> = HashMap::new();
        for text in shown.iter().flatten() {
            *by.entry(text.as_str()).or_default() += 1;
        }
        let clashes: Vec<usize> = (0..shown.len()).filter(|&at| shown[at].as_deref().is_some_and(|text| by[text] > 1)).collect();
        if clashes.is_empty() {
            break;
        }
        for at in clashes {
            if let (Some(text), Some(q)) = (shown[at].as_mut(), quals[at].get(depth)) {
                *text = format!("{text} \u{b7} {q}");
            }
        }
    }
    names.iter().zip(shown).map(|(name, text)| text.map_or_else(|| name.clone(), |text| with_label(name, text))).collect()
}

pub fn finish_names(columns: &[Column], rows: &mut [(RowKey, Vec<Cell>)]) {
    let at = |key: &str| columns.iter().position(|column| &*column.key == key);
    let (Some(owner), Some(part), Some(parent), Some(name), Some(value)) = (at(OWNER.key), at(PART.key), at(PARENT.key), at(NAME.key), at(VALUE)) else { return };
    let text = |cells: &[Cell], col: usize| cells[col].text().and_then(TextValue::text).map(|text| text.as_str().to_owned());
    let mut by_owner: BTreeMap<String, Vec<(usize, WarNaming)>> = BTreeMap::new();
    let mut wars_at: HashMap<(String, String), (String, usize)> = HashMap::new();
    for (row, (_, cells)) in rows.iter().enumerate() {
        let (Some(who), Some(war)) = (text(cells, owner), text(cells, part)) else { continue };
        if who == STATUS_OWNER || text(cells, parent).is_some() {
            continue;
        }
        let wars = by_owner.entry(who.clone()).or_default();
        wars_at.insert((who.clone(), war.clone()), (who, wars.len()));
        let name = cells[name].text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason(NO_WAR_LABEL)));
        wars.push((row, WarNaming { key: war, name, enemies: Vec::new() }));
    }
    for (_, cells) in rows.iter() {
        let (Some(who), Some(enemy), Some(war)) = (text(cells, owner), text(cells, part), text(cells, parent)) else { continue };
        let Some((who, index)) = wars_at.get(&(who, war)) else { continue };
        let enemy_name = cells[name].text().cloned().map_or_else(unnamed_opponent, opponent);
        let enemy_value = cells[value].value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(COUNTER_NOT_RECORDED)));
        if let Some(wars) = by_owner.get_mut(who) {
            wars[*index].1.enemies.push((enemy, enemy_name, enemy_value));
        }
    }
    for wars in by_owner.into_values() {
        let (places, namings): (Vec<usize>, Vec<WarNaming>) = wars.into_iter().unzip();
        for (row, named) in places.into_iter().zip(war_names(namings)) {
            rows[row].1[name] = Cell::Text(named);
        }
    }
}

fn enemies_name(children: &[(String, TextValue, Value)], unnamed: &str) -> TextValue {
    let named: Vec<&(String, TextValue, Value)> = children.iter().take(2).collect();
    let label = |child: &(String, TextValue, Value)| child.1.text().map_or_else(|| UNNAMED_OPPONENT.to_owned(), |text| text.as_str().to_owned());
    let text = match (named.as_slice(), children.len()) {
        ([], _) => return TextValue::NotRecorded(reason(unnamed)),
        ([one], _) => format!("War With {}", label(one)),
        ([a, b], 2) => format!("War With {} And {}", label(a), label(b)),
        ([a, b], 3) => format!("War With {}, {} And 1 Other", label(a), label(b)),
        ([a, b], all) => format!("War With {}, {} And {} Others", label(a), label(b), all - 2),
        _ => unreachable!("at most two enemies are named"),
    };
    let Ok(text) = Text::new(text) else { return TextValue::NotRecorded(reason(unnamed)) };
    let unsure = named.iter().find_map(|child| match &child.1 {
        TextValue::Known(_) => None,
        TextValue::Partial { reason: why, .. } | TextValue::NotRecorded(why) => Some(why.clone()),
        _ => None,
    });
    match unsure {
        Some(why) => TextValue::Partial { text, reason: why, bound: Bound::Partial },
        None => TextValue::Known(text),
    }
}

pub(crate) const NO_CASUALTIES: &str = "No war casualties by this date.";

pub fn war_year(key: &str) -> Option<String> {
    let id = key.strip_prefix(OWN_PREFIX).unwrap_or(key);
    let hour = id.split_once('.')?.0.parse::<i32>().ok()?;
    widget_data::date::date_parts(hour).map(|d| d.year)
}

pub(crate) struct PairWar {
    pub(crate) key: String,
    pub(crate) name: String,
    pub(crate) value: Value,
}

fn war_start(key: &str) -> Option<String> {
    let id = key.strip_prefix(OWN_PREFIX).unwrap_or(key);
    let hour = id.split_once('.')?.0.parse::<i32>().ok()?;
    Some(format!("From {}", format_day(hour)))
}

pub(crate) fn pair_wars(beside: &Beside<'_>) -> HashMap<(String, String), Vec<PairWar>> {
    let Some(Side::Read(state)) = beside.of(&CASUALTY_BREAKDOWN) else { return HashMap::new() };
    if state.missing.is_some() {
        return HashMap::new();
    }
    let t = &state.table;
    let (Some(owner_col), Some(part_col), Some(parent_col), Some(name_col), Some(value_col)) = (t.column(OWNER.key), t.column(PART.key), t.column(PARENT.key), t.column(NAME.key), t.column(VALUE)) else {
        return HashMap::new();
    };
    let mut wars: HashMap<(String, String), usize> = HashMap::new();
    let mut children: HashMap<(String, String), Vec<ChildEntry>> = HashMap::new();
    for row in 0..t.len() {
        let (Some(owner), Some(part)) = (cell_text(t, row, owner_col), cell_text(t, row, part_col)) else { continue };
        let value = t.cell(row, value_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(COUNTER_NOT_RECORDED)));
        match cell_text(t, row, parent_col) {
            None => {
                wars.insert((owner.to_owned(), part.to_owned()), row);
            }
            Some(war) => {
                let name = t.cell(row, name_col).text().cloned().map_or_else(unnamed_opponent, opponent);
                children.entry((owner.to_owned(), war.to_owned())).or_default().push(ChildEntry { key: part.to_owned(), name, paint: None, art: None, value, note: None, last_hour: None });
            }
        }
    }
    let mut out: HashMap<(String, String), Vec<(String, String, Value)>> = HashMap::new();
    for ((owner, war), mut kids) in children {
        let Some(&row) = wars.get(&(owner.clone(), war.clone())) else { continue };
        kids.sort_by(|a, b| sort_key(&a.value).cmp(&sort_key(&b.value)).then_with(|| a.key.cmp(&b.key)));
        let name = t.cell(row, name_col).text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason(NO_NAME)));
        let name = named_text(&name, UNNAMED_WAR);
        for kid in kids {
            out.entry((kid.key, owner.clone())).or_default().push((war.clone(), name.clone(), kid.value));
        }
    }
    out.into_iter()
        .map(|(pair, mut list)| {
            list.sort_by(|a, b| sort_key(&a.2).cmp(&sort_key(&b.2)).then_with(|| a.0.cmp(&b.0)));
            let starts: Vec<String> = list.iter().enumerate().map(|(at, (k, _, _))| war_start(k).unwrap_or_else(|| (at + 1).to_string())).collect();
            let entries: Vec<LabelEntry<'_>> = list.iter().zip(&starts).map(|((_, name, _), from)| LabelEntry { label: name.as_str(), departed_date: None, fallback_suffix: from.as_str() }).collect();
            let named = disambiguate_labels(&entries);
            let wars = list.iter().zip(named).map(|((key, _, value), name)| PairWar { key: key.clone(), name, value: value.clone() }).collect();
            (pair, wars)
        })
        .collect()
}

fn named_text(t: &TextValue, fallback: &str) -> String {
    t.text().map_or_else(|| fallback.to_owned(), |s| s.as_str().to_owned())
}

fn titled(name: &str) -> String {
    format!("{name} {CASUALTIES}")
}

struct Pairs {
    read: Option<crate::casualties_between::ReadPairs>,
    me: Option<u64>,
}

impl Pairs {
    fn of(beside: &Beside<'_>, tag: &str) -> Pairs {
        let read = match beside.of(&crate::casualty_pairs::CASUALTY_PAIRS) {
            Some(Side::Read(state)) => crate::casualties_between::read_pairs(state).ok(),
            _ => None,
        };
        let me = read.as_ref().and_then(|r| crate::casualties_between::resolve_subject(&r.owners, tag).ok());
        Pairs { read, me }
    }

    fn entity(&self, key: &str) -> Option<u64> {
        let r = self.read.as_ref()?;
        r.owners.values().find(|o| o.key.as_str() == key).or_else(|| r.owners.values().find(|o| matches_owner_key(o.key.as_str(), key))).map(|o| o.entity)
    }

    fn value(&self, from: u64, to: u64) -> Value {
        self.read.as_ref().and_then(|r| r.pairs.get(&(from, to)).cloned()).unwrap_or(Value::Zero)
    }

    fn detail(&self, enemy: u64) -> Option<Detail> {
        let me = self.me?;
        Some(Detail::Pair(Pair { left: TAKEN_FROM.into(), right: DEALT_TO.into(), taken: self.value(enemy, me), dealt: self.value(me, enemy) }))
    }
}

fn by_war(tag: &str, state: &State, pairs: &Pairs) -> Result<Parts, String> {
    let t = &state.table;
    let col = |key: &str| t.column(key).ok_or_else(|| format!("wars.casualty-breakdown holds no {key} column"));
    let (owner_col, part_col, parent_col, name_col, value_col, comp_col) = (col(OWNER.key)?, col(PART.key)?, col(PARENT.key)?, col(NAME.key)?, col(VALUE)?, col(COMPOSITION.key)?);
    let (paint_col, art_col, last_col) = (t.column(PAINT.key), t.column(ART.key), t.column(LAST_HOUR.key));
    let Some((owner_key, whole_row)) = resolve_owner(t, owner_col, part_col, last_col, tag)? else {
        if let Some(status_row) = (0..t.len()).find(|&r| cell_text(t, r, owner_col) == Some(STATUS_OWNER) && cell_text(t, r, part_col).is_none()) {
            let whole = t.cell(status_row, value_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(COUNTER_NOT_RECORDED)));
            let mut out = Parts::new(Format::Integer, whole);
            out.unsplit = cell_text(t, status_row, comp_col).map(str::to_owned);
            return Ok(out);
        }
        let mut out = Parts::new(Format::Integer, Value::Zero);
        out.empty = Some(NO_CASUALTIES.to_owned());
        return Ok(out);
    };
    let whole = t.cell(whole_row, value_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(COUNTER_NOT_RECORDED)));
    let unsplit = cell_text(t, whole_row, comp_col).map(str::to_owned);
    let mut war_rows: Vec<(String, usize)> = Vec::new();
    let mut children_by_war: HashMap<String, Vec<ChildEntry>> = HashMap::new();
    for row in 0..t.len() {
        if cell_text(t, row, owner_col) != Some(owner_key.as_str()) {
            continue;
        }
        let Some(part_key) = cell_text(t, row, part_col) else { continue };
        match cell_text(t, row, parent_col) {
            None => war_rows.push((part_key.to_owned(), row)),
            Some(parent_key) => {
                let name = t.cell(row, name_col).text().cloned().map_or_else(unnamed_opponent, opponent);
                let paint = paint_col.and_then(|c| t.cell(row, c).paint());
                let art = art_col.and_then(|c| t.cell(row, c).art().cloned());
                let value = t.cell(row, value_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(COUNTER_NOT_RECORDED)));
                let note = cell_text(t, row, comp_col).map(str::to_owned);
                let last_hour = last_col.and_then(|c| i32_cell(t.cell(row, c)));
                children_by_war.entry(parent_key.to_owned()).or_default().push(ChildEntry { key: part_key.to_owned(), name, paint, art, value, note, last_hour });
            }
        }
    }
    let mut wars: Vec<WarPart> = Vec::with_capacity(war_rows.len());
    for (war_key, row) in war_rows {
        let neutral = war_key.starts_with('~');
        let mut children = children_by_war.remove(&war_key).unwrap_or_default();
        children.sort_by(|a, b| sort_key(&a.value).cmp(&sort_key(&b.value)).then_with(|| a.key.cmp(&b.key)));
        let name = t.cell(row, name_col).text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason(NO_WAR_LABEL)));
        let value = t.cell(row, value_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(COUNTER_NOT_RECORDED)));
        let note = cell_text(t, row, comp_col).map(str::to_owned);
        wars.push(WarPart { key: war_key, neutral, name, value, note, children });
    }
    wars.sort_by(|a, b| a.neutral.cmp(&b.neutral).then_with(|| sort_key(&a.value).cmp(&sort_key(&b.value))).then_with(|| a.key.cmp(&b.key)));
    let mut out = Parts::new(Format::Integer, whole);
    out.unsplit = unsplit;
    for war in wars {
        let war_name = named_text(&war.name, UNNAMED_WAR);
        let mut part = Part::new(war.key.clone(), Who::unpainted(war.name.clone()), war.value).title(titled(&war_name));
        part.note = war.note;
        let base_labels: Vec<String> = war.children.iter().map(|c| named_text(&c.name, UNNAMED_OPPONENT)).collect();
        let dates: Vec<Option<String>> = war.children.iter().map(|c| c.last_hour.map(format_day)).collect();
        let ordinals: Vec<String> = (1..=war.children.len()).map(|n| n.to_string()).collect();
        let entries: Vec<LabelEntry<'_>> = (0..war.children.len()).map(|i| LabelEntry { label: base_labels[i].as_str(), departed_date: dates[i].as_deref(), fallback_suffix: ordinals[i].as_str() }).collect();
        let labels = disambiguate_labels(&entries);
        for (child, label) in war.children.into_iter().zip(labels) {
            let name = with_label(&child.name, label.clone());
            let who = match child.paint {
                Some(Paint::Role(_)) | None => Who::unpainted(name),
                Some(paint) => Who::new(name, paint),
            };
            let who = match child.art {
                Some(art) => who.art(art),
                None => who,
            };
            if let Some(d) = pairs.entity(&child.key).and_then(|e| pairs.detail(e)) {
                out.details.push((Some(widget_models::breakdown::child_key(&war.key, &child.key)), d));
            }
            let mut enemy = Part::new(child.key, who, child.value).title(titled(&label));
            enemy.note = child.note;
            part.children.push(enemy);
        }
        out.parts.push(part);
    }
    Ok(out)
}

fn by_enemy(tag: &str, dealt: bool, whole: Option<Value>, pairs: &Pairs) -> Result<Parts, String> {
    let read = pairs.read.as_ref().ok_or_else(|| "The recording holds no casualties between countries at this hour.".to_owned())?;
    let me = pairs.me.ok_or_else(|| format!("No country holds {tag} at this hour"))?;
    let mut parts = Vec::new();
    for (&(from, to), value) in &read.pairs {
        let enemy = match (dealt, from == me, to == me) {
            (true, true, _) => to,
            (false, _, true) => from,
            _ => continue,
        };
        let Some(owner) = read.owners.get(&enemy) else { continue };
        let name = named_text(&owner.name, UNNAMED_OPPONENT);
        let who = match owner.paint {
            Some(Paint::Role(_)) | None => Who::unpainted(owner.name.clone()),
            Some(p) => Who::new(owner.name.clone(), p),
        };
        let who = match &owner.art {
            Some(a) => who.art(a.clone()),
            None => who,
        };
        parts.push((owner.key.as_str().to_owned(), Part::new(owner.key.as_str(), who, value.clone()).title(titled(&name)), enemy));
    }
    let values: Vec<&Value> = parts.iter().map(|(_, p, _)| &p.value).collect();
    let total = Value::sum(values).unwrap_or_else(|_| Value::NotRecorded(reason(COUNTER_NOT_RECORDED)));
    let mut out = Parts::new(Format::Integer, whole.unwrap_or(total));
    for (key, part, enemy) in parts {
        if let Some(d) = pairs.detail(enemy) {
            out.details.push((Some(key), d));
        }
        out.parts.push(part);
    }
    if out.parts.is_empty() && out.whole.measured().is_some_and(|f| f.is_zero()) {
        out.empty = Some(NO_CASUALTIES.to_owned());
    }
    Ok(out)
}

pub fn casualties(form: Form, options: &Options, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let tag = options.country(COUNTRY.name).ok_or(CHOOSE)?;
    let dealt = options.choice(MEASURE.name) == "dealt";
    let by_enemy_split = dealt || options.choice(SPLIT_BY.name) == "enemy";
    let pairs = Pairs::of(beside, tag);
    let parts = if by_enemy_split {
        let whole = (!dealt).then(|| by_war(tag, state, &pairs).ok().map(|p| p.whole)).flatten().filter(|w| w.measured().is_some());
        by_enemy(tag, dealt, whole, &pairs)?
    } else {
        by_war(tag, state, &pairs)?
    };
    let look = if dealt { Look::country(TITLE, "Dealt", CHOOSE, CHOOSE).unit(CASUALTIES) } else { Look::country(TITLE, "Taken", CHOOSE, CHOOSE).unit(CASUALTIES) };
    let basis = format!("{tag}:{}", options.choice(MEASURE.name));
    let hierarchy = if by_enemy_split { "enemy" } else { "war" };
    breakdown::build(&look, &Setup { form, basis: &basis, hierarchy }, options, parts, hour)
}

fn parts_form(options: &Options, state: &State, _: &views::Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    casualties(Form::Parts, options, state, beside, hour)
}

fn ring_form(options: &Options, state: &State, _: &views::Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    casualties(Form::Ring, options, state, beside, hour)
}

fn mosaic_form(options: &Options, state: &State, _: &views::Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    casualties(Form::Mosaic, options, state, beside, hour)
}

const BASE: View = View {
    kind: "casualties-breakdown",
    view: "parts",
    title: TITLE,
    group: "Army",
    label: "Parts",
    family: Family::Breakdown,
    reads: VIEW_READS,
    options: &[COUNTRY, MEASURE, SPLIT_BY, LABELS_ON_BAR],
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Breakdown(parts_form),
};

pub static PARTS: View = BASE;
pub static RING: View = View { view: "ring", label: "Ring", options: &[COUNTRY, MEASURE, SPLIT_BY, LABELS_ON_RING], program: Program::Breakdown(ring_form), ..BASE };
pub static MOSAIC: View = View { view: "mosaic", label: "Mosaic", options: &[COUNTRY, MEASURE, SPLIT_BY, views::chart::LEGEND, views::chart::HIDDEN], program: Program::Breakdown(mosaic_form), ..BASE };
