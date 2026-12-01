pub mod agencies;
pub mod agency_comparison;
pub mod operative_pairs;
pub mod operatives;
pub mod operatives_roster;
pub mod raid_tally;
pub mod raids;
pub mod who_spies_on_whom;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Chain(&agencies::DATASET),
    dataset::Registration::Chain(&operatives::DATASET),
    dataset::Registration::Chain(&operative_pairs::DATASET),
    dataset::Registration::Stream(&raids::DATASET),
];

pub static VIEWS: &[&views::View] = &[&agency_comparison::DEFAULT, &operatives_roster::DEFAULT, &who_spies_on_whom::PAIRS_VIEW, &raid_tally::LINES];
