use views::series::{self, Labels, Lines, Look};
use views::{Beside, Family, Gain, Options, Program, Side, Slice, Stepping, View};
use widget_data::Format;
use widget_data::model::Valid;
use widget_models::time_chart::TimeChartModel;

use crate::faction_strength::ABSENT;
use crate::faction_strength_race::{OPTIONS, READS, chosen};
use crate::factions::FACTION_NAMES;

pub const LOOK: Look = Look { measure: "Available Factories", format: Format::Integer, decimals: 0, step: true, absent: ABSENT };

fn look(options: &Options) -> Look {
    Look { measure: chosen(options).label, ..LOOK }
}

fn lines(options: &Options, beside: &Beside<'_>) -> Lines {
    let mut lines = Lines::of(options, beside).choosing(options.rows(crate::faction_strength_race::FACTIONS.name)).painted_by(widget_data::series::faction_paint);
    if let Some(Side::Read(names)) = beside.of(&FACTION_NAMES) {
        lines.labels = Labels::read(names);
    }
    lines
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    series::chart(&look(options), &lines(options, beside), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), views::Blocked> {
    series::step(&look(options), &lines(options, beside), slice, model, gains, hour)
}

pub static LINES: View = View {
    kind: "faction-strength",
    view: "lines",
    title: "Faction Strength",
    group: "Diplomacy",
    label: "Lines",
    family: Family::TimeChart,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};
