use dataset::State;
use views::common::{COUNTRIES, FOLLOW};
use views::matrix::{MatrixLook, Rank, matrix};
use views::series::LABELS;
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, View};
use widget_core::Format;
use widget_core::model::Valid;
use widget_heat::{MatrixModel, Scale};

use crate::coverage::{COL_COVERED_CONTROLLED, COL_COVERED_CORE, COL_STRENGTH_CONTROLLED, COL_STRENGTH_CORE, COL_STRONGEST, COVERAGE, NOT_READ};

pub const UNHELD: &str = "No country holds this tag at this hour.";
const NO_FACTORIES: &str = "This view reads no factory totals (world.factories) to rank top countries.";

pub const MEASURE: OptionSpec = OptionSpec {
    name: "measure",
    label: "Measure",
    kind: OptionKind::Choice { choices: &[("covered", "States Covered"), ("strength", "Strength"), ("strongest", "Strongest State")], default: "covered" },
};

pub const BASIS: OptionSpec = OptionSpec {
    name: "basis",
    label: "Basis",
    kind: OptionKind::Choice { choices: &[("controlled", "Controlled States"), ("core", "Core States")], default: "controlled" },
};

pub const TOP: OptionSpec = OptionSpec { name: "top", label: "Countries Shown", kind: OptionKind::Count { min: 2, max: 1_500, default: Some(12) } };

const OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, MEASURE, BASIS, views::chart::LEGEND, views::chart::HIDDEN];

const READS: &[Read] = &[
    Read { dataset: &COVERAGE, params: &[] },
    LABELS,
    Read { dataset: &dataset::factories::FACTORIES, params: &[] },
];

fn states_scale() -> Scale {
    Scale::sequential(Format::Integer)
}

fn strength_scale() -> Scale {
    Scale::sequential(Format::RecordedPercent)
}

const RANK: Option<Rank> = Some(Rank { by: &dataset::factories::FACTORIES, column: "all.built", none: NO_FACTORIES });

const MEASURES: &[&str] = &[COL_COVERED_CONTROLLED, COL_COVERED_CORE, COL_STRENGTH_CONTROLLED, COL_STRENGTH_CORE, COL_STRONGEST];

const COVERED_CONTROLLED: MatrixLook = MatrixLook {
    value: COL_COVERED_CONTROLLED,
    names: &dataset::countries::COUNTRIES,
    corner: "States",
    own: "Self",
    scale: states_scale,
    unread: NOT_READ,
    unheld: UNHELD,
    rank: RANK,
    facts: MEASURES,
};

const COVERED_CORE: MatrixLook = MatrixLook { value: COL_COVERED_CORE, ..COVERED_CONTROLLED };

const STRENGTH_CONTROLLED: MatrixLook = MatrixLook {
    value: COL_STRENGTH_CONTROLLED,
    names: &dataset::countries::COUNTRIES,
    corner: "Strength",
    own: "Self",
    scale: strength_scale,
    unread: NOT_READ,
    unheld: UNHELD,
    rank: RANK,
    facts: MEASURES,
};

const STRENGTH_CORE: MatrixLook = MatrixLook { value: COL_STRENGTH_CORE, ..STRENGTH_CONTROLLED };

const STRONGEST: MatrixLook = MatrixLook { value: COL_STRONGEST, corner: "Strongest", ..STRENGTH_CONTROLLED };

fn look(options: &Options) -> &'static MatrixLook {
    match (options.choice(MEASURE.name), options.choice(BASIS.name)) {
        ("strongest", _) => &STRONGEST,
        ("strength", "core") => &STRENGTH_CORE,
        ("strength", _) => &STRENGTH_CONTROLLED,
        (_, "core") => &COVERED_CORE,
        _ => &COVERED_CONTROLLED,
    }
}

pub fn project(options: &Options, state: &State, _population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<MatrixModel>, String> {
    matrix(look(options), options, state, beside, hour)
}

pub static DEFAULT: View = View {
    kind: "intel-network-coverage",
    view: "default",
    title: "Intel Network Coverage",
    group: "Intelligence",
    label: "Matrix",
    family: Family::HeatMatrix,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::HeatMatrix(project)),
};
