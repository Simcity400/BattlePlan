use std::collections::{BTreeSet, HashMap};

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, Shown, State, TAG};
use game_model::elections::{needs_election_cache, next_election};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column};
use widget_data::{Fixed, Format, Reason, Value};

pub static ELECTIONS: Descriptor = Descriptor {
    name: "politics.elections",
    version: 1,
    title: "Next elections",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row for every slot holding a tag that holds elections or whose election eligibility is not recorded at the hour",
    columns: &[
        NAME,
        PAINT,
        ART,
        TAG,
        ColumnSpec::new(
            "last",
            CellKind::Value,
            "The game hour of the country's last election; not recorded when the last election date needs the cache or eligibility is not recorded",
        )
        .label("Last Election")
        .unit("Hour"),
        ColumnSpec::new(
            "next",
            CellKind::Value,
            "The game hour of the country's next election, from last election plus interval or the recorded election cache",
        )
        .label("Election")
        .unit("Hour"),
        ColumnSpec::new("interval", CellKind::Value, "Months between the country's elections, as the recording holds them; not recorded where the interval was not read")
            .label("Election Interval")
            .unit("Month"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or the politics table is not complete; a country whose election eligibility or owned-state count is not recorded keeps a row with last and next not recorded naming why; a country whose next election or term start is not recorded keeps that cell not recorded",
};

const POLITICS_FIELDS: [&str; 4] = ["last_election", "has_elections", "election_interval", "next_election_cache"];
const COUNTER_FIELDS: [&str; 1] = ["owned_state_count"];

pub static DATASET: Dataset = Dataset {
    descriptor: &ELECTIONS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::Politics, columns: &POLITICS_FIELDS, keyed: false },
        Input { table: TableId::CountryCounterInputs, columns: &COUNTER_FIELDS, keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Elections::new(), facts, DATASET.inputs),
};

const UNPLACED_WHY: &str = "Some election schedules could not be placed on a country because who holds a tag is not known at this hour";
const ELIGIBILITY_NOT_RECORDED: &str = "Whether this country holds elections was not recorded at this hour";
const OWNED_NOT_RECORDED: &str = "Owned state count was not recorded for this country at this hour";
const LAST_NOT_RECORDED: &str = "The last election date was not recorded at this hour";
const LAST_NEEDS_CACHE: &str = "The last election date is unset or reset; only the next election cache is recorded";
const CACHE_NOT_RECORDED: &str = "The next election cache was not recorded at this hour";
const INTERVAL_NOT_RECORDED: &str = "The time between elections was not recorded at this hour";
const FIGURES: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Reading {
    last: Option<i32>,
    has_elections: Option<bool>,
    interval: Option<i32>,
    cache: Option<i32>,
}

fn columns() -> Vec<Column> {
    ELECTIONS
        .columns
        .iter()
        .map(|c| match c.kind {
            CellKind::Value => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

pub struct Elections {
    shown: Shown<u32>,
    politics: HashMap<u32, Reading>,
    owned: HashMap<u32, bool>,
    politics_fields: [usize; 4],
    owned_field: usize,
    counters_refusal: Option<String>,
    refused: bool,
    unplaced: Option<(u32, Option<Reason>)>,
    seen: u64,
}

impl Default for Elections {
    fn default() -> Self {
        Self::new()
    }
}

impl Elections {
    pub fn new() -> Self {
        Self {
            shown: Shown::new(columns()),
            politics: HashMap::new(),
            owned: HashMap::new(),
            politics_fields: POLITICS_FIELDS.map(|f| fold::column(TableId::Politics, f)),
            owned_field: fold::column(TableId::CountryCounterInputs, COUNTER_FIELDS[0]),
            counters_refusal: None,
            refused: false,
            unplaced: None,
            seen: u64::MAX,
        }
    }

    fn read_politics(&self, at: &fold::In<'_>, slot: u32) -> Reading {
        Reading {
            last: at.number(self.politics_fields[0], slot).map(|v| v as i32),
            has_elections: at.number(self.politics_fields[1], slot).map(|v| v != 0),
            interval: at.number(self.politics_fields[2], slot).map(|v| v as i32),
            cache: at.number(self.politics_fields[3], slot).map(|v| v as i32),
        }
    }

    fn cells_for(&self, id: u32) -> Option<[Cell; 3]> {
        let reading = self.politics.get(&id)?;
        let interval = Cell::Value(reading.interval.map_or_else(|| Value::NotRecorded(reason(INTERVAL_NOT_RECORDED)), |months| Value::known(Fixed::from(i64::from(months)))));
        let [last, next] = self.dates_for(id, reading)?;
        Some([last, next, interval])
    }

    fn dates_for(&self, id: u32, reading: &Reading) -> Option<[Cell; 2]> {
        let owned = self.owned.get(&id).copied();
        match (reading.has_elections, owned) {
            (Some(false), _) | (Some(true), Some(false)) => None,
            (None, _) => {
                let why = reason(ELIGIBILITY_NOT_RECORDED);
                Some([Cell::Value(Value::NotRecorded(why.clone())), Cell::Value(Value::NotRecorded(why))])
            }
            (Some(true), None) => {
                let why = reason(self.counters_refusal.as_deref().unwrap_or(OWNED_NOT_RECORDED));
                Some([Cell::Value(Value::NotRecorded(why.clone())), Cell::Value(Value::NotRecorded(why))])
            }
            (Some(true), Some(true)) => {
                let (last_val, next_val) = match reading.last {
                    None => {
                        let why = reason(LAST_NOT_RECORDED);
                        (Value::NotRecorded(why.clone()), Value::NotRecorded(why))
                    }
                    Some(last) => {
                        let last_val = if needs_election_cache(last) {
                            Value::NotRecorded(reason(LAST_NEEDS_CACHE))
                        } else {
                            Value::known(Fixed::from(i64::from(last)))
                        };
                        let next_val = match next_election(last, reading.interval, Some(reading.cache)) {
                            Some(next) => Value::known(Fixed::from(i64::from(next))),
                            None if needs_election_cache(last) => Value::NotRecorded(reason(CACHE_NOT_RECORDED)),
                            None => Value::NotRecorded(reason(INTERVAL_NOT_RECORDED)),
                        };
                        (last_val, next_val)
                    }
                };
                Some([Cell::Value(last_val), Cell::Value(next_val)])
            }
        }
    }

    fn unplaced(&self, holders: &Holders) -> (u32, Option<Reason>) {
        let holding = holders.holding();
        let mut count = 0i64;
        let mut seen: BTreeSet<u32> = BTreeSet::new();
        for &id in self.politics.keys() {
            if self.cells_for(id).is_none() {
                continue;
            }
            let mut slots = holding.slots_of_id(id).filter(|&s| holding.held(s)).peekable();
            if slots.peek().is_none() {
                count += 1;
            }
            seen.extend(slots);
        }
        for slot in seen {
            let matching = holding.ids_of_slot(slot).filter(|&id| self.cells_for(id).is_some()).count();
            count += i64::try_from(matching.saturating_sub(1)).unwrap_or(0);
        }
        (u32::try_from(count).unwrap_or(u32::MAX), holding.unresolved().map(|_| reason(UNPLACED_WHY)))
    }

    fn row(&mut self, slot: u32, whole: bool, holders: &Holders) {
        let reading = holders.holding().ids_of_slot(slot).find_map(|id| self.cells_for(id));
        let (Some(pair), Some(country)) = (reading, holders.country(slot)) else {
            self.shown.remove(slot);
            return;
        };
        if whole || !self.shown.has(slot) {
            let mut cells = Vec::with_capacity(FIGURES + 3);
            cells.extend(country.cells.iter().cloned());
            cells.extend(pair);
            self.shown.set(slot, country.key.clone(), cells);
        } else {
            let [last, next, interval] = pair;
            self.shown.set_cell(slot, FIGURES, last);
            self.shown.set_cell(slot, FIGURES + 1, next);
            self.shown.set_cell(slot, FIGURES + 2, interval);
        }
    }
}

impl Fold for Elections {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let (holders, politics, counters) = (at.input(0), at.input(2), at.input(3));
        let rekeyed = held.changed();
        let mut touched: BTreeSet<u32> = BTreeSet::new();
        let mut counted = holding.version() != self.seen;
        self.seen = holding.version();
        let mut all = politics.whole || politics.moved || held.renamed();
        if politics.whole {
            self.politics = politics.rows().into_iter().map(|(slot, key)| (key as u32, self.read_politics(&politics, slot))).collect();
            counted = true;
        } else {
            for &(_, key) in politics.deleted() {
                let id = key as u32;
                counted |= self.politics.remove(&id).is_some();
                touched.extend(holding.slots_of_id(id));
            }
            for (slot, key) in politics.touched() {
                let id = key as u32;
                let reading = self.read_politics(&politics, slot);
                if self.politics.insert(id, reading) == Some(reading) {
                    continue;
                }
                counted = true;
                touched.extend(holding.slots_of_id(id));
            }
        }
        let next_refusal = (!counters.complete()).then(|| counters.refusal());
        let refusal_changed = next_refusal.as_ref().map(|m| m.as_str()) != self.counters_refusal.as_deref();
        self.counters_refusal = next_refusal.map(String::from);
        if counters.whole || counters.moved || counters.rewitnessed() {
            self.owned = counters
                .rows()
                .into_iter()
                .filter(|&(slot, _)| counters.witnessed(slot))
                .map(|(slot, key)| (key as u32, counters.number(self.owned_field, slot).is_some_and(|n| n > 0)))
                .collect();
            all = true;
            counted = true;
        } else if counters.complete() {
            for &(_, key) in counters.deleted() {
                let id = key as u32;
                if self.owned.remove(&id).is_some() {
                    counted = true;
                    touched.extend(holding.slots_of_id(id));
                }
            }
            for (slot, key) in counters.touched() {
                let id = key as u32;
                let has_owned = counters.number(self.owned_field, slot).is_some_and(|n| n > 0);
                if self.owned.insert(id, has_owned) != Some(has_owned) {
                    counted = true;
                    touched.extend(holding.slots_of_id(id));
                }
            }
        }
        if refusal_changed {
            all = true;
        }
        let why = holding.refused().cloned().or_else(|| (!politics.complete()).then(|| politics.refused("Politics are")));
        if let Some(why) = why {
            if !self.refused || politics.moved || holders.moved {
                self.shown.clear();
                self.shown.populate(Population::default());
                self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
                self.refused = true;
                self.unplaced = None;
            }
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
            all = true;
            counted = true;
        }
        if counted || self.unplaced.is_none() {
            let (unplaced, refused) = self.unplaced(held);
            self.shown.populate(Population { refused: refused.clone(), unplaced, breakdown: None });
            self.unplaced = Some((unplaced, refused));
        }
        if all {
            touched.extend(self.shown.ids());
            touched.extend(self.politics.keys().flat_map(|&id| holding.slots_of_id(id)));
        }
        touched.extend(rekeyed);
        for slot in touched {
            self.row(slot, all || rekeyed.contains(&slot), held);
        }
    }

    fn gap(&mut self, why: &str) {
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        *self = Elections::new();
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
