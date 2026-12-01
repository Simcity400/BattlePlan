pub mod occupation_trend;
pub mod occupied_states;
pub mod occupied_states_table;
pub mod occupiers;

pub static DATASETS: &[dataset::Registration] = &[dataset::Registration::Stream(&occupiers::DATASET), dataset::Registration::Chain(&occupied_states::DATASET)];

pub static VIEWS: &[&views::View] = &[&occupation_trend::LINES, &occupation_trend::MIX, &occupied_states_table::TABLE];

#[cfg(test)]
mod tests;
