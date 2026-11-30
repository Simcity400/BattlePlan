pub mod score;

pub static DATASETS: &[dataset::Registration] = &[dataset::Registration::Stream(&score::DATASET)];

pub static VIEWS: &[&views::View] = &[];
