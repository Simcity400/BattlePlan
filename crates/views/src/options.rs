use std::fmt;
use std::sync::Arc;

use dataset::{Descriptor, State};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionKind {
    Choice { choices: &'static [(&'static str, &'static str)], default: &'static str },
    Toggle { default: bool },
    Count { min: u32, max: u32, default: Option<u32> },
    Number { min: i64, max: i64 },
    Country,
    Countries,
    Row(&'static Choices),
    Rows(&'static Choices),
}

pub type Follow = fn(&str, &State) -> Result<Followed<String>, String>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Followed<T> {
    Row(T),
    Absent(String),
}

#[derive(Clone, Copy, Debug)]
pub enum Unset {
    Follow(Follow),
    Choose,
    Every,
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
    pub unset: Unset,
}

impl PartialEq for Choices {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Eq for Choices {}

impl OptionKind {
    pub fn choices(&self) -> Option<&'static Choices> {
        match self {
            OptionKind::Row(choices) | OptionKind::Rows(choices) => Some(choices),
            OptionKind::Choice { .. } | OptionKind::Toggle { .. } | OptionKind::Count { .. } | OptionKind::Number { .. } | OptionKind::Country | OptionKind::Countries => None,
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
        match self.kind {
            OptionKind::Choice { default, .. } => OptionValue::Choice(Arc::from(default)),
            OptionKind::Toggle { default } => OptionValue::Toggle(default),
            OptionKind::Count { default, .. } => OptionValue::Count(default),
            OptionKind::Number { .. } => OptionValue::Number(None),
            OptionKind::Country => OptionValue::Country(None),
            OptionKind::Countries => OptionValue::Countries(Vec::new()),
            OptionKind::Row(_) => OptionValue::Row(None),
            OptionKind::Rows(_) => OptionValue::Rows(Vec::new()),
        }
    }

    fn check(&self, value: OptionValue) -> Result<OptionValue, OptionError> {
        let invalid = |why| OptionError::Invalid { option: self.name, why };
        match (self.kind, value) {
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
            _ => Err(invalid("a value of another kind")),
        }
    }
}

pub(crate) type Held = std::collections::BTreeMap<Arc<str>, Vec<u64>>;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Options(Vec<(&'static str, OptionValue)>, Option<Arc<Held>>);

impl Options {
    pub fn of(schema: &'static [OptionSpec], given: impl IntoIterator<Item = (String, OptionValue)>) -> Result<Options, OptionError> {
        let mut values: Vec<(&'static str, OptionValue)> = schema.iter().map(|s| (s.name, s.default_value())).collect();
        for (name, value) in given {
            let at = schema.iter().position(|s| s.name == name).ok_or_else(|| OptionError::Unknown(name.clone()))?;
            values[at].1 = schema[at].check(value)?;
        }
        Ok(Options(values, None))
    }

    pub fn defaults(schema: &'static [OptionSpec]) -> Options {
        Options(schema.iter().map(|s| (s.name, s.default_value())).collect(), None)
    }

    pub fn get(&self, name: &str) -> Option<&OptionValue> {
        self.0.iter().find(|(n, _)| *n == name).map(|(_, v)| v)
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

    pub fn row(&self, name: &str) -> Option<&str> {
        match self.get(name) {
            Some(OptionValue::Row(Some(key))) => Some(key),
            _ => None,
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

    pub(crate) fn holding(&self, held: Arc<Held>) -> Options {
        Options(self.0.clone(), Some(held))
    }

    pub(crate) fn held(&self, tag: &str) -> &[u64] {
        self.1.as_ref().and_then(|held| held.get(tag)).map_or(&[], Vec::as_slice)
    }
}
