use dataset::State;
use views::matrix::{MatrixLook, ORDER, Rank, Ranking, matrix};
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::series::LABELS;
use views::{Beside, Family, Options, Population, Program, Read, View};
use widget_data::model::Valid;
use widget_data::{Fixed, Format, NumberFormat};
use widget_models::heat::{MatrixModel, Scale};

use crate::relations::{COL_OPINION, NOT_READ, RELATIONS};

pub const UNHELD: &str = "This country was not held at this hour.";
const NO_FACTORIES: &str = "This view reads no factory totals (world.factories) to rank top countries.";

pub static READS: &[Read] = &[
    Read { dataset: &RELATIONS, params: &[] },
    LABELS,
    Read { dataset: &dataset::factories::FACTORIES, params: &[] },
];

fn opinion() -> Scale {
    Scale::diverging(Format::Number(NumberFormat::new(0).signed())).around(Fixed::ZERO).unit("Opinion")
}

pub const LOOK: MatrixLook = MatrixLook {
    value: COL_OPINION,
    names: &dataset::countries::COUNTRIES,
    scale: opinion,
    unread: NOT_READ,
    unheld: UNHELD,
    rank: Some(Rank { by: &dataset::factories::FACTORIES, column: "all.built", none: NO_FACTORIES }),
    facts: &[],
    figure: Some("{row}'s Opinion Of {column}"),
    reverse: Some("{column}'s Opinion Of {row}"),
    total: None,
    drill: None,
    status: None,
    round: None,
    axes: ("From", "Towards"),
};

const OPTIONS: &[views::OptionSpec] = &[TOP, FOLLOW, COUNTRIES, ORDER, views::chart::LEGEND, views::chart::HIDDEN];

pub fn project(options: &Options, state: &State, _population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<MatrixModel>, views::Blocked> {
    matrix(&LOOK, Ranking::Look, options, state, beside, hour)
}

pub static DEFAULT: View = View {
    kind: "diplomatic-relations",
    view: "default",
    title: "Diplomatic Relations",
    group: "Diplomacy",
    label: "Matrix",
    family: Family::HeatMatrix,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::HeatMatrix(project)),
};
