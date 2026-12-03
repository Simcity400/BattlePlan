use std::io;

use replay_columnar::store::Value;
use replay_frame::frame::{TableView, check_table_field, rows_of_fields, value_field};
use replay_frame::rows::Field as RowField;

use crate::batch::Ctx;
use crate::reader::unreadable;
use crate::source::LogRows;
use crate::{At, Cell, Hour, Kind, LogAt, Refusal, Scalar, Standing, TableId};

fn amended(read: LogRows, hour: Hour) -> (Vec<crate::LogRow>, Vec<Cell<'static>>, usize) {
    let LogRows { columns, rows, mut cells, amendments } = read;
    for amendment in amendments.iter().take_while(|amendment| amendment.hour <= hour) {
        if let Ok(index) = rows.binary_search_by_key(&amendment.row, |row| row.row)
            && let Some(cell) = cells.get_mut(index * columns + usize::from(amendment.column))
        {
            *cell = amendment.cell.clone();
        }
    }
    (rows, cells, columns)
}

pub(crate) fn appended(ctx: &Ctx<'_>, at: &At, table: TableId) -> Result<LogAt, Refusal> {
    let placed = ctx.place(at)?;
    let run = placed.stretch.run;
    let (_, info) = ctx.table(run, table)?;
    if !info.log {
        return Err(Refusal::refused("not a log", format!("{} is not a log table", info.title)));
    }
    let standing = info.standing_at(at.hour);
    ctx.admit()?;
    let read = ctx.inner.source.appended(run, table, at.hour).map_err(|error| Refusal::from(unreadable(&error)))?;
    let (rows, cells, columns) = amended(read, at.hour);
    Ok(LogAt { at: *at, run, standing, columns, rows, cells })
}

fn field<'a>(table: replay_frame::rows::TableId, kinds: &[Kind], cell: &'a Cell<'static>, column: usize, format: u16) -> io::Result<RowField<'a>> {
    if table.column_withheld_at(column, format) {
        return Ok(RowField::NotRecorded);
    }
    let Some(&kind) = kinds.get(column) else { return Ok(RowField::NotRecorded) };
    let (value, bytes) = match cell {
        Cell::Value(Scalar::Int(value)) => (Value::Number(*value as u64), None),
        Cell::Value(Scalar::Uint(value)) => (Value::Number(*value), None),
        Cell::Value(Scalar::Bool(value)) => (Value::Number(u64::from(*value)), None),
        Cell::Value(Scalar::Bytes(bytes)) => match kind {
            Kind::Bytes => (Value::Text(0), Some(bytes.as_ref())),
            Kind::OptionalI64 | Kind::OptionalU64 => match <[u8; 8]>::try_from(bytes.as_ref()) {
                Ok(bits) => (Value::Number(u64::from_le_bytes(bits)), None),
                Err(_) => return Err(io::Error::new(io::ErrorKind::InvalidData, format!("an optional 64-bit value holds {} bytes", bytes.len()))),
            },
            _ => (Value::List(bytes.as_ref()), None),
        },
        Cell::Missing(_) => (Value::Missing, None),
        Cell::Unrecorded | Cell::Absent => (Value::Unrecorded, None),
    };
    value_field(kind, value, |_| bytes, format).map(|read| check_table_field(table, column, read))
}

pub(crate) fn view(ctx: &Ctx<'_>, at: &At, table: TableId, recorded: replay_frame::rows::TableId, kinds: &[Kind], standing: &Standing) -> Result<TableView, Refusal> {
    let log = appended(ctx, at, table)?;
    let mut order: Vec<(u128, usize)> = log.rows.iter().enumerate().map(|(index, row)| (row.key, index)).collect();
    order.sort_unstable();
    let keys: Vec<u128> = order.iter().map(|&(key, _)| key).collect();
    let format = replay_data::FORMAT_VERSION;
    let unrecorded = Cell::Unrecorded;
    let made = rows_of_fields(recorded, &keys, recorded.full_mask(), &mut |at, column| {
        let index = order[at].1;
        let cell = if column < log.columns { log.cells.get(index * log.columns + column).unwrap_or(&unrecorded) } else { &unrecorded };
        field(recorded, kinds, cell, column, format)
    });
    Ok(match made {
        Err(error) => TableView::Unavailable { reason: error.to_string() },
        Ok(rows) => match standing {
            Standing::Truncated { missing } => TableView::Truncated { rows, missing: *missing },
            _ => TableView::Complete(rows),
        },
    })
}
