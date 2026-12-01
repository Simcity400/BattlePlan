mod chosen;
pub mod decorated;
pub mod decorated_view;
pub mod generals;
pub mod leaders;
pub mod template;
pub mod template_view;
pub mod templates;

pub static DATASETS: &[dataset::Registration] = &[dataset::Registration::Chain(&leaders::DATASET), dataset::Registration::Chain(&decorated::DATASET), dataset::Registration::Chain(&templates::DATASET)];

pub static VIEWS: &[&views::View] = &[&generals::LAND, &generals::NAVY, &decorated_view::TABLE, &template_view::TABLE];

#[cfg(test)]
mod tests;

#[cfg(test)]
mod division_tests;
