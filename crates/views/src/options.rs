use std::fmt;
use std::sync::Arc;

use dataset::{Descriptor, State};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionKind {
    Measure { choices: &'static [(&'static str, &'static str)], default: &'static str },
    Choice { choices: &'static [(&'static str, &'static str)], default: &'static str },
    Toggle { default: bool },
    Count { min: u32, max: u32, default: Option<u32> },
    Number { min: i64, max: i64 },
    Country,
    Countries,
    Row(&'static Choices),
    Rows(&'static Choices),
    Keys,
    Text { max: u16 },
    Shown { when: When, kind: Plain },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plain {
    Choice { choices: &'static [(&'static str, &'static str)], default: &'static str },
    Toggle { default: bool },
    Count { min: u32, max: u32, default: Option<u32> },
    Number { min: i64, max: i64 },
    Country,
    Countries,
    Row(&'static Choices),
    Rows(&'static Choices),
    Keys,
    Text { max: u16 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct When {
    pub option: &'static str,
    pub is: Is,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Is {
    Equal(&'static str),
    OneOf(&'static [&'static str]),
    On,
    Off,
}

impl When {
    pub const fn equal(option: &'static str, value: &'static str) -> When {
        When { option, is: Is::Equal(value) }
    }

    pub const fn one_of(option: &'static str, values: &'static [&'static str]) -> When {
        When { option, is: Is::OneOf(values) }
    }

    pub const fn on(option: &'static str) -> When {
        When { option, is: Is::On }
    }

    pub const fn off(option: &'static str) -> When {
        When { option, is: Is::Off }
    }

    pub fn holds(&self, value: &OptionValue) -> bool {
        match (self.is, value) {
            (Is::Equal(wanted), OptionValue::Choice(chosen)) => **chosen == *wanted,
            (Is::OneOf(wanted), OptionValue::Choice(chosen)) => wanted.iter().any(|w| **chosen == **w),
            (Is::On, OptionValue::Toggle(on)) => *on,
            (Is::Off, OptionValue::Toggle(on)) => !*on,
            _ => false,
        }
    }

    fn refused(&self, by: Option<&OptionSpec>) -> Option<&'static str> {
        let Some(by) = by else { return Some("it is shown by an option the view does not declare before it") };
        match (by.kind.plain(), self.is) {
            (OptionKind::Choice { choices, .. }, Is::Equal(value)) => (!choices.iter().any(|(c, _)| *c == value)).then_some("it is shown by a value its option does not offer"),
            (OptionKind::Choice { choices, .. }, Is::OneOf(values)) => (values.is_empty() || values.iter().any(|v| !choices.iter().any(|(c, _)| c == v))).then_some("it is shown by a value its option does not offer"),
            (OptionKind::Toggle { .. }, Is::On | Is::Off) => None,
            (OptionKind::Choice { .. }, Is::On | Is::Off) | (OptionKind::Toggle { .. }, Is::Equal(_) | Is::OneOf(_)) => Some("it is shown by a value of another kind than its option holds"),
            _ => Some("it is shown by an option that is neither a choice nor a switch"),
        }
    }
}

impl Plain {
    pub const fn kind(self) -> OptionKind {
        match self {
            Plain::Choice { choices, default } => OptionKind::Choice { choices, default },
            Plain::Toggle { default } => OptionKind::Toggle { default },
            Plain::Count { min, max, default } => OptionKind::Count { min, max, default },
            Plain::Number { min, max } => OptionKind::Number { min, max },
            Plain::Country => OptionKind::Country,
            Plain::Countries => OptionKind::Countries,
            Plain::Row(choices) => OptionKind::Row(choices),
            Plain::Rows(choices) => OptionKind::Rows(choices),
            Plain::Keys => OptionKind::Keys,
            Plain::Text { max } => OptionKind::Text { max },
        }
    }
}

pub type Follow = fn(&str, &State) -> Result<Followed<String>, String>;

pub type Lead = fn(&str, &State, &crate::Beside<'_>) -> Result<Followed<Vec<String>>, String>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Followed<T> {
    Row(T),
    Absent(widget_data::body::Why),
}

#[derive(Clone, Copy, Debug)]
pub enum Unset {
    Follow(Follow),
    Lead(Lead),
    Choose,
    Every,
    Scoped(Scoped),
}

pub type FollowIn = fn(&CountryScope<'_>, &State) -> Result<Followed<String>, String>;

#[derive(Clone, Copy, Debug)]
pub struct Scoped {
    pub country: &'static str,
    pub follow: Option<FollowIn>,
    pub automatic: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CountryScope<'a> {
    One(&'a str),
    Every,
    Among(&'a [Arc<str>]),
}

impl CountryScope<'_> {
    pub fn holds(&self, tag: &str) -> bool {
        let same = |one: &str| one == tag || tag.split_once('#').is_some_and(|(base, _)| one == base);
        match self {
            CountryScope::One(one) => same(one),
            CountryScope::Every => true,
            CountryScope::Among(among) => among.iter().any(|one| same(one)),
        }
    }
}

impl Unset {
    pub fn follows(&self) -> bool {
        matches!(self, Unset::Follow(_) | Unset::Lead(_) | Unset::Scoped(Scoped { follow: Some(_), .. }))
    }
}

#[derive(Debug)]
pub struct Choices {
    pub dataset: &'static Descriptor,
    pub key: &'static str,
    pub label: &'static str,
    pub art: Option<&'static str>,
    pub group: Option<&'static str>,
    pub choose: &'static str,
    pub find: &'static str,
    pub every: Option<(&'static str, &'static str)>,
    pub unset: Unset,
}

impl PartialEq for Choices {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Eq for Choices {}

impl OptionKind {
    pub const fn decimals(default: u32) -> Self {
        Self::Count { min: 0, max: widget_data::format::MAX_DISPLAY_DECIMALS as u32, default: Some(default) }
    }

    pub fn choices(&self) -> Option<&'static Choices> {
        match self.plain() {
            OptionKind::Row(choices) | OptionKind::Rows(choices) => Some(choices),
            OptionKind::Measure { .. } | OptionKind::Choice { .. } | OptionKind::Toggle { .. } | OptionKind::Count { .. } | OptionKind::Number { .. } | OptionKind::Country | OptionKind::Countries | OptionKind::Keys | OptionKind::Text { .. } | OptionKind::Shown { .. } => None,
        }
    }

    pub const fn shown_when(self, when: When) -> OptionKind {
        let kind = match self {
            OptionKind::Measure { choices, default } | OptionKind::Choice { choices, default } => Plain::Choice { choices, default },
            OptionKind::Toggle { default } => Plain::Toggle { default },
            OptionKind::Count { min, max, default } => Plain::Count { min, max, default },
            OptionKind::Number { min, max } => Plain::Number { min, max },
            OptionKind::Country => Plain::Country,
            OptionKind::Countries => Plain::Countries,
            OptionKind::Row(choices) => Plain::Row(choices),
            OptionKind::Rows(choices) => Plain::Rows(choices),
            OptionKind::Keys => Plain::Keys,
            OptionKind::Text { max } => Plain::Text { max },
            OptionKind::Shown { .. } => panic!("an option is shown by one rule"),
        };
        OptionKind::Shown { when, kind }
    }

    pub const fn plain(self) -> OptionKind {
        match self {
            OptionKind::Measure { choices, default } => OptionKind::Choice { choices, default },
            OptionKind::Shown { kind, .. } => kind.kind(),
            plain => plain,
        }
    }

    pub const fn when(self) -> Option<When> {
        match self {
            OptionKind::Shown { when, .. } => Some(when),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptionSpec {
    pub name: &'static str,
    pub label: &'static str,
    pub kind: OptionKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum OptionValue {
    Choice(Arc<str>),
    Toggle(bool),
    Count(Option<u32>),
    Number(Option<i64>),
    Country(Option<Arc<str>>),
    Countries(Vec<Arc<str>>),
    Row(Option<Arc<str>>),
    Rows(Vec<Arc<str>>),
    Text(Arc<str>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OptionError {
    Unknown(String),
    Invalid { option: &'static str, why: &'static str },
}

impl fmt::Display for OptionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OptionError::Unknown(name) => write!(f, "the view has no option {name:?}"),
            OptionError::Invalid { option, why } => write!(f, "option {option}: {why}"),
        }
    }
}

impl std::error::Error for OptionError {}

impl OptionSpec {
    pub fn default_value(&self) -> OptionValue {
        match self.kind.plain() {
            OptionKind::Choice { default, .. } => OptionValue::Choice(Arc::from(default)),
            OptionKind::Toggle { default } => OptionValue::Toggle(default),
            OptionKind::Count { default, .. } => OptionValue::Count(default),
            OptionKind::Number { .. } => OptionValue::Number(None),
            OptionKind::Country => OptionValue::Country(None),
            OptionKind::Countries => OptionValue::Countries(Vec::new()),
            OptionKind::Row(_) => OptionValue::Row(None),
            OptionKind::Rows(_) | OptionKind::Keys => OptionValue::Rows(Vec::new()),
            OptionKind::Text { .. } => OptionValue::Text(Arc::from("")),
            OptionKind::Measure { .. } | OptionKind::Shown { .. } => unreachable!("a plain kind has no presentation metadata"),
        }
    }

    pub(crate) fn check(&self, value: OptionValue) -> Result<OptionValue, OptionError> {
        let invalid = |why| OptionError::Invalid { option: self.name, why };
        match (self.kind.plain(), value) {
            (OptionKind::Choice { choices, .. }, OptionValue::Choice(v)) if choices.iter().any(|(c, _)| **c == *v) => Ok(OptionValue::Choice(v)),
            (OptionKind::Choice { .. }, OptionValue::Choice(_)) => Err(invalid("not one of its choices")),
            (OptionKind::Toggle { .. }, v @ OptionValue::Toggle(_)) => Ok(v),
            (OptionKind::Count { min, max, .. }, OptionValue::Count(Some(n))) if n < min || n > max => Err(invalid("outside its range")),
            (OptionKind::Count { .. }, v @ OptionValue::Count(_)) => Ok(v),
            (OptionKind::Number { min, max }, OptionValue::Number(Some(n))) if n < min || n > max => Err(invalid("outside its range")),
            (OptionKind::Number { .. }, v @ OptionValue::Number(_)) => Ok(v),
            (OptionKind::Country, OptionValue::Country(Some(tag))) if tag.trim().is_empty() => Err(invalid("a country needs a tag")),
            (OptionKind::Country, v @ OptionValue::Country(_)) => Ok(v),
            (OptionKind::Countries, OptionValue::Countries(tags)) if tags.iter().any(|t| t.trim().is_empty()) => Err(invalid("a country needs a tag")),
            (OptionKind::Countries, v @ OptionValue::Countries(_)) => Ok(v),
            (OptionKind::Row(_), OptionValue::Row(Some(key))) if key.trim().is_empty() => Err(invalid("a choice needs its row's key")),
            (OptionKind::Row(_), v @ OptionValue::Row(_)) => Ok(v),
            (OptionKind::Rows(_), OptionValue::Rows(keys)) if keys.iter().any(|k| k.trim().is_empty()) => Err(invalid("a choice needs its row's key")),
            (OptionKind::Rows(_), v @ OptionValue::Rows(_)) => Ok(v),
            (OptionKind::Keys, OptionValue::Rows(keys)) if keys.iter().any(|k| k.trim().is_empty()) => Err(invalid("an entry needs its key")),
            (OptionKind::Keys, v @ OptionValue::Rows(_)) => Ok(v),
            (OptionKind::Text { max }, OptionValue::Text(text)) if text.chars().count() > usize::from(max) => Err(invalid("longer than it may be")),
            (OptionKind::Text { .. }, v @ OptionValue::Text(_)) => Ok(v),
            _ => Err(invalid("a value of another kind")),
        }
    }
}

pub fn shown(schema: &[OptionSpec], values: &[(&'static str, OptionValue)]) -> Vec<bool> {
    let mut shown = vec![true; schema.len()];
    for (at, spec) in schema.iter().enumerate() {
        let Some(when) = spec.kind.when() else { continue };
        shown[at] = schema[..at].iter().position(|by| by.name == when.option).is_some_and(|by| match shown[by] {
            true => values.get(by).is_some_and(|(_, value)| when.holds(value)),
            false => when.holds(&schema[by].default_value()),
        });
    }
    shown
}

pub(crate) fn refused(schema: &[OptionSpec]) -> Option<(&'static str, &'static str)> {
    schema.iter().enumerate().find_map(|(at, spec)| {
        let when = spec.kind.when()?;
        when.refused(schema[..at].iter().find(|by| by.name == when.option)).map(|why| (spec.name, why))
    })
}

pub type Held = std::collections::BTreeMap<Arc<str>, Vec<u64>>;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Options(Vec<(&'static str, OptionValue)>, Option<Arc<Held>>, Option<Arc<Drilled>>, Option<Arc<widget_data::drill::Kept>>, Look);

pub use widget_data::series::CountryColours;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Look {
    pub emphasis: bool,
    pub cues: bool,
    pub names: bool,
    pub following_header: bool,
    pub country_colours: Option<CountryColours>,
    pub room: Option<u32>,
}

impl Default for Look {
    fn default() -> Self {
        Look { emphasis: true, cues: true, names: true, following_header: false, country_colours: None, room: None }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Drilled {
    pub path: Vec<Arc<str>>,
    pub root: usize,
    pub label: Option<Arc<str>>,
}

impl Drilled {
    pub fn below(&self) -> &[Arc<str>] {
        self.path.get(self.root..).unwrap_or_default()
    }
}

impl Options {
    pub fn of(schema: &'static [OptionSpec], given: impl IntoIterator<Item = (String, OptionValue)>) -> Result<Options, OptionError> {
        let mut values: Vec<(&'static str, OptionValue)> = schema.iter().map(|s| (s.name, s.default_value())).collect();
        for (name, value) in given {
            let at = schema.iter().position(|s| s.name == name).ok_or_else(|| OptionError::Unknown(name.clone()))?;
            values[at].1 = schema[at].check(value)?;
        }
        if schema.iter().any(|spec| spec.kind.when().is_some()) {
            let shown = shown(schema, &values);
            for ((spec, shown), (_, value)) in schema.iter().zip(shown).zip(&mut values) {
                if !shown {
                    *value = spec.default_value();
                }
            }
        }
        Ok(Options(values, None, None, None, Look::default()))
    }

    pub fn defaults(schema: &'static [OptionSpec]) -> Options {
        Options(schema.iter().map(|s| (s.name, s.default_value())).collect(), None, None, None, Look::default())
    }

    pub fn looking(&self, look: Look) -> Options {
        Options(self.0.clone(), self.1.clone(), self.2.clone(), self.3.clone(), look)
    }

    pub fn following_header(mut self) -> Self {
        self.4.following_header = true;
        self
    }

    pub fn with_country_colours(mut self, colours: Option<CountryColours>) -> Self {
        self.4.country_colours = colours;
        self
    }

    pub fn country_colours(&self) -> Option<&CountryColours> {
        self.4.country_colours.as_ref()
    }

    pub fn with_room(mut self, rows: Option<u32>) -> Self {
        self.4.room = rows;
        self
    }

    pub fn room(&self) -> Option<u32> {
        self.4.room
    }

    pub fn emphasis(&self) -> bool {
        self.4.emphasis
    }

    pub fn cues(&self) -> bool {
        self.4.cues
    }

    pub fn names(&self) -> bool {
        self.4.names
    }

    pub fn get(&self, name: &str) -> Option<&OptionValue> {
        self.0.iter().find(|(n, _)| *n == name).map(|(_, v)| v)
    }

    pub(crate) fn shown(&self, schema: &[OptionSpec]) -> Vec<bool> {
        shown(schema, &self.0)
    }

    pub fn value(&self, name: &str) -> Option<OptionValue> {
        let looks = [(crate::common::HIGHLIGHT.name, self.4.emphasis), (crate::common::RANK_CHANGES.name, self.4.cues), (crate::common::NAMES.name, self.4.names)];
        looks.into_iter().find(|(look, _)| *look == name).map(|(_, on)| OptionValue::Toggle(on)).or_else(|| self.get(name).cloned())
    }

    pub(crate) fn differs(&self, other: &Options, name: &str) -> bool {
        self.value(name) != other.value(name) || name == crate::common::COUNTRY.name && self.4.following_header != other.4.following_header
    }

    pub fn choice(&self, name: &str) -> &str {
        match self.get(name) {
            Some(OptionValue::Choice(v)) => v,
            _ => "",
        }
    }

    pub fn toggle(&self, name: &str) -> bool {
        matches!(self.get(name), Some(OptionValue::Toggle(true)))
    }

    pub fn toggle_or(&self, name: &str, absent: bool) -> bool {
        match self.get(name) {
            Some(OptionValue::Toggle(on)) => *on,
            _ => absent,
        }
    }

    pub fn count(&self, name: &str) -> Option<u32> {
        match self.get(name) {
            Some(OptionValue::Count(n)) => *n,
            _ => None,
        }
    }

    pub fn number(&self, name: &str) -> Option<i64> {
        match self.get(name) {
            Some(OptionValue::Number(n)) => *n,
            _ => None,
        }
    }

    pub fn country(&self, name: &str) -> Option<&str> {
        match self.get(name) {
            Some(OptionValue::Country(Some(tag))) => Some(tag),
            _ => None,
        }
    }

    pub fn countries(&self, name: &str) -> &[Arc<str>] {
        match self.get(name) {
            Some(OptionValue::Countries(tags)) => tags,
            _ => &[],
        }
    }

    pub fn started(&self, name: &str, key: &str) -> Options {
        let mut started = self.clone();
        if let Some((_, value)) = started.0.iter_mut().find(|(held, value)| *held == name && matches!(value, OptionValue::Row(None))) {
            *value = OptionValue::Row(Some(Arc::from(key)));
        }
        started
    }

    pub fn back_pick(&self) -> Option<widget_data::body::Pick> {
        self.row("war").map(|_| widget_data::body::Pick::every("war", "Wars"))
    }

    pub fn row(&self, name: &str) -> Option<&str> {
        match self.get(name) {
            Some(OptionValue::Row(Some(key))) => Some(key),
            _ => None,
        }
    }

    pub fn same_but(&self, other: &Options, name: &str) -> bool {
        self.1 == other.1 && self.2 == other.2 && self.3 == other.3 && self.4 == other.4 && self.0.len() == other.0.len() && self.0.iter().zip(&other.0).all(|(a, b)| a.0 == b.0 && (a.0 == name || a.1 == b.1))
    }

    pub fn text(&self, name: &str) -> &str {
        match self.get(name) {
            Some(OptionValue::Text(text)) => text,
            _ => "",
        }
    }

    pub fn rows(&self, name: &str) -> &[Arc<str>] {
        match self.get(name) {
            Some(OptionValue::Rows(keys)) => keys,
            _ => &[],
        }
    }

    pub(crate) fn plain_tags(&self) -> impl Iterator<Item = &Arc<str>> {
        self.0.iter().flat_map(|(_, value)| match value {
            OptionValue::Country(tag) => tag.as_slice(),
            OptionValue::Countries(tags) => tags.as_slice(),
            _ => &[],
        }).filter(|tag| !tag.contains('#'))
    }

    pub(crate) fn filter_options(&self) -> impl Iterator<Item = (&'static str, &OptionValue)> {
        self.0.iter().filter(|(name, _)| !self.4.following_header || *name != crate::common::COUNTRY.name).map(|(name, value)| (*name, value))
    }

    pub(crate) fn cleared(&self, name: &str) -> Options {
        let mut out = self.clone();
        for (at, value) in &mut out.0 {
            if *at == name {
                *value = match value {
                    OptionValue::Countries(_) => OptionValue::Countries(Vec::new()),
                    _ => OptionValue::Country(None),
                };
            }
        }
        out
    }

    pub fn unranked(&self) -> Options {
        let mut out = self.clone();
        for (name, value) in &mut out.0 {
            if *name == crate::common::TOP.name {
                *value = OptionValue::Count(None);
            }
        }
        out
    }

    pub(crate) fn holding(&self, held: Arc<Held>) -> Options {
        Options(self.0.clone(), Some(held), self.2.clone(), self.3.clone(), self.4.clone())
    }

    pub fn drilled(&self, drilled: Option<Drilled>) -> Options {
        Options(self.0.clone(), self.1.clone(), drilled.filter(|d| !d.path.is_empty()).map(Arc::new), self.3.clone(), self.4.clone())
    }

    pub fn remembering(&self, kept: &widget_data::drill::Kept) -> Options {
        Options(self.0.clone(), self.1.clone(), self.2.clone(), (!kept.is_empty()).then(|| Arc::new(kept.clone())), self.4.clone())
    }

    pub fn kept(&self) -> Option<&widget_data::drill::Kept> {
        self.3.as_deref()
    }

    pub fn drill(&self) -> Option<&Drilled> {
        self.2.as_deref()
    }

    pub(crate) fn held(&self, tag: &str) -> &[u64] {
        self.1.as_ref().and_then(|held| held.get(tag)).map_or(&[], Vec::as_slice)
    }
}
