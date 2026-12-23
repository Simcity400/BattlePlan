use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::country_series::{CountrySeries, Key, Part};
use dataset::fold::{self, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::stream::{Dark, Kind, Reading, Stream, StreamDataset};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape};
use replay_data::rows::TableId;
use views::series::part_key;

pub(crate) const ARMY_PART: u32 = 0;
pub(crate) const NAVY_PART: u32 = 1;
pub(crate) const AIR_PART: u32 = 2;

const Q15_DENOMINATOR: i128 = 32_768;
const FIXED5_SCALE: i128 = 100_000;

pub const ABSENT: &str = "Experience was not recorded for this country at this hour";
const EXPERIENCE_OVERFLOW: &str = "Recorded experience exceeds the representable range";

pub(crate) const ARMY_COL: ColumnSpec = ColumnSpec::new(
    "army",
    CellKind::Value,
    "The country's banked army experience in points, converted from recorded Q15 (1/32,768) to hundred-thousandths of a point",
)
.label("Army")
.decimals(5);

pub(crate) const NAVY_COL: ColumnSpec = ColumnSpec::new(
    "navy",
    CellKind::Value,
    "The country's banked navy experience in points, converted from recorded Q15 (1/32,768) to hundred-thousandths of a point",
)
.label("Navy")
.decimals(5);

pub(crate) const AIR_COL: ColumnSpec = ColumnSpec::new(
    "air",
    CellKind::Value,
    "The country's banked air experience in points, converted from recorded Q15 (1/32,768) to hundred-thousandths of a point",
)
.label("Air")
.decimals(5);

pub static EXPERIENCE: Descriptor = Descriptor {
    name: "land.experience",
    version: 1,
    title: "Army, navy and air experience by country",
    shape: Shape::Series,
    key: "(slot << 32) | part: the holder's slot (the slot of world.countries' TAG#slot rows) and the branch part (0 army, 1 navy, 2 air)",
    columns: &[ARMY_COL, NAVY_COL, AIR_COL],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "A branch experience figure the recording does not hold or that overflows is not recorded with its reason; a country without a row is absent from the hour, never zero; the hour is dark while CountryExperience is not complete or who holds each tag is not known",
};

pub const SERIES: CountrySeries = CountrySeries {
    descriptor: &EXPERIENCE,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::CountryExperience, columns: &["army_raw", "navy_raw", "air_raw"], keyed: false },
    ],
    key: Key::Object,
    parts: &[
        Part::new("army_raw", "Army experience was not recorded").map(points),
        Part::new("navy_raw", "Navy experience was not recorded").map(points),
        Part::new("air_raw", "Air experience was not recorded").map(points),
    ],
    holders_first: false,
    absent: ABSENT,
    skip: &[],
};

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &EXPERIENCE,
    inputs: SERIES.inputs,
    kind: Kind::Series,
    seed: Seed::HourBefore,
    open: |_, _| Box::new(Experience::new()),
    stored: dataset::Stored::Rows(|_| SERIES),
};

pub(crate) fn q15_to_points(raw: i64) -> Option<i64> {
    let scaled = i128::from(raw) * FIXED5_SCALE / Q15_DENOMINATOR;
    i64::try_from(scaled).ok()
}

fn points(raw: i64) -> Result<i64, &'static str> {
    q15_to_points(raw).ok_or(EXPERIENCE_OVERFLOW)
}

fn read_triple(rows: &In<'_>, army_col: usize, navy_col: usize, air_col: usize, row: u32) -> [Reading; 3] {
    let [army, navy, air] = SERIES.parts else { unreachable!("experience charts three parts") };
    [army.reading(rows.number(army_col, row), || None), navy.reading(rows.number(navy_col, row), || None), air.reading(rows.number(air_col, row), || None)]
}

pub struct Experience {
    out: SeriesOut,
    holding: Holding,
    readings: HashMap<u32, [Reading; 3]>,
    stale: bool,
    army_col: usize,
    navy_col: usize,
    air_col: usize,
}

impl Default for Experience {
    fn default() -> Self {
        Self::new()
    }
}

impl Experience {
    pub fn new() -> Self {
        Self {
            out: SeriesOut::new(ABSENT),
            holding: Holding::default(),
            readings: HashMap::new(),
            stale: false,
            army_col: fold::column(TableId::CountryExperience, "army_raw"),
            navy_col: fold::column(TableId::CountryExperience, "navy_raw"),
            air_col: fold::column(TableId::CountryExperience, "air_raw"),
        }
    }

    fn held(&self, slot: u32) -> Option<&[Reading; 3]> {
        if !self.holding.held(slot) {
            return None;
        }
        self.holding.ids_of_slot(slot).find_map(|id| self.readings.get(&id))
    }

    fn emit_slot(&mut self, slot: u32) {
        let keys = [
            part_key(u64::from(slot), ARMY_PART),
            part_key(u64::from(slot), NAVY_PART),
            part_key(u64::from(slot), AIR_PART),
        ];
        match self.held(slot).cloned() {
            Some(readings) => {
                for (key, reading) in keys.into_iter().zip(readings) {
                    self.out.set(key, reading);
                }
            }
            None => {
                for key in keys {
                    self.out.gone(key);
                }
            }
        }
    }
}

impl Stream for Experience {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        let rekeyed = self.holding.update(&at.input(0), &at.input(1));
        let rows = at.input(2);
        let mut ids: BTreeSet<u32> = BTreeSet::new();
        let mut rebuilt = false;

        if !rows.complete() {
            self.readings.clear();
            self.stale = true;
            self.out.dark(Dark::Blind(Arc::from(rows.refusal())));
            return;
        }
        if rows.whole || self.stale {
            self.readings = rows
                .rows()
                .into_iter()
                .map(|(row, key)| (key as u32, read_triple(&rows, self.army_col, self.navy_col, self.air_col, row)))
                .collect();
            self.stale = false;
            rebuilt = true;
        } else {
            for &(_, key) in rows.deleted() {
                self.readings.remove(&(key as u32));
                ids.insert(key as u32);
            }
            for (row, key) in rows.touched() {
                self.readings.insert(key as u32, read_triple(&rows, self.army_col, self.navy_col, self.air_col, row));
                ids.insert(key as u32);
            }
        }

        if let Some(why) = self.holding.refused() {
            self.out.dark(Dark::Blind(Arc::from(why)));
            return;
        }

        let lit = self.out.lit();
        if lit || rebuilt {
            let live: BTreeSet<u32> = self
                .readings
                .keys()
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
        self.readings.clear();
        self.stale = false;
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
