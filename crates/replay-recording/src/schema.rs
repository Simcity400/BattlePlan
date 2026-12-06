use replay_columnar::state::Kind as Column;
use replay_data::rows::{TABLE_COUNT, TableId};
use std::io;

pub const LAST_COMPLETE: [TableId; 3] = [TableId::Divisions, TableId::DivisionEquipmentDeletions, TableId::SunkShips];

pub fn keeps_last() -> [bool; TABLE_COUNT] {
    let mut keeps = [false; TABLE_COUNT];
    for table in LAST_COMPLETE {
        keeps[table.index()] = true;
    }
    keeps
}

pub fn names() -> replay_columnar::store::journal::Names {
    replay_columnar::store::journal::Names {
        table: |table| TableId::ALL.get(table).map_or_else(|| format!("table {table}"), |id| format!("{id:?}")),
        column: |table, column| TableId::ALL.get(table).and_then(|id| id.field_name(column)).map_or_else(|| format!("{column}"), str::to_owned),
    }
}

pub fn schema() -> io::Result<Vec<Vec<Column>>> {
    schema_at(replay_data::format::FormatVersion::CURRENT.version())
}

pub fn schema_at(format: u16) -> io::Result<Vec<Vec<Column>>> {
    let mut schema = engine_allocation::vec(TableId::ALL.len())?;
    for table in TableId::ALL {
        schema.push(crate::column_kind::columns(table.schema_at(format))?);
    }
    Ok(schema)
}
