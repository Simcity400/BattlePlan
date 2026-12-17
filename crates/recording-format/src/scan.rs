use crate::cell::OwnedCell;
use crate::directory::RunDir;
use crate::file::RecordingFile;
use crate::forms::{SPAN_BEGAN, SPAN_FROM, SPAN_VALUES};
use crate::ids::{Field, Hour, Key};
use crate::refused::Refused;

pub fn column_at(file: &RecordingFile, dir: &RunDir, table: usize, column: usize, hour: Hour) -> Result<Option<Vec<OwnedCell>>, Refused> {
    let Some(entry) = file.epoch_entry(dir, table, column, hour)? else { return Ok(None) };
    let epoch = file.epoch(&entry, crate::epoch::ALL_CHUNKS)?;
    let materialised = epoch.column_at(hour);
    Ok(Some((0..materialised.len() as u32).map(|ordinal| materialised.get(ordinal, &epoch).owned()).collect()))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoggedRow {
    pub row: u64,
    pub born: Hour,
    pub key: Key,
    pub cells: Vec<OwnedCell>,
}

pub fn log_at(file: &RecordingFile, dir: &RunDir, table: usize, hour: Hour) -> Result<Vec<LoggedRow>, Refused> {
    let held = dir.tables.get(table).ok_or_else(|| Refused::damaged("a run directory", "has no such table"))?;
    let mut rows = Vec::new();
    for entry in held.log_blocks.iter().filter(|entry| entry.first <= hour) {
        let block = file.log_rows(entry)?;
        for at in 0..block.born_through(hour) {
            let cells = (0..block.fields.len()).map(|field| block.cell(at, field).owned()).collect();
            rows.push(LoggedRow { row: block.first_row + at as u64, born: block.born[at], key: block.keys[at], cells });
        }
    }
    let kinds: Vec<_> = held.spec.columns.iter().map(|column| column.kind).collect();
    for entry in held.amendments.iter().filter(|entry| entry.first <= hour) {
        let amendments = file.amendments(entry, &kinds)?;
        for at in 0..amendments.through(hour) {
            let Some(row) = rows.get_mut(amendments.rows[at] as usize) else { continue };
            if let Some(cell) = row.cells.get_mut(amendments.fields[at] as usize) {
                *cell = amendments.cell(at).owned();
            }
        }
    }
    Ok(rows)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenSpan {
    pub key: Key,
    pub from: Hour,
    pub began: bool,
    pub values: Vec<OwnedCell>,
}

pub fn spans_at(file: &RecordingFile, dir: &RunDir, table: usize, hour: Hour) -> Result<Option<Vec<OpenSpan>>, Refused> {
    let held = dir.tables.get(table).ok_or_else(|| Refused::damaged("a run directory", "has no such table"))?;
    let column = |field: u16| held.spec.column(Field::Value(field)).ok_or_else(|| Refused::damaged("a span form", "lacks a field"));
    let Some(alive) = column_at(file, dir, table, 0, hour)? else { return Ok(None) };
    let from = column_at(file, dir, table, column(SPAN_FROM)?, hour)?.unwrap_or_default();
    let began = column_at(file, dir, table, column(SPAN_BEGAN)?, hour)?.unwrap_or_default();
    let mut values = Vec::new();
    for field in SPAN_VALUES..held.spec.fields() as u16 {
        values.push(column_at(file, dir, table, column(field)?, hour)?.unwrap_or_default());
    }
    let keys = file.keys(held)?;
    let mut open = Vec::new();
    for (ordinal, cell) in alive.iter().enumerate() {
        if !matches!(cell, OwnedCell::Number(_)) {
            continue;
        }
        let key = keys.key(ordinal as u32).ok_or_else(|| Refused::damaged("a key block", "lacks an ordinal a column holds"))?;
        let from = match from.get(ordinal) {
            Some(OwnedCell::Number(from)) => Hour::try_from(*from).map_err(|_| Refused::damaged("a span form", "holds a start out of range"))?,
            _ => return Err(Refused::damaged("a span form", "holds a span without its start")),
        };
        let began = began.get(ordinal) == Some(&OwnedCell::Number(1));
        let cells = values.iter().map(|column| column.get(ordinal).cloned().unwrap_or(OwnedCell::Absent)).collect();
        open.push(OpenSpan { key, from, began, values: cells });
    }
    Ok(Some(open))
}
