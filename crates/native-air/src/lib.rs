pub mod aces;
pub mod aces_view;
pub mod missions;
pub mod missions_view;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Chain(&aces::DATASET),
    dataset::Registration::Chain(&missions::DATASET),
];

pub static VIEWS: &[&views::View] = &[
    &aces_view::DEFAULT,
    &missions_view::DEFAULT,
];
