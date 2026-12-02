pub mod aces;
pub mod aces_view;
pub mod bombing;
pub mod bombing_view;
pub mod losses;
pub mod losses_view;
pub mod missions;
pub mod missions_view;
pub mod superiority;
pub mod superiority_region;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Chain(&aces::DATASET),
    dataset::Registration::Chain(&missions::DATASET),
    dataset::Registration::Chain(&losses::DATASET),
    dataset::Registration::Chain(&bombing::DATASET),
    dataset::Registration::Chain(&superiority::DATASET),
];

pub static VIEWS: &[&views::View] = &[
    &aces_view::DEFAULT,
    &missions_view::DEFAULT,
    &losses_view::LINES,
    &bombing_view::DEFAULT,
    &superiority_region::REGION,
];
