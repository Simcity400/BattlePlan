use std::collections::BTreeMap;

use dataset::State;
use dataset::rows::reason;
use widget_data::Value;
use widget_data::model::Cell;

pub const FROM: &str = "from";
pub const TO: &str = "to";

#[derive(Clone, Debug, Default)]
pub struct Pairs {
    pub owners: BTreeMap<u64, Value>,
    pub pairs: BTreeMap<(u64, u64), usize>,
}

pub struct IndexedOwners {
    pub owners: BTreeMap<u64, Value>,
    split: usize,
    from: usize,
    to: usize,
}

impl IndexedOwners {
    pub fn pair(&self, state: &State, from: u64, to: u64) -> Option<usize> {
        let rows = &state.table.rows()[self.split..];
        rows.binary_search_by_key(&(from, to), |r| {
            (end(&r.cells[self.from]).unwrap_or(u64::MAX), end(&r.cells[self.to]).unwrap_or(u64::MAX))
        })
        .ok()
        .map(|i| self.split + i)
    }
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

pub fn indexed_owners(state: &State, value_column: &str, unread: &str) -> Result<Option<IndexedOwners>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let (from, to, at) = (column(state, FROM)?, column(state, TO)?, column(state, value_column)?);
    let rows = state.table.rows();
    if rows.len() < 1024 || !rows.last().is_some_and(|r| r.key.as_str().contains('>')) {
        return Ok(None);
    }
    let mut owners = BTreeMap::new();
    let mut split = 0usize;
    for (row, r) in rows.iter().enumerate() {
        if !matches!(r.cells[to], Cell::Empty) {
            split = row;
            break;
        }
        if let Some(owner) = end(&r.cells[from]) {
            owners.insert(owner, value(state, row, at, unread));
        }
    }
    if split == 0 || !rows[split].key.as_str().contains('>') {
        return Ok(None);
    }
    Ok(Some(IndexedOwners { owners, split, from, to }))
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
