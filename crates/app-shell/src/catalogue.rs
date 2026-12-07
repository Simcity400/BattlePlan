use std::sync::Arc;

use app_state::layout::{Catalogue, Cell, DefaultPage, Is, OptionEntry, OptionKind, OptionValue, PageId, Size, TimeKind, Unset, ViewEntry, ViewRef, When};
use widget_core::icons::Icon;

const SIZE: Size = Size { w: 4, h: 10 };
const MATRIX_SIZE: Size = Size { h: 13, ..SIZE };
const MIN: Size = Size { w: 3, h: 6 };

fn option(spec: &views::OptionSpec) -> OptionEntry {
    let kind = match spec.kind.plain() {
        views::OptionKind::Choice { choices, default } => OptionKind::Choice { choices: choices.iter().map(|(name, _)| (*name).to_owned()).collect(), default: default.to_owned() },
        views::OptionKind::Toggle { default } => OptionKind::Toggle { default },
        views::OptionKind::Count { min, max, default } => OptionKind::Count { min, max, default },
        views::OptionKind::Number { min, max } => OptionKind::Number { min, max },
        views::OptionKind::Country => OptionKind::Country,
        views::OptionKind::Countries => OptionKind::Countries,
        views::OptionKind::Row(choices) => OptionKind::Row { unset: unset(choices) },
        views::OptionKind::Rows(choices) => OptionKind::Rows { unset: unset(choices) },
        views::OptionKind::Keys => OptionKind::Keys,
        views::OptionKind::Shown { kind, .. } => unreachable!("{kind:?} is plain"),
    };
    let when = spec.kind.when().map(|when| When {
        option: when.option.to_owned(),
        is: match when.is {
            views::Is::Equal(value) => Is::Choices(vec![value.to_owned()]),
            views::Is::OneOf(values) => Is::Choices(values.iter().map(|value| (*value).to_owned()).collect()),
            views::Is::On => Is::Toggle(true),
            views::Is::Off => Is::Toggle(false),
            views::Is::OffOrHidden => Is::OffOrHidden,
        },
    });
    OptionEntry { name: spec.name.to_owned(), label: spec.label.to_owned(), single_country: kind == OptionKind::Country, kind, when }
}

fn unset(choices: &views::Choices) -> Unset {
    match choices.unset {
        views::Unset::Follow(_) | views::Unset::Scoped(views::Scoped { follow: Some(_), .. }) => Unset::Follow,
        views::Unset::Choose | views::Unset::Scoped(views::Scoped { follow: None, .. }) => Unset::Choose,
        views::Unset::Every => Unset::Every,
    }
}

pub fn choices(view: &ViewRef, option: &str) -> Option<(&'static views::OptionSpec, &'static views::Choices)> {
    let spec = find(view)?.options.iter().find(|spec| spec.name == option)?;
    Some((spec, spec.kind.choices()?))
}

pub fn labelled(view: &ViewRef, option: &str) -> Vec<(&'static str, &'static str)> {
    let Some(spec) = find(view).and_then(|found| found.options.iter().find(|spec| spec.name == option)) else { return Vec::new() };
    match spec.kind.plain() {
        views::OptionKind::Choice { choices, .. } => choices.to_vec(),
        _ => Vec::new(),
    }
}

pub fn choice_label(view: &ViewRef, option: &str, choice: &str) -> Option<&'static str> {
    labelled(view, option).into_iter().find(|(name, _)| *name == choice).map(|(_, label)| label)
}

pub fn measure(view: &ViewRef) -> Option<&'static views::OptionSpec> {
    find(view)?.measure()
}

pub fn header_rows(view: &ViewRef) -> Option<(&'static views::OptionSpec, &'static str)> {
    find(view)?.header_rows()
}

pub fn header_rows_label(view: &ViewRef, options: &std::collections::BTreeMap<String, OptionValue>, name_of: impl Fn(&str) -> Option<String>, shown: Option<usize>) -> Option<String> {
    let (spec, many) = header_rows(view)?;
    let choices = spec.kind.choices()?;
    let chosen: Vec<&str> = match options.get(spec.name) {
        Some(OptionValue::Rows(keys)) => keys.iter().map(String::as_str).collect(),
        Some(OptionValue::Row(Some(key))) => vec![key.as_str()],
        _ => Vec::new(),
    };
    let single = matches!(spec.kind, views::OptionKind::Row(_));
    Some(match chosen.as_slice() {
        [] if single => choices.choose.to_owned(),
        [] if choices.every.is_none() && let Some(n) = shown => format!("{n} {many}"),
        [] => choices.every.map_or(spec.label, |(every, _)| every).to_owned(),
        [one] => name_of(one).unwrap_or_else(|| widget_core::missing::NOT_RECORDED.to_owned()),
        keys => format!("{} {many}", keys.len()),
    })
}

pub fn header_replaces_country(view: &ViewRef) -> bool {
    find(view).is_some_and(views::View::header_replaces_country)
}

pub fn unoffered(view: &ViewRef, measure: &str) -> Option<&'static str> {
    find(view).and_then(|found| views::unoffered(found, measure))
}

pub fn measure_label(view: &ViewRef, options: &std::collections::BTreeMap<String, OptionValue>) -> Option<&'static str> {
    let spec = measure(view)?;
    let chosen = match (options.get(spec.name), spec.kind.plain()) {
        (Some(OptionValue::Choice(choice)), _) => choice.clone(),
        (_, views::OptionKind::Choice { default, .. }) => default.to_owned(),
        _ => return None,
    };
    choice_label(view, spec.name, &chosen)
}

pub fn live_window(view: &ViewRef, options: &std::collections::BTreeMap<String, OptionValue>) -> Option<&'static str> {
    let spec = find(view)?.options.iter().find(|spec| spec.name == views::chart::WINDOW.name)?;
    match (options.get(spec.name), spec.kind.plain()) {
        (Some(OptionValue::Choice(chosen)), _) => views::chart::WINDOWS.iter().find(|(key, _)| *key == chosen.as_str()).map(|(key, _)| *key),
        (_, views::OptionKind::Choice { default, .. }) => Some(default),
        _ => None,
    }
}

pub fn window_label(view: &ViewRef, options: &std::collections::BTreeMap<String, OptionValue>, time: app_state::layout::TimeMode) -> Option<String> {
    let window = live_window(view, options).filter(|_| time == app_state::layout::TimeMode::Follow)?;
    views::chart::window_days(window)?;
    views::chart::window_label(window).map(|label| label.trim_start_matches("Last ").to_owned())
}

pub fn view_ref(view: &views::View) -> ViewRef {
    ViewRef { kind: view.kind.to_owned(), view: view.view.to_owned() }
}

const CATEGORIES: &[(&str, &[&str])] = &[
    ("Overview", &["map", "event-feed", "scoreboard", "game-score", "eapm", "campaign-clock"]),
    (
        "Politics",
        &[
            "national-focus",
            "ruling-party",
            "stability",
            "political-power",
            "political-power-spending-breakdown",
            "political-power-spending",
            "command-power",
            "command-power-spending",
            "national-spirits",
            "spirit-history",
            "idea-timeline",
            "balance-of-power",
            "next-elections",
            "event-choices",
            "decisions",
            "governments-in-exile",
            "civil-wars",
        ],
    ),
    (
        "Diplomacy",
        &[
            "factions",
            "subjects",
            "wars",
            "world-tension",
            "autonomy",
            "peace-deals",
            "territory-transfers",
            "war-goals",
            "war-contribution",
            "faction-goals",
            "faction-upgrades",
            "faction-pooled-strength",
            "diplomatic-relations",
            "volunteers",
            "diplomatic-pacts",
            "faction-strength",
        ],
    ),
    (
        "Economy",
        &[
            "factories",
            "equipment-produced",
            "ships-produced",
            "production-lines",
            "equipment-stockpile",
            "equipment-designs",
            "resource-balance",
            "trade-flows",
            "fuel",
            "construction-spending",
            "construction-log",
            "fuel-branches",
            "lend-lease-balance",
            "lend-lease-agreements",
            "market-ledger",
            "international-market",
            "production-licences",
            "industrial-organisations",
            "convoy-health",
            "dockyard-spending",
            "military-factory-spending",
        ],
    ),
    ("Research", &["active-research", "research", "special-projects", "nuclear-arsenal", "doctrine-mastery"]),
    (
        "Army",
        &[
            "army-size",
            "casualties",
            "land-battles",
            "casualties-between",
            "supply-health",
            "generals",
            "general-career",
            "casualties-breakdown",
            "equipment-losses",
            "division-log",
            "experience",
            "army-losses-by-month",
            "training-queue",
            "division-equipment",
            "division-template",
            "most-decorated-divisions",
            "division-service-record",
        ],
    ),
    ("Air", &["air-force-size", "air-kills-losses", "air-superiority", "bombing-damage", "bombing-damage-breakdown", "aces", "air-missions", "air-statistics", "weather-by-region"]),
    ("Navy", &["navy-size", "naval-losses", "naval-battles", "ships-sunk", "naval-supremacy", "minefields", "dockyards-and-repairs", "refits"]),
    ("Occupation", &["territory", "occupied-states", "occupation-trend", "occupation-reserve-manpower"]),
    ("Intelligence", &["agency-comparison", "decryption", "who-spies-on-whom", "operatives-roster", "espionage-log", "raid-tally", "raid-log", "intel-network-coverage"]),
];

const VIEW_ORDER: &[(&str, &[&str])] = &[
    ("air-force-size", &["race", "lines", "mix"]),
    ("air-kills-losses", &["butterfly", "lines", "breakdown"]),
    ("air-superiority", &["region", "timeline", "timeline-sides"]),
    ("army-size", &["race", "lines", "mix", "breakdown"]),
    ("autonomy", &["meters", "lines"]),
    ("casualties", &["butterfly", "race"]),
    ("bombing-damage-breakdown", &["parts", "ring", "mosaic"]),
    ("casualties-between", &["matrix", "opponents"]),
    ("casualties-breakdown", &["parts", "ring", "mosaic"]),
    ("construction-spending", &["parts", "ring", "mosaic"]),
    ("decryption", &["ciphers", "matrix"]),
    ("division-equipment", &["equipment", "template"]),
    ("dockyard-spending", &["parts", "ring", "mosaic", "months"]),
    ("eapm", &["graph", "table"]),
    ("equipment-losses", &["parts", "ring", "mosaic"]),
    ("equipment-produced", &["race", "lines", "mix", "table"]),
    ("equipment-stockpile", &["bars", "time"]),
    ("faction-pooled-strength", &["resources", "manpower", "research", "doctrine"]),
    ("faction-strength", &["race", "lines"]),
    ("factories", &["race", "lines", "mix"]),
    ("fuel-branches", &["bars", "time"]),
    ("game-score", &["table", "race", "lines"]),
    ("general-career", &["timeline", "dossier"]),
    ("international-market", &["contracts", "requests", "inventory"]),
    ("military-factory-spending", &["parts", "ring", "mosaic", "months"]),
    ("naval-losses", &["race", "lines", "mix"]),
    ("naval-supremacy", &["shares", "timeline"]),
    ("navy-size", &["race", "lines", "mix"]),
    ("ships-produced", &["race", "lines", "mix", "table"]),
    ("nuclear-arsenal", &["race", "lines", "mix"]),
    ("occupation-reserve-manpower", &["main", "breakdown"]),
    ("occupation-trend", &["race", "lines", "mix"]),
    ("political-power-spending-breakdown", &["parts", "ring", "mosaic"]),
    ("raid-tally", &["race", "lines"]),
    ("resource-balance", &["bars", "time"]),
    ("special-projects", &["live", "history"]),
    ("territory", &["race", "lines", "share"]),
    ("trade-flows", &["flow", "table", "matrix"]),
    ("war-contribution", &["sides", "measure"]),
    ("wars", &["gantt", "countries"]),
    ("who-spies-on-whom", &["matrix", "pairs"]),
    ("world-tension", &["tension", "race", "lines", "events"]),
];

const CATEGORY_ICONS: &[(&str, Icon)] = &[
    ("Overview", Icon::Grid),
    ("Politics", Icon::Parliament),
    ("Diplomacy", Icon::Handshake),
    ("Economy", Icon::Factory),
    ("Research", Icon::Flask),
    ("Army", Icon::Helmet),
    ("Air", Icon::Plane),
    ("Navy", Icon::Anchor),
    ("Occupation", Icon::Flag),
    ("Intelligence", Icon::Eye),
];

const KIND_ICONS: &[(&str, Icon)] = &[
    ("map", Icon::Globe),
    ("event-feed", Icon::Clock),
    ("scoreboard", Icon::Table),
    ("game-score", Icon::Grid),
    ("eapm", Icon::ChartLine),
    ("campaign-clock", Icon::Clock),
    ("national-focus", Icon::Target),
    ("ruling-party", Icon::Palette),
    ("stability", Icon::ChartLine),
    ("political-power", Icon::ChartLine),
    ("political-power-spending-breakdown", Icon::Sunburst),
    ("political-power-spending", Icon::ChartLine),
    ("command-power", Icon::ChartLine),
    ("command-power-spending", Icon::ChartLine),
    ("national-spirits", Icon::Star),
    ("spirit-history", Icon::History),
    ("idea-timeline", Icon::Layers),
    ("balance-of-power", Icon::ChartLine),
    ("next-elections", Icon::Ballot),
    ("event-choices", Icon::Ballot),
    ("decisions", Icon::Ballot),
    ("governments-in-exile", Icon::Flag),
    ("civil-wars", Icon::FlagTorn),
    ("factions", Icon::Shield),
    ("subjects", Icon::Hierarchy),
    ("wars", Icon::Shield),
    ("world-tension", Icon::ChartLine),
    ("autonomy", Icon::Link),
    ("peace-deals", Icon::Dove),
    ("territory-transfers", Icon::Flows),
    ("war-goals", Icon::Handshake),
    ("war-contribution", Icon::Swords),
    ("faction-goals", Icon::Globe),
    ("faction-upgrades", Icon::History),
    ("faction-pooled-strength", Icon::Layers),
    ("diplomatic-relations", Icon::Handshake),
    ("volunteers", Icon::Flows),
    ("diplomatic-pacts", Icon::Link),
    ("faction-strength", Icon::Shield),
    ("factories", Icon::Factory),
    ("equipment-produced", Icon::Factory),
    ("ships-produced", Icon::Ship),
    ("production-lines", Icon::Grid),
    ("equipment-stockpile", Icon::Grid),
    ("equipment-designs", Icon::Layers),
    ("resource-balance", Icon::Layers),
    ("trade-flows", Icon::Flows),
    ("fuel", Icon::ChartLine),
    ("construction-spending", Icon::Sunburst),
    ("construction-log", Icon::Hammer),
    ("fuel-branches", Icon::Droplet),
    ("lend-lease-balance", Icon::ChartBars),
    ("lend-lease-agreements", Icon::Link),
    ("market-ledger", Icon::History),
    ("international-market", Icon::Globe),
    ("production-licences", Icon::Factory),
    ("industrial-organisations", Icon::Factory),
    ("convoy-health", Icon::Anchor),
    ("dockyard-spending", Icon::Sunburst),
    ("military-factory-spending", Icon::Sunburst),
    ("active-research", Icon::Flask),
    ("research", Icon::Flask),
    ("special-projects", Icon::Flask),
    ("nuclear-arsenal", Icon::Target),
    ("doctrine-mastery", Icon::Flask),
    ("army-size", Icon::Shield),
    ("casualties", Icon::Target),
    ("land-battles", Icon::Swords),
    ("casualties-between", Icon::Target),
    ("supply-health", Icon::Shield),
    ("generals", Icon::Star),
    ("general-career", Icon::History),
    ("casualties-breakdown", Icon::Sunburst),
    ("equipment-losses", Icon::Sunburst),
    ("division-log", Icon::Shield),
    ("experience", Icon::ChartLine),
    ("army-losses-by-month", Icon::ChartLine),
    ("training-queue", Icon::Person),
    ("division-equipment", Icon::Cube),
    ("division-template", Icon::Grid),
    ("most-decorated-divisions", Icon::Star),
    ("division-service-record", Icon::Medal),
    ("air-force-size", Icon::Layers),
    ("air-kills-losses", Icon::Target),
    ("air-superiority", Icon::Plane),
    ("bombing-damage", Icon::Target),
    ("bombing-damage-breakdown", Icon::Sunburst),
    ("aces", Icon::Person),
    ("air-missions", Icon::ChartLine),
    ("air-statistics", Icon::Plane),
    ("weather-by-region", Icon::Cloud),
    ("navy-size", Icon::Flows),
    ("naval-losses", Icon::Shield),
    ("naval-battles", Icon::Anchor),
    ("ships-sunk", Icon::Ship),
    ("naval-supremacy", Icon::Anchor),
    ("minefields", Icon::Anchor),
    ("dockyards-and-repairs", Icon::Cube),
    ("refits", Icon::Cube),
    ("territory", Icon::Map),
    ("occupied-states", Icon::Globe),
    ("occupation-trend", Icon::Globe),
    ("occupation-reserve-manpower", Icon::Flag),
    ("agency-comparison", Icon::Shield),
    ("decryption", Icon::Lock),
    ("who-spies-on-whom", Icon::Target),
    ("operatives-roster", Icon::Shield),
    ("espionage-log", Icon::Eye),
    ("raid-tally", Icon::Target),
    ("raid-log", Icon::Target),
    ("intel-network-coverage", Icon::Eye),
];

pub fn category_icon(category: &str) -> Icon {
    CATEGORY_ICONS.iter().find(|(name, _)| *name == category).map_or(Icon::Layout, |(_, icon)| *icon)
}

pub fn page_icon(page: &PageId) -> Icon {
    CATEGORY_ICONS.iter().find(|(name, _)| page_id(name) == *page).map_or(Icon::Layout, |(_, icon)| *icon)
}

pub fn kind_icon(kind: &str) -> Icon {
    KIND_ICONS.iter().find(|(name, _)| *name == kind).map_or(Icon::Grid, |(_, icon)| *icon)
}

pub fn icon(view: &ViewRef) -> Icon {
    if view.kind == "eapm" && view.view == "table" {
        return Icon::Table;
    }
    kind_icon(&view.kind)
}

fn category<'a>(kind: &str, group: &'a str) -> &'a str {
    CATEGORIES.iter().find(|(_, kinds)| kinds.contains(&kind)).map_or(group, |(name, _)| *name)
}

type Place<'a> = (usize, &'a str, usize, &'a str, usize, &'a str, &'a str, &'a str);

fn place<'a>(kind: &'a str, group: &'a str, title: &'a str, label: &'a str, view: &'a str) -> Place<'a> {
    let group = category(kind, group);
    let named = CATEGORIES.iter().position(|(name, _)| *name == group);
    let rank = named.and_then(|at| CATEGORIES[at].1.iter().position(|known| *known == kind)).unwrap_or(usize::MAX);
    let order = VIEW_ORDER.iter().find(|(known, _)| *known == kind).and_then(|(_, views)| views.iter().position(|known| *known == view)).unwrap_or(usize::MAX);
    (named.unwrap_or(CATEGORIES.len()), group, rank, title, order, label, kind, view)
}

pub fn view_label(view: &views::View) -> &'static str {
    if view.label.is_empty() { view.title } else { view.label }
}

static KIN: std::sync::LazyLock<std::collections::HashMap<&'static str, Vec<&'static views::View>>> = std::sync::LazyLock::new(|| {
    let mut kin: std::collections::HashMap<&'static str, Vec<&'static views::View>> = std::collections::HashMap::new();
    for view in catalogue::views() {
        kin.entry(view.kind).or_default().push(view);
    }
    for views in kin.values_mut() {
        views.sort_by_key(|view| place(view.kind, view.group, view.title, view.label, view.view));
    }
    kin
});

#[derive(Debug, Default)]
pub struct Names {
    pub measures: Vec<&'static str>,
    pub figures: Vec<&'static str>,
}

fn kept(list: &mut Vec<&'static str>, name: &'static str) {
    if !name.is_empty() && !list.contains(&name) {
        list.push(name);
    }
}

static NAMES: std::sync::LazyLock<std::collections::HashMap<&'static str, Names>> = std::sync::LazyLock::new(|| {
    KIN.iter()
        .map(|(kind, views)| {
            let mut names = Names::default();
            for view in views {
                for spec in view.options.iter().filter(|spec| spec.label == views::MEASURE) {
                    if let views::OptionKind::Choice { choices, .. } = spec.kind.plain() {
                        for &(_, label) in choices {
                            kept(&mut names.measures, label);
                        }
                    }
                }
                for column in view.reads.iter().flat_map(|read| read.dataset.columns) {
                    if column.kind == dataset::CellKind::Value && column.label != column.key {
                        kept(&mut names.figures, column.label);
                    }
                }
            }
            (*kind, names)
        })
        .collect()
});

pub fn names(kind: &str) -> Option<&'static Names> {
    NAMES.get(kind)
}

pub fn kin(kind: &str) -> Vec<&'static views::View> {
    KIN.get(kind).cloned().unwrap_or_default()
}

pub fn switch(view: &ViewRef, title: &str) -> Option<widget_core::ViewSwitch> {
    let kin = kin(&view.kind);
    let current = kin.iter().position(|other| other.view == view.view)?;
    (kin.len() > 1).then(|| widget_core::ViewSwitch {
        label: format!("{title} view"),
        choices: kin.iter().map(|other| view_label(other).to_owned()).collect(),
        current: u16::try_from(current).unwrap_or(u16::MAX),
        icon: view_icon(kin[current]),
    })
}

pub fn view_icon(view: &views::View) -> Icon {
    use views::Family;
    match view.family {
        Family::Table => Icon::Table,
        Family::Bars if view.view == "mix" => Icon::Layers,
        Family::Bars if view.view == "butterfly" || view.label == "Butterfly" => Icon::ChartButterfly,
        Family::Bars => Icon::ChartBars,
        Family::TimeChart if matches!(view.view, "mix" | "breakdown" | "tension") => Icon::ChartArea,
        Family::TimeChart if view.view == "months" => Icon::ChartBars,
        Family::TimeChart => Icon::ChartLine,
        Family::Breakdown if view.view == "mosaic" => Icon::Grid,
        Family::Breakdown => Icon::Sunburst,
        Family::Meter => Icon::Sliders,
        Family::Card => Icon::Layout,
        Family::Flow => Icon::Flows,
        Family::HeatMatrix => Icon::Grid,
        Family::Timeline | Family::HeatLanes => Icon::Calendar,
    }
}

pub const MAP_TITLE: &str = "Campaign Map";

pub fn map_view() -> ViewRef {
    ViewRef { kind: "map".to_owned(), view: "default".to_owned() }
}

pub fn is_map(view: &ViewRef) -> bool {
    *view == map_view()
}

fn map_entry() -> ViewEntry {
    ViewEntry {
        view: map_view(),
        title: MAP_TITLE.to_owned(),
        category: category("map", "Overview").to_owned(),
        min: Size { w: 3, h: 8 },
        size: Size { w: 7, h: 11 },
        options: Vec::new(),
        times: vec![TimeKind::Follow, TimeKind::Campaign, TimeKind::Pin],
        totals: None,
        map: true,
    }
}

pub fn build() -> Catalogue {
    let mut ordered: Vec<&'static views::View> = catalogue::views().collect();
    ordered.sort_by_key(|view| place(view.kind, view.group, view.title, view.label, view.view));
    let views: Vec<ViewEntry> = std::iter::once(map_entry())
        .chain(ordered.into_iter()
        .map(|view| ViewEntry {
            view: view_ref(view),
            title: view.title.to_owned(),
            category: category(view.kind, view.group).to_owned(),
            min: MIN,
            size: if view.family == views::Family::HeatMatrix { MATRIX_SIZE } else { SIZE },
            options: view.options.iter().map(option).collect(),
            times: time_kinds(view),
            totals: view.options.iter().any(|spec| spec.name == views::flow::PERIOD.name).then(|| views::flow::PERIOD.name.to_owned()),
            map: false,
        }))
        .collect();
    let columns = app_state::layout::COLUMNS / SIZE.w;
    let mut pages: Vec<DefaultPage> = Vec::new();
    for entry in views.iter().filter(|entry| !entry.map) {
        let at = match pages.iter().position(|page| page.label == entry.category) {
            Some(at) => at,
            None => {
                pages.push(DefaultPage { id: page_id(&entry.category), label: entry.category.clone(), views: Vec::new() });
                pages.len() - 1
            }
        };
        let page = &mut pages[at];
        let n = u16::try_from(page.views.len()).unwrap_or(u16::MAX);
        let row_top = page.views.iter().skip(usize::from(n - n % columns)).map(|(_, c)| c.y).next();
        let y = match row_top {
            Some(y) => y,
            None => page.views.iter().map(|(_, c)| c.y + c.h).max().unwrap_or(0),
        };
        page.views.push((entry.view.clone(), Cell { x: n % columns * SIZE.w, y, w: SIZE.w, h: entry.size.h }));
    }
    Catalogue { views, presets: crate::presets::static_presets(), pages }
}

const RANGED: &[&str] = &[
    "air-force-size", "air-kills-losses", "air-superiority-timeline", "apm-graph", "apm-table", "army-losses-by-month", "army-size", "autonomy", "balance-of-power",
    "bombing-damage", "campaign-clock", "casualties", "civil-wars", "command-power", "construction-log", "convoy-health", "decisions", "decryption",
    "diplomatic-pacts", "division-log", "dockyard-spending", "equipment-produced", "equipment-stockpile", "espionage-log", "event-choices", "event-feed",
    "experience", "faction-strength", "faction-upgrades", "factions", "factories", "fuel-branches", "fuel", "game-score", "idea-timeline", "land-battles",
    "lend-lease-balance", "market-ledger", "military-factory-spending", "naval-battles", "naval-losses", "naval-supremacy", "navy-size", "nuclear-arsenal",
    "occupation-reserve-manpower", "occupation-trend", "peace-deals", "political-power", "raid-log", "raid-tally", "resource-balance",
    "ruling-party", "ships-produced", "ships-sunk", "special-projects", "spirit-history", "stability", "subjects", "supply-health", "territory", "war-contribution", "wars",
    "weather-by-region", "world-tension",
];

const FOLLOW_AND_PIN: &[&str] = &[
    "agency-comparison", "air-missions", "air-superiority-region", "command-power-spending", "diplomatic-relations", "equipment-designs", "faction-goals",
    "faction-pooled-strength", "governments-in-exile", "industrial-organisations", "international-market", "lend-lease-agreements", "next-elections",
    "operatives-roster", "political-power-spending", "production-licences", "production-lines", "scoreboard", "territory-transfers", "war-goals",
];

fn old_kind(view: &views::View) -> &str {
    match (view.kind, view.view) {
        ("air-superiority", "region") => "air-superiority-region",
        ("air-superiority", _) => "air-superiority-timeline",
        ("eapm", "graph") => "apm-graph",
        ("eapm", _) => "apm-table",
        ("admirals", _) => "generals",
        (kind, _) => kind,
    }
}

fn spans_time(program: views::Program) -> bool {
    matches!(program, views::Program::TimeChart(_) | views::Program::Timeline(_) | views::Program::HistoryTable(_) | views::Program::HeatLanes(_) | views::Program::Log(_) | views::Program::Stamped(views::Stamped::Log(_)))
}

pub fn time_kinds(view: &views::View) -> Vec<TimeKind> {
    if view.ranked() || matches!(view.family, views::Family::Breakdown | views::Family::Flow) {
        return vec![TimeKind::Follow, TimeKind::Pin];
    }
    let kind = old_kind(view);
    let mut kinds = vec![TimeKind::Follow];
    if !FOLLOW_AND_PIN.contains(&kind) {
        kinds.push(TimeKind::Campaign);
    }
    kinds.push(TimeKind::Pin);
    if RANGED.contains(&kind) || spans_time(view.program) {
        kinds.push(TimeKind::Range);
    }
    kinds
}

fn page_id(group: &str) -> PageId {
    PageId(group.to_lowercase().split_whitespace().collect::<Vec<_>>().join("-"))
}

pub fn unavailable() -> std::collections::BTreeMap<ViewRef, String> {
    catalogue::views()
        .filter_map(|view| {
            let why = match options(view, &std::collections::BTreeMap::new()) {
                Err(why) => Some(why),
                Ok(options) => match view.sources(&options) {
                    Err(error) => Some(error.to_string()),
                    Ok(sources) if sources.is_empty() => Some(NO_SOURCE.to_owned()),
                    Ok(_) => None,
                },
            };
            why.map(|why| (view_ref(view), why))
        })
        .collect()
}

pub const NO_SOURCE: &str = "This view reads no recorded table, so the dashboard can’t host it.";

pub fn find(view: &ViewRef) -> Option<&'static views::View> {
    catalogue::view(&view.kind, &view.view)
}

pub fn while_following(given: &std::collections::BTreeMap<String, OptionValue>, time: app_state::layout::TimeMode, last: i32) -> std::borrow::Cow<'_, std::collections::BTreeMap<String, OptionValue>> {
    let given = periods(given, time, last);
    match given {
        std::borrow::Cow::Borrowed(given) => followed(given, time),
        std::borrow::Cow::Owned(owned) => std::borrow::Cow::Owned(followed(&owned, time).into_owned()),
    }
}

fn periods(given: &std::collections::BTreeMap<String, OptionValue>, time: app_state::layout::TimeMode, last: i32) -> std::borrow::Cow<'_, std::collections::BTreeMap<String, OptionValue>> {
    use app_state::layout::TimeMode;
    let (period, since, until) = match time {
        TimeMode::Campaign => (views::flow::TOTAL, None, Some(i64::from(last))),
        TimeMode::Range { from, to } => (views::flow::TOTAL, Some(i64::from(from)), Some(i64::from(to.min(last)))),
        TimeMode::Follow | TimeMode::Pin(_) => (views::flow::RATE, None, None),
    };
    let held = matches!(given.get(views::flow::PERIOD.name), Some(OptionValue::Choice(chosen)) if chosen == period)
        && given.get(views::flow::SINCE.name) == Some(&OptionValue::Number(since))
        && given.get(views::flow::UNTIL.name) == Some(&OptionValue::Number(until));
    if held || (period == views::flow::RATE && !given.contains_key(views::flow::PERIOD.name)) {
        return std::borrow::Cow::Borrowed(given);
    }
    let mut owned = given.clone();
    owned.insert(views::flow::PERIOD.name.to_owned(), OptionValue::Choice(period.to_owned()));
    owned.insert(views::flow::SINCE.name.to_owned(), OptionValue::Number(since));
    owned.insert(views::flow::UNTIL.name.to_owned(), OptionValue::Number(until));
    std::borrow::Cow::Owned(owned)
}

fn followed(given: &std::collections::BTreeMap<String, OptionValue>, time: app_state::layout::TimeMode) -> std::borrow::Cow<'_, std::collections::BTreeMap<String, OptionValue>> {
    let recent = matches!(given.get(views::chart::PLAYBACK), Some(OptionValue::Choice(mode)) if mode == views::chart::RECENT);
    let windowed = matches!(given.get(views::chart::WINDOW.name), Some(OptionValue::Choice(window)) if window != views::chart::START);
    if !(recent || windowed) || time == app_state::layout::TimeMode::Follow {
        return std::borrow::Cow::Borrowed(given);
    }
    let mut grown = given.clone();
    if recent {
        grown.insert(views::chart::PLAYBACK.to_owned(), OptionValue::Choice(views::chart::GROW.to_owned()));
    }
    if windowed {
        grown.insert(views::chart::WINDOW.name.to_owned(), OptionValue::Choice(views::chart::START.to_owned()));
    }
    std::borrow::Cow::Owned(grown)
}

pub fn options(view: &'static views::View, given: &std::collections::BTreeMap<String, OptionValue>) -> Result<views::Options, String> {
    let given = given.iter().filter(|(name, _)| view.options.iter().any(|spec| spec.name == name.as_str())).map(|(name, value)| {
        let value = match value {
            OptionValue::Choice(choice) => views::OptionValue::Choice(Arc::from(choice.as_str())),
            OptionValue::Toggle(on) => views::OptionValue::Toggle(*on),
            OptionValue::Count(count) => views::OptionValue::Count(*count),
            OptionValue::Number(number) => views::OptionValue::Number(*number),
            OptionValue::Country(country) => views::OptionValue::Country(country.as_deref().map(Arc::from)),
            OptionValue::NoCountry => views::OptionValue::Country(None),
            OptionValue::Countries(countries) => views::OptionValue::Countries(countries.iter().map(|tag| Arc::from(tag.as_str())).collect()),
            OptionValue::Row(key) => views::OptionValue::Row(key.as_deref().map(Arc::from)),
            OptionValue::Rows(keys) => views::OptionValue::Rows(keys.iter().map(|key| Arc::from(key.as_str())).collect()),
        };
        (name.clone(), value)
    });
    view.options(given).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::{CATEGORIES, VIEW_ORDER, category, place};

    #[test]
    fn a_chosen_commander_whose_name_is_not_known_reads_not_recorded_on_its_chip_never_its_raw_key() {
        use app_state::layout::{OptionValue, ViewRef};
        let dossier = ViewRef { kind: "general-career".to_owned(), view: "dossier".to_owned() };
        let chosen = std::collections::BTreeMap::from([("leader".to_owned(), OptionValue::Row(Some("2671469662825".into())))]);
        assert_eq!(super::header_rows_label(&dossier, &chosen, |_| None, None).as_deref(), Some(widget_core::missing::NOT_RECORDED));
        assert_eq!(super::header_rows_label(&dossier, &chosen, |_| Some("Fedor von Bock".to_owned()), None).as_deref(), Some("Fedor von Bock"));
    }

    #[test]
    fn a_saved_option_the_view_no_longer_offers_is_dropped_instead_of_refusing_the_widget() {
        let view = super::find(&app_state::layout::ViewRef { kind: "world-tension".to_owned(), view: "tension".to_owned() }).expect("World Tension's stack view");
        assert!(!view.options.iter().any(|spec| spec.name == "markers"), "the stack view no longer offers threat markers");
        let saved = std::collections::BTreeMap::from([("markers".to_owned(), app_state::layout::OptionValue::Toggle(true))]);
        assert!(super::options(view, &saved).is_ok(), "a page saved while the view offered markers still draws");
    }

    #[test]
    fn a_recent_window_applies_only_while_the_widget_follows_playback_and_every_view_offering_it_names_its_length() {
        use app_state::layout::{OptionKind, OptionValue, TimeMode};
        let recent: std::collections::BTreeMap<String, OptionValue> = [(views::chart::PLAYBACK.to_owned(), OptionValue::Choice(views::chart::RECENT.to_owned()))].into();
        assert_eq!(*super::while_following(&recent, TimeMode::Follow, i32::MAX), recent, "following playback keeps the recent window");
        for time in [TimeMode::Campaign, TimeMode::Pin(40), TimeMode::Range { from: 10, to: 40 }] {
            assert_eq!(super::while_following(&recent, time, i32::MAX)[views::chart::PLAYBACK], OptionValue::Choice(views::chart::GROW.to_owned()), "{time:?} shows every hour, as the old app did");
        }
        let built = super::build();
        let mut offered = 0;
        for entry in &built.views {
            let named = |name: &str| entry.options.iter().find(|option| option.name == name);
            let names: std::collections::BTreeSet<&str> = entry.options.iter().map(|option| option.name.as_str()).collect();
            assert_eq!(names.len(), entry.options.len(), "{:?} names each of its options once", entry.view);
            if let Some(follow) = named(views::chart::PLAYBACK) {
                offered += 1;
                assert!(matches!(&follow.kind, OptionKind::Choice { choices, .. } if choices.len() == 2), "{:?}", entry.view);
                assert!(matches!(named("days").map(|days| &days.kind), Some(OptionKind::Count { min: 7, max: 3650, default: Some(_) })), "{:?} names its window length", entry.view);
                let view = super::find(&entry.view).unwrap();
                let options = super::options(view, &std::collections::BTreeMap::new()).unwrap();
                assert_eq!(view.program.trailing(&options).flatten().is_some(), options.choice(views::chart::PLAYBACK) == views::chart::RECENT, "{:?} reads its recent window from its own options", entry.view);
            }
            for bound in [views::chart::FROM.name, views::chart::TO.name] {
                if let Some(option) = named(bound) {
                    assert!(matches!(option.kind, OptionKind::Number { .. }), "{:?} {bound}", entry.view);
                }
            }
        }
        assert!(offered >= 10, "the time charts offer the follow mode: {offered}");
    }

    #[test]
    fn a_saved_option_the_view_no_longer_offers_is_left_out_and_the_widget_still_reads() {
        use app_state::layout::OptionValue;
        let view = super::find(&app_state::layout::ViewRef { kind: "equipment-stockpile".into(), view: "bars".into() }).expect("the stockpile table is catalogued");
        let saved: std::collections::BTreeMap<String, OptionValue> = [("layout".to_owned(), OptionValue::Choice("sum".to_owned()))].into();
        assert!(super::options(view, &saved).is_ok(), "a page saved before the stockpile's layout choice was retired still opens");
    }

    #[test]
    fn a_line_view_offers_its_live_windows_in_the_time_menu_and_reads_them_only_while_live() {
        use app_state::layout::{OptionKind, OptionValue, TimeKind, TimeMode};
        let built = super::build();
        let lines: Vec<_> = built.views.iter().filter(|entry| entry.options.iter().any(|option| option.name == views::chart::WINDOW.name)).collect();
        let kinds: std::collections::BTreeSet<&str> = lines.iter().map(|entry| entry.view.kind.as_str()).collect();
        let lined = ["air-force-size", "army-size", "factories", "territory"];
        let areas = ["ruling-party", "supply-health", "world-tension"];
        let timelines = ["factions", "idea-timeline", "research", "spirit-history", "wars"];
        let months = ["army-losses-by-month", "dockyard-spending", "military-factory-spending"];
        let lanes = ["air-superiority", "convoy-health", "naval-supremacy", "weather-by-region"];
        assert_eq!(kinds, lined.into_iter().chain(areas).chain(timelines).chain(months).chain(lanes).collect(), "the line views, the area charts, the signed-off timelines and the heat lanes offer the Live windows");
        for entry in &lines {
            assert_eq!(entry.times, [TimeKind::Follow, TimeKind::Campaign, TimeKind::Pin, TimeKind::Range], "{:?}: Live windows, then Whole Campaign, Up To A Date and Date Range", entry.view);
            let window = entry.options.iter().find(|option| option.name == views::chart::WINDOW.name).unwrap();
            let opens = if entry.view.kind == "weather-by-region" { "month" } else { "start" };
            assert_eq!(window.kind, OptionKind::Choice { choices: ["start", "year", "quarter", "month"].map(str::to_owned).to_vec(), default: opens.into() }, "{:?}: a new line chart grows from the campaign start, and Weather By Region opens on the last month", entry.view);
            assert!(!entry.options.iter().any(|option| option.name == views::chart::PLAYBACK || option.name == "days"), "{:?}: the old window options left the gear", entry.view);
        }
        let year = std::collections::BTreeMap::from([(views::chart::WINDOW.name.to_owned(), OptionValue::Choice(views::chart::YEAR.to_owned()))]);
        let view = app_state::layout::ViewRef { kind: "army-size".into(), view: "lines".into() };
        assert_eq!(super::window_label(&view, &year, TimeMode::Follow).as_deref(), Some("Year"), "the time chip reads Live · Year");
        assert_eq!(super::window_label(&view, &year, TimeMode::Campaign), None);
        assert_eq!(super::while_following(&year, TimeMode::Campaign, i32::MAX)[views::chart::WINDOW.name], OptionValue::Choice(views::chart::START.to_owned()), "a fixed time mode draws every hour");
        assert_eq!(*super::while_following(&year, TimeMode::Follow, i32::MAX), year);
        let period = |time: TimeMode| {
            let given = super::while_following(&year, time, 900);
            [views::flow::PERIOD.name, views::flow::SINCE.name, views::flow::UNTIL.name].map(|name| given.get(name).cloned())
        };
        let number = |n: Option<i64>| Some(OptionValue::Number(n));
        assert_eq!(period(TimeMode::Campaign), [Some(OptionValue::Choice(views::flow::TOTAL.to_owned())), number(None), number(Some(900))], "Whole Campaign totals the branch up to its last hour");
        assert_eq!(period(TimeMode::Range { from: 10, to: 2_000 }), [Some(OptionValue::Choice(views::flow::TOTAL.to_owned())), number(Some(10)), number(Some(900))], "a range totals from its start to its end, no later than the recording");
        assert_eq!(period(TimeMode::Pin(40)), [None, None, None], "a pinned date reads the rate and adds nothing");
    }

    #[test]
    fn every_group_has_its_own_default_page_in_the_old_apps_category_order() {
        let built = super::build();
        let mut groups: Vec<&str> = CATEGORIES.iter().map(|(name, _)| *name).filter(|name| built.views.iter().any(|entry| entry.category == *name)).collect();
        let others: std::collections::BTreeSet<&str> = built.views.iter().map(|entry| entry.category.as_str()).filter(|group| !CATEGORIES.iter().any(|(name, _)| name == group)).collect();
        groups.extend(others);
        assert_eq!(built.pages.iter().map(|page| page.label.as_str()).collect::<Vec<_>>(), groups, "the old app's categories in its order, then every other group by name");
        for page in &built.pages {
            let places: Vec<_> = page
                .views
                .iter()
                .map(|(view, _)| {
                    assert!(built.views.iter().any(|entry| entry.view == *view && entry.category == page.label), "{} holds only its own group's views", page.label);
                    let found = super::find(view).unwrap_or_else(|| panic!("{} places a view of the catalogue", page.label));
                    place(found.kind, found.group, found.title, found.label, found.view)
                })
                .collect();
            assert!(places.is_sorted(), "{}: its views follow the old order of their kinds, then their names", page.label);
            let cells: std::collections::BTreeSet<(u16, u16)> = page.views.iter().map(|(_, cell)| (cell.x, cell.y)).collect();
            assert_eq!(cells.len(), page.views.len(), "{}: no two views share a cell", page.label);
        }
        assert_eq!(built.pages.iter().map(|page| page.views.len()).sum::<usize>(), built.views.iter().filter(|entry| !entry.map).count(), "every view is placed once");
        let maps: Vec<_> = built.views.iter().filter(|entry| entry.map).collect();
        assert_eq!(maps.iter().map(|entry| (&entry.view, entry.category.as_str())).collect::<Vec<_>>(), [(&super::map_view(), "Overview")], "the campaign map tile is offered once, under Overview");
        assert!(!built.pages.iter().flat_map(|page| &page.views).any(|(view, _)| super::is_map(view)), "a default page makes no map: the map is loaded only where the user places it");
    }

    #[test]
    fn each_view_offers_its_old_widget_s_time_modes_and_a_race_offers_only_live_and_a_pinned_date() {
        use app_state::layout::TimeKind::{Campaign, Follow, Pin, Range};
        let built = super::build();
        let times = |kind: &str, view: &str| built.views.iter().find(|entry| entry.view.kind == kind && entry.view.view == view).map(|entry| entry.times.clone()).unwrap_or_else(|| panic!("{kind}/{view} is catalogued"));
        for (kind, view) in [("army-size", "lines"), ("casualties", "butterfly"), ("air-force-size", "lines"), ("air-kills-losses", "butterfly"), ("air-kills-losses", "breakdown"), ("bombing-damage", "default"), ("naval-supremacy", "shares"), ("territory", "lines"), ("occupation-reserve-manpower", "main"), ("decryption", "ciphers"), ("decryption", "matrix")] {
            assert_eq!(times(kind, view), [Follow, Campaign, Pin, Range], "{kind}/{view}: the old time menu offered Date range");
        }
        for (kind, view) in [("army-size", "race"), ("factories", "race"), ("air-force-size", "race"), ("territory", "race"), ("casualties", "race"), ("navy-size", "race"), ("occupation-trend", "race"), ("raid-tally", "race"), ("army-size", "mix"), ("factories", "mix"), ("air-force-size", "mix"), ("navy-size", "mix"), ("naval-losses", "mix")] {
            assert_eq!(times(kind, view), [Follow, Pin], "{kind}/{view}: a race or a mix shows one moment, so a range or the whole campaign only ever showed its end");
        }
        assert_eq!(times("territory", "share"), [Follow, Pin], "territory/share is a breakdown of one moment, like every breakdown");
        let races: Vec<_> = catalogue::views().filter(|view| view.ranked()).collect();
        assert!(races.len() >= 8, "the catalogue holds its races: {}", races.len());
        for race in races {
            assert_eq!(super::time_kinds(race), [Follow, Pin], "{}", race.id());
        }
        for (kind, view) in [("agency-comparison", "default"), ("air-missions", "default"), ("operatives-roster", "default"), ("air-superiority", "region")] {
            assert_eq!(times(kind, view), [Follow, Pin], "{kind}/{view}: the old time menu offered Live and Pinned only");
        }
        assert_eq!(times("aces", "default"), [Follow, Campaign, Pin], "the old Aces had no Date range");
        assert_eq!(times("general-career", "timeline"), [Follow, Campaign, Pin, Range], "a view that draws a stretch of time keeps its range: Pin as widget opens one");
        for entry in &built.views {
            assert_eq!(entry.times[0], Follow, "{:?}: the old app's default time was Live", entry.view);
        }
    }

    #[test]
    fn each_ranked_widget_names_its_measure_in_its_own_order_and_reads_the_label_of_the_chosen_one() {
        use app_state::layout::{OptionValue, ViewRef};
        let race = |kind: &str| ViewRef { kind: kind.into(), view: "race".into() };
        let measures = |kind: &str| super::measure(&race(kind)).map(|spec| super::labelled(&race(kind), spec.name).into_iter().map(|(_, label)| label).collect::<Vec<_>>());
        assert_eq!(measures("army-size"), Some(vec!["Fielded Manpower", "Divisions", "Line Battalions", "Support Companies", "Strength", "Equipment Value"]));
        assert_eq!(measures("factories"), Some(vec!["Available", "Built", "Top Bar"]));
        assert_eq!(measures("air-force-size"), Some(vec!["Aircraft", "Air Wings", "Manpower", "Equipment Value"]));
        assert_eq!(measures("territory"), Some(vec!["States", "Provinces", "Victory Points", "Map Area"]));
        let none = std::collections::BTreeMap::new();
        assert_eq!(["army-size", "factories", "air-force-size", "territory"].map(|kind| super::measure_label(&race(kind), &none)), [Some("Fielded Manpower"), Some("Available"), Some("Aircraft"), Some("States")], "an unset measure reads its default");
        let chosen = std::collections::BTreeMap::from([("mode".to_owned(), OptionValue::Choice("top-bar".to_owned()))]);
        assert_eq!(super::measure_label(&race("factories"), &chosen), Some("Top Bar"));
        assert_eq!(super::measure(&ViewRef { kind: "ruling-party".into(), view: "default".into() }), None, "a view without a measure has no dropdown");
    }

    #[test]
    fn the_catalogue_heads_its_groups_in_the_default_pages_order_and_lists_a_widgets_views_in_the_switchs_order() {
        let built = super::build();
        let pages: Vec<&str> = built.pages.iter().map(|page| page.label.as_str()).collect();
        let all = crate::add_widgets::cards(&built);
        let heads = |query: &str| crate::add_widgets::listing(&all, query, &crate::add_widgets::Filter::All, &[]).into_iter().map(|(group, _)| group).collect::<Vec<_>>();
        assert_eq!(heads(""), pages, "the catalogue's headings follow the old app's category order, as the default pages do");
        let narrowed = heads("s");
        assert!(narrowed.len() < pages.len() || narrowed == pages);
        assert!(narrowed.iter().map(|group| pages.iter().position(|page| page == group).unwrap()).is_sorted(), "a search keeps that order: {narrowed:?}");
        let views_of = |kind: &str| all.iter().find(|card| card.kind == kind).map(|card| card.views.iter().map(|entry| entry.view.view.as_str()).collect::<Vec<_>>()).unwrap_or_default();
        for (kind, order) in VIEW_ORDER {
            let kin = super::kin(kind);
            let named: Vec<&str> = kin.iter().map(|view| view.view).filter(|view| order.contains(view)).collect();
            assert!(named.iter().map(|view| order.iter().position(|known| known == view)).is_sorted(), "{kind}: the views the old app had keep its order: {named:?}");
            assert!(kin.iter().skip(named.len()).all(|view| !order.contains(&view.view)), "{kind}: a view the old app did not have follows them");
            let owned: Vec<String> = crate::arrange::own_views(kind).into_iter().map(|(view, _, _)| view.view).collect();
            assert_eq!(views_of(kind), kin.iter().map(|view| view.view).collect::<Vec<_>>(), "{kind}: the card lists its views in the switch's order");
            assert_eq!(owned, views_of(kind), "{kind}: the View tab lists them in that order too");
        }
        let factories: Vec<&str> = super::kin("factories").iter().map(|view| view.view).collect();
        assert_eq!(factories, ["race", "lines", "mix", "country"], "Factories reads Race, Lines, Mix as the old app did, then the view it did not have");
    }

    #[test]
    fn every_catalogue_kind_and_category_has_an_assigned_icon() {
        for (group, kinds) in CATEGORIES {
            assert!(super::CATEGORY_ICONS.iter().any(|(name, _)| name == group), "{group} has a category icon");
            for kind in *kinds {
                assert!(super::KIND_ICONS.iter().any(|(name, _)| name == kind), "{kind} has a widget icon");
            }
        }
        let built = super::build();
        for entry in &built.views {
            assert!(
                super::KIND_ICONS.iter().any(|(name, _)| *name == entry.view.kind),
                "{} is listed in KIND_ICONS",
                entry.view.kind
            );
            let _ = super::icon(&entry.view);
        }
    }

    #[test]
    fn the_page_order_does_not_depend_on_the_order_views_register_in() {
        let registered = [
            ("zeta", "Logistics", "Zeta", "Lines", "lines"),
            ("army-size", "Army", "Army Size", "Table", "table"),
            ("nuclear-arsenal", "World", "Nuclear Arsenal", "Lines", "lines"),
            ("navy-size", "Naval", "Navy Size", "Lines", "lines"),
            ("unlisted", "Army", "Bridges", "Table", "table"),
            ("casualties", "Army", "Casualties", "Lines", "lines"),
            ("alpha", "Engineering", "Alpha", "Lines", "lines"),
            ("army-size", "Army", "Army Size", "Lines", "lines"),
            ("game-score", "World", "Game Score", "Table", "table"),
            ("army-size", "Army", "Army Size", "Race", "race"),
        ];
        let order = |views: &[(&'static str, &'static str, &'static str, &'static str, &'static str)]| {
            let mut sorted = views.to_vec();
            sorted.sort_by_key(|(kind, group, title, label, view)| place(kind, group, title, label, view));
            sorted.into_iter().map(|(kind, group, _, label, _)| (category(kind, group), kind, label)).collect::<Vec<_>>()
        };
        let mut reversed = registered;
        reversed.reverse();
        assert_eq!(order(&registered), order(&reversed), "the same pages whichever batch registers first");
        assert_eq!(
            order(&registered),
            [
                ("Overview", "game-score", "Table"),
                ("Research", "nuclear-arsenal", "Lines"),
                ("Army", "army-size", "Race"),
                ("Army", "army-size", "Lines"),
                ("Army", "army-size", "Table"),
                ("Army", "casualties", "Lines"),
                ("Army", "unlisted", "Table"),
                ("Navy", "navy-size", "Lines"),
                ("Engineering", "alpha", "Lines"),
                ("Logistics", "zeta", "Lines"),
            ],
            "a kind the old app knew joins its old category in the old order with its views in their old order, a view the old app did not name follows by name, a kind it did not know follows by name, and a group it did not name follows the named ones by name"
        );
    }
    #[test]
    fn an_option_shown_by_another_leaves_the_menu_exactly_when_the_view_stops_reading_it() {
        use app_state::layout::{Catalogue, OptionValue};
        let built = super::build();
        let mut rules = 0;
        for view in catalogue::views() {
            let entry = built.view(&super::view_ref(view)).unwrap_or_else(|| panic!("{} is catalogued", view.id()));
            for (at, spec) in view.options.iter().enumerate() {
                let Some(when) = spec.kind.when() else { continue };
                let changed = match spec.default_value() {
                    views::OptionValue::Toggle(on) => OptionValue::Toggle(!on),
                    views::OptionValue::Choice(chosen) => match spec.kind.plain() {
                        views::OptionKind::Choice { choices, .. } => OptionValue::Choice(choices.iter().map(|(name, _)| *name).find(|name| **name != *chosen).unwrap_or_else(|| panic!("{}: {} offers a second choice", view.id(), spec.name)).to_owned()),
                        _ => continue,
                    },
                    _ => continue,
                };
                let by = view.options[..at].iter().find(|by| by.name == when.option).unwrap_or_else(|| panic!("{}: {} names an option before it", view.id(), spec.name));
                let values: Vec<OptionValue> = match by.kind.plain() {
                    views::OptionKind::Choice { choices, .. } => choices.iter().map(|(name, _)| OptionValue::Choice((*name).to_owned())).collect(),
                    _ => vec![OptionValue::Toggle(false), OptionValue::Toggle(true)],
                };
                for value in values {
                    rules += 1;
                    let given = std::collections::BTreeMap::from([(by.name.to_owned(), value.clone()), (spec.name.to_owned(), changed.clone())]);
                    let menu = Catalogue::shown(entry, &given).iter().any(|option| option.name == spec.name);
                    let read = super::options(view, &given).unwrap_or_else(|why| panic!("{}: {why}", view.id())).get(spec.name) != Some(&spec.default_value());
                    assert_eq!(menu, read, "{}: with {} = {value:?}, {} is in the menu exactly when the view reads its value", view.id(), by.name, spec.name);
                }
            }
        }
        let race = built.view(&app_state::layout::ViewRef { kind: "naval-losses".into(), view: "race".into() }).expect("the naval losses race is catalogued");
        let shown = |count: &str| Catalogue::shown(race, &std::collections::BTreeMap::from([("kind".to_owned(), OptionValue::Choice(count.to_owned()))])).iter().any(|option| option.name == "split");
        assert_eq!((shown("ships"), shown("convoys"), shown("both")), (false, false, true), "Split bars by kind is offered only while Count is Ships and convoys (V141.07)");
        let army = built.view(&app_state::layout::ViewRef { kind: "army-size".into(), view: "race".into() }).expect("the army size race is catalogued");
        let by_type = |measure: &str| Catalogue::shown(army, &std::collections::BTreeMap::from([("measure".to_owned(), OptionValue::Choice(measure.to_owned()))])).iter().any(|option| option.name == "byType");
        assert_eq!(
            ["manpower", "divisions", "battalions", "support", "strength", "equipment"].map(by_type),
            [false, false, true, true, false, true],
            "Split Bars Into Parts is offered only while the measure has parts"
        );
        assert!(rules >= 3, "every rule of the catalogue is checked against each value of its option");
    }
}
