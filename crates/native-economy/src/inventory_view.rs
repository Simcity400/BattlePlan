use dataset::State;
use views::table::{Link, Shown, Subject, TableLook, linked};
use views::{Beside, Family, Options, Population, Program, Read, View};
use widget_data::Direction;
use widget_data::model::Valid;
use widget_models::table::TableModel;

use crate::inventory::INVENTORY;

const READS: &[Read] = &[Read { dataset: &INVENTORY, params: &[] }];

const LOOK: TableLook = TableLook {
    who: "Seller",
    countries: false,
    shown: &[Shown::Identity(&Shown::Who { name: "equipment", art: "equipment-art" }), Shown::Figure("amount"), Shown::Text("level")],
    sort: Some(("amount", Direction::Descending)),
    ranked: false,
    absent: "This listing was not recorded at this hour",
    missing: "The dataset holds no market inventory",
    empty: "No Equipment On The Market",
    hints: &[],
    noun: Some(("Listing", "Listings")),
    words: &[],
    why: None,
};

pub const LINK: Link = Link { detail: crate::market::DETAIL, subject: Subject::Key(|key| Some(format!("{}{key}", crate::market::INVENTORY_SUBJECT))) };

fn inventory_table(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    linked(&LOOK, &LINK, options, state, population, beside, hour)
}

pub static INVENTORY_VIEW: View = View {
    kind: "international-market",
    view: "inventory",
    title: "International Market",
    group: "Economy",
    label: "Inventory",
    family: Family::Table,
    reads: READS,
    options: &[],
    choose: None,
    program: Program::Stamped(views::Stamped::Table(inventory_table)),
};
