use std::fmt;
use std::sync::Arc;

use widget_data::model::{Column, RowKey};
use widget_data::{Fixed, Value};

use super::build::declared;
use super::model::{INFO, RowInfo, Store, TableCell, TableSpec};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Invalid {
    Columns,
    Sort,
    SharedGap(i32),
    Info { row: RowKey },
    Kind { row: RowKey, column: Arc<str> },
    Blank { row: RowKey, column: Arc<str> },
    Undeclared { row: RowKey, column: Arc<str> },
    NegativeCount { row: RowKey, column: Arc<str> },
    Date { row: RowKey, column: Arc<str> },
    UnknownParent { row: RowKey, parent: RowKey },
    Cycle(RowKey),
    TotalInTree(RowKey),
    NotABranch(RowKey),
}

impl fmt::Display for Invalid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Invalid::Columns => f.write_str("the table's column declarations do not match its columns, or its first column is not the row information"),
            Invalid::Sort => f.write_str("the table sorts by a column it does not have"),
            Invalid::SharedGap(h) => write!(f, "two recording gaps start at hour {h}"),
            Invalid::Info { row } => write!(f, "row {row:?} does not carry its row information in the first column, or carries it elsewhere"),
            Invalid::Kind { row, column } => write!(f, "row {row:?} holds a cell of the wrong kind for column {column:?}"),
            Invalid::Blank { row, column } => write!(f, "row {row:?} leaves the reading in column {column:?} blank"),
            Invalid::Undeclared { row, column } => write!(f, "row {row:?} holds a reading column {column:?} declares withheld or partial"),
            Invalid::NegativeCount { row, column } => write!(f, "row {row:?} counts fewer than no battles in column {column:?}"),
            Invalid::Date { row, column } => write!(f, "row {row:?} holds a date in column {column:?} that is not a whole, representable hour"),
            Invalid::UnknownParent { row, parent } => write!(f, "row {row:?} names parent {parent:?}, which is not in the table"),
            Invalid::Cycle(k) => write!(f, "row {k:?} is its own ancestor"),
            Invalid::TotalInTree(k) => write!(f, "total row {k:?} takes part in a tree"),
            Invalid::NotABranch(k) => write!(f, "row {k:?} has children but is not a branch"),
        }
    }
}

impl std::error::Error for Invalid {}

impl From<Invalid> for widget_data::model::Refusal {
    fn from(e: Invalid) -> Self {
        let said = widget_data::model::Refusal::new(e.to_string());
        match e {
            Invalid::Info { row } | Invalid::Cycle(row) | Invalid::TotalInTree(row) | Invalid::NotABranch(row) | Invalid::UnknownParent { row, .. } => said.row(row),
            Invalid::Kind { row, column } | Invalid::Blank { row, column } | Invalid::Undeclared { row, column } | Invalid::NegativeCount { row, column } | Invalid::Date { row, column } => said.row(row).column(column),
            Invalid::Columns | Invalid::Sort | Invalid::SharedGap(_) => said,
        }
    }
}

pub fn validate(spec: &TableSpec, store: &Store) -> Result<(), Invalid> {
    schema(spec, store.columns())?;
    for i in 0..store.len() {
        row(spec, store.columns(), store.key(i), store.cells(i))?;
    }
    tree(store.len(), |i| store.key(i), |i| store.info(i), |k| store.position(k))
}

pub fn schema(spec: &TableSpec, columns: &[Column]) -> Result<(), Invalid> {
    if spec.looks.len() != columns.len() || spec.looks.is_empty() {
        return Err(Invalid::Columns);
    }
    if spec.sort.is_some_and(|(c, _)| usize::from(c) == INFO || usize::from(c) >= spec.looks.len()) {
        return Err(Invalid::Sort);
    }
    for (c, look) in spec.looks.iter().enumerate() {
        if let Some(by) = look.sort_by.map(usize::from)
            && (by == INFO || by == c || spec.looks.get(by).is_none_or(|key| key.sort_by.is_some() || !key.kind.sortable()))
        {
            return Err(Invalid::Sort);
        }
    }
    let mut firsts: Vec<i32> = spec.gaps.iter().map(|g| g.first).collect();
    firsts.sort_unstable();
    match firsts.iter().zip(firsts.iter().skip(1)).find(|(a, b)| a == b) {
        Some((&h, _)) => Err(Invalid::SharedGap(h)),
        None => Ok(()),
    }
}

pub fn row(spec: &TableSpec, columns: &[Column], key: &RowKey, cells: &[TableCell]) -> Result<(), Invalid> {
    if cells.len() != columns.len() {
        return Err(Invalid::Columns);
    }
    for (c, cell) in cells.iter().enumerate() {
        cell_at(spec, columns, key, c, cell)?;
    }
    Ok(())
}

pub fn cell_at(spec: &TableSpec, columns: &[Column], key: &RowKey, c: usize, cell: &TableCell) -> Result<(), Invalid> {
    if c == INFO {
        return if cell.info().is_some() { Ok(()) } else { Err(Invalid::Info { row: key.clone() }) };
    }
    let (Some(look), Some(col)) = (spec.looks.get(c), columns.get(c)) else { return Err(Invalid::Columns) };
    let named = |make: fn(RowKey, Arc<str>) -> Invalid| Err(make(key.clone(), col.key.clone()));
    match cell {
        TableCell::Info(_) => return Err(Invalid::Info { row: key.clone() }),
        TableCell::Blank if !look.kind.decorative() => return named(|row, column| Invalid::Blank { row, column }),
        _ if !cell.matches(look.kind) => return named(|row, column| Invalid::Kind { row, column }),
        TableCell::WinRate(w) if [&w.won, &w.lost].iter().any(|v| v.measured().is_some_and(Fixed::is_negative)) => {
            return named(|row, column| Invalid::NegativeCount { row, column });
        }
        TableCell::Hour(v) if !whole_hour(v) => return named(|row, column| Invalid::Date { row, column }),
        _ => {}
    }
    if (look.missing.is_some() || look.partial.is_some()) && declared(look, cell.clone()) != *cell {
        return named(|row, column| Invalid::Undeclared { row, column });
    }
    Ok(())
}

fn whole_hour(v: &Value) -> bool {
    v.measured().is_none_or(|f| i32::try_from(f.trunc()).is_ok() && Fixed::integer(f.trunc()) == f)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Walk {
    Unseen,
    OnPath,
    Done,
}

pub fn tree<'a>(n: usize, key: impl Fn(usize) -> &'a RowKey, info: impl Fn(usize) -> &'a RowInfo, position: impl Fn(&RowKey) -> Option<usize>) -> Result<(), Invalid> {
    let mut parent: Vec<Option<usize>> = vec![None; n];
    for i in 0..n {
        let Some(p) = &info(i).parent else { continue };
        let Some(at) = position(p).filter(|&at| at < n) else { return Err(Invalid::UnknownParent { row: key(i).clone(), parent: p.clone() }) };
        if at == i {
            return Err(Invalid::Cycle(key(i).clone()));
        }
        if info(i).total || info(at).total {
            return Err(Invalid::TotalInTree(key(if info(i).total { i } else { at }).clone()));
        }
        if !info(at).branch {
            return Err(Invalid::NotABranch(key(at).clone()));
        }
        parent[i] = Some(at);
    }
    let mut state = vec![Walk::Unseen; n];
    let mut path = Vec::new();
    for start in 0..n {
        path.clear();
        let mut at = Some(start);
        while let Some(i) = at.filter(|&i| state[i] == Walk::Unseen) {
            state[i] = Walk::OnPath;
            path.push(i);
            at = parent[i];
        }
        if let Some(i) = at.filter(|&i| state[i] == Walk::OnPath) {
            return Err(Invalid::Cycle(key(i).clone()));
        }
        for &p in &path {
            state[p] = Walk::Done;
        }
    }
    Ok(())
}
