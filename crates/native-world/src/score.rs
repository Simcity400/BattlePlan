use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::country_series::{CountrySeries, Key, Part, Reasons};
use dataset::fold::{self, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::stream::{Dark, Kind, Reading, Stream, StreamDataset};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape};
use replay_data::rows::{CountryGameScoreRow, TableId};
use views::series::part_key;

pub const ABSENT: &str = "CountryGameScores holds no row for this country at this hour";

pub const PART_TOTAL: u32 = 0;
pub const PART_ARMY: u32 = 1;
pub const PART_NAVY: u32 = 2;
pub const PART_AIR: u32 = 3;
pub const PART_INDUSTRY: u32 = 4;
pub const PART_LAND: u32 = 5;

const fn part_col(key: &'static str, label: &'static str, meaning: &'static str) -> ColumnSpec {
    ColumnSpec::new(key, CellKind::Value, meaning).label(label).unit("points").decimals(5)
}

pub const PARTS: [ColumnSpec; 6] = [
    part_col("total", "Total score", "The country's total game score in points; the recording holds hundred-thousandths of a point"),
    part_col("army", "Army", "The country's army game score in points; the recording holds hundred-thousandths of a point"),
    part_col("navy", "Navy", "The country's navy game score in points; the recording holds hundred-thousandths of a point"),
    part_col("air", "Air", "The country's air game score in points; the recording holds hundred-thousandths of a point"),
    part_col("industry", "Industry", "The country's industry game score in points; the recording holds hundred-thousandths of a point"),
    part_col("land", "Land", "The country's land game score in points; the recording holds hundred-thousandths of a point"),
];

pub const TOTAL: ColumnSpec = PARTS[0];

const FIELDS: [&str; 12] = ["total", "army", "navy", "air", "industry", "land", "total_reason", "army_reason", "navy_reason", "air_reason", "industry_reason", "land_reason"];
const fn part(value: &'static str, reason: &'static str, missing: &'static str) -> Part {
    Part::new(value, missing).reasons(Reasons { column: reason, texts: &CountryGameScoreRow::REASONS })
}

pub static SCORE: Descriptor = Descriptor {
    name: "world.score",
    version: 5,
    title: "Game score by country",
    shape: Shape::Series,
    key: "Composite (slot << 32) | part where slot holds the country's id (matching world.countries' TAG#slot rows) and part is 0 total, 1 army, 2 navy, 3 air, 4 industry, 5 land; a score whose id no slot holds is not shown",
    columns: &PARTS,
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "A score the recording does not hold is not recorded with the recording's reason; a country without a row is absent from the hour, never zero; the hour is dark while CountryGameScores is incomplete or who holds each tag is not known",
};

pub const SERIES: CountrySeries = CountrySeries {
    descriptor: &SCORE,
    inputs: &[HOLDER_TABLES[0], HOLDER_TABLES[1], Input { table: TableId::CountryGameScores, columns: &FIELDS, keyed: false }],
    key: Key::Object,
    parts: &[
        part("total", "total_reason", "The total score was not recorded"),
        part("army", "army_reason", "The army score was not recorded"),
        part("navy", "navy_reason", "The navy score was not recorded"),
        part("air", "air_reason", "The air score was not recorded"),
        part("industry", "industry_reason", "The industry score was not recorded"),
        part("land", "land_reason", "The land score was not recorded"),
    ],
    holders_first: false,
    absent: ABSENT,
    skip: &[],
};

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &SCORE,
    inputs: SERIES.inputs,
    kind: Kind::Series,
    seed: Seed::HourBefore,
    open: |_, _| Box::new(ScoreSeries::new()),
};

struct ScoreSeries {
    out: SeriesOut,
    fields: [usize; 12],
    holding: Holding,
    readings: HashMap<u32, [Reading; 6]>,
}

impl ScoreSeries {
    fn new() -> Self {
        Self {
            out: SeriesOut::new(ABSENT),
            fields: FIELDS.map(|f| fold::column(TableId::CountryGameScores, f)),
            holding: Holding::default(),
            readings: HashMap::new(),
        }
    }

    fn read_row(&self, rows: &In<'_>, slot: u32) -> [Reading; 6] {
        std::array::from_fn(|at| SERIES.parts[at].reading(rows.number(self.fields[at], slot), || rows.number(self.fields[at + 6], slot)))
    }

    fn held(&self, slot: u32) -> Option<&[Reading; 6]> {
        if !self.holding.held(slot) {
            return None;
        }
        self.holding.ids_of_slot(slot).find_map(|id| self.readings.get(&id))
    }

    fn write_slot(&mut self, slot: u32) {
        match self.held(slot).cloned() {
            Some(parts) => {
                for (at, reading) in parts.into_iter().enumerate() {
                    self.out.set(part_key(u64::from(slot), u32::try_from(at).unwrap_or(0)), reading);
                }
            }
            None => {
                for part in 0..6u32 {
                    self.out.gone(part_key(u64::from(slot), part));
                }
            }
        }
    }
}

impl Stream for ScoreSeries {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        let rekeyed = self.holding.update(&at.input(0), &at.input(1));
        let rows = at.input(2);
        if !rows.complete() {
            self.out.dark(Dark::Blind(Arc::from(rows.refusal(TableId::CountryGameScores))));
            return;
        }
        if let Some(why) = self.holding.refused() {
            self.out.dark(Dark::Blind(Arc::from(why)));
            return;
        }
        let mut ids: BTreeSet<u32> = BTreeSet::new();
        let listing = self.out.lit() || rows.whole;
        if listing {
            self.readings = rows.rows().into_iter().map(|(slot, key)| (key as u32, self.read_row(&rows, slot))).collect();
        } else {
            for &(_, key) in rows.deleted() {
                self.readings.remove(&(key as u32));
                ids.insert(key as u32);
            }
            for (slot, key) in rows.touched() {
                let reading = self.read_row(&rows, slot);
                self.readings.insert(key as u32, reading);
                ids.insert(key as u32);
            }
        }
        let slots: BTreeSet<u32> = if listing {
            let all: BTreeSet<u32> = self.readings.keys().flat_map(|&id| self.holding.slots_of_id(id)).filter(|&slot| self.holding.held(slot)).collect();
            let gone: Vec<u64> = self.out.keys().filter(|key| !all.contains(&((*key >> 32) as u32))).collect();
            for key in gone {
                self.out.gone(key);
            }
            all
        } else {
            ids.iter().flat_map(|&id| self.holding.slots_of_id(id)).chain(rekeyed).collect()
        };
        for slot in slots {
            self.write_slot(slot);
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
}
