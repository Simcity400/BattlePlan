use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use recording::{At, Cell, Choices, ColumnId, Field, Generation, Keys, Limits, NONE_REASON, Reader, Scalar, Standing};
use recording_format::{CloseRule, CloseRules, Hour, RunId, RunStart, Shape, StartReason};
use recording_writer::{Cadence, HourWriter, NoForms, Settings, recorded_tables, spec::store_kinds};
use replay_columnar::manifest::Status;
use replay_columnar::state::{Cell as Put, Kind as Held};
use replay_columnar::store::Store;
use replay_columnar::unit::Discard;
use replay_data::rows::TableId;
use replay_data::scope::CaptureMode;

const KEYS: u128 = 10;
const HOURS: usize = 70;
const FIRST: Hour = 500;

#[derive(Clone, Debug)]
enum Given {
    Number(u64),
    Signed(i64),
    Flag(bool),
    None,
    Text(u32),
    Words(Vec<u32>),
    Longs(Vec<u64>),
    Bytes(Vec<u8>),
    Unrecorded,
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

fn given(random: &mut Random, kind: Held, strings: u32) -> Given {
    if random.chance(10) {
        return Given::Unrecorded;
    }
    let optional = matches!(kind, Held::OptionalI32 | Held::OptionalU32 | Held::OptionalI64 | Held::OptionalU64);
    if optional && random.chance(30) {
        return Given::None;
    }
    match kind {
        Held::U8 => Given::Number(random.below(200)),
        Held::U16 => Given::Number(random.below(60_000)),
        Held::U32 | Held::OptionalU32 => Given::Number(random.below(4_000_000_000)),
        Held::U64 | Held::OptionalU64 => Given::Number(random.next()),
        Held::I8 => Given::Signed(random.below(200) as i64 - 100),
        Held::I16 => Given::Signed(random.below(60_000) as i64 - 30_000),
        Held::I32 | Held::OptionalI32 => Given::Signed(random.below(4_000_000) as i64 - 2_000_000),
        Held::I64 | Held::OptionalI64 => Given::Signed(random.next() as i64),
        Held::Bool => Given::Flag(random.chance(50)),
        Held::Bytes if strings > 0 => Given::Text(random.below(u64::from(strings)) as u32),
        Held::Bytes => Given::Unrecorded,
        Held::U32List => Given::Words((0..random.below(4)).map(|_| random.next() as u32).collect()),
        Held::U64List => Given::Longs((0..random.below(3)).map(|_| random.next()).collect()),
        Held::Opaque => Given::Bytes((0..random.below(6)).map(|_| random.next() as u8).collect()),
    }
}

fn put(kind: Held, value: &Given) -> Put<'_> {
    match (kind, value) {
        (Held::U8, Given::Number(value)) => Put::U8(*value as u8),
        (Held::U16, Given::Number(value)) => Put::U16(*value as u16),
        (Held::U32, Given::Number(value)) => Put::U32(*value as u32),
        (Held::U64, Given::Number(value)) => Put::U64(*value),
        (Held::I8, Given::Signed(value)) => Put::I8(*value as i8),
        (Held::I16, Given::Signed(value)) => Put::I16(*value as i16),
        (Held::I32, Given::Signed(value)) => Put::I32(*value as i32),
        (Held::I64, Given::Signed(value)) => Put::I64(*value),
        (Held::Bool, Given::Flag(value)) => Put::Bool(*value),
        (Held::OptionalI32, Given::Signed(value)) => Put::OptionalI32(Some(*value as i32)),
        (Held::OptionalI32, Given::None) => Put::OptionalI32(None),
        (Held::OptionalU32, Given::Number(value)) => Put::OptionalU32(Some(*value as u32)),
        (Held::OptionalU32, Given::None) => Put::OptionalU32(None),
        (Held::OptionalI64, Given::Signed(value)) => Put::OptionalI64(Some(*value)),
        (Held::OptionalI64, Given::None) => Put::OptionalI64(None),
        (Held::OptionalU64, Given::Number(value)) => Put::OptionalU64(Some(*value)),
        (Held::OptionalU64, Given::None) => Put::OptionalU64(None),
        (Held::Bytes, Given::Text(id)) => Put::Bytes(*id),
        (Held::U32List, Given::Words(items)) => Put::U32List(items),
        (Held::U64List, Given::Longs(items)) => Put::U64List(items),
        (Held::Opaque, Given::Bytes(bytes)) => Put::Opaque(bytes),
        (kind, value) => unreachable!("{value:?} is not given to a {kind:?} column"),
    }
}

fn expected(value: &Given, strings: &[Vec<u8>]) -> Cell<'static> {
    match value {
        Given::Number(value) => Cell::Value(Scalar::Uint(*value)),
        Given::Signed(value) => Cell::Value(Scalar::Int(*value)),
        Given::Flag(value) => Cell::Value(Scalar::Bool(*value)),
        Given::None => Cell::Missing(NONE_REASON),
        Given::Text(id) => Cell::Value(Scalar::Bytes(Cow::Owned(strings[*id as usize].clone()))),
        Given::Words(items) => Cell::Value(Scalar::Bytes(Cow::Owned(items.iter().flat_map(|item| item.to_le_bytes()).collect()))),
        Given::Longs(items) => Cell::Value(Scalar::Bytes(Cow::Owned(items.iter().flat_map(|item| item.to_le_bytes()).collect()))),
        Given::Bytes(bytes) => Cell::Value(Scalar::Bytes(Cow::Owned(bytes.clone()))),
        Given::Unrecorded => Cell::Unrecorded,
    }
}

fn chosen() -> Vec<TableId> {
    let state = |table: &TableId| recording_format::tables::shape(*table) == Shape::State;
    let holds = |table: &TableId, wanted: fn(&replay_data::rows::Kind) -> bool| table.schema().iter().any(wanted);
    let optional = TableId::ALL.into_iter().filter(state).find(|table| holds(table, |kind| matches!(kind, replay_data::rows::Kind::OptionalI32 | replay_data::rows::Kind::OptionalU64)));
    let text = TableId::ALL.into_iter().filter(state).find(|table| holds(table, |kind| matches!(kind, replay_data::rows::Kind::Bytes)) && Some(*table) != optional);
    let lists = TableId::ALL
        .into_iter()
        .filter(state)
        .find(|table| holds(table, |kind| matches!(kind, replay_data::rows::Kind::U32List | replay_data::rows::Kind::U64List | replay_data::rows::Kind::Opaque)) && Some(*table) != optional && Some(*table) != text);
    [optional, text, lists].into_iter().flatten().collect()
}

type Truth = BTreeMap<u128, Vec<Cell<'static>>>;

#[test]
fn the_reader_sees_a_final_amendment_and_its_checkpoint_in_the_same_hour() {
    use recording_format::writer::cycle::{Layout, Pending, layout_background};
    use recording_format::{Carry, Cell as Written, Class, Codec, ColumnKind, FileWriter, FormDecl, FormKind, RecordingFile, Refresh, Seed, TableId as Table, TableSpec};

    let run = RunId(0);
    let how = Layout { codec: Codec::Packed, budget: recording_writer::cycle::TAIL_BUDGET, threads: 1, chains: &[], pace: &|| true, spent: None };
    let closes_at_stop = CloseRules { hourly: CloseRule { r: 8, floor: 1, ceiling: 3 }, ..CloseRules::START };
    for (rules, commits) in [
        (CloseRules::START, &[][..]),
        (CloseRules::START, &[2]),
        (CloseRules::START, &[0, 2]),
        (CloseRules::START, &[1, 2]),
        (closes_at_stop, &[2]),
    ] {
        let mut writer = FileWriter::create(Vec::new()).unwrap().with_rules(rules);
        let form = writer.form(FormDecl::fact("choices".into(), FormKind::Log, Carry::None, Seed::Branch, true));
        let tables = writer.begin_run(run, RunStart { first: FIRST, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: Some(1), loaded: None }).unwrap();
        let log = tables.declare(TableSpec::log(Table::Form(form), &[ColumnKind::Number]));
        let carry = tables.declare(TableSpec::state(Table::Carry(form), Refresh::Hourly, false, &[(ColumnKind::Bytes, Class::Hourly)]));
        tables.log(log).unwrap().standing(recording_format::Standing::Complete);
        let row = tables.log(log).unwrap().born(7, &[Written::number(0)]);
        let state = tables.state(carry).unwrap();
        state.standing(recording_format::Standing::Complete);
        let key = state.born(7);
        for offset in 0..3 {
            let tables = writer.run(run).unwrap();
            tables.log(log).unwrap().amend(row, 0, Written::number(i64::from(offset)));
            tables.state(carry).unwrap().set(key, 0, Written::bytes(&[7, offset, 9]));
            writer.end_hour(run, FIRST + i32::from(offset)).unwrap();
            if commits.contains(&offset) {
                writer.commit().unwrap();
            }
        }
        let pending = commits.contains(&2).then(|| {
            let snapshot = RecordingFile::open(Arc::new(writer.sink().clone())).unwrap();
            writer.lay(Pending { length: snapshot.revision().length, from: 0 }).unwrap();
            layout_background(&snapshot, 0, &how, || false).unwrap()
        });
        let tables = writer.run(run).unwrap();
        tables.log(log).unwrap().amend(row, 0, Written::number(3));
        tables.state(carry).unwrap().set(key, 0, Written::bytes(&[7, 3, 9]));
        writer.finish_run(run).unwrap();
        if let Some(image) = pending {
            assert!(writer.pending().unwrap().is_none());
            assert!(writer.install(image).unwrap().is_none());
            let current = RecordingFile::open(Arc::new(writer.sink().clone())).unwrap();
            let fresh = layout_background(&current, 0, &how, || false).unwrap();
            writer.install(fresh).unwrap().expect("compact the corrected revision");
            writer.settle(&[], 0).unwrap();
        }

        let reader = Reader::open(Arc::new(writer.into_sink()), Limits::ASSIGNED).unwrap();
        let line = reader.line(0, &Choices::default()).unwrap();
        let generation = Generation::new(0);
        for (offset, value) in [(0, 0), (1, 1), (2, 3)] {
            let at = At { revision: reader.revision(), line: line.id, hour: FIRST + offset };
            let mut batch = reader.batch(&generation);
            let event = batch.log(&at, Table::Form(form), 0..1);
            let checkpoint = batch.column(&at, ColumnId { table: Table::Carry(form), field: Field::Value(0) }, Keys::All);
            let mut answers = batch.run(None);
            assert_eq!(answers.take(event).unwrap().cells, [Cell::Value(Scalar::Int(i64::from(value)))]);
            assert_eq!(answers.take(checkpoint).unwrap().values.get(7), Cell::Value(Scalar::Bytes(Cow::Borrowed(&[7, value, 9]))));
        }
    }
}

#[test]
fn every_cell_the_collector_handed_over_reads_back_through_the_reader_as_handed_over() {
    let tables = chosen();
    assert!(tables.len() >= 2, "the schema holds state tables with optional, text and list columns");
    let kinds = store_kinds();
    let mut store = Store::new(kinds.clone(), vec![false; kinds.len()]);
    store.declare_logs(&replay_data::rows::logs()).expect("the schema's logs");
    let rule = CloseRule { r: 2, floor: 1, ceiling: 40 };
    let settings = Settings {
        codec: recording_format::codec::CHOSEN,
        rules: CloseRules { hourly: rule, daily: rule, rare: rule },
        cadence: Cadence { hours: 9, bytes: u64::MAX },
        tables: recorded_tables(CaptureMode::Full),
    };
    let mut writer = HourWriter::create(Vec::new(), settings, Box::new(NoForms)).expect("a new recording");
    writer.begin_run(RunId(0), 1, RunStart { first: FIRST, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: Some(1), loaded: None }, None).expect("the run begins");
    store.begin_run(FIRST);
    let mut random = Random(0x5EED_CAFE);
    let mut strings: Vec<Vec<u8>> = Vec::new();
    let mut truth: Vec<Truth> = vec![Truth::new(); tables.len()];
    let mut hours: Vec<(Vec<Truth>, Vec<bool>)> = Vec::with_capacity(HOURS);
    let mut blind = vec![false; tables.len()];
    for at in 0..HOURS {
        let hour = FIRST + at as Hour;
        let appended: Vec<Vec<u8>> = (0..random.below(3)).map(|count| format!("text {} {count}", strings.len()).into_bytes()).collect();
        let appends: Vec<&[u8]> = appended.iter().map(Vec::as_slice).collect();
        store.begin_hour(hour, &appends).expect("the hour begins");
        strings.extend(appended.iter().cloned());
        for (slot, &table) in tables.iter().enumerate() {
            let columns = &kinds[table.index()];
            {
                let mut changes = store.table(table.index()).expect("a chosen table");
                for number in 0..KEYS {
                    let key = (number + 1) * 7_919;
                    let alive = truth[slot].contains_key(&key);
                    if alive && random.chance(8) {
                        let at = changes.slot(key).expect("an alive key");
                        changes.delete(at).expect("a key dies");
                        truth[slot].remove(&key);
                    } else if alive && random.chance(40) {
                        let column = random.below(columns.len() as u64) as usize;
                        let value = given(&mut random, columns[column], strings.len() as u32);
                        let at = changes.slot(key).expect("an alive key");
                        match value {
                            Given::Unrecorded => changes.unrecord(at, column).expect("a cell unrecorded"),
                            ref value => changes.write(at, column, put(columns[column], value)).expect("a cell written"),
                        }
                        truth[slot].get_mut(&key).expect("an alive key")[column] = expected(&value, &strings);
                    } else if !alive && random.chance(if at == 0 { 70 } else { 20 }) {
                        let at = changes.insert(key).expect("a key is born");
                        let mut row = Vec::with_capacity(columns.len());
                        for (column, &kind) in columns.iter().enumerate() {
                            let value = given(&mut random, kind, strings.len() as u32);
                            match value {
                                Given::Unrecorded => changes.unrecord(at, column).expect("a cell unrecorded"),
                                ref value => changes.write(at, column, put(kind, value)).expect("a cell written"),
                            }
                            row.push(expected(&value, &strings));
                        }
                        truth[slot].insert(key, row);
                    }
                }
            }
            if at == 0 || random.chance(10) {
                blind[slot] = at > 0 && !blind[slot];
                let status = if blind[slot] { Status::NotRecorded } else { Status::Complete };
                store.status(table.index(), status, true, None, false).expect("the table's standing");
            }
        }
        store.end_hour(&mut Discard).expect("the hour settles");
        writer.hour(&store, hour).expect("the hour is written");
        if writer.due() {
            writer.commit(Some(&store), &[]).expect("a revision");
        }
        hours.push((truth.clone(), blind.clone()));
    }
    writer.finish_run(&[]).expect("the run finishes");
    let bytes = writer.into_sink();

    let reader = Reader::open(Arc::new(bytes), Limits::ASSIGNED).expect("the reader opens the recorder's file");
    let line = reader.line(0, &Choices::default()).expect("the run's line");
    let generation = Generation::new(0);
    for (at, (truth, blind)) in hours.iter().enumerate() {
        let hour = FIRST + at as Hour;
        let when = At { revision: reader.revision(), line: line.id, hour };
        for (slot, &table) in tables.iter().enumerate() {
            let columns = kinds[table.index()].len();
            let mut batch = reader.batch(&generation);
            let asked: Vec<_> = (0..columns as u16)
                .map(|field| batch.column(&when, ColumnId { table: recording_format::TableId::from(table), field: Field::Value(field) }, Keys::All))
                .collect();
            let mut answers = batch.run(None);
            for (field, ask) in asked.into_iter().enumerate() {
                let got = answers.take(ask).unwrap_or_else(|refusal| panic!("{table:?} field {field} at hour {hour}: {refusal:?}"));
                assert_eq!(matches!(got.standing, Standing::NotRecorded(_)), blind[slot], "{table:?} at hour {hour}: its standing");
                for number in 0..KEYS {
                    let key = (number + 1) * 7_919;
                    let want = match truth[slot].get(&key) {
                        _ if blind[slot] => Cell::Unrecorded,
                        None => Cell::Absent,
                        Some(row) => row[field].clone(),
                    };
                    assert_eq!(got.values.get(key).into_owned(), want, "{table:?} key {key} field {field} at hour {hour}");
                }
            }
        }
    }
}
