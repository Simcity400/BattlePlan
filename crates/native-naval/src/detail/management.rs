use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use engine_reference_values::fixed_tokens::FixedToken;
use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, label, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Shape, Shown};
use game_base::naval_orders::{engagement_name, mission_name};
use game_model::naval_management as rules;
use game_model::naval_yards::ship_maximum;
use replay_data::rows::{ShipCounterInputs, TableId};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Text, TextValue, Value};

use crate::ports::{self, Places, found};
use crate::ships;

pub const DECIMALS: u32 = 5;
pub const SCALE: i128 = 10_i128.pow(DECIMALS);

pub const COUNTRY: i64 = 0;
pub const FLEET: i64 = 1;
pub const TASK_FORCE: i64 = 2;
pub const DETACHMENT: i64 = 3;
pub const INTENDED: i64 = 4;
pub const COUNTED: i64 = 5;
pub const REFIT: i64 = 6;
pub const PORT: i64 = 7;
pub const QUEUED: i64 = 8;

pub const KIND: &str = "kind";
pub const PLACE: &str = "place";
pub const POLICY: &str = "policy";
pub const FLEET_OF: &str = "fleet";
pub const MISSION: &str = "mission";
pub const ENGAGEMENT: &str = "engagement";
pub const CLASS: &str = "class";
pub const DESIGN: &str = "design";
pub const AFTER: &str = "after";
pub const TEMPLATE: &str = "template";
pub const REJOIN: &str = "rejoin";
pub const USED: &str = "used";
pub const LIMIT: &str = "limit";
pub const FACTORIES: &str = "factories";
pub const SHIPS: &str = "ships";
pub const SPLIT: &str = "split";
pub const REINFORCE: &str = "reinforce";
pub const AUTOMATIC: &str = "automatic";
pub const ROLE: &str = "role";
pub const PREFERENCE: &str = "preference";
pub const PROGRESS: &str = "progress";
pub const COST: &str = "cost";
pub const COST_READ: &str = "cost-read";
pub const HULL: &str = "hull";
pub const MAXIMUM: &str = "maximum";
pub const POSITION: &str = "position";
pub const FLEETS: &str = "fleets";
pub const TASK_FORCES: &str = "task-forces";
pub const PORTS: &str = "ports";

pub const NONE: &str = "None";
pub const ANY_CLASS: &str = "Any class";
pub(crate) const REPAIR_POLICY: &str = "NAVY_REPAIR_POLICY_";
pub(crate) const DOCKYARD_POLICY: &str = "NAVY_DOCKYARD_REPAIR_POLICY_";
const GRADED: std::ops::RangeInclusive<i64> = 1..=3;

pub(crate) const NO_BUDGET: &str = "Naval repairs were not recorded for this country at this hour";
pub const NO_SETTINGS: &str = "This task force's orders were not recorded at this hour";
pub(crate) const NO_FLEET_SETTING: &str = "Repairs were not recorded for this fleet at this hour";
pub(crate) const NO_LINE: &str = "This refit line's daily output was not recorded";
pub const NO_NAME: &str = "The name is not recorded";
pub const NOT_TEXT: &str = "The recorded name is not text";
pub const NO_TOKEN: &str = "This name was not recorded";
pub const NO_DESIGN: &str = "The design is not recorded";
const NO_MISSION: &str = "The mission is not one the game names";
const NO_WORDS: &str = "The game's text has no words for this setting";
pub(crate) const NOT_A_SHIP: &str = "This ship is not recorded at this hour";
pub const NO_MAXIMUM: &str = "Maximum ship strength not recorded";
const UNPLACED: &str = "Some fleets, task forces or ports are left out because their country is not known at this hour";
const OUT_OF_RANGE: &str = "The recorded amount is out of range";
const NOT_HERE: &str = "Not shown here";

pub static NAVAL_MANAGEMENT: Descriptor = Descriptor {
    name: "naval.management",
    version: 4,
    title: "A country's standing naval orders at the hour",
    shape: Shape::Table,
    key: "<slot> the country; <slot>/f<fleet>; <slot>/t<task force>, with /d<ordinal> each repair detachment, /c<kind>.<ordinal> each composition entry (kind 0 intended, 1 composition count) and /s<ship> each ship on a refit line; <slot>/p<province> each repair port, with /q<ordinal> each ship queued there",
    columns: &[
        ColumnSpec::new(NAME.key, CellKind::Text, "Fleet and task force: the game's stored name, as stored; port: the province's name; detachment: the detached task force's name; composition: the ship class, the sub-unit at that index of the recording's sub-unit database localised (no entry: its token), or Any class; refit and queued ship: the ship's own recorded name, else its design's").label("Name"),
        ColumnSpec::new(KIND, CellKind::Value, "0 country, 1 fleet, 2 task force, 3 repair detachment, 4 intended class, 5 composition count, 6 ship on a refit line, 7 repair port, 8 ship queued for repair").label("Kind"),
        ColumnSpec::new(PLACE, CellKind::Text, "Fleet: its home base; task force: its repair target, where one is set; named by the province name rule").label("Place"),
        ColumnSpec::new(POLICY, CellKind::Text, "Task force: NAVY_REPAIR_POLICY_<repair mode>; port: NAVY_DOCKYARD_REPAIR_POLICY_<priority>; the first line through the recording's localisation, a level without the words the three levels share; a key with no entry is not recorded").label("Repair Priority"),
        ColumnSpec::new(FLEET_OF, CellKind::Value, "Task force: its fleet's recorded id").label("Fleet"),
        ColumnSpec::new(MISSION, CellKind::Text, "Task force: its mission, NAVAL_MISSION_NAME_<mission> through the recording's localisation").label("Mission"),
        ColumnSpec::new(ENGAGEMENT, CellKind::Text, "Task force: its engagement rule, SHIP_ENGAGEMENT_BUTTON_AGGRESSIVENESS_<rule + 1> through the recording's localisation").label("Engagement"),
        ColumnSpec::new(CLASS, CellKind::Text, "Composition entry: the sub-unit's own spelling; empty for any class").label("Class"),
        ColumnSpec::new(DESIGN, CellKind::Text, "Task force: its refit design; ship on a refit line: the line's design from its last daily record; None for no design").label("Refit Design"),
        ColumnSpec::new(AFTER, CellKind::Text, "Task force: its refit design after repair; None for no design").label("After Repair"),
        ColumnSpec::new(TEMPLATE, CellKind::Text, "Task force: its AI composition, the chosen token's spelling localised (no entry: the spelling); empty while none is chosen").label("AI Composition"),
        ColumnSpec::new(REJOIN, CellKind::Text, "Task force: the task force it rejoins after repair, where that is a recorded task force").label("Rejoin After Repair"),
        ColumnSpec::new(USED, CellKind::Value, "Country: repair dockyards in use; port: dockyards assigned; ship on a refit line: the line's dockyards from its last daily record").label("Dockyards"),
        ColumnSpec::new(LIMIT, CellKind::Value, "Country: the most dockyards allowed to repair").label("Repair Dockyard Limit"),
        ColumnSpec::new(FACTORIES, CellKind::Value, "Country: the building repair factory limit").label("Building Repair Factory Limit"),
        ColumnSpec::new(SHIPS, CellKind::Value, "Task force: the ships whose recorded task force it is; composition entry: its amount").label("Ships"),
        ColumnSpec::new(SPLIT, CellKind::Value, "Task force: 1 split for repair, 0 not").label("Split For Repair"),
        ColumnSpec::new(REINFORCE, CellKind::Value, "Task force: 1 automatic reinforcement, 0 not").label("Automatic Reinforcement"),
        ColumnSpec::new(AUTOMATIC, CellKind::Value, "Fleet: 1 automatic home base, 0 not").label("Automatic Home Base"),
        ColumnSpec::new(ROLE, CellKind::Value, "Composition entry: its role preference as recorded").label("Role Preference"),
        ColumnSpec::new(PREFERENCE, CellKind::Value, "Composition entry: its design preference as recorded").label("Design Preference"),
        ColumnSpec::new(PROGRESS, CellKind::Value, "Ship on a refit line: the line's recorded progress, IC").label("Refit Progress").unit("IC"),
        ColumnSpec::new(COST, CellKind::Value, "Ship on a refit line: the line's cost from its last daily record, IC").label("Refit Cost").unit("IC"),
        ColumnSpec::new(COST_READ, CellKind::Value, "Ship on a refit line: the game hour of that daily record, the last read of ProductionLines").label("Cost Read"),
        ColumnSpec::new(HULL, CellKind::Value, "Queued ship: its recorded hull strength").label("Hull").unit("HP"),
        ColumnSpec::new(MAXIMUM, CellKind::Value, "Queued ship: its maximum strength, at least 100 as the game holds it").label("Maximum Hull").unit("HP"),
        ColumnSpec::new(POSITION, CellKind::Value, "Detachment and queued ship: the recorded ordinal plus one").label("Position"),
        ColumnSpec::new(FLEETS, CellKind::Value, "Country: its fleets listed; not recorded while Fleets is not complete").label("Fleets"),
        ColumnSpec::new(TASK_FORCES, CellKind::Value, "Country: its task forces listed; not recorded while TaskForces is not complete").label("Task Forces"),
        ColumnSpec::new(PORTS, CellKind::Value, "Country: its repair ports listed; not recorded while NavalBases or NavalRepairBases is not complete").label("Repair Ports"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while who holds each tag or CountryLinks is not complete. A collection whose table is not complete is not recorded on the country row and lists nothing; a value whose table is not complete, or whose row is absent, is not recorded with the reason; a name the recording does not hold is not recorded; rows of a country no slot holds are left out and counted",
};

const DESIGNS: usize = HOLDER_TABLES.len();
const LEXICAL: usize = DESIGNS + 1;
const SHIPS_IN: usize = DESIGNS + designs::INPUTS.len();
const MODELS: usize = SHIPS_IN + 1;
const PLACES: usize = MODELS + 1;
const BASES: usize = PLACES + ports::INPUTS.len();
const REPAIR_BASES: usize = BASES + 1;
const QUEUE: usize = BASES + 2;
const BUDGETS: usize = BASES + 3;
const FLEETS_IN: usize = BASES + 4;
const FLEET_SETTINGS: usize = BASES + 5;
const TASKS: usize = BASES + 6;
const TASK_NAMES: usize = BASES + 7;
const SETTINGS: usize = BASES + 8;
const CHILDREN: usize = BASES + 9;
const COMPOSITION: usize = BASES + 10;
const REFIT_SHIPS: usize = BASES + 11;
const REFIT_PROGRESS: usize = BASES + 12;
const LINES: usize = BASES + 13;

const BUDGET_FIELDS: [&str; 3] = ["max_factories_for_repair", "max_allowed_dockyards_to_repair", "num_used_dockyards"];
const SETTING_FIELDS: [&str; 8] = ["repair_mode", "repair_split", "repair_target", "auto_reinforcement", "refit_variant", "refit_after_repair", "composition_token", "merge_after_repair"];
const COMPOSITION_FIELDS: [&str; 4] = ["sub_unit", "role", "definition", "amount"];
const LINE_FIELDS: [&str; 4] = ["country", "variant", "active_factories", "cost_raw"];

const INPUTS: [Input; 33] = [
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
    ports::INPUTS[0],
    ports::INPUTS[1],
    ports::INPUTS[2],
    Input { table: TableId::NavalBases, columns: &["country"], keyed: true },
    Input { table: TableId::NavalRepairBases, columns: &["priority", "allocated_dockyards"], keyed: true },
    Input { table: TableId::NavalRepairQueue, columns: &["ship"], keyed: false },
    Input { table: TableId::NavalRepairCountries, columns: &BUDGET_FIELDS, keyed: true },
    Input { table: TableId::Fleets, columns: &["owner", "home_base", "name"], keyed: true },
    Input { table: TableId::NavalRepairFleets, columns: &["automated_homebase"], keyed: true },
    Input { table: TableId::TaskForces, columns: &["roster_owner", "fleet", "mission"], keyed: true },
    Input { table: TableId::TaskForceCounterInputs, columns: &["name", "engagement_rule"], keyed: true },
    Input { table: TableId::NavalRepairTaskForces, columns: &SETTING_FIELDS, keyed: true },
    Input { table: TableId::NavalRepairChildren, columns: &["child"], keyed: false },
    Input { table: TableId::NavalTaskForceComposition, columns: &COMPOSITION_FIELDS, keyed: false },
    Input { table: TableId::NavalRefitShips, columns: &["line"], keyed: true },
    Input { table: TableId::NavalRefitProgress, columns: &["progress_raw"], keyed: true },
    Input { table: TableId::ProductionLines, columns: &LINE_FIELDS, keyed: true },
];

pub static QUERY: Dataset = Dataset {
    descriptor: &NAVAL_MANAGEMENT,
    inputs: &INPUTS,
    stored: Stored::Nothing,
    seed: Seed::Hour,
    series: false,
    open: |_, facts| fold::lent(Management::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, QUERY.inputs),
};

pub fn fleet_key(slot: u32, fleet: u64) -> RowKey {
    RowKey::new(format!("{slot}/f{fleet}"))
}

pub fn country_key(slot: u32) -> RowKey {
    RowKey::new(slot.to_string())
}

pub fn prefix(slot: u32) -> String {
    format!("{slot}/")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Id {
    Country(u32),
    Fleet(u32, u64),
    Task(u32, u64, u8, u64),
    Port(u32, u32, u32),
}

struct Columns {
    strength: usize,
    task_force: usize,
    counter: usize,
    literal: usize,
    base_owner: usize,
    priority: usize,
    allocated: usize,
    queued: usize,
    budget: [usize; 3],
    fleet: [usize; 3],
    automated: usize,
    roster: usize,
    fleet_of: usize,
    mission: usize,
    engagement: usize,
    task_name: usize,
    setting: [usize; 8],
    child: usize,
    composition: [usize; 4],
    refit_line: usize,
    progress: usize,
    line: [usize; 4],
}

pub(crate) struct Management {
    shown: Shown<Id>,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    designs: Designs,
    ships: ships::Look,
    places: Places,
    c: Columns,
    seen: u64,
    refused: bool,
    lines_read: Option<i32>,
}

fn whole(n: i64) -> Value {
    Value::known(Fixed::integer(i128::from(n)))
}

fn exact(raw: i64) -> Value {
    Fixed::from_ratio(i128::from(raw), SCALE).map_or_else(|| Value::NotRecorded(reason(OUT_OF_RANGE)), Value::known)
}

fn missing(why: &str) -> Cell {
    Cell::Value(Value::NotRecorded(reason(why)))
}

fn text_missing(why: &str) -> Cell {
    Cell::Text(TextValue::NotRecorded(reason(why)))
}

fn known(text: &str) -> TextValue {
    Text::new(text).map_or_else(|_| TextValue::NotRecorded(reason(NOT_TEXT)), TextValue::Known)
}

pub fn localised(names: &Names, key: &str) -> TextValue {
    names.text(key)
}

fn worded(names: &Names, key: &str) -> TextValue {
    match localised(names, key) {
        TextValue::Known(text) if text.as_str() == key => TextValue::NotRecorded(reason(NO_WORDS)),
        text => text,
    }
}

fn first_line(text: &TextValue) -> Option<&str> {
    text.text()?.as_str().lines().next()
}

fn shared_words(lines: &[&str]) -> usize {
    let Some((first, rest)) = lines.split_first() else { return 0 };
    let same = first.char_indices().find(|&(at, letter)| rest.iter().any(|line| line.get(at..).is_none_or(|line| !line.starts_with(letter)))).map_or(first.len(), |(at, _)| at);
    first[..same].char_indices().rfind(|(_, letter)| letter.is_whitespace()).map_or(0, |(at, space)| at + space.len_utf8())
}

fn graded(names: &Names, key: &str, grade: i64) -> TextValue {
    let own = worded(names, &format!("{key}{grade}"));
    let Some(line) = first_line(&own) else { return own };
    let grades: Vec<TextValue> = GRADED.filter(|_| GRADED.contains(&grade)).map(|grade| worded(names, &format!("{key}{grade}"))).collect();
    let lines: Vec<&str> = grades.iter().filter_map(first_line).collect();
    known(line[shared_words(&lines)..].trim_end_matches('.'))
}

pub fn stored(bytes: Option<&[u8]>) -> TextValue {
    match bytes {
        None => TextValue::NotRecorded(reason(NO_NAME)),
        Some(bytes) => std::str::from_utf8(bytes).map_or_else(|_| TextValue::NotRecorded(reason(NOT_TEXT)), known),
    }
}

fn opaque_name(input: &In<'_>, column: usize, row: u32) -> TextValue {
    match input.opaque::<Option<Vec<u8>>>(column, row) {
        Some(Ok(Some(bytes))) => stored(Some(&bytes)),
        _ => stored(None),
    }
}

fn number_of(input: &In<'_>, column: usize, row: Option<u32>, why: &str) -> Value {
    match row.and_then(|row| input.number(column, row)) {
        Some(n) => whole(n),
        None => Value::NotRecorded(reason(why)),
    }
}

fn absent(input: &In<'_>, why: &str) -> String {
    if input.complete() { why.to_owned() } else { input.refusal().to_string() }
}

struct Row {
    cells: Vec<Cell>,
}

impl Row {
    fn new(name: TextValue, kind: i64) -> Self {
        let mut cells = vec![Cell::Value(Value::NotApplicable(label(NOT_HERE))); NAVAL_MANAGEMENT.columns.len()];
        for (at, spec) in NAVAL_MANAGEMENT.columns.iter().enumerate() {
            if matches!(spec.kind, CellKind::Text) {
                cells[at] = Cell::Empty;
            }
        }
        let mut row = Self { cells };
        row.text(NAME.key, name);
        row.value(KIND, whole(kind));
        row
    }

    fn at(key: &str) -> usize {
        NAVAL_MANAGEMENT.columns.iter().position(|spec| spec.key == key).unwrap_or_else(|| panic!("naval.management has no column {key}"))
    }

    fn text(&mut self, key: &str, text: TextValue) {
        self.cells[Self::at(key)] = Cell::Text(text);
    }

    fn value(&mut self, key: &str, value: Value) {
        self.cells[Self::at(key)] = Cell::Value(value);
    }

    fn cell(&mut self, key: &str, cell: Cell) {
        self.cells[Self::at(key)] = cell;
    }
}

impl Management {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let c = fold::column;
        let columns = NAVAL_MANAGEMENT.columns.iter().map(|spec| Column::new(spec.key, spec.label)).collect();
        Self {
            shown: Shown::new(columns),
            designs: Designs::new(Arc::clone(&names), Arc::clone(&definitions), DESIGNS),
            ships: ships::Look::new(SHIPS_IN, LEXICAL, Arc::clone(&names)),
            places: Places::new(Arc::clone(&names), Arc::clone(&definitions), PLACES),
            names,
            definitions,
            c: Columns {
                strength: c(TableId::Ships, "strength"),
                task_force: c(TableId::Ships, "task_force"),
                counter: c(TableId::ShipModels, "counter"),
                literal: c(TableId::LexicalTokens, "literal"),
                base_owner: c(TableId::NavalBases, "country"),
                priority: c(TableId::NavalRepairBases, "priority"),
                allocated: c(TableId::NavalRepairBases, "allocated_dockyards"),
                queued: c(TableId::NavalRepairQueue, "ship"),
                budget: BUDGET_FIELDS.map(|f| c(TableId::NavalRepairCountries, f)),
                fleet: ["owner", "home_base", "name"].map(|f| c(TableId::Fleets, f)),
                automated: c(TableId::NavalRepairFleets, "automated_homebase"),
                roster: c(TableId::TaskForces, "roster_owner"),
                fleet_of: c(TableId::TaskForces, "fleet"),
                mission: c(TableId::TaskForces, "mission"),
                engagement: c(TableId::TaskForceCounterInputs, "engagement_rule"),
                task_name: c(TableId::TaskForceCounterInputs, "name"),
                setting: SETTING_FIELDS.map(|f| c(TableId::NavalRepairTaskForces, f)),
                child: c(TableId::NavalRepairChildren, "child"),
                composition: COMPOSITION_FIELDS.map(|f| c(TableId::NavalTaskForceComposition, f)),
                refit_line: c(TableId::NavalRefitShips, "line"),
                progress: c(TableId::NavalRefitProgress, "progress_raw"),
                line: LINE_FIELDS.map(|f| c(TableId::ProductionLines, f)),
            },
            seen: u64::MAX,
            refused: false,
            lines_read: None,
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.designs.forget();
        self.places.forget();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = true;
    }

    fn slot(&self, at: &Hour<'_>, held: &Holders, raw: i64) -> Option<u32> {
        let raw = u32::try_from(raw).ok().filter(|&raw| raw != 0)?;
        self.designs.slot(at, raw).ok().filter(|&slot| held.holding().held(slot) && held.country(slot).is_some())
    }

    fn design(&mut self, at: &Hour<'_>, held: &Holders, variant: Option<i64>) -> TextValue {
        match variant.map(|variant| variant as u64) {
            None => TextValue::NotRecorded(reason(NO_DESIGN)),
            Some(0) => known(NONE),
            Some(variant) => self.designs.design(at, held, variant).name,
        }
    }

    fn unselected(&self, tokens: &In<'_>, token: u32) -> Result<bool, &'static str> {
        let unselected = FixedToken::Unselected;
        let spelling = tokens.find(u128::from(unselected.id())).and_then(|row| tokens.text(self.c.literal, row));
        spelling.map_or(Err(unselected.unproven()), |spelling| unselected.verify(spelling))?;
        Ok(!rules::composition_chosen(token, unselected.id()))
    }

    fn spelling(&self, tokens: &In<'_>, token: u32) -> TextValue {
        match tokens.find(u128::from(token)).and_then(|row| tokens.text(self.c.literal, row)) {
            Some(bytes) => std::str::from_utf8(bytes).map_or_else(|_| TextValue::NotRecorded(reason(NOT_TEXT)), |spelling| localised(&self.names, spelling)),
            None if tokens.complete() => TextValue::NotRecorded(reason(NO_TOKEN)),
            None => TextValue::NotRecorded(reason(&tokens.refusal())),
        }
    }

    fn class(&self, index: Option<i64>) -> TextValue {
        match index {
            None => TextValue::NotRecorded(reason(NO_NAME)),
            Some(index) if index == i64::from(rules::ANY_CLASS) => known(ANY_CLASS),
            Some(index) => match u32::try_from(index).map(|index| self.definitions.sub_unit_name(index)) {
                Ok(Ok(Some(token))) => localised(&self.names, &token),
                Ok(Ok(None)) | Err(_) => TextValue::NotRecorded(reason(NO_NAME)),
                Ok(Err(why)) => TextValue::NotRecorded(reason(&why)),
            },
        }
    }

    fn task_name(&self, names: &In<'_>, task: u64) -> TextValue {
        match found(names, u128::from(task)) {
            Some(row) => opaque_name(names, self.c.task_name, row),
            None => TextValue::NotRecorded(reason(&absent(names, NO_NAME))),
        }
    }

    fn ship_name(&mut self, at: &Hour<'_>, held: &Holders, ship: u64) -> TextValue {
        self.ships.ship(at, held, &mut self.designs, ship).name
    }

    fn rebuild(&mut self, at: &Hour<'_>, held: &Holders) -> Population {
        let mut rows: BTreeMap<Id, (RowKey, Vec<Cell>)> = BTreeMap::new();
        let mut unplaced = 0_u32;
        let mut listed: BTreeSet<u32> = BTreeSet::new();
        let (budgets, fleets, tasks, bases, repairs) = (at.input(BUDGETS), at.input(FLEETS_IN), at.input(TASKS), at.input(BASES), at.input(REPAIR_BASES));

        let mut budget_of: HashMap<u32, (i64, u32)> = HashMap::new();
        if budgets.complete() {
            for (row, raw) in budgets.rows() {
                let raw = raw as i64;
                if let Some(slot) = self.slot(at, held, raw) {
                    let kept = budget_of.entry(slot).or_insert((raw, row));
                    if raw > kept.0 {
                        *kept = (raw, row);
                    }
                }
            }
        }

        let fleet_settings = at.input(FLEET_SETTINGS);
        let mut fleet_count: HashMap<u32, i64> = HashMap::new();
        if fleets.complete() {
            for (row, id) in fleets.rows() {
                let id = id as u64;
                let Some(slot) = fleets.number(self.c.fleet[0], row).and_then(|raw| self.slot(at, held, raw)) else {
                    unplaced += 1;
                    continue;
                };
                listed.insert(slot);
                *fleet_count.entry(slot).or_default() += 1;
                let mut out = Row::new(opaque_name(&fleets, self.c.fleet[2], row), FLEET);
                let home = fleets.number(self.c.fleet[1], row).and_then(|province| u32::try_from(province).ok());
                out.text(PLACE, home.map_or_else(|| TextValue::NotRecorded(reason(NO_NAME)), |province| self.places.port(at, held, &self.designs, province)));
                let setting = found(&fleet_settings, u128::from(id));
                out.value(AUTOMATIC, number_of(&fleet_settings, self.c.automated, setting, &absent(&fleet_settings, NO_FLEET_SETTING)));
                rows.insert(Id::Fleet(slot, id), (fleet_key(slot, id), out.cells));
            }
        }

        let (names, settings, children, composition, ships_in, refit_ships, progress, lines, tokens) =
            (at.input(TASK_NAMES), at.input(SETTINGS), at.input(CHILDREN), at.input(COMPOSITION), at.input(SHIPS_IN), at.input(REFIT_SHIPS), at.input(REFIT_PROGRESS), at.input(LINES), at.input(LEXICAL));
        let counts = rules::ships_by_task_force(ships_in.rows().into_iter().filter(|(row, _)| ships_in.witnessed(*row)).filter_map(|(row, _)| ships_in.number(self.c.task_force, row)).map(|task| task as u64));
        let mut ships_of: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
        for (row, ship) in ships_in.rows() {
            if let Some(task) = ships_in.number(self.c.task_force, row).filter(|_| ships_in.witnessed(row)) {
                ships_of.entry(task as u64).or_default().push(ship as u64);
            }
        }
        let mut children_of: BTreeMap<u64, Vec<(u32, u64)>> = BTreeMap::new();
        if children.complete() {
            for (row, key) in children.rows() {
                if let Some(child) = children.number(self.c.child, row) {
                    children_of.entry((key >> 32) as u64).or_default().push((key as u32, child as u64));
                }
            }
        }
        let mut entries_of: BTreeMap<u64, Vec<(u8, u32, u32)>> = BTreeMap::new();
        if composition.complete() {
            for (row, key) in composition.rows() {
                entries_of.entry((key >> 40) as u64).or_default().push(((key >> 32) as u8, key as u32, row));
            }
        }
        let mut task_count: HashMap<u32, i64> = HashMap::new();
        if tasks.complete() {
            let is_task = |id: u64| tasks.find(u128::from(id)).is_some();
            for (row, id) in tasks.rows() {
                let task = id as u64;
                let Some(slot) = tasks.number(self.c.roster, row).and_then(|raw| self.slot(at, held, raw)) else {
                    unplaced += 1;
                    continue;
                };
                listed.insert(slot);
                *task_count.entry(slot).or_default() += 1;
                let mut out = Row::new(self.task_name(&names, task), TASK_FORCE);
                out.value(SHIPS, if ships_in.complete() { whole(i64::from(counts.get(&task).copied().unwrap_or(0))) } else { Value::NotRecorded(reason(&ships_in.refusal())) });
                out.value(FLEET_OF, number_of(&tasks, self.c.fleet_of, Some(row), NO_SETTINGS));
                let mission = tasks.number(self.c.mission, row).and_then(|mission| u32::try_from(mission).ok()).and_then(mission_name);
                out.text(MISSION, mission.map_or_else(|| TextValue::NotRecorded(reason(NO_MISSION)), |key| worded(&self.names, key)));
                let rule = found(&names, u128::from(task)).and_then(|row| names.number(self.c.engagement, row)).and_then(|rule| i32::try_from(rule).ok());
                out.text(ENGAGEMENT, rule.map_or_else(|| TextValue::NotRecorded(reason(&absent(&names, NO_SETTINGS))), |rule| worded(&self.names, &engagement_name(rule))));
                let setting = found(&settings, u128::from(task));
                let why = absent(&settings, NO_SETTINGS);
                let columns = self.c.setting;
                let field = |at: usize| setting.and_then(|row| settings.number(columns[at], row));
                match setting {
                    Some(_) => {
                        out.text(POLICY, field(0).map_or_else(|| TextValue::NotRecorded(reason(&why)), |mode| graded(&self.names, REPAIR_POLICY, mode)));
                        out.value(SPLIT, number_of(&settings, self.c.setting[1], setting, &why));
                        out.value(REINFORCE, number_of(&settings, self.c.setting[3], setting, &why));
                        let refit = self.design(at, held, field(4));
                        out.text(DESIGN, refit);
                        let after = self.design(at, held, field(5));
                        out.text(AFTER, after);
                        if let Some(token) = field(6).and_then(|token| u32::try_from(token).ok()) {
                            match self.unselected(&tokens, token) {
                                Ok(true) => {}
                                Ok(false) => out.text(TEMPLATE, self.spelling(&tokens, token)),
                                Err(why) => out.text(TEMPLATE, TextValue::NotRecorded(reason(why))),
                            }
                        }
                        if let Some(target) = field(2).and_then(|target| u32::try_from(target).ok()).filter(|&target| target != 0) {
                            out.text(PLACE, self.places.port(at, held, &self.designs, target));
                        }
                        if let Some(rejoin) = field(7).and_then(|target| rules::rejoins(target as u64, is_task)) {
                            out.text(REJOIN, self.task_name(&names, rejoin));
                        }
                    }
                    None => {
                        for key in [POLICY, DESIGN, AFTER] {
                            out.cell(key, text_missing(&why));
                        }
                        for key in [SPLIT, REINFORCE] {
                            out.cell(key, missing(&why));
                        }
                    }
                }
                rows.insert(Id::Task(slot, task, 0, 0), (RowKey::new(format!("{slot}/t{task}")), out.cells));
                if setting.is_none() {
                    continue;
                }
                for &(ordinal, child) in children_of.get(&task).into_iter().flatten() {
                    let mut out = Row::new(self.task_name(&names, child), DETACHMENT);
                    out.value(POSITION, whole(rules::position(ordinal) as i64));
                    rows.insert(Id::Task(slot, task, 1, u64::from(ordinal)), (RowKey::new(format!("{slot}/t{task}/d{ordinal}")), out.cells));
                }
                for &(kind, ordinal, row) in entries_of.get(&task).into_iter().flatten() {
                    let number = |at: usize| composition.number(self.c.composition[at], row);
                    let mut out = Row::new(self.class(number(0)), if kind == 0 { INTENDED } else { COUNTED });
                    if let Some(Ok(Some(token))) = number(0).and_then(|index| u32::try_from(index).ok()).map(|index| self.definitions.sub_unit_name(index)) {
                        out.text(CLASS, known(&token));
                    }
                    for (key, at) in [(SHIPS, 3), (ROLE, 1), (PREFERENCE, 2)] {
                        out.value(key, number(at).map_or_else(|| Value::NotRecorded(reason(NO_NAME)), whole));
                    }
                    rows.insert(Id::Task(slot, task, 2, u64::from(kind) << 32 | u64::from(ordinal)), (RowKey::new(format!("{slot}/t{task}/c{kind}.{ordinal}")), out.cells));
                }
                for &ship in ships_of.get(&task).into_iter().flatten() {
                    let Some(link) = found(&refit_ships, u128::from(ship)) else { continue };
                    let Some(line) = refit_ships.number(self.c.refit_line, link).map(|line| line as u64).filter(|&line| line != 0) else { continue };
                    let done = found(&progress, u128::from(line)).and_then(|row| progress.number(self.c.progress, row));
                    if progress.complete() && done.is_none() {
                        continue;
                    }
                    let mut out = Row::new(self.ship_name(at, held, ship), REFIT);
                    out.value(PROGRESS, done.map_or_else(|| Value::NotRecorded(reason(&progress.refusal())), exact));
                    let daily = found(&lines, u128::from(line));
                    let why = absent(&lines, NO_LINE);
                    let columns = self.c.line;
                    let line_field = |at: usize| daily.and_then(|row| lines.number(columns[at], row));
                    let target = match line_field(1) {
                        Some(variant) => self.design(at, held, Some(variant)),
                        None => TextValue::NotRecorded(reason(&why)),
                    };
                    out.text(DESIGN, target);
                    out.value(COST, line_field(3).map_or_else(|| Value::NotRecorded(reason(&why)), exact));
                    out.value(COST_READ, daily.and(lines.sampled()).map_or_else(|| Value::NotRecorded(reason(&why)), |hour| whole(i64::from(hour))));
                    out.value(USED, line_field(2).map_or_else(|| Value::NotRecorded(reason(&why)), whole));
                    rows.insert(Id::Task(slot, task, 3, ship), (RowKey::new(format!("{slot}/t{task}/s{ship}")), out.cells));
                }
            }
        }

        let (queue, models) = (at.input(QUEUE), at.input(MODELS));
        let mut queues: BTreeMap<u32, Vec<(u32, u64)>> = BTreeMap::new();
        if queue.complete() {
            for (row, key) in queue.rows() {
                if let Some(ship) = queue.number(self.c.queued, row) {
                    queues.entry((key >> 32) as u32).or_default().push((key as u32, ship as u64));
                }
            }
        }
        let mut port_count: HashMap<u32, i64> = HashMap::new();
        if bases.complete() && repairs.complete() {
            for (row, province) in bases.rows() {
                let province = province as u32;
                let Some(repair) = found(&repairs, u128::from(province)) else { continue };
                let Some(slot) = bases.number(self.c.base_owner, row).and_then(|raw| self.slot(at, held, raw)) else {
                    unplaced += 1;
                    continue;
                };
                listed.insert(slot);
                *port_count.entry(slot).or_default() += 1;
                let mut out = Row::new(self.places.port(at, held, &self.designs, province), PORT);
                out.text(POLICY, repairs.number(self.c.priority, repair).map_or_else(|| TextValue::NotRecorded(reason(NO_NAME)), |priority| graded(&self.names, DOCKYARD_POLICY, priority)));
                out.value(USED, number_of(&repairs, self.c.allocated, Some(repair), NO_NAME));
                rows.insert(Id::Port(slot, province, 0), (RowKey::new(format!("{slot}/p{province}")), out.cells));
                for &(ordinal, ship) in queues.get(&province).into_iter().flatten() {
                    let mut out = Row::new(self.ship_name(at, held, ship), QUEUED);
                    out.value(POSITION, whole(rules::position(ordinal) as i64));
                    let hull = found(&ships_in, u128::from(ship)).and_then(|row| ships_in.number(self.c.strength, row));
                    out.value(HULL, hull.map_or_else(|| Value::NotRecorded(reason(&absent(&ships_in, NOT_A_SHIP))), exact));
                    let maximum = match found(&models, u128::from(ship)).map(|row| models.opaque::<Option<ShipCounterInputs>>(self.c.counter, row)) {
                        Some(Some(Ok(Some(counter)))) => Some(ship_maximum(counter.maximum_strength)),
                        _ => None,
                    };
                    out.value(MAXIMUM, maximum.map_or_else(|| Value::NotRecorded(reason(NO_MAXIMUM)), exact));
                    rows.insert(Id::Port(slot, province, ordinal.saturating_add(1)), (RowKey::new(format!("{slot}/p{province}/q{ordinal}")), out.cells));
                }
            }
        }

        listed.extend(budget_of.keys().copied());
        for slot in listed {
            let mut out = Row::new(TextValue::NotApplicable(label(NOT_HERE)), COUNTRY);
            let budget = budget_of.get(&slot).map(|&(_, row)| row);
            let why = absent(&budgets, NO_BUDGET);
            out.value(FACTORIES, number_of(&budgets, self.c.budget[0], budget, &why));
            out.value(LIMIT, number_of(&budgets, self.c.budget[1], budget, &why));
            out.value(USED, number_of(&budgets, self.c.budget[2], budget, &why));
            let collection = |complete: Result<(), String>, count: Option<&i64>| match complete {
                Ok(()) => whole(count.copied().unwrap_or(0)),
                Err(why) => Value::NotRecorded(reason(&why)),
            };
            let complete = |input: &In<'_>| if input.complete() { Ok(()) } else { Err(input.refusal()) };
            out.value(FLEETS, collection(complete(&fleets).map_err(String::from), fleet_count.get(&slot)));
            out.value(TASK_FORCES, collection(complete(&tasks).map_err(String::from), task_count.get(&slot)));
            out.value(PORTS, collection(complete(&bases).and(complete(&repairs)).map_err(String::from), port_count.get(&slot)));
            rows.insert(Id::Country(slot), (country_key(slot), out.cells));
        }

        let stale: Vec<Id> = self.shown.ids().filter(|id| !rows.contains_key(id)).collect();
        for id in stale {
            self.shown.remove(id);
        }
        for (id, (key, cells)) in rows {
            self.shown.set(id, key, cells);
        }
        Population { refused: (unplaced > 0).then(|| reason(UNPLACED)), unplaced, breakdown: None }
    }
}

impl Fold for Management {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let links = at.input(DESIGNS + 3);
        let why = holding.refused().cloned().or_else(|| (!links.complete()).then(|| links.refusal()));
        if let Some(why) = why {
            if !self.refused || at.input(0).moved || links.moved {
                self.refuse(&why);
            }
            return;
        }
        let holders_changed = held.renamed() || held.whole() || !held.changed().is_empty() || holding.version() != self.seen;
        self.seen = holding.version();
        let designs = self.designs.changes(at, holders_changed);
        let moved = (SHIPS_IN..=LINES).any(|input| {
            let input = at.input(input);
            input.whole || input.moved || !input.quiet()
        });
        let lines_read = at.input(LINES).sampled();
        let reread = lines_read != self.lines_read;
        self.lines_read = lines_read;
        let all = self.refused || holders_changed || designs.all || !designs.variants.is_empty() || moved || reread || self.places.changed(at);
        if all {
            self.places.forget();
        }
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

    fn table(&self) -> &dyn dataset::ShownOut {
        &self.shown
    }

    fn table_mut(&mut self) -> &mut dyn dataset::ShownOut {
        &mut self.shown
    }
}
