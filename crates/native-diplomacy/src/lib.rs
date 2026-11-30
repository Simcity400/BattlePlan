pub mod subjects;

pub static DATASETS: &[dataset::Registration] = &[dataset::Registration::Stream(&subjects::DATASET)];

pub static VIEWS: &[&views::View] = &[];
