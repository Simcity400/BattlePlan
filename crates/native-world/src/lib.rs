pub mod game_score;
mod stand_in;

pub static DATASETS: &[&dataset::stream::StreamDataset] = &[];

pub static VIEWS: &[&views::View] = &[&game_score::LINES];
