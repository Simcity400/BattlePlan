use dataset::Names;
use dataset::definitions::Definitions;
use dataset::fold::In;
use dataset::rows::reason;
use replay_data::rows::TableId;
use widget_core::{Bound, Text, TextValue};

pub const STATE_UNNAMED: &str = "The recording's content defines no name for this state, so it is shown by its id";
pub const STATE_NOT_TEXT: &str = "The state's recorded name is not text";

pub const STATE_COLUMNS: [&str; 2] = ["custom_name", "owner_name"];

pub fn partial(text: &str, why: &str) -> TextValue {
    match Text::new(text) {
        Ok(text) => TextValue::Partial { text, reason: reason(why), bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason(why)),
    }
}

fn template(definitions: &Definitions, names: &Names, state: u32) -> Result<TextValue, String> {
    let definition = definitions.state(state)?.ok_or_else(|| STATE_UNNAMED.to_owned())?;
    let key = definition.name_key?;
    Ok(names.text(&key))
}

pub fn state_name(states: &In<'_>, columns: [usize; 2], definitions: &Definitions, names: &Names, state: u32) -> TextValue {
    let shown = format!("State {state}");
    if states.complete()
        && let Some(at) = states.find(u128::from(state))
        && let Some(name) = columns.iter().filter_map(|&column| states.text(column, at)).find(|name| !name.is_empty())
    {
        return std::str::from_utf8(name).ok().and_then(|name| Text::new(name).ok()).map_or_else(|| partial(&shown, STATE_NOT_TEXT), TextValue::Known);
    }
    match template(definitions, names, state) {
        Ok(name) if states.complete() => name,
        Ok(TextValue::Known(name)) => partial(name.as_str(), &format!("A custom name the state may carry is not known: {}", states.refusal(TableId::States))),
        Ok(other) => other,
        Err(why) => partial(&shown, &why),
    }
}
