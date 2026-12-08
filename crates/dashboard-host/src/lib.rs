pub mod hosted;

use dashboard_engine::core::SourceId;
use dashboard_engine::hosted::Hosted;
use dashboard_engine::page::Placement;
use views::{Program, Stamped};
use widget_breakdown::Breakdown;
use widget_card::Card;
use widget_flow::Flow;
use widget_heat::{HeatLanes, HeatMatrix};
use widget_meter::Meters;
use widget_table::TableFamily;
use widget_time_chart::{ChartState, TimeChart, Zoom};
use widget_timeline::Timeline;

use crate::hosted::{At as PerHour, BuiltProgram, Logs, Stamped as StampedProj, Steps, Widget};

pub fn install() {
    dashboard_engine::hosted::register_host(host);
}

pub fn host(placement: Placement, source: SourceId) -> Box<dyn Hosted> {
    match placement.view.program {
        Program::Bars(_) | Program::BarsAt(_) => Widget::boxed(BuiltProgram::of(placement.view, &placement.options), placement, source),
        Program::Table(program) => Widget::boxed(PerHour::<TableFamily>(program), placement, source),
        Program::Meter(program) => Widget::boxed(PerHour::<Meters>(program), placement, source),
        Program::Breakdown(program) => Widget::boxed(PerHour::<Breakdown>(program), placement, source),
        Program::Card(program) => Widget::boxed(PerHour::<Card>(program), placement, source),
        Program::Flow(program) => Widget::boxed(PerHour::<Flow>(program), placement, source),
        Program::HeatMatrix(program) => Widget::boxed(PerHour::<HeatMatrix>(program), placement, source),
        Program::TimeChart(program) => Widget::boxed(Steps::<TimeChart> { stepping: program, zoom: chart_zoom, hover: |model, state| state.wanted(model), exact: |state, hour, read| Some(state.read(hour, read)) }, placement, source),
        Program::Timeline(program) => Widget::boxed(Steps::<Timeline>::new(program), placement, source),
        Program::HistoryTable(program) => Widget::boxed(Steps::<TableFamily>::new(program), placement, source),
        Program::HeatLanes(program) => Widget::boxed(Steps::<HeatLanes>::new(program), placement, source),
        Program::Log(program) => Widget::boxed(Logs::new(program), placement, source),
        Program::Stamped(Stamped::Bars(_)) => Widget::boxed(BuiltProgram::of(placement.view, &placement.options), placement, source),
        Program::Stamped(Stamped::Table(program)) => Widget::boxed(StampedProj::<TableFamily>(program), placement, source),
        Program::Stamped(Stamped::Meter(program)) => Widget::boxed(StampedProj::<Meters>(program), placement, source),
        Program::Stamped(Stamped::Breakdown(program)) => Widget::boxed(StampedProj::<Breakdown>(program), placement, source),
        Program::Stamped(Stamped::Card(program)) => Widget::boxed(StampedProj::<Card>(program), placement, source),
        Program::Stamped(Stamped::Flow(program)) => Widget::boxed(StampedProj::<Flow>(program), placement, source),
        Program::Stamped(Stamped::HeatMatrix(program)) => Widget::boxed(StampedProj::<HeatMatrix>(program), placement, source),
        Program::Stamped(Stamped::Log(program)) => Widget::boxed(Logs::stamped(program), placement, source),
    }
}

fn chart_zoom(state: &ChartState) -> Option<(i32, i32)> {
    match state.zoom {
        Some(Zoom::Window(a, z)) => Some((a, z)),
        Some(Zoom::Whole) | None => None,
    }
}

#[cfg(test)]
mod machine_tests;
#[cfg(test)]
mod review2_tests;
#[cfg(test)]
mod review3_tests;
#[cfg(test)]
mod review_tests;
#[cfg(test)]
mod stream_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod windows_tests;
