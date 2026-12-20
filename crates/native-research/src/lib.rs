pub mod active_research_view;
pub mod doctrine;
pub mod doctrine_mastery_view;
pub mod history;
mod pieces;
pub mod projects;
pub mod research_view;
pub mod slots;
pub mod special_projects_history_view;
pub mod special_projects_live_view;
pub mod technologies_view;
pub mod detail;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Chain(&slots::DATASET),
    dataset::Registration::Stream(&history::DATASET),
    dataset::Registration::Chain(&history::TECHNOLOGIES_DATASET),
    dataset::Registration::Chain(&doctrine::DATASET),
    dataset::Registration::Chain(&projects::DATASET),
    dataset::Registration::Stream(&projects::HISTORY_DATASET),
    dataset::Registration::Chain(&projects::NAMES_DATASET),
    dataset::Registration::Chain(&slots::FOLDERS_DATASET),
    dataset::Registration::Chain(&doctrine::DOCTRINE_FOLDERS_DATASET),
];

pub static VIEWS: &[&views::View] = &[
    &active_research_view::DEFAULT,
    &research_view::DEFAULT,
    &technologies_view::TECHNOLOGIES_VIEW,
    &technologies_view::SUMMARY,
    &doctrine_mastery_view::DEFAULT,
    &special_projects_live_view::LIVE,
    &special_projects_history_view::HISTORY_VIEW,
];
