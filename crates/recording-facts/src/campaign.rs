use dataset::definitions::Definitions;
use dataset::live::{At, Generation};
use recording::{Cell, ColumnId, Field, Keys, Line, Reader, TableId};
use replay_data::rows::TableId as Recorded;

pub fn start(reader: &Reader, line: &Line, definitions: &Definitions) -> Option<i32> {
    let define = || definitions.game_start().ok();
    let Some(head) = line.stretches.first() else { return define() };
    let table = Recorded::Campaign;
    let field = u16::try_from(dataset::fold::column(table, "start")).ok()?;
    let column = ColumnId { table: TableId::from(table), field: Field::Value(field) };
    let generation = Generation::new(0);
    let mut batch = reader.batch(&generation);
    let asked = batch.column(&At { revision: reader.revision(), line: line.id, hour: head.first }, column, Keys::All);
    let Ok(read) = batch.run(None).take(asked) else { return define() };
    match read.values.iter().next().map(|(_, cell)| cell) {
        Some(Cell::Value(start)) => start.number().and_then(|start| i32::try_from(start).ok()),
        Some(Cell::Unrecorded) | None => define(),
        Some(Cell::Missing(_) | Cell::Absent) => None,
    }
}
