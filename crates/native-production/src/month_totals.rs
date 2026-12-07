use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::fold::{Dataset, Fold, Hour, Seed, Stored};
use dataset::handover::{self, Scalars};
use dataset::rows::reason;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, Shown, State};
use game_model::calendar::{month_first_hour, month_index, month_last_hour};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Text, TextValue, Value};

use crate::months::{Amount, CLAIMED, Counting, FIRST_FREE, INPUTS, MONTHS, SCOPE, Scope, Tally};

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
    version: 2,
    title: "Production spending of each month the recording has seen",
    shape: Shape::Table,
    key: "s<slot>/m<month>/<part>: one row per holder slot, calendar month the branch has read and part, and one row per slot and month with an empty part that says whether the whole month is recorded",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: false,
    params: &[SCOPE],
    missing: "The hour is refused while who holds each tag, ProductionTotals, ProductionCountryTotals or ProductionCoverage is not complete, and in a gap; the months already read are kept behind the refusal. Every slot held at an hour has a row with an empty part for that hour's month: 0 when the month is counted from its first hour, otherwise not recorded with its reason (the stretch began after the month began, a carried load that missed no hour continuing it, the recording began or restarted counting during it, spending at the end of the month before was not recorded, or the recording marks spending unknown), and a month whose last hour was not read is not recorded so. A month not recorded keeps no part rows, never a partial sum. A part is not recorded with its reason as production.spending-months names it; a part with no spending has no row and spent nothing in a recorded month. A month is final at its last hour; months the branch never read are not listed",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &MONTH_TOTALS,
    inputs: INPUTS,
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |instance, _| Box::new(MonthTotals::new(Scope::of(instance))),
};

const STRETCH_LATE: &str = "This stretch of the recording began after the month began, so the month's total is not known";
const LAST_HOUR: &str = "The month's last hour was not read, so the month's total is not known";
const TOO_LARGE: &str = "The month's spending is too large to hold";
const WHOLE: u32 = u32::MAX;
const OWN: u8 = FIRST_FREE;

type Id = (u32, i32, u32);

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

pub struct MonthTotals {
    counting: Counting,
    shown: Shown<Id>,
    open: BTreeSet<Id>,
    from: Option<i32>,
    closed: Option<i32>,
    told: Scalars,
}

impl MonthTotals {
    fn new(scope: Scope) -> Self {
        Self {
            counting: Counting::new(scope),
            shown: Shown::new(COLUMNS.iter().map(|c| Column::new(c.key, c.label)).collect()),
            open: BTreeSet::new(),
            from: None,
            closed: None,
            told: Scalars::default(),
        }
    }

    fn set(&mut self, (slot, month, part): Id, amount: Value) {
        let key = part_key(part);
        let text = Text::new(key).map_or(Cell::Empty, |text| Cell::Text(TextValue::Known(text)));
        let cells = vec![whole_value(i64::from(slot)), whole_value(i64::from(month)), text, Cell::Value(amount)];
        self.shown.set((slot, month, part), RowKey::new(format!("s{slot}/m{month}/{key}")), cells);
    }

    fn close_before(&mut self, month: i32) {
        let Some(open) = self.open.first().map(|&(_, open, _)| open).filter(|&open| open < month) else { return };
        let slots: BTreeSet<u32> = self.open.iter().map(|&(slot, ..)| slot).collect();
        for id in std::mem::take(&mut self.open) {
            if id.2 != WHOLE {
                self.shown.remove(id);
            }
        }
        for slot in slots {
            self.set((slot, open, WHOLE), Value::NotRecorded(reason(LAST_HOUR)));
        }
        self.closed = Some(open);
    }

    fn publish(&mut self, hour: i32, tally: Tally) {
        let month = month_index(hour);
        if self.closed.is_some_and(|closed| closed >= month) {
            return;
        }
        let unknown = match self.from {
            Some(from) if from > month_first_hour(month) => Some(Arc::from(STRETCH_LATE)),
            _ => self.counting.unknown_month(),
        };
        let holding = self.counting.holding();
        let mut rows: BTreeMap<Id, Value> = holding.slots().filter(|&slot| holding.held(slot)).map(|slot| ((slot, month, WHOLE), unknown.as_deref().map_or_else(|| Value::known(Fixed::ZERO), |why| Value::NotRecorded(reason(why))))).collect();
        if unknown.is_none() {
            rows.extend(tally.iter().map(|(&(slot, part), amount)| ((slot, month, part), ic(amount))));
        }
        let stale: Vec<Id> = self.open.iter().filter(|id| !rows.contains_key(id)).copied().collect();
        for id in stale {
            self.open.remove(&id);
            self.shown.remove(id);
        }
        for (id, amount) in rows {
            self.open.insert(id);
            self.set(id, amount);
        }
        if month_last_hour(month) == hour {
            self.open.clear();
            self.closed = Some(month);
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.opt(&self.from, |w, from| w.i64(i64::from(*from)));
            w.opt(&self.closed, |w, closed| w.i64(i64::from(*closed)));
        })
    }
}

impl Fold for MonthTotals {
    fn hour(&mut self, at: &Hour<'_>) {
        if (at.fresh && !self.counting.joining()) || self.from.is_none() {
            self.from = Some(at.hour);
        }
        self.close_before(month_index(at.hour));
        match self.counting.hour(at) {
            Err(why) => self.shown.refuse(Some(why)),
            Ok(tally) => {
                self.shown.refuse(None);
                self.publish(at.hour, tally);
            }
        }
    }

    fn gap(&mut self, reason: &str) {
        self.counting.gap();
        self.from = None;
        self.shown.refuse(Some(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.counting.settle();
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

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(OWN, 0), self.scalars().as_slice());
        self.counting.export(out) && self.shown.export(handover::SHOWN, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[CLAIMED.as_slice(), &[handover::SHOWN, OWN]].concat())?;
        let mut own = handover::of(records, OWN);
        let (Some((0, bytes)), None) = (own.next(), own.next()) else {
            return Err("the spending month totals' loose fields are not one record".to_owned());
        };
        let hour = |r: &mut widget_data::model::Reader<'_>| r.opt(|r| i32::try_from(r.i64()?).map_err(|_| widget_data::model::CodecError::BadNumber));
        let (from, closed) = handover::read("spending month totals' fields", bytes, |r| Ok((hour(r)?, hour(r)?)))?;
        self.from = from;
        self.closed = closed;
        self.told.import();
        self.counting.import(records)?;
        self.shown.import(handover::SHOWN, records)?;
        self.open = self.shown.ids().filter(|&(_, month, _)| closed.is_none_or(|closed| month > closed)).collect();
        Ok(())
    }

    fn joined(&mut self, missed: bool) {
        self.counting.joined(missed);
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let own = self.told.changed(handover::key(OWN, 0), self.scalars(), out);
        let counting = self.counting.changed(out);
        let shown = self.shown.changed(handover::SHOWN, out);
        own && counting && shown
    }
}
