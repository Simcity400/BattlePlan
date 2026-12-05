use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::art::{EquipmentIcon, equipment, equipment_type};
use dataset::fold::{self, Dataset, Fold, Hour, In, Input, Seed, Stored};
use dataset::rows::reason;
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Shape, Shown, State};
use replay_data::rows::{ProducedValueRow, ProductionTypeTotalRow, TableId};
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Fixed, Format, TextValue, Value};

use crate::organisations::{known_text, spell_token, stirred};
use crate::produced::{REFITS, UNIT_SCALE};

pub const TOKEN: ColumnSpec = ColumnSpec::new("token", CellKind::Text, "The recorded token of the equipment type's name, as decimal text; the part of production.produced's series keys that names the type").label("Type");
pub const UNITS: ColumnSpec = ColumnSpec::new("units", CellKind::Value, "Units of the type delivered since the recording began counting, every country together (sum of ProducedValues.units or units_without_refits), five decimals").label("Units delivered").decimals(5);

const COLUMNS: [ColumnSpec; 4] = [TOKEN, NAME, ART, UNITS];

pub static TYPES: Descriptor = Descriptor {
    name: "production.produced-types",
    version: 1,
    title: "Equipment types produced",
    shape: Shape::Table,
    key: "t#token: one row for every equipment type some country has a non-zero production total of at the hour (ProducedValues units or IC, refits counted)",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[REFITS],
    missing: "The hour is refused, naming the table, while ProducedValues is not complete; a type's units are not recorded with the recorded reason when some country's total of it is not recorded; names come from LexicalTokens and the recording's localisation, the token's own spelling where the localisation has no entry",
};

const FIELDS: [&str; 6] = ["units", "units_reason", "units_without_refits", "units_without_refits_reason", "ic", "ic_reason"];

const VALUES: usize = 0;
const LEXICAL: usize = 1;

const INPUTS: [Input; 2] = [Input { table: TableId::ProducedValues, columns: &FIELDS, keyed: false }, Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true }];

pub static DATASET: Dataset = Dataset {
    descriptor: &TYPES,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |instance, facts| Box::new(ProducedTypes::new(instance.params.get(REFITS.name) == Some("with"), Arc::clone(&facts.names), Arc::clone(&facts.definitions))),
};

const TYPE_NOT_RECORDED: &str = "Equipment type not recorded";
const UNITS_NOT_RECORDED: &str = "Some country's units of this type were not recorded";

pub struct ProducedTypes {
    names: Arc<Names>,
    definitions: Arc<dataset::definitions::Definitions>,
    shown: Shown<u32>,
    units: usize,
    unit_reason: usize,
    all_units: usize,
    ic: usize,
    literal: usize,
    refused: bool,
}

fn columns() -> Vec<Column> {
    COLUMNS
        .iter()
        .map(|spec| match spec.key {
            "units" => Column::new(spec.key, spec.label).format(Format::Integer),
            _ => Column::new(spec.key, spec.label),
        })
        .collect()
}

#[derive(Default)]
struct Delivered {
    units: i128,
    missing: bool,
    produced: bool,
}

impl ProducedTypes {
    fn new(refits: bool, names: Arc<Names>, definitions: Arc<dataset::definitions::Definitions>) -> Self {
        let c = |name| fold::column(TableId::ProducedValues, name);
        let (units, unit_reason) = if refits { (c("units"), c("units_reason")) } else { (c("units_without_refits"), c("units_without_refits_reason")) };
        Self { names, definitions, shown: Shown::new(columns()), units, unit_reason, all_units: c("units"), ic: c("ic"), literal: fold::column(TableId::LexicalTokens, "literal"), refused: true }
    }

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }

    fn name(&self, lexical: &In<'_>, token: u32) -> TextValue {
        if token == ProductionTypeTotalRow::NO_ARCHETYPE {
            return known_text(TYPE_NOT_RECORDED);
        }
        match spell_token(lexical, self.literal, token) {
            Ok(Some(spelled)) => self.names.text(&spelled),
            Ok(None) => TextValue::NotRecorded(reason(&format!("Lexical tokens lack equipment type token {token}"))),
            Err(why) => TextValue::NotRecorded(reason(&why)),
        }
    }

    fn art(&self, lexical: &In<'_>, token: u32, name: &TextValue) -> Cell {
        let short = name.text().map_or("Equipment", |text| text.as_str());
        Cell::Art(match spell_token(lexical, self.literal, token) {
            Ok(Some(archetype)) if token != ProductionTypeTotalRow::NO_ARCHETYPE => equipment_type(&self.definitions, &archetype, None, short),
            Ok(_) => equipment(EquipmentIcon::Unresolved(TYPE_NOT_RECORDED), short),
            Err(why) => equipment(EquipmentIcon::Unresolved(&why), short),
        })
    }

    fn rebuild(&mut self, values: &In<'_>, lexical: &In<'_>) {
        let mut types: BTreeMap<u32, Delivered> = BTreeMap::new();
        for (slot, key) in values.rows() {
            let (country, token) = ((key >> 32) as u32, key as u32);
            if country == ProducedValueRow::CLOCK || token == ProducedValueRow::WHOLE || token == ProducedValueRow::REST {
                continue;
            }
            let entry = types.entry(token).or_default();
            entry.produced |= [self.all_units, self.ic].iter().any(|&column| values.number(column, slot).is_some_and(|v| v != 0));
            match values.number(self.units, slot) {
                Some(units) => entry.units += i128::from(units),
                None => entry.missing |= values.number(self.unit_reason, slot).is_some(),
            }
        }
        self.shown.clear();
        for (token, delivered) in types.into_iter().filter(|(_, delivered)| delivered.produced) {
            let name = self.name(lexical, token);
            let art = self.art(lexical, token, &name);
            let units = match delivered.missing {
                true => Value::NotRecorded(reason(UNITS_NOT_RECORDED)),
                false => delivered.units.checked_mul(i128::from(UNIT_SCALE)).and_then(|raw| Fixed::new(raw, 5).ok()).map_or_else(|| Value::NotRecorded(reason(UNITS_NOT_RECORDED)), Value::known),
            };
            self.shown.set(token, RowKey::new(format!("t#{token}")), vec![Cell::Text(known_text(&token.to_string())), Cell::Text(name), art, Cell::Value(units)]);
        }
    }
}

impl Fold for ProducedTypes {
    fn hour(&mut self, at: &Hour<'_>) {
        let (values, lexical) = (at.input(VALUES), at.input(LEXICAL));
        if !values.complete() {
            let why = values.refusal(TableId::ProducedValues);
            return self.refuse(&why);
        }
        if !(self.refused || at.fresh || stirred(&values) || stirred(&lexical)) {
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        self.rebuild(&values, &lexical);
    }

    fn gap(&mut self, why: &str) {
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn settle(&mut self) -> bool {
        self.shown.settle()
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

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}
