use std::borrow::Cow;
use std::io;
use std::ops::{Range, RangeInclusive};
use std::sync::Arc;

use recording_format::cell::OPTIONAL_NONE;
use recording_format::ids::year_of;
use recording_format::{ColumnKind, FormDecl, FormKind, RecordingFile, RunDir, Shape, TableDir};
use replay_data::scope::CaptureMode;

use crate::plane::{ABSENT, Changes, MISSING, NONE, Plane, UNRECORDED};
use crate::source::{Amendment, Chunks, Epoch, EpochEntry, Lexicon, LogRows, Parent, RunInfo, Segment, Source, SummaryRows, TableInfo, YearPage, kind_of};
use crate::{Carry, Cell, ColumnId, Evidence, Facts, Field, Hour, Key, Kind, LogRow, Refused, Revision, RunId, Scalar, Standing, TableId};

pub(crate) struct File {
    file: RecordingFile,
    revision: Revision,
    runs: Vec<RunInfo>,
    dirs: Vec<RunDir>,
    facts: Facts,
}

fn refused(error: recording_format::Refused) -> Refused {
    Refused::new(error.name(), error.to_string())
}

fn text(lexicon: &recording_format::Lexicon, id: recording_format::StringId) -> Arc<str> {
    Arc::from(lexicon.get(id).unwrap_or_default())
}

fn standing(held: recording_format::Standing, lexicon: &recording_format::Lexicon) -> Standing {
    match held {
        recording_format::Standing::Complete => Standing::Complete,
        recording_format::Standing::Truncated { missing } => Standing::Truncated { missing },
        recording_format::Standing::Unavailable(reason) => Standing::Unavailable(text(lexicon, reason)),
        recording_format::Standing::NotRecorded(reason) => Standing::NotRecorded(text(lexicon, reason)),
        recording_format::Standing::Withheld(reason) => Standing::Withheld(text(lexicon, reason)),
    }
}

fn evidence(held: recording_format::Evidence) -> Evidence {
    match held {
        recording_format::Evidence::Counters => Evidence::Counters,
        recording_format::Evidence::Only => Evidence::Only,
        recording_format::Evidence::Process => Evidence::Process,
    }
}

fn form(table: TableId, forms: &[FormDecl]) -> Option<&FormDecl> {
    match table {
        TableId::Form(id) | TableId::Carry(id) => forms.get(usize::from(id.0)),
        TableId::Recorded(_) => None,
    }
}

fn kinds(table: &TableDir) -> Vec<Kind> {
    let values: Vec<ColumnKind> = table.spec.columns.iter().filter(|column| matches!(column.field, Field::Value(_))).map(|column| column.kind).collect();
    if let Some(recorded) = table.spec.table.recorded() {
        let schema = recorded.schema();
        if schema.len() == values.len() {
            return schema.iter().map(|&kind| kind_of(kind)).collect();
        }
    }
    values
        .iter()
        .map(|kind| match kind {
            ColumnKind::Number => Kind::I64,
            ColumnKind::Bytes => Kind::Opaque,
        })
        .collect()
}

fn title(table: TableId, forms: &[FormDecl]) -> Arc<str> {
    match (table.recorded(), form(table, forms)) {
        (Some(recorded), _) => Arc::from(format!("{recorded:?}")),
        (None, Some(declared)) => Arc::from(declared.name.as_str()),
        (None, None) => Arc::from(format!("{table:?}")),
    }
}

fn run_info(dir: &RunDir, lexicon: &recording_format::Lexicon, forms: &[FormDecl]) -> RunInfo {
    let last_year = year_of(dir.start.first, dir.through.max(dir.start.first)) + 1;
    let mut tables: Vec<TableInfo> = dir
        .tables
        .iter()
        .map(|table| {
            let declared = form(table.spec.table, forms);
            let kinds = kinds(table);
            let added = match declared.map(|declared| declared.kind) {
                Some(FormKind::Totals) => (0..kinds.len() as u16).filter(|column| column % 2 == 0).collect(),
                _ => Vec::new(),
            };
            TableInfo {
                table: table.spec.table,
                title: title(table.spec.table, forms),
                kinds,
                owner: None,
                log: table.spec.shape == Shape::Log,
                truncatable: table.spec.truncatable,
                carry: declared.map_or(Carry::Local, |declared| declared.carry),
                added,
                refresh: table.spec.refresh,
                standing: table.standings.runs().iter().map(|&(hour, held)| (hour, standing(held, lexicon))).collect(),
                years: table.columns.iter().map(|column| column.years.len() as u32).max().unwrap_or(0).max(last_year),
            }
        })
        .collect();
    tables.sort_by_key(|table| table.table);
    let parent = dir.start.join.map(|join| Parent { run: join.parent, hour: join.hour, evidence: evidence(join.evidence), carried: join.carried });
    RunInfo {
        id: dir.run,
        first: dir.start.first,
        last: dir.through,
        live: !dir.finished,
        mode: CaptureMode::Full,
        segments: vec![Segment { first: dir.start.first, last: dir.through, gap_after: None }],
        parent,
        candidates: Vec::new(),
        tables,
    }
}

impl File {
    pub fn open(read: Arc<dyn crate::ReadAt + Send + Sync>) -> Result<File, Refused> {
        let file = RecordingFile::open(read).map_err(refused)?;
        let held = file.revision();
        let revision = Revision { number: held.number, length: held.length, root: held.root };
        let forms = file.root().forms.clone();
        let mut runs = Vec::with_capacity(file.runs().len());
        let mut dirs = Vec::with_capacity(file.runs().len());
        for listed in file.runs() {
            let dir = file.run_dir(listed.run).map_err(refused)?;
            let lexicon = file.lexicon(&dir).map_err(refused)?;
            runs.push(run_info(&dir, &lexicon, &forms));
            dirs.push(dir);
        }
        Ok(File { file, revision, runs, dirs, facts: Facts::default() })
    }

    fn dir(&self, run: RunId) -> io::Result<&RunDir> {
        self.runs.binary_search_by_key(&run, |held| held.id).map(|at| &self.dirs[at]).map_err(|_| io::Error::other(format!("session {} is not in this recording", run.0)))
    }

    fn table(&self, run: RunId, table: TableId) -> io::Result<(&RunDir, &TableDir)> {
        let dir = self.dir(run)?;
        let held = dir.table(table).ok_or_else(|| io::Error::other(format!("session {} holds no table {table:?}", run.0)))?;
        Ok((dir, held))
    }

    fn info(&self, run: RunId, table: TableId) -> io::Result<&TableInfo> {
        let at = self.runs.binary_search_by_key(&run, |held| held.id).map_err(|_| io::Error::other(format!("session {} is not in this recording", run.0)))?;
        self.runs[at].table(table).ok_or_else(|| io::Error::other(format!("session {} holds no table {table:?}", run.0)))
    }

    fn row_bound(&self, table: &TableDir, hour: Hour, through: bool) -> io::Result<u64> {
        for block in &table.log_blocks {
            let after = if through { block.first > hour } else { block.first >= hour };
            if after {
                return Ok(block.first_row);
            }
            let inside = if through { block.last > hour } else { block.last >= hour };
            if inside {
                let rows = self.file.log_rows(block)?;
                let within = if through { rows.born.partition_point(|&born| born <= hour) } else { rows.born.partition_point(|&born| born < hour) };
                return Ok(rows.first_row + within as u64);
            }
        }
        Ok(table.rows())
    }
}

fn number(kind: Kind, value: i64) -> Scalar<'static> {
    match kind {
        Kind::OptionalI32 | Kind::OptionalU32 if value == OPTIONAL_NONE => Scalar::None,
        Kind::I8 | Kind::I16 | Kind::I32 | Kind::I64 | Kind::OptionalI32 | Kind::OptionalI64 => Scalar::Int(value),
        Kind::Bool => Scalar::Bool(value != 0),
        _ => Scalar::Uint(value as u64),
    }
}

fn owned(cell: recording_format::Cell<'_>, kind: Kind) -> Cell<'static> {
    match cell {
        recording_format::Cell::Value(recording_format::Value::Number(value)) => Cell::Value(number(kind, value)),
        recording_format::Cell::Value(recording_format::Value::Bytes(bytes)) => match kind {
            Kind::OptionalI64 | Kind::OptionalU64 => match <[u8; 8]>::try_from(bytes) {
                Ok(bits) if kind == Kind::OptionalI64 => Cell::Value(Scalar::Int(i64::from_le_bytes(bits))),
                Ok(bits) => Cell::Value(Scalar::Uint(u64::from_le_bytes(bits))),
                Err(_) => Cell::Value(Scalar::None),
            },
            _ => Cell::Value(Scalar::Bytes(Cow::Owned(bytes.to_vec()))),
        },
        recording_format::Cell::Missing(reason) => Cell::Missing(reason),
        recording_format::Cell::Unrecorded => Cell::Unrecorded,
        recording_format::Cell::Absent => Cell::Absent,
    }
}

fn word(kind: Kind, value: i64) -> u64 {
    match kind {
        Kind::OptionalI32 | Kind::OptionalU32 if value == OPTIONAL_NONE => NONE,
        Kind::OptionalI32 | Kind::OptionalU32 => u64::from(value as u32),
        _ => value as u64,
    }
}

fn plane_push(plane: &mut Plane, kind: Kind, cell: recording_format::Cell<'_>) {
    match cell {
        recording_format::Cell::Value(recording_format::Value::Number(value)) => plane.push_value(word(kind, value)),
        recording_format::Cell::Value(recording_format::Value::Bytes(bytes)) => plane.push_bytes(bytes),
        recording_format::Cell::Missing(reason) => plane.push_state(MISSING, reason.0),
        recording_format::Cell::Unrecorded => plane.push_state(UNRECORDED, 0),
        recording_format::Cell::Absent => plane.push_state(ABSENT, 0),
    }
}

fn changes_push(changes: &mut Changes, kind: Kind, hour: Hour, ordinal: u32, cell: recording_format::Cell<'_>, alive: bool) {
    match cell {
        recording_format::Cell::Value(recording_format::Value::Number(_)) if alive => changes.push_value(hour, ordinal, u64::from(hour as u32)),
        recording_format::Cell::Value(recording_format::Value::Number(value)) => changes.push_value(hour, ordinal, word(kind, value)),
        recording_format::Cell::Value(recording_format::Value::Bytes(bytes)) => changes.push_bytes(hour, ordinal, bytes),
        recording_format::Cell::Missing(reason) => changes.push_state(hour, ordinal, MISSING, reason.0),
        recording_format::Cell::Unrecorded => changes.push_state(hour, ordinal, UNRECORDED, 0),
        recording_format::Cell::Absent => changes.push_state(hour, ordinal, ABSENT, 0),
    }
}

fn convert(decoded: &recording_format::Epoch, kind: Kind, alive: bool) -> Epoch {
    let mut snapshot = Plane::new(kind);
    for ordinal in 0..decoded.keys() {
        plane_push(&mut snapshot, kind, decoded.snapshot_cell(ordinal as u32));
    }
    let mut changes = Changes::new(kind);
    for at in 0..decoded.changes.len() {
        let (hour, ordinal, cell) = decoded.change(at);
        changes_push(&mut changes, kind, hour, ordinal, cell, alive);
    }
    Epoch { first: decoded.first, last: decoded.last, snapshot, changes }
}

impl Source for File {
    fn revision(&self) -> Revision {
        self.revision
    }

    fn facts(&self) -> &Facts {
        &self.facts
    }

    fn runs(&self) -> &[RunInfo] {
        &self.runs
    }

    fn year(&self, run: RunId, column: ColumnId, year: u32) -> io::Result<YearPage> {
        let (dir, table) = self.table(run, column.table)?;
        let at = table.spec.column(column.field).ok_or_else(|| io::Error::other(format!("{:?} has no column {:?}", column.table, column.field)))?;
        let held = &table.columns[at];
        let mut epochs: Vec<EpochEntry> = match held.years.get(year as usize) {
            Some(Some(extent)) => self.file.year_page(extent)?.epochs,
            _ => Vec::new(),
        };
        epochs.extend(held.recent.iter().copied().filter(|entry| year_of(dir.start.first, entry.first) == year));
        epochs.sort_by_key(|entry| entry.first);
        epochs.dedup_by_key(|entry| entry.first);
        Ok(YearPage { epochs })
    }

    fn epoch(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks) -> io::Result<Epoch> {
        let _ = chunks;
        let kind = self.info(run, column.table)?.kind(column.field).ok_or_else(|| io::Error::other(format!("{:?} has no column {:?}", column.table, column.field)))?;
        let decoded = self.file.epoch(entry)?;
        Ok(convert(&decoded, kind, column.field == Field::Alive))
    }

    fn keys(&self, run: RunId, table: TableId) -> io::Result<Vec<Key>> {
        let (_, held) = self.table(run, table)?;
        Ok(self.file.keys(held)?.keys().to_vec())
    }

    fn lexicon(&self, run: RunId) -> io::Result<Lexicon> {
        let held = self.file.lexicon(self.dir(run)?)?;
        let mut lexicon = Lexicon::default();
        for id in 0..held.len() {
            lexicon.push(held.get(recording_format::StringId(id as u32)).unwrap_or_default());
        }
        Ok(lexicon)
    }

    fn log(&self, run: RunId, table: TableId, rows: Range<u64>) -> io::Result<LogRows> {
        let (_, held) = self.table(run, table)?;
        let kinds = &self.info(run, table)?.kinds;
        let columns = kinds.len();
        let mut out = LogRows { columns, rows: Vec::new(), cells: Vec::new(), amendments: Vec::new() };
        for block in held.log_blocks.iter().filter(|block| block.first_row < rows.end && block.first_row + u64::from(block.rows) > rows.start) {
            let decoded = self.file.log_rows(block)?;
            for at in 0..decoded.rows() {
                let row = decoded.first_row + at as u64;
                if !rows.contains(&row) {
                    continue;
                }
                out.rows.push(LogRow { row, key: decoded.keys[at], born: decoded.born[at] });
                for (field, &kind) in kinds.iter().enumerate() {
                    out.cells.push(owned(decoded.cell(at, field), kind));
                }
            }
        }
        let column_kinds: Vec<ColumnKind> = held.spec.columns.iter().map(|column| column.kind).collect();
        for entry in held.amendments.iter().filter(|entry| entry.low < rows.end && entry.high >= rows.start) {
            let decoded = self.file.amendments(entry, &column_kinds)?;
            for at in 0..decoded.len() {
                let row = decoded.rows[at];
                if !rows.contains(&row) {
                    continue;
                }
                let field = decoded.fields[at];
                let kind = kinds.get(usize::from(field)).copied().unwrap_or(Kind::I64);
                out.amendments.push(Amendment { hour: decoded.hours[at], row, column: field, cell: owned(decoded.cell(at), kind) });
            }
        }
        out.amendments.sort_by_key(|amendment| amendment.hour);
        Ok(out)
    }

    fn births(&self, run: RunId, table: TableId, hours: RangeInclusive<Hour>) -> io::Result<Range<u64>> {
        let (_, held) = self.table(run, table)?;
        let low = self.row_bound(held, *hours.start(), false)?;
        let high = self.row_bound(held, *hours.end(), true)?;
        Ok(low..high.max(low))
    }

    fn levels(&self) -> &[u32] {
        &[]
    }

    fn summary(&self, run: RunId, column: ColumnId, width: u32, first: Hour, count: u32) -> io::Result<SummaryRows> {
        let _ = (run, column, width, first, count);
        Err(io::Error::other("this recording holds no chart summaries"))
    }
}
