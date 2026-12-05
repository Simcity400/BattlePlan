use dataset::country_series::CountrySeries;
use dataset::{Instance, Registration};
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
    match instance.name() {
        name if name == native_world::air_force::AIR_FORCE.name => Some(native_world::air_force::series_for(instance)),
        name if name == native_world::navy::NAVY.name => Some(native_world::navy::series_for(instance)),
        name if name == native_world::territory::TERRITORY.name => Some(native_world::territory::series_for(instance)),
        name if name == native_world::political_power::POLITICAL_POWER.name => Some(native_world::political_power::SERIES),
        name if name == native_world::nuclear::NUCLEAR.name => Some(native_world::nuclear::SERIES),
        name if name == native_world::score::SCORE.name => Some(native_world::score::SERIES),
        name if name == native_politics::stability::STABILITY.name => Some(native_politics::stability::SERIES),
        name if name == native_land::experience::EXPERIENCE.name => Some(native_land::experience::SERIES),
        name if name == native_land::supply::SUPPLY.name => Some(native_land::supply::SERIES),
        name if name == native_economy::fuel::FUEL.name => Some(native_economy::fuel::SERIES),
        _ => None,
    }
}

pub fn read_live(registration: Registration) -> bool {
    let descriptor = registration.descriptor();
    dataset::live::whole(registration) || dataset::live::charted(registration, recorded_series(&descriptor.instance(descriptor.defaults()))).is_some()
}

pub fn views() -> impl Iterator<Item = &'static View> {
    let mut all: Vec<&'static View> = BATCHES.iter().flat_map(|b| b.views.iter().copied()).collect();
    all.sort_by_key(|v| (v.kind, v.view));
    all.into_iter()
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

#[cfg(test)]
mod tests;
