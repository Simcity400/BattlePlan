use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::stream::{Dark, Kind, Reading, Stream, StreamDataset};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, handover};
use replay_data::rows::{ProducedValueRow, TableId};

pub const ABSENT: &str = "ProducedValues holds no country total for this country at this hour";

pub const IC: ColumnSpec = ColumnSpec::new("ic", CellKind::Value, "Cumulative factory IC put into equipment production (excluding ship refits) since recording start (ProducedValues.ic_without_refits on WHOLE), five decimals")
    .label("Factory IC")
    .decimals(5)
    .unit("IC");

pub static PRODUCED: Descriptor = Descriptor {
    name: "production.produced",
    version: 1,
    title: "Equipment produced by country",
    shape: Shape::Series,
    key: "The slot holding the country's id (matching #slot in world.holders and world.countries); a country whose id no slot holds is not shown",
    columns: &[IC],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "A country's total that the recording does not hold is not recorded with the recorded reason from ProducedValues.ic_without_refits_reason; a country without a WHOLE row is absent from the hour, never zero; the hour is dark while ProducedValues is not complete or who holds each tag is not known",
};

const FIELDS: [&str; 2] = ["ic_without_refits", "ic_without_refits_reason"];

const INPUTS: [Input; 3] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::ProducedValues, columns: &FIELDS, keyed: false },
];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &PRODUCED,
    inputs: &INPUTS,
    kind: Kind::Series,
    seed: Seed::HourBefore,
    open: |_, _| Box::new(Produced::new()),
};

fn unknown_reason(code: u8) -> &'static str {
    match code {
        ProducedValueRow::UNITS_INEXACT => "A production line left a delivery out of its count",
        ProducedValueRow::SPENDING_UNAVAILABLE => "The factory IC a line applied was not recorded",
        ProducedValueRow::LOST_OUTPUT => "A production line went without its final count",
        ProducedValueRow::MISSED_PUBLICATION => "Production was not read at some hours",
        ProducedValueRow::TYPE_NOT_RECORDED => "Designs whose type was not recorded hold output",
        ProducedValueRow::ROCKET_TABLE_UNAVAILABLE => "Rocket site output was not recorded then",
        ProducedValueRow::ROCKET_INPUT_INEXACT => "Rocket site output was not counted exactly",
        ProducedValueRow::ROCKET_OWNER_UNREADABLE => "Rocket site output of an unknown country was recorded",
        ProducedValueRow::OUT_OF_RANGE => "The amount is too large to show exactly",
        _ => "Production was not recorded for this country then",
    }
}

#[derive(Clone)]
enum Entry {
    Value(i64),
    Missing(Arc<str>),
}

pub struct Produced {
    out: SeriesOut,
    holding: Holding,
    value_col: usize,
    reason_col: usize,
    readings: HashMap<u32, Entry>,
}

impl Produced {
    fn new() -> Self {
        Self {
            out: SeriesOut::new(ABSENT),
            holding: Holding::default(),
            value_col: fold::column(TableId::ProducedValues, "ic_without_refits"),
            reason_col: fold::column(TableId::ProducedValues, "ic_without_refits_reason"),
            readings: HashMap::new(),
        }
    }

    fn read_row(&self, rows: &In<'_>, slot: u32) -> Entry {
        if let Some(value) = rows.number(self.value_col, slot) {
            return Entry::Value(value);
        }
        let code = rows.number(self.reason_col, slot).and_then(|c| u8::try_from(c).ok()).unwrap_or(ProducedValueRow::NOT_RECORDED);
        Entry::Missing(Arc::from(unknown_reason(code)))
    }

    fn is_country_whole(key: u128) -> Option<u32> {
        let country = (key >> 32) as u32;
        let archetype = key as u32;
        (country != ProducedValueRow::CLOCK && archetype == ProducedValueRow::WHOLE).then_some(country)
    }

    fn held(&self, slot: u32) -> Option<Reading> {
        if !self.holding.held(slot) {
            return None;
        }
        let mut sum: Option<i128> = None;
        for id in self.holding.ids_of_slot(slot) {
            match self.readings.get(&id) {
                Some(Entry::Value(v)) => sum = Some(sum.unwrap_or(0) + i128::from(*v)),
                Some(Entry::Missing(why)) => return Some(Reading::Missing(Arc::clone(why))),
                None => {}
            }
        }
        sum.map(|total| i64::try_from(total).map_or_else(|_| Reading::Missing(Arc::from(unknown_reason(ProducedValueRow::OUT_OF_RANGE))), Reading::Value))
    }
}

impl Stream for Produced {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        let rekeyed = self.holding.update(&at.input(0), &at.input(1));
        let rows = at.input(2);
        if !rows.complete() {
            self.out.dark(Dark::Blind(Arc::from(rows.refusal(TableId::ProducedValues))));
            return;
        }
        if let Some(why) = self.holding.refused() {
            self.out.dark(Dark::Blind(Arc::from(why)));
            return;
        }
        let listing = self.out.lit() || rows.whole;
        let mut ids: BTreeSet<u32> = BTreeSet::new();
        if listing {
            self.readings.clear();
            for (slot, key) in rows.rows() {
                if let Some(country) = Self::is_country_whole(key) {
                    self.readings.insert(country, self.read_row(&rows, slot));
                }
            }
        } else {
            for &(_, key) in rows.deleted() {
                if let Some(country) = Self::is_country_whole(key) {
                    self.readings.remove(&country);
                    ids.insert(country);
                }
            }
            for (slot, key) in rows.touched() {
                if let Some(country) = Self::is_country_whole(key) {
                    self.readings.insert(country, self.read_row(&rows, slot));
                    ids.insert(country);
                }
            }
        }
        let slots: BTreeSet<u32> = if listing {
            let all: BTreeSet<u32> = self.readings.keys().flat_map(|&id| self.holding.slots_of_id(id)).filter(|&slot| self.holding.held(slot)).collect();
            let gone: Vec<u64> = self.out.keys().filter(|key| u32::try_from(*key).is_ok_and(|slot| !all.contains(&slot))).collect();
            for key in gone {
                self.out.gone(key);
            }
            all
        } else {
            ids.iter().flat_map(|&id| self.holding.slots_of_id(id)).chain(rekeyed).collect()
        };
        for slot in slots {
            match self.held(slot) {
                Some(reading) => self.out.set(u64::from(slot), reading),
                None => self.out.gone(u64::from(slot)),
            }
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.holding = Holding::default();
        self.readings.clear();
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
