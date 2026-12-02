mod chosen;
pub mod decorated;
pub mod decorated_view;
pub mod equipment;
pub mod equipment_view;
pub mod generals;
pub mod leaders;
pub mod template;
pub mod template_equipment;
pub mod template_view;
pub mod templates;
pub mod training;
pub mod training_view;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Chain(&leaders::DATASET),
    dataset::Registration::Chain(&decorated::DATASET),
    dataset::Registration::Chain(&templates::DATASET),
    dataset::Registration::Chain(&equipment::DATASET),
    dataset::Registration::Chain(&template_equipment::DATASET),
    dataset::Registration::Chain(&training::DATASET),
];

pub static VIEWS: &[&views::View] = &[&generals::LAND, &generals::NAVY, &decorated_view::TABLE, &template_view::TABLE, &equipment_view::EQUIPMENT, &equipment_view::TEMPLATE, &training_view::TABLE];

#[cfg(test)]
mod tests;

#[cfg(test)]
mod division_tests;
