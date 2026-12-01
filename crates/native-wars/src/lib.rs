pub mod occupation_trend;
pub mod occupiers;

pub static DATASETS: &[dataset::Registration] = &[dataset::Registration::Stream(&occupiers::DATASET)];

pub static VIEWS: &[&views::View] = &[&occupation_trend::LINES];

#[cfg(test)]
mod tests;
