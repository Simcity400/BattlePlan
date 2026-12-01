pub mod air_force;
pub mod game_score;
pub mod lines;
pub mod navy;
pub mod nuclear;
pub mod score;
pub mod territory;

pub static DATASETS: &[dataset::Registration] = &[dataset::Registration::Stream(&score::DATASET), dataset::Registration::Stream(&air_force::DATASET), dataset::Registration::Stream(&navy::DATASET), dataset::Registration::Stream(&nuclear::DATASET), dataset::Registration::Stream(&territory::DATASET)];

pub static VIEWS: &[&views::View] = &[&game_score::LINES, &lines::AIR_FORCE_LINES, &lines::NAVY_LINES, &lines::NUCLEAR_LINES, &lines::TERRITORY_LINES];

#[cfg(test)]
mod tests;
