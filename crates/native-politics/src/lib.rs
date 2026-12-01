pub mod elections;
pub mod exiles;
pub mod governments_in_exile;
pub mod next_elections;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Chain(&elections::DATASET),
    dataset::Registration::Chain(&exiles::DATASET),
];

pub static VIEWS: &[&views::View] = &[&next_elections::DEFAULT, &governments_in_exile::DEFAULT];
