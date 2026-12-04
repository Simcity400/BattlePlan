use std::sync::Arc;

use dataset::State;
use views::series::{self, HOLDERS, LABELS, Lines, Look, OPTIONS};
use views::{Beside, Family, Gain, Options, Population, Program, Read, Slice, Stepping, View};
use widget_bars::{BarsModel, Bind, col};
use widget_core::model::{Cell, Valid};
use widget_core::{Format, Text, TextValue};
use widget_time_chart::TimeChartModel;

use crate::produced::{ABSENT, IC, PRODUCED};

pub const DETAIL: &str = "production:produced";
pub const LOOK: Look = Look { measure: "Factory IC", format: Format::Decimal1, decimals: IC.decimals, step: true, absent: ABSENT };

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(&LOOK, &Lines::of(options, beside), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&LOOK, &Lines::of(options, beside), slice, model, gains, hour)
}

fn race_bars(options: &Options, state: &State, population: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, String> {
    let bind = Bind { ranks: true, unit: Some(Arc::from("IC")), ..views::common::countries(Bind::race(IC.key), options) };
    let Population { refused, unplaced, breakdown } = population.clone();
    let mut model = widget_bars::project_population(&bind, &state.table, &widget_bars::Population { refused, unplaced, breakdown }, hour)
        .map_err(|e| e.to_string())?
        .into_model();
    if let (Some(action), Ok(detail)) = (model.rows.column(col::ACTION), Text::new(DETAIL)) {
        for row in 0..model.rows.len() {
            model.rows.set(row, action, Cell::Text(TextValue::Known(detail.clone())));
        }
    }
    Valid::new(model).map_err(|e| e.to_string())
}

pub static LINES: View = View {
    kind: "equipment-produced",
    view: "lines",
    title: "Equipment produced",
    group: "Economy",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &PRODUCED, params: &[] }, HOLDERS],
    options: OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};

pub static RACE: View = View {
    kind: "equipment-produced",
    view: "race",
    title: "Equipment produced",
    group: "Economy",
    label: "Race",
    family: Family::Bars,
    reads: &[Read { dataset: &PRODUCED, params: &[] }, LABELS],
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Bars(race_bars)),
};
