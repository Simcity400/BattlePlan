use std::sync::Arc;

use content_reader_localisation::localisation::{self, Argument, Localisation, View};
use dataset::{Arg, Looked, NameSource, Names};

struct Recorded(Arc<Localisation>);

fn arguments<'a>(args: &[(&'a str, Arg<'a>)]) -> Vec<(&'a str, Argument<'a>)> {
    args.iter()
        .map(|&(name, arg)| {
            let arg = match arg {
                Arg::Text(text) => Argument::Text(text),
                Arg::Int(value) => Argument::Int32(value),
                Arg::Fixed5(value) => Argument::Fixed5(value),
            };
            (name, arg)
        })
        .collect()
}

fn is_plain_localisation(raw: &str) -> bool {
    raw.len() <= 512
        && !raw
            .as_bytes()
            .iter()
            .any(|&b| matches!(b, 0 | b'$' | b'[' | 0x11 | 0x12 | 0x13 | 0x14 | 0x1a))
}

impl Recorded {
    fn unlocalised_script<'k>(&self, key: &'k str) -> Option<&'k str> {
        (self.0.get(key).is_none() && self.0.withheld(key).is_none() && localisation::scripted(key, View::Scripted, false).is_err()).then_some(key)
    }
}

impl NameSource for Recorded {
    fn lookup(&self, key: &str) -> Result<Option<String>, String> {
        self.format(key, &[])
    }

    fn withheld(&self, key: &str) -> Option<String> {
        self.withheld_with(key, &[])
    }

    fn present(&self, key: &str) -> Option<bool> {
        Some(self.0.get(key).is_some())
    }

    fn holds(&self, key: &str) -> bool {
        self.0.defines(key)
    }

    fn requires_argument(&self, key: &str, name: &str, args: &[(&str, Arg<'_>)]) -> Option<bool> {
        let supplied: Vec<_> = arguments(args).into_iter().filter(|(supplied, _)| *supplied != name).collect();
        Some(self.0.localise_with_deferred(key.as_bytes(), &supplied, &[name]).is_err())
    }

    fn withheld_with(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Option<String> {
        if let Some(why) = self.0.withheld(key) {
            return Some(why.to_owned());
        }
        if !self.0.withholds_any() || self.0.get(key).is_none() {
            return None;
        }
        match self.0.localise_with(key.as_bytes(), &arguments(args)) {
            Err(localisation::Unlocalised { cause: localisation::Cause::Withheld(why), .. }) => Some(why),
            _ => None,
        }
    }

    fn format(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Result<Option<String>, String> {
        let Some(raw) = self.0.get(key) else {
            if !key.as_bytes().contains(&b'[') {
                return Ok(None);
            }
            return match localisation::scripted(key, View::Scripted, false) {
                Ok(_) => Ok(None),
                Err(why) => Err(format!("the text {key:?} holds {why}")),
            };
        };
        if args.is_empty() && !key.is_empty() && !key.as_bytes().contains(&0) && is_plain_localisation(raw) {
            return Ok(Some(raw.to_owned()));
        }
        localisation::localised_with(&self.0, key, &arguments(args), View::Scripted).map(Some)
    }

    fn elided(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Option<String> {
        if let Some(text) = self.unlocalised_script(key) {
            return localisation::elide_scripted(text);
        }
        let text = localisation::localised_with(&self.0, key, &arguments(args), View::Plain).ok()?;
        localisation::elide_scripted(&text)
    }

    fn scripted(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Option<String> {
        if let Some(text) = self.unlocalised_script(key) {
            return Some(text.to_owned());
        }
        self.0.get(key)?;
        let text = self.0.localise_with_fallbacks(key.as_bytes(), &arguments(args)).0.ok()?;
        localisation::scripted(&text, View::Scripted, false).is_err().then_some(text)
    }

    fn look_with(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Looked {
        let Some(raw) = self.0.get(key) else {
            if key.as_bytes().contains(&b'[') && localisation::scripted(key, View::Scripted, false).is_err() {
                return Looked::Scripted(key.to_owned());
            }
            return Looked::Plain(None);
        };
        if args.is_empty() && !key.is_empty() && !key.as_bytes().contains(&0) && is_plain_localisation(raw) {
            return Looked::Plain(Some(raw.to_owned()));
        }
        let text = match self.0.localise_with_fallbacks(key.as_bytes(), &arguments(args)).0 {
            Ok(text) => text,
            Err(why) => return Looked::Failed(why.to_string()),
        };
        match localisation::scripted(&text, View::Scripted, false) {
            Ok((shown, _)) => match localisation::plain_text(&shown) {
                Ok(plain) => Looked::Plain(Some(plain)),
                Err(why) => Looked::Failed(format!("localisation {key} holds {why}")),
            },
            Err(_) => Looked::Scripted(text),
        }
    }

    fn digest(&self, hash: &mut blake3::Hasher) {
        hash.update(&(self.0.len() as u64).to_le_bytes());
        self.0.for_each_uncached(|key, value| {
            hash.update(&(key.len() as u64).to_le_bytes());
            hash.update(key.as_bytes());
            hash.update(&(value.len() as u64).to_le_bytes());
            hash.update(value.as_bytes());
        });
    }
}

pub fn recorded(localisation: Arc<Localisation>) -> Names {
    if localisation.is_empty() {
        return Names::unavailable("This recording holds no localisation in its language");
    }
    Names::with_source(Arc::new(Recorded(localisation)))
}
