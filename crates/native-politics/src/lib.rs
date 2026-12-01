pub mod elections;
pub mod next_elections;

pub static DATASETS: &[dataset::Registration] = &[dataset::Registration::Chain(&elections::DATASET)];

pub static VIEWS: &[&views::View] = &[&next_elections::DEFAULT];
