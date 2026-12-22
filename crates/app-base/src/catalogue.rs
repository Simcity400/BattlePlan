use std::sync::Arc;

use app_state::layout::{Catalogue, Cell, Change, DefaultPage, Is, OptionEntry, OptionKind, OptionValue, PageId, PlacementId, Share, Size, TimeKind, TimeMode, Unset, ViewEntry, ViewRef, When};
use widget_data::icons::Icon;

const ACROSS: u32 = 3;
const ROWS: u16 = 10;
const MATRIX_ROWS: u16 = 13;
const LEAST_ROWS: u16 = 7;
const CARD_LEAST_ROWS: u16 = 5;
const MAP_LEAST_ROWS: u16 = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Time {
    Range,
    Campaign,
    Hour,
}

#[derive(Clone, Copy)]
struct Shown {
    view: &'static str,
    time: Option<Time>,
    switcher: Option<Icon>,
    icon: Option<Icon>,
}

const fn shown(view: &'static str) -> Shown {
    Shown { view, time: None, switcher: None, icon: None }
}

impl Shown {
    const fn time(self, time: Time) -> Shown {
        Shown { time: Some(time), ..self }
    }

    const fn switcher(self, icon: Icon) -> Shown {
        Shown { switcher: Some(icon), ..self }
    }

    const fn icon(self, icon: Icon) -> Shown {
        Shown { icon: Some(icon), ..self }
    }
}

#[derive(Clone, Copy)]
struct Kind {
    kind: &'static str,
    icon: Icon,
    time: Time,
    rows: Option<u16>,
    compact_card: bool,
    views: &'static [Shown],
}

const fn kind(kind: &'static str, icon: Icon, time: Time) -> Kind {
    Kind { kind, icon, time, rows: None, compact_card: false, views: &[] }
}

impl Kind {
    const fn rows(self, rows: u16) -> Kind {
        Kind { rows: Some(rows), ..self }
    }

    const fn compact_card(self) -> Kind {
        Kind { compact_card: true, ..self }
    }

    fn view(&self, view: &str) -> Option<&'static Shown> {
        self.views.iter().find(|shown| shown.view == view)
    }
}

fn row(kind: &str) -> Option<(usize, usize, &'static Kind)> {
    CATEGORIES.iter().enumerate().find_map(|(at, category)| category.kinds.iter().position(|row| row.kind == kind).map(|rank| (at, rank, &category.kinds[rank])))
}

fn shown_as(view: &views::View) -> Option<&'static Shown> {
    row(view.kind).and_then(|(_, _, row)| row.view(view.view))
}

const SHORT_TITLES: &[(&str, &str)] = &[("Political Power Spending Breakdown", "PP Spending Breakdown")];

pub fn short_title(title: &str) -> Option<&'static str> {
    SHORT_TITLES.iter().find(|(whole, _)| *whole == title).map(|(_, short)| *short)
}

fn least_rows(view: &views::View) -> u16 {
    if view.family == views::Family::Card && row(view.kind).is_some_and(|(_, _, row)| row.compact_card) { CARD_LEAST_ROWS } else { LEAST_ROWS }
}

fn rows(view: &views::View) -> u16 {
    let usual = row(view.kind).and_then(|(_, _, row)| row.rows);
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
        views::OptionKind::Measure { .. } | views::OptionKind::Shown { .. } => unreachable!("expected a plain option"),
    };
    let when = spec.kind.when().map(|when| When {
        option: when.option.to_owned(),
        is: match when.is {
            views::Is::Equal(value) => Is::Choices(vec![value.to_owned()]),
            views::Is::OneOf(values) => Is::Choices(values.iter().map(|value| (*value).to_owned()).collect()),
            views::Is::On => Is::Toggle(true),
            views::Is::Off => Is::Toggle(false),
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

pub fn header_rows_label(view: &ViewRef, options: &std::collections::BTreeMap<String, OptionValue>, name_of: impl FnOnce(&str) -> Option<String>, shown: Option<usize>) -> Option<String> {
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

enum TileOption {
    Choice(&'static str, &'static str),
    Toggle(&'static str, bool),
    Top(u32),
    EveryCountry,
    FlagsOnly(&'static str),
    Drill(&'static [&'static str]),
}

use TileOption::Choice;

struct Tile {
    kind: &'static str,
    view: &'static str,
    rows: Option<u16>,
    title: Option<&'static str>,
    options: &'static [TileOption],
    time: TimeMode,
    below: Option<&'static Tile>,
}

const fn tile(kind: &'static str, view: &'static str) -> Tile {
    Tile { kind, view, rows: None, title: None, options: &[], time: TimeMode::Follow, below: None }
}

impl Tile {
    fn view_ref(&self) -> ViewRef {
        ViewRef { kind: self.kind.to_owned(), view: self.view.to_owned() }
    }

    const fn options(self, options: &'static [TileOption]) -> Self {
        Self { options, ..self }
    }

    const fn rows(self, rows: u16) -> Self {
        Self { rows: Some(rows), ..self }
    }

    const fn titled(self, title: &'static str) -> Self {
        Self { title: Some(title), ..self }
    }

    const fn campaign(self) -> Self {
        Self { time: TimeMode::Campaign, ..self }
    }

    const fn above(self, below: &'static Tile) -> Self {
        Self { below: Some(below), ..self }
    }

    fn column(&self) -> impl Iterator<Item = &Tile> {
        std::iter::successors(Some(self), |tile| tile.below)
    }

    fn placement(&self, catalogue: &Catalogue, category: &str, id: PlacementId, cell: Cell) -> app_state::layout::Placement {
        let mut placement = catalogue.placement(&self.view_ref(), id, Some(cell)).expect("built-in widget view");
        for option in self.options {
            let (name, value) = match *option {
                Choice(name, value) => (name, OptionValue::Choice(value.to_owned())),
                TileOption::Toggle(name, on) => (name, OptionValue::Toggle(on)),
                TileOption::Top(count) => (views::common::TOP.name, OptionValue::Count(Some(count))),
                TileOption::EveryCountry => (app_state::layout::COUNTRY_OPTION, OptionValue::NoCountry),
                TileOption::FlagsOnly(column) => {
                    placement.table.columns.entry(column.to_owned()).or_default().names = Some(false);
                    continue;
                }
                TileOption::Drill(steps) => {
                    placement.root = steps.iter().map(|step| (*step).to_owned()).collect();
                    continue;
                }
            };
            placement = catalogue.changed(&placement, Change::Option(name.to_owned(), value)).expect("built-in widget option");
        }
        let preset = catalogue.presets.iter().find(|preset| {
            self.title.map_or(preset.category == category, |title| preset.title == title) && preset.matches(&placement)
        });
        if let Some(preset) = preset {
            placement.preset = Some(preset.id.clone());
        } else {
            placement.title = self.title.map(str::to_owned);
        }
        catalogue.changed(&placement, Change::Time(self.time)).expect("built-in widget time")
    }
}

struct Category {
    id: &'static str,
    label: &'static str,
    icon: Icon,
    kinds: &'static [Kind],
    page: &'static [Tile],
}

const CAMPAIGN_OVERVIEW: &[Tile] = &[
    tile("scoreboard", "default"),
    tile("factories", "race").options(&[Choice("mode", "available")]),
    tile("campaign-clock", "default").above(&tile("clock-changes", "default")),

    tile("equipment-produced", "mix").options(&[Choice("period", "total"), Choice("count", "ic")]),
    tile("trade-flows", "flow").options(&[Choice("measure", "ic"), TileOption::Top(5)]).campaign(),
    tile("ships-produced", "mix").options(&[Choice("period", "total"), Choice("count", "ic")]),

    tile("army-size", "race").options(&[Choice("measure", "manpower")]),
    tile("air-force-size", "lines").options(&[Choice("measure", "planes"), Choice("window", "start")]),
    tile("navy-size", "lines").options(&[Choice("window", "start")]),

    tile("casualties", "butterfly"),
    tile("air-kills-losses", "butterfly"),
    tile("naval-battles", "default").options(&[TileOption::EveryCountry]),

    tile("territory", "lines").options(&[Choice("measure", "states"), Choice("rule", "controlled"), Choice("window", "start")]),
    tile("casualties-between", "matrix"),
    tile("game-score", "lines"),

    tile("peace-deals", "default"),
    tile("territory-transfers", "default"),
    tile("lend-lease-balance", "default").options(&[Choice("measure", "industry")]),

    tile("eapm", "players"),
    tile("world-tension", "tension").options(&[Choice("window", "start")]),
    tile("faction-strength", "lines").options(&[Choice("measure", "territory"), Choice("territoryMeasure", "states"), Choice("rule", "controlled")]),
];

const COUNTRY_OVERVIEW: &[Tile] = &[
    tile("factories", "sources").options(&[Choice("group", "civilian"), Choice("side", "Used")]),
    tile("military-factory-spending", "ring"),
    tile("construction-spending", "ring"),

    tile("political-power-spending-breakdown", "ring"),
    tile("national-focus", "default"),
    tile("dockyard-spending", "ring"),

    tile("event-feed", "cards").options(&[TileOption::Toggle("oneCountry", true)]),
    tile("research", "technologies"),
    tile("doctrine-mastery", "default"),

    tile("army-losses-by-month", "default").options(&[Choice("columns", "month")]),
    tile("equipment-produced", "country"),
    tile("casualties-between", "opponents"),

    tile("ships-produced", "country"),
    tile("spirit-history", "default"),
    tile("resource-balance", "time"),

    tile("idea-timeline", "default"),
    tile("equipment-stockpile", "bars"),
    tile("ruling-party", "default"),

    tile("equipment-losses", "ring"),
    tile("fuel-branches", "time"),
    tile("bombing-damage-breakdown", "ring"),
];

const POLITICS: &[Tile] = &[
    tile("stability", "default"),
    tile("national-focus", "default"),
    tile("ruling-party", "default"),

    tile("idea-timeline", "default"),
    tile("political-power-spending-breakdown", "ring"),
    tile("spirit-history", "default"),

    tile("decisions", "default"),
    tile("political-power", "country"),
    tile("event-choices", "default"),

    tile("command-power", "default"),
    tile("next-elections", "default"),
    tile("autonomy", "meters"),

    tile("civil-wars", "default"),
    tile("subjects", "default"),
    tile("balance-of-power", "default"),
];

const DIPLOMACY: &[Tile] = &[
    tile("factions", "default"),
    tile("diplomatic-relations", "default"),
    tile("faction-strength", "lines").options(&[Choice("measure", "factories")]),

    tile("wars", "countries"),
    tile("world-tension", "lines"),
    tile("event-feed", "cards"),

    tile("trade-flows", "flow").options(&[Choice("measure", "ic")]).campaign(),
    tile("war-contribution", "sides").options(&[TileOption::EveryCountry]),
    tile("diplomatic-pacts", "default"),

    tile("peace-deals", "default"),
    tile("territory-transfers", "default"),
    tile("who-spies-on-whom", "matrix"),

    tile("volunteers", "default"),
    tile("lend-lease-balance", "default").options(&[Choice("measure", "industry")]),
    tile("war-goals", "default"),

    tile("faction-goals", "default"),
    tile("faction-pooled-strength", "resources"),
    tile("faction-upgrades", "default"),

    tile("subjects", "default"),
    tile("autonomy", "lines"),
    tile("governments-in-exile", "default"),
];

const ECONOMY: &[Tile] = &[
    tile("factories", "lines"),
    tile("equipment-produced", "country"),
    tile("construction-spending", "ring"),

    tile("military-factory-spending", "months"),
    tile("equipment-stockpile", "time"),
    tile("dockyard-spending", "months"),

    tile("production-lines", "default"),
    tile("construction-log", "default"),
    tile("ships-produced", "country"),

    tile("resource-balance", "bars"),
    tile("fuel", "default"),
    tile("fuel-branches", "time"),

    tile("trade-flows", "matrix").options(&[Choice("measure", "ic")]),
    tile("lend-lease-agreements", "default"),
    tile("production-licences", "default"),

    tile("market-ledger", "default"),
    tile("international-market", "contracts"),
    tile("convoy-health", "default"),
];

const RESEARCH: &[Tile] = &[
    tile("active-research", "default"),
    tile("research", "technologies"),
    tile("doctrine-mastery", "default"),

    tile("experience", "default"),
    tile("idea-timeline", "default"),
    tile("industrial-organisations", "default"),

    tile("equipment-designs", "default"),
    tile("design-comparison", "default"),
    tile("ship-designs", "default"),

    tile("special-projects", "history"),
    tile("faction-goals", "default"),
    tile("production-licences", "default"),
];

const ARMY: &[Tile] = &[
    tile("army-size", "lines").options(&[Choice("measure", "manpower")]),
    tile("land-battles", "default"),
    tile("generals", "default"),

    tile("army-losses-by-month", "default"),
    tile("army-casualties", "default"),
    tile("equipment-produced", "country").options(&[Choice("scope", "land")]),

    tile("supply-health", "default"),
    tile("general-career", "dossier"),
    tile("command-power-spending", "default"),

    tile("division-equipment", "equipment"),
    tile("equipment-losses", "ring").options(&[Choice("scope", "land"), Choice("splitBy", "cause")]),
    tile("casualties-breakdown", "mosaic").options(&[Choice("splitBy", "enemy")]),

    tile("division-template", "default"),
    tile("template-comparison", "default"),
    tile("training-queue", "default"),

    tile("division-log", "default"),
    tile("division-service-record", "default"),
    tile("most-decorated-divisions", "default"),

    tile("nuclear-arsenal", "lines"),
    tile("experience", "default"),
    tile("raid-log", "default"),
];

const AIR: &[Tile] = &[
    tile("air-force-size", "mix").options(&[Choice("measure", "planes"), Choice("ownership", "effective")]),
    tile("air-kills-losses", "lines"),
    tile("air-statistics", "default"),

    tile("military-factory-spending", "months").options(&[Choice("scope", "air")]),
    tile("equipment-produced", "ring").options(&[Choice("scope", "air")]),
    tile("air-equipment-losses", "ring"),

    tile("bombing-damage", "default"),
    tile("air-superiority", "timeline"),
    tile("aces", "default"),

    tile("air-missions", "default"),
    tile("experience", "default"),
    tile("fuel-branches", "bars"),

    tile("raid-log", "default"),
    tile("raid-tally", "lines"),
    tile("weather-by-region", "modifiers"),
];

const NAVY: &[Tile] = &[
    tile("navy-size", "mix"),
    tile("naval-losses", "lines").options(&[Choice("kind", "ships"), Choice("attribution", "sunkBy")]),
    tile("naval-battles", "default"),

    tile("ships-produced", "country"),
    tile("dockyard-spending", "ring"),
    tile("ship-designs", "default"),

    tile("naval-equipment-losses", "ring"),
    tile("ships-sunk", "default"),
    tile("naval-supremacy", "timeline"),

    tile("generals", "default").options(&[Choice("leaders", "navy")]),
    tile("convoy-health", "default"),
    tile("fuel-branches", "bars"),

    tile("dockyards-and-repairs", "default"),
    tile("refits", "default"),
    tile("minefields", "default"),
];

const RESISTANCE_BY_STATE: Tile = tile("occupied-states", "default").titled("Resistance by State").options(&[TileOption::Toggle("oneCountry", true), TileOption::FlagsOnly("owner")]);
const RESISTANCE_TREND: Tile = tile("occupation-trend", "mix").titled("Resistance & Compliance").options(&[Choice("measure", "both")]);

const OCCUPATION: &[Tile] = &[
    RESISTANCE_BY_STATE,
    RESISTANCE_TREND,
    tile("equipment-losses", "ring").titled("Garrison Equipment Losses").options(&[
        Choice("scope", "land"), Choice("splitBy", "cause"),
        TileOption::Drill(&["r:destruction-garrison", "n:Resistance Attacks On Garrisons"]),
    ]),

    tile("territory", "lines").options(&[Choice("measure", "states"), Choice("rule", "occupied")]),
    tile("peace-deals", "default"),
    tile("territory-transfers", "default"),

    tile("subjects", "default"),
    tile("autonomy", "lines"),
    tile("espionage-log", "default").titled("Incoming Operations").options(&[Choice("role", "target")]),

    tile("wars", "countries"),
    tile("faction-strength", "lines").options(&[Choice("measure", "territory"), Choice("territoryMeasure", "victoryPoints"), Choice("rule", "controlled")]),
    tile("map", "default"),

    tile("civil-wars", "default"),
    tile("governments-in-exile", "default"),
    tile("occupation-reserve-manpower", "main"),
];

const INTELLIGENCE: &[Tile] = &[
    tile("agency-upgrades", "default"),
    tile("operatives-roster", "default"),
    tile("espionage-log", "default").options(&[Choice("role", "either")]),

    tile("agency-comparison", "default"),
    tile("intel-network-coverage", "default").rows(11).options(&[Choice("measure", "strength")]),
    tile("decryption", "ciphers"),

    tile("who-spies-on-whom", "pairs"),
    RESISTANCE_TREND,
    RESISTANCE_BY_STATE,

    tile("diplomatic-relations", "default").rows(11),
    tile("diplomatic-pacts", "default"),
    tile("war-goals", "default"),

    tile("raid-tally", "race"),
    tile("raid-log", "default").options(&[TileOption::EveryCountry]),
    tile("governments-in-exile", "default"),
];

const CATEGORIES: &[Category] = &[
    Category {
        id: "overview",
        label: "Campaign Overview",
        icon: Icon::Globe,
        kinds: &[
            kind("map", Icon::Globe, Time::Campaign),
            Kind { views: &[shown("default").switcher(Icon::List), shown("cards").switcher(Icon::Cards)], ..kind("event-feed", Icon::Clock, Time::Range) },
            kind("scoreboard", Icon::Table, Time::Hour),
            Kind { views: &[shown("tension"), shown("race"), shown("lines"), shown("events")], ..kind("world-tension", Icon::ChartLine, Time::Range) },
            Kind { views: &[shown("race"), shown("lines")], ..kind("faction-strength", Icon::Shield, Time::Range).rows(7) },
            Kind { views: &[shown("table"), shown("race"), shown("lines")], ..kind("game-score", Icon::Grid, Time::Range) },
            Kind { views: &[shown("table").icon(Icon::Table), shown("graph"), shown("players").icon(Icon::Table)], ..kind("eapm", Icon::ChartLine, Time::Range) },
            kind("campaign-clock", Icon::Clock, Time::Range).rows(CARD_LEAST_ROWS).compact_card(),
            kind("clock-changes", Icon::Clock, Time::Campaign).rows(7),
        ],
        page: CAMPAIGN_OVERVIEW,
    },
    Category {
        id: "country-overview",
        label: "Country Overview",
        icon: Icon::Flag,
        kinds: &[],
        page: COUNTRY_OVERVIEW,
    },
    Category {
        id: "politics",
        label: "Politics",
        icon: Icon::Parliament,
        kinds: &[
            kind("national-focus", Icon::Target, Time::Campaign).compact_card(),
            kind("ruling-party", Icon::Palette, Time::Range),
            Kind { views: &[shown("default"), shown("factors")], ..kind("stability", Icon::ChartLine, Time::Range) },
            Kind { views: &[shown("default"), shown("country")], ..kind("political-power", Icon::ChartLine, Time::Range) },
            Kind { views: &[shown("parts"), shown("ring"), shown("mosaic")], ..kind("political-power-spending-breakdown", Icon::Sunburst, Time::Campaign) },
            kind("political-power-spending", Icon::ChartLine, Time::Hour),
            kind("command-power", Icon::ChartLine, Time::Range),
            kind("national-spirits", Icon::Star, Time::Campaign).rows(11),
            kind("spirit-history", Icon::History, Time::Range),
            kind("idea-timeline", Icon::Layers, Time::Range),
            kind("balance-of-power", Icon::ChartLine, Time::Range).rows(7),
            kind("next-elections", Icon::Ballot, Time::Hour),
            kind("event-choices", Icon::Ballot, Time::Range),
            kind("decisions", Icon::Ballot, Time::Range),
            kind("governments-in-exile", Icon::Flag, Time::Hour).rows(8),
            kind("civil-wars", Icon::FlagTorn, Time::Range).rows(7),
        ],
        page: POLITICS,
    },
    Category {
        id: "diplomacy",
        label: "Diplomacy",
        icon: Icon::Handshake,
        kinds: &[
            kind("factions", Icon::Shield, Time::Range),
            kind("subjects", Icon::Hierarchy, Time::Range),
            Kind { views: &[shown("gantt"), shown("countries")], ..kind("wars", Icon::Shield, Time::Range) },
            Kind { views: &[shown("meters"), shown("lines")], ..kind("autonomy", Icon::Link, Time::Range) },
            kind("peace-deals", Icon::Dove, Time::Range),
            kind("territory-transfers", Icon::Flows, Time::Hour),
            kind("war-goals", Icon::Handshake, Time::Hour).rows(7),
            Kind { views: &[shown("sides"), shown("measure")], ..kind("war-contribution", Icon::Swords, Time::Range).rows(8) },
            kind("faction-goals", Icon::Globe, Time::Hour),
            kind("faction-upgrades", Icon::History, Time::Range),
            Kind { views: &[shown("resources"), shown("manpower"), shown("research"), shown("doctrine")], ..kind("faction-pooled-strength", Icon::Layers, Time::Hour).rows(8) },
            kind("diplomatic-relations", Icon::Handshake, Time::Hour),
            kind("volunteers", Icon::Flows, Time::Campaign).rows(7),
            kind("diplomatic-pacts", Icon::Link, Time::Range),
        ],
        page: DIPLOMACY,
    },
    Category {
        id: "economy",
        label: "Economy",
        icon: Icon::Factory,
        kinds: &[
            Kind { views: &[shown("race"), shown("lines"), shown("mix"), shown("country"), shown("sources")], ..kind("factories", Icon::Factory, Time::Range) },
            kind("production-lines", Icon::Grid, Time::Hour),
            Kind { views: &[shown("bars"), shown("time")], ..kind("equipment-stockpile", Icon::Grid, Time::Range) },
            Kind { views: &[shown("mix"), shown("race"), shown("lines"), shown("table"), shown("country").time(Time::Campaign), shown("ring").time(Time::Campaign)], ..kind("equipment-produced", Icon::Factory, Time::Range) },
            Kind { views: &[shown("race"), shown("lines"), shown("mix"), shown("table"), shown("country").time(Time::Campaign)], ..kind("ships-produced", Icon::Ship, Time::Range) },
            Kind { views: &[shown("parts"), shown("ring"), shown("mosaic")], ..kind("construction-spending", Icon::Sunburst, Time::Campaign).rows(8) },
            kind("equipment-designs", Icon::Layers, Time::Hour),
            kind("design-comparison", Icon::Table, Time::Hour),
            Kind { views: &[shown("bars"), shown("time")], ..kind("resource-balance", Icon::Layers, Time::Range).rows(8) },
            Kind { views: &[shown("flow"), shown("table"), shown("matrix")], ..kind("trade-flows", Icon::Flows, Time::Campaign) },
            Kind { views: &[shown("default"), shown("day")], ..kind("fuel", Icon::ChartLine, Time::Range) },
            kind("construction-log", Icon::Hammer, Time::Range),
            Kind { views: &[shown("bars"), shown("time")], ..kind("fuel-branches", Icon::Droplet, Time::Range).rows(7) },
            Kind { views: &[shown("default").switcher(Icon::ChartButterfly)], ..kind("lend-lease-balance", Icon::ChartBars, Time::Range) },
            kind("lend-lease-agreements", Icon::Link, Time::Hour),
            kind("market-ledger", Icon::History, Time::Range),
            Kind { views: &[shown("contracts"), shown("requests"), shown("inventory")], ..kind("international-market", Icon::Globe, Time::Hour).rows(8) },
            kind("production-licences", Icon::Factory, Time::Hour),
            kind("industrial-organisations", Icon::Factory, Time::Hour),
            kind("convoy-health", Icon::Anchor, Time::Range),
            Kind { views: &[shown("parts"), shown("ring"), shown("mosaic"), shown("months")], ..kind("dockyard-spending", Icon::Sunburst, Time::Range).rows(8) },
            Kind { views: &[shown("parts"), shown("ring"), shown("mosaic"), shown("months")], ..kind("military-factory-spending", Icon::Sunburst, Time::Range) },
        ],
        page: ECONOMY,
    },
    Category {
        id: "research",
        label: "Research",
        icon: Icon::Flask,
        kinds: &[
            kind("active-research", Icon::Flask, Time::Campaign),
            Kind { views: &[shown("technologies"), shown("default"), shown("summary")], ..kind("research", Icon::Flask, Time::Campaign) },
            kind("doctrine-mastery", Icon::Flask, Time::Campaign),
            Kind { views: &[shown("live"), shown("history")], ..kind("special-projects", Icon::Flask, Time::Range) },
        ],
        page: RESEARCH,
    },
    Category {
        id: "army",
        label: "Army",
        icon: Icon::Helmet,
        kinds: &[
            Kind { views: &[shown("race"), shown("lines"), shown("mix"), shown("breakdown")], ..kind("army-size", Icon::Shield, Time::Range) },
            Kind { views: &[shown("butterfly"), shown("race")], ..kind("casualties", Icon::Target, Time::Range) },
            kind("land-battles", Icon::Swords, Time::Range),
            kind("army-casualties", Icon::Target, Time::Campaign),
            Kind { views: &[shown("matrix"), shown("opponents")], ..kind("casualties-between", Icon::Target, Time::Campaign) },
            kind("supply-health", Icon::Shield, Time::Range),
            kind("generals", Icon::Star, Time::Campaign),
            Kind { views: &[shown("timeline"), shown("dossier")], ..kind("general-career", Icon::History, Time::Campaign).rows(8).compact_card() },
            kind("command-power-spending", Icon::ChartLine, Time::Hour).rows(7),
            Kind { views: &[shown("parts"), shown("ring"), shown("mosaic")], ..kind("casualties-breakdown", Icon::Sunburst, Time::Campaign).rows(7) },
            Kind { views: &[shown("parts"), shown("ring"), shown("mosaic")], ..kind("equipment-losses", Icon::Sunburst, Time::Campaign) },
            kind("division-log", Icon::Shield, Time::Range),
            kind("experience", Icon::ChartLine, Time::Range),
            kind("army-losses-by-month", Icon::ChartLine, Time::Range),
            kind("training-queue", Icon::Person, Time::Campaign),
            Kind { views: &[shown("equipment"), shown("template")], ..kind("division-equipment", Icon::Cube, Time::Campaign).rows(8) },
            kind("division-template", Icon::Grid, Time::Campaign),
            kind("template-comparison", Icon::Table, Time::Hour),
            kind("most-decorated-divisions", Icon::Star, Time::Campaign),
            kind("division-service-record", Icon::Medal, Time::Campaign).rows(8),
            Kind { views: &[shown("race"), shown("lines"), shown("mix")], ..kind("nuclear-arsenal", Icon::Target, Time::Range).rows(7) },
        ],
        page: ARMY,
    },
    Category {
        id: "air",
        label: "Air",
        icon: Icon::Plane,
        kinds: &[
            Kind { views: &[shown("race"), shown("lines"), shown("mix")], ..kind("air-force-size", Icon::Layers, Time::Range) },
            Kind { views: &[shown("butterfly"), shown("lines"), shown("breakdown")], ..kind("air-kills-losses", Icon::Target, Time::Range) },
            Kind { views: &[shown("parts"), shown("ring"), shown("mosaic")], ..kind("air-equipment-losses", Icon::Sunburst, Time::Campaign) },
            Kind { views: &[shown("region").time(Time::Hour), shown("timeline"), shown("timeline-sides")], ..kind("air-superiority", Icon::Plane, Time::Range) },
            Kind { views: &[shown("default").switcher(Icon::ChartButterfly)], ..kind("bombing-damage", Icon::Target, Time::Range).rows(8) },
            Kind { views: &[shown("parts"), shown("ring"), shown("mosaic")], ..kind("bombing-damage-breakdown", Icon::Sunburst, Time::Campaign) },
            kind("aces", Icon::Person, Time::Campaign),
            kind("air-missions", Icon::ChartLine, Time::Hour).rows(8),
            Kind { views: &[shown("default").switcher(Icon::ChartButterfly)], ..kind("air-statistics", Icon::Plane, Time::Campaign).rows(7) },
            Kind { views: &[shown("default"), shown("temperature"), shown("modifiers")], ..kind("weather-by-region", Icon::Cloud, Time::Range) },
        ],
        page: AIR,
    },
    Category {
        id: "navy",
        label: "Navy",
        icon: Icon::Anchor,
        kinds: &[
            Kind { views: &[shown("race"), shown("lines"), shown("mix")], ..kind("navy-size", Icon::Flows, Time::Range) },
            kind("ship-designs", Icon::Ship, Time::Hour),
            Kind { views: &[shown("race"), shown("lines"), shown("mix")], ..kind("naval-losses", Icon::Shield, Time::Range) },
            Kind { views: &[shown("parts"), shown("ring"), shown("mosaic")], ..kind("naval-equipment-losses", Icon::Sunburst, Time::Campaign) },
            kind("naval-battles", Icon::Anchor, Time::Range),
            kind("ships-sunk", Icon::Ship, Time::Range),
            Kind { views: &[shown("shares"), shown("timeline")], ..kind("naval-supremacy", Icon::Anchor, Time::Range) },
            kind("minefields", Icon::Anchor, Time::Campaign).rows(7),
            kind("dockyards-and-repairs", Icon::Cube, Time::Campaign),
            kind("refits", Icon::Cube, Time::Campaign).rows(7),
        ],
        page: NAVY,
    },
    Category {
        id: "occupation",
        label: "Occupation",
        icon: Icon::Shield,
        kinds: &[
            Kind { views: &[shown("race"), shown("lines"), shown("share"), shown("ring"), shown("mosaic")], ..kind("territory", Icon::Map, Time::Range) },
            kind("occupied-states", Icon::Globe, Time::Campaign),
            Kind { views: &[shown("lines"), shown("race"), shown("mix")], ..kind("occupation-trend", Icon::Globe, Time::Range) },
            Kind { views: &[shown("main"), shown("breakdown")], ..kind("occupation-reserve-manpower", Icon::Flag, Time::Range).rows(7) },
        ],
        page: OCCUPATION,
    },
    Category {
        id: "intelligence",
        label: "Intelligence",
        icon: Icon::Eye,
        kinds: &[
            kind("agency-comparison", Icon::Shield, Time::Hour),
            kind("agency-upgrades", Icon::Shield, Time::Hour),
            Kind { views: &[shown("ciphers"), shown("matrix")], ..kind("decryption", Icon::Lock, Time::Range) },
            Kind { views: &[shown("matrix"), shown("pairs")], ..kind("who-spies-on-whom", Icon::Target, Time::Campaign) },
            kind("operatives-roster", Icon::Spy, Time::Hour).rows(8),
            kind("espionage-log", Icon::Eye, Time::Range).rows(8),
            Kind { views: &[shown("race"), shown("lines")], ..kind("raid-tally", Icon::Target, Time::Range).rows(7) },
            kind("raid-log", Icon::Target, Time::Range).rows(8),
            kind("intel-network-coverage", Icon::Eye, Time::Campaign),
        ],
        page: INTELLIGENCE,
    },
];

pub fn category_icon(category: &str) -> Icon {
    CATEGORIES.iter().find(|named| named.label == category).map_or(Icon::Layout, |named| named.icon)
}

pub fn page_icon(page: &PageId) -> Icon {
    CATEGORIES.iter().find(|named| named.id == page.0).map_or(Icon::Layout, |named| named.icon)
}

pub fn kind_icon(kind: &str) -> Icon {
    row(kind).map_or(Icon::Grid, |(_, _, row)| row.icon)
}

pub fn icon(view: &ViewRef) -> Icon {
    row(&view.kind).map_or(Icon::Grid, |(_, _, row)| row.view(&view.view).and_then(|shown| shown.icon).unwrap_or(row.icon))
}

fn category(kind: &str) -> Option<&'static str> {
    row(kind).map(|(at, _, _)| CATEGORIES[at].label)
}

type Place = (usize, usize, &'static str, usize, &'static str, &'static str, &'static str);

fn place(view: &views::View) -> Place {
    let (at, rank, order) = row(view.kind).map_or((CATEGORIES.len(), usize::MAX, usize::MAX), |(at, rank, row)| (at, rank, row.views.iter().position(|shown| shown.view == view.view).unwrap_or(usize::MAX)));
    (at, rank, view.title, order, view.label, view.kind, view.view)
}

pub fn unplaced() -> Vec<String> {
    let all: Vec<&'static views::View> = catalogue::views().collect();
    let mut found: Vec<String> = all.iter().filter(|view| row(view.kind).is_none()).map(|view| format!("{}/{} has no row", view.kind, view.view)).collect();
    if row(MAP_KIND).is_none() {
        found.push(format!("{MAP_TITLE} ({MAP_KIND}/default) has no row"));
    }
    for entry in CATEGORIES.iter().flat_map(|category| category.kinds) {
        let kin: Vec<&str> = all.iter().filter(|view| view.kind == entry.kind).map(|view| view.view).collect();
        let rows = CATEGORIES.iter().flat_map(|category| category.kinds).filter(|other| other.kind == entry.kind).count();
        if rows > 1 {
            found.push(format!("{} has {rows} rows", entry.kind));
        }
        if kin.is_empty() && entry.kind != MAP_KIND {
            found.push(format!("the row {} names no widget kind", entry.kind));
        }
        found.extend(entry.views.iter().filter(|shown| !kin.contains(&shown.view)).map(|shown| format!("the row {} lists the view {}, which the kind does not have", entry.kind, shown.view)));
    }
    for category in CATEGORIES {
        for tile in category.page.iter().flat_map(Tile::column) {
            if !is_map(&tile.view_ref()) && catalogue::view(tile.kind, tile.view).is_none() {
                found.push(format!("the page {} places {}/{}, which is no widget view", category.id, tile.kind, tile.view));
            }
        }
    }
    found.sort();
    found.dedup();
    found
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
        views.sort_by_key(|view| place(view));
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
                if let Some(views::OptionKind::Measure { choices, .. }) = view.measure().map(|spec| spec.kind) {
                    for &(_, label) in choices {
                        kept(&mut names.measures, label);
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

pub fn view_icon(view: &views::View) -> Icon {
    use views::Family;
    if let Some(icon) = shown_as(view).and_then(|shown| shown.switcher) {
        return icon;
    }
    match view.family {
        Family::Table => Icon::Table,
        Family::Bars if view.view == "mix" => Icon::Layers,
        Family::Bars if view.view == "butterfly" => Icon::ChartButterfly,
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

const MAP_KIND: &str = "map";

pub fn map_view() -> ViewRef {
    ViewRef { kind: MAP_KIND.to_owned(), view: "default".to_owned() }
}

pub fn is_map(view: &ViewRef) -> bool {
    *view == map_view()
}

fn map_entry() -> ViewEntry {
    ViewEntry {
        view: map_view(),
        title: MAP_TITLE.to_owned(),
        category: category(MAP_KIND).unwrap_or_default().to_owned(),
        least_rows: MAP_LEAST_ROWS,
        size: Size { w: Share::new(7, 12), h: 11 },
        options: Vec::new(),
        times: vec![TimeKind::Follow, TimeKind::Campaign, TimeKind::Pin],
        totals: None,
        map: true,
    }
}

pub fn build() -> Catalogue {
    let mut ordered: Vec<&'static views::View> = catalogue::views().filter(|view| row(view.kind).is_some()).collect();
    ordered.sort_by_key(|view| place(view));
    let views: Vec<ViewEntry> = std::iter::once(map_entry())
        .chain(ordered.into_iter()
        .map(|view| ViewEntry {
            view: view_ref(view),
            title: view.title.to_owned(),
            category: category(view.kind).unwrap_or_default().to_owned(),
            least_rows: least_rows(view),
            size: Size { w: Share::new(1, ACROSS), h: rows(view) },
            options: view.options.iter().map(option).chain(view.looks().into_iter().map(option)).collect(),
            times: time_kinds(view),
            totals: view.options.iter().any(|spec| spec.name == views::flow::PERIOD.name).then(|| views::flow::PERIOD.name.to_owned()),
            map: false,
        }))
        .collect();
    let mut catalogue = Catalogue { views, presets: crate::presets::static_presets(), ..Catalogue::default() };
    catalogue.pages = CATEGORIES.iter().map(|category| default_page(&catalogue, category)).collect();
    catalogue
}

fn default_page(catalogue: &Catalogue, category: &Category) -> DefaultPage {
    let height = |tile: &Tile| tile.rows.unwrap_or_else(|| catalogue.view(&tile.view_ref()).expect("built-in widget view").size.h);
    let mut placements = Vec::with_capacity(category.page.len());
    let mut y = 0;
    for row in category.page.chunks(ACROSS as usize) {
        let row_height = row.iter().map(|top| top.column().map(height).sum::<u16>()).fold(11, u16::max);
        for (column, top) in row.iter().enumerate() {
            let mut next = y;
            for tile in top.column() {
                let h = if tile.below.is_some() { height(tile) } else { y + row_height - next };
                let cell = Cell { x: Share::new(column as u32, ACROSS), y: next, w: Share::new(1, ACROSS), h };
                let id = PlacementId(placements.len() as u32 + 1);
                placements.push(tile.placement(catalogue, category.label, id, cell));
                next += h;
            }
        }
        y += row_height;
    }
    DefaultPage { id: PageId(category.id.to_owned()), label: category.label.to_owned(), placements }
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
    if widget.countries.group().is_none() || Catalogue::countries_option(entry).is_some() {
        pane.countries = widget.countries.clone();
    }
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
    let time = row(view.kind).map(|(_, _, row)| row.view(view.view).and_then(|shown| shown.time).unwrap_or(row.time));
    let mut kinds = vec![TimeKind::Follow];
    if time != Some(Time::Hour) {
        kinds.push(TimeKind::Campaign);
    }
    kinds.push(TimeKind::Pin);
    if time == Some(Time::Range) || spans_time(view.program) {
        kinds.push(TimeKind::Range);
    }
    kinds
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
