use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::categories;
use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, Shown, State};
use game_model::naval_yards::refit_cost;
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Format, NumberFormat, Text, TextValue, Value};

use crate::ships;

pub const COUNTRY: ColumnSpec = ColumnSpec::new("country", CellKind::Text, "The tag of the country refitting, as world.countries shows it").label("Country");
pub const PARENT: ColumnSpec = ColumnSpec::new("parent", CellKind::Text, "Empty on a refit line's row; on a ship's row, the key of the refit line it is on");
pub const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "On a line's row, the design the ships are refitted to; on a ship's row, the ship's own recorded name, or else its design's name, partial with the reason").label("Refit To");
pub const ART: ColumnSpec = ColumnSpec::new("art", CellKind::Art, "The icon of the design named, drawn from the installed game");
pub const PROGRESS: ColumnSpec = ColumnSpec::new("progress", CellKind::Value, "On a line's row, the work done as a share of the line's cost, in percentage points, two decimals; not applicable on a ship's row").label("Progress").unit("%").decimals(2);
pub const STRENGTH: ColumnSpec = ColumnSpec::new("strength", CellKind::Value, "On a ship's row, its strength as a share of its maximum, in percentage points, two decimals; not applicable on a line's row").label("Strength").unit("%").decimals(2);
pub const DOCKYARDS: ColumnSpec = ColumnSpec::new("dockyards", CellKind::Value, "On a line's row, the dockyards working it, from the line's daily record; not applicable on a ship's row").label("Dockyards").unit("Dockyards");

pub const DONE: ColumnSpec = ColumnSpec::new("done", CellKind::Value, "On a line's row, the work done on it so far, in IC; not applicable on a ship's row").label("Work Done").unit("IC").decimals(ships::STRENGTH_DECIMALS);
pub const COST: ColumnSpec = ColumnSpec::new("cost", CellKind::Value, "On a line's row, the line's whole refit cost, in IC; not applicable on a ship's row").label("Cost").unit("IC").decimals(ships::STRENGTH_DECIMALS);
pub const REMAINING: ColumnSpec = ColumnSpec::new("remaining", CellKind::Value, "On a line's row, the cost not yet worked, the cost less the work done, in IC; not applicable on a ship's row").label("Remaining Cost").unit("IC").decimals(ships::STRENGTH_DECIMALS);
pub const SHIPS_ON: ColumnSpec = ColumnSpec::new("ships", CellKind::Value, "On a line's row, the ships on it; not applicable on a ship's row").label("Ships").unit("Ships");

pub const COLUMNS: [ColumnSpec; 22] = [
    COUNTRY,
    PARENT,
    NAME,
    ART,
    PROGRESS,
    STRENGTH,
    DOCKYARDS,
    DONE,
    COST,
    REMAINING,
    SHIPS_ON,
    ships::SOURCE,
    ships::HULL,
    ships::MAXIMUM,
    ships::DESIGN,
    ships::CLASS,
    ships::TASK_FORCE,
    ships::POLICY,
    categories::FACTORY,
    categories::CATEGORY,
    categories::CATEGORY_ART,
    categories::CATEGORY_KEY,
];

pub static REFITS: Descriptor = Descriptor {
    name: "naval.refits",
    version: 1,
    title: "Naval refits",
    shape: Shape::Table,
    key: "TAG#slot/l<line handle> for each refit line of a country a slot holds, and TAG#slot/l<line>/s<ship id> for each ship on it",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while NavalRefitProgress, ProductionLines or CountryLinks is not complete or who holds each tag is not known. A line with no positive finite cost has its progress not recorded; a ship not recorded, or without its maximum strength, has its strength not recorded; a ship with no recorded name shows its design's name, partial with the reason. While NavalRefitShips is not complete, no ship rows are listed and the table says why. While NavalRefitShips is not complete a line's ship count is not recorded. A ship's class, task force or repair policy that the recording does not hold or name is not recorded. A line whose country has no recorded link, or no slot holds it, is counted as not placed",
};

const DESIGNS: usize = 2;
const LEXICAL: usize = DESIGNS + 1;
const LINKS: usize = DESIGNS + 3;
const SHIPS: usize = DESIGNS + designs::INPUTS.len();
const PROGRESS_IN: usize = SHIPS + ships::INPUTS.len();
const LINKED: usize = PROGRESS_IN + 1;
const LINES: usize = PROGRESS_IN + 2;

const LINE_FIELDS: [&str; 4] = ["country", "variant", "active_factories", "cost_raw"];

pub static DATASET: Dataset = Dataset {
    descriptor: &REFITS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        designs::INPUTS[0],
        designs::INPUTS[1],
        designs::INPUTS[2],
        designs::INPUTS[3],
        designs::INPUTS[4],
        designs::INPUTS[5],
        designs::INPUTS[6],
        designs::INPUTS[7],
        designs::INPUTS[8],
        designs::INPUTS[9],
        designs::INPUTS[10],
        designs::INPUTS[11],
        ships::INPUTS[0],
        ships::INPUTS[1],
        ships::INPUTS[2],
        ships::INPUTS[3],
        Input { table: TableId::NavalRefitProgress, columns: &["progress_raw"], keyed: true },
        Input { table: TableId::NavalRefitShips, columns: &["line"], keyed: true },
        Input { table: TableId::ProductionLines, columns: &LINE_FIELDS, keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Refits::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

pub const UNPLACED: &str = "Some refit lines are not listed: their country has no recorded link or daily line record, or no slot holds it, at this hour";
pub const NO_COST: &str = "Refit cost not recorded";
pub const NO_PROGRESS: &str = "Refit progress not recorded";
pub const NO_REMAINING: &str = "Remaining cost not recorded";
pub const ON_LINE: &str = "Shown on the refit line";
pub const ON_SHIP: &str = "Shown on each ship";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Id {
    Line(u64),
    Ship(u64, u64),
}

pub struct Refits {
    names: Arc<dataset::Names>,
    shown: Shown<Id>,
    designs: Designs,
    ships: ships::Look,
    progress: usize,
    linked: usize,
    line: [usize; 4],
    on_refit: Vec<u64>,
    forces: Vec<u64>,
    seen: u64,
    refused: bool,
}

fn key_text(key: &str) -> Cell {
    Cell::Text(Text::new(key).map_or_else(|_| TextValue::NotRecorded(reason("The row has no key")), TextValue::Known))
}

fn not_applicable(why: &str) -> Cell {
    Cell::Value(Value::NotApplicable(reason(why)))
}

impl Refits {
    pub fn new(names: Arc<dataset::Names>, definitions: Arc<dataset::definitions::Definitions>) -> Self {
        let columns = COLUMNS.iter().map(|c| match c.key {
            "progress" | "strength" => Column::new(c.key, c.label).format(Format::Progress),
            "dockyards" | "ships" => Column::new(c.key, c.label).format(Format::Integer),
            "hull" | "maximum" => Column::new(c.key, c.label).format(Format::Number(NumberFormat::new(2))),
            "done" | "cost" | "remaining" => Column::new(c.key, c.label).format(Format::Number(NumberFormat::new(2).unit("IC"))),
            _ => Column::new(c.key, c.label),
        });
        Self {
            names: Arc::clone(&names),
            shown: Shown::new(columns.collect()),
            designs: Designs::new(Arc::clone(&names), definitions, DESIGNS),
            ships: ships::Look::new(SHIPS, LEXICAL, names),
            progress: fold::column(TableId::NavalRefitProgress, "progress_raw"),
            linked: fold::column(TableId::NavalRefitShips, "line"),
            line: LINE_FIELDS.map(|f| fold::column(TableId::ProductionLines, f)),
            on_refit: Vec::new(),
            forces: Vec::new(),
            seen: u64::MAX,
            refused: false,
        }
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.on_refit.clear();
        self.forces.clear();
        self.designs.forget();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }

    fn rebuild(&mut self, at: &Hour<'_>, held: &Holders) -> Population {
        let (progress, linked, lines) = (at.input(PROGRESS_IN), at.input(LINKED), at.input(LINES));
        let mut ships_of: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
        if linked.complete() {
            for (row, ship) in linked.rows() {
                if let Some(line) = linked.number(self.linked, row).map(|line| line as u64).filter(|&line| line != 0) {
                    ships_of.entry(line).or_default().push(ship as u64);
                }
            }
        }
        let mut rows: BTreeMap<Id, (RowKey, Vec<Cell>)> = BTreeMap::new();
        let mut on_refit: BTreeSet<u64> = BTreeSet::new();
        let mut forces: BTreeSet<u64> = BTreeSet::new();
        let mut unplaced = 0_u32;
        for (row, handle) in progress.rows() {
            let handle = handle as u64;
            let Some(meta) = lines.find(u128::from(handle)) else {
                unplaced += 1;
                continue;
            };
            let number = |field: usize| lines.number(self.line[field], meta);
            let slot = number(0).and_then(|raw| u32::try_from(raw).ok()).and_then(|raw| self.designs.slot(at, raw).ok());
            let Some(country) = slot.filter(|&slot| held.holding().held(slot)).and_then(|slot| held.country(slot)) else {
                unplaced += 1;
                continue;
            };
            let tag = country.cells[3].clone();
            let key = format!("{}/l{handle}", country.key.as_str());
            let variant = number(1).map(|v| v as u64).filter(|&v| v != 0);
            let design = variant.map(|variant| self.designs.design(at, held, variant));
            let done = progress.number(self.progress, row);
            let cost = number(3).and_then(refit_cost);
            let remaining = match (cost, done) {
                (Some(cost), Some(done)) => ships::fixed5(cost.checked_sub(done), NO_REMAINING),
                (None, _) => Value::NotRecorded(reason(NO_COST)),
                (_, None) => Value::NotRecorded(reason(NO_PROGRESS)),
            };
            let on_line = if linked.complete() {
                Value::known(Fixed::integer(ships_of.get(&handle).map_or(0, Vec::len) as i128))
            } else {
                Value::NotRecorded(reason(&linked.refusal(TableId::NavalRefitShips)))
            };
            let value = match (cost, done) {
                (Some(cost), Some(done)) => ships::share(done, cost).unwrap_or_else(|| Value::NotRecorded(reason(NO_COST))),
                (None, _) => Value::NotRecorded(reason(NO_COST)),
                (_, None) => Value::NotRecorded(reason(NO_PROGRESS)),
            };
            let dockyards = number(2).map_or_else(|| Value::NotRecorded(reason("Refit dockyards not recorded")), |n| Value::known(Fixed::integer(i128::from(n))));
            let mut cells = vec![
                tag.clone(),
                Cell::Empty,
                design.as_ref().map_or_else(|| Cell::Text(TextValue::NotRecorded(reason("Refit design name unavailable"))), |design| design.name_cell()),
                design.as_ref().map_or(Cell::Empty, |design| design.art_cell()),
                Cell::Value(value),
                not_applicable(ON_SHIP),
                Cell::Value(dockyards),
                Cell::Value(ships::fixed5(done, NO_PROGRESS)),
                Cell::Value(ships::fixed5(cost, NO_COST)),
                Cell::Value(remaining),
                Cell::Value(on_line),
            ];
            cells.extend(std::iter::repeat_n(Cell::Empty, ships::COLUMNS.len()));
            match design.as_ref() {
                Some(design) => cells.extend(design.category_cells(&self.names)),
                None => cells.extend(std::iter::repeat_n(Cell::Text(TextValue::NotRecorded(reason("Refit design name unavailable"))), categories::COLUMNS.len())),
            }
            rows.insert(Id::Line(handle), (RowKey::new(key.clone()), cells));
            for &ship in ships_of.get(&handle).into_iter().flatten() {
                on_refit.insert(ship);
                let found = self.ships.ship(at, held, &mut self.designs, ship);
                forces.extend(found.force);
                let mut cells = vec![tag.clone(), key_text(&key), Cell::Text(found.name.clone()), found.art.clone(), not_applicable(ON_LINE), Cell::Value(found.strength.clone()), not_applicable(ON_LINE)];
                cells.extend(std::iter::repeat_n(not_applicable(ON_LINE), 4));
                cells.extend(found.cells());
                cells.extend(std::iter::repeat_n(not_applicable(ON_LINE), categories::COLUMNS.len()));
                rows.insert(Id::Ship(handle, ship), (RowKey::new(format!("{key}/s{ship}")), cells));
            }
        }
        let stale: Vec<Id> = self.shown.ids().filter(|id| !rows.contains_key(id)).collect();
        for id in stale {
            self.shown.remove(id);
        }
        for (id, (key, cells)) in rows {
            self.shown.set(id, key, cells);
        }
        self.on_refit = on_refit.into_iter().collect();
        self.forces = forces.into_iter().collect();
        let mut why: Vec<String> = Vec::new();
        if unplaced > 0 {
            why.push(UNPLACED.to_owned());
        }
        if !linked.complete() {
            why.push(format!("The ships on each refit line are not listed: {}", linked.refusal(TableId::NavalRefitShips)));
        }
        let refused = (!why.is_empty()).then(|| reason(&why.join("; ")));
        Population { refused, unplaced, breakdown: None }
    }
}

impl Fold for Refits {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let holders_in = at.input(0);
        let inputs = [(at.input(PROGRESS_IN), TableId::NavalRefitProgress), (at.input(LINES), TableId::ProductionLines), (at.input(LINKS), TableId::CountryLinks)];
        let why = holding
            .refused()
            .map(str::to_owned)
            .or_else(|| inputs.iter().find(|(input, _)| !input.complete()).map(|(input, table)| format!("Refits are not known at this hour: {}", input.refusal(*table))));
        if let Some(why) = why {
            if !self.refused || holders_in.moved || inputs.iter().any(|(input, _)| input.moved) {
                self.refuse(&why);
            }
            return;
        }
        let holders_changed = held.renamed() || held.whole() || !held.changed().is_empty() || holding.version() != self.seen;
        self.seen = holding.version();
        let designs = self.designs.changes(at, holders_changed);
        let moved = |input: usize| {
            let input = at.input(input);
            input.whole || input.moved || !input.quiet()
        };
        let all = self.refused || holders_changed || designs.all || !designs.variants.is_empty() || [PROGRESS_IN, LINKED, LINES].into_iter().any(moved) || self.ships.changed(at, &self.on_refit, &self.forces);
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        if all {
            let population = self.rebuild(at, held);
            self.shown.populate(population);
        }
    }

    fn gap(&mut self, why: &str) {
        self.seen = u64::MAX;
        self.refuse(why);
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
