use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use widget_core::{Bound, Reason, Text, TextValue};

use crate::later::Later;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arg<'a> {
    Text(&'a str),
    Int(i32),
    Fixed5(i64),
}

pub trait NameSource: Send + Sync {
    fn lookup(&self, key: &str) -> Result<Option<String>, String>;

    fn format(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Result<Option<String>, String> {
        if args.is_empty() {
            return self.lookup(key);
        }
        Err(format!("These names cannot fill the template {key} with its arguments"))
    }

    fn elided(&self, _key: &str, _args: &[(&str, Arg<'_>)]) -> Option<String> {
        None
    }

    fn digest(&self, hash: &mut blake3::Hasher);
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
const NONE_HELD: &str = "This recording holds no localisation";
const NO_KEY: &str = "The name's key is not recorded";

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

    pub fn get(&self, key: &str) -> Result<Option<String>, String> {
        match &self.held().backing {
            Backing::Map(entries) => Ok(entries.get(key).map(|value| value.to_string())),
            Backing::Source(source) => source.lookup(key),
            Backing::Unavailable(reason) => Err(reason.to_string()),
            Backing::Later(_) => Err(NOT_MADE.to_owned()),
        }
    }

    pub fn format(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Result<Option<String>, String> {
        let held = self.held();
        match &held.backing {
            Backing::Map(_) if !args.is_empty() => Err(format!("{NO_FORMATTER} {key} with its arguments")),
            Backing::Map(_) | Backing::Unavailable(_) | Backing::Later(_) => held.get(key),
            Backing::Source(source) => source.format(key, args),
        }
    }

    pub fn text(&self, key: &str) -> TextValue {
        self.text_with(key, &[])
    }

    pub fn text_with(&self, key: &str, args: &[(&str, Arg<'_>)]) -> TextValue {
        match self.format(key, args) {
            Ok(Some(name)) => match Text::new(name.as_str()) {
                Ok(text) => TextValue::Known(text),
                Err(_) => missing("This recording holds a blank localised name."),
            },
            Ok(None) if self.holds_none() => missing(NONE_HELD),
            Ok(None) => Text::new(key).map_or_else(|_| missing(NO_KEY), TextValue::Known),
            Err(why) => match self.elided(key, args) {
                Some(text) => TextValue::Partial { text, reason: Reason::new(why.as_str()).unwrap_or_else(|_| Reason::new("not recorded").expect("fixed reason")), bound: Bound::Partial },
                None => missing(&why),
            },
        }
    }

    pub fn label(&self, key: &str) -> String {
        match self.format(key, &[]) {
            Ok(Some(text)) if !text.trim().is_empty() => text,
            Ok(_) => key.to_owned(),
            Err(_) => self.elided(key, &[]).map_or_else(|| widget_core::missing::DASH.to_owned(), |text| text.as_str().to_owned()),
        }
    }

    fn holds_none(&self) -> bool {
        matches!(&self.held().backing, Backing::Map(entries) if entries.is_empty())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_its_localisation_or_its_key_where_the_localisation_has_no_entry_and_not_recorded_where_none_is_held() {
        let mut names = Names::default();
        assert!(matches!(names.text("zz_carbine"), TextValue::NotRecorded(_)), "a table holding no localisation knows no name, never the key");
        names.insert("zz_carbine", "Zed Carbine");
        assert_eq!(names.text("zz_carbine"), TextValue::Known(Text::new("Zed Carbine").unwrap()));

        assert_eq!(names.text("zz_missing"), TextValue::Known(Text::new("zz_missing").unwrap()), "a key the localisation has no entry for is shown as the key, as the game shows it");
        assert_eq!(names.get("zz_missing"), Ok(None), "a lookup still tells an entry from no entry");

        let empty_key = names.text("");
        assert!(matches!(empty_key, TextValue::NotRecorded(_)), "{empty_key:?}");

        let unavailable = Names::unavailable("localisation withheld");
        let withheld = unavailable.text("zz_carbine");
        assert!(matches!(&withheld, TextValue::NotRecorded(reason) if reason.as_str() == "localisation withheld"), "{withheld:?}");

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

    #[test]
    fn a_label_is_its_localisation_else_its_raw_key_as_the_game_shows_it_and_a_dash_only_without_localisation() {
        let mut names = Names::default();
        names.insert("ZZ_POWER", "Quorl power");
        names.insert("ZZ_BLANK", "  ");
        assert_eq!(names.label("ZZ_POWER"), "Quorl power");
        assert_eq!(names.label("ZZ_SUPPORT"), "ZZ_SUPPORT", "a key the localisation holds no entry for shows its raw id");
        assert_eq!(names.label("ZZ_BLANK"), "ZZ_BLANK", "a blank entry draws its raw id rather than an empty label");
        assert_eq!(Names::unavailable("localisation withheld").label("ZZ_POWER"), widget_core::missing::DASH, "with no localisation recorded the label is not known at all");
        struct Scripted;
        impl NameSource for Scripted {
            fn lookup(&self, _: &str) -> Result<Option<String>, String> {
                Err("localisation ZZ_SCRIPTED holds the scripted expression \"[Root.GetName]\"".to_owned())
            }
            fn elided(&self, _: &str, _: &[(&str, Arg<'_>)]) -> Option<String> {
                Some("\u{2026} power".to_owned())
            }
            fn digest(&self, _: &mut blake3::Hasher) {}
        }
        assert_eq!(Names::with_source(Arc::new(Scripted)).label("ZZ_SCRIPTED"), "\u{2026} power", "the text around a scripted expression, as the name does");
    }

    struct Templates;

    impl NameSource for Templates {
        fn lookup(&self, key: &str) -> Result<Option<String>, String> {
            Ok((key == "ZZ_HELD_BY").then(|| "Held by $WHO$".to_owned()))
        }

        fn format(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Result<Option<String>, String> {
            let Some(template) = self.lookup(key)? else { return Ok(None) };
            match args {
                [("WHO", Arg::Text(who))] => Ok(Some(template.replace("$WHO$", who))),
                _ => Err(format!("{key} takes WHO as text")),
            }
        }

        fn digest(&self, _: &mut blake3::Hasher) {}
    }

    #[test]
    fn a_name_with_arguments_is_whole_partial_with_the_reason_or_not_recorded() {
        let names = Names::with_source(Arc::new(Templates));
        assert_eq!(names.text_with("ZZ_HELD_BY", &[("WHO", Arg::Text("Quorl"))]), TextValue::Known(Text::new("Held by Quorl").unwrap()));
        let refused = names.text_with("ZZ_HELD_BY", &[("WHO", Arg::Int(3))]);
        assert!(matches!(&refused, TextValue::NotRecorded(reason) if reason.as_str().contains("takes WHO")), "{refused:?}");
        assert_eq!(names.text_with("ZZ_ABSENT", &[("WHO", Arg::Text("Quorl"))]), TextValue::Known(Text::new("ZZ_ABSENT").unwrap()), "a template the localisation has no entry for is its key, as the game shows it");
        assert!(matches!(names.text_with("", &[("WHO", Arg::Text("Quorl"))]), TextValue::NotRecorded(_)));

        let mut finished = Names::default();
        finished.insert("ZZ_HELD_BY", "Held by $WHO$");
        let unformatted = finished.text_with("ZZ_HELD_BY", &[("WHO", Arg::Text("Quorl"))]);
        assert!(matches!(&unformatted, TextValue::NotRecorded(reason) if reason.as_str().contains("not templates")), "a finished name is never passed off as the filled template: {unformatted:?}");
        assert_eq!(finished.text_with("ZZ_HELD_BY", &[]), finished.text("ZZ_HELD_BY"));

        struct Plain;
        impl NameSource for Plain {
            fn lookup(&self, _: &str) -> Result<Option<String>, String> {
                Ok(Some("Plain".to_owned()))
            }
            fn digest(&self, _: &mut blake3::Hasher) {}
        }
        struct Scripted;
        impl NameSource for Scripted {
            fn lookup(&self, _: &str) -> Result<Option<String>, String> {
                Err("localisation ZZ_SCRIPTED holds the scripted expression \"[Root.GetName]\"".to_owned())
            }
            fn elided(&self, _: &str, _: &[(&str, Arg<'_>)]) -> Option<String> {
                Some("\u{2026} Carbine".to_owned())
            }
            fn digest(&self, _: &mut blake3::Hasher) {}
        }
        let scripted = Names::with_source(Arc::new(Scripted)).text("ZZ_SCRIPTED");
        assert!(matches!(&scripted, TextValue::Partial { text, reason, .. } if text.as_str() == "\u{2026} Carbine" && reason.as_str().contains("[Root.GetName]")), "the text around a scripted expression shows, partial, never the key: {scripted:?}");
        let plain = Names::with_source(Arc::new(Plain)).text_with("ZZ_HELD_BY", &[("WHO", Arg::Text("Quorl"))]);
        assert!(matches!(&plain, TextValue::NotRecorded(reason) if reason.as_str().contains("cannot fill the template")), "a source without a formatter refuses by name: {plain:?}");
    }
}
