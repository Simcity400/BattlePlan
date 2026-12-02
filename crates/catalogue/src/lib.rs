use dataset::Registration;
use views::View;

#[derive(Clone, Copy)]
pub struct Batch {
    pub datasets: &'static [Registration],
    pub views: &'static [&'static View],
}

static CORE: &[Registration] = &[Registration::Chain(&dataset::army::DATASET), Registration::Chain(&dataset::factories::DATASET), Registration::Chain(&dataset::countries::DATASET), Registration::Chain(&dataset::holders::DATASET)];

pub static BATCHES: &[Batch] = &[
    Batch { datasets: CORE, views: views::VIEWS },
    Batch { datasets: native_world::DATASETS, views: native_world::VIEWS },
    Batch { datasets: native_diplomacy::DATASETS, views: native_diplomacy::VIEWS },
    Batch { datasets: native_land::DATASETS, views: native_land::VIEWS },
    Batch { datasets: native_air::DATASETS, views: native_air::VIEWS },
    Batch { datasets: native_naval::DATASETS, views: native_naval::VIEWS },
    Batch { datasets: native_economy::DATASETS, views: native_economy::VIEWS },
    Batch { datasets: native_production::DATASETS, views: native_production::VIEWS },
    Batch { datasets: native_politics::DATASETS, views: native_politics::VIEWS },
    Batch { datasets: native_intelligence::DATASETS, views: native_intelligence::VIEWS },
    Batch { datasets: native_wars::DATASETS, views: native_wars::VIEWS },
    Batch { datasets: native_players::DATASETS, views: native_players::VIEWS },
    Batch { datasets: native_research::DATASETS, views: native_research::VIEWS },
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
