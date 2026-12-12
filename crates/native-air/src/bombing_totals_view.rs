use dataset::State;
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, View};
use widget_models::bars::BarsModel;
use widget_data::model::Valid;
use widget_data::{Format, NumberFormat};

use crate::bombing_totals::{ABSENT, BOMBING_TOTALS, DEALT_COL, TAKEN_COL};
use crate::paired_bars::{self, PairedSpec};

pub const RANK_BY: OptionSpec = OptionSpec {
    name: "measure",
    label: "Rank By",
    kind: OptionKind::Choice { choices: &[("dealt", "Damage Inflicted"), ("taken", "Damage Suffered")], default: "dealt" },
};

const OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, RANK_BY];
const READS: &[Read] = &[Read { dataset: &BOMBING_TOTALS, params: &[] }];

fn project(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    let spec = PairedSpec {
        left_col: TAKEN_COL.key,
        right_col: DEALT_COL.key,
        rank_col: if options.choice(RANK_BY.name) == "taken" { TAKEN_COL.key } else { DEALT_COL.key },
        left_label: TAKEN_COL.label,
        right_label: DEALT_COL.label,
        unit: "Building Levels",
        format: Format::Number(NumberFormat::new(2)),
        ratio: None,
        no_row: ABSENT,
    };
    paired_bars::project(&spec, options, state, population, beside, hour)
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
