use std::collections::HashMap;

pub use game_base::modifiers::{self as flags, Tone};
use game_base::modifiers::{Shown, listed, shown};
use replay_data::rows::TableId;
use widget_core::model::Cell;
use widget_core::{Fixed, TextValue, Value};

use crate::definitions::{Lexicon, ModifierAmount, ModifierBlock};
use crate::fold::{self, In, Input};
use crate::Arg;
use crate::rows::reason;
use crate::{CellKind, ColumnSpec, Names};

pub const DEFINITION_FIELDS: [&str; 7] = ["token", "name_key", "postfix_key", "argument", "flags", "precision", "feature_selector"];
pub const DEFINITIONS: Input = Input { table: TableId::ModifierDefinitions, columns: &DEFINITION_FIELDS, keyed: true };
pub const FEATURES: Input = Input { table: TableId::SimulationFeatures, columns: &["dlc_mask"], keyed: false };

pub const LIST_PRECISION: i32 = 2;

pub const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "What the line gives: the modifier's name from its recorded definition and the recording's localisation, or the game's whole line where the game writes the value into it").label("Modifier");
pub const VALUE: ColumnSpec = ColumnSpec::new("value", CellKind::Value, "The value as authored: a fixed5 amount for a modifier, a stat adjuster or an experience factor, a whole number for a skill bonus").label("Value");
pub const TEXT: ColumnSpec = ColumnSpec::new("text", CellKind::Text, "The value as the game's tooltip writes it, by the recorded definition's flags, precision and postfix; not applicable where the game writes the value into the line's name").label("Shown");
pub const TONE: ColumnSpec = ColumnSpec::new("tone", CellKind::Text, "good, bad or neutral, as the game colours the value");

const UNREAD_TEXT: &str = "The game writes this value into the line's name";

#[derive(Clone, Debug, PartialEq, Eq)]
struct Definition {
    index: u32,
    name_key: String,
    postfix_key: String,
    argument: String,
    flags: u32,
    precision: i32,
    feature_selector: u32,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub order: u32,
    pub name: TextValue,
    pub value: Value,
    pub text: TextValue,
    pub tone: &'static str,
}

impl Line {
    pub fn cells(&self) -> [Cell; 4] {
        [Cell::Text(trimmed(self.name.clone())), Cell::Value(self.value.clone()), Cell::Text(trimmed(self.text.clone())), Cell::Text(known(self.tone))]
    }

    pub fn written(order: u32, name: TextValue, value: Value, tone: Tone) -> Line {
        Line { order, name, value, text: TextValue::NotApplicable(reason(UNREAD_TEXT)), tone: tone_text(tone) }
    }
}

pub fn trimmed(text: TextValue) -> TextValue {
    match text {
        TextValue::Known(known) => TextValue::from_option(Some(known.as_str().trim()), reason("The recording's localisation gives only blank text")),
        TextValue::Partial { text, reason: why, bound } => match widget_core::Text::new(text.as_str().trim()) {
            Ok(text) => TextValue::Partial { text, reason: why, bound },
            Err(_) => TextValue::NotRecorded(why),
        },
        other => other,
    }
}

pub fn known(text: &str) -> TextValue {
    TextValue::from_option(Some(text), reason("The recording gives no text"))
}

pub fn tone_text(tone: Tone) -> &'static str {
    match tone {
        Tone::Good => "good",
        Tone::Bad => "bad",
        Tone::Neutral => "neutral",
    }
}

pub fn fixed5(raw: i64) -> Value {
    Fixed::from_i64(raw, 5).map_or_else(|_| Value::NotRecorded(reason("The value does not fit a number")), Value::known)
}

pub struct Fields {
    definition: [usize; 7],
    features: usize,
}

impl Default for Fields {
    fn default() -> Self {
        Fields {
            definition: DEFINITION_FIELDS.map(|field| fold::column(TableId::ModifierDefinitions, field)),
            features: fold::column(TableId::SimulationFeatures, "dlc_mask"),
        }
    }
}

#[derive(Default)]
pub struct ModifierBook {
    fields: Fields,
    lexicon: Lexicon,
    by_token: HashMap<u32, Definition>,
    by_index: HashMap<u32, Definition>,
    features: Option<u32>,
    refused: Option<String>,
    read: bool,
}

impl ModifierBook {
    pub fn hour(&mut self, definitions: &In<'_>, tokens: &In<'_>, features: &In<'_>) -> bool {
        self.lexicon.hour(tokens);
        let stale = !self.read || !definitions.quiet() || definitions.moved || !tokens.quiet() || tokens.moved || !features.quiet() || features.moved;
        if !stale {
            return false;
        }
        self.read = true;
        self.by_token.clear();
        self.by_index.clear();
        self.features = None;
        self.refused = None;
        if !definitions.complete() {
            self.refused = Some(format!("The game's modifier definitions are not known at this hour: {}", definitions.refusal(TableId::ModifierDefinitions)));
            return true;
        }
        if features.complete() {
            let rows = features.rows();
            if let [(slot, _)] = rows.as_slice() {
                self.features = features.number(self.fields.features, *slot).and_then(|mask| u32::try_from(mask).ok());
            }
        }
        let text = |column: usize, slot: u32| {
            let bytes = definitions.text(self.fields.definition[column], slot).unwrap_or_default();
            String::from_utf8_lossy(bytes.split(|byte| *byte == 0).next().unwrap_or_default()).into_owned()
        };
        let number = |column: usize, slot: u32| definitions.number(self.fields.definition[column], slot).unwrap_or(0);
        for (slot, key) in definitions.rows() {
            let definition = Definition {
                index: key as u32,
                name_key: text(1, slot),
                postfix_key: text(2, slot),
                argument: text(3, slot),
                flags: number(4, slot) as u32,
                precision: number(5, slot) as i32,
                feature_selector: number(6, slot) as u32,
            };
            self.by_token.insert(number(0, slot) as u32, definition.clone());
            self.by_index.insert(definition.index, definition);
        }
        true
    }

    pub fn forget(&mut self) {
        self.read = false;
        self.lexicon.forget();
    }

    pub fn refusal(&self) -> Option<&str> {
        self.refused.as_deref()
    }

    pub fn block(&mut self, names: &Names, tokens: &In<'_>, block: &ModifierBlock) -> Vec<Line> {
        let mut lines: Vec<Line> = block.values.iter().filter_map(|amount| self.named(names, tokens, amount)).collect();
        lines.sort_by_key(|line| line.order);
        lines.extend(block.tooltips.iter().filter(|key| !key.is_empty()).map(|key| Line {
            order: 0,
            name: names.text(key),
            value: Value::NotApplicable(reason("A tooltip line carries no value")),
            text: TextValue::NotApplicable(reason("A tooltip line carries no value")),
            tone: tone_text(Tone::Neutral),
        }));
        for (order, line) in (0_u32..).zip(&mut lines) {
            line.order = order;
        }
        lines
    }

    pub fn cached(&self, names: &Names, definition: u32, value: i64) -> Option<Line> {
        match self.by_index.get(&definition) {
            Some(found) => self.line(names, found, value),
            None => Some(unknown(&format!("The game's modifier definition {definition} is not recorded"), value)),
        }
    }

    fn named(&mut self, names: &Names, tokens: &In<'_>, amount: &ModifierAmount) -> Option<Line> {
        let token = match self.lexicon.token_of(tokens, amount.name.as_bytes()) {
            Ok(token) => token,
            Err(why) => return Some(unknown(&why, amount.value)),
        };
        match token.and_then(|token| self.by_token.get(&token)) {
            Some(found) => self.line(names, found, amount.value),
            None => Some(unknown(&format!("The modifier {} has no recorded definition", amount.name), amount.value)),
        }
    }

    fn line(&self, names: &Names, definition: &Definition, raw: i64) -> Option<Line> {
        if definition.feature_selector != 0 {
            match self.features {
                Some(mask) if mask & definition.feature_selector == 0 => return None,
                Some(_) => {}
                None => return Some(unknown("Which game features were enabled is not recorded, so whether the game lists this modifier is not known", raw)),
            }
        }
        let value = listed(definition.flags, raw)?;
        let name = if definition.argument.is_empty() {
            names.text(&definition.name_key)
        } else {
            names.text_with(&definition.name_key, &[("ARG", Arg::Text(&definition.argument))])
        };
        let (number, tone) = match shown(definition.flags, definition.precision, LIST_PRECISION, value, false, false) {
            Shown::Number { text, tone } => (Ok(text), tone),
            Shown::YesNo { yes, tone } => (names.get(if yes { "YES" } else { "NO" }).and_then(|text| text.ok_or_else(|| "The recording's localisation has no yes or no".to_owned())), tone),
        };
        let postfix = (!definition.postfix_key.is_empty()).then(|| names.get(&definition.postfix_key));
        let text = match (number, postfix) {
            (Ok(number), None) => known(&number),
            (Ok(number), Some(Ok(Some(postfix)))) => known(&format!("{number} {postfix}")),
            (Ok(number), Some(Ok(None))) => known(&format!("{number} {}", definition.postfix_key)),
            (Err(why), _) | (_, Some(Err(why))) => TextValue::NotRecorded(reason(&why)),
        };
        Some(Line { order: definition.index, name, value: fixed5(value), text, tone: tone_text(tone) })
    }
}

fn unknown(why: &str, value: i64) -> Line {
    Line { order: u32::MAX, name: TextValue::NotRecorded(reason(why)), value: fixed5(value), text: TextValue::NotRecorded(reason(why)), tone: tone_text(Tone::Neutral) }
}

