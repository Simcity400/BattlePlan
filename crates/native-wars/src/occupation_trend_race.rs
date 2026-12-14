use std::collections::HashMap;
use std::sync::Arc;

use dataset::State;
use dataset::rows::reason;
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::series::{LABELS, PART};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, View};
use widget_models::bars::{Bind, BarsModel};
use widget_data::model::{Cell, Column, RowKey, Table, Valid};
use widget_data::{Format, Value};

use crate::occupation_trend::MEASURE;
use crate::occupiers::{ABSENT, COMPLIED, HELD, OCCUPIERS, RESISTANCE, RESISTED, STATES};

const READS: &[Read] = &[Read { dataset: &OCCUPIERS, params: &[] }, LABELS];

pub const RANK: OptionSpec = OptionSpec { name: "rank", label: "Rank Both Measures By", kind: OptionKind::Choice { choices: &[("resistance", "Resistance"), ("compliance", "Compliance")], default: "resistance" } };
pub const DIGITS: OptionSpec = OptionSpec { name: "digits", label: "Decimals In Chart Labels", kind: OptionKind::decimals(1) };
const OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, MEASURE, RANK, DIGITS];
const OTHER: &str = "other";
const HELD_STATES: &str = "held";

pub fn format(options: &Options) -> Format {
    Format::RecordedPercent(options.count(DIGITS.name).and_then(|digits| u8::try_from(digits).ok()).unwrap_or(widget_data::format::DEFAULT_PERCENT_DECIMALS))
}

pub fn measures(options: &Options) -> (u32, Option<u32>) {
    let ranked = if options.choice(RANK.name) == "compliance" { (COMPLIED, RESISTED) } else { (RESISTED, COMPLIED) };
    match options.choice(MEASURE.name) {
        "compliance" => (COMPLIED, None),
        "both" => (ranked.0, Some(ranked.1)),
        _ => (RESISTED, None),
    }
}

fn label(part: u32) -> &'static str {
    if part == COMPLIED { crate::occupation_trend::AVERAGE_COMPLIANCE } else { crate::occupation_trend::AVERAGE_RESISTANCE }
}

fn base(key: &RowKey) -> &str {
    key.as_str().split_once(':').map_or(key.as_str(), |(base, _)| base)
}

fn race(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let (first, second) = measures(options);
    let table = &state.table;
    let value = table.column(RESISTANCE.key).ok_or_else(|| format!("the dataset holds no column {:?}", RESISTANCE.key)).map_err(views::not_recorded)?;
    let part_of = |at: usize| table.column(PART).map_or(Some(i64::from(RESISTED)), |col| table.rows()[at].cells[col].int());
    let mut columns = table.columns().to_vec();
    columns[value].label = Arc::from(label(first));
    columns.extend(second.map(|part| Column::new(OTHER, label(part))));
    columns.push(Column::new(HELD_STATES, STATES.label).format(Format::Integer));
    let of_part = |part: u32| -> HashMap<&str, &Cell> { (0..table.len()).filter(|&at| part_of(at) == Some(i64::from(part))).map(|at| (base(&table.rows()[at].key), &table.rows()[at].cells[value])).collect() };
    let others: HashMap<&str, &Cell> = second.map_or_else(HashMap::new, of_part);
    let held = of_part(HELD);
    let mut filtered = Table::new(columns);
    for (at, row) in table.rows().iter().enumerate() {
        if part_of(at) != Some(i64::from(first)) {
            continue;
        }
        let mut cells = row.cells.to_vec();
        if second.is_some() {
            cells.push(others.get(base(&row.key)).map_or_else(|| Cell::Value(Value::NotRecorded(reason(ABSENT))), |&cell| cell.clone()));
        }
        cells.push(held.get(base(&row.key)).map_or(Cell::Empty, |&cell| cell.clone()));
        let _ = filtered.push(RowKey::from(base(&row.key)), cells);
    }
    let measure = if second.is_some() { Bind::stacked_pair(RESISTANCE.key, OTHER) } else { Bind::race(RESISTANCE.key) };
    let bind = Bind {
        ranks: true,
        format: Some(format(options)),
        label: Some(Arc::from(label(first))),
        facts: vec![Arc::from(HELD_STATES)],
        ..views::common::countries(measure, options)
    };
    let pop = widget_models::bars::Population {
        refused: population.refused.clone(),
        unplaced: population.unplaced,
        breakdown: population.breakdown.clone(),
    };
    widget_models::bars::project_population(&views::common::followed(bind, options, beside), &filtered, &pop, hour).map_err(views::not_built)
}

pub static RACE: View = View {
    kind: "occupation-trend",
    view: "race",
    title: "Occupation Trend",
    group: "Occupation",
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
    use std::sync::Arc;

    use dataset::level::{Held, RECORDED};
    use dataset::stream::Dark;
    use views::series::{label_state, part_key, state as series_state};
    use views::{Beside, OptionValue, Side};
    use widget_models::bars::col;
    use widget_data::model::{Cell, Column, Paint, RowKey, Table};
    use widget_data::{Art, Fixed, Text, TextValue, Value};

    use super::*;
    use crate::occupiers::{COMPLIED, UNRECORDED};

    fn countries_state() -> Arc<State> {
        let mut table = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
        let known = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
        table.push(RowKey::from("Q00#0"), vec![known("Varnland"), Cell::Paint(Paint::Series(0)), Cell::Art(Art::new("flag-chain/1/Q00", "Q00")), known("Q00")]).unwrap();
        table.push(RowKey::from("Q01#1"), vec![known("Ostmark"), Cell::Paint(Paint::Series(1)), Cell::Art(Art::new("flag-chain/1/Q01", "Q01")), known("Q01")]).unwrap();
        table.push(RowKey::from("Q02#2"), vec![known("Keldor"), Cell::Paint(Paint::Series(2)), Cell::Art(Art::new("flag-chain/1/Q02", "Q02")), known("Q02")]).unwrap();
        Arc::new(State::new(table))
    }

    #[test]
    fn occupation_trend_race_ranks_occupiers_by_average_resistance_and_keeps_missing_named() {
        assert_eq!(RACE.hosted(), Ok(()));
        assert_eq!((RACE.kind, RACE.view, RACE.title, RACE.group, RACE.label), ("occupation-trend", "race", "Occupation Trend", "Occupation", "Race"));
        let Program::Stamped(views::Stamped::Bars(project)) = RACE.program else { panic!("occupation trend race is BarsAt") };

        let held = BTreeMap::from([
            (part_key(0, RESISTED), Held::Value(1_250_000)),
            (part_key(0, COMPLIED), Held::Value(4_000_000)),
            (part_key(1, RESISTED), Held::Value(3_500_000)),
            (part_key(1, COMPLIED), Held::Value(2_000_000)),
            (part_key(2, RESISTED), Held::Missing(Arc::from(UNRECORDED))),
            (part_key(2, COMPLIED), Held::Value(1_000_000)),
            (part_key(1, HELD), Held::Value(4)),
            (part_key(2, HELD), Held::Missing(Arc::from(crate::occupiers::STATES_UNRECORDED))),
        ]);
        let sides = [Side::Read(countries_state())];
        let beside = Beside::new(RACE.beside(), &sides);
        let raw = series_state(&OCCUPIERS, &held);
        let labeled = label_state(&raw, &beside);
        let pop = dataset::rows::population(&labeled);

        let model = project(&RACE.options(Vec::new()).unwrap(), &labeled, &pop, &beside, 10).unwrap();
        let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(keys, ["Q01#1", "Q00#0", "Q02#2"], "only resistance part enters the race, sorted descending with missing last");
        let val_col = model.rows.column(col::VALUE).unwrap();
        let name_col = model.rows.column(col::NAME).unwrap();
        assert_eq!(model.rows.cell(0, name_col).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Ostmark"));
        assert_eq!(model.rows.cell(0, val_col).value(), Some(&Value::known(Fixed::new(3_500_000, 5).unwrap())));
        assert!(matches!(model.rows.cell(2, val_col), Cell::Value(Value::NotRecorded(why)) if why.as_str() == UNRECORDED));
        assert_eq!(model.spec.0.axis_format, Format::RecordedPercent(1));
        assert!(model.spec.0.ranks);
        let states = model.rows.columns().iter().position(|c| c.key.starts_with(col::FACT) && &*c.label == "States").expect("the number of states is a hover fact");
        assert_eq!(model.rows.cell(0, states).value(), Some(&Value::known(Fixed::from(4))), "a bar's hover gives the number of states behind its average");
        assert!(matches!(model.rows.cell(2, states), Cell::Value(Value::NotRecorded(_))), "a count not recorded is a dash");
        assert_eq!(model.rows.cell(1, states), &Cell::Empty, "a count the hour does not hold is no line");

        let chosen = RACE.options(vec![("countries".into(), OptionValue::Countries(vec![Arc::from("Q00")]))]).unwrap();
        let one = project(&chosen, &labeled, &pop, &beside, 10).unwrap();
        let one_keys: Vec<&str> = one.rows.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(one_keys, ["Q00#0"], "country selection matches stripped TAG#slot row keys");

        let dark_held = BTreeMap::from([(RECORDED, Held::Dark(Dark::Blind(Arc::from("OccupierTotals not recorded"))))]);
        let dark_state = label_state(&series_state(&OCCUPIERS, &dark_held), &beside);
        assert_eq!(project(&RACE.options(Vec::new()).unwrap(), &dark_state, &Population::default(), &beside, 10).unwrap_err(), views::not_recorded("OccupierTotals not recorded"));
    }

    #[test]
    fn occupation_trend_race_shows_compliance_or_both_measures_ranked_by_the_chosen_one_at_the_chosen_decimals() {
        let Program::Stamped(views::Stamped::Bars(project)) = RACE.program else { panic!("occupation trend race is BarsAt") };
        let held = BTreeMap::from([
            (part_key(0, RESISTED), Held::Value(1_250_000)),
            (part_key(0, COMPLIED), Held::Value(4_000_000)),
            (part_key(1, RESISTED), Held::Value(3_500_000)),
            (part_key(1, COMPLIED), Held::Value(2_000_000)),
        ]);
        let sides = [Side::Read(countries_state())];
        let beside = Beside::new(RACE.beside(), &sides);
        let labeled = label_state(&series_state(&OCCUPIERS, &held), &beside);
        let pop = dataset::rows::population(&labeled);
        let options = |given: &[(&str, OptionValue)]| RACE.options(given.iter().map(|(name, value)| ((*name).to_owned(), value.clone()))).unwrap();
        let choice = |value: &str| OptionValue::Choice(Arc::from(value));
        let defaults = options(&[]);
        assert_eq!((defaults.choice("measure"), defaults.choice("rank"), defaults.count("digits")), ("resistance", "resistance", Some(1)), "resistance is the default measure and rank, and an average over states shows one decimal (ADR 1397)");
        let keys = |model: &BarsModel| model.rows.rows().iter().map(|r| r.key.as_str().to_owned()).collect::<Vec<_>>();
        let complied = project(&options(&[("measure", choice("compliance"))]), &labeled, &pop, &beside, 10).unwrap();
        assert_eq!(keys(&complied), ["Q00#0", "Q01#1"], "compliance ranks the occupiers by their average compliance");
        let val_col = complied.rows.column(col::VALUE).unwrap();
        assert_eq!(complied.rows.cell(0, val_col).value(), Some(&Value::known(Fixed::new(4_000_000, 5).unwrap())));
        let both = project(&options(&[("measure", choice("both"))]), &labeled, &pop, &beside, 10).unwrap();
        assert_eq!(keys(&both), ["Q01#1", "Q00#0"], "both measures, ranked by resistance by default");
        let by_compliance = project(&options(&[("measure", choice("both")), ("rank", choice("compliance"))]), &labeled, &pop, &beside, 10).unwrap();
        assert_eq!(keys(&by_compliance), ["Q00#0", "Q01#1"], "or by compliance when chosen");
        let digits = project(&options(&[("digits", OptionValue::Count(Some(0)))]), &labeled, &pop, &beside, 10).unwrap();
        assert_eq!(digits.spec.0.axis_format, super::format(&options(&[("digits", OptionValue::Count(Some(0)))])), "the chosen decimals format the labels");
        assert_ne!(digits.spec.0.axis_format, both.spec.0.axis_format);
    }
}
