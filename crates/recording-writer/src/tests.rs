use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;

use recording_format::cell::OPTIONAL_NONE;
use recording_format::scan::{column_at, log_at};
use recording_format::{
    Birth, CloseRule, CloseRules, Codec, ColumnKind, Field, Hour, OwnedCell, RecordingFile, Refresh, RunId, RunStart, Shape, Sink, StartReason, Standing, TableId,
};
use replay_columnar::manifest::Status;
use replay_columnar::state::{Cell as Put, Kind as Held};
use replay_columnar::store::{Last, Store, TableView, Value as StoreValue};
use replay_columnar::unit::Discard;

use crate::spec::{Recorded, table_spec};
use crate::transpose::NOT_READ;
use crate::{Cadence, HourTimings, HourWriter, NoForms, Settings};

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
        Some(Value::OptU32(None)) => OwnedCell::Number(OPTIONAL_NONE),
        Some(Value::Text(id)) => OwnedCell::Bytes(strings[*id as usize].clone()),
        Some(Value::OptI64(Some(value))) if wide_numbers() => OwnedCell::Number(*value),
        Some(Value::OptI64(None)) if wide_numbers() => OwnedCell::Missing(recording_format::StringId(u32::MAX)),
        Some(Value::OptI64(Some(value))) => OwnedCell::Bytes(value.to_le_bytes().to_vec()),
        Some(Value::OptI64(None)) => OwnedCell::Bytes(Vec::new()),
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
    let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let kinds = kinds();
    let mut truth = Truth {
        tables: [BTreeMap::new(), BTreeMap::new()],
        status: [Status::Complete; 3],
        read: Vec::new(),
        log: Vec::new(),
        strings: Vec::new(),
        reads: [true; 2],
        whole: true,
        slices: Vec::new(),
    };
    let mut steps = Vec::with_capacity(hours);
    let mut truths = Vec::with_capacity(hours);
    let mut logged = 0u128;
    let mut listed: std::collections::BTreeSet<u64> = std::collections::BTreeSet::new();
    for at in 0..hours {
        let hour = first + at as Hour;
        let mut step = Step::default();
        if random.chance(30) {
            let text = match truth.strings.len() {
                0 => b"name 0".to_vec(),
                held if random.chance(35) => truth.strings[random.below(held as u64) as usize].clone(),
                held => format!("name {held}").into_bytes(),
            };
            step.strings.push(text.clone());
            truth.strings.push(text);
        }
        for table in 0..2 {
            if table == 1 && at > 0 && (hour - DAILY_SLOT as Hour).rem_euclid(24) != 0 {
                continue;
            }
            for number in 0..KEYS {
                let key = ((table as u128 + 1) << 64) | number;
                let alive = truth.tables[table].contains_key(&key);
                if alive && random.chance(7) {
                    step.ops.push(Op::Delete { table, key });
                    truth.tables[table].remove(&key);
                } else if alive && random.chance(35) {
                    let column = random.below(kinds[table].len() as u64) as usize;
                    let value = value(&mut random, kinds[table][column], truth.strings.len());
                    let row = truth.tables[table].get_mut(&key).expect("an alive key");
                    row.cells[column] = expected(Some(&value), &truth.strings);
                    step.ops.push(Op::Write { table, key, column, value });
                } else if !alive && random.chance(if at == 0 { 60 } else { 20 }) {
                    let cells: Vec<Option<Value>> =
                        kinds[table].iter().map(|&kind| (!random.chance(15)).then(|| value(&mut random, kind, truth.strings.len()))).collect();
                    let row = Row { born: hour, cells: cells.iter().map(|cell| expected(cell.as_ref(), &truth.strings)).collect() };
                    truth.tables[table].insert(key, row);
                    step.ops.push(Op::Insert { table, key, cells });
                }
            }
        }
        if at == 0 {
            for table in 0..3 {
                step.ops.push(Op::Status { table, status: Status::Complete, read: Vec::new() });
            }
        } else {
            let next = match truth.status[0] {
                Status::Complete if random.chance(6) => Some(Status::Truncated { missing: random.below(4) as u32 }),
                Status::Complete if random.chance(3) => Some(Status::NotRecorded),
                Status::Complete if random.chance(3) && !truth.strings.is_empty() => Some(Status::Unavailable { reason: random.below(truth.strings.len() as u64) as u32 }),
                Status::Complete => None,
                _ if random.chance(35) => Some(Status::Complete),
                held => Some(held),
            };
            if let Some(status) = next {
                let read: Vec<u128> = match status {
                    Status::Truncated { .. } => truth.tables[0].keys().copied().filter(|_| random.chance(60)).collect(),
                    _ => Vec::new(),
                };
                truth.status[0] = status;
                truth.read = read.clone();
                step.ops.push(Op::Status { table: 0, status, read });
            }
        }
        let daily = (hour - DAILY_SLOT as Hour).rem_euclid(24) == 0;
        truth.reads = match at {
            0 => [true; 2],
            _ => [!random.chance(10), if daily { !random.chance(20) } else { random.chance(5) }],
        };
        step.reads = vec![(0, truth.status[0], truth.reads[0]), (1, Status::Complete, truth.reads[1]), (SLICE_READS, Status::Complete, true), (SLICED, Status::Complete, true), (BUSY, Status::Complete, true)];
        truth.whole = at == 0 || random.chance(8);
        truth.slices.resize(OWNERS as usize, None);
        for owner in 0..OWNERS {
            let on_slot = owner % 24 == hour.rem_euclid(24) as u32;
            if truth.whole || on_slot {
                truth.slices[owner as usize] = Some(hour);
                step.ops.push(Op::Slice { owner });
            }
        }
        if listed.len() > 3 && random.chance(15) {
            let rows: Vec<u64> = listed.iter().copied().collect();
            let (first, count) = if random.chance(50) { (rows[0], 1 + random.below(2)) } else { (rows[1 + random.below(rows.len() as u64 - 2) as usize], 1) };
            if (first..first + count).all(|row| listed.contains(&row)) {
                (first..first + count).for_each(|row| {
                    listed.remove(&row);
                });
                step.ops.push(Op::Forget { first, count });
            }
        }
        if random.chance(30) {
            for _ in 0..=random.below(2) {
                let cells: Vec<Value> = kinds[LOG]
                    .iter()
                    .map(|&kind| loop {
                        let value = value(&mut random, kind, truth.strings.len());
                        if !matches!(value, Value::Unrecord) {
                            break value;
                        }
                    })
                    .collect();
                let key = 1_000 + logged * 3;
                logged += 1;
                truth.log.push((key, hour, cells.iter().map(|cell| expected(Some(cell), &truth.strings)).collect()));
                step.ops.push(Op::Append { key, cells });
                listed.insert(logged as u64 - 1);
            }
        }
        steps.push(step);
        truths.push(truth.clone());
    }
    History { first, steps, truth: truths }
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

fn check_every_hour(bytes: Vec<u8>, history: &History) {
    let file = RecordingFile::open(Arc::new(bytes)).expect("a finished recording opens");
    let dir = file.run_dir(RUN).expect("the run's directory");
    let lexicon = file.lexicon(&dir).expect("the run's lexicon");
    let kinds = kinds();
    let census = file.census().expect("the file's census");
    assert_eq!(census.total(), census.length, "the census counts every byte of the file once");
    let hidden = |name: &str| {
        let form = file.root().forms.iter().position(|decl| decl.name == name).expect("a hidden recorder table");
        dir.tables.iter().position(|held| held.spec.table == TableId::Carry(recording_format::FormId(form as u16))).expect("declared in the run")
    };
    let (reads, timings) = (hidden(recording_format::marks::READS), hidden(recording_format::marks::TIMINGS));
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
        let timed: Vec<recording_format::scan::LoggedRow> = log_at(&file, &dir, timings, hour).expect("the timings").into_iter().filter(|row| row.born == hour).collect();
        let want = timings_of(hour);
        let cells: Vec<OwnedCell> = [i64::from(want.flags), want.callback_ns as i64, want.pool_bytes as i64, want.dropped_frames as i64].into_iter().map(OwnedCell::Number).collect();
        assert_eq!(timed.iter().map(|row| row.cells.clone()).collect::<Vec<_>>(), [cells], "the collector's timings at hour {hour}");
        for table in 0..2 {
            let held = &dir.tables[table];
            let keys = file.keys(held).expect("the table's keys");
            let column = |field: Field| held.spec.column(field).expect("a declared column");
            let read = |cells: &[OwnedCell], ordinal: usize| cells.get(ordinal).cloned().unwrap_or(OwnedCell::Absent);
            let alive = column_at(&file, &dir, table, column(Field::Alive), hour).expect("the alive column").unwrap_or_default();
            let values: Vec<Vec<OwnedCell>> = (0..kinds[table].len())
                .map(|field| column_at(&file, &dir, table, column(Field::Value(field as u16)), hour).expect("a value column").unwrap_or_default())
                .collect();
            let reads = column_at(&file, &dir, table, column(Field::Read), hour).expect("the read column").unwrap_or_default();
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
                        assert_eq!(read(&reads, ordinal), OwnedCell::Number(wanted), "table {table} key {key:x} read at hour {hour}");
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

#[derive(Clone, Debug)]
struct Stopping {
    bytes: Vec<u8>,
    synced: usize,
    ops: u64,
    stop: u64,
}

impl Stopping {
    fn after(stop: u64) -> Stopping {
        Stopping { bytes: Vec::new(), synced: 0, ops: 0, stop }
    }

    fn holding(bytes: Vec<u8>) -> Stopping {
        Stopping { synced: bytes.len(), bytes, ops: 0, stop: u64::MAX }
    }

    fn tick(&mut self) -> io::Result<()> {
        self.ops += 1;
        if self.ops >= self.stop { Err(io::Error::other("the recorder stops here")) } else { Ok(()) }
    }

    fn stopped(&self) -> io::Result<()> {
        if self.ops >= self.stop { Err(io::Error::other("the recorder has stopped")) } else { Ok(()) }
    }
}

impl Sink for Stopping {
    fn len(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.stopped()?;
        self.bytes.extend_from_slice(bytes);
        self.tick()
    }

    fn sync(&mut self) -> io::Result<()> {
        self.stopped()?;
        self.synced = self.bytes.len();
        self.tick()
    }
}

fn take_up(survived: Vec<u8>, history: &History, settings: &Settings) -> Vec<u8> {
    let file = match RecordingFile::open(Arc::new(survived.clone())) {
        Ok(file) => file,
        Err(_) => {
            let (sink, result) = record(Stopping::holding(Vec::new()), history, settings);
            result.expect("a recording begun again");
            return sink.expect("the recording's bytes").bytes;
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
    writer.into_sink().bytes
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
    let unbroken = sink.expect("the recording's bytes");
    let ends = revisions(&unbroken.bytes);
    assert!(ends.len() > 2, "the history commits more than twice");
    let mut stop = 2;
    while stop <= unbroken.ops {
        let (sink, result) = record(Stopping::after(stop), history, settings);
        assert!(result.is_err(), "the recorder stops after operation {stop}");
        let stopped = sink.expect("the sink outlives the stop");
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
    let unbroken = sink.expect("the recording's bytes");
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
    let (mut writer, _) = HourWriter::resume(Stopping::holding(unbroken.bytes[..cut].to_vec()), &file, settings.clone(), Box::new(RefusingForms)).expect("the file writer is taken up though its forms are not");
    let refused = writer.rebuild(&file, &mut fresh_store(), &mut |_| Ok(())).expect_err("a run whose forms this build cannot take up is not continued");
    assert!(crate::not_continued(&refused), "refused by name: {refused}");
    assert!(refused.to_string().starts_with(crate::NOT_CONTINUED) && refused.to_string().contains(REFUSED_FORMS), "{refused}");
    let (mut writer, _) = HourWriter::resume(Stopping::holding(unbroken.bytes[..cut].to_vec()), &file, settings, Box::new(NoForms)).expect("the same build takes it up");
    writer.rebuild(&file, &mut fresh_store(), &mut |_| Ok(())).expect("the same build continues it");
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
        let decl = |name: &str, kind: FormKind| FormDecl { name: name.to_owned(), kind, carry: Carry::None, seed: Seed::Run, carry_table: false };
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

fn how(settings: &Settings, threads: usize) -> crate::compact::Compacting {
    crate::compact::Compacting { codec: settings.codec, rules: settings.rules, threads }
}

fn compacted(bytes: &[u8], kept: Option<recording_format::Revision>, settings: &Settings) -> Vec<u8> {
    let file = RecordingFile::open(Arc::new(bytes.to_vec())).expect("the recording opens");
    let base = recording_format::writer::compact::base(&file, kept).expect("its kept part");
    let (sink, revision) = crate::compact::compact_into(&file, base, Vec::new(), &how(settings, 3), &|| false).expect("the recording compacts").expect("a tail to compact");
    assert_eq!(revision.length, sink.len() as u64, "the compacted file ends at its last revision");
    sink
}

fn daily(seed: u64, rule: CloseRule) -> Settings {
    let cadence = Cadence { hours: 1 + (seed % 9) as Hour, bytes: if seed % 4 == 0 { 900 } else { u64::MAX } };
    Settings { codec: if seed % 3 == 0 { Codec::Zstd } else { Codec::Packed }, ..settings(cadence, rule) }
}

#[test]
fn a_campaign_written_with_daily_commits_and_compacted_is_byte_for_byte_the_file_written_without_them() {
    for seed in 0..10 {
        let runs = campaign(seed);
        for rule in RULES {
            for tally in [false, true] {
                let committed = daily(seed, rule);
                let uncommitted = Settings { cadence: UNCOMMITTED, ..committed.clone() };
                let reference = written_runs(&runs, &uncommitted, tally);
                let bytes = written_runs(&runs, &committed, tally);
                assert!(bytes.len() > reference.len(), "seed {seed}: the daily commits wrote more than one part an epoch");
                let compacted = compacted(&bytes, None, &committed);
                assert!(compacted == reference, "seed {seed} rule {rule:?} forms {tally}: compacted, {} bytes against the uncommitted file's {}", compacted.len(), reference.len());
            }
        }
    }
}

#[test]
fn a_recording_compacted_then_continued_with_daily_commits_and_compacted_again_is_the_file_of_all_its_runs_written_without_commits() {
    for seed in 20..28 {
        let runs = campaign(seed);
        let split = 1 + seed as usize % (runs.len() - 1);
        let (earlier, later) = runs.split_at(split);
        for rule in RULES {
            let committed = daily(seed, rule);
            let uncommitted = Settings { cadence: UNCOMMITTED, ..committed.clone() };
            let mut whole = HourWriter::create(Vec::new(), uncommitted, forms_of(true)).expect("a new recording");
            write_runs(&mut whole, earlier, 0).expect("the earlier runs");
            write_runs(&mut whole, later, split as u32).expect("the later runs");
            let reference = whole.into_sink();
            let daily_layout = written_runs(earlier, &committed, true);
            let held = RecordingFile::open(Arc::new(daily_layout.clone())).expect("the daily recording opens");
            assert_eq!(recording_format::writer::compact::compacted_through(&held).expect("its runs"), None, "seed {seed}: no run of the daily layout is compact");
            let first = compacted(&daily_layout, None, &committed);
            let taken = RecordingFile::open(Arc::new(first.clone())).expect("the compacted recording opens");
            let (mut writer, _) = HourWriter::resume(first.clone(), &taken, committed.clone(), forms_of(true)).expect("the compacted recording is taken up");
            write_runs(&mut writer, later, split as u32).expect("the later runs go on");
            let continued = writer.into_sink();
            assert!(continued.starts_with(&first), "seed {seed}: a take-up appends to the compacted recording");
            let again = compacted(&continued, Some(taken.revision()), &committed);
            assert!(again.starts_with(&first), "seed {seed}: the second compaction keeps the first one's bytes");
            assert!(again == reference, "seed {seed} rule {rule:?}: compacted twice, {} bytes against the uncommitted file's {}", again.len(), reference.len());
            let file = RecordingFile::open(Arc::new(continued.clone())).expect("the continued recording opens");
            assert_eq!(recording_format::writer::compact::compacted_through(&file).expect("its runs"), Some(taken.revision()), "seed {seed}: the compact runs end where the first compaction ended");
            let scratch = Scratch::new(&format!("compaction-earliest-{seed}"));
            let path = scratch.recording(&continued);
            let how = how(&committed, 2);
            let outcome = crate::compact::compact_path_from(&path, crate::compact::Start::Earliest(None), &how, &|| false, crate::compact::copy_file, crate::compact::synced);
            assert!(matches!(outcome, crate::compact::Outcome::Compacted { .. }), "{outcome}");
            assert!(std::fs::read(&path).expect("the compacted recording") == reference, "seed {seed}: compacting from the earliest run not compact is the uncommitted file");
        }
    }
}

struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let folder = std::env::temp_dir().join(format!("recording-writer-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("the test's own folder");
        Scratch(folder)
    }

    fn recording(&self, bytes: &[u8]) -> std::path::PathBuf {
        let path = self.0.join("campaign.battleplan");
        std::fs::write(&path, bytes).expect("the test's recording");
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn reads_whole(bytes: &[u8]) -> recording_format::Revision {
    let file = RecordingFile::open(Arc::new(bytes.to_vec())).expect("the recording opens");
    for run in file.runs() {
        let dir = file.run_dir(run.run).expect("every run's directory");
        file.lexicon(&dir).expect("every run's lexicon");
        for held in &dir.tables {
            file.keys(held).expect("every table's keys");
            for column in &held.columns {
                for extent in column.years.iter().flatten() {
                    for entry in file.year_page(extent).expect("every year page").epochs {
                        file.epoch(&entry, entry.chunks()).expect("every epoch");
                    }
                }
            }
            for block in &held.log_blocks {
                file.log_rows(block).expect("every log block");
            }
        }
    }
    file.revision()
}

struct FileStopping {
    file: std::fs::File,
    length: u64,
    ops: u64,
    stop: u64,
    full: bool,
}

impl Sink for FileStopping {
    fn len(&self) -> u64 {
        self.length
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        use std::io::Write;
        self.ops += 1;
        if self.ops >= self.stop {
            return Err(if self.full { io::Error::from(io::ErrorKind::StorageFull) } else { io::Error::other("the recorder stops here") });
        }
        self.file.write_all(bytes)?;
        self.length += bytes.len() as u64;
        Ok(())
    }

    fn sync(&mut self) -> io::Result<()> {
        self.ops += 1;
        if self.ops >= self.stop {
            return Err(io::Error::other("the recorder stops here"));
        }
        self.file.sync_data()
    }
}

fn stopping_after(stop: u64, full: bool) -> impl FnOnce(&std::path::Path) -> io::Result<FileStopping> {
    move |path| Ok(FileStopping { file: std::fs::OpenOptions::new().write(true).create_new(true).open(path)?, length: 0, ops: 0, stop, full })
}

#[test]
fn a_recorder_stopped_after_any_write_or_sync_of_a_compaction_leaves_the_old_file_or_the_new_one_whole() {
    let scratch = Scratch::new("compaction-stopped");
    let runs = campaign(3);
    let settings = daily(4, RULES[0]);
    let reference = written_runs(&runs, &Settings { cadence: UNCOMMITTED, ..settings.clone() }, true);
    let bytes = written_runs(&runs, &settings, true);
    let original = reads_whole(&bytes);
    let mut stop = 1;
    loop {
        let path = scratch.recording(&bytes);
        let temporary = crate::compact::temporary(&path);
        std::fs::write(&temporary, b"a copy left by a recorder stopped part way").expect("a stale copy");
        let outcome = crate::compact::compact_path_with(&path, None, &how(&settings, 2), &|| false, stopping_after(stop, false), |_| Ok(()));
        let now = std::fs::read(&path).expect("the recording is still there");
        assert!(!temporary.exists(), "stopped after operation {stop}, compaction leaves no copy behind");
        if let crate::compact::Outcome::Compacted { revision, .. } = outcome {
            assert!(now == reference, "the replace leaves the compacted file");
            assert_eq!(reads_whole(&now), revision, "the compacted file reads whole");
            break;
        }
        assert!(matches!(outcome, crate::compact::Outcome::Failed(_)), "stopped after operation {stop}: {outcome}");
        assert!(now == bytes, "stopped after operation {stop}, the recording is untouched");
        assert_eq!(reads_whole(&now), original, "stopped after operation {stop}, the recording reads whole at its last revision");
        stop += 1;
    }
    assert!(stop > 20, "the compaction wrote and synced more than a few times");
}

#[test]
fn a_compaction_that_cannot_finish_leaves_the_recording_as_it_was_and_says_why() {
    use crate::compact::{Outcome, compact_path, compact_path_with};
    let scratch = Scratch::new("compaction-abandoned");
    let runs = campaign(5);
    let settings = daily(5, RULES[1]);
    let bytes = written_runs(&runs, &settings, true);
    let unchanged = |path: &std::path::Path, outcome: &Outcome, case: &str| {
        assert!(std::fs::read(path).expect("the recording") == bytes, "{case}: the recording is left as it was ({outcome})");
        assert!(!crate::compact::temporary(path).exists(), "{case}: no copy is left behind");
    };
    let path = scratch.recording(&bytes);
    let outcome = compact_path_with(&path, None, &how(&settings, 1), &|| false, stopping_after(40, true), |_| Ok(()));
    assert!(matches!(outcome, Outcome::DiskFull(_)), "a full disk is named: {outcome}");
    assert!(outcome.to_string().contains("too little free disk"), "{outcome}");
    unchanged(&path, &outcome, "a full disk");
    let outcome = compact_path(&path, None, &how(&settings, 1), &|| true);
    assert_eq!(outcome, Outcome::Stopped, "a recorder asked to stop does not replace the recording");
    assert!(outcome.to_string().contains("asked to stop"), "{outcome}");
    unchanged(&path, &outcome, "a stop");
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let late = || calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed) >= 2;
    let outcome = compact_path(&path, None, &how(&settings, 1), &late);
    assert_eq!(outcome, Outcome::Stopped, "a stop asked part way abandons it");
    unchanged(&path, &outcome, "a stop part way");
    let ends = revisions(&bytes);
    let under_way = ends
        .iter()
        .copied()
        .find(|&end| RecordingFile::open(Arc::new(bytes[..end as usize].to_vec())).is_ok_and(|file| !file.root().open.is_empty()))
        .expect("a revision with a run under way");
    let cut = scratch.0.join("cut.battleplan");
    std::fs::write(&cut, &bytes[..under_way as usize]).expect("the test's cut recording");
    let outcome = compact_path(&cut, None, &how(&settings, 1), &|| false);
    assert!(matches!(&outcome, Outcome::Refused(why) if why.contains("run under way")), "a run under way is refused by name: {outcome}");
    assert!(std::fs::read(&cut).expect("the cut recording") == bytes[..under_way as usize], "the run under way is left as it was");
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&path).expect("another program holds the recording");
        let outcome = compact_path(&path, None, &how(&settings, 1), &|| false);
        assert!(matches!(outcome, Outcome::HeldOpen(_)), "a recording held open is named: {outcome}");
        assert!(outcome.to_string().contains("held open"), "{outcome}");
        unchanged(&path, &outcome, "a recording held open");
        drop(held);
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 7);
    let reader = options.open(&path).expect("the app reads the recording");
    let outcome = compact_path(&path, None, &how(&settings, 0), &|| false);
    assert!(matches!(outcome, Outcome::Compacted { .. }), "a recording the app reads is compacted: {outcome}");
    let mut old = vec![0; bytes.len()];
    recording_format::ReadAt::read_at(&reader, 0, &mut old).expect("the app's handle still reads");
    assert!(old == bytes, "the app's handle reads the recording it opened until it opens the new one");
    let once = std::fs::read(&path).expect("the compacted recording");
    let taken = reads_whole(&once);
    assert_eq!(compact_path(&path, Some(taken), &how(&settings, 1), &|| false), Outcome::Nothing, "a recording compacted up to the revision taken up has nothing left to compact");
    let again = compact_path(&path, None, &how(&settings, 1), &|| false);
    assert!(matches!(again, Outcome::Compacted { .. }), "{again}");
    assert!(std::fs::read(&path).expect("the recording compacted twice") == once, "compacting a compacted recording again gives the same bytes");
}

#[test]
fn a_revision_kept_outside_the_recording_keeps_its_bytes_and_compaction_starts_after_its_run() {
    let scratch = Scratch::new("compaction-kept");
    let runs = campaign(11);
    let settings = daily(11, RULES[0]);
    let bytes = written_runs(&runs, &settings, true);
    let open = |length: u64| RecordingFile::open(Arc::new(bytes[..length as usize].to_vec())).expect("a whole revision");
    let ends = revisions(&bytes);
    let mid_run = ends.iter().copied().find(|&end| !open(end).root().open.is_empty()).expect("a revision with a run under way");
    let kept = open(mid_run).revision();
    let file = RecordingFile::open(Arc::new(bytes.clone())).expect("the recording opens");
    let base = recording_format::writer::compact::base(&file, Some(kept)).expect("its kept part").expect("a kept revision");
    assert!(base.length > kept.length && open(base.length).root().open.is_empty(), "compaction starts at the first revision after the kept one with no run under way");
    let path = scratch.recording(&bytes);
    let outcome = crate::compact::compact_path(&path, Some(kept), &how(&settings, 2), &|| false);
    assert!(matches!(outcome, crate::compact::Outcome::Compacted { .. }), "{outcome}");
    let now = std::fs::read(&path).expect("the compacted recording");
    assert!(now.starts_with(&bytes[..base.length as usize]), "every byte through the kept revision's run is kept");
    assert!(now.len() < bytes.len(), "the runs after it are compacted");
    assert_eq!(RecordingFile::open(Arc::new(now[..kept.length as usize].to_vec())).expect("the kept revision").revision(), kept, "the kept revision is still held");
    reads_whole(&now);
}

#[test]
fn a_compaction_in_its_own_thread_reports_when_done_and_a_stop_or_a_drop_leaves_the_recording_as_it_was() {
    use crate::compact::{Outcome, Start, copy_file, spawn_with, synced, temporary};
    use std::sync::atomic::{AtomicBool, Ordering};
    let scratch = Scratch::new("compaction-running");
    let runs = campaign(7);
    let settings = daily(7, RULES[0]);
    let reference = written_runs(&runs, &Settings { cadence: UNCOMMITTED, ..settings.clone() }, true);
    let bytes = written_runs(&runs, &settings, true);
    let test = std::thread::current().id();
    let held = |path: &std::path::Path, released: &Arc<AtomicBool>| {
        let (tell, started) = std::sync::mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (stopping, release) = (Arc::clone(&stop), Arc::clone(released));
        let running = spawn_with(path, Start::After(None), &how(&settings, 2), stop, copy_file, move |sink| {
            assert_ne!(std::thread::current().id(), test, "the compaction runs in its own thread");
            tell.send(std::thread::current()).expect("the test waits for the compaction");
            while !release.load(Ordering::Acquire) && !stopping.load(Ordering::Acquire) {
                std::thread::park();
            }
            synced(sink)
        });
        (running, started.recv().expect("the compaction reached its copy's sync"))
    };
    let path = scratch.recording(&bytes);
    let released = Arc::new(AtomicBool::new(false));
    let (mut running, thread) = held(&path, &released);
    assert_eq!(running.poll(), None, "a held compaction has no outcome yet");
    released.store(true, Ordering::Release);
    thread.unpark();
    assert!(matches!(running.wait(), Outcome::Compacted { .. }), "a released compaction finishes");
    assert!(std::fs::read(&path).expect("the compacted recording") == reference, "and replaces the recording with the uncommitted layout");
    for dropped in [false, true] {
        let path = scratch.recording(&bytes);
        let (running, _) = held(&path, &Arc::new(AtomicBool::new(false)));
        if dropped {
            drop(running);
        } else {
            running.stop();
            assert_eq!(running.wait(), Outcome::Stopped, "a stopped compaction says so");
        }
        assert!(std::fs::read(&path).expect("the recording") == bytes, "dropped {dropped}: the recording is as it was");
        assert!(!temporary(&path).exists(), "dropped {dropped}: no copy is left behind");
    }
    let finished = crate::compact::Running::finished(Outcome::Nothing);
    assert_eq!(finished.wait(), Outcome::Nothing, "an outcome reached without a thread is reported as one");
}

#[test]
fn a_compaction_holds_at_most_a_window_of_pieces_a_thread_whatever_the_recording_s_length() {
    use recording_format::writer::compact::{Compaction, Resident, WINDOW_A_THREAD, compact};
    use std::sync::atomic::Ordering;
    for (seed, threads) in [(13, 1), (14, 2), (15, 4)] {
        let settings = daily(seed, RULES[0]);
        let bytes = written_runs(&campaign(seed), &settings, true);
        let file = RecordingFile::open(Arc::new(bytes)).expect("the recording opens");
        let resident = Resident::default();
        let how = Compaction { codec: settings.codec, rules: settings.rules, threads, stop: &|| false, resident: Some(&resident) };
        let mut named = |_: &mut recording_format::FileWriter<Vec<u8>>, _: &RecordingFile, _: &recording_format::Root, _: u64| Ok(());
        compact(&file, None, Vec::new(), &how, &mut named).expect("the recording compacts").expect("a tail to compact");
        let window = threads * WINDOW_A_THREAD;
        let (pieces, bytes) = (resident.peak_pieces.load(Ordering::Acquire), resident.peak_bytes.load(Ordering::Acquire));
        let (largest, total, count) = (resident.largest.load(Ordering::Acquire), resident.total.load(Ordering::Acquire), resident.count.load(Ordering::Acquire));
        assert!(count > 4 * window, "seed {seed}: {count} pieces, many more than a window of {window}");
        assert!(pieces <= window, "seed {seed}, {threads} threads: {pieces} pieces held at once, more than {window}");
        assert!(bytes <= window as u64 * largest, "seed {seed}: {bytes} epoch bytes held at once, more than {window} pieces of at most {largest}");
        assert!(bytes < total, "seed {seed}: never all {total} bytes at once");
    }
}
