use std::sync::Arc;

use app_state::layout::{Catalogue, Cell, DefaultPage, Is, OptionEntry, OptionKind, OptionValue, PageId, Share, Size, TimeKind, Unset, ViewEntry, ViewRef, When};
use widget_data::icons::Icon;

const ACROSS: u32 = 3;
const ROWS: u16 = 10;
const MATRIX_ROWS: u16 = 13;
const LEAST_ROWS: u16 = 7;
const CARD_LEAST_ROWS: u16 = 5;
const MAP_LEAST_ROWS: u16 = 8;

const ONE_READING: &[&str] = &["national-focus", "general-career"];

const SHORT: &[(&str, u16)] = &[
    ("campaign-clock", 7),
    ("clock-changes", 7),
    ("command-power-spending", 7),
    ("construction-spending", 8),
    ("governments-in-exile", 8),
    ("fuel-branches", 7),
    ("faction-strength", 7),
    ("war-goals", 7),
    ("faction-pooled-strength", 8),
    ("civil-wars", 7),
    ("casualties-breakdown", 7),
    ("air-statistics", 7),
    ("bombing-damage", 8),
    ("raid-tally", 7),
    ("volunteers", 7),
    ("nuclear-arsenal", 7),
    ("minefields", 7),
    ("refits", 7),
    ("occupation-reserve-manpower", 7),
    ("balance-of-power", 7),
    ("resource-balance", 8),
    ("international-market", 8),
    ("dockyard-spending", 8),
    ("war-contribution", 8),
    ("air-missions", 8),
    ("operatives-roster", 8),
    ("espionage-log", 8),
    ("raid-log", 8),
    ("general-career", 8),
    ("division-equipment", 8),
    ("division-service-record", 8),
    ("national-spirits", 11),
];

const SHORT_TITLES: &[(&str, &str)] = &[("Political Power Spending Breakdown", "PP Spending Breakdown")];

pub fn short_title(title: &str) -> Option<&'static str> {
    SHORT_TITLES.iter().find(|(whole, _)| *whole == title).map(|(_, short)| *short)
}

fn least_rows(view: &views::View) -> u16 {
    if view.family == views::Family::Card && ONE_READING.contains(&view.kind) { CARD_LEAST_ROWS } else { LEAST_ROWS }
}

fn rows(view: &views::View) -> u16 {
    let usual = SHORT.iter().find(|(kind, _)| *kind == view.kind).map(|(_, rows)| *rows);
    usual.unwrap_or(if view.family == views::Family::HeatMatrix { MATRIX_ROWS } else { ROWS }).max(least_rows(view))
}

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
        views::OptionKind::Text { max } => OptionKind::Text { max },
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
        views::Unset::Follow(_) | views::Unset::Lead(_) | views::Unset::Scoped(views::Scoped { follow: Some(_), .. }) => Unset::Follow,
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
        [] if choices.every.is_none() && let Some(n) = shown.filter(|&n| n > 0) => format!("{n} {many}"),
        [] => choices.every.map_or(spec.label, |(every, _)| every).to_owned(),
        [one] => name_of(one).unwrap_or_else(|| (*one).to_owned()),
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

struct Category {
    id: &'static str,
    label: &'static str,
    icon: Icon,
    kinds: &'static [&'static str],
}

const CATEGORIES: &[Category] = &[
    Category {
        id: "overview",
        label: "Overview",
        icon: Icon::Grid,
        kinds: &[
            "map",
            "event-feed",
            "scoreboard",
            "world-tension",
            "faction-strength",
            "game-score",
            "eapm",
            "campaign-clock",
            "clock-changes",
        ],
    },
    Category {
        id: "politics",
        label: "Politics",
        icon: Icon::Parliament,
        kinds: &[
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
    },
    Category {
        id: "diplomacy",
        label: "Diplomacy",
        icon: Icon::Handshake,
        kinds: &[
            "factions",
            "subjects",
            "wars",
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
        ],
    },
    Category {
        id: "economy",
        label: "Economy",
        icon: Icon::Factory,
        kinds: &[
            "factories",
            "production-lines",
            "equipment-stockpile",
            "equipment-produced",
            "ships-produced",
            "construction-spending",
            "equipment-designs",
            "design-comparison",
            "resource-balance",
            "trade-flows",
            "fuel",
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
    },
    Category { id: "research", label: "Research", icon: Icon::Flask, kinds: &["active-research", "research", "doctrine-mastery", "special-projects", "nuclear-arsenal"] },
    Category {
        id: "army",
        label: "Army",
        icon: Icon::Helmet,
        kinds: &[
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
            "template-comparison",
            "most-decorated-divisions",
            "division-service-record",
        ],
    },
    Category {
        id: "air",
        label: "Air",
        icon: Icon::Plane,
        kinds: &[
            "air-force-size",
            "air-kills-losses",
            "air-superiority",
            "bombing-damage",
            "bombing-damage-breakdown",
            "aces",
            "air-missions",
            "air-statistics",
            "weather-by-region",
        ],
    },
    Category {
        id: "navy",
        label: "Navy",
        icon: Icon::Anchor,
        kinds: &[
            "navy-size",
            "naval-losses",
            "naval-battles",
            "ships-sunk",
            "naval-supremacy",
            "minefields",
            "dockyards-and-repairs",
            "refits",
        ],
    },
    Category { id: "occupation", label: "Occupation", icon: Icon::Flag, kinds: &["territory", "occupied-states", "occupation-trend", "occupation-reserve-manpower"] },
    Category {
        id: "intelligence",
        label: "Intelligence",
        icon: Icon::Eye,
        kinds: &[
            "agency-comparison",
            "agency-upgrades",
            "decryption",
            "who-spies-on-whom",
            "operatives-roster",
            "espionage-log",
            "raid-tally",
            "raid-log",
            "intel-network-coverage",
        ],
    },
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
    ("eapm", &["table", "graph", "players"]),
    ("equipment-losses", &["parts", "ring", "mosaic"]),
    ("equipment-produced", &["mix", "race", "lines", "table"]),
    ("equipment-stockpile", &["bars", "time"]),
    ("event-feed", &["default", "cards"]),
    ("faction-pooled-strength", &["resources", "manpower", "research", "doctrine"]),
    ("faction-strength", &["race", "lines"]),
    ("factories", &["race", "lines", "mix", "country", "sources"]),
    ("fuel", &["default", "day"]),
    ("fuel-branches", &["bars", "time"]),
    ("game-score", &["table", "race", "lines"]),
    ("general-career", &["timeline", "dossier"]),
    ("international-market", &["contracts", "requests", "inventory"]),
    ("military-factory-spending", &["parts", "ring", "mosaic", "months"]),
    ("naval-losses", &["race", "lines", "mix"]),
    ("naval-supremacy", &["shares", "timeline"]),
    ("weather-by-region", &["default", "temperature", "modifiers"]),
    ("navy-size", &["race", "lines", "mix"]),
    ("ships-produced", &["race", "lines", "mix", "table"]),
    ("nuclear-arsenal", &["race", "lines", "mix"]),
    ("occupation-reserve-manpower", &["main", "breakdown"]),
    ("occupation-trend", &["lines", "race", "mix"]),
    ("political-power-spending-breakdown", &["parts", "ring", "mosaic"]),
    ("raid-tally", &["race", "lines"]),
    ("resource-balance", &["bars", "time"]),
    ("special-projects", &["live", "history"]),
    ("stability", &["default", "factors"]),
    ("territory", &["race", "lines", "share"]),
    ("trade-flows", &["flow", "table", "matrix"]),
    ("war-contribution", &["sides", "measure"]),
    ("wars", &["gantt", "countries"]),
    ("who-spies-on-whom", &["matrix", "pairs"]),
    ("world-tension", &["tension", "race", "lines", "events"]),
];

const KIND_ICONS: &[(&str, Icon)] = &[
    ("map", Icon::Globe),
    ("event-feed", Icon::Clock),
    ("scoreboard", Icon::Table),
    ("game-score", Icon::Grid),
    ("eapm", Icon::ChartLine),
    ("campaign-clock", Icon::Clock),
    ("clock-changes", Icon::Clock),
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
    ("design-comparison", Icon::Table),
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
    ("template-comparison", Icon::Table),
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
    ("agency-upgrades", Icon::Shield),
    ("decryption", Icon::Lock),
    ("who-spies-on-whom", Icon::Target),
    ("operatives-roster", Icon::Spy),
    ("espionage-log", Icon::Eye),
    ("raid-tally", Icon::Target),
    ("raid-log", Icon::Target),
    ("intel-network-coverage", Icon::Eye),
];

pub fn category_icon(category: &str) -> Icon {
    CATEGORIES.iter().find(|named| named.label == category).map_or(Icon::Layout, |named| named.icon)
}

pub fn page_icon(page: &PageId) -> Icon {
    CATEGORIES.iter().find(|named| named.id == page.0).map_or(Icon::Layout, |named| named.icon)
}

pub fn kind_icon(kind: &str) -> Icon {
    KIND_ICONS.iter().find(|(name, _)| *name == kind).map_or(Icon::Grid, |(_, icon)| *icon)
}

pub fn icon(view: &ViewRef) -> Icon {
    if view.kind == "eapm" && matches!(view.view.as_str(), "table" | "players") {
        return Icon::Table;
    }
    kind_icon(&view.kind)
}

fn category<'a>(kind: &str, group: &'a str) -> &'a str {
    CATEGORIES.iter().find(|named| named.kinds.contains(&kind)).map_or(group, |named| named.label)
}

type Place<'a> = (usize, &'a str, usize, &'a str, usize, &'a str, &'a str, &'a str);

fn place<'a>(kind: &'a str, group: &'a str, title: &'a str, label: &'a str, view: &'a str) -> Place<'a> {
    let group = category(kind, group);
    let named = CATEGORIES.iter().position(|named| named.label == group);
    let rank = named.and_then(|at| CATEGORIES[at].kinds.iter().position(|known| *known == kind)).unwrap_or(usize::MAX);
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

pub fn switch(view: &ViewRef, title: &str) -> Option<widget_data::ViewSwitch> {
    let kin = kin(&view.kind);
    let current = kin.iter().position(|other| other.view == view.view)?;
    (kin.len() > 1).then(|| widget_data::ViewSwitch {
        label: format!("{title} view"),
        choices: kin.iter().map(|other| view_label(other).to_owned()).collect(),
        ids: kin.iter().map(|other| other.view).collect(),
        current: u16::try_from(current).unwrap_or(u16::MAX),
        icon: view_icon(kin[current]),
    })
}

const LONE_BUTTERFLIES: &[(&str, &str)] = &[("bombing-damage", "default"), ("air-statistics", "default"), ("lend-lease-balance", "default")];

pub fn view_icon(view: &views::View) -> Icon {
    use views::Family;
    match view.family {
        Family::Table if view.kind == "event-feed" && view.view == "cards" => Icon::Cards,
        Family::Table if view.kind == "event-feed" => Icon::List,
        Family::Table => Icon::Table,
        Family::Bars if view.view == "mix" => Icon::Layers,
        Family::Bars if view.view == "butterfly" || LONE_BUTTERFLIES.contains(&(view.kind, view.view)) => Icon::ChartButterfly,
        Family::Bars => Icon::ChartBars,
        Family::TimeChart if matches!(view.view, "mix" | "breakdown" | "tension") => Icon::ChartArea,
        Family::TimeChart if view.view == "months" => Icon::ChartBars,
        Family::TimeChart => Icon::ChartLine,
        Family::Breakdown if view.view == "mosaic" => Icon::Grid,
        Family::Breakdown => Icon::Sunburst,
        Family::Meter => Icon::Sliders,
        Family::Card | Family::Upgrades => Icon::Layout,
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
        least_rows: MAP_LEAST_ROWS,
        size: Size { w: Share::new(7, 12), h: 11 },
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
            least_rows: least_rows(view),
            size: Size { w: Share::new(1, ACROSS), h: rows(view) },
            options: view.options.iter().map(option).chain(view.looks().into_iter().map(option)).collect(),
            times: time_kinds(view),
            totals: view.options.iter().any(|spec| spec.name == views::flow::PERIOD.name).then(|| views::flow::PERIOD.name.to_owned()),
            map: false,
        }))
        .collect();
    let pages = views.chunk_by(|a, b| a.category == b.category).filter_map(default_page).collect();
    Catalogue { views, presets: crate::presets::static_presets(), pages, widgets: Default::default() }
}

fn default_page(entries: &[ViewEntry]) -> Option<DefaultPage> {
    let mut kinds = std::collections::BTreeSet::new();
    let starters: Vec<_> = entries.iter().filter(|entry| !entry.map && kinds.insert(&entry.view.kind)).collect();
    let label = starters.first()?.category.clone();
    let mut page = DefaultPage { id: page_id(&label), label, views: Vec::with_capacity(starters.len()) };
    let mut remaining = starters.as_slice();
    while !remaining.is_empty() {
        let wide = matches!(remaining[0].view.kind.as_str(), "event-feed" | "casualties-between" | "equipment-designs" | "division-template");
        let pair = remaining.len() == 4 || (wide && remaining.len() > 3);
        let count = remaining.len().min(if pair { 2 } else { ACROSS as usize });
        let (row, rest) = remaining.split_at(count);
        let columns = count as u32;
        for (x, entry) in (0..columns).zip(row) {
            let (x, w) = (Share::new(x, columns), Share::new(1, columns));
            let y = page.views.iter().filter(|(_, above)| above.x < x.plus(w) && x < above.right()).map(|(_, above)| above.y + above.h).max().unwrap_or(0);
            page.views.push((entry.view.clone(), Cell { x, y, w, h: entry.size.h }));
        }
        remaining = rest;
    }
    Some(page)
}

const RANGED: &[&str] = &[
    "air-force-size", "air-kills-losses", "air-superiority", "army-losses-by-month", "army-size", "autonomy", "balance-of-power",
    "bombing-damage", "campaign-clock", "casualties", "civil-wars", "command-power", "construction-log", "convoy-health", "decisions", "decryption",
    "diplomatic-pacts", "division-log", "dockyard-spending", "eapm", "equipment-produced", "equipment-stockpile", "espionage-log", "event-choices", "event-feed",
    "experience", "faction-strength", "faction-upgrades", "factions", "factories", "fuel-branches", "fuel", "game-score", "idea-timeline", "land-battles",
    "lend-lease-balance", "market-ledger", "military-factory-spending", "naval-battles", "naval-losses", "naval-supremacy", "navy-size", "nuclear-arsenal",
    "occupation-reserve-manpower", "occupation-trend", "peace-deals", "political-power", "raid-log", "raid-tally", "resource-balance",
    "ruling-party", "ships-produced", "ships-sunk", "special-projects", "spirit-history", "stability", "subjects", "supply-health", "territory", "war-contribution", "wars",
    "weather-by-region", "world-tension",
];

const FOLLOW_AND_PIN: &[&str] = &[
    "agency-comparison", "agency-upgrades", "air-missions", "command-power-spending", "design-comparison", "diplomatic-relations", "equipment-designs", "faction-goals",
    "faction-pooled-strength", "governments-in-exile", "industrial-organisations", "international-market", "lend-lease-agreements", "next-elections",
    "operatives-roster", "political-power-spending", "production-licences", "production-lines", "scoreboard", "template-comparison", "territory-transfers", "war-goals",
];

const FOLLOW_AND_PIN_VIEWS: &[(&str, &str)] = &[("air-superiority", "region")];

fn follows_and_pins(view: &views::View) -> bool {
    FOLLOW_AND_PIN.contains(&view.kind) || FOLLOW_AND_PIN_VIEWS.contains(&(view.kind, view.view))
}

fn ranged(view: &views::View) -> bool {
    RANGED.contains(&view.kind) && !FOLLOW_AND_PIN_VIEWS.contains(&(view.kind, view.view))
}

fn pane_title(widget: &app_state::layout::Placement, pane: &'static views::View, options: &std::collections::BTreeMap<String, OptionValue>) -> String {
    let own = find(&widget.view);
    if own.is_none_or(|own| own.kind != pane.kind) {
        return pane.title.to_owned();
    }
    if !spans_time(pane.program) {
        return view_label(pane).to_owned();
    }
    match measure_label(&view_ref(pane), options) {
        Some(measure) => format!("Over Time \u{b7} {measure}"),
        None => "Over Time".to_owned(),
    }
}

pub fn stacked(catalogue: &Catalogue, widget: &app_state::layout::Placement, view: &ViewRef, id: app_state::layout::PlacementId) -> Option<app_state::layout::Placement> {
    if view.kind != widget.view.kind {
        return None;
    }
    let mut pane = catalogue.placement(view, id, None)?;
    let entry = catalogue.view(view)?;
    for option in &entry.options {
        let held = [widget.options.get(&option.name), widget.aside.get(&option.name)];
        if let Some(value) = held.into_iter().flatten().find(|value| option.kind.holds(value)) {
            pane.options.insert(option.name.clone(), value.clone());
        }
    }
    pane.countries = widget.countries.clone();
    pane.zoom = widget.zoom;
    pane.reads = widget.reads;
    pane.time = app_state::layout::kept_time(widget.time, &entry.times_for(&pane.options));
    pane.table = widget.table.clone();
    pane.folded = widget.folded.clone();
    pane.cell = widget.cell;
    pane.title = find(view).map(|shown| pane_title(widget, shown, &pane.options));
    Some(pane)
}

pub fn over_time(view: &ViewRef) -> Option<&'static views::View> {
    let kin = kin(&view.kind);
    let shown = kin.iter().find(|other| other.view == view.view)?;
    let ranked = shown.family == views::Family::Bars && shown.choose.is_none() && !spans_time(shown.program);
    kin.iter().find(|other| ranked && spans_time(other.program) && other.options.iter().any(|spec| spec.name == views::common::COUNTRIES.name)).copied()
}

pub fn drawn(catalogue: &Catalogue, placement: &app_state::layout::Placement, sibling: &widget_data::drill::Sibling) -> Option<app_state::layout::Placement> {
    let view = ViewRef { kind: placement.view.kind.clone(), view: sibling.view.to_string() };
    let mut drawn = catalogue.placement(&view, placement.id, Some(placement.cell))?;
    let schema = catalogue.view(&view)?;
    for (name, value) in &placement.options {
        if schema.options.iter().any(|option| option.name == *name) {
            drawn.options.insert(name.clone(), value.clone());
        }
    }
    let mut chosen = false;
    for (name, value) in &sibling.options {
        let value = value.to_string();
        match drawn.options.get_mut(&**name) {
            Some(held @ (OptionValue::Country(_) | OptionValue::NoCountry)) => {
                *held = OptionValue::Country(Some(value));
                chosen = true;
            }
            Some(held @ OptionValue::Countries(_)) => {
                *held = OptionValue::Countries(vec![value]);
                chosen = true;
            }
            Some(held @ OptionValue::Choice(_)) => *held = OptionValue::Choice(value),
            _ => {}
        }
    }
    drawn.countries = if chosen { app_state::layout::Countries::Follow } else { placement.countries.clone() };
    drawn.reads = placement.reads;
    drawn.zoom = placement.zoom;
    drawn.time = sibling.hour.map_or(placement.time, app_state::layout::TimeMode::Pin);
    drawn.title.clone_from(&placement.title);
    drawn.preset.clone_from(&placement.preset);
    Some(drawn)
}

pub fn unused_below(view: &ViewRef, drawn: &str) -> Vec<&'static str> {
    let kin = kin(&view.kind);
    let (Some(shown), Some(drawn)) = (kin.iter().find(|other| other.view == view.view), kin.iter().find(|other| other.view == drawn)) else { return Vec::new() };
    shown.options.iter().map(|spec| spec.name).filter(|name| drawn.options.iter().all(|spec| spec.name != *name)).collect()
}

fn spans_time(program: views::Program) -> bool {
    matches!(program, views::Program::TimeChart(_) | views::Program::Timeline(_) | views::Program::HistoryTable(_) | views::Program::HeatLanes(_) | views::Program::Log(_) | views::Program::Stamped(views::Stamped::Log(_)))
}

pub fn time_kinds(view: &views::View) -> Vec<TimeKind> {
    if view.ranked() || matches!(view.family, views::Family::Breakdown | views::Family::Flow) {
        let from_a_start = view.family == views::Family::Breakdown && view.starts().contains(&true);
        return if from_a_start { vec![TimeKind::Follow, TimeKind::Pin, TimeKind::Range] } else { vec![TimeKind::Follow, TimeKind::Pin] };
    }
    let mut kinds = vec![TimeKind::Follow];
    if !follows_and_pins(view) {
        kinds.push(TimeKind::Campaign);
    }
    kinds.push(TimeKind::Pin);
    if ranged(view) || spans_time(view.program) {
        kinds.push(TimeKind::Range);
    }
    kinds
}

fn page_id(category: &str) -> PageId {
    match CATEGORIES.iter().find(|named| named.label == category) {
        Some(named) => PageId(named.id.to_owned()),
        None => PageId(category.to_lowercase().split_whitespace().collect::<Vec<_>>().join("-")),
    }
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

pub fn accepts_every_country(view: &ViewRef, option: &str) -> bool {
    option == app_state::layout::COUNTRY_OPTION && find(view).is_some_and(|found| found.choose.is_none_or(|choose| choose.option != option))
}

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
    let windowed = matches!(given.get(views::chart::WINDOW.name), Some(OptionValue::Choice(window)) if window != views::chart::START);
    if !windowed || time == app_state::layout::TimeMode::Follow {
        return std::borrow::Cow::Borrowed(given);
    }
    let mut grown = given.clone();
    grown.insert(views::chart::WINDOW.name.to_owned(), OptionValue::Choice(views::chart::START.to_owned()));
    std::borrow::Cow::Owned(grown)
}

pub fn options(view: &'static views::View, given: &std::collections::BTreeMap<String, OptionValue>) -> Result<views::Options, String> {
    let looks = view.looks();
    let given = given.iter().filter(|(name, _)| view.options.iter().chain(looks.iter().copied()).any(|spec| spec.name == name.as_str())).map(|(name, value)| {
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
            OptionValue::Text(text) => views::OptionValue::Text(Arc::from(text.as_str())),
        };
        (name.clone(), value)
    });
    view.options(given).map_err(|error| error.to_string())
}
