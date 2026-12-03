use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::fold::{self, Hour, In, Input, Seed};
use dataset::stream::{Dark, Kind, Reading, Stream, StreamDataset};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, handover};
use replay_data::rows::TableId;
use views::series::part_key;

use crate::factions::link;

pub const ABSENT: &str = "The country holds no occupation reserve manpower from this source at this hour";
pub const UNRECORDED_ENTRY: &str = "An occupation reserve manpower entry was not recorded at this hour";
pub const OVERFLOW: &str = "The occupation reserve manpower total does not fit a number the chart can show";
pub const UNLINKED_SOURCE: u32 = u32::MAX;

pub const MANPOWER: ColumnSpec = ColumnSpec::new(
    "manpower",
    CellKind::Value,
    "Foreign garrison manpower in persons held in reserve by the holder country, keyed by holder slot and source country slot",
)
.label("Reserve manpower")
.unit("manpower");

pub static OCCUPATION_RESERVE: Descriptor = Descriptor {
    name: "wars.occupation-reserve",
    version: 1,
    title: "Occupation reserve manpower",
    shape: Shape::Series,
    key: "(holder_slot << 32) | source_slot: the holder's canonical slot and the source country's canonical slot (world.countries / world.holders give each country's name, colour and flag); source slot u32::MAX carries a missing reading when a source country has no link or an entry is unrecorded",
    columns: &[MANPOWER],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "A holder whose owned state count is zero or negative is excluded; a holder with no country link is not shown; an entry whose source country has no link or whose amount is unrecorded leaves a missing reading on the holder; the hour is dark while CountryOccupationReserveManpower, OccupationSettings, CountryCounterInputs or CountryLinks is not complete",
};

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &OCCUPATION_RESERVE,
    inputs: &[
        Input { table: TableId::CountryOccupationReserveManpower, columns: &["source_country", "amount"], keyed: false },
        Input { table: TableId::OccupationSettings, columns: &["default_law_present"], keyed: false },
        Input { table: TableId::CountryCounterInputs, columns: &["owned_state_count"], keyed: true },
        Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
    ],
    kind: Kind::Series,
    seed: Seed::HourBefore,
    open: |_, _| Box::new(OccupationReserve::new()),
};

const RESERVE_AT: usize = 0;
const SETTINGS_AT: usize = 1;
const COUNTER_AT: usize = 2;
const LINKS_AT: usize = 3;

pub struct OccupationReserve {
    out: SeriesOut,
    source_col: usize,
    amount_col: usize,
    owned_col: usize,
    canonical_col: usize,
}

impl Default for OccupationReserve {
    fn default() -> Self {
        Self::new()
    }
}

impl OccupationReserve {
    pub fn new() -> Self {
        Self {
            out: SeriesOut::new(ABSENT),
            source_col: fold::column(TableId::CountryOccupationReserveManpower, "source_country"),
            amount_col: fold::column(TableId::CountryOccupationReserveManpower, "amount"),
            owned_col: fold::column(TableId::CountryCounterInputs, "owned_state_count"),
            canonical_col: fold::column(TableId::CountryLinks, "canonical_slot"),
        }
    }

    fn holder_exists(&self, counter: &In<'_>, raw: u32) -> bool {
        let Some(row) = counter.find(u128::from(raw)) else {
            return true;
        };
        counter.number(self.owned_col, row).is_none_or(|states| states > 0)
    }

    fn collect(&self, reserve: &In<'_>, counter: &In<'_>, links: &In<'_>) -> BTreeMap<u64, Reading> {
        let mut totals: BTreeMap<u64, Reading> = BTreeMap::new();
        for (row, entry) in reserve.rows() {
            let holder_raw = (entry >> 32) as u32;
            if !self.holder_exists(counter, holder_raw) {
                continue;
            }
            let Some(holder_slot) = link(links, self.canonical_col, holder_raw) else {
                continue;
            };
            let source_raw = reserve.number(self.source_col, row).and_then(|v| u32::try_from(v).ok());
            let amount = reserve.number(self.amount_col, row);
            let (Some(source_raw), Some(amount)) = (source_raw, amount) else {
                totals.entry(part_key(u64::from(holder_slot), UNLINKED_SOURCE)).or_insert_with(|| Reading::Missing(Arc::from(UNRECORDED_ENTRY)));
                continue;
            };
            let Some(source_slot) = link(links, self.canonical_col, source_raw) else {
                let why = format!("A source country (country {source_raw}) has no link at this hour");
                totals.entry(part_key(u64::from(holder_slot), UNLINKED_SOURCE)).or_insert_with(|| Reading::Missing(Arc::from(why)));
                continue;
            };
            let key = part_key(u64::from(holder_slot), source_slot);
            match totals.get_mut(&key) {
                None => {
                    totals.insert(key, Reading::Value(amount));
                }
                Some(entry) => {
                    if let Reading::Value(sum) = entry {
                        match sum.checked_add(amount) {
                            Some(next) => *sum = next,
                            None => *entry = Reading::Missing(Arc::from(OVERFLOW)),
                        }
                    }
                }
            }
        }
        totals
    }
}

impl Stream for OccupationReserve {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        let (reserve, settings, counter, links) = (at.input(RESERVE_AT), at.input(SETTINGS_AT), at.input(COUNTER_AT), at.input(LINKS_AT));
        let inputs = [
            (&reserve, TableId::CountryOccupationReserveManpower),
            (&settings, TableId::OccupationSettings),
            (&counter, TableId::CountryCounterInputs),
            (&links, TableId::CountryLinks),
        ];
        if let Some((table, id)) = inputs.iter().find(|(table, _)| !table.complete()) {
            self.out.dark(Dark::Blind(Arc::from(table.refusal(*id))));
            return;
        }
        let lit = self.out.lit();
        let quiet = inputs.iter().all(|(table, _)| table.quiet() && !table.moved);
        if quiet && !lit {
            return;
        }
        let totals = self.collect(&reserve, &counter, &links);
        let present: BTreeSet<u64> = totals.keys().copied().collect();
        let gone: Vec<u64> = self.out.keys().filter(|key| !present.contains(key)).collect();
        for key in gone {
            self.out.gone(key);
        }
        for (key, reading) in totals {
            self.out.set(key, reading);
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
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
