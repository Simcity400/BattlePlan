use dataset::country_series::CountrySeries;
use dataset::{Instance, Registration, Stored};
use views::View;

pub use views::registry;
use registry::Registry;

static INSTALLED: std::sync::OnceLock<&'static Registry> = std::sync::OnceLock::new();

pub fn install(registry: &'static Registry) {
    INSTALLED.get_or_init(|| registry);
}

pub fn registry() -> &'static Registry {
    // Integration tests also open recordings directly, before either application entry point runs.
    #[cfg(feature = "test-support")]
    return INSTALLED.get_or_init(|| &catalogue_native::REGISTRY);
    #[cfg(not(feature = "test-support"))]
    INSTALLED.get().expect("the application installs its dataset catalogue at startup")
}

pub fn datasets() -> impl Iterator<Item = Registration> {
    registry().batches.iter().flat_map(|b| b.datasets.iter().copied())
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
    let mut all: Vec<&'static View> = registry().batches.iter().flat_map(|b| b.views.iter().copied()).collect();
    all.sort_by_key(|v| (v.kind, v.view));
    all.into_iter()
}

pub fn read_by_rows(dataset: &str) -> bool {
    registry().batches.iter().flat_map(|b| b.views.iter()).flat_map(|view| view.reads).any(|read| read.dataset.name == dataset && read.params.iter().any(|(_, param)| matches!(param, views::Param::Owned(_))))
}

static BY_KIND: std::sync::LazyLock<std::collections::HashMap<&'static str, Vec<&'static View>>> = std::sync::LazyLock::new(|| {
    let mut by_kind: std::collections::HashMap<&'static str, Vec<&'static View>> = std::collections::HashMap::new();
    for view in registry().batches.iter().flat_map(|b| b.views.iter().copied()) {
        by_kind.entry(view.kind).or_default().push(view);
    }
    by_kind
});

pub fn view(kind: &str, name: &str) -> Option<&'static View> {
    BY_KIND.get(kind)?.iter().copied().find(|v| v.view == name)
}
