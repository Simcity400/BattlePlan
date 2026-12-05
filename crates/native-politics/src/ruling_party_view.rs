use views::common::COUNTRY;
use views::series::{self, HOLDERS, Lines, Look, Names, PART_OPTIONS, Parts};
use views::{Beside, Choose, Family, Gain, Options, Program, Read, Slice, Stepping, View};
use widget_core::Format;
use widget_core::model::Valid;
use widget_time_chart::{Form, TimeChartModel};

use crate::parties::{ABSENT, PARTIES};

const LOOK: Look = Look { measure: "Party popularity", format: Format::RecordedPercent, decimals: 5, step: true, absent: ABSENT };

const PARTS: Parts = Parts { names: Names::Labels(&PARTIES), form: Form::Share, area: true, drawn: &[] };

pub const GOVERNMENT_CHANGE: &str = "Government change markers: the recording keeps each government change (GovernmentChanges), which no dataset reads";
pub const ELECTION: &str = "Election markers: the recording keeps each country's last election (Politics.last_election), which no dataset keeps as a history; politics.elections holds the next election";
pub const LEADER_CHANGE: &str = "Leader change markers: the recording keeps each country's leader (CountryAppearance.leader_character), which no dataset reads";
pub const REFUSED: [&str; 3] = [GOVERNMENT_CHANGE, ELECTION, LEADER_CHANGE];

const READS: &[Read] = &[
    Read { dataset: &PARTIES, params: &[] },
    HOLDERS,
    Read { dataset: &PARTIES, params: &[] },
];

fn project(options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    if series::single_country_tag(options).is_some() {
        for refused in REFUSED {
            widget_core::missing::met(refused, None, None);
        }
    }
    series::chart(&LOOK, &Lines::parts(options, beside, &PARTS), slice, hour)
}

fn step(options: &Options, slice: &Slice, beside: &Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    series::step(&LOOK, &Lines::parts(options, beside, &PARTS), slice, model, gains, hour)
}

pub static DEFAULT: View = View {
    kind: "ruling-party",
    view: "default",
    title: "Ruling party",
    group: "Politics",
    label: "Lines",
    family: Family::TimeChart,
    reads: READS,
    options: PART_OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: "Choose a country to see its ruling party and popularity." }),
    program: Program::TimeChart(Stepping { project, step, trailing: |_| None }),
};
