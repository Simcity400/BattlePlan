pub mod apm;
pub mod campaign_clock;
pub mod clock;
pub mod clock_changes;
pub mod clock_log;
pub mod eapm;

pub static DATASETS: &[dataset::Registration] = &[dataset::Registration::Chain(&clock::DATASET), dataset::Registration::Chain(&apm::DATASET), dataset::Registration::Chain(&apm::PLAYER_DATASET), dataset::Registration::Chain(&clock_log::DATASET)];

pub static VIEWS: &[&views::View] = &[&campaign_clock::DEFAULT, &clock_changes::DEFAULT, &eapm::GRAPH, &eapm::TABLE, &eapm::PLAYERS];
