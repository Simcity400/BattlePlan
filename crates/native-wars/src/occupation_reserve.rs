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
pub const NEGATIVE: u32 = u32::MAX - 1;
pub const TOTAL: u32 = u32::MAX - 2;

pub const MANPOWER: ColumnSpec = ColumnSpec::new(
    "manpower",
    CellKind::Value,
    "Foreign garrison manpower in persons held in reserve by the holder country from one source country: the sum of that source's positive entries",
)
.label("Reserve Manpower")
.unit("Manpower");

pub static OCCUPATION_RESERVE: Descriptor = Descriptor {
    name: "wars.occupation-reserve",
    version: 2,
    title: "Occupation reserve manpower",
    shape: Shape::Series,
    key: "(holder_slot << 32) | source_slot: the holder's canonical slot and the source country's canonical slot (world.countries / world.holders give each country's name, colour and flag); source slot u32::MAX carries a missing reading when a source country has no link or an entry is unrecorded; part u32::MAX - 1 holds the sum of the holder's negative entries, written only when it has one; part u32::MAX - 2 holds the reserve manpower held, the sum of its positive entries, missing when any entry is unrecorded or unlinked, and zero for a holder that owns states and holds no entry",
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
            let holder = u64::from(holder_slot);
            let held = totals.entry(part_key(holder, TOTAL)).or_insert(Reading::Value(0));
            let source_raw = reserve.number(self.source_col, row).and_then(|v| u32::try_from(v).ok());
            let amount = reserve.number(self.amount_col, row);
            let (Some(source_raw), Some(amount)) = (source_raw, amount) else {
                *held = Reading::Missing(Arc::from(UNRECORDED_ENTRY));
                totals.entry(part_key(holder, UNLINKED_SOURCE)).or_insert_with(|| Reading::Missing(Arc::from(UNRECORDED_ENTRY)));
                continue;
            };
            let Some(source_slot) = link(links, self.canonical_col, source_raw) else {
                let why: Arc<str> = Arc::from(format!("A source country (country {source_raw}) has no link at this hour"));
                *held = Reading::Missing(Arc::clone(&why));
                totals.entry(part_key(holder, UNLINKED_SOURCE)).or_insert_with(|| Reading::Missing(why));
                continue;
            };
            if amount > 0 {
                add(held, amount);
                add(totals.entry(part_key(holder, source_slot)).or_insert(Reading::Value(0)), amount);
            } else if amount < 0 {
                add(totals.entry(part_key(holder, NEGATIVE)).or_insert(Reading::Value(0)), amount);
            }
        }
        for (row, country) in counter.rows() {
            let Ok(raw) = u32::try_from(country) else { continue };
            if counter.number(self.owned_col, row).is_some_and(|states| states > 0)
                && let Some(holder_slot) = link(links, self.canonical_col, raw)
            {
                totals.entry(part_key(u64::from(holder_slot), TOTAL)).or_insert(Reading::Value(0));
            }
        }
        totals
    }
}

fn add(sum: &mut Reading, amount: i64) {
    if let Reading::Value(held) = sum {
        *sum = held.checked_add(amount).map_or_else(|| Reading::Missing(Arc::from(OVERFLOW)), Reading::Value);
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
