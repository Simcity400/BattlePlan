use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::stream::{Dark, Kind, Reading, Stream, StreamDataset};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, handover};
use replay_data::rows::TableId;
use views::series::part_key;

pub const VALUE_PART: u32 = 0;
pub const CEILING_PART: u32 = 1;

pub const ABSENT: &str = "This country was not recorded at this hour";
const VALUE_NOT_RECORDED: &str = "Command power was not recorded at this hour";
const CEILING_NOT_RECORDED: &str = "Maximum command power was not recorded at this hour";

pub const POINTS: ColumnSpec = ColumnSpec::new(
    "points",
    CellKind::Value,
    "The country's command power in points; the recording holds hundred-thousandths of a point",
)
.label("Command Power")
.unit("Points")
.decimals(5);

pub const MAXIMUM: ColumnSpec = ColumnSpec::new(
    "maximum",
    CellKind::Value,
    "The country's command power ceiling in points; the recording holds hundred-thousandths of a point",
)
.label("Maximum")
.unit("Points")
.decimals(5);

pub static COMMAND_POWER: Descriptor = Descriptor {
    name: "politics.command-power",
    version: 2,
    title: "Command power and maximum by country",
    shape: Shape::Series,
    key: "(slot << 32) | part: the holder's slot (the slot of world.countries' TAG#slot rows) and the part (0 command power, 1 maximum)",
    columns: &[POINTS, MAXIMUM],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "Command power or maximum command power the recording does not hold is not recorded with its reason; a country without a row is absent from the hour, never zero; while only one of Countries or CountryStability is incomplete, the recorded part stays known and the other is not recorded naming the missing table; the hour is dark while who holds each tag is not known or both Countries and CountryStability are incomplete",
};

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &COMMAND_POWER,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::Countries, columns: &["command_power_raw"], keyed: false },
        Input { table: TableId::CountryStability, columns: &["max_command_power"], keyed: false },
    ],
    kind: Kind::Series,
    seed: Seed::HourBefore,
    open: |_, _| Box::new(CommandPower::new()),
    stored: dataset::Stored::Form(dataset::form::Form::new(dataset::form::Shape::Total, dataset::form::Carry::Local, dataset::form::Served::Windows)),
};

fn read_number(rows: &In<'_>, column: usize, row: u32, missing: &str) -> Reading {
    match rows.number(column, row) {
        Some(value) => Reading::Value(value),
        None => Reading::Missing(Arc::from(missing)),
    }
}

pub struct CommandPower {
    out: SeriesOut,
    holding: Holding,
    values: HashMap<u32, Reading>,
    ceilings: HashMap<u32, Reading>,
    countries_stale: bool,
    stability_stale: bool,
    countries_refusal: Option<String>,
    stability_refusal: Option<String>,
    value_col: usize,
    ceiling_col: usize,
}

impl Default for CommandPower {
    fn default() -> Self {
        Self::new()
    }
}

impl CommandPower {
    pub fn new() -> Self {
        Self {
            out: SeriesOut::new(ABSENT),
            holding: Holding::default(),
            values: HashMap::new(),
            ceilings: HashMap::new(),
            countries_stale: false,
            stability_stale: false,
            countries_refusal: None,
            stability_refusal: None,
            value_col: fold::column(TableId::Countries, "command_power_raw"),
            ceiling_col: fold::column(TableId::CountryStability, "max_command_power"),
        }
    }

    fn held_value(&self, slot: u32) -> Option<&Reading> {
        if !self.holding.held(slot) {
            return None;
        }
        self.holding.ids_of_slot(slot).find_map(|id| self.values.get(&id))
    }

    fn held_ceiling(&self, slot: u32) -> Option<&Reading> {
        if !self.holding.held(slot) {
            return None;
        }
        self.holding.ids_of_slot(slot).find_map(|id| self.ceilings.get(&id))
    }

    fn emit_slot(&mut self, slot: u32) {
        let value_key = part_key(u64::from(slot), VALUE_PART);
        let ceiling_key = part_key(u64::from(slot), CEILING_PART);
        if !self.holding.held(slot) {
            self.out.gone(value_key);
            self.out.gone(ceiling_key);
            return;
        }
        let val = self.held_value(slot).cloned();
        let ceil = self.held_ceiling(slot).cloned();
        match (val, self.countries_refusal.as_deref()) {
            (Some(reading), _) => self.out.set(value_key, reading),
            (None, Some(why)) if ceil.is_some() => self.out.set(value_key, Reading::Missing(Arc::from(why))),
            _ => self.out.gone(value_key),
        }
        match (ceil, self.stability_refusal.as_deref()) {
            (Some(reading), _) => self.out.set(ceiling_key, reading),
            (None, Some(why)) if self.held_value(slot).is_some() => self.out.set(ceiling_key, Reading::Missing(Arc::from(why))),
            _ => self.out.gone(ceiling_key),
        }
    }
}

impl Stream for CommandPower {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        let rekeyed = self.holding.update(&at.input(0), &at.input(1));
        let countries = at.input(2);
        let stability = at.input(3);
        let mut ids: BTreeSet<u32> = BTreeSet::new();
        let mut rebuilt = false;

        if !countries.complete() {
            self.values.clear();
            self.countries_stale = true;
        } else if countries.whole || self.countries_stale {
            self.values = countries.rows().into_iter().map(|(row, key)| (key as u32, read_number(&countries, self.value_col, row, VALUE_NOT_RECORDED))).collect();
            self.countries_stale = false;
            rebuilt = true;
        } else {
            for &(_, key) in countries.deleted() {
                self.values.remove(&(key as u32));
                ids.insert(key as u32);
            }
            for (row, key) in countries.touched() {
                self.values.insert(key as u32, read_number(&countries, self.value_col, row, VALUE_NOT_RECORDED));
                ids.insert(key as u32);
            }
        }

        if !stability.complete() {
            self.ceilings.clear();
            self.stability_stale = true;
        } else if stability.whole || self.stability_stale {
            self.ceilings = stability.rows().into_iter().map(|(row, key)| (key as u32, read_number(&stability, self.ceiling_col, row, CEILING_NOT_RECORDED))).collect();
            self.stability_stale = false;
            rebuilt = true;
        } else {
            for &(_, key) in stability.deleted() {
                self.ceilings.remove(&(key as u32));
                ids.insert(key as u32);
            }
            for (row, key) in stability.touched() {
                self.ceilings.insert(key as u32, read_number(&stability, self.ceiling_col, row, CEILING_NOT_RECORDED));
                ids.insert(key as u32);
            }
        }

        let next_countries = (!countries.complete()).then(|| countries.refusal());
        let next_stability = (!stability.complete()).then(|| stability.refusal());
        let refusal_changed = next_countries.as_ref().map(|m| m.as_str()) != self.countries_refusal.as_deref() || next_stability.as_ref().map(|m| m.as_str()) != self.stability_refusal.as_deref();
        self.countries_refusal = next_countries.map(String::from);
        self.stability_refusal = next_stability.map(String::from);

        if let Some(why) = self.holding.refused() {
            self.out.dark(Dark::Blind(Arc::from(why)));
            return;
        }
        if let (Some(c_why), Some(s_why)) = (self.countries_refusal.as_deref(), self.stability_refusal.as_deref()) {
            self.out.dark(Dark::Blind(Arc::from(format!("{c_why}; {s_why}"))));
            return;
        }

        let lit = self.out.lit();
        if lit || rebuilt || refusal_changed {
            let live: BTreeSet<u32> = self
                .values
                .keys()
                .chain(self.ceilings.keys())
                .flat_map(|&id| self.holding.slots_of_id(id))
                .filter(|&slot| self.holding.held(slot))
                .collect();
            let gone: Vec<u64> = self
                .out
                .keys()
                .filter(|&key| {
                    let (slot, _) = views::series::split(key);
                    u32::try_from(slot).is_ok_and(|s| !live.contains(&s))
                })
                .collect();
            for key in gone {
                self.out.gone(key);
            }
            for slot in live {
                self.emit_slot(slot);
            }
            return;
        }

        let slots: BTreeSet<u32> = ids.iter().flat_map(|&id| self.holding.slots_of_id(id)).chain(rekeyed).collect();
        for slot in slots {
            self.emit_slot(slot);
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.holding = Holding::default();
        self.values.clear();
        self.ceilings.clear();
        self.countries_stale = false;
        self.stability_stale = false;
        self.countries_refusal = None;
        self.stability_refusal = None;
        self.out.begin(hour);
        self.out.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.out.export(handover::SERIES, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SERIES])?;
        self.out.import(handover::SERIES, records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.out.changed(handover::SERIES, out)
    }
}
