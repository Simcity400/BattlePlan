use std::fmt;
use std::marker::PhantomData;

use serde::de::{self, DeserializeOwned, MapAccess, Visitor};
use serde::ser::SerializeStruct;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::machine::{table, Event, Ignored, Kind, Machine, Mint, Outcome, Refusal, Token, Transition};

pub trait Document: Serialize + DeserializeOwned + Clone + PartialEq + fmt::Debug {
    const NAME: &'static str;
    const VERSION: u32;
    const CONVERTS: &'static [u32] = &[];

    fn check(&self) -> Result<(), Refusal> {
        Ok(())
    }

    fn converted(document: serde_json::Value, _from: u32) -> serde_json::Value {
        document
    }

    fn read(bytes: &[u8]) -> serde_json::Result<Stored<Self>>;

    fn write(stored: &Stored<Self>, out: &mut dyn std::io::Write) -> serde_json::Result<()>;

    fn json(&self) -> serde_json::Result<serde_json::Value>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnknownVersion {
    pub document: &'static str,
    pub version: u32,
}

impl fmt::Display for UnknownVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "The {} file is version {}, which this BattlePlan cannot read", self.document, self.version)
    }
}

pub fn known<T: Document>(version: u32) -> Result<(), UnknownVersion> {
    if version == T::VERSION || T::CONVERTS.contains(&version) { Ok(()) } else { Err(UnknownVersion { document: T::NAME, version }) }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stored<T>(pub T);

impl<T: Document> Serialize for Stored<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut out = serializer.serialize_struct("Stored", 2)?;
        out.serialize_field("version", &T::VERSION)?;
        out.serialize_field("document", &self.0)?;
        out.end()
    }
}

impl<'de, T: Document> Deserialize<'de> for Stored<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_struct("Stored", &["version", "document"], Read(PhantomData))
    }
}

struct Read<T>(PhantomData<T>);

impl<'de, T: Document> Visitor<'de> for Read<T> {
    type Value = Stored<T>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "a {} file: its version, then its document", T::NAME)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let opens = |key: Option<String>, want: &str| match key {
            Some(key) if key == want => Ok(()),
            _ => Err(de::Error::custom(format!("The {} file does not hold its {want} where it should", T::NAME))),
        };
        opens(map.next_key()?, "version")?;
        let version: u32 = map.next_value()?;
        known::<T>(version).map_err(de::Error::custom)?;
        opens(map.next_key()?, "document")?;
        let document: T = if version == T::VERSION {
            map.next_value()?
        } else {
            let older: serde_json::Value = map.next_value()?;
            serde_json::from_value(T::converted(older, version)).map_err(de::Error::custom)?
        };
        if map.next_key::<de::IgnoredAny>()?.is_some() {
            return Err(de::Error::custom(format!("The {} file holds more than its document", T::NAME)));
        }
        Ok(Stored(document))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteStatus {
    Saved,
    Saving,
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Save<T> {
    Saved { value: T },
    Saving { writing: T, newest: T, token: Token, disk: T },
    Failed { value: T, disk: T, why: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Persisted<T> {
    state: Save<T>,
    mint: Mint,
    failures: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SaveEvent<T> {
    #[serde(skip)]
    Change(T),
    Retry,
    Written(Token),
    NotWritten(Token, String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum SaveEffect<T> {
    Write { token: Token, document: Box<Stored<T>> },
}

impl<T> Kind for SaveEvent<T> {
    fn kind(&self) -> &'static str {
        match self {
            SaveEvent::Change(_) => "change",
            SaveEvent::Retry => "retry",
            SaveEvent::Written(_) => "written",
            SaveEvent::NotWritten(..) => "not-written",
        }
    }
}

impl<T> Event for SaveEvent<T> {
    fn reply(&self) -> Option<Token> {
        match self {
            SaveEvent::Written(token) | SaveEvent::NotWritten(token, _) => Some(*token),
            _ => None,
        }
    }
}

impl<T> Kind for SaveEffect<T> {
    fn kind(&self) -> &'static str {
        "write"
    }
}

impl<T: Document> Persisted<T> {
    pub fn loaded(value: T) -> Self {
        Persisted { state: Save::Saved { value }, mint: Mint::default(), failures: 0 }
    }

    pub fn failures(&self) -> u32 {
        self.failures
    }

    pub fn retrying(&self) -> bool {
        self.failures > 0 && matches!(self.state, Save::Saving { .. })
    }

    pub fn value(&self) -> &T {
        match &self.state {
            Save::Saved { value } | Save::Failed { value, .. } => value,
            Save::Saving { newest, .. } => newest,
        }
    }

    pub fn state(&self) -> &Save<T> {
        &self.state
    }

    pub fn status(&self) -> WriteStatus {
        match self.state {
            Save::Saved { .. } => WriteStatus::Saved,
            Save::Saving { .. } => WriteStatus::Saving,
            Save::Failed { .. } => WriteStatus::Failed,
        }
    }

    pub fn disk(&self) -> &T {
        match &self.state {
            Save::Saved { value } => value,
            Save::Saving { disk, .. } | Save::Failed { disk, .. } => disk,
        }
    }

    fn write(&mut self, value: T, disk: T) -> Outcome<SaveEffect<T>> {
        let token = self.mint.next();
        let document = Box::new(Stored(value.clone()));
        self.state = Save::Saving { writing: value.clone(), newest: value, token, disk };
        Outcome::one(SaveEffect::Write { token, document })
    }

    fn settle(&mut self, failed: Option<String>) -> Outcome<SaveEffect<T>> {
        let Save::Saving { writing, newest, disk, .. } = &self.state else { unreachable!("settle runs only while saving") };
        let (writing, newest) = (writing.clone(), newest.clone());
        let disk = if failed.is_none() { writing.clone() } else { disk.clone() };
        self.failures = if failed.is_some() { self.failures.saturating_add(1) } else { 0 };
        if newest == disk {
            self.state = Save::Saved { value: disk };
            self.failures = 0;
            return Outcome::none();
        }
        if writing != newest {
            return self.write(newest, disk);
        }
        self.state = match failed {
            None => Save::Saved { value: newest },
            Some(why) => Save::Failed { value: newest, disk, why },
        };
        Outcome::none()
    }
}

impl<T: Document> Machine for Persisted<T> {
    type Event = SaveEvent<T>;
    type Effect = SaveEffect<T>;

    const TABLE: &'static [Transition] = table! {
        "saved", "change" => "saving" ["write"];
        "saving", "change" => "saving";
        "failed", "change" => "saving" ["write"];
        "failed", "change" => "saved";
        "failed", "retry" => "saving" ["write"];
        "saving", "written" => "saved";
        "saving", "written" => "saving" ["write"];
        "saving", "not-written" => "failed";
        "saving", "not-written" => "saved";
        "saving", "not-written" => "saving" ["write"];
    };
    const RESTING: &'static [&'static str] = &["saved", "saving", "failed"];

    fn step(&mut self, event: SaveEvent<T>) -> Outcome<SaveEffect<T>> {
        let awaited = self.awaiting();
        if let Some(token) = event.reply() {
            if !awaited.contains(&token) {
                return Outcome::Ignored(Ignored::Stale);
            }
        }
        match event {
            SaveEvent::Change(value) => {
                if let Err(refusal) = value.check() {
                    return Outcome::Refused(refusal);
                }
                match &mut self.state {
                    Save::Saved { value: held } | Save::Saving { newest: held, .. } if *held == value => Outcome::Ignored(Ignored::Unchanged),
                    Save::Saving { newest, .. } => {
                        *newest = value;
                        Outcome::none()
                    }
                    Save::Failed { disk, .. } if *disk == value => {
                        self.state = Save::Saved { value };
                        self.failures = 0;
                        Outcome::none()
                    }
                    Save::Saved { value: disk } | Save::Failed { disk, .. } => {
                        let disk = disk.clone();
                        self.write(value, disk)
                    }
                }
            }
            SaveEvent::Retry => match &self.state {
                Save::Failed { value, disk, .. } => {
                    let (value, disk) = (value.clone(), disk.clone());
                    self.write(value, disk)
                }
                _ => Outcome::Ignored(Ignored::NotNow),
            },
            SaveEvent::Written(_) => self.settle(None),
            SaveEvent::NotWritten(_, why) => self.settle(Some(why)),
        }
    }

    fn kind(&self) -> &'static str {
        match self.state {
            Save::Saved { .. } => "saved",
            Save::Saving { .. } => "saving",
            Save::Failed { .. } => "failed",
        }
    }

    fn awaiting(&self) -> Vec<Token> {
        match &self.state {
            Save::Saving { token, .. } => vec![*token],
            _ => Vec::new(),
        }
    }
}
