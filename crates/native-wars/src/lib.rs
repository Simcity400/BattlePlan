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
pub mod casualty_totals;
pub mod casualties;
pub mod casualty_pairs;
pub mod casualties_between;
pub mod scoreboard;
pub mod scoreboard_table;
pub mod war_view;
pub mod contributions;
pub mod contribution_measure;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Stream(&occupiers::DATASET),
    dataset::Registration::Chain(&occupied_states::DATASET),
    dataset::Registration::Chain(&factions::DATASET),
    dataset::Registration::Chain(&faction_pools::DATASET),
    dataset::Registration::Chain(&faction_goals::DATASET),
    dataset::Registration::Stream(&faction_strength::DATASET),
    dataset::Registration::Chain(&casualty_totals::DATASET),
    dataset::Registration::Chain(&casualty_pairs::DATASET),
    dataset::Registration::Chain(&scoreboard::DATASET),
    dataset::Registration::Chain(&contributions::DATASET),
];

pub static VIEWS: &[&views::View] = &[
    &occupation_trend::LINES,
    &occupation_trend::MIX,
    &occupied_states_table::TABLE,
    &faction_pooled_strength::MANPOWER_VIEW,
    &faction_pooled_strength::RESOURCES_VIEW,
    &faction_goals_table::TABLE,
    &faction_strength_lines::LINES,
    &casualties::BUTTERFLY,
    &casualties::RACE,
    &casualties_between::MATRIX,
    &casualties_between::OPPONENTS,
    &scoreboard_table::TABLE,
    &contribution_measure::MEASURE_VIEW,
];

#[cfg(test)]
mod goals_strength_tests;
#[cfg(test)]
mod faction_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod casualties_tests;
#[cfg(test)]
mod scoreboard_tests;
#[cfg(test)]
mod contributions_tests;
