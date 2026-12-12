use dataset::State;
use views::table::{Link, Shown, Subject, TableLook, linked};
use views::{Beside, Family, Options, Population, Program, Read, View};
use widget_data::Direction;
use widget_data::model::Valid;
use widget_models::table::TableModel;

use crate::requests::REQUESTS;

const READS: &[Read] = &[Read { dataset: &REQUESTS, params: &[] }];

const LOOK: TableLook = TableLook {
    who: "Buyer",
    countries: false,
    shown: &[Shown::Who { name: "seller", art: "seller-art" }, Shown::Identity(&Shown::Who { name: "equipment", art: "equipment-art" }), Shown::Figure("amount"), Shown::Text("level")],
    sort: Some(("amount", Direction::Descending)),
    ranked: false,
    absent: "This request was not recorded at this hour",
    missing: "The dataset holds no market requests",
    empty: "No Open Market Requests",
    hints: &[],
    noun: Some(("Request", "Requests")),
    words: &[],
    why: Some("No country has an open request on the international market at this hour"),
};

pub const LINK: Link = Link { detail: crate::market::DETAIL, subject: Subject::Key(|key| Some(format!("{}{key}", crate::market::REQUEST_SUBJECT))) };

fn requests_table(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    linked(&LOOK, &LINK, options, state, population, beside, hour)
}

pub static REQUESTS_VIEW: View = View {
    kind: "international-market",
    view: "requests",
    title: "International Market",
    group: "Economy",
    label: "Requests",
    family: Family::Table,
    reads: READS,
    options: &[],
    choose: None,
    program: Program::Stamped(views::Stamped::Table(requests_table)),
};
