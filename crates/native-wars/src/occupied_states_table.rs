use dataset::State;
use views::table::{Shown, TableLook, table};
use views::{Beside, Family, Options, Population, Program, Read, View};
use widget_core::Direction;
use widget_core::model::Valid;
use widget_table::TableModel;

use crate::occupied_states::OCCUPIED_STATES;

const LOOK: TableLook = TableLook {
    who: "State",
    countries: false,
    shown: &[
        Shown::Who { name: "owner", art: "owner-art" },
        Shown::Figure("resistance"),
        Shown::Figure("compliance"),
        Shown::Who { name: "occupier", art: "occupier-art" },
    ],
    sort: Some(("resistance", Direction::Descending)),
    ranked: false,
    absent: "The recording holds no figure for this state at this hour.",
    missing: "The dataset holds no occupied states",
    empty: "No occupied states at this date.",
};

fn states(options: &Options, state: &State, population: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    table(&LOOK, options, state, population, hour)
}

pub static TABLE: View = View {
    kind: "occupied-states",
    view: "default",
    title: "Occupied states",
    group: "Occupation",
    label: "Table",
    family: Family::Table,
    reads: &[Read { dataset: &OCCUPIED_STATES, params: &[] }],
    options: &[],
    choose: None,
    program: Program::Stamped(views::Stamped::Table(states)),
};
