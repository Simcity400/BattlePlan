use std::sync::Arc;

use dataset::rows::reason;
use dataset::{NAME, State};
use views::series::{KEY, Labels};
use views::{Beside, Choices, Family, OptionKind, OptionSpec, Options, Param, Population, Program, Read, Side, Unset, View};
use widget_models::bars::{BarsBuilder, BarsModel, Who};
use widget_data::model::{Cell, Column, Table, Valid};
use widget_data::{Direction, Format, Value};

use crate::faction_strength::{COUNT_PARAM, FACTORIES, FACTION_STRENGTH, MEASURE_PARAM, Measure, RULE_PARAM, TERRITORY_MEASURE_PARAM, measure};
use crate::factions::FACTION_NAMES;

const NO_FACTIONS: &str = "This view reads faction names (wars.faction-names), and it was not read";
const NO_VALUE: &str = "Not recorded for this faction at this hour";
const UNSUMMED: &str = "The factions' figures are too large to add together.";

pub const MEASURE: OptionSpec = OptionSpec {
    name: "measure",
    label: "Measure",
    kind: OptionKind::Choice { choices: &[("factories", "Factories"), ("territory", "Territory")], default: "factories" },
};

pub const COUNT: OptionSpec = OptionSpec {
    name: "count",
    label: "Factory Count",
    kind: OptionKind::Choice { choices: &[("free", "Available"), ("built", "Built")], default: "free" },
};

pub const TERRITORY_MEASURE: OptionSpec = OptionSpec {
    name: "territoryMeasure",
    label: "Territory Measure",
    kind: OptionKind::Choice {
        choices: &[("states", "States"), ("provinces", "Provinces"), ("victoryPoints", "Victory Points"), ("area", "Map Area")],
        default: "states",
    },
};

pub const RULE: OptionSpec = OptionSpec {
    name: "rule",
    label: "Territory Rule",
    kind: OptionKind::Choice { choices: &[("controlled", "Controlled"), ("owned", "Owned")], default: "controlled" },
};

pub static FACTION_CHOICES: Choices = Choices { dataset: &FACTION_NAMES, key: crate::factions::FACTION.key, label: "name", art: None, group: None, choose: "Choose Factions", find: "Find A Faction", every: None, unset: Unset::Every };

pub const FACTIONS: OptionSpec = OptionSpec { name: "factions", label: "Factions", kind: OptionKind::Rows(&FACTION_CHOICES) };

pub const OPTIONS: &[OptionSpec] = &[FACTIONS, MEASURE, COUNT, TERRITORY_MEASURE, RULE];

pub fn chosen_factions(options: &Options) -> Option<std::collections::BTreeSet<u64>> {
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
];

pub fn chosen(options: &Options) -> Measure {
    measure(options.choice(MEASURE.name), options.choice(COUNT.name), options.choice(TERRITORY_MEASURE.name), options.choice(RULE.name))
}

fn faction_labels(beside: &Beside<'_>) -> Labels {
    match beside.of(&FACTION_NAMES) {
        Some(Side::Read(names)) => Labels::read(names),
        Some(Side::Without(why)) => Labels::read(&Arc::new(State::with_missing(Table::new(vec![Column::new(NAME.key, NAME.label)]), why.clone()))),
        None => Labels::read(&Arc::new(State::with_missing(Table::new(vec![Column::new(NAME.key, NAME.label)]), Arc::from(NO_FACTIONS)))),
    }
}

fn race(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let table = &state.table;
    let key_col = table.column(KEY).ok_or("wars.faction-strength holds no series key column").map_err(views::not_recorded)?;
    let val_col = table.column(FACTORIES.key).ok_or("wars.faction-strength holds no value column").map_err(views::not_recorded)?;
    let names = faction_labels(beside);
    let picked = chosen_factions(options);
    let shown = chosen(options);
    let mut b = BarsBuilder::race(hour, shown.label, Format::Integer);
    b.unit(shown.unit).sorted(Direction::Descending).ranked();
    let mut drawn: Vec<Value> = Vec::with_capacity(table.len());
    for row in table.rows() {
        let Some(faction_id) = row.cells[key_col].int().map(|k| k as u64) else { continue };
        if picked.as_ref().is_some_and(|picked| !picked.contains(&faction_id)) {
            continue;
        }
        let (name, _, _) = names.who(faction_id);
        let paint = widget_data::series::faction_paint(faction_id);
        let value = match &row.cells[val_col] {
            Cell::Value(v) => v.clone(),
            _ => Value::NotRecorded(reason(NO_VALUE)),
        };
        drawn.push(value.clone());
        b.row(&faction_id.to_string(), Who::new(name, paint), value);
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
    group: "Diplomacy",
    label: "Race",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Bars(race)),
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use dataset::Registration;
    use dataset::level::{Held, RECORDED};
    use views::series::{label_state, state as series_state};
    use views::Beside;
    use widget_models::bars::col;
    use widget_data::model::Cell;
    use widget_data::{Fixed, TextValue, Value};

    use super::*;
    use crate::faction_tests::{BOUND_TOKEN, EMBER, GREY, ORDINARY, built, campaign, defaults, faction_names_side, tag};

    #[test]
    fn faction_strength_race_ranks_factions_by_available_factories_and_names_them() {
        assert_eq!(RACE.hosted(), Ok(()));
        assert_eq!((RACE.kind, RACE.view, RACE.title, RACE.group, RACE.label), ("faction-strength", "race", "Faction Strength", "Diplomacy", "Race"));
        let Program::Stamped(views::Stamped::Bars(project)) = RACE.program else { panic!("faction strength race is BarsAt") };

        let registration = Registration::Stream(&crate::faction_strength::DATASET);
        let read = dataset_fixtures::series(&campaign(ORDINARY), registration, &defaults(registration));

        let at_hour_with = |h: i32, options: &Options| {
            let mut held = BTreeMap::new();
            if let Some(dark) = read.dark(h) {
                held.insert(RECORDED, Held::Dark(dark.clone()));
            } else {
                for id in [EMBER, GREY] {
                    let v = read.at(h, id);
                    if v != Held::Absent {
                        held.insert(id, v);
                    }
                }
            }
            let sides = [faction_names_side(h)];
            let beside = Beside::new(RACE.beside(), &sides);
            let raw = series_state(&FACTION_STRENGTH, &held);
            let labeled = label_state(&raw, &beside);
            let pop = dataset::rows::population(&labeled);
            project(options, &labeled, &pop, &beside, h)
        };
        let at_hour = |h: i32| at_hour_with(h, &RACE.options(Vec::new()).unwrap());
        let one = RACE.options([(FACTIONS.name.to_owned(), views::OptionValue::Rows(vec![Arc::from(format!("faction#{EMBER}"))]))]).unwrap();
        let picked: Vec<String> = at_hour_with(10, &one).unwrap().rows.rows().iter().map(|r| r.key.as_str().to_owned()).collect();
        assert_eq!(picked, [EMBER.to_string()], "a chosen faction is the only one raced");

        let m10 = at_hour(10).unwrap();
        let keys: Vec<&str> = m10.rows.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(keys, [GREY.to_string(), EMBER.to_string()], "Grey Accord (110) ranks ahead of Ember Pact (60) at hour 10");
        let name_col = m10.rows.column(col::NAME).unwrap();
        let val_col = m10.rows.column(col::VALUE).unwrap();
        assert_eq!(m10.rows.cell(0, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some(format!("Grey Accord {BOUND_TOKEN}").as_str()));
        assert_eq!(m10.rows.cell(0, val_col).value(), Some(&Value::known(Fixed::from(built(4) + built(5)))));
        assert_eq!(m10.rows.cell(1, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Ember Pact"));
        assert_eq!(m10.rows.cell(1, val_col).value(), Some(&Value::known(Fixed::from(built(0) + built(1) + built(2)))));
        assert!(m10.spec.0.ranks);
        let paint_col = m10.rows.column(col::PAINT).unwrap();
        assert_eq!([0, 1].map(|row| m10.rows.cell(row, paint_col).paint()), [GREY, EMBER].map(|id| Some(widget_data::series::faction_paint(id))), "a faction draws in its one colour, the one the timeline and air superiority give it");

        let m85 = at_hour(85).unwrap();
        let ember_row = m85.rows.position(&widget_data::model::RowKey::from(EMBER.to_string().as_str())).unwrap();
        let grey_row = m85.rows.position(&widget_data::model::RowKey::from(GREY.to_string().as_str())).unwrap();
        assert_eq!(ember_row, 0, "known faction ranks before missing faction");
        assert!(matches!(m85.rows.cell(grey_row, val_col), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains(&tag(5))));

        assert!(at_hour(101).unwrap_err().to_string().ends_with("at this hour"), "blind hour refuses with the table's reason");
        let total = m10.spec.0.total.as_ref().expect("the foot gives the factions' total");
        assert_eq!((total.value.measured(), total.unit.as_deref()), (Some(Fixed::from(built(0) + built(1) + built(2) + built(4) + built(5))), Some("Available Factories")), "the total in the measure's own words, not the dropdown's");
    }
}
