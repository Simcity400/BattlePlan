use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use widget_core::{Bound, Reason, Text, TextValue};

pub trait NameSource: Send + Sync {
    fn lookup(&self, key: &str) -> Result<Option<String>, String>;

    fn digest(&self, hash: &mut blake3::Hasher);
}

#[derive(Clone)]
enum Backing {
    Map(BTreeMap<Arc<str>, Arc<str>>),
    Source(Arc<dyn NameSource>),
    Unavailable(Arc<str>),
}

impl fmt::Debug for Backing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Backing::Map(entries) => f.debug_tuple("Map").field(&entries.len()).finish(),
            Backing::Source(_) => f.write_str("Source(..)"),
            Backing::Unavailable(reason) => f.debug_tuple("Unavailable").field(reason).finish(),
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

fn missing(key: &str, why: &str) -> TextValue {
    let reason = Reason::new(why).unwrap_or_else(|_| Reason::new("not recorded").expect("fixed reason"));
    match Text::new(key) {
        Ok(text) => TextValue::Partial { text, reason, bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason),
    }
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

    pub fn get(&self, key: &str) -> Result<Option<String>, String> {
        match &self.backing {
            Backing::Map(entries) => Ok(entries.get(key).map(|value| value.to_string())),
            Backing::Source(source) => source.lookup(key),
            Backing::Unavailable(reason) => Err(reason.to_string()),
        }
    }

    pub fn text(&self, key: &str) -> TextValue {
        match self.get(key) {
            Ok(Some(name)) => match Text::new(name.as_str()) {
                Ok(text) => TextValue::Known(text),
                Err(_) => missing(key, &format!("The recording holds an empty localised name for {key}")),
            },
            Ok(None) => {
                if key.is_empty() {
                    missing(key, "The recording holds no localised name for this key")
                } else {
                    missing(key, &format!("The recording holds no localised name for {key}"))
                }
            }
            Err(why) => missing(key, &why),
        }
    }

    pub fn digest(&self, hash: &mut blake3::Hasher) {
        match &self.backing {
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
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_returns_known_or_key_with_reason_and_digests_changes() {
        let mut names = Names::default();
        names.insert("zz_carbine", "Zed Carbine");
        assert_eq!(names.text("zz_carbine"), TextValue::Known(Text::new("Zed Carbine").unwrap()));

        let absent = names.text("zz_missing");
        assert!(matches!(&absent, TextValue::Partial { text, reason, .. } if text.as_str() == "zz_missing" && reason.as_str().contains("zz_missing")), "{absent:?}");

        let empty_key = names.text("");
        assert!(matches!(empty_key, TextValue::NotRecorded(_)), "{empty_key:?}");

        let unavailable = Names::unavailable("localisation withheld");
        let withheld = unavailable.text("zz_carbine");
        assert!(matches!(&withheld, TextValue::Partial { text, reason, .. } if text.as_str() == "zz_carbine" && reason.as_str() == "localisation withheld"), "{withheld:?}");

        let digest_of = |n: &Names| {
            let mut h = blake3::Hasher::new();
            n.digest(&mut h);
            *h.finalize().as_bytes()
        };
        let before = digest_of(&names);
        names.insert("zz_carbine", "Zed Carbine Mk II");
        assert_ne!(before, digest_of(&names));
        assert_ne!(digest_of(&Names::default()), digest_of(&unavailable));
    }
}
