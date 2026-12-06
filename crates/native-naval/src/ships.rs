use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;

use dataset::designs::Designs;
use dataset::{CellKind, ColumnSpec, Names};
use dataset::fold::{self, Holders, Hour, In, Input};
use dataset::rows::reason;
use game_model::naval_yards::{share_hundredths, ship_maximum};
use replay_data::rows::{ShipCounterInputs, TableId};
use widget_core::model::Cell;
use widget_core::{Bound, Fixed, Text, TextValue, Value};

pub const INPUTS: [Input; 4] = [
    Input { table: TableId::Ships, columns: &["strength", "name", "class_id", "task_force"], keyed: true },
    Input { table: TableId::ShipModels, columns: &["variant", "counter"], keyed: true },
    Input { table: TableId::TaskForceCounterInputs, columns: &["name"], keyed: true },
    Input { table: TableId::NavalRepairTaskForces, columns: &["repair_mode"], keyed: true },
];

pub const NOT_IN_RECORDING: &str = "This ship is not recorded at this hour";
pub const NAME_NOT_RECORDED: &str = "The ship's own name is not recorded, and the name the game would generate from its design's name list is not given yet; its design is shown";
pub const NAME_NOT_TEXT: &str = "The ship's recorded name is not text";
pub const NO_MAXIMUM: &str = "Maximum ship strength not recorded";
pub const NO_DESIGN: &str = "The ship's design is not recorded";
pub const NO_HULL: &str = "Ship strength not recorded";
pub const NO_CLASS: &str = "Ship class not recorded";
pub const NO_TASK_FORCE: &str = "Task force not recorded";
pub const NO_POLICY: &str = "Repair policy not recorded";
pub const OWN_NAME: &str = "As the game held it";
pub const DESIGN_NAME: &str = "Its design's name";
pub const STRENGTH_DECIMALS: u8 = 5;

pub const SOURCE: ColumnSpec = ColumnSpec::new("name_source", CellKind::Text, "On a ship's row, where its name comes from: the game's own name for it, or its design's name").label("Name");
pub const HULL: ColumnSpec = ColumnSpec::new("hull", CellKind::Value, "On a ship's row, its current hull strength as the game holds it").label("Hull Strength").decimals(STRENGTH_DECIMALS);
pub const MAXIMUM: ColumnSpec = ColumnSpec::new("maximum", CellKind::Value, "On a ship's row, its maximum hull strength").label("Maximum Hull Strength").decimals(STRENGTH_DECIMALS);
pub const DESIGN: ColumnSpec = ColumnSpec::new("design", CellKind::Text, "On a ship's row, the name of its design").label("Design");
pub const CLASS: ColumnSpec = ColumnSpec::new("class", CellKind::Text, "On a ship's row, its ship class, from the recording's localisation").label("Class");
pub const TASK_FORCE: ColumnSpec = ColumnSpec::new("task_force", CellKind::Text, "On a ship's row, the name of the task force it serves in").label("Task Force");
pub const POLICY: ColumnSpec = ColumnSpec::new("policy", CellKind::Text, "The repair policy, from the recording's localisation: a ship's task force's policy on its row, a port's policy on its row").label("Repair Policy");

pub const COLUMNS: [ColumnSpec; 7] = [SOURCE, HULL, MAXIMUM, DESIGN, CLASS, TASK_FORCE, POLICY];

const SHIP_POLICY: &str = "NAVY_REPAIR_POLICY_";
const PORT_POLICY: &str = "NAVY_DOCKYARD_REPAIR_POLICY_";

#[derive(Clone)]
pub struct Ship {
    pub name: TextValue,
    pub art: Cell,
    pub strength: Value,
    pub source: TextValue,
    pub hull: Value,
    pub maximum: Value,
    pub design: TextValue,
    pub class: TextValue,
    pub task_force: TextValue,
    pub policy: TextValue,
    pub force: Option<u64>,
}

impl Ship {
    pub fn cells(&self) -> [Cell; 7] {
        [
            Cell::Text(self.source.clone()),
            Cell::Value(self.hull.clone()),
            Cell::Value(self.maximum.clone()),
            Cell::Text(self.design.clone()),
            Cell::Text(self.class.clone()),
            Cell::Text(self.task_force.clone()),
            Cell::Text(self.policy.clone()),
        ]
    }
}

pub struct Look {
    first: usize,
    lexical: usize,
    names: Arc<Names>,
    strength: usize,
    name: usize,
    class: usize,
    force: usize,
    variant: usize,
    counter: usize,
    force_name: usize,
    repair_mode: usize,
    literal: usize,
    used_tokens: RefCell<HashSet<u32>>,
}

fn found(input: &In<'_>, id: u64) -> Option<u32> {
    input.find(u128::from(id)).filter(|&row| input.witnessed(row))
}

fn missing(input: &In<'_>, table: TableId) -> String {
    if input.complete() { NOT_IN_RECORDING.to_owned() } else { input.refusal(table) }
}

pub fn text(bytes: &[u8], why: &str) -> TextValue {
    std::str::from_utf8(bytes)
        .ok()
        .filter(|name| !name.chars().any(char::is_control))
        .and_then(|name| Text::new(name.trim()).ok())
        .map_or_else(|| TextValue::NotRecorded(reason(why)), TextValue::Known)
}

pub fn share(part: i64, whole: i64) -> Option<Value> {
    share_hundredths(part, whole).and_then(|points| Fixed::new(i128::from(points), 2).ok()).map(Value::known)
}

pub fn fixed5(raw: Option<i64>, why: &str) -> Value {
    raw.and_then(|raw| Fixed::from_i64(raw, STRENGTH_DECIMALS).ok()).map_or_else(|| Value::NotRecorded(reason(why)), Value::known)
}

fn not_recorded(why: &str) -> TextValue {
    TextValue::NotRecorded(reason(why))
}

fn localised(names: &Names, key: &str, why: &str) -> TextValue {
    match names.text(key) {
        known @ TextValue::Known(_) => known,
        _ => not_recorded(why),
    }
}

pub fn port_policy(names: &Names, priority: Option<i64>, why: &str) -> TextValue {
    priority.map_or_else(|| not_recorded(why), |priority| localised(names, &format!("{PORT_POLICY}{priority}"), NO_POLICY))
}

impl Look {
    pub fn new(first: usize, lexical: usize, names: Arc<Names>) -> Self {
        Self {
            first,
            lexical,
            names,
            strength: fold::column(TableId::Ships, "strength"),
            name: fold::column(TableId::Ships, "name"),
            class: fold::column(TableId::Ships, "class_id"),
            force: fold::column(TableId::Ships, "task_force"),
            variant: fold::column(TableId::ShipModels, "variant"),
            counter: fold::column(TableId::ShipModels, "counter"),
            force_name: fold::column(TableId::TaskForceCounterInputs, "name"),
            repair_mode: fold::column(TableId::NavalRepairTaskForces, "repair_mode"),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            used_tokens: RefCell::new(HashSet::new()),
        }
    }

    pub fn changed(&self, at: &Hour<'_>, ships: &[u64], forces: &[u64]) -> bool {
        let touches = |at_input: usize, ids: &[u64]| {
            let input = at.input(at_input);
            if input.whole || input.moved {
                return true;
            }
            if input.quiet() {
                return false;
            }
            input.touched().iter().chain(input.deleted()).any(|&(_, key)| u64::try_from(key).is_ok_and(|id| ids.binary_search(&id).is_ok()))
        };
        let lexical = at.input(self.lexical);
        let lexical_dirty = if lexical.whole || lexical.moved {
            self.used_tokens.borrow_mut().clear();
            true
        } else if lexical.quiet() {
            false
        } else {
            let used = self.used_tokens.borrow();
            lexical.deleted().iter().copied().chain(lexical.touched()).any(|(_, key)| u32::try_from(key).is_ok_and(|token| used.contains(&token)))
        };
        touches(self.first, ships) || touches(self.first + 1, ships) || touches(self.first + 2, forces) || touches(self.first + 3, forces) || lexical_dirty
    }

    fn class(&self, at: &Hour<'_>, token: Option<i64>) -> TextValue {
        let Some(token) = token.map(|token| token as i32 as u32) else { return not_recorded(NO_CLASS) };
        self.used_tokens.borrow_mut().insert(token);
        let tokens = at.input(self.lexical);
        let spelling = tokens
            .find(u128::from(token))
            .and_then(|slot| tokens.text(self.literal, slot))
            .filter(|bytes| !bytes.is_empty())
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .filter(|spelling| !spelling.starts_with(':'));
        spelling.map_or_else(|| not_recorded(NO_CLASS), |spelling| localised(&self.names, spelling, NO_CLASS))
    }

    fn force_facts(&self, at: &Hour<'_>, force: Option<u64>) -> (TextValue, TextValue) {
        let Some(force) = force else { return (not_recorded(NO_TASK_FORCE), not_recorded(NO_POLICY)) };
        let (counters, orders) = (at.input(self.first + 2), at.input(self.first + 3));
        let task_force = match found(&counters, force).map(|row| counters.opaque::<Option<Vec<u8>>>(self.force_name, row)) {
            Some(Some(Ok(Some(bytes)))) if !bytes.is_empty() => text(&bytes, NO_TASK_FORCE),
            _ => not_recorded(NO_TASK_FORCE),
        };
        let policy = match found(&orders, force).and_then(|row| orders.number(self.repair_mode, row)) {
            Some(mode) => localised(&self.names, &format!("{SHIP_POLICY}{mode}"), NO_POLICY),
            None => not_recorded(NO_POLICY),
        };
        (task_force, policy)
    }

    pub fn ship(&self, at: &Hour<'_>, holders: &Holders, designs: &mut Designs, id: u64) -> Ship {
        let (ships, models) = (at.input(self.first), at.input(self.first + 1));
        let Some(row) = found(&ships, id) else {
            let why = missing(&ships, TableId::Ships);
            let gone = || not_recorded(&why);
            return Ship {
                name: gone(),
                art: Cell::Empty,
                strength: Value::NotRecorded(reason(&why)),
                source: gone(),
                hull: Value::NotRecorded(reason(&why)),
                maximum: Value::NotRecorded(reason(&why)),
                design: gone(),
                class: gone(),
                task_force: gone(),
                policy: gone(),
                force: None,
            };
        };
        let model = found(&models, id);
        let variant = model.and_then(|model| models.number(self.variant, model)).map(|v| v as u64).filter(|&v| v != 0);
        let design = variant.map(|variant| designs.design(at, holders, variant));
        let own = match ships.opaque::<Option<Vec<u8>>>(self.name, row) {
            Some(Ok(Some(bytes))) if !bytes.is_empty() => Some(text(&bytes, NAME_NOT_TEXT)),
            _ => None,
        };
        let source = if own.is_some() { OWN_NAME } else { DESIGN_NAME };
        let name = own.unwrap_or_else(|| match design.as_ref().map(|design| &design.name) {
            Some(TextValue::Known(text) | TextValue::Partial { text, .. }) => TextValue::Partial { text: text.clone(), reason: reason(NAME_NOT_RECORDED), bound: Bound::Partial },
            Some(TextValue::Pending(why)) => TextValue::Pending(why.clone()),
            Some(TextValue::NotRecorded(_) | TextValue::NotApplicable(_)) | None => TextValue::NotRecorded(reason(NAME_NOT_RECORDED)),
        });
        let maximum = match model.map(|model| models.opaque::<Option<ShipCounterInputs>>(self.counter, model)) {
            Some(Some(Ok(Some(counter)))) => Some(ship_maximum(counter.maximum_strength)),
            _ => None,
        };
        let hull = ships.number(self.strength, row);
        let strength = match (hull, maximum) {
            (Some(hull), Some(maximum)) => share(hull, maximum).unwrap_or_else(|| Value::NotRecorded(reason(NO_MAXIMUM))),
            (None, _) => Value::NotRecorded(reason(NO_HULL)),
            (_, None) => Value::NotRecorded(reason(NO_MAXIMUM)),
        };
        let force = ships.number(self.force, row).map(|force| force as u64).filter(|&force| force != 0);
        let (task_force, policy) = self.force_facts(at, force);
        let art = design.as_ref().map_or(Cell::Empty, |design| design.art_cell());
        Ship {
            name,
            art,
            strength,
            source: TextValue::Known(Text::new(source).expect("a fixed name source is text")),
            hull: fixed5(hull, NO_HULL),
            maximum: fixed5(maximum, NO_MAXIMUM),
            design: design.map_or_else(|| not_recorded(NO_DESIGN), |design| design.name),
            class: self.class(at, ships.number(self.class, row)),
            task_force,
            policy,
            force,
        }
    }
}
