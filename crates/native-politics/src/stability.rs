use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::country_series::{CountrySeries, Key, Part};
use dataset::fold::{self, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::stream::{Dark, Kind, Reading, Stream, StreamDataset};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape};
use replay_data::rows::TableId;
use views::series::part_key;

pub(crate) const STABILITY_PART: u32 = 0;
pub(crate) const WAR_SUPPORT_PART: u32 = 1;

pub(crate) const GAME_DECIMALS: u8 = 0;

pub const ABSENT: &str = "Stability was not recorded for this country at this hour";

pub(crate) const STABILITY_COL: ColumnSpec = ColumnSpec::new(
    "stability",
    CellKind::Value,
    "The country's stability in percent; the recording holds hundred-thousandths of a fraction (thousandths of a percent)",
)
.label("Stability")
.unit("%")
.decimals(3);

pub(crate) const WAR_SUPPORT_COL: ColumnSpec = ColumnSpec::new(
    "war-support",
    CellKind::Value,
    "The country's war support in percent; the recording holds hundred-thousandths of a fraction (thousandths of a percent)",
)
.label("War Support")
.unit("%")
.decimals(3);

pub static STABILITY: Descriptor = Descriptor {
    name: "politics.stability",
    version: 1,
    title: "Stability and war support by country",
    shape: Shape::Series,
    key: "(slot << 32) | part: the holder's slot (the slot of world.countries' TAG#slot rows) and the part (0 stability, 1 war support)",
    columns: &[STABILITY_COL, WAR_SUPPORT_COL],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "Stability or war support the recording does not hold is not recorded with its reason; a country without a row is absent from the hour, never zero; the hour is dark while CountryStability is not complete or who holds each tag is not known",
};

pub const SERIES: CountrySeries = CountrySeries {
    descriptor: &STABILITY,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::CountryStability, columns: &["stability", "war_support"], keyed: false },
    ],
    key: Key::Object,
    parts: &[Part::new("stability", "Stability was not recorded"), Part::new("war_support", "War support was not recorded")],
    holders_first: false,
    absent: ABSENT,
    skip: &[],
};

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &STABILITY,
    inputs: SERIES.inputs,
    kind: Kind::Series,
    seed: Seed::HourBefore,
    open: |_, _| Box::new(Stability::new()),
    stored: dataset::Stored::Rows(|_| SERIES),
};

fn read_pair(rows: &In<'_>, stab_col: usize, war_col: usize, row: u32) -> (Reading, Reading) {
    let [stability, war_support] = SERIES.parts else { unreachable!("stability charts two parts") };
    (stability.reading(rows.number(stab_col, row), || None), war_support.reading(rows.number(war_col, row), || None))
}

pub struct Stability {
    out: SeriesOut,
    holding: Holding,
    readings: HashMap<u32, (Reading, Reading)>,
    stale: bool,
    stability_col: usize,
    war_support_col: usize,
}

impl Default for Stability {
    fn default() -> Self {
        Self::new()
    }
}

impl Stability {
    pub fn new() -> Self {
        Self {
            out: SeriesOut::new(ABSENT),
            holding: Holding::default(),
            readings: HashMap::new(),
            stale: false,
            stability_col: fold::column(TableId::CountryStability, "stability"),
            war_support_col: fold::column(TableId::CountryStability, "war_support"),
        }
    }

    fn held(&self, slot: u32) -> Option<&(Reading, Reading)> {
        if !self.holding.held(slot) {
            return None;
        }
        self.holding.ids_of_slot(slot).find_map(|id| self.readings.get(&id))
    }

    fn emit_slot(&mut self, slot: u32) {
        let stab_key = part_key(u64::from(slot), STABILITY_PART);
        let war_key = part_key(u64::from(slot), WAR_SUPPORT_PART);
        match self.held(slot).cloned() {
            Some((stab, war)) => {
                self.out.set(stab_key, stab);
                self.out.set(war_key, war);
            }
            None => {
                self.out.gone(stab_key);
                self.out.gone(war_key);
            }
        }
    }
}

impl Stream for Stability {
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
                .map(|(row, key)| (key as u32, read_pair(&rows, self.stability_col, self.war_support_col, row)))
                .collect();
            self.stale = false;
            rebuilt = true;
        } else {
            for &(_, key) in rows.deleted() {
                self.readings.remove(&(key as u32));
                ids.insert(key as u32);
            }
            for (row, key) in rows.touched() {
                self.readings.insert(key as u32, read_pair(&rows, self.stability_col, self.war_support_col, row));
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
