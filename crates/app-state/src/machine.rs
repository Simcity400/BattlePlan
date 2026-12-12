use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Token(u64);

#[derive(Serialize, Deserialize)]
#[serde(remote = "playback_clock::Extent")]
pub(crate) struct ExtentDef {
    first: i32,
    last: i32,
}

pub(crate) mod extents {
    use playback_clock::Extent;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    struct Held(#[serde(with = "super::ExtentDef")] Extent);

    pub fn serialize<S: Serializer>(extents: &[Extent], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(extents.iter().map(|extent| Held(*extent)))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Extent>, D::Error> {
        Ok(Vec::<Held>::deserialize(deserializer)?.into_iter().map(|Held(extent)| extent).collect())
    }
}

impl Token {
    #[cfg(test)]
    pub(crate) fn raw(value: u64) -> Self {
        Token(value)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mint(u64);

impl Mint {
    pub fn next(&mut self) -> Token {
        self.0 += 1;
        Token(self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal(pub String);

impl Refusal {
    pub fn new(text: impl Into<String>) -> Self {
        Refusal(text.into())
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ignored {
    Stale,
    NotNow,
    Unchanged,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome<E> {
    Applied(Vec<E>),
    Refused(Refusal),
    Ignored(Ignored),
}

impl<E> Outcome<E> {
    pub fn none() -> Self {
        Outcome::Applied(Vec::new())
    }

    pub fn one(effect: E) -> Self {
        Outcome::Applied(vec![effect])
    }

    pub fn refuse(text: impl Into<String>) -> Self {
        Outcome::Refused(Refusal::new(text))
    }

    pub fn applied(&self) -> bool {
        matches!(self, Outcome::Applied(_))
    }

    pub fn effects(self) -> Vec<E> {
        match self {
            Outcome::Applied(effects) => effects,
            _ => Vec::new(),
        }
    }

    pub fn split<F>(self) -> Result<Vec<E>, Outcome<F>> {
        match self {
            Outcome::Applied(effects) => Ok(effects),
            Outcome::Refused(refusal) => Err(Outcome::Refused(refusal)),
            Outcome::Ignored(ignored) => Err(Outcome::Ignored(ignored)),
        }
    }

    pub fn map<F>(self, wrap: impl FnMut(E) -> F) -> Outcome<F> {
        match self {
            Outcome::Applied(effects) => Outcome::Applied(effects.into_iter().map(wrap).collect()),
            Outcome::Refused(refusal) => Outcome::Refused(refusal),
            Outcome::Ignored(ignored) => Outcome::Ignored(ignored),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Transition {
    pub from: &'static str,
    pub event: &'static str,
    pub to: &'static str,
    pub effects: &'static [&'static str],
}

pub trait Kind {
    fn kind(&self) -> &'static str;
}

pub trait Event: Kind {
    fn reply(&self) -> Option<Token> {
        None
    }
}

pub trait Machine {
    type Event: Event;
    type Effect: Kind;
    const TABLE: &'static [Transition];
    const RESTING: &'static [&'static str];
    fn step(&mut self, event: Self::Event) -> Outcome<Self::Effect>;
    fn kind(&self) -> &'static str;
    fn awaiting(&self) -> Vec<Token>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nothing {}

impl Kind for Nothing {
    fn kind(&self) -> &'static str {
        match *self {}
    }
}

macro_rules! table {
    ($($from:literal, $event:literal => $to:literal $([$($effect:literal),*])?;)*) => {
        &[$($crate::machine::Transition { from: $from, event: $event, to: $to, effects: &[$($($effect),*)?] }),*]
    };
}

pub(crate) use table;
