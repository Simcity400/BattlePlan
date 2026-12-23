use std::sync::Arc;

use dataset::rows::reason;
use dataset::{NAME, State};
use views::series::{KEY, Labels};
use views::{Beside, Choices, Family, OptionKind, OptionSpec, Options, Param, Population, Program, Read, Side, Unset, View};
use widget_models::bars::{AxisChoice, BarsBuilder, BarsModel, Who};
use widget_data::model::{Cell, Column, Table, Valid};
use widget_data::{Direction, Format, Value};

use crate::faction_strength::{COUNT_PARAM, FACTORIES, FACTION_STRENGTH, MEASURE_PARAM, Measure, RULE_PARAM, TERRITORY_MEASURE_PARAM, measure};
use crate::factions::FACTION_NAMES;

const NO_FACTIONS: &str = "This view reads faction names (wars.faction-names), and it was not read";
const NO_VALUE: &str = "Not recorded for this faction at this hour";
const UNSUMMED: &str = "The factions' figures are too large to add together.";

pub const MEASURE: OptionSpec = OptionSpec {
    name: "measure",
    label: views::MEASURE,
    kind: OptionKind::Measure { choices: &[("factories", "Factories"), ("territory", "Territory")], default: "factories" },
};

pub const COUNT: OptionSpec = OptionSpec {
    name: "count",
    label: "Factory Count",
    kind: OptionKind::Choice { choices: &[("free", "Available"), ("built", "Built")], default: "free" }.shown_when(views::When::equal(MEASURE.name, "factories")),
};

pub(crate) const TERRITORY_MEASURE: OptionSpec = OptionSpec {
    name: "territoryMeasure",
    label: "Territory Measure",
    kind: OptionKind::Choice {
        choices: &[("states", "States"), ("provinces", "Provinces"), ("victoryPoints", "Victory Points"), ("area", "Map Area")],
        default: "states",
    }.shown_when(views::When::equal(MEASURE.name, "territory")),
};

pub const RULE: OptionSpec = OptionSpec {
    name: "rule",
    label: "Territory Rule",
    kind: OptionKind::Choice { choices: &[("controlled", "Controlled"), ("owned", "Owned")], default: "controlled" }.shown_when(views::When::equal(MEASURE.name, "territory")),
};

pub(crate) static FACTION_CHOICES: Choices = Choices { dataset: &FACTION_NAMES, key: crate::factions::FACTION.key, label: "name", art: None, group: None, choose: "Choose Factions", find: "Find A Faction", every: None, unset: Unset::Every };

pub const FACTIONS: OptionSpec = OptionSpec { name: "factions", label: "Factions", kind: OptionKind::Rows(&FACTION_CHOICES) };

pub const OPTIONS: &[OptionSpec] = &[FACTIONS, MEASURE, COUNT, TERRITORY_MEASURE, RULE, views::chart::HIDDEN];

pub(crate) fn chosen_factions(options: &Options) -> Option<std::collections::BTreeSet<u64>> {
    let keys = options.rows(FACTIONS.name);
    (!keys.is_empty()).then(|| keys.iter().filter_map(|key| key.strip_prefix("faction#").and_then(|id| id.parse().ok())).collect())
}

pub const READS: &[Read] = &[
    Read {
        dataset: &FACTION_STRENGTH,
        params: &[
            (MEASURE_PARAM.name, Param::Option("measure")),
            (COUNT_PARAM.name, Param::Option("count")),
            (TERRITORY_MEASURE_PARAM.name, Param::Option("territoryMeasure")),
            (RULE_PARAM.name, Param::Option("rule")),
        ],
    },
    Read { dataset: &FACTION_NAMES, params: &[] },
    Read { dataset: &crate::factions::FACTIONS, params: &[] },
];

pub fn chosen(options: &Options) -> Measure {
    measure(options.choice(MEASURE.name), options.choice(COUNT.name), options.choice(TERRITORY_MEASURE.name), options.choice(RULE.name))
}

pub(crate) fn faction_labels(beside: &Beside<'_>) -> Labels {
    let names = match beside.of(&FACTION_NAMES) {
        Some(Side::Read(names)) => Labels::read(names),
        Some(Side::Without(why)) => Labels::read(&Arc::new(State::with_missing(Table::new(vec![Column::new(NAME.key, NAME.label)]), why.clone()))),
        None => Labels::read(&Arc::new(State::with_missing(Table::new(vec![Column::new(NAME.key, NAME.label)]), Arc::from(NO_FACTIONS)))),
    };
    match beside.of(&crate::factions::FACTIONS) {
        Some(Side::Read(members)) => Labels::factions(members).or_else(names),
        _ => names,
    }
}

fn race(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    views::recorded(state)?;
    let table = &state.table;
    let key_col = table.column(KEY).ok_or("wars.faction-strength holds no series key column").map_err(views::not_recorded)?;
    let val_col = table.column(FACTORIES.key).ok_or("wars.faction-strength holds no value column").map_err(views::not_recorded)?;
    let names = faction_labels(beside);
    let picked = chosen_factions(options);
    let shown = chosen(options);
    let mut b = BarsBuilder::race(hour, shown.label, Format::Integer);
    b.unit(shown.unit).axis(AxisChoice::Off).sorted(Direction::Descending).ranked().require_names();
    let mut drawn: Vec<Value> = Vec::with_capacity(table.len());
    for row in table.rows() {
        let Some(faction_id) = row.cells[key_col].int().map(|k| k as u64) else { continue };
        if picked.as_ref().is_some_and(|picked| !picked.contains(&faction_id)) {
            continue;
        }
        let (name, _, art) = names.who(faction_id);
        let paint = widget_data::series::faction_paint(faction_id);
        let value = match &row.cells[val_col] {
            Cell::Value(v) => v.clone(),
            _ => Value::NotRecorded(reason(NO_VALUE)),
        };
        drawn.push(value.clone());
        b.row(&faction_id.to_string(), Who { name, paint: Some(paint), art }, value);
    }
    let mut model = b.finish().map_err(views::not_built)?;
    if !drawn.is_empty() {
        let value = Value::sum(drawn.iter()).unwrap_or_else(|_| Value::NotRecorded(reason(UNSUMMED)));
        model.spec.0.total = Some(widget_data::frame::Total { value, format: Format::Integer, unit: Some(Arc::from(shown.label)), out: None });
    }
    Valid::new(model).map_err(views::not_built)
}

pub static RACE: View = View {
    kind: "faction-strength",
    view: "race",
    title: "Faction Strength",
    label: "Race",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Bars(race)),
};
