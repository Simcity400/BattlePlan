use std::collections::HashSet;
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{Dataset, Fold, Hour, Input, Seed, Stored};
use dataset::rows::Population;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::TableId;
use views::{Beside, Choices, OptionKind, OptionSpec, Options, Side, Unset};
use widget_data::TextValue;
use widget_data::model::{Cell, Column, RowKey};

use crate::supremacy::resolve_region_name;

pub static SEA_REGIONS: Descriptor = Descriptor {
    name: "naval.sea-regions",
    version: 1,
    title: "Recorded sea regions",
    shape: Shape::Table,
    key: "The sea region's recorded strategic region id; one row for every region WeatherRegions holds at the hour that the recording's strategic region definitions do not name as land",
    columns: &[ColumnSpec::new("name", CellKind::Text, "The sea region's localised name from the recording's strategic region definitions, or Region <id> as partial with why").label("Sea Region")],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while WeatherRegions is not complete; a region the definitions cannot place on land or sea is kept and named Region <id> as partial with why",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &SEA_REGIONS,
    inputs: &[Input { table: TableId::WeatherRegions, columns: &[], keyed: false }],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| Box::new(SeaRegions::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions))),
};

pub static SEA_CHOICES: Choices = Choices {
    dataset: &SEA_REGIONS,
    key: "",
    label: "name",
    art: None,
    group: None,
    choose: "Choose Sea Regions",
    find: "Find A Sea Region",
    every: None,
    unset: Unset::Every,
};

pub const PICKED_SEA_REGIONS: OptionSpec = OptionSpec { name: "regions", label: "Sea Regions", kind: OptionKind::Rows(&SEA_CHOICES) };

pub fn picked(options: &Options) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    for region in options.rows(PICKED_SEA_REGIONS.name).iter().filter_map(|key| key.parse::<u32>().ok()) {
        if !out.contains(&region) {
            out.push(region);
        }
    }
    out
}

pub fn sea_region_label(beside: &Beside<'_>, region: u32) -> Option<TextValue> {
    let Some(Side::Read(state)) = beside.of(&SEA_REGIONS) else { return None };
    if state.missing.is_some() {
        return None;
    }
    let row = state.table.position(&RowKey::new(region.to_string()))?;
    match state.table.cell(row, 0) {
        Cell::Text(text) => Some(text.clone()),
        _ => None,
    }
}

pub fn pin_first<T>(entries: &mut Vec<T>, picked: &[u32], top: Option<u32>, region_of: impl Fn(&T) -> u32, quiet: impl Fn(u32) -> T) {
    let mut pinned: Vec<T> = Vec::with_capacity(picked.len());
    for &region in picked {
        match entries.iter().position(|entry| region_of(entry) == region) {
            Some(at) => pinned.push(entries.remove(at)),
            None => pinned.push(quiet(region)),
        }
    }
    if let Some(top) = top {
        entries.truncate(top as usize);
    }
    pinned.append(entries);
    *entries = pinned;
}

pub struct SeaRegions {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    shown: Shown<u32>,
    keys: HashSet<u32>,
    stale: bool,
}

impl SeaRegions {
    fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let columns = SEA_REGIONS.columns.iter().map(|c| Column::new(c.key, c.label)).collect();
        Self { names, definitions, shown: Shown::new(columns), keys: HashSet::new(), stale: true }
    }

    fn land(&self, region: u32) -> bool {
        matches!(self.definitions.strategic_region(region), Ok(Some(def)) if def.sea == Ok(false))
    }

    fn up(&mut self, key: u128) {
        let region = key as u32;
        if self.land(region) || !self.keys.insert(region) {
            return;
        }
        let name = resolve_region_name(region, &self.names, &self.definitions);
        self.shown.set(region, RowKey::new(region.to_string()), vec![Cell::Text(name)]);
    }

    fn down(&mut self, key: u128) {
        let region = key as u32;
        if self.keys.remove(&region) {
            self.shown.remove(region);
        }
    }

    fn forget(&mut self) {
        self.keys.clear();
        self.shown.clear();
        self.stale = true;
    }
}

impl Fold for SeaRegions {
    fn hour(&mut self, at: &Hour<'_>) {
        let table = at.input(0);
        if !table.complete() {
            if !self.stale || !self.shown.is_missing() || table.moved {
                self.forget();
                self.shown.populate(Population::default());
                self.shown.refuse(Some(widget_data::missing::Missing::from(table.refused("Sea regions are"))));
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
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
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
