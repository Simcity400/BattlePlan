use dataset::country_series::CountrySeries;
use dataset::{Instance, Registration, Stored};
use views::View;

#[derive(Clone, Copy)]
pub struct Batch {
    pub datasets: &'static [Registration],
    pub views: &'static [&'static View],
}

static CORE: &[Registration] = &[Registration::Chain(&dataset::army::DATASET), Registration::Chain(&dataset::factories::DATASET), Registration::Chain(&dataset::countries::DATASET), Registration::Chain(&dataset::holders::DATASET), Registration::Chain(&dataset::stat_panels::DATASET)];

pub static BATCHES: &[Batch] = &[
    Batch { datasets: CORE, views: views::VIEWS },
    Batch { datasets: native_world::DATASETS, views: native_world::VIEWS },
    Batch { datasets: native_diplomacy::DATASETS, views: native_diplomacy::VIEWS },
    Batch { datasets: native_land::DATASETS, views: native_land::VIEWS },
    Batch { datasets: native_air::DATASETS, views: native_air::VIEWS },
    Batch { datasets: native_naval::DATASETS, views: native_naval::VIEWS },
    Batch { datasets: native_economy::DATASETS, views: native_economy::VIEWS },
    Batch { datasets: native_production::DATASETS, views: native_production::VIEWS },
    Batch { datasets: native_production::detail::QUERIES, views: &[] },
    Batch { datasets: native_politics::DATASETS, views: native_politics::VIEWS },
    Batch { datasets: native_intelligence::DATASETS, views: native_intelligence::VIEWS },
    Batch { datasets: native_wars::DATASETS, views: native_wars::VIEWS },
    Batch { datasets: native_players::DATASETS, views: native_players::VIEWS },
    Batch { datasets: native_research::DATASETS, views: native_research::VIEWS },
];

pub fn datasets() -> impl Iterator<Item = Registration> {
    BATCHES.iter().flat_map(|b| b.datasets.iter().copied())
}

static BY_NAME: std::sync::LazyLock<std::collections::HashMap<&'static str, Registration>> = std::sync::LazyLock::new(|| {
    let mut by_name = std::collections::HashMap::new();
    for registration in datasets() {
        by_name.entry(registration.name()).or_insert(registration);
    }
    by_name
});

pub fn dataset(name: &str) -> Option<Registration> {
    BY_NAME.get(name).copied()
}

pub fn recorded_series(instance: &Instance) -> Option<CountrySeries> {
    match dataset(instance.name())?.stored() {
        Stored::Rows(series) => Some(series(instance)),
        Stored::Nothing | Stored::Form(_) => None,
    }
}

pub fn views() -> impl Iterator<Item = &'static View> {
    let mut all: Vec<&'static View> = BATCHES.iter().flat_map(|b| b.views.iter().copied()).collect();
    all.sort_by_key(|v| (v.kind, v.view));
    all.into_iter()
}

pub fn read_by_rows(dataset: &str) -> bool {
    BATCHES.iter().flat_map(|b| b.views.iter()).flat_map(|view| view.reads).any(|read| read.dataset.name == dataset && read.params.iter().any(|(_, param)| matches!(param, views::Param::Owned(_))))
}

static BY_KIND: std::sync::LazyLock<std::collections::HashMap<&'static str, Vec<&'static View>>> = std::sync::LazyLock::new(|| {
    let mut by_kind: std::collections::HashMap<&'static str, Vec<&'static View>> = std::collections::HashMap::new();
    for view in BATCHES.iter().flat_map(|b| b.views.iter().copied()) {
        by_kind.entry(view.kind).or_default().push(view);
    }
    by_kind
});

pub fn view(kind: &str, name: &str) -> Option<&'static View> {
    BY_KIND.get(kind)?.iter().copied().find(|v| v.view == name)
}
