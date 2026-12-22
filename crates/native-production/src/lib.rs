pub mod civilian_use;
pub mod construction;
pub mod conversions;
pub mod repairs;
pub mod spending;
mod tree;
mod rework;
pub mod spending_views;
pub mod design_comparison;
pub mod designs;
pub mod design_stats;
pub mod designs_view;
pub mod lines;
pub mod lines_view;
pub mod organisations;
pub mod organisations_view;
mod design_costs;
pub mod losses;
pub mod losses_view;
mod priced;
pub mod produced;
pub mod produced_designs;
pub mod produced_types;
pub mod produced_tree;
pub mod produced_view;
pub mod stockpile;
pub mod stockpile_view;
pub mod type_names;
pub mod month_totals;
pub mod months;
pub mod months_view;
pub mod building_types;
pub mod construction_log;
pub mod construction_log_view;
pub mod detail;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Chain(&spending::DATASET),
    dataset::Registration::Chain(&type_names::DATASET),
    dataset::Registration::Chain(&repairs::DATASET),
    dataset::Registration::Chain(&construction::DATASET),
    dataset::Registration::Chain(&civilian_use::DATASET),
    dataset::Registration::Chain(&lines::DATASET),
    dataset::Registration::Chain(&conversions::DATASET),
    dataset::Registration::Chain(&designs::DATASET),
    dataset::Registration::Chain(&design_stats::DATASET),
    dataset::Registration::Chain(&organisations::DATASET),
    dataset::Registration::Stream(&produced::DATASET),
    dataset::Registration::Chain(&produced_types::DATASET),
    dataset::Registration::Chain(&stockpile::DATASET),
    dataset::Registration::Chain(&losses::DATASET),
    dataset::Registration::Stream(&months::DATASET),
    dataset::Registration::Chain(&month_totals::DATASET),
    dataset::Registration::Stream(&construction_log::DATASET),
    dataset::Registration::Chain(&building_types::DATASET),
];

pub static VIEWS: &[&views::View] = &[&spending_views::FACTORY_PARTS, &spending_views::FACTORY_RING, &spending_views::FACTORY_MOSAIC, &spending_views::DOCKYARD_PARTS, &spending_views::DOCKYARD_RING, &spending_views::DOCKYARD_MOSAIC, &spending_views::BUILDING_PARTS, &spending_views::BUILDING_RING, &spending_views::BUILDING_MOSAIC, &lines_view::DEFAULT, &designs_view::DEFAULT, &design_comparison::DEFAULT, &organisations_view::DEFAULT, &produced_view::RACE, &produced_view::LINES, &produced_view::MIX, &produced_view::TABLE, &produced_view::SHIPS_RACE, &produced_view::SHIPS_LINES, &produced_view::SHIPS_MIX, &produced_view::SHIPS_TABLE, &stockpile_view::BARS, &stockpile_view::TIME, &losses_view::PARTS, &losses_view::RING, &losses_view::MOSAIC,
    &designs_view::SHIPS, &produced_tree::country::EQUIPMENT, &produced_tree::country::EQUIPMENT_RING, &produced_tree::country::SHIPS,
    &losses_view::AIR_PARTS, &losses_view::AIR_RING, &losses_view::AIR_MOSAIC,
    &losses_view::NAVAL_PARTS, &losses_view::NAVAL_RING, &losses_view::NAVAL_MOSAIC,
    &months_view::DOCKYARD_MONTHS, &months_view::FACTORY_MONTHS, &construction_log_view::CONSTRUCTION_LOG];
