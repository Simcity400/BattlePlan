use dataset::State;
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::matrix::{MatrixLook, ORDER, Rank, Ranking, matrix};
use views::series::LABELS;
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, View};
use widget_data::Format;
use widget_data::model::Valid;
use widget_models::heat::{MatrixModel, Scale};

use crate::coverage::{COL_COVERED_CONTROLLED, COL_COVERED_CORE, COL_STRENGTH_CONTROLLED, COL_STRENGTH_CORE, COL_STRONGEST, COVERAGE, NOT_READ};

pub const UNHELD: &str = "This country was not held at this hour.";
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

const OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES, MEASURE, BASIS, ORDER, views::chart::LEGEND, views::chart::HIDDEN];

const READS: &[Read] = &[
    Read { dataset: &COVERAGE, params: &[] },
    LABELS,
    Read { dataset: &dataset::factories::FACTORIES, params: &[] },
];

fn states_scale() -> Scale {
    Scale::sequential(Format::Integer).unit("States Covered")
}

fn strength_scale() -> Scale {
    Scale::sequential(Format::RecordedPercent(NETWORK_STRENGTH_GAME_DECIMALS)).unit("Strength")
}

fn strongest_scale() -> Scale {
    strength_scale().unit("Strongest State")
}

const NETWORK_STRENGTH_GAME_DECIMALS: u8 = 0;

const RANK: Option<Rank> = Some(Rank { by: &dataset::factories::FACTORIES, column: "all.built", none: NO_FACTORIES });

const MEASURES: &[&str] = &[COL_COVERED_CONTROLLED, COL_COVERED_CORE, COL_STRENGTH_CONTROLLED, COL_STRENGTH_CORE, COL_STRONGEST];

const COVERED_CONTROLLED: MatrixLook = MatrixLook {
    value: COL_COVERED_CONTROLLED,
    names: &dataset::countries::COUNTRIES,
    scale: states_scale,
    unread: NOT_READ,
    unheld: UNHELD,
    rank: RANK,
    facts: MEASURES,
    figure: None,
    reverse: None,
    total: None,
    drill: None,
    status: None,
    round: None,
    axes: ("Network", "Target"),
};

const COVERED_CORE: MatrixLook = MatrixLook { value: COL_COVERED_CORE, ..COVERED_CONTROLLED };

const STRENGTH_CONTROLLED: MatrixLook = MatrixLook { value: COL_STRENGTH_CONTROLLED, scale: strength_scale, ..COVERED_CONTROLLED };

const STRENGTH_CORE: MatrixLook = MatrixLook { value: COL_STRENGTH_CORE, ..STRENGTH_CONTROLLED };

const STRONGEST: MatrixLook = MatrixLook { value: COL_STRONGEST, scale: strongest_scale, ..STRENGTH_CONTROLLED };

fn look(options: &Options) -> &'static MatrixLook {
    match (options.choice(MEASURE.name), options.choice(BASIS.name)) {
        ("strongest", _) => &STRONGEST,
        ("strength", "core") => &STRENGTH_CORE,
        ("strength", _) => &STRENGTH_CONTROLLED,
        (_, "core") => &COVERED_CORE,
        _ => &COVERED_CONTROLLED,
    }
}

pub fn project(options: &Options, state: &State, _population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<MatrixModel>, views::Blocked> {
    matrix(look(options), Ranking::Look, options, state, beside, hour)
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
