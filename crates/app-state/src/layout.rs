use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::document::{Document, Stored};
use crate::machine::Refusal;
use crate::session::Role;
use crate::widget_defaults::{bound, Key};

pub use crate::share::Share;

const GRID_COLUMNS: u32 = 12;
const DEFAULTS_VERSION: u32 = 24;
pub const ZOOMS: std::ops::RangeInclusive<u16> = 50..=200;
pub const COUNTRY_OPTION: &str = "country";
pub(crate) const FOLLOW_OPTION: &str = "follow";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BoundCountry {
    Unset,
    Every,
    Following(String),
    Pinned(String),
    Gone(String),
}

impl BoundCountry {
    pub fn tag(&self) -> Option<&str> {
        match self {
            BoundCountry::Following(tag) | BoundCountry::Pinned(tag) => Some(tag),
            BoundCountry::Unset | BoundCountry::Every | BoundCountry::Gone(_) => None,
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
    Text(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unset {
    Follow,
    Choose,
    Every,
}


#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    pub x: Share,
    pub y: u16,
    pub w: Share,
    pub h: u16,
}

impl Cell {
    pub fn right(self) -> Share {
        self.x.plus(self.w)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub w: Share,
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

impl Reads {
    pub fn other_role(self, shown: Option<Role>) -> Option<Role> {
        match self {
            Reads::Role(role) if Some(role) != shown => Some(role),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    pub id: PlacementId,
    pub view: ViewRef,
    pub options: BTreeMap<String, OptionValue>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub aside: BTreeMap<String, OptionValue>,
    pub cell: Cell,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<PresetId>,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stack: Vec<Stacked>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stacked {
    pub view: String,
    pub weight: u16,
}

impl Placement {
    pub fn stacked(&self) -> Vec<Stacked> {
        if self.stack.is_empty() { vec![Stacked { view: self.view.view.clone(), weight: STACK_WEIGHT }] } else { self.stack.clone() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    pub id: LayoutId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub placements: Vec<Placement>,
    #[serde(default, skip_serializing_if = "crate::compare::Alignment::is_calendar")]
    pub alignment: crate::compare::Alignment,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    pub id: PageId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub layouts: Vec<Layout>,
    pub current: LayoutId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PagesDocument {
    pub pages: Vec<Page>,
    pub shown: PageId,
    #[serde(default)]
    pub(crate) defaults_version: u32,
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
    Text { max: u16 },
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
}

impl When {
    fn holds(&self, value: &OptionValue) -> bool {
        match (&self.is, value) {
            (Is::Choices(wanted), OptionValue::Choice(chosen)) => wanted.contains(chosen),
            (Is::Toggle(wanted), OptionValue::Toggle(on)) => wanted == on,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewEntry {
    pub view: ViewRef,
    pub title: String,
    pub category: String,
    pub least_rows: u16,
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
    #[serde(default)]
    pub recorded: bool,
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
    pub placements: Vec<Placement>,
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
    Stack(Vec<Stacked>),
    Settings(Box<Placement>),
    UseDefault(String),
}

pub(crate) const NEW_PAGE: &str = "New Page";
pub(crate) const DEFAULT_LAYOUT: &str = "Default";
pub const UNSUPPORTED_TIME: &str = "This widget doesn’t offer that time mode. Choose one from its time menu.";
pub(crate) const UNOFFERED: &str = "That value isn’t one this widget offers.";
pub(crate) const GROUP_UNAVAILABLE: &str = "This widget was saved showing only a group of countries, which this view can’t choose, so it shows nothing rather than every country. Its saved settings are retained.";

pub(crate) const OFF_THE_GRID: &str = "A widget must sit inside the page, with some width and at least one row.";
pub(crate) const ZOOM_RANGE: &str = "Zoom runs from 50% to 200%.";
pub const RANGE_ORDER: &str = "A date range ends after it starts.";
pub const STACK_WEIGHT: u16 = 1000;
pub(crate) const STACK_VIEWS: &str = "A widget stacks only views of its own kind, each once, every one given room.";

impl Placement {
    pub fn check(&self) -> Result<(), Refusal> {
        let cell = self.cell;
        if cell.w.is_zero() || cell.h == 0 || cell.right() > Share::WHOLE {
            return Err(Refusal::new(OFF_THE_GRID));
        }
        if !ZOOMS.contains(&self.zoom) {
            return Err(Refusal::new(ZOOM_RANGE));
        }
        if matches!(self.time, TimeMode::Range { from, to } if from > to) {
            return Err(Refusal::new(RANGE_ORDER));
        }
        let distinct: BTreeSet<&str> = self.stack.iter().map(|part| part.view.as_str()).collect();
        if !self.stack.is_empty() && (self.stack.len() < 2 || distinct.len() != self.stack.len() || self.stack.iter().any(|part| part.weight == 0) || self.stack[0].view != self.view.view) {
            return Err(Refusal::new(STACK_VIEWS));
        }
        Ok(())
    }
}

pub fn not_installed(kind: &str) -> String {
    format!("Widget type “{kind}” is not installed. Its saved settings are retained.")
}

pub(crate) fn unknown_preset(id: &PresetId) -> String {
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
            OptionKind::Text { .. } => OptionValue::Text(String::new()),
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
            (OptionKind::Text { max }, OptionValue::Text(text)) => text.chars().count() <= usize::from(*max),
            _ => false,
        }
    }
}

fn following(header: crate::country::Followed<'_>, player: Option<&str>) -> BoundCountry {
    match header {
        crate::country::Followed::Country { tag, .. } => BoundCountry::Following(tag.to_owned()),
        crate::country::Followed::Gone { tag, .. } => BoundCountry::Gone(tag.to_owned()),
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

    pub(crate) fn place_preset(&self, preset: &PresetEntry, id: PlacementId, cell: Option<Cell>) -> Option<Placement> {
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
        placement.preset = Some(preset.id.clone());
        if preset.recorded {
            placement.title = Some(preset.title.clone());
        }
        Some(placement)
    }

    pub(crate) fn preset_placement(&self, id: &PresetId, placement_id: PlacementId, cell: Option<Cell>) -> Option<Placement> {
        self.place_preset(self.preset(id)?, placement_id, cell)
    }

    pub fn default_cell(&self, view: &ViewRef) -> Option<Cell> {
        let size = self.view(view)?.size;
        Some(Cell { x: Share::ZERO, y: 0, w: whole_width(size.w), h: size.h.max(1) })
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
            preset: None,
            zoom: 100,
            countries: Countries::Follow,
            time: match entry.times.first() {
                Some(TimeKind::Campaign) => TimeMode::Campaign,
                _ => TimeMode::Follow,
            },
            reads: Reads::Shown,
            table: Box::default(),
            folded: Vec::new(),
            stack: Vec::new(),
        })
    }

    pub fn reset_target(&self, current: &Placement) -> Option<Placement> {
        let mut target = self.placement(&current.view, current.id, Some(current.cell))?;
        target.reads = current.reads;
        target.root.clone_from(&current.root);
        target.options.retain(|name, _| current.options.contains_key(name));
        let held_default = |(name, value): (&String, &OptionValue)| {
            self.views.iter().filter(|entry| entry.view.kind == current.view.kind).flat_map(|entry| &entry.options)
                .any(|option| option.name == *name && bound(option).is_none() && option.kind.default_value() == *value)
        };
        if current.aside.iter().all(held_default) {
            target.aside.clone_from(&current.aside);
        }
        Some(target)
    }

    pub fn defaults(&self, page: &PageId) -> Vec<Placement> {
        let Some(defaults) = self.pages.iter().find(|default| default.id == *page) else { return Vec::new() };
        compact(defaults.placements.iter().cloned().map(|placement| self.fitted(placement)).collect())
    }

    pub fn document(&self) -> PagesDocument {
        let pages: Vec<Page> = if self.pages.is_empty() {
            vec![blank(PageId("page-1".into()))]
        } else {
            self.pages.iter().map(|default| blank(default.id.clone()).with(self.defaults(&default.id))).collect()
        };
        PagesDocument { shown: pages[0].id.clone(), pages, defaults_version: DEFAULTS_VERSION }
    }

    pub(crate) fn update_defaults(&self, document: &mut PagesDocument) {
        let version = document.defaults_version;
        if version >= DEFAULTS_VERSION {
            return;
        }
        document.defaults_version = DEFAULTS_VERSION;
        for page in &mut document.pages {
            let Some(default) = self.pages.iter().find(|default| default.id == page.id) else { continue };
            let [layout] = page.layouts.as_slice() else { continue };
            if page.label.is_some() || layout.id != LayoutId(1) || layout.name.is_some() || !layout.alignment.is_calendar() {
                continue;
            }
            let placements = &layout.placements;
            let unchanged = match (version, page.id.0.as_str()) {
                (2..=23, id) => matches_saved_default(version, id, placements),
                (1, "overview" | "country-overview") => two_column_overview(default, placements),
                (0, "overview") => original_overview(self, placements),
                (0, "country-overview") => false,
                _ => placements.is_empty(),
            };
            if unchanged {
                page.layout_mut().placements = self.defaults(&page.id);
            }
        }
        if version == 0
            && let Some(at) = document.pages.iter().position(|page| page.id.0 == "overview")
            && let Some(country) = self.pages.iter().find(|page| page.id.0 == "country-overview")
            && !document.pages.iter().any(|page| page.id == country.id || self.page_label(page).eq_ignore_ascii_case(&country.label))
        {
            document.pages.insert(at + 1, blank(country.id.clone()).with(self.defaults(&country.id)));
        }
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
                entry.options.iter().zip(&values).find(|(by, _)| by.name == when.option).is_some_and(|(_, (_, value))| when.holds(value))
            });
            values.push((shown, if shown { stored() } else { option.kind.default_value() }));
        }
        entry.options.iter().zip(values).filter_map(|(option, (shown, _))| shown.then_some(option)).collect()
    }

    pub fn countries_option(entry: &ViewEntry) -> Option<&OptionEntry> {
        entry.options.iter().find(|option| option.kind == OptionKind::Countries)
    }

    pub(crate) fn single_choice(&self, placement: &Placement, change: &Change) -> bool {
        let Some(entry) = self.view(&placement.view) else { return false };
        match change {
            Change::Option(name, OptionValue::Country(Some(_))) => entry.options.iter().any(|option| option.name == *name && option.single_country),
            Change::Option(name, OptionValue::Row(Some(_))) => entry.options.iter().any(|option| option.name == *name && matches!(option.kind, OptionKind::Row { .. })),
            _ => false,
        }
    }


    pub fn resolve_country(&self, placement: &Placement, header: crate::country::Followed<'_>, player: Option<&str>) -> Option<ResolvedCountry> {
        let entry = self.view(&placement.view)?;
        let option = entry.options.iter().find(|option| option.name == COUNTRY_OPTION && option.kind == OptionKind::Country)?;
        if option.when.is_some() && !Self::shown(entry, &placement.options).contains(&option) {
            return None;
        }
        let bound = match placement.options.get(&option.name) {
            Some(OptionValue::Country(Some(tag))) => BoundCountry::Pinned(tag.clone()),
            Some(OptionValue::NoCountry) => BoundCountry::Every,
            _ => following(header, player),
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

    pub fn follows_header(&self, placement: &Placement) -> bool {
        if self.resolve_country(placement, crate::country::Followed::Player, None).is_some_and(|resolved| !matches!(resolved.bound, BoundCountry::Pinned(_))) {
            return true;
        }
        let Some(entry) = self.view(&placement.view) else { return false };
        if !entry.options.iter().any(|option| option.name == FOLLOW_OPTION && option.kind == OptionKind::Country) {
            return false;
        }
        let ranked = Self::countries_option(entry).is_none_or(|option| !matches!(placement.options.get(&option.name), Some(OptionValue::Countries(chosen)) if !chosen.is_empty()))
            && matches!(placement.countries.group(), None | Some(Group::Top(_)));
        let options = self.resolved(placement);
        ranked && !matches!(options.get(FOLLOW_OPTION), Some(OptionValue::Country(Some(_)) | OptionValue::NoCountry))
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

    pub fn least_rows(&self, view: &ViewRef) -> u16 {
        self.view(view).map_or(1, |entry| entry.least_rows.max(1))
    }

    fn fitted(&self, mut placement: Placement) -> Placement {
        let rows = self.least_rows(&placement.view);
        let cell = &mut placement.cell;
        cell.w = whole_width(cell.w);
        cell.h = cell.h.max(rows);
        cell.x = cell.x.min(Share::WHOLE.minus(cell.w));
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
                next.stack = Vec::new();
                return Ok(self.fitted(next));
            }
            Change::Option(name, value) => {
                let entry = self.view(&placement.view).ok_or_else(|| Refusal(not_installed(&placement.view.kind)))?;
                let option = entry.options.iter().find(|option| option.name == name).ok_or_else(|| Refusal::new(UNOFFERED))?;
                if !option.kind.holds(&value) {
                    return Err(Refusal::new(UNOFFERED));
                }
                if placement.view.kind == "template-comparison" && name == "templates"
                    && let OptionValue::Rows(keys) = &value
                    && keys.len() > widget_data::body::TEMPLATE_COMPARISON_LIMIT
                    && !matches!(placement.options.get(&name), Some(OptionValue::Rows(previous)) if previous.len() >= keys.len())
                {
                    return Err(Refusal::new("Remove a template before adding another. You can compare up to six."));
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
            Change::Title(title) => next.title = title.map(|title| title.trim().to_owned()).filter(|title| !title.is_empty() && *title != self.built_in_title(&next)),
            Change::Zoom(zoom) => next.zoom = zoom,
            Change::Reads(reads) => next.reads = reads,
            Change::Table(table) => {
                if !table.widths_fit() {
                    return Err(Refusal::new(crate::table::COLUMN_WIDTH));
                }
                next.table = Box::new(table);
            }
            Change::Folded(folded) => next.folded = folded,
            Change::Stack(stack) => {
                let Some(top) = stack.first() else {
                    next.stack = Vec::new();
                    return Ok(next);
                };
                for part in &stack {
                    self.view(&ViewRef { kind: placement.view.kind.clone(), view: part.view.clone() }).ok_or_else(|| Refusal::new(STACK_VIEWS))?;
                }
                if top.view != next.view.view {
                    next = self.one_change(&next, Change::View(ViewRef { kind: placement.view.kind.clone(), view: top.view.clone() }))?;
                }
                next.stack = if stack.len() > 1 { stack } else { Vec::new() };
            }
            Change::Settings(settings) => {
                let settings = *settings;
                if settings.view != next.view {
                    next = self.one_change(&next, Change::View(settings.view.clone()))?;
                }
                let followed: Vec<String> = self.view(&next.view).map(|entry| entry.options.iter().filter(|option| bound(option).is_some() && !settings.options.contains_key(&option.name)).map(|option| option.name.clone()).collect()).unwrap_or_default();
                let options = settings.options.into_iter().map(|(name, value)| Change::Option(name, value)).chain(followed.into_iter().map(Change::UseDefault));
                next.preset = settings.preset;
                let fields = [Change::Countries(settings.countries), Change::Time(settings.time), Change::Title(settings.title), Change::Zoom(settings.zoom), Change::Reads(settings.reads), Change::Table(*settings.table), Change::Folded(settings.folded), Change::Stack(settings.stack)];
                for change in options.chain(fields) {
                    let changed = self.one_change(&next, change)?;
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

fn original_overview(catalogue: &Catalogue, placements: &[Placement]) -> bool {
    let previous = [
        ("scoreboard", "default", 0, 0, 4, 10),
        ("game-score", "lines", 4, 0, 4, 10),
        ("world-tension", "tension", 8, 0, 4, 10),
        ("wars", "gantt", 0, 10, 8, 10),
        ("campaign-clock", "default", 8, 10, 4, 10),
        ("event-feed", "default", 0, 20, 8, 12),
        ("factions", "default", 8, 20, 4, 12),
        ("faction-strength", "lines", 0, 32, 4, 10),
        ("territory", "lines", 4, 32, 4, 10),
        ("factories", "lines", 8, 32, 4, 10),
        ("army-size", "lines", 0, 42, 4, 10),
        ("air-force-size", "lines", 4, 42, 4, 10),
        ("navy-size", "lines", 8, 42, 4, 10),
        ("casualties-between", "matrix", 0, 52, 8, 13),
        ("casualties", "butterfly", 8, 52, 4, 13),
        ("land-battles", "default", 0, 65, 4, 10),
        ("naval-battles", "default", 4, 65, 4, 10),
        ("peace-deals", "default", 8, 65, 4, 10),
        ("national-focus", "default", 0, 75, 6, 10),
        ("ruling-party", "default", 6, 75, 6, 10),
    ];
    placements.len() == previous.len() && placements.iter().zip(previous).enumerate().all(|(at, (saved, (kind, view, x, y, w, h)))| {
        let cell = Cell { x: Share::new(x, GRID_COLUMNS), y, w: Share::new(w, GRID_COLUMNS), h };
        if saved.view.kind != kind || saved.view.view != view {
            return false;
        }
        let Some(mut original) = catalogue.placement(&saved.view, PlacementId(at as u32 + 1), Some(cell)) else { return false };
        if kind == "navy-size" {
            original.options.insert("measure".into(), OptionValue::Choice("ships".into()));
        }
        if kind == "event-feed" {
            original.options.remove("oneCountry");
            original.options.remove("country");
        }
        if kind == "naval-battles" {
            original.options.remove("sort");
            original.options.remove("reversed");
        }
        *saved == original
    })
}

fn two_column_overview(default: &DefaultPage, placements: &[Placement]) -> bool {
    let previous: &[(&str, &str, u16, u16, u32)] = if default.id.0 == "overview" {
        &[
            ("scoreboard", "world-tension", 0, 11, 7),
            ("territory", "faction-strength", 11, 11, 6),
            ("factories", "army-size", 22, 10, 6),
            ("equipment-produced", "ships-produced", 32, 11, 6),
            ("trade-flows", "lend-lease-balance", 43, 11, 6),
            ("air-force-size", "navy-size", 54, 11, 6),
            ("casualties", "air-kills-losses", 65, 11, 6),
            ("casualties-between", "", 76, 14, 12),
        ]
    } else {
        &[
            ("factories", "construction-spending", 0, 11, 6),
            ("military-factory-spending", "dockyard-spending", 11, 11, 6),
            ("political-power-spending-breakdown", "equipment-losses", 22, 12, 6),
            ("equipment-stockpile", "", 34, 13, 12),
        ]
    };
    placements.len() == previous.len() * 2 - 1 && placements.iter().enumerate().all(|(i, saved)| {
        let (left, right, y, h, split) = previous[i / 2];
        let (kind, x, w) = if i % 2 == 0 { (left, 0, split) } else { (right, split, GRID_COLUMNS - split) };
        let cell = Cell { x: Share::new(x, GRID_COLUMNS), y, w: Share::new(w, GRID_COLUMNS), h };
        let previous_view = match kind {
            "military-factory-spending" => "ring",
            "equipment-stockpile" => "bars",
            _ => saved.view.view.as_str(),
        };
        default.placements.iter().find(|p| p.view.kind == kind && p.view.view == previous_view).is_some_and(|p| {
            let mut original = Placement { id: PlacementId(i as u32 + 1), cell, ..p.clone() };
            if kind == "trade-flows" {
                original.options.remove("top");
            }
            if original.view.view == "ring" {
                original.options.insert("showLegend".into(), OptionValue::Toggle(true));
            }
            if kind == "equipment-losses" {
                original.options.insert("count".into(), OptionValue::Choice("units".into()));
            }
            *saved == original
        })
    })
}

fn matches_saved_default(version: u32, id: &str, placements: &[Placement]) -> bool {
    use sha2::{Digest, Sha256};
    let expected = match (version, id) {
        (2, "overview") => "2d25de6e1397e1594d754f1ae1f48b963230a7ebf7758d2de25f0c7e758251cb",
        (2, "country-overview") => "711b4c9d61171946f67d3dd2d03c2ffb6d8e11e869ed65a6ea9f24ca34b0848f",
        (2, "politics") => "7d16b7f32f4d4c43f93f2836c15ef954cfa29a2003497c101eb96179e653faab",
        (2, "diplomacy") => "ac06cb2a3c39e7883768735c08cec3f1bdb75fcd7a116ab5d1e84608939e929f",
        (2, "economy") => "c225cbaba36b2660466099f36c004fae046547176a2b79b7fe48942d5cebbd0b",
        (2, "research") => "9c7292b960f728542a0e2c63b2a68dd3baeaf0904e6e60fb2dff2f45d6dc300e",
        (2, "army") => "606c09efed9593e04262d91d0aa7f20c5245914ae470e43252225e4f14e8c69f",
        (2, "air") => "9dd653f7189c32730db5b1134727b8cc52c84b2be3ef3a2ac474a1bb456f5844",
        (2, "navy") => "b066facf2f8ebb72baca1e77eb45d2159ab1cd867d69b0041039b2fd7c8c4ed8",
        (2, "occupation") => "3435a458d43261d9a0c1e687782526399396a48a527b444c6ff7e2288958e961",
        (2, "intelligence") => "7eaccf498f2eeb68aa9a8c211c20bc11c2e019574f6dbd012a77de7f95d50738",
        (3, "overview") => "c1e4ed0860a3c4bf60c4c0539052e20f684595f1874b65a3e6c091ee7fc3803d",
        (3, "country-overview") => "bdb1d5874ec9ba57f8556ed724df8844726bd0020fa9ae99fbae83dfa6b413fd",
        (3, "politics") => "3acf5c36b9d4def79972054fb5470c2e08020ad201f61ce24f41e6d0b1b56eca",
        (3, "diplomacy") => "b1d334bcc26f8b4be1edc6d5f6af8382ee2a6020ff65391c705c10ef72fbd997",
        (3, "economy") => "6225c85e95a204615dcf8dbd90d88a79f97b8fd65c4a22b0dff6c2a63678fc72",
        (3, "research") => "869805be4cd6d9f4cb942b97dcad0ae52b489d478b617063835d757beae2fdc0",
        (3, "army") => "762859f102b90aae2bf4dcdeee0f1330c684f9e43a1ae947b9ad0aabe5cf246a",
        (3, "air") => "6a3027b172825f9ce9eb740953d3e4de1f7fd41add9d01768c479cb715f1ace2",
        (3, "navy") => "5f9d9938033ca7d6abfad17d85f3ac41ae1d13eed042171eb28acf1eec5016e7",
        (3, "occupation") => "461c7794338ed5e575b4e1b8c9f7e8a30799bd92200d22a90980b32061f7aff0",
        (3, "intelligence") => "3baa848a52513f1da8561833998045a6692001c18e69f1f2a9c650e5a783cab0",
        (4, "country-overview") => "837e11d3eaa078daed212c16bc14cc9ac40bfab276388c612f52d9e2a80d580b",
        (5, "country-overview") => "3eb3104337e7dc628750544306a61575d421c43354259fa3b48278ba8d0f6f55",
        (6, "country-overview") => "ddead13d63856b316ca22e61352699038e29dbc59d866658091759aafbef46fd",
        (7, "country-overview") => "9747d06c4c66b63f025571c670296142b2b34587987897fa407c326c5125ea4f",
        (8, "country-overview") => "a2cd79983b3226e5fec7692096c61bdff8b43f728f26cbc231c066e223196386",
        (9, "country-overview") => "9a45d29a983e575f2b5e2f053019479706005f3434d8e34564cdfbb549f1777e",
        (10..=15, "country-overview") => "eab74c950fa1d13a4eff03241a001a9902ad8abc07313cb57562d82fc0ce25b9",
        (4..=10, "politics") => "e7c50fa6251c52ac9db656d8e193b2506ca142dc720ee1de596fcb9e40ed0ae8",
        (11 | 12, "politics") => "d52202133dc8f728be073b6fdd4e0cf64edf0de0e9a3be92f1e1bb32687f606a",
        (6..=13, "diplomacy") if placements.iter().any(|p| p.view.kind == "event-feed" && p.options.contains_key("oneCountry")) => "9d30379697f7031aaf809566bf51b02ff6e18c12bad17fa2c04bd15cb66e8528",
        (4..=13, "diplomacy") => "908925d2094c03f4cbb13cea200f0873207a6d64874784e616aeb3311399ede8",
        (4 | 5, "economy") => "400308e669e23a386b7ba09df05332c09c6e335bda388d802cebc8837c64bcac",
        (6..=14, "economy") => "da59ee204dfb71ab0b38e3797027d5563ea6f5598c76c6da7177c8b5ff9963fd",
        (4..=15, "research") => "73486e81b6d0375c9c95245c0344d670fe6beebb5f0bb5f77c3a02490efb82ed",
        (4 | 5, "army") => "7133b46b10b52ddf5b8204589bcea3b8ef27c3b24789167deae5fa6054d4b25d",
        (4 | 5, "air") => "a652b6ffc3fff57ff876b9adb99fe68edae4d50cf3c2bb2db4fdfb235d6210cb",
        (6..=19, "air") => "0c5053d2e796c98249079e9011ae967476abf90704adea52357fdf5e83f73844",
        (20, "air") => "d908d61e112d51a7d7b4a9fe367f3903f4e66508de2e4fdea87f88afcc0fe708",
        (4 | 5, "navy") if placements.iter().any(|p| p.view.kind == "naval-battles" && !p.options.contains_key("sort")) => "a92986b674f9b4e4dc637f4f6bc63bd6d6ddee0988bc9f296dec358ed5f7cc05",
        (4 | 5, "navy") => "792bf0ee1d80097176a92ff3166b09f89d10f3ee1d1afc1926d5e2afa43d2d7f",
        (6..=21, "navy") => "7984a60465b009def81aeb5854c52d04cabb4696903193434718efc7df3b62d3",
        (4 | 5, "occupation") => "d6feaf2b308dbb6bab824b2cefd73917e031893aa1f534628e3683950ac55240",
        (6 | 7, "army") => "2d3dc36c9b59fcd89b1e9e6da28e42c75ccdd9bc1b54933c425aeddfa411e6c4",
        (8..=11, "army") => "db16c2cc8d016dd9a24528a49cdad4ee189d3f864eb2b4b88f4f1e0cc62dd548",
        (12..=15, "army") => "8d42eeab2ed888e4bdac315ce02ac848bb20a625501781dce22d968d4ddb01f4",
        (16, "army") => "e2ad2d756562d6afa129d5a56d3c01d4100ab3a727e693edd648e490f977d44b",
        (17, "army") => "2b91b4c734fdb9e48966b680e931ac3a2d9d2cb1b0c7a6af7bf6a10002c99640",
        (18, "army") => "3409b8878a371e8d56f8784fde88911f02d3a43e700c764fa9e030a3fa6ff3b8",
        (6 | 7, "occupation") => "35db904c473b3c7f8fa3c861cdef168d0fc905377571920b07139635fa2b89af",
        (8..=22, "occupation") => "c08525b3ee4841eb1b805b1a734f411b5974f05474f507a44f365b090413a3bc",
        (23, "intelligence") if placements.iter().any(|p| p.view.kind == "occupied-states" && p.options.contains_key("oneCountry")) => "346635690a2d79d5db4f97b212a7201b42ad7f3e616ae7b70a32251ed2ff2fbe",
        (4..=23, "intelligence") => "8fb5e300d0beff042c07337adc9f8940898d60ad01c4524c2d1a57b01f50f29a",
        _ => return false,
    };
    let Ok(bytes) = serde_json::to_vec(placements) else { return false };
    let digest: String = Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect();
    digest == expected
}

fn blank(id: PageId) -> Page {
    Page { id, label: None, layouts: vec![Layout { id: LayoutId(1), name: None, placements: Vec::new(), alignment: crate::compare::Alignment::Calendar }], current: LayoutId(1) }
}

impl Layout {
    pub fn shown_name(&self) -> &str {
        self.name.as_deref().unwrap_or(DEFAULT_LAYOUT)
    }
}

fn root_name(placement: &Placement) -> Option<String> {
    let names: Vec<&str> = placement.root.iter().filter_map(|step| step.strip_prefix(widget_data::drill::LABEL)).collect();
    (!names.is_empty()).then(|| names.join(widget_data::frame::PATH_STEP))
}

impl Catalogue {
    pub(crate) fn built_in_label(&self, page: &PageId) -> &str {
        self.pages.iter().find(|default| default.id == *page).map_or(NEW_PAGE, |default| default.label.as_str())
    }

    pub fn page_label<'a>(&'a self, page: &'a Page) -> &'a str {
        page.label.as_deref().unwrap_or_else(|| self.built_in_label(&page.id))
    }

    pub(crate) fn own_label(&self, page: &PageId, label: &str) -> Option<String> {
        let label = label.trim();
        (!label.is_empty() && label != self.built_in_label(page)).then(|| label.to_owned())
    }

    fn preset_title(&self, placement: &Placement) -> Option<&str> {
        placement.preset.as_ref().and_then(|id| self.preset(id)).filter(|preset| !preset.recorded && preset.matches(placement)).map(|preset| preset.title.as_str())
    }

    pub fn built_in_title<'a>(&'a self, placement: &'a Placement) -> Cow<'a, str> {
        let base = self.preset_title(placement).or_else(|| self.view(&placement.view).map(|entry| entry.title.as_str())).unwrap_or(&placement.view.kind);
        match root_name(placement) {
            Some(name) => Cow::Owned(format!("{base}{}{name}", widget_data::frame::PATH_STEP)),
            None => Cow::Borrowed(base),
        }
    }

    pub fn named_title<'a>(&'a self, placement: &'a Placement) -> Option<Cow<'a, str>> {
        match placement.title.as_deref() {
            Some(title) => Some(Cow::Borrowed(title)),
            None => (root_name(placement).is_some() || self.preset_title(placement).is_some()).then(|| self.built_in_title(placement)),
        }
    }

    pub fn title<'a>(&'a self, placement: &'a Placement) -> Cow<'a, str> {
        placement.title.as_deref().map_or_else(|| self.built_in_title(placement), Cow::Borrowed)
    }

    pub(crate) fn own_names(&self, document: &mut PagesDocument) {
        for page in &mut document.pages {
            if page.label.as_deref().is_some_and(|label| self.own_label(&page.id, label).is_none()) {
                page.label = None;
            }
            for layout in &mut page.layouts {
                if layout.name.as_deref() == Some(DEFAULT_LAYOUT) {
                    layout.name = None;
                }
                for placement in &mut layout.placements {
                    let Some(title) = placement.title.clone() else { continue };
                    if placement.preset.is_none()
                        && let Some(preset) = self.presets.iter().find(|preset| preset.title == title && preset.matches(placement))
                    {
                        placement.preset = Some(preset.id.clone());
                    }
                    if title == self.built_in_title(placement) {
                        placement.title = None;
                    }
                }
            }
        }
    }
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

    pub(crate) fn page_mut(&mut self, id: &PageId) -> Option<&mut Page> {
        self.pages.iter_mut().find(|page| page.id == *id)
    }

    pub fn shown(&self) -> &Page {
        self.page(&self.shown).expect("a checked document shows one of its pages")
    }

    pub(crate) fn fresh_page(&self) -> PageId {
        let taken: BTreeSet<&str> = self.pages.iter().map(|page| page.id.0.as_str()).collect();
        (1..).map(|n| format!("page-{n}")).find(|id| !taken.contains(id.as_str())).map(PageId).expect("some page number is free")
    }

    pub(crate) fn add_page(&mut self) -> PageId {
        let id = self.fresh_page();
        self.pages.push(blank(id.clone()));
        id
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

    pub(crate) fn without_overrides(&self, placement: &Placement, key: Key) -> Placement {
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
    const VERSION: u32 = 3;
    const CONVERTS: &'static [u32] = &[1, 2];

    fn read(bytes: &[u8]) -> serde_json::Result<Stored<Self>> {
        serde_json::from_slice(bytes)
    }

    fn write(stored: &Stored<Self>, out: &mut dyn std::io::Write) -> serde_json::Result<()> {
        serde_json::to_writer_pretty(out, stored)
    }

    fn json(&self) -> serde_json::Result<serde_json::Value> {
        serde_json::to_value(self)
    }

    fn converted(mut document: serde_json::Value, from: u32) -> serde_json::Value {
        if from != 1 {
            return document;
        }
        let pages = document.get_mut("pages").and_then(serde_json::Value::as_array_mut).into_iter().flatten();
        let layouts = pages.filter_map(|page| page.get_mut("layouts").and_then(serde_json::Value::as_array_mut)).flatten();
        let placements = layouts.filter_map(|layout| layout.get_mut("placements").and_then(serde_json::Value::as_array_mut)).flatten();
        for cell in placements.filter_map(|placement| placement.get_mut("cell").and_then(serde_json::Value::as_object_mut)) {
            for key in ["x", "w"] {
                if let Some(twelfths) = cell.get(key).and_then(serde_json::Value::as_u64).and_then(|n| u32::try_from(n).ok()) {
                    cell.insert(key.to_owned(), serde_json::Value::String(Share::new(twelfths, GRID_COLUMNS).to_string()));
                }
            }
        }
        document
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
                if !layouts.insert(layout.id) || !names.insert(layout.shown_name().to_lowercase()) {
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

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GridMetrics {
    pub row: f32,
    pub gap: f32,
    pub least: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub const ROWS: u16 = u16::MAX / 2;

fn whole_width(w: Share) -> Share {
    if w.is_zero() { Share::WHOLE } else { w.min(Share::WHOLE) }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub width: f32,
    pub metrics: GridMetrics,
}

impl Room {
    pub fn new(width: f32, metrics: GridMetrics) -> Room {
        Room { width: if width.is_finite() { width.max(0.0) } else { 0.0 }, metrics }
    }

    fn span(self) -> f32 {
        self.width + self.metrics.gap
    }

    fn edge(self, at: Share) -> f32 {
        at.of(self.span())
    }

    pub fn points(self, w: Share) -> f32 {
        self.edge(w) - self.metrics.gap
    }

    pub fn holds(self, w: Share) -> bool {
        self.points(w) + 0.5 >= self.metrics.least
    }

    pub fn across(self) -> u32 {
        let fit = self.span() / (self.metrics.least.max(1.0) + self.metrics.gap);
        if fit.is_finite() && fit >= 1.0 { fit.min(self.span().max(1.0)) as u32 } else { 1 }
    }

    pub fn rect(self, cell: Cell) -> Rect {
        let GridMetrics { row, gap, .. } = self.metrics;
        let x = self.edge(cell.x);
        Rect {
            x: x.round(),
            y: ((row + gap) * f32::from(cell.y)).round(),
            w: (self.edge(cell.right()) - x - gap).round(),
            h: (row * f32::from(cell.h) + gap * f32::from(cell.h.saturating_sub(1))).round(),
        }
    }

    pub fn share_at(self, x: f32) -> f32 {
        let share = x / self.span();
        if share.is_finite() { share } else { 0.0 }
    }

    pub fn row_at(self, y: f32) -> u16 {
        let down = self.metrics.row + self.metrics.gap;
        if !(y > 0.0) || !(down > 0.0) || !down.is_finite() {
            return 0;
        }
        let origin = |index: u16| (down * f32::from(index)).round();
        let last = ROWS - 1;
        let mut index = (y / down).min(f32::from(last)) as u16;
        while index < last && origin(index + 1) <= y {
            index += 1;
        }
        while index > 0 && origin(index) > y {
            index -= 1;
        }
        index
    }

    pub fn rows_in(self, h: f32) -> u16 {
        let down = self.metrics.row + self.metrics.gap;
        let rows = ((h + self.metrics.gap) / down).round();
        if !(rows >= 1.0) { 1 } else if rows >= f32::from(ROWS) { ROWS } else { rows as u16 }
    }

    pub fn stops(self, others: &[Cell]) -> Vec<Share> {
        let across = self.across();
        let columns = match across {
            1 => 1,
            2 => GRID_COLUMNS / 2,
            across => GRID_COLUMNS.max(across),
        };
        let divisions = [columns, across].into_iter().flat_map(|n| (0..=n).map(move |k| Share::new(k, n)));
        let mut all: Vec<Share> = divisions.chain(others.iter().flat_map(|cell| [cell.x, cell.right()])).filter(|at| *at <= Share::WHOLE).collect();
        all.sort();
        all.dedup();
        let mut kept: Vec<Share> = Vec::with_capacity(all.len());
        for at in all {
            match kept.last_mut() {
                Some(last) if self.edge(at) - self.edge(*last) < self.metrics.gap => {
                    if at.denominator() < last.denominator() {
                        *last = at;
                    }
                }
                _ => kept.push(at),
            }
        }
        kept
    }

    pub fn landing(self, others: &[Cell], w: Share, at: f32) -> Share {
        let last = Share::WHOLE.minus(w);
        let stops = self.stops(others).into_iter().filter(|x| *x <= last).chain([last]);
        nearest(stops, at).unwrap_or(Share::ZERO)
    }

    pub fn reach(self, others: &[Cell], x: Share, at: f32) -> Share {
        let widths = self.stops(others).into_iter().filter(|right| *right > x).map(|right| right.minus(x)).filter(|w| self.holds(*w));
        nearest(widths.map(|w| (w, x.plus(w))), at).map_or_else(|| Share::WHOLE.minus(x), |(w, _)| w)
    }

    pub fn least(self) -> Share {
        Share::new(1, self.across())
    }
}

trait Near {
    fn at(&self) -> Share;
}

impl Near for Share {
    fn at(&self) -> Share {
        *self
    }
}

impl Near for (Share, Share) {
    fn at(&self) -> Share {
        self.1
    }
}

fn nearest<T: Near>(candidates: impl Iterator<Item = T>, at: f32) -> Option<T> {
    let at = if at.is_finite() { at } else { 0.0 };
    candidates.min_by(|a, b| (a.at().to_f32() - at).abs().total_cmp(&(b.at().to_f32() - at).abs()))
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Arranged {
    pub id: PlacementId,
    pub cell: Cell,
    pub rect: Rect,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Arrangement {
    pub derived: bool,
    pub widgets: Vec<Arranged>,
    pub height: f32,
}

pub fn arranged(placements: &[Placement], width: u32, metrics: GridMetrics, least: impl Fn(&Placement) -> u16) -> Arrangement {
    let page = Room::new(width as f32, metrics);
    let fitted = fitted(placements, page, least);
    let derived = matches!(fitted, Cow::Owned(_));
    laid(fitted.iter().map(|placement| (placement.id, placement.cell)).collect(), derived, page)
}

pub fn fitted(placements: &[Placement], page: Room, least: impl Fn(&Placement) -> u16) -> Cow<'_, [Placement]> {
    let tall = |placement: &Placement| placement.cell.h.max(least(placement));
    if placements.iter().all(|placement| placement.cell.w == Share::WHOLE || page.holds(placement.cell.w)) {
        if placements.iter().all(|placement| placement.cell.h >= tall(placement)) {
            return Cow::Borrowed(placements);
        }
        let lifted = placements.iter().map(|placement| Placement { cell: Cell { h: tall(placement), ..placement.cell }, ..placement.clone() }).collect();
        return Cow::Owned(pushed(lifted));
    }
    let across = page.across();
    let mut order: Vec<&Placement> = placements.iter().collect();
    order.sort_by_key(|placement| (placement.cell.y, placement.cell.x, placement.id));
    let (mut x, mut top, mut floor) = (0u32, 0u16, 0u16);
    let wrapped: Vec<Placement> = order
        .into_iter()
        .map(|placement| {
            let units = placement.cell.w.ceil_times(across).clamp(1, across);
            if x + units > across {
                (x, top) = (0, floor);
            }
            let h = tall(placement);
            let cell = Cell { x: Share::new(x, across), y: placed_at(top, h), w: Share::new(units, across), h };
            floor = floor.max(bottom(cell));
            x += units;
            Placement { cell, ..placement.clone() }
        })
        .collect();
    Cow::Owned(compact(wrapped))
}

fn laid(cells: Vec<(PlacementId, Cell)>, derived: bool, page: Room) -> Arrangement {
    let rows = cells.iter().map(|(_, cell)| bottom(*cell)).max().unwrap_or(0);
    let height = if rows == 0 { 0.0 } else { page.rect(Cell { x: Share::ZERO, y: 0, w: Share::WHOLE, h: rows }).h };
    let widgets = cells.into_iter().map(|(id, cell)| Arranged { id, cell, rect: page.rect(cell) }).collect();
    Arrangement { derived, widgets, height }
}

pub fn fresh_placement(placements: &[Placement]) -> PlacementId {
    PlacementId(placements.iter().map(|placement| placement.id.0).max().unwrap_or(0) + 1)
}

fn overlaps(a: Cell, b: Cell) -> bool {
    columns_meet(a, b) && a.y < bottom(b) && b.y < bottom(a)
}

fn columns_meet(a: Cell, b: Cell) -> bool {
    a.x < b.right() && b.x < a.right()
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

fn pushed(mut placements: Vec<Placement>) -> Vec<Placement> {
    placements.sort_by_key(|placement| (placement.cell.y, placement.cell.x, placement.id));
    let mut placed: Vec<Placement> = Vec::with_capacity(placements.len());
    for mut placement in placements {
        while let Some(below) = placed.iter().filter(|above| overlaps(above.cell, placement.cell)).map(|above| bottom(above.cell)).max() {
            let next = placed_at(below, placement.cell.h);
            if next == placement.cell.y {
                break;
            }
            placement.cell.y = next;
        }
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

pub fn first_free(placements: &[Placement], w: Share, h: u16) -> Cell {
    let (w, h) = (whole_width(w), h.max(1));
    let last = Share::WHOLE.minus(w);
    let mut rows: Vec<u16> = placements.iter().map(|placed| bottom(placed.cell)).collect();
    rows.push(0);
    rows.sort_unstable();
    rows.dedup();
    let mut lefts: Vec<Share> = placements.iter().map(|placed| placed.cell.right()).chain([Share::ZERO]).filter(|x| *x <= last).collect();
    lefts.sort();
    lefts.dedup();
    let free = |cell: Cell| placements.iter().all(|placed| !overlaps(placed.cell, cell));
    rows.iter()
        .filter(|&&y| y.checked_add(h).is_some())
        .find_map(|&y| lefts.iter().map(|&x| Cell { x, y, w, h }).find(|&cell| free(cell)))
        .unwrap_or(Cell { x: Share::ZERO, y: placed_at(rows.last().copied().unwrap_or(0), h), w, h })
}

pub fn add(mut placements: Vec<Placement>, mut placement: Placement) -> Vec<Placement> {
    placement.cell = first_free(&placements, placement.cell.w, placement.cell.h);
    placements.push(placement);
    placements
}

pub fn beside(placements: &[Placement], source: Cell, w: Share, h: u16) -> Cell {
    let (w, h) = (whole_width(w), h.max(1));
    let free = |cell: Cell| cell.right() <= Share::WHOLE && placements.iter().all(|placed| !overlaps(placed.cell, cell));
    let right = Cell { x: source.right(), y: source.y, w, h };
    let below = Cell { x: source.x.min(Share::WHOLE.minus(w)), y: bottom(source), w, h };
    [right, below].into_iter().find(|&cell| free(cell)).unwrap_or_else(|| first_free(placements, w, h))
}

pub(crate) fn add_beside(mut placements: Vec<Placement>, mut placement: Placement, source: Cell) -> Vec<Placement> {
    placement.cell = beside(&placements, source, placement.cell.w, placement.cell.h);
    placements.push(placement);
    placements
}

pub(crate) fn arrange(draft: &[Placement], visible: &[Placement], id: PlacementId, cell: Cell, least: impl Fn(&Placement) -> u16) -> Option<Vec<Placement>> {
    let placed = visible.iter().find(|p| p.id == id)?;
    let from = placed.cell;
    let w = whole_width(cell.w);
    let to = Cell { x: cell.x.min(Share::WHOLE.minus(w)), y: cell.y, w, h: cell.h.max(least(placed).max(1)) };
    if to == from {
        return None;
    }
    let at = draft.iter().position(|p| p.id == id)?;
    if from.w == to.w && from.h == to.h
        && let Some(other) = visible.iter().find(|p| p.cell == to)
        && let Some(dest) = draft.iter().position(|p| p.id == other.id)
        && draft[dest].cell.h >= least(placed) && draft[at].cell.h >= least(other)
    {
        let mut next = draft.to_vec();
        next[at].cell = draft[dest].cell;
        next[dest].cell = draft[at].cell;
        return Some(next);
    }
    if (from.x, from.y, from.w) == (to.x, to.y, to.w) {
        let mut next = draft.to_vec();
        next[at].cell.h = to.h;
        return Some(settle(next, id));
    }
    let mut next = visible.to_vec();
    next.iter_mut().find(|p| p.id == id)?.cell = to;
    let next = settle(next, id);
    let moved = next.iter().any(|p| !visible.iter().any(|old| old.id == p.id && old.cell == p.cell));
    moved.then_some(next)
}

pub fn remove(placements: Vec<Placement>, id: PlacementId) -> Option<Vec<Placement>> {
    let before = placements.len();
    let kept: Vec<_> = placements.into_iter().filter(|placement| placement.id != id).collect();
    (kept.len() < before).then(|| compact(kept))
}
