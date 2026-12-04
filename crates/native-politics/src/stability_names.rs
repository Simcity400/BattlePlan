use dataset::Names;
use dataset::definitions::{Definitions, IdeaName, IdeaNameQuery};
use dataset::rows::reason;
use widget_core::{Bound, Text, TextValue};

pub const IDEA: u8 = 1;
pub const COUNTRY_LEADER: u8 = 2;
pub const IDEOLOGY: u8 = 3;
pub const ADVISOR: u8 = 4;
pub const STATIC: u8 = 5;
pub const STATIC_SCALED: u8 = 6;
pub const DYNAMIC_MODIFIER: u8 = 7;
pub const DYNAMIC_MODIFIER_VALUES: u8 = 8;
pub const UNPAIRED: u8 = 0;
pub const TERM: u8 = 9;
pub const REMAINDER: u8 = 10;
pub const CLAMP: u8 = 11;
pub const TOTAL: u8 = 12;
pub const REFUSED_LABEL: u8 = 13;

pub const STABILITY: u8 = 0;
pub const WAR_SUPPORT: u8 = 1;

pub const SPIRIT_PREFIX: &str = "National spirit";
pub const LEADER_PREFIX: &str = "Country leader";
pub const IDEOLOGY_PREFIX: &str = "Ideology";
pub const CLAMP_LABEL: &str = "Limited to the allowed range";
pub const REMAINDER_LABEL: &str = "Other";
pub const TOTAL_LABEL: &str = "Total";
const SPIRIT_KIND: &str = "national_spirit";

pub const UNREADABLE_LABEL: &str = "The game's label for this line could not be read as text when it was recorded";
pub const LEADER_UNRECORDED: &str = "The country leader's character was not recorded";
pub const ADVISOR_UNNAMED: &str = "An advisor is named by the character holding the seat, which was not found in the recording; shown by the idea's key";
pub const SCRIPTED_NAME: &str = "The idea's generated name needs scripted text, which is not read here; shown by the idea's key";
pub const NOT_UTF8: &str = "A recorded key is not valid UTF-8";
pub const UNKNOWN_KIND: &str = "The line's kind is not one the old app named";

const TERMS: [&[(&str, &str)]; 2] = [
    &[("base", "Base value"), ("popularity", "Party popularity"), ("war", "At war"), ("propaganda", "Enemy propaganda"), ("coastalProtection", "Coastal protection"), ("stabilityFactor", "Modifiers")],
    &[
        ("base", "Base value"),
        ("tension", "World tension"),
        ("offensiveWar", "Offensive war"),
        ("defensiveWar", "Defensive war"),
        ("bombing", "Enemy bombing"),
        ("interception", "Air interception"),
        ("heroes", "Heroes killed"),
        ("convoys", "Convoys sunk"),
        ("propaganda", "Enemy propaganda"),
        ("warSupportFactor", "Modifiers"),
    ],
];

pub struct Key<'a> {
    pub kind: u8,
    pub identity: &'a [u8],
    pub identity_id: u32,
    pub secondary: i64,
    pub script: Option<&'a [u8]>,
    pub saved: Option<&'a [u8]>,
}

pub struct Country<'a> {
    pub tag: &'a str,
    pub slot: u32,
    pub appearance: Result<(String, String, String), String>,
}

fn known(text: &str) -> TextValue {
    Text::new(text).map_or_else(|_| TextValue::NotRecorded(reason(NOT_UTF8)), TextValue::Known)
}

fn partial(text: &str, why: &str) -> TextValue {
    match Text::new(text) {
        Ok(text) => TextValue::Partial { text, reason: reason(why), bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason(why)),
    }
}

pub fn localised(names: &Names, key: &str) -> TextValue {
    match names.format(key, &[]) {
        Ok(Some(text)) => known(&text),
        Ok(None) => known(key),
        Err(why) => TextValue::NotRecorded(reason(&why)),
    }
}

fn spelled(bytes: Option<&[u8]>) -> Result<Option<&str>, &'static str> {
    match bytes {
        None | Some([]) => Ok(None),
        Some(bytes) => std::str::from_utf8(bytes).map(Some).map_err(|_| NOT_UTF8),
    }
}

pub fn term_label(measure: u8, term: &str) -> TextValue {
    TERMS[usize::from(measure.min(WAR_SUPPORT))].iter().find(|(id, _)| *id == term).map_or_else(|| known(term), |(_, label)| known(label))
}

pub fn line_kind(kind: u8) -> &'static str {
    match kind {
        IDEA => "idea",
        COUNTRY_LEADER => "countryLeader",
        IDEOLOGY => "ideology",
        ADVISOR => "advisor",
        STATIC => "static",
        STATIC_SCALED => "staticScaled",
        DYNAMIC_MODIFIER => "dynamicModifier",
        DYNAMIC_MODIFIER_VALUES => "dynamicModifierValues",
        _ => "unpaired",
    }
}

pub fn part_id(key: &Key<'_>) -> String {
    let identity = String::from_utf8_lossy(key.identity);
    match key.kind {
        TERM => format!("term:{identity}"),
        REMAINDER => "remainder".to_owned(),
        CLAMP => "clamp".to_owned(),
        TOTAL => "total".to_owned(),
        REFUSED_LABEL => format!("unpaired-refused:{}", key.identity.escape_ascii()),
        UNPAIRED => format!("unpaired:{identity}"),
        kind => {
            let base = format!("line:{}:{identity}:{}:{}", line_kind(kind), key.identity_id, key.secondary);
            let character = matches!(kind, ADVISOR | COUNTRY_LEADER).then_some((key.script, key.saved)).filter(|(script, saved)| script.is_some() || saved.is_some());
            match character {
                Some((script, saved)) => format!("{base}:{}:{}", String::from_utf8_lossy(script.unwrap_or_default()), String::from_utf8_lossy(saved.unwrap_or_default())),
                None => base,
            }
        }
    }
}

fn character_name(names: &Names, definitions: &Definitions, script: &str) -> TextValue {
    match definitions.character_info(script) {
        Ok(Some(info)) => match info.name_key {
            Ok(Some(key)) => localised(names, &key),
            Ok(None) => localised(names, script),
            Err(why) => partial(script, &why),
        },
        Ok(None) => localised(names, script),
        Err(why) => partial(script, &why),
    }
}

fn recorded_character(names: &Names, definitions: &Definitions, key: &Key<'_>) -> Option<TextValue> {
    match (spelled(key.saved), spelled(key.script)) {
        (Err(why), _) | (_, Err(why)) => Some(TextValue::NotRecorded(reason(why))),
        (Ok(Some(saved)), _) => Some(localised(names, saved)),
        (Ok(None), Ok(Some(script))) => Some(character_name(names, definitions, script)),
        (Ok(None), Ok(None)) => None,
    }
}

fn idea_name(names: &Names, definitions: &Definitions, token: &str, country: &Country<'_>) -> TextValue {
    match definitions.idea(token) {
        Ok(Some(idea)) => match idea.name_key.as_deref() {
            Some(key) => localised(names, key),
            None => match &country.appearance {
                Ok((cosmetic, name_tag, original)) => {
                    let query = IdeaNameQuery { token, tag: country.tag, slot: country.slot, cosmetic_tag: cosmetic, name_tag, original_or_own_tag: original, civil_war: None };
                    match definitions.idea_name(query) {
                        Ok(Some(IdeaName::Key(key))) => localised(names, &key),
                        Ok(Some(IdeaName::Generated(text))) if !text.contains('[') => known(&text),
                        Ok(Some(IdeaName::Generated(_))) => partial(token, SCRIPTED_NAME),
                        Ok(None) => localised(names, token),
                        Err(why) => partial(token, &why),
                    }
                }
                Err(why) => partial(token, why),
            },
        },
        Ok(None) | Err(_) => localised(names, token),
    }
}

fn idea_group(names: &Names, definitions: &Definitions, token: &str) -> Option<TextValue> {
    let idea = definitions.idea(token).ok()??;
    if idea.slot.is_empty() {
        return None;
    }
    match definitions.idea_category_info(&idea.slot) {
        Ok(Some(category)) if category.token == idea.slot => (category.kind.as_deref() == Some(SPIRIT_KIND)).then(|| known(SPIRIT_PREFIX)),
        Ok(_) => Some(localised(names, &idea.slot)),
        Err(_) => None,
    }
}

fn prefixed(prefix: Option<TextValue>, name: TextValue) -> TextValue {
    let Some(prefix) = prefix.as_ref().and_then(TextValue::text) else { return name };
    match name {
        TextValue::Known(text) => known(&format!("{}: {}", prefix.as_str(), text.as_str())),
        TextValue::Partial { text, reason, bound } => match Text::new(format!("{}: {}", prefix.as_str(), text.as_str())) {
            Ok(text) => TextValue::Partial { text, reason, bound },
            Err(_) => TextValue::NotRecorded(reason),
        },
        other => other,
    }
}

pub fn part_name(names: &Names, definitions: &Definitions, measure: u8, key: &Key<'_>, country: &Country<'_>) -> TextValue {
    let identity = match std::str::from_utf8(key.identity) {
        Ok(identity) => identity,
        Err(_) if key.kind == REFUSED_LABEL => "",
        Err(_) => return TextValue::NotRecorded(reason(NOT_UTF8)),
    };
    match key.kind {
        TERM => term_label(measure, identity),
        REMAINDER => known(REMAINDER_LABEL),
        CLAMP => known(CLAMP_LABEL),
        TOTAL => known(TOTAL_LABEL),
        UNPAIRED => known(identity),
        REFUSED_LABEL => TextValue::NotRecorded(reason(UNREADABLE_LABEL)),
        IDEA => prefixed(idea_group(names, definitions, identity), idea_name(names, definitions, identity, country)),
        ADVISOR => {
            let role = definitions.advisor_character(identity).ok().flatten();
            let name = recorded_character(names, definitions, key)
                .or_else(|| role.as_ref().map(|role| character_name(names, definitions, &role.character)))
                .unwrap_or_else(|| partial(identity, ADVISOR_UNNAMED));
            prefixed(role.map(|role| localised(names, &role.slot)), name)
        }
        COUNTRY_LEADER => prefixed(Some(known(LEADER_PREFIX)), recorded_character(names, definitions, key).unwrap_or_else(|| TextValue::NotRecorded(reason(LEADER_UNRECORDED)))),
        IDEOLOGY => prefixed(Some(known(IDEOLOGY_PREFIX)), localised(names, identity)),
        STATIC | STATIC_SCALED | DYNAMIC_MODIFIER | DYNAMIC_MODIFIER_VALUES => localised(names, identity),
        _ => partial(identity, UNKNOWN_KIND),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dataset::definitions::{AdvisorRole, CharacterInfo, Decision, DefinitionSource, Focus, Goal, Hasher, Idea, IdeaCategory, LeaderTrait, Operation, TokenOf};
    use std::sync::Arc;

    struct Content;

    impl DefinitionSource for Content {
        fn idea(&self, token: &str) -> Result<Option<Idea>, String> {
            let idea = |name_key: Option<&str>, slot: &str| Ok(Some(Idea { name_key: name_key.map(str::to_owned), law: false, slot: slot.to_owned() }));
            match token {
                "zz_spirit" => idea(Some("zz_spirit_name"), "zz_country"),
                "zz_law" => idea(None, "zz_slot_law"),
                "zz_loose" => idea(None, ""),
                _ => Ok(None),
            }
        }

        fn idea_category(&self, _slot: &str) -> Result<Option<String>, String> {
            Ok(None)
        }

        fn idea_category_info(&self, name: &str) -> Result<Option<IdeaCategory>, String> {
            let category = |token: &str, kind: Option<&str>| Ok(Some(IdeaCategory { token: token.to_owned(), kind: kind.map(str::to_owned), hidden: false, politics_tab: true, slots: Vec::new() }));
            match name {
                "zz_country" => category("zz_country", Some("national_spirit")),
                "zz_slot_law" => category("zz_cat_law", None),
                _ => Ok(None),
            }
        }

        fn idea_name(&self, query: IdeaNameQuery<'_>) -> Result<Option<IdeaName>, String> {
            Ok(Some(IdeaName::Key(format!("{}_{}", query.tag, query.token))))
        }

        fn advisor_character(&self, idea_token: &str) -> Result<Option<AdvisorRole>, String> {
            Ok((idea_token == "zz_adv").then(|| AdvisorRole { character: "zz_char".to_owned(), slot: "zz_seat".to_owned() }))
        }

        fn character_info(&self, script_token: &str) -> Result<Option<CharacterInfo>, String> {
            Ok((script_token == "zz_char").then(|| CharacterInfo { name_key: Ok(Some("zz_char_name".to_owned())), small_portrait: Ok(None) }))
        }

        fn decision(&self, _token: &str) -> Result<Option<Decision>, String> {
            Ok(None)
        }

        fn focus(&self, _token: &str) -> Result<Option<Focus>, String> {
            Ok(None)
        }

        fn faction_template(&self, _template: &str, _token_of: &mut TokenOf<'_>) -> Result<Option<String>, String> {
            Ok(None)
        }

        fn faction_goal(&self, _goal: &str, _token_of: &mut TokenOf<'_>) -> Result<Option<Goal>, String> {
            Ok(None)
        }

        fn leader_trait(&self, _ordinal: u32) -> Result<Option<LeaderTrait>, String> {
            Ok(None)
        }

        fn operation(&self, _token: &str) -> Result<Option<Operation>, String> {
            Ok(None)
        }

        fn digest(&self, _hash: &mut Hasher) {}
    }

    fn key<'a>(kind: u8, identity: &'a [u8], saved: Option<&'a [u8]>, script: Option<&'a [u8]>) -> Key<'a> {
        Key { kind, identity, identity_id: 7, secondary: 0, script, saved }
    }

    fn shown(value: &TextValue) -> String {
        match value {
            TextValue::Known(text) | TextValue::Partial { text, .. } => text.as_str().to_owned(),
            _ => "—".to_owned(),
        }
    }

    #[test]
    fn each_part_is_named_by_the_old_rule_from_the_recordings_content_and_a_key_without_an_entry_shows_itself() {
        let mut names = Names::default();
        for (key, text) in [("zz_spirit_name", "Calm Minds"), ("zz_slot_law", "Drill Law"), ("ZZA_zz_law", "Zedland Drill"), ("zz_seat", "Army Chief"), ("zz_char_name", "Ada Vane"), ("zz_saved", "Lena Holt"), ("zz_ideology", "Calm Way")] {
            names.insert(key, text);
        }
        let definitions = Definitions::with_source(Arc::new(Content));
        let country = Country { tag: "ZZA", slot: 7, appearance: Ok((String::new(), String::new(), "ZZA".to_owned())) };
        let name = |measure: u8, key: Key<'_>| shown(&part_name(&names, &definitions, measure, &key, &country));
        assert_eq!(name(STABILITY, key(IDEA, b"zz_spirit", None, None)), "National spirit: Calm Minds", "an idea of a national_spirit category, by its own name key");
        assert_eq!(name(STABILITY, key(IDEA, b"zz_law", None, None)), "Drill Law: Zedland Drill", "an idea in a slot takes the slot's name, and the country's name for it");
        assert_eq!(name(STABILITY, key(IDEA, b"zz_unknown", None, None)), "zz_unknown", "an idea the content does not define, with no localisation, shows its key");
        assert_eq!(name(STABILITY, key(ADVISOR, b"zz_adv", None, None)), "Army Chief: Ada Vane", "an advisor without a recorded name is the role's character, under the seat's name");
        assert_eq!(name(STABILITY, key(ADVISOR, b"zz_adv", Some(b"zz_saved"), Some(b"zz_char"))), "Army Chief: Lena Holt", "the recorded saved name comes first");
        assert_eq!(name(STABILITY, key(COUNTRY_LEADER, b"", None, Some(b"zz_nobody"))), "Country leader: zz_nobody", "a leader whose character has no name entry shows the script key");
        assert_eq!(name(STABILITY, key(COUNTRY_LEADER, b"", None, None)), "—", "a leader whose character was not recorded is a dash");
        assert_eq!(name(STABILITY, key(IDEOLOGY, b"zz_ideology", None, None)), "Ideology: Calm Way");
        assert_eq!(name(STABILITY, key(DYNAMIC_MODIFIER, b"zz_dynamic", None, None)), "zz_dynamic", "a modifier with no localisation entry shows its key");
        assert_eq!(name(STABILITY, key(UNPAIRED, b"Mystery bonus", None, None)), "Mystery bonus", "an unpaired line is its recorded text");
        assert_eq!(name(STABILITY, key(REFUSED_LABEL, &[0xff, 0xfe], None, None)), "—", "a label the recorder could not read as text is a dash");
        assert_eq!(name(STABILITY, key(TERM, b"popularity", None, None)), "Party popularity");
        assert_eq!(name(WAR_SUPPORT, key(TERM, b"convoys", None, None)), "Convoys sunk");
        assert_eq!(name(WAR_SUPPORT, key(TERM, b"zz_new_term", None, None)), "zz_new_term", "a term the old app had no label for shows its id");
        assert_eq!([CLAMP, REMAINDER, TOTAL].map(|kind| name(STABILITY, key(kind, b"", None, None))), [CLAMP_LABEL, REMAINDER_LABEL, TOTAL_LABEL]);
        assert_eq!(part_id(&key(ADVISOR, b"zz_adv", Some(b"zz_saved"), Some(b"zz_char"))), "line:advisor:zz_adv:7:0:zz_char:zz_saved", "the old app's part id, character included");
        assert_eq!(part_id(&key(TERM, b"base", None, None)), "term:base");
    }
}
