pub mod construction;
pub mod repairs;
pub mod rings;
pub mod spending;
mod tree;
pub mod spending_forms;

pub static DATASETS: &[dataset::Registration] = &[
    dataset::Registration::Chain(&spending::DATASET),
    dataset::Registration::Chain(&repairs::DATASET),
    dataset::Registration::Chain(&construction::DATASET),
];

pub static VIEWS: &[&views::View] = &[
    &rings::MILITARY_PRODUCTION,
    &rings::MILITARY_FACTORY,
    &rings::DOCKYARDS,
    &rings::CONSTRUCTION_SPENDING,
    &spending_forms::DOCKYARDS_MOSAIC,
    &spending_forms::DOCKYARDS_PARTS,
    &spending_forms::MILITARY_FACTORY_MOSAIC,
    &spending_forms::MILITARY_FACTORY_PARTS,
];
