use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{Dataset, Fold, Hour, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use game_model::air_losses::cause_name;
use replay_data::rows::TableId;
use views::{Choices, OptionKind, OptionSpec, Options, Unset};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Text, TextValue};

use crate::missions::region_name;

const REGION_NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "The strategic region's localised name from the recording's strategic region definitions, or Region <id> as partial with why").label("Region");
const CAUSE_NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "The cause's proved name, or Cause <id> (Unproved) for a cause id the recording holds that no proof names").label("Cause");

pub static LOSS_REGIONS: Descriptor = Descriptor {
    name: "air.loss-regions",
    version: 1,
    title: "Regions with recorded air losses",
    shape: Shape::Table,
    key: "The strategic region's recorded id; one row for every region AirLossTotals holds a total in at the hour",
    columns: &[REGION_NAME],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while AirLossTotals is not complete; a region absent from the recording's strategic region definitions is named Region <id> as partial with why",
};

pub static LOSS_CAUSES: Descriptor = Descriptor {
    name: "air.loss-causes",
    version: 1,
    title: "Causes of recorded air losses",
    shape: Shape::Table,
    key: "The recorded cause id; one row for every cause AirLossTotals holds a total for at the hour",
    columns: &[CAUSE_NAME],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The hour is refused, naming why, while AirLossTotals is not complete",
};

const INPUTS: &[Input] = &[Input { table: TableId::AirLossTotals, columns: &[], keyed: false }];

pub static REGIONS_DATASET: Dataset = Dataset {
    descriptor: &LOSS_REGIONS,
    inputs: INPUTS,
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| Box::new(LossChoices::new(Axis::Region, Arc::clone(&facts.names), Arc::clone(&facts.definitions))),
};

pub static CAUSES_DATASET: Dataset = Dataset {
    descriptor: &LOSS_CAUSES,
    inputs: INPUTS,
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| Box::new(LossChoices::new(Axis::Cause, Arc::clone(&facts.names), Arc::clone(&facts.definitions))),
};

pub static REGION_CHOICES: Choices = Choices {
    dataset: &LOSS_REGIONS,
    key: "",
    label: "name",
    art: None,
    group: None,
    choose: "Choose Air Regions",
    find: "Find An Air Region",
    every: Some(("Every Region", "All Regions")),
    unset: Unset::Every,
};

pub static CAUSE_CHOICES: Choices = Choices {
    dataset: &LOSS_CAUSES,
    key: "",
    label: "name",
    art: None,
    group: None,
    choose: "Choose Loss Causes",
    find: "Find A Loss Cause",
    every: Some(("Every Cause", "All Causes")),
    unset: Unset::Every,
};

pub const REGIONS: OptionSpec = OptionSpec { name: "regions", label: "Air Regions", kind: OptionKind::Rows(&REGION_CHOICES) };
pub const CAUSES: OptionSpec = OptionSpec { name: "causes", label: "Loss Causes", kind: OptionKind::Rows(&CAUSE_CHOICES) };

pub fn cause_label(cause: u32) -> String {
    match cause_name(cause) {
        Some(name) => name.to_owned(),
        None => format!("Cause {cause} (Unproved)"),
    }
}

pub static STRATEGIC_REGIONS: Descriptor = Descriptor {
    name: "air.strategic-regions",
    version: 1,
    title: "Recorded strategic regions",
    shape: Shape::Table,
    key: "The strategic region's recorded id; one row for every region WeatherRegions holds at the hour",
    columns: &[REGION_NAME],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while WeatherRegions is not complete; a region absent from the recording's strategic region definitions is named Region <id> as partial with why",
};

pub static STRATEGIC_DATASET: Dataset = Dataset {
    descriptor: &STRATEGIC_REGIONS,
    inputs: &[Input { table: TableId::WeatherRegions, columns: &[], keyed: false }],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| Box::new(LossChoices::new(Axis::Strategic, Arc::clone(&facts.names), Arc::clone(&facts.definitions)).showing(facts.show_hidden)),
};

pub static STRATEGIC_CHOICES: Choices = Choices {
    dataset: &STRATEGIC_REGIONS,
    key: "",
    label: "name",
    art: None,
    group: None,
    choose: "Choose Regions",
    find: "Find A Region",
    every: None,
    unset: Unset::Every,
};

pub const PICKED_REGIONS: OptionSpec = OptionSpec { name: "regions", label: "Regions", kind: OptionKind::Rows(&STRATEGIC_CHOICES) };

pub fn picked(options: &Options) -> Vec<u32> {
    options.rows(PICKED_REGIONS.name).iter().filter_map(|key| key.parse::<u32>().ok()).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    Region,
    Cause,
    Strategic,
}

impl Axis {
    fn of(self, key: u128) -> u32 {
        match self {
            Axis::Region => (key >> 32) as u32,
            Axis::Cause | Axis::Strategic => key as u32,
        }
    }

    fn descriptor(self) -> &'static Descriptor {
        match self {
            Axis::Region => &LOSS_REGIONS,
            Axis::Cause => &LOSS_CAUSES,
            Axis::Strategic => &STRATEGIC_REGIONS,
        }
    }

    fn refusal(self, why: String) -> String {
        match self {
            Axis::Region | Axis::Cause => format!("Air losses are not known at this hour: {why}"),
            Axis::Strategic => format!("Strategic regions are not known at this hour: {why}"),
        }
    }

    fn table(self) -> TableId {
        match self {
            Axis::Region | Axis::Cause => TableId::AirLossTotals,
            Axis::Strategic => TableId::WeatherRegions,
        }
    }
}

fn columns(axis: Axis) -> Vec<Column> {
    axis.descriptor().columns.iter().map(|c| Column::new(c.key, c.label)).collect()
}

pub struct LossChoices {
    axis: Axis,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    show_hidden: bool,
    shown: Shown<u32>,
    keys: HashSet<u128>,
    counts: BTreeMap<u32, u32>,
    stale: bool,
}

impl LossChoices {
    fn new(axis: Axis, names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self { axis, names, definitions, show_hidden: true, shown: Shown::new(columns(axis)), keys: HashSet::new(), counts: BTreeMap::new(), stale: true }
    }

    fn showing(self, show_hidden: bool) -> Self {
        Self { show_hidden, ..self }
    }

    fn name(&self, id: u32) -> TextValue {
        match self.axis {
            Axis::Region | Axis::Strategic => region_name(id, &self.names, &self.definitions),
            Axis::Cause => Text::new(cause_label(id)).map_or_else(|_| TextValue::NotRecorded(reason("The cause has no name")), TextValue::Known),
        }
    }

    fn up(&mut self, key: u128) {
        let id = self.axis.of(key);
        if !self.show_hidden && matches!(self.definitions.strategic_region_empty(id), Ok(true)) {
            return;
        }
        if !self.keys.insert(key) {
            return;
        }
        let count = self.counts.entry(id).or_default();
        *count += 1;
        if *count == 1 {
            let name = self.name(id);
            self.shown.set(id, RowKey::new(Arc::from(id.to_string())), vec![Cell::Text(name)]);
        }
    }

    fn down(&mut self, key: u128) {
        if !self.keys.remove(&key) {
            return;
        }
        let id = self.axis.of(key);
        if let Some(count) = self.counts.get_mut(&id) {
            *count -= 1;
            if *count == 0 {
                self.counts.remove(&id);
                self.shown.remove(id);
            }
        }
    }

    fn forget(&mut self) {
        self.keys.clear();
        self.counts.clear();
        self.shown.clear();
        self.stale = true;
    }
}

impl Fold for LossChoices {
    fn hour(&mut self, at: &Hour<'_>) {
        let table = at.input(0);
        if !table.complete() {
            if !self.stale || !self.shown.is_missing() || table.moved {
                self.forget();
                self.shown.populate(Population::default());
                self.shown.refuse(Some(Arc::from(self.axis.refusal(table.refusal(self.axis.table())))));
            }
            return;
        }
        if self.stale || table.whole {
            self.forget();
            self.shown.refuse(None);
            for (_, key) in table.rows() {
                self.up(key);
            }
            self.stale = false;
        } else {
            for &(_, key) in table.deleted() {
                self.down(key);
            }
            for (_, key) in table.touched() {
                self.up(key);
            }
        }
        self.shown.populate(Population::default());
    }

    fn gap(&mut self, why: &str) {
        self.forget();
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
