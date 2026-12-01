pub mod agencies;
pub mod agency_comparison;
pub mod operatives;
pub mod operatives_roster;

pub static DATASETS: &[dataset::Registration] = &[dataset::Registration::Chain(&agencies::DATASET), dataset::Registration::Chain(&operatives::DATASET)];

pub static VIEWS: &[&views::View] = &[&agency_comparison::DEFAULT, &operatives_roster::DEFAULT];
