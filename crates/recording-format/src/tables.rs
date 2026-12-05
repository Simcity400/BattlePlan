use replay_data::rows::{LOGS, TableId};

use crate::directory::Shape;

pub fn shape(table: TableId) -> Shape {
    if LOGS.contains(&table) { Shape::Log } else { Shape::State }
}

pub fn logs() -> impl Iterator<Item = TableId> {
    TableId::ALL.into_iter().filter(|&table| shape(table) == Shape::Log)
}
