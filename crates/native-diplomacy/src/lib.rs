mod stand_in;
pub mod subjects_view;

pub static DATASETS: &[&dataset::stream::StreamDataset] = &[];

pub static VIEWS: &[&views::View] = &[&subjects_view::DEFAULT];
