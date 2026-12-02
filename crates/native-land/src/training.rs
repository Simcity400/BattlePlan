use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Bound, Fixed, Format, Text, TextValue, Value};

use crate::template::{self, share};

pub const COUNTRY: ColumnSpec = ColumnSpec::new("country", CellKind::Text, "The tag of the country training the divisions, as world.countries shows it").label("Country");
pub const PARENT: ColumnSpec = ColumnSpec::new("parent", CellKind::Text, "Empty on a training order's row; on a division's row, the key of the order it trains under");
pub const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "On an order's row, its template's name; on a division's row, the division's own recorded name, or else its place in the order, partial with the reason the game's generated name is not given").label("Division");
pub const COUNTER: ColumnSpec = ColumnSpec::new("counter", CellKind::Art, "On an order's row, its template's counter, drawn from the installed game; empty on a division's row");
pub const DIVISIONS: ColumnSpec = ColumnSpec::new("divisions", CellKind::Value, "On an order's row, the divisions training in parallel under it; not applicable on a division's row").label("Divisions").unit("divisions");
pub const TRAINING: ColumnSpec = ColumnSpec::new("training", CellKind::Value, "On a division's row, its training as a share of its maximum, in percentage points, five decimals; not applicable on an order's row").label("Training").unit("%").decimals(5);
pub const MANPOWER: ColumnSpec = ColumnSpec::new("manpower", CellKind::Value, "Manpower the division holds, the sum of its recorded available entries as the game adds them; on an order's row, the sum over its divisions").label("Manpower").unit("men");
pub const NEEDED: ColumnSpec = ColumnSpec::new("needed", CellKind::Value, "Manpower the division still needs, the sum of its recorded needed entries; on an order's row, the sum over its divisions").label("Manpower needed").unit("men");
pub const ORDINAL: ColumnSpec = ColumnSpec::new("ordinal", CellKind::Value, "The order's place in its country's training queue, or the division's place in its order, as the game orders them").label("Order");

pub const COLUMNS: [ColumnSpec; 9] = [COUNTRY, PARENT, NAME, COUNTER, DIVISIONS, TRAINING, MANPOWER, NEEDED, ORDINAL];

pub static TRAINING_QUEUE: Descriptor = Descriptor {
    name: "land.training",
    version: 1,
    title: "Training queue",
    shape: Shape::Table,
    key: "o<order handle> for each training order of a country a slot holds, and o<order>/l<line handle> for each division training under it",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A figure the recording does not hold is not recorded with its reason, never zero: manpower while DeploymentManpower is not complete, training while a division's maximum is not recorded. A division the game names from its template's name group is shown by its place in the order, partial with that reason. An order whose country has no recorded link, or no slot holds, is counted as not placed; the hour is refused, naming why, while DeploymentConveyors, DeploymentLines or CountryLinks is not complete or who holds each tag is not known",
};

const LINKS: usize = 2;
const ORDERS: usize = 3;
const LINES: usize = 4;
const MANPOWER_ROWS: usize = 5;
const ROSTER: usize = 6;
const ICONS: usize = 7;

const ORDER_FIELDS: [&str; 3] = ["country", "template", "ordinal"];
const LINE_FIELDS: [&str; 6] = ["conveyor", "ordinal", "training_raw", "max_training_raw", "custom_name", "custom_flag_b"];

pub static DATASET: Dataset = Dataset {
    descriptor: &TRAINING_QUEUE,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
        Input { table: TableId::DeploymentConveyors, columns: &ORDER_FIELDS, keyed: true },
        Input { table: TableId::DeploymentLines, columns: &LINE_FIELDS, keyed: true },
        Input { table: TableId::DeploymentManpower, columns: &["amount"], keyed: false },
        Input { table: TableId::DivisionTemplates, columns: &template::NAME_FIELDS, keyed: true },
        Input { table: TableId::DivisionTemplateIcons, columns: &template::ICON_FIELDS, keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Training::new(Arc::clone(&facts.names)), facts, DATASET.inputs),
};

pub const UNPLACED: &str = "Some training orders are not listed: their country has no recorded link, or no slot holds it, at this hour";
pub const GENERATED: &str = "The game names this division from its template's name group, which the recording's facts do not give yet";
pub const SCRIPTED: &str = "This division's name is scripted text, which a table does not evaluate";
const NO_MAXIMUM: &str = "Maximum training not recorded";
const ON_DIVISION: &str = "Shown on each division";
const ON_ORDER: &str = "Shown on the order";

type Id = (u64, u64);

pub fn division_name(custom: &[u8], scripted: bool, ordinal: i64) -> TextValue {
    if !custom.is_empty() && !scripted {
        return std::str::from_utf8(custom).ok().and_then(|name| Text::new(name).ok()).map_or_else(|| TextValue::NotRecorded(reason("The division's recorded name is not text")), TextValue::Known);
    }
    let why = if custom.is_empty() { GENERATED } else { SCRIPTED };
    match Text::new(format!("Division {} in training", ordinal.saturating_add(1))) {
        Ok(text) => TextValue::Partial { text, reason: reason(why), bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason(why)),
    }
}

pub struct Training {
    names: Arc<Names>,
    shown: Shown<Id>,
    line_order: HashMap<u64, u64>,
    lines: HashMap<u64, BTreeSet<u64>>,
    manpower: HashMap<u64, BTreeMap<(u8, u32), i32>>,
    by_template: HashMap<u64, BTreeSet<u64>>,
    templates: HashMap<u64, u64>,
    rows: HashMap<u64, BTreeSet<Id>>,
    unplaced: BTreeSet<u64>,
    look: template::Look,
    link: usize,
    order: [usize; 3],
    line: [usize; 6],
    amount: usize,
    refused: bool,
    seen: u64,
}

fn manpower_key(key: u128) -> (u64, u8, u32) {
    ((key >> 33) as u64, ((key >> 32) & 1) as u8, key as u32)
}

fn sum(mut values: impl Iterator<Item = Option<i64>>) -> Option<i64> {
    values.try_fold(0i64, |sum, value| value.map(|v| sum.saturating_add(v)))
}

impl Training {
    pub fn new(names: Arc<Names>) -> Self {
        let columns = COLUMNS.iter().map(|c| match c.key {
            "training" => Column::new(c.key, c.label).format(Format::Progress),
            _ if matches!(c.kind, CellKind::Value) => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        });
        Self {
            names,
            shown: Shown::new(columns.collect()),
            line_order: HashMap::new(),
            lines: HashMap::new(),
            manpower: HashMap::new(),
            by_template: HashMap::new(),
            templates: HashMap::new(),
            rows: HashMap::new(),
            unplaced: BTreeSet::new(),
            look: template::Look::default(),
            link: fold::column(TableId::CountryLinks, "canonical_slot"),
            order: ORDER_FIELDS.map(|f| fold::column(TableId::DeploymentConveyors, f)),
            line: LINE_FIELDS.map(|f| fold::column(TableId::DeploymentLines, f)),
            amount: fold::column(TableId::DeploymentManpower, "amount"),
            refused: false,
            seen: u64::MAX,
        }
    }

    fn place(&mut self, line: u64, order: Option<u64>, dirty: &mut BTreeSet<u64>) {
        let old = match order {
            Some(order) => self.line_order.insert(line, order),
            None => self.line_order.remove(&line),
        };
        if let Some(old) = old {
            dirty.insert(old);
            if let Some(set) = self.lines.get_mut(&old) {
                set.remove(&line);
                if set.is_empty() {
                    self.lines.remove(&old);
                }
            }
        }
        if let Some(order) = order {
            dirty.insert(order);
            self.lines.entry(order).or_default().insert(line);
        }
    }

    fn follow(&mut self, at: &Hour<'_>, dirty: &mut BTreeSet<u64>) {
        let (lines, manpower) = (at.input(LINES), at.input(MANPOWER_ROWS));
        if lines.whole {
            self.line_order.clear();
            self.lines.clear();
            for (slot, key) in lines.rows() {
                let order = lines.number(self.line[0], slot).map(|order| order as u64);
                self.place(key as u64, order, dirty);
            }
        } else {
            for &(_, key) in lines.deleted() {
                self.place(key as u64, None, dirty);
            }
            for (slot, key) in lines.touched() {
                let order = lines.number(self.line[0], slot).map(|order| order as u64);
                self.place(key as u64, order, dirty);
            }
        }
        let column = self.amount;
        let amount_of = |slot: u32| i32::try_from(manpower.number(column, slot).unwrap_or(0)).unwrap_or(0);
        let mut put = |this: &mut Self, key: u128, amount: Option<i32>| {
            let (line, side, ordinal) = manpower_key(key);
            match amount {
                Some(amount) => {
                    this.manpower.entry(line).or_default().insert((side, ordinal), amount);
                }
                None => {
                    if let Some(entries) = this.manpower.get_mut(&line) {
                        entries.remove(&(side, ordinal));
                        if entries.is_empty() {
                            this.manpower.remove(&line);
                        }
                    }
                }
            }
            if let Some(&order) = this.line_order.get(&line) {
                dirty.insert(order);
            }
        };
        if manpower.whole {
            self.manpower.clear();
            for (slot, key) in manpower.rows() {
                put(self, key, Some(amount_of(slot)));
            }
        } else {
            for &(_, key) in manpower.deleted() {
                put(self, key, None);
            }
            for (slot, key) in manpower.touched() {
                put(self, key, Some(amount_of(slot)));
            }
        }
    }

    fn template_of(&mut self, order: u64, template: Option<u64>) {
        let old = match template {
            Some(template) => self.templates.insert(order, template),
            None => self.templates.remove(&order),
        };
        if old == template {
            return;
        }
        if let Some(old) = old
            && let Some(set) = self.by_template.get_mut(&old)
        {
            set.remove(&order);
            if set.is_empty() {
                self.by_template.remove(&old);
            }
        }
        if let Some(template) = template {
            self.by_template.entry(template).or_default().insert(order);
        }
    }

    fn manpower_of(&self, manpower: &In<'_>, line: u64) -> (Value, Value) {
        if !manpower.complete() {
            let why = format!("Training manpower was not read whole: {}", manpower.refusal(TableId::DeploymentManpower));
            return (Value::NotRecorded(reason(&why)), Value::NotRecorded(reason(&why)));
        }
        let entries = self.manpower.get(&line);
        let side = |wanted: u8| entries.into_iter().flatten().filter(|((side, _), _)| *side == wanted).fold(0i32, |sum, (_, &amount)| sum.wrapping_add(amount));
        (Value::known(Fixed::integer(i128::from(side(0)))), Value::known(Fixed::integer(i128::from(side(1)))))
    }

    fn order(&mut self, order: u64, held: &Holders, at: &Hour<'_>) {
        let mut rows: BTreeMap<Id, (RowKey, Vec<Cell>)> = BTreeMap::new();
        let (links, orders, lines, manpower, roster, icons) = (at.input(LINKS), at.input(ORDERS), at.input(LINES), at.input(MANPOWER_ROWS), at.input(ROSTER), at.input(ICONS));
        match orders.find(u128::from(order)) {
            None => {
                self.unplaced.remove(&order);
                self.template_of(order, None);
            }
            Some(found) => {
                let fields = self.order;
                let number = |at: usize| orders.number(fields[at], found);
                let template = number(1).map_or(0, |t| t as u64);
                self.template_of(order, Some(template));
                let slot = number(0).and_then(|raw| links.find(u128::from(raw as u64))).and_then(|row| links.number(self.link, row)).and_then(|slot| u32::try_from(slot).ok());
                match slot.filter(|&slot| held.holding().held(slot)).and_then(|slot| Some((slot, held.country(slot)?))) {
                    None => {
                        self.unplaced.insert(order);
                    }
                    Some((slot, country)) => {
                        self.unplaced.remove(&order);
                        let tag = country.cells[3].clone();
                        let key = format!("o{order}");
                        let mut members: Vec<(i64, u64, u32)> = self.lines.get(&order).into_iter().flatten().filter_map(|&line| Some((line, lines.find(u128::from(line))?))).map(|(line, row)| (lines.number(self.line[1], row).unwrap_or(0), line, row)).collect();
                        members.sort_unstable();
                        let mut totals = (Vec::new(), Vec::new());
                        for &(ordinal, line, row) in &members {
                            let custom = lines.text(self.line[4], row).unwrap_or_default();
                            let name = division_name(custom, lines.number(self.line[5], row).unwrap_or(0) != 0, ordinal);
                            let training = share(lines.number(self.line[2], row), lines.number(self.line[3], row).filter(|&max| max > 0), NO_MAXIMUM);
                            let (have, need) = self.manpower_of(&manpower, line);
                            totals.0.push(have.measured().map(|v| v.trunc() as i64));
                            totals.1.push(need.measured().map(|v| v.trunc() as i64));
                            let cells = vec![
                                tag.clone(),
                                Cell::Text(template::known(&key)),
                                Cell::Text(name),
                                Cell::Empty,
                                Cell::Value(Value::NotApplicable(reason(ON_ORDER))),
                                Cell::Value(training),
                                Cell::Value(have),
                                Cell::Value(need),
                                Cell::Value(Value::known(Fixed::integer(i128::from(ordinal)))),
                            ];
                            rows.insert((order, line), (RowKey::new(format!("{key}/l{line}")), cells));
                        }
                        let total = |values: &[Option<i64>]| match sum(values.iter().copied()) {
                            Some(total) => Value::known(Fixed::integer(i128::from(total))),
                            None => Value::NotRecorded(reason("A division's manpower was not read whole")),
                        };
                        let name = self.look.name(&self.names, template::tag(held, slot), &roster, template);
                        let cells = vec![
                            tag,
                            Cell::Empty,
                            Cell::Text(name),
                            self.look.counter(&icons, template).map_or(Cell::Empty, Cell::Art),
                            Cell::Value(Value::known(Fixed::integer(members.len() as i128))),
                            Cell::Value(Value::NotApplicable(reason(ON_DIVISION))),
                            Cell::Value(total(&totals.0)),
                            Cell::Value(total(&totals.1)),
                            Cell::Value(template::count(number(2), "The order's place in the queue was not recorded")),
                        ];
                        rows.insert((order, 0), (RowKey::new(key), cells));
                    }
                }
            }
        }
        let old = self.rows.remove(&order).unwrap_or_default();
        for id in old.iter().filter(|id| !rows.contains_key(id)) {
            self.shown.remove(*id);
        }
        if !rows.is_empty() {
            self.rows.insert(order, rows.keys().copied().collect());
        }
        for (id, (key, cells)) in rows {
            self.shown.set(id, key, cells);
        }
    }

    fn population(&self) -> Population {
        let unplaced = u32::try_from(self.unplaced.len()).unwrap_or(u32::MAX);
        Population { refused: (unplaced > 0).then(|| reason(UNPLACED)), unplaced, breakdown: None }
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.rows.clear();
        self.unplaced.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }
}

fn keys(input: &In<'_>) -> impl Iterator<Item = u128> {
    input.touched().into_iter().chain(input.deleted().iter().copied()).map(|(_, key)| key)
}

impl Fold for Training {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let (holders, links, orders, lines) = (at.input(0), at.input(LINKS), at.input(ORDERS), at.input(LINES));
        let mut dirty: BTreeSet<u64> = BTreeSet::new();
        self.follow(at, &mut dirty);
        let why = holding.refused().map(str::to_owned).or_else(|| {
            [(links, TableId::CountryLinks), (orders, TableId::DeploymentConveyors), (lines, TableId::DeploymentLines)]
                .into_iter()
                .find(|(table, _)| !table.complete())
                .map(|(table, id)| format!("The training queue is not known at this hour: {}", table.refusal(id)))
        });
        if let Some(why) = why {
            if !self.refused || links.moved || orders.moved || lines.moved || holders.moved {
                self.refuse(&why);
            }
            return;
        }
        let moved = |input: usize| {
            let table = at.input(input);
            table.whole || table.moved
        };
        let all = self.refused || !links.quiet() || [LINKS, ORDERS, LINES, MANPOWER_ROWS, ROSTER, ICONS].into_iter().any(moved) || held.renamed() || holding.version() != self.seen;
        self.seen = holding.version();
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        if all {
            dirty.extend(orders.rows().into_iter().map(|(_, key)| key as u64));
            dirty.extend(self.rows.keys().copied());
            dirty.extend(self.unplaced.iter().copied());
        } else {
            dirty.extend(keys(&orders).map(|key| key as u64));
            for template in keys(&at.input(ROSTER)).chain(keys(&at.input(ICONS))) {
                dirty.extend(self.by_template.get(&(template as u64)).into_iter().flatten().copied());
            }
        }
        for order in dirty {
            self.order(order, held, at);
        }
        let population = self.population();
        self.shown.populate(population);
    }

    fn gap(&mut self, why: &str) {
        self.seen = u64::MAX;
        self.line_order.clear();
        self.lines.clear();
        self.manpower.clear();
        self.by_template.clear();
        self.templates.clear();
        self.refuse(why);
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
