use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Format, NumberFormat, Text, TextValue, Value};

use crate::ports::{self, Places};
use crate::ships;

pub const COUNTRY: ColumnSpec = ColumnSpec::new("country", CellKind::Text, "The tag of the country whose ports these are, as world.countries shows it").label("Country");
pub const PARENT: ColumnSpec = ColumnSpec::new("parent", CellKind::Text, "Empty on a port's row and on the country's row; on a ship's row, the key of the port it waits at");
pub const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "On a port's row, the port's name as the game gives it; on a ship's row, the ship's own recorded name, or else its design's name, partial with the reason; empty on the country's row").label("Port");
pub const ART: ColumnSpec = ColumnSpec::new("art", CellKind::Art, "On a ship's row, the icon of its design, drawn from the installed game");
pub const STRENGTH: ColumnSpec = ColumnSpec::new("strength", CellKind::Value, "On a ship's row, its strength as a share of its maximum, in percentage points, two decimals; not applicable elsewhere").label("Strength").unit("%").decimals(2);
pub const PRIORITY: ColumnSpec = ColumnSpec::new("priority", CellKind::Value, "On a port's row, its repair priority as the game numbers it; not applicable elsewhere").label("Repair Priority");
pub const DOCKYARDS: ColumnSpec = ColumnSpec::new("dockyards", CellKind::Value, "On a port's row, the dockyards repairing there; on the country's row, the repair dockyards it has in use; not applicable on a ship's row").label("Dockyards").unit("Dockyards");
pub const LIMIT: ColumnSpec = ColumnSpec::new("limit", CellKind::Value, "On the country's row, the most dockyards it allows to repair; empty elsewhere").label("Repair Limit").unit("Dockyards");
pub const WAITING: ColumnSpec = ColumnSpec::new("waiting", CellKind::Value, "On a port's row, the ships queued there (a ship queued twice counts twice); on the country's row, the distinct ships queued at its ports; empty on a ship's row").label("Ships Waiting").unit("Ships");

pub const COLUMNS: [ColumnSpec; 16] = [
    COUNTRY,
    PARENT,
    NAME,
    ART,
    STRENGTH,
    PRIORITY,
    DOCKYARDS,
    LIMIT,
    WAITING,
    ships::SOURCE,
    ships::HULL,
    ships::MAXIMUM,
    ships::DESIGN,
    ships::CLASS,
    ships::TASK_FORCE,
    ships::POLICY,
];

pub static REPAIRS: Descriptor = Descriptor {
    name: "naval.repairs",
    version: 1,
    title: "Dockyards and repairs",
    shape: Shape::Table,
    key: "TAG#slot for a country with a port under repair, TAG#slot/p<province> for each of its ports with a repair order or queue, and TAG#slot/p<province>/q<ordinal> for each ship queued there",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while NavalBases or CountryLinks is not complete or who holds each tag is not known. While NavalRepairBases is not complete a port's priority and dockyards are not recorded and only ports with a queue are listed; while NavalRepairQueue is not complete the ships waiting are not recorded, no ship rows are listed and only ports with a repair order are; the table says why. A port the game gives no name the recording can resolve is not recorded with the reason; a ship not recorded, or without its maximum strength, has its strength not recorded; a ship with no recorded name shows its design's name, partial with the reason. A ship's class, task force or repair policy, and a port's repair policy, that the recording does not hold or name is not recorded. A port whose country has no recorded link, or no slot holds it, is counted as not placed",
};

const DESIGNS: usize = 2;
const LEXICAL: usize = DESIGNS + 1;
const LINKS: usize = DESIGNS + 3;
const SHIPS: usize = DESIGNS + designs::INPUTS.len();
const PLACES: usize = SHIPS + ships::INPUTS.len();
const BASES: usize = PLACES + ports::INPUTS.len();
const REPAIR_BASES: usize = BASES + 1;
const QUEUE: usize = BASES + 2;
const REPAIR_COUNTRIES: usize = BASES + 3;

pub static DATASET: Dataset = Dataset {
    descriptor: &REPAIRS,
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
        ports::INPUTS[0],
        ports::INPUTS[1],
        ports::INPUTS[2],
        Input { table: TableId::NavalBases, columns: &["country"], keyed: true },
        Input { table: TableId::NavalRepairBases, columns: &["priority", "allocated_dockyards"], keyed: true },
        Input { table: TableId::NavalRepairQueue, columns: &["ship"], keyed: false },
        Input { table: TableId::NavalRepairCountries, columns: &["max_allowed_dockyards_to_repair", "num_used_dockyards"], keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Repairs::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

pub const UNPLACED: &str = "Some repair ports are not listed: their country has no recorded link, or no slot holds it, at this hour";
pub const ON_PORT: &str = "Shown on the port";
pub const ON_SHIP: &str = "Shown on each ship";
pub const NO_ORDER: &str = "This port has no repair order at this hour";
pub const NO_PRIORITY: &str = "Repair priority not recorded";
pub const NO_COUNTRY_ROW: &str = "The country's repair dockyards are not recorded at this hour";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Id {
    Country(u32),
    Port(u32),
    Ship(u32, u32),
}

pub struct Repairs {
    shown: Shown<Id>,
    designs: Designs,
    ships: ships::Look,
    places: Places,
    owner: usize,
    priority: usize,
    allocated: usize,
    queued: usize,
    limit: usize,
    used: usize,
    waiting: Vec<u64>,
    forces: Vec<u64>,
    ship_rows: HashMap<u64, Vec<(u32, u32, u32)>>,
    ship_cache: HashMap<u64, ships::Ship>,
    names: Arc<dataset::Names>,
    seen: u64,
    refused: bool,
}

fn key_text(key: &str) -> Cell {
    Cell::Text(Text::new(key).map_or_else(|_| TextValue::NotRecorded(reason("The row has no key")), TextValue::Known))
}

fn not_applicable(why: &str) -> Cell {
    Cell::Value(Value::NotApplicable(reason(why)))
}

fn integer(value: Option<i64>, why: &str) -> Value {
    value.map_or_else(|| Value::NotRecorded(reason(why)), |n| Value::known(Fixed::integer(i128::from(n))))
}

fn count(n: usize) -> Value {
    Value::known(Fixed::integer(n as i128))
}

struct Port {
    slot: u32,
    repair: Option<u32>,
    queue: Vec<(u32, u64)>,
}

impl Repairs {
    pub fn new(names: Arc<dataset::Names>, definitions: Arc<dataset::definitions::Definitions>) -> Self {
        let columns = COLUMNS.iter().map(|c| match c.key {
            "strength" => Column::new(c.key, c.label).format(Format::Progress),
            "hull" | "maximum" => Column::new(c.key, c.label).format(Format::Number(NumberFormat::new(2))),
            _ if matches!(c.kind, CellKind::Value) => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        });
        Self {
            shown: Shown::new(columns.collect()),
            designs: Designs::new(Arc::clone(&names), Arc::clone(&definitions), DESIGNS),
            ships: ships::Look::new(SHIPS, LEXICAL, Arc::clone(&names)),
            places: Places::new(Arc::clone(&names), definitions, PLACES),
            owner: fold::column(TableId::NavalBases, "country"),
            priority: fold::column(TableId::NavalRepairBases, "priority"),
            allocated: fold::column(TableId::NavalRepairBases, "allocated_dockyards"),
            queued: fold::column(TableId::NavalRepairQueue, "ship"),
            limit: fold::column(TableId::NavalRepairCountries, "max_allowed_dockyards_to_repair"),
            used: fold::column(TableId::NavalRepairCountries, "num_used_dockyards"),
            waiting: Vec::new(),
            forces: Vec::new(),
            ship_rows: HashMap::new(),
            ship_cache: HashMap::new(),
            names,
            seen: u64::MAX,
            refused: false,
        }
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.waiting.clear();
        self.forces.clear();
        self.ship_rows.clear();
        self.ship_cache.clear();
        self.designs.forget();
        self.places.forget();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }

    fn slot(&self, at: &Hour<'_>, held: &Holders, raw: u32) -> Option<u32> {
        self.designs.slot(at, raw).ok().filter(|&slot| held.holding().held(slot) && held.country(slot).is_some())
    }

    fn country_rows(&self, at: &Hour<'_>, held: &Holders, countries: &In<'_>) -> HashMap<u32, u32> {
        let mut out: HashMap<u32, (u128, u32)> = HashMap::new();
        if countries.complete() {
            for (row, raw) in countries.rows() {
                if let Some(slot) = u32::try_from(raw).ok().and_then(|raw| self.slot(at, held, raw)) {
                    let held = out.entry(slot).or_insert((raw, row));
                    if raw > held.0 {
                        *held = (raw, row);
                    }
                }
            }
        }
        out.into_iter().map(|(slot, (_, row))| (slot, row)).collect()
    }

    fn rebuild(&mut self, at: &Hour<'_>, held: &Holders) -> Population {
        let (bases, repairs, queue, countries) = (at.input(BASES), at.input(REPAIR_BASES), at.input(QUEUE), at.input(REPAIR_COUNTRIES));
        let mut queues: BTreeMap<u32, Vec<(u32, u64)>> = BTreeMap::new();
        if queue.complete() {
            for (row, key) in queue.rows() {
                if let Some(ship) = queue.number(self.queued, row) {
                    queues.entry((key >> 32) as u32).or_default().push((key as u32, ship as u64));
                }
            }
        }
        let mut active: BTreeSet<u32> = queues.keys().copied().collect();
        if repairs.complete() {
            for (row, key) in repairs.rows() {
                if repairs.witnessed(row) {
                    active.insert(key as u32);
                }
            }
        }
        let mut ports: BTreeMap<u32, Port> = BTreeMap::new();
        let mut unplaced = 0_u32;
        for province in active {
            let Some(row) = bases.find(u128::from(province)) else {
                continue;
            };
            let repair = if repairs.complete() { repairs.find(u128::from(province)).filter(|&row| repairs.witnessed(row)) } else { None };
            let queued = queues.remove(&province).unwrap_or_default();
            if repair.is_none() && queued.is_empty() {
                continue;
            }
            let raw = bases.number(self.owner, row).and_then(|raw| u32::try_from(raw).ok()).unwrap_or(0);
            if raw == 0 {
                continue;
            }
            match self.slot(at, held, raw) {
                Some(slot) => {
                    ports.insert(province, Port { slot, repair, queue: queued });
                }
                None => unplaced += 1,
            }
        }
        let by_slot = self.country_rows(at, held, &countries);
        let mut rows: BTreeMap<Id, (RowKey, Vec<Cell>)> = BTreeMap::new();
        let mut waiting: BTreeSet<u64> = BTreeSet::new();
        let mut forces: BTreeSet<u64> = BTreeSet::new();
        let mut ship_rows: HashMap<u64, Vec<(u32, u32, u32)>> = HashMap::new();
        let mut per_slot: BTreeMap<u32, BTreeSet<u64>> = BTreeMap::new();
        for (&province, port) in &ports {
            let Some(country) = held.country(port.slot) else { continue };
            let tag = country.cells[3].clone();
            let owner = country.key.as_str().to_owned();
            let key = format!("{owner}/p{province}");
            let name = self.places.port(at, held, &self.designs, province);
            let (priority, dockyards, policy) = match port.repair {
                Some(row) => {
                    let raw = repairs.number(self.priority, row);
                    (integer(raw, NO_PRIORITY), integer(repairs.number(self.allocated, row), "Dockyards repairing not recorded"), ships::port_policy(&self.names, raw, NO_PRIORITY))
                }
                None if repairs.complete() => (Value::NotRecorded(reason(NO_ORDER)), Value::NotRecorded(reason(NO_ORDER)), TextValue::NotRecorded(reason(NO_ORDER))),
                None => {
                    let why = repairs.refusal(TableId::NavalRepairBases);
                    (Value::NotRecorded(reason(&why)), Value::NotRecorded(reason(&why)), TextValue::NotRecorded(reason(&why)))
                }
            };
            let queued = if queue.complete() { count(port.queue.len()) } else { Value::NotRecorded(reason(&queue.refusal(TableId::NavalRepairQueue))) };
            let mut cells = vec![tag.clone(), Cell::Empty, Cell::Text(name), Cell::Empty, not_applicable(ON_SHIP), Cell::Value(priority), Cell::Value(dockyards), Cell::Empty, Cell::Value(queued)];
            cells.extend(std::iter::repeat_n(Cell::Empty, ships::COLUMNS.len() - 1));
            cells.push(Cell::Text(policy));
            rows.insert(Id::Port(province), (RowKey::new(key.clone()), cells));
            let distinct = per_slot.entry(port.slot).or_default();
            for &(ordinal, ship) in &port.queue {
                waiting.insert(ship);
                distinct.insert(ship);
                ship_rows.entry(ship).or_default().push((province, ordinal, port.slot));
                let found = if let Some(cached) = self.ship_cache.get(&ship) {
                    cached.clone()
                } else {
                    let s = self.ships.ship(at, held, &mut self.designs, ship);
                    self.ship_cache.insert(ship, s.clone());
                    s
                };
                forces.extend(found.force);
                let mut cells = vec![tag.clone(), key_text(&key), Cell::Text(found.name.clone()), found.art.clone(), Cell::Value(found.strength.clone()), not_applicable(ON_PORT), not_applicable(ON_PORT), Cell::Empty, Cell::Empty];
                cells.extend(found.cells());
                rows.insert(Id::Ship(province, ordinal), (RowKey::new(format!("{key}/q{ordinal}")), cells));
            }
        }
        for (&slot, distinct) in &per_slot {
            let Some(country) = held.country(slot) else { continue };
            let (used, limit) = match by_slot.get(&slot) {
                Some(&row) => (integer(countries.number(self.used, row), NO_COUNTRY_ROW), integer(countries.number(self.limit, row), NO_COUNTRY_ROW)),
                None if countries.complete() => (Value::NotRecorded(reason(NO_COUNTRY_ROW)), Value::NotRecorded(reason(NO_COUNTRY_ROW))),
                None => {
                    let why = countries.refusal(TableId::NavalRepairCountries);
                    (Value::NotRecorded(reason(&why)), Value::NotRecorded(reason(&why)))
                }
            };
            let queued = if queue.complete() { count(distinct.len()) } else { Value::NotRecorded(reason(&queue.refusal(TableId::NavalRepairQueue))) };
            let mut cells = vec![country.cells[3].clone(), Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Value(used), Cell::Value(limit), Cell::Value(queued)];
            cells.extend(std::iter::repeat_n(Cell::Empty, ships::COLUMNS.len()));
            rows.insert(Id::Country(slot), (country.key.clone(), cells));
        }
        let stale: Vec<Id> = self.shown.ids().filter(|id| !rows.contains_key(id)).collect();
        for id in stale {
            self.shown.remove(id);
        }
        for (id, (key, cells)) in rows {
            self.shown.set(id, key, cells);
        }
        self.waiting = waiting.into_iter().collect();
        self.forces = forces.into_iter().collect();
        self.ship_rows = ship_rows;
        let mut why: Vec<String> = Vec::new();
        if unplaced > 0 {
            why.push(UNPLACED.to_owned());
        }
        if !repairs.complete() {
            why.push(format!("Only ports with ships waiting are listed: {}", repairs.refusal(TableId::NavalRepairBases)));
        }
        if !queue.complete() {
            why.push(format!("The ships waiting are not listed: {}", queue.refusal(TableId::NavalRepairQueue)));
        }
        let refused = (!why.is_empty()).then(|| reason(&why.join("; ")));
        Population { refused, unplaced, breakdown: None }
    }
}

impl Fold for Repairs {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let holders_in = at.input(0);
        let inputs = [(at.input(BASES), TableId::NavalBases), (at.input(LINKS), TableId::CountryLinks)];
        let why = holding
            .refused()
            .map(str::to_owned)
            .or_else(|| inputs.iter().find(|(input, _)| !input.complete()).map(|(input, table)| format!("Repair ports are not known at this hour: {}", input.refusal(*table))));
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
        let places = if self.refused || holders_changed {
            self.places.forget();
            true
        } else {
            self.places.invalidate(at)
        };
        let ships_in = at.input(SHIPS);
        let models_in = at.input(SHIPS + 1);
        let tf_in = at.input(SHIPS + 2);
        let mode_in = at.input(SHIPS + 3);
        let lex_in = at.input(LEXICAL);
        let other_ship_inputs_moved = !models_in.quiet() || models_in.whole || models_in.moved || !tf_in.quiet() || tf_in.whole || tf_in.moved || !mode_in.quiet() || mode_in.whole || mode_in.moved || !lex_in.quiet() || lex_in.whole || lex_in.moved;
        if self.refused || holders_changed || designs.all || !designs.variants.is_empty() || ships_in.whole || ships_in.moved || other_ship_inputs_moved {
            self.ship_cache.clear();
        } else if !ships_in.quiet() {
            for (_, key) in ships_in.deleted().iter().copied().chain(ships_in.touched()) {
                if let Ok(id) = u64::try_from(key) {
                    self.ship_cache.remove(&id);
                }
            }
        }
        let structural = self.refused || holders_changed || designs.all || places || [BASES, REPAIR_BASES, QUEUE, REPAIR_COUNTRIES].into_iter().any(moved);
        let variants_dirty = !self.waiting.is_empty() && !designs.variants.is_empty();
        let all = structural || variants_dirty || (!self.waiting.is_empty() && self.ships.changed(at, &self.waiting, &self.forces));
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        if all {
            if !structural && !variants_dirty {
                let only_ships = !ships_in.whole && !ships_in.moved && !other_ship_inputs_moved;
                if only_ships {
                    let mut touched_ships: Vec<u64> = ships_in
                        .deleted()
                        .iter()
                        .copied()
                        .chain(ships_in.touched())
                        .filter_map(|(_, key)| u64::try_from(key).ok())
                        .filter(|id| self.waiting.binary_search(id).is_ok())
                        .collect();
                    touched_ships.sort_unstable();
                    touched_ships.dedup();
                    let mut forces_changed = false;
                    for ship in touched_ships {
                        let found = self.ships.ship(at, held, &mut self.designs, ship);
                        self.ship_cache.insert(ship, found.clone());
                        if found.force.is_some_and(|f| self.forces.binary_search(&f).is_err()) {
                            forces_changed = true;
                        }
                        if let Some(entries) = self.ship_rows.get(&ship) {
                            for &(province, ordinal, slot) in entries {
                                let Some(country) = held.country(slot) else { continue };
                                let tag = country.cells[3].clone();
                                let key = format!("{}/p{province}", country.key.as_str());
                                let mut cells = vec![tag, key_text(&key), Cell::Text(found.name.clone()), found.art.clone(), Cell::Value(found.strength.clone()), not_applicable(ON_PORT), not_applicable(ON_PORT), Cell::Empty, Cell::Empty];
                                cells.extend(found.cells());
                                self.shown.set(Id::Ship(province, ordinal), RowKey::new(format!("{key}/q{ordinal}")), cells);
                            }
                        }
                    }
                    if forces_changed {
                        let population = self.rebuild(at, held);
                        self.shown.populate(population);
                    }
                    return;
                }
            }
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
