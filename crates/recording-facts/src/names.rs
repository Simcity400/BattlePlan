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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use content_reader_localisation::localisation::Localisation;
    use dataset::Arg;

    #[test]
    fn a_proven_text_naming_a_withheld_one_is_withheld_too() {
        let localisation: Localisation = [("GER_infantry_equipment".to_owned(), "$UTILITY$ rifles".to_owned()), ("infantry_equipment".to_owned(), "Rifles".to_owned())].into_iter().collect();
        let names = super::recorded(Arc::new(localisation.withholding("UTILITY", "the text UTILITY is withheld: mod Utility defines it")));
        assert!(names.is_withheld("GER_infantry_equipment"), "a text whose expansion reaches a withheld one is withheld");
        assert!(names.has("GER_infantry_equipment"), "and it is chosen over the generic name");
        assert!(!names.is_withheld("infantry_equipment"));
        let aces: Localisation = [("ACE_NAME".to_owned(), "$NAME$ the Ace".to_owned())].into_iter().collect();
        let names = super::recorded(Arc::new(aces.withholding("NAME", "the text NAME is withheld: mod Utility defines it")));
        assert_eq!(
            names.format("ACE_NAME", &[("NAME", Arg::Text("Hans"))]),
            Ok(Some("Hans the Ace".to_owned())),
            "a supplied argument answers before a withheld key of the same name"
        );
        assert!(names.format("ACE_NAME", &[]).is_err());
        assert!(names.requires_argument("ACE_NAME", "NAME", &[]), "an argument the template takes is known before expansion");
        assert!(!names.requires_argument("ACE_NAME", "PROVINCE", &[]));
        let titles: Localisation = [("TITLE".to_owned(), "$SUBJECT$ fought".to_owned()), ("SUBJECT".to_owned(), "near $PROVINCE$".to_owned())].into_iter().collect();
        let names = super::recorded(Arc::new(titles));
        assert!(!names.requires_argument("TITLE", "PROVINCE", &[("SUBJECT", Arg::Text("1st Division"))]), "a supplied argument is never followed into a key of the same name");
        assert!(names.requires_argument("TITLE", "PROVINCE", &[]));
    }

    #[test]
    fn a_table_whose_every_text_is_withheld_keeps_each_reason() {
        let localisation = Localisation::default().withholding("GER", "the text GER is withheld: mod Translation defines it");
        let names = super::recorded(Arc::new(localisation));
        assert!(names.get("GER").unwrap_err().contains("Translation"));
        assert_eq!(names.label("GER"), dataset::WITHHELD_LABEL);
        let shown = format!("{:?}", names.text("GER"));
        assert!(shown.contains("NotRecorded") && shown.contains("Translation"), "{shown}");
    }

    #[test]
    fn recorded_names_fill_a_template_through_the_recorded_formatter() {
        let localisation: Localisation = [
            ("ZZ_HELD_BY".to_owned(), "Held by $WHO$".to_owned()),
            ("ZZ_COUNTED".to_owned(), "$NUM$ quills".to_owned()),
            ("ZZ_SCRIPTED".to_owned(), "[Root.GetName] quills".to_owned()),
        ]
        .into_iter()
        .collect();
        let names = super::recorded(Arc::new(localisation));
        assert_eq!(names.format("ZZ_HELD_BY", &[("WHO", Arg::Text("Quorl"))]), Ok(Some("Held by Quorl".to_owned())));
        assert_eq!(names.format("ZZ_COUNTED", &[("NUM", Arg::Int(7))]), Ok(Some("7 quills".to_owned())));
        assert_eq!(names.format("ZZ_ABSENT", &[("WHO", Arg::Text("Quorl"))]), Ok(None));
        let scripted = names.format("ZZ_SCRIPTED", &[]).unwrap_err();
        assert!(scripted.contains("[Root.GetName]"), "a scripted expression is refused by name: {scripted}");
        assert!(names.is_scripted("ZZ_SCRIPTED") && !names.is_scripted("ZZ_COUNTED") && !names.is_scripted("ZZ_ABSENT"), "a scripted entry is handed to the evaluator whole");
    }

    #[test]
    fn a_recorded_name_is_its_entry_or_its_key_even_in_a_recording_without_localisation() {
        use widget_core::{Text, TextValue};
        let localisation: Localisation = [("zz_carbine".to_owned(), "Zed Carbine".to_owned())].into_iter().collect();
        let names = super::recorded(Arc::new(localisation));
        assert_eq!(names.text("zz_carbine"), TextValue::Known(Text::new("Zed Carbine").unwrap()));
        assert_eq!(names.text("zz_focus_without_entry"), TextValue::Known(Text::new("zz_focus_without_entry").unwrap()), "no entry shows the key, as the game does");
        assert!(matches!(names.text(""), TextValue::NotRecorded(_)), "a key that is not recorded is not known");
        let literal = " [From.Getname] cored [?EVENT_marked_states] states to [From.From.Owner.Getname]";
        assert!(names.is_scripted(literal), "a key with no entry is shown as the game shows it: the key's own text, expanded in the scope it is shown in");
        let TextValue::Partial { text, .. } = names.text(literal) else { panic!("outside a scope its expressions are not recorded: {:?}", names.text(literal)) };
        assert_eq!(text.as_str(), "\u{2039}name\u{203a} cored \u{2039}value\u{203a} states to \u{2039}name\u{203a}", "each expression is a token naming what the recording lacks, never shown raw");
        use scene_marks::{Part, Unrecorded};
        let kinds: Vec<Unrecorded> = scene_marks::parts(text.as_str()).into_iter().filter_map(|part| if let Part::Unrecorded(kind) = part { Some(kind) } else { None }).collect();
        assert_eq!(kinds, [Unrecorded::Name, Unrecorded::Value, Unrecorded::Name], "and every token is one the app draws as a pill");
        assert_eq!(names.text("zz plain words"), TextValue::Known(Text::new("zz plain words").unwrap()), "a key without an expression still shows as itself");
        let none = super::recorded(Arc::new(Localisation::default()));
        assert!(matches!(none.text("zz_carbine"), TextValue::Partial { text, .. } if text.as_str() == "zz_carbine"), "a recording holding no localisation shows the key, as the game does, saying why");
    }
}