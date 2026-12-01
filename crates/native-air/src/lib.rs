pub mod aces;
pub mod aces_view;
pub mod losses;
pub mod losses_view;
pub mod missions;
pub mod missions_view;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Chain(&aces::DATASET),
    dataset::Registration::Chain(&missions::DATASET),
    dataset::Registration::Chain(&losses::DATASET),
];

pub static VIEWS: &[&views::View] = &[
    &aces_view::DEFAULT,
    &missions_view::DEFAULT,
    &losses_view::LINES,
];
