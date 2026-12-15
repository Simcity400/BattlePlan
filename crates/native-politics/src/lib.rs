pub mod advisor_modifiers;
pub mod balance_of_power_view;
pub mod command_power;
pub mod command_power_view;
pub mod country_leaders;
pub mod elections;
pub mod exiles;
pub mod government_changes;
pub mod governments_in_exile;
pub mod next_elections;
pub mod parties;
pub mod power_balance;
pub mod power_spending;
pub mod power_spending_breakdown;
pub mod power_spending_table;
pub mod ruling_parties;
pub mod ruling_party_view;
pub mod stability;
pub mod stability_markers;
pub mod stability_view;
pub mod stability_names;
pub mod stability_parts;
pub mod ideas;
pub mod national_spirits;
pub mod idea_timelines;
pub mod focus;
pub mod national_focus;
pub mod feed_logs;
mod occurrence;
pub mod feed_log_views;
pub mod feed;
pub mod feed_view;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Stream(&command_power::DATASET),
    dataset::Registration::Chain(&elections::DATASET),
    dataset::Registration::Chain(&exiles::DATASET),
    dataset::Registration::Chain(&parties::DATASET),
    dataset::Registration::Stream(&government_changes::DATASET),
    dataset::Registration::Stream(&ruling_parties::DATASET),
    dataset::Registration::Chain(&country_leaders::DATASET),
    dataset::Registration::Chain(&power_balance::DATASET),
    dataset::Registration::Chain(&power_spending::DATASET),
    dataset::Registration::Stream(&stability::DATASET),
    dataset::Registration::Chain(&stability_parts::DATASET),
    dataset::Registration::Chain(&focus::DATASET),
    dataset::Registration::Stream(&ideas::DATASET),
    dataset::Registration::Chain(&ideas::NAMES_DATASET),
    dataset::Registration::Chain(&ideas::ACTIVE_DATASET),
    dataset::Registration::Stream(&feed_logs::DECISIONS_DATASET),
    dataset::Registration::Stream(&feed_logs::CHOICES_DATASET),
    dataset::Registration::Stream(&feed::DATASET),
    dataset::Registration::Chain(&ideas::CATEGORIES_DATASET),
    dataset::Registration::Chain(&advisor_modifiers::DATASET),
];

pub static VIEWS: &[&views::View] = &[
    &command_power_view::DEFAULT,
    &stability_view::DEFAULT,
    &stability_view::FACTORS,
    &ruling_party_view::DEFAULT,
    &balance_of_power_view::DEFAULT,
    &next_elections::DEFAULT,
    &governments_in_exile::DEFAULT,
    &power_spending_table::POLITICAL,
    &power_spending_table::COMMAND,
    &power_spending_breakdown::RING,
    &power_spending_breakdown::PARTS,
    &power_spending_breakdown::MOSAIC,
    &national_focus::DEFAULT,
    &national_spirits::DEFAULT,
    &idea_timelines::SPIRIT_HISTORY,
    &idea_timelines::IDEA_TIMELINE,
    &feed_log_views::DECISIONS_VIEW,
    &feed_log_views::CHOICES_VIEW,
    &feed_view::DEFAULT,
    &feed_view::CARDS,
];
