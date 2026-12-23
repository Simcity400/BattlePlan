use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use widget_data::Scale;
use widget_data::model::Column;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unplaced {
    OfEachCountry,
    OfNoCountry,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Table,
    Countries(Unplaced),
    Series,
    History,
    Log,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellKind {
    Text,
    Value,
    Paint,
    Art,
    List,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cadence {
    Hourly,
    Daily,
}

#[derive(Clone, Copy, Debug)]
pub struct ColumnSpec {
    pub key: &'static str,
    pub label: &'static str,
    pub kind: CellKind,
    pub unit: Option<&'static str>,
    pub meaning: &'static str,
    pub family: bool,
    pub decimals: u8,
    pub scale: Scale,
    pub indexed: bool,
    pub words: Option<Words>,
    pub parent_only: bool,
}

pub type Words = fn(&str) -> Option<String>;

impl ColumnSpec {
    pub const fn new(key: &'static str, kind: CellKind, meaning: &'static str) -> Self {
        Self { key, label: key, kind, unit: None, meaning, family: false, decimals: 0, scale: Scale::ONE, indexed: false, words: None, parent_only: false }
    }

    pub const fn decimals(self, decimals: u8) -> Self {
        Self { decimals, scale: Scale::Decimal(decimals), ..self }
    }

    pub const fn scale(self, scale: Scale) -> Self {
        Self { decimals: scale.decimals(), scale, ..self }
    }

    pub const fn binary(self, bits: u8) -> Self {
        self.scale(Scale::Binary(bits))
    }

    pub const fn label(self, label: &'static str) -> Self {
        Self { label, ..self }
    }

    pub const fn unit(self, unit: &'static str) -> Self {
        Self { unit: Some(unit), ..self }
    }

    pub const fn family(self) -> Self {
        Self { family: true, ..self }
    }

    pub const fn indexed(self) -> Self {
        Self { indexed: true, ..self }
    }

    pub const fn parent_only(self) -> Self {
        Self { parent_only: true, ..self }
    }

    pub const fn words(self, words: Words) -> Self {
        Self { words: Some(words), ..self }
    }

    pub fn worded(&self, key: &str) -> Option<Cow<'static, str>> {
        if self.family { self.words.and_then(|words| words(key)).map(Cow::Owned) } else { Some(Cow::Borrowed(self.label)) }
    }

    pub fn matches(&self, key: &str) -> bool {
        if self.family { key.starts_with(self.key) && key.len() > self.key.len() } else { key == self.key }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParamSpec {
    pub name: &'static str,
    pub choices: &'static [&'static str],
    pub default: &'static str,
    pub meaning: &'static str,
}

#[derive(Debug)]
pub struct Descriptor {
    pub name: &'static str,
    pub version: u32,
    pub title: &'static str,
    pub shape: Shape,
    pub key: &'static str,
    pub columns: &'static [ColumnSpec],
    pub cadence: Cadence,
    pub content: bool,
    pub params: &'static [ParamSpec],
    pub missing: &'static str,
}

pub const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "The country's name at the hour, from the recording's own content and identities");
pub const PAINT: ColumnSpec = ColumnSpec::new("paint", CellKind::Paint, "The country's recorded map colour at the hour");
pub const ART: ColumnSpec = ColumnSpec::new("art", CellKind::Art, "The country's recorded flag chain at the hour (the flag keys the game tries, in order); the file is chosen from the current installation when it is drawn");
pub const TAG: ColumnSpec = ColumnSpec::new("tag", CellKind::Text, "The country's tag, qualified with its slot (TAG#slot) only while another slot holds the same tag");
pub const NAME_NOTE: ColumnSpec = ColumnSpec::new("name-note", CellKind::Text, "Where the game holds no name for the row's key, that the app names it in its own words, with the key; not applicable where the game names it");
pub const COMPOSITION: ColumnSpec = ColumnSpec::new("composition", CellKind::Text, "Why the row's breakdown into parts is not recorded, kept even when no part column exists; empty when the breakdown is whole");

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParamError {
    Unknown { dataset: &'static str, name: String },
    Choice { dataset: &'static str, name: &'static str, value: String },
}

impl fmt::Display for ParamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParamError::Unknown { dataset, name } => write!(f, "dataset {dataset} has no parameter {name:?}"),
            ParamError::Choice { dataset, name, value } => write!(f, "dataset {dataset} parameter {name} cannot be {value:?}"),
        }
    }
}

impl std::error::Error for ParamError {}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Params(BTreeMap<&'static str, Arc<str>>);

impl Params {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(|value| &**value)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&'static str, &str)> {
        self.0.iter().map(|(name, value)| (*name, &**value))
    }
}

impl Descriptor {
    pub fn params<'a>(&'static self, given: impl IntoIterator<Item = (&'a str, &'a str)>) -> Result<Params, ParamError> {
        let mut out: BTreeMap<&'static str, Arc<str>> = self.params.iter().map(|p| (p.name, Arc::from(p.default))).collect();
        for (name, value) in given {
            let spec = self.params.iter().find(|p| p.name == name).ok_or_else(|| ParamError::Unknown { dataset: self.name, name: name.to_owned() })?;
            if !spec.choices.is_empty() && !spec.choices.contains(&value) {
                return Err(ParamError::Choice { dataset: self.name, name: spec.name, value: value.to_owned() });
            }
            out.insert(spec.name, Arc::from(value));
        }
        Ok(Params(out))
    }

    pub fn defaults(&'static self) -> Params {
        self.params(std::iter::empty()).unwrap_or_else(|_| Params(BTreeMap::new()))
    }

    pub fn column(&self, key: &str) -> Option<&'static ColumnSpec> {
        self.columns.iter().find(|c| c.matches(key))
    }

    pub fn worded(&self, key: &str) -> Option<Cow<'static, str>> {
        self.column(key).and_then(|spec| spec.worded(key))
    }

    pub fn word(&self, columns: &mut [Column]) {
        for column in columns {
            if let Some(label) = self.worded(&column.key) {
                column.label = Arc::from(label);
            }
        }
    }

    pub fn instance(&'static self, params: Params) -> Instance {
        Instance { descriptor: self, params, rows: None }
    }
}

#[derive(Clone, Debug)]
pub struct Instance {
    pub descriptor: &'static Descriptor,
    pub params: Params,
    rows: Option<Arc<str>>,
}

impl Instance {
    pub fn name(&self) -> &'static str {
        self.descriptor.name
    }

    pub fn only(self, prefix: &str) -> Instance {
        Instance { rows: Some(Arc::from(prefix)), ..self }
    }

    pub fn rows(&self) -> Option<&str> {
        self.rows.as_deref()
    }

    pub fn without_rows(&self) -> Instance {
        Instance { rows: None, ..self.clone() }
    }
}

impl PartialEq for Instance {
    fn eq(&self, other: &Self) -> bool {
        self.descriptor.name == other.descriptor.name && self.params == other.params && self.rows == other.rows
    }
}

impl Eq for Instance {}

impl std::hash::Hash for Instance {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.descriptor.name.hash(state);
        self.params.hash(state);
        self.rows.hash(state);
    }
}

impl fmt::Display for Instance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.descriptor.name)?;
        for (i, (name, value)) in self.params.iter().enumerate() {
            write!(f, "{}{name}={value}", if i == 0 { "?" } else { "&" })?;
        }
        Ok(())
    }
}
