use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

pub use dataset::factories::output::CivilianSpeed;
use dataset::factories::output::{Output, civilian_output};
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, count, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown};
use game_model::resources::DECIMALS;
use replay_data::rows::{TableId, TagHolderRow, field_of_key};
use views::pairs::{FROM, TO};
use widget_data::model::{Cell, Column, Paint, RowKey};
use widget_data::{Fixed, Format, NumberFormat, Value};

use crate::resource_defs::{ResourceDefs, unresolved_resource};

pub const COL_DELIVERED: &str = "delivered";
pub const PART: &str = "part:";
pub const COL_IC: &str = "ic";
pub const IC_PART: &str = "ic:";
pub const NOT_RECORDED: &str = "A deal's daily delivery was not recorded at this hour";
pub const FACTORIES_UNRECORDED: &str = "A deal's civilian factories were not recorded at this hour";
pub const TRADE_UNREAD: &str = "Trade for this pair was not read at this hour";

const OUT_OF_RANGE: &str = "The recorded trade amount is out of range";
const OUTPUT_OUT_OF_RANGE: &str = "The importer's civilian factory output is out of range";
const NO_MODIFIERS: &str = "The importer's civilian factory output was not recorded at this hour";

pub static TRADE: Descriptor = Descriptor {
    name: "economy.trade",
    version: 1,
    title: "Trade flows",
    shape: Shape::Table,
    key: "An exporting country's canonical slot (from) for its coverage row, or from>to for a directed trade pair between distinct country slots",
    columns: &[
        ColumnSpec::new(FROM, CellKind::Value, "The exporting country's canonical holder slot, matching the #slot suffix in world.countries").label("Exporter"),
        ColumnSpec::new(TO, CellKind::Value, "The importing country's canonical holder slot on a pair row; empty on an owner's coverage row").label("Importer"),
        ColumnSpec::new(COL_DELIVERED, CellKind::Value, "Total daily units delivered across all resources on a pair row (the deals' recorded delivered amounts, in hundred-thousandths); zero on an owner's coverage row").label("Delivered").unit("Units Per Day").decimals(DECIMALS),
        ColumnSpec::new(COL_IC, CellKind::Value, "Total daily industrial capacity the importer gives up for the pair's deals: each deal's assigned civilian factories times the importer's civilian factory output at the hour, NProduction BASE_FACTORY_SPEED blended toward POWERED_FACTORY_SPEED by its recorded power share and power impact modifier; zero on an owner's coverage row").label("Paid").unit("IC Per Day").decimals(DECIMALS),
        ColumnSpec::new(PART, CellKind::Value, "Daily units delivered of one resource (recorded in hundred-thousandths), labelled from the recording's own content and painted by its recorded resource id").label("Resource").unit("Units Per Day").decimals(DECIMALS).family(),
        ColumnSpec::new(IC_PART, CellKind::Value, "Daily industrial capacity the importer gives up for one resource, priced as the pair total is, labelled and painted as its delivered column").label("Resource").unit("IC Per Day").decimals(DECIMALS).family(),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or TradeFlows is not complete; a deal whose daily delivery was not recorded marks its resource and pair total not recorded; a deal whose factories were not recorded, or whose importer's civilian factory output cannot be read from the recording's defines and CountryProductionModifiers, marks its resource's and pair's paid IC not recorded naming why; deals naming an unlinked country are withheld and counted in the population refusal; a resource without a recorded definition, spelling or localised name stays listed by its token or id",
};

pub static TRADE_TOTALS: Descriptor = Descriptor {
    name: "economy.trade-totals",
    version: 3,
    title: "Trade paid in IC over time",
    shape: Shape::Table,
    key: "from>to for every directed trade pair the branch has held: the exporter's and the importer's canonical slots",
    columns: &[
        ColumnSpec::new(FROM, CellKind::Value, "The exporting country's canonical holder slot").label("Exporter"),
        ColumnSpec::new(TO, CellKind::Value, "The importing country's canonical holder slot").label("Importer"),
        ColumnSpec::new(crate::totals::SINCE, CellKind::Value, "The hour the pair's paid IC per day last changed; the totals below are counted up to it").label("Since"),
        ColumnSpec::new(COL_IC, CellKind::Value, "The pair's paid IC per day since that hour, as economy.trade gives it, not recorded where economy.trade's was not").label("Paid").unit("IC Per Day").decimals(DECIMALS),
        ColumnSpec::new(IC_PART, CellKind::Value, "One resource's paid IC per day since that hour").label("Resource").unit("IC Per Day").decimals(DECIMALS).family(),
        ColumnSpec::new("banked:ic", CellKind::Value, "IC the importer paid for the pair from the branch's first hour up to the since hour, across loads, in twenty-fourths of hundred-thousandths of an IC (each hour adds its daily rate); at least, naming why, after a gap, a load that missed hours or an hour whose rate was not recorded").label("Paid").unit("IC"),
        ColumnSpec::new("banked:ic:", CellKind::Value, "One resource's IC paid up to the since hour, counted as the pair total is").label("Resource").unit("IC").family(),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The sums run from the branch's first hour, across loads; an hour economy.trade refuses, a gap or hours missed at a load count nothing and leave every later total at least what was counted, naming why; a missing payment rate affects its resource and the pair total; a pair that stops trading keeps its total",
};

pub static TOTALS_DATASET: Dataset = Dataset {
    descriptor: &TRADE_TOTALS,
    inputs: &INPUTS,
    stored: Stored::Form(dataset::form::Form::new(dataset::form::Shape::Points, dataset::form::Carry::None, dataset::form::Served::Hours)),
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(dataset::totals::Totals::new(Box::new(Trade::new(facts)), dataset::totals::Spec { measured: |key| key == COL_IC || key.starts_with(IC_PART), named: &[], descriptor: &TRADE_TOTALS, gap: recording_line::GAP }).independent_rates(), facts, TOTALS_DATASET.inputs),
};

const INPUTS: [Input; 7] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::TradeFlows, columns: &["delivered", "factories"], keyed: false },
    Input { table: TableId::ResourceDefinitions, columns: &["token"], keyed: false },
    Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
    Input { table: TableId::CountryProductionModifiers, columns: &["power_raw", "trees"], keyed: false },
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &TRADE,
    inputs: &INPUTS,
    stored: Stored::Nothing,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Trade::new(facts), facts, DATASET.inputs),
};

const FLOWS_AT: usize = 2;
const DEFS_AT: usize = 3;
const TOKENS_AT: usize = 4;
const MODIFIERS_AT: usize = 5;
const LINKS_AT: usize = 6;

#[derive(Clone, Debug, PartialEq, Eq)]
struct PartCol {
    id: u32,
    key: String,
    ic_key: String,
    label: String,
    paint: Paint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Deal {
    delivered: Option<i64>,
    factories: Option<i64>,
}

#[derive(Clone, Debug)]
struct Amount {
    units: Option<i128>,
    ic: Result<i128, Arc<str>>,
}

impl Amount {
    const ZERO: Self = Self { units: Some(0), ic: Ok(0) };

    fn add(&mut self, deal: Deal, output: Option<&Output>) {
        self.units = match (self.units, deal.delivered) {
            (Some(sum), Some(val)) => sum.checked_add(i128::from(val)),
            _ => None,
        };
        let paid = match deal.factories {
            None => Err(Arc::from(FACTORIES_UNRECORDED)),
            Some(0) => Ok(0),
            Some(factories) => match output {
                Some(Ok(output)) => Ok(i128::from(factories) * i128::from(*output)),
                Some(Err(why)) => Err(Arc::clone(why)),
                None => Err(Arc::from(NO_MODIFIERS)),
            },
        };
        if let Ok(sum) = self.ic {
            self.ic = paid.and_then(|paid| sum.checked_add(paid).ok_or_else(|| Arc::from(OUTPUT_OUT_OF_RANGE)));
        }
    }
}

fn amount_format() -> Format {
    Format::Number(NumberFormat::new(DECIMALS))
}

const BASE_WIDTH: usize = 4;

fn base_columns() -> Vec<Column> {
    vec![
        Column::new(FROM, "Exporter").format(Format::Integer),
        Column::new(TO, "Importer").format(Format::Integer),
        Column::new(COL_DELIVERED, "Delivered").format(amount_format()),
        Column::new(COL_IC, "Paid").format(amount_format()),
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

fn units_value(units: Option<i128>) -> Value {
    units.map_or_else(|| Value::NotRecorded(reason(NOT_RECORDED)), fixed_amount)
}

fn ic_value(ic: &Result<i128, Arc<str>>) -> Value {
    match ic {
        Ok(raw) => fixed_amount(*raw),
        Err(why) => Value::NotRecorded(reason(why)),
    }
}

type Pair = (u32, u32);

fn pair_of(key: u128) -> Pair {
    (field_of_key(key, 104), field_of_key(key, 56))
}

fn buyer_of(key: u128) -> u32 {
    field_of_key(key, 32)
}

#[derive(Default)]
struct Pairs {
    deals: BTreeMap<u128, Deal>,
    of: BTreeMap<Pair, BTreeSet<u128>>,
    bought: HashMap<u32, BTreeSet<Pair>>,
    dealt: BTreeMap<u32, u32>,
    unplaced: u32,
}

impl Pairs {
    fn count(&mut self, key: u128, held: bool) {
        let pair = pair_of(key);
        if pair.0 == TagHolderRow::NONE || pair.1 == TagHolderRow::NONE {
            self.unplaced = if held { self.unplaced.saturating_add(1) } else { self.unplaced.saturating_sub(1) };
            return;
        }
        if pair.0 == pair.1 {
            return;
        }
        if held {
            self.of.entry(pair).or_default().insert(key);
            self.bought.entry(buyer_of(key)).or_default().insert(pair);
            *self.dealt.entry(key as u32).or_default() += 1;
            return;
        }
        if let Some(keys) = self.of.get_mut(&pair) {
            keys.remove(&key);
            if keys.is_empty() {
                self.of.remove(&pair);
            }
        }
        if let Some(deals) = self.dealt.get_mut(&(key as u32)) {
            *deals -= 1;
            if *deals == 0 {
                self.dealt.remove(&(key as u32));
            }
        }
    }

    fn set(&mut self, key: u128, deal: Deal) -> bool {
        let was = self.deals.insert(key, deal);
        if was.is_none() {
            self.count(key, true);
        }
        was != Some(deal)
    }

    fn remove(&mut self, key: u128) -> bool {
        let held = self.deals.remove(&key).is_some();
        if held {
            self.count(key, false);
        }
        held
    }
}

pub struct Trade {
    shown: Shown<u64>,
    names: Arc<Names>,
    delivered_col: usize,
    factories_col: usize,
    power_col: usize,
    trees_col: usize,
    link_col: usize,
    pairs: Pairs,
    flows_complete: bool,
    speed: Result<CivilianSpeed, Arc<str>>,
    raw_outputs: BTreeMap<u128, Output>,
    raw_outputs_loaded: bool,
    outputs: HashMap<u32, Option<Output>>,
    outputs_refused: Option<Arc<str>>,
    outputs_read: bool,
    by_place: BTreeSet<Pair>,
    defs: ResourceDefs,
    parts: Vec<PartCol>,
    owners: BTreeSet<u32>,
    stale: BTreeSet<Pair>,
    stale_all: bool,
    refused: Option<String>,
    seen_holding: u64,
}

impl Trade {
    pub fn new(facts: &Facts) -> Self {
        Self {
            shown: Shown::new(base_columns()),
            names: Arc::clone(&facts.names),
            delivered_col: fold::column(TableId::TradeFlows, "delivered"),
            factories_col: fold::column(TableId::TradeFlows, "factories"),
            power_col: fold::column(TableId::CountryProductionModifiers, "power_raw"),
            trees_col: fold::column(TableId::CountryProductionModifiers, "trees"),
            link_col: fold::column(TableId::CountryLinks, "canonical_slot"),
            pairs: Pairs::default(),
            flows_complete: false,
            speed: CivilianSpeed::read(&facts.definitions).map_err(Arc::from),
            raw_outputs: BTreeMap::new(),
            raw_outputs_loaded: false,
            outputs: HashMap::new(),
            outputs_refused: None,
            outputs_read: false,
            by_place: BTreeSet::new(),
            defs: ResourceDefs::new(),
            parts: Vec::new(),
            owners: BTreeSet::new(),
            stale: BTreeSet::new(),
            stale_all: true,
            refused: None,
            seen_holding: u64::MAX,
        }
    }

    fn columns(&self) -> Vec<Column> {
        let mut cols = base_columns();
        for part in &self.parts {
            cols.push(Column::new(part.key.as_str(), part.label.as_str()).format(amount_format()).paint(part.paint));
        }
        for part in &self.parts {
            cols.push(Column::new(part.ic_key.as_str(), part.label.as_str()).format(amount_format()).paint(part.paint));
        }
        cols
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        if !self.parts.is_empty() {
            self.parts.clear();
            self.shown.reset(base_columns());
        }
        self.owners.clear();
        self.stale_all = true;
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = Some(why.to_string());
    }

    fn deal(&self, flows_in: &In<'_>, slot: u32) -> Deal {
        Deal { delivered: flows_in.number(self.delivered_col, slot), factories: flows_in.number(self.factories_col, slot) }
    }

    fn update_flows(&mut self, flows_in: &In<'_>) {
        if !flows_in.complete() {
            self.pairs = Pairs::default();
            self.flows_complete = false;
            self.stale_all = true;
            return;
        }
        if flows_in.whole || !self.flows_complete {
            self.pairs = Pairs::default();
            for (slot, key) in flows_in.rows() {
                let deal = self.deal(flows_in, slot);
                self.pairs.set(key, deal);
            }
            self.flows_complete = true;
            self.stale_all = true;
            return;
        }
        if flows_in.quiet() {
            return;
        }
        for &(_, key) in flows_in.deleted() {
            if self.pairs.remove(key) {
                self.stale.insert(pair_of(key));
            }
        }
        for (slot, key) in flows_in.touched() {
            let deal = self.deal(flows_in, slot);
            if self.pairs.set(key, deal) {
                self.stale.insert(pair_of(key));
            }
        }
    }

    fn output_of(&self, mods_in: &In<'_>, slot: u32) -> Output {
        civilian_output(&self.speed, mods_in, slot, (self.power_col, self.trees_col), "importer")
    }

    fn update_outputs(&mut self, mods_in: &In<'_>, links_in: &In<'_>) {
        if self.outputs_read && self.outputs_refused.is_none() && mods_in.complete() && links_in.complete() && mods_in.quiet() && links_in.quiet() && !mods_in.moved && !links_in.moved {
            return;
        }
        self.outputs_read = true;
        self.outputs.clear();
        if let Some(why) = [mods_in, links_in].into_iter().find(|input| !input.complete()).map(|input| Arc::<str>::from(input.refusal())) {
            self.stale_all |= !self.raw_outputs.is_empty() || self.outputs_refused.as_ref() != Some(&why);
            self.raw_outputs.clear();
            self.raw_outputs_loaded = false;
            self.outputs_refused = Some(why);
            return;
        }
        self.stale_all |= self.outputs_refused.take().is_some();
        if !self.raw_outputs_loaded || mods_in.whole || mods_in.moved {
            self.raw_outputs = mods_in.rows().into_iter().map(|(slot, key)| (key, self.output_of(mods_in, slot))).collect();
            self.raw_outputs_loaded = true;
            self.stale_all = true;
            return;
        }
        let mut moved = Vec::new();
        for &(_, key) in mods_in.deleted() {
            if self.raw_outputs.remove(&key).is_some() {
                moved.push(key);
            }
        }
        for (slot, key) in mods_in.touched() {
            let next = self.output_of(mods_in, slot);
            if self.raw_outputs.get(&key) != Some(&next) {
                self.raw_outputs.insert(key, next);
                moved.push(key);
            }
        }
        for buyer in moved.iter().filter_map(|&key| u32::try_from(key).ok()) {
            self.stale.extend(self.pairs.bought.get(&buyer).into_iter().flatten());
        }
        self.stale.extend(&self.by_place);
    }

    fn output_at(&mut self, links_in: &In<'_>, place: u32) -> Option<Output> {
        if let Some(known) = self.outputs.get(&place) {
            return known.clone();
        }
        let mut found: Option<Output> = None;
        for (&key, output) in &self.raw_outputs {
            let canonical = links_in.find(key).and_then(|link| links_in.number(self.link_col, link)).and_then(|slot| u32::try_from(slot).ok());
            if canonical != Some(place) {
                continue;
            }
            found = Some(match found {
                Some(earlier) if &earlier != output => Err(Arc::from("The importer's civilian factory output is not known at this hour because two countries share its place")),
                _ => output.clone(),
            });
        }
        self.outputs.insert(place, found.clone());
        found
    }

    fn buyer_output(&mut self, links_in: &In<'_>, pair: Pair, buyer: u32) -> Option<Output> {
        if let Ok(speed) = &self.speed && speed.powered == speed.unpowered {
            return Some(Ok(speed.powered));
        }
        if let Some(why) = &self.outputs_refused {
            return Some(Err(Arc::clone(why)));
        }
        if let Some(output) = self.raw_outputs.get(&u128::from(buyer)) {
            return Some(output.clone());
        }
        self.by_place.insert(pair);
        self.output_at(links_in, pair.1)
    }

    fn show_pair(&mut self, links_in: &In<'_>, pair: Pair) {
        self.by_place.remove(&pair);
        let (from, to) = pair;
        let Some(keys) = self.pairs.of.get(&pair) else {
            self.shown.remove(pair_key(from, to));
            return;
        };
        let deals: Vec<(u128, Deal)> = keys.iter().filter_map(|key| Some((*key, *self.pairs.deals.get(key)?))).collect();
        let mut amounts: BTreeMap<u32, Amount> = BTreeMap::new();
        for (key, deal) in deals {
            let output = self.buyer_output(links_in, pair, buyer_of(key));
            amounts.entry(key as u32).or_insert(Amount::ZERO).add(deal, output.as_ref());
        }
        let mut total = Amount::ZERO;
        for amount in amounts.values() {
            total.units = total.units.zip(amount.units).and_then(|(sum, val)| sum.checked_add(val));
            if let Ok(sum) = total.ic {
                total.ic = amount.ic.clone().and_then(|val| sum.checked_add(val).ok_or_else(|| Arc::from(OUTPUT_OUT_OF_RANGE)));
            }
        }
        let mut cells = Vec::with_capacity(BASE_WIDTH + 2 * self.parts.len());
        cells.push(count(Some(i64::from(from)), None, None));
        cells.push(count(Some(i64::from(to)), None, None));
        cells.push(Cell::Value(units_value(total.units)));
        cells.push(Cell::Value(ic_value(&total.ic)));
        cells.extend(self.parts.iter().map(|part| Cell::Value(amounts.get(&part.id).map_or(Value::Zero, |amount| units_value(amount.units)))));
        cells.extend(self.parts.iter().map(|part| Cell::Value(amounts.get(&part.id).map_or(Value::Zero, |amount| ic_value(&amount.ic)))));
        self.shown.set(pair_key(from, to), RowKey::new(format!("{from}>{to}")), cells);
    }

    fn show_owner(&mut self, slot: u32) {
        let mut cells = vec![count(Some(i64::from(slot)), None, None), Cell::Empty, Cell::Value(Value::Zero), Cell::Value(Value::Zero)];
        cells.resize(BASE_WIDTH + 2 * self.parts.len(), Cell::Empty);
        self.shown.set(owner_key(slot), RowKey::new(slot.to_string()), cells);
    }

    fn name_parts(&mut self, tokens_in: &In<'_>) {
        let resolved = self.defs.resolved(tokens_in, &self.names);
        let parts: Vec<PartCol> = self
            .pairs
            .dealt
            .keys()
            .map(|&id| {
                let res = resolved.get(&id).cloned().unwrap_or_else(|| unresolved_resource(id, self.defs.missing_reason()));
                PartCol { id, key: res.column_key(PART), ic_key: res.column_key(IC_PART), label: res.column_label(), paint: res.paint() }
            })
            .collect();
        if parts != self.parts {
            self.parts = parts;
            self.shown.reset(self.columns());
            self.stale_all = true;
        }
    }
}

impl Fold for Trade {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let holders_changed = holding.version() != self.seen_holding || held.whole();
        self.seen_holding = holding.version();

        let (flows_in, tokens_in, links_in) = (at.input(FLOWS_AT), at.input(TOKENS_AT), at.input(LINKS_AT));
        self.update_flows(&flows_in);
        let defs_changed = self.defs.update(&at.input(DEFS_AT), &tokens_in);
        self.update_outputs(&at.input(MODIFIERS_AT), &links_in);

        let why = holding
            .refused()
            .cloned()
            .or_else(|| (!flows_in.complete()).then(|| flows_in.refused("Trade flows are")));
        if let Some(why) = why {
            self.refuse(why);
            return;
        }
        if self.refused.take().is_some() {
            self.shown.refuse(None);
        } else if !holders_changed && !defs_changed && !self.stale_all && self.stale.is_empty() {
            return;
        }

        if self.stale_all || defs_changed || !self.parts.iter().map(|part| part.id).eq(self.pairs.dealt.keys().copied()) {
            self.name_parts(&tokens_in);
        }
        let stale_all = std::mem::take(&mut self.stale_all);
        let mut stale = std::mem::take(&mut self.stale);
        if stale_all || holders_changed {
            let owners: BTreeSet<u32> = held.slots().collect();
            let new: Vec<u32> = owners.iter().copied().filter(|slot| stale_all || !self.owners.contains(slot)).collect();
            for &slot in self.owners.difference(&owners) {
                self.shown.remove(owner_key(slot));
            }
            self.owners = owners;
            for slot in new {
                self.show_owner(slot);
            }
        }
        if stale_all {
            stale = self.pairs.of.keys().copied().collect();
            stale.extend(self.shown.ids().map(|key| ((key >> 32) as u32, key as u32)).filter(|&(_, to)| to != u32::MAX));
        }
        for pair in stale {
            self.show_pair(&links_in, pair);
        }

        let unplaced = self.pairs.unplaced;
        let refused = if unplaced > 0 {
            let (noun, verb) = if unplaced == 1 { ("deal", "it is") } else { ("deals", "they are") };
            Some(reason(&format!("{unplaced} trade {noun} name a country the recording cannot link at this hour, so {verb} withheld")))
        } else {
            holding.unresolved().map(|why| reason(&why))
        };
        self.shown.populate(Population { refused, unplaced, breakdown: None });
    }

    fn gap(&mut self, why: &str) {
        self.pairs = Pairs::default();
        self.flows_complete = false;
        self.outputs.clear();
        self.by_place.clear();
        self.stale.clear();
        self.outputs_refused = None;
        self.outputs_read = false;
        self.defs.forget();
        self.seen_holding = u64::MAX;
        self.refused = None;
        self.refuse(why.to_owned());
    }

    fn table(&self) -> &dyn dataset::ShownOut {
        &self.shown
    }

    fn table_mut(&mut self) -> &mut dyn dataset::ShownOut {
        &mut self.shown
    }
}
