use dataset::State;
use views::table::{Shown, TableLook, table};
use views::{Beside, Family, Options, Population, Program, Read, View};
use widget_data::Direction;
use widget_data::model::Valid;
use widget_models::table::TableModel;

use crate::parties::Party;
use crate::requests::REQUESTS;

const READS: &[Read] = &[Read { dataset: &REQUESTS, params: &[] }, views::series::LABELS];

const LOOK: TableLook = TableLook {
    who: "Buyer",
    countries: false,
    shown: &[Shown::Who { name: "seller", art: "seller-art" }, Shown::Identity(&Shown::Who { name: "equipment", art: "equipment-art" }), Shown::Figure("amount"), Shown::Text("level")],
    sort: Some(("amount", Direction::Descending)),
    ranked: false,
    absent: "This request was not recorded at this hour",
    missing: "The dataset holds no market requests",
    empty: "No Open Market Requests",
    noun: Some(("Request", "Requests")),
    words: &[],
    tones: &[],
    every_bar: false,
};

fn requests_table(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    table(&LOOK, options, &crate::parties::kept(state, options, beside, &[Party::Own, Party::Partner { name: "seller", art: "seller-art" }]), population, beside, hour)
}

pub static REQUESTS_VIEW: View = View {
    kind: "international-market",
    view: "requests",
    title: "International Market",
    group: "Economy",
    label: "Requests",
    family: Family::Table,
    reads: READS,
    options: &[views::common::COUNTRIES],
    choose: None,
    program: Program::Stamped(views::Stamped::Table(requests_table)),
};
