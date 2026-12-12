use std::sync::Arc;

use widget_data::{Bound, Text, TextValue};

use crate::definitions::{Definitions, Lexicon, TokenOf};
use crate::fold::In;
use crate::keyed::NameKey;
use crate::rows::reason;

const NO_ROW: &str = "This faction's name was not recorded at this hour, so it is shown by number";
const NOT_TEXT: &str = "This faction's name could not be read from the recording";
const NO_NAME: &str = "The game stored no name and no template for this faction";
const EMPTY_TEMPLATE: &str = "The faction's template in the recording's content gives it no name";

const NO_TEMPLATE: u8 = 0;
const TEMPLATE: u8 = 1;
const UNSPELLED: u8 = 2;
const UNREAD: u8 = 3;
const NO_TOKEN: u8 = 4;

pub type Template = Option<Result<Option<String>, String>>;

pub fn name(faction: u64, stored: Option<&[u8]>, template: Template) -> TextValue {
    let shown = |why: &str| match Text::new(format!("Faction {faction}")) {
        Ok(text) => TextValue::Partial { text, reason: reason(why), bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason(why)),
    };
    if let Some(name) = stored.filter(|name| !name.is_empty()) {
        return std::str::from_utf8(name).ok().and_then(|name| Text::new(name).ok()).map_or_else(|| shown(NOT_TEXT), TextValue::Known);
    }
    match template {
        None => shown(NO_ROW),
        Some(Ok(None)) => shown(NO_NAME),
        Some(Ok(Some(name))) => Text::new(name).map_or_else(|_| shown(EMPTY_TEMPLATE), TextValue::Known),
        Some(Err(why)) => shown(&why),
    }
}

pub const UNSPELLED_WHY: &str = "This faction's name was not recorded, so it is shown by number";
pub const UNDEFINED_WHY: &str = "This faction's kind is not in the recording's game content, so it is shown by number";

fn template_name(definitions: &Definitions, spelling: &str, token_of: &mut TokenOf<'_>) -> Result<Option<String>, String> {
    match definitions.faction_template_with(spelling, token_of) {
        Ok(Some(name)) => Ok(Some(name)),
        Ok(None) => Err(UNDEFINED_WHY.to_owned()),
        Err(why) => Err(why),
    }
}

pub fn keyed(definitions: &Definitions, lexicon: &mut Lexicon, tokens: &In<'_>, stored: Option<&[u8]>, template: Option<u32>) -> (Result<Option<String>, String>, NameKey) {
    let mut key = vec![NameKey::Bytes(stored.unwrap_or_default().into())];
    let found = match template {
        None => {
            key.push(NameKey::Code(NO_TEMPLATE));
            Ok(None)
        }
        Some(token) => match lexicon.spelling(tokens, token) {
            Ok(Some(spelling)) => {
                key.extend([NameKey::Code(TEMPLATE), NameKey::Spelling(Arc::from(spelling))]);
                template_name(definitions, spelling, &mut |name: &[u8]| {
                    let found = lexicon.token_of(tokens, name);
                    key.push(NameKey::Bytes(name.into()));
                    key.push(match &found {
                        Ok(Some(token)) => NameKey::Id(u64::from(*token)),
                        Ok(None) => NameKey::Code(NO_TOKEN),
                        Err(why) => NameKey::Recorded(Arc::from(why.as_str())),
                    });
                    found
                })
            }
            Ok(None) => {
                key.extend([NameKey::Code(UNSPELLED), NameKey::Id(u64::from(token))]);
                Err(UNSPELLED_WHY.to_owned())
            }
            Err(why) => {
                key.extend([NameKey::Code(UNREAD), NameKey::Recorded(Arc::from(why.as_str()))]);
                Err(why)
            }
        },
    };
    (found, NameKey::List(key))
}

fn replayed<'k>(lookups: &'k [NameKey]) -> impl FnMut(&[u8]) -> Result<Option<u32>, String> + 'k {
    let mut at = 0;
    move |name: &[u8]| {
        let found = match lookups.get(at..at + 2) {
            Some([NameKey::Bytes(asked), answer]) if **asked == *name => answer,
            _ => return Err(format!("The faction template asked for {} where the recording kept another lookup", String::from_utf8_lossy(name))),
        };
        at += 2;
        match found {
            NameKey::Id(token) => u32::try_from(*token).map(Some).map_err(|_| "This faction's name could not be read from the recording".to_owned()),
            NameKey::Recorded(why) => Err(why.to_string()),
            _ => Ok(None),
        }
    }
}

pub fn of_key(definitions: &Definitions, faction: u64, key: &NameKey) -> Option<TextValue> {
    let key = key.list();
    let stored = key.first()?.bytes_of()?;
    let template = match &key[1..] {
        [NameKey::Code(NO_TEMPLATE)] => Ok(None),
        [NameKey::Code(TEMPLATE), NameKey::Spelling(spelling), lookups @ ..] => template_name(definitions, spelling, &mut replayed(lookups)),
        [NameKey::Code(UNSPELLED), NameKey::Id(token)] => u32::try_from(*token).ok().map(|_| Err(UNSPELLED_WHY.to_owned()))?,
        [NameKey::Code(UNREAD), NameKey::Recorded(why)] => Err(why.to_string()),
        _ => return None,
    };
    Some(name(faction, Some(stored), Some(template)))
}
