pub mod construction;
pub mod repairs;
mod ring;
pub mod rings;
pub mod spending;
mod tree;
pub mod months;
pub mod months_view;
pub mod construction_log;
pub mod construction_log_view;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Chain(&spending::DATASET),
    dataset::Registration::Chain(&repairs::DATASET),
    dataset::Registration::Chain(&construction::DATASET),
    dataset::Registration::Stream(&months::DATASET),
    dataset::Registration::Stream(&construction_log::DATASET),
];

pub static VIEWS: &[&views::View] = &[&rings::MILITARY_PRODUCTION, &rings::MILITARY_FACTORY, &rings::DOCKYARDS, &rings::CONSTRUCTION_SPENDING, &months_view::DOCKYARD_MONTHS, &months_view::FACTORY_MONTHS, &construction_log_view::CONSTRUCTION_LOG];
