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
        [] if choices.every.is_none() && let Some(n) = shown => format!("{n} {many}"),
        [] => choices.every.map_or(spec.label, |(every, _)| every).to_owned(),
        [one] => name_of(one).unwrap_or_else(|| widget_data::missing::NOT_RECORDED.to_owned()),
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

const SIBLINGS: &[((&str, &str), (&str, &str))] = &[
    (("war-contribution", "sides"), ("war-contribution", "measure")),
    (("war-contribution", "measure"), ("war-contribution", "sides")),
    (("casualties-between", "matrix"), ("casualties-between", "opponents")),
    (("who-spies-on-whom", "matrix"), ("who-spies-on-whom", "pairs")),
    (("decryption", "ciphers"), ("decryption", "matrix")),
    (("trade-flows", "flow"), ("trade-flows", "table")),
    (("bombing-damage", "default"), ("bombing-damage-breakdown", "parts")),
    (("campaign-clock", "default"), ("clock-changes", "default")),
    (("command-power", "default"), ("command-power-spending", "default")),
    (("lend-lease-balance", "default"), ("lend-lease-agreements", "default")),
    (("political-power-spending-breakdown", "parts"), ("political-power-spending", "default")),
];

pub fn companion(view: &ViewRef) -> Option<ViewRef> {
    let kin = kin(&view.kind);
    let shown = kin.iter().find(|other| other.view == view.view)?;
    let over_time = spans_time(shown.program);
    let across = kin.iter().find(|other| spans_time(other.program) != over_time).map(|other| view_ref(other));
    across.or_else(|| SIBLINGS.iter().find(|((kind, at), _)| *kind == view.kind && *at == view.view).and_then(|(_, (kind, at))| find(&ViewRef { kind: (*kind).to_owned(), view: (*at).to_owned() })).map(view_ref))
}

fn pane_title(widget: &app_state::layout::Placement, pane: &'static views::View, options: &std::collections::BTreeMap<String, OptionValue>) -> String {
    let own = find(&widget.view);
    if own.is_none_or(|own| own.kind != pane.kind) {
        return pane.title.to_owned();
    }
    let title = widget.title.clone().unwrap_or_else(|| pane.title.to_owned());
    if !spans_time(pane.program) {
        return format!("{title} \u{b7} {}", view_label(pane));
    }
    match measure_label(&view_ref(pane), options) {
        Some(measure) => format!("{title} Over Time \u{b7} {measure}"),
        None => format!("{title} Over Time"),
    }
}

pub fn lent(catalogue: &Catalogue, widget: &app_state::layout::Placement, shown: &ViewRef, country: Option<&str>, id: app_state::layout::PlacementId) -> Option<app_state::layout::Placement> {
    let view = companion(shown)?;
    let mut lent = catalogue.placement(&view, id, None)?;
    for option in &catalogue.view(&view)?.options {
        let Some(value) = widget.options.get(&option.name) else { continue };
        if !option.kind.holds(value) {
            return None;
        }
        lent.options.insert(option.name.clone(), value.clone());
    }
    let one = country.map(str::to_owned).or_else(|| match widget.options.get(views::common::COUNTRY.name) {
        Some(OptionValue::Country(Some(tag))) => Some(tag.clone()),
        _ => None,
    });
    let over_time = find(&view).filter(|shown| shown.family == views::Family::TimeChart && shown.options.iter().any(|spec| spec.name == views::common::COUNTRIES.name));
    if let (Some(tag), Some(_)) = (one, over_time) {
        lent.options.insert(views::common::COUNTRIES.name.to_owned(), OptionValue::Countries(vec![tag]));
    }
    lent.countries = widget.countries.clone();
    lent.reads = widget.reads;
    lent.title = find(&view).map(|pane| pane_title(widget, pane, &lent.options));
    Some(lent)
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

#[cfg(test)]
mod tests {
    use super::{CATEGORIES, category, place};

    #[test]
    fn a_chosen_commander_whose_name_is_not_known_reads_not_recorded_on_its_chip_never_its_raw_key() {
        use app_state::layout::{OptionValue, ViewRef};
        let dossier = ViewRef { kind: "general-career".to_owned(), view: "dossier".to_owned() };
        let chosen = std::collections::BTreeMap::from([("leader".to_owned(), OptionValue::Row(Some("2671469662825".into())))]);
        assert_eq!(super::header_rows_label(&dossier, &chosen, |_| None, None).as_deref(), Some(widget_data::missing::NOT_RECORDED));
        assert_eq!(super::header_rows_label(&dossier, &chosen, |_| Some("Fedor von Bock".to_owned()), None).as_deref(), Some("Fedor von Bock"));
    }

    #[test]
    fn a_views_companion_is_its_kinds_first_view_across_the_line_between_one_hour_and_over_time() {
        use app_state::layout::ViewRef;
        let of = |kind: &str, view: &str| super::companion(&ViewRef { kind: kind.to_owned(), view: view.to_owned() }).map(|v| (v.kind, v.view));
        let pair = |kind: &str, view: &str| Some((kind.to_owned(), view.to_owned()));
        assert_eq!(of("air-superiority", "region"), pair("air-superiority", "timeline"), "a reading by region has its timeline below it");
        assert_eq!(of("air-superiority", "timeline"), pair("air-superiority", "region"), "and a timeline has the reading at the hour");
        assert_eq!(of("faction-strength", "race"), pair("faction-strength", "lines"));
        assert_eq!(of("dockyard-spending", "parts"), pair("dockyard-spending", "months"), "a breakdown with months has them");
        assert_eq!(of("war-contribution", "sides"), pair("war-contribution", "measure"), "a kind whose views are all at the hour lends the named sibling that shows other figures");
        assert_eq!(of("political-power-spending-breakdown", "parts"), pair("political-power-spending", "default"), "a mosaic of one hour lends the spending table that names each country's costs");
        assert_eq!(of("command-power", "default"), pair("command-power-spending", "default"), "a chart with no reading at the hour lends what its points were spent on");
        assert_eq!(of("lend-lease-balance", "default"), pair("lend-lease-agreements", "default"), "a balance lends the agreements it sums");
        assert_eq!(of("campaign-clock", "default"), pair("clock-changes", "default"), "a kind of one view lends its named partner");
        assert_eq!(of("bombing-damage", "default"), pair("bombing-damage-breakdown", "parts"));
        assert_eq!(of("who-spies-on-whom", "pairs"), None, "a sibling is named one way where only one way shows more");
        for ((kind, view), (pane_kind, pane_view)) in super::SIBLINGS {
            assert!(super::find(&ViewRef { kind: (*kind).to_owned(), view: (*view).to_owned() }).is_some() && super::find(&ViewRef { kind: (*pane_kind).to_owned(), view: (*pane_view).to_owned() }).is_some(), "{kind}/{view} and its sibling {pane_kind}/{pane_view} are catalogued views");
        }
    }

    #[test]
    fn a_lent_pane_is_headed_by_what_it_shows_never_its_bare_view_label() {
        use app_state::layout::{OptionValue, PlacementId, ViewRef};
        let catalogue = super::build();
        let head = |kind: &str, view: &str, options: &[(&str, &str)]| {
            let shown = ViewRef { kind: kind.to_owned(), view: view.to_owned() };
            let mut widget = catalogue.placement(&shown, PlacementId(1), None).expect("a placement");
            for (name, value) in options {
                widget.options.insert((*name).to_owned(), OptionValue::Choice((*value).to_owned()));
            }
            super::lent(&catalogue, &widget, &shown, None, PlacementId(2)).and_then(|lent| lent.title)
        };
        assert_eq!(head("army-size", "race", &[]).as_deref(), Some("Army Size Over Time \u{b7} Fielded Manpower"), "an over-time pane names its measure");
        assert_eq!(head("faction-strength", "lines", &[]).as_deref(), Some("Faction Strength \u{b7} Race"), "a pane at the hour names the widget and its view");
        assert_eq!(head("dockyard-spending", "parts", &[]).as_deref(), Some("Dockyard Spending Over Time"));
        assert_eq!(head("campaign-clock", "default", &[]).as_deref(), Some("Pauses & Speed"), "a partner of another kind keeps its own title");
    }

    #[test]
    fn a_companion_pane_takes_every_option_its_widget_shares_and_can_show_each_of_its_values() {
        use app_state::layout::{OptionKind, OptionValue, PlacementId, ViewRef};
        let catalogue = super::build();
        for view in catalogue::views() {
            let shown = ViewRef { kind: view.kind.to_owned(), view: view.view.to_owned() };
            let Some(pane) = super::companion(&shown) else { continue };
            let (widget, lent) = (catalogue.view(&shown).expect("a catalogued view"), catalogue.view(&pane).expect("a catalogued companion"));
            for option in &lent.options {
                let Some(own) = widget.options.iter().find(|own| own.name == option.name) else { continue };
                let values = match &own.kind {
                    OptionKind::Choice { choices, .. } => choices.iter().map(|choice| OptionValue::Choice(choice.clone())).collect(),
                    kind => vec![kind.default_value()],
                };
                for value in values {
                    let mut placement = catalogue.placement(&shown, PlacementId(1), None).expect("a placement");
                    placement.options.insert(own.name.clone(), value.clone());
                    let lent = super::lent(&catalogue, &placement, &shown, None, PlacementId(2));
                    assert_eq!(lent.as_ref().and_then(|lent| lent.options.get(&option.name)), Some(&value), "{shown:?} lends {pane:?} its {} as {value:?}", own.name);
                }
            }
        }
    }

    #[test]
    fn a_drill_step_drawn_by_a_sibling_view_keeps_the_widgets_place_and_takes_the_steps_options() {
        use app_state::layout::{Cell, OptionValue, PlacementId, Share, ViewRef};
        use widget_data::drill::Sibling;
        let catalogue = super::build();
        let cell = Cell { x: Share::new(1, 3), y: 4, w: Share::new(1, 3), h: 9 };
        let mut race = catalogue.placement(&ViewRef { kind: "factories".to_owned(), view: "race".to_owned() }, PlacementId(7), Some(cell)).unwrap();
        race.options.insert("mode".to_owned(), OptionValue::Choice("built".to_owned()));
        race.zoom = 125;
        let lines = super::drawn(&catalogue, &race, &Sibling::new("lines", &[("countries", "GER")])).unwrap();
        assert_eq!((lines.view.view.as_str(), lines.id, lines.cell, lines.zoom), ("lines", PlacementId(7), cell, 125), "the sibling view is drawn in the widget's own place");
        assert_eq!(lines.options.get("mode"), Some(&OptionValue::Choice("built".to_owned())), "an option both views have keeps the widget's value");
        assert_eq!(lines.options.get("countries"), Some(&OptionValue::Countries(vec!["GER".to_owned()])), "and the step names the country it shows");
        let names = views::common::NAMES.name.to_owned();
        race.options.insert(names.clone(), OptionValue::Toggle(false));
        race.countries = app_state::layout::Countries::Group(app_state::layout::Group::Humans);
        let lines = super::drawn(&catalogue, &race, &Sibling::new("lines", &[("countries", "GER")])).unwrap();
        assert_eq!(lines.options.get(&names), Some(&OptionValue::Toggle(false)), "a widget's own value for a setting its default binds goes with it");
        assert_eq!(lines.countries, app_state::layout::Countries::Follow, "the country the step names is shown, not the widget's group");
        assert_eq!(super::drawn(&catalogue, &race, &Sibling::new("country", &[]).at(900)).map(|day| day.countries), Some(race.countries.clone()), "a step that names no country keeps the widget's group");
        let sources = super::drawn(&catalogue, &race, &Sibling::new("sources", &[("country", "GER#3"), ("group", "naval"), ("side", "From")])).unwrap();
        assert_eq!((sources.options.get("country"), sources.options.get("group")), (Some(&OptionValue::Country(Some("GER#3".to_owned()))), Some(&OptionValue::Choice("naval".to_owned()))));
        assert!(super::drawn(&catalogue, &race, &Sibling::new("nowhere", &[])).is_none(), "a view the kind does not have draws nothing");
        assert_eq!((lines.time, super::drawn(&catalogue, &race, &Sibling::new("country", &[]).at(900)).map(|day| day.time)), (race.time, Some(app_state::layout::TimeMode::Pin(900))), "a step into one hour shows that hour; any other keeps the widget's time");
        let of = |view: &str| super::over_time(&ViewRef { kind: "factories".to_owned(), view: view.to_owned() }).map(|sibling| sibling.view);
        assert_eq!(of("race"), Some("lines"), "a country's bar opens the kind's over-time view for that country");
        assert_eq!((of("lines"), of("country")), (None, None), "a view over time or of one country has no bar of a country to open");
        assert_eq!(super::unused_below(&race.view, "sources"), ["mode", "types", "split", "top", "follow", "countries"], "the settings the sibling view does not have are held while it is drawn");
    }

    #[test]
    fn default_rows_fill_the_page_and_every_list_and_chart_holds_three_rows_at_its_least() {
        use app_state::layout::Share;
        let built = super::build();
        for entry in &built.views {
            assert!(entry.least_rows <= if entry.map { 8 } else { 7 }, "{:?} is no taller at least than three rows need", entry.view);
        }
        let least = |kind: &str, view: &str| built.views.iter().find(|e| &*e.view.kind == kind && &*e.view.view == view).map(|e| e.least_rows);
        assert_eq!((least("division-log", "default"), least("scoreboard", "default"), least("factories", "lines"), least("factories", "race")), (Some(7), Some(7), Some(7), Some(7)), "a log, a table, a chart and a race show three rows or a readable plot at their least height");
        assert_eq!(least("national-focus", "default"), Some(5), "a card holds its one reading in five rows");
        assert_eq!((least("national-spirits", "default"), least("war-goals", "default"), least("faction-upgrades", "default"), least("special-projects", "live")), (Some(7), Some(7), Some(7), Some(7)), "a card that lists its readings shows three of them at its least, as any other list does");
        for page in &built.pages {
            let mut edge = Share::ZERO;
            for (at, (view, cell)) in page.views.iter().enumerate() {
                if matches!(view.kind.as_str(), "event-feed" | "casualties-between" | "design-comparison" | "template-comparison") {
                    assert_eq!(cell.w, Share::new(1, 2), "{view:?} has room for its columns");
                }
                edge = if edge == Share::WHOLE { Share::ZERO } else { edge };
                assert_eq!(cell.x, edge, "{view:?} on {:?} follows the previous widget, each row filling the width", page.id);
                edge = cell.right();
                let meets = |above: &app_state::layout::Cell| above.x < cell.right() && cell.x < above.right();
                let floor = page.views[..at].iter().filter(|(_, above)| meets(above)).map(|(_, above)| above.y + above.h).max().unwrap_or(0);
                assert_eq!(cell.y, floor, "{view:?} on {:?} sits right under the widgets above it, so a short one leaves no gap", page.id);
                assert_eq!(cell.h, built.views.iter().find(|entry| entry.view == *view).map(|entry| entry.size.h).unwrap(), "{view:?} keeps its own height");
            }
            assert_eq!(edge, Share::WHOLE, "the last row on {:?} fills its width", page.id);
        }
        let rows = |kind: &str| built.views.iter().find(|entry| &*entry.view.kind == kind).map(|entry| entry.size.h);
        assert_eq!((rows("campaign-clock"), rows("faction-strength"), rows("scoreboard"), rows("national-spirits")), (Some(7), Some(7), Some(10), Some(11)), "a widget that holds a few rows opens at the height they need, never below its least");
        for (kind, _) in super::SHORT {
            assert!(rows(kind).is_some(), "{kind} is a catalogued kind");
        }
        assert_eq!(super::kin("eapm").first().map(|v| v.view), Some("table"), "eAPM opens on the table, which answers who plays fastest; the graph's hourly rates of every country are a second view");
    }

    #[test]
    fn a_saved_option_the_view_no_longer_offers_is_dropped_instead_of_refusing_the_widget() {
        let view = super::find(&app_state::layout::ViewRef { kind: "world-tension".to_owned(), view: "tension".to_owned() }).expect("World Tension's stack view");
        assert!(!view.options.iter().any(|spec| spec.name == "markers"), "the stack view no longer offers threat markers");
        let saved = std::collections::BTreeMap::from([("markers".to_owned(), app_state::layout::OptionValue::Toggle(true))]);
        assert!(super::options(view, &saved).is_ok(), "a page saved while the view offered markers still draws");
    }

    #[test]
    fn no_view_offers_the_old_follow_mode_or_window_length_and_value_axis_bounds_are_numbers() {
        use app_state::layout::OptionKind;
        for entry in &super::build().views {
            let named = |name: &str| entry.options.iter().find(|option| option.name == name);
            let names: std::collections::BTreeSet<&str> = entry.options.iter().map(|option| option.name.as_str()).collect();
            assert_eq!(names.len(), entry.options.len(), "{:?} names each of its options once", entry.view);
            assert!(named("playback").is_none() && named("days").is_none(), "{:?}: While Following Playback and Window Length In Days left for the Live windows", entry.view);
            for bound in [views::chart::FROM.name, views::chart::TO.name] {
                if let Some(option) = named(bound) {
                    assert!(matches!(option.kind, OptionKind::Number { .. }), "{:?} {bound}", entry.view);
                }
            }
        }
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
        for (kind, view) in [("dockyard-spending", "parts"), ("military-factory-spending", "ring"), ("construction-spending", "parts")] {
            let entry = built.views.iter().find(|entry| entry.view.kind == kind && entry.view.view == view).unwrap();
            let ranged = kind != "construction-spending";
            assert_eq!(entry.times.contains(&TimeKind::Range), ranged, "{kind}/{view}: a breakdown offers a Date Range only when it reads its start");
        }
        let lines: Vec<_> = built.views.iter().filter(|entry| entry.options.iter().any(|option| option.name == views::chart::WINDOW.name)).collect();
        let kinds: std::collections::BTreeSet<&str> = lines.iter().map(|entry| entry.view.kind.as_str()).collect();
        let lined = ["air-force-size", "air-kills-losses", "army-size", "command-power", "equipment-produced", "factories", "naval-losses", "navy-size", "nuclear-arsenal", "occupation-trend", "political-power", "raid-tally", "ships-produced", "stability", "territory"];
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
            assert!(!entry.options.iter().any(|option| option.name == "playback" || option.name == "days"), "{:?}: the old window options left the gear", entry.view);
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
        let mut groups: Vec<&str> = CATEGORIES.iter().map(|named| named.label).filter(|name| built.views.iter().any(|entry| entry.category == *name)).collect();
        let others: std::collections::BTreeSet<&str> = built.views.iter().map(|entry| entry.category.as_str()).filter(|group| !CATEGORIES.iter().any(|named| named.label == *group)).collect();
        groups.extend(others);
        assert_eq!(built.pages.iter().map(|page| page.label.as_str()).collect::<Vec<_>>(), groups, "the old app's categories in its order, then every other group by name");
        assert_eq!(
            built.pages.iter().map(|page| page.id.0.as_str()).collect::<Vec<_>>(),
            ["overview", "politics", "diplomacy", "economy", "research", "army", "air", "navy", "occupation", "intelligence"],
            "each page keeps the id layouts were saved under, whatever its label reads"
        );
        for named in CATEGORIES {
            assert_eq!(super::page_icon(&super::page_id(named.label)), named.icon, "{} finds its icon by its id", named.id);
        }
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
            let cells: std::collections::BTreeSet<(app_state::layout::Share, u16)> = page.views.iter().map(|(_, cell)| (cell.x, cell.y)).collect();
            assert_eq!(cells.len(), page.views.len(), "{}: no two views share a cell", page.label);
        }
        let placed: Vec<_> = built.pages.iter().flat_map(|page| page.views.iter().map(|(view, _)| view)).collect();
        for entry in built.views.iter().filter(|entry| !entry.map) {
            let mut instances = placed.iter().copied().filter(|view| view.kind == entry.view.kind);
            let first = instances.next().expect("every widget has a starting view");
            assert!(instances.next().is_none(), "{} appears just once on the built-in pages", entry.view.kind);
            if first != &entry.view {
                let switch = super::switch(first, &entry.title).expect("alternate views remain reachable from the header");
                assert!(switch.ids.contains(&entry.view.view.as_str()), "missing alternate view {:?}", entry.view);
            }
        }
        let maps: Vec<_> = built.views.iter().filter(|entry| entry.map).collect();
        assert_eq!(maps.iter().map(|entry| (&entry.view, entry.category.as_str())).collect::<Vec<_>>(), [(&super::map_view(), "Overview")], "the campaign map tile is offered once, under Overview");
        assert!(!built.pages.iter().flat_map(|page| &page.views).any(|(view, _)| super::is_map(view)), "a default page makes no map: the map is loaded only where the user places it");
    }

    #[test]
    fn each_view_offers_its_old_widget_s_time_modes_and_a_race_offers_only_live_and_a_pinned_date() {
        use app_state::layout::TimeKind::{Campaign, Follow, Pin, Range};
        let built = super::build();
        let times = |kind: &str, view: &str| built.views.iter().find(|entry| entry.view.kind == kind && entry.view.view == view).map(|entry| entry.times.clone()).unwrap_or_else(|| panic!("{kind}/{view} is catalogued"));
        for (kind, view) in [("army-size", "lines"), ("casualties", "butterfly"), ("air-force-size", "lines"), ("air-kills-losses", "butterfly"), ("air-kills-losses", "breakdown"), ("bombing-damage", "default"), ("naval-supremacy", "shares"), ("territory", "lines"), ("occupation-reserve-manpower", "main"), ("decryption", "ciphers"), ("decryption", "matrix"), ("air-superiority", "timeline"), ("eapm", "graph"), ("eapm", "table")] {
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
        assert_eq!(measures("factories"), Some(vec!["Available", "Built"]));
        assert_eq!(measures("air-force-size"), Some(vec!["Aircraft", "Air Wings", "Manpower", "Equipment Value"]));
        assert_eq!(measures("territory"), Some(vec!["States", "Provinces", "Victory Points", "Map Area"]));
        let none = std::collections::BTreeMap::new();
        assert_eq!(["army-size", "factories", "air-force-size", "territory"].map(|kind| super::measure_label(&race(kind), &none)), [Some("Fielded Manpower"), Some("Available"), Some("Aircraft"), Some("States")], "an unset measure reads its default");
        let chosen = std::collections::BTreeMap::from([("mode".to_owned(), OptionValue::Choice("built".to_owned()))]);
        assert_eq!(super::measure_label(&race("factories"), &chosen), Some("Built"));
        assert_eq!(super::measure(&ViewRef { kind: "ruling-party".into(), view: "default".into() }), None, "a view without a measure has no dropdown");
    }

    #[test]
    fn a_view_that_draws_every_country_offers_every_country_and_one_that_needs_a_country_does_not() {
        let view = |kind: &str, view: &str| app_state::layout::ViewRef { kind: kind.into(), view: view.into() };
        assert!(super::accepts_every_country(&view("naval-battles", "default"), "country"), "a log filtered by country can show every country, so Clear Filter can be undone");
        assert!(!super::accepts_every_country(&view("national-focus", "default"), "country"), "a view that needs a country asks for one instead");
        assert!(!super::accepts_every_country(&view("naval-battles", "default"), "follow"), "only the widget's own country");
    }

    #[test]
    fn every_catalogue_kind_and_category_has_an_assigned_icon() {
        for named in CATEGORIES {
            assert_eq!(super::category_icon(named.label), named.icon, "{} has its own category icon", named.id);
            for kind in named.kinds {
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
        for view in catalogue::views() {
            let butterfly = view.family == views::Family::Bars && (view.view == "butterfly" || view.label == "Butterfly");
            assert_eq!(super::view_icon(view) == super::Icon::ChartButterfly, butterfly, "{}: a butterfly view, and only one, draws the butterfly icon", view.id());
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
            [true; 6],
            "Split Bars Into Parts is offered for every measure: manpower, divisions and strength split by army group"
        );
        assert!(rules >= 3, "every rule of the catalogue is checked against each value of its option");
    }
}

