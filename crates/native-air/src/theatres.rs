use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, Hour, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, Shown, State};
use replay_data::rows::TableId;
use views::{Beside, Choices, OptionKind, OptionSpec, Options, Side, Unset};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Format, Text, TextValue, Value};

use crate::aces::display_text;

const THEATRE_NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "The air theatre's recorded name").label("Air Theatre");
const THEATRE: ColumnSpec = ColumnSpec::new("theatre", CellKind::Value, "The air theatre's recorded id").label("Air Theatre");

pub static THEATRES: Descriptor = Descriptor {
    name: "air.theatres",
    version: 1,
    title: "Recorded air theatres",
    shape: Shape::Table,
    key: "The air theatre's recorded id; one row for every theatre AirTheatres holds at the hour",
    columns: &[THEATRE_NAME],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The hour is refused, naming why, while AirTheatres is not complete; a theatre whose name is blank or not text is not named",
};

pub static THEATRE_REGIONS: Descriptor = Descriptor {
    name: "air.theatre-regions",
    version: 1,
    title: "Strategic regions of the air theatres",
    shape: Shape::Table,
    key: "<theatre id>/<strategic region id>; one row for every region a wing in one of the theatre's groups flies its mission in at the hour",
    columns: &[THEATRE],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The hour is refused, naming why, while AirTheatreGroups or AirTheatreMembers is not complete, while AirWings is not complete and a theatre holds a wing, or while a member's group or wing is not recorded",
};

pub static THEATRES_DATASET: Dataset = Dataset {
    descriptor: &THEATRES,
    inputs: &[Input { table: TableId::AirTheatres, columns: &["name"], keyed: false }],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, _| Box::new(Theatres::new()),
};

pub static REGIONS_DATASET: Dataset = Dataset {
    descriptor: &THEATRE_REGIONS,
    inputs: &[
        Input { table: TableId::AirTheatreGroups, columns: &["theatre"], keyed: false },
        Input { table: TableId::AirTheatreMembers, columns: &[], keyed: false },
        Input { table: TableId::AirWings, columns: &["mission_region"], keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, _| Box::new(TheatreRegions::new()),
};

pub static THEATRE_CHOICES: Choices = Choices { dataset: &THEATRES, key: "", label: "name", art: None, group: None, choose: "Choose Air Theatres", find: "Find An Air Theatre", every: None, unset: Unset::Every };

pub const THEATRES_OPTION: OptionSpec = OptionSpec { name: "theatres", label: "Air Theatres", kind: OptionKind::Rows(&THEATRE_CHOICES) };

const UNNAMED: &str = "The air theatre's name is not recorded";
const NO_THEATRE_REGIONS: &str = "This view reads no regions of the air theatres (air.theatre-regions).";

pub fn regions_of_chosen(options: &Options, beside: &Beside<'_>) -> Result<Option<BTreeSet<u32>>, widget_data::missing::Missing> {
    let chosen: BTreeSet<u64> = options.rows(THEATRES_OPTION.name).iter().filter_map(|key| key.parse::<u64>().ok()).collect();
    if chosen.is_empty() {
        return Ok(None);
    }
    let state = match beside.of(&THEATRE_REGIONS) {
        None => return Err(NO_THEATRE_REGIONS.into()),
        Some(Side::Without(why)) => return Err(why.clone()),
        Some(Side::Read(state)) => state,
    };
    if let Some(why) = &state.missing {
        return Err(why.clone());
    }
    Ok(Some(
        state
            .table
            .rows()
            .iter()
            .filter_map(|row| {
                let (theatre, region) = row.key.as_str().split_once('/')?;
                chosen.contains(&theatre.parse::<u64>().ok()?).then(|| region.parse::<u32>().ok()).flatten()
            })
            .collect(),
    ))
}

pub struct Theatres {
    shown: Shown<u64>,
    field: usize,
    stale: bool,
}

impl Default for Theatres {
    fn default() -> Self {
        Self::new()
    }
}

impl Theatres {
    pub fn new() -> Self {
        Self { shown: Shown::new(vec![Column::new(THEATRE_NAME.key, THEATRE_NAME.label)]), field: fold::column(TableId::AirTheatres, "name"), stale: true }
    }

    fn set(&mut self, table: &dataset::fold::In<'_>, slot: u32, key: u128) {
        let id = key as u64;
        let name = match table.text(self.field, slot).map(|bytes| display_text(bytes, "Air theatre name")) {
            Some(Ok(Some(name))) => Text::new(name).map_or_else(|_| TextValue::NotRecorded(reason(UNNAMED)), TextValue::Known),
            Some(Err(why)) => TextValue::NotRecorded(reason(&why)),
            Some(Ok(None)) | None => TextValue::NotRecorded(reason(UNNAMED)),
        };
        self.shown.set(id, RowKey::new(Arc::from(id.to_string())), vec![Cell::Text(name)]);
    }
}

impl Fold for Theatres {
    fn hour(&mut self, at: &Hour<'_>) {
        let table = at.input(0);
        if !table.complete() {
            if !self.stale || !self.shown.is_missing() || table.moved {
                self.shown.clear();
                self.stale = true;
                self.shown.populate(Population::default());
                self.shown.refuse(Some(widget_data::missing::Missing::from(table.refused("Air theatres are"))));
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
                self.shown.remove(key as u64);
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

pub struct TheatreRegions {
    shown: Shown<u128>,
    theatre_field: usize,
    region_field: usize,
    held: BTreeSet<(u64, u32)>,
    stale: bool,
}

impl Default for TheatreRegions {
    fn default() -> Self {
        Self::new()
    }
}

impl TheatreRegions {
    pub fn new() -> Self {
        Self {
            shown: Shown::new(vec![Column::new(THEATRE.key, THEATRE.label).format(Format::Integer)]),
            theatre_field: fold::column(TableId::AirTheatreGroups, "theatre"),
            region_field: fold::column(TableId::AirWings, "mission_region"),
            held: BTreeSet::new(),
            stale: true,
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.held.clear();
        self.stale = true;
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
    }

    fn pairs(&self, at: &Hour<'_>) -> Result<BTreeSet<(u64, u32)>, String> {
        let (groups, members, wings) = (at.input(0), at.input(1), at.input(2));
        let theatre_of: HashMap<u64, u64> = groups.rows().into_iter().filter_map(|(slot, key)| Some((key as u64, u64::try_from(groups.number(self.theatre_field, slot)?).ok()?))).collect();
        let mut pairs = BTreeSet::new();
        for (_, key) in members.rows() {
            let (group, wing) = ((key >> 64) as u64, key as u64);
            let theatre = theatre_of.get(&group).ok_or("An air theatre member's group is not recorded at this hour")?;
            let slot = wings.find(u128::from(wing)).ok_or("An air theatre member's wing is not recorded at this hour")?;
            if let Some(region) = wings.number(self.region_field, slot).and_then(|region| u32::try_from(region).ok()) {
                pairs.insert((*theatre, region));
            }
        }
        Ok(pairs)
    }
}

impl Fold for TheatreRegions {
    fn hour(&mut self, at: &Hour<'_>) {
        let (groups, members, wings) = (at.input(0), at.input(1), at.input(2));
        let incomplete = [(&groups, TableId::AirTheatreGroups), (&members, TableId::AirTheatreMembers)]
            .into_iter()
            .chain((!members.rows().is_empty()).then_some((&wings, TableId::AirWings)))
            .find(|(input, _)| !input.complete())
            .map(|(input, _)| input.refused("The regions of the air theatres are"));
        if let Some(why) = incomplete {
            if !self.stale || !self.shown.is_missing() || groups.moved || members.moved || wings.moved {
                self.refuse(why);
            }
            return;
        }
        if !self.stale && groups.quiet() && members.quiet() && wings.quiet() {
            return;
        }
        let pairs = match self.pairs(at) {
            Ok(pairs) => pairs,
            Err(why) => {
                self.refuse(why);
                return;
            }
        };
        if self.stale {
            self.shown.clear();
            self.shown.refuse(None);
            self.held.clear();
            self.stale = false;
        }
        let id = |theatre: u64, region: u32| (u128::from(theatre) << 32) | u128::from(region);
        for &(theatre, region) in self.held.difference(&pairs) {
            self.shown.remove(id(theatre, region));
        }
        for &(theatre, region) in pairs.difference(&self.held) {
            let cell = i64::try_from(theatre).map_or_else(|_| Value::NotRecorded(reason("The air theatre id does not fit a number")), |theatre| Value::known(Fixed::from(theatre)));
            self.shown.set(id(theatre, region), RowKey::new(Arc::from(format!("{theatre}/{region}"))), vec![Cell::Value(cell)]);
        }
        self.held = pairs;
        self.shown.populate(Population::default());
    }

    fn gap(&mut self, why: &str) {
        self.refuse(why.to_owned());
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
