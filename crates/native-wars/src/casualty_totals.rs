use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept, Scalars};
use dataset::rows::{Population, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, Identities, NAME, PAINT, Shape, Shown, State, TAG};

use crate::casualty_lives::BranchLives;
use game_model::casualties::Identity;
use replay_data::rows::TableId;
use widget_data::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Format, Text, TextValue, Value};

const UNKNOWN_TAG: u32 = u32::MAX;
const NO_SLOT: u32 = u32::MAX;
const NO_TAG: &str = "The recording holds no tag for this country";

pub const TAKEN: ColumnSpec = ColumnSpec::new(
    "taken",
    CellKind::Value,
    "Personnel casualties the country took from attackers the game recorded, land, naval and air, summed over every war relation it has been in since the branch began, across loads, an ended one at its last recorded count",
)
.label("Casualties Taken")
.unit("Casualties");

pub const DEALT: ColumnSpec = ColumnSpec::new(
    "dealt",
    CellKind::Value,
    "Personnel casualties the country inflicted on its enemies, land, naval and air, summed over every war relation it has been in since the branch began, across loads, an ended one at its last recorded count",
)
.label("Casualties Dealt")
.unit("Casualties");

pub const UNKNOWN: ColumnSpec = ColumnSpec::new("unknown", CellKind::Value, "Personnel casualties the country took with no recorded attacker").label("Casualties From Unknown Attackers").unit("Casualties");


pub const LAST_HOUR: ColumnSpec = ColumnSpec::new(
    "last-hour",
    CellKind::Value,
    "The last game hour this country identity held a slot; empty while it still holds a slot at the hour",
)
.label("Last Active Hour");

pub static CASUALTY_TOTALS: Descriptor = Descriptor {
    name: "wars.casualty-totals",
    version: 3,
    title: "Casualties by country",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot while holding a slot at the hour, or TAG#slot@last for a departed identity last witnessed at hour last); one row for every witnessed country identity holding a casualty total",
    columns: &[NAME, PAINT, ART, TAG, TAKEN, DEALT, UNKNOWN, LAST_HOUR],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused while who holds each tag, CasualtyLifetimes or CasualtyTotals is not complete; dealt and taken sum every war relation the branch has seen, so a war that ended before a load stays counted after it; a total the recording could not sum is not recorded; a country part of whose war history fell in a recording gap, or one of whose relations was live when the recording went dark and was not seen again, shows its totals as at-least lower bounds; casualties from unknown attackers are counted again by each session and added to the count so far, an at-least lower bound once hours the recording did not read lie between, or not recorded where either side is; a held country with no war relation took, dealt and took from unknown attackers zero, as the game counts casualties only on war relations, or at least zero once the branch has missed hours in a gap; a departed identity keeps its totals under its last witnessed tag, identity and hour; a total whose identity the branch never saw holding a slot is not shown, because no tag names it",
};

pub const FIELDS: [&str; 4] = ["dealt", "taken", "unknown", "partial"];

pub static DATASET: Dataset = Dataset {
    descriptor: &CASUALTY_TOTALS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::CasualtyLifetimes, columns: &["taken_a", "taken_b"], keyed: false },
        Input { table: TableId::CasualtyTotals, columns: &FIELDS, keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(CasualtyTotals::new(facts), facts, DATASET.inputs),
};

pub const NO_WAR_SINCE_GAP: &str = "This country was in no war the recording read, but the recording missed hours in which it may have fought";
pub const PARTIAL: &str = "Part of this country's war history fell in a recording gap, so its casualties may be higher than shown";
pub const NOT_SUMMED: &str = "The recording could not sum this country's casualties at this hour";
pub const UNKNOWN_NOT_RECORDED: &str = "Casualties from unknown attackers could not be told apart from the war relations' counters at this hour";
pub const UNKNOWN_UNREAD: &str = "Casualties from unknown attackers in hours the recording did not read are not counted";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Witnessed {
    pub slot: u32,
    pub ordinal: u32,
    pub tag: Arc<str>,
    pub last_hour: i32,
    pub live: bool,
}

impl Witnessed {
    pub fn row_id(&self) -> u64 {
        (u64::from(self.slot) << 32) | u64::from(self.ordinal)
    }

    pub fn entity_id(&self) -> u64 {
        (u64::from(self.ordinal) << 32) | u64::from(self.slot)
    }
}

pub struct IdentityBook {
    tag_col: usize,
    name_col: usize,
    tags: Kept<u32, Arc<str>>,
    records: Kept<Identity, Witnessed>,
    next_ordinal: Kept<u32, u32>,
    open_rows: Kept<u128, (Identity, Arc<str>)>,
    live_tags: HashMap<Identity, BTreeMap<Arc<str>, u32>>,
    live_on_slot: HashMap<u32, u32>,
    last_complete_hour: Option<i32>,
    told: Scalars,
}

pub fn number_of(r: &mut Reader<'_>) -> Result<u32, CodecError> {
    u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)
}

pub fn hour_of(r: &mut Reader<'_>) -> Result<i32, CodecError> {
    i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
}

pub fn one_record<T>(records: &[(u128, Vec<u8>)], part: u8, what: &str, take: impl FnOnce(&mut Reader<'_>) -> Result<T, CodecError>) -> Result<T, String> {
    let mut found = handover::of(records, part);
    let (Some((0, bytes)), None) = (found.next(), found.next()) else {
        return Err(format!("the handed-over {what} are not one record"));
    };
    handover::read(what, bytes, take)
}

pub fn put_why(why: &Option<widget_data::missing::Missing>, w: &mut Writer) {
    dataset::put_missing(w, why.as_ref());
}

pub fn why_of(r: &mut Reader<'_>) -> Result<Option<widget_data::missing::Missing>, CodecError> {
    dataset::take_missing(r)
}

fn put_tag(tag: &Arc<str>, w: &mut Writer) {
    w.str(tag);
}

fn tag_of(r: &mut Reader<'_>) -> Result<Arc<str>, CodecError> {
    r.str()
}

fn put_witnessed(record: &Witnessed, w: &mut Writer) {
    w.u64(u64::from(record.slot));
    w.u64(u64::from(record.ordinal));
    w.str(&record.tag);
    w.i64(i64::from(record.last_hour));
    w.bool(record.live);
}

fn witnessed_of(r: &mut Reader<'_>) -> Result<Witnessed, CodecError> {
    Ok(Witnessed { slot: number_of(r)?, ordinal: number_of(r)?, tag: r.str()?, last_hour: hour_of(r)?, live: r.bool()? })
}

fn put_ordinal(next: &u32, w: &mut Writer) {
    w.u64(u64::from(*next));
}

fn put_open_row(row: &(Identity, Arc<str>), w: &mut Writer) {
    let ((slot, id), tag) = row;
    w.u64(u64::from(*slot));
    w.u64(u64::from(*id));
    w.str(tag);
}

fn open_row_of(r: &mut Reader<'_>) -> Result<(Identity, Arc<str>), CodecError> {
    Ok(((number_of(r)?, number_of(r)?), r.str()?))
}

impl Default for IdentityBook {
    fn default() -> Self {
        Self::new()
    }
}

pub(crate) fn own_spellings<'a>(holders: &In<'a>, tag_col: usize, rows: &[(u32, u128)]) -> BTreeMap<u32, &'a [u8]> {
    let mut sorted: Vec<(u32, u128)> = rows.to_vec();
    sorted.sort_unstable_by_key(|&(_, key)| key);
    let mut spelled = BTreeMap::new();
    for (row_slot, key) in sorted {
        if let Some(text) = holders.text(tag_col, row_slot).filter(|text| !text.is_empty()) {
            spelled.entry((key >> 96) as u32).or_insert(text);
        }
    }
    spelled
}

impl IdentityBook {
    pub fn new() -> Self {
        Self {
            tag_col: fold::column(TableId::TagHolders, "tag"),
            name_col: fold::column(TableId::TagNames, "tag"),
            tags: Kept::new(),
            records: Kept::new(),
            next_ordinal: Kept::new(),
            open_rows: Kept::new(),
            live_tags: HashMap::new(),
            live_on_slot: HashMap::new(),
            last_complete_hour: None,
            told: Scalars::default(),
        }
    }

    pub fn parts(first: u8) -> [u8; 5] {
        [first, first + 1, first + 2, first + 3, first + 4]
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.opt(&self.last_complete_hour, |w, &hour| w.i64(i64::from(hour))))
    }

    pub fn settle(&mut self) {
        self.tags.settle();
        self.records.settle();
        self.next_ordinal.settle();
        self.open_rows.settle();
    }

    pub fn export(&self, first: u8, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        let [fields, tags, records, ordinals, open] = Self::parts(first);
        out(handover::key(fields, 0), self.scalars().as_slice());
        self.tags.export(tags, out, put_tag)
            && self.records.export(records, out, put_witnessed)
            && self.next_ordinal.export(ordinals, out, put_ordinal)
            && self.open_rows.export(open, out, put_open_row)
    }

    pub fn import(&mut self, first: u8, handed: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let [fields, tags, records, ordinals, open] = Self::parts(first);
        self.last_complete_hour = one_record(handed, fields, "identity book's fields", |r| r.opt(hour_of))?;
        self.told.import();
        self.tags.import(tags, handed, tag_of)?;
        self.records.import(records, handed, witnessed_of)?;
        self.next_ordinal.import(ordinals, handed, number_of)?;
        self.open_rows.import(open, handed, open_row_of)?;
        self.live_tags.clear();
        for (_, (id, tag)) in self.open_rows.iter() {
            *self.live_tags.entry(*id).or_default().entry(Arc::clone(tag)).or_default() += 1;
        }
        self.live_on_slot.clear();
        for (_, record) in self.records.iter().filter(|(_, record)| record.live) {
            *self.live_on_slot.entry(record.slot).or_default() += 1;
        }
        Ok(())
    }

    pub fn changed(&mut self, first: u8, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let [fields, tags, records, ordinals, open] = Self::parts(first);
        let scalars = self.told.changed(handover::key(fields, 0), self.scalars(), out);
        let tags = self.tags.changed(tags, out, put_tag);
        let records = self.records.changed(records, out, put_witnessed);
        let ordinals = self.next_ordinal.changed(ordinals, out, put_ordinal);
        let open = self.open_rows.changed(open, out, put_open_row);
        scalars && tags && records && ordinals && open
    }

    fn resolve_tag(&mut self, number: u32, own: Option<&[u8]>, names: &In<'_>) -> Arc<str> {
        let spelled = own.filter(|t| !t.is_empty()).or_else(|| names.find(u128::from(number)).and_then(|s| names.text(self.name_col, s))).filter(|t| !t.is_empty());
        let Some(bytes) = spelled else {
            return self.tags.get(&number).map_or_else(|| Arc::from(format!("tag {number}")), Arc::clone);
        };
        let text: Arc<str> = Arc::from(String::from_utf8_lossy(bytes).as_ref());
        if self.tags.get(&number) != Some(&text) {
            self.tags.insert(number, Arc::clone(&text));
        }
        text
    }

    fn assign(&mut self, id: Identity, tag: Arc<str>, hour: i32) {
        if let Some(record) = self.records.get_mut(&id) {
            record.tag = tag;
            record.last_hour = hour;
            if !record.live {
                record.live = true;
                *self.live_on_slot.entry(record.slot).or_default() += 1;
            }
            return;
        }
        let next = self.next_ordinal.get_or_insert_with(id.0, || 0);
        let ordinal = *next;
        *next += 1;
        *self.live_on_slot.entry(id.0).or_default() += 1;
        self.records.insert(id, Witnessed { slot: id.0, ordinal, tag, last_hour: hour, live: true });
    }

    fn open_row(&mut self, key: u128, id: Identity, tag: Arc<str>, hour: i32, dirty: &mut BTreeSet<Identity>) {
        self.open_rows.insert(key, (id, Arc::clone(&tag)));
        let tags = self.live_tags.entry(id).or_default();
        *tags.entry(Arc::clone(&tag)).or_default() += 1;
        let was_live = self.records.get(&id).is_some_and(|r| r.live && r.tag == tag);
        self.assign(id, tag, hour);
        if !was_live {
            dirty.insert(id);
        }
    }

    fn close_row(&mut self, key: u128, close_hour: i32, dirty: &mut BTreeSet<Identity>) {
        let Some((id, tag)) = self.open_rows.remove(&key) else { return };
        let empty = if let Some(tags) = self.live_tags.get_mut(&id) {
            if let Some(count) = tags.get_mut(&tag) {
                *count -= 1;
                if *count == 0 {
                    tags.remove(&tag);
                }
            }
            tags.is_empty()
        } else {
            true
        };
        if empty {
            self.live_tags.remove(&id);
            if self.records.get(&id).is_some_and(|record| record.live)
                && let Some(record) = self.records.get_mut(&id)
            {
                record.live = false;
                record.last_hour = close_hour;
                if let Some(count) = self.live_on_slot.get_mut(&record.slot) {
                    *count = count.saturating_sub(1);
                    if *count == 0 {
                        self.live_on_slot.remove(&record.slot);
                    }
                }
                dirty.insert(id);
            }
        } else if let Some(next_tag) = self.live_tags.get(&id).and_then(|tags| tags.keys().next().cloned())
            && self.records.get(&id).is_some_and(|record| record.tag != next_tag)
            && let Some(record) = self.records.get_mut(&id)
        {
            record.tag = next_tag;
            dirty.insert(id);
        }
    }

    pub fn close_open(&mut self) -> BTreeSet<Identity> {
        let mut dirty = BTreeSet::new();
        let Some(close_hour) = self.last_complete_hour.take() else { return dirty };
        let keys: Vec<u128> = self.open_rows.keys().copied().collect();
        for key in keys {
            self.close_row(key, close_hour, &mut dirty);
        }
        dirty
    }

    pub fn update(&mut self, holders: &In<'_>, names: &In<'_>, hour: i32) -> BTreeSet<Identity> {
        if !holders.complete() {
            return self.close_open();
        }
        let mut dirty = BTreeSet::new();
        if holders.quiet() && self.last_complete_hour.is_some() {
            self.last_complete_hour = Some(hour);
            return dirty;
        }
        let close_hour = self.last_complete_hour.unwrap_or_else(|| hour.saturating_sub(1));
        if holders.whole || holders.moved || self.last_complete_hour.is_none() {
            let mut present: HashMap<u128, (Identity, Arc<str>)> = HashMap::new();
            let rows = holders.rows();
            let spelled = own_spellings(holders, self.tag_col, &rows);
            for (_, key) in rows {
                let (number, slot, id) = ((key >> 96) as u32, (key >> 32) as u32, key as u32);
                if number == UNKNOWN_TAG || slot == NO_SLOT {
                    continue;
                }
                let tag = self.resolve_tag(number, spelled.get(&number).copied(), names);
                present.insert(key, ((slot, id), tag));
            }
            let gone: Vec<u128> = self.open_rows.iter().filter(|(k, v)| present.get(*k) != Some(*v)).map(|(&k, _)| k).collect();
            for key in gone {
                self.close_row(key, close_hour, &mut dirty);
            }
            let added: Vec<(u32, Arc<str>, u32, u128)> = present
                .into_iter()
                .filter(|(k, _)| !self.open_rows.contains_key(k))
                .map(|(k, ((slot, id), tag))| (slot, tag, id, k))
                .collect();
            self.open_in_order(added, hour, &mut dirty);
            self.last_complete_hour = Some(hour);
            return dirty;
        }
        for &(_, key) in holders.deleted() {
            self.close_row(key, close_hour, &mut dirty);
        }
        let mut added: Vec<(u32, Arc<str>, u32, u128)> = Vec::new();
        let touched = holders.touched();
        let spelled = own_spellings(holders, self.tag_col, &touched);
        for (_, key) in touched {
            if self.open_rows.contains_key(&key) {
                continue;
            }
            let (number, slot, id) = ((key >> 96) as u32, (key >> 32) as u32, key as u32);
            if number == UNKNOWN_TAG || slot == NO_SLOT {
                continue;
            }
            let tag = self.resolve_tag(number, spelled.get(&number).copied(), names);
            added.push((slot, tag, id, key));
        }
        self.open_in_order(added, hour, &mut dirty);
        self.last_complete_hour = Some(hour);
        dirty
    }

    fn open_in_order(&mut self, mut added: Vec<(u32, Arc<str>, u32, u128)>, hour: i32, dirty: &mut BTreeSet<Identity>) {
        added.sort_unstable();
        for (slot, tag, id, key) in added {
            self.open_row(key, (slot, id), tag, hour, dirty);
        }
    }

    pub fn get(&self, id: Identity) -> Option<&Witnessed> {
        self.records.get(&id)
    }

    pub fn live_ids(&self) -> impl Iterator<Item = Identity> + '_ {
        self.live_tags.keys().copied()
    }

    pub fn ids(&self) -> impl Iterator<Item = Identity> + '_ {
        self.records.keys().copied()
    }

    pub fn row_key(&self, id: Identity, held: &Holders) -> Option<RowKey> {
        let rec = self.records.get(&id)?;
        if rec.live {
            if self.live_on_slot.get(&rec.slot).copied().unwrap_or(0) <= 1
                && let Some(country) = held.country(rec.slot)
            {
                return Some(country.key.clone());
            }
            return Some(RowKey::new(format!("{}#{}.{}", rec.tag, rec.slot, rec.ordinal)));
        }
        let collision = self
            .records
            .iter()
            .any(|(&other_id, other)| other_id != id && !other.live && other.slot == rec.slot && other.tag == rec.tag && other.last_hour == rec.last_hour);
        if collision {
            Some(RowKey::new(format!("{}#{}@{}.{}", rec.tag, rec.slot, rec.last_hour, rec.ordinal)))
        } else {
            Some(RowKey::new(format!("{}#{}@{}", rec.tag, rec.slot, rec.last_hour)))
        }
    }

    pub fn cells(&self, id: Identity, held: &Holders, identities: &Identities, hour: i32) -> Option<[Cell; 4]> {
        let rec = self.records.get(&id)?;
        if rec.live
            && self.live_on_slot.get(&rec.slot).copied().unwrap_or(0) <= 1
            && let Some(country) = held.country(rec.slot)
        {
            return Some(country.cells.clone());
        }
        let at_hour = if rec.live { hour } else { rec.last_hour };
        let [name, paint, art] = identities.at_slot(&rec.tag, rec.slot, at_hour).cells();
        let display = Text::new(&*rec.tag).map_or_else(|_| TextValue::NotRecorded(reason(NO_TAG)), TextValue::Known);
        Some([name, paint, art, Cell::Text(display)])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Raw {
    pub dealt: Option<i64>,
    pub taken: Option<i64>,
    pub unknown: Option<i64>,
    pub partial: bool,
}

pub fn identity(key: u128) -> Identity {
    ((key >> 32) as u32, key as u32)
}

pub fn casualties(value: Option<i128>, partial: bool, missing: &str) -> Cell {
    Cell::Value(match value {
        None => Value::NotRecorded(reason(missing)),
        Some(v) if partial => Value::partial(Fixed::integer(v), reason(PARTIAL), Bound::AtLeast),
        Some(v) => Value::known(Fixed::integer(v)),
    })
}

#[derive(Default)]
pub struct Totals {
    columns: Option<[usize; 4]>,
    by_id: HashMap<Identity, Raw>,
}

impl Totals {
    fn columns(&mut self) -> [usize; 4] {
        *self.columns.get_or_insert_with(|| FIELDS.map(|f| fold::column(TableId::CasualtyTotals, f)))
    }

    fn read(&mut self, input: &In<'_>, slot: u32) -> Raw {
        let [dealt, taken, unknown, partial] = self.columns();
        Raw {
            dealt: input.number(dealt, slot),
            taken: input.number(taken, slot),
            unknown: input.number(unknown, slot),
            partial: input.number(partial, slot).is_some_and(|p| p != 0),
        }
    }

    pub fn clear(&mut self) {
        self.by_id.clear();
    }

    pub fn update(&mut self, input: &In<'_>, reload: bool) -> BTreeSet<Identity> {
        let mut dirty = BTreeSet::new();
        if reload {
            dirty.extend(self.by_id.keys().copied());
            self.by_id.clear();
            for (slot, key) in input.rows() {
                let raw = self.read(input, slot);
                let id = identity(key);
                self.by_id.insert(id, raw);
                dirty.insert(id);
            }
            return dirty;
        }
        if input.quiet() {
            return dirty;
        }
        for &(_, key) in input.deleted() {
            let id = identity(key);
            if self.by_id.remove(&id).is_some() {
                dirty.insert(id);
            }
        }
        for (slot, key) in input.touched() {
            let raw = self.read(input, slot);
            let id = identity(key);
            if self.by_id.insert(id, raw) != Some(raw) {
                dirty.insert(id);
            }
        }
        dirty
    }

    pub fn get(&self, id: Identity) -> Option<&Raw> {
        self.by_id.get(&id)
    }

    pub fn partial(&self, id: Identity) -> bool {
        self.by_id.get(&id).is_some_and(|raw| raw.partial)
    }

    pub fn identities(&self) -> impl Iterator<Item = Identity> + '_ {
        self.by_id.keys().copied()
    }
}

pub fn table_columns() -> Vec<Column> {
    let mut columns: Vec<Column> = [NAME, PAINT, ART, TAG].iter().map(|c| Column::new(c.key, c.label)).collect();
    columns.extend([TAKEN, DEALT, UNKNOWN, LAST_HOUR].iter().map(|c| Column::new(c.key, c.label).format(Format::Integer)));
    columns
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Unknown {
    before: Option<(Option<i64>, bool)>,
    now: Option<i64>,
    lower: bool,
}

fn put_unknown(unknown: &Unknown, w: &mut Writer) {
    w.opt(&unknown.before, |w, &(value, lower)| {
        w.opt(&value, |w, &value| w.i64(value));
        w.bool(lower);
    });
    w.opt(&unknown.now, |w, &value| w.i64(value));
    w.bool(unknown.lower);
}

fn unknown_of(r: &mut Reader<'_>) -> Result<Unknown, CodecError> {
    Ok(Unknown { before: r.opt(|r| Ok((r.opt(|r| r.i64())?, r.bool()?)))?, now: r.opt(|r| r.i64())?, lower: r.bool()? })
}

fn unknown_cell(unknown: Option<&Unknown>) -> Cell {
    Cell::Value(match unknown {
        Some(Unknown { now: Some(value), lower: true, .. }) => Value::partial(Fixed::integer(i128::from(*value)), reason(UNKNOWN_UNREAD), Bound::AtLeast),
        Some(Unknown { now: Some(value), .. }) => Value::known(Fixed::integer(i128::from(*value))),
        _ => Value::NotRecorded(reason(UNKNOWN_NOT_RECORDED)),
    })
}

pub struct CasualtyTotals {
    shown: Shown<u64>,
    identities: Arc<Identities>,
    book: IdentityBook,
    lives: BranchLives,
    totals: Totals,
    unknown: Kept<Identity, Unknown>,
    emitted: HashMap<Identity, u64>,
    refused: Option<widget_data::missing::Missing>,
    gapped: bool,
    seen: u64,
    told: Scalars,
}

const FIELDS_PART: u8 = handover::OWN;
const BOOK_PART: u8 = handover::OWN + 1;
const LIVES_PART: u8 = handover::OWN + 6;
const UNKNOWN_PART: u8 = handover::OWN + 9;

impl CasualtyTotals {
    pub fn new(facts: &Facts) -> Self {
        Self {
            shown: Shown::new(table_columns()),
            identities: Arc::clone(&facts.identities),
            book: IdentityBook::new(),
            lives: BranchLives::new(),
            totals: Totals::default(),
            unknown: Kept::new(),
            emitted: HashMap::new(),
            refused: None,
            gapped: false,
            seen: u64::MAX,
            told: Scalars::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            put_why(&self.refused, w);
            w.bool(self.gapped);
        })
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.lives.dark();
        if self.refused.as_ref() == Some(why) {
            return;
        }
        self.shown.clear();
        self.emitted.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = Some(why.clone());
    }

    fn carry_unknown(&mut self) {
        let held: Vec<(Identity, Unknown)> = self.unknown.iter().map(|(&id, &unknown)| (id, unknown)).collect();
        for (id, unknown) in held {
            let before = Some((unknown.now, unknown.lower));
            if unknown.before != before {
                self.unknown.insert(id, Unknown { before, ..unknown });
            }
        }
    }

    fn darken_unknown(&mut self) {
        let held: Vec<(Identity, Unknown)> = self.unknown.iter().filter(|(_, unknown)| !unknown.lower).map(|(&id, &unknown)| (id, unknown)).collect();
        for (id, unknown) in held {
            self.unknown.insert(id, Unknown { lower: true, ..unknown });
        }
    }

    fn update_unknown(&mut self, id: Identity) {
        let before = self.unknown.get(&id).and_then(|unknown| unknown.before);
        let raw = self.totals.get(id).copied();
        let (now, lower) = match (before, raw) {
            (None, raw) => (raw.and_then(|raw| raw.unknown), false),
            (Some(held), None) => held,
            (Some((Some(was), lower)), Some(Raw { unknown: Some(now), .. })) => (was.checked_add(now), lower),
            (Some(_), Some(_)) => (None, false),
        };
        let next = Unknown { before, now, lower };
        if self.unknown.get(&id) != Some(&next) && (self.lives.holds(id) || self.unknown.contains_key(&id)) {
            self.unknown.insert(id, next);
        }
    }

    fn row(&mut self, id: Identity, held: &Holders, hour: i32) {
        let found = self.book.get(id).and_then(|rec| match self.lives.sum(id) {
            Some(sum) => Some((rec, Some(sum))),
            None => rec.live.then_some((rec, None)),
        });
        let Some((rec, sum)) = found else {
            if let Some(row_id) = self.emitted.remove(&id) {
                self.shown.remove(row_id);
            }
            return;
        };
        let (Some(key), Some(id_cells)) = (self.book.row_key(id, held), self.book.cells(id, held, &self.identities, hour)) else {
            if let Some(row_id) = self.emitted.remove(&id) {
                self.shown.remove(row_id);
            }
            return;
        };
        let last_hour = if rec.live { Cell::Empty } else { Cell::Value(Value::known(Fixed::integer(i128::from(rec.last_hour)))) };
        let mut cells = Vec::with_capacity(9);
        cells.extend(id_cells);
        match sum {
            Some(sum) => {
                let partial = self.lives.partial(id);
                cells.push(casualties(sum.taken, partial, NOT_SUMMED));
                cells.push(casualties(sum.dealt, partial, NOT_SUMMED));
                cells.push(unknown_cell(self.unknown.get(&id)));
            }
            None => {
                let none = Cell::Value(if self.gapped { Value::partial(Fixed::integer(0), reason(NO_WAR_SINCE_GAP), Bound::AtLeast) } else { Value::known(Fixed::integer(0)) });
                cells.extend([none.clone(), none.clone(), none]);
            }
        }
        cells.push(last_hour);
        let row_id = rec.row_id();
        self.emitted.insert(id, row_id);
        self.shown.set(row_id, key, cells);
    }

    fn settle_kept(&mut self) {
        self.book.settle();
        self.lives.settle();
        self.unknown.settle();
    }
}

impl Fold for CasualtyTotals {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
            self.book.close_open();
            self.carry_unknown();
        }
        let book_dirty = self.book.update(&at.input(0), &at.input(1), at.hour);
        let held = at.holders();
        let holding = held.holding();
        let (lifetimes, input) = (at.input(2), at.input(3));
        let recovering = self.refused.is_some();
        let reload = input.whole || input.moved || recovering;
        let why = holding
            .refused()
            .cloned()
            .or_else(|| (!lifetimes.complete()).then(|| lifetimes.refused("Casualties are")))
            .or_else(|| (!input.complete()).then(|| input.refused("Casualties are")));
        if let Some(why) = why {
            self.refuse(why);
            return;
        }
        let mut dirty = self.totals.update(&input, reload);
        let checked: Vec<Identity> = if reload { self.totals.identities().collect() } else { dirty.iter().copied().collect() };
        dirty.extend(self.lives.flag(&self.totals, checked));
        dirty.extend(self.lives.update(&lifetimes, lifetimes.whole || lifetimes.moved || recovering));
        dirty.extend(book_dirty);
        let all = reload || held.whole() || held.renamed() || holding.version() != self.seen;
        self.seen = holding.version();
        if recovering {
            self.shown.refuse(None);
            self.refused = None;
        }
        if all {
            dirty.extend(self.emitted.keys().copied());
            dirty.extend(self.lives.identities());
            dirty.extend(self.book.live_ids());
        } else if !held.changed().is_empty() {
            let slots = held.changed();
            dirty.extend(self.lives.identities().chain(self.book.live_ids()).filter(|id| slots.contains(&id.0)));
        }
        for id in dirty {
            self.update_unknown(id);
            self.row(id, held, at.hour);
        }
        if all || recovering {
            self.shown.populate(Population { refused: holding.unresolved().map(|why| reason(&why)), unplaced: 0, breakdown: None });
        }
    }

    fn gap(&mut self, why: &str) {
        self.gapped = true;
        self.book.close_open();
        self.totals.clear();
        self.darken_unknown();
        self.seen = u64::MAX;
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
        self.shown.export(handover::SHOWN, out) && self.book.export(BOOK_PART, out) && self.lives.export(LIVES_PART, out) && self.unknown.export(UNKNOWN_PART, out, put_unknown)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let mut parts = vec![handover::SHOWN, FIELDS_PART, UNKNOWN_PART];
        parts.extend(IdentityBook::parts(BOOK_PART));
        parts.extend(BranchLives::parts(LIVES_PART));
        handover::claimed(records, &parts)?;
        (self.refused, self.gapped) = one_record(records, FIELDS_PART, "casualty totals' fields", |r| Ok((why_of(r)?, r.bool()?)))?;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.book.import(BOOK_PART, records)?;
        self.lives.import(LIVES_PART, records)?;
        self.unknown.import(UNKNOWN_PART, records, unknown_of)?;
        let (book, shown) = (&self.book, &self.shown);
        self.emitted = book.ids().filter_map(|id| book.get(id).map(|record| (id, record.row_id()))).filter(|&(_, row)| shown.has(row)).collect();
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(FIELDS_PART, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let book = self.book.changed(BOOK_PART, out);
        let lives = self.lives.changed(LIVES_PART, out);
        let unknown = self.unknown.changed(UNKNOWN_PART, out, put_unknown);
        scalars && shown && book && lives && unknown
    }
}
