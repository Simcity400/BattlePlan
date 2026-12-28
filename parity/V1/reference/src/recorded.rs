use crate::form::Held;
use recording::source::Source as _;
use recording_format::{Field, Hour, OwnedCell, RecordingFile, RunId, epoch::{ALL_CHUNKS, Epoch}, standing::Standing};
use recording_format::lexicon::Lexicon;
use replay_columnar::state::Kind;
use replay_data::rows::TableId;
use std::{collections::BTreeSet, io, sync::Arc};

fn other(error: impl std::fmt::Display) -> io::Error {
    io::Error::other(error.to_string())
}

pub fn open(path: &str) -> io::Result<Arc<RecordingFile>> {
    Ok(Arc::new(RecordingFile::open(Arc::new(std::fs::File::open(path)?)).map_err(other)?))
}

pub fn print_runs(path: &str) -> io::Result<()> {
    for run in open(path)?.runs() {
        println!("run {} first {} through {} hours {}", run.run.0, run.first, run.through, run.through - run.first + 1);
    }
    Ok(())
}

struct Column {
    at: usize,
    kind: Kind,
    now: Vec<Cell>,
    epoch: Option<Box<Epoch>>,
    next: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Absent,
    There(Arc<Held>),
}

pub fn extreme(kind: Kind, choice: usize) -> Option<Held> {
    let wide = matches!(kind, Kind::I64 | Kind::OptionalI64);
    if !wide && !matches!(kind, Kind::I32 | Kind::OptionalI32) {
        return None;
    }
    let values = if wide { [i64::MIN, i64::MAX, i64::MIN / 2, i64::MAX / 2, -1, 0] } else { [i64::from(i32::MIN), i64::from(i32::MAX), i64::from(i32::MIN / 2), i64::from(i32::MAX / 2), -1, 0] };
    Some(Held::Number(cut(kind, values[choice % values.len()] as u64)))
}

fn cut(kind: Kind, bits: u64) -> u64 {
    match kind {
        Kind::U8 => u64::from(bits as u8),
        Kind::I8 => bits as i8 as i64 as u64,
        Kind::U16 => u64::from(bits as u16),
        Kind::I16 => bits as i16 as i64 as u64,
        Kind::U32 | Kind::OptionalU32 => u64::from(bits as u32),
        Kind::I32 | Kind::OptionalI32 => bits as i32 as i64 as u64,
        Kind::Bool => u64::from(bits != 0),
        _ => bits,
    }
}

fn held(kind: Kind, cell: OwnedCell) -> Cell {
    let optional32 = matches!(kind, Kind::OptionalI32 | Kind::OptionalU32);
    let optional64 = matches!(kind, Kind::OptionalI64 | Kind::OptionalU64);
    Cell::There(Arc::new(match cell {
        OwnedCell::Absent => return Cell::Absent,
        OwnedCell::Unrecorded => Held::Unrecorded,
        OwnedCell::Missing(_) => Held::Missing,
        OwnedCell::Number(number) if optional32 && number == recording_format::cell::OPTIONAL_NONE => Held::Missing,
        OwnedCell::Number(number) => Held::Number(cut(kind, number as u64)),
        OwnedCell::Bytes(bytes) if optional64 && bytes.is_empty() => Held::Missing,
        OwnedCell::Bytes(bytes) if optional64 => Held::Number(u64::from_le_bytes(bytes[..8].try_into().unwrap())),
        OwnedCell::Bytes(bytes) if kind == Kind::Bytes => Held::Text(bytes),
        OwnedCell::Bytes(bytes) => Held::List(bytes),
    }))
}

impl Column {
    fn put(&mut self, ordinal: usize, cell: Cell, changed: &mut BTreeSet<u32>) {
        if ordinal >= self.now.len() {
            self.now.resize(ordinal + 1, Cell::Absent);
        }
        if self.now[ordinal] != cell {
            self.now[ordinal] = cell;
            changed.insert(ordinal as u32);
        }
    }

    fn go(&mut self, file: &RecordingFile, dir: &recording_format::RunDir, table: usize, hour: Hour, changed: &mut BTreeSet<u32>) -> io::Result<()> {
        if self.epoch.as_ref().is_none_or(|epoch| !epoch.holds(hour)) {
            let Some(entry) = file.epoch_entry(dir, table, self.at, hour).map_err(other)? else { return Ok(()) };
            let epoch = Box::new(file.epoch(&entry, ALL_CHUNKS).map_err(other)?);
            let column = epoch.column_at(hour);
            for ordinal in 0..column.len().max(self.now.len()) {
                self.put(ordinal, held(self.kind, column.get(ordinal as u32, &epoch).owned()), changed);
            }
            self.next = epoch.through(hour);
            self.epoch = Some(epoch);
            return Ok(());
        }
        let epoch = self.epoch.take().unwrap();
        while self.next < epoch.changes.len() && epoch.change(self.next).0 <= hour {
            let (_, ordinal, cell) = epoch.change(self.next);
            self.put(ordinal as usize, held(self.kind, cell.owned()), changed);
            self.next += 1;
        }
        self.epoch = Some(epoch);
        Ok(())
    }
}

pub struct Table {
    pub id: TableId,
    at: Option<usize>,
    refresh: recording_format::Refresh,
    alive: Column,
    columns: Vec<Column>,
    keys: Vec<u128>,
    marks: [Vec<Hour>; 2],
    pub changed: BTreeSet<u32>,
}

pub enum Stand {
    Complete,
    Truncated(u32),
    Unavailable(Vec<u8>),
    NotRecorded,
}

pub struct Recorded {
    pub file: Arc<RecordingFile>,
    dir: recording_format::RunDir,
    lexicon: Lexicon,
    pub tables: Vec<Table>,
}

impl Recorded {
    pub fn new(path: &str, run: u32, tables: &[TableId], kinds: &[Vec<Kind>]) -> io::Result<Recorded> {
        let file = open(path)?;
        let dir = file.run_dir(RunId(run)).map_err(other)?;
        let lexicon = file.lexicon(&dir).map_err(other)?;
        let source = recording::RecordingSource::open(Arc::new(std::fs::File::open(path)?)).map_err(|refused| io::Error::other(format!("{refused:?}")))?;
        let marks = source.marks(recording::RunId(run))?;
        let mut held = Vec::new();
        for &id in tables {
            let kinds = &kinds[id.index()];
            let at = dir.tables.iter().position(|table| table.spec.table == id.into() && table.spec.fields() == kinds.len());
            let column = |field: Field, kind: Kind| Column { at: at.and_then(|at| dir.tables[at].spec.column(field)).unwrap_or(usize::MAX), kind, now: Vec::new(), epoch: None, next: 0 };
            let keys = match at {
                Some(at) => {
                    let map = file.keys(&dir.tables[at]).map_err(other)?;
                    (0..dir.tables[at].keys).map(|ordinal| map.key(ordinal).expect("a key")).collect()
                }
                None => Vec::new(),
            };
            let of = marks.as_ref().map(|marks| marks.of(recording::TableId::from(id))).cloned().unwrap_or_default();
            let mut read: Vec<Hour> = of.read.iter().chain(&of.whole).copied().collect();
            read.sort_unstable();
            held.push(Table {
                id,
                at,
                refresh: recording_format::Refresh::of(replay_data::cadence::cadence(id)),
                alive: column(Field::Alive, Kind::I64),
                columns: kinds.iter().enumerate().map(|(field, &kind)| column(Field::Value(field as u16), kind)).collect(),
                keys,
                marks: [read, of.unread.clone()],
                changed: BTreeSet::new(),
            });
        }
        Ok(Recorded { file, dir, lexicon, tables: held })
    }

    pub fn go(&mut self, hour: Hour) -> io::Result<()> {
        for table in &mut self.tables {
            let Some(at) = table.at else { continue };
            for column in std::iter::once(&mut table.alive).chain(&mut table.columns) {
                if column.at != usize::MAX {
                    column.go(&self.file, &self.dir, at, hour, &mut table.changed)?;
                }
            }
        }
        Ok(())
    }

    pub fn stand(&self, table: usize, hour: Hour) -> Stand {
        let Some(at) = self.tables[table].at else { return Stand::NotRecorded };
        let text = |id: recording_format::ReasonId| self.lexicon.get(id).unwrap_or("").as_bytes().to_vec();
        match self.dir.tables[at].standings.at(hour) {
            Some(Standing::Complete) => Stand::Complete,
            Some(Standing::Truncated { missing }) => Stand::Truncated(missing),
            Some(Standing::Unavailable(reason) | Standing::Withheld(reason)) => Stand::Unavailable(text(reason)),
            Some(Standing::NotRecorded(_)) | None => Stand::NotRecorded,
        }
    }
}

impl Table {
    pub fn read(&self, hour: Hour) -> bool {
        if self.marks[0].binary_search(&hour).is_ok() {
            true
        } else if self.marks[1].binary_search(&hour).is_ok() {
            false
        } else {
            recording_format::marks::scheduled(self.refresh, hour)
        }
    }

    pub fn kind(&self, column: usize) -> Kind {
        self.columns[column].kind
    }

    pub fn key(&self, ordinal: u32) -> u128 {
        self.keys[ordinal as usize]
    }

    pub fn rows(&self) -> usize {
        self.alive.now.len()
    }

    pub fn birth(&self, ordinal: u32) -> Option<i64> {
        match self.alive.now.get(ordinal as usize) {
            Some(Cell::There(held)) => match **held {
                Held::Number(birth) => Some(birth as i64),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn cells(&self, ordinal: u32) -> Vec<Arc<Held>> {
        self.columns.iter().map(|column| match column.now.get(ordinal as usize) {
            Some(Cell::There(held)) => Arc::clone(held),
            _ => Arc::new(Held::Unrecorded),
        }).collect()
    }
}
