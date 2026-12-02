use std::io;

use dataset::Names;
use dataset::definitions::Definitions;
use dataset::rows::reason;
use game_model::division_career::{experience_level, experience_level_key, normalized_experience};
use replay_data::rows::NameOperands;
use widget_core::{Art, Bound, Fixed, Text, TextValue, Value};

pub const SCRIPTED: &str = "This division's name is scripted text, which a table does not evaluate";

pub fn resolve_army_name(
    division: u64,
    raw_name: Option<io::Result<Option<Vec<u8>>>>,
    raw_naming: Option<io::Result<Option<NameOperands>>>,
    definitions: &Definitions,
) -> Result<String, String> {
    match raw_name {
        Some(Ok(Some(bytes))) => decode_non_empty(&bytes, "Division cached name"),
        Some(Ok(None)) => Err(format!("Name of division status unavailable for division {division}: guarded read or name arena refusal")),
        Some(Err(err)) => Err(format!("Division name failed to decode: {err}")),
        None => match raw_naming {
            Some(Ok(Some(naming))) => {
                if !naming.custom.is_empty() && (naming.programmatic == 0 || naming.group.is_empty()) {
                    if naming.programmatic != 0 {
                        return Err(SCRIPTED.to_owned());
                    }
                    return decode_non_empty(&naming.custom, "Custom division name");
                }
                if naming.kind != 0 {
                    return Err(format!("name type {} is not an Army naming form", naming.kind));
                }
                let resolved = definitions.division_name_group(&naming.group, naming.order, naming.ordered != 0)?;
                check_non_blank(resolved, "Generated division name")
            }
            Some(Ok(None)) => Err(format!("Naming of division status unavailable for division {division}: guarded read or arena shortage")),
            Some(Err(err)) => Err(format!("Division naming operands failed to decode: {err}")),
            None => Err("Division name and naming operands were not recorded".to_owned()),
        },
    }
}

pub fn resolve_training_name(
    custom: &[u8],
    programmatic: bool,
    group: Option<&[u8]>,
    order: i32,
    historical: bool,
    definitions: &Definitions,
) -> Result<String, String> {
    if !custom.is_empty() {
        if programmatic {
            return Err(SCRIPTED.to_owned());
        }
        return decode_non_empty(custom, "Division name");
    }
    let group = group.ok_or_else(|| "The template's name group was not read".to_owned())?;
    let resolved = definitions.division_name_group(group, order, historical)?;
    check_non_blank(resolved, "Generated division name")
}

pub fn text_or_partial(resolved: Result<String, String>, fallback: impl FnOnce() -> Option<String>) -> TextValue {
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

pub fn resolve_medal_art(definitions: &Definitions, ordinal: Option<i32>, token: &str, short: &str) -> Result<Art, String> {
    let ordinal = ordinal.ok_or_else(|| "The award's medal definition was not recorded".to_owned())?;
    match definitions.medal(ordinal, token)? {
        Some(medal) => match medal.icon {
            Some(sprite) if !sprite.is_empty() => Ok(dataset::art::sprite_frame(&sprite, medal.frame, short)),
            _ => Err("The medal's definition names no icon".to_owned()),
        },
        None => Err(format!("medal {token} definition {ordinal} is absent from recorded content")),
    }
}

pub fn resolve_experience(
    experience_raw: Result<i64, String>,
    manpower: Result<i32, String>,
    definitions: &Definitions,
    names: &Names,
) -> (Value, Value, TextValue) {
    let raw = match experience_raw {
        Ok(raw) => raw,
        Err(why) => {
            let r = reason(&why);
            return (Value::NotRecorded(r.clone()), Value::NotRecorded(r.clone()), TextValue::NotRecorded(r));
        }
    };
    let men = match manpower {
        Ok(men) => men,
        Err(why) => {
            let r = reason(&why);
            return (Value::NotRecorded(r.clone()), Value::NotRecorded(r.clone()), TextValue::NotRecorded(r));
        }
    };
    let normalized = normalized_experience(raw, men);
    let xp_value = Fixed::new(i128::from(normalized), 5)
        .map_or_else(|_| Value::NotRecorded(reason("Division experience is out of range")), Value::known);
    match definitions.define_fixed5_array("NMilitary", "UNIT_EXP_LEVELS") {
        Ok(thresholds) => match experience_level(&thresholds, normalized) {
            Ok(level) => (xp_value, Value::known(Fixed::integer(i128::from(level))), names.text(&experience_level_key(level))),
            Err(why) => {
                let r = reason(&why);
                (xp_value, Value::NotRecorded(r.clone()), TextValue::NotRecorded(r))
            }
        },
        Err(why) => {
            let r = reason(&why);
            (xp_value, Value::NotRecorded(r.clone()), TextValue::NotRecorded(r))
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
