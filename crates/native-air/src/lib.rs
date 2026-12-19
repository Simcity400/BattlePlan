pub mod aces;
mod air_losses;
mod air_missions;
pub mod aces_view;
pub mod bombing;
pub mod bombing_view;
pub mod choices;
pub mod losses;
pub mod losses_view;
pub mod missions;
pub mod missions_view;
mod paired_bars;
pub mod bombing_totals;
pub mod bombing_totals_view;
pub mod region_wings;
pub mod superiority;
pub mod superiority_region;
pub mod statistics;
pub mod statistics_view;
pub mod statistic_channels;
pub mod superiority_sides;
pub mod superiority_sides_timeline;
pub mod superiority_timeline;
pub mod theatres;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Chain(&aces::DATASET),
    dataset::Registration::Chain(&missions::DATASET),
    dataset::Registration::Chain(&losses::DATASET),
    dataset::Registration::Chain(&choices::REGIONS_DATASET),
    dataset::Registration::Chain(&choices::CAUSES_DATASET),
    dataset::Registration::Chain(&choices::STRATEGIC_DATASET),
    dataset::Registration::Chain(&region_wings::DATASET),
    dataset::Registration::Chain(&theatres::THEATRES_DATASET),
    dataset::Registration::Chain(&theatres::REGIONS_DATASET),
    dataset::Registration::Chain(&bombing::DATASET),
    dataset::Registration::Chain(&bombing_totals::DATASET),
    dataset::Registration::Chain(&superiority::DATASET),
    dataset::Registration::Chain(&statistics::DATASET),
    dataset::Registration::Chain(&superiority_sides::DATASET),
    dataset::Registration::Chain(&statistic_channels::DATASET),
];

pub static VIEWS: &[&views::View] = &[
    &aces_view::DEFAULT,
    &missions_view::DEFAULT,
    &losses_view::LINES,
    &bombing_view::PARTS,
    &bombing_view::RING,
    &bombing_view::MOSAIC,
    &losses_view::BUTTERFLY,
    &losses_view::BREAKDOWN,
    &bombing_totals_view::DEFAULT,
    &superiority_region::REGION,
    &statistics_view::DEFAULT,
    &superiority_timeline::TIMELINE,
    &superiority_sides_timeline::SIDES_TIMELINE,
];
