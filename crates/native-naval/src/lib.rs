pub mod supremacy;
pub mod supremacy_shares;
pub mod supremacy_timeline;

pub static DATASETS: &[dataset::Registration] = &[dataset::Registration::Chain(&supremacy::DATASET)];

pub static VIEWS: &[&views::View] = &[&supremacy_shares::SHARES, &supremacy_timeline::TIMELINE];
