use serde::{Deserialize, Serialize};

use crate::layout::{OptionEntry, OptionKind, OptionValue};
use crate::table::{Bars, RowHeight, TableChoices};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Key {
    Footers,
    Highlight,
    AlwaysShow,
    Top,
    RankChanges,
    RowHeight,
    Bars,
    Legend,
    EndLabels,
    BarLabels,
    Area,
    Ratio,
    TimeAxis,
    Art,
    Ended,
    CountFor,
    Names,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlwaysShow {
    Selected,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CountriesShown {
    Five,
    Ten,
    Fifteen,
    Twenty,
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RankChanges {
    BarsAndTables,
    BarsOnly,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LegendAt {
    WhenNeeded,
    Top,
    Bottom,
    Side,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MonthAxis {
    Fold,
    TrueTime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CountFor {
    Owner,
    Host,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WidgetDefaults {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footers: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub always_show: Option<AlwaysShow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<CountriesShown>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank_changes: Option<RankChanges>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_height: Option<RowHeight>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bars: Option<Bars>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legend: Option<LegendAt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_labels: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bar_labels: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ratio: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_axis: Option<MonthAxis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count_for: Option<CountFor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub names: Option<bool>,
}

const ON: &str = "on";
const OFF: &str = "off";
const SWITCH: &[(&str, &str)] = &[(ON, "On"), (OFF, "Off")];

pub const SELECTED: &str = "selected";
pub const NONE: &str = "none";
pub const ALL: &str = "all";
pub(crate) const BARS_AND_TABLES: &str = "bars-and-tables";
pub(crate) const BARS_ONLY: &str = "bars-only";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Candidate {
    Toggle(bool),
    Choice(&'static str),
    Count(Option<u32>),
    Following,
    NoCountry,
}

impl Candidate {
    fn value(self) -> OptionValue {
        match self {
            Candidate::Toggle(on) => OptionValue::Toggle(on),
            Candidate::Choice(choice) => OptionValue::Choice(choice.to_owned()),
            Candidate::Count(count) => OptionValue::Count(count),
            Candidate::Following => OptionValue::Country(None),
            Candidate::NoCountry => OptionValue::NoCountry,
        }
    }
}

pub struct Binding {
    pub key: Key,
    pub names: &'static [&'static str],
    values: &'static [(&'static str, &'static [Candidate])],
}

const SWITCHED: &[(&str, &[Candidate])] = &[(ON, &[Candidate::Toggle(true)]), (OFF, &[Candidate::Toggle(false)])];

pub const BINDINGS: &[Binding] = &[
    Binding { key: Key::Highlight, names: &["highlight"], values: SWITCHED },
    Binding { key: Key::AlwaysShow, names: &[crate::layout::FOLLOW_OPTION], values: &[(SELECTED, &[Candidate::Following]), (NONE, &[Candidate::NoCountry])] },
    Binding {
        key: Key::Top,
        names: &["top"],
        values: &[("5", &[Candidate::Count(Some(5))]), ("10", &[Candidate::Count(Some(10))]), ("15", &[Candidate::Count(Some(15))]), ("20", &[Candidate::Count(Some(20))]), (ALL, &[Candidate::Count(None)])],
    },
    Binding { key: Key::RankChanges, names: &["rankChanges"], values: &[(BARS_AND_TABLES, &[Candidate::Toggle(true)]), (BARS_ONLY, &[Candidate::Toggle(true)]), (OFF, &[Candidate::Toggle(false)])] },
    Binding { key: Key::Legend, names: &["legend"], values: &[("when-needed", &[Candidate::Choice("when-needed")]), ("top", &[Candidate::Choice("top")]), ("bottom", &[Candidate::Choice("bottom")]), ("side", &[Candidate::Choice("side")])] },
    Binding { key: Key::EndLabels, names: &["endLabels"], values: SWITCHED },
    Binding { key: Key::BarLabels, names: &["barLabels", "labels"], values: SWITCHED },
    Binding { key: Key::Area, names: &["area"], values: SWITCHED },
    Binding { key: Key::Ratio, names: &["ratio"], values: SWITCHED },
    Binding { key: Key::TimeAxis, names: &["time"], values: &[("fold", &[Candidate::Choice("fold")]), ("true-time", &[Candidate::Choice("true")])] },
    Binding { key: Key::Art, names: &["art", "iconsOnBars"], values: SWITCHED },
    Binding { key: Key::Ended, names: &["ended"], values: &[(ON, &[Candidate::Toggle(true), Candidate::Choice("shown")]), (OFF, &[Candidate::Toggle(false), Candidate::Choice("hidden")])] },
    Binding {
        key: Key::CountFor,
        names: &["countFor", "ownership"],
        values: &[("owner", &[Candidate::Choice("owner"), Candidate::Choice("roster")]), ("host", &[Candidate::Choice("host"), Candidate::Choice("effective"), Candidate::Choice("logical")])],
    },
    Binding { key: Key::Names, names: &["countryNames"], values: SWITCHED },
];

struct Info {
    id: &'static str,
    label: &'static str,
    values: &'static [(&'static str, &'static str)],
    default: &'static str,
    search: &'static str,
    reaches: &'static str,
}

static KEYS: [Info; 17] = [
    Info { id: "footers", label: "Widget Footers", values: SWITCH, default: ON, search: "widgets.footers", reaches: "Counts, units and totals below each widget" },
    Info { id: "highlight", label: "Highlight Selected Country", values: SWITCH, default: ON, search: "widgets.highlight", reaches: "Race, Mix, Butterfly, Tables, Lines" },
    Info { id: "always_show", label: "Always Show", values: &[(SELECTED, "Selected Country"), (NONE, "None")], default: SELECTED, search: "widgets.always_show", reaches: "Race, Mix, Butterfly, Tables, Lines, Event Feed" },
    Info { id: "top", label: "Countries Shown", values: &[("5", "5"), ("10", "10"), ("15", "15"), ("20", "20"), (ALL, "All")], default: "10", search: "widgets.top", reaches: "Race, Mix, Butterfly, Tables, Lines" },
    Info { id: "rank_changes", label: "Rank Changes", values: &[(BARS_AND_TABLES, "Bars And Tables"), (BARS_ONLY, "Bars Only"), (OFF, "Off")], default: BARS_ONLY, search: "widgets.rank_changes", reaches: "Race, and Tables with Bars And Tables" },
    Info { id: "row_height", label: "Row Height", values: &[("compact", "Compact"), ("default", "Default"), ("comfortable", "Comfortable")], default: "default", search: "widgets.row_height", reaches: "Tables" },
    Info { id: "bars", label: "Bars Behind Figures", values: &[("every", "Every Column"), ("sorted", "Sorted Column"), (OFF, "Off")], default: "sorted", search: "widgets.bars", reaches: "Tables" },
    Info { id: "legend", label: "Legend", values: &[("when-needed", "When Needed"), ("top", "Top"), ("bottom", "Bottom"), ("side", "Side")], default: "when-needed", search: "widgets.legend", reaches: "When Needed leaves it out of charts whose lines carry labels. Side is at the top in narrow widgets." },
    Info { id: "end_labels", label: "End Labels", values: SWITCH, default: ON, search: "widgets.end_labels", reaches: "Lines" },
    Info { id: "bar_labels", label: "Labels On Bars And Rings", values: SWITCH, default: ON, search: "widgets.bar_labels", reaches: "Bars, Parts, Rings" },
    Info { id: "area", label: "Area Fill", values: SWITCH, default: ON, search: "widgets.area", reaches: "Fuel, Command Power, Lines with area" },
    Info { id: "ratio", label: "Butterfly Ratio", values: SWITCH, default: ON, search: "widgets.ratio", reaches: "Butterfly" },
    Info { id: "time_axis", label: "Time Axis", values: &[("fold", "Fold Unrecorded Months"), ("true-time", "True Time")], default: "fold", search: "widgets.time_axis", reaches: "Month charts" },
    Info { id: "art", label: "Game Artwork", values: SWITCH, default: ON, search: "widgets.art", reaches: "Operations Log, Event Feeds, Idea Timeline" },
    Info { id: "ended", label: "Ended Items", values: SWITCH, default: ON, search: "widgets.ended", reaches: "Civil Wars, Pacts, Subjects, Factions Timeline, Idea Timeline" },
    Info { id: "count_for", label: "Expeditionary Forces Count For", values: &[("owner", "Owner"), ("host", "Host")], default: "owner", search: "widgets.count_for", reaches: "Army, Air Force, Navy" },
    Info { id: "country_names", label: "Country Names", values: SWITCH, default: ON, search: "widgets.country_names", reaches: "Bars, Tables, Meters, Matrices, Timelines, Lines, Flows" },
];

impl Key {
    pub const EVERY: [Key; 17] = [
        Key::Footers, Key::Highlight, Key::AlwaysShow, Key::Top, Key::RankChanges, Key::RowHeight, Key::Bars, Key::Legend, Key::EndLabels,
        Key::BarLabels, Key::Area, Key::Ratio, Key::TimeAxis, Key::Art, Key::Ended, Key::CountFor, Key::Names,
    ];

    fn info(self) -> &'static Info {
        &KEYS[self as usize]
    }

    pub fn id(self) -> &'static str {
        self.info().id
    }

    pub fn label(self) -> &'static str {
        self.info().label
    }

    pub fn values(self) -> &'static [(&'static str, &'static str)] {
        self.info().values
    }

    pub(crate) fn code_default(self) -> &'static str {
        self.info().default
    }

    pub fn search_id(self) -> &'static str {
        self.info().search
    }

    pub fn reaches(self) -> &'static str {
        self.info().reaches
    }

    pub fn switched(self) -> bool {
        self.values() == SWITCH
    }

    pub fn value_label(self, token: &str) -> &'static str {
        self.values().iter().find(|(at, _)| *at == token).map_or("", |(_, label)| *label)
    }

    fn binding(self) -> Option<&'static Binding> {
        BINDINGS.iter().find(|binding| binding.key == self)
    }

    pub fn value(self, option: &OptionEntry, token: &str) -> Option<OptionValue> {
        let (_, candidates) = self.binding()?.values.iter().find(|(at, _)| *at == token)?;
        candidates.iter().map(|candidate| candidate.value()).find(|value| option.kind.holds(value))
    }
}

pub fn bound(option: &OptionEntry) -> Option<Key> {
    let binding = BINDINGS.iter().find(|binding| binding.names.contains(&option.name.as_str()))?;
    let key = binding.key;
    let offered = binding.values.iter().all(|(token, _)| key.value(option, token).is_some());
    let follows = matches!(option.kind, OptionKind::Toggle { .. } | OptionKind::Choice { .. } | OptionKind::Count { .. } | OptionKind::Country);
    (offered && follows && key.value(option, key.code_default()) == Some(option.kind.default_value())).then_some(key)
}

fn switch(on: Option<bool>) -> Option<&'static str> {
    on.map(|on| if on { ON } else { OFF })
}

fn on(token: Option<&str>) -> Option<bool> {
    token.map(|token| token == ON)
}

fn pick<T: Copy>(token: Option<&str>, all: &[(T, &'static str)]) -> Option<T> {
    token.and_then(|token| all.iter().find(|(_, at)| *at == token).map(|(value, _)| *value))
}

fn named<T: Copy + PartialEq>(value: Option<T>, all: &[(T, &'static str)]) -> Option<&'static str> {
    value.and_then(|value| all.iter().find(|(at, _)| *at == value).map(|(_, token)| *token))
}

const ALWAYS_SHOW: [(AlwaysShow, &str); 2] = [(AlwaysShow::Selected, SELECTED), (AlwaysShow::None, NONE)];
const TOPS: [(CountriesShown, &str); 5] = [(CountriesShown::Five, "5"), (CountriesShown::Ten, "10"), (CountriesShown::Fifteen, "15"), (CountriesShown::Twenty, "20"), (CountriesShown::All, ALL)];
const RANKS: [(RankChanges, &str); 3] = [(RankChanges::BarsAndTables, BARS_AND_TABLES), (RankChanges::BarsOnly, BARS_ONLY), (RankChanges::Off, OFF)];
const HEIGHTS: [(RowHeight, &str); 3] = [(RowHeight::Compact, "compact"), (RowHeight::Normal, "default"), (RowHeight::Comfortable, "comfortable")];
const BARS: [(Bars, &str); 3] = [(Bars::Every, "every"), (Bars::Sorted, "sorted"), (Bars::Off, OFF)];
const LEGENDS: [(LegendAt, &str); 4] = [(LegendAt::WhenNeeded, "when-needed"), (LegendAt::Top, "top"), (LegendAt::Bottom, "bottom"), (LegendAt::Side, "side")];
const AXES: [(MonthAxis, &str); 2] = [(MonthAxis::Fold, "fold"), (MonthAxis::TrueTime, "true-time")];
const COUNTED: [(CountFor, &str); 2] = [(CountFor::Owner, "owner"), (CountFor::Host, "host")];

impl WidgetDefaults {
    pub fn is_empty(&self) -> bool {
        *self == WidgetDefaults::default()
    }

    pub fn get(&self, key: Key) -> Option<&'static str> {
        match key {
            Key::Footers => switch(self.footers),
            Key::Highlight => switch(self.highlight),
            Key::AlwaysShow => named(self.always_show, &ALWAYS_SHOW),
            Key::Top => named(self.top, &TOPS),
            Key::RankChanges => named(self.rank_changes, &RANKS),
            Key::RowHeight => named(self.row_height, &HEIGHTS),
            Key::Bars => named(self.bars, &BARS),
            Key::Legend => named(self.legend, &LEGENDS),
            Key::EndLabels => switch(self.end_labels),
            Key::BarLabels => switch(self.bar_labels),
            Key::Area => switch(self.area),
            Key::Ratio => switch(self.ratio),
            Key::TimeAxis => named(self.time_axis, &AXES),
            Key::Art => switch(self.art),
            Key::Ended => switch(self.ended),
            Key::CountFor => named(self.count_for, &COUNTED),
            Key::Names => switch(self.names),
        }
    }

    pub fn token(&self, key: Key) -> &'static str {
        self.get(key).unwrap_or_else(|| key.code_default())
    }

    pub fn with(&self, key: Key, token: Option<&str>) -> WidgetDefaults {
        let token = token.filter(|token| *token != key.code_default() && key.values().iter().any(|(at, _)| at == token));
        let mut next = self.clone();
        match key {
            Key::Footers => next.footers = on(token),
            Key::Highlight => next.highlight = on(token),
            Key::AlwaysShow => next.always_show = pick(token, &ALWAYS_SHOW),
            Key::Top => next.top = pick(token, &TOPS),
            Key::RankChanges => next.rank_changes = pick(token, &RANKS),
            Key::RowHeight => next.row_height = pick(token, &HEIGHTS),
            Key::Bars => next.bars = pick(token, &BARS),
            Key::Legend => next.legend = pick(token, &LEGENDS),
            Key::EndLabels => next.end_labels = on(token),
            Key::BarLabels => next.bar_labels = on(token),
            Key::Area => next.area = on(token),
            Key::Ratio => next.ratio = on(token),
            Key::TimeAxis => next.time_axis = pick(token, &AXES),
            Key::Art => next.art = on(token),
            Key::Ended => next.ended = on(token),
            Key::CountFor => next.count_for = pick(token, &COUNTED),
            Key::Names => next.names = on(token),
        }
        next
    }

    pub fn row_height(&self) -> Option<RowHeight> {
        self.row_height
    }

    pub fn bars(&self) -> Option<Bars> {
        self.bars
    }

    pub fn table_ranks(&self) -> Option<bool> {
        self.rank_changes.map(|ranks| ranks == RankChanges::BarsAndTables)
    }
}

pub(crate) fn table_overrides(key: Key, table: &TableChoices) -> bool {
    match key {
        Key::RowHeight => table.height.is_some(),
        Key::Bars => table.bars.is_some(),
        Key::RankChanges => table.rank.is_some(),
        _ => false,
    }
}

pub fn without_table(key: Key, table: &TableChoices) -> TableChoices {
    let mut next = table.clone();
    match key {
        Key::RowHeight => next.height = None,
        Key::Bars => next.bars = None,
        Key::RankChanges => next.rank = None,
        _ => {}
    }
    next
}
