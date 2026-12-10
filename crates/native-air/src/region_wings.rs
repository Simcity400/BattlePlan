use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Format, Value};

pub const WINGS: ColumnSpec = ColumnSpec::new("wings", CellKind::Value, "Air wings whose mission is in this strategic region").label("Air Wings").unit("Wings");

pub static REGION_WINGS: Descriptor = Descriptor {
    name: "air.region-wings",
    version: 1,
    title: "Air wings by strategic region",
    shape: Shape::Table,
    key: "The strategic region's recorded id; one row for every region AirRegionWings holds a count for at the hour",
    columns: &[WINGS],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The hour is refused, naming why, while AirRegionWings is not complete; a region without a row holds no air wing on a mission at the hour; a count the recording does not hold is not recorded",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &REGION_WINGS,
    inputs: &[Input { table: TableId::AirRegionWings, columns: &[WINGS.key], keyed: false }],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, _| Box::new(RegionWings::new()),
};

const COUNT_MISSING: &str = "The air wing count of this region was not recorded at this hour";

pub struct RegionWings {
    shown: Shown<u32>,
    field: usize,
    stale: bool,
}

impl Default for RegionWings {
    fn default() -> Self {
        Self::new()
    }
}

impl RegionWings {
    pub fn new() -> Self {
        Self { shown: Shown::new(vec![Column::new(WINGS.key, WINGS.label).format(Format::Integer)]), field: fold::column(TableId::AirRegionWings, WINGS.key), stale: true }
    }

    fn set(&mut self, input: &In<'_>, slot: u32, key: u128) {
        let region = key as u32;
        let cell = match input.number(self.field, slot) {
            Some(wings) => Cell::Value(Value::known(Fixed::from(wings))),
            None => Cell::Value(Value::NotRecorded(reason(COUNT_MISSING))),
        };
        self.shown.set(region, RowKey::new(Arc::from(region.to_string())), vec![cell]);
    }
}

impl Fold for RegionWings {
    fn hour(&mut self, at: &Hour<'_>) {
        let table = at.input(0);
        if !table.complete() {
            if !self.stale || !self.shown.is_missing() || table.moved {
                self.shown.clear();
                self.stale = true;
                self.shown.populate(Population::default());
                self.shown.refuse(Some(Arc::from(format!("Air wings by region are not known at this hour: {}", table.refusal(TableId::AirRegionWings)))));
            }
            return;
        }
        if self.stale || table.whole {
            self.shown.clear();
            self.shown.refuse(None);
            for (slot, key) in table.rows() {
                self.set(&table, slot, key);
            }
            self.stale = false;
        } else {
            for &(_, key) in table.deleted() {
                self.shown.remove(key as u32);
            }
            for (slot, key) in table.touched() {
                self.set(&table, slot, key);
            }
        }
        self.shown.populate(Population::default());
    }

    fn gap(&mut self, why: &str) {
        self.shown.clear();
        self.stale = true;
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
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

    fn shown_view(&self) -> dataset::ShownView<'_> {
        self.shown.view()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}
