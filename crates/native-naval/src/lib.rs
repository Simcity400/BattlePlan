pub mod supremacy;
pub mod supremacy_shares;
pub mod supremacy_timeline;
pub mod sea_regions;
pub mod losses;
pub mod losses_view;
pub mod ports;
pub mod ships;
pub mod refits;
pub mod refit_history;
pub mod refits_view;
pub mod repairs;
pub mod repairs_view;
mod yards_view;
pub mod mines;
pub mod mines_view;
pub mod convoys;
pub mod convoys_view;
pub mod sinkings_log;
pub mod sinkings_log_view;
pub mod battles_log;
pub mod battles_log_view;
pub mod sunk_classes;
pub mod battle_link;
pub mod detail;

pub static DATASETS: &[dataset::Registration] = &[dataset::Registration::Chain(&supremacy::DATASET), dataset::Registration::Chain(&sea_regions::DATASET), dataset::Registration::Chain(&losses::DATASET), dataset::Registration::Chain(&refits::DATASET), dataset::Registration::Chain(&refit_history::DATASET), dataset::Registration::Chain(&repairs::DATASET), dataset::Registration::Chain(&mines::DATASET), dataset::Registration::Chain(&convoys::DATASET), dataset::Registration::Stream(&sinkings_log::DATASET), dataset::Registration::Stream(&battles_log::DATASET), dataset::Registration::Chain(&sunk_classes::DATASET), dataset::Registration::Stream(&battle_link::DATASET), dataset::Registration::Stream(&detail::naval_battle::DATASET)];

pub static VIEWS: &[&views::View] = &[&supremacy_shares::SHARES, &supremacy_timeline::TIMELINE, &losses_view::LINES, &refits_view::TABLE, &repairs_view::TABLE, &mines_view::MINEFIELDS, &convoys_view::CONVOY_HEALTH, &sinkings_log_view::SHIPS_SUNK, &battles_log_view::NAVAL_BATTLES, &losses_view::RACE, &losses_view::MIX];
