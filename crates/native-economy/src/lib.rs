pub mod contracts;
pub mod contracts_view;
pub mod inventory;
pub mod inventory_view;
pub mod ledger;
pub mod ledger_view;
pub mod lend_lease;
pub mod lend_lease_view;
pub mod market;
pub mod requests;
pub mod requests_view;
pub mod resource_defs;
pub mod resources;
pub mod resources_view;
pub mod trade;
pub mod trade_view;
#[cfg(test)]
mod tests;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Chain(&inventory::DATASET),
    dataset::Registration::Chain(&requests::DATASET),
    dataset::Registration::Chain(&contracts::DATASET),
    dataset::Registration::Chain(&lend_lease::DATASET),
    dataset::Registration::Chain(&trade::DATASET),
    dataset::Registration::Chain(&resources::DATASET),
    dataset::Registration::Stream(&ledger::DATASET),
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
];
