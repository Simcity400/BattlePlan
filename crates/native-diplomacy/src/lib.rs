pub mod autonomy;
pub mod autonomy_view;
pub mod civil_wars;
pub mod civil_wars_view;
pub mod pacts;
pub mod pacts_view;
pub mod relations;
pub mod relations_view;
pub mod subjects;
pub mod subjects_view;
pub mod volunteers;
pub mod volunteers_view;
pub mod war_goals;
pub mod war_goals_view;
#[cfg(test)]
pub(crate) mod test_support;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Stream(&subjects::DATASET),
    dataset::Registration::Chain(&relations::DATASET),
    dataset::Registration::Chain(&autonomy::DATASET),
    dataset::Registration::Chain(&war_goals::DATASET),
    dataset::Registration::Chain(&volunteers::DATASET),
    dataset::Registration::Stream(&pacts::DATASET),
    dataset::Registration::Chain(&pacts::KINDS_DATASET),
    dataset::Registration::Stream(&civil_wars::DATASET),
];

pub static VIEWS: &[&views::View] = &[
    &subjects_view::DEFAULT,
    &relations_view::DEFAULT,
    &autonomy_view::METERS,
    &war_goals_view::DEFAULT,
    &volunteers_view::DEFAULT,
    &pacts_view::DEFAULT,
    &civil_wars_view::DEFAULT,
];
