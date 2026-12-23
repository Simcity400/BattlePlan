use std::io;
use std::sync::Arc;

use dataset::Names;
use dataset::definitions::Definitions;
use dataset::keyed::NameKey;
use dataset::rows::reason;
use game_model::division_career::{experience_level, experience_level_key, normalized_experience};
use replay_data::rows::NameOperands;
use widget_data::{Art, Bound, Fixed, Text, TextValue, Value};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArmyName {
    Resolved(Result<String, String>),
    Group { group: Vec<u8>, order: i32, ordered: bool },
}

const ARMY_KNOWN: u8 = 0;
const ARMY_REFUSED: u8 = 1;
const ARMY_GROUP: u8 = 2;

impl ArmyName {
    pub fn key(&self) -> NameKey {
        match self {
            ArmyName::Resolved(Ok(name)) => NameKey::List(vec![NameKey::Code(ARMY_KNOWN), NameKey::Recorded(Arc::from(name.as_str()))]),
            ArmyName::Resolved(Err(why)) => NameKey::List(vec![NameKey::Code(ARMY_REFUSED), NameKey::Recorded(Arc::from(why.as_str()))]),
            ArmyName::Group { group, order, ordered } => {
                NameKey::List(vec![NameKey::Code(ARMY_GROUP), NameKey::Bytes(group.as_slice().into()), NameKey::Id(u64::from(*order as u32)), NameKey::Code(u8::from(*ordered))])
            }
        }
    }

    pub fn of_key(key: &NameKey) -> Option<ArmyName> {
        Some(match key.list() {
            [NameKey::Code(ARMY_KNOWN), NameKey::Recorded(name)] => ArmyName::Resolved(Ok(name.to_string())),
            [NameKey::Code(ARMY_REFUSED), NameKey::Recorded(why)] => ArmyName::Resolved(Err(why.to_string())),
            [NameKey::Code(ARMY_GROUP), NameKey::Bytes(group), NameKey::Id(order), NameKey::Code(ordered)] => {
                ArmyName::Group { group: group.to_vec(), order: u32::try_from(*order).ok()? as i32, ordered: *ordered != 0 }
            }
            _ => return None,
        })
    }
}

pub(crate) fn army_name_of(division: u64, raw_name: Option<io::Result<Option<Vec<u8>>>>, raw_naming: Option<io::Result<Option<NameOperands>>>) -> ArmyName {
    ArmyName::Resolved(match raw_name {
        Some(Ok(Some(bytes))) => decode_non_empty(&bytes, "Division cached name"),
        Some(Ok(None)) => Err(format!("Name of division status unavailable for division {division}: guarded read or name arena refusal")),
        Some(Err(_)) => Err("This division's name could not be read from the recording".to_owned()),
        None => match raw_naming {
            Some(Ok(Some(naming))) => {
                if !naming.custom.is_empty() && (naming.programmatic == 0 || naming.group.is_empty()) {
                    return ArmyName::Resolved(decode_non_empty(&naming.custom, "Custom division name"));
                }
                if naming.kind != 0 {
                    return ArmyName::Resolved(Err(format!("name type {} is not an Army naming form", naming.kind)));
                }
                return ArmyName::Group { group: naming.group, order: naming.order, ordered: naming.ordered != 0 };
            }
            Some(Ok(None)) => Err(format!("Naming of division status unavailable for division {division}: guarded read or arena shortage")),
            Some(Err(_)) => Err("This division's name could not be read from the recording".to_owned()),
            None => Err("Division name and naming operands were not recorded".to_owned()),
        },
    })
}

pub fn army_name(definitions: &Definitions, name: ArmyName) -> Result<String, String> {
    match name {
        ArmyName::Resolved(resolved) => resolved,
        ArmyName::Group { group, order, ordered } => {
            let resolved = definitions.division_name_group(&group, order, ordered)?;
            check_non_blank(resolved, "Generated division name")
        }
    }
}

pub(crate) fn resolve_army_name(
    division: u64,
    raw_name: Option<io::Result<Option<Vec<u8>>>>,
    raw_naming: Option<io::Result<Option<NameOperands>>>,
    definitions: &Definitions,
) -> Result<String, String> {
    army_name(definitions, army_name_of(division, raw_name, raw_naming))
}

pub(crate) fn resolve_training_name(
    custom: &[u8],
    programmatic: bool,
    group: Result<Option<&[u8]>, &str>,
    order: i32,
    historical: bool,
    definitions: &Definitions,
) -> Result<String, String> {
    let generated = |group: &[u8]| definitions.division_name_group(group, order, historical).and_then(|name| check_non_blank(name, "Generated division name"));
    match (custom.is_empty(), group) {
        (false, Ok(Some(group))) if programmatic => generated(group).or_else(|_| decode_non_empty(custom, "Division name")),
        (false, Err(why)) if programmatic => Err(why.to_owned()),
        (false, _) => decode_non_empty(custom, "Division name"),
        (true, Ok(Some(group))) => generated(group),
        (true, Ok(None)) => Err("The template's name group was not read".to_owned()),
        (true, Err(why)) => Err(why.to_owned()),
    }
}

pub(crate) fn text_or_partial(resolved: Result<String, String>, fallback: impl FnOnce() -> Option<String>) -> TextValue {
    match resolved {
        Ok(name) => match Text::new(name) {
            Ok(valid) => TextValue::Known(valid),
            Err(_) => TextValue::NotRecorded(reason("Division name is blank")),
        },
        Err(why) => match fallback().and_then(|text| Text::new(text).ok()) {
            Some(text) => TextValue::Partial { text, reason: reason(&why), bound: Bound::Partial },
            None => TextValue::NotRecorded(reason(&why)),
        },
    }
}

pub(crate) fn resolve_medal_art(definitions: &Definitions, ordinal: Option<i32>, token: &str, short: &str) -> Result<Art, String> {
    let ordinal = ordinal.ok_or_else(|| "The award's medal definition was not recorded".to_owned())?;
    match definitions.medal(ordinal, token)? {
        Some(medal) => match medal.icon {
            Some(sprite) if !sprite.is_empty() => Ok(dataset::art::sprite_frame(&sprite, medal.frame, short)),
            _ => Err("The medal's definition names no icon".to_owned()),
        },
        None => Err(format!("medal {token} definition {ordinal} is absent from recorded content")),
    }
}

pub type Thresholds = Result<Vec<i64>, String>;

pub fn experience_thresholds(definitions: &Definitions) -> Thresholds {
    definitions.define_fixed5_array("NMilitary", "UNIT_EXP_LEVELS")
}

pub fn graded_experience(experience_raw: Result<i64, String>, manpower: Result<i32, String>, thresholds: &Thresholds) -> Result<(Value, Result<i32, String>), String> {
    let normalized = normalized_experience(experience_raw?, manpower?);
    let experience = Fixed::new(i128::from(normalized), 5).map_or_else(|_| Value::NotRecorded(reason("Division experience is out of range")), Value::known);
    let level = thresholds.as_ref().map_err(Clone::clone).and_then(|thresholds| experience_level(thresholds, normalized));
    Ok((experience, level))
}

pub fn level_value(level: &Result<i32, String>) -> Value {
    level.as_ref().map_or_else(|why| Value::NotRecorded(reason(why)), |&level| Value::known(Fixed::integer(i128::from(level))))
}

pub fn resolve_experience(
    experience_raw: Result<i64, String>,
    manpower: Result<i32, String>,
    definitions: &Definitions,
    names: &Names,
) -> (Value, Value, TextValue) {
    match graded_experience(experience_raw, manpower, &experience_thresholds(definitions)) {
        Ok((experience, level)) => {
            let name = level.as_ref().map_or_else(|why| TextValue::NotRecorded(reason(why)), |&level| names.text(&experience_level_key(level)));
            (experience, level_value(&level), name)
        }
        Err(why) => {
            let why = reason(&why);
            (Value::NotRecorded(why.clone()), Value::NotRecorded(why.clone()), TextValue::NotRecorded(why))
        }
    }
}

fn decode_non_empty(bytes: &[u8], what: &str) -> Result<String, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| format!("{what} is not valid UTF-8 text"))?;
    check_non_blank(text.to_owned(), what)
}

fn check_non_blank(text: String, what: &str) -> Result<String, String> {
    if text.trim().is_empty() {
        return Err(format!("{what} is empty"));
    }
    Ok(text)
}
