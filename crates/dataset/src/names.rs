use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use widget_data::{Bound, Reason, Text, TextValue};

use crate::keyed::NameKey;
use crate::later::Later;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arg<'a> {
    Text(&'a str),
    Int(i32),
    Fixed5(i64),
}

pub enum Looked {
    Plain(Option<String>),
    Scripted(String),
    Failed(String),
}

pub const WITHHELD_LABEL: &str = "\u{2039}withheld\u{203a}";

pub trait NameSource: Send + Sync {
    fn lookup(&self, key: &str) -> Result<Option<String>, String>;

    fn withheld(&self, _key: &str) -> Option<String> {
        None
    }

    fn withheld_with(&self, key: &str, _args: &[(&str, Arg<'_>)]) -> Option<String> {
        self.withheld(key)
    }

    fn present(&self, _key: &str) -> Option<bool> {
        None
    }

    fn holds(&self, key: &str) -> bool {
        self.withheld(key).is_some() || self.present(key).unwrap_or_else(|| matches!(self.lookup(key), Ok(Some(_))))
    }

    fn requires_argument(&self, _key: &str, _name: &str, _args: &[(&str, Arg<'_>)]) -> Option<bool> {
        None
    }

    fn format(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Result<Option<String>, String> {
        if args.is_empty() {
            return self.lookup(key);
        }
        Err(format!("These names cannot fill the template {key} with its arguments"))
    }

    fn elided(&self, _key: &str, _args: &[(&str, Arg<'_>)]) -> Option<String> {
        None
    }

    fn scripted(&self, _key: &str, _args: &[(&str, Arg<'_>)]) -> Option<String> {
        None
    }

    fn look_with(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Looked {
        if let Some(text) = self.scripted(key, args) {
            return Looked::Scripted(text);
        }
        match self.format(key, args) {
            Ok(plain) => Looked::Plain(plain),
            Err(why) => Looked::Failed(why),
        }
    }

    fn digest(&self, hash: &mut blake3::Hasher);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope<'a> {
    Country(u32),
    Tag(&'a str),
    Faction(u64),
    Occurrence(&'a Occurrence),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextScope {
    Country(u32),
    Tag(Arc<str>),
    Faction(u64),
    Occurrence(Occurrence),
}

const SCOPE_COUNTRY: u8 = 0;
const SCOPE_TAG: u8 = 1;
const SCOPE_FACTION: u8 = 2;
const SCOPE_OCCURRENCE: u8 = 3;

impl TextScope {
    pub fn scope(&self) -> Scope<'_> {
        match self {
            Self::Country(slot) => Scope::Country(*slot),
            Self::Tag(tag) => Scope::Tag(tag),
            Self::Faction(faction) => Scope::Faction(*faction),
            Self::Occurrence(occurrence) => Scope::Occurrence(occurrence),
        }
    }

    pub fn key(&self, key: &str, hour: i32) -> NameKey {
        let scope = match self {
            Self::Country(slot) => vec![NameKey::Code(SCOPE_COUNTRY), NameKey::Id(u64::from(*slot))],
            Self::Tag(tag) => vec![NameKey::Code(SCOPE_TAG), NameKey::Recorded(Arc::clone(tag))],
            Self::Faction(faction) => vec![NameKey::Code(SCOPE_FACTION), NameKey::Id(*faction)],
            Self::Occurrence(occurrence) => vec![NameKey::Code(SCOPE_OCCURRENCE), NameKey::Bytes(Arc::from(occurrence.bytes()))],
        };
        NameKey::List(vec![NameKey::Spelling(Arc::from(key)), NameKey::Hour(hour), NameKey::List(scope)])
    }

    pub fn of_key(key: &NameKey) -> Option<(&str, i32, TextScope)> {
        let [NameKey::Spelling(text), NameKey::Hour(hour), NameKey::List(scope)] = key.list() else { return None };
        let scope = match scope.as_slice() {
            [NameKey::Code(SCOPE_COUNTRY), NameKey::Id(slot)] => Self::Country(u32::try_from(*slot).ok()?),
            [NameKey::Code(SCOPE_TAG), NameKey::Recorded(tag)] => Self::Tag(Arc::clone(tag)),
            [NameKey::Code(SCOPE_FACTION), NameKey::Id(faction)] => Self::Faction(*faction),
            [NameKey::Code(SCOPE_OCCURRENCE), NameKey::Bytes(bytes)] => Self::Occurrence(Occurrence::of(bytes).ok()?),
            _ => return None,
        };
        Some((text, *hour, scope))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Holds {
    Country(u32),
    State(u32),
    CountryState { country: u32, state: u32 },
    Character(u32),
    Unproven(Arc<str>),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OccurrenceScope {
    pub holds: Holds,
    pub root: u32,
    pub from: u32,
    pub prev: u32,
    pub names: Option<[Arc<str>; 3]>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Occurrence {
    pub scopes: Vec<OccurrenceScope>,
}

const HOLDS_COUNTRY: u8 = 0;
const HOLDS_STATE: u8 = 1;
const HOLDS_COUNTRY_STATE: u8 = 2;
const HOLDS_UNPROVEN: u8 = 3;
const HOLDS_CHARACTER: u8 = 4;

impl Occurrence {
    pub fn bytes(&self) -> Vec<u8> {
        let mut w = widget_data::model::Writer::default();
        w.list(&self.scopes, |w, scope| {
            match &scope.holds {
                Holds::Country(slot) => {
                    w.u8(HOLDS_COUNTRY);
                    w.u64(u64::from(*slot));
                }
                Holds::State(state) => {
                    w.u8(HOLDS_STATE);
                    w.u64(u64::from(*state));
                }
                Holds::CountryState { country, state } => {
                    w.u8(HOLDS_COUNTRY_STATE);
                    w.u64(u64::from(*country));
                    w.u64(u64::from(*state));
                }
                Holds::Character(character) => {
                    w.u8(HOLDS_CHARACTER);
                    w.u64(u64::from(*character));
                }
                Holds::Unproven(why) => {
                    w.u8(HOLDS_UNPROVEN);
                    w.str(why);
                }
            }
            for link in [scope.root, scope.from, scope.prev] {
                w.u64(u64::from(link));
            }
            w.opt(&scope.names, |w, names| names.iter().for_each(|name| w.str(name)));
        });
        w.bytes
    }

    pub fn of(bytes: &[u8]) -> Result<Self, widget_data::model::CodecError> {
        use widget_data::model::CodecError;
        let mut r = widget_data::model::Reader::new(bytes);
        let word = |r: &mut widget_data::model::Reader<'_>| u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber);
        let scopes = r.list(|r| {
            let holds = match r.u8()? {
                HOLDS_COUNTRY => Holds::Country(word(r)?),
                HOLDS_STATE => Holds::State(word(r)?),
                HOLDS_COUNTRY_STATE => Holds::CountryState { country: word(r)?, state: word(r)? },
                HOLDS_UNPROVEN => Holds::Unproven(r.str()?),
                HOLDS_CHARACTER => Holds::Character(word(r)?),
                tag => return Err(CodecError::BadTag(tag)),
            };
            let (root, from, prev) = (word(r)?, word(r)?, word(r)?);
            let names = r.opt(|r| Ok([r.str()?, r.str()?, r.str()?]))?;
            Ok(OccurrenceScope { holds, root, from, prev, names })
        })?;
        if r.is_done() { Ok(Self { scopes }) } else { Err(CodecError::BadNumber) }
    }
}

pub trait ScriptedSource: Send + Sync {
    fn expand(&self, scope: Scope<'_>, hour: i32, key: &str, text: &str) -> Result<String, String>;

    fn focus_icon(&self, tag: &str, hour: i32, token: &str, continuous: bool) -> Result<String, String>;

    fn cache_bytes(&self) -> usize {
        0
    }

    fn release_caches(&self) {}

    fn warm(&self) {}
}

const NOT_SCRIPTED: &str = "Scripted text is evaluated only from a written recording's tables, and none were given here";

#[derive(Clone)]
pub struct Scripted(Result<Arc<dyn ScriptedSource>, Arc<str>>);

impl Default for Scripted {
    fn default() -> Self {
        Self::unavailable(NOT_SCRIPTED)
    }
}

impl fmt::Debug for Scripted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Ok(_) => f.write_str("Scripted(..)"),
            Err(why) => f.debug_tuple("Scripted").field(why).finish(),
        }
    }
}

impl Scripted {
    pub fn unavailable(reason: impl Into<Arc<str>>) -> Self {
        Self(Err(reason.into()))
    }

    pub fn with_source(source: Arc<dyn ScriptedSource>) -> Self {
        Self(Ok(source))
    }

    pub fn expand(&self, scope: Scope<'_>, hour: i32, key: &str, text: &str) -> Result<String, String> {
        match &self.0 {
            Ok(source) => source.expand(scope, hour, key, text),
            Err(why) => Err(format!("localisation {key}: {why}")),
        }
    }

    pub fn focus_icon(&self, tag: &str, hour: i32, token: &str, continuous: bool) -> Result<String, String> {
        self.0.as_ref().map_err(|why| why.to_string())?.focus_icon(tag, hour, token, continuous)
    }

    pub fn cache_bytes(&self) -> usize {
        match &self.0 {
            Ok(source) => source.cache_bytes(),
            Err(_) => 0,
        }
    }

    pub fn release_caches(&self) {
        if let Ok(source) = &self.0 {
            source.release_caches();
        }
    }

    pub fn warm(&self) {
        if let Ok(source) = &self.0 {
            source.warm();
        }
    }
}

const NO_FORMATTER: &str = "This name table holds finished names, not templates, so it cannot fill";

#[derive(Clone)]
enum Backing {
    Map(BTreeMap<Arc<str>, Arc<str>>),
    Source(Arc<dyn NameSource>),
    Unavailable(Arc<str>),
    Later(Arc<Later<Names>>),
}

const NOT_MADE: &str = "The recording's names could not be read";
const NO_KEY: &str = "This name was not recorded";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grouping {
    pub name: TextValue,
    pub note: TextValue,
}

impl fmt::Debug for Backing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Backing::Map(entries) => f.debug_tuple("Map").field(&entries.len()).finish(),
            Backing::Source(_) => f.write_str("Source(..)"),
            Backing::Unavailable(reason) => f.debug_tuple("Unavailable").field(reason).finish(),
            Backing::Later(later) => later.fmt(f),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Names {
    backing: Backing,
}

impl Default for Names {
    fn default() -> Self {
        Self { backing: Backing::Map(BTreeMap::new()) }
    }
}

fn missing(why: &str) -> TextValue {
    TextValue::NotRecorded(Reason::new(why).unwrap_or_else(|_| Reason::new("not recorded").expect("fixed reason")))
}

fn hash_text(hash: &mut blake3::Hasher, text: &str) {
    hash.update(&(text.len() as u64).to_le_bytes());
    hash.update(text.as_bytes());
}

impl Names {
    pub fn unavailable(reason: impl Into<Arc<str>>) -> Self {
        Self { backing: Backing::Unavailable(reason.into()) }
    }

    pub fn with_source(source: Arc<dyn NameSource>) -> Self {
        Self { backing: Backing::Source(source) }
    }

    pub fn later(make: impl FnOnce() -> Names + Send + 'static) -> Self {
        Self { backing: Backing::Later(Arc::new(Later::new(make, || Names::unavailable(NOT_MADE)))) }
    }

    fn held(&self) -> &Names {
        match &self.backing {
            Backing::Later(later) => later.get().held(),
            _ => self,
        }
    }

    pub fn insert(&mut self, key: impl Into<Arc<str>>, value: impl Into<Arc<str>>) {
        let entries = match &mut self.backing {
            Backing::Map(entries) => entries,
            _ => {
                self.backing = Backing::Map(BTreeMap::new());
                match &mut self.backing {
                    Backing::Map(entries) => entries,
                    _ => unreachable!(),
                }
            }
        };
        entries.insert(key.into(), value.into());
    }

    pub fn requires_argument(&self, key: &str, name: &str, args: &[(&str, Arg<'_>)]) -> bool {
        match &self.held().backing {
            Backing::Source(source) => source.requires_argument(key, name, args).unwrap_or(false),
            _ => false,
        }
    }

    pub fn is_present(&self, key: &str) -> bool {
        match &self.held().backing {
            Backing::Map(entries) => entries.contains_key(key),
            Backing::Source(source) => source.present(key).unwrap_or(false),
            _ => false,
        }
    }

    pub fn is_withheld(&self, key: &str) -> bool {
        self.withheld(key).is_some()
    }

    pub fn holds(&self, key: &str) -> bool {
        match &self.held().backing {
            Backing::Map(entries) => entries.contains_key(key),
            Backing::Source(source) => source.holds(key),
            _ => false,
        }
    }

    pub fn has(&self, key: &str) -> bool {
        self.is_withheld(key) || matches!(self.get(key), Ok(Some(_)))
    }

    pub fn shown(&self, key: &str) -> Option<String> {
        if self.is_withheld(key) {
            return Some(WITHHELD_LABEL.to_owned());
        }
        self.get(key).ok().flatten()
    }

    fn withheld(&self, key: &str) -> Option<String> {
        match &self.held().backing {
            Backing::Source(source) => source.withheld(key),
            _ => None,
        }
    }

    fn withheld_with(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Option<String> {
        match &self.held().backing {
            Backing::Source(source) => source.withheld_with(key, args),
            _ => None,
        }
    }

    fn withheld_text(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Option<TextValue> {
        let why = self.withheld_with(key, args)?;
        Some(TextValue::NotRecorded(Reason::new(why.as_str()).unwrap_or_else(|_| Reason::new("withheld").expect("fixed reason"))))
    }

    pub fn get(&self, key: &str) -> Result<Option<String>, String> {
        match &self.held().backing {
            Backing::Map(entries) => Ok(entries.get(key).map(|value| value.to_string())),
            Backing::Source(source) => match source.withheld(key) {
                Some(why) => Err(why),
                None => source.lookup(key),
            },
            Backing::Unavailable(reason) => Err(reason.to_string()),
            Backing::Later(_) => Err(NOT_MADE.to_owned()),
        }
    }

    pub fn format(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Result<Option<String>, String> {
        let held = self.held();
        match &held.backing {
            Backing::Map(_) if !args.is_empty() => Err(format!("{NO_FORMATTER} {key} with its arguments")),
            Backing::Map(_) | Backing::Unavailable(_) | Backing::Later(_) => held.get(key),
            Backing::Source(source) => match source.withheld_with(key, args) {
                Some(why) => Err(why),
                None => source.format(key, args),
            },
        }
    }

    pub fn text(&self, key: &str) -> TextValue {
        self.text_with(key, &[])
    }

    pub fn grouping(&self, key: &str, own: Option<&str>) -> Grouping {
        let named = || TextValue::NotApplicable(Reason::new("The game names this").expect("a fixed reason"));
        match self.format(key, &[]) {
            Ok(None) => Grouping { name: own.and_then(|own| Text::new(own).ok()).map_or_else(|| missing(NO_KEY), TextValue::Known), note: named() },
            _ => Grouping { name: self.text(key), note: named() },
        }
    }

    pub fn text_with(&self, key: &str, args: &[(&str, Arg<'_>)]) -> TextValue {
        if let Some(withheld) = self.withheld_text(key, args) {
            return withheld;
        }
        let Ok(raw) = Text::new(key) else { return missing(NO_KEY) };
        match self.format(key, args) {
            Ok(Some(name)) => Text::new(name.as_str()).map_or(TextValue::Known(raw), TextValue::Known),
            Ok(None) => TextValue::Known(raw),
            Err(why) => {
                let reason = Reason::new(why.as_str()).unwrap_or_else(|_| Reason::new("not recorded").expect("fixed reason"));
                TextValue::Partial { text: self.elided(key, args).unwrap_or(raw), reason, bound: Bound::Partial }
            }
        }
    }

    pub fn text_in(&self, key: &str, scripted: &Scripted, scope: Scope<'_>, hour: i32) -> TextValue {
        self.text_with_in(key, &[], scripted, scope, hour)
    }

    pub fn text_scoped(&self, key: &NameKey, scripted: &Scripted) -> Option<TextValue> {
        let (text, hour, scope) = TextScope::of_key(key)?;
        Some(self.text_in(text, scripted, scope.scope(), hour))
    }

    pub(crate) fn text_with_in(&self, key: &str, args: &[(&str, Arg<'_>)], scripted: &Scripted, scope: Scope<'_>, hour: i32) -> TextValue {
        if let Some(withheld) = self.withheld_text(key, args) {
            return withheld;
        }
        let Backing::Source(source) = &self.held().backing else { return self.text_with(key, args) };
        match source.look_with(key, args) {
            Looked::Plain(Some(name)) => {
                let Ok(raw) = Text::new(key) else { return missing(NO_KEY) };
                Text::new(name.as_str()).map_or(TextValue::Known(raw), TextValue::Known)
            }
            Looked::Plain(None) => Text::new(key).map_or_else(|_| missing(NO_KEY), TextValue::Known),
            Looked::Failed(why) => {
                let Ok(raw) = Text::new(key) else { return missing(NO_KEY) };
                let reason = Reason::new(why.as_str()).unwrap_or_else(|_| Reason::new("not recorded").expect("fixed reason"));
                TextValue::Partial { text: self.elided(key, args).unwrap_or(raw), reason, bound: Bound::Partial }
            }
            Looked::Scripted(text) => self.expand_scripted(key, args, &text, scripted, scope, hour),
        }
    }

    pub fn text_in_occurrence(&self, key: &str, scripted: &Scripted, hour: i32, occurrence: impl FnOnce() -> Option<Occurrence>) -> TextValue {
        if let Some(withheld) = self.withheld_text(key, &[]) {
            return withheld;
        }
        let Backing::Source(source) = &self.held().backing else { return self.text(key) };
        match source.look_with(key, &[]) {
            Looked::Plain(Some(name)) => {
                let Ok(raw) = Text::new(key) else { return missing(NO_KEY) };
                Text::new(name.as_str()).map_or(TextValue::Known(raw), TextValue::Known)
            }
            Looked::Plain(None) => Text::new(key).map_or_else(|_| missing(NO_KEY), TextValue::Known),
            Looked::Failed(why) => {
                let Ok(raw) = Text::new(key) else { return missing(NO_KEY) };
                let reason = Reason::new(why.as_str()).unwrap_or_else(|_| Reason::new("not recorded").expect("fixed reason"));
                TextValue::Partial { text: self.elided(key, &[]).unwrap_or(raw), reason, bound: Bound::Partial }
            }
            Looked::Scripted(text) => match occurrence() {
                Some(occurrence) => self.expand_scripted(key, &[], &text, scripted, Scope::Occurrence(&occurrence), hour),
                None => self.text(key),
            },
        }
    }

    fn expand_scripted(&self, key: &str, args: &[(&str, Arg<'_>)], text: &str, scripted: &Scripted, scope: Scope<'_>, hour: i32) -> TextValue {
        match scripted.expand(scope, hour, key, text) {
            Ok(shown) => match Text::new(shown.trim()) {
                Ok(shown) => TextValue::Known(shown),
                Err(_) => self.text_with(key, args),
            },
            Err(why) => {
                let reason = Reason::new(why.as_str()).unwrap_or_else(|_| Reason::new("not recorded").expect("fixed reason"));
                self.elided(key, args).map_or(TextValue::NotRecorded(reason.clone()), |text| TextValue::Partial { text, reason, bound: Bound::Partial })
            }
        }
    }

    pub fn is_scripted(&self, key: &str) -> bool {
        self.scripted(key, &[]).is_some()
    }

    fn scripted(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Option<String> {
        let Backing::Source(source) = &self.held().backing else { return None };
        source.scripted(key, args)
    }

    pub fn label(&self, key: &str) -> String {
        if self.withheld(key).is_some() {
            return WITHHELD_LABEL.to_owned();
        }
        match self.format(key, &[]) {
            Ok(Some(text)) if !text.trim().is_empty() => text,
            Ok(_) => key.to_owned(),
            Err(_) => self.elided(key, &[]).map_or_else(|| key.to_owned(), |text| text.as_str().to_owned()),
        }
    }

    fn elided(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Option<Text> {
        let Backing::Source(source) = &self.held().backing else { return None };
        source.elided(key, args).and_then(|text| Text::new(text.as_str()).ok())
    }

    pub fn digest(&self, hash: &mut blake3::Hasher) {
        match &self.held().backing {
            Backing::Unavailable(reason) => {
                hash.update(&[0]);
                hash_text(hash, reason);
            }
            Backing::Map(entries) => {
                hash.update(&[1]);
                hash.update(&(entries.len() as u64).to_le_bytes());
                for (key, value) in entries {
                    hash_text(hash, key);
                    hash_text(hash, value);
                }
            }
            Backing::Source(source) => {
                hash.update(&[1]);
                source.digest(hash);
            }
            Backing::Later(_) => {
                hash.update(&[0]);
                hash_text(hash, NOT_MADE);
            }
        }
    }
}
