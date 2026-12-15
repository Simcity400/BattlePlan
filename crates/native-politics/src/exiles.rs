use std::collections::{BTreeSet, HashMap};

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, Shown, State, TAG};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column};
use widget_data::{Bound, Fixed, Format, NumberFormat, Percent, Text, TextValue, Value};

pub static EXILES: Descriptor = Descriptor {
    name: "politics.exiles",
    version: 1,
    title: "Governments in exile",
    shape: Shape::Table,
    key: "The exiled country's tag and recorded slot (TAG#slot); one row for every slot holding a tag with a recorded exile host above zero at the hour",
    columns: &[
        NAME,
        PAINT,
        ART,
        TAG,
        ColumnSpec::new(
            "host",
            CellKind::Text,
            "The host country's name at the hour, from the recording's own content and identities; the recorded host country id with the reason when the host has no identity",
        )
        .label("Host"),
        ColumnSpec::new("host-art", CellKind::Art, "The host country's recorded flag chain at the hour").label("Host Flag"),
        ColumnSpec::new("host-tag", CellKind::Text, "The host country's tag at the hour; empty when the host has no identity").label("Host Tag"),
        ColumnSpec::new("legitimacy", CellKind::Value, "Exile legitimacy in percentage points (recorded in hundred-thousandths)")
            .label("Legitimacy")
            .decimals(5)
            .unit("%"),
        ColumnSpec::new("manpower", CellKind::Value, "Exile manpower available").label("Manpower"),
        ColumnSpec::new("manpower-cap", CellKind::Value, "Exile manpower cap").label("Manpower Cap"),
        ColumnSpec::new("air-crews", CellKind::Value, "Deployed exile air crews").label("Air Crews"),
        ColumnSpec::new("leaders", CellKind::Value, "Exile army leaders").label("Army Leaders"),
        ColumnSpec::new("read-hour", CellKind::Value, "The game hour the recording last read this country's exile figures (CountryStabilityInputs is read a share of countries at a time), from the recording's slice reads; not recorded naming why when that hour is not known").label("Resources Last Read"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or CountryStabilityInputs is not complete; countries whose exile host is not recorded are counted in the population refusal; a host without identity keeps its recorded id with the reason; each figure not recorded keeps its own reason",
};

const STABILITY_FIELDS: [&str; 5] = ["exile_host", "exile_legitimacy", "exile_manpower", "exile_manpower_cap", "exile_leaders"];
const DEPLOYED_FIELDS: [&str; 1] = ["exile_air"];
const SLICE_FIELDS: [&str; 1] = ["sample_hour"];
const STABILITY_TABLE: u32 = TableId::CountryStabilityInputs.index() as u32;

pub static DATASET: Dataset = Dataset {
    descriptor: &EXILES,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::CountryStabilityInputs, columns: &STABILITY_FIELDS, keyed: false },
        Input { table: TableId::CountryDeployedManpower, columns: &DEPLOYED_FIELDS, keyed: false },
        Input { table: TableId::SliceReads, columns: &SLICE_FIELDS, keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Exiles::new(), facts, DATASET.inputs),
};

const UNPLACED_WHY: &str = "Some governments in exile could not be placed on a country because who holds a tag is not known at this hour";
const HOST_NO_IDENTITY: &str = "The host has no identity at this hour";
const LEGITIMACY_NOT_RECORDED: &str = "Exile legitimacy was not recorded at this hour";
const MANPOWER_NOT_RECORDED: &str = "Exile manpower was not recorded at this hour";
const MANPOWER_CAP_NOT_RECORDED: &str = "Exile manpower cap was not recorded at this hour";
const AIR_CREWS_NOT_RECORDED: &str = "Exile deployed air crews were not recorded at this hour";
const LEADERS_NOT_RECORDED: &str = "Exile army leaders were not recorded at this hour";
const READ_HOUR_NOT_RECORDED: &str = "The hour this country's exile figures were read was not recorded";
const FIGURES: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StabilityReading {
    host: Option<i32>,
    legitimacy: Option<i64>,
    manpower: Option<i32>,
    cap: Option<i32>,
    leaders: Option<i32>,
}

impl StabilityReading {
    fn exiled_host(self) -> Option<u32> {
        self.host.filter(|&host| host > 0).map(|host| host as u32)
    }
}

fn columns() -> Vec<Column> {
    EXILES
        .columns
        .iter()
        .map(|c| match c.key {
            "legitimacy" => Column::new(c.key, c.label).format(Format::Number(NumberFormat::new(0).percent(Percent::Points))),
            _ if c.kind == CellKind::Value => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

fn int_cell(value: Option<i32>, why: &str) -> Cell {
    Cell::Value(match value {
        Some(v) => Value::known(Fixed::from(i64::from(v))),
        None => Value::NotRecorded(reason(why)),
    })
}

fn legitimacy_cell(value: Option<i64>) -> Cell {
    Cell::Value(match value {
        Some(raw) => Value::known(Fixed::from_i64(raw, 5).expect("scale 5 is within range")),
        None => Value::NotRecorded(reason(LEGITIMACY_NOT_RECORDED)),
    })
}

fn host_cells(host_id: u32, holders: &Holders) -> (Cell, Cell, Cell) {
    if let Some(country) = holders.holding().slots_of_id(host_id).find_map(|slot| holders.country(slot)) {
        return (country.cells[0].clone(), country.cells[2].clone(), country.cells[3].clone());
    }
    let why = reason(HOST_NO_IDENTITY);
    let text = match Text::new(host_id.to_string()) {
        Ok(text) => TextValue::Partial { text, reason: why, bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(why),
    };
    (Cell::Text(text), Cell::Empty, Cell::Empty)
}

pub struct Exiles {
    shown: Shown<u32>,
    stability: HashMap<u32, StabilityReading>,
    deployed_air: HashMap<u32, Option<i32>>,
    stability_fields: [usize; 5],
    deployed_field: usize,
    deployed_refusal: Option<String>,
    read_hours: HashMap<u32, Option<i32>>,
    slice_field: usize,
    slice_refusal: Option<String>,
    refused: bool,
    population: Option<Population>,
    seen: u64,
}

impl Default for Exiles {
    fn default() -> Self {
        Self::new()
    }
}

impl Exiles {
    pub fn new() -> Self {
        Self {
            shown: Shown::new(columns()),
            stability: HashMap::new(),
            deployed_air: HashMap::new(),
            stability_fields: STABILITY_FIELDS.map(|f| fold::column(TableId::CountryStabilityInputs, f)),
            deployed_field: fold::column(TableId::CountryDeployedManpower, DEPLOYED_FIELDS[0]),
            deployed_refusal: None,
            read_hours: HashMap::new(),
            slice_field: fold::column(TableId::SliceReads, SLICE_FIELDS[0]),
            slice_refusal: None,
            refused: false,
            population: None,
            seen: u64::MAX,
        }
    }

    fn read_stability(&self, at: &fold::In<'_>, slot: u32) -> StabilityReading {
        StabilityReading {
            host: at.number(self.stability_fields[0], slot).map(|v| v as i32),
            legitimacy: at.number(self.stability_fields[1], slot),
            manpower: at.number(self.stability_fields[2], slot).map(|v| v as i32),
            cap: at.number(self.stability_fields[3], slot).map(|v| v as i32),
            leaders: at.number(self.stability_fields[4], slot).map(|v| v as i32),
        }
    }

    fn compute_population(&self, holders: &Holders) -> Population {
        let holding = holders.holding();
        let mut missing_hosts = 0u32;
        let mut unplaced = 0i64;
        let mut seen: BTreeSet<u32> = BTreeSet::new();
        for (&id, reading) in &self.stability {
            if reading.host.is_none() {
                missing_hosts = missing_hosts.saturating_add(1);
                continue;
            }
            if reading.exiled_host().is_none() {
                continue;
            }
            let mut slots = holding.slots_of_id(id).filter(|&s| holding.held(s)).peekable();
            if slots.peek().is_none() {
                unplaced += 1;
            }
            seen.extend(slots);
        }
        for slot in seen {
            let matching = holding
                .ids_of_slot(slot)
                .filter(|id| self.stability.get(id).and_then(|r| r.exiled_host()).is_some())
                .count();
            unplaced += i64::try_from(matching.saturating_sub(1)).unwrap_or(0);
        }
        let host_why = (missing_hosts > 0).then(|| format!("{missing_hosts} countries' exile hosts are not recorded at this hour"));
        let holder_why = holding.unresolved().map(|_| UNPLACED_WHY.to_owned());
        let refused = match (host_why, holder_why) {
            (Some(a), Some(b)) => Some(reason(&format!("{a}; {b}"))),
            (Some(a), None) | (None, Some(a)) => Some(reason(&a)),
            (None, None) => None,
        };
        Population { refused, unplaced: u32::try_from(unplaced).unwrap_or(u32::MAX), breakdown: None }
    }

    fn air_cell(&self, slot: u32) -> Cell {
        if let Some(why) = &self.deployed_refusal {
            return Cell::Value(Value::NotRecorded(reason(why)));
        }
        int_cell(self.deployed_air.get(&slot).copied().flatten(), AIR_CREWS_NOT_RECORDED)
    }

    fn read_hour_cell(&self, id: u32) -> Cell {
        if let Some(why) = &self.slice_refusal {
            return Cell::Value(Value::NotRecorded(reason(why)));
        }
        int_cell(self.read_hours.get(&id).copied().flatten(), READ_HOUR_NOT_RECORDED)
    }

    fn row(&mut self, slot: u32, whole: bool, holders: &Holders) {
        let reading = holders
            .holding()
            .ids_of_slot(slot)
            .find_map(|id| self.stability.get(&id).and_then(|r| Some((id, r.exiled_host()?, *r))));
        let (Some((id, host_id, reading)), Some(country)) = (reading, holders.country(slot)) else {
            self.shown.remove(slot);
            return;
        };
        let (host_name, host_art, host_tag) = host_cells(host_id, holders);
        let values = [
            host_name,
            host_art,
            host_tag,
            legitimacy_cell(reading.legitimacy),
            int_cell(reading.manpower, MANPOWER_NOT_RECORDED),
            int_cell(reading.cap, MANPOWER_CAP_NOT_RECORDED),
            self.air_cell(slot),
            int_cell(reading.leaders, LEADERS_NOT_RECORDED),
            self.read_hour_cell(id),
        ];
        if whole || !self.shown.has(slot) {
            let mut cells = Vec::with_capacity(FIGURES + values.len());
            cells.extend(country.cells.iter().cloned());
            cells.extend(values);
            self.shown.set(slot, country.key.clone(), cells);
        } else {
            for (offset, cell) in values.into_iter().enumerate() {
                self.shown.set_cell(slot, FIGURES + offset, cell);
            }
        }
    }
}

impl Fold for Exiles {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let (holders, stability, deployed, slices) = (at.input(0), at.input(2), at.input(3), at.input(4));
        let rekeyed = held.changed();
        let mut touched: BTreeSet<u32> = BTreeSet::new();
        let mut counted = holding.version() != self.seen;
        self.seen = holding.version();
        let mut all = stability.whole || stability.moved || held.renamed() || !rekeyed.is_empty();
        if stability.whole {
            self.stability = stability.rows().into_iter().map(|(slot, key)| (key as u32, self.read_stability(&stability, slot))).collect();
            counted = true;
        } else {
            for &(_, key) in stability.deleted() {
                let id = key as u32;
                counted |= self.stability.remove(&id).is_some();
                touched.extend(holding.slots_of_id(id));
            }
            for (slot, key) in stability.touched() {
                let id = key as u32;
                let reading = self.read_stability(&stability, slot);
                if self.stability.insert(id, reading) == Some(reading) {
                    continue;
                }
                counted = true;
                touched.extend(holding.slots_of_id(id));
            }
        }
        let next_deployed_refusal = (!deployed.complete()).then(|| deployed.refusal());
        let deployed_refusal_changed = next_deployed_refusal.as_ref().map(|m| m.as_str()) != self.deployed_refusal.as_deref();
        self.deployed_refusal = next_deployed_refusal.map(String::from);
        if deployed.whole || deployed.moved {
            self.deployed_air = if deployed.complete() {
                deployed.rows().into_iter().map(|(slot, key)| (key as u32, deployed.number(self.deployed_field, slot).map(|v| v as i32))).collect()
            } else {
                HashMap::new()
            };
            all = true;
        } else if deployed.complete() {
            for &(_, key) in deployed.deleted() {
                let slot = key as u32;
                if self.deployed_air.remove(&slot).is_some() {
                    touched.insert(slot);
                }
            }
            for (slot, key) in deployed.touched() {
                let country_slot = key as u32;
                let air = deployed.number(self.deployed_field, slot).map(|v| v as i32);
                if self.deployed_air.insert(country_slot, air) != Some(air) {
                    touched.insert(country_slot);
                }
            }
        }
        if deployed_refusal_changed {
            all = true;
        }
        let next_slice_refusal = (!slices.complete()).then(|| slices.refusal());
        if next_slice_refusal.as_ref().map(|m| m.as_str()) != self.slice_refusal.as_deref() {
            self.slice_refusal = next_slice_refusal.map(String::from);
            all = true;
        }
        let hour_of = |row: u32| slices.number(self.slice_field, row).and_then(|v| i32::try_from(v).ok());
        if slices.whole || slices.moved {
            self.read_hours = if slices.complete() {
                slices.rows().into_iter().filter(|&(_, key)| (key >> 32) as u32 == STABILITY_TABLE).map(|(row, key)| (key as u32, hour_of(row))).collect()
            } else {
                HashMap::new()
            };
            all = true;
        } else if slices.complete() {
            for &(_, key) in slices.deleted().iter().filter(|&&(_, key)| (key >> 32) as u32 == STABILITY_TABLE) {
                let id = key as u32;
                if self.read_hours.remove(&id).is_some() {
                    touched.extend(holding.slots_of_id(id));
                }
            }
            for (row, key) in slices.touched().into_iter().filter(|&(_, key)| (key >> 32) as u32 == STABILITY_TABLE) {
                let id = key as u32;
                let read = hour_of(row);
                if self.read_hours.insert(id, read) != Some(read) {
                    touched.extend(holding.slots_of_id(id));
                }
            }
        }
        let why = holding
            .refused()
            .cloned()
            .or_else(|| (!stability.complete()).then(|| stability.refused("Exile status is")));
        if let Some(why) = why {
            if !self.refused || stability.moved || holders.moved {
                self.shown.clear();
                self.shown.populate(Population::default());
                self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
                self.refused = true;
                self.population = None;
            }
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
            all = true;
            counted = true;
        }
        if counted || self.population.is_none() {
            let population = self.compute_population(held);
            self.shown.populate(population.clone());
            self.population = Some(population);
        }
        if all {
            touched.extend(self.shown.ids());
            touched.extend(
                self.stability
                    .iter()
                    .filter(|(_, r)| r.exiled_host().is_some())
                    .flat_map(|(&id, _)| holding.slots_of_id(id)),
            );
        }
        touched.extend(rekeyed);
        for slot in touched {
            self.row(slot, all || rekeyed.contains(&slot), held);
        }
    }

    fn gap(&mut self, why: &str) {
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        *self = Exiles::new();
        shown.clear();
        shown.populate(Population::default());
        shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.shown = shown;
        self.refused = true;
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
