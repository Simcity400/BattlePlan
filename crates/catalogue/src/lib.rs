use dataset::Registration;
use views::View;

#[derive(Clone, Copy)]
pub struct Batch {
    pub datasets: &'static [Registration],
    pub views: &'static [&'static View],
}

static CORE: &[Registration] = &[Registration::Chain(&dataset::army::DATASET), Registration::Chain(&dataset::factories::DATASET), Registration::Chain(&dataset::countries::DATASET)];

pub static BATCHES: &[Batch] = &[
    Batch { datasets: CORE, views: views::VIEWS },
    Batch { datasets: native_world::DATASETS, views: native_world::VIEWS },
    Batch { datasets: native_diplomacy::DATASETS, views: native_diplomacy::VIEWS },
];

pub fn datasets() -> impl Iterator<Item = Registration> {
    BATCHES.iter().flat_map(|b| b.datasets.iter().copied())
}

pub fn dataset(name: &str) -> Option<Registration> {
    datasets().find(|d| d.name() == name)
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
