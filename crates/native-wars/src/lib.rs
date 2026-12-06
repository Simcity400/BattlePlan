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
pub mod casualty_lives;
pub mod casualty_totals;
pub mod casualties;
pub mod casualty_pairs;
pub mod casualties_between;
pub mod scoreboard;
pub mod scoreboard_table;
pub mod faction_strength_race;
pub mod occupation_reserve;
pub mod occupation_reserve_views;
pub mod occupation_trend_race;
pub mod faction_history;
pub mod faction_pooled_strength_extra;
pub mod faction_rules;
pub mod faction_timeline;
pub mod faction_upgrades_card;
pub mod war_view;
pub mod contributions;
pub mod contribution_measure;
pub mod war_history;
pub mod war_histories;
pub mod territory_transfers;
pub mod territory_transfers_view;
pub mod war_choice;
pub mod contribution_sides;
pub mod casualty_breakdown;
#[cfg(test)]
mod territory_transfers_tests;
#[cfg(test)]
mod contributions_tests;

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
    dataset::Registration::Stream(&occupation_reserve::DATASET),
    dataset::Registration::Chain(&faction_rules::DATASET),
    dataset::Registration::Stream(&faction_history::DATASET),
    dataset::Registration::Chain(&contributions::DATASET),
    dataset::Registration::Stream(&war_history::HISTORY),
    dataset::Registration::Chain(&war_history::LABELS),
    dataset::Registration::Chain(&territory_transfers::DATASET),
    dataset::Registration::Chain(&casualty_breakdown::DATASET),
    dataset::Registration::Chain(&factions::NAMES_DATASET),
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
    &occupation_trend_race::RACE,
    &faction_strength_race::RACE,
    &occupation_reserve_views::BREAKDOWN,
    &occupation_reserve_views::MAIN,
    &faction_pooled_strength_extra::RESEARCH_VIEW,
    &faction_pooled_strength_extra::DOCTRINE_VIEW,
    &faction_upgrades_card::DEFAULT,
    &faction_timeline::DEFAULT,
    &contribution_measure::MEASURE_VIEW,
    &war_histories::GANTT,
    &war_histories::COUNTRIES,
    &territory_transfers_view::TABLE,
    &contribution_sides::SIDES_VIEW,
    &casualty_breakdown::PARTS,
    &casualty_breakdown::RING,
    &casualty_breakdown::MOSAIC,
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
mod war_histories_tests;
#[cfg(test)]
mod casualty_breakdown_tests;
