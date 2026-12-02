pub mod supremacy;
pub mod supremacy_shares;
pub mod supremacy_timeline;
pub mod mines;
pub mod mines_view;
pub mod convoys;
pub mod convoys_view;
pub mod sinkings_log;
pub mod sinkings_log_view;
pub mod battles_log;
pub mod battles_log_view;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Chain(&supremacy::DATASET),
    dataset::Registration::Chain(&mines::DATASET),
    dataset::Registration::Chain(&convoys::DATASET),
    dataset::Registration::Stream(&sinkings_log::DATASET),
    dataset::Registration::Stream(&battles_log::DATASET),
];

pub static VIEWS: &[&views::View] = &[
    &supremacy_shares::SHARES,
    &supremacy_timeline::TIMELINE,
    &mines_view::MINEFIELDS,
    &convoys_view::CONVOY_HEALTH,
    &sinkings_log_view::SHIPS_SUNK,
    &battles_log_view::NAVAL_BATTLES,
];
