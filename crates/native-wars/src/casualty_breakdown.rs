use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Facts, Fold, Holders, Hour, Input, Seed, Stored};
use dataset::handover::{self, Kept, Scalars, StateKey};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::parts::{ART, NAME, OWNER, PAINT, PARENT, PART, VALUE};
use dataset::rows::{Population, count, reason};
use dataset::{COMPOSITION, Cadence, CellKind, ColumnSpec, Descriptor, Identities, Shape, Shown, State};
use game_model::casualties::{Attribution, Identity, LabelEntry, Lifetime, NO_WAR, SEVERAL_WARS, disambiguate_labels};
use replay_data::rows::TableId;
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Program, Read, Side, View};
use widget_breakdown::{BreakdownBuilder, BreakdownModel, Form, Tint, Who};
use widget_core::date::format_day;
use widget_core::model::{Cell, CodecError, Column, Paint, Reader, RowKey, Table, Valid, Writer};
use widget_core::{Art, Bound, Fixed, Format, Text, TextValue, Value};

use crate::casualty_totals::{IdentityBook, LAST_HOUR, hour_of, identity as total_identity, number_of, one_record, put_why, why_of};
use crate::war_history::{KIND, LABEL, WAR_LABELS, WAR_ROW, Watch};
use crate::war_view::{self, WarId};
use crate::contributions::WAR;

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
    version: 3,
    title: "Casualties breakdown",
    shape: Shape::Table,
    key: "A parts table per witnessed country identity (owner TAG#slot while live, or TAG#slot@last when departed): whole row, level-1 war rows (WarId hour.number, ~war:several, ~war:none, or ~unread), and level-2 attacking-enemy rows under each war; plus a ~status sentinel row when CasualtyTotals is incomplete or CasualtyLifetimes is truncated",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused while holders are unknown or CasualtyLifetimes is unavailable or not recorded; a truncated CasualtyLifetimes hour leaves the whole not recorded and emits an Unread war relations bucket while keeping witnessed enemies inspectable; an unrecorded live or ended lifetime counter leaves its enemy, war and whole not recorded; a country whose CasualtyTotals row was ever partial on the branch, or one of whose relations was live when the recording went dark and was not seen again (or while CasualtyTotals is incomplete), shows witnessed figures as partial; every relation the branch has seen is kept across loads, an ended one at its last recorded count; relations outside the recording client's war overview fall under Ungrouped casualties, and relations placed in multiple wars fall under Multiple wars",
};

const LIFETIMES_INPUT: usize = war_view::FIRST_FREE;
const TOTALS_INPUT: usize = war_view::FIRST_FREE + 1;

pub const INPUTS: [Input; 11] = [
    war_view::INPUTS[0],
    war_view::INPUTS[1],
    war_view::INPUTS[2],
    war_view::INPUTS[3],
    war_view::INPUTS[4],
    war_view::INPUTS[5],
    war_view::INPUTS[6],
    war_view::INPUTS[7],
    war_view::INPUTS[8],
    Input { table: TableId::CasualtyLifetimes, columns: &["taken_a", "taken_b"], keyed: false },
    Input { table: TableId::CasualtyTotals, columns: &["partial"], keyed: false },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &CASUALTY_BREAKDOWN,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(CasualtyBreakdownFold::new(facts), facts, &INPUTS),
};

pub const WAR_SEVERAL: &str = "~war:several";
pub const WAR_NONE: &str = "~war:none";
pub const WAR_UNREAD: &str = "~unread";
const STATUS_OWNER: &str = "~status";
const STATUS_NAME: &str = "Casualties status";
pub const READ_IN_PART: &str = "The game's war casualty list was read only in part";
pub const COUNTER_NOT_RECORDED: &str = "A war relation's casualties were not recorded at this hour";
pub const ENDED_NOT_RECORDED: &str = "An ended war relation's final casualties were not recorded";
pub const TOO_LARGE: &str = "These casualties pass the largest figure the breakdown holds";
const UNNAMED_ENEMY: &str = "Country not named at this hour";
const NO_WAR_LABEL: &str = "The war's name was not recorded at this hour";
const NO_NAME: &str = "The recording holds no name for this part.";
pub const CHOOSE: &str = "Choose a country to see the casualties it took.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum WarBucket {
    War(WarId),
    Several,
    None,
    Unread,
}

impl WarBucket {
    fn from_attribution(attr: Attribution<WarId>) -> Self {
        match attr {
            Attribution::One(war) => Self::War(war),
            Attribution::Ambiguous => Self::Several,
            Attribution::None => Self::None,
        }
    }

    fn key(&self) -> String {
        match self {
            Self::War(id) => id.text(),
            Self::Several => WAR_SEVERAL.to_owned(),
            Self::None => WAR_NONE.to_owned(),
            Self::Unread => WAR_UNREAD.to_owned(),
        }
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
    last_hour: i32,
    attribution: Attribution<WarId>,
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
            WarBucket::War(war) => {
                w.u8(0);
                war.put(w);
            }
            WarBucket::Several => w.u8(1),
            WarBucket::None => w.u8(2),
            WarBucket::Unread => w.u8(3),
        }
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(match r.u8()? {
            0 => WarBucket::War(WarId::take(r)?),
            1 => WarBucket::Several,
            2 => WarBucket::None,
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

fn put_life(state: &LifeState, w: &mut Writer) {
    w.bool(state.living);
    w.opt(&state.taken_a, |w, &taken| w.i64(taken));
    w.opt(&state.taken_b, |w, &taken| w.i64(taken));
    w.i64(i64::from(state.last_hour));
    match state.attribution {
        Attribution::One(war) => {
            w.u8(0);
            war.put(w);
        }
        Attribution::Ambiguous => w.u8(1),
        Attribution::None => w.u8(2),
    }
    w.bool(state.unwitnessed_now);
}

fn life_of(r: &mut Reader<'_>) -> Result<LifeState, CodecError> {
    let living = r.bool()?;
    let taken_a = r.opt(|r| r.i64())?;
    let taken_b = r.opt(|r| r.i64())?;
    let last_hour = hour_of(r)?;
    let attribution = match r.u8()? {
        0 => Attribution::One(WarId::take(r)?),
        1 => Attribution::Ambiguous,
        2 => Attribution::None,
        tag => return Err(CodecError::BadTag(tag)),
    };
    Ok(LifeState { living, taken_a, taken_b, last_hour, attribution, unwitnessed_now: r.bool()? })
}

const FIELDS_PART: u8 = handover::OWN;
const LIVES_PART: u8 = handover::OWN + 1;
const WATCH_PART: u8 = handover::OWN + 2;
const BOOK_PART: u8 = handover::OWN + 4;
const PARTIAL_PART: u8 = handover::OWN + 9;
const STATE: u8 = 1;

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
        WAR_SEVERAL => known_text("Multiple wars"),
        WAR_NONE => known_text("Ungrouped casualties"),
        WAR_UNREAD => known_text("Unread war relations"),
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
                Cell::Text(text) => text,
                _ => TextValue::NotRecorded(reason(UNNAMED_ENEMY)),
            };
            Some([Cell::Text(name), paint, art])
        }
        [NameKey::Code(UNNAMED)] => Some([Cell::Text(TextValue::NotRecorded(reason(UNNAMED_ENEMY))), Cell::Empty, Cell::Empty]),
        _ => None,
    }
}

pub fn named(facts: &Facts, row: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let name = match row.split('/').collect::<Vec<&str>>().as_slice() {
        [STATUS_OWNER] => known_text(STATUS_NAME),
        [_, war] => war_name(war),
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
    life_cols: [usize; 2],
    partial_col: usize,
    lives: Kept<u128, LifeState>,
    lives_hour: Option<i32>,
    partial_ids: Kept<Identity, ()>,
    dark: bool,
    totals_refusal: Option<String>,
    truncated: Option<String>,
    emitted: BTreeSet<RowId>,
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
            life_cols: [fold::column(TableId::CasualtyLifetimes, "taken_a"), fold::column(TableId::CasualtyLifetimes, "taken_b")],
            partial_col: fold::column(TableId::CasualtyTotals, "partial"),
            lives: Kept::new(),
            lives_hour: None,
            partial_ids: Kept::new(),
            dark: false,
            totals_refusal: None,
            truncated: None,
            emitted: BTreeSet::new(),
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
        })
    }

    fn reset_stretch(&mut self) {
        self.book.close_open();
        self.watch.gap();
        self.totals_refusal = None;
        self.truncated = None;
        self.seen = u64::MAX;
    }

    fn refuse(&mut self, why: String) {
        self.dark = true;
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.emitted.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why.as_str())));
        self.refused = Some(why);
    }

    fn update_totals(&mut self, at: &Hour<'_>, reload: bool) -> bool {
        let totals = at.input(TOTALS_INPUT);
        if !totals.complete() {
            let why = totals.refusal(TableId::CasualtyTotals);
            let changed = self.totals_refusal.as_deref() != Some(why.as_str());
            self.totals_refusal = Some(why);
            return changed;
        }
        let mut changed = self.totals_refusal.take().is_some();
        let whole = reload || totals.whole || totals.moved || changed;
        if !whole && totals.quiet() {
            return changed;
        }
        let listed = if whole { totals.rows() } else { totals.touched() };
        for (slot, key) in listed {
            if totals.number(self.partial_col, slot).is_some_and(|p| p != 0) {
                changed |= self.partial_ids.insert(total_identity(key), ()).is_none();
            }
        }
        changed
    }

    fn attributions(&mut self, at: &Hour<'_>) -> HashMap<u128, Attribution<WarId>> {
        let Ok(seen) = self.watch.hour(at) else {
            return HashMap::new();
        };
        let mut by_key: HashMap<u128, Vec<WarId>> = HashMap::new();
        for war in &seen.wars {
            for &g in &war.groups {
                for &(s1, i1, s2, i2, start) in &seen.groups[g].relations {
                    let key = Lifetime::canonical((s1, i1), (s2, i2), start).key();
                    by_key.entry(key).or_default().push(war.id);
                }
            }
        }
        by_key.into_iter().map(|(key, wars)| (key, Attribution::from_wars(wars))).collect()
    }

    fn update_lives(&mut self, at: &Hour<'_>, attributions: &HashMap<u128, Attribution<WarId>>, is_truncated: bool, reload: bool) -> bool {
        let input = at.input(LIFETIMES_INPUT);
        let mut changed = reload;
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
                    let attr = attributions.get(&key).copied().unwrap_or(Attribution::None);
                    let next = LifeState { living: true, taken_a, taken_b, last_hour: at.hour, attribution: attr, unwitnessed_now: false };
                    if state == next {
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
                if self.lives.get(&key) != Some(&kept) {
                    self.lives.insert(key, kept);
                }
            }
            for (key, (taken_a, taken_b)) in present {
                if self.lives.get(&key).is_none_or(|state| !state.living) {
                    let attr = attributions.get(&key).copied().unwrap_or(Attribution::None);
                    self.lives.insert(key, LifeState { living: true, taken_a, taken_b, last_hour: at.hour, attribution: attr, unwitnessed_now: false }.kept());
                    changed = true;
                }
            }
        } else {
            for (key, state) in living {
                let attr = attributions.get(&key).copied().unwrap_or(Attribution::None);
                if state.attribution != attr || state.unwitnessed_now {
                    self.lives.insert(key, LifeState { attribution: attr, unwitnessed_now: false, last_hour: at.hour, ..state }.kept());
                    changed = true;
                }
            }
        }
        self.lives_hour = Some(at.hour);
        if !is_truncated {
            self.dark = false;
        }
        changed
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

        let mut by_owner: HashMap<Identity, Vec<(u128, Identity, bool, LifeState)>> = HashMap::new();
        for (&key, &state) in self.lives.iter() {
            let life = Lifetime::of(key);
            if self.book.get(life.a).is_some() {
                by_owner.entry(life.a).or_default().push((key, life.b, true, state));
            }
            if self.book.get(life.b).is_some() {
                by_owner.entry(life.b).or_default().push((key, life.a, false, state));
            }
        }
        for &id in self.partial_ids.keys() {
            if self.book.get(id).is_some() {
                by_owner.entry(id).or_default();
            }
        }

        let mut owners: Vec<Identity> = by_owner.keys().copied().collect();
        owners.sort_unstable();

        for owner_id in owners {
            let Some(owner_rec) = self.book.get(owner_id).cloned() else { continue };
            let (Some(owner_key), Some(owner_cells)) = (self.book.row_key(owner_id, held), self.book.cells(owner_id, held, &self.identities, hour)) else {
                continue;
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
            for &(_, enemy_id, is_a, state) in &by_owner[&owner_id] {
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
                let bucket = WarBucket::from_attribution(state.attribution);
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

            if wars.is_empty() && totals_issue.is_none() && self.truncated.is_none() {
                continue;
            }

            let mut whole_sum: Result<i128, String> = Ok(0);
            for (bucket, enemies) in &wars {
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
                        Cell::Text(t) => t,
                        _ => TextValue::NotRecorded(reason(UNNAMED_ENEMY)),
                    };
                    let (enemy_paint, enemy_art) = (paint_cell.paint(), art_cell.art().cloned());
                    let comp = ended_last.map(|h| known_text(&format!("Last fought {}", format_day(h))));
                    let rid = RowId::Enemy(owner_rec.slot, owner_rec.ordinal, *bucket, enemy_row_id);
                    next.insert(rid);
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
                    WarBucket::War(_) | WarBucket::Unread => None,
                    WarBucket::Several => Some(known_text(SEVERAL_WARS)),
                    WarBucket::None => Some(known_text(NO_WAR)),
                };
                let war_name = war_name(&war_key);
                let rid = RowId::War(owner_rec.slot, owner_rec.ordinal, *bucket);
                next.insert(rid);
                let cells = parts_cells(&owner_str, Some(&war_key), None, war_name, None, None, war_val, war_comp, None);
                self.shown.set(rid, parts_key(&owner_str, Some(&war_key), None), cells);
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

        for &gone in self.emitted.difference(&next) {
            self.shown.remove(gone);
        }
        self.emitted = next;
        self.keyed.retain(|row| keyed_rows.contains(&RowKey::new(row)));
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
                self.watch.gap();
                self.refuse(format!("War casualties were not recorded at this hour: {refusal}"));
                return;
            }
        };
        if let Some(why) = holding.refused() {
            self.watch.gap();
            self.refuse(why.to_owned());
            return;
        }
        let reload = lifetimes.whole || lifetimes.moved || recovering;
        let truncated_changed = self.truncated != truncated_now;
        self.truncated = truncated_now;
        let attributions = self.attributions(at);
        let mut changed = !book_dirty.is_empty() || truncated_changed || recovering;
        let is_truncated = self.truncated.is_some();
        changed |= self.update_lives(at, &attributions, is_truncated, reload);
        changed |= self.update_totals(at, reload);
        changed |= held.whole() || held.renamed() || holding.version() != self.seen;
        self.seen = holding.version();
        if recovering {
            self.shown.refuse(None);
            self.refused = None;
        }
        if changed {
            self.rebuild(held, at.hour);
            self.shown.populate(Population { refused: holding.unresolved().map(|why| reason(&why)), unplaced: 0, breakdown: None });
        }
    }

    fn gap(&mut self, why: &str) {
        self.reset_stretch();
        self.refused = None;
        self.refuse(why.to_owned());
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.lives.settle();
        self.watch.settle();
        self.book.settle();
        self.partial_ids.settle();
        self.keyed.settle();
        self.shown.take(out)
    }


    fn settle(&mut self) -> bool {

        self.lives.settle();
        self.watch.settle();
        self.book.settle();
        self.partial_ids.settle();
        self.keyed.settle();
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

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(FIELDS_PART, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out)
            && self.lives.export(LIVES_PART, out, put_life)
            && self.watch.export(WATCH_PART, out)
            && self.book.export(BOOK_PART, out)
            && self.partial_ids.export(PARTIAL_PART, out, |_, _| {})
            && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let mut parts = vec![handover::SHOWN, FIELDS_PART, LIVES_PART, PARTIAL_PART, handover::KEYS];
        parts.extend(Watch::parts(WATCH_PART));
        parts.extend(IdentityBook::parts(BOOK_PART));
        handover::claimed(records, &parts)?;
        let (refused, lives_hour, dark) = one_record(records, FIELDS_PART, "casualty breakdown's fields", |r| {
            let held = (why_of(r)?, r.opt(hour_of)?);
            match r.u8()? {
                STATE => Ok((held.0, held.1, r.bool()?)),
                tag => Err(CodecError::BadTag(tag)),
            }
        })
        .map_err(|why| format!("{why}: the earlier session kept its casualties in an older form that did not carry them across a load"))?;
        self.refused = refused;
        self.lives_hour = lives_hour;
        self.dark = dark;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.lives.import(LIVES_PART, records, life_of)?;
        self.watch.import(WATCH_PART, records)?;
        self.book.import(BOOK_PART, records)?;
        self.partial_ids.import(PARTIAL_PART, records, |_| Ok(()))?;
        self.keyed.import(records)?;
        self.emitted = self.shown.ids().collect();
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(FIELDS_PART, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let lives = self.lives.changed(LIVES_PART, out, put_life);
        let watch = self.watch.changed(WATCH_PART, out);
        let book = self.book.changed(BOOK_PART, out);
        let partial = self.partial_ids.changed(PARTIAL_PART, out, |_, _| {});
        let keyed = self.keyed.changed(out);
        scalars && shown && lives && watch && book && partial && keyed
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}

pub const FORM: OptionSpec = OptionSpec {
    name: "form",
    label: "Layout",
    kind: OptionKind::Choice { choices: &[("ring", "Ring"), ("parts", "Parts"), ("mosaic", "Mosaic")], default: "ring" },
};

pub const NAMES_IN_RING: OptionSpec = OptionSpec {
    name: "namesInRing",
    label: "Names In Ring",
    kind: OptionKind::Toggle { default: true },
};

const VIEW_OPTIONS: &[OptionSpec] = &[COUNTRY, FORM, NAMES_IN_RING];
const VIEW_READS: &[Read] = &[Read { dataset: &CASUALTY_BREAKDOWN, params: &[] }, Read { dataset: &WAR_LABELS, params: &[] }];

fn cell_text<'t>(t: &'t Table, row: usize, col: usize) -> Option<&'t str> {
    t.cell(row, col).text().and_then(TextValue::text).map(|s| s.as_str())
}

fn i32_cell(cell: &Cell) -> Option<i32> {
    cell.value().and_then(Value::measured).and_then(|f| i32::try_from(f.trunc()).ok())
}

fn read_war_labels(beside: &Beside<'_>) -> Result<HashMap<String, TextValue>, String> {
    let state = match beside.of(&WAR_LABELS) {
        Some(Side::Read(state)) => state,
        Some(Side::Without(why)) => return Err(why.to_string()),
        None => return Err(NO_WAR_LABEL.to_owned()),
    };
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let t = &state.table;
    let (Some(kind_col), Some(war_col), Some(label_col)) = (t.column(KIND.key), t.column(WAR.key), t.column(LABEL.key)) else {
        return Ok(HashMap::new());
    };
    let mut out = HashMap::new();
    for row in 0..t.len() {
        if cell_text(t, row, kind_col) != Some(WAR_ROW) {
            continue;
        }
        let Some(id) = cell_text(t, row, war_col) else { continue };
        if let Some(label) = t.cell(row, label_col).text() {
            out.insert(id.to_owned(), label.clone());
        }
    }
    Ok(out)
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

pub(crate) const NO_CASUALTIES: &str = "No war casualties by this date.";

fn project_breakdown(options: &Options, state: &State, _: &views::Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let tag = options.country(COUNTRY.name).ok_or(CHOOSE)?;
    let t = &state.table;
    let col = |key: &str| t.column(key).ok_or_else(|| format!("wars.casualty-breakdown holds no {key} column"));
    let (owner_col, part_col, parent_col, name_col, value_col, comp_col) = (col(OWNER.key)?, col(PART.key)?, col(PARENT.key)?, col(NAME.key)?, col(VALUE)?, col(COMPOSITION.key)?);
    let (paint_col, art_col, last_col) = (t.column(PAINT.key), t.column(ART.key), t.column(LAST_HOUR.key));

    let form = match options.choice(FORM.name) {
        "parts" => Form::Parts,
        "mosaic" => Form::Mosaic,
        _ => Form::Ring,
    };
    let names_in_ring = options.toggle(NAMES_IN_RING.name);

    let Some((owner_key, whole_row)) = resolve_owner(t, owner_col, part_col, last_col, tag)? else {
        if let Some(status_row) = (0..t.len()).find(|&r| cell_text(t, r, owner_col) == Some(STATUS_OWNER) && cell_text(t, r, part_col).is_none()) {
            let whole = t.cell(status_row, value_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(COUNTER_NOT_RECORDED)));
            let mut b = BreakdownBuilder::new(hour, form, "Lost", Format::Integer);
            b.unit("Casualties").names_in_ring(names_in_ring).whole(whole);
            if let Some(note) = cell_text(t, status_row, comp_col) {
                b.unsplit(note);
            }
            return b.build().map_err(|e| e.to_string());
        }
        let mut b = BreakdownBuilder::new(hour, form, "Lost", Format::Integer);
        b.unit("Casualties").names_in_ring(names_in_ring).empty(NO_CASUALTIES);
        return b.build().map_err(|e| e.to_string());
    };

    let war_labels = read_war_labels(beside);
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
                let name = t.cell(row, name_col).text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason(UNNAMED_ENEMY)));
                let paint = paint_col.and_then(|c| t.cell(row, c).paint());
                let art = art_col.and_then(|c| t.cell(row, c).art().cloned());
                let value = t.cell(row, value_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(COUNTER_NOT_RECORDED)));
                let note = cell_text(t, row, comp_col).map(str::to_owned);
                let last_hour = last_col.and_then(|c| i32_cell(t.cell(row, c)));
                children_by_war.entry(parent_key.to_owned()).or_default().push(ChildEntry { key: part_key.to_owned(), name, paint, art, value, note, last_hour });
            }
        }
    }

    let mut parts: Vec<WarPart> = Vec::with_capacity(war_rows.len());
    for (war_key, row) in war_rows {
        let neutral = war_key.starts_with('~');
        let name = if neutral {
            t.cell(row, name_col).text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason(NO_NAME)))
        } else {
            match &war_labels {
                Ok(map) => map.get(&war_key).cloned().unwrap_or_else(|| TextValue::NotRecorded(reason(NO_WAR_LABEL))),
                Err(why) => TextValue::NotRecorded(reason(why)),
            }
        };
        let value = t.cell(row, value_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(COUNTER_NOT_RECORDED)));
        let note = cell_text(t, row, comp_col).map(str::to_owned);
        let mut children = children_by_war.remove(&war_key).unwrap_or_default();
        children.sort_by(|a, b| sort_key(&a.value).cmp(&sort_key(&b.value)).then_with(|| a.key.cmp(&b.key)));
        parts.push(WarPart { key: war_key, neutral, name, value, note, children });
    }

    parts.sort_by(|a, b| a.neutral.cmp(&b.neutral).then_with(|| sort_key(&a.value).cmp(&sort_key(&b.value))).then_with(|| a.key.cmp(&b.key)));

    let mut b = BreakdownBuilder::new(hour, form, "Lost", Format::Integer);
    b.unit("Casualties").names_in_ring(names_in_ring).whole(whole);
    if let Some(why) = unsplit.as_deref() {
        b.unsplit(why);
    }
    let mut colour_index = 0usize;
    for war in parts {
        let tint = if war.neutral {
            Tint::Neutral
        } else {
            let tint = u8::try_from(colour_index).map_or(Tint::Neutral, Tint::Of);
            colour_index += 1;
            tint
        };
        let war_who = Who::unpainted(war.name);
        let row = b.part(&war.key, war_who, war.value);
        if let Some(note) = war.note.as_deref() {
            row.note(note);
        }
        let base_labels: Vec<String> = war.children.iter().map(|c| c.name.text().map_or_else(|| c.key.clone(), |t| t.as_str().to_owned())).collect();
        let dates: Vec<Option<String>> = war.children.iter().map(|c| c.last_hour.map(format_day)).collect();
        let entries: Vec<LabelEntry<'_>> = war
            .children
            .iter()
            .enumerate()
            .map(|(i, c)| LabelEntry { label: base_labels[i].as_str(), departed_date: dates[i].as_deref(), fallback_suffix: c.key.as_str() })
            .collect();
        let labels = disambiguate_labels(&entries);
        for (child, label) in war.children.into_iter().zip(labels) {
            let name = with_label(&child.name, label);
            let who = match child.paint {
                Some(Paint::Role(_)) | None => Who::unpainted(name),
                Some(paint) => Who::new(name, paint),
            };
            let who = match child.art {
                Some(art) => who.art(art),
                None => who,
            };
            let crow = b.child(&war.key, &child.key, who, tint, child.value);
            if let Some(note) = child.note.as_deref() {
                crow.note(note);
            }
        }
    }
    b.build().map_err(|e| e.to_string())
}

pub static DEFAULT: View = View {
    kind: "casualties-breakdown",
    view: "default",
    title: "Casualties Breakdown",
    group: "Army",
    label: "Ring",
    family: Family::Breakdown,
    reads: VIEW_READS,
    options: VIEW_OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Breakdown(project_breakdown),
};
