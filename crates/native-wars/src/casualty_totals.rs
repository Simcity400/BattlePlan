use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, Identities, NAME, PAINT, Shape, Shown, State, TAG};
use game_model::casualties::Identity;
use replay_data::rows::TableId;
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Bound, Fixed, Format, Text, TextValue, Value};

const UNKNOWN_TAG: u32 = u32::MAX;
const NO_SLOT: u32 = u32::MAX;
const NO_TAG: &str = "The recording holds no tag for this country";

pub const TAKEN: ColumnSpec = ColumnSpec::new(
    "taken",
    CellKind::Value,
    "Personnel casualties the country took from attackers the game recorded, land, naval and air, summed over every war relation it has been in",
)
.label("Casualties taken")
.unit("casualties");

pub const DEALT: ColumnSpec = ColumnSpec::new(
    "dealt",
    CellKind::Value,
    "Personnel casualties the country inflicted on its enemies, land, naval and air, summed over every war relation it has been in",
)
.label("Casualties dealt")
.unit("casualties");

pub const UNKNOWN: ColumnSpec = ColumnSpec::new("unknown", CellKind::Value, "Personnel casualties the country took with no recorded attacker").label("Casualties from unknown attackers").unit("casualties");

pub const TOTAL: ColumnSpec = ColumnSpec::new("total", CellKind::Value, "Casualties dealt and taken together").label("Casualties dealt and taken").unit("casualties");

pub const LAST_HOUR: ColumnSpec = ColumnSpec::new(
    "last-hour",
    CellKind::Value,
    "The last game hour this country identity held a slot; empty while it still holds a slot at the hour",
)
.label("Last active hour");

pub static CASUALTY_TOTALS: Descriptor = Descriptor {
    name: "wars.casualty-totals",
    version: 1,
    title: "Casualties by country",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot while holding a slot at the hour, or TAG#slot@last for a departed identity last witnessed at hour last); one row for every witnessed country identity holding a casualty total",
    columns: &[NAME, PAINT, ART, TAG, TAKEN, DEALT, UNKNOWN, TOTAL, LAST_HOUR],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused while who holds each tag or CasualtyTotals is not complete; a total the recording could not sum is not recorded; a country part of whose war history fell in a recording gap shows its totals as at-least lower bounds; a country with no casualty total (never at war) is absent, never zero; a departed identity keeps its totals under its last witnessed tag, identity and hour; a total whose identity the branch never saw holding a slot is not shown, because no tag names it",
};

pub const FIELDS: [&str; 4] = ["dealt", "taken", "unknown", "partial"];

pub static DATASET: Dataset = Dataset {
    descriptor: &CASUALTY_TOTALS,
    inputs: &[HOLDER_TABLES[0], HOLDER_TABLES[1], Input { table: TableId::CasualtyTotals, columns: &FIELDS, keyed: false }],
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(CasualtyTotals::new(facts), facts, DATASET.inputs),
};

pub const PARTIAL: &str = "Part of this country's war history fell in a recording gap, so its casualties may be higher than shown";
pub const NOT_SUMMED: &str = "The recording could not sum this country's casualties at this hour";
pub const UNKNOWN_NOT_RECORDED: &str = "Casualties from unknown attackers could not be told apart from the war relations' counters at this hour";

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
    tags: HashMap<u32, Arc<str>>,
    records: HashMap<Identity, Witnessed>,
    next_ordinal: HashMap<u32, u32>,
    open_rows: HashMap<u128, (Identity, Arc<str>)>,
    live_tags: HashMap<Identity, BTreeMap<Arc<str>, u32>>,
    live_on_slot: HashMap<u32, u32>,
    last_complete_hour: Option<i32>,
}

impl Default for IdentityBook {
    fn default() -> Self {
        Self::new()
    }
}

impl IdentityBook {
    pub fn new() -> Self {
        Self {
            tag_col: fold::column(TableId::TagHolders, "tag"),
            name_col: fold::column(TableId::TagNames, "tag"),
            tags: HashMap::new(),
            records: HashMap::new(),
            next_ordinal: HashMap::new(),
            open_rows: HashMap::new(),
            live_tags: HashMap::new(),
            live_on_slot: HashMap::new(),
            last_complete_hour: None,
        }
    }

    fn resolve_tag(&mut self, number: u32, own: Option<&[u8]>, names: &In<'_>) -> Arc<str> {
        if let Some(held) = self.tags.get(&number) {
            return Arc::clone(held);
        }
        let bytes = own.filter(|t| !t.is_empty()).or_else(|| names.find(u128::from(number)).and_then(|s| names.text(self.name_col, s))).filter(|t| !t.is_empty());
        let text: Arc<str> = bytes.map_or_else(|| Arc::from(format!("tag {number}")), |t| Arc::from(String::from_utf8_lossy(t).as_ref()));
        self.tags.insert(number, Arc::clone(&text));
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
        let next = self.next_ordinal.entry(id.0).or_default();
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
            if let Some(record) = self.records.get_mut(&id)
                && record.live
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
            && let Some(record) = self.records.get_mut(&id)
            && record.tag != next_tag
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
            for (row_slot, key) in holders.rows() {
                let (number, slot, id) = ((key >> 96) as u32, (key >> 32) as u32, key as u32);
                if number == UNKNOWN_TAG || slot == NO_SLOT {
                    continue;
                }
                let tag = self.resolve_tag(number, holders.text(self.tag_col, row_slot), names);
                present.insert(key, ((slot, id), tag));
            }
            let gone: Vec<u128> = self.open_rows.iter().filter(|(k, v)| present.get(*k) != Some(*v)).map(|(&k, _)| k).collect();
            for key in gone {
                self.close_row(key, close_hour, &mut dirty);
            }
            let mut added: Vec<(u32, Arc<str>, u128, Identity)> = present
                .into_iter()
                .filter(|(k, _)| !self.open_rows.contains_key(k))
                .map(|(k, (id, tag))| (id.0, tag, k, id))
                .collect();
            added.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
            for (_, tag, key, id) in added {
                self.open_row(key, id, tag, hour, &mut dirty);
            }
            self.last_complete_hour = Some(hour);
            return dirty;
        }
        for &(_, key) in holders.deleted() {
            self.close_row(key, close_hour, &mut dirty);
        }
        let mut added: Vec<(u32, Arc<str>, u128, Identity)> = Vec::new();
        for (row_slot, key) in holders.touched() {
            if self.open_rows.contains_key(&key) {
                continue;
            }
            let (number, slot, id) = ((key >> 96) as u32, (key >> 32) as u32, key as u32);
            if number == UNKNOWN_TAG || slot == NO_SLOT {
                continue;
            }
            let tag = self.resolve_tag(number, holders.text(self.tag_col, row_slot), names);
            added.push((slot, tag, key, (slot, id)));
        }
        added.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        for (_, tag, key, id) in added {
            self.open_row(key, id, tag, hour, &mut dirty);
        }
        self.last_complete_hour = Some(hour);
        dirty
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
        let [name, paint, art] = identities.at(&rec.tag, at_hour).cells();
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

pub fn total(raw: &Raw) -> Option<i128> {
    Some(i128::from(raw.dealt?) + i128::from(raw.taken?))
}

pub fn table_columns() -> Vec<Column> {
    let mut columns: Vec<Column> = [NAME, PAINT, ART, TAG].iter().map(|c| Column::new(c.key, c.label)).collect();
    columns.extend([TAKEN, DEALT, UNKNOWN, TOTAL, LAST_HOUR].iter().map(|c| Column::new(c.key, c.label).format(Format::Integer)));
    columns
}

pub struct CasualtyTotals {
    shown: Shown<u64>,
    identities: Arc<Identities>,
    book: IdentityBook,
    totals: Totals,
    emitted: HashMap<Identity, u64>,
    refused: Option<String>,
    seen: u64,
}

impl CasualtyTotals {
    pub fn new(facts: &Facts) -> Self {
        Self {
            shown: Shown::new(table_columns()),
            identities: Arc::clone(&facts.identities),
            book: IdentityBook::new(),
            totals: Totals::default(),
            emitted: HashMap::new(),
            refused: None,
            seen: u64::MAX,
        }
    }

    fn refuse(&mut self, why: String) {
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.emitted.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why.as_str())));
        self.refused = Some(why);
    }

    fn row(&mut self, id: Identity, held: &Holders, hour: i32) {
        let (Some(rec), Some(raw)) = (self.book.get(id), self.totals.get(id)) else {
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
        cells.push(casualties(raw.taken.map(i128::from), raw.partial, NOT_SUMMED));
        cells.push(casualties(raw.dealt.map(i128::from), raw.partial, NOT_SUMMED));
        cells.push(casualties(raw.unknown.map(i128::from), false, UNKNOWN_NOT_RECORDED));
        cells.push(casualties(total(raw), raw.partial, NOT_SUMMED));
        cells.push(last_hour);
        let row_id = rec.row_id();
        self.emitted.insert(id, row_id);
        self.shown.set(row_id, key, cells);
    }
}

impl Fold for CasualtyTotals {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
            self.book.close_open();
        }
        let book_dirty = self.book.update(&at.input(0), &at.input(1), at.hour);
        let held = at.holders();
        let holding = held.holding();
        let input = at.input(2);
        let recovering = self.refused.is_some();
        let reload = input.whole || input.moved || recovering;
        let why = holding
            .refused()
            .map(str::to_owned)
            .or_else(|| (!input.complete()).then(|| format!("Casualties are not known at this hour: {}", input.refusal(TableId::CasualtyTotals))));
        if let Some(why) = why {
            self.refuse(why);
            return;
        }
        let mut dirty = self.totals.update(&input, reload);
        dirty.extend(book_dirty);
        let all = reload || held.whole() || held.renamed() || holding.version() != self.seen;
        self.seen = holding.version();
        if recovering {
            self.shown.refuse(None);
            self.refused = None;
        }
        if all {
            dirty.extend(self.emitted.keys().copied());
            dirty.extend(self.totals.identities());
        } else if !held.changed().is_empty() {
            let slots = held.changed();
            dirty.extend(self.totals.identities().filter(|id| slots.contains(&id.0)));
        }
        for id in dirty {
            self.row(id, held, at.hour);
        }
        if all || recovering {
            self.shown.populate(Population { refused: holding.unresolved().map(|why| reason(&why)), unplaced: 0, breakdown: None });
        }
    }

    fn gap(&mut self, why: &str) {
        self.book.close_open();
        self.totals.clear();
        self.seen = u64::MAX;
        self.refused = None;
        self.refuse(why.to_owned());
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
