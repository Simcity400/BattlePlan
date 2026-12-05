use dataset::State;
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::{Beside, Family, OptionSpec, Options, Population, Program, Read, View};
use widget_bars::BarsModel;
use widget_core::model::Valid;
use widget_core::{Format, NumberFormat};

use crate::bombing_totals::{ABSENT, BOMBING_TOTALS, DEALT_COL, TAKEN_COL, TOTAL_COL};
use crate::paired_bars::{self, PairedSpec};

const OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES];
const READS: &[Read] = &[Read { dataset: &BOMBING_TOTALS, params: &[] }];

fn project(options: &Options, state: &State, population: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, String> {
    let spec = PairedSpec {
        left_col: TAKEN_COL.key,
        right_col: DEALT_COL.key,
        rank_col: TOTAL_COL.key,
        left_label: TAKEN_COL.label,
        right_label: DEALT_COL.label,
        unit: "Building Levels",
        format: Format::Number(NumberFormat::new(2)),
        stacked: false,
        ratio: false,
        no_row: ABSENT,
    };
    paired_bars::project(&spec, options, state, population, hour)
}

pub static DEFAULT: View = View {
    kind: "bombing-damage",
    view: "default",
    title: "Bombing Damage",
    group: "Air",
    label: "Butterfly",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Bars(project)),
};
