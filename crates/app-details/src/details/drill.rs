use std::sync::Arc;

use app_state::details::Fit;
use dataset::State;
use views::series::Labels;
use views::{Beside, Side};
use widget_data::format::FormatOptions;
use widget_data::model::Table;
use widget_data::tooltip::Tooltip;
use widget_data::{Fixed, Reason, TextValue, Value};

use super::Spec;
use super::reader::Source;

pub const NAVY: &str = native_world::navy::DETAIL;
pub const SPEC: Spec = Spec { endpoint: NAVY, size: (420.0, 560.0), fit: Fit::Anchored, pauses: false };

pub const BAD_SUBJECT: &str = "the window's subject names no country";
pub const NO_ROW: &str = "the country is not in the window's query at this hour";

pub fn title(endpoint: &str) -> Option<&'static str> {
    (endpoint == NAVY).then_some(super::navy::TITLE)
}

pub fn read(source: &dyn Source, subject: &str, hour: i32) -> Result<Tooltip, String> {
    super::navy::read(source, subject, hour)
}

pub(super) fn why(text: &str) -> Reason {
    dataset::rows::reason(text)
}

pub(super) const SHOWN: FormatOptions<'static> = FormatOptions { figure: None, compact: false };

pub(super) fn label_text(text: Option<&TextValue>, fallback: &str) -> String {
    match text {
        Some(TextValue::Known(text) | TextValue::Partial { text, .. }) => text.as_str().to_owned(),
        _ => fallback.to_owned(),
    }
}

fn known(value: &Value) -> Option<Fixed> {
    match value {
        Value::Known(known) => Some(known.get()),
        Value::Zero => Some(Fixed::ZERO),
        _ => None,
    }
}

pub(super) fn labels_of(state: Result<Arc<State>, String>) -> Labels {
    let side = match state {
        Ok(state) => Side::Read(state),
        Err(why_not) => Side::Without(Arc::from(why_not)),
    };
    let read = views::Read { dataset: &dataset::countries::COUNTRIES, params: &[] };
    Labels::of(&Beside::new(std::slice::from_ref(&read), std::slice::from_ref(&side)))
}

fn slot_in(key: &str) -> Option<u32> {
    let digits: String = key.split_once('#')?.1.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

pub fn slot_of(subject: &str, countries: Option<&State>) -> Option<u32> {
    let first = subject.split('/').next().unwrap_or(subject);
    if let Some(slot) = slot_in(first) {
        return Some(slot);
    }
    if let Ok(slot) = first.parse() {
        return Some(slot);
    }
    let prefix = format!("{first}#");
    countries?.table.rows().iter().find_map(|row| row.key.as_str().strip_prefix(&prefix).and_then(|slot| slot.parse().ok()))
}

pub(super) fn value_at(table: &Table, row: usize, key: &str) -> Value {
    table.column(key).and_then(|at| table.rows()[row].cells[at].value().cloned()).unwrap_or_else(|| Value::NotRecorded(why(NO_ROW)))
}

pub(super) fn text_at(table: &Table, row: usize, key: &str) -> Option<TextValue> {
    table.column(key).and_then(|at| table.rows()[row].cells[at].text().cloned())
}

pub(super) fn int_at(table: &Table, row: usize, key: &str) -> Option<i64> {
    table.column(key).and_then(|at| table.rows()[row].cells[at].value().and_then(known)).and_then(|fixed| i64::try_from(fixed.trunc()).ok())
}

pub(super) fn country_name(labels: &Labels, slot: u32) -> String {
    label_text(Some(&labels.who(u64::from(slot)).0), crate::missing::BLANK_VALUE)
}
