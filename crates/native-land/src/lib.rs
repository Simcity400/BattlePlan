pub mod decorated;
pub mod decorated_view;
pub mod generals;
pub mod leaders;

pub static DATASETS: &[dataset::Registration] = &[dataset::Registration::Chain(&leaders::DATASET), dataset::Registration::Chain(&decorated::DATASET)];

pub static VIEWS: &[&views::View] = &[&generals::LAND, &generals::NAVY, &decorated_view::TABLE];

#[cfg(test)]
mod tests;
