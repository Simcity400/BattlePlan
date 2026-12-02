use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, Shown, State, TAG};
use game_model::naval_losses::{CONVOYS, SHIPS, counting_from, partial_note};
use replay_data::rows::{NavalLossTotalRow, TableId};
use views::series::part_key;
use widget_core::model::{Cell, Column};
use widget_core::{Bound, Fixed, Format, Value};

pub const LOST: u8 = NavalLossTotalRow::LOST;
pub const SUNK_BY: u8 = NavalLossTotalRow::SUNK_BY;
pub const BOTH: u8 = 2;

pub fn part(attribution: u8, kind: u8) -> u32 {
    u32::from(attribution) * 3 + u32::from(kind)
}

pub const LOST_COL: ColumnSpec = ColumnSpec::new("lost", CellKind::Value, "Ships and convoys the country lost since the counting began in this stretch").label("Lost").unit("ships and convoys");
pub const SUNK_COL: ColumnSpec = ColumnSpec::new("sunk", CellKind::Value, "Enemy ships and convoys the country sank since the counting began in this stretch").label("Sunk by").unit("ships and convoys");
pub const LOST_PARTS: ColumnSpec = ColumnSpec::new("lost:", CellKind::Value, "The country's losses of one kind, lost:ships or lost:convoys, since the counting began").family();
pub const SUNK_PARTS: ColumnSpec = ColumnSpec::new("sunk:", CellKind::Value, "Enemy losses of one kind the country inflicted, sunk:ships or sunk:convoys, since the counting began").family();

pub static LOSSES: Descriptor = Descriptor {
    name: "naval.losses",
    version: 1,
    title: "Naval losses by country",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row per country with recorded naval loss totals at the hour; the series is keyed by (slot << 32) | part, part = attribution * 3 + kind (attribution 0 lost, 1 sunk by; kind 0 ships, 1 convoys, 2 both)",
    columns: &[NAME, PAINT, ART, TAG, LOST_COL, SUNK_COL, LOST_PARTS, SUNK_PARTS],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The hour is refused (and the series dark) while TagHolders or NavalLossTotals is not complete, or while neither ships nor convoys are being counted; a kind whose counting has not begun is not recorded with its reason, and so is the sum of both kinds; a total the recording could not keep is not recorded; sinkings the game may have forgotten, or could not list, make the count a lower bound, at least that many, in the table and in the series; countries with no naval loss rows are absent, never zero",
};

const FIELDS: [&str; 5] = ["total", "unknown", "counted_from", "known", "lost_from"];

pub static DATASET: Dataset = Dataset {
    descriptor: &LOSSES,
    inputs: &[HOLDER_TABLES[0], HOLDER_TABLES[1], Input { table: TableId::NavalLossTotals, columns: &FIELDS, keyed: false }],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: true,
    open: |_, facts| fold::lent(NavalLosses::new(), facts, DATASET.inputs),
};

pub const ABSENT: &str = "NavalLossTotals holds no naval losses for this country at this hour";
pub const NOT_COUNTING: &str = "Naval losses are not known at this hour: their tables were not read whole after the counting began.";
pub const SHIPS_NOT_COUNTING: &str = "Ships sunk are not known at this hour: their losses were not read whole after the counting began";
pub const CONVOYS_NOT_COUNTING: &str = "Convoys sunk are not known at this hour: their losses were not read whole after the counting began";
pub const TOTAL_LOST: &str = "The recording could not keep this naval loss total at this hour";
const UNPLACED_WHY: &str = "Some naval losses could not be placed on a country because the country has no recorded link or holder at this hour";

const COLUMN_KEYS: [(&str, &str); 6] = [("lost", "Lost"), ("sunk", "Sunk by"), ("lost:ships", "Ships lost"), ("lost:convoys", "Convoys lost"), ("sunk:ships", "Ships sunk"), ("sunk:convoys", "Convoys sunk")];
const COLUMN_PARTS: [(u8, u8); 6] = [(LOST, BOTH), (SUNK_BY, BOTH), (LOST, SHIPS), (LOST, CONVOYS), (SUNK_BY, SHIPS), (SUNK_BY, CONVOYS)];

fn columns() -> Vec<Column> {
    let mut cols = vec![Column::new(NAME.key, NAME.label), Column::new(PAINT.key, PAINT.label), Column::new(ART.key, ART.label), Column::new(TAG.key, TAG.label)];
    cols.extend(COLUMN_KEYS.iter().map(|&(key, label)| Column::new(key, label).format(Format::Integer)));
    cols
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Entry {
    total: Option<i64>,
    unknown: Option<i64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Run {
    known: bool,
    counted_from: Option<i32>,
    lost_from: Option<i32>,
}

#[derive(Clone, Debug, PartialEq)]
enum Count {
    Known(i64, Option<String>),
    Missing(String),
}

impl Count {
    fn add(self, other: Count) -> Count {
        match (self, other) {
            (Count::Missing(why), _) | (_, Count::Missing(why)) => Count::Missing(why),
            (Count::Known(a, ra), Count::Known(b, rb)) => match a.checked_add(b) {
                None => Count::Missing(TOTAL_LOST.to_owned()),
                Some(sum) => Count::Known(
                    sum,
                    match (ra, rb) {
                        (Some(a), Some(b)) => Some(format!("{a} {b}")),
                        (a, b) => a.or(b),
                    },
                ),
            },
        }
    }

    fn value(&self) -> Value {
        match self {
            Count::Missing(why) => Value::NotRecorded(reason(why)),
            Count::Known(n, None) => Value::known(Fixed::integer(i128::from(*n))),
            Count::Known(n, Some(why)) => Value::partial(Fixed::integer(i128::from(*n)), reason(why), Bound::AtLeast),
        }
    }

    fn reading(&self) -> Reading {
        match self {
            Count::Missing(why) => Reading::Missing(Arc::from(why.as_str())),
            Count::Known(n, Some(why)) => Reading::AtLeast(*n, Arc::from(why.as_str())),
            Count::Known(n, None) => Reading::Value(*n),
        }
    }
}

type Holder = (u32, u32);
type Entries = [[Option<Entry>; 2]; 2];

pub struct NavalLosses {
    shown: Shown<u32>,
    series: SeriesOut,
    entries: HashMap<Holder, Entries>,
    runs: [Option<Run>; 2],
    counting: [bool; 2],
    fields: [usize; 5],
    seen_holders: u64,
    stale: bool,
    refused: bool,
}

impl Default for NavalLosses {
    fn default() -> Self {
        Self::new()
    }
}

fn key_parts(key: u128) -> (u32, u32, u8, u8) {
    ((key >> 48) as u32, (key >> 16) as u32, (key >> 8) as u8, key as u8)
}

impl NavalLosses {
    pub fn new() -> Self {
        Self {
            shown: Shown::new(columns()),
            series: SeriesOut::new(ABSENT),
            entries: HashMap::new(),
            runs: [None, None],
            counting: [false, false],
            fields: FIELDS.map(|f| fold::column(TableId::NavalLossTotals, f)),
            seen_holders: u64::MAX,
            stale: true,
            refused: false,
        }
    }

    fn put(&mut self, table: &In<'_>, row: Option<u32>, key: u128) {
        let (slot, country, attribution, kind) = key_parts(key);
        if attribution > SUNK_BY || kind > CONVOYS {
            return;
        }
        let (a, k) = (usize::from(attribution), usize::from(kind));
        if slot == NavalLossTotalRow::RUN && country == NavalLossTotalRow::RUN {
            self.runs[k] = row.map(|row| Run {
                known: table.number(self.fields[3], row) == Some(1),
                counted_from: table.number(self.fields[2], row).and_then(|from| i32::try_from(from).ok()),
                lost_from: table.number(self.fields[4], row).and_then(|from| i32::try_from(from).ok()),
            });
            return;
        }
        match row {
            Some(row) => {
                let entry = Entry { total: table.number(self.fields[0], row), unknown: table.number(self.fields[1], row) };
                self.entries.entry((slot, country)).or_default()[a][k] = Some(entry);
            }
            None => {
                if let Some(entries) = self.entries.get_mut(&(slot, country)) {
                    entries[a][k] = None;
                    if entries.iter().flatten().all(Option::is_none) {
                        self.entries.remove(&(slot, country));
                    }
                }
            }
        }
    }

    fn counting(&self, kind: u8, hour: i32) -> Result<(), &'static str> {
        let run = self.runs[usize::from(kind)].unwrap_or_default();
        match counting_from(run.known, run.counted_from, hour) {
            Some(_) => Ok(()),
            None if kind == SHIPS => Err(SHIPS_NOT_COUNTING),
            None => Err(CONVOYS_NOT_COUNTING),
        }
    }

    fn count(&self, entries: &Entries, attribution: u8, kind: u8, hour: i32) -> Count {
        if kind == BOTH {
            return self.count(entries, attribution, SHIPS, hour).add(self.count(entries, attribution, CONVOYS, hour));
        }
        if let Err(why) = self.counting(kind, hour) {
            return Count::Missing(why.to_owned());
        }
        let entry = entries[usize::from(attribution)][usize::from(kind)].unwrap_or(Entry { total: Some(0), unknown: Some(0) });
        let Some(total) = entry.total else {
            return Count::Missing(TOTAL_LOST.to_owned());
        };
        let lost_from = self.runs[usize::from(kind)].and_then(|run| run.lost_from);
        Count::Known(total, partial_note(kind, lost_from, entry.unknown.unwrap_or(0)))
    }

    fn active(&self, holders: &Holders, slot: u32) -> Option<&Entries> {
        holders.holding().ids_of_slot(slot).find_map(|id| self.entries.get(&(slot, id)))
    }

    fn emit(&mut self, holders: &Holders, hour: i32) {
        let slots: BTreeSet<u32> = self.entries.keys().map(|&(slot, _)| slot).chain(self.shown.ids()).collect();
        let mut live: BTreeSet<u64> = BTreeSet::new();
        for slot in slots {
            let row = self.active(holders, slot).copied().zip(holders.country(slot).cloned());
            let Some((entries, country)) = row else {
                self.shown.remove(slot);
                continue;
            };
            let counts: Vec<Count> = COLUMN_PARTS.iter().map(|&(a, k)| self.count(&entries, a, k, hour)).collect();
            let mut cells: Vec<Cell> = country.cells.to_vec();
            cells.extend(counts.iter().map(|count| Cell::Value(count.value())));
            self.shown.set(slot, country.key.clone(), cells);
            for attribution in [LOST, SUNK_BY] {
                for kind in [SHIPS, CONVOYS, BOTH] {
                    let key = part_key(u64::from(slot), part(attribution, kind));
                    let reading = match COLUMN_PARTS.iter().position(|&p| p == (attribution, kind)) {
                        Some(at) => counts[at].reading(),
                        None => self.count(&entries, attribution, kind, hour).reading(),
                    };
                    self.series.set(key, reading);
                    live.insert(key);
                }
            }
        }
        let gone: Vec<u64> = self.series.keys().filter(|key| !live.contains(key)).collect();
        for key in gone {
            self.series.gone(key);
        }
    }

    fn unplaced(&self, holders: &Holders) -> Population {
        let holding = holders.holding();
        let count = self.entries.keys().filter(|&&(slot, id)| !(holding.held(slot) && holding.ids_of_slot(slot).any(|held| held == id))).count();
        let unplaced = u32::try_from(count).unwrap_or(u32::MAX);
        let refused = if unplaced > 0 { Some(reason(UNPLACED_WHY)) } else { holding.unresolved().map(|why| reason(&why)) };
        Population { refused, unplaced, breakdown: None }
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }
}

impl Fold for NavalLosses {
    fn hour(&mut self, at: &Hour<'_>) {
        self.series.begin(at.hour);
        let held = at.holders();
        let holding = held.holding();
        let holders_in = at.input(0);
        let table = at.input(2);
        let mut changed = held.renamed() || held.whole() || !held.changed().is_empty() || holding.version() != self.seen_holders;
        self.seen_holders = holding.version();
        if !table.complete() {
            self.entries.clear();
            self.runs = [None, None];
            self.stale = true;
        } else if table.whole || self.stale {
            self.entries.clear();
            self.runs = [None, None];
            for (row, key) in table.rows() {
                self.put(&table, Some(row), key);
            }
            self.stale = false;
            changed = true;
        } else if !table.quiet() {
            for &(_, key) in table.deleted() {
                self.put(&table, None, key);
            }
            for (row, key) in table.touched() {
                self.put(&table, Some(row), key);
            }
            changed = true;
        }
        let now = [SHIPS, CONVOYS].map(|kind| self.counting(kind, at.hour).is_ok());
        if now != self.counting {
            self.counting = now;
            changed = true;
        }
        let counting = now.contains(&true);
        let why = holding
            .refused()
            .map(str::to_owned)
            .or_else(|| (!table.complete()).then(|| format!("Naval losses are not known at this hour: {}", table.refusal(TableId::NavalLossTotals))))
            .or_else(|| (!counting).then(|| NOT_COUNTING.to_owned()));
        if let Some(why) = why {
            let dark: Arc<str> = if table.complete() || holding.refused().is_some() { Arc::from(why.as_str()) } else { Arc::from(table.refusal(TableId::NavalLossTotals)) };
            self.series.dark(Dark::Blind(dark));
            if !self.refused || table.moved || holders_in.moved || changed {
                self.refuse(&why);
            }
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
            changed = true;
        }
        if self.series.lit() {
            changed = true;
        }
        if changed {
            self.emit(held, at.hour);
            let population = self.unplaced(held);
            self.shown.populate(population);
        }
    }

    fn gap_at(&mut self, hour: i32, why: &str) {
        self.gap(why);
        self.series.begin(hour);
        self.series.dark(Dark::Gap(Arc::from(why)));
    }

    fn gap(&mut self, why: &str) {
        self.entries.clear();
        self.runs = [None, None];
        self.counting = [false, false];
        self.stale = true;
        self.seen_holders = u64::MAX;
        self.refuse(why);
    }

    fn series(&mut self) -> Option<&mut SeriesOut> {
        Some(&mut self.series)
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }
}
