pub mod agencies;
pub mod agency_comparison;

pub static DATASETS: &[dataset::Registration] = &[dataset::Registration::Chain(&agencies::DATASET)];

pub static VIEWS: &[&views::View] = &[&agency_comparison::DEFAULT];
