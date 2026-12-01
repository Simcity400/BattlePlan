use views::history::{self, Look};
use views::{Beside, Family, Gain, Options, Program, Read, Slice, Stepping, View};
use widget_core::model::Valid;
use widget_timeline::TimelineModel;

use crate::subjects::{SUBJECTS, subject};

pub const LOOK: Look = Look { lane: |lane| format!("#{lane}"), label: |key| format!("#{}", subject(key)) };

fn project(_: &Options, slice: &Slice, _: &Beside<'_>, hour: i32) -> Result<Valid<TimelineModel>, String> {
    history::timeline(&LOOK, slice, hour)
}

fn step(_: &Options, _: &Slice, _: &Beside<'_>, model: &mut Valid<TimelineModel>, gains: &[(i32, Gain)], hour: i32) -> Result<(), String> {
    history::step(&LOOK, model, gains, hour)
}

pub static DEFAULT: View = View {
    kind: "subjects",
    view: "default",
    title: "Subjects",
    group: "Diplomacy",
    label: "Timeline",
    family: Family::Timeline,
    reads: &[Read { dataset: &SUBJECTS, params: &[] }],
    options: &[],
    choose: None,
    program: Program::Timeline(Stepping { project, step, trailing: |_| None }),
};
