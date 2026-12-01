pub mod relations;
pub mod relations_view;
pub mod subjects;
pub mod subjects_view;
#[cfg(test)]
pub(crate) mod test_support;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Stream(&subjects::DATASET),
    dataset::Registration::Chain(&relations::DATASET),
];

pub static VIEWS: &[&views::View] = &[&subjects_view::DEFAULT, &relations_view::DEFAULT];
