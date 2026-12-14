use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, label, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::{COMBAT_LOG_VARIANT_TYPE, DivisionEquipmentCountRow, TableId};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Format, TextValue, Value};

use crate::template::{self, count, items, items_short, partial, share};

pub const COUNTRY: ColumnSpec = ColumnSpec::new("country", CellKind::Text, "The tag of the country whose divisions hold the equipment, as world.countries shows it; expeditionary divisions count for the country that sent them").label("Country");
pub const PARENT: ColumnSpec = ColumnSpec::new("parent", CellKind::Text, "Empty on an equipment type's row; on a design's row, the key of its equipment type's row");
pub const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "The equipment type's name through the recording's localisation, or the design's name; the key or the reason when the recording names neither").label("Equipment");
pub const ART: ColumnSpec = ColumnSpec::new("art", CellKind::Art, "On an equipment type's row, the type's icon resolved through the recording's definitions (empty when unclassified); on a design's row, the design's icon, drawn from the installed game");
pub const DESIGNS: ColumnSpec = ColumnSpec::new("designs", CellKind::Text, "Empty when the type's designs are the rows beneath it; the reason when the recording does not hold which designs the divisions hold at the hour").label("Designs");
pub const HELD: ColumnSpec = ColumnSpec::new("held", CellKind::Value, "Items of the type, or of the design, the country's divisions hold, in whole items (DivisionEquipmentByType.held)").label("In Divisions").unit("Items");
pub const NEEDED: ColumnSpec = ColumnSpec::new("needed", CellKind::Value, "Items of the type the country's divisions need, in whole items; partial while some divisions' equipment was not recorded").label("Needed").unit("Items");
pub const MISSING: ColumnSpec = ColumnSpec::new("missing", CellKind::Value, "Items of the type the divisions lack against their need, rounded up to whole items, the items it takes to fill the need; partial while some divisions' equipment was not recorded").label("Short").unit("Items");
pub const FILL: ColumnSpec = ColumnSpec::new("fill", CellKind::Value, "Each division's holding of the type capped at its own need, summed, as a share of the need in percentage points, five decimals").label("Fill").unit("%").decimals(5);
pub const SHORT: ColumnSpec = ColumnSpec::new("short", CellKind::Value, "Divisions short of the type; partial while some divisions' equipment was not recorded").label("Divisions Short").unit("Divisions");

pub const UNKNOWN: ColumnSpec = ColumnSpec::new("unknown", CellKind::Value, "On an equipment type's row, the country's divisions whose equipment was not read at the hour (DivisionEquipmentCounts.unknown); not applicable on a design's row").label("Divisions Not Recorded").unit("Divisions");
pub const STOCK: ColumnSpec = ColumnSpec::new("stock", CellKind::Value, "On an equipment type's row, items of the type in the country's stockpile, in whole items (DivisionEquipmentByType.stock); not applicable on a design's row").label("Stockpile").unit("Items");
pub const STOCK_HOUR: ColumnSpec = ColumnSpec::new("stock-hour", CellKind::Value, "On an equipment type's row, the hour the stockpile was read (DivisionEquipmentCounts.stock_hour); not applicable on a design's row").label("Stockpile Read");

pub const COLUMNS: [ColumnSpec; 13] = [COUNTRY, PARENT, NAME, ART, DESIGNS, HELD, NEEDED, MISSING, FILL, SHORT, UNKNOWN, STOCK, STOCK_HOUR];

pub static DIVISION_EQUIPMENT: Descriptor = Descriptor {
    name: "land.division-equipment",
    version: 4,
    title: "Division equipment by type",
    shape: Shape::Table,
    key: "s<slot>/t<type token> for an equipment type the country's divisions hold or need (s<slot>/unclassified for designs whose type is not resolved), and s<slot>/t<type>/v<design> for each design of it they hold; counted for the owner, expeditionary divisions for the country that sent them",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "A figure the recording does not hold is not recorded with its reason, never zero; needs, shortfalls, fill and divisions short are partial while some divisions' equipment was not recorded or some division's country has no recorded link. Designs not recorded are named on the type's row. A country no slot holds is counted as not placed; the hour is refused, naming why, while DivisionEquipmentCounts or DivisionEquipmentByType is not complete or who holds each tag is not known",
};

const FIRST: usize = HOLDER_TABLES.len();
const LEXICAL: usize = FIRST + 1;
const COUNTS: usize = FIRST + designs::INPUTS.len();
const TYPES: usize = COUNTS + 1;
const DESIGN_ROWS: usize = COUNTS + 2;

const COUNT_FIELDS: [&str; 3] = ["unknown", "unresolved", "stock_hour"];
const TYPE_FIELDS: [&str; 6] = ["held", "needed", "filled", "missing", "short", "stock"];

pub static DATASET: Dataset = Dataset {
    descriptor: &DIVISION_EQUIPMENT,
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
        Input { table: TableId::DivisionEquipmentCounts, columns: &COUNT_FIELDS, keyed: true },
        Input { table: TableId::DivisionEquipmentByType, columns: &TYPE_FIELDS, keyed: true },
        Input { table: TableId::DivisionEquipmentByDesign, columns: &["held"], keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(Equipment::with_definitions(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

pub const UNPLACED: &str = "Some countries' division equipment is not listed because the countries are not known at this hour";
pub const UNRESOLVED: &str = "A division's country is not known at this hour, so this country's counts may miss its divisions";
const NOT_HELD: &str = "Holdings were not recorded";
const NOT_NEEDED: &str = "Need not recorded";
const NO_SHORTFALL: &str = "Shortfall not recorded";
const NO_FILL: &str = "Fill not recorded";
const NONE_NEEDED: &str = "Nothing of this type is needed, so it has no fill";
const NO_SHORT: &str = "Divisions short not recorded";
const NO_DESIGN: &str = "A pool entry names no equipment design";
const NO_UNKNOWN: &str = "Divisions whose equipment was not read were not counted";
const NO_STOCK: &str = "The stockpile of the type was not recorded";
const NO_STOCK_HOUR: &str = "When the stockpile was read was not recorded";

pub fn coverage(unknown: Option<i64>) -> Option<String> {
    match unknown {
        None => Some("Divisions not recorded".to_owned()),
        Some(0) => None,
        Some(n) => Some(format!("{} not recorded", widget_data::format::counted(n, "division", "divisions"))),
    }
}

type Id = (u32, u64, u64);

fn side_of(key: u128, shift: u32) -> (u32, bool) {
    ((key >> (shift + 8)) as u32, ((key >> shift) & 0xff) as u8 == DivisionEquipmentCountRow::OWNER)
}

fn type_of(key: u128) -> Option<u32> {
    ((key >> 32) & 1 == 1).then_some(key as u32)
}

fn design_type(key: u128) -> Option<u32> {
    ((key >> 65) & 1 == 1).then_some((key >> 33) as u32)
}

fn type_code(archetype: Option<u32>) -> u64 {
    archetype.map_or(0, |token| u64::from(token) + 1)
}

fn type_key(slot: u32, archetype: Option<u32>) -> String {
    match archetype {
        Some(token) => format!("s{slot}/t{token}"),
        None => format!("s{slot}/unclassified"),
    }
}

pub struct Equipment {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    designs: Designs,
    shown: Shown<Id>,
    types: HashMap<u32, BTreeSet<u128>>,
    held: HashMap<u32, BTreeSet<u128>>,
    rows: HashMap<u32, BTreeSet<Id>>,
    unplaced: BTreeSet<u32>,
    literal: usize,
    counts: [usize; 3],
    figures: [usize; 6],
    design_held: usize,
    refused: bool,
    seen: u64,
}

fn index(map: &mut HashMap<u32, BTreeSet<u128>>, input: &In<'_>, shift: u32) -> BTreeSet<u32> {
    let mut slots = BTreeSet::new();
    if input.whole {
        map.clear();
        for (_, key) in input.rows() {
            let (slot, owner) = side_of(key, shift);
            if owner {
                map.entry(slot).or_default().insert(key);
            }
        }
        slots.extend(map.keys().copied());
        return slots;
    }
    for &(_, key) in input.deleted() {
        let (slot, owner) = side_of(key, shift);
        if owner && let Some(set) = map.get_mut(&slot) {
            set.remove(&key);
            if set.is_empty() {
                map.remove(&slot);
            }
            slots.insert(slot);
        }
    }
    for (_, key) in input.touched() {
        let (slot, owner) = side_of(key, shift);
        if owner {
            map.entry(slot).or_default().insert(key);
            slots.insert(slot);
        }
    }
    slots
}

impl Equipment {
    pub fn new(names: Arc<Names>) -> Self {
        Self::with_definitions(names, Arc::new(Definitions::default()))
    }

    pub fn with_definitions(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let columns = COLUMNS.iter().map(|c| match c.key {
            "fill" => Column::new(c.key, c.label).format(Format::Progress),
            _ if matches!(c.kind, CellKind::Value) => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        });
        Self {
            designs: Designs::new(Arc::clone(&names), Arc::clone(&definitions), FIRST),
            names,
            definitions,
            shown: Shown::new(columns.collect()),
            types: HashMap::new(),
            held: HashMap::new(),
            rows: HashMap::new(),
            unplaced: BTreeSet::new(),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            counts: COUNT_FIELDS.map(|f| fold::column(TableId::DivisionEquipmentCounts, f)),
            figures: TYPE_FIELDS.map(|f| fold::column(TableId::DivisionEquipmentByType, f)),
            design_held: fold::column(TableId::DivisionEquipmentByDesign, "held"),
            refused: false,
            seen: u64::MAX,
        }
    }

    fn type_look(&self, lexical: &In<'_>, archetype: Option<u32>, tag: Option<&str>) -> (TextValue, Cell) {
        let Some(token) = archetype else { return (template::known("Unclassified Equipment"), Cell::Empty) };
        match template::literal(lexical, self.literal, token) {
            Ok(key) => {
                let name = self.names.text(&key);
                let short = name.text().map_or(key.as_str(), |text| text.as_str()).to_owned();
                let art = Cell::Art(dataset::art::equipment_type(&self.definitions, &key, tag, short));
                (name, art)
            }
            Err(_) => (TextValue::NotRecorded(reason("This equipment type's name is not known")), Cell::Empty),
        }
    }

    fn slot(&mut self, slot: u32, held: &Holders, at: &Hour<'_>) {
        let mut rows: BTreeMap<Id, (RowKey, Vec<Cell>)> = BTreeMap::new();
        let country = held.holding().held(slot).then(|| held.country(slot)).flatten().map(|c| c.cells[3].clone());
        let present = self.types.contains_key(&slot) || self.held.contains_key(&slot);
        match country {
            None if present => {
                self.unplaced.insert(slot);
            }
            None => {
                self.unplaced.remove(&slot);
            }
            Some(tag) => {
                self.unplaced.remove(&slot);
                self.build(slot, &tag, held, at, &mut rows);
            }
        }
        let old = self.rows.remove(&slot).unwrap_or_default();
        for id in old.iter().filter(|id| !rows.contains_key(id)) {
            self.shown.remove(*id);
        }
        if !rows.is_empty() {
            self.rows.insert(slot, rows.keys().copied().collect());
        }
        for (id, (key, cells)) in rows {
            self.shown.set(id, key, cells);
        }
    }

    fn build(&mut self, slot: u32, tag: &Cell, held: &Holders, at: &Hour<'_>, out: &mut BTreeMap<Id, (RowKey, Vec<Cell>)>) {
        let (counts, types, design_rows, lexical) = (at.input(COUNTS), at.input(TYPES), at.input(DESIGN_ROWS), at.input(LEXICAL));
        let count_row = counts.find(super::templates::count_key(slot, replay_data::rows::DivisionEquipmentCountRow::OWNER));
        let unknown = count_row.map_or(Some(0), |row| counts.number(self.counts[0], row));
        let unresolved = count_row.and_then(|row| counts.number(self.counts[1], row)).unwrap_or(0) != 0;
        let why = coverage(unknown).or_else(|| unresolved.then(|| UNRESOLVED.to_owned()));
        let unread = Cell::Value(count(unknown, reason(NO_UNKNOWN)));
        let stock_hour = Cell::Value(count_row.and_then(|row| counts.number(self.counts[2], row)).map_or_else(|| Value::NotRecorded(reason(NO_STOCK_HOUR)), |hour| Value::known(Fixed::integer(i128::from(hour)))));
        let designs_missing = (!design_rows.complete()).then(|| design_rows.refused("Designs held were"));
        let mut by_type: BTreeMap<Option<u32>, Vec<u128>> = BTreeMap::new();
        if designs_missing.is_none() {
            for &key in self.held.get(&slot).into_iter().flatten() {
                by_type.entry(design_type(key)).or_default().push(key);
            }
        }
        let type_keys: Vec<u128> = self.types.get(&slot).into_iter().flatten().copied().collect();
        for key in type_keys {
            let Some(row) = types.find(key) else { continue };
            let archetype = type_of(key);
            let number = |at: usize| types.number(self.figures[at], row);
            let needed = number(1);
            let fill = match (number(2), needed) {
                (Some(_), Some(0)) => Value::NotApplicable(reason(NONE_NEEDED)),
                (filled, needed) => share(filled, needed, label(NO_FILL)),
            };
            let short = if needed.is_some() { count(number(4), reason(NO_SHORT)) } else { Value::NotRecorded(label(NOT_NEEDED)) };
            let parent = type_key(slot, archetype);
            let designs = designs_missing.as_deref().map_or_else(|| Cell::Text(TextValue::NotApplicable(reason("The type's designs are the rows beneath it"))), |why| Cell::Text(TextValue::NotRecorded(reason(why))));
            let (name, art) = self.type_look(&lexical, archetype, template::tag(held, slot));
            let cells = vec![
                tag.clone(),
                Cell::Empty,
                Cell::Text(name),
                art,
                designs,
                Cell::Value(items(number(0), reason(NOT_HELD))),
                Cell::Value(partial(items(needed, label(NOT_NEEDED)), why.as_deref())),
                Cell::Value(partial(items_short(number(3), label(NO_SHORTFALL)), why.as_deref())),
                Cell::Value(partial(fill, why.as_deref())),
                Cell::Value(partial(short, why.as_deref())),
                unread.clone(),
                Cell::Value(items(number(5), reason(NO_STOCK))),
                stock_hour.clone(),
            ];
            out.insert((slot, type_code(archetype), 0), (RowKey::new(parent.clone()), cells));
            for &design in by_type.get(&archetype).into_iter().flatten() {
                let Some(found) = design_rows.find(design) else { continue };
                let variant = ((design >> 32) & 1 == 1).then_some(design as u32);
                let (name, art) = match variant {
                    Some(id) => {
                        let design = self.designs.design(at, held, (u64::from(id) << 32) | u64::from(COMBAT_LOG_VARIANT_TYPE));
                        (design.name_cell(), design.art_cell())
                    }
                    None => (Cell::Text(TextValue::NotRecorded(reason(NO_DESIGN))), Cell::Empty),
                };
                let na = || Cell::Value(Value::NotApplicable(reason("Shown on the equipment type")));
                let key = match variant {
                    Some(id) => format!("{parent}/v{id}"),
                    None => format!("{parent}/vnone"),
                };
                let cells = vec![tag.clone(), Cell::Text(template::known(&parent)), name, art, Cell::Empty, Cell::Value(items(design_rows.number(self.design_held, found), reason(NOT_HELD))), na(), na(), na(), na(), na(), na(), na()];
                out.insert((slot, type_code(archetype), variant.map_or(1, |id| u64::from(id) + 2)), (RowKey::new(key), cells));
            }
        }
    }

    fn population(&self) -> Population {
        let unplaced = u32::try_from(self.unplaced.len()).unwrap_or(u32::MAX);
        Population { refused: (unplaced > 0).then(|| reason(UNPLACED)), unplaced, breakdown: None }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.rows.clear();
        self.unplaced.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = true;
    }
}

impl Fold for Equipment {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let (holders, counts, types, design_rows) = (at.input(0), at.input(COUNTS), at.input(TYPES), at.input(DESIGN_ROWS));
        let mut dirty = index(&mut self.types, &types, 33);
        dirty.extend(index(&mut self.held, &design_rows, 66));
        let changes = self.designs.changes(at, held.whole() || held.renamed() || holding.version() != self.seen);
        let why = holding.refused().cloned().or_else(|| {
            [(counts, TableId::DivisionEquipmentCounts), (types, TableId::DivisionEquipmentByType)].into_iter().find(|(table, _)| !table.complete()).map(|(table, _)| table.refused("Division equipment was"))
        });
        if let Some(why) = why {
            if !self.refused || counts.moved || types.moved || holders.moved {
                self.refuse(&why);
            }
            self.seen = holding.version();
            return;
        }
        let lexical = at.input(LEXICAL);
        let all = self.refused || changes.all || !changes.variants.is_empty() || lexical.whole || lexical.moved || !lexical.quiet() || counts.whole || counts.moved || design_rows.moved || held.renamed() || holding.version() != self.seen;
        self.seen = holding.version();
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        if all {
            dirty.extend(self.types.keys().chain(self.held.keys()).chain(self.rows.keys()).chain(self.unplaced.iter()).copied());
        } else {
            dirty.extend(counts.touched().into_iter().chain(counts.deleted().iter().copied()).map(|(_, key)| side_of(key, 0)).filter(|&(_, owner)| owner).map(|(slot, _)| slot));
        }
        for slot in dirty {
            self.slot(slot, held, at);
        }
        let population = self.population();
        self.shown.populate(population);
    }

    fn gap(&mut self, why: &str) {
        self.seen = u64::MAX;
        self.designs.forget();
        self.types.clear();
        self.held.clear();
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
