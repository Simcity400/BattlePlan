use crate::cell::OwnedCell;
use crate::directory::RunDir;
use crate::file::RecordingFile;
use crate::ids::{Hour, Key};
use crate::refused::Refused;

pub fn column_at(file: &RecordingFile, dir: &RunDir, table: usize, column: usize, hour: Hour) -> Result<Option<Vec<OwnedCell>>, Refused> {
    let Some(entry) = file.epoch_entry(dir, table, column, hour)? else { return Ok(None) };
    let epoch = file.epoch(&entry)?;
    let materialised = epoch.column_at(hour);
    Ok(Some((0..materialised.len() as u32).map(|ordinal| materialised.get(ordinal, &epoch).to_owned()).collect()))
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
            let cells = (0..block.fields.len()).map(|field| block.cell(at, field).to_owned()).collect();
            rows.push(LoggedRow { row: block.first_row + at as u64, born: block.born[at], key: block.keys[at], cells });
        }
    }
    let kinds: Vec<_> = held.spec.columns.iter().map(|column| column.kind).collect();
    for entry in held.amendments.iter().filter(|entry| entry.first <= hour) {
        let amendments = file.amendments(entry, &kinds)?;
        for at in 0..amendments.through(hour) {
            let Some(row) = rows.get_mut(amendments.rows[at] as usize) else { continue };
            if let Some(cell) = row.cells.get_mut(amendments.fields[at] as usize) {
                *cell = amendments.cell(at).to_owned();
            }
        }
    }
    Ok(rows)
}
