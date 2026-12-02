pub mod balance_of_power_view;
pub mod command_power;
pub mod command_power_view;
pub mod elections;
pub mod exiles;
pub mod governments_in_exile;
pub mod next_elections;
pub mod parties;
pub mod power_balance;
pub mod power_spending;
pub mod power_spending_breakdown;
pub mod power_spending_table;
pub mod ruling_party_view;
pub mod stability;
pub mod stability_view;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Stream(&command_power::DATASET),
    dataset::Registration::Chain(&elections::DATASET),
    dataset::Registration::Chain(&exiles::DATASET),
    dataset::Registration::Chain(&parties::DATASET),
    dataset::Registration::Chain(&power_balance::DATASET),
    dataset::Registration::Chain(&power_spending::DATASET),
    dataset::Registration::Stream(&stability::DATASET),
];

pub static VIEWS: &[&views::View] = &[
    &command_power_view::DEFAULT,
    &stability_view::DEFAULT,
    &ruling_party_view::DEFAULT,
    &balance_of_power_view::DEFAULT,
    &next_elections::DEFAULT,
    &governments_in_exile::DEFAULT,
    &power_spending_table::POLITICAL,
    &power_spending_table::COMMAND,
    &power_spending_breakdown::DEFAULT,
];
