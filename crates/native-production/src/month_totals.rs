use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use dataset::fold::{Dataset, Fold, Hour, Seed, Stored};
use dataset::handover::{self, Kept, Scalars};
use dataset::rows::reason;
use dataset::campaign::Start;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, Shown, State};
use game_model::calendar::{month_first_hour, month_index, month_last_hour};
use widget_data::model::{Cell, Codec, CodecError, Column, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Text, TextValue, Value};

use crate::months::{Amount, CAMPAIGN_AT, CLAIMED, COUNTED_LATE, Counting, FIRST_FREE, INPUTS, KEPT_CLAIMED, MONTHS, REPAIR, SCOPE, Scope};

pub const SLOT: ColumnSpec = ColumnSpec::new(views::months::SLOT, CellKind::Value, "The holder's slot (the slot of world.countries' TAG#slot rows)").label("Slot");
pub const MONTH: ColumnSpec = ColumnSpec::new(views::months::MONTH, CellKind::Value, "The calendar month, counted as year × 12 + month − 1 on the game's calendar").label("Month");
pub const PART: ColumnSpec = ColumnSpec::new(
    views::months::PART,
    CellKind::Text,
    "The part, a column key of production.spending-months: new, refit, repair, unrecorded or converted; empty on the row that says whether the whole month is recorded",
)
.label("Part");
pub const AMOUNT: ColumnSpec = ColumnSpec::new(
    views::months::AMOUNT,
    CellKind::Value,
    "IC the part spent in the month, production.spending-months' running value at the month's last hour, or at the hour while the month is in progress; 0 on the whole-month row of a month counted from its first hour; five decimals",
)
.label("IC Spent")
.decimals(5)
.unit("IC");

pub const COLUMNS: [ColumnSpec; 4] = [SLOT, MONTH, PART, AMOUNT];

pub static MONTH_TOTALS: Descriptor = Descriptor {
    name: "production.spending-month-totals",
    version: 7,
    title: "Production spending of each month the recording has seen",
    shape: Shape::Table,
    key: "s<slot>/m<month>/<part>: one row per holder slot, calendar month the branch has read and part, and one row per slot and month with an empty part that says whether the whole month is recorded",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[SCOPE],
    missing: "The hour is refused while who holds each tag, ProductionTotals, ProductionCountryTotals or ProductionCoverage is not complete, and in a gap; the months already read are kept behind the refusal. Every slot held at an hour has a row with an empty part for that hour's month: 0 when the month is counted from its first hour; a stretch and its counting that began at the campaign's first hour (the start date the game holds for the campaign, Campaign.start, or NGame.START_DATE in a recording made before that was recorded or whose start the collector refused) miss no hour before them; at least 0, naming the day it was counted from, in the recording's first month when the recording began after the month's first hour and after the campaign's first hour, whose parts are at least what was spent from then; otherwise not recorded with its reason (a stretch after a gap began after the month began, a carried load that missed no hour continuing it, the recording began or restarted counting during it, spending at the end of the month before was not recorded, or the recording marks spending unknown), and a month whose last hour was not read is not recorded so. A month holding the first hour of a run after a load that was not handed the parent's reading of that hour (the save-counter fallback, or a run that starts the hour after its parent's last) has a whole-month row of at least 0 and parts, repairs excepted, of at least what was counted, naming those hours. A month not recorded keeps no part rows, never a partial sum. A part is not recorded with its reason as production.spending-months names it; a part with no spending has no row and spent nothing in a recorded month. A month is final at its last hour; months the branch never read are not listed",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &MONTH_TOTALS,
    inputs: INPUTS,
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |instance, facts| Box::new(MonthTotals::new(Scope::of(instance), Start::new(&facts.definitions))),
};

const STRETCH_LATE: &str = "This history began after the month began, so the month's total is not known";
const LAST_HOUR: &str = "The month's last hour was not read, so the month's total is not known";
const TOO_LARGE: &str = "The month's spending is too large to hold";
const WHOLE: u32 = u32::MAX;
const OWN: u8 = FIRST_FREE;
const CLOSED_ROWS: u8 = FIRST_FREE + 1;
const OPEN_ROWS: u8 = FIRST_FREE + 2;
const START: u8 = FIRST_FREE + 3;

type Id = (u32, i32, u32);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Standing {
    Whole,
    From(i32),
    Unknown(Arc<str>),
}

impl Standing {
    fn whole_row(&self) -> Value {
        match self {
            Standing::Whole => Value::known(Fixed::ZERO),
            Standing::From(from) => from_hour(Value::known(Fixed::ZERO), *from),
            Standing::Unknown(why) => Value::NotRecorded(reason(why)),
        }
    }

    fn part(&self, value: Value) -> Value {
        match self {
            Standing::From(from) => from_hour(value, *from),
            Standing::Whole | Standing::Unknown(_) => value,
        }
    }
}

fn short(value: Value, why: Option<&Arc<str>>) -> Value {
    let Some(why) = why else { return value };
    match value {
        Value::Partial { value, reason: was, bound: Bound::AtLeast } => Value::partial(value, reason(&format!("{was}; {why}")), Bound::AtLeast),
        value => match value.exact() {
            Some(exact) => Value::partial(exact, reason(why), Bound::AtLeast),
            None => value,
        },
    }
}

fn from_hour(value: Value, from: i32) -> Value {
    match value.exact() {
        Some(value) => Value::Partial { value, reason: reason(&format!("From {}, when the recording began", widget_data::date::format_day(from))), bound: Bound::AtLeast },
        None => value,
    }
}

fn put_value(value: &Value, w: &mut Writer) {
    Cell::Value(value.clone()).encode(w);
}

fn value_of(r: &mut Reader<'_>) -> Result<Value, CodecError> {
    match Cell::decode(r)? {
        Cell::Value(v) => Ok(v),
        _ => Err(CodecError::BadTag(0)),
    }
}

fn whole_value(v: i64) -> Cell {
    Cell::Value(Value::known(Fixed::integer(i128::from(v))))
}

fn ic(amount: &Amount) -> Value {
    match amount {
        Ok(v) => Fixed::new(i128::from(*v), 5).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known),
        Err(why) => Value::NotRecorded(reason(why)),
    }
}

fn part_key(part: u32) -> &'static str {
    usize::try_from(part).ok().and_then(|at| MONTHS.columns.get(at)).map_or("", |column| column.key)
}

fn part_cell(part: u32) -> Cell {
    static CELLS: OnceLock<Vec<Cell>> = OnceLock::new();
    let cells = CELLS.get_or_init(|| {
        MONTHS
            .columns
            .iter()
            .map(|column| Text::new(column.key).map_or(Cell::Empty, |text| Cell::Text(TextValue::Known(text))))
            .collect()
    });
    usize::try_from(part).ok().and_then(|at| cells.get(at)).cloned().unwrap_or(Cell::Empty)
}

pub struct MonthTotals {
    counting: Counting,
    shown: Shown<Id>,
    open: BTreeMap<Id, Value>,
    closed_dirty: Vec<(Id, Value)>,
    closed_told: bool,
    from: Option<i32>,
    gapped: bool,
    closed: Option<i32>,
    refused: bool,
    kept_open: bool,
    told: Scalars,
    start: Start,
}

impl MonthTotals {
    fn new(scope: Scope, start: Start) -> Self {
        Self {
            counting: Counting::new(scope),
            shown: Shown::new(COLUMNS.iter().map(|c| Column::new(c.key, c.label)).collect()),
            open: BTreeMap::new(),
            closed_dirty: Vec::new(),
            closed_told: false,
            from: None,
            gapped: false,
            closed: None,
            refused: false,
            kept_open: false,
            told: Scalars::default(),
            start,
        }
    }

    fn build_row((slot, month, part): Id, amount: Value) -> (RowKey, Vec<Cell>) {
        let key = part_key(part);
        let cells = vec![whole_value(i64::from(slot)), whole_value(i64::from(month)), part_cell(part), Cell::Value(amount)];
        (RowKey::new(format!("s{slot}/m{month}/{key}")), cells)
    }

    fn set(&mut self, id: Id, amount: Value) {
        let (row, cells) = Self::build_row(id, amount);
        self.shown.set(id, row, cells);
    }

    fn close_before(&mut self, month: i32) {
        let Some(open) = self.open.keys().next().map(|&(_, open, _)| open).filter(|&open| open < month) else { return };
        let slots: BTreeSet<u32> = self.open.keys().map(|&(slot, ..)| slot).collect();
        for (id, _) in std::mem::take(&mut self.open) {
            if id.2 != WHOLE {
                self.shown.remove(id);
            }
        }
        for slot in slots {
            let value = Value::NotRecorded(reason(LAST_HOUR));
            self.set((slot, open, WHOLE), value.clone());
            if self.closed_told {
                self.closed_dirty.push(((slot, open, WHOLE), value));
            }
        }
        self.closed = Some(open);
    }

    fn standing(&self, month: i32) -> Standing {
        let from_start = |hour: i64| self.start.began_by(hour);
        let late = self.from.filter(|&from| from > month_first_hour(month) && !from_start(i64::from(from)));
        if self.gapped && late.is_some() {
            return Standing::Unknown(Arc::from(STRETCH_LATE));
        }
        if let Some(why) = self.counting.month_unknown() {
            return Standing::Unknown(why);
        }
        match (late, self.counting.counted_late().filter(|&since| !from_start(since))) {
            (None, None) => Standing::Whole,
            (Some(from), since) if since.is_none_or(|since| since <= i64::from(from)) => Standing::From(from),
            _ => Standing::Unknown(Arc::from(COUNTED_LATE)),
        }
    }

    fn publish(&mut self, hour: i32) {
        let month = month_index(hour);
        if self.closed.is_some_and(|closed| closed >= month) {
            return;
        }
        let standing = self.standing(month);
        let closing = month_last_hour(month) == hour;
        let unknown = matches!(standing, Standing::Unknown(_));
        let missed = self.counting.short();
        let whole_val = short(standing.whole_row(), missed.as_ref());
        let mut live_count = 0usize;
        let mut updates: Vec<(Id, Value)> = Vec::new();
        for slot in self.counting.holding().slots() {
            if !self.counting.holding().held(slot) {
                continue;
            }
            live_count += 1;
            let id = (slot, month, WHOLE);
            let unchanged = self.open.get(&id) == Some(&whole_val);
            if closing {
                if self.closed_told {
                    self.closed_dirty.push((id, whole_val.clone()));
                }
                if !unchanged {
                    updates.push((id, whole_val.clone()));
                }
            } else if !unchanged {
                self.open.insert(id, whole_val.clone());
                updates.push((id, whole_val.clone()));
            }
        }
        if !unknown {
            for (&(slot, part), amount) in self.counting.cached_tally() {
                live_count += 1;
                let id = (slot, month, part);
                let val = short(standing.part(ic(amount)), missed.as_ref().filter(|_| part != REPAIR));
                let unchanged = self.open.get(&id) == Some(&val);
                if closing {
                    if self.closed_told {
                        self.closed_dirty.push((id, val.clone()));
                    }
                    if !unchanged {
                        updates.push((id, val));
                    }
                } else if !unchanged {
                    self.open.insert(id, val.clone());
                    updates.push((id, val));
                }
            }
        }
        if closing {
            let holding = self.counting.holding();
            let tally = self.counting.cached_tally();
            let stale: Vec<Id> = self
                .open
                .keys()
                .copied()
                .filter(|&(slot, m, part)| m != month || if part == WHOLE { !holding.held(slot) } else { unknown || !tally.contains_key(&(slot, part)) })
                .collect();
            for id in stale {
                self.shown.remove(id);
            }
            self.open.clear();
            self.closed = Some(month);
        } else if self.open.len() > live_count {
            let holding = self.counting.holding();
            let tally = self.counting.cached_tally();
            let stale: Vec<Id> = self
                .open
                .keys()
                .copied()
                .filter(|&(slot, m, part)| m != month || if part == WHOLE { !holding.held(slot) } else { unknown || !tally.contains_key(&(slot, part)) })
                .collect();
            for id in stale {
                self.open.remove(&id);
                self.shown.remove(id);
            }
        }
        for (id, amount) in updates {
            self.set(id, amount);
        }
    }

    fn open_blob(&self) -> Option<Vec<u8>> {
        if self.open.is_empty() {
            return None;
        }
        Some(handover::bytes(|w| {
            w.usize(self.open.len());
            for (&id, value) in &self.open {
                handover::StateKey::put(id, w);
                put_value(value, w);
            }
        }))
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.opt(&self.from, |w, from| w.i64(i64::from(*from)));
            w.opt(&self.closed, |w, closed| w.i64(i64::from(*closed)));
            w.u8(u8::from(self.gapped));
        })
    }
}

impl Fold for MonthTotals {
    fn hour(&mut self, at: &Hour<'_>) {
        let started = self.start.read(&at.input(CAMPAIGN_AT));
        if (at.fresh && !self.counting.joining()) || self.from.is_none() {
            self.from = Some(at.hour);
        }
        let month = month_index(at.hour);
        self.close_before(month);
        let closing = month_last_hour(month) == at.hour;
        let was_refused = self.refused;
        let need_publish = closing || was_refused || at.fresh || self.open.is_empty() || started;
        let prev_unknown = (!need_publish).then(|| self.standing(month));
        match self.counting.hour(at) {
            Err(why) => {
                self.refused = true;
                self.shown.refuse(Some(why));
            }
            Ok((_, changed)) => {
                self.refused = false;
                self.shown.refuse(None);
                if need_publish || changed || prev_unknown != Some(self.standing(month)) {
                    self.publish(at.hour);
                }
            }
        }
    }

    fn gap(&mut self, reason: &str) {
        self.counting.gap();
        self.from = None;
        self.gapped = true;
        self.refused = true;
        self.shown.refuse(Some(widget_data::missing::Missing::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.counting.settle();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.counting.settle();
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.counting.settle();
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

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(OWN, 0), self.scalars().as_slice());
        self.start.export(START, out);
        self.counting.export(out) && self.shown.export(handover::SHOWN, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[CLAIMED.as_slice(), &[handover::SHOWN, OWN, START]].concat())?;
        let mut own = handover::of(records, OWN);
        let (Some((0, bytes)), None) = (own.next(), own.next()) else {
            return Err("the spending month totals' loose fields are not one record".to_owned());
        };
        let hour = |r: &mut Reader<'_>| r.opt(|r| i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber));
        let (from, closed, gapped) = handover::read("spending month totals' fields", bytes, |r| Ok((hour(r)?, hour(r)?, !r.is_done() && r.u8()? != 0)))?;
        self.from = from;
        self.closed = closed;
        self.gapped = gapped;
        self.told.import();
        self.start.import(START, records)?;
        self.counting.import(records)?;
        self.shown.import(handover::SHOWN, records)?;
        self.refused = self.shown.is_missing();
        self.open.clear();
        self.closed_dirty.clear();
        self.closed_told = true;
        let ids: Vec<Id> = self.shown.ids().collect();
        let mut cell_buf = Vec::new();
        let view = self.shown.view();
        for (at, id) in ids.into_iter().enumerate() {
            if closed.is_none_or(|c| id.1 > c) {
                let mut value = Value::known(Fixed::ZERO);
                view.with_cells(at, &mut cell_buf, |cells| {
                    if let Some(Cell::Value(v)) = cells.get(3) {
                        value = v.clone();
                    }
                });
                self.open.insert(id, value);
            }
        }
        self.kept_open = self.refused && !self.open.is_empty();
        Ok(())
    }

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        self.counting.joined(seam);
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let own = self.told.changed(handover::key(OWN, 0), self.scalars(), out);
        let start = self.start.changed(START, out);
        let counting = self.counting.changed(out);
        let shown = self.shown.changed(handover::SHOWN, out);
        own && start && counting && shown
    }

    fn reach(&self) -> Option<u32> {
        Some(1)
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(OWN, 0), self.scalars().as_slice());
        self.start.export(START, out);
        if self.refused
            && let Some(blob) = self.open_blob()
        {
            out(handover::key(OPEN_ROWS, 0), blob.as_slice());
        }
        if !self.counting.export_kept(out) {
            return false;
        }
        let Some(closed) = self.closed else {
            return true;
        };
        let mut w = Writer::default();
        let mut cell_buf = Vec::new();
        let view = self.shown.view();
        for (at, &id) in self.shown.ids_slice().iter().enumerate() {
            if id.1 <= closed {
                view.with_cells(at, &mut cell_buf, |cells| {
                    if let Some(Cell::Value(value)) = cells.get(3) {
                        w.bytes.clear();
                        handover::StateKey::put(id, &mut w);
                        put_value(value, &mut w);
                        out(handover::key(CLOSED_ROWS, Kept::<Id, Value>::stable_key(&id)), w.bytes.as_slice());
                    }
                });
            }
        }
        true
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[KEPT_CLAIMED.as_slice(), &[OWN, CLOSED_ROWS, OPEN_ROWS, START]].concat())?;
        let mut own = handover::of(records, OWN);
        let (Some((0, bytes)), None) = (own.next(), own.next()) else {
            return Err("the spending month totals' loose fields are not one record".to_owned());
        };
        let hour = |r: &mut Reader<'_>| r.opt(|r| i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber));
        let (from, closed, gapped) = handover::read("spending month totals' fields", bytes, |r| Ok((hour(r)?, hour(r)?, !r.is_done() && r.u8()? != 0)))?;
        self.from = from;
        self.closed = closed;
        self.gapped = gapped;
        self.told.import();
        self.start.import(START, records)?;
        self.counting.import_kept(records)?;
        self.closed_dirty.clear();
        self.closed_told = true;
        for (i, (_, record)) in handover::of(records, CLOSED_ROWS).enumerate() {
            let (id, value): (Id, Value) = handover::read("kept entry", record, |r| Ok((<Id as handover::StateKey>::take(r)?, value_of(r)?)))?;
            self.set(id, value);
            if i & 4095 == 4095 {
                self.shown.settle();
            }
        }
        self.open.clear();
        let mut had_open = false;
        for (_, bytes) in handover::of(records, OPEN_ROWS) {
            had_open = true;
            let entries = handover::read("spending month totals' open rows", bytes, |r| {
                let count = r.usize()?;
                let mut entries = Vec::with_capacity(count.min(4096));
                for _ in 0..count {
                    entries.push((<Id as handover::StateKey>::take(r)?, value_of(r)?));
                }
                Ok(entries)
            })?;
            for (id, value) in entries {
                self.open.insert(id, value.clone());
                self.set(id, value);
            }
        }
        self.shown.settle();
        self.kept_open = had_open;
        Ok(())
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let own = self.told.changed(handover::key(OWN, 0), self.scalars(), out);
        let start = self.start.changed_kept(START, out);
        let counting = self.counting.changed_kept(out);
        let closed_ok = if !self.closed_told {
            self.closed_told = true;
            self.closed_dirty.clear();
            false
        } else {
            let mut w = Writer::default();
            for (id, value) in self.closed_dirty.drain(..) {
                w.bytes.clear();
                handover::StateKey::put(id, &mut w);
                put_value(&value, &mut w);
                out(handover::key(CLOSED_ROWS, Kept::<Id, Value>::stable_key(&id)), Some(w.bytes.as_slice()));
            }
            if self.closed_dirty.capacity() > 256 {
                self.closed_dirty = Vec::new();
            }
            true
        };
        let keep_open = self.refused && !self.open.is_empty();
        let was = std::mem::replace(&mut self.kept_open, keep_open);
        if !(own && start && counting && closed_ok) {
            return false;
        }
        if keep_open {
            out(handover::key(OPEN_ROWS, 0), self.open_blob().as_deref());
        } else if was {
            out(handover::key(OPEN_ROWS, 0), None);
        }
        true
    }

    fn next_wake(&self) -> Option<i32> {
        if self.refused {
            Some(i32::MIN)
        } else {
            self.counting.next_wake()
        }
    }
}
