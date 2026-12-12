mod chosen;
pub mod decorated;
pub mod decorated_view;
pub mod equipment;
pub mod equipment_view;
pub mod generals;
pub mod leaders;
pub mod template;
pub mod template_equipment;
pub mod template_comparison;
pub mod template_view;
pub mod templates;
pub mod template_stats;
pub mod training;
pub mod training_view;
pub mod experience;
pub mod experience_view;
pub mod army_parts_view;
pub mod supply;
pub mod supply_view;
pub mod losses_months;
pub mod losses_month_totals;
pub mod equipment_losses_months;
pub mod losses_months_view;
pub mod division_log;
pub mod division_log_view;
pub mod battles_log;
pub mod combat_edges;
pub mod battles_log_view;
pub mod leader_choices;
pub mod leader_career;
pub mod leader_values;
pub mod leader_commands;
pub mod career_views;
pub mod battle_link;
pub mod battle_forces;
pub mod division_name;
pub mod division_choices;
pub mod service_record;
pub mod service_record_view;
pub mod detail;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Chain(&leaders::DATASET),
    dataset::Registration::Chain(&decorated::DATASET),
    dataset::Registration::Chain(&templates::DATASET),
    dataset::Registration::Chain(&equipment::DATASET),
    dataset::Registration::Chain(&template_equipment::DATASET),
    dataset::Registration::Chain(&training::DATASET),
    dataset::Registration::Stream(&experience::DATASET),
    dataset::Registration::Stream(&supply::DATASET),
    dataset::Registration::Stream(&losses_months::DATASET),
    dataset::Registration::Chain(&losses_month_totals::DATASET),
    dataset::Registration::Chain(&equipment_losses_months::DATASET),
    dataset::Registration::Stream(&division_log::DATASET),
    dataset::Registration::Stream(&battles_log::DATASET),
    dataset::Registration::Chain(&leader_choices::DATASET),
    dataset::Registration::Chain(&leader_career::DATASET),
    dataset::Registration::Chain(&leader_values::TRAIT_DATASET),
    dataset::Registration::Chain(&leader_values::SKILL_DATASET),
    dataset::Registration::Stream(&leader_commands::DATASET),
    dataset::Registration::Chain(&leader_commands::NAMES_DATASET),
    dataset::Registration::Stream(&battle_link::DATASET),
    dataset::Registration::Chain(&division_choices::DATASET),
    dataset::Registration::Stream(&service_record::DATASET),
    dataset::Registration::Stream(&detail::land_battle::DATASET),
];

pub static VIEWS: &[&views::View] = &[
    &generals::LAND,
    &decorated_view::TABLE,
    &template_view::TABLE,
    &template_comparison::DEFAULT,
    &equipment_view::EQUIPMENT,
    &equipment_view::TEMPLATE,
    &training_view::TABLE,
    &experience_view::DEFAULT,
    &army_parts_view::BREAKDOWN,
    &supply_view::DEFAULT,
    &losses_months_view::DEFAULT,
    &losses_months_view::EQUIPMENT,
    &division_log_view::DEFAULT,
    &battles_log_view::DEFAULT,
    &career_views::TIMELINE,
    &career_views::DOSSIER,
    &service_record_view::DEFAULT,
];

#[cfg(test)]
mod tests;

#[cfg(test)]
mod division_tests;
