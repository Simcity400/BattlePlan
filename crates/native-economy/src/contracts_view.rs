use dataset::State;
use views::table::{Shown, TableLook, table};
use views::{Beside, Family, Options, Population, Program, Read, View};
use widget_data::Direction;
use widget_data::model::Valid;
use widget_models::table::TableModel;

use crate::parties::Party;
use crate::contracts::CONTRACTS;

const READS: &[Read] = &[Read { dataset: &CONTRACTS, params: &[] }, views::series::LABELS];

const LOOK: TableLook = TableLook {
    who: "Seller",
    countries: false,
    shown: &[
        Shown::Identity(&Shown::Who { name: "buyer", art: "buyer-art" }),
        Shown::Identity(&Shown::Who { name: "equipment", art: "equipment-art" }),
        Shown::Measured { key: "price", unit: Some("CIC"), short: None },
        Shown::OutOf { value: "convoys", of: "convoys-needed", label: Some("Convoys"), tips: &[] },
        Shown::Measured { key: "collected", unit: Some("CIC"), short: Some("Paid") },
        Shown::Figure("deliveries"),
    ],
    sort: Some(("collected", Direction::Descending)),
    ranked: false,
    absent: "This contract was not recorded at this hour",
    missing: "The dataset holds no market contracts",
    empty: "No Active Market Contracts",
    noun: Some(("Contract", "Contracts")),
    words: &[],
    tones: &[],
    every_bar: false,
};

fn contracts_table(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    table(&LOOK, options, &crate::parties::kept(state, options, beside, &[Party::Own, Party::Partner { name: "buyer", art: "buyer-art" }]), population, beside, hour)
}

pub(crate) static CONTRACTS_VIEW: View = View {
    kind: "international-market",
    view: "contracts",
    title: "International Market",
    label: "Contracts",
    family: Family::Table,
    reads: READS,
    options: &[views::common::COUNTRIES],
    choose: None,
    program: Program::Stamped(views::Stamped::Table(contracts_table)),
};
