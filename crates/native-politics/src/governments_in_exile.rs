use dataset::State;
use views::common::COUNTRIES;
use views::table::{Shown, TableLook, table};
use views::{Beside, Family, OptionSpec, Options, Population, Program, Read, View};
use widget_core::Direction;
use widget_core::model::Valid;
use widget_table::TableModel;

use crate::exiles::EXILES;

const OPTIONS: &[OptionSpec] = &[COUNTRIES];
const READS: &[Read] = &[Read { dataset: &EXILES, params: &[] }];

const TABLE_LOOK: TableLook = TableLook {
    who: "Country",
    countries: true,
    shown: &[
        Shown::Who { name: "host", art: "host-art" },
        Shown::Figure("legitimacy"),
        Shown::Figure("manpower"),
        Shown::Figure("manpower-cap"),
        Shown::Figure("air-crews"),
        Shown::Figure("leaders"),
    ],
    sort: Some(("legitimacy", Direction::Descending)),
    ranked: false,
    absent: "The recording holds no exile reading for this country at this hour.",
    missing: "The dataset holds no exile readings",
    empty: "No governments in exile at this date.",
};

fn exiles_table(options: &Options, state: &State, population: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    table(&TABLE_LOOK, options, state, population, hour)
}

pub static DEFAULT: View = View {
    kind: "governments-in-exile",
    view: "default",
    title: "Governments in exile",
    group: "Politics",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Table(exiles_table)),
};
