use std::collections::BTreeMap;

use dataset::State;
use dataset::rows::reason;
use widget_core::Value;
use widget_core::model::Cell;

pub const FROM: &str = "from";
pub const TO: &str = "to";

#[derive(Clone, Debug, Default)]
pub struct Pairs {
    pub owners: BTreeMap<u64, Value>,
    pub pairs: BTreeMap<(u64, u64), usize>,
}

fn end(cell: &Cell) -> Option<u64> {
    let v = cell.value()?.measured()?;
    (v.scale() == 0).then(|| u64::try_from(v.trunc()).ok()).flatten()
}

pub fn column(state: &State, key: &str) -> Result<usize, String> {
    state.table.column(key).ok_or_else(|| format!("The pairs table holds no column {key}"))
}

pub fn value(state: &State, row: usize, column: usize, unread: &str) -> Value {
    state.table.cell(row, column).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(unread)))
}

pub fn read(state: &State, value_column: &str, unread: &str) -> Result<Pairs, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let (from, to, at) = (column(state, FROM)?, column(state, TO)?, column(state, value_column)?);
    let mut out = Pairs::default();
    for row in 0..state.table.len() {
        let Some(owner) = end(state.table.cell(row, from)) else { continue };
        match state.table.cell(row, to) {
            Cell::Empty => {
                out.owners.insert(owner, value(state, row, at, unread));
            }
            other => {
                if let Some(target) = end(other) {
                    out.pairs.insert((owner, target), row);
                }
            }
        }
    }
    Ok(out)
}
