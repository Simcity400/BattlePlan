use dataset::State;
use views::table::{Shown, TableLook, table};
use views::{Beside, Family, Options, Population, Program, Read, View};
use widget_data::Direction;
use widget_data::model::Valid;
use widget_models::table::TableModel;

use crate::parties::Party;
use crate::inventory::INVENTORY;

const READS: &[Read] = &[Read { dataset: &INVENTORY, params: &[] }, views::series::LABELS];

const LOOK: TableLook = TableLook {
    who: "Seller",
    countries: false,
    shown: &[Shown::Identity(&Shown::Who { name: "equipment", art: "equipment-art" }), Shown::Figure("amount"), Shown::Text("level")],
    sort: Some(("amount", Direction::Descending)),
    ranked: false,
    absent: "This listing was not recorded at this hour",
    missing: "The dataset holds no market inventory",
    empty: "No Equipment On The Market",
    noun: Some(("Listing", "Listings")),
    words: &[],
    tones: &[],
    every_bar: false,
};

fn inventory_table(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    table(&LOOK, options, &crate::parties::kept(state, options, beside, &[Party::Own]), population, beside, hour)
}

pub static INVENTORY_VIEW: View = View {
    kind: "international-market",
    view: "inventory",
    title: "International Market",
    group: "Economy",
    label: "Inventory",
    family: Family::Table,
    reads: READS,
    options: &[views::common::COUNTRIES],
    choose: None,
    program: Program::Stamped(views::Stamped::Table(inventory_table)),
};
