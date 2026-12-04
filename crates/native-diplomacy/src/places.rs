use std::sync::Arc;

use dataset::Names;
use dataset::keyed::NameKey;
use dataset::definitions::Definitions;
use dataset::fold::In;
use dataset::rows::reason;
use replay_data::rows::TableId;
use widget_core::{Bound, Text, TextValue};

pub const STATE_COLUMNS: [&str; 2] = ["custom_name", "owner_name"];

pub fn partial(text: &str, why: &str) -> TextValue {
    match Text::new(text) {
        Ok(text) => TextValue::Partial { text, reason: reason(why), bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason(why)),
    }
}

const READ: u8 = 0;
const UNREAD: u8 = 1;
const NONE: u8 = 2;

fn bytes_or_none(bytes: Option<&[u8]>) -> NameKey {
    bytes.map_or(NameKey::Code(NONE), |bytes| NameKey::Bytes(Arc::from(bytes)))
}

pub fn state_key(states: &In<'_>, columns: [usize; 2], state: u32) -> NameKey {
    if states.complete() {
        let (custom, owner) = states.find(u128::from(state)).map_or((None, None), |at| (states.text(columns[0], at), states.text(columns[1], at)));
        return NameKey::List(vec![NameKey::Code(READ), NameKey::Id(u64::from(state)), bytes_or_none(custom), bytes_or_none(owner)]);
    }
    NameKey::List(vec![NameKey::Code(UNREAD), NameKey::Id(u64::from(state)), NameKey::Recorded(Arc::from(states.refusal(TableId::States)))])
}

pub fn state_text(definitions: &Definitions, names: &Names, key: &NameKey) -> Option<TextValue> {
    Some(match key.list() {
        [NameKey::Code(READ), NameKey::Id(state), custom, owner] => dataset::definitions::state_name(u32::try_from(*state).ok()?, custom.bytes_of(), owner.bytes_of(), names, definitions),
        [NameKey::Code(UNREAD), NameKey::Id(state), NameKey::Recorded(why)] => match dataset::definitions::state_template_name(u32::try_from(*state).ok()?, names, definitions) {
            TextValue::Known(name) => partial(name.as_str(), &format!("A custom name the state may carry is not known: {why}")),
            other => other,
        },
        _ => return None,
    })
}

pub fn state_name(states: &In<'_>, columns: [usize; 2], definitions: &Definitions, names: &Names, state: u32) -> TextValue {
    state_text(definitions, names, &state_key(states, columns, state)).unwrap_or_else(|| TextValue::NotRecorded(reason("The state's name key does not read")))
}
