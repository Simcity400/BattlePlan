use dataset::stream::StreamDataset;
use dataset::{Dataset, Descriptor};
use views::View;

#[derive(Clone, Copy)]
pub struct Batch {
    pub chains: &'static [&'static Dataset],
    pub streams: &'static [&'static StreamDataset],
    pub views: &'static [&'static View],
}

impl Batch {
    pub const EMPTY: Batch = Batch { chains: &[], streams: &[], views: &[] };
}

pub static BATCHES: &[Batch] = &[
    Batch { chains: dataset::DATASETS, views: views::VIEWS, ..Batch::EMPTY },
    Batch { streams: native_world::DATASETS, views: native_world::VIEWS, ..Batch::EMPTY },
    Batch { streams: native_diplomacy::DATASETS, views: native_diplomacy::VIEWS, ..Batch::EMPTY },
];

#[derive(Clone, Copy)]
pub enum Registered {
    Chain(&'static Dataset),
    Stream(&'static StreamDataset),
}

impl Registered {
    pub fn descriptor(&self) -> &'static Descriptor {
        match self {
            Registered::Chain(d) => d.descriptor,
            Registered::Stream(d) => d.descriptor,
        }
    }

    pub fn chain(&self) -> Option<&'static Dataset> {
        match self {
            Registered::Chain(d) => Some(d),
            Registered::Stream(_) => None,
        }
    }

    pub fn stream(&self) -> Option<&'static StreamDataset> {
        match self {
            Registered::Stream(d) => Some(d),
            Registered::Chain(_) => None,
        }
    }
}

pub fn datasets() -> impl Iterator<Item = Registered> {
    BATCHES.iter().flat_map(|b| b.chains.iter().map(|d| Registered::Chain(d)).chain(b.streams.iter().map(|d| Registered::Stream(d))))
}

pub fn dataset(name: &str) -> Option<Registered> {
    datasets().find(|d| d.descriptor().name == name)
}

pub fn views() -> impl Iterator<Item = &'static View> {
    let mut all: Vec<&'static View> = BATCHES.iter().flat_map(|b| b.views.iter().copied()).collect();
    all.sort_by_key(|v| (v.kind, v.view));
    all.into_iter()
}

pub fn view(kind: &str, name: &str) -> Option<&'static View> {
    BATCHES.iter().flat_map(|b| b.views.iter().copied()).find(|v| v.kind == kind && v.view == name)
}

#[cfg(test)]
mod tests;
