use views::series::{self, Labels, Lines, Look};
use views::{Beside, Family, Gain, Options, Program, Read, Side, Slice, Stepping, View};
use widget_core::Format;
use widget_core::model::Valid;
use widget_time_chart::TimeChartModel;

use crate::faction_strength::{ABSENT, FACTION_STRENGTH};
use crate::factions::{FACTIONS, labels};

pub const LOOK: Look = Look { measure: "Available factories", format: Format::Integer, decimals: 0, step: true, absent: ABSENT };

fn lines(options: &Options, beside: &Beside<'_>) -> Lines {
    let mut lines = Lines::of(options, beside);
    if let Some(Side::Read(members)) = beside.of(&FACTIONS) {
        lines.labels = Labels::read(&labels(members));
    }
    lines
}

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    series::chart(&LOOK, &lines(options, beside), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&LOOK, &lines(options, beside), slice, model, gains, hour)
}

pub static LINES: View = View {
    kind: "faction-strength",
    view: "lines",
    title: "Faction strength",
    group: "Diplomacy",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Read { dataset: &FACTION_STRENGTH, params: &[] }, Read { dataset: &FACTIONS, params: &[] }],
    options: &[],
    choose: None,
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};
