use dataset::State;
use views::table::{Link, Shown, Subject, TableLook, linked};
use views::{Beside, Family, Options, Population, Program, Read, View};
use widget_data::Direction;
use widget_data::model::Valid;
use widget_models::table::TableModel;

use crate::contracts::CONTRACTS;

const READS: &[Read] = &[Read { dataset: &CONTRACTS, params: &[] }];

const LOOK: TableLook = TableLook {
    who: "Seller",
    countries: false,
    shown: &[
        Shown::Who { name: "buyer", art: "buyer-art" },
        Shown::Who { name: "equipment", art: "equipment-art" },
        Shown::Figure("price"),
        Shown::OutOf { value: "convoys", of: "convoys-needed", label: None, tips: &[] },
        Shown::Figure("collected"),
        Shown::Figure("deliveries"),
    ],
    sort: Some(("collected", Direction::Descending)),
    ranked: false,
    absent: "This contract was not recorded at this hour",
    missing: "The dataset holds no market contracts",
    empty: "No Active Market Contracts",
    hints: &[],
    noun: Some(("Contract", "Contracts")),
    words: &[],
    why: None,
};

pub const LINK: Link = Link { detail: crate::market::DETAIL, subject: Subject::Key(|key| Some(format!("{}{key}", crate::market::CONTRACT_SUBJECT))) };

fn contracts_table(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    linked(&LOOK, &LINK, options, state, population, beside, hour)
}

pub static CONTRACTS_VIEW: View = View {
    kind: "international-market",
    view: "contracts",
    title: "International Market",
    group: "Economy",
    label: "Contracts",
    family: Family::Table,
    reads: READS,
    options: &[],
    choose: None,
    program: Program::Stamped(views::Stamped::Table(contracts_table)),
};
