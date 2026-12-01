pub mod construction;
pub mod repairs;
mod ring;
pub mod rings;
pub mod spending;
mod tree;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Chain(&spending::DATASET),
    dataset::Registration::Chain(&repairs::DATASET),
    dataset::Registration::Chain(&construction::DATASET),
];

pub static VIEWS: &[&views::View] = &[&rings::MILITARY_PRODUCTION, &rings::MILITARY_FACTORY, &rings::DOCKYARDS, &rings::CONSTRUCTION_SPENDING];
