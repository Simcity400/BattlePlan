use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, Shown, State, TAG};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column};
use widget_data::{Fixed, Format, NumberFormat, Value};

pub const DECIMALS: u8 = 5;
pub const INDUSTRY_RECEIVED: &str = "industry-received";
pub const INDUSTRY_SENT: &str = "industry-sent";
pub const FUEL_RECEIVED: &str = "fuel-received";
pub const FUEL_SENT: &str = "fuel-sent";

const OUT_OF_RANGE: &str = "The recorded lend-lease total is out of range";
pub const UNREAD: &str = "A lend-lease history's figure was not recorded at this hour";

pub static LEND_LEASE_BALANCE: Descriptor = Descriptor {
    name: "economy.lend-lease-balance",
    version: 1,
    title: "Lend-lease received and sent by country",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row for every held slot with a lend-lease history or a place on a war roster at the hour",
    columns: &[
        NAME,
        PAINT,
        ART,
        TAG,
        ColumnSpec::new(INDUSTRY_RECEIVED, CellKind::Value, "Industry the country has received as lend-lease, summed over its war lend-lease histories (recorded in hundred-thousandths)").label("Industry Received").decimals(DECIMALS),
        ColumnSpec::new(INDUSTRY_SENT, CellKind::Value, "Industry the country has sent as lend-lease, summed over its war lend-lease histories (recorded in hundred-thousandths)").label("Industry Sent").decimals(DECIMALS),
        ColumnSpec::new(FUEL_RECEIVED, CellKind::Value, "Fuel the country has received as lend-lease, summed over its war lend-lease histories (recorded in hundred-thousandths)").label("Fuel Received").decimals(DECIMALS),
        ColumnSpec::new(FUEL_SENT, CellKind::Value, "Fuel the country has sent as lend-lease, summed over its war lend-lease histories (recorded in hundred-thousandths)").label("Fuel Sent").decimals(DECIMALS),
    ],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag, CountryLinks or WarLendLeaseHistories is not complete; a country on a war roster without a history is a recorded zero, and while the rosters are not complete such countries are left out and the population says why; a history naming a country with no identity, or a slot no tag holds, is left out and counted",
};

const HISTORY_FIELDS: [&str; 4] = ["industry_received", "industry_sent", "fuel_received", "fuel_sent"];

const INPUTS: [Input; 5] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
    Input { table: TableId::WarLendLeaseHistories, columns: &HISTORY_FIELDS, keyed: false },
    Input { table: TableId::WarOwnedRelations, columns: &["first_country", "second_country"], keyed: false },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &LEND_LEASE_BALANCE,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(LendLeaseBalance::new(), facts, DATASET.inputs),
};

const LINKS_AT: usize = 2;
const HISTORIES_AT: usize = 3;
const ROSTERS_AT: usize = 4;

fn columns() -> Vec<Column> {
    LEND_LEASE_BALANCE
        .columns
        .iter()
        .map(|c| match c.kind {
            CellKind::Value => Column::new(c.key, c.label).format(Format::Number(NumberFormat::new(2).fixed())),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

fn amount(raw: Option<i128>) -> Cell {
    Cell::Value(match raw {
        Some(raw) => Fixed::new(raw, DECIMALS).map_or_else(|_| Value::NotRecorded(reason(OUT_OF_RANGE)), Value::known),
        None => Value::NotRecorded(reason(UNREAD)),
    })
}

pub fn slot_of(links: &In<'_>, column: usize, raw: u32) -> Option<u32> {
    let row = links.find(u128::from(raw))?;
    links.number(column, row).and_then(|slot| u32::try_from(slot).ok())
}

pub struct LendLeaseBalance {
    shown: Shown<u32>,
    link: usize,
    fields: [usize; 4],
    rosters: [usize; 2],
    seen: u64,
    refused: Option<String>,
}

impl Default for LendLeaseBalance {
    fn default() -> Self {
        Self::new()
    }
}

impl LendLeaseBalance {
    pub fn new() -> Self {
        Self {
            shown: Shown::new(columns()),
            link: fold::column(TableId::CountryLinks, "canonical_slot"),
            fields: HISTORY_FIELDS.map(|f| fold::column(TableId::WarLendLeaseHistories, f)),
            rosters: ["first_country", "second_country"].map(|f| fold::column(TableId::WarOwnedRelations, f)),
            seen: u64::MAX,
            refused: None,
        }
    }

    fn refuse(&mut self, why: String) {
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why.as_str())));
        self.refused = Some(why);
    }
}

impl Fold for LendLeaseBalance {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let (links, histories, rosters) = (at.input(LINKS_AT), at.input(HISTORIES_AT), at.input(ROSTERS_AT));
        let why = holding
            .refused()
            .map(str::to_owned)
            .or_else(|| (!links.complete()).then(|| format!("Which country each lend-lease history names is not known at this hour: {}", links.refusal(TableId::CountryLinks))))
            .or_else(|| (!histories.complete()).then(|| format!("Lend-lease histories are not recorded at this hour: {}", histories.refusal(TableId::WarLendLeaseHistories))));
        if let Some(why) = why {
            self.refuse(why);
            return;
        }
        let holders_moved = holding.version() != self.seen || held.whole() || held.renamed();
        self.seen = holding.version();
        let quiet = [&links, &histories, &rosters].iter().all(|input| input.quiet() && !input.whole && !input.moved);
        if quiet && !holders_moved && self.refused.is_none() {
            return;
        }
        self.refused = None;
        self.shown.refuse(None);

        let mut sums: BTreeMap<u32, [Option<i128>; 4]> = BTreeMap::new();
        let mut orphans = 0_u32;
        for (row, key) in histories.rows() {
            let Some(slot) = slot_of(&links, self.link, (key >> 32) as u32) else {
                orphans += 1;
                continue;
            };
            let totals = sums.entry(slot).or_insert([Some(0); 4]);
            for (sum, &field) in totals.iter_mut().zip(&self.fields) {
                *sum = sum.zip(histories.number(field, row)).map(|(sum, value)| sum + i128::from(value));
            }
        }
        let mut unresolved = 0_u32;
        let rosters_known = rosters.complete();
        if rosters_known {
            for (row, key) in rosters.rows() {
                let ends = [Some(i64::from((key >> 32) as u32)), rosters.number(self.rosters[0], row), rosters.number(self.rosters[1], row)];
                for raw in ends {
                    match raw.and_then(|raw| u32::try_from(raw).ok()).and_then(|raw| slot_of(&links, self.link, raw)) {
                        Some(slot) => {
                            sums.entry(slot).or_insert([Some(0); 4]);
                        }
                        None => unresolved += 1,
                    }
                }
            }
        }
        let mut unheld = 0_u32;
        let gone: Vec<u32> = self.shown.ids().filter(|slot| !sums.contains_key(slot) || held.country(*slot).is_none()).collect();
        for slot in gone {
            self.shown.remove(slot);
        }
        for (slot, values) in sums {
            let Some(country) = held.country(slot) else {
                unheld += 1;
                continue;
            };
            let mut cells: Vec<Cell> = Vec::with_capacity(LEND_LEASE_BALANCE.columns.len());
            cells.extend(country.cells.iter().cloned());
            cells.extend(values.map(amount));
            self.shown.set(slot, country.key.clone(), cells);
        }
        let refused = if !rosters_known {
            Some(format!("The war rosters are not recorded at this hour, so a country without a history is not known to have none: {}", rosters.refusal(TableId::WarOwnedRelations)))
        } else if orphans > 0 {
            Some(format!("{orphans} lend-lease histories name a country with no identity; they are left out"))
        } else if unresolved > 0 {
            Some(format!("{unresolved} war roster entries name a country with no identity; their totals are not known"))
        } else if unheld > 0 {
            Some(format!("{unheld} countries with lend-lease or a roster place hold a slot no tag holds at this hour; they are left out"))
        } else {
            None
        };
        self.shown.populate(Population { refused: refused.map(|why| reason(&why)), unplaced: orphans + unresolved + unheld, breakdown: None });
    }

    fn gap(&mut self, why: &str) {
        self.seen = u64::MAX;
        self.refused = None;
        self.refuse(why.to_owned());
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
