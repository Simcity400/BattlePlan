pub mod aces;
pub mod aces_view;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Chain(&aces::DATASET),
];

pub static VIEWS: &[&views::View] = &[
    &aces_view::DEFAULT,
];
