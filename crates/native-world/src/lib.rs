pub mod air_force;
pub mod air_force_parts;
pub mod game_score;
pub mod game_scores;
pub mod lines;
pub mod navy;
pub mod navy_classes;
pub mod nuclear;
pub mod nuclear_types;
pub mod political_power;
pub mod score;
pub mod territory;
pub mod territory_share;
pub mod territory_breakdown;

pub static DATASETS: &[dataset::Registration] = &[dataset::Registration::Stream(&score::DATASET), dataset::Registration::Stream(&air_force::DATASET), dataset::Registration::Chain(&air_force_parts::DATASET), dataset::Registration::Stream(&navy::DATASET), dataset::Registration::Chain(&navy_classes::DATASET), dataset::Registration::Stream(&nuclear::DATASET), dataset::Registration::Chain(&nuclear_types::DATASET), dataset::Registration::Stream(&territory::DATASET), dataset::Registration::Stream(&political_power::DATASET), dataset::Registration::Chain(&game_scores::DATASET), dataset::Registration::Chain(&territory_share::DATASET), dataset::Registration::Chain(&territory_breakdown::DATASET)];

pub static VIEWS: &[&views::View] = &[&game_score::LINES, &game_score::RACE, &lines::AIR_FORCE_LINES, &air_force::RACE, &air_force_parts::MIX, &lines::NAVY_LINES, &navy::RACE, &navy_classes::MIX, &lines::NUCLEAR_LINES, &nuclear::RACE, &nuclear_types::MIX, &lines::TERRITORY_LINES, &territory::RACE, &territory_share::SHARE, &lines::POLITICAL_POWER_LINES, &game_score::TABLE, &territory_breakdown::DEFAULT];
pub mod threat_events;
pub mod world_tension;
pub mod weather;
pub static DATASETS: &[dataset::Registration] = &[dataset::Registration::Stream(&score::DATASET), dataset::Registration::Stream(&air_force::DATASET), dataset::Registration::Chain(&air_force_parts::DATASET), dataset::Registration::Stream(&navy::DATASET), dataset::Registration::Chain(&navy_classes::DATASET), dataset::Registration::Stream(&nuclear::DATASET), dataset::Registration::Chain(&nuclear_types::DATASET), dataset::Registration::Stream(&territory::DATASET), dataset::Registration::Stream(&political_power::DATASET), dataset::Registration::Chain(&game_scores::DATASET), dataset::Registration::Chain(&territory_share::DATASET), dataset::Registration::Stream(&threat_events::DATASET), dataset::Registration::Stream(&world_tension::DATASET), dataset::Registration::Chain(&weather::DATASET)];
pub static VIEWS: &[&views::View] = &[&game_score::LINES, &game_score::RACE, &lines::AIR_FORCE_LINES, &air_force::RACE, &air_force_parts::MIX, &lines::NAVY_LINES, &navy::RACE, &navy_classes::MIX, &lines::NUCLEAR_LINES, &nuclear::RACE, &nuclear_types::MIX, &lines::TERRITORY_LINES, &territory::RACE, &territory_share::SHARE, &lines::POLITICAL_POWER_LINES, &game_score::TABLE, &threat_events::EVENTS, &world_tension::LINES, &world_tension::RACE, &world_tension::TENSION_STACK, &weather::DEFAULT];

#[cfg(test)]
mod tests;
