pub mod apm;
pub mod campaign_clock;
pub mod clock;
pub mod eapm;

pub static DATASETS: &[dataset::Registration] = &[dataset::Registration::Chain(&clock::DATASET), dataset::Registration::Chain(&apm::DATASET), dataset::Registration::Chain(&apm::PLAYER_DATASET)];

pub static VIEWS: &[&views::View] = &[&campaign_clock::DEFAULT, &eapm::GRAPH, &eapm::TABLE, &eapm::PLAYERS];
