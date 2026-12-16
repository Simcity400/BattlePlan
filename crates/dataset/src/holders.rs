use std::sync::Arc;

use widget_data::missing::Missing;
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Text, TextValue, Value};

use crate::descriptor::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, TAG};
use crate::fold::{Dataset, Fold, HOLDER_TABLES, Hour, Input, Seed, Stored};
use crate::rows::{Population, reason};
use crate::state::{Shown, State};
use crate::tenures::{Tenure, Tenures};
use crate::Identities;

pub const SLOT: ColumnSpec = ColumnSpec::new("slot", CellKind::Value, "The recorded slot the tag held");
pub const FIRST: ColumnSpec = ColumnSpec::new("first", CellKind::Value, "The first hour the tag held the slot");
pub const LAST: ColumnSpec = ColumnSpec::new("last", CellKind::Value, "The last hour the tag held the slot; empty while it still holds it at the hour");

pub static HOLDERS: Descriptor = Descriptor {
    name: "world.holders",
    version: 1,
    title: "Holders",
    shape: Shape::Table,
    key: "The tag, its recorded slot and the first hour it held that slot (TAG#slot@first): one row for each stretch of hours a tag held a slot up to the hour, from the recording's holder history read by the same rule that keys every country series by slot. A stretch still held at the hour has no last hour; its name, colour and flag are the country's at the hour, and an ended stretch keeps those of its last hour",
    columns: &[NAME, PAINT, ART, TAG, SLOT, FIRST, LAST],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "Every hour is refused, naming why, when the recording's holder history cannot be read; an hour no stretch covers is one no tag held the slot, or one the holders were not known",
};

const INPUTS: [Input; 1] = [HOLDER_TABLES[0]];

pub static DATASET: Dataset = Dataset {
    descriptor: &HOLDERS,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::Hour,
    series: false,
    open: |_, facts| Box::new(HolderHistory::new(Arc::clone(&facts.tenures), Arc::clone(&facts.identities))),
};

pub fn row_key(tenure: &Tenure) -> RowKey {
    RowKey::new(format!("{}#{}@{}", tenure.tag, tenure.slot, tenure.first))
}

pub struct HolderHistory {
    tenures: Arc<Tenures>,
    identities: Arc<Identities>,
    by_last: Vec<u32>,
    shown: Shown<u32>,
    at: Option<i32>,
}

fn number(n: i64) -> Cell {
    Cell::Value(Value::known(Fixed::from(n)))
}

pub fn split_vacancies(tenures: &Tenures, identities: &Identities) -> Option<Tenures> {
    split(tenures, identities, false)
}

fn split(tenures: &Tenures, identities: &Identities, keep_row_key: bool) -> Option<Tenures> {
    let mut stretches = None;
    for (index, tenure) in tenures.list().iter().enumerate() {
        let mut first = if keep_row_key {
            Some(tenure.first)
        } else {
            identities.country_from_slot(&tenure.tag, tenure.slot, tenure.first, tenure.last)
        };
        if first != Some(tenure.first) {
            stretches.get_or_insert_with(|| tenures.list()[..index].to_vec());
        }
        while let Some(start) = first {
            let vacancy = identities.vacancy_after_slot(&tenure.tag, tenure.slot, start, tenure.last);
            if vacancy.is_none() && stretches.is_none() {
                break;
            }
            let list = stretches.get_or_insert_with(|| tenures.list()[..index].to_vec());
            let last = vacancy.map_or(tenure.last, |hour| hour - 1);
            list.push(Tenure { first: start, last, ..tenure.clone() });
            first = vacancy.and_then(|hour| identities.country_from_slot(&tenure.tag, tenure.slot, hour, tenure.last));
        }
    }
    stretches.map(Tenures::new)
}

impl HolderHistory {
    pub fn new(tenures: Arc<Tenures>, identities: Arc<Identities>) -> Self {
        let tenures = split(&tenures, &identities, true).map(Arc::new).unwrap_or(tenures);
        let mut by_last: Vec<u32> = (0..u32::try_from(tenures.list().len()).unwrap_or(u32::MAX)).collect();
        by_last.sort_by_key(|&i| tenures.list()[i as usize].last);
        Self { tenures, identities, by_last, shown: Shown::new(HOLDERS.columns.iter().map(|c| Column::new(c.key, c.label)).collect()), at: None }
    }

    fn put(&mut self, id: u32, hour: i32) {
        let tenure = &self.tenures.list()[id as usize];
        let named = tenure.last.min(hour);
        let first = match self.identities.country_from_slot(&tenure.tag, tenure.slot, tenure.first, named) {
            Some(first) if self.identities.holds_country_at_slot(&tenure.tag, tenure.slot, named) => first,
            _ => {
                self.shown.remove(id);
                return;
            }
        };
        let [name, paint, art] = self.identities.at_slot(&tenure.tag, tenure.slot, named).cells();
        let tag = Text::new(&*tenure.tag).map_or_else(|_| TextValue::NotRecorded(reason("The recording holds no tag for this country")), TextValue::Known);
        let last = if tenure.last < hour { number(i64::from(tenure.last)) } else { Cell::Empty };
        let cells = vec![name, paint, art, Cell::Text(tag), number(i64::from(tenure.slot)), number(i64::from(first)), last];
        self.shown.set(id, row_key(tenure), cells);
    }

    fn advance(&mut self, hour: i32) {
        if let Some(why) = self.tenures.why() {
            if self.at.is_none() {
                self.shown.clear();
                self.shown.populate(Population::default());
                self.shown.refuse(Some(Missing::from(why)));
            }
            self.at = Some(hour);
            return;
        }
        let list = self.tenures.list();
        let began = list.partition_point(|t| t.first < hour);
        let begins = list.partition_point(|t| t.first <= hour);
        if self.at.is_none_or(|at| at + 1 != hour) {
            self.shown.clear();
            for id in 0..begins {
                self.put(u32::try_from(id).unwrap_or(u32::MAX), hour);
            }
            self.at = Some(hour);
            return;
        }
        let renamed = self.identities.changes_in(hour - 1, hour);
        let ended_from = self.by_last.partition_point(|&i| list[i as usize].last < hour - 1);
        let ended_to = self.by_last.partition_point(|&i| list[i as usize].last < hour);
        let mut touched: Vec<u32> = self.by_last[ended_from..ended_to].iter().copied().filter(|&i| (i as usize) < began).collect();
        touched.extend((began..begins).map(|id| u32::try_from(id).unwrap_or(u32::MAX)));
        if renamed {
            touched.extend((0..began).filter(|&id| list[id].last >= hour).map(|id| u32::try_from(id).unwrap_or(u32::MAX)));
        }
        touched.sort_unstable();
        touched.dedup();
        crate::fold::visit(touched.len());
        for id in touched {
            self.put(id, hour);
        }
        self.at = Some(hour);
    }
}

impl Fold for HolderHistory {
    fn hour(&mut self, at: &Hour<'_>) {
        self.advance(at.hour);
    }

    fn gap(&mut self, _: &str) {
        self.at = None;
    }

    fn gap_at(&mut self, hour: i32, _: &str) {
        self.advance(hour);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut crate::Changed) -> bool {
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

    fn shown_view(&self) -> crate::ShownView<'_> {
        self.shown.view()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }

    fn direct_snapshot(&self) -> bool {
        true
    }
}
