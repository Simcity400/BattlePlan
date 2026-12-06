
use replay_recording::schema::{schema, schema_at};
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
    format: u16,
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
        Self::framed_at(
            branch,
            hour,
            replay_data::format::FormatVersion::CURRENT.version(),
            columns,
        )
    }

    pub fn framed_at(
        branch: u64,
        hour: i32,
        format: u16,
        columns: Vec<usize>,
    ) -> io::Result<Self> {
        let tables = columns.len();
        Ok(Self {
            columns,
            format,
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

    pub fn snapshot_rows(&mut self, table: TableId, rows: &TableRows, partial: Option<u32>, read: bool, sample: Sample) -> io::Result<()> {
        rows.capture(|rows| self.table_hour(table, TableInput::Snapshot { rows, partial, read, sample }))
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
                entry.insert(TableWriter::new(&schema_at(self.format)?[index][..held])?)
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

    pub fn unavailable_unwritten(&mut self, tables: &[TableId], reason: &[u8]) -> io::Result<()> {
        let status = Status::Unavailable { reason: self.strings.intern(reason)? };
        for table in tables {
            let index = table.index();
            if !self.written[index] {
                self.statuses[index] = status;
            }
        }
        Ok(())
    }

    pub fn end_encoded<T>(&mut self, visit: impl FnOnce(&[u8], &[u8]) -> T) -> io::Result<T> {
        self.sections.sort_by_key(|(section, _)| section.table);
        self.samples.sort_unstable_by_key(|&(table, _)| table);
        let appends = self.strings.take_appended();
        let manifest = Manifest {
            branch: self.branch,
            hour: self.hour,
            flags: if self.samples.is_empty() { 0 } else { manifest::SAMPLES },
            total_ns: 0,
            pool_bytes: 0,
            dropped_frames: 0,
            appends: appends.iter().map(|append| &append[..]).collect(),
            statuses: std::mem::replace(&mut self.statuses, vec![Status::NotRecorded; self.columns.len()]),
            read: std::mem::replace(&mut self.read, vec![0; self.columns.len().div_ceil(64)]),
            samples: std::mem::take(&mut self.samples),
            sections: self.sections.iter().map(|(section, _)| section.clone()).collect(),
        };
        let bytes = manifest.write(&self.columns)?;
        let sections = std::mem::take(&mut self.sections);
        let joined: Vec<u8> = sections.iter().flat_map(|(_, bytes)| bytes.iter().copied()).collect();
        self.written.fill(false);
        let seen = visit(&bytes, &joined);
        self.hour += 1;
        Ok(seen)
    }
}

pub struct JournalStore {
    store: replay_columnar::store::Store,
    journal: replay_columnar::store::journal::Journal,
    writers: recorder_derive_framework::framework::Writers,
    columns: Vec<usize>,
}

impl JournalStore {
    pub fn new(writers: recorder_derive_framework::framework::Writers) -> Self {
        let kinds = schema().unwrap();
        let columns = kinds.iter().map(Vec::len).collect();
        let mut store = replay_columnar::store::Store::new(kinds, replay_recording::schema::keeps_last().to_vec());
        store.declare_logs(&replay_data::rows::logs()).unwrap();
        let journal = replay_columnar::store::journal::Journal::leaving(&writers.tables(), replay_recording::schema::names());
        Self { store, journal, writers, columns }
    }

    pub fn empty() -> Self {
        Self::new(recorder_derive_framework::framework::Writers::new(Vec::new()))
    }

    pub fn begin(&mut self, first: i32) {
        self.store.begin_run(first);
        self.journal = replay_columnar::store::journal::Journal::leaving(&self.writers.tables(), replay_recording::schema::names());
        self.writers.start_run();
    }

    pub fn apply(&mut self, header: &[u8], sections: &[u8]) -> &replay_columnar::store::Store {
        let manifest = Manifest::read(header, &self.columns).unwrap();
        self.journal.begin_hour(&mut self.store, &manifest).unwrap();
        let mut at = 0;
        for section in &manifest.sections {
            let end = at + section.bytes as usize;
            self.journal.section(&mut self.store, section, &sections[at..end]).unwrap();
            at = end;
        }
        assert_eq!(at, sections.len());
        self.journal.applied(&mut self.store);
        self.writers.hour(manifest.branch, manifest.hour, self.store.first_of_run(), &mut self.store).unwrap();
        self.store.end_hour(&mut replay_columnar::unit::Discard).unwrap();
        self.journal.moved(&mut self.store);
        &self.store
    }

    pub fn store(&self) -> &replay_columnar::store::Store {
        &self.store
    }
}

pub fn stores_at(first: i32, count: u32, mut write: impl FnMut(&mut Synthetic, u32), mut seen: impl FnMut(&replay_columnar::store::Store, i32)) {
    let mut journal = JournalStore::empty();
    journal.begin(first);
    let mut synthetic = Synthetic::new(1, first).unwrap();
    for ordinal in 0..count {
        write(&mut synthetic, ordinal);
        synthetic.end_encoded(|header, sections| {
            let store = journal.apply(header, sections);
            seen(store, store.hour());
        }).unwrap();
    }
}

pub fn stores(count: u32, write: impl FnMut(&mut Synthetic, u32), seen: impl FnMut(&replay_columnar::store::Store, i32)) {
    stores_at(0, count, write, seen);
}
