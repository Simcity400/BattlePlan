use dataset::Registration;
use native_production::produced_view;
use views::registry::{Batch, Registry};

mod naming;

pub static REGISTRY: Registry = Registry {
    grouped_measures: &[&native_wars::scoreboard_table::TABLE],
    chart_option: |kind, option| option == produced_view::SPLIT.name && produced_view::widget(kind).is_some(),
    greyed: &[native_production::losses_view::greyed, native_wars::casualty_breakdown::greyed, produced_view::greyed],
    batches: BATCHES,
    namings: naming::NAMINGS,
    labels: naming::LABELS,
    finishes: naming::FINISHED,
    unnamed: naming::UNNAMED_WHYS,
};

static CORE: &[Registration] = &[Registration::Chain(&dataset::army::DATASET), Registration::Chain(&dataset::factories::DATASET), Registration::Chain(&dataset::countries::DATASET), Registration::Chain(&dataset::holders::DATASET), Registration::Chain(&dataset::stat_panels::DATASET)];

static BATCHES: &[Batch] = &[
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
