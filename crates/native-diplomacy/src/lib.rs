pub mod subjects;
pub mod subjects_view;

pub static DATASETS: &[dataset::Registration] = &[dataset::Registration::Stream(&subjects::DATASET)];

pub static VIEWS: &[&views::View] = &[&subjects_view::DEFAULT];
