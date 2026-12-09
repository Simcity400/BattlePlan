pub mod agencies;
pub mod agency_upgrade_definitions;
pub mod agency_upgrades;
pub mod agency_upgrades_view;
pub mod agency_comparison;
pub mod operative_pairs;
pub mod operatives;
pub mod operatives_roster;
pub mod raid_tally;
pub mod raids;
pub mod who_spies_on_whom;
pub mod coverage;
pub mod coverage_view;
pub mod decryption;
pub mod decryption_views;
pub mod raid_tally_race;
pub mod who_spies_on_whom_matrix;
pub mod operations_log;
pub mod operations_log_view;
pub mod raid_log;
pub mod raid_log_view;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Chain(&agencies::DATASET),
    dataset::Registration::Chain(&agency_upgrades::DATASET),
    dataset::Registration::Chain(&agency_upgrade_definitions::DATASET),
    dataset::Registration::Chain(&operatives::DATASET),
    dataset::Registration::Chain(&operative_pairs::DATASET),
    dataset::Registration::Stream(&raids::DATASET),
    dataset::Registration::Chain(&decryption::DATASET),
    dataset::Registration::Chain(&coverage::DATASET),
    dataset::Registration::Stream(&operations_log::DATASET),
    dataset::Registration::Stream(&raid_log::DATASET),
];

pub static VIEWS: &[&views::View] = &[
    &agency_comparison::DEFAULT,
    &agency_upgrades_view::DEFAULT,
    &operatives_roster::DEFAULT,
    &who_spies_on_whom::PAIRS_VIEW,
    &raid_tally::LINES,
    &who_spies_on_whom_matrix::MATRIX_VIEW,
    &raid_tally_race::RACE,
    &decryption_views::CIPHERS,
    &decryption_views::MATRIX,
    &coverage_view::DEFAULT,
    &operations_log_view::DEFAULT,
    &raid_log_view::DEFAULT,
];
