pub mod supremacy;
pub mod supremacy_shares;
pub mod supremacy_timeline;
pub mod losses;
pub mod losses_view;
pub mod ports;
pub mod ships;
pub mod refits;
pub mod refits_view;
pub mod repairs;
pub mod repairs_view;
mod yards_view;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Chain(&supremacy::DATASET),
    dataset::Registration::Chain(&losses::DATASET),
    dataset::Registration::Chain(&refits::DATASET),
    dataset::Registration::Chain(&repairs::DATASET),
];

pub static VIEWS: &[&views::View] = &[&supremacy_shares::SHARES, &supremacy_timeline::TIMELINE, &losses_view::LINES, &refits_view::TABLE, &repairs_view::TABLE];
