use dataset::Names;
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

pub fn state_name(states: &In<'_>, columns: [usize; 2], definitions: &Definitions, names: &Names, state: u32) -> TextValue {
    if states.complete() {
        let (custom, owner) = states
            .find(u128::from(state))
            .map_or((None, None), |at| (states.text(columns[0], at), states.text(columns[1], at)));
        return dataset::definitions::state_name(state, custom, owner, names, definitions);
    }
    match dataset::definitions::state_template_name(state, names, definitions) {
        TextValue::Known(name) => partial(name.as_str(), &format!("A custom name the state may carry is not known: {}", states.refusal(TableId::States))),
        other => other,
    }
}
