use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, count, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use game_model::resources::DECIMALS;
use replay_data::rows::{TableId, TagHolderRow, field_of_key};
use views::pairs::{FROM, TO};
use widget_core::model::{Cell, Column, Paint, RowKey};
use widget_core::{Fixed, Format, NumberFormat, Value};

use crate::resource_defs::{ResourceDefs, unresolved_resource};

pub const COL_DELIVERED: &str = "delivered";
pub const PART: &str = "part:";
pub const NOT_RECORDED: &str = "A deal's daily delivery was not recorded at this hour";
pub const TRADE_UNREAD: &str = "Trade for this pair was not read at this hour";

const OUT_OF_RANGE: &str = "The recorded trade amount is out of range";

pub static TRADE: Descriptor = Descriptor {
    name: "economy.trade",
    version: 1,
    title: "Trade flows",
    shape: Shape::Table,
    key: "An exporting country's canonical slot (from) for its coverage row, or from>to for a directed trade pair between distinct country slots",
    columns: &[
        ColumnSpec::new(FROM, CellKind::Value, "The exporting country's canonical holder slot, matching the #slot suffix in world.countries").label("Exporter"),
        ColumnSpec::new(TO, CellKind::Value, "The importing country's canonical holder slot on a pair row; empty on an owner's coverage row").label("Importer"),
        ColumnSpec::new(COL_DELIVERED, CellKind::Value, "Total daily units delivered across all resources on a pair row (recorded in hundred-thousandths); zero on an owner's coverage row").label("Delivered").unit("Units per Day").decimals(DECIMALS),
        ColumnSpec::new(PART, CellKind::Value, "Daily units delivered of one resource (recorded in hundred-thousandths), labelled from the recording's own content and painted by its recorded resource id").label("Resource").unit("Units per Day").decimals(DECIMALS).family(),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or TradeFlows is not complete; a deal whose daily delivery was not recorded marks its resource and pair total not recorded; deals naming an unlinked country are withheld and counted in the population refusal; a resource without a recorded definition, spelling or localised name stays listed by its token or id",
};

const INPUTS: [Input; 5] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::TradeFlows, columns: &["delivered"], keyed: false },
    Input { table: TableId::ResourceDefinitions, columns: &["token"], keyed: false },
    Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &TRADE,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Trade::new(facts), facts, DATASET.inputs),
};

const FLOWS_AT: usize = 2;
const DEFS_AT: usize = 3;
const TOKENS_AT: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
struct PartCol {
    id: u32,
    key: String,
    label: String,
    paint: Paint,
}

fn amount_format() -> Format {
    Format::Number(NumberFormat::new(DECIMALS))
}

fn base_columns() -> Vec<Column> {
    vec![
        Column::new(FROM, "Exporter").format(Format::Integer),
        Column::new(TO, "Importer").format(Format::Integer),
        Column::new(COL_DELIVERED, "Delivered").format(amount_format()),
    ]
}

fn owner_key(slot: u32) -> u64 {
    (u64::from(slot) << 32) | u64::from(u32::MAX)
}

fn pair_key(from: u32, to: u32) -> u64 {
    (u64::from(from) << 32) | u64::from(to)
}

fn fixed_amount(raw: i128) -> Value {
    Fixed::new(raw, DECIMALS).map_or_else(|_| Value::NotRecorded(reason(OUT_OF_RANGE)), Value::known)
}

pub struct Trade {
    shown: Shown<u64>,
    names: Arc<Names>,
    delivered_col: usize,
    deals: BTreeMap<u128, Option<i64>>,
    flows_complete: bool,
    defs: ResourceDefs,
    parts: Vec<PartCol>,
    keys: BTreeSet<u64>,
    refused: Option<String>,
    seen_holding: u64,
}

impl Trade {
    pub fn new(facts: &Facts) -> Self {
        Self {
            shown: Shown::new(base_columns()),
            names: Arc::clone(&facts.names),
            delivered_col: fold::column(TableId::TradeFlows, "delivered"),
            deals: BTreeMap::new(),
            flows_complete: false,
            defs: ResourceDefs::new(),
            parts: Vec::new(),
            keys: BTreeSet::new(),
            refused: None,
            seen_holding: u64::MAX,
        }
    }

    fn columns(&self) -> Vec<Column> {
        let mut cols = base_columns();
        for part in &self.parts {
            cols.push(Column::new(part.key.as_str(), part.label.as_str()).format(amount_format()).paint(part.paint));
        }
        cols
    }

    fn refuse(&mut self, why: String) {
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        if !self.parts.is_empty() {
            self.parts.clear();
            self.shown.reset(base_columns());
        }
        self.keys.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why.as_str())));
        self.refused = Some(why);
    }

    fn update_flows(&mut self, flows_in: &In<'_>) -> bool {
        if !flows_in.complete() {
            let changed = self.flows_complete;
            self.deals.clear();
            self.flows_complete = false;
            return changed;
        }
        if flows_in.whole || !self.flows_complete {
            self.deals.clear();
            for (slot, key) in flows_in.rows() {
                self.deals.insert(key, flows_in.number(self.delivered_col, slot));
            }
            self.flows_complete = true;
            return true;
        }
        if flows_in.quiet() {
            return false;
        }
        let mut changed = false;
        for &(_, key) in flows_in.deleted() {
            changed |= self.deals.remove(&key).is_some();
        }
        for (slot, key) in flows_in.touched() {
            let val = flows_in.number(self.delivered_col, slot);
            changed |= self.deals.insert(key, val) != Some(val);
        }
        changed
    }
}

impl Fold for Trade {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let holders_changed = holding.version() != self.seen_holding || held.whole();
        self.seen_holding = holding.version();

        let flows_in = at.input(FLOWS_AT);
        let defs_in = at.input(DEFS_AT);
        let tokens_in = at.input(TOKENS_AT);

        let flows_changed = self.update_flows(&flows_in);
        let defs_changed = self.defs.update(&defs_in, &tokens_in);

        let why = holding
            .refused()
            .map(str::to_owned)
            .or_else(|| (!flows_in.complete()).then(|| format!("Trade flows are not known at this hour: {}", flows_in.refusal(TableId::TradeFlows))));
        if let Some(why) = why {
            self.refuse(why);
            return;
        }

        let was_refused = self.refused.is_some();
        if was_refused {
            self.shown.refuse(None);
            self.refused = None;
        } else if !holders_changed && !flows_changed && !defs_changed {
            return;
        }

        let mut pairs: BTreeMap<(u32, u32), BTreeMap<u32, Option<i128>>> = BTreeMap::new();
        let mut dealt: BTreeSet<u32> = BTreeSet::new();
        let mut unplaced: u32 = 0;

        for (&key, &delivered) in &self.deals {
            let seller_slot = field_of_key(key, 104);
            let buyer_slot = field_of_key(key, 56);
            let resource = key as u32;
            if seller_slot == TagHolderRow::NONE || buyer_slot == TagHolderRow::NONE {
                unplaced = unplaced.saturating_add(1);
                continue;
            }
            if seller_slot == buyer_slot {
                continue;
            }
            dealt.insert(resource);
            let entry = pairs.entry((seller_slot, buyer_slot)).or_default().entry(resource).or_insert(Some(0));
            *entry = match (*entry, delivered) {
                (Some(sum), Some(val)) => sum.checked_add(i128::from(val)),
                _ => None,
            };
        }

        let resolved = self.defs.resolved(&tokens_in, &self.names);
        let next_parts: Vec<PartCol> = dealt
            .iter()
            .map(|&id| {
                let res = resolved.get(&id).cloned().unwrap_or_else(|| unresolved_resource(id, &self.defs.missing_reason(id)));
                PartCol { id, key: res.column_key(PART), label: res.column_label(), paint: res.paint() }
            })
            .collect();

        if next_parts != self.parts {
            self.parts = next_parts;
            self.shown.reset(self.columns());
            self.keys.clear();
        }

        let mut slots: Vec<u32> = held.slots().collect();
        slots.sort_unstable();
        let mut next_keys: BTreeSet<u64> = BTreeSet::new();
        let width = 3 + self.parts.len();

        for slot in slots {
            let key = owner_key(slot);
            next_keys.insert(key);
            let mut cells = Vec::with_capacity(width);
            cells.push(count(Some(i64::from(slot)), None, None));
            cells.push(Cell::Empty);
            cells.push(Cell::Value(Value::Zero));
            cells.resize(width, Cell::Empty);
            self.shown.set(key, RowKey::new(slot.to_string()), cells);
        }

        for ((from, to), amounts) in pairs {
            let key = pair_key(from, to);
            next_keys.insert(key);
            let total = amounts
                .values()
                .try_fold(0_i128, |sum, &val| val.and_then(|v| sum.checked_add(v)))
                .map_or_else(|| Value::NotRecorded(reason(NOT_RECORDED)), fixed_amount);
            let mut cells = Vec::with_capacity(width);
            cells.push(count(Some(i64::from(from)), None, None));
            cells.push(count(Some(i64::from(to)), None, None));
            cells.push(Cell::Value(total));
            for part in &self.parts {
                let val = match amounts.get(&part.id) {
                    Some(Some(raw)) => fixed_amount(*raw),
                    Some(None) => Value::NotRecorded(reason(NOT_RECORDED)),
                    None => Value::Zero,
                };
                cells.push(Cell::Value(val));
            }
            self.shown.set(key, RowKey::new(format!("{from}>{to}")), cells);
        }

        for &old in self.keys.difference(&next_keys) {
            self.shown.remove(old);
        }
        self.keys = next_keys;

        let refused = if unplaced > 0 {
            let (noun, verb) = if unplaced == 1 { ("deal", "it is") } else { ("deals", "they are") };
            Some(reason(&format!("{unplaced} trade {noun} name a country the recording cannot link at this hour, so {verb} withheld")))
        } else {
            holding.unresolved().map(|why| reason(&why))
        };
        self.shown.populate(Population { refused, unplaced, breakdown: None });
    }

    fn gap(&mut self, why: &str) {
        self.deals.clear();
        self.flows_complete = false;
        self.defs.forget();
        self.seen_holding = u64::MAX;
        self.refused = None;
        self.refuse(why.to_owned());
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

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

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}
