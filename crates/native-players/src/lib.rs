pub mod campaign_clock;
pub mod clock;

pub static DATASETS: &[dataset::Registration] = &[dataset::Registration::Chain(&clock::DATASET)];

pub static VIEWS: &[&views::View] = &[&campaign_clock::DEFAULT];
