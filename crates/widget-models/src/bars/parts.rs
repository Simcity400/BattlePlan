use std::sync::Arc;

use widget_data::{Reason, Value};
use widget_data::legend_toggle::{OTHER_ID, is_hidden};
use widget_data::model::Table;

pub const SHOWN: usize = 7;

pub fn total(table: &Table, rows: impl Iterator<Item = usize>, column: usize) -> f64 {
    rows.filter_map(|i| table.cell(i, column).value().and_then(Value::measured)).map(|f| f.approx_f64().max(0.0)).sum()
}

pub fn largest(table: &Table, rows: impl Iterator<Item = usize> + Clone, columns: &[usize]) -> Vec<usize> {
    let mut ranked: Vec<_> = columns.iter().map(|&c| (c, total(table, rows.clone(), c))).collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    ranked.into_iter().take(SHOWN).map(|(c, _)| c).collect()
}

pub(super) fn subtract(whole: &Value, part: &Value) -> Value {
    whole.difference(part).unwrap_or_else(|_| Value::NotRecorded(Reason::new("The figures left after hiding parts could not be summed.").expect("fixed reason")))
}

pub fn hidden(hidden: &[Arc<str>], named: &[Arc<str>], key: &str) -> bool {
    let matches = |id: &Arc<str>| id.strip_prefix(super::col::PART) == Some(key);
    hidden.iter().any(matches) || !named.is_empty() && is_hidden(hidden, OTHER_ID) && !named.iter().any(matches)
}
