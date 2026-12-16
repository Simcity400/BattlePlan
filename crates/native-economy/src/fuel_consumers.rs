use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Hour, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, PAINT, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column, Paint, RowKey};
use widget_data::{Fixed, Format, NumberFormat, TextValue, Value};

pub const DECIMALS: u8 = 5;
pub const HOURS_A_DAY: i128 = 24;
pub const REQUESTED: &str = "requested";
pub const RECEIVED: &str = "received";
pub const PRIORITY: &str = "priority";
pub const BRANCH_LABELS: [&str; 3] = ["TOPBAR_ARMY", "TOPBAR_AIR", "TOPBAR_NAVY"];
pub const BEYOND: &str = "The game's fuel panel names only three fuel consumers, and this is not one of them";
pub const UNREAD: &str = "The fuel this branch requested or received was not recorded at this hour";
const OUT_OF_RANGE: &str = "The recorded fuel figure is out of range";
const UNHELD: &str = "Some fuel consumers are left out because their country is not known at this hour";

pub static FUEL_CONSUMERS: Descriptor = Descriptor {
    name: "economy.fuel-consumers",
    version: 2,
    title: "Fuel requested and received by branch",
    shape: Shape::Table,
    key: "branch#<index> for a branch's name row (the fuel panel's three and any further consumer index recorded), or <slot>/<index> for one country slot's consumer of that branch",
    columns: &[
        ColumnSpec::new(NAME.key, CellKind::Text, "The branch's name from the recording's own localisation on a branch row; empty on a consumer row").label("Branch"),
        ColumnSpec::new(PAINT.key, CellKind::Paint, "The branch's series paint by its consumer index on a branch row; empty on a consumer row").label("Paint"),
        ColumnSpec::new(ART.key, CellKind::Art, "Empty: the branch insignia comes from an interface window the recording does not describe").label("Icon"),
        ColumnSpec::new(REQUESTED, CellKind::Value, "Fuel the branch requested a day, as the game's fuel panel shows it: the hourly request (recorded in hundred-thousandths) times 24; empty on a branch row").label("Requested").unit("Fuel Per Day").decimals(DECIMALS),
        ColumnSpec::new(RECEIVED, CellKind::Value, "Fuel the branch received a day, as the game's fuel panel shows it: the hourly receipt (recorded in hundred-thousandths) times 24; empty on a branch row").label("Received").unit("Fuel Per Day").decimals(DECIMALS),
        ColumnSpec::new(PRIORITY, CellKind::Value, "The consumer's fuel priority as the game holds it (CountryFuelConsumers.priority); empty on a branch row").label("Priority"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or CountryFuelConsumers is not complete; a branch the recording's localisation does not name keeps its reason; a consumer of a country no tag holds is left out and counted",
};

const FIELDS: [&str; 3] = ["requested_raw", "received_raw", "priority"];
const INPUTS: [Input; 3] = [HOLDER_TABLES[0], HOLDER_TABLES[1], Input { table: TableId::CountryFuelConsumers, columns: &FIELDS, keyed: false }];

pub static DATASET: Dataset = Dataset {
    descriptor: &FUEL_CONSUMERS,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::Hour,
    series: false,
    open: |_, facts| fold::lent(FuelConsumers::new(facts), facts, DATASET.inputs),
};

pub fn branch_key(index: u32) -> RowKey {
    RowKey::new(format!("branch#{index}"))
}

pub fn consumer_key(slot: u64, index: u32) -> RowKey {
    RowKey::new(format!("{slot}/{index}"))
}

fn branch_id(index: u32) -> u64 {
    (u64::from(u32::MAX) << 32) | u64::from(index)
}

fn amount(raw: Option<i64>) -> Cell {
    Cell::Value(match raw {
        Some(raw) => Fixed::new(i128::from(raw) * HOURS_A_DAY, DECIMALS).map_or_else(|_| Value::NotRecorded(reason(OUT_OF_RANGE)), Value::known),
        None => Value::NotRecorded(reason(UNREAD)),
    })
}

pub struct FuelConsumers {
    shown: Shown<u64>,
    names: Arc<Names>,
    columns: [usize; 3],
    seen: u64,
    refused: Option<String>,
}

impl FuelConsumers {
    pub fn new(facts: &Facts) -> Self {
        let figure = Format::Number(NumberFormat::new(2));
        let columns = FUEL_CONSUMERS
            .columns
            .iter()
            .map(|c| match c.key {
                PRIORITY => Column::new(c.key, c.label).format(Format::Integer),
                _ if c.kind == CellKind::Value => Column::new(c.key, c.label).format(figure.clone()),
                _ => Column::new(c.key, c.label),
            })
            .collect();
        Self {
            shown: Shown::new(columns),
            names: Arc::clone(&facts.names),
            columns: FIELDS.map(|f| fold::column(TableId::CountryFuelConsumers, f)),
            seen: u64::MAX,
            refused: None,
        }
    }

    fn branch_name(&self, index: u32) -> TextValue {
        match BRANCH_LABELS.get(index as usize) {
            Some(key) => self.names.text(key),
            None => TextValue::NotRecorded(reason(BEYOND)),
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = Some(why.to_string());
    }
}

impl Fold for FuelConsumers {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let consumers = at.input(2);
        let why = holding
            .refused()
            .cloned()
            .or_else(|| (!consumers.complete()).then(|| consumers.refused("Fuel consumers are")));
        if let Some(why) = why {
            self.refuse(why);
            return;
        }
        let holders_moved = holding.version() != self.seen || held.whole() || held.renamed();
        self.seen = holding.version();
        if consumers.quiet() && !consumers.whole && !consumers.moved && !holders_moved && self.refused.is_none() {
            return;
        }
        self.refused = None;
        self.shown.refuse(None);
        let mut rows: BTreeMap<u64, Vec<Cell>> = BTreeMap::new();
        let mut keys: BTreeMap<u64, RowKey> = BTreeMap::new();
        let mut indices: BTreeSet<u32> = (0..u32::try_from(BRANCH_LABELS.len()).unwrap_or(0)).collect();
        let mut unheld = 0_u32;
        for (row, key) in consumers.rows() {
            let (id, index) = ((key >> 32) as u32, key as u32);
            let slots: Vec<u32> = holding.slots_of_id(id).filter(|&slot| holding.held(slot)).collect();
            if slots.is_empty() {
                unheld += 1;
                continue;
            }
            indices.insert(index);
            let [requested, received, priority] = self.columns.map(|column| consumers.number(column, row));
            let priority = priority.map_or(Cell::Empty, |p| Cell::Value(Value::known(Fixed::integer(i128::from(p)))));
            for slot in slots {
                let id = (u64::from(slot) << 32) | u64::from(index);
                keys.insert(id, consumer_key(u64::from(slot), index));
                rows.insert(id, vec![Cell::Empty, Cell::Empty, Cell::Empty, amount(requested), amount(received), priority.clone()]);
            }
        }
        for index in indices {
            let id = branch_id(index);
            keys.insert(id, branch_key(index));
            rows.insert(id, vec![Cell::Text(self.branch_name(index)), Cell::Paint(Paint::Series(u8::try_from(index % 256).unwrap_or(0))), Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty]);
        }
        let gone: Vec<u64> = self.shown.ids().filter(|id| !rows.contains_key(id)).collect();
        for id in gone {
            self.shown.remove(id);
        }
        for (id, cells) in rows {
            self.shown.set(id, keys.remove(&id).unwrap_or_else(|| RowKey::new(id.to_string())), cells);
        }
        let refused = (unheld > 0).then(|| reason(UNHELD)).or_else(|| holding.unresolved().map(|why| reason(&why)));
        self.shown.populate(Population { refused, unplaced: unheld, breakdown: None });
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

    fn pure_snapshot(&self) -> bool {
        true
    }

    fn direct_snapshot(&self) -> bool {
        true
    }
}
