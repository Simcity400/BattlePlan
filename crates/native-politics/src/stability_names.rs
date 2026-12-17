use dataset::Names;
use dataset::definitions::{Definitions, IdeaName, IdeaNameQuery};
use dataset::rows::reason;
use widget_data::{Bound, Text, TextValue};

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
pub const CLAMP_LABEL: &str = "Range Limit";
pub const REMAINDER_LABEL: &str = "Other";
pub const TOTAL_LABEL: &str = "Total";
const SPIRIT_KIND: &str = "national_spirit";

pub const UNREADABLE_LABEL: &str = "The game's label for this line could not be read as text when it was recorded";
pub const LEADER_UNRECORDED: &str = "The country leader's character was not recorded";
pub const ADVISOR_UNNAMED: &str = "The character in this advisor seat was not found in the recording, so the idea's game name is shown";
pub const SCRIPTED_NAME: &str = "This idea's name is made by the game's scripts, which are not read here, so its game name is shown";
pub const NOT_UTF8: &str = "This name could not be read from the recording";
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
    names.text(key)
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

pub(crate) fn character_name(names: &Names, definitions: &Definitions, script: &str) -> TextValue {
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
