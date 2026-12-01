pub mod faction_goals;
pub mod faction_goals_table;
pub mod faction_pooled_strength;
pub mod faction_pools;
pub mod faction_strength;
pub mod faction_strength_lines;
pub mod factions;
pub mod occupation_trend;
pub mod occupied_states;
pub mod occupied_states_table;
pub mod occupiers;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Stream(&occupiers::DATASET),
    dataset::Registration::Chain(&occupied_states::DATASET),
    dataset::Registration::Chain(&factions::DATASET),
    dataset::Registration::Chain(&faction_pools::DATASET),
    dataset::Registration::Chain(&faction_goals::DATASET),
    dataset::Registration::Stream(&faction_strength::DATASET),
];

pub static VIEWS: &[&views::View] = &[
    &occupation_trend::LINES,
    &occupation_trend::MIX,
    &occupied_states_table::TABLE,
    &faction_pooled_strength::MANPOWER_VIEW,
    &faction_pooled_strength::RESOURCES_VIEW,
    &faction_goals_table::TABLE,
    &faction_strength_lines::LINES,
];

#[cfg(test)]
mod goals_strength_tests;
#[cfg(test)]
mod faction_tests;
#[cfg(test)]
mod tests;
