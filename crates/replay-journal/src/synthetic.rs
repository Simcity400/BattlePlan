
use crate::schema::schema;
use crate::native_columns::{RowCells, TableInput, table_hour};
use replay_data::rows::{RowCodec, TABLE_COUNT, TableId, TableRows, capture::Capture};
use replay_columnar::{
    manifest::{self, Manifest, Section, Status},
    writer::{Dictionary as Strings, TableWriter},
};
use std::{
    collections::{HashMap, hash_map::Entry},
    io,
};

pub use replay_columnar::writer::Sample;

pub enum Input<'a, R> {
    Same { read: bool, sample: Sample },
    Snapshot {
        rows: &'a [R],
        partial: Option<u32>,
        read: bool,
        sample: Sample,
    },
    Unavailable { reason: &'a str, read: bool, sample: Sample },
    NotRecorded { read: bool, sample: Sample },
}

pub struct Synthetic {
    writers: HashMap<TableId, TableWriter>,
    strings: Strings,
    cells: RowCells,
    columns: Vec<usize>,
    branch: u64,
    hour: i32,
    written: [bool; TABLE_COUNT],
    statuses: Vec<Status>,
    read: Vec<u64>,
    samples: Vec<(usize, Option<i32>)>,
    sections: Vec<(Section, Vec<u8>)>,
}

impl Synthetic {
    pub fn new(branch: u64, hour: i32) -> io::Result<Self> {
        Self::framed(branch, hour, schema()?.iter().map(Vec::len).collect())
    }

    pub fn framed(branch: u64, hour: i32, columns: Vec<usize>) -> io::Result<Self> {
        let tables = columns.len();
        Ok(Self {
            columns,
            writers: HashMap::new(),
            strings: Strings::new(),
            cells: RowCells::default(),
            branch,
            hour,
            written: [false; TABLE_COUNT],
            statuses: vec![Status::NotRecorded; tables],
            read: vec![0; tables.div_ceil(64)],
            samples: Vec::new(),
            sections: Vec::new(),
        })
    }

    pub fn table<R: RowCodec>(&mut self, table: TableId, input: Input<'_, R>) -> io::Result<()> {
        match input {
            Input::Same { read, sample } => self.table_hour(table, TableInput::Same { read, sample }),
            Input::Snapshot { rows, partial, read, sample } => self.table_hour(table, TableInput::Snapshot { rows: &Capture::new(rows), partial, read, sample }),
            Input::Unavailable { reason, read, sample } => self.table_hour(table, TableInput::Unavailable { reason, read, sample }),
            Input::NotRecorded { read, sample } => self.table_hour(table, TableInput::NotRecorded { read, sample }),
        }
    }

    fn table_hour(&mut self, table: TableId, input: TableInput<'_>) -> io::Result<()> {
        let index = table.index();
        if self.written[index] {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{table:?} was already written this hour")));
        }
        let writer = match self.writers.entry(table) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let held = *self.columns.get(index).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, format!("{table:?} is past the schema written")))?;
                entry.insert(TableWriter::new(&schema()?[index][..held])?)
            }
        };
        let written = table_hour(writer, &mut self.strings, &mut self.cells, input)?;
        self.statuses[index] = written.evidence.status;
        if written.evidence.read {
            self.read[index / 64] |= 1 << (index % 64);
        }
        match written.evidence.sample {
            Sample::FromReadBit => {}
            Sample::Reset => self.samples.push((index, None)),
            Sample::Carried(hour) => self.samples.push((index, Some(hour))),
        }
        if let Some(prepared) = &written.prepared
            && let Some(bytes) = &prepared.section
        {
            self.sections.push((Section { table: index, bytes: bytes.len() as u64, columns: prepared.columns.clone(), ops: prepared.ops }, bytes.clone()));
        }
        writer.commit(written.prepared, written.evidence, self.hour)?;
        self.written[index] = true;
        Ok(())
    }

}
