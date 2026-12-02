use std::sync::Arc;

use dataset::State;
use views::series::{LABELS, OPTIONS, PART};
use views::{Beside, Family, Options, Population, Program, Read, View};
use widget_bars::{Bind, BarsModel};
use widget_core::Format;
use widget_core::model::{RowKey, Table, Valid};

use crate::occupiers::{OCCUPIERS, RESISTANCE, RESISTED};

const READS: &[Read] = &[Read { dataset: &OCCUPIERS, params: &[] }, LABELS];

fn race(options: &Options, state: &State, population: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let table = &state.table;
    let part_col = table.column(PART);
    let mut filtered = Table::new(table.columns().to_vec());
    for row in table.rows() {
        if let Some(col) = part_col
            && row.cells[col].int() != Some(i64::from(RESISTED))
        {
            continue;
        }
        let base = row.key.as_str().split_once(':').map_or(row.key.as_str(), |(base, _)| base);
        let _ = filtered.push(RowKey::from(base), row.cells.clone());
    }
    let bind = Bind {
        ranks: true,
        format: Some(Format::Percent2),
        label: Some(Arc::from(RESISTANCE.label)),
        ..views::common::countries(Bind::race(RESISTANCE.key), options)
    };
    let pop = widget_bars::Population {
        refused: population.refused.clone(),
        unplaced: population.unplaced,
        breakdown: population.breakdown.clone(),
    };
    widget_bars::project_population(&bind, &filtered, &pop, hour).map_err(|e| e.to_string())
}

pub static RACE: View = View {
    kind: "occupation-trend",
    view: "race",
    title: "Occupation trend",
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
    use widget_bars::col;
    use widget_core::model::{Cell, Column, Paint, RowKey, Table};
    use widget_core::{Art, Fixed, Text, TextValue, Value};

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
        assert_eq!((RACE.kind, RACE.view, RACE.title, RACE.group, RACE.label), ("occupation-trend", "race", "Occupation trend", "Occupation", "Race"));
        let Program::Stamped(views::Stamped::Bars(project)) = RACE.program else { panic!("occupation trend race is BarsAt") };

        let held = BTreeMap::from([
            (part_key(0, RESISTED), Held::Value(1_250_000)),
            (part_key(0, COMPLIED), Held::Value(4_000_000)),
            (part_key(1, RESISTED), Held::Value(3_500_000)),
            (part_key(1, COMPLIED), Held::Value(2_000_000)),
            (part_key(2, RESISTED), Held::Missing(Arc::from(UNRECORDED))),
            (part_key(2, COMPLIED), Held::Value(1_000_000)),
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
        assert_eq!(model.spec.0.axis_format, Format::Percent2);
        assert!(model.spec.0.ranks);

        let chosen = RACE.options(vec![("countries".into(), OptionValue::Countries(vec![Arc::from("Q00")]))]).unwrap();
        let one = project(&chosen, &labeled, &pop, &beside, 10).unwrap();
        let one_keys: Vec<&str> = one.rows.rows().iter().map(|r| r.key.as_str()).collect();
        assert_eq!(one_keys, ["Q00#0"], "country selection matches stripped TAG#slot row keys");

        let dark_held = BTreeMap::from([(RECORDED, Held::Dark(Dark::Blind(Arc::from("OccupierTotals not recorded"))))]);
        let dark_state = label_state(&series_state(&OCCUPIERS, &dark_held), &beside);
        assert_eq!(project(&RACE.options(Vec::new()).unwrap(), &dark_state, &Population::default(), &beside, 10).unwrap_err(), "OccupierTotals not recorded");
    }
}
