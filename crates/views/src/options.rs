use std::fmt;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionKind {
    Choice { choices: &'static [(&'static str, &'static str)], default: &'static str },
    Toggle { default: bool },
    Count { min: u32, max: u32, default: Option<u32> },
    Country,
    Countries,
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
    Country(Option<Arc<str>>),
    Countries(Vec<Arc<str>>),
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
            OptionKind::Country => OptionValue::Country(None),
            OptionKind::Countries => OptionValue::Countries(Vec::new()),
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
            (OptionKind::Country, OptionValue::Country(Some(tag))) if tag.trim().is_empty() => Err(invalid("a country needs a tag")),
            (OptionKind::Country, v @ OptionValue::Country(_)) => Ok(v),
            (OptionKind::Countries, OptionValue::Countries(tags)) if tags.iter().any(|t| t.trim().is_empty()) => Err(invalid("a country needs a tag")),
            (OptionKind::Countries, v @ OptionValue::Countries(_)) => Ok(v),
            _ => Err(invalid("a value of another kind")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Options(Vec<(&'static str, OptionValue)>);

impl Options {
    pub fn of(schema: &'static [OptionSpec], given: impl IntoIterator<Item = (String, OptionValue)>) -> Result<Options, OptionError> {
        let mut values: Vec<(&'static str, OptionValue)> = schema.iter().map(|s| (s.name, s.default_value())).collect();
        for (name, value) in given {
            let at = schema.iter().position(|s| s.name == name).ok_or_else(|| OptionError::Unknown(name.clone()))?;
            values[at].1 = schema[at].check(value)?;
        }
        Ok(Options(values))
    }

    pub fn defaults(schema: &'static [OptionSpec]) -> Options {
        Options(schema.iter().map(|s| (s.name, s.default_value())).collect())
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
}
