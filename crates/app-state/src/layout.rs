use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::document::Document;
use crate::machine::Refusal;
use crate::session::Role;
use crate::widget_defaults::{bound, Key};

pub const COLUMNS: u16 = 12;
pub const ZOOMS: std::ops::RangeInclusive<u16> = 50..=200;
pub const COUNTRY_OPTION: &str = "country";
pub const FOLLOW_OPTION: &str = "follow";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BoundCountry {
    Unset,
    Following(String),
    Pinned(String),
    Gone(String),
}

impl BoundCountry {
    pub fn tag(&self) -> Option<&str> {
        match self {
            BoundCountry::Following(tag) | BoundCountry::Pinned(tag) => Some(tag),
            BoundCountry::Unset | BoundCountry::Gone(_) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedCountry {
    pub option: String,
    pub bound: BoundCountry,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PageId(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LayoutId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PlacementId(pub u32);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ViewRef {
    pub kind: String,
    pub view: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OptionValue {
    Choice(String),
    Toggle(bool),
    Count(Option<u32>),
    Number(Option<i64>),
    Country(Option<String>),
    NoCountry,
    Countries(Vec<String>),
    Row(Option<String>),
    Rows(Vec<String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unset {
    Follow,
    Choose,
    Every,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowChoice {
    Unset(Unset),
    Chosen { held: Vec<String>, gone: Vec<String> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub w: u16,
    pub h: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Group {
    Humans,
    Faction(String),
    War(String),
    Top(u32),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Countries {
    Follow,
    All,
    Group(Group),
    Ever(Group),
}

impl Countries {
    pub fn group(&self) -> Option<&Group> {
        match self {
            Countries::Group(group) | Countries::Ever(group) => Some(group),
            Countries::Follow | Countries::All => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeMode {
    Follow,
    Campaign,
    Pin(i32),
    Range { from: i32, to: i32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeKind {
    Follow,
    Campaign,
    Pin,
    Range,
}

impl TimeMode {
    pub fn kind(self) -> TimeKind {
        match self {
            TimeMode::Follow => TimeKind::Follow,
            TimeMode::Campaign => TimeKind::Campaign,
            TimeMode::Pin(_) => TimeKind::Pin,
            TimeMode::Range { .. } => TimeKind::Range,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reads {
    Shown,
    Role(Role),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    pub id: PlacementId,
    pub view: ViewRef,
    pub options: BTreeMap<String, OptionValue>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub aside: BTreeMap<String, OptionValue>,
    pub cell: Cell,
    pub title: Option<String>,
    pub zoom: u16,
    pub countries: Countries,
    pub time: TimeMode,
    pub reads: Reads,
    #[serde(default, skip_serializing_if = "crate::table::TableChoices::is_empty")]
    pub table: Box<crate::table::TableChoices>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub root: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folded: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    pub id: LayoutId,
    pub name: String,
    pub placements: Vec<Placement>,
    #[serde(default, skip_serializing_if = "crate::compare::Alignment::is_calendar")]
    pub alignment: crate::compare::Alignment,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    pub id: PageId,
    pub label: String,
    pub layouts: Vec<Layout>,
    pub current: LayoutId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PagesDocument {
    pub pages: Vec<Page>,
    pub shown: PageId,
    #[serde(skip)]
    pub defaults_written: bool,
}

impl PartialEq for PagesDocument {
    fn eq(&self, other: &Self) -> bool {
        self.pages == other.pages && self.shown == other.shown
    }
}

impl Eq for PagesDocument {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OptionKind {
    Choice { choices: Vec<String>, default: String },
    Toggle { default: bool },
    Count { min: u32, max: u32, default: Option<u32> },
    Number { min: i64, max: i64 },
    Country,
    Countries,
    Row { unset: Unset },
    Rows { unset: Unset },
    Keys,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionEntry {
    pub name: String,
    pub label: String,
    pub kind: OptionKind,
    pub single_country: bool,
    pub when: Option<When>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct When {
    pub option: String,
    pub is: Is,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Is {
    Choices(Vec<String>),
    Toggle(bool),
    OffOrHidden,
}

impl When {
    fn holds(&self, value: &OptionValue) -> bool {
        match (&self.is, value) {
            (Is::Choices(wanted), OptionValue::Choice(chosen)) => wanted.contains(chosen),
            (Is::Toggle(wanted), OptionValue::Toggle(on)) => wanted == on,
            (Is::OffOrHidden, OptionValue::Toggle(on)) => !on,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewEntry {
    pub view: ViewRef,
    pub title: String,
    pub category: String,
    pub min: Size,
    pub size: Size,
    pub options: Vec<OptionEntry>,
    pub times: Vec<TimeKind>,
    pub totals: Option<String>,
    pub map: bool,
}

const TIME_ORDER: [TimeKind; 4] = [TimeKind::Follow, TimeKind::Campaign, TimeKind::Pin, TimeKind::Range];

impl ViewEntry {
    pub fn times_for(&self, options: &BTreeMap<String, OptionValue>) -> Vec<TimeKind> {
        let totals = self.totals.as_ref().is_some_and(|name| Catalogue::shown(self, options).iter().any(|option| option.name == *name));
        if !totals {
            return self.times.clone();
        }
        TIME_ORDER.into_iter().filter(|kind| self.times.contains(kind) || matches!(kind, TimeKind::Campaign | TimeKind::Range)).collect()
    }
}

pub fn kept_time(time: TimeMode, times: &[TimeKind]) -> TimeMode {
    if times.contains(&time.kind()) {
        return time;
    }
    match time {
        TimeMode::Range { to, .. } if times.contains(&TimeKind::Pin) => TimeMode::Pin(to),
        _ if times.contains(&TimeKind::Follow) => TimeMode::Follow,
        _ => TimeMode::Campaign,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PresetId(pub String);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetEntry {
    pub id: PresetId,
    pub view: ViewRef,
    pub title: String,
    pub category: String,
    pub options: BTreeMap<String, OptionValue>,
}

impl PresetEntry {
    pub fn matches(&self, placement: &Placement) -> bool {
        placement.view == self.view && self.options.iter().all(|(name, value)| placement.options.get(name) == Some(value))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefaultPage {
    pub id: PageId,
    pub label: String,
    pub views: Vec<(ViewRef, Cell)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Catalogue {
    pub views: Vec<ViewEntry>,
    pub presets: Vec<PresetEntry>,
    pub pages: Vec<DefaultPage>,
    pub widgets: crate::widget_defaults::WidgetDefaults,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Change {
    View(ViewRef),
    Option(String, OptionValue),
    Countries(Countries),
    Time(TimeMode),
    Title(Option<String>),
    Zoom(u16),
    Reads(Reads),
    Table(crate::table::TableChoices),
    Folded(Vec<String>),
    Settings(Box<Placement>),
    UseDefault(String),
}

pub const NEW_PAGE: &str = "New Page";
pub const DEFAULT_LAYOUT: &str = "Default";
pub const UNSUPPORTED_TIME: &str = "This widget doesn’t offer that time mode. Choose one from its time menu.";
pub const UNOFFERED: &str = "That value isn’t one this widget offers.";
pub const GROUP_UNAVAILABLE: &str = "This widget was saved showing only a group of countries, which this view can’t choose, so it shows nothing rather than every country. Its saved settings are retained.";

pub const OFF_THE_GRID: &str = "A widget must sit inside the grid, at least one cell wide and tall.";
pub const ZOOM_RANGE: &str = "Zoom runs from 50% to 200%.";
pub const RANGE_ORDER: &str = "A date range ends after it starts.";

impl Placement {
    pub fn check(&self) -> Result<(), Refusal> {
        let cell = self.cell;
        if cell.w == 0 || cell.h == 0 || cell.x + cell.w > COLUMNS {
            return Err(Refusal::new(OFF_THE_GRID));
        }
        if !ZOOMS.contains(&self.zoom) {
            return Err(Refusal::new(ZOOM_RANGE));
        }
        if matches!(self.time, TimeMode::Range { from, to } if from > to) {
            return Err(Refusal::new(RANGE_ORDER));
        }
        Ok(())
    }
}

pub fn not_installed(kind: &str) -> String {
    format!("Widget type “{kind}” is not installed. Its saved settings are retained.")
}

pub fn unknown_preset(id: &PresetId) -> String {
    format!("Widget preset “{}” is not available.", id.0)
}

pub fn retired(label: &str) -> String {
    format!("This widget was saved showing {label}, which is no longer offered. Its saved settings are retained.")
}

impl OptionKind {
    pub fn default_value(&self) -> OptionValue {
        match self {
            OptionKind::Choice { default, .. } => OptionValue::Choice(default.clone()),
            OptionKind::Toggle { default } => OptionValue::Toggle(*default),
            OptionKind::Count { default, .. } => OptionValue::Count(*default),
            OptionKind::Number { .. } => OptionValue::Number(None),
            OptionKind::Country => OptionValue::Country(None),
            OptionKind::Countries => OptionValue::Countries(Vec::new()),
            OptionKind::Row { .. } => OptionValue::Row(None),
            OptionKind::Rows { .. } | OptionKind::Keys => OptionValue::Rows(Vec::new()),
        }
    }

    pub fn holds(&self, value: &OptionValue) -> bool {
        let tag = |tag: &String| !tag.trim().is_empty();
        match (self, value) {
            (OptionKind::Choice { choices, .. }, OptionValue::Choice(chosen)) => choices.contains(chosen),
            (OptionKind::Toggle { .. }, OptionValue::Toggle(_)) => true,
            (OptionKind::Count { min, max, .. }, OptionValue::Count(count)) => count.is_none_or(|n| (*min..=*max).contains(&n)),
            (OptionKind::Number { min, max }, OptionValue::Number(number)) => number.is_none_or(|n| (*min..=*max).contains(&n)),
            (OptionKind::Country, OptionValue::Country(country)) => country.as_ref().is_none_or(tag),
            (OptionKind::Country, OptionValue::NoCountry) => true,
            (OptionKind::Countries, OptionValue::Countries(countries)) => countries.iter().all(tag),
            (OptionKind::Row { .. }, OptionValue::Row(key)) => key.as_ref().is_none_or(tag),
            (OptionKind::Rows { .. } | OptionKind::Keys, OptionValue::Rows(keys)) => keys.iter().all(tag),
            _ => false,
        }
    }
}

fn following(header: crate::country::Followed<'_>, player: Option<&str>) -> BoundCountry {
    match header {
        crate::country::Followed::Country { tag, .. } => BoundCountry::Following(tag.to_owned()),
        crate::country::Followed::Gone { tag } => BoundCountry::Gone(tag.to_owned()),
        crate::country::Followed::Player => player.map_or(BoundCountry::Unset, |tag| BoundCountry::Following(tag.to_owned())),
    }
}

impl Catalogue {
    pub fn view(&self, view: &ViewRef) -> Option<&ViewEntry> {
        self.views.iter().find(|entry| entry.view == *view)
    }

    pub fn preset(&self, id: &PresetId) -> Option<&PresetEntry> {
        self.presets.iter().find(|entry| entry.id == *id)
    }

    pub fn place_preset(&self, preset: &PresetEntry, id: PlacementId, cell: Option<Cell>) -> Option<Placement> {
        let entry = self.view(&preset.view)?;
        for (name, value) in &preset.options {
            let option = entry.options.iter().find(|option| option.name == *name)?;
            if !option.kind.holds(value) {
                return None;
            }
        }
        let mut placement = self.placement(&preset.view, id, cell)?;
        for (name, value) in &preset.options {
            placement.options.insert(name.clone(), value.clone());
        }
        let title = preset.title.trim();
        if !title.is_empty() {
            placement.title = Some(title.to_owned());
        }
        Some(placement)
    }

    pub fn preset_placement(&self, id: &PresetId, placement_id: PlacementId, cell: Option<Cell>) -> Option<Placement> {
        self.place_preset(self.preset(id)?, placement_id, cell)
    }

    pub fn default_cell(&self, view: &ViewRef) -> Option<Cell> {
        let size = self.view(view)?.size;
        Some(Cell { x: 0, y: 0, w: size.w.clamp(1, COLUMNS), h: size.h.max(1) })
    }

    pub fn placement(&self, view: &ViewRef, id: PlacementId, cell: Option<Cell>) -> Option<Placement> {
        let entry = self.view(view)?;
        Some(Placement {
            id,
            view: view.clone(),
            options: entry.options.iter().filter(|option| bound(option).is_none()).map(|option| (option.name.clone(), option.kind.default_value())).collect(),
            aside: BTreeMap::new(),
            root: Vec::new(),
            cell: cell.or_else(|| self.default_cell(view))?,
            title: None,
            zoom: 100,
            countries: Countries::Follow,
            time: match entry.times.first() {
                Some(TimeKind::Campaign) => TimeMode::Campaign,
                _ => TimeMode::Follow,
            },
            reads: Reads::Shown,
            table: Box::default(),
            folded: Vec::new(),
        })
    }

    pub fn defaults(&self, page: &PageId) -> Vec<Placement> {
        let Some(defaults) = self.pages.iter().find(|default| default.id == *page) else { return Vec::new() };
        let placements = defaults.views.iter().enumerate().filter_map(|(at, (view, cell))| self.placement(view, PlacementId(at as u32 + 1), Some(*cell))).map(|placement| self.fitted(placement)).collect();
        compact(placements)
    }

    pub fn document(&self) -> PagesDocument {
        let pages: Vec<Page> = if self.pages.is_empty() {
            vec![blank(PageId("page-1".into()), NEW_PAGE.into())]
        } else {
            self.pages.iter().map(|default| blank(default.id.clone(), default.label.clone()).with(self.defaults(&default.id))).collect()
        };
        PagesDocument { shown: pages[0].id.clone(), pages, defaults_written: false }
    }

    pub fn unavailable(&self, placement: &Placement) -> Option<String> {
        let Some(entry) = self.view(&placement.view) else { return Some(not_installed(&placement.view.kind)) };
        if placement.countries.group().is_some() && Self::countries_option(entry).is_none() {
            return Some(GROUP_UNAVAILABLE.into());
        }
        if !entry.times_for(&placement.options).contains(&placement.time.kind()) {
            return Some(UNSUPPORTED_TIME.into());
        }

        entry.options.iter().find(|option| placement.options.get(&option.name).is_some_and(|value| !option.kind.holds(value))).map(|option| retired(&option.label))
    }

    pub fn shown<'e>(entry: &'e ViewEntry, options: &BTreeMap<String, OptionValue>) -> Vec<&'e OptionEntry> {
        let mut values: Vec<(bool, OptionValue)> = Vec::with_capacity(entry.options.len());
        for option in &entry.options {
            let stored = || options.get(&option.name).filter(|value| option.kind.holds(value)).cloned().unwrap_or_else(|| option.kind.default_value());
            let shown = option.when.as_ref().is_none_or(|when| {
                entry.options.iter().zip(&values).find(|(by, _)| by.name == when.option).is_some_and(|(_, (by_shown, value))| (!by_shown && when.is == Is::OffOrHidden) || when.holds(value))
            });
            values.push((shown, if shown { stored() } else { option.kind.default_value() }));
        }
        entry.options.iter().zip(values).filter_map(|(option, (shown, _))| shown.then_some(option)).collect()
    }

    pub fn countries_option(entry: &ViewEntry) -> Option<&OptionEntry> {
        entry.options.iter().find(|option| option.kind == OptionKind::Countries)
    }

    pub fn single_choice(&self, placement: &Placement, change: &Change) -> bool {
        let Some(entry) = self.view(&placement.view) else { return false };
        match change {
            Change::Option(name, OptionValue::Country(Some(_))) => entry.options.iter().any(|option| option.name == *name && option.single_country),
            Change::Option(name, OptionValue::Row(Some(_))) => entry.options.iter().any(|option| option.name == *name && matches!(option.kind, OptionKind::Row { .. })),
            _ => false,
        }
    }

    pub fn row_choice(&self, placement: &Placement, option: &str, present: Option<&dyn Fn(&str) -> bool>) -> Option<RowChoice> {
        let entry = self.view(&placement.view)?.options.iter().find(|entry| entry.name == option)?;
        let saved: Vec<String> = match (&entry.kind, placement.options.get(option)) {
            (OptionKind::Row { .. }, Some(OptionValue::Row(Some(key)))) => vec![key.clone()],
            (OptionKind::Rows { .. }, Some(OptionValue::Rows(keys))) => keys.clone(),
            (OptionKind::Row { .. } | OptionKind::Rows { .. }, _) => Vec::new(),
            _ => return None,
        };
        if saved.is_empty() {
            let (OptionKind::Row { unset } | OptionKind::Rows { unset }) = entry.kind else { return None };
            return Some(RowChoice::Unset(unset));
        }
        let (held, gone) = saved.into_iter().partition(|key| present.is_none_or(|present| present(key.as_str())));
        Some(RowChoice::Chosen { held, gone })
    }

    pub fn resolve_country(&self, placement: &Placement, header: crate::country::Followed<'_>, player: Option<&str>) -> Option<ResolvedCountry> {
        let entry = self.view(&placement.view)?;
        let option = entry.options.iter().find(|option| option.name == COUNTRY_OPTION && option.kind == OptionKind::Country)?;
        if option.when.is_some() && !Self::shown(entry, &placement.options).contains(&option) {
            return None;
        }
        let pinned = match placement.options.get(&option.name) {
            Some(OptionValue::Country(Some(tag))) => Some(tag.clone()),
            _ => None,
        };
        let bound = match pinned {
            Some(tag) => BoundCountry::Pinned(tag),
            None => following(header, player),
        };
        Some(ResolvedCountry { option: option.name.clone(), bound })
    }

    pub fn followed_default(&self, option: &OptionEntry) -> OptionValue {
        bound(option).and_then(|key| self.widgets.get(key).and_then(|token| key.value(option, token))).unwrap_or_else(|| option.kind.default_value())
    }

    pub fn overridden(placement: &Placement, option: &OptionEntry) -> bool {
        bound(option).is_some() && placement.options.contains_key(&option.name)
    }

    pub fn resolved(&self, placement: &Placement) -> BTreeMap<String, OptionValue> {
        let mut options = placement.options.clone();
        if let Some(entry) = self.view(&placement.view) {
            for option in entry.options.iter().filter(|option| bound(option).is_some()) {
                if !options.contains_key(&option.name) {
                    options.insert(option.name.clone(), self.followed_default(option));
                }
            }
        }
        options
    }

    pub fn effective_options(&self, placement: &Placement, header: crate::country::Followed<'_>, player: Option<&str>) -> BTreeMap<String, OptionValue> {
        let mut options = self.resolved(placement);
        if let Some(resolved) = self.resolve_country(placement, header, player) {
            options.insert(resolved.option, OptionValue::Country(resolved.bound.tag().map(str::to_owned)));
        }
        if let Some(entry) = self.view(&placement.view)
            && entry.options.iter().any(|option| option.name == FOLLOW_OPTION && option.kind == OptionKind::Country)
        {
            let ranked = Self::countries_option(entry).is_none_or(|option| !matches!(placement.options.get(&option.name), Some(OptionValue::Countries(chosen)) if !chosen.is_empty()))
                && matches!(placement.countries.group(), None | Some(Group::Top(_)));
            let shown = match options.get(FOLLOW_OPTION) {
                Some(OptionValue::Country(Some(tag))) => Some(tag.clone()),
                Some(OptionValue::NoCountry) => None,
                _ if ranked => following(header, player).tag().map(str::to_owned),
                _ => None,
            };
            options.insert(FOLLOW_OPTION.to_owned(), OptionValue::Country(shown));
        }
        options
    }

    pub fn minimum(&self, view: &ViewRef) -> Size {
        self.view(view).map_or(Size { w: 1, h: 4 }, |entry| Size { w: entry.min.w.clamp(1, COLUMNS), h: entry.min.h.max(1) })
    }

    fn fitted(&self, mut placement: Placement) -> Placement {
        let min = self.minimum(&placement.view);
        let cell = &mut placement.cell;
        cell.w = cell.w.clamp(min.w, COLUMNS);
        cell.h = cell.h.max(min.h);
        cell.x = cell.x.min(COLUMNS - cell.w);
        placement
    }

    pub fn changed(&self, placement: &Placement, change: Change) -> Result<Placement, Refusal> {
        let next = self.one_change(placement, change)?;
        next.check()?;
        Ok(next)
    }

    fn one_change(&self, placement: &Placement, change: Change) -> Result<Placement, Refusal> {
        let mut next = placement.clone();
        match change {
            Change::View(view) => {
                let entry = self.view(&view).ok_or_else(|| Refusal(not_installed(&view.kind)))?;
                let names: BTreeSet<&String> = placement.options.keys().chain(placement.aside.keys()).collect();
                next.options = BTreeMap::new();
                next.aside = BTreeMap::new();
                for name in names {
                    let held = [placement.options.get(name), placement.aside.get(name)];
                    let offered = entry.options.iter().find(|option| option.name == *name);
                    let shown = offered.and_then(|option| held.iter().position(|value| value.is_some_and(|value| option.kind.holds(value))));
                    if let Some(value) = held.iter().enumerate().filter(|(at, _)| Some(*at) != shown).find_map(|(_, value)| *value) {
                        next.aside.insert(name.clone(), value.clone());
                    }
                    if let Some(at) = shown {
                        next.options.insert(name.clone(), held[at].cloned().expect("a shown value is held"));
                    }
                }
                for option in entry.options.iter().filter(|option| bound(option).is_none()) {
                    next.options.entry(option.name.clone()).or_insert_with(|| option.kind.default_value());
                }
                next.time = kept_time(next.time, &entry.times_for(&next.options));
                next.view = view;
                return Ok(self.fitted(next));
            }
            Change::Option(name, value) => {
                let entry = self.view(&placement.view).ok_or_else(|| Refusal(not_installed(&placement.view.kind)))?;
                let option = entry.options.iter().find(|option| option.name == name).ok_or_else(|| Refusal::new(UNOFFERED))?;
                if !option.kind.holds(&value) {
                    return Err(Refusal::new(UNOFFERED));
                }
                if bound(option).is_some() && value == self.followed_default(option) {
                    next.options.remove(&name);
                } else {
                    next.options.insert(name, value);
                }
                next.time = kept_time(next.time, &entry.times_for(&next.options));
            }
            Change::UseDefault(name) => {
                let entry = self.view(&placement.view).ok_or_else(|| Refusal(not_installed(&placement.view.kind)))?;
                if !entry.options.iter().any(|option| option.name == name) {
                    return Err(Refusal::new(UNOFFERED));
                }
                next.options.remove(&name);
                next.time = kept_time(next.time, &entry.times_for(&next.options));
            }
            Change::Countries(countries) => next.countries = countries,
            Change::Time(time) => {
                if self.view(&placement.view).is_some_and(|entry| !entry.times_for(&placement.options).contains(&time.kind())) {
                    return Err(Refusal::new(UNSUPPORTED_TIME));
                }
                next.time = time;
            }
            Change::Title(title) => next.title = title.map(|title| title.trim().to_owned()).filter(|title| !title.is_empty()),
            Change::Zoom(zoom) => next.zoom = zoom,
            Change::Reads(reads) => next.reads = reads,
            Change::Table(table) => {
                if !table.widths_fit() {
                    return Err(Refusal::new(crate::table::COLUMN_WIDTH));
                }
                next.table = Box::new(table);
            }
            Change::Folded(folded) => next.folded = folded,
            Change::Settings(settings) => {
                let settings = *settings;
                if settings.view != next.view {
                    next = self.one_change(&next, Change::View(settings.view.clone()))?;
                }
                let followed: Vec<String> = self.view(&next.view).map(|entry| entry.options.iter().filter(|option| bound(option).is_some() && !settings.options.contains_key(&option.name)).map(|option| option.name.clone()).collect()).unwrap_or_default();
                let options = settings.options.into_iter().map(|(name, value)| Change::Option(name, value)).chain(followed.into_iter().map(Change::UseDefault));
                let fields = [Change::Countries(settings.countries), Change::Time(settings.time), Change::Title(settings.title), Change::Zoom(settings.zoom), Change::Reads(settings.reads), Change::Table(*settings.table), Change::Folded(settings.folded)];
                for change in options.chain(fields) {
                    let changed = self.one_change(&next, change.clone())?;
                    if changed != next {
                        next = changed;
                    }
                }
                next.aside = settings.aside;
            }
        }
        Ok(next)
    }
}

fn blank(id: PageId, label: String) -> Page {
    Page { id, label, layouts: vec![Layout { id: LayoutId(1), name: DEFAULT_LAYOUT.into(), placements: Vec::new(), alignment: crate::compare::Alignment::Calendar }], current: LayoutId(1) }
}

impl Page {
    pub fn layout(&self) -> &Layout {
        self.layouts.iter().find(|layout| layout.id == self.current).expect("a checked page holds its current layout")
    }

    pub fn layout_mut(&mut self) -> &mut Layout {
        let current = self.current;
        self.layouts.iter_mut().find(|layout| layout.id == current).expect("a checked page holds its current layout")
    }

    fn with(mut self, placements: Vec<Placement>) -> Page {
        self.layout_mut().placements = placements;
        self
    }
}

impl PagesDocument {
    pub fn page(&self, id: &PageId) -> Option<&Page> {
        self.pages.iter().find(|page| page.id == *id)
    }

    pub fn page_mut(&mut self, id: &PageId) -> Option<&mut Page> {
        self.pages.iter_mut().find(|page| page.id == *id)
    }

    pub fn shown(&self) -> &Page {
        self.page(&self.shown).expect("a checked document shows one of its pages")
    }

    pub fn fresh_page(&self) -> PageId {
        let taken: BTreeSet<&str> = self.pages.iter().map(|page| page.id.0.as_str()).collect();
        (1..).map(|n| format!("page-{n}")).find(|id| !taken.contains(id.as_str())).map(PageId).expect("some page number is free")
    }

    pub fn add_page(&mut self, label: &str) -> PageId {
        let id = self.fresh_page();
        self.pages.push(blank(id.clone(), label.into()));
        id
    }
}

const BREAKDOWN_KINDS: &[&str] = &["casualties-breakdown", "equipment-losses", "bombing-damage-breakdown", "construction-spending", "dockyard-spending", "military-factory-spending", "political-power-spending-breakdown"];
const FORM_CHOSEN: &[&str] = &["casualties-breakdown", "bombing-damage-breakdown"];
const DROPPED: &[&str] = &["form", "namesInRing", "factories"];

fn breakdown_view(placement: &mut Placement) {
    let chosen = match placement.options.get("form") {
        Some(OptionValue::Choice(form)) if FORM_CHOSEN.contains(&placement.view.kind.as_str()) => Some(form.clone()),
        _ => None,
    };
    match (chosen, placement.view.view.as_str()) {
        (Some(form), _) if matches!(form.as_str(), "ring" | "parts" | "mosaic") => placement.view.view = form,
        (_, "default") => placement.view.view = "ring".to_owned(),
        _ => {}
    }
}

impl PagesDocument {
    fn breakdowns(&mut self) {
        let placements = self.pages.iter_mut().flat_map(|page| &mut page.layouts).flat_map(|layout| &mut layout.placements);
        for placement in placements {
            match placement.view.kind.as_str() {
                "territory-breakdown" => {
                    placement.view = ViewRef { kind: "territory".to_owned(), view: "share".to_owned() };
                }
                "production-spending" => {
                    let dockyards = matches!(placement.options.get("factories"), Some(OptionValue::Choice(f)) if f == "dockyards");
                    placement.view.kind = if dockyards { "dockyard-spending" } else { "military-factory-spending" }.to_owned();
                    breakdown_view(placement);
                    if !dockyards && placement.view.view != "months" {
                        placement.options.insert("scope".to_owned(), OptionValue::Choice("all".to_owned()));
                    }
                }
                kind if BREAKDOWN_KINDS.contains(&kind) => breakdown_view(placement),
                _ => continue,
            }
            let breakdown = placement.view.view != "months";
            if breakdown {
                placement.time = match placement.time {
                    TimeMode::Range { to, .. } => TimeMode::Pin(to),
                    TimeMode::Campaign => TimeMode::Follow,
                    kept => kept,
                };
            }
            if placement.view.kind == "military-factory-spending" && breakdown
                && let Some(OptionValue::Choice(equipment)) = placement.options.remove("equipment")
            {
                placement.options.insert("scope".to_owned(), OptionValue::Choice(equipment));
            }
            if placement.options.contains_key("refits") || matches!(placement.view.kind.as_str(), "military-factory-spending" | "dockyard-spending") && breakdown {
                placement.options.insert("refits".to_owned(), OptionValue::Toggle(true));
            }
            if !breakdown {
                placement.options.remove("refits");
            }
            for dropped in DROPPED {
                placement.options.remove(*dropped);
            }
        }
    }
}

const HEAT_LANES: &[(&str, &str)] = &[("air-superiority", "timeline"), ("air-superiority", "timeline-sides"), ("naval-supremacy", "timeline"), ("convoy-health", "default"), ("weather-by-region", "default")];
const HEAT_DROPPED: &[&str] = &["top", "modifier", "playback", "days"];

impl PagesDocument {
    fn heat_lanes(&mut self) {
        let placements = self.pages.iter_mut().flat_map(|page| &mut page.layouts).flat_map(|layout| &mut layout.placements);
        for placement in placements {
            if placement.view.kind == "weather-by-region" && placement.view.view == "modifiers" {
                placement.view.view = "default".to_owned();
            }
            if HEAT_LANES.iter().any(|(kind, view)| placement.view.kind == *kind && placement.view.view == *view) {
                for dropped in HEAT_DROPPED {
                    placement.options.remove(*dropped);
                }
            }
        }
    }
}

const MATRICES: &[(&str, &str)] = &[
    ("casualties-between", "matrix"),
    ("diplomatic-relations", "default"),
    ("trade-flows", "matrix"),
    ("intel-network-coverage", "default"),
    ("who-spies-on-whom", "matrix"),
    ("decryption", "matrix"),
];
const MATRIX_TOPS: [u32; 4] = [5, 10, 15, 20];

fn nearest_top(n: u32) -> u32 {
    MATRIX_TOPS.into_iter().min_by_key(|t| (t.abs_diff(n), *t)).unwrap_or(n)
}

impl PagesDocument {
    fn matrices(&mut self) {
        let placements = self.pages.iter_mut().flat_map(|page| &mut page.layouts).flat_map(|layout| &mut layout.placements);
        for placement in placements {
            if !MATRICES.iter().any(|(kind, view)| placement.view.kind == *kind && placement.view.view == *view) {
                continue;
            }
            if let Some(OptionValue::Count(Some(n))) = placement.options.get_mut("top") {
                *n = nearest_top(*n);
            }
            if placement.view.kind == "decryption" {
                placement.options.remove("role");
            }
        }
    }
}

impl PagesDocument {
    fn cards(&mut self) {
        let placements = self.pages.iter_mut().flat_map(|page| &mut page.layouts).flat_map(|layout| &mut layout.placements);
        for placement in placements.filter(|p| p.view.kind == "war-goals") {
            placement.options.remove("targetNames");
        }
    }

    fn produced(&mut self) {
        let placements = self.pages.iter_mut().flat_map(|page| &mut page.layouts).flat_map(|layout| &mut layout.placements);
        for placement in placements.filter(|p| p.view.kind == "equipment-produced") {
            if let Some(measure) = placement.options.remove("measure") {
                placement.options.insert("period".to_owned(), measure);
            }
            if let Some(OptionValue::Rows(types)) = placement.options.remove("equipment")
                && let [token] = types.as_slice()
                && placement.root.is_empty()
            {
                placement.root = vec![format!("token:{token}")];
            }
            let units = matches!(placement.options.get("count"), Some(OptionValue::Choice(c)) if c == "units") || !placement.options.contains_key("count");
            let count = if units && !placement.root.is_empty() { "units" } else { "ic" };
            placement.options.insert("count".to_owned(), OptionValue::Choice(count.to_owned()));
            if placement.options.remove("refits").is_some() {
                placement.options.insert("conversions".to_owned(), OptionValue::Toggle(true));
            }
        }
    }
}

const FLOWS: &[(&str, &str)] = &[("trade-flows", "flow"), ("production-licences", "default"), ("volunteers", "default")];

impl PagesDocument {
    fn flows(&mut self) {
        let placements = self.pages.iter_mut().flat_map(|page| &mut page.layouts).flat_map(|layout| &mut layout.placements);
        for placement in placements {
            if !FLOWS.iter().any(|(kind, view)| placement.view.kind == *kind && placement.view.view == *view) {
                continue;
            }
            if matches!(placement.options.get("top"), None | Some(OptionValue::Count(None))) {
                placement.options.insert("top".to_owned(), OptionValue::Count(Some(10)));
            }
            let totals = match placement.view.kind.as_str() {
                "trade-flows" => matches!(placement.options.get("measure"), Some(OptionValue::Choice(m)) if m == "ic"),
                "production-licences" => true,
                _ => false,
            };
            if !totals {
                placement.time = match placement.time {
                    TimeMode::Range { to, .. } => TimeMode::Pin(to),
                    TimeMode::Campaign => TimeMode::Follow,
                    kept => kept,
                };
            }
        }
    }
}

const OLD_FOLLOW_MODES: &[(&str, &str, bool, u32)] = &[
    ("air-kills-losses", "lines", true, 21),
    ("naval-losses", "lines", true, 14),
    ("navy-size", "lines", true, 14),
    ("stability", "default", true, 21),
    ("occupation-trend", "lines", true, 21),
    ("raid-tally", "lines", false, 365),
    ("command-power", "default", false, 365),
    ("nuclear-arsenal", "lines", false, 365),
    ("occupation-trend", "mix", false, 365),
    ("political-power", "default", false, 365),
];
const LIVE_WINDOWS: [(&str, u32); 3] = [("month", 31), ("quarter", 92), ("year", 365)];

impl PagesDocument {
    fn live_windows(&mut self) {
        let placements = self.pages.iter_mut().flat_map(|page| &mut page.layouts).flat_map(|layout| &mut layout.placements);
        for placement in placements {
            let Some(&(_, _, recent_default, days_default)) = OLD_FOLLOW_MODES.iter().find(|(kind, view, ..)| placement.view.kind == *kind && placement.view.view == *view) else { continue };
            let recent = match placement.options.remove("playback") {
                Some(OptionValue::Choice(mode)) => mode == "Recent window",
                _ => recent_default,
            };
            let days = match placement.options.remove("days") {
                Some(OptionValue::Count(Some(days))) => days,
                _ => days_default,
            };
            let window = if recent { LIVE_WINDOWS.into_iter().min_by_key(|(_, length)| length.abs_diff(days)).map_or("start", |(window, _)| window) } else { "start" };
            placement.options.insert("window".to_owned(), OptionValue::Choice(window.to_owned()));
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Overriding {
    pub page: PageId,
    pub layout: LayoutId,
    pub placement: PlacementId,
    pub option: Option<String>,
}

impl Catalogue {
    fn bound_named(&self, name: &str, value: &OptionValue) -> bool {
        self.views.iter().flat_map(|entry| &entry.options).any(|option| option.name == name && bound(option).is_some() && option.kind.default_value() == *value)
    }

    pub fn unwritten(&self, doc: &mut PagesDocument) {
        let placements = doc.pages.iter_mut().flat_map(|page| &mut page.layouts).flat_map(|layout| &mut layout.placements);
        for placement in placements {
            if let Some(entry) = self.view(&placement.view) {
                for option in entry.options.iter().filter(|option| bound(option).is_some()) {
                    if placement.options.get(&option.name) == Some(&option.kind.default_value()) {
                        placement.options.remove(&option.name);
                    }
                }
            }
            placement.aside.retain(|name, value| !self.bound_named(name, value));
            let table = &mut placement.table;
            if table.height == Some(crate::table::RowHeight::Normal) {
                table.height = None;
            }
            if table.bars == Some(crate::table::Bars::Sorted) {
                table.bars = None;
            }
            if table.rank == Some(false) {
                table.rank = None;
            }
        }
        doc.defaults_written = false;
    }

    pub fn overriding(&self, doc: &PagesDocument, key: Key) -> Vec<Overriding> {
        let mut out = Vec::new();
        for page in &doc.pages {
            for layout in &page.layouts {
                for placement in &layout.placements {
                    let option = self.view(&placement.view).and_then(|entry| entry.options.iter().find(|option| bound(option) == Some(key) && placement.options.contains_key(&option.name)));
                    if option.is_some() || crate::widget_defaults::table_overrides(key, &placement.table) {
                        out.push(Overriding { page: page.id.clone(), layout: layout.id, placement: placement.id, option: option.map(|option| option.name.clone()) });
                    }
                }
            }
        }
        out
    }

    pub fn without_overrides(&self, placement: &Placement, key: Key) -> Placement {
        let mut next = placement.clone();
        if let Some(entry) = self.view(&placement.view) {
            for option in entry.options.iter().filter(|option| bound(option) == Some(key)) {
                next.options.remove(&option.name);
            }
        }
        next.table = Box::new(crate::widget_defaults::without_table(key, &placement.table));
        next
    }
}

impl Document for PagesDocument {
    const NAME: &'static str = "pages and layouts";
    const VERSION: u32 = 16;
    const OLDEST: u32 = 7;

    fn upgraded(mut self, from: u32) -> Self {
        if from < 8 {
            self.breakdowns();
        }
        if from < 9 {
            self.heat_lanes();
        }
        if from < 10 {
            self.produced();
        }
        if from < 11 {
            self.matrices();
        }
        if from < 12 {
            self.cards();
        }
        if from < 13 {
            self.flows();
        }
        if from < 14 {
            self.live_windows();
        }
        if from < 16 {
            self.defaults_written = true;
        }
        self
    }

    fn check(&self) -> Result<(), Refusal> {
        let broken = |what: &str| Err(Refusal(format!("The pages and layouts document is inconsistent: {what}.")));
        let mut pages = BTreeSet::new();
        if self.pages.is_empty() {
            return broken("it holds no page");
        }
        for page in &self.pages {
            if !pages.insert(&page.id) {
                return broken("two pages share an id");
            }
            if !page.layouts.iter().any(|layout| layout.id == page.current) {
                return broken("a page's current layout is missing");
            }
            let mut layouts = BTreeSet::new();
            let mut names = BTreeSet::new();
            for layout in &page.layouts {
                if !layouts.insert(layout.id) || !names.insert(layout.name.to_lowercase()) {
                    return broken("two layouts on a page share an id or a name");
                }
                let mut placements = BTreeSet::new();
                for placement in &layout.placements {
                    if !placements.insert(placement.id) {
                        return broken("two widgets on a layout share an id");
                    }
                    if let Err(refusal) = placement.check() {
                        return broken(refusal.0.trim_end_matches('.'));
                    }
                }
            }
        }
        if !pages.contains(&self.shown) {
            return broken("the shown page is missing");
        }
        Ok(())
    }
}

pub const BREAKPOINTS: [(u32, u16); 4] = [(1280, 12), (850, 12), (520, 6), (0, 2)];
pub const WIDEN_TO_EDIT: &str = "Widen the window to edit this layout. A narrow window shows it stacked.";

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GridMetrics {
    pub row: f32,
    pub gap: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub fn cell_rect(cell: Cell, columns: u16, width: f32, metrics: GridMetrics) -> Rect {
    let GridMetrics { row, gap } = metrics;
    let columns = f32::from(columns.max(1));
    let column = (width - gap * (columns - 1.0)) / columns;
    let span = |cells: u16, size: f32| size * f32::from(cells) + gap * f32::from(cells.saturating_sub(1));
    Rect {
        x: ((column + gap) * f32::from(cell.x)).round(),
        y: ((row + gap) * f32::from(cell.y)).round(),
        w: span(cell.w, column).round(),
        h: span(cell.h, row).round(),
    }
}

fn stride(columns: u16, width: f32, metrics: GridMetrics) -> Option<(f32, f32)> {
    let columns = f32::from(columns.max(1));
    let column = (width - metrics.gap * (columns - 1.0)) / columns;
    let (across, down) = (column + metrics.gap, metrics.row + metrics.gap);
    (column.is_finite() && column > 0.0 && across.is_finite() && down.is_finite() && across > 0.0 && down > 0.0).then_some((across, down))
}

fn index_at(at: f32, stride: f32, last: u16) -> u16 {
    if !(at > 0.0) {
        return 0;
    }
    let origin = |index: u16| (stride * f32::from(index)).round();
    let mut index = (at / stride).min(f32::from(last)) as u16;
    while index < last && origin(index + 1) <= at {
        index += 1;
    }
    while index > 0 && origin(index) > at {
        index -= 1;
    }
    index
}

pub const ROWS: u16 = u16::MAX / 2;

pub fn cell_at(point: (f32, f32), columns: u16, width: f32, metrics: GridMetrics) -> (u16, u16) {
    let Some((across, down)) = stride(columns, width, metrics) else { return (0, 0) };
    (index_at(point.0, across, columns.max(1) - 1), index_at(point.1, down, ROWS - 1))
}

pub fn span_at(size: (f32, f32), columns: u16, width: f32, metrics: GridMetrics) -> (u16, u16) {
    let Some((across, down)) = stride(columns, width, metrics) else { return (1, 1) };
    let cells = |size: f32, stride: f32, most: u16| {
        let cells = ((size + metrics.gap) / stride).round();
        if cells >= f32::from(most) {
            most
        } else if cells >= 1.0 {
            cells as u16
        } else {
            1
        }
    };
    (cells(size.0, across, columns.max(1)), cells(size.1, down, ROWS))
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Arranged {
    pub id: PlacementId,
    pub cell: Cell,
    pub rect: Rect,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Arrangement {
    pub columns: u16,
    pub widgets: Vec<Arranged>,
    pub height: f32,
}

pub fn columns_at(width: u32) -> u16 {
    BREAKPOINTS.iter().find(|(from, _)| width >= *from).map_or(2, |(_, columns)| *columns)
}

pub fn narrow(width: u32) -> bool {
    columns_at(width) < COLUMNS
}

pub fn arranged(placements: &[Placement], width: u32, metrics: GridMetrics) -> Arrangement {
    let columns = columns_at(width);
    let cells: Vec<(PlacementId, Cell)> = if columns == COLUMNS {
        placements.iter().map(|placement| (placement.id, placement.cell)).collect()
    } else {
        let mut order: Vec<&Placement> = placements.iter().collect();
        order.sort_by_key(|placement| (placement.cell.y, placement.cell.x, placement.id));
        let mut y = 0;
        order
            .into_iter()
            .map(|placement| {
                let cell = Cell { x: 0, y: placed_at(y, placement.cell.h), w: columns, h: placement.cell.h };
                y = y.saturating_add(placement.cell.h);
                (placement.id, cell)
            })
            .collect()
    };
    let rows = cells.iter().map(|(_, cell)| bottom(*cell)).max().unwrap_or(0);
    let height = if rows == 0 { 0.0 } else { cell_rect(Cell { x: 0, y: 0, w: 1, h: rows }, columns, width as f32, metrics).h };
    let widgets = cells.into_iter().map(|(id, cell)| Arranged { id, cell, rect: cell_rect(cell, columns, width as f32, metrics) }).collect();
    Arrangement { columns, widgets, height }
}

pub fn fresh_placement(placements: &[Placement]) -> PlacementId {
    PlacementId(placements.iter().map(|placement| placement.id.0).max().unwrap_or(0) + 1)
}

fn overlaps(a: Cell, b: Cell) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < bottom(b) && b.y < bottom(a)
}

fn columns_meet(a: Cell, b: Cell) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w
}

fn bottom(cell: Cell) -> u16 {
    cell.y.saturating_add(cell.h)
}

fn placed_at(y: u16, h: u16) -> u16 {
    y.min(u16::MAX - h)
}

pub fn compact(mut placements: Vec<Placement>) -> Vec<Placement> {
    placements.sort_by_key(|placement| (placement.cell.y, placement.cell.x, placement.id));
    let mut placed: Vec<Placement> = Vec::with_capacity(placements.len());
    for mut placement in placements {
        placement.cell.y = placed_at(placed.iter().filter(|above| columns_meet(above.cell, placement.cell)).map(|above| bottom(above.cell)).max().unwrap_or(0), placement.cell.h);
        placed.push(placement);
    }
    placed
}

pub fn settle(placements: Vec<Placement>, moved: PlacementId) -> Vec<Placement> {
    let (mut fixed, mut others): (Vec<_>, Vec<_>) = placements.into_iter().partition(|placement| placement.id == moved);
    others.sort_by_key(|placement| (placement.cell.y, placement.cell.x, placement.id));
    for mut placement in others {
        while let Some(below) = fixed.iter().filter(|placed| overlaps(placed.cell, placement.cell)).map(|placed| bottom(placed.cell)).max() {
            let next = placed_at(below, placement.cell.h);
            if next == placement.cell.y {
                break;
            }
            placement.cell.y = next;
        }
        fixed.push(placement);
    }
    compact(fixed)
}

pub fn first_free(placements: &[Placement], w: u16, h: u16) -> Cell {
    let (w, h) = (w.clamp(1, COLUMNS), h.max(1));
    let mut rows: Vec<u16> = placements.iter().map(|placed| bottom(placed.cell)).collect();
    rows.push(0);
    rows.sort_unstable();
    rows.dedup();
    let free = |cell: Cell| placements.iter().all(|placed| !overlaps(placed.cell, cell));
    rows.iter()
        .filter(|&&y| y.checked_add(h).is_some())
        .find_map(|&y| (0..=COLUMNS - w).map(|x| Cell { x, y, w, h }).find(|&cell| free(cell)))
        .unwrap_or(Cell { x: 0, y: placed_at(rows.last().copied().unwrap_or(0), h), w, h })
}

pub fn add(mut placements: Vec<Placement>, mut placement: Placement) -> Vec<Placement> {
    placement.cell = first_free(&placements, placement.cell.w, placement.cell.h);
    placements.push(placement);
    placements
}

pub fn arrange(placements: Vec<Placement>, id: PlacementId, cell: Cell, min: Size) -> Option<Vec<Placement>> {
    let mut placements = placements;
    let placement = placements.iter_mut().find(|placement| placement.id == id)?;
    let w = cell.w.clamp(min.w, COLUMNS);
    placement.cell = Cell { x: cell.x.min(COLUMNS - w), y: cell.y, w, h: cell.h.max(min.h) };
    Some(settle(placements, id))
}

pub fn remove(placements: Vec<Placement>, id: PlacementId) -> Option<Vec<Placement>> {
    let before = placements.len();
    let kept: Vec<_> = placements.into_iter().filter(|placement| placement.id != id).collect();
    (kept.len() < before).then(|| compact(kept))
}
