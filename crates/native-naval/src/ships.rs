use dataset::designs::Designs;
use dataset::fold::{self, Holders, Hour, In, Input};
use dataset::rows::reason;
use game_model::naval_yards::{share_hundredths, ship_maximum};
use replay_data::rows::{ShipCounterInputs, TableId};
use widget_core::model::Cell;
use widget_core::{Bound, Fixed, Text, TextValue, Value};

pub const INPUTS: [Input; 2] = [
    Input { table: TableId::Ships, columns: &["strength", "name"], keyed: true },
    Input { table: TableId::ShipModels, columns: &["variant", "counter"], keyed: true },
];

pub const NOT_IN_RECORDING: &str = "This ship is not recorded at this hour";
pub const NAME_NOT_RECORDED: &str = "The ship's own name is not recorded, and the name the game would generate from its design's name list is not given yet; its design is shown";
pub const NAME_NOT_TEXT: &str = "The ship's recorded name is not text";
pub const NO_MAXIMUM: &str = "Maximum ship strength not recorded";
pub const NO_DESIGN: &str = "The ship's design is not recorded";

pub struct Ship {
    pub name: TextValue,
    pub art: Cell,
    pub strength: Value,
}

pub struct Look {
    first: usize,
    strength: usize,
    name: usize,
    variant: usize,
    counter: usize,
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

impl Look {
    pub fn new(first: usize) -> Self {
        Self {
            first,
            strength: fold::column(TableId::Ships, "strength"),
            name: fold::column(TableId::Ships, "name"),
            variant: fold::column(TableId::ShipModels, "variant"),
            counter: fold::column(TableId::ShipModels, "counter"),
        }
    }

    pub fn changed(&self, at: &Hour<'_>, ships: &[u64]) -> bool {
        [self.first, self.first + 1].into_iter().any(|at_input| {
            let input = at.input(at_input);
            if input.whole || input.moved {
                return true;
            }
            if input.quiet() {
                return false;
            }
            input.touched().iter().chain(input.deleted()).any(|&(_, key)| u64::try_from(key).is_ok_and(|id| ships.binary_search(&id).is_ok()))
        })
    }

    pub fn ship(&self, at: &Hour<'_>, holders: &Holders, designs: &mut Designs, id: u64) -> Ship {
        let (ships, models) = (at.input(self.first), at.input(self.first + 1));
        let Some(row) = found(&ships, id) else {
            let why = missing(&ships, TableId::Ships);
            return Ship { name: TextValue::NotRecorded(reason(&why)), art: Cell::Empty, strength: Value::NotRecorded(reason(&why)) };
        };
        let model = found(&models, id);
        let variant = model.and_then(|model| models.number(self.variant, model)).map(|v| v as u64).filter(|&v| v != 0);
        let design = variant.map(|variant| designs.design(at, holders, variant));
        let own = match ships.opaque::<Option<Vec<u8>>>(self.name, row) {
            Some(Ok(Some(bytes))) if !bytes.is_empty() => Some(text(&bytes, NAME_NOT_TEXT)),
            _ => None,
        };
        let name = own.unwrap_or_else(|| match design.as_ref().map(|design| &design.name) {
            Some(TextValue::Known(text) | TextValue::Partial { text, .. }) => TextValue::Partial { text: text.clone(), reason: reason(NAME_NOT_RECORDED), bound: Bound::Partial },
            Some(TextValue::Pending(why)) => TextValue::Pending(why.clone()),
            Some(TextValue::NotRecorded(_) | TextValue::NotApplicable(_)) | None => TextValue::NotRecorded(reason(NAME_NOT_RECORDED)),
        });
        let maximum = match model.map(|model| models.opaque::<Option<ShipCounterInputs>>(self.counter, model)) {
            Some(Some(Ok(Some(counter)))) => Some(ship_maximum(counter.maximum_strength)),
            _ => None,
        };
        let strength = match (ships.number(self.strength, row), maximum) {
            (Some(hull), Some(maximum)) => share(hull, maximum).unwrap_or_else(|| Value::NotRecorded(reason(NO_MAXIMUM))),
            (None, _) => Value::NotRecorded(reason("Ship strength not recorded")),
            (_, None) => Value::NotRecorded(reason(NO_MAXIMUM)),
        };
        let art = design.map_or(Cell::Empty, |design| design.art_cell());
        Ship { name, art, strength }
    }
}
