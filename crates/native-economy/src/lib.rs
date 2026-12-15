pub mod contracts;
pub mod contracts_view;
pub mod inventory;
pub mod inventory_view;
pub mod ledger;
pub mod ledger_view;
pub mod lend_lease;
pub mod lend_lease_view;
pub mod market;
pub mod parties;
pub mod requests;
pub mod requests_view;
pub mod resource_defs;
pub mod resources;
pub mod resources_view;
pub mod trade;
pub mod trade_view;
pub mod sub_series;
pub mod lend_lease_balance;
pub mod lend_lease_balance_view;
pub mod licences;
pub mod licences_view;
pub mod totals;
pub mod resource_series;
pub mod resource_names;
pub mod resource_time_view;
#[cfg(test)]
mod trade_aid_tests;
pub mod fuel_branches;
pub mod fuel_consumers;
pub mod fuel_branches_view;
pub mod fuel;
pub mod fuel_day;
pub mod fuel_view;
#[cfg(test)]
mod fuel_tests;
#[cfg(test)]
mod tests;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Chain(&inventory::DATASET),
    dataset::Registration::Chain(&requests::DATASET),
    dataset::Registration::Chain(&contracts::DATASET),
    dataset::Registration::Chain(&lend_lease::DATASET),
    dataset::Registration::Chain(&trade::DATASET),
    dataset::Registration::Chain(&trade::TOTALS_DATASET),
    dataset::Registration::Chain(&resources::DATASET),
    dataset::Registration::Stream(&ledger::DATASET),
    dataset::Registration::Chain(&lend_lease_balance::DATASET),
    dataset::Registration::Chain(&licences::DATASET),
    dataset::Registration::Chain(&licences::TOTALS_DATASET),
    dataset::Registration::Stream(&resource_series::DATASET),
    dataset::Registration::Chain(&resource_names::DATASET),
    dataset::Registration::Stream(&fuel_branches::DATASET),
    dataset::Registration::Chain(&fuel_consumers::DATASET),
    dataset::Registration::Stream(&fuel::DATASET),
    dataset::Registration::Chain(&fuel_day::DATASET),
];

pub static VIEWS: &[&views::View] = &[
    &inventory_view::INVENTORY_VIEW,
    &requests_view::REQUESTS_VIEW,
    &contracts_view::CONTRACTS_VIEW,
    &lend_lease_view::LEND_LEASE_VIEW,
    &trade_view::FLOW_VIEW,
    &trade_view::TABLE_VIEW,
    &trade_view::MATRIX_VIEW,
    &resources_view::BARS_VIEW,
    &ledger_view::LEDGER_VIEW,
    &lend_lease_balance_view::BALANCE_VIEW,
    &licences_view::LICENCES_VIEW,
    &resource_time_view::TIME_VIEW,
    &fuel_branches_view::BARS_VIEW,
    &fuel_branches_view::TIME_VIEW,
    &fuel_view::DEFAULT,
    &fuel_view::DAY,
];
