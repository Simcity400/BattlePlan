use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, count, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use game_model::production_detail::modifier_keys::OUT_OF_POWER_IMPACT_FACTOR;
use game_model::resources::DECIMALS;
use replay_data::rows::{ProductionModifierTree, TableId, TagHolderRow, field_of_key};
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
const ONE: i64 = 100_000;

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
    version: 2,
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
    missing: "The sums run from the branch's first hour, across loads; an hour economy.trade refuses, a gap or hours missed at a load count nothing and leave every later total at least what was counted, naming why; a pair that stops trading keeps its total",
};

pub static TOTALS_DATASET: Dataset = Dataset {
    descriptor: &TRADE_TOTALS,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(crate::totals::Totals::new(Box::new(Trade::new(facts)), crate::totals::Spec { measured: |key| key == COL_IC || key.starts_with(IC_PART), named: &[], descriptor: &TRADE_TOTALS }), facts, TOTALS_DATASET.inputs),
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
    stored: Stored::Chain,
    seed: Seed::Hour,
    series: false,
    open: |_, facts| fold::lent(Trade::new(facts), facts, DATASET.inputs),
};

const FLOWS_AT: usize = 2;
const DEFS_AT: usize = 3;
const TOKENS_AT: usize = 4;
const MODIFIERS_AT: usize = 5;
const LINKS_AT: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CivilianSpeed {
    pub unpowered: i64,
    pub powered: i64,
}

impl CivilianSpeed {
    pub fn read(definitions: &Definitions) -> Result<Self, String> {
        let define = |name: &str| definitions.define_fixed5("NProduction", name).map_err(|_| "The game's factory speed could not be read from the recording's game content".to_owned());
        Ok(Self { unpowered: define("BASE_FACTORY_SPEED")?, powered: define("POWERED_FACTORY_SPEED")? })
    }

    pub fn output(self, power_raw: i64, power_impact: i64) -> Option<i64> {
        let power = (power_impact.checked_add(ONE)?.checked_mul(power_raw)? / ONE).max(0);
        (power.checked_mul(self.powered.checked_sub(self.unpowered)?)? / ONE).checked_add(self.unpowered)
    }
}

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

pub(crate) type Output = Result<i64, Arc<str>>;

pub(crate) fn civilian_output(speed: &Result<CivilianSpeed, Arc<str>>, mods_in: &In<'_>, slot: u32, (power_col, trees_col): (usize, usize), who: &str) -> Output {
    let speed = speed.as_ref().map_err(Arc::clone)?;
    let power = mods_in.number(power_col, slot).ok_or_else(|| Arc::from(format!("The {who}'s power share was not recorded at this hour")))?;
    let trees = match mods_in.opaque::<Vec<ProductionModifierTree>>(trees_col, slot) {
        Some(Ok(trees)) => trees,
        Some(Err(_)) => return Err(Arc::from(format!("The {who}'s civilian factory output is not known"))),
        None => return Err(Arc::from(format!("The {who}'s production modifiers were not recorded at this hour"))),
    };
    let tree = trees.iter().find(|tree| tree.key == OUT_OF_POWER_IMPACT_FACTOR).ok_or_else(|| Arc::from(format!("The {who}'s power impact modifier was not recorded")))?;
    if !tree.failure.is_empty() {
        return Err(Arc::from(format!("The {who}'s civilian factory output is not known")));
    }
    let impact = tree.nodes.first().map_or(0, |node| node.value);
    speed.output(power, impact).ok_or_else(|| Arc::from(format!("The {who}'s civilian factory output is out of range")))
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

pub struct Trade {
    shown: Shown<u64>,
    names: Arc<Names>,
    delivered_col: usize,
    factories_col: usize,
    power_col: usize,
    trees_col: usize,
    link_col: usize,
    deals: BTreeMap<u128, Deal>,
    flows_complete: bool,
    speed: Result<CivilianSpeed, Arc<str>>,
    raw_outputs: BTreeMap<u128, Output>,
    raw_outputs_loaded: bool,
    outputs: BTreeMap<u32, Output>,
    outputs_refused: Option<Arc<str>>,
    outputs_read: bool,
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
            factories_col: fold::column(TableId::TradeFlows, "factories"),
            power_col: fold::column(TableId::CountryProductionModifiers, "power_raw"),
            trees_col: fold::column(TableId::CountryProductionModifiers, "trees"),
            link_col: fold::column(TableId::CountryLinks, "canonical_slot"),
            deals: BTreeMap::new(),
            flows_complete: false,
            speed: CivilianSpeed::read(&facts.definitions).map_err(Arc::from),
            raw_outputs: BTreeMap::new(),
            raw_outputs_loaded: false,
            outputs: BTreeMap::new(),
            outputs_refused: None,
            outputs_read: false,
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
        self.keys.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = Some(why.to_string());
    }

    fn deal(&self, flows_in: &In<'_>, slot: u32) -> Deal {
        Deal { delivered: flows_in.number(self.delivered_col, slot), factories: flows_in.number(self.factories_col, slot) }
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
                self.deals.insert(key, self.deal(flows_in, slot));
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
            let deal = self.deal(flows_in, slot);
            changed |= self.deals.insert(key, deal) != Some(deal);
        }
        changed
    }

    fn output_of(&self, mods_in: &In<'_>, slot: u32) -> Output {
        civilian_output(&self.speed, mods_in, slot, (self.power_col, self.trees_col), "importer")
    }

    fn update_outputs(&mut self, mods_in: &In<'_>, links_in: &In<'_>) -> bool {
        if self.outputs_read && mods_in.quiet() && links_in.quiet() && !mods_in.whole && !links_in.whole && !mods_in.moved && !links_in.moved {
            return false;
        }
        let was_read = self.outputs_read;
        self.outputs_read = true;
        if !mods_in.complete() {
            let earlier_refused = self.outputs_refused.take();
            let had_outputs = !self.outputs.is_empty();
            self.outputs.clear();
            self.raw_outputs.clear();
            self.raw_outputs_loaded = false;
            self.outputs_refused = Some(Arc::from(mods_in.refusal()));
            return had_outputs || self.outputs_refused != earlier_refused;
        }
        if !links_in.complete() {
            let earlier_refused = self.outputs_refused.take();
            let had_outputs = !self.outputs.is_empty();
            self.outputs.clear();
            self.raw_outputs.clear();
            self.raw_outputs_loaded = false;
            self.outputs_refused = Some(Arc::from(links_in.refusal()));
            return had_outputs || self.outputs_refused != earlier_refused;
        }
        let mut raw_changed = !was_read || self.outputs_refused.is_some();
        if !self.raw_outputs_loaded || mods_in.whole || mods_in.moved {
            self.raw_outputs.clear();
            for (slot, key) in mods_in.rows() {
                self.raw_outputs.insert(key, self.output_of(mods_in, slot));
            }
            self.raw_outputs_loaded = true;
            raw_changed = true;
        } else if !mods_in.quiet() {
            for &(_, key) in mods_in.deleted() {
                raw_changed |= self.raw_outputs.remove(&key).is_some();
            }
            for (slot, key) in mods_in.touched() {
                let next = self.output_of(mods_in, slot);
                raw_changed |= self.raw_outputs.insert(key, next.clone()).as_ref() != Some(&next);
            }
        }
        let links_changed = links_in.whole || links_in.moved || !links_in.quiet();
        if !raw_changed && !links_changed {
            return false;
        }
        let (earlier, earlier_refused) = (std::mem::take(&mut self.outputs), self.outputs_refused.take());
        for (&key, output) in &self.raw_outputs {
            let Some(canonical) = links_in.find(key).and_then(|link| links_in.number(self.link_col, link)).and_then(|slot| u32::try_from(slot).ok()) else {
                continue;
            };
            let merged = match self.outputs.remove(&canonical) {
                Some(earlier) if &earlier != output => Err(Arc::from("The importer's civilian factory output is not known at this hour because two countries share its place")),
                _ => output.clone(),
            };
            self.outputs.insert(canonical, merged);
        }
        self.outputs != earlier || self.outputs_refused != earlier_refused
    }

    fn buyer_output(&self, slot: u32) -> Option<Output> {
        match &self.outputs_refused {
            Some(why) => Some(Err(Arc::clone(why))),
            None => self.outputs.get(&slot).cloned(),
        }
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
        let outputs_changed = self.update_outputs(&at.input(MODIFIERS_AT), &at.input(LINKS_AT));

        let why = holding
            .refused()
            .cloned()
            .or_else(|| (!flows_in.complete()).then(|| flows_in.refused("Trade flows are")));
        if let Some(why) = why {
            self.refuse(why);
            return;
        }

        let was_refused = self.refused.is_some();
        if was_refused {
            self.shown.refuse(None);
            self.refused = None;
        } else if !holders_changed && !flows_changed && !defs_changed && !outputs_changed {
            return;
        }

        let mut pairs: BTreeMap<(u32, u32), BTreeMap<u32, Amount>> = BTreeMap::new();
        let mut dealt: BTreeSet<u32> = BTreeSet::new();
        let mut unplaced: u32 = 0;

        for (&key, &deal) in &self.deals {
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
            let output = self.buyer_output(buyer_slot);
            pairs.entry((seller_slot, buyer_slot)).or_default().entry(resource).or_insert(Amount::ZERO).add(deal, output.as_ref());
        }

        let resolved = self.defs.resolved(&tokens_in, &self.names);
        let next_parts: Vec<PartCol> = dealt
            .iter()
            .map(|&id| {
                let res = resolved.get(&id).cloned().unwrap_or_else(|| unresolved_resource(id, self.defs.missing_reason()));
                PartCol { id, key: res.column_key(PART), ic_key: res.column_key(IC_PART), label: res.column_label(), paint: res.paint() }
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
        let width = base_columns().len() + 2 * self.parts.len();

        for slot in slots {
            let key = owner_key(slot);
            next_keys.insert(key);
            let mut cells = Vec::with_capacity(width);
            cells.push(count(Some(i64::from(slot)), None, None));
            cells.push(Cell::Empty);
            cells.push(Cell::Value(Value::Zero));
            cells.push(Cell::Value(Value::Zero));
            cells.resize(width, Cell::Empty);
            self.shown.set(key, RowKey::new(slot.to_string()), cells);
        }

        for ((from, to), amounts) in pairs {
            let key = pair_key(from, to);
            next_keys.insert(key);
            let mut total = Amount::ZERO;
            for amount in amounts.values() {
                total.units = total.units.zip(amount.units).and_then(|(sum, val)| sum.checked_add(val));
                if let Ok(sum) = total.ic {
                    total.ic = amount.ic.clone().and_then(|val| sum.checked_add(val).ok_or_else(|| Arc::from(OUTPUT_OUT_OF_RANGE)));
                }
            }
            let mut cells = Vec::with_capacity(width);
            cells.push(count(Some(i64::from(from)), None, None));
            cells.push(count(Some(i64::from(to)), None, None));
            cells.push(Cell::Value(units_value(total.units)));
            cells.push(Cell::Value(ic_value(&total.ic)));
            for part in &self.parts {
                cells.push(Cell::Value(amounts.get(&part.id).map_or(Value::Zero, |amount| units_value(amount.units))));
            }
            for part in &self.parts {
                cells.push(Cell::Value(amounts.get(&part.id).map_or(Value::Zero, |amount| ic_value(&amount.ic))));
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
        self.outputs.clear();
        self.outputs_refused = None;
        self.outputs_read = false;
        self.defs.forget();
        self.seen_holding = u64::MAX;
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

    fn pure_snapshot(&self) -> bool {
        true
    }

    fn direct_snapshot(&self) -> bool {
        true
    }
}
