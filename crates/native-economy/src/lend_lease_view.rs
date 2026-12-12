use dataset::State;
use views::table::{Shown, TableLook, table};
use views::{Beside, Family, Options, Population, Program, Read, View};
use widget_data::Direction;
use widget_data::model::Valid;
use widget_models::table::TableModel;

use crate::lend_lease::LEND_LEASE;
use crate::lend_lease_balance_view::AMOUNT_DECIMALS;

const READS: &[Read] = &[Read { dataset: &LEND_LEASE, params: &[] }];

const LOOK: TableLook = TableLook {
    who: "Giver",
    countries: false,
    shown: &[
        Shown::Who { name: "receiver", art: "receiver-art" },
        Shown::Who { name: "equipment", art: "equipment-art" },
        Shown::Figure("monthly"),
        Shown::Fixed { key: "delivered", decimals: AMOUNT_DECIMALS },
        Shown::Fixed { key: "lost", decimals: AMOUNT_DECIMALS },
        Shown::Date("last"),
        Shown::Date("since"),
    ],
    sort: Some(("delivered", Direction::Descending)),
    ranked: false,
    absent: "This lend-lease agreement was not recorded at this hour",
    missing: "The dataset holds no lend-lease agreements",
    empty: "No Active Lend-Lease Agreements",
    hints: &[],
    noun: Some(("Agreement", "Agreements")),
    words: &[("monthly", "Not Monthly")],
    why: Some("No country gives lend-lease to another at this date"),
};

fn lend_lease_table(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    table(&LOOK, options, state, population, beside, hour)
}

pub static LEND_LEASE_VIEW: View = View {
    kind: "lend-lease-agreements",
    view: "default",
    title: "Lend-Lease Agreements",
    group: "Economy",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: &[],
    choose: None,
    program: Program::Stamped(views::Stamped::Table(lend_lease_table)),
};
