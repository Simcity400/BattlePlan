use recording_format::{Cell, ColumnKind, EpochCursor, EpochEntry, EpochSink, Field, Hour, KeyMap, Lexicon, LogBlockEntry, LogRows, RecordingFile, Refused, RunDir, Shape, Standing, TableDir, Value, marks::scheduled};
use recording_writer::spec::store_kinds;
use replay::campaign::file::{SESSION_FACTS, read_records, reading};
use replay_capture_spool::spool::{Record, encode_record};
use replay_columnar::{
    envelope::{self, UNIT_ORDINALS},
    manifest::{DELETES, INSERTS, Manifest, Section, Status},
    state::Kind,
    writer::Dictionary,
};
use replay_data::{format::FormatVersion, rows::TableId};
use replay_journal::{
    capture::Capture,
    columnar_journal::{JournalWriter, Witness},
    multiplied::{HeldCell, RowsOfHour, section_of},
    schema::schema,
};
use replay_recording::{
    branches::{BranchReason, BranchStart, Parentage},
    identity::IdentityCodec,
};
use std::{io, path::Path, sync::Arc};

fn invalid(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

#[derive(Debug)]
pub struct Stretch {
    pub first: Hour,
    pub hours: u32,
    pub bytes: u64,
    pub cells: u64,
}

struct Changed<'a>(Option<(Hour, &'a mut Vec<u32>)>);

impl EpochSink for Changed<'_> {
    fn begin(&mut self, _: ColumnKind, _: Hour, _: Hour, _: usize, _: usize) -> Result<(), Refused> {
        Ok(())
    }

    fn snapshot(&mut self, _: u32, _: Cell<'_>) -> Result<(), Refused> {
        Ok(())
    }

    fn snapshot_absent(&mut self, _: u32, _: usize) -> Result<(), Refused> {
        Ok(())
    }

    fn part(&mut self, _: Hour, _: Hour, _: usize) -> Result<(), Refused> {
        Ok(())
    }

    fn change(&mut self, hour: Hour, ordinal: u32, _: Cell<'_>) -> Result<(), Refused> {
        if let Some((from, changed)) = &mut self.0
            && *from <= hour
        {
            changed.push(ordinal);
        }
        Ok(())
    }

    fn end(&mut self, _: Hour) -> Result<(), Refused> {
        Ok(())
    }
}

struct Column {
    entries: Vec<EpochEntry>,
    next: usize,
    cursor: Option<(usize, EpochCursor<Vec<u8>>)>,
    changed: Vec<u32>,
}

impl Column {
    fn open(file: &RecordingFile, table: &TableDir, column: usize) -> io::Result<Self> {
        let held = &table.columns[column];
        let mut entries = Vec::new();
        for page in held.years.iter().flatten() {
            entries.extend(file.year_page(page)?.epochs);
        }
        entries.extend(held.recent.iter().cloned());
        entries.sort_by_key(|entry| entry.first);
        entries.dedup_by_key(|entry| entry.first);
        Ok(Self { entries, next: 0, cursor: None, changed: Vec::new() })
    }

    fn cell(&self, ordinal: u32) -> Cell<'_> {
        self.cursor.as_ref().map_or(Cell::Absent, |(_, cursor)| cursor.current_cell(ordinal))
    }

    fn to(&mut self, file: &RecordingFile, hour: Hour) -> io::Result<()> {
        self.changed.clear();
        let through = self.entries.partition_point(|entry| entry.first <= hour);
        if through > self.next {
            self.next = through;
            let entry = &self.entries[through - 1];
            let mut cursor = EpochCursor::default();
            let mut since = Vec::new();
            file.reopen_streaming(entry, &mut cursor, &mut Changed(None))?;
            file.advance_streaming(entry, &mut cursor, hour, &mut Changed(Some((entry.first, &mut since))))?;
            let snapshot = cursor.keys() as u32;
            since.retain(|&ordinal| ordinal >= snapshot);
            since.sort_unstable();
            since.dedup();
            for ordinal in (0..snapshot).chain(since) {
                if cursor.current_cell(ordinal) != self.cell(ordinal) {
                    self.changed.push(ordinal);
                }
            }
            self.cursor = Some((through - 1, cursor));
        } else if let Some((entry, cursor)) = &mut self.cursor
            && hour <= self.entries[*entry].last
            && cursor.next_change().is_some_and(|next| next <= hour)
        {
            file.advance_streaming(&self.entries[*entry], cursor, hour, &mut Changed(Some((hour, &mut self.changed))))?;
            self.changed.sort_unstable();
            self.changed.dedup();
        }
        Ok(())
    }
}

fn held(kind: Kind, cell: Cell<'_>, strings: &mut Dictionary) -> io::Result<HeldCell> {
    Ok(match cell {
        Cell::Absent | Cell::Unrecorded => HeldCell::Unrecorded,
        Cell::Missing(_) => HeldCell::Missing,
        Cell::Value(Value::Number(recording_format::cell::OPTIONAL_NONE)) if matches!(kind, Kind::OptionalI32 | Kind::OptionalU32) => HeldCell::Missing,
        Cell::Value(Value::Number(number)) => HeldCell::Number(number),
        Cell::Value(Value::Bytes(text)) if kind == Kind::Bytes => HeldCell::Text(strings.intern(text)?),
        Cell::Value(Value::Bytes(bytes)) => HeldCell::Bytes(bytes.to_vec()),
    })
}

#[derive(Default)]
struct Slots {
    held: Vec<Option<u32>>,
    free: Vec<u32>,
    freed: Vec<u32>,
    next: u32,
}

impl Slots {
    fn of(&self, ordinal: u32) -> Option<u32> {
        self.held.get(ordinal as usize).copied().flatten()
    }

    fn take(&mut self) -> u32 {
        self.free.pop().unwrap_or_else(|| {
            self.next += 1;
            self.next - 1
        })
    }

    fn place(&mut self, ordinal: u32) -> u32 {
        let slot = self.take();
        if self.held.len() <= ordinal as usize {
            self.held.resize(ordinal as usize + 1, None);
        }
        self.held[ordinal as usize] = Some(slot);
        slot
    }

    fn free(&mut self, ordinal: u32) -> Option<u32> {
        let slot = self.held.get_mut(ordinal as usize)?.take()?;
        self.freed.push(slot);
        Some(slot)
    }

    fn end_hour(&mut self) {
        self.free.append(&mut self.freed);
    }
}

struct State {
    alive: Column,
    read: Option<Column>,
    values: Vec<Option<Column>>,
    keys: KeyMap,
    slots: Slots,
}

struct Log {
    blocks: Vec<LogBlockEntry>,
    next: usize,
    rows: Option<(LogRows, usize)>,
    slots: Slots,
    shown: Vec<u32>,
}

enum Rows {
    State(Box<State>),
    Log(Box<Log>),
}

struct Table<'d> {
    index: usize,
    dir: &'d TableDir,
    kinds: Vec<Kind>,
    rows: Rows,
}

impl<'d> Table<'d> {
    fn open(file: &RecordingFile, dir: &'d TableDir, index: usize, kinds: Vec<Kind>) -> io::Result<Self> {
        let rows = if dir.spec.shape == Shape::Log {
            Rows::Log(Box::new(Log { blocks: dir.log_blocks.clone(), next: 0, rows: None, slots: Slots::default(), shown: Vec::new() }))
        } else {
            let column = |field: Field| dir.spec.column(field).map(|at| Column::open(file, dir, at)).transpose();
            let values = (0..kinds.len()).map(|field| column(Field::Value(field as u16))).collect::<io::Result<_>>()?;
            let alive = column(Field::Alive)?.ok_or_else(|| invalid("a state table without its rows' lives"))?;
            Rows::State(Box::new(State { alive, read: column(Field::Read)?, values, keys: file.keys(dir)?, slots: Slots::default() }))
        };
        Ok(Self { index, dir, kinds, rows })
    }

    fn status(&self, hour: Hour, lexicon: &Lexicon, strings: &mut Dictionary) -> io::Result<Status> {
        Ok(match self.dir.standings.at(hour) {
            Some(Standing::Complete) => Status::Complete,
            Some(Standing::Truncated { missing }) => Status::Truncated { missing },
            Some(Standing::Unavailable(reason)) => Status::Unavailable { reason: strings.intern(lexicon.get(reason).unwrap_or_default().as_bytes())? },
            None | Some(Standing::NotRecorded(_) | Standing::Withheld(_)) => Status::NotRecorded,
        })
    }

    fn hour(&mut self, file: &RecordingFile, hour: Hour, first: bool, truncated: bool, strings: &mut Dictionary) -> io::Result<Option<RowsOfHour>> {
        let out = match &mut self.rows {
            Rows::State(state) => state.hour(file, hour, truncated, &self.kinds, strings)?,
            Rows::Log(log) => log.hour(file, hour, first, truncated, &self.kinds, strings)?,
        };
        let empty = out.deleted.is_empty() && out.inserted.is_empty() && out.written.is_empty();
        Ok((!empty || truncated).then_some(out))
    }
}

impl State {
    fn hour(&mut self, file: &RecordingFile, hour: Hour, truncated: bool, kinds: &[Kind], strings: &mut Dictionary) -> io::Result<RowsOfHour> {
        self.alive.to(file, hour)?;
        for column in self.read.iter_mut().chain(self.values.iter_mut().flatten()) {
            column.to(file, hour)?;
        }
        let mut out = RowsOfHour::default();
        let mut born = Vec::new();
        for &ordinal in &self.alive.changed {
            let alive = matches!(self.alive.cell(ordinal), Cell::Value(Value::Number(_)));
            match (alive, self.slots.of(ordinal)) {
                (true, None) => born.push(ordinal),
                (false, Some(_)) => out.deleted.extend(self.slots.free(ordinal)),
                _ => {}
            }
        }
        out.deleted.sort_unstable();
        for (field, column) in self.values.iter().enumerate().filter_map(|(field, column)| Some((field, column.as_ref()?))) {
            let mut cells = Vec::new();
            for &ordinal in &column.changed {
                if let Some(slot) = self.slots.of(ordinal) {
                    cells.push((slot, held(kinds[field], column.cell(ordinal), strings)?));
                }
            }
            if !cells.is_empty() {
                cells.sort_unstable_by_key(|&(slot, _)| slot);
                out.written.push((field, cells));
            }
        }
        if !born.is_empty() {
            let mut placed: Vec<(u32, u32)> = born.iter().map(|&ordinal| (self.slots.place(ordinal), ordinal)).collect();
            placed.sort_unstable();
            for (field, column) in self.values.iter().enumerate() {
                out.inserts.push(placed.iter().map(|&(_, ordinal)| held(kinds[field], column.as_ref().map_or(Cell::Unrecorded, |column| column.cell(ordinal)), strings)).collect::<io::Result<_>>()?);
            }
            out.inserted = placed.iter().map(|&(slot, ordinal)| (slot, self.keys.keys()[ordinal as usize])).collect();
        }
        if truncated {
            let flagged = |ordinal: u32| self.read.as_ref().is_some_and(|read| matches!(read.cell(ordinal), Cell::Value(Value::Number(1))));
            let mut read: Vec<u32> = self.slots.held.iter().enumerate().filter_map(|(ordinal, slot)| slot.filter(|_| flagged(ordinal as u32))).collect();
            read.extend(&out.deleted);
            read.extend(out.written.iter().flat_map(|(_, cells)| cells.iter().map(|(slot, _)| *slot)));
            read.sort_unstable();
            read.dedup();
            read.retain(|slot| out.inserted.binary_search_by_key(slot, |&(slot, _)| slot).is_err());
            out.read = Some(read);
        }
        self.slots.end_hour();
        Ok(out)
    }
}

impl Log {
    fn hour(&mut self, file: &RecordingFile, hour: Hour, first: bool, truncated: bool, kinds: &[Kind], strings: &mut Dictionary) -> io::Result<RowsOfHour> {
        let mut out = RowsOfHour { deleted: std::mem::take(&mut self.shown), read: truncated.then(Vec::new), ..RowsOfHour::default() };
        out.deleted.sort_unstable();
        if truncated {
            out.read = Some(out.deleted.clone());
        }
        let mut placed: Vec<(u32, u128, Vec<HeldCell>)> = Vec::new();
        loop {
            if self.rows.is_none() {
                while self.blocks.get(self.next).is_some_and(|block| block.last < hour) {
                    self.next += 1;
                }
                let Some(block) = self.blocks.get(self.next).filter(|block| block.first <= hour) else { break };
                let rows = file.log_rows(block)?;
                let at = if first { rows.born.partition_point(|&born| born < hour) } else { 0 };
                self.rows = Some((rows, at));
                self.next += 1;
            }
            let (rows, at) = self.rows.as_mut().expect("a block is held");
            while rows.born.get(*at).is_some_and(|&born| born <= hour) {
                let cell = |field: usize| if field < rows.fields.len() { rows.cell(*at, field) } else { Cell::Unrecorded };
                let cells = kinds.iter().enumerate().map(|(field, &kind)| held(kind, cell(field), strings)).collect::<io::Result<_>>()?;
                placed.push((self.slots.take(), rows.keys[*at], cells));
                *at += 1;
            }
            if *at < rows.born.len() {
                break;
            }
            self.rows = None;
        }
        for &slot in &out.deleted {
            self.slots.freed.push(slot);
        }
        self.slots.end_hour();
        placed.sort_unstable_by_key(|&(slot, ..)| slot);
        self.shown = placed.iter().map(|&(slot, ..)| slot).collect();
        out.inserted = placed.iter().map(|&(slot, key, _)| (slot, key)).collect();
        if !placed.is_empty() {
            let mut columns: Vec<Vec<HeldCell>> = vec![Vec::with_capacity(placed.len()); kinds.len()];
            for (_, _, cells) in placed {
                for (column, cell) in columns.iter_mut().zip(cells) {
                    column.push(cell);
                }
            }
            out.inserts = columns;
        }
        Ok(out)
    }
}

fn count_cells(rows: &RowsOfHour) -> u64 {
    let inserts = (rows.inserted.len() * rows.inserts.len()) as u64;
    inserts + rows.written.iter().map(|(_, cells)| cells.len() as u64).sum::<u64>()
}

pub fn write(recording: &Path, run: usize, from: Option<Hour>, hours: u32, directory: &Path, facts: &Path) -> io::Result<Stretch> {
    let file = RecordingFile::open(Arc::new(reading(recording)?))?;
    let (records, runs) = read_records(&file)?;
    let entry = runs.get(run).ok_or_else(|| invalid(format!("{} holds {} runs", recording.display(), runs.len())))?;
    let dir: RunDir = file.run_dir(entry.run)?;
    let first = from.unwrap_or(dir.start.first).max(dir.start.first);
    let last = dir.through.min(first.saturating_add_unsigned(hours) - 1);
    let session = records.sessions.last().ok_or_else(|| invalid("a recording without a session"))?;
    let campaign = campaign_id(&file, &dir, first)?;
    let (_, pack) = file.fact(SESSION_FACTS)?.ok_or_else(|| invalid("a recording without its game facts"))?;
    std::fs::create_dir_all(directory)?;
    std::fs::write(facts, pack)?;
    let mut content = Vec::new();
    session.identity.encode(&mut content)?;
    let identity = envelope::Identity { schema: envelope::schema_digest(&schema()?), campaign: campaign.clone(), content, capture_mode: session.capture_mode.byte() };
    let mut encoded = Vec::new();
    session.encode(&mut encoded)?;
    let begun = Capture {
        campaign_id: campaign,
        content: identity.content.clone(),
        capture_mode: identity.capture_mode,
        sessions: vec![encoded],
        run_sessions: Vec::new(),
        stop: None,
        format: FormatVersion::CURRENT.version(),
        journaled: 0,
        controls: Vec::new(),
    };
    let mut journal = JournalWriter::create(directory, 0, &identity.chain_bytes()?, &begun)?;
    let branch = BranchStart { id: entry.branch, session: session.id, loaded_hour: None, first_hour: first, parent: Parentage::Unknown, reason: BranchReason::SessionStart };
    journal.controls(&[encode_record(&Record::BranchStart(branch))?])?;
    let _ = journal.next_segment()?;
    journal.run(entry.branch, envelope::epoch::START, first)?;

    let lexicon = file.lexicon(&dir)?;
    let kinds = store_kinds();
    let widths: Vec<usize> = kinds.iter().map(Vec::len).collect();
    let mut tables = Vec::new();
    for table in TableId::ALL.into_iter().filter(|table| !table.is_derived()) {
        if let Some(held) = dir.tables.iter().find(|held| held.spec.table == table.into()) {
            tables.push(Table::open(&file, held, table.index(), kinds[table.index()].clone())?);
        }
    }
    let mut strings = Dictionary::new();
    let (mut bytes, mut cells) = (0, 0);
    for hour in first..=last {
        let starts = hour == first;
        let mut statuses = vec![Status::NotRecorded; widths.len()];
        let mut read = vec![0_u64; widths.len().div_ceil(64)];
        let mut sections = Vec::new();
        let mut written = Vec::new();
        for table in &mut tables {
            let index = table.index;
            statuses[index] = table.status(hour, &lexicon, &mut strings)?;
            if starts || scheduled(table.dir.spec.refresh, hour) {
                read[index / 64] |= 1 << (index % 64);
            }
            let truncated = matches!(statuses[index], Status::Truncated { .. });
            let Some(rows) = table.hour(&file, hour, starts, truncated, &mut strings)? else { continue };
            cells += count_cells(&rows);
            let section = section_of(&table.kinds, &rows)?;
            let mut columns = vec![0_u64; widths[index].div_ceil(64)];
            for (column, _) in &rows.written {
                columns[column / 64] |= 1 << (column % 64);
            }
            let ops = if rows.inserted.is_empty() { 0 } else { INSERTS } | if rows.deleted.is_empty() { 0 } else { DELETES };
            sections.push(Section { table: index, bytes: section.len() as u64, columns, ops });
            written.push(section);
        }
        let appends = strings.take_appended();
        let manifest = Manifest {
            branch: entry.branch,
            hour,
            flags: 0,
            total_ns: 0,
            pool_bytes: 0,
            dropped_frames: 0,
            appends: appends.iter().map(|text| &text[..]).collect(),
            statuses,
            read,
            samples: Vec::new(),
            sections,
        }
        .write(&widths)?;
        bytes += manifest.len() as u64 + written.iter().map(|section| section.len() as u64).sum::<u64>();
        let witness = Witness { qpc: 10_000_000_u64.wrapping_mul(u64::from(hour.unsigned_abs())), load_signal: None };
        journal.hour(Some(witness), &manifest, &written.iter().map(Vec::as_slice).collect::<Vec<_>>())?;
        if (hour - first + 1) as u32 % UNIT_ORDINALS == 0 {
            let _ = journal.next_segment()?;
        }
    }
    journal.finish(None)?;
    Ok(Stretch { first, hours: (last - first + 1) as u32, bytes, cells })
}

fn campaign_id(file: &RecordingFile, dir: &RunDir, hour: Hour) -> io::Result<Vec<u8>> {
    let table = dir.tables.iter().position(|held| held.spec.table == TableId::Campaign.into()).ok_or_else(|| invalid("a recording without its campaign"))?;
    let column = dir.tables[table].spec.column(Field::Value(0)).ok_or_else(|| invalid("a campaign without its name"))?;
    recording_format::scan::column_at(file, dir, table, column, hour)?
        .into_iter()
        .flatten()
        .find_map(|cell| match cell {
            recording_format::OwnedCell::Bytes(name) => Some(name.to_vec()),
            _ => None,
        })
        .ok_or_else(|| invalid("a campaign without its name"))
}

#[derive(Debug, Default)]
pub struct Compared {
    pub tables: usize,
    pub cells: u64,
    pub rows: u64,
    pub amendments: u64,
    pub opening: Vec<(String, u64, u64)>,
    pub differ: Vec<String>,
}

struct Side {
    file: RecordingFile,
    dir: RunDir,
    lexicon: Lexicon,
}

impl Side {
    fn open(path: &Path, run: usize) -> io::Result<Self> {
        let file = RecordingFile::open(Arc::new(reading(path)?))?;
        let run = file.runs().get(run).ok_or_else(|| invalid(format!("{} holds {} runs", path.display(), file.runs().len())))?.run;
        let dir = file.run_dir(run)?;
        let lexicon = file.lexicon(&dir)?;
        Ok(Self { file, dir, lexicon })
    }

    fn named(&self, table: recording_format::TableId) -> String {
        match table {
            recording_format::TableId::Form(id) | recording_format::TableId::Carry(id) => self.file.root().forms.get(usize::from(id.0)).map_or_else(|| format!("{table:?}"), |form| form.name.clone()),
            recording_format::TableId::Recorded(_) => TableId::ALL.into_iter().find(|&held| recording_format::TableId::from(held) == table).map_or_else(
                || format!("{table:?}"),
                |held| if held.is_derived() { format!("{held:?} (derived)") } else { format!("{held:?}") },
            ),
        }
    }

    fn rows_at(&self, table: usize, hour: Hour) -> io::Result<u64> {
        let column = self.dir.tables[table].spec.column(Field::Alive).ok_or_else(|| invalid("a state table without its rows' lives"))?;
        let cells = recording_format::scan::column_at(&self.file, &self.dir, table, column, hour)?;
        Ok(cells.iter().flatten().filter(|cell| matches!(cell, recording_format::OwnedCell::Number(_))).count() as u64)
    }

    fn standing(&self, table: usize, hour: Hour) -> (Option<Standing>, String) {
        let standing = self.dir.tables[table].standings.at(hour);
        match standing {
            Some(Standing::NotRecorded(text) | Standing::Unavailable(text) | Standing::Withheld(text)) => {
                (None, format!("{:?} {}", standing.map(|held| std::mem::discriminant(&held)), self.lexicon.get(text).unwrap_or_default()))
            }
            other => (other, String::new()),
        }
    }
}

pub fn compare(left: (&Path, usize), right: (&Path, usize)) -> io::Result<Compared> {
    let (left, right) = (Side::open(left.0, left.1)?, Side::open(right.0, right.1)?);
    let first = left.dir.start.first.max(right.dir.start.first);
    let last = left.dir.through.min(right.dir.through);
    let same_start = left.dir.start.first == right.dir.start.first;
    let mut out = Compared::default();
    if same_start && left.dir.through != right.dir.through {
        out.differ.push(format!("the runs end at hours {} and {}", left.dir.through, right.dir.through));
    }
    let mut others: Vec<String> = right.dir.tables.iter().map(|table| right.named(table.spec.table)).collect();
    for (at, table) in left.dir.tables.iter().enumerate() {
        let name = left.named(table.spec.table);
        let Some(other) = right.dir.tables.iter().position(|held| right.named(held.spec.table) == name) else {
            out.differ.push(format!("{name}: only the first recording holds it"));
            continue;
        };
        others.retain(|held| *held != name);
        out.tables += 1;
        for hour in first..=last {
            if left.standing(at, hour) != right.standing(other, hour) {
                out.differ.push(format!("{name}: its standing differs at hour {hour}"));
                break;
            }
        }
        let against = &right.dir.tables[other];
        let found = match table.spec.shape {
            Shape::Log => {
                let mut found: Vec<String> = same_rows(&left.file, table, &right.file, against, (first, last), &mut out.rows)?.into_iter().collect();
                found.extend(same_amendments(&left.file, table, &right.file, against, (first, last), &mut out.amendments)?);
                found
            }
            Shape::State => {
                out.opening.push((name.clone(), left.rows_at(at, first)?, right.rows_at(other, first)?));
                same_cells(&left.file, table, &right.file, against, (first, last), same_start, &mut out.cells)?
            }
        };
        out.differ.extend(found.into_iter().map(|what| format!("{name}: {what}")));
    }
    out.differ.extend(others.into_iter().map(|name| format!("{name}: only the second recording holds it")));
    Ok(out)
}

fn same_rows(left: &RecordingFile, a: &TableDir, right: &RecordingFile, b: &TableDir, (first, last): (Hour, Hour), rows: &mut u64) -> io::Result<Option<String>> {
    let held = |file: &RecordingFile, table: &TableDir| -> io::Result<Vec<(Hour, u128, Vec<recording_format::OwnedCell>)>> {
        let mut out = Vec::new();
        for block in table.log_blocks.iter().filter(|block| block.last >= first && block.first <= last) {
            let rows = file.log_rows(block)?;
            for row in rows.born.partition_point(|&born| born < first)..rows.born.partition_point(|&born| born <= last) {
                out.push((rows.born[row], rows.keys[row], (0..rows.fields.len()).map(|field| rows.cell(row, field).owned()).collect()));
            }
        }
        out.sort_by_key(|&(hour, key, _)| (hour, key));
        Ok(out)
    };
    let (a, b) = (held(left, a)?, held(right, b)?);
    *rows += a.len() as u64;
    if a.len() != b.len() {
        return Ok(Some(format!("{} and {} log rows", a.len(), b.len())));
    }
    Ok(a.iter().zip(&b).find(|(a, b)| a != b).map(|(a, b)| format!("a log row differs: {a:?} and {b:?}")))
}

type Amended = (Hour, Hour, u128, u16, recording_format::OwnedCell);

fn amended(file: &RecordingFile, table: &TableDir, (first, last): (Hour, Hour)) -> io::Result<Vec<Amended>> {
    let kinds: Vec<ColumnKind> = table.spec.columns.iter().map(|column| column.kind).collect();
    let mut found = Vec::new();
    for entry in table.amendments.iter().filter(|entry| entry.last >= first && entry.first <= last) {
        let held = file.amendments(entry, &kinds)?;
        found.extend((0..held.len()).filter(|&at| (first..=last).contains(&held.hours[at])).map(|at| (held.rows[at], held.hours[at], held.fields[at], held.cell(at).owned())));
    }
    found.sort_by_key(|&(row, hour, field, _)| (row, hour, field));
    let mut out = Vec::with_capacity(found.len());
    let mut block: Option<(u64, LogRows)> = None;
    for (row, hour, field, cell) in found {
        if block.as_ref().is_none_or(|(from, rows)| !(*from..*from + rows.born.len() as u64).contains(&row)) {
            let entry = table.log_blocks.iter().find(|entry| (entry.first_row..entry.first_row + u64::from(entry.rows)).contains(&row)).ok_or_else(|| invalid(format!("an amendment names log row {row}, which no block holds")))?;
            block = Some((entry.first_row, file.log_rows(entry)?));
        }
        let (from, rows) = block.as_ref().expect("the row's block");
        let at = (row - from) as usize;
        if rows.born[at] >= first {
            out.push((hour, rows.born[at], rows.keys[at], field, cell));
        }
    }
    out.sort_by_key(|&(hour, born, key, field, _)| (hour, born, key, field));
    Ok(out)
}

fn same_amendments(left: &RecordingFile, a: &TableDir, right: &RecordingFile, b: &TableDir, span: (Hour, Hour), amendments: &mut u64) -> io::Result<Option<String>> {
    let (a, b) = (amended(left, a, span)?, amended(right, b, span)?);
    *amendments += a.len() as u64;
    if a.len() != b.len() {
        return Ok(Some(format!("{} and {} log amendments", a.len(), b.len())));
    }
    Ok(a.iter().zip(&b).find(|(a, b)| a != b).map(|(a, b)| format!("a log amendment differs: {a:?} and {b:?}")))
}

fn same_cells(left: &RecordingFile, a: &TableDir, right: &RecordingFile, b: &TableDir, (first, last): (Hour, Hour), same_start: bool, cells: &mut u64) -> io::Result<Vec<String>> {
    let (keys_a, keys_b) = (left.keys(a)?, right.keys(b)?);
    let of_a: std::collections::HashMap<u128, u32> = keys_a.keys().iter().zip(0..).map(|(&key, at)| (key, at)).collect();
    let of_b: std::collections::HashMap<u128, u32> = keys_b.keys().iter().zip(0..).map(|(&key, at)| (key, at)).collect();
    let mut found = Vec::new();
    for (at, column) in a.spec.columns.iter().enumerate() {
        let Some(other) = b.spec.column(column.field) else {
            found.push(format!("{:?} is only in the first recording", column.field));
            continue;
        };
        let (mut held, mut against) = (Column::open(left, a, at)?, Column::open(right, b, other)?);
        let alive = |cell: Cell<'_>| matches!(cell, Cell::Value(Value::Number(_)));
        for hour in first..=last {
            held.to(left, hour)?;
            against.to(right, hour)?;
            let keys = held.changed.iter().map(|&at| keys_a.keys()[at as usize]).chain(against.changed.iter().map(|&at| keys_b.keys()[at as usize]));
            let mut wrong = None;
            for key in keys {
                *cells += 1;
                let ours = of_a.get(&key).map_or(Cell::Absent, |&at| held.cell(at));
                let theirs = of_b.get(&key).map_or(Cell::Absent, |&at| against.cell(at));
                let same = if column.field == Field::Alive && !same_start { alive(ours) == alive(theirs) } else { ours == theirs };
                if !same {
                    wrong = Some(format!("{:?} of row {key:#x} at hour {hour} holds {ours:?} and {theirs:?}", column.field));
                    break;
                }
            }
            if let Some(wrong) = wrong {
                found.push(wrong);
                break;
            }
        }
    }
    found.extend(b.spec.columns.iter().filter(|column| a.spec.column(column.field).is_none()).map(|column| format!("{:?} is only in the second recording", column.field)));
    Ok(found)
}
