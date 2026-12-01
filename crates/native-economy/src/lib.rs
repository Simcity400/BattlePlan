pub mod inventory;
pub mod inventory_view;
pub mod market;
#[cfg(test)]
mod tests;

pub static DATASETS: &[dataset::Registration] = &[dataset::Registration::Chain(&inventory::DATASET)];

pub static VIEWS: &[&views::View] = &[&inventory_view::INVENTORY_VIEW];
