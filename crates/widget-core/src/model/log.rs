use crate::model::{DeltaError, Model};
use crate::model::cell::{Cell, RowKey};
use crate::model::codec::{Codec, CodecError, Reader, Writer};
use crate::model::table::{Column, Table, TableDelta, TableError};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Log(Table);

pub type LogDelta = TableDelta;

impl Log {
    pub fn new(columns: Vec<Column>) -> Self {
        Self(Table::new(columns))
    }

    pub fn table(&self) -> &Table {
        &self.0
    }

    pub fn append(&mut self, key: RowKey, cells: Vec<Cell>) -> Result<usize, TableError> {
        self.0.push(key, cells)
    }

    pub fn update(&mut self, key: &RowKey, column: usize, cell: Cell) {
        if let Some(i) = self.0.position(key) {
            self.0.set(i, column, cell);
        }
    }
}

impl Model for Log {
    type Delta = LogDelta;

    fn diff(&self, next: &Self) -> LogDelta {
        self.0.diff(&next.0)
    }

    fn apply(&mut self, d: &LogDelta) -> Result<(), DeltaError> {
        self.0.apply(d)
    }
}

impl Codec for Log {
    fn encode(&self, w: &mut Writer) {
        self.0.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Table::decode(r).map(Log)
    }
}
