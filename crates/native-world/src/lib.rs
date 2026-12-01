pub mod air_force;
pub mod game_score;
pub mod lines;
pub mod navy;
pub mod score;

pub static DATASETS: &[dataset::Registration] = &[dataset::Registration::Stream(&score::DATASET), dataset::Registration::Stream(&air_force::DATASET), dataset::Registration::Stream(&navy::DATASET)];

pub static VIEWS: &[&views::View] = &[&game_score::LINES, &lines::AIR_FORCE_LINES, &lines::NAVY_LINES];

#[cfg(test)]
mod tests;
