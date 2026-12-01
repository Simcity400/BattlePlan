pub mod generals;
pub mod leaders;

pub static DATASETS: &[dataset::Registration] = &[dataset::Registration::Chain(&leaders::DATASET)];

pub static VIEWS: &[&views::View] = &[&generals::LAND, &generals::NAVY];

#[cfg(test)]
mod tests;
