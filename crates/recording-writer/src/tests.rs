use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::rc::Rc;
use std::sync::Arc;

use recording_format::cell::NONE;
use recording_format::scan::{column_at, log_at};
use recording_format::{
    Birth, CloseRule, CloseRules, Codec, ColumnKind, Evidence, Field, Hour, Join, OwnedCell, RecordingFile, Refresh, RunId, RunStart, Shape, Sink, StartReason, Standing, TableId,
};
use replay_columnar::manifest::Status;
use replay_columnar::state::{Cell as Put, Kind as Held};
use replay_columnar::store::{Last, Store, TableView, Value as StoreValue};
use replay_columnar::unit::Discard;

use crate::spec::{Recorded, table_spec};
use crate::transpose::NOT_READ;
use crate::{Cadence, HourTimings, HourWriter, NoForms, Rebuilt, Settings};

mod cycled;

const RUN: RunId = RunId(0);
const BRANCH: u64 = 7;
const KEYS: u128 = 12;
const DAILY_SLOT: u32 = 5;
const LOG: usize = 2;
const SLICE_READS: usize = 3;
const SLICED: usize = 4;
const OWNERS: u32 = 30;
const BUSY: usize = 5;
const BUSY_KEYS: u128 = 64;
const BIG: u128 = 8;

fn kinds() -> Vec<Vec<Held>> {
    vec![vec![Held::I32, Held::OptionalU32, Held::Bytes, Held::OptionalI64], vec![Held::U8, Held::Bool], vec![Held::U32, Held::Opaque], vec![Held::I32], vec![Held::U8], vec![Held::I32, Held::Opaque]]
}

fn slice_key(owner: u32) -> u128 {
    ((SLICED as u128) << 32) | u128::from(owner)
}

fn tables() -> Vec<Recorded> {
    let kinds = kinds();
    let full = replay_data::scope::CaptureMode::Full;
    vec![
        Recorded { store: 0, spec: table_spec(TableId::Recorded(900), &kinds[0], Shape::State, Refresh::Hourly, full) },
        Recorded { store: 1, spec: table_spec(TableId::Recorded(901), &kinds[1], Shape::State, Refresh::Daily { slot: DAILY_SLOT }, full) },
        Recorded { store: LOG, spec: table_spec(TableId::Recorded(902), &kinds[2], Shape::Log, Refresh::Hourly, full) },
        Recorded { store: SLICE_READS, spec: table_spec(TableId::from(replay_data::rows::TableId::SliceReads), &kinds[3], Shape::State, Refresh::Hourly, full) },
        Recorded { store: SLICED, spec: table_spec(TableId::Recorded(904), &kinds[4], Shape::State, Refresh::Sliced, full) },
        Recorded { store: BUSY, spec: table_spec(TableId::Recorded(905), &kinds[5], Shape::State, Refresh::Hourly, full) },
    ]
}

fn fresh_store() -> Store {
    let mut store = Store::new(kinds(), vec![true, false, false, false, false, false]);
    store.declare_logs(&[false, false, true, false, false, false]).expect("the fixture's logs are declared");
    store
}

fn settings(cadence: Cadence, rule: CloseRule) -> Settings {
    Settings { codec: Codec::Packed, rules: CloseRules { hourly: rule, daily: rule, rare: rule }, cadence, tables: tables() }
}

fn start(first: Hour) -> RunStart {
    RunStart { first, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: Some(BRANCH), loaded: None }
}

#[derive(Clone, Debug)]
enum Value {
    I32(i32),
    OptU32(Option<u32>),
    Text(u32),
    OptI64(Option<i64>),
    U8(u8),
    Bool(bool),
    U32(u32),
    Opaque(Vec<u8>),
    Unrecord,
}

fn put(value: &Value) -> Put<'_> {
    match value {
        Value::I32(value) => Put::I32(*value),
        Value::OptU32(value) => Put::OptionalU32(*value),
        Value::Text(id) => Put::Bytes(*id),
        Value::OptI64(value) => Put::OptionalI64(*value),
        Value::U8(value) => Put::U8(*value),
        Value::Bool(value) => Put::Bool(*value),
        Value::U32(value) => Put::U32(*value),
        Value::Opaque(bytes) => Put::Opaque(bytes),
        Value::Unrecord => unreachable!("an unrecorded cell is not written"),
    }
}

fn wide_numbers() -> bool {
    recording_format::ColumnKind::of(replay_data::rows::Kind::OptionalI64) == recording_format::ColumnKind::Number
}

fn expected(value: Option<&Value>, strings: &[Vec<u8>]) -> OwnedCell {
    match value {
        None | Some(Value::Unrecord) => OwnedCell::Unrecorded,
        Some(Value::I32(value)) => OwnedCell::Number(i64::from(*value)),
        Some(Value::OptU32(Some(value))) => OwnedCell::Number(i64::from(*value)),
        Some(Value::OptU32(None)) => OwnedCell::Missing(NONE),
        Some(Value::Text(id)) => OwnedCell::Bytes(strings[*id as usize].clone()),
        Some(Value::OptI64(Some(value))) if wide_numbers() => OwnedCell::Number(*value),
        Some(Value::OptI64(None)) => OwnedCell::Missing(NONE),
        Some(Value::OptI64(Some(value))) => OwnedCell::Bytes(value.to_le_bytes().to_vec()),
        Some(Value::U8(value)) => OwnedCell::Number(i64::from(*value)),
        Some(Value::Bool(value)) => OwnedCell::Number(i64::from(*value)),
        Some(Value::U32(value)) => OwnedCell::Number(i64::from(*value)),
        Some(Value::Opaque(bytes)) => OwnedCell::Bytes(bytes.clone()),
    }
}

#[derive(Clone, Debug)]
enum Op {
    Insert { table: usize, key: u128, cells: Vec<Option<Value>> },
    Write { table: usize, key: u128, column: usize, value: Value },
    Delete { table: usize, key: u128 },
    Status { table: usize, status: Status, read: Vec<u128> },
    Append { key: u128, cells: Vec<Value> },
    Forget { first: u64, count: u64 },
    Slice { owner: u32 },
}

#[derive(Clone, Debug, Default)]
struct Step {
    strings: Vec<Vec<u8>>,
    ops: Vec<Op>,
    reads: Vec<(usize, Status, bool)>,
}

#[derive(Clone, Debug)]
struct Row {
    born: Hour,
    cells: Vec<OwnedCell>,
}

#[derive(Clone, Debug)]
struct Truth {
    tables: [BTreeMap<u128, Row>; 2],
    status: [Status; 3],
    read: Vec<u128>,
    log: Vec<(u128, Hour, Vec<OwnedCell>)>,
    strings: Vec<Vec<u8>>,
    reads: [bool; 2],
    whole: bool,
    slices: Vec<Option<Hour>>,
}

struct History {
    first: Hour,
    steps: Vec<Step>,
    truth: Vec<Truth>,
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, count: u64) -> u64 {
        self.next() % count.max(1)
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
}

fn value(random: &mut Random, kind: Held, strings: usize) -> Value {
    if random.chance(8) {
        return Value::Unrecord;
    }
    match kind {
        Held::I32 => Value::I32(random.below(9) as i32 - 4),
        Held::OptionalU32 => Value::OptU32(random.chance(70).then(|| random.below(5) as u32)),
        Held::Bytes if strings > 0 => Value::Text(random.below(strings as u64) as u32),
        Held::Bytes => Value::Unrecord,
        Held::OptionalI64 => Value::OptI64(random.chance(70).then(|| random.next() as i64)),
        Held::U8 => Value::U8(random.below(4) as u8),
        Held::Bool => Value::Bool(random.chance(50)),
        Held::U32 => Value::U32(random.below(1_000) as u32),
        Held::Opaque => Value::Opaque((0..random.below(5)).map(|_| random.below(256) as u8).collect()),
        other => unreachable!("the fixture holds no {other:?} column"),
    }
}

fn history(seed: u64, first: Hour, hours: usize) -> History {
    let mut steps = Steps::new(seed, first);
    let mut held = Vec::with_capacity(hours);
    let mut truths = Vec::with_capacity(hours);
    for _ in 0..hours {
        held.push(steps.step());
        truths.push(steps.truth.clone());
    }
    History { first, steps: held, truth: truths }
}

struct Steps {
    random: Random,
    kinds: Vec<Vec<Held>>,
    truth: Truth,
    first: Hour,
    at: usize,
    logged: u128,
    listed: std::collections::BTreeSet<u64>,
}

impl Steps {
    fn new(seed: u64, first: Hour) -> Steps {
        let truth = Truth {
            tables: [BTreeMap::new(), BTreeMap::new()],
            status: [Status::Complete; 3],
            read: Vec::new(),
            log: Vec::new(),
            strings: Vec::new(),
            reads: [true; 2],
            whole: true,
            slices: Vec::new(),
        };
        Steps { random: Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1), kinds: kinds(), truth, first, at: 0, logged: 0, listed: std::collections::BTreeSet::new() }
    }

    fn step(&mut self) -> Step {
        let (at, first) = (self.at, self.first);
        let hour = first + at as Hour;
        let mut step = Step::default();
        if self.random.chance(30) {
            let text = match self.truth.strings.len() {
                0 => b"name 0".to_vec(),
                held if self.random.chance(35) => self.truth.strings[self.random.below(held as u64) as usize].clone(),
                held => format!("name {held}").into_bytes(),
            };
            step.strings.push(text.clone());
            self.truth.strings.push(text);
        }
        for table in 0..2 {
            if table == 1 && at > 0 && (hour - DAILY_SLOT as Hour).rem_euclid(24) != 0 {
                continue;
            }
            for number in 0..KEYS {
                let key = ((table as u128 + 1) << 64) | number;
                let alive = self.truth.tables[table].contains_key(&key);
                if alive && self.random.chance(7) {
                    step.ops.push(Op::Delete { table, key });
                    self.truth.tables[table].remove(&key);
                } else if alive && self.random.chance(35) {
                    let column = self.random.below(self.kinds[table].len() as u64) as usize;
                    let value = value(&mut self.random, self.kinds[table][column], self.truth.strings.len());
                    let row = self.truth.tables[table].get_mut(&key).expect("an alive key");
                    row.cells[column] = expected(Some(&value), &self.truth.strings);
                    step.ops.push(Op::Write { table, key, column, value });
                } else if !alive && self.random.chance(if at == 0 { 60 } else { 20 }) {
                    let cells: Vec<Option<Value>> =
                        self.kinds[table].iter().map(|&kind| (!self.random.chance(15)).then(|| value(&mut self.random, kind, self.truth.strings.len()))).collect();
                    let row = Row { born: hour, cells: cells.iter().map(|cell| expected(cell.as_ref(), &self.truth.strings)).collect() };
                    self.truth.tables[table].insert(key, row);
                    step.ops.push(Op::Insert { table, key, cells });
                }
            }
        }
        if at == 0 {
            for table in 0..3 {
                step.ops.push(Op::Status { table, status: Status::Complete, read: Vec::new() });
            }
        } else {
            let next = match self.truth.status[0] {
                Status::Complete if self.random.chance(6) => Some(Status::Truncated { missing: self.random.below(4) as u32 }),
                Status::Complete if self.random.chance(3) => Some(Status::NotRecorded),
                Status::Complete if self.random.chance(3) && !self.truth.strings.is_empty() => Some(Status::Unavailable { reason: self.random.below(self.truth.strings.len() as u64) as u32 }),
                Status::Complete => None,
                _ if self.random.chance(35) => Some(Status::Complete),
                held => Some(held),
            };
            if let Some(status) = next {
                let read: Vec<u128> = match status {
                    Status::Truncated { .. } => self.truth.tables[0].keys().copied().filter(|_| self.random.chance(60)).collect(),
                    _ => Vec::new(),
                };
                self.truth.status[0] = status;
                self.truth.read = read.clone();
                step.ops.push(Op::Status { table: 0, status, read });
            }
        }
        let daily = (hour - DAILY_SLOT as Hour).rem_euclid(24) == 0;
        self.truth.reads = match at {
            0 => [true; 2],
            _ => [!self.random.chance(10), if daily { !self.random.chance(20) } else { self.random.chance(5) }],
        };
        step.reads = vec![(0, self.truth.status[0], self.truth.reads[0]), (1, Status::Complete, self.truth.reads[1]), (SLICE_READS, Status::Complete, true), (SLICED, Status::Complete, true), (BUSY, Status::Complete, true)];
        self.truth.whole = at == 0 || self.random.chance(8);
        self.truth.slices.resize(OWNERS as usize, None);
        for owner in 0..OWNERS {
            let on_slot = owner % 24 == hour.rem_euclid(24) as u32;
            if self.truth.whole || on_slot {
                self.truth.slices[owner as usize] = Some(hour);
                step.ops.push(Op::Slice { owner });
            }
        }
        if self.listed.len() > 3 && self.random.chance(15) {
            let rows: Vec<u64> = self.listed.iter().copied().collect();
            let (first, count) = if self.random.chance(50) { (rows[0], 1 + self.random.below(2)) } else { (rows[1 + self.random.below(rows.len() as u64 - 2) as usize], 1) };
            if (first..first + count).all(|row| self.listed.contains(&row)) {
                (first..first + count).for_each(|row| {
                    self.listed.remove(&row);
                });
                step.ops.push(Op::Forget { first, count });
            }
        }
        if self.random.chance(30) {
            for _ in 0..=self.random.below(2) {
                let cells: Vec<Value> = self.kinds[LOG]
                    .iter()
                    .map(|&kind| loop {
                        let value = value(&mut self.random, kind, self.truth.strings.len());
                        if !matches!(value, Value::Unrecord) {
                            break value;
                        }
                    })
                    .collect();
                let key = 1_000 + self.logged * 3;
                self.logged += 1;
                self.truth.log.push((key, hour, cells.iter().map(|cell| expected(Some(cell), &self.truth.strings)).collect()));
                step.ops.push(Op::Append { key, cells });
                self.listed.insert(self.logged as u64 - 1);
            }
        }
        self.at += 1;
        step
    }
}
fn busy(mut history: History, seed: u64) -> History {
    let mut random = Random(seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
    let blob = |random: &mut Random| Value::Opaque((0..2_048 + random.below(2_048)).map(|_| random.below(256) as u8).collect());
    let first = history.first;
    for (at, step) in history.steps.iter_mut().enumerate() {
        let hour = first + at as Hour;
        for number in 0..BUSY_KEYS {
            let key = ((BUSY as u128) << 64) | number;
            let count = Value::I32(hour * BUSY_KEYS as i32 + number as i32);
            if at == 0 {
                let bytes = if number < BIG { blob(&mut random) } else { Value::Opaque(vec![number as u8]) };
                step.ops.push(Op::Insert { table: BUSY, key, cells: vec![Some(count), Some(bytes)] });
            } else {
                step.ops.push(Op::Write { table: BUSY, key, column: 0, value: count });
            }
        }
        if at > 0 {
            let key = ((BUSY as u128) << 64) | (at as u128 % BIG);
            step.ops.push(Op::Write { table: BUSY, key, column: 1, value: blob(&mut random) });
        }
    }
    history
}

fn missing(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, what.to_owned())
}

fn apply(store: &mut Store, hour: Hour, step: &Step) -> io::Result<()> {
    let appends: Vec<&[u8]> = step.strings.iter().map(Vec::as_slice).collect();
    store.begin_hour(hour, &appends)?;
    for op in &step.ops {
        if let Op::Status { table, status, .. } = op
            && *table == LOG
        {
            store.status(*table, *status, true, Some(hour), false)?;
        }
    }
    for &(table, status, read) in &step.reads {
        let sampled = if read { Some(hour) } else { store.table_state(table).and_then(|held| held.sampled_at()) };
        store.status(table, status, read, sampled, table == 0)?;
        assert_eq!(store.read_this_hour(table), Some(read), "the store keeps the hour's read mark");
    }
    for op in &step.ops {
        match op {
            Op::Insert { table, key, cells } => {
                let mut changes = store.table(*table)?;
                let slot = changes.insert(*key)?;
                for (column, cell) in cells.iter().enumerate() {
                    match cell {
                        None => {}
                        Some(Value::Unrecord) => changes.unrecord(slot, column)?,
                        Some(value) => changes.write(slot, column, put(value))?,
                    }
                }
            }
            Op::Write { table, key, column, value } => {
                let mut changes = store.table(*table)?;
                let slot = changes.slot(*key).ok_or_else(|| missing("a written key"))?;
                match value {
                    Value::Unrecord => changes.unrecord(slot, *column)?,
                    value => changes.write(slot, *column, put(value))?,
                }
            }
            Op::Delete { table, key } => {
                let mut changes = store.table(*table)?;
                let slot = changes.slot(*key).ok_or_else(|| missing("a deleted key"))?;
                changes.delete(slot)?;
            }
            Op::Status { table, status, read } => {
                if matches!(status, Status::Truncated { .. }) {
                    let mut changes = store.table(*table)?;
                    let mut slots = Vec::with_capacity(read.len());
                    for key in read {
                        slots.push(changes.slot(*key).ok_or_else(|| missing("a read key"))?);
                    }
                    slots.sort_unstable();
                    changes.read_rows(&slots)?;
                }
            }
            Op::Slice { owner } => {
                let mut changes = store.table(SLICE_READS)?;
                let slot = match changes.slot(slice_key(*owner)) {
                    Some(slot) => slot,
                    None => changes.insert(slice_key(*owner))?,
                };
                changes.write(slot, 0, Put::I32(hour))?;
            }
            Op::Append { key, cells } => {
                let cells: Vec<Option<Put<'_>>> = cells.iter().map(|cell| Some(put(cell))).collect();
                store.table(LOG)?.append(*key, &cells)?;
            }
            Op::Forget { first, count } => store.table(LOG)?.forget_run(*first, *count)?,
        }
    }
    store.after(0, true);
    store.end_hour(&mut Discard)
}

fn hour_of(history: &History, at: usize) -> Hour {
    history.first + at as Hour
}

fn timings_of(hour: Hour) -> HourTimings {
    let hour = hour.unsigned_abs();
    HourTimings { flags: (hour % 7) as u8, callback_ns: u64::from(hour) * 1_000 + 17, pool_bytes: u64::from(hour) * 3, dropped_frames: u64::from(hour % 5) }
}

fn write_from<S: Sink>(writer: &mut HourWriter<S>, store: &mut Store, history: &History, from: usize) -> io::Result<()> {
    for at in from..history.steps.len() {
        let hour = hour_of(history, at);
        apply(store, hour, &history.steps[at])?;
        writer.timed(timings_of(hour));
        writer.hour(store, hour)?;
        if writer.due() {
            writer.commit(Some(&*store), b"the caller's own state")?;
        }
    }
    writer.finish_run(b"the caller's own state")?;
    Ok(())
}

fn record<S: Sink>(sink: S, history: &History, settings: &Settings) -> (Option<S>, io::Result<()>) {
    let mut writer = match HourWriter::create(sink, settings.clone(), Box::new(NoForms)) {
        Ok(writer) => writer,
        Err(error) => return (None, Err(error)),
    };
    let mut store = fresh_store();
    store.begin_run(history.first);
    let result = writer.begin_run(RUN, BRANCH, start(history.first), None).and_then(|()| write_from(&mut writer, &mut store, history, 0));
    (Some(writer.into_sink()), result)
}

fn standing_of(status: Status, strings: &[Vec<u8>], standing: Option<Standing>, lexicon: &recording_format::Lexicon) -> bool {
    let text = |id: recording_format::StringId| lexicon.get(id).unwrap_or_default().to_owned();
    match (status, standing) {
        (Status::Complete, Some(Standing::Complete)) => true,
        (Status::Truncated { missing }, Some(Standing::Truncated { missing: held })) => missing == held,
        (Status::NotRecorded, Some(Standing::NotRecorded(id))) => text(id) == NOT_READ,
        (Status::Unavailable { reason }, Some(Standing::Unavailable(id))) => text(id) == String::from_utf8_lossy(&strings[reason as usize]),
        _ => false,
    }
}

fn hidden(file: &RecordingFile, dir: &recording_format::RunDir, name: &str) -> usize {
    let form = file.root().forms.iter().position(|decl| decl.name == name).expect("a hidden recorder table");
    dir.tables.iter().position(|held| held.spec.table == TableId::Carry(recording_format::FormId(form as u16))).expect("declared in the run")
}

fn check_every_hour(bytes: Vec<u8>, history: &History) {
    let file = RecordingFile::open(Arc::new(bytes)).expect("a finished recording opens");
    let dir = file.run_dir(RUN).expect("the run's directory");
    let lexicon = file.lexicon(&dir).expect("the run's lexicon");
    let kinds = kinds();
    let census = file.census().expect("the file's census");
    assert_eq!(census.total(), census.length, "the census counts every byte of the file once");
    let reads = hidden(&file, &dir, recording_format::marks::READS);
    for (at, truth) in history.truth.iter().enumerate() {
        let hour = hour_of(history, at);
        let marked = log_at(&file, &dir, reads, hour).expect("the read marks");
        let sliced_key = recording_format::marks::reads_key(dir.tables[SLICED].spec.table).expect("a recorded table");
        let wholes: Vec<&recording_format::scan::LoggedRow> = marked.iter().filter(|row| row.born == hour && row.key == sliced_key).collect();
        assert!(wholes.len() <= 1, "one read mark per table per hour");
        let whole = wholes.first().is_some_and(|row| row.cells[recording_format::marks::WHOLE as usize] == OwnedCell::Number(1));
        assert_eq!(whole, truth.whole, "the sliced table read whole at hour {hour}, in one mark");
        let slice_keys = file.keys(&dir.tables[SLICE_READS]).expect("the slice reads' keys");
        let sample = dir.tables[SLICE_READS].spec.column(Field::Value(0)).expect("the sample hour");
        let sampled = column_at(&file, &dir, SLICE_READS, sample, hour).expect("the slice reads").unwrap_or_default();
        for owner in 0..OWNERS {
            let at = slice_keys.ordinal(slice_key(owner)).and_then(|ordinal| match sampled.get(ordinal as usize) {
                Some(&OwnedCell::Number(at)) => Hour::try_from(at).ok(),
                _ => None,
            });
            let read = recording_format::marks::read_owner(Refresh::Sliced, hour, whole, None, at, owner);
            assert_eq!(read, truth.whole || truth.slices[owner as usize] == Some(hour), "owner {owner} of the sliced table read at hour {hour}");
        }
        for table in 0..2 {
            let key = recording_format::marks::reads_key(dir.tables[table].spec.table).expect("a recorded table");
            let exceptions: Vec<&recording_format::scan::LoggedRow> = marked.iter().filter(|row| row.born == hour && row.key == key).collect();
            assert!(exceptions.len() <= 1, "one read mark per table per hour");
            let exception = exceptions.first().map(|row| row.cells[0] == OwnedCell::Number(1));
            let read = recording_format::marks::read_at(dir.tables[table].spec.refresh, hour, exception);
            assert_eq!(read, truth.reads[table], "table {table} read at hour {hour}: its rule corrected by its exceptions");
        }
        for table in 0..2 {
            let held = &dir.tables[table];
            let keys = file.keys(held).expect("the table's keys");
            let column = |field: Field| held.spec.column(field).expect("a declared column");
            let read = |cells: &[OwnedCell], ordinal: usize| cells.get(ordinal).cloned().unwrap_or(OwnedCell::Absent);
            let alive = column_at(&file, &dir, table, column(Field::Alive), hour).expect("the alive column").unwrap_or_default();
            let values: Vec<Vec<OwnedCell>> = (0..kinds[table].len())
                .map(|field| column_at(&file, &dir, table, column(Field::Value(field as u16)), hour).expect("a value column").unwrap_or_default())
                .collect();
            let reads = held.spec.column(Field::Read).map(|col| column_at(&file, &dir, table, col, hour).expect("the read column").unwrap_or_default());
            for (ordinal, &key) in keys.keys().iter().enumerate() {
                let alive_cell = read(&alive, ordinal);
                match truth.tables[table].get(&key) {
                    None => {
                        assert_eq!(alive_cell, OwnedCell::Absent, "table {table} key {key:x} is dead at hour {hour}");
                        for (field, cells) in values.iter().enumerate() {
                            assert_eq!(read(cells, ordinal), OwnedCell::Absent, "table {table} key {key:x} field {field} at hour {hour}");
                        }
                    }
                    Some(row) => {
                        let born = if row.born == history.first { Birth::BeforeStretch } else { Birth::At(row.born) };
                        assert_eq!(Birth::of(alive_cell.as_cell(), history.first), Some(born), "table {table} key {key:x} at hour {hour}");
                        for (field, cells) in values.iter().enumerate() {
                            assert_eq!(read(cells, ordinal), row.cells[field], "table {table} key {key:x} field {field} at hour {hour}");
                        }
                        let truncated = table == 0 && matches!(truth.status[0], Status::Truncated { .. });
                        let wanted = i64::from(truncated && truth.read.contains(&key));
                        if let Some(reads) = &reads {
                            assert_eq!(read(reads, ordinal), OwnedCell::Number(wanted), "table {table} key {key:x} read at hour {hour}");
                        } else {
                            assert_eq!(wanted, 0, "table {table} key {key:x} read column stripped only when never truncated");
                        }
                    }
                }
            }
            for key in truth.tables[table].keys() {
                assert!(keys.ordinal(*key).is_some(), "table {table} key {key:x} alive at hour {hour} has an ordinal");
            }
            assert!(standing_of(truth.status[table], &truth.strings, held.standings.at(hour), &lexicon), "table {table} standing at hour {hour}");
        }
        assert!(standing_of(truth.status[LOG], &truth.strings, dir.tables[LOG].standings.at(hour), &lexicon), "the log's standing at hour {hour}");
        let logged = log_at(&file, &dir, LOG, hour).expect("the log rows");
        assert_eq!(logged.len(), truth.log.len(), "log rows born by hour {hour}");
        for (row, (held, (key, born, cells))) in logged.iter().zip(&truth.log).enumerate() {
            assert_eq!((held.row, held.key, held.born, &held.cells), (row as u64, *key, *born, cells), "log row {row} at hour {hour}");
        }
    }
}

const RULES: [CloseRule; 2] = [CloseRule::START, CloseRule { r: 1, floor: 1, ceiling: 30 }];

#[test]
fn what_the_recorder_held_each_hour_reads_back_from_the_recording_exactly() {
    for seed in 0..24 {
        let history = history(seed, 100 + seed as Hour, 90);
        for rule in RULES {
            let cadence = Cadence { hours: 1 + (seed % 7) as Hour, bytes: if seed % 3 == 0 { 600 } else { u64::MAX } };
            let (sink, result) = record(Vec::new(), &history, &settings(cadence, rule));
            result.expect("an unbroken recording");
            check_every_hour(sink.expect("the recording's bytes"), &history);
        }
    }
}

#[test]
fn a_row_that_takes_a_read_row_s_slot_is_marked_read_too() {
    let first = 100;
    let key = |number: u128| 1 << 64 | number;
    let cells: Vec<Option<Value>> = vec![Some(Value::I32(1)), None, None, None];
    let partly = Status::Truncated { missing: 1 };
    let hours: [(Vec<u128>, Vec<u128>, Status, Vec<u128>); 3] = [
        (Vec::new(), vec![key(1), key(2), key(3)], Status::Complete, Vec::new()),
        (Vec::new(), Vec::new(), partly, vec![key(1), key(2)]),
        (vec![key(1)], vec![key(9)], partly, vec![key(9), key(2)]),
    ];
    let mut truth = Steps::new(1, first).truth;
    let mut history = History { first, steps: Vec::new(), truth: Vec::new() };
    for (at, (gone, born, status, read)) in hours.into_iter().enumerate() {
        let hour = first + at as Hour;
        let mut ops: Vec<Op> = gone.iter().map(|&key| Op::Delete { table: 0, key }).collect();
        ops.extend(born.iter().map(|&key| Op::Insert { table: 0, key, cells: cells.clone() }));
        ops.push(Op::Status { table: 0, status, read: read.clone() });
        if at == 0 {
            ops.extend([1, LOG].map(|table| Op::Status { table, status: Status::Complete, read: Vec::new() }));
        }
        ops.extend((0..OWNERS).map(|owner| Op::Slice { owner }));
        gone.iter().for_each(|key| drop(truth.tables[0].remove(key)));
        truth.tables[0].extend(born.iter().map(|&key| (key, Row { born: hour, cells: cells.iter().map(|cell| expected(cell.as_ref(), &[])).collect() })));
        truth.status[0] = status;
        truth.read = read;
        truth.slices = vec![Some(hour); OWNERS as usize];
        let reads = [0, 1, SLICE_READS, SLICED, BUSY].map(|table| (table, if table == 0 { status } else { Status::Complete }, true)).to_vec();
        history.steps.push(Step { strings: Vec::new(), ops, reads });
        history.truth.push(truth.clone());
    }
    let (sink, result) = record(Vec::new(), &history, &settings(Cadence { hours: 1, bytes: u64::MAX }, RULES[1]));
    result.expect("an unbroken recording");
    check_every_hour(sink.expect("the recording's bytes"), &history);
}

#[derive(Clone, Debug, Default)]
struct Tape {
    bytes: Vec<u8>,
    synced: usize,
    ops: u64,
}

#[derive(Clone, Debug)]
struct Stopping {
    tape: Rc<RefCell<Tape>>,
    stop: u64,
}

impl Stopping {
    fn after(stop: u64) -> Stopping {
        Stopping { tape: Rc::default(), stop }
    }

    fn holding(bytes: Vec<u8>) -> Stopping {
        Stopping { tape: Rc::new(RefCell::new(Tape { synced: bytes.len(), bytes, ops: 0 })), stop: u64::MAX }
    }

    fn tape(&self) -> Tape {
        self.tape.borrow().clone()
    }

    fn tick(&mut self) -> io::Result<()> {
        let mut tape = self.tape.borrow_mut();
        tape.ops += 1;
        if tape.ops >= self.stop { Err(io::Error::other("the recorder stops here")) } else { Ok(()) }
    }

    fn stopped(&self) -> io::Result<()> {
        if self.tape.borrow().ops >= self.stop { Err(io::Error::other("the recorder has stopped")) } else { Ok(()) }
    }
}

impl Sink for Stopping {
    fn len(&self) -> u64 {
        self.tape.borrow().bytes.len() as u64
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.stopped()?;
        self.tape.borrow_mut().bytes.extend_from_slice(bytes);
        self.tick()
    }

    fn sync(&mut self) -> io::Result<()> {
        self.stopped()?;
        {
            let mut tape = self.tape.borrow_mut();
            tape.synced = tape.bytes.len();
        }
        self.tick()
    }

    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        recording_format::ReadAt::read_at(self.tape.borrow().bytes.as_slice(), at, out)
    }

    fn write_at(&mut self, _at: u64, _bytes: &[u8]) -> io::Result<()> {
        Err(io::Error::other("a recorder that only appends writes nothing in place"))
    }

    fn set_len(&mut self, _length: u64) -> io::Result<()> {
        Err(io::Error::other("a recorder that only appends cuts nothing"))
    }
}

fn take_up(survived: Vec<u8>, history: &History, settings: &Settings) -> Vec<u8> {
    let file = match RecordingFile::open(Arc::new(survived.clone())) {
        Ok(file) => file,
        Err(_) => {
            let (sink, result) = record(Stopping::holding(Vec::new()), history, settings);
            result.expect("a recording begun again");
            return sink.expect("the recording's bytes").tape().bytes;
        }
    };
    let mut bytes = survived;
    bytes.truncate(file.revision().length as usize);
    let open = file.root().open.first().copied();
    let (mut writer, caller) = HourWriter::resume(Stopping::holding(bytes), &file, settings.clone(), Box::new(NoForms)).expect("the recording is taken up");
    assert_eq!(caller, b"the caller's own state");
    let mut store = fresh_store();
    if let Some(held) = open {
        writer.rebuild(&file, &mut store, &mut |_| Ok(())).expect("the recorder's tables are rebuilt from the recording");
        let through = (held.through - history.first + 1) as usize;
        let mut replayed = fresh_store();
        replayed.begin_run(history.first);
        for at in 0..through {
            apply(&mut replayed, hour_of(history, at), &history.steps[at]).expect("the recorder's tables replayed");
        }
        same_store(&store, &replayed, held.through);
        write_from(&mut writer, &mut store, history, through).expect("the recording goes on");
    }
    writer.into_sink().tape().bytes
}

fn same_rows(kinds: &[Held], rebuilt: TableView<'_>, replayed: TableView<'_>, what: &str) {
    let rows: Vec<u32> = rebuilt.rows().collect();
    assert_eq!(rows, replayed.rows().collect::<Vec<u32>>(), "{what}: the same rows at the same slots");
    for slot in rows {
        assert_eq!(rebuilt.key(slot), replayed.key(slot), "{what}: the key at slot {slot}");
        for column in 0..kinds.len() {
            let text = |view: &TableView<'_>| match view.value(column, slot) {
                StoreValue::Text(id) => Err((id, view.string(id).map(<[u8]>::to_vec))),
                value => Ok(format!("{value:?}")),
            };
            assert_eq!(text(&rebuilt), text(&replayed), "{what}: slot {slot} column {column}");
        }
    }
    assert_eq!(rebuilt.status(), replayed.status(), "{what}: its standing");
    assert_eq!(rebuilt.sampled_at(), replayed.sampled_at(), "{what}: the hour it was sampled");
    assert_eq!(rebuilt.view(), replayed.view(), "{what}: the rows it read");
}

fn same_store(rebuilt: &Store, replayed: &Store, through: Hour) {
    let what = |table: usize| format!("table {table} rebuilt at hour {through}");
    assert_eq!(rebuilt.strings().next(), replayed.strings().next(), "the run's strings at hour {through}");
    for id in 0..replayed.strings().next() {
        assert_eq!(rebuilt.strings().get(id), replayed.strings().get(id), "string {id} at hour {through}");
    }
    let kinds = kinds();
    for table in 0..kinds.len() {
        if table == LOG {
            let listed = |store: &Store| store.table_state(table).and_then(|held| held.listed().map(|listed| listed.ones().collect::<Vec<u64>>()));
            assert_eq!(rebuilt.table_state(table).and_then(|held| held.count()), replayed.table_state(table).and_then(|held| held.count()), "{}: its rows", what(table));
            assert_eq!(listed(rebuilt), listed(replayed), "{}: its listed rows", what(table));
            continue;
        }
        same_rows(&kinds[table], rebuilt.view(table), replayed.view(table), &what(table));
        let last = |store: &Store| store.table_state(table).and_then(|held| held.last()).map(|last| match last {
            Last::Held(read) => (false, *read),
            Last::Apart(_, read) => (true, *read),
        });
        assert_eq!(last(rebuilt), last(replayed), "{}: its last complete read", what(table));
        if let (Some(Last::Apart(rebuilt_kept, _)), Some(Last::Apart(replayed_kept, _))) =
            (rebuilt.table_state(table).and_then(|held| held.last()), replayed.table_state(table).and_then(|held| held.last()))
        {
            same_rows(
                &kinds[table],
                TableView::new(rebuilt_kept, &kinds[table], rebuilt.strings()),
                TableView::new(replayed_kept, &kinds[table], replayed.strings()),
                &format!("{}, its last complete read", what(table)),
            );
        }
    }
}

fn revisions(bytes: &[u8]) -> Vec<u64> {
    let mut ends = Vec::new();
    let mut length = bytes.len();
    while let Ok(file) = RecordingFile::open(Arc::new(bytes[..length].to_vec())) {
        let end = file.revision().length;
        ends.push(end);
        match usize::try_from(end).ok().and_then(|end| end.checked_sub(1)) {
            Some(shorter) => length = shorter,
            None => break,
        }
    }
    ends.reverse();
    ends
}

fn crash_everywhere(history: &History, settings: &Settings, every: u64) {
    let (sink, result) = record(Stopping::after(u64::MAX), history, settings);
    result.expect("an unbroken recording");
    let unbroken = sink.expect("the recording's bytes").tape();
    let ends = revisions(&unbroken.bytes);
    assert!(ends.len() > 2, "the history commits more than twice");
    let mut stop = 1;
    while stop <= unbroken.ops {
        let stopping = Stopping::after(stop);
        let (_, result) = record(stopping.clone(), history, settings);
        assert!(result.is_err(), "the recorder stops after operation {stop}");
        let stopped = stopping.tape();
        for lost in [false, true] {
            let survived = if lost { stopped.bytes[..stopped.synced].to_vec() } else { stopped.bytes.clone() };
            assert!(unbroken.bytes.starts_with(&survived), "what survives a stop is what an unbroken run wrote");
            let whole = ends.iter().copied().filter(|&end| end <= survived.len() as u64).max();
            if let Some(whole) = whole {
                let file = RecordingFile::open(Arc::new(survived.clone())).expect("a cut recording opens at a whole revision");
                assert_eq!(file.revision().length, whole, "after operation {stop} (unsynced lost: {lost}) the last whole revision is taken");
            }
            let finished = take_up(survived, history, settings);
            assert!(finished == unbroken.bytes, "stopped after operation {stop} (unsynced lost: {lost}), taken up and finished, the file is the unbroken one");
        }
        stop += every;
    }
}

#[test]
fn a_recorder_stopped_after_any_write_or_sync_takes_up_its_last_revision_and_finishes_the_same_file() {
    for seed in 0..6 {
        let history = history(seed, 40 + seed as Hour, 70);
        for rule in RULES {
            crash_everywhere(&history, &settings(Cadence { hours: 5, bytes: u64::MAX }, rule), 1);
            crash_everywhere(&history, &settings(Cadence { hours: 24, bytes: 700 }, rule), 1);
        }
    }
}

#[test]
fn a_long_run_taken_up_anywhere_finishes_the_same_file() {
    let history = history(41, 0, 430);
    crash_everywhere(&history, &settings(Cadence::RECORDING, CloseRule::START), 17);
    crash_everywhere(&history, &settings(Cadence { hours: 7, bytes: u64::MAX }, RULES[1]), 29);
}

#[test]
fn a_recording_taken_up_by_a_build_that_records_its_tables_differently_is_refused_by_name() {
    let history = history(7, 30, 40);
    let settings = settings(Cadence { hours: 6, bytes: u64::MAX }, CloseRule::START);
    let (sink, result) = record(Stopping::after(u64::MAX), &history, &settings);
    result.expect("an unbroken recording");
    let unbroken = sink.expect("the recording's bytes").tape();
    let ends = revisions(&unbroken.bytes);
    let cut = ends[ends.len() / 2] as usize;
    let file = RecordingFile::open(Arc::new(unbroken.bytes[..cut].to_vec())).expect("a revision part way");
    assert!(!file.root().open.is_empty(), "the revision part way holds a run under way");
    let mut other = settings.clone();
    let changed = other.tables[0].spec.column(Field::Value(0)).expect("a declared field");
    let column = &mut other.tables[0].spec.columns[changed];
    column.kind = if column.kind == ColumnKind::Number { ColumnKind::Bytes } else { ColumnKind::Number };
    let (mut writer, _) = HourWriter::resume(Stopping::holding(unbroken.bytes[..cut].to_vec()), &file, other, Box::new(NoForms)).expect("the file writer is taken up");
    let refused = writer.rebuild(&file, &mut fresh_store(), &mut |_| Ok(())).expect_err("a run recorded with other columns is not continued");
    assert!(crate::not_continued(&refused), "refused by name: {refused}");
    assert!(refused.to_string().starts_with(crate::NOT_CONTINUED), "{refused}");
    let (mut writer, _) = HourWriter::resume(Stopping::holding(unbroken.bytes[..cut].to_vec()), &file, settings, Box::new(NoForms)).expect("the same build takes it up");
    assert!(matches!(writer.rebuild(&file, &mut fresh_store(), &mut |_| Ok(())), Ok(Rebuilt::Continues)), "the same build continues it");
}

#[test]
fn a_run_whose_forms_this_build_cannot_take_up_retires_where_it_was_committed_and_its_branch_goes_on_in_a_new_run() {
    const NEXT: RunId = RunId(1);
    const CALLER: &[u8] = b"the caller's own state";
    let history = history(7, 30, 40);
    let settings = settings(Cadence { hours: 6, bytes: u64::MAX }, CloseRule::START);
    let (sink, result) = record(Stopping::after(u64::MAX), &history, &settings);
    result.expect("an unbroken recording");
    let unbroken = sink.expect("the recording's bytes").tape();
    let ends = revisions(&unbroken.bytes);
    let cut = ends[ends.len() / 2] as usize;
    let file = RecordingFile::open(Arc::new(unbroken.bytes[..cut].to_vec())).expect("a revision part way");
    let held = *file.root().open.first().expect("the revision part way holds a run under way");
    let through = (held.through - history.first + 1) as usize;
    let replayed = |hours: usize| {
        let mut store = fresh_store();
        store.begin_run(history.first);
        for at in 0..hours {
            apply(&mut store, hour_of(&history, at), &history.steps[at]).expect("the recorder's tables replayed");
        }
        store
    };

    let (mut writer, _) = HourWriter::resume(Stopping::holding(unbroken.bytes[..cut].to_vec()), &file, settings.clone(), Box::new(RefusingForms)).expect("the file writer is taken up though its forms are not");
    let mut store = fresh_store();
    let Ok(Rebuilt::Retires(why)) = writer.rebuild(&file, &mut store, &mut |_| Ok(())) else { panic!("a run whose forms are refused retires") };
    assert!(why.to_string().starts_with(crate::NOT_CONTINUED) && why.to_string().contains(REFUSED_FORMS), "refused by name: {why}");
    same_store(&store, &replayed(through), held.through);
    assert_eq!(writer.open_run().map(|open| (open.run, open.next)), Some((RUN, held.through + 1)), "the retiring run is the one under way until the next begins");

    writer.commit(None, CALLER).expect("a revision while the run retires");
    let retiring = writer.sink().tape().bytes;
    let committed = RecordingFile::open(Arc::new(retiring.clone())).expect("the revision opens");
    assert_eq!(committed.root().open.iter().map(|open| (open.run, open.through)).collect::<Vec<_>>(), [(RUN, held.through)], "the retiring run is still under way in it");
    let (mut again, caller) = HourWriter::resume(Stopping::holding(retiring), &committed, settings.clone(), Box::new(RefusingForms)).expect("taken up again");
    assert_eq!(caller, CALLER);
    assert!(matches!(again.rebuild(&committed, &mut fresh_store(), &mut |_| Ok(())), Ok(Rebuilt::Retires(_))), "stopped before the next run begins, the take-up repeats");

    let next = held.through + 1;
    let continued = RunStart {
        first: next,
        reason: StartReason::Continuation,
        join: Some(Join { parent: RUN, hour: next, evidence: Evidence::Process, carried: true }),
        candidates: Vec::new(),
        branch: Some(BRANCH),
        loaded: None,
    };
    assert!(writer.begin_run(NEXT, BRANCH, RunStart { first: next + 1, ..continued.clone() }, Some(&file)).is_err(), "the next run continues the branch from the retiring run's next hour");
    writer.renew_forms(Box::new(NoForms)).expect("the forms are renewed between runs");
    writer.begin_run(NEXT, BRANCH, continued, Some(&file)).expect("the branch goes on in a new run");
    assert!(writer.renew_forms(Box::new(NoForms)).is_err(), "never while a run is under way");
    let part = through + 3;
    for at in through..part {
        let hour = hour_of(&history, at);
        apply(&mut store, hour, &history.steps[at]).expect("the recorder's tables");
        writer.timed(timings_of(hour));
        writer.hour(&store, hour).expect("an hour of the new run");
    }
    writer.commit(Some(&store), CALLER).expect("a revision of the new run");
    let bytes = writer.sink().tape().bytes;
    let committed = RecordingFile::open(Arc::new(bytes.clone())).expect("the revision opens");
    let runs = |file: &RecordingFile| file.runs().iter().map(|run| (run.run, run.first, run.through)).collect::<Vec<_>>();
    assert_eq!(runs(&committed), [(RUN, history.first, held.through), (NEXT, next, hour_of(&history, part - 1))], "the retired run ends where it was committed, in the same revision as the new run's first hours");
    let (mut taken, _) = HourWriter::resume(Stopping::holding(bytes), &committed, settings, Box::new(NoForms)).expect("the new run is taken up");
    let mut rebuilt = fresh_store();
    assert!(matches!(taken.rebuild(&committed, &mut rebuilt, &mut |_| Ok(())), Ok(Rebuilt::Continues)));
    same_store(&rebuilt, &replayed(part), hour_of(&history, part - 1));
    write_from(&mut writer, &mut store, &history, part).expect("the recording goes on to its end");
    let finished = RecordingFile::open(Arc::new(writer.into_sink().tape().bytes)).expect("the finished recording opens");
    assert_eq!(runs(&finished), [(RUN, history.first, held.through), (NEXT, next, hour_of(&history, history.steps.len() - 1))]);
    let dir = finished.run_dir(NEXT).unwrap();
    let reads = hidden(&finished, &dir, recording_format::marks::READS);
    let sliced = recording_format::marks::reads_key(dir.tables[SLICED].spec.table).unwrap();
    let marks = log_at(&finished, &dir, reads, dir.through).unwrap();
    let whole: Vec<_> = marks
        .iter()
        .filter(|row| row.key == sliced && row.cells[recording_format::marks::WHOLE as usize] == OwnedCell::Number(1))
        .map(|row| row.born)
        .collect();
    let expected: Vec<_> = history.truth
        .iter()
        .enumerate()
        .skip(through)
        .filter(|(_, truth)| truth.whole)
        .map(|(at, _)| hour_of(&history, at))
        .collect();
    assert!(!expected.is_empty(), "the new run includes whole reads of a sliced table");
    assert_eq!(whole, expected, "whole reads include owners carried over from the retired run");
}

const REFUSED_FORMS: &str = "saved by another build";

struct RefusingForms;

impl crate::Forms for RefusingForms {
    fn begin_run(&mut self, _begin: &crate::RunBegin<'_>, _tables: &mut crate::FormTables<'_>) -> io::Result<()> {
        Ok(())
    }

    fn hour(&mut self, _hour: &crate::HourIn<'_>, _tables: &mut crate::FormTables<'_>) -> io::Result<()> {
        Ok(())
    }

    fn end_run(&mut self, _last: Hour, _tables: &mut crate::FormTables<'_>) -> io::Result<()> {
        Ok(())
    }

    fn save(&self) -> io::Result<Vec<u8>> {
        Ok(Vec::new())
    }

    fn load(&mut self, _saved: &[u8], _committed: &RecordingFile) -> io::Result<()> {
        Err(io::Error::new(io::ErrorKind::InvalidData, REFUSED_FORMS))
    }
}

fn busy_epochs(file: &RecordingFile, field: u16) -> Vec<recording_format::EpochEntry> {
    let dir = file.run_dir(RUN).expect("the run's directory");
    let held = &dir.tables[BUSY];
    let column = &held.columns[held.spec.column(Field::Value(field)).expect("a busy column")];
    let mut entries: Vec<recording_format::EpochEntry> = column.years.iter().flatten().flat_map(|extent| file.year_page(extent).expect("a year page").epochs).collect();
    entries.extend(column.recent.iter().cloned());
    entries
}

#[test]
fn a_recorder_taken_up_part_way_to_a_close_by_bytes_or_by_the_least_chunk_finishes_the_same_file() {
    let rule = CloseRule { r: 1, floor: 1, ceiling: recording_format::HOURS_A_YEAR };
    for seed in 0..2 {
        let history = busy(history(seed, 20 + seed as Hour, 50), seed);
        let fields = [(0, "the least chunk"), (1, "the bytes held")];
        let mut part_way = [false; 2];
        for cadence in [Cadence { hours: 3, bytes: u64::MAX }, Cadence { hours: 24, bytes: 20_000 }] {
            let settings = settings(cadence, rule);
            let (sink, result) = record(Vec::new(), &history, &settings);
            result.expect("an unbroken recording");
            let unbroken = sink.expect("the recording's bytes");
            let file = RecordingFile::open(Arc::new(unbroken.clone())).expect("the recording opens");
            for (field, by) in fields {
                let closed = busy_epochs(&file, field).iter().filter(|entry| entry.closed && entry.last < hour_of(&history, 49)).count();
                assert!(closed >= 2, "busy field {field} closes epochs by {by} long before its ceiling");
                part_way[usize::from(field)] |= revisions(&unbroken).into_iter().any(|end| {
                    let cut = RecordingFile::open(Arc::new(unbroken[..end as usize].to_vec())).expect("a whole revision");
                    !cut.root().open.is_empty() && busy_epochs(&cut, field).iter().any(|entry| !entry.closed && entry.changes > 0)
                });
            }
            crash_everywhere(&history, &settings, 1);
        }
        for (field, by) in fields {
            assert!(part_way[usize::from(field)], "under some cadence a revision holds busy field {field} part way to a close by {by}");
        }
    }
}

fn repeats_a_text(history: &History) -> bool {
    let Some(last) = history.truth.last() else { return false };
    let first_of = |id: u32| last.strings.iter().position(|text| *text == last.strings[id as usize]).map(|at| at as u32);
    history.steps.iter().flat_map(|step| &step.ops).any(|op| match op {
        Op::Write { value: Value::Text(id), .. } => first_of(*id) != Some(*id),
        Op::Insert { cells, .. } => cells.iter().flatten().any(|cell| matches!(cell, Value::Text(id) if first_of(*id) != Some(*id))),
        _ => false,
    })
}

#[test]
fn a_run_whose_strings_repeat_bytes_is_taken_up_with_every_text_s_own_id() {
    let history = (200..400).map(|seed| history(seed, 10, 60)).find(repeats_a_text).expect("a history whose cells hold a later id of a repeated text");
    for rule in RULES {
        crash_everywhere(&history, &settings(Cadence { hours: 4, bytes: u64::MAX }, rule), 1);
    }
}

const UNCOMMITTED: Cadence = Cadence { hours: Hour::MAX, bytes: u64::MAX };

#[derive(Default)]
struct TallyForms {
    tables: Option<(u32, u32)>,
    total: i64,
    rows: u64,
}

impl crate::Forms for TallyForms {
    fn begin_run(&mut self, _begin: &crate::RunBegin<'_>, tables: &mut crate::FormTables<'_>) -> io::Result<()> {
        use recording_format::{Carry, Class, ColumnKind, FormDecl, FormKind, Seed, TableSpec};
        let decl = |name: &str, kind: FormKind| FormDecl::derived(name.to_owned(), kind, Carry::None, Seed::Run, false, 1);
        let totals = tables.form(decl("tally", FormKind::Totals));
        let state = tables.declare(TableSpec::state(TableId::Form(totals), Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly), (ColumnKind::Bytes, Class::Rare)]));
        let logged = tables.form(decl("tally log", FormKind::Log));
        let log = tables.declare(TableSpec::log(TableId::Form(logged), &[ColumnKind::Number, ColumnKind::Bytes]));
        *self = TallyForms { tables: Some((state, log)), total: 0, rows: 0 };
        Ok(())
    }

    fn hour(&mut self, hour: &crate::HourIn<'_>, tables: &mut crate::FormTables<'_>) -> io::Result<()> {
        use recording_format::{Cell, Value};
        let (state, log) = self.tables.ok_or_else(|| missing("the tally's tables"))?;
        let alive = hour.store.view(0).rows().count() as i64;
        self.total += alive;
        let at = hour.hour.rem_euclid(35);
        let reason = (at % 5 == 0).then(|| tables.lexicon().id(&format!("tally reason {}", at % 3)));
        let text = format!("tally {}", self.total % 4);
        let table = tables.state(state);
        let ordinal = table.born(1);
        table.set(ordinal, 0, Cell::number(self.total));
        match reason {
            Some(reason) => table.set(ordinal, 1, Cell::Missing(reason)),
            None => table.set(ordinal, 1, Cell::Value(Value::Bytes(text.as_bytes()))),
        }
        if at % 3 == 0 {
            tables.log(log).born(u128::from(hour.hour.unsigned_abs()), &[Cell::number(alive), Cell::Value(Value::Bytes(text.as_bytes()))]);
            self.rows += 1;
        }
        if at % 7 == 0 && self.rows > 0 {
            tables.log(log).amend(self.rows - 1, 0, Cell::number(-alive));
        }
        Ok(())
    }

    fn end_run(&mut self, _last: Hour, _tables: &mut crate::FormTables<'_>) -> io::Result<()> {
        Ok(())
    }

    fn save(&self) -> io::Result<Vec<u8>> {
        Ok([self.total.to_le_bytes(), self.rows.to_le_bytes()].concat())
    }

    fn load(&mut self, saved: &[u8], _committed: &RecordingFile) -> io::Result<()> {
        if saved.len() == 16 {
            self.total = i64::from_le_bytes(saved[..8].try_into().expect("eight bytes"));
            self.rows = u64::from_le_bytes(saved[8..].try_into().expect("eight bytes"));
        }
        Ok(())
    }
}

fn forms_of(tally: bool) -> Box<dyn crate::Forms> {
    if tally { Box::new(TallyForms::default()) } else { Box::new(NoForms) }
}

fn campaign(seed: u64) -> Vec<History> {
    let mut random = Random(seed.wrapping_mul(0xA24B_AED4_963E_E407) | 1);
    let runs = 2 + random.below(3) as usize;
    let mut first = 30 + random.below(40) as Hour;
    let mut held = Vec::with_capacity(runs);
    for at in 0..runs {
        let hours = 20 + random.below(60) as usize;
        held.push(history(seed * 31 + at as u64, first, hours));
        let end = first + hours as Hour;
        first = match random.below(3) {
            0 => end + 1 + random.below(30) as Hour,
            1 => end,
            _ => first + random.below(hours as u64) as Hour,
        };
    }
    held
}

fn write_runs<S: Sink>(writer: &mut HourWriter<S>, runs: &[History], first_run: u32) -> io::Result<()> {
    for (at, history) in runs.iter().enumerate() {
        let run = RunId(first_run + at as u32);
        let branch = BRANCH + u64::from(run.0);
        let reason = [StartReason::Start, StartReason::Load, StartReason::Gap][run.0 as usize % 3];
        let loaded = (reason == StartReason::Load).then_some(history.first - 1);
        let start = RunStart { first: history.first, reason, join: None, candidates: Vec::new(), branch: Some(branch), loaded };
        let mut store = fresh_store();
        store.begin_run(history.first);
        writer.begin_run(run, branch, start, None)?;
        write_from(writer, &mut store, history, 0)?;
    }
    Ok(())
}

fn written_runs(runs: &[History], settings: &Settings, tally: bool) -> Vec<u8> {
    let mut writer = HourWriter::create(Vec::new(), settings.clone(), forms_of(tally)).expect("a new recording");
    write_runs(&mut writer, runs, 0).expect("the runs are written");
    writer.into_sink()
}

