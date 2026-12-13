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
pub const BARS_AND_TABLES: &str = "bars-and-tables";
pub const BARS_ONLY: &str = "bars-only";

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
    Binding { key: Key::Legend, names: &["legend"], values: &[("top", &[Candidate::Choice("top")]), ("bottom", &[Candidate::Choice("bottom")]), ("side", &[Candidate::Choice("side")])] },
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

impl Key {
    pub const ALL: [Key; 17] = [
        Key::Footers,
        Key::Highlight,
        Key::AlwaysShow,
        Key::Top,
        Key::RankChanges,
        Key::RowHeight,
        Key::Bars,
        Key::Legend,
        Key::EndLabels,
        Key::BarLabels,
        Key::Area,
        Key::Ratio,
        Key::TimeAxis,
        Key::Art,
        Key::Ended,
        Key::CountFor,
        Key::Names,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Key::Footers => "footers",
            Key::Highlight => "highlight",
            Key::AlwaysShow => "always_show",
            Key::Top => "top",
            Key::RankChanges => "rank_changes",
            Key::RowHeight => "row_height",
            Key::Bars => "bars",
            Key::Legend => "legend",
            Key::EndLabels => "end_labels",
            Key::BarLabels => "bar_labels",
            Key::Area => "area",
            Key::Ratio => "ratio",
            Key::TimeAxis => "time_axis",
            Key::Art => "art",
            Key::Ended => "ended",
            Key::CountFor => "count_for",
            Key::Names => "country_names",
        }
    }

    pub fn of(id: &str) -> Option<Key> {
        Key::ALL.into_iter().find(|key| key.id() == id)
    }

    pub fn label(self) -> &'static str {
        match self {
            Key::Footers => "Widget Footers",
            Key::Highlight => "Highlight Selected Country",
            Key::AlwaysShow => "Always Show",
            Key::Top => "Countries Shown",
            Key::RankChanges => "Rank Changes",
            Key::RowHeight => "Row Height",
            Key::Bars => "Bars Behind Figures",
            Key::Legend => "Legend",
            Key::EndLabels => "End Labels",
            Key::BarLabels => "Labels On Bars And Rings",
            Key::Area => "Area Fill",
            Key::Ratio => "Butterfly Ratio",
            Key::TimeAxis => "Time Axis",
            Key::Art => "Game Artwork",
            Key::Ended => "Ended Items",
            Key::CountFor => "Expeditionary Forces Count For",
            Key::Names => "Country Names",
        }
    }

    pub fn values(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Key::AlwaysShow => &[(SELECTED, "Selected Country"), (NONE, "None")],
            Key::Top => &[("5", "5"), ("10", "10"), ("15", "15"), ("20", "20"), (ALL, "All")],
            Key::RankChanges => &[(BARS_AND_TABLES, "Bars And Tables"), (BARS_ONLY, "Bars Only"), (OFF, "Off")],
            Key::RowHeight => &[("compact", "Compact"), ("default", "Default"), ("comfortable", "Comfortable")],
            Key::Bars => &[("every", "Every Column"), ("sorted", "Sorted Column"), (OFF, "Off")],
            Key::Legend => &[("top", "Top"), ("bottom", "Bottom"), ("side", "Side")],
            Key::TimeAxis => &[("fold", "Fold Unrecorded Months"), ("true-time", "True Time")],
            Key::CountFor => &[("owner", "Owner"), ("host", "Host")],
            Key::Footers | Key::Highlight | Key::EndLabels | Key::BarLabels | Key::Area | Key::Ratio | Key::Art | Key::Ended | Key::Names => SWITCH,
        }
    }

    pub fn switched(self) -> bool {
        self.values() == SWITCH
    }

    pub fn code_default(self) -> &'static str {
        match self {
            Key::AlwaysShow => SELECTED,
            Key::Top => "10",
            Key::RankChanges => BARS_ONLY,
            Key::RowHeight => "default",
            Key::Bars => "sorted",
            Key::Legend => "top",
            Key::TimeAxis => "fold",
            Key::CountFor => "owner",
            Key::Footers | Key::Highlight | Key::EndLabels | Key::BarLabels | Key::Area | Key::Ratio | Key::Art | Key::Ended | Key::Names => ON,
        }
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

    pub fn table(self) -> bool {
        matches!(self, Key::RowHeight | Key::Bars | Key::RankChanges)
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
const LEGENDS: [(LegendAt, &str); 3] = [(LegendAt::Top, "top"), (LegendAt::Bottom, "bottom"), (LegendAt::Side, "side")];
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

pub fn table_overrides(key: Key, table: &TableChoices) -> bool {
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
