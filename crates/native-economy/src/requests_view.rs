use dataset::State;
use views::table::{Shown, TableLook, table};
use views::{Beside, Family, Options, Population, Program, Read, View};
use widget_core::Direction;
use widget_core::model::Valid;
use widget_table::TableModel;

use crate::requests::REQUESTS;

const READS: &[Read] = &[Read { dataset: &REQUESTS, params: &[] }];

const LOOK: TableLook = TableLook {
    who: "Buyer",
    countries: false,
    shown: &[Shown::Who { name: "seller", art: "seller-art" }, Shown::Who { name: "equipment", art: "equipment-art" }, Shown::Figure("amount"), Shown::Text("level")],
    sort: Some(("amount", Direction::Descending)),
    ranked: false,
    absent: "The recording holds no open request for this row at this hour.",
    missing: "The dataset holds no market requests",
    empty: "No open market requests at this date.",
};

fn requests_table(options: &Options, state: &State, population: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    table(&LOOK, options, state, population, hour)
}

pub static REQUESTS_VIEW: View = View {
    kind: "international-market",
    view: "requests",
    title: "International market",
    group: "Economy",
    label: "Requests",
    family: Family::Table,
    reads: READS,
    options: &[],
    choose: None,
    program: Program::Stamped(views::Stamped::Table(requests_table)),
};
