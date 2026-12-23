use std::collections::BTreeMap;
use std::sync::Arc;

use fold_shapes::{Amend, Entry, LogForm, Mode, Numeric, Open, SpanForm, Table, TableForm};
use proptest::prelude::*;

use crate::cell::{Birth, Cell, ColumnKind, OPTIONAL_NONE, OwnedCell};
use crate::close::{Class, CloseRule, CloseRules};
use crate::codec::Codec;
use crate::directory::{Candidate, Capture, EpochEntry, Evidence, Refresh, RunDir, RunStart, Shape, StartReason, TableSpec};
use crate::file::RecordingFile;
use crate::forms::{self, Carry, FormDecl, FormKind, Seed, total_number, total_status};
use crate::header::{FORMAT, HEADER_BYTES, MAGIC};
use crate::ids::{Field, FormId, Hour, Key, RunId, StringId, TableId};
use crate::refused::Refused;
use crate::scan::{column_at, log_at, spans_at};
use crate::standing::Standing;
use crate::writer::FileWriter;

const RUN: RunId = RunId(0);

fn start(first: Hour) -> RunStart {
    RunStart { first, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: Some(7), loaded: None }
}

fn candidates() -> Vec<Candidate> {
    vec![Candidate { parent: RunId(7), hour: 120, evidence: Evidence::Counters }, Candidate { parent: RunId(3), hour: -4, evidence: Evidence::Unconfirmed }]
}

fn open(bytes: Vec<u8>) -> RecordingFile {
    match RecordingFile::open(Arc::new(bytes)) {
        Ok(file) => file,
        Err(refused) => panic!("the written recording is refused: {refused}"),
    }
}

fn key_of(at: usize) -> Key {
    ((at as u128) << 70) | (at as u128 * 31 + 5)
}

fn rules(rule: CloseRule) -> CloseRules {
    CloseRules { hourly: rule, daily: rule, rare: rule }
}

fn table_at(dir: &RunDir, table: TableId) -> usize {
    dir.tables.iter().position(|held| held.spec.table == table).expect("the table is in the run directory")
}

fn column_of(dir: &RunDir, table: usize, field: Field) -> usize {
    dir.tables[table].spec.column(field).expect("the column is declared")
}

fn epochs_of(file: &RecordingFile, dir: &RunDir, table: usize, column: usize) -> Vec<EpochEntry> {
    let held = &dir.tables[table].columns[column];
    let mut entries = Vec::new();
    for extent in held.years.iter().flatten() {
        entries.extend(file.year_page(extent).expect("the year page reads").epochs);
    }
    entries.extend(held.recent.iter().cloned());
    entries
}

#[derive(Default)]
struct Windowed {
    opening: Vec<OwnedCell>,
    within: bool,
    skips: bool,
    changes: Vec<(Hour, u32, OwnedCell)>,
}

impl crate::EpochSink for Windowed {
    fn begin(&mut self, _kind: ColumnKind, _first: Hour, _through: Hour, _keys: usize, _changes: usize) -> Result<(), Refused> {
        Ok(())
    }

    fn snapshot(&mut self, _ordinal: u32, cell: Cell<'_>) -> Result<(), Refused> {
        self.opening.push(cell.owned());
        Ok(())
    }

    fn part(&mut self, _after: Hour, _through: Hour, _changes: usize) -> Result<(), Refused> {
        Ok(())
    }

    fn opens(&self) -> bool {
        !self.skips
    }

    fn window(&mut self) -> Result<(), Refused> {
        self.within = true;
        Ok(())
    }

    fn change(&mut self, hour: Hour, ordinal: u32, cell: Cell<'_>) -> Result<(), Refused> {
        if self.within {
            self.changes.push((hour, ordinal, cell.owned()));
        } else {
            self.opening.resize(self.opening.len().max(ordinal as usize + 1), OwnedCell::Absent);
            self.opening[ordinal as usize] = cell.owned();
        }
        Ok(())
    }

    fn end(&mut self, _last: Hour) -> Result<(), Refused> {
        Ok(())
    }
}

fn windows_agree_with_the_whole_epoch(file: &RecordingFile, entry: &EpochEntry, hours: &[Hour]) {
    let whole = file.epoch(entry, crate::epoch::ALL_CHUNKS).expect("whole epoch");
    let inside: Vec<Hour> = hours.iter().copied().filter(|hour| (entry.first..=entry.last).contains(hour)).collect();
    let backwards = crate::Window { chunks: None, only: None, after: entry.first + 1, through: entry.first };
    for refused in [file.window_into(entry, &backwards, &mut Windowed::default()), file.window_bundle_into(&[entry], &backwards, &mut [Windowed::default()]).map(drop)] {
        assert!(refused.is_err_and(|refused| matches!(&refused, Refused::Io { detail, .. } if detail.contains("before it starts"))), "a stretch that ends before it starts");
    }
    for (at, &after) in inside.iter().enumerate() {
        let column = whole.column_at(after);
        let mut opening: Vec<OwnedCell> = (0..column.len() as u32).map(|ordinal| column.get(ordinal, &whole).owned()).collect();
        while opening.last() == Some(&OwnedCell::Absent) {
            opening.pop();
        }
        for &through in &inside[at..] {
            let changes: Vec<(Hour, u32, OwnedCell)> = whole.slice(after, through).map(|at| whole.change(at)).map(|(hour, ordinal, cell)| (hour, ordinal, cell.owned())).collect();
            let some = crate::RowSet::new(changes.iter().rev().map(|&(_, ordinal, _)| ordinal).filter(|ordinal| ordinal % 3 == 1).collect());
            for only in [None, Some(&some)] {
                let mut got = Windowed::default();
                file.window_into(entry, &crate::Window { chunks: None, only, after, through }, &mut got).expect("window");
                let wanted = |ordinal: u32| only.is_none_or(|only| only.contains(&ordinal));
                let expected: Vec<_> = changes.iter().filter(|&&(_, ordinal, _)| wanted(ordinal)).cloned().collect();
                assert_eq!(got.changes, expected, "changes after hour {after} up to {through}");
                let mut walked = Windowed { skips: true, ..Windowed::default() };
                file.window_into(entry, &crate::Window { chunks: None, only, after, through }, &mut walked).expect("window without its opening values");
                assert_eq!(walked.changes, expected, "changes after hour {after} up to {through}, read without the values before them");
                while got.opening.last() == Some(&OwnedCell::Absent) {
                    got.opening.pop();
                }
                match only {
                    None => assert_eq!(got.opening, opening, "values at hour {after}"),
                    Some(only) => {
                        let row = |held: &[OwnedCell], ordinal: u32| held.get(ordinal as usize).cloned().unwrap_or(OwnedCell::Absent);
                        only.iter().for_each(|&ordinal| assert_eq!(row(&got.opening, ordinal), row(&opening, ordinal), "row {ordinal} at hour {after}"));
                    }
                }
            }
        }
    }
}

#[test]
fn a_development_build_recording_is_refused_by_name() {
    for format in [12_u32, 18, 19] {
        let mut development = b"H4COLUMN".to_vec();
        development.extend_from_slice(&format.to_le_bytes());
        development.extend_from_slice(&[0; 64]);
        let refused = RecordingFile::open(Arc::new(development)).err().expect("a development build's recording is refused");
        assert_eq!(refused, Refused::DevelopmentBuild);
        assert_eq!(refused.to_string(), "This recording was made by a development build of BattlePlan and can't be opened");
        assert_eq!(refused.name(), "development build recording");
    }

    let mut layout = b"H4RP".to_vec();
    layout.extend_from_slice(&[3, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(RecordingFile::open(Arc::new(layout)).err(), Some(Refused::DevelopmentBuild));

    for (format, says) in [(1_u32, "0.1.1-nightly.20261216.5436"), (4, "older BattlePlan test build"), (5, "0.1.1-nightly.20261217.5470")] {
        let mut older = MAGIC.to_vec();
        older.extend_from_slice(&format.to_le_bytes());
        older.extend_from_slice(&[0; 64]);
        let refused = RecordingFile::open(Arc::new(older)).err().expect("an older format is refused");
        assert_eq!(refused, Refused::OlderFormat { format });
        assert!(refused.to_string().contains(says) && crate::refused::is_older_format(&refused.to_string()), "{refused}");
    }

    let mut newer = MAGIC.to_vec();
    newer.extend_from_slice(&(FORMAT + 1).to_le_bytes());
    assert_eq!(RecordingFile::open(Arc::new(newer)).err(), Some(Refused::NewerFormat { format: FORMAT + 1 }));

    assert_eq!(RecordingFile::open(Arc::new(b"PK not a recording".to_vec())).err(), Some(Refused::NotARecording));
}

#[test]
fn format_2_codecs_roundtrip_key_major_varint_d2_bytes_dict_and_chunk_filter() {
    use crate::epoch::{CHUNK, ChangeRun, encode_epoch, encode_snapshot, encode_snapshot_numbers, stored_run};
    use crate::{Epoch, State, Value};

    let keys = CHUNK + 20;
    let mut states = vec![State::Value as u8; keys];
    let mut snap_nums = vec![0i64; keys];
    snap_nums[0] = 1_000_000_000_000;
    snap_nums[CHUNK + 5] = -999_999_999_999;
    states[5] = State::Absent as u8;
    let snapshot = encode_snapshot_numbers(&states, |at| snap_nums[at]);

    let mut run = ChangeRun::new(10);
    let mut cur_state = states.clone();
    let mut cur_val = snap_nums.clone();
    let active: Vec<u32> = vec![0, 1, 5, 10, CHUNK as u32 + 2, CHUNK as u32 + 5];
    let mut expected_changes: Vec<(Hour, u32, OwnedCell)> = Vec::new();
    for step in 1..=30_i32 {
        let hour = 10 + step;
        for &ord in &active {
            let idx = ord as usize;
            let prior = match State::from_bits(cur_state[idx]) {
                State::Value => Cell::Value(Value::Number(cur_val[idx])),
                State::Missing => Cell::Missing(StringId(cur_val[idx] as u32)),
                State::Unrecorded => Cell::Unrecorded,
                State::Absent => Cell::Absent,
            };
            let next = if ord == 5 && step == 10 {
                OwnedCell::Absent
            } else if ord == 5 && step == 11 {
                OwnedCell::Unrecorded
            } else if ord == 5 && step == 12 {
                OwnedCell::Missing(StringId(7))
            } else if ord == 5 && step == 13 {
                OwnedCell::Number(42)
            } else if ord == 1 {
                OwnedCell::Number(i64::from(step) * 10)
            } else {
                OwnedCell::Number(cur_val[idx] + i64::from(step) * 3 + i64::from(ord % 7))
            };
            run.push(hour, ord, next.as_cell(), prior);
            match &next {
                OwnedCell::Number(v) => {
                    cur_state[idx] = State::Value as u8;
                    cur_val[idx] = *v;
                }
                OwnedCell::Missing(id) => {
                    cur_state[idx] = State::Missing as u8;
                    cur_val[idx] = i64::from(id.0);
                }
                OwnedCell::Unrecorded => {
                    cur_state[idx] = State::Unrecorded as u8;
                    cur_val[idx] = 0;
                }
                OwnedCell::Absent => {
                    cur_state[idx] = State::Absent as u8;
                    cur_val[idx] = 0;
                }
                OwnedCell::Bytes(_) => unreachable!(),
            }
            expected_changes.push((hour, ord, next));
        }
    }
    let raw = encode_epoch(ColumnKind::Number, 10, 40, keys, &snapshot, &run);
    let full = Epoch::decode(&raw).expect("decode key-major epoch");
    assert_eq!(full.snapshot_cell(0), Cell::Value(Value::Number(1_000_000_000_000)));
    assert_eq!(full.snapshot_cell((CHUNK + 5) as u32), Cell::Value(Value::Number(-999_999_999_999)));
    assert_eq!(full.changes.len(), expected_changes.len());
    for (at, &(hour, ord, ref want)) in expected_changes.iter().enumerate() {
        let (h, k, cell) = full.change(at);
        assert_eq!((h, k, cell), (hour, ord, want.as_cell()));
    }

    let chunk1 = Epoch::decode_parts(&[&raw], 1..2).expect("decode chunk 1 only");
    assert_eq!(chunk1.snapshot_cell(0), Cell::Absent);
    assert_eq!(chunk1.snapshot_cell((CHUNK + 5) as u32), Cell::Value(Value::Number(-999_999_999_999)));
    let expected_c1: Vec<_> = expected_changes.iter().filter(|&&(_, ord, _)| ord as usize >= CHUNK).collect();
    assert_eq!(chunk1.changes.len(), expected_c1.len());
    for (at, &&(hour, ord, ref want)) in expected_c1.iter().enumerate() {
        let (h, k, cell) = chunk1.change(at);
        assert_eq!((h, k, cell), (hour, ord, want.as_cell()));
    }

    let recovered = stored_run(&raw).expect("stored_run on key-major");
    let reencoded = encode_epoch(ColumnKind::Number, 10, 40, keys, &snapshot, &recovered.run);
    let again = Epoch::decode(&reencoded).expect("decode reencoded key-major");
    assert_eq!(again, full);

    let b_keys = 8;
    let b_states = vec![State::Value as u8; b_keys];
    let mut b_vals: Vec<Vec<u8>> = (0..b_keys).map(|_| b"weather:clear".to_vec()).collect();
    let b_snap = encode_snapshot(ColumnKind::Bytes, &vec![0; b_keys], &b_states, &b_vals);
    let mut b_run = ChangeRun::new(1);
    let payloads = [b"weather:snow_heavy_blizzard".as_slice(), b"weather:mud_deep_season".as_slice()];
    for step in 1..=10_i32 {
        let hour = 1 + step;
        for ord in 0..b_keys {
            let next = payloads[(step as usize + ord) % payloads.len()];
            b_run.push(hour, ord as u32, Cell::Value(Value::Bytes(next)), Cell::Value(Value::Bytes(&b_vals[ord])));
            b_vals[ord] = next.to_vec();
        }
    }
    let b_raw = encode_epoch(ColumnKind::Bytes, 1, 11, b_keys, &b_snap, &b_run);
    let b_decoded = Epoch::decode(&b_raw).expect("decode dict bytes epoch");
    let b_col = b_decoded.column_at(11);
    for (ord, want) in b_vals.iter().enumerate() {
        assert_eq!(b_col.get(ord as u32, &b_decoded), Cell::Value(Value::Bytes(want)));
    }
    let b_recovered = stored_run(&b_raw).expect("stored_run on dict bytes");
    let b_reencoded = encode_epoch(ColumnKind::Bytes, 1, 11, b_keys, &b_snap, &b_recovered.run);
    assert_eq!(Epoch::decode(&b_reencoded).expect("redecode dict bytes"), b_decoded);
}

#[test]
fn every_recorded_table_is_a_state_or_a_log_table_and_logs_are_declared_once() {
    let logs: Vec<_> = crate::tables::logs().collect();
    assert_eq!(logs.len(), replay_data::rows::LOGS.len());
    for table in replay_data::rows::TableId::ALL {
        let shape = crate::tables::shape(table);
        assert_eq!(shape == Shape::Log, replay_data::rows::LOGS.contains(&table), "{table:?}");
        assert_eq!(TableId::from(table).recorded(), Some(table));
    }
}

#[test]
fn a_staggered_table_shows_the_refresh_hour_of_its_slot() {
    let daily = Refresh::Daily { slot: 18 };
    assert_eq!(daily.sampled(0, 18), 18);
    assert_eq!(daily.sampled(0, 41), 18);
    assert_eq!(daily.sampled(0, 42), 42);
    assert_eq!(daily.sampled(0, 17), -6);
    assert_eq!(Refresh::Sliced.sampled(5, 30), 29);
    assert_eq!(Refresh::Hourly.sampled(5, 30), 30);
}

#[test]
fn a_value_packed_at_any_width_reads_back_one_at_a_time_and_all_together() {
    let mut random = 0x9e37_79b9_7f4a_7c15u64;
    for width in 0..=64u32 {
        let mask = if width == 0 { 0 } else { u64::MAX >> (64 - width) };
        let values: Vec<u64> = (0..37)
            .map(|_| {
                random ^= random << 13;
                random ^= random >> 7;
                random ^= random << 17;
                random & mask
            })
            .collect();
        let mut stream = vec![width as u8];
        let (mut acc, mut held) = (0u128, 0u32);
        for &value in &values {
            acc |= u128::from(value) << held;
            held += width;
            while held >= 8 {
                stream.push(acc as u8);
                acc >>= 8;
                held -= 8;
            }
        }
        if held > 0 {
            stream.push(acc as u8);
        }
        let mut all = Vec::new();
        crate::bits::Bytes::new(&stream).unpack(values.len(), &mut all).expect("a packed run reads");
        assert_eq!(all, values, "width {width}: unpacked together");
        let one_by_one: Vec<u64> = (0..values.len()).map(|at| crate::bits::packed(&stream[1..], width, at)).collect();
        assert_eq!(one_by_one, values, "width {width}: read one at a time");
    }
}

#[test]
fn a_column_keeps_no_room_for_the_cells_of_an_hour_it_has_written() {
    const KEYS: usize = 100_000;
    let mut writer = FileWriter::create(Vec::new()).expect("a new recording");
    let index = writer.begin_run(RUN, start(0)).expect("the run begins").declare(TableSpec::state(STATE, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly)]));
    for hour in 0..48 {
        let table = writer.run(RUN).expect("the run is open").state(index).expect("a state table");
        let changed = if hour == 0 { KEYS } else { 10 };
        for at in 0..changed {
            let ordinal = table.born(key_of(at));
            table.set(ordinal, 0, Cell::number(hour * 1_000 + at as i64));
        }
        writer.end_hour(RUN, hour as Hour).expect("the hour ends");
        let room = writer.pending_room();
        assert!(room < 64, "after hour {hour}, which wrote {changed} cells, the columns keep room for {room} cells they no longer hold");
    }
}

#[test]
fn a_64_bit_optional_is_written_as_a_number_and_its_none_as_missing() {
    assert_eq!(ColumnKind::of(replay_data::rows::Kind::OptionalI64), ColumnKind::Number);
    assert_eq!(ColumnKind::of(replay_data::rows::Kind::OptionalU64), ColumnKind::Number);
    let mut writer = FileWriter::create(Vec::new()).expect("a new recording");
    let index = writer.begin_run(RUN, start(0)).expect("the run begins").declare(TableSpec::state(STATE, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly)]));
    let written: [&[u8]; 4] = [&7i64.to_le_bytes(), &[], &i64::MIN.to_le_bytes(), &(-2i64).to_le_bytes()];
    for (hour, bytes) in written.iter().enumerate() {
        let table = writer.run(RUN).expect("the run is open").state(index).expect("a state table");
        let ordinal = table.born(key_of(0));
        table.set(ordinal, 0, Cell::Value(crate::cell::Value::Bytes(bytes)));
        writer.end_hour(RUN, hour as Hour).expect("the hour ends");
    }
    writer.finish_run(RUN).expect("the run finishes");
    let file = RecordingFile::open(Arc::new(writer.into_sink())).expect("the file opens");
    let dir = file.run_dir(RUN).expect("the run's directory");
    let column = dir.tables[index as usize].spec.column(Field::Value(0)).expect("the field");
    let want = [OwnedCell::Number(7), OwnedCell::Missing(crate::cell::NONE), OwnedCell::Number(i64::MIN), OwnedCell::Number(-2)];
    for (hour, want) in want.iter().enumerate() {
        let cells = column_at(&file, &dir, index as usize, column, hour as Hour).expect("the column reads").expect("an epoch holds the hour");
        assert_eq!(&cells[0], want, "hour {hour}");
    }
}

#[test]
fn a_spatial_order_is_a_permutation_that_keeps_each_quadrant_together() {
    let centres: Vec<(f32, f32)> = (0..64).map(|at| ((at % 8) as f32, (at / 8) as f32)).collect();
    let order = crate::spatial::spatial_order(&centres);
    let mut sorted = order.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, (0..64).collect::<Vec<u32>>());
    assert_eq!(order, crate::spatial::spatial_order(&centres), "the order is fixed by the centres alone");
    for quadrant in 0..4 {
        let mut ordinals: Vec<u32> = centres
            .iter()
            .zip(&order)
            .filter(|((x, y), _)| (*x >= 4.0) as usize + 2 * ((*y >= 4.0) as usize) == quadrant)
            .map(|(_, &ordinal)| ordinal)
            .collect();
        ordinals.sort_unstable();
        assert_eq!(ordinals.len(), 16);
        assert_eq!(ordinals[15] - ordinals[0], 15, "quadrant {quadrant} is one contiguous run of ordinals");
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Row {
    number: OwnedCell,
    bytes: OwnedCell,
    read: bool,
}

#[derive(Clone, Debug)]
enum Step {
    Same,
    Gone,
    Fresh(Row),
}

fn number_cell() -> impl Strategy<Value = OwnedCell> {
    prop_oneof![
        6 => (-5i64..5).prop_map(OwnedCell::Number),
        2 => any::<i64>().prop_map(OwnedCell::Number),
        1 => Just(OwnedCell::Number(OPTIONAL_NONE)),
        1 => (0u32..3).prop_map(|reason| OwnedCell::Missing(StringId(reason))),
        1 => Just(OwnedCell::Unrecorded),
    ]
}

fn bytes_cell() -> impl Strategy<Value = OwnedCell> {
    prop_oneof![
        6 => proptest::collection::vec(0u8..4, 0..6).prop_map(OwnedCell::Bytes),
        1 => (0u32..3).prop_map(|reason| OwnedCell::Missing(StringId(reason))),
        1 => Just(OwnedCell::Unrecorded),
    ]
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        8 => Just(Step::Same),
        1 => Just(Step::Gone),
        4 => (number_cell(), bytes_cell(), any::<bool>()).prop_map(|(number, bytes, read)| Step::Fresh(Row { number, bytes, read })),
    ]
}

fn standing() -> impl Strategy<Value = Standing> {
    prop_oneof![
        6 => Just(Standing::Complete),
        1 => (0u32..3).prop_map(|missing| Standing::Truncated { missing }),
        1 => Just(Standing::Unavailable(StringId(1))),
        1 => Just(Standing::NotRecorded(StringId(2))),
        1 => Just(Standing::Withheld(StringId(3))),
    ]
}

fn codec() -> impl Strategy<Value = Codec> {
    prop_oneof![Just(Codec::Packed), Just(Codec::Lz4), Just(Codec::Zstd)]
}

fn rule() -> impl Strategy<Value = CloseRule> {
    (1u32..6, 1i32..8, 2i32..40).prop_map(|(r, floor, ceiling)| CloseRule { r, floor, ceiling })
}

const STATE: TableId = TableId::Recorded(7);
const STAGGERED: TableId = TableId::Recorded(8);
const STAGGERED_KEYS: usize = 3;

struct History {
    first: Hour,
    rows: Vec<Vec<Option<Row>>>,
    births: Vec<Vec<Option<Birth>>>,
    standings: Vec<Standing>,
    slot: u32,
    staggered: Vec<Vec<OwnedCell>>,
}

fn expected(first: Hour, steps: &[Vec<Step>], standings: Vec<Standing>, slot: u32, refreshes: &[Vec<Option<i64>>]) -> History {
    let keys = steps.iter().map(Vec::len).max().unwrap_or(0);
    let mut now: Vec<Option<Row>> = vec![None; keys];
    let mut born: Vec<Option<Birth>> = vec![None; keys];
    let mut rows = Vec::with_capacity(steps.len());
    let mut births = Vec::with_capacity(steps.len());
    for (index, hour) in steps.iter().enumerate() {
        for (at, step) in hour.iter().enumerate() {
            match step {
                Step::Same => {}
                Step::Gone => {
                    now[at] = None;
                    born[at] = None;
                }
                Step::Fresh(row) => {
                    if now[at].is_none() {
                        born[at] = Some(if index == 0 { Birth::BeforeStretch } else { Birth::At(first + index as Hour) });
                    }
                    now[at] = Some(row.clone());
                }
            }
        }
        rows.push(now.clone());
        births.push(born.clone());
    }
    let mut values = vec![OwnedCell::Unrecorded; STAGGERED_KEYS];
    let mut staggered = Vec::with_capacity(steps.len());
    for (at, refresh) in refreshes.iter().enumerate().take(steps.len()) {
        let hour = first + at as Hour;
        if (hour - slot as Hour).rem_euclid(24) == 0 {
            for (key, value) in refresh.iter().enumerate() {
                if let Some(value) = value {
                    values[key] = OwnedCell::Number(*value);
                }
            }
        }
        staggered.push(values.clone());
    }
    History { first, rows, births, standings, slot, staggered }
}

fn write_history(history: &History, codec: Codec, rule: CloseRule, commits: &[bool], refreshes: &[Vec<Option<i64>>]) -> (Vec<u8>, Vec<(Hour, Vec<u8>)>) {
    let mut writer = FileWriter::create(Vec::new()).expect("a new recording").with_codec(codec).with_rules(rules(rule));
    writer.fact("map layout", 9, b"opaque").expect("the facts are written");
    let run = writer.begin_run(RUN, RunStart { candidates: candidates(), loaded: Some(history.first - 3), ..start(history.first) }).expect("the run begins");
    let state = run.declare(
        TableSpec::state(STATE, Refresh::Hourly, true, &[(ColumnKind::Number, Class::Hourly), (ColumnKind::Bytes, Class::Rare)]).owned_by(0),
    );
    let staggered =
        run.declare(TableSpec::state(STAGGERED, Refresh::Daily { slot: history.slot }, false, &[(ColumnKind::Number, Class::Daily)]).captured(Capture::Map));
    let mut prefixes = Vec::new();
    for (at, rows) in history.rows.iter().enumerate() {
        let hour = history.first + at as Hour;
        let run = writer.run(RUN).expect("the run is open");
        let table = run.state(state).expect("a state table");
        table.standing(history.standings[at]);
        for (key, row) in rows.iter().enumerate() {
            match row {
                None => {
                    if let Some(ordinal) = table.ordinal(key_of(key)).filter(|&ordinal| table.is_alive(ordinal)) {
                        table.died(ordinal);
                    }
                }
                Some(row) => {
                    let ordinal = table.born(key_of(key));
                    table.set(ordinal, 0, row.number.as_cell());
                    table.set(ordinal, 1, row.bytes.as_cell());
                    table.read(ordinal, row.read);
                }
            }
        }
        let table = run.state(staggered).expect("a state table");
        table.standing(Standing::Complete);
        for key in 0..STAGGERED_KEYS {
            let ordinal = table.born(key_of(key));
            if (hour - history.slot as Hour).rem_euclid(24) == 0
                && let Some(Some(value)) = refreshes[at].get(key)
            {
                table.set(ordinal, 0, Cell::number(*value));
            }
        }
        writer.end_hour(RUN, hour).expect("the hour ends");
        if commits[at] {
            writer.commit().expect("the revision commits");
            prefixes.push((hour, writer.sink().clone()));
        }
    }
    writer.finish_run(RUN).expect("the run finishes");
    (writer.into_sink(), prefixes)
}

fn check_history(bytes: Vec<u8>, history: &History, committed: Option<Hour>) -> Result<(), TestCaseError> {
    let file = open(bytes);
    let dir = file.run_dir(RUN).expect("the run directory reads");
    let last = history.first + history.rows.len() as Hour - 1;
    prop_assert_eq!(dir.through, committed.unwrap_or(last), "a run's frontier is its last committed hour");
    prop_assert_eq!(dir.finished, committed.is_none());
    let table = table_at(&dir, STATE);
    let keys = file.keys(&dir.tables[table]).expect("the keys read");
    let number = column_of(&dir, table, Field::Value(0));
    prop_assert_eq!(&dir.start.candidates, &candidates());
    prop_assert_eq!(dir.start.loaded, Some(history.first - 3), "a run keeps the hour it was loaded at");
    prop_assert_eq!(dir.tables[table].spec.owner, Some(0));
    prop_assert_eq!(dir.tables[table_at(&dir, STAGGERED)].spec.capture, Capture::Map);
    prop_assert_eq!(file.fact("map layout").expect("the facts read"), Some((9, b"opaque".to_vec())));
    let bytes = column_of(&dir, table, Field::Value(1));
    let read = dir.tables[table].spec.column(Field::Read);
    let any_truncated = history.standings.iter().take(history.rows.len()).any(|s| matches!(s, Standing::Truncated { .. }));
    if committed.is_some() || any_truncated {
        prop_assert!(read.is_some(), "Read column must be present on open or truncated runs");
    }
    for column in 0..dir.tables[table].columns.len() {
        for entry in epochs_of(&file, &dir, table, column) {
            let middle = entry.first + (entry.last - entry.first) / 2;
            windows_agree_with_the_whole_epoch(&file, &entry, &[entry.first, middle, entry.last]);
        }
    }
    let staggered = table_at(&dir, STAGGERED);
    let staggered_keys = file.keys(&dir.tables[staggered]).expect("the keys read");
    for (at, rows) in history.rows.iter().enumerate() {
        let hour = history.first + at as Hour;
        if hour > dir.through {
            break;
        }
        prop_assert_eq!(dir.tables[table].standings.at(hour), Some(history.standings[at]));
        let column = |column: usize| column_at(&file, &dir, table, column, hour).expect("the column reads").expect("the hour is recorded");
        let (alive, numbers, values) = (column(0), column(number), column(bytes));
        let reads = read.map(&column);
        for (key, row) in rows.iter().enumerate() {
            let ordinal = keys.ordinal(key_of(key)).map(|ordinal| ordinal as usize);
            let cell = |held: &Vec<OwnedCell>| ordinal.and_then(|ordinal| held.get(ordinal).cloned()).unwrap_or(OwnedCell::Absent);
            match row {
                None => {
                    prop_assert_eq!(cell(&alive), OwnedCell::Absent, "key {} at hour {}", key, hour);
                    prop_assert_eq!(cell(&numbers), OwnedCell::Absent);
                    prop_assert_eq!(cell(&values), OwnedCell::Absent);
                    if let Some(reads) = &reads {
                        prop_assert_eq!(cell(reads), OwnedCell::Absent);
                    }
                }
                Some(row) => {
                    let birth = history.births[at][key].expect("a live key has a birth");
                    prop_assert_eq!(cell(&alive), OwnedCell::Number(birth.alive_value(history.first)), "key {} at hour {}", key, hour);
                    prop_assert_eq!(Birth::of(cell(&alive).as_cell(), history.first), Some(birth));
                    prop_assert_eq!(cell(&numbers), row.number.clone());
                    prop_assert_eq!(cell(&values), row.bytes.clone());
                    if let Some(reads) = &reads {
                        prop_assert_eq!(cell(reads), OwnedCell::Number(i64::from(row.read)));
                    }
                }
            }
        }
        let held = column_at(&file, &dir, staggered, column_of(&dir, staggered, Field::Value(0)), hour).expect("the column reads").expect("the hour is recorded");
        for key in 0..STAGGERED_KEYS {
            let ordinal = staggered_keys.ordinal(key_of(key)).expect("every staggered key is born at the first hour") as usize;
            prop_assert_eq!(&held[ordinal], &history.staggered[at][key]);
        }
        let sampled = dir.tables[staggered].spec.refresh.sampled(0, hour);
        prop_assert!(sampled <= hour && hour - sampled < 24 && (sampled - history.slot as Hour).rem_euclid(24) == 0);
    }
    Ok(())
}

fn epochs_close_by_the_rule(changes: &[[bool; 2]], rule: CloseRule, commits: &[bool]) -> Result<(), TestCaseError> {
    const KEYS: u64 = 128;
    let mut writer = FileWriter::create(Vec::new()).expect("a new recording").with_rules(rules(rule));
    let columns = [(ColumnKind::Number, Class::Hourly), (ColumnKind::Number, Class::Hourly)];
    let index = writer.begin_run(RUN, start(0)).expect("the run begins").declare(TableSpec::state(STATE, Refresh::Hourly, false, &columns));
    for (hour, changed) in changes.iter().enumerate() {
        let table = writer.run(RUN).expect("the run is open").state(index).expect("a state table");
        for key in 0..KEYS as usize {
            let ordinal = table.born(key_of(key));
            for (column, &changed) in changed.iter().enumerate() {
                if changed || hour == 0 {
                    table.set(ordinal, column as u16, Cell::number(hour as i64));
                }
            }
        }
        writer.end_hour(RUN, hour as Hour).expect("the hour ends");
        if commits[hour] {
            writer.commit().expect("the revision commits");
        }
    }
    writer.finish_run(RUN).expect("the run finishes");
    let file = open(writer.into_sink());
    let dir = file.run_dir(RUN).expect("the run directory reads");
    let table = table_at(&dir, STATE);
    for value in 0..columns.len() as u16 {
        let entries = epochs_of(&file, &dir, table, column_of(&dir, table, Field::Value(value)));
        let last = changes.len() as Hour - 1;
        prop_assert_eq!(entries.first().map(|entry| entry.first), Some(0));
        prop_assert_eq!(entries.last().map(|entry| entry.last), Some(last));
        for pair in entries.windows(2) {
            prop_assert_eq!(pair[1].first, pair[0].last, "each epoch opens at the hour the one before it closed");
        }
        let threshold = u64::from(rule.r) * CloseRule::held_for(KEYS * CloseRule::NUMBER_BYTES) / CloseRule::NUMBER_BYTES;
        prop_assert!(entries.iter().all(|entry| entry.closed), "a finished run closes every epoch");
        prop_assert_eq!(entries.iter().map(|entry| entry.parts.iter().map(|part| part.changes).sum::<u32>()).collect::<Vec<_>>(), entries.iter().map(|entry| entry.changes).collect::<Vec<_>>());
        for entry in &entries[..entries.len() - 1] {
            let span = entry.last - entry.first + 1;
            prop_assert!(span >= rule.floor.max(1), "column {} closed before the floor: {:?}", value, entry);
            prop_assert!(u64::from(entry.changes) >= threshold || (span >= rule.ceiling && entry.changes > 0), "column {} closed before the rule: {:?}", value, entry);
            if entry.last - 1 > entry.first {
                let epoch = file.epoch(entry, crate::epoch::ALL_CHUNKS).expect("the epoch decodes");
                let before = epoch.through(entry.last - 1) as u64;
                let earlier = span - 1 >= rule.floor.max(1) && (before >= threshold || (span - 1 >= rule.ceiling && before > 0));
                prop_assert!(!earlier, "column {} could have closed an hour earlier: {:?}", value, entry);
            }
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn any_column_history_written_then_read_at_every_hour_equals_the_history(
        first in -40i32..40,
        steps in proptest::collection::vec(proptest::collection::vec(step(), 1..12), 1..90),
        standings in proptest::collection::vec(standing(), 90),
        slot in 0u32..24,
        refreshes in proptest::collection::vec(proptest::collection::vec(proptest::option::of(-3i64..3), STAGGERED_KEYS), 90),
        codec in codec(),
        rule in rule(),
        commits in proptest::collection::vec(proptest::bool::weighted(0.3), 90),
    ) {
        let standings = standings[..steps.len()].to_vec();
        let history = expected(first, &steps, standings, slot, &refreshes);
        let (bytes, prefixes) = write_history(&history, codec, rule, &commits, &refreshes);
        check_history(bytes, &history, None)?;
        for (hour, prefix) in prefixes {
            check_history(prefix, &history, Some(hour))?;
        }
    }

    #[test]
    fn every_epoch_closes_by_the_close_rule_and_no_earlier(
        changes in proptest::collection::vec(any::<[bool; 2]>(), 1..120),
        rule in rule(),
        commits in proptest::collection::vec(proptest::bool::weighted(0.3), 120),
    ) {
        epochs_close_by_the_rule(&changes, rule, &commits)?;
    }
}

#[test]
fn a_column_reaching_its_close_rule_in_the_hour_another_column_closes_closes_in_that_hour() {
    let busy = [4, 6, 7, 9, 11, 14, 15, 16, 17, 19, 20, 22, 25, 27, 30, 31, 32];
    let changes: Vec<[bool; 2]> = (0..33).map(|hour| [false, busy.contains(&hour)]).collect();
    epochs_close_by_the_rule(&changes, CloseRule { r: 1, floor: 1, ceiling: 32 }, &[false; 33]).unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn a_long_run_reads_back_across_years_from_its_finished_file_and_from_commits_part_way() {
    const HOURS: Hour = 20_000;
    let value = |key: usize, hour: Hour| -> OwnedCell {
        match key {
            0 => OwnedCell::Number(i64::from(hour)),
            1 => OwnedCell::Number(i64::from(hour / 1_000)),
            _ if !(5_000..12_000).contains(&hour) => OwnedCell::Number(42),
            _ => OwnedCell::Absent,
        }
    };
    let mut writer = FileWriter::create(Vec::new()).expect("a new recording");
    let index = writer
        .begin_run(RUN, start(0))
        .expect("the run begins")
        .declare(TableSpec::state(STATE, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly)]));
    let mut prefixes = Vec::new();
    for hour in 0..HOURS {
        let table = writer.run(RUN).expect("the run is open").state(index).expect("a state table");
        for key in 0..3 {
            match value(key, hour) {
                OwnedCell::Absent => {
                    if let Some(ordinal) = table.ordinal(key_of(key)).filter(|&ordinal| table.is_alive(ordinal)) {
                        table.died(ordinal);
                    }
                }
                cell => {
                    let ordinal = table.born(key_of(key));
                    table.set(ordinal, 0, cell.as_cell());
                }
            }
        }
        writer.end_hour(RUN, hour).expect("the hour ends");
        if (hour + 1) % 500 == 0 {
            let revision = writer.commit().expect("the revision commits");
            if hour == 8_999 || hour == 17_999 {
                prefixes.push((hour, revision, writer.sink().clone()));
            }
        }
    }
    writer.finish_run(RUN).expect("the run finishes");
    let check = |bytes: Vec<u8>, through: Option<Hour>| {
        let file = open(bytes);
        let dir = file.run_dir(RUN).expect("the run directory reads");
        if let Some(through) = through {
            assert_eq!(dir.through, through, "a commit's frontier is its last hour");
            assert!(dir.tables[0].columns[0].recent.last().is_some_and(|entry| !entry.closed && entry.last == through), "the alive column's epoch is open at the commit");
        } else {
            assert_eq!(dir.through, HOURS - 1);
            assert!(
                dir.tables[0].columns.iter().all(|column| {
                    column.recent.is_empty() || (column.years.iter().all(Option::is_none) && column.recent.len() <= 2)
                }),
                "a finished run pages columns with 3+ epochs and keeps at most 2 inline"
            );
        }
        let keys = file.keys(&dir.tables[0]).expect("the keys read");
        for entry in epochs_of(&file, &dir, 0, 1) {
            let mut cursor = crate::epoch::EpochCursor::default();
            let mut sink = crate::epoch::EpochBuild::default();
            file.reopen_streaming(&entry, &mut cursor, &mut sink).unwrap();
            while !cursor.done() {
                let hour = cursor.next_change().expect("an unfinished column has another hour to visit");
                file.advance_streaming(&entry, &mut cursor, hour, &mut sink).unwrap();
                assert_eq!(cursor.current_cell(0), value(0, hour).as_cell());
            }
        }
        let mut hours: Vec<Hour> = (0..HOURS).step_by(37).collect();
        hours.extend([0, 4_999, 5_000, 8_759, 8_760, 8_761, 11_999, 12_000, 17_519, 17_520, 17_521, HOURS - 1]);
        for hour in hours.into_iter().filter(|&hour| hour <= dir.through) {
            let alive = column_at(&file, &dir, 0, 0, hour).expect("the column reads").expect("the hour is recorded");
            let values = column_at(&file, &dir, 0, 1, hour).expect("the column reads").expect("the hour is recorded");
            for key in 0..3 {
                let ordinal = keys.ordinal(key_of(key)).expect("every key is born at the first hour") as usize;
                let want = value(key, hour);
                assert_eq!(values[ordinal], want, "key {key} at hour {hour}");
                let living = match want {
                    OwnedCell::Absent => OwnedCell::Absent,
                    _ if key == 2 && hour >= 12_000 => OwnedCell::Number(Birth::At(12_000).alive_value(0)),
                    _ => OwnedCell::Number(Birth::BeforeStretch.alive_value(0)),
                };
                assert_eq!(alive[ordinal], living, "key {key} alive at hour {hour}");
            }
        }
    };
    for (hour, revision, bytes) in prefixes {
        let file = open(bytes.clone());
        assert_eq!(file.revision(), revision);
        check(bytes, Some(hour));
    }
    check(writer.into_sink(), None);
}

#[test]
fn a_file_cut_anywhere_opens_at_its_last_whole_revision_with_the_frontier_it_committed() {
    use crate::envelope::{FOOTER_BYTES, FOOTER_MAGIC};

    let hourly = |key: usize, hour: Hour| i64::from(hour / (key as Hour + 1));
    let rare = |hour: Hour| i64::from(hour / 37);
    let mut writer = FileWriter::create(Vec::new()).expect("a new recording").with_codec(Codec::Zstd);
    let index = writer
        .begin_run(RUN, start(0))
        .expect("the run begins")
        .declare(TableSpec::state(STATE, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly), (ColumnKind::Number, Class::Rare)]));
    let mut revisions = Vec::new();
    for hour in 0..200 {
        let table = writer.run(RUN).expect("the run is open").state(index).expect("a state table");
        for key in 0..2 {
            let ordinal = table.born(key_of(key));
            table.set(ordinal, 0, Cell::number(hourly(key, hour)));
            table.set(ordinal, 1, Cell::number(rare(hour)));
        }
        writer.end_hour(RUN, hour).expect("the hour ends");
        if (hour + 1) % 10 == 0 || hour % 7 == 3 {
            revisions.push((writer.commit().expect("the revision commits"), hour));
        }
    }
    let full = writer.into_sink();
    let mut cuts: Vec<usize> = (0..HEADER_BYTES).chain((HEADER_BYTES..full.len()).step_by(97)).collect();
    cuts.extend(full.len() - FOOTER_BYTES..full.len());
    for (revision, _) in &revisions {
        let length = revision.length as usize;
        cuts.extend([length - 1, length, (length + 1).min(full.len())]);
    }
    for cut in cuts {
        let expected = revisions.iter().rev().find(|(revision, _)| revision.length as usize <= cut).copied();
        match RecordingFile::open(Arc::new(full[..cut].to_vec())) {
            Ok(file) => {
                let (revision, frontier) = expected.unwrap_or_else(|| panic!("a file cut at {cut} opens before its first commit"));
                assert_eq!(file.revision(), revision, "cut at {cut}");
                assert_eq!(file.damaged_roots(), 0, "cut at {cut}");
                let dir = file.run_dir(RUN).expect("the run directory reads");
                assert_eq!(dir.through, frontier, "cut at {cut}");
                let keys = file.keys(&dir.tables[0]).expect("the keys read");
                for hour in [frontier, (frontier - 5).max(0)] {
                    let values = column_at(&file, &dir, 0, 1, hour).expect("the column reads").expect("the hour is committed");
                    let marks = column_at(&file, &dir, 0, 2, hour).expect("the column reads").expect("the hour is committed");
                    for key in 0..2 {
                        let ordinal = keys.ordinal(key_of(key)).expect("both keys are born at the first hour") as usize;
                        assert_eq!(values[ordinal], OwnedCell::Number(hourly(key, hour)), "cut at {cut}, key {key}, hour {hour}");
                        assert_eq!(marks[ordinal], OwnedCell::Number(rare(hour)), "cut at {cut}, key {key}, hour {hour}");
                    }
                }
                assert_eq!(column_at(&file, &dir, 0, 1, frontier + 1).expect("the column reads"), None, "nothing past the frontier");
            }
            Err(Refused::NoRevision) => assert_eq!(expected, None, "cut at {cut}"),
            Err(other) => panic!("a file cut at {cut} is refused: {other}"),
        }
    }
    for from_end in [FOOTER_BYTES + 2, FOOTER_BYTES, FOOTER_BYTES - 7, FOOTER_BYTES - 8, FOOTER_BYTES - 15, FOOTER_BYTES - 16, FOOTER_MAGIC.len(), 1] {
        let first = revisions[0].0.length as usize;
        let mut damaged = full[..first].to_vec();
        damaged[first - from_end] ^= 1;
        assert!(matches!(RecordingFile::open(Arc::new(damaged)), Err(Refused::Damaged { .. })), "completed first revision damaged {from_end} bytes from the end");
        let mut damaged = full.clone();
        damaged[full.len() - from_end] ^= 1;
        damaged.resize(full.len() + (1 << 16) - 1, 0);
        let file = open(damaged);
        assert_eq!(file.revision(), revisions[revisions.len() - 2].0, "a damaged last revision falls back to the revision before it");
        assert_eq!(file.damaged_roots(), 1, "corruption {from_end} bytes from the end");
    }
    let mut interrupted = full;
    let start = interrupted.len();
    interrupted.extend_from_slice(b"\x01payload with footer magic");
    interrupted.extend_from_slice(&crate::envelope::footer(start as u64, u64::MAX, &[0; 16]));
    let file = open(interrupted);
    assert_eq!(file.revision(), revisions.last().unwrap().0);
    assert_eq!(file.damaged_roots(), 0);
}

#[derive(Clone, Debug, PartialEq)]
enum Shaped {
    Number(i64, u8),
    Word(u8),
}

impl Numeric for Shaped {
    type Rest = u8;

    fn split(&self) -> Option<(i64, u8)> {
        match self {
            Shaped::Number(number, mark) => Some((*number, *mark)),
            Shaped::Word(_) => None,
        }
    }

    fn join(number: i64, rest: &u8) -> Self {
        Shaped::Number(number, *rest)
    }
}

fn shaped() -> impl Strategy<Value = Shaped> {
    prop_oneof![4 => (-50i64..50, 0u8..2).prop_map(|(number, mark)| Shaped::Number(number, mark)), 1 => (0u8..3).prop_map(Shaped::Word)]
}

fn shaped_bytes(cell: &Shaped) -> Vec<u8> {
    match cell {
        Shaped::Number(number, mark) => {
            let mut bytes = vec![0, *mark];
            bytes.extend_from_slice(&number.to_le_bytes());
            bytes
        }
        Shaped::Word(word) => vec![1, *word],
    }
}

fn shaped_from(bytes: &[u8]) -> Shaped {
    match bytes {
        [0, mark, number @ ..] => Shaped::Number(i64::from_le_bytes(number.try_into().expect("eight bytes")), *mark),
        [1, word] => Shaped::Word(*word),
        _ => panic!("not a shaped cell: {bytes:?}"),
    }
}

fn light_standing(light: u8) -> Standing {
    if light == 0 { Standing::Complete } else { Standing::Truncated { missing: u32::from(light) } }
}

fn standing_light(standing: Option<Standing>) -> u8 {
    match standing {
        Some(Standing::Truncated { missing }) => missing as u8,
        _ => 0,
    }
}

const CELLS: usize = 2;

fn form_writer(kind: FormKind, carry: Carry) -> (FileWriter<Vec<u8>>, FormId) {
    let mut writer = FileWriter::create(Vec::new()).expect("a new recording").with_rules(rules(CloseRule { r: 2, floor: 1, ceiling: 7 }));
    let form = writer.form(FormDecl::derived(format!("test.{kind:?}"), kind, carry, Seed::Run, false, 1));
    (writer, form)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn a_points_or_totals_form_read_back_equals_fold_shapes_at_every_hour(
        first in -30i32..30,
        hours in proptest::collection::vec((0u8..3, proptest::collection::btree_map(0u8..8, proptest::collection::vec(shaped(), CELLS), 0..6)), 1..60),
        slice in 1i32..20,
        totals in any::<bool>(),
    ) {
        let mode = if totals { Mode::Totals { slice } } else { Mode::Points };
        let written: Vec<(Hour, Table<u8, Shaped, u8>)> =
            (first..).zip(hours).map(|(hour, (attrs, rows))| (hour, Table { attrs, rows: rows.into_iter().collect() })).collect();
        let reference = TableForm::write(mode, written.clone());

        let (mut writer, form) = form_writer(if totals { FormKind::Totals } else { FormKind::Points }, Carry::Local);
        let spec = if totals {
            forms::totals_spec(TableId::Form(form), &[Class::Hourly; CELLS])
        } else {
            TableSpec::state(TableId::Form(form), Refresh::Hourly, false, &[(ColumnKind::Bytes, Class::Rare); CELLS])
        };
        let index = writer.begin_run(RUN, start(first)).expect("the run begins").declare(spec);
        for (hour, table) in &written {
            let state = writer.run(RUN).expect("the run is open").state(index).expect("a state table");
            state.standing(light_standing(table.attrs));
            let present: Vec<Key> = table.rows.iter().map(|(key, _)| Key::from(*key)).collect();
            for (key, cells) in &table.rows {
                let ordinal = state.born(Key::from(*key));
                for (at, cell) in cells.iter().enumerate() {
                    let at = at as u16;
                    match (totals, cell) {
                        (false, cell) => state.set(ordinal, at, Cell::bytes(&shaped_bytes(cell))),
                        (true, Shaped::Number(number, mark)) => {
                            state.set(ordinal, total_number(at), Cell::number(*number));
                            state.set(ordinal, total_status(at), Cell::bytes(&[0, *mark]));
                        }
                        (true, Shaped::Word(word)) => state.set(ordinal, total_status(at), Cell::bytes(&[1, *word])),
                    }
                }
            }
            for ordinal in 0..state.keys() as u32 {
                if state.is_alive(ordinal) && !present.contains(&state.key(ordinal).expect("an assigned ordinal")) {
                    state.died(ordinal);
                }
            }
            writer.end_hour(RUN, *hour).expect("the hour ends");
            if hour.rem_euclid(5) == 0 {
                writer.commit().expect("the revision commits");
            }
        }
        writer.finish_run(RUN).expect("the run finishes");
        let file = open(writer.into_sink());
        let dir = file.run_dir(RUN).expect("the run directory reads");
        let keys = file.keys(&dir.tables[0]).expect("the keys read");
        for (hour, _) in &written {
            let read = |field: u16| column_at(&file, &dir, 0, column_of(&dir, 0, Field::Value(field)), *hour).expect("the column reads").expect("the hour is recorded");
            let alive = column_at(&file, &dir, 0, 0, *hour).expect("the column reads").expect("the hour is recorded");
            let fields: Vec<Vec<OwnedCell>> = (0..dir.tables[0].spec.fields() as u16).map(read).collect();
            let mut rows = Vec::new();
            for (ordinal, living) in alive.iter().enumerate() {
                if !matches!(living, OwnedCell::Number(_)) {
                    continue;
                }
                let key = keys.key(ordinal as u32).expect("an assigned ordinal") as u8;
                let cells = (0..CELLS)
                    .map(|at| {
                        let at = at as u16;
                        if !totals {
                            let OwnedCell::Bytes(bytes) = &fields[at as usize][ordinal] else { panic!("a points cell is bytes") };
                            return shaped_from(bytes);
                        }
                        match (&fields[total_status(at) as usize][ordinal], &fields[total_number(at) as usize][ordinal]) {
                            (OwnedCell::Bytes(status), OwnedCell::Number(number)) if status[0] == 0 => Shaped::Number(*number, status[1]),
                            (OwnedCell::Bytes(status), _) if status[0] == 1 => Shaped::Word(status[1]),
                            other => panic!("a totals cell without its number: {other:?}"),
                        }
                    })
                    .collect();
                rows.push((key, cells));
            }
            rows.sort_by_key(|(key, _)| *key);
            let attrs = standing_light(dir.tables[0].standings.at(*hour));
            prop_assert_eq!(Some(Table { attrs, rows }), reference.at(*hour), "hour {}", hour);
        }
    }

    #[test]
    fn a_spans_form_read_back_equals_fold_shapes_at_every_hour(
        first in -30i32..30,
        hours in proptest::collection::vec((0u8..2, proptest::collection::btree_map(0u8..6, (0u8..3, any::<bool>()), 0..5)), 1..60),
    ) {
        let written: Vec<(Hour, Open<u8, u8, u8>)> = (first..)
            .zip(hours)
            .map(|(hour, (light, open))| (hour, Open { light, open: open.into_iter().map(|(key, (value, began))| (key, value, began)).collect() }))
            .collect();
        let reference = SpanForm::write(written.clone());

        let (mut writer, form) = form_writer(FormKind::Spans, Carry::Concatenate);
        let index = writer.begin_run(RUN, start(first)).expect("the run begins").declare(forms::spans_spec(TableId::Form(form), &[(ColumnKind::Number, Class::Rare)]));
        for (hour, state) in &written {
            let table = writer.run(RUN).expect("the run is open").state(index).expect("a state table");
            table.standing(light_standing(state.light));
            let values: Vec<[Cell<'static>; 1]> = state.open.iter().map(|(_, value, _)| [Cell::number(i64::from(*value))]).collect();
            table.spans(*hour, state.open.iter().zip(&values).map(|((key, _, began), value)| (Key::from(*key), &value[..], *began)));
            writer.end_hour(RUN, *hour).expect("the hour ends");
        }
        writer.finish_run(RUN).expect("the run finishes");
        let file = open(writer.into_sink());
        let dir = file.run_dir(RUN).expect("the run directory reads");
        for (hour, _) in &written {
            let spans = spans_at(&file, &dir, 0, *hour).expect("the spans read").expect("the hour is recorded");
            let mut open: Vec<(u8, u8, bool)> = spans
                .iter()
                .map(|span| {
                    let OwnedCell::Number(value) = span.values[0] else { panic!("a span value is a number") };
                    (span.key as u8, value as u8, span.began && span.from == *hour)
                })
                .collect();
            open.sort_by_key(|&(key, ..)| key);
            for span in &spans {
                let held = reference.holding(&(span.key as u8), *hour).expect("the reference holds the span");
                prop_assert_eq!(held.from, span.from, "the span of key {} at hour {}", span.key, hour);
            }
            let light = standing_light(dir.tables[0].standings.at(*hour));
            prop_assert_eq!(Some(Open { light, open }), reference.at(*hour), "hour {}", hour);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Occ(Vec<i64>);

impl Amend<(u16, i64)> for Occ {
    fn amend(&mut self, _hour: Hour, change: &(u16, i64)) {
        self.0[change.0 as usize] = change.1;
    }
}

#[derive(Clone, Debug)]
enum LogStep {
    Born(u64, [i64; CELLS]),
    Amend(usize, u16, i64),
}

fn log_step() -> impl Strategy<Value = LogStep> {
    prop_oneof![
        (0u64..6, any::<[i64; CELLS]>()).prop_map(|(id, cells)| LogStep::Born(id, cells)),
        (any::<usize>(), 0u16..CELLS as u16, -9i64..9).prop_map(|(row, field, value)| LogStep::Amend(row, field, value)),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn a_log_form_read_back_equals_fold_shapes_at_every_hour(
        first in -30i32..30,
        hours in proptest::collection::vec((any::<bool>(), proptest::collection::vec(log_step(), 0..5)), 1..60),
    ) {
        let mut reference: LogForm<Occ, (u16, i64), bool> = LogForm::new();
        let (mut writer, form) = form_writer(FormKind::Log, Carry::Concatenate);
        let index = writer.begin_run(RUN, start(first)).expect("the run begins").declare(TableSpec::log(TableId::Form(form), &[ColumnKind::Number; CELLS]));
        let mut born: Vec<(Hour, u64, u64)> = Vec::new();
        for (hour, (light, steps)) in (first..).zip(&hours) {
            let log = writer.run(RUN).expect("the run is open").log(index).expect("a log table");
            log.standing(if *light { Standing::Complete } else { Standing::NotRecorded(StringId(0)) });
            let mut entries = Vec::new();
            let mut ids = BTreeMap::new();
            for step in steps {
                match step {
                    LogStep::Born(id, cells) => {
                        if ids.insert(*id, ()).is_some() {
                            continue;
                        }
                        let numbers: Vec<Cell<'static>> = cells.iter().map(|&value| Cell::number(value)).collect();
                        let row = log.born(Key::from(*id), &numbers);
                        born.push((hour, *id, row));
                        entries.push(Entry::Born { id: *id, birth: Occ(cells.to_vec()) });
                    }
                    LogStep::Amend(pick, field, value) => {
                        if born.is_empty() {
                            continue;
                        }
                        let (at, id, row) = born[pick % born.len()];
                        log.amend(row, *field, Cell::number(*value));
                        entries.push(Entry::Amend { born: at, id, change: (*field, *value) });
                    }
                }
            }
            reference.push(hour, *light, entries);
            writer.end_hour(RUN, hour).expect("the hour ends");
            if hour.rem_euclid(7) == 0 {
                writer.commit().expect("the revision commits");
            }
        }
        prop_assert!(reference.breach().is_none());
        writer.finish_run(RUN).expect("the run finishes");
        let file = open(writer.into_sink());
        let dir = file.run_dir(RUN).expect("the run directory reads");
        for hour in (first..).take(hours.len()) {
            let rows = log_at(&file, &dir, 0, hour).expect("the log reads");
            let got: Vec<(Hour, u64, Vec<i64>)> = rows
                .iter()
                .map(|row| {
                    let cells = row.cells.iter().map(|cell| match cell {
                        OwnedCell::Number(value) => *value,
                        other => panic!("a log cell is a number: {other:?}"),
                    });
                    (row.born, row.key as u64, cells.collect())
                })
                .collect();
            let want = reference.at(hour).expect("the reference holds the hour");
            let want_rows: Vec<(Hour, u64, Vec<i64>)> = want.occurrences.into_iter().map(|occurrence| (occurrence.born, occurrence.id, occurrence.state.0)).collect();
            prop_assert_eq!(got, want_rows, "hour {}", hour);
            prop_assert_eq!(dir.tables[0].standings.at(hour) == Some(Standing::Complete), want.light);
        }
    }
}

#[test]
fn a_log_finalized_after_the_last_hour_includes_the_last_amendment() {
    let (mut writer, form) = form_writer(FormKind::Log, Carry::Concatenate);
    let run = writer.begin_run(RUN, start(12)).expect("the run begins");
    let index = run.declare(TableSpec::log(TableId::Form(form), &[ColumnKind::Number]));
    let row = run.log(index).expect("a log").born(1, &[Cell::number(2)]);
    let carry = run.declare(TableSpec::state(TableId::Carry(form), Refresh::Hourly, false, &[(ColumnKind::Number, Class::Rare)]));
    let state = run.state(carry).expect("the carry table");
    let ordinal = state.born(1);
    state.set(ordinal, 0, Cell::number(2));
    writer.end_hour(RUN, 12).expect("the hour ends");
    writer.commit().expect("the last hour commits");
    let run = writer.run(RUN).expect("the run is open");
    run.log(index).expect("a log").amend(row, 0, Cell::number(3));
    run.state(carry).expect("the carry table").set(ordinal, 0, Cell::number(3));
    writer.finish_run(RUN).expect("the run finishes");
    let file = open(writer.into_sink());
    let dir = file.run_dir(RUN).expect("the run directory reads");
    let rows = log_at(&file, &dir, 0, 12).expect("the final log reads");
    assert_eq!(rows[0].cells[0], OwnedCell::Number(3));
    let column = dir.tables[carry as usize].spec.column(Field::Value(0)).expect("the carry field");
    let cells = column_at(&file, &dir, carry as usize, column, 12).expect("the carry reads").expect("the final hour");
    assert_eq!(cells[0], OwnedCell::Number(3));
}

#[test]
fn the_current_format_round_trips_form_cache_metadata() {
    let mut writer = FileWriter::create(Vec::new()).expect("a file in memory");
    let fact_id = writer.form(FormDecl::fact("recorder.reads".into(), FormKind::Log, Carry::None, Seed::Run, false));
    let derived_id = writer.form(FormDecl::derived("world.countries".into(), FormKind::Points, Carry::Local, Seed::Run, false, 7));
    {
        let run = writer.begin_run(RUN, start(10)).expect("run begins");
        let raw_idx = run.declare(TableSpec::state(STATE, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly)]));
        let form_idx = run.declare(TableSpec::state(TableId::Form(derived_id), Refresh::Hourly, false, &[(ColumnKind::Number, Class::Rare)]));
        let fact_idx = run.declare(TableSpec::log(TableId::Carry(fact_id), &[ColumnKind::Number]));
        let o = run.state(raw_idx).expect("raw").born(1);
        run.state(raw_idx).expect("raw").set(o, 0, Cell::number(42));
        let o = run.state(form_idx).expect("form").born(1);
        run.state(form_idx).expect("form").set(o, 0, Cell::number(99));
        run.log(fact_idx).expect("fact").born(1, &[Cell::number(1)]);
    }
    writer.end_hour(RUN, 10).expect("hour ends");
    writer.finish_run(RUN).expect("run finishes");
    let bytes = writer.into_sink();

    let file = RecordingFile::open(Arc::new(bytes.clone())).expect("the current format opens");
    assert_eq!(file.format(), crate::FORMAT);
    assert_eq!(file.root().forms.len(), 2);
    assert!(!file.root().forms[0].derived);
    assert_eq!(file.root().forms[0].version, 0);
    assert!(file.root().forms[1].derived);
    assert_eq!(file.root().forms[1].version, 7);

    let declared_after = |version: u32| {
        let mut resumed = FileWriter::resume(bytes.clone(), &file, Codec::Packed, CloseRules::START).expect("a later session takes the file up");
        resumed.form(FormDecl::derived("world.countries".into(), FormKind::Points, Carry::Local, Seed::Run, false, version));
        resumed.form(FormDecl::derived("world.countries".into(), FormKind::Points, Carry::Local, Seed::Run, false, version));
        resumed.commit().expect("the later session commits");
        let again = RecordingFile::open(Arc::new(resumed.into_sink())).expect("the file opens again");
        let decl = again.root().forms[1].clone();
        (decl.derived, decl.version)
    };
    assert_eq!(declared_after(7), (true, 7), "a later session of the same version keeps the form's version");
    assert_eq!(declared_after(8), (true, 0), "a later session of another version never stamps the earlier sessions' bytes with its own version: the form reads stale to every version until it is rebuilt");
}

#[test]
fn shard_writer_and_write_rebuilt_run_preserve_facts_fresh_forms_and_shared_lexicon() {
    let mut writer = FileWriter::create(Vec::new()).expect("a file in memory");
    let fresh_form = writer.form(FormDecl::derived("fresh.form".into(), FormKind::Points, Carry::Local, Seed::Run, false, 3));
    let stale_form = writer.form(FormDecl::derived("stale.form".into(), FormKind::Points, Carry::Local, Seed::Run, false, 1));
    let raw_idx;
    let fresh_idx;
    let stale_idx;
    {
        let run = writer.begin_run(RUN, start(0)).expect("run begins");
        raw_idx = run.declare(TableSpec::state(STATE, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly)]));
        fresh_idx = run.declare(TableSpec::state(TableId::Form(fresh_form), Refresh::Hourly, false, &[(ColumnKind::Number, Class::Rare)]));
        stale_idx = run.declare(TableSpec::state(TableId::Form(stale_form), Refresh::Hourly, false, &[(ColumnKind::Number, Class::Rare)]));
        let r = run.lexicon().id("initial reason");
        run.state(raw_idx).expect("raw").standing(Standing::Unavailable(r));
        let o = run.state(raw_idx).expect("raw").born(10);
        run.state(raw_idx).expect("raw").set(o, 0, Cell::number(55));
        let o = run.state(fresh_idx).expect("fresh").born(10);
        run.state(fresh_idx).expect("fresh").set(o, 0, Cell::number(77));
        let o = run.state(stale_idx).expect("stale").born(10);
        run.state(stale_idx).expect("stale").set(o, 0, Cell::number(11));
    }
    writer.end_hour(RUN, 0).expect("hour ends");
    writer.finish_run(RUN).expect("run finishes");
    let src = RecordingFile::open(Arc::new(writer.into_sink())).expect("src opens");
    let src_dir = src.run_dir(RUN).expect("src run dir");
    let src_lex = src.lexicon(&src_dir).expect("src lex");
    let shared_lex = Arc::new(std::sync::Mutex::new(crate::LexiconWriter::resumed(&src_lex)));

    let mut shard = crate::ShardWriter::new(RUN, src_dir.start.clone(), Arc::clone(&shared_lex));
    {
        let (mut reg, run) = shard.run_with_forms();
        let rebuilt_id = reg.form(FormDecl::derived("stale.form".into(), FormKind::Points, Carry::Local, Seed::Run, false, 2));
        let idx = run.declare(TableSpec::state(TableId::Form(rebuilt_id), Refresh::Hourly, false, &[(ColumnKind::Number, Class::Rare)]));
        let new_reason = run.lexicon().id("rebuilt reason");
        let o = run.state(idx).expect("rebuilt").born(10);
        run.state(idx).expect("rebuilt").set(o, 0, Cell::Missing(new_reason));
    }
    shard.end_hour(0).expect("shard hour ends");
    let finished_shard = shard.finish(0).expect("shard finishes");
    let extra_lex = shared_lex.lock().unwrap().take_block();

    let mut out = FileWriter::create(Vec::new()).expect("dst writer");
    out.write_rebuilt_run(&src, &src_dir, |decl| decl.name == "fresh.form", vec![finished_shard], extra_lex).expect("rebuilt run written");
    let dst = RecordingFile::open(Arc::new(out.into_sink())).expect("dst opens");
    let dst_dir = dst.run_dir(RUN).expect("dst dir");
    let dst_lex = dst.lexicon(&dst_dir).expect("dst lex");
    assert_eq!(dst_lex.get(StringId(0)), Some("initial reason"));
    assert_eq!(dst_lex.get(StringId(1)), Some("rebuilt reason"));

    let fresh_decl = dst.root().forms.iter().find(|f| f.name == "fresh.form").expect("fresh present");
    assert_eq!(fresh_decl.version, 3);
    let rebuilt_decl = dst.root().forms.iter().find(|f| f.name == "stale.form").expect("rebuilt present");
    assert_eq!(rebuilt_decl.version, 2);

    let raw_pos = dst_dir.tables.iter().position(|t| t.spec.table == STATE).expect("raw copied");
    assert_eq!(column_at(&dst, &dst_dir, raw_pos, 1, 0).expect("raw reads"), Some(vec![OwnedCell::Number(55)]));
    let fresh_fid = dst.root().forms.iter().position(|f| f.name == "fresh.form").unwrap() as u16;
    let fresh_pos = dst_dir.tables.iter().position(|t| t.spec.table == TableId::Form(FormId(fresh_fid))).expect("fresh copied");
    assert_eq!(column_at(&dst, &dst_dir, fresh_pos, 1, 0).expect("fresh reads"), Some(vec![OwnedCell::Number(77)]));
    let rebuilt_fid = dst.root().forms.iter().position(|f| f.name == "stale.form").unwrap() as u16;
    let rebuilt_pos = dst_dir.tables.iter().position(|t| t.spec.table == TableId::Form(FormId(rebuilt_fid))).expect("rebuilt present");
    assert_eq!(column_at(&dst, &dst_dir, rebuilt_pos, 1, 0).expect("rebuilt reads"), Some(vec![OwnedCell::Missing(StringId(1))]));
}

#[test]
fn columns_and_keys_frozen_by_commits_read_back_identically_settled_before_forms() {
    let rule = CloseRule { ceiling: 6, ..CloseRule::START };
    let mut writer = FileWriter::create(Vec::new()).expect("in-memory file").with_rules(rules(rule));
    let form_id = writer.form(FormDecl::derived("burst.form".into(), FormKind::Points, Carry::Local, Seed::Run, false, 1));
    let (rec_idx, form_idx) = {
        let run = writer.begin_run(RUN, start(0)).expect("begin run");
        let rec = run.declare(TableSpec::state(
            STATE,
            Refresh::Hourly,
            false,
            &[(ColumnKind::Number, Class::Hourly), (ColumnKind::Number, Class::Rare)],
        ));
        let form = run.declare(TableSpec::state(
            TableId::Form(form_id),
            Refresh::Hourly,
            false,
            &[(ColumnKind::Number, Class::Rare)],
        ));
        (rec, form)
    };

    let key_count = 3000usize;
    let keys: Vec<Key> = (0..key_count).map(|i| if i + 1 == key_count { (1u128 << 80) | (i as u128) } else { i as u128 + 1 }).collect();

    for hour in 0..=14 {
        {
            let run = writer.run(RUN).expect("open run");
            let st = run.state(rec_idx).expect("recorded table");
            st.standing(Standing::Complete);
            if hour == 0 {
                for (i, &k) in keys.iter().enumerate() {
                    let o = st.born(k);
                    st.set(o, 0, Cell::number(i as i64));
                    st.set(o, 1, Cell::number(1000 + i as i64));
                }
            } else {
                st.set(0, 0, Cell::number(hour as i64 * 10));
                if hour == 11 {
                    assert_eq!(st.current(1, 1), Some(Cell::number(1001)));
                    st.set(1, 1, Cell::number(9999));
                }
            }
        }
        writer.settle_written_before_forms(RUN, hour).expect("settle before forms");
        {
            let run = writer.run(RUN).expect("open run");
            let ft = run.state(form_idx).expect("form table");
            ft.standing(Standing::Complete);
            if hour == 0 {
                let o = ft.born(42);
                ft.set(o, 0, Cell::number(77));
            } else if hour == 10 {
                let o = ft.ordinal(42).expect("key 42 exists");
                ft.set(o, 0, Cell::number(88));
            }
        }
        writer.end_hour(RUN, hour).expect("end hour");
        if hour % 5 == 0 {
            writer.commit().expect("commit");
        }
    }
    writer.finish_run(RUN).expect("finish run");

    let file = open(writer.into_sink());
    let dir = file.run_dir(RUN).expect("run dir");
    let rt = table_at(&dir, STATE);
    let ft = table_at(&dir, TableId::Form(form_id));
    let read_keys = file.keys(&dir.tables[rt]).expect("keys");
    assert_eq!(read_keys.keys(), keys.as_slice(), "u64->u128->frozen key list must round-trip identically");

    for hour in [0, 5, 6, 10, 11, 14] {
        let col0 = column_at(&file, &dir, rt, 1, hour).expect("col0").expect("present");
        let col1 = column_at(&file, &dir, rt, 2, hour).expect("col1").expect("present");
        let want0 = if hour == 0 { 0 } else { hour as i64 * 10 };
        let want1 = if hour >= 11 { 9999 } else { 1001 };
        assert_eq!(col0[0], OwnedCell::Number(want0), "col0[0] at hour {hour}");
        assert_eq!(col0[key_count - 1], OwnedCell::Number((key_count - 1) as i64), "col0[last] at hour {hour}");
        assert_eq!(col1[1], OwnedCell::Number(want1), "col1[1] at hour {hour}");
        let fcol = column_at(&file, &dir, ft, 1, hour).expect("form col").expect("present");
        assert_eq!(fcol, vec![OwnedCell::Number(if hour >= 10 { 88 } else { 77 })], "form col at hour {hour}");
    }
}

#[test]
fn every_commit_s_lexicon_block_is_kept() {
    let mut writer = FileWriter::create(Vec::new()).expect("create");
    let idx = {
        let run = writer.begin_run(RUN, start(0)).expect("begin");
        run.declare(TableSpec::state(STATE, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly)]))
    };
    for hour in 0..6 {
        let missing = format!("reason-{hour}");
        {
            let run = writer.run(RUN).expect("open run");
            let id = run.lexicon().id(&missing);
            let st = run.state(idx).expect("state");
            st.standing(Standing::Complete);
            let ord = st.born(1);
            st.set(ord, 0, Cell::Missing(id));
        }
        writer.end_hour(RUN, hour).expect("end hour");
        if hour % 2 == 1 {
            writer.commit().expect("commit");
        }
    }
    writer.finish_run(RUN).expect("finish");

    let file = open(writer.into_sink());
    let dir = file.run_dir(RUN).expect("run dir");
    let lex = file.lexicon(&dir).expect("lexicon");
    for hour in 0..6 {
        let col = column_at(&file, &dir, 0, 1, hour).expect("col").expect("present");
        assert_eq!(col.len(), 1);
        match col[0] {
            OwnedCell::Missing(id) => assert_eq!(lex.get(id), Some(format!("reason-{hour}").as_str())),
            ref other => panic!("expected Missing at hour {hour}, got {other:?}"),
        }
    }
}

#[test]
fn sparse_column_matches_dense_snapshots_and_round_trips() {
    let mut writer = FileWriter::create(Vec::new()).expect("create").with_rules(rules(CloseRule { ceiling: 4, ..CloseRule::START }));
    let idx = {
        let run = writer.begin_run(RUN, start(0)).expect("begin");
        run.declare(TableSpec::state(
            STATE,
            Refresh::Hourly,
            false,
            &[(ColumnKind::Number, Class::Hourly), (ColumnKind::Bytes, Class::Hourly)],
        ))
    };
    let total_keys = 5_000usize;
    for hour in 0..10 {
        {
            let run = writer.run(RUN).expect("open run");
            let reason = run.lexicon().id("sparse-missing");
            let st = run.state(idx).expect("state");
            st.standing(Standing::Complete);
            if hour == 0 {
                for k in 0..total_keys {
                    let ord = st.born(k as u128 + 1);
                    st.set(ord, 0, Cell::number(k as i64));
                    st.set(ord, 1, Cell::bytes(b"init"));
                }
            } else if hour == 1 {
                for ord in 0..(total_keys as u32 - 50) {
                    st.died(ord);
                }
            } else {
                let ord = (total_keys as u32) - 10 + (hour as u32 % 10);
                st.set(ord, 0, Cell::number(hour as i64 * 100));
                if hour % 2 == 0 {
                    st.set(ord, 1, Cell::Missing(reason));
                } else {
                    st.set(ord, 1, Cell::bytes(b"alive"));
                }
            }
        }
        writer.end_hour(RUN, hour).expect("end hour");
        if hour % 2 == 1 {
            writer.commit().expect("commit");
        }
    }
    writer.finish_run(RUN).expect("finish");

    let file = open(writer.into_sink());
    let dir = file.run_dir(RUN).expect("run dir");
    let lex = file.lexicon(&dir).expect("lexicon");
    for hour in [0, 1, 2, 5, 8, 9] {
        let nums = column_at(&file, &dir, 0, 1, hour).expect("nums").expect("present");
        let bytes = column_at(&file, &dir, 0, 2, hour).expect("bytes").expect("present");
        assert_eq!(nums.len(), total_keys);
        assert_eq!(bytes.len(), total_keys);
        if hour == 0 {
            assert_eq!(nums[0], OwnedCell::Number(0));
            assert_eq!(nums[total_keys - 1], OwnedCell::Number((total_keys - 1) as i64));
            assert_eq!(bytes[0], OwnedCell::Bytes(b"init".to_vec()));
        } else {
            assert_eq!(nums[0], OwnedCell::Absent);
            assert_eq!(bytes[0], OwnedCell::Absent);
            assert_eq!(nums[total_keys - 50], OwnedCell::Number((total_keys - 50) as i64));
            if hour >= 2 {
                let ord = total_keys - 10 + (hour as usize % 10);
                assert_eq!(nums[ord], OwnedCell::Number(hour as i64 * 100));
                if hour % 2 == 0 {
                    match bytes[ord] {
                        OwnedCell::Missing(id) => assert_eq!(lex.get(id), Some("sparse-missing")),
                        ref other => panic!("expected Missing at hour {hour}, got {other:?}"),
                    }
                } else {
                    assert_eq!(bytes[ord], OwnedCell::Bytes(b"alive".to_vec()));
                }
            }
        }
    }
}

#[test]
fn sparse_fate_records_births_and_deaths_past_16k_keys() {
    let mut writer = FileWriter::create(Vec::new()).expect("create");
    let idx = {
        let run = writer.begin_run(RUN, start(0)).expect("begin");
        run.declare(TableSpec::state(STATE, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly)]))
    };
    let initial = 17_000usize;
    {
        let run = writer.run(RUN).expect("run");
        let st = run.state(idx).expect("state");
        st.standing(Standing::Complete);
        for k in 0..initial {
            let ord = st.born(k as u128 + 1);
            st.set(ord, 0, Cell::number(k as i64));
        }
    }
    writer.end_hour(RUN, 0).expect("end hour 0");
    writer.commit().expect("commit 0");
    {
        let run = writer.run(RUN).expect("run");
        let st = run.state(idx).expect("state");
        for ord in 0..(initial as u32 - 20) {
            st.died(ord);
        }
    }
    writer.end_hour(RUN, 1).expect("end hour 1");
    writer.commit().expect("commit 1");
    {
        let run = writer.run(RUN).expect("run");
        let st = run.state(idx).expect("state");
        for k in initial..(initial + 50) {
            let ord = st.born(k as u128 + 1);
            st.set(ord, 0, Cell::number(k as i64));
        }
        st.died(initial as u32 - 1);
    }
    writer.end_hour(RUN, 2).expect("end hour 2");
    writer.finish_run(RUN).expect("finish");

    let file = open(writer.into_sink());
    let dir = file.run_dir(RUN).expect("run dir");
    let alive = column_at(&file, &dir, 0, 0, 2).expect("alive").expect("present");
    let vals = column_at(&file, &dir, 0, 1, 2).expect("vals").expect("present");
    assert_eq!(alive.len(), initial + 50);
    assert_eq!(alive[0], OwnedCell::Absent);
    assert_eq!(alive[initial - 1], OwnedCell::Absent);
    assert!(matches!(alive[initial - 2], OwnedCell::Number(_)));
    for k in initial..(initial + 50) {
        assert!(matches!(alive[k], OwnedCell::Number(_)), "key {k} must be alive at hour 2, got {:?}", alive[k]);
        assert_eq!(vals[k], OwnedCell::Number(k as i64));
    }
}

fn finished_recording(salt: u64) -> RecordingFile {
    let mut writer = FileWriter::create(Vec::new()).expect("create").with_rules(rules(CloseRule { r: 1 << 20, floor: 1 << 20, ceiling: 1 << 20 }));
    writer.fact("static", 1, b"facts").expect("fact");
    writer.named("kept", b"beside the runs").expect("named");
    for name in ["declared", "in this order"] {
        writer.form(FormDecl { name: name.to_owned(), kind: FormKind::Totals, carry: Carry::None, seed: Seed::Run, carry_table: false, version: 3, derived: false });
    }
    let mut noise = salt;
    for run in [RunId(0), RunId(1)] {
        let table = writer.begin_run(run, start(0)).expect("begin").declare(TableSpec::state(
            STATE, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly), (ColumnKind::Bytes, Class::Hourly), (ColumnKind::Bytes, Class::Rare)],
        ));
        for hour in 0..120 {
            let state = writer.run(run).expect("run").state(table).expect("state");
            state.standing(Standing::Complete);
            for key in 0..2048_u32 {
                if hour == 0 {
                    state.born(key_of(key as usize));
                    state.set(key, 2, Cell::bytes(&blake3::hash(&key.to_le_bytes()).as_bytes()[..24]));
                }
                noise = noise.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
                state.set(key, 0, Cell::number(i64::from(key) * 1000 + (noise >> 58) as i64));
                if noise >> 62 == 0 {
                    state.set(key, 1, Cell::bytes(&(noise >> 44).to_le_bytes()));
                }
            }
            writer.end_hour(run, hour).expect("end hour");
        }
        writer.finish_run(run).expect("finish");
    }
    open(writer.sink().clone())
}

fn tightened(src: &RecordingFile, go: &mut dyn FnMut() -> bool) -> std::io::Result<Vec<u8>> {
    let mut writer = FileWriter::create(Vec::new())?;
    writer.copy_facts(src)?;
    writer.copy_named_raw(src, "kept", &src.root().named.iter().find(|(name, _)| name == "kept").expect("kept").1)?;
    let mut tightener = crate::writer::tighten::Tightener::new(go)?;
    for run in src.runs() {
        writer.append_tightened_run(src, &src.run_dir(run.run)?, &mut tightener)?;
    }
    writer.mark_tight(src.identity())?;
    writer.finish_rebuilt()?;
    Ok(writer.into_sink())
}

#[test]
fn tightening_shrinks_large_sections_and_keeps_every_byte_recorded() {
    let src = finished_recording(1);
    let large = src.runs().iter().flat_map(|run| src.run_dir(run.run).expect("dir").tables).flat_map(|table| table.columns).flat_map(|column| column.recent).any(|entry| entry.parts[0].extent.raw > 256 << 10);
    assert!(large, "the test covers sections past the window");

    let bytes = tightened(&src, &mut || true).expect("tighten");
    let tight = open(bytes.clone());
    assert!(tight.revision().length < src.revision().length, "{} is no smaller than {}", tight.revision().length, src.revision().length);
    src.holds_the_same(&tight, &mut || true).expect("the same recording");
    assert_eq!(tight.fact("static").expect("fact"), src.fact("static").expect("fact"));
    assert_eq!(tight.named("kept").expect("named"), src.named("kept").expect("named"));
    assert!(tight.is_tight() && !src.is_tight());
    assert_eq!(tight.identity(), src.identity(), "caches made for the original still belong to it");

    let other = finished_recording(2);
    assert!(src.holds_the_same(&other, &mut || true).is_err(), "a different recording is told apart");

    let mut writer = FileWriter::resume(bytes, &tight, Codec::Zstd, CloseRules::START).expect("resume");
    writer.named("later", b"recorded since").expect("named");
    writer.commit().expect("commit");
    let later = open(writer.sink().clone());
    assert!(!later.is_tight(), "recording more makes it worth tightening again");
    assert_eq!(later.identity(), later.revision());
    assert_eq!(later.identity_of(tight.revision()), src.revision(), "the part tightened before is still known by its first name");
}

#[test]
fn a_tightened_branch_builds_on_the_state_its_parent_opened_with() {
    use crate::writer::cycle::{Layout, layout_settled};

    let src = finished_recording(1);
    let bytes = tightened(&src, &mut || true).expect("tighten");
    let tight = open(bytes.clone());
    let built_on = |file: &RecordingFile, run: RunId| {
        let mut held = 0;
        crate::writer::cycle::each_extent(&mut file.run_dir(run).expect("dir"), |extent| held += usize::from(extent.codec == Codec::ZstdOn));
        held
    };
    assert_eq!(built_on(&tight, RunId(0)), 0, "the first run has nothing to build on");
    assert!(built_on(&tight, RunId(1)) > 0, "the second run opened with the same names");

    let mut copy = FileWriter::create(Vec::new()).expect("create");
    copy.copy_facts(&tight).expect("facts");
    for decl in &tight.root().forms {
        copy.form(decl.clone());
    }
    for run in tight.runs() {
        copy.append_rebuilt_run(&tight, &tight.run_dir(run.run).expect("dir"), |_| true, Vec::new(), None).expect("copy");
    }
    copy.finish_rebuilt().expect("publish");
    let copy = open(copy.into_sink());
    assert_eq!(built_on(&copy, RunId(1)), 0, "a copy in another file stands alone");
    tight.holds_the_same(&copy, &mut || true).expect("the same recording");

    let mut moved = FileWriter::resume(bytes, &tight, Codec::Zstd, CloseRules::START).expect("resume");
    assert_eq!(moved.settled().expect("settled").from(false), moved.settled().expect("settled").from(true));
    assert!(moved.settled().expect("settled").from(false) > tight.revision().length / 2, "a later session leaves the tightened part where it is");
    let how = Layout { codec: Codec::Zstd, budget: 8 << 20, threads: 1, chains: &[], pace: &|| true, spent: None };
    let image = layout_settled(&tight, 0, &how).expect("layout");
    moved.install(image).expect("install").expect("installed");
    moved.settle(&[], 0).expect("settle");
    let moved = open(moved.sink().clone());
    assert_eq!(built_on(&moved, RunId(1)), 0, "a section that moves is written out whole");
    let cells = |file: &RecordingFile, run: RunId, field: u16, hour: Hour| {
        let dir = file.run_dir(run).expect("dir");
        let table = table_at(&dir, STATE);
        column_at(file, &dir, table, column_of(&dir, table, Field::Value(field)), hour).expect("read").expect("an epoch holds the hour")
    };
    for run in [RunId(0), RunId(1)] {
        for hour in [0, 60, 119] {
            for field in 0..3 {
                assert_eq!(cells(&moved, run, field, hour), cells(&src, run, field, hour), "run {} field {field} hour {hour}", run.0);
            }
        }
    }
}

#[test]
fn tightening_stops_as_soon_as_it_is_told_to() {
    let src = finished_recording(1);
    let mut asked = 0;
    tightened(&src, &mut || { asked += 1; true }).expect("tighten");
    let whole = asked;
    let mut left = 3;
    let error = tightened(&src, &mut || { left -= 1; left > 0 }).expect_err("stopped");
    assert_eq!(error.kind(), std::io::ErrorKind::Interrupted);
    assert_eq!(left, 0, "nothing is asked again after the answer to stop");
    assert!(whole > 2 * src.runs().len(), "a large section asks more than once");
}

#[test]
fn compaction_shares_identical_columns_until_their_values_diverge() {
    use crate::writer::cycle::{Layout, layout};

    let mut writer = FileWriter::create(Vec::new()).expect("create");
    let table = writer.begin_run(RUN, start(0)).expect("begin").declare(TableSpec::state(
        STATE, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly); 2],
    ));
    let mut compact = |hour| {
        let state = writer.run(RUN).expect("run").state(table).expect("state");
        state.standing(Standing::Complete);
        if hour == 0 {
            for key in 0..1024 {
                let row = state.born(key_of(key));
                state.set(row, 0, Cell::number(key as i64));
                state.set(row, 1, Cell::number(key as i64));
            }
        } else {
            state.set(0, 1, Cell::number(77));
        }
        writer.end_hour(RUN, hour).expect("end hour");
        let checkpoint: Vec<_> = (0..1024_u64).flat_map(|key| key.wrapping_mul(0x9e37_79b9_7f4a_7c15).to_le_bytes()).collect();
        writer.named("checkpoint", &checkpoint).expect("initial checkpoint");
        writer.commit().expect("checkpoint commit");
        writer.named("checkpoint", b"").expect("replace checkpoint");
        writer.commit().expect("commit");
        let input = open(writer.sink().clone());
        let from = writer.settled().expect("settled").from(false);
        let how = Layout { codec: Codec::Zstd, budget: 8 << 20, threads: 1, chains: &[], pace: &|| true, spent: None };
        writer.install(layout(&input, from, &how).expect("layout")).expect("install").expect("installed");
        writer.settle(&[], 0).expect("settle").expect("settled");
        open(writer.sink().clone())
    };
    let first = compact(0);
    let dir = first.run_dir(RUN).expect("dir");
    let head = |column| epochs_of(&first, &dir, table as usize, column)[0].parts[0].extent;
    assert_eq!(head(1), head(2), "the same encoded values should occupy one extent");

    let second = compact(1);
    let dir = second.run_dir(RUN).expect("dir");
    let value = |column, hour| column_at(&second, &dir, table as usize, column, hour).expect("column").expect("present")[0].clone();
    assert_eq!(value(2, 0), OwnedCell::Number(0));
    assert_eq!(value(1, 1), OwnedCell::Number(0));
    assert_eq!(value(2, 1), OwnedCell::Number(77));
}

#[test]
fn compaction_with_unaligned_key_block_does_not_orphan_settled_key_blocks() {
    use crate::census::Part;
    use crate::writer::cycle::{Layout, Settled, layout};

    let mut writer = FileWriter::create(Vec::new()).expect("create").with_codec(Codec::Packed);
    let idx = {
        let run = writer.begin_run(RUN, start(0)).expect("begin");
        run.declare(TableSpec::state(STATE, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly)]))
    };
    let key_of = |k: usize| -> u128 { ((k as u128).wrapping_mul(0x9e37_79b9_7f4a_7c15)) ^ ((k as u128) << 64) };
    let mut next_key = 0usize;
    let mut add_keys = |writer: &mut FileWriter<Vec<u8>>, hour: Hour, count: usize| {
        {
            let run = writer.run(RUN).expect("run");
            let st = run.state(idx).expect("state");
            st.standing(Standing::Complete);
            for _ in 0..count {
                let ord = st.born(key_of(next_key));
                st.set(ord, 0, Cell::number(next_key as i64));
                next_key += 1;
            }
        }
        writer.end_hour(RUN, hour).expect("end hour");
        writer.commit().expect("commit");
    };
    let compact = |writer: &mut FileWriter<Vec<u8>>| {
        writer.named("pad", &vec![0u8; 256 << 10]).expect("pad");
        writer.commit().expect("pad commit");
        writer.named("pad", b"").expect("clear pad");
        writer.commit().expect("clear commit");
        let settled = writer.settled().expect("settled");
        let from = settled.from(false);
        let input = open(writer.sink().clone());
        let image = layout(&input, from, &Layout { codec: Codec::Packed, budget: 8 << 20, threads: 1, chains: &[], pace: &|| true, spent: None }).expect("layout");
        writer.install(image).expect("install").expect("installed");
        writer.settle(&[], 0).expect("settle").expect("settled");
    };

    let chunk = crate::writer::KEY_CHUNK_LEN;
    let first_rem = chunk - 348;
    add_keys(&mut writer, 0, chunk + first_rem);
    compact(&mut writer);

    add_keys(&mut writer, 1, 348 + 4 * chunk);
    compact(&mut writer);

    let settled_after_h1 = open(writer.sink().clone());
    let blocks_after_h1: Vec<_> = settled_after_h1.run_dir(RUN).expect("dir").tables[0]
        .key_blocks
        .iter()
        .map(|b| (b.first, b.count, b.extent.offset))
        .collect();
    let expected_first = (chunk + first_rem) as u32;
    assert!(
        blocks_after_h1.iter().any(|&(first, count, _)| first == expected_first && count == 348),
        "test fixture must exercise an unaligned prefix key block, got {blocks_after_h1:?}"
    );

    for hour in 2..=5 {
        add_keys(&mut writer, hour, 32);
        compact(&mut writer);
    }

    let before_end = open(writer.sink().clone());
    let blocks_before_end: Vec<_> = before_end.run_dir(RUN).expect("dir").tables[0]
        .key_blocks
        .iter()
        .map(|b| (b.first, b.count, b.extent.offset))
        .collect();
    assert_eq!(
        &blocks_before_end[..blocks_after_h1.len()],
        &blocks_after_h1[..],
        "settled key blocks must stay in place across later compactions"
    );

    writer.finish_run(RUN).expect("finish");
    let settled = writer.settled().expect("settled");
    let input = open(writer.sink().clone());
    let image = layout(&input, settled.from(true), &Layout { codec: Codec::Packed, budget: 8 << 20, threads: 1, chains: &[], pace: &|| true, spent: None }).expect("end layout");
    writer.install(image).expect("end install");
    let _ = writer.settle(&[], 0).expect("end settle");

    let file = open(writer.into_sink());
    let census = file.census().expect("census");
    let superseded = census.by_part().get(&Part::Superseded).copied().unwrap_or(0);
    assert!(
        superseded < 16 << 10,
        "compaction orphaned {superseded} bytes of settled key blocks"
    );
    let dir = file.run_dir(RUN).expect("dir");
    let keys = file.keys(&dir.tables[0]).expect("keys");
    assert_eq!(keys.len(), next_key);
    for k in [0, 2_047, 2_048, 3_547, 3_548, 4_095, 4_096, next_key - 1] {
        assert_eq!(keys.key(k as u32), Some(key_of(k)));
    }
    let _ = Settled::of(&file).expect("settled");
}

#[test]
fn format_3_key_major_bytes_codecs_roundtrip_merge_and_chunk_filter() {
    use crate::writer::cycle::{Layout, layout_settled};

    let mut writer = FileWriter::create(Vec::new())
        .expect("create")
        .with_codec(Codec::Zstd)
        .with_rules(rules(CloseRule { r: 1000, floor: 1000, ceiling: 1000 }));
    let cols = [
        (ColumnKind::Bytes, Class::Hourly),
        (ColumnKind::Bytes, Class::Hourly),
        (ColumnKind::Bytes, Class::Hourly),
        (ColumnKind::Bytes, Class::Hourly),
    ];
    let tidx = writer
        .begin_run(RUN, start(0))
        .expect("begin")
        .declare(TableSpec::state(STATE, Refresh::Hourly, false, &cols));

    let reason = crate::ids::StringId(1);
    let mut expected: Vec<Vec<Vec<OwnedCell>>> = vec![Vec::new(); 4];
    let mut cur: Vec<Vec<OwnedCell>> = vec![vec![OwnedCell::Absent; 1040]; 4];

    for hour in 0..40i32 {
        let count_keys = if hour < 10 { 1024 } else { 1030 };
        let table = writer.run(RUN).expect("open").state(tidx).expect("state");
        for k in 0..count_keys {
            let ord = table.born(key_of(k));
            if k < 8 || k >= 1024 {
                let mut txor_val = vec![0u8; 80];
                txor_val[0] = (k & 0xFF) as u8;
                txor_val[1] = (hour & 0xFF) as u8;
                txor_val[75] = ((hour + k as i32) & 0xFF) as u8;
                let c0 = if hour == 15 && k == 1 {
                    OwnedCell::Missing(reason)
                } else if hour == 16 && k == 1 {
                    OwnedCell::Absent
                } else {
                    OwnedCell::Bytes(txor_val)
                };
                table.set(ord, 0, c0.as_cell());
                cur[0][k] = c0;

                let palette = [
                    b"alpha_modifier_payload_repeated_often".as_slice(),
                    b"alpha_modifier_payload_variant_beta".as_slice(),
                    b"gamma_modifier_payload_shared".as_slice(),
                ];
                let c1 = OwnedCell::Bytes(palette[(hour as usize + k) % palette.len()].to_vec());
                table.set(ord, 1, c1.as_cell());
                cur[1][k] = c1;

                let mut sparse_val = vec![0x42u8; 200 + (hour as usize) * 4];
                sparse_val[0..4].copy_from_slice(&(k as u32).to_le_bytes());
                sparse_val[14] = (hour & 0xFF) as u8;
                for j in 0..(hour as usize) {
                    sparse_val[200 + j * 4] = ((j + k) & 0xFF) as u8;
                }
                let c2 = OwnedCell::Bytes(sparse_val);
                table.set(ord, 2, c2.as_cell());
                cur[2][k] = c2;

                let h = (hour as u64).wrapping_mul(0x9e3779b97f4a7c15) ^ ((k as u64).wrapping_mul(0xbf58476d1ce4e5b9));
                let mut v3 = h.to_le_bytes().to_vec();
                if hour % 2 == 1 {
                    v3.extend_from_slice(&(h.rotate_left(13) as u32).to_le_bytes());
                }
                let c3 = OwnedCell::Bytes(v3);
                table.set(ord, 3, c3.as_cell());
                cur[3][k] = c3;
            }
        }
        writer.end_hour(RUN, hour).expect("end hour");
        for col in 0..4 {
            expected[col].push(cur[col][..count_keys].to_vec());
        }
        if hour == 12 || hour == 25 {
            writer.commit().expect("commit");
        }
    }
    writer.finish_run(RUN).expect("finish");

    let input = open(writer.sink().clone());
    let image = layout_settled(
        &input,
        0,
        &Layout { codec: Codec::Zstd, budget: 8 << 20, threads: 2, chains: &[], pace: &|| true, spent: None },
    )
    .expect("layout_settled");
    writer.install(image).expect("install");
    let _ = writer.settle(&[], 0).expect("settle");

    let file = open(writer.into_sink());
    let dir = file.run_dir(RUN).expect("dir");
    let table = table_at(&dir, STATE);

    let expected_sub = [2u8, 1u8, 3u8, 0u8];
    for col in 0..4 {
        let col_idx = column_of(&dir, table, Field::Value(col as u16));
        let entry0 = file.epoch_entry(&dir, table, col_idx, 0).expect("entry0").expect("present");
        let part = &entry0.parts[0];
        let mut raw0 = Vec::new();
        file.read_part_extent_into(&part.extent, part.slot, &mut raw0)
            .expect("raw epoch");
        let snap_range = crate::epoch::head_snapshot_range(&raw0).expect("snap range");
        assert_eq!(raw0[snap_range.end], 3, "col {col} must use RUN_KEY_MAJOR_BYTES");
        assert_eq!(raw0[snap_range.end + 1], expected_sub[col], "col {col} must exercise expected bytes sub-codec");
        for hour in [0, 5, 10, 15, 16, 20, 39] {
            let entry = file.epoch_entry(&dir, table, col_idx, hour).expect("entry").expect("present");
            let full = file.epoch(&entry, crate::epoch::ALL_CHUNKS).expect("full epoch");
            let mat = full.column_at(hour);
            for k in [0usize, 1, 7, 1024, 1029] {
                if k < expected[col][hour as usize].len() {
                    assert_eq!(mat.get(k as u32, &full).owned(), expected[col][hour as usize][k], "full col {col} h={hour} k={k}");
                }
            }
            if hour >= 10 {
                let chunk1 = file.epoch(&entry, 1..2).expect("chunk 1");
                let mat1 = chunk1.column_at(hour);
                assert_eq!(mat1.get(1024, &chunk1).owned(), expected[col][hour as usize][1024], "chunk1 col {col} h={hour}");
                assert_eq!(mat1.get(1029, &chunk1).owned(), expected[col][hour as usize][1029], "chunk1 col {col} h={hour}");
            }
        }
    }
}

#[test]
fn format_3_table_bundle_roundtrips_deduplicates_and_survives_recompaction() {
    use crate::writer::cycle::{Layout, layout_settled};

    let mut writer = FileWriter::create(Vec::new())
        .expect("create")
        .with_codec(Codec::Zstd)
        .with_rules(rules(CloseRule { r: 1000, floor: 1000, ceiling: 1000 }));
    let cols = [
        (ColumnKind::Number, Class::Hourly),
        (ColumnKind::Number, Class::Hourly),
        (ColumnKind::Number, Class::Hourly),
        (ColumnKind::Number, Class::Hourly),
    ];
    let tidx = writer
        .begin_run(RUN, start(0))
        .expect("begin")
        .declare(TableSpec::state(STATE, Refresh::Hourly, false, &cols));
    let reason = crate::ids::StringId(2);

    for hour in 0..30i32 {
        let table = writer.run(RUN).expect("open").state(tidx).expect("state");
        for k in 0..32usize {
            let ord = table.born(key_of(k));
            table.set(ord, 0, Cell::number(i64::from(hour) * 100 + k as i64));
            table.set(ord, 1, Cell::number(i64::from(hour) * 100 + k as i64));
            if hour == 10 && k == 3 {
                table.set(ord, 2, Cell::Missing(reason));
            } else if hour % 2 == 0 {
                table.set(ord, 2, Cell::number((k as i64) * 17 - i64::from(hour) * 5));
            }
            if hour == 0 {
                table.set(ord, 3, Cell::number(999));
            }
        }
        writer.end_hour(RUN, hour).expect("end hour");
    }
    writer.finish_run(RUN).expect("finish");

    let input = open(writer.sink().clone());
    let image = layout_settled(
        &input,
        0,
        &Layout { codec: Codec::Zstd, budget: 8 << 20, threads: 2, chains: &[], pace: &|| true, spent: None },
    )
    .expect("layout_settled");
    writer.install(image).expect("install");
    let _ = writer.settle(&[], 0).expect("settle");

    let first_bytes = writer.sink().clone();
    let file = open(first_bytes.clone());
    let dir = file.run_dir(RUN).expect("dir");
    let table = table_at(&dir, STATE);

    let mut bundle_offsets = std::collections::HashSet::new();
    let mut bundle_slots = std::collections::HashSet::new();
    for v in 0..4u16 {
        let col = column_of(&dir, table, Field::Value(v));
        let entry = file.epoch_entry(&dir, table, col, 15).expect("entry").expect("present");
        assert_eq!(entry.parts.len(), 1);
        let part = entry.parts[0];
        assert!(part.slot.is_some(), "numeric column {v} should be bundled");
        bundle_offsets.insert(part.extent.offset);
        bundle_slots.insert(part.slot.unwrap());
    }
    assert_eq!(bundle_offsets.len(), 1, "all aligned numeric columns should share one bundle extent");
    assert_eq!(bundle_slots.len(), 4, "each bundled column must get a distinct slot");

    for hour in [0, 10, 15, 29] {
        let c0 = crate::scan::column_at(&file, &dir, table, column_of(&dir, table, Field::Value(0)), hour).expect("c0").expect("present");
        let c1 = crate::scan::column_at(&file, &dir, table, column_of(&dir, table, Field::Value(1)), hour).expect("c1").expect("present");
        let c2 = crate::scan::column_at(&file, &dir, table, column_of(&dir, table, Field::Value(2)), hour).expect("c2").expect("present");
        let c3 = crate::scan::column_at(&file, &dir, table, column_of(&dir, table, Field::Value(3)), hour).expect("c3").expect("present");
        assert_eq!(c0, c1);
        assert_eq!(c0[3], OwnedCell::Number(i64::from(hour) * 100 + 3));
        assert_eq!(c3[0], OwnedCell::Number(999));
        if hour == 10 {
            assert_eq!(c2[3], OwnedCell::Missing(reason));
        }
    }

    let image2 = layout_settled(
        &file,
        0,
        &Layout { codec: Codec::Zstd, budget: 8 << 20, threads: 1, chains: &[], pace: &|| true, spent: None },
    )
    .expect("recompact");
    writer.install(image2).expect("reinstall");
    let _ = writer.settle(&[], 0).expect("resettle");
    let second_bytes = writer.into_sink();
    assert!(
        second_bytes.len() <= first_bytes.len() + 4096,
        "recompacting a bundled run must deduplicate shared bundle extents ({} vs {})",
        second_bytes.len(),
        first_bytes.len()
    );
    let file2 = open(second_bytes);
    let dir2 = file2.run_dir(RUN).expect("dir2");
    let c0_end = crate::scan::column_at(&file2, &dir2, table, column_of(&dir2, table, Field::Value(0)), 29).expect("c0").expect("present");
    assert_eq!(c0_end[5], OwnedCell::Number(29 * 100 + 5));
}

#[test]
fn format_3_multi_year_rare_epoch_and_split_keys_and_logs_roundtrip() {
    let mut writer = FileWriter::create(Vec::new())
        .expect("create")
        .with_codec(Codec::Zstd)
        .with_rules(CloseRules::LIVE);
    let state_cols = [(ColumnKind::Number, Class::Rare)];
    let tidx = writer
        .begin_run(RUN, start(0))
        .expect("begin")
        .declare(TableSpec::state(STATE, Refresh::Static, false, &state_cols));
    let log_table = TableId::Recorded(99);
    let log_cols = [ColumnKind::Number, ColumnKind::Number];
    let lidx = writer
        .run(RUN)
        .expect("open")
        .declare(TableSpec::log(log_table, &log_cols));

    let wide_keys = [0u128, 1, u128::from(u32::MAX), (1u128 << 64) | 7, u128::MAX, u128::MAX - 5];
    let check_hours = [0, 100, crate::ids::HOURS_A_YEAR + 50, crate::ids::HOURS_A_YEAR * 2 + 10];
    let last_hour = *check_hours.last().unwrap();
    for hour in 0..=last_hour {
        if check_hours.contains(&hour) {
            let table = writer.run(RUN).expect("open").state(tidx).expect("state");
            for (i, &k) in wide_keys.iter().enumerate() {
                let ord = table.born(k);
                if hour == 0 || (hour > 0 && i == 0) {
                    table.set(ord, 0, Cell::number(i64::from(hour) + i as i64));
                }
            }
            let log = writer.run(RUN).expect("open").log(lidx).expect("log");
            for (i, &k) in wide_keys.iter().enumerate() {
                log.born(k, &[Cell::number(i64::from(hour) * 10 + i as i64), Cell::number(-(i as i64) * 1000)]);
            }
        }
        writer.end_hour(RUN, hour).expect("end");
    }
    writer.finish_run(RUN).expect("finish");

    let file = open(writer.into_sink());
    let dir = file.run_dir(RUN).expect("dir");
    let st = table_at(&dir, STATE);
    let col = column_of(&dir, st, Field::Value(0));
    assert_eq!(epochs_of(&file, &dir, st, col).len(), 1, "rare low-churn column should stay in one multi-year epoch");
    for hour in check_hours {
        let got = crate::scan::column_at(&file, &dir, st, col, hour).expect("col").expect("present");
        assert_eq!(got[0], OwnedCell::Number(i64::from(hour)));
        assert_eq!(got[5], OwnedCell::Number(5));
    }
    let km = file.keys(&dir.tables[st]).expect("keys");
    assert_eq!(km.keys(), &wide_keys);
    let lg = table_at(&dir, log_table);
    let rows = crate::scan::log_at(&file, &dir, lg, last_hour).expect("log");
    assert_eq!(rows.len(), wide_keys.len() * check_hours.len());
    assert_eq!(rows[4].key, u128::MAX);
    assert_eq!(
        CloseRules::LIVE.rare.next_close_hour(0, 1, CloseRule::held_for(8)),
        crate::ids::HOURS_A_YEAR * 20 - 1,
        "multi-year close deadline must not clamp to one year"
    );
    assert_eq!(
        CloseRules::LIVE.daily.next_close_hour(0, 1, CloseRule::held_for(8)),
        4380 - 1,
        "daily close deadline matches LIVE ceiling"
    );
    assert_eq!(
        CloseRules::LIVE.rare.next_close_hour(0, 0, CloseRule::held_for(8)),
        Hour::MAX,
        "unchanged epochs stay open indefinitely"
    );
}

#[test]
fn hour_delta_codec_round_trips_standalone_and_bundled_runs() {
    let mut writer = FileWriter::create(Vec::new())
        .expect("create")
        .with_codec(Codec::Zstd);
    let cols = [
        (ColumnKind::Number, Class::Hourly),
        (ColumnKind::Number, Class::Hourly),
    ];
    let tidx = writer
        .begin_run(RUN, start(0))
        .expect("run")
        .declare(TableSpec::state(STATE, Refresh::Hourly, false, &cols));

    let keys = [1u128, 2, 3, 4];
    for hour in 0..=120 {
        let table = writer.run(RUN).expect("open").state(tidx).expect("state");
        for (i, &k) in keys.iter().enumerate() {
            let ord = table.born(k);
            if i == 0 {
                table.set(ord, 0, Cell::number(i64::from(hour)));
                table.set(ord, 1, Cell::number(i64::from(hour) * 3));
            } else if i == 1 && hour % 4 == 0 {
                table.set(ord, 0, Cell::number(i64::from(hour)));
                table.set(ord, 1, Cell::number(100));
            } else if i == 2 {
                if hour == 40 {
                    table.set(ord, 0, Cell::Missing(crate::ids::StringId(1)));
                } else if hour == 50 {
                    table.set(ord, 0, Cell::Absent);
                } else if hour >= 60 {
                    table.set(ord, 0, Cell::number(i64::from(hour)));
                } else if hour < 40 {
                    table.set(ord, 0, Cell::number(i64::from(hour)));
                }
            } else if i == 3 && hour >= 20 {
                table.set(ord, 0, Cell::number(i64::from(hour) - 20));
            }
        }
        writer.end_hour(RUN, hour).expect("end");
    }
    writer.finish_run(RUN).expect("finish");

    let verify = |raw: Vec<u8>| {
        let file = open(raw);
        let dir = file.run_dir(RUN).expect("dir");
        let st = table_at(&dir, STATE);
        let c0 = column_of(&dir, st, Field::Value(0));
        let c1 = column_of(&dir, st, Field::Value(1));
        for hour in [0, 1, 20, 39, 40, 50, 60, 61, 120] {
            let got0 = crate::scan::column_at(&file, &dir, st, c0, hour).expect("c0").expect("present");
            assert_eq!(got0[0], OwnedCell::Number(i64::from(hour)));
            assert_eq!(got0[1], OwnedCell::Number(i64::from((hour / 4) * 4)));
            let expected2 = if hour < 40 || hour >= 60 {
                OwnedCell::Number(i64::from(hour))
            } else if hour < 50 {
                OwnedCell::Missing(crate::ids::StringId(1))
            } else {
                OwnedCell::Absent
            };
            assert_eq!(got0[2], expected2);
            let expected3 = if hour < 20 {
                OwnedCell::Unrecorded
            } else {
                OwnedCell::Number(i64::from(hour) - 20)
            };
            assert_eq!(got0[3], expected3);
            let got1 = crate::scan::column_at(&file, &dir, st, c1, hour).expect("c1").expect("present");
            assert_eq!(got1[0], OwnedCell::Number(i64::from(hour) * 3));
        }
    };

    let standalone_bytes = writer.sink().clone();
    verify(standalone_bytes);

    let settled = writer.settled().expect("settled");
    let input = open(writer.sink().clone());
    let image = crate::writer::cycle::layout(
        &input,
        settled.from(true),
        &crate::writer::cycle::Layout {
            codec: Codec::Zstd,
            budget: 8 << 20,
            threads: 1,
            chains: &[],
            pace: &|| true,
            spent: None,
        },
    )
    .expect("layout");
    writer.install(image).expect("install");
    let _ = writer.settle(&[], 0).expect("settle");
    verify(writer.into_sink());
}

#[test]
fn snapshot_vdict_refuses_prefix_expansion_past_budget() {
    use crate::bits::Out;
    use crate::cell::ColumnKind;
    use crate::epoch::{ChangeRun, Epoch, encode_epoch_parts};

    let dict_count = 600usize;
    let prefix_len = 256 << 10;
    let mut part = Out::new();
    part.u8(64);
    let indices = vec![0i64; dict_count];
    part.pack_signed(&indices);
    part.varint(dict_count as u64);
    part.varint(0);
    part.varint(prefix_len as u64);
    part.raw(&vec![b'x'; prefix_len]);
    for i in 1..dict_count {
        part.varint(prefix_len as u64);
        part.varint(1);
        part.u8((i & 0xff) as u8);
    }

    let mut snap = Out::new();
    snap.varint(1);
    snap.varint(part.len() as u64);
    snap.raw(&part.bytes);

    let (header, run_bytes) = encode_epoch_parts(ColumnKind::Bytes, 0, 0, dict_count, &snap.bytes, &ChangeRun::new(0));
    let mut raw = Vec::with_capacity(header.len() + snap.bytes.len() + run_bytes.len());
    raw.extend_from_slice(&header);
    raw.extend_from_slice(&snap.bytes);
    raw.extend_from_slice(&run_bytes);
    let err = Epoch::decode(&raw).expect_err("oversized vdict must be refused");
    assert!(err.to_string().contains("vdict exceeds decoded size budget"), "unexpected error: {err}");
}

#[test]
fn format_6_affine_scaled_handles_and_fixed5() {
    let mut writer = FileWriter::create(Vec::new()).expect("create").with_codec(Codec::Zstd);
    let handle_table = TableId::Recorded(500);
    let log_table = TableId::Recorded(501);
    let (h_idx, l_idx) = {
        let run = writer.begin_run(RUN, start(0)).expect("open run");
        let h = run.declare(TableSpec::state(
            handle_table,
            Refresh::Hourly,
            false,
            &[
                (ColumnKind::Number, Class::Hourly),
                (ColumnKind::Number, Class::Hourly),
                (ColumnKind::Number, Class::Hourly),
            ],
        ));
        let l = run.declare(TableSpec::log(log_table, &[ColumnKind::Number, ColumnKind::Number]));
        (h, l)
    };
    let ref_type: u64 = 7;
    for hour in 0..96i32 {
        {
            let run = writer.run(RUN).expect("open");
            let st = run.state(h_idx).expect("state");
            for k in 0..32u64 {
                let ord = st.born(u128::from(k));
                let handle = (((k + 1 + (hour as u64) * 2) << 32) | ref_type) as i64;
                let fixed5 = 100_000 + (k as i64) * 1_000 + i64::from(hour) * 5_000;
                st.set(ord, 0, Cell::number(handle));
                st.set(ord, 1, Cell::number(fixed5));
                if k % 5 != 0 {
                    st.set(ord, 2, Cell::number(fixed5));
                } else {
                    st.set(ord, 2, Cell::Absent);
                }
            }
            let lg = run.log(l_idx).expect("log");
            let handle = (((1000 + hour as u64) << 32) | 3) as i64;
            lg.born(u128::from(hour as u64), &[Cell::number(handle), Cell::number(i64::from(hour) * 10_000)]);
        }
        writer.end_hour(RUN, hour).expect("end hour");
    }
    writer.finish_run(RUN).expect("finish");

    let settled = writer.settled().expect("settled");
    let input = open(writer.sink().clone());
    let image = crate::writer::cycle::layout_settled(
        &input,
        settled.from(true),
        &crate::writer::cycle::Layout {
            codec: Codec::Zstd,
            budget: 8 << 20,
            threads: 1,
            chains: &[],
            pace: &|| true,
            spent: None,
        },
    )
    .expect("layout_settled");
    writer.install(image).expect("install");
    let _ = writer.settle(&[], 0).expect("settle");

    let file = open(writer.into_sink());
    let dir = file.run_dir(RUN).expect("dir");
    let st_idx = table_at(&dir, handle_table);
    let c0 = column_of(&dir, st_idx, Field::Value(0));
    let c1 = column_of(&dir, st_idx, Field::Value(1));
    let c2 = column_of(&dir, st_idx, Field::Value(2));
    for hour in [0, 1, 47, 95] {
        let got0 = crate::scan::column_at(&file, &dir, st_idx, c0, hour).expect("c0").expect("present");
        let got1 = crate::scan::column_at(&file, &dir, st_idx, c1, hour).expect("c1").expect("present");
        let got2 = crate::scan::column_at(&file, &dir, st_idx, c2, hour).expect("c2").expect("present");
        for k in 0..32u64 {
            let expected_h = (((k + 1 + (hour as u64) * 2) << 32) | ref_type) as i64;
            let expected_f = 100_000 + (k as i64) * 1_000 + i64::from(hour) * 5_000;
            assert_eq!(got0[k as usize], OwnedCell::Number(expected_h));
            assert_eq!(got1[k as usize], OwnedCell::Number(expected_f));
            assert_eq!(
                got2[k as usize],
                if k % 5 != 0 { OwnedCell::Number(expected_f) } else { OwnedCell::Absent }
            );
        }
    }
    let lg_idx = table_at(&dir, log_table);
    let mut rows = Vec::new();
    for entry in &dir.tables[lg_idx].log_blocks {
        let block = file.log_rows(entry).expect("log_rows");
        for r in 0..block.rows() {
            rows.push((block.born[r], block.cell(r, 0).owned(), block.cell(r, 1).owned()));
        }
    }
    assert_eq!(rows.len(), 96);
    for (hour, (born, v0, v1)) in rows.into_iter().enumerate() {
        assert_eq!(born, hour as Hour);
        assert_eq!(v0, OwnedCell::Number((((1000 + hour as u64) << 32) | 3) as i64));
        assert_eq!(v1, OwnedCell::Number((hour as i64) * 10_000));
    }
}

#[test]
fn format_6_rotated_keys_bytes_lists_and_large_append_blob() {
    let mut writer = FileWriter::create(Vec::new()).expect("create").with_codec(Codec::Zstd);
    let t_keys97 = TableId::Recorded(502);
    let t_keys115 = TableId::Recorded(503);
    let t_lists = TableId::Recorded(504);
    let t_grow = TableId::Recorded(505);
    let (i97, i115, il, ig) = {
        let run = writer.begin_run(RUN, start(0)).expect("open run");
        let a = run.declare(TableSpec::state(t_keys97, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly)]));
        let b = run.declare(TableSpec::state(t_keys115, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly)]));
        let c = run.declare(TableSpec::state(
            t_lists,
            Refresh::Hourly,
            false,
            &[(ColumnKind::Bytes, Class::Hourly), (ColumnKind::Bytes, Class::Hourly), (ColumnKind::Bytes, Class::Rare)],
        ));
        let d = run.declare(TableSpec::state(t_grow, Refresh::Hourly, false, &[(ColumnKind::Bytes, Class::Hourly)]));
        (a, b, c, d)
    };

    let mut expected_97 = Vec::new();
    let mut expected_115 = Vec::new();
    let mut grow_payload = Vec::new();
    let mut expected_grow_by_hour: Vec<Vec<u8>> = Vec::new();

    for hour in 0..32i32 {
        {
            let run = writer.run(RUN).expect("open");
            if hour == 0 {
                let st97 = run.state(i97).expect("st97");
                for i in 0..40u128 {
                    let combat: u128 = ((100 + i) << 32) | 9;
                    let key = (combat << 33) | ((i & 1) << 32) | (i % 7);
                    let ord = st97.born(key);
                    st97.set(ord, 0, Cell::number(i as i64));
                    expected_97.push((key, i as i64));
                }
                let st115 = run.state(i115).expect("st115");
                for i in 0..40u128 {
                    let ident: u128 = ((500 + i) << 32) | 11;
                    let key = (3u128 << 83) | (1u128 << 80) | (ident << 16) | (i & 0xFF);
                    let ord = st115.born(key);
                    st115.set(ord, 0, Cell::number((i * 10) as i64));
                    expected_115.push((key, (i * 10) as i64));
                }
                let stl = run.state(il).expect("stl");
                for i in 0..32u32 {
                    let ord = stl.born(u128::from(i));
                    let mut u32_list = Vec::new();
                    for p in 0..8u32 {
                        u32_list.extend_from_slice(&(1000 + i * 2 + p).to_le_bytes());
                    }
                    let mut u64_list = Vec::new();
                    for h in 0..6u64 {
                        let handle = ((200 + u64::from(i) * 4 + h) << 32) | 5;
                        u64_list.extend_from_slice(&handle.to_le_bytes());
                    }
                    let unique_str = format!("GER_unique_token_name_{i:04}_suffix");
                    stl.set(ord, 0, Cell::bytes(&u32_list));
                    stl.set(ord, 1, Cell::bytes(&u64_list));
                    stl.set(ord, 2, Cell::bytes(unique_str.as_bytes()));
                }
                grow_payload = vec![b'A'; 70_000];
            } else {
                grow_payload.extend_from_slice(&format!("|ev_{hour:03}").into_bytes());
            }
            let mut framed = Vec::with_capacity(4 + grow_payload.len());
            let cnt = (hour + 1) as u32;
            let mut n = cnt;
            loop {
                let b = (n & 0x7f) as u8;
                n >>= 7;
                if n == 0 {
                    framed.push(b);
                    break;
                }
                framed.push(b | 0x80);
            }
            framed.extend_from_slice(&grow_payload);
            let stg = run.state(ig).expect("stg");
            let ord = stg.born(0);
            stg.set(ord, 0, Cell::bytes(&framed));
            expected_grow_by_hour.push(framed);
        }
        writer.end_hour(RUN, hour).expect("end hour");
    }
    writer.finish_run(RUN).expect("finish");

    let settled = writer.settled().expect("settled");
    let input = open(writer.sink().clone());
    let image = crate::writer::cycle::layout_settled(
        &input,
        settled.from(true),
        &crate::writer::cycle::Layout {
            codec: Codec::Zstd,
            budget: 8 << 20,
            threads: 1,
            chains: &[],
            pace: &|| true,
            spent: None,
        },
    )
    .expect("layout_settled");
    writer.install(image).expect("install");
    let _ = writer.settle(&[], 0).expect("settle");

    let file = open(writer.into_sink());
    let dir = file.run_dir(RUN).expect("dir");

    let idx97 = table_at(&dir, t_keys97);
    let keys97 = file.keys(&dir.tables[idx97]).expect("keys97");
    assert_eq!(keys97.len(), expected_97.len());
    for (ord, &(k, _)) in expected_97.iter().enumerate() {
        assert_eq!(keys97.key(ord as u32), Some(k));
    }
    let idx115 = table_at(&dir, t_keys115);
    let keys115 = file.keys(&dir.tables[idx115]).expect("keys115");
    assert_eq!(keys115.len(), expected_115.len());
    for (ord, &(k, _)) in expected_115.iter().enumerate() {
        assert_eq!(keys115.key(ord as u32), Some(k));
    }

    let idxl = table_at(&dir, t_lists);
    let c0 = column_of(&dir, idxl, Field::Value(0));
    let c1 = column_of(&dir, idxl, Field::Value(1));
    let c2 = column_of(&dir, idxl, Field::Value(2));
    assert!(dir.tables[idxl].columns[c0].recent[0].parts[0].slot.is_some(), "same-table bytes epochs should pack");
    let g0 = crate::scan::column_at(&file, &dir, idxl, c0, 0).expect("g0").expect("present");
    let g1 = crate::scan::column_at(&file, &dir, idxl, c1, 0).expect("g1").expect("present");
    let g2 = crate::scan::column_at(&file, &dir, idxl, c2, 0).expect("g2").expect("present");
    for i in 0..32u32 {
        let mut exp32 = Vec::new();
        for p in 0..8u32 {
            exp32.extend_from_slice(&(1000 + i * 2 + p).to_le_bytes());
        }
        let mut exp64 = Vec::new();
        for h in 0..6u64 {
            exp64.extend_from_slice(&(((200 + u64::from(i) * 4 + h) << 32) | 5).to_le_bytes());
        }
        assert_eq!(g0[i as usize], OwnedCell::Bytes(exp32));
        assert_eq!(g1[i as usize], OwnedCell::Bytes(exp64));
        assert_eq!(g2[i as usize], OwnedCell::Bytes(format!("GER_unique_token_name_{i:04}_suffix").into_bytes()));
    }

    let idxg = table_at(&dir, t_grow);
    let cg = column_of(&dir, idxg, Field::Value(0));
    for hour in [0, 1, 15, 31] {
        let got = crate::scan::column_at(&file, &dir, idxg, cg, hour).expect("grow").expect("present");
        assert_eq!(got[0], OwnedCell::Bytes(expected_grow_by_hour[hour as usize].clone()));
    }
}

#[test]
fn format_6_cross_table_pack_and_relaxed_bundle_through() {
    let mut writer = FileWriter::create(Vec::new()).expect("create").with_codec(Codec::Zstd);
    let t_multi = TableId::Recorded(506);
    let t_small_a = TableId::Recorded(507);
    let t_small_b = TableId::Recorded(508);
    let (im_i, ia_i, ib_i) = {
        let run = writer.begin_run(RUN, start(0)).expect("open run");
        let m = run.declare(TableSpec::state(
            t_multi,
            Refresh::Hourly,
            false,
            &[(ColumnKind::Number, Class::Hourly), (ColumnKind::Number, Class::Rare)],
        ));
        let a = run.declare(TableSpec::state(t_small_a, Refresh::Hourly, false, &[(ColumnKind::Bytes, Class::Rare)]));
        let b = run.declare(TableSpec::state(t_small_b, Refresh::Hourly, false, &[(ColumnKind::Bytes, Class::Rare)]));
        (m, a, b)
    };
    for hour in 0..48i32 {
        {
            let run = writer.run(RUN).expect("open");
            let sm = run.state(im_i).expect("sm");
            for k in 0..8u128 {
                let ord = sm.born(k);
                sm.set(ord, 0, Cell::number(i64::from(hour) * 10 + k as i64));
                if hour == 0 || hour == 5 {
                    sm.set(ord, 1, Cell::number(i64::from(hour) + k as i64));
                }
            }
            if hour == 0 {
                let sa = run.state(ia_i).expect("sa");
                let oa = sa.born(1);
                sa.set(oa, 0, Cell::bytes(b"shared_country_prefix_alpha"));
                let sb = run.state(ib_i).expect("sb");
                let ob = sb.born(1);
                sb.set(ob, 0, Cell::bytes(b"shared_country_prefix_beta"));
            }
        }
        writer.end_hour(RUN, hour).expect("end hour");
    }
    writer.finish_run(RUN).expect("finish");

    let settled = writer.settled().expect("settled");
    let input = open(writer.sink().clone());
    let image = crate::writer::cycle::layout_settled(
        &input,
        settled.from(true),
        &crate::writer::cycle::Layout {
            codec: Codec::Zstd,
            budget: 8 << 20,
            threads: 1,
            chains: &[],
            pace: &|| true,
            spent: None,
        },
    )
    .expect("layout_settled");
    writer.install(image).expect("install");
    let _ = writer.settle(&[], 0).expect("settle");

    let file = open(writer.into_sink());
    let dir = file.run_dir(RUN).expect("dir");

    let im = table_at(&dir, t_multi);
    let cm0 = column_of(&dir, im, Field::Value(0));
    let cm1 = column_of(&dir, im, Field::Value(1));
    for hour in [0, 5, 10, 47] {
        let g0 = crate::scan::column_at(&file, &dir, im, cm0, hour).expect("g0").expect("present");
        let g1 = crate::scan::column_at(&file, &dir, im, cm1, hour).expect("g1").expect("present");
        for k in 0..8usize {
            assert_eq!(g0[k], OwnedCell::Number(i64::from(hour) * 10 + k as i64));
            let exp1 = if hour < 5 { k as i64 } else { 5 + k as i64 };
            assert_eq!(g1[k], OwnedCell::Number(exp1));
        }
    }

    let ia = table_at(&dir, t_small_a);
    let ib = table_at(&dir, t_small_b);
    let ca = column_of(&dir, ia, Field::Value(0));
    let cb = column_of(&dir, ib, Field::Value(0));
    let pa = &dir.tables[ia].columns[ca].recent[0].parts[0];
    let pb = &dir.tables[ib].columns[cb].recent[0].parts[0];
    assert!(pa.slot.is_some() && pb.slot.is_some(), "small single-col tables should cross-pack");
    assert_eq!(pa.extent, pb.extent, "small single-col tables should share one Pack extent");
    assert_eq!(crate::scan::column_at(&file, &dir, ia, ca, 47).expect("sa").expect("present")[0], OwnedCell::Bytes(b"shared_country_prefix_alpha".to_vec()));
    assert_eq!(crate::scan::column_at(&file, &dir, ib, cb, 47).expect("sb").expect("present")[0], OwnedCell::Bytes(b"shared_country_prefix_beta".to_vec()));
}

#[test]
fn seek_epoch_into_matches_column_at_for_bundled_packed_and_bytes() {
    struct Collect(Vec<OwnedCell>);
    impl crate::EpochSink for Collect {
        fn begin(&mut self, _kind: ColumnKind, _first: Hour, _through: Hour, keys: usize, _changes: usize) -> Result<(), Refused> {
            self.0 = vec![OwnedCell::Absent; keys];
            Ok(())
        }
        fn snapshot(&mut self, ordinal: u32, cell: Cell<'_>) -> Result<(), Refused> {
            let at = ordinal as usize;
            if at >= self.0.len() {
                self.0.resize(at + 1, OwnedCell::Absent);
            }
            self.0[at] = cell.owned();
            Ok(())
        }
        fn part(&mut self, _after: Hour, _through: Hour, _changes: usize) -> Result<(), Refused> {
            Ok(())
        }
        fn change(&mut self, _hour: Hour, ordinal: u32, cell: Cell<'_>) -> Result<(), Refused> {
            let at = ordinal as usize;
            if at >= self.0.len() {
                self.0.resize(at + 1, OwnedCell::Absent);
            }
            self.0[at] = cell.owned();
            Ok(())
        }
        fn end(&mut self, _last: Hour) -> Result<(), Refused> {
            Ok(())
        }
    }

    let t_num = TableId::Recorded(201);
    let t_bytes = TableId::Recorded(202);
    let mut writer = FileWriter::create(Vec::new()).expect("create").with_codec(Codec::Zstd);
    let (in_i, ib_i, missing_reason) = {
        let run = writer.begin_run(RUN, start(0)).expect("open run");
        let n = run.declare(TableSpec::state(
            t_num,
            Refresh::Hourly,
            false,
            &[
                (ColumnKind::Number, Class::Hourly),
                (ColumnKind::Number, Class::Hourly),
                (ColumnKind::Number, Class::Hourly),
                (ColumnKind::Number, Class::Hourly),
            ],
        ));
        let b = run.declare(TableSpec::state(
            t_bytes,
            Refresh::Hourly,
            false,
            &[
                (ColumnKind::Bytes, Class::Hourly),
                (ColumnKind::Bytes, Class::Hourly),
                (ColumnKind::Bytes, Class::Hourly),
            ],
        ));
        let reason = StringId(0);
        (n, b, reason)
    };

    for h in 0..48i32 {
        {
            let run = writer.run(RUN).expect("open");
            let sn = run.state(in_i).expect("sn");
            for k in 0..16usize {
                let key = key_of(k);
                let alive = h >= (k as i32) && !(k % 5 == 0 && h >= 30);
                if alive {
                    let ord = sn.born(key);
                    let d1 = i64::from(h) * 100 + k as i64 * 100;
                    let d2 = i64::from(h) * i64::from(h) + k as i64;
                    let hd = if k % 3 == 0 { i64::from(h) + 1000 } else { i64::from(h) * 3 - k as i64 };
                    let c3 = if h % 7 == 0 && k % 4 == 0 {
                        Cell::Missing(missing_reason)
                    } else if h % 11 == 0 && k % 4 == 1 {
                        Cell::Unrecorded
                    } else {
                        Cell::number(i64::from(h) - k as i64)
                    };
                    sn.set(ord, 0, Cell::number(d1));
                    sn.set(ord, 1, Cell::number(d2));
                    sn.set(ord, 2, Cell::number(hd));
                    sn.set(ord, 3, c3);
                } else if h > (k as i32) {
                    let ord = sn.born(key);
                    sn.died(ord);
                }
            }
            let sb = run.state(ib_i).expect("sb");
            for k in 0..16usize {
                let key = key_of(k);
                let alive = h >= (k as i32) && !(k % 5 == 0 && h >= 30);
                if alive {
                    let ord = sb.born(key);
                    let vdict = format!("state_{}", (h + k as i32) % 4);
                    let txor = (h as u64 ^ (k as u64 * 0x1234)).to_le_bytes();
                    let mut fbm = vec![b'A'; 40];
                    fbm[10] = b'0' + (h % 10) as u8;
                    fbm[20] = b'a' + (k % 26) as u8;
                    sb.set(ord, 0, Cell::bytes(vdict.as_bytes()));
                    sb.set(ord, 1, Cell::bytes(&txor));
                    sb.set(ord, 2, Cell::bytes(&fbm));
                } else if h > (k as i32) {
                    let ord = sb.born(key);
                    sb.died(ord);
                }
            }
        }
        writer.end_hour(RUN, h).expect("end hour");
    }
    writer.finish_run(RUN).expect("finish");

    let settled = writer.settled().expect("settled");
    let input = open(writer.sink().clone());
    let image = crate::writer::cycle::layout_settled(
        &input,
        settled.from(true),
        &crate::writer::cycle::Layout {
            codec: Codec::Zstd,
            budget: 8 << 20,
            threads: 1,
            chains: &[],
            pace: &|| true,
            spent: None,
        },
    )
    .expect("layout_settled");
    writer.install(image).expect("install");
    let _ = writer.settle(&[], 0).expect("settle");

    let file = open(writer.into_sink());
    let dir = file.run_dir(RUN).expect("dir");
    for tid in [t_num, t_bytes] {
        let ti = table_at(&dir, tid);
        for ci in 0..dir.tables[ti].columns.len() {
            let epochs = epochs_of(&file, &dir, ti, ci);
            for entry in &epochs {
                windows_agree_with_the_whole_epoch(&file, entry, &[0, 1, 5, 11, 16, 29, 30, 35, 47]);
                for hour in [0, 1, 5, 11, 16, 29, 30, 35, 47] {
                    if hour < entry.first || hour > entry.last {
                        continue;
                    }
                    let expected = crate::scan::column_at(&file, &dir, ti, ci, hour).expect("column_at").expect("present");
                    let mut got = Collect(Vec::new());
                    file.seek_epoch_into(entry, crate::epoch::ALL_CHUNKS, hour, &mut got).expect("seek_epoch_into");
                    assert_eq!(got.0, expected, "mismatch for {tid:?} col {ci} at hour {hour}");
                }
            }
        }
    }
}

#[test]
fn seek_epoch_into_parallel_chunks_matches_column_at() {
    struct Collect(Vec<OwnedCell>);
    impl crate::EpochSink for Collect {
        fn begin(&mut self, _kind: ColumnKind, _first: Hour, _through: Hour, keys: usize, _changes: usize) -> Result<(), Refused> {
            self.0 = vec![OwnedCell::Absent; keys];
            Ok(())
        }
        fn snapshot(&mut self, ordinal: u32, cell: Cell<'_>) -> Result<(), Refused> {
            let at = ordinal as usize;
            if at >= self.0.len() {
                self.0.resize(at + 1, OwnedCell::Absent);
            }
            self.0[at] = cell.owned();
            Ok(())
        }
        fn part(&mut self, _after: Hour, _through: Hour, _changes: usize) -> Result<(), Refused> {
            Ok(())
        }
        fn change(&mut self, _hour: Hour, ordinal: u32, cell: Cell<'_>) -> Result<(), Refused> {
            let at = ordinal as usize;
            if at >= self.0.len() {
                self.0.resize(at + 1, OwnedCell::Absent);
            }
            self.0[at] = cell.owned();
            Ok(())
        }
        fn end(&mut self, _last: Hour) -> Result<(), Refused> {
            Ok(())
        }
    }
    let mut writer = FileWriter::create(Vec::new()).expect("create").with_codec(Codec::Zstd);
    let t_bundled = TableId::Recorded(512);
    let t_single = TableId::Recorded(513);
    let missing_reason = StringId(0);
    let (ib, is) = {
        let run = writer.begin_run(RUN, start(0)).expect("open run");
        let b = run.declare(TableSpec::state(
            t_bundled,
            Refresh::Hourly,
            false,
            &[(ColumnKind::Number, Class::Hourly), (ColumnKind::Number, Class::Hourly)],
        ));
        let s = run.declare(TableSpec::state(t_single, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly)]));
        (b, s)
    };
    const KEYS: usize = 4500;
    for h in 0..6i32 {
        {
            let run = writer.run(RUN).expect("open");
            {
                let sb = run.state(ib).expect("sb");
                for k in 0..KEYS {
                    let ord_b = sb.born(key_of(k));
                    if h == 3 && k % 17 == 0 {
                        sb.set(ord_b, 0, Cell::Absent);
                        sb.set(ord_b, 1, Cell::Missing(missing_reason));
                    } else {
                        sb.set(ord_b, 0, Cell::number(i64::from(h) * 10 + k as i64));
                        sb.set(ord_b, 1, Cell::number(i64::from(h) * i64::from(h) + (k % 13) as i64));
                    }
                }
            }
            {
                let ss = run.state(is).expect("ss");
                for k in 0..KEYS {
                    let ord_s = ss.born(key_of(k));
                    if h == 3 && k % 17 == 0 {
                        ss.set(ord_s, 0, Cell::Unrecorded);
                    } else {
                        ss.set(ord_s, 0, Cell::number(1000 + i64::from(h) * 24 + (k % 24) as i64));
                    }
                }
            }
        }
        writer.end_hour(RUN, h).expect("end hour");
    }
    writer.finish_run(RUN).expect("finish");

    let settled = writer.settled().expect("settled");
    let input = open(writer.sink().clone());
    let image = crate::writer::cycle::layout_settled(
        &input,
        settled.from(true),
        &crate::writer::cycle::Layout {
            codec: Codec::Zstd,
            budget: 8 << 20,
            threads: 2,
            chains: &[],
            pace: &|| true,
            spent: None,
        },
    )
    .expect("layout_settled");
    writer.install(image).expect("install");
    let _ = writer.settle(&[], 0).expect("settle");

    let file = open(writer.into_sink());
    let dir = file.run_dir(RUN).expect("dir");
    for tid in [t_bundled, t_single] {
        let ti = table_at(&dir, tid);
        for ci in 0..dir.tables[ti].columns.len() {
            let epochs = epochs_of(&file, &dir, ti, ci);
            for entry in &epochs {
                windows_agree_with_the_whole_epoch(&file, entry, &[0, 2, 3, 4, 5]);
                for hour in [0, 2, 3, 4, 5] {
                    if hour < entry.first || hour > entry.last {
                        continue;
                    }
                    let expected = crate::scan::column_at(&file, &dir, ti, ci, hour).expect("column_at").expect("present");
                    let mut got = Collect(Vec::new());
                    file.seek_epoch_into(entry, crate::epoch::ALL_CHUNKS, hour, &mut got).expect("seek_epoch_into");
                    assert_eq!(got.0, expected, "parallel chunk mismatch for {tid:?} col {ci} at hour {hour}");
                }
            }
        }
    }
}

#[test]
fn seek_bundle_epochs_and_unmarked_hour_delta_and_parallel_bytes_match_column_at() {
    struct Collect(Vec<OwnedCell>);
    impl crate::epoch::EpochSink for Collect {
        fn begin(&mut self, _: ColumnKind, _: Hour, _: Hour, keys: usize, _: usize) -> Result<(), Refused> {
            self.0.clear();
            self.0.resize(keys, OwnedCell::Absent);
            Ok(())
        }
        fn snapshot(&mut self, ordinal: u32, cell: Cell<'_>) -> Result<(), Refused> {
            let at = ordinal as usize;
            if at >= self.0.len() {
                self.0.resize(at + 1, OwnedCell::Absent);
            }
            self.0[at] = cell.owned();
            Ok(())
        }
        fn part(&mut self, _after: Hour, _through: Hour, _changes: usize) -> Result<(), Refused> {
            Ok(())
        }
        fn change(&mut self, _hour: Hour, ordinal: u32, cell: Cell<'_>) -> Result<(), Refused> {
            let at = ordinal as usize;
            if at >= self.0.len() {
                self.0.resize(at + 1, OwnedCell::Absent);
            }
            self.0[at] = cell.owned();
            Ok(())
        }
        fn end(&mut self, _last: Hour) -> Result<(), Refused> {
            Ok(())
        }
    }

    let mut writer = FileWriter::create(Vec::new()).expect("create").with_codec(Codec::Zstd);
    let t_bundle = TableId::Recorded(514);
    let t_hour_delta = TableId::Recorded(515);
    let t_plain_num = TableId::Recorded(516);
    let t_bytes = TableId::Recorded(517);
    let (ib, ih, ip, iby) = {
        let run = writer.begin_run(RUN, start(100)).expect("open run");
        let b = run.declare(TableSpec::state(
            t_bundle,
            Refresh::Hourly,
            false,
            &[
                (ColumnKind::Number, Class::Hourly),
                (ColumnKind::Number, Class::Hourly),
                (ColumnKind::Number, Class::Hourly),
            ],
        ));
        let h = run.declare(TableSpec::state(t_hour_delta, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly)]));
        let p = run.declare(TableSpec::state(t_plain_num, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly)]));
        let by = run.declare(TableSpec::state(t_bytes, Refresh::Hourly, false, &[(ColumnKind::Bytes, Class::Hourly)]));
        (b, h, p, by)
    };
    const KEYS: usize = 4500;
    for step in 0..6i32 {
        let h = 100 + step;
        {
            let run = writer.run(RUN).expect("open");
            {
                let sb = run.state(ib).expect("sb");
                for k in 0..KEYS {
                    let ord = sb.born(key_of(k));
                    sb.set(ord, 0, Cell::number(i64::from(h) + k as i64));
                    if (step + k as i32) % 3 == 0 {
                        sb.set(ord, 1, Cell::number(i64::from(step) * 100 + (k % 29) as i64));
                    }
                    sb.set(ord, 2, Cell::number(i64::from(step) * 7 + k as i64));
                }
            }
            {
                let sh = run.state(ih).expect("sh");
                for k in 0..KEYS {
                    let ord = sh.born(key_of(k));
                    sh.set(ord, 0, Cell::number(i64::from(h)));
                }
            }
            {
                let sp = run.state(ip).expect("sp");
                for k in 0..KEYS {
                    let ord = sp.born(key_of(k));
                    sp.set(ord, 0, Cell::number(((step * 13 + k as i32) % 250) as i64));
                }
            }
            {
                let sby = run.state(iby).expect("sby");
                for k in 0..KEYS {
                    let ord = sby.born(key_of(k));
                    let buf = [(step as u8).wrapping_add((k & 0xff) as u8), (k >> 8) as u8, (step as u8) ^ 0x5a, 7];
                    sby.set(ord, 0, Cell::bytes(&buf));
                }
            }
        }
        writer.end_hour(RUN, h).expect("end hour");
    }
    writer.finish_run(RUN).expect("finish");

    let settled = writer.settled().expect("settled");
    let input = open(writer.sink().clone());
    let image = crate::writer::cycle::layout_settled(
        &input,
        settled.from(true),
        &crate::writer::cycle::Layout {
            codec: Codec::Zstd,
            budget: 8 << 20,
            threads: 2,
            chains: &[],
            pace: &|| true,
            spent: None,
        },
    )
    .expect("layout_settled");
    writer.install(image).expect("install");
    let _ = writer.settle(&[], 0).expect("settle");

    let file = open(writer.into_sink());
    let dir = file.run_dir(RUN).expect("dir");

    {
        let ti = table_at(&dir, t_bundle);
        let e0 = epochs_of(&file, &dir, ti, 0);
        let e1 = epochs_of(&file, &dir, ti, 1);
        for (a, b) in e0.iter().zip(&e1) {
            for hour in [100, 101, 102, 103, 104, 105] {
                if hour < a.first || hour > a.last {
                    continue;
                }
                let exp0 = crate::scan::column_at(&file, &dir, ti, 0, hour).expect("col0").expect("present");
                let exp1 = crate::scan::column_at(&file, &dir, ti, 1, hour).expect("col1").expect("present");
                let mut sinks = vec![Collect(Vec::new()), Collect(Vec::new())];
                let handled = file.window_bundle_into(&[a, b], &crate::Window::at(None, hour), &mut sinks).expect("window_bundle_into");
                assert!(handled, "bundled columns should use multi-slot bundle seek");
                assert_eq!(sinks[0].0, exp0, "bundle col 0 mismatch at hour {hour}");
                assert_eq!(sinks[1].0, exp1, "bundle col 1 mismatch at hour {hour}");
            }
        }
    }

    for tid in [t_hour_delta, t_plain_num, t_bytes] {
        let ti = table_at(&dir, tid);
        let epochs = epochs_of(&file, &dir, ti, 0);
        for entry in &epochs {
            windows_agree_with_the_whole_epoch(&file, entry, &[100, 101, 102, 103, 104, 105]);
            for hour in [100, 101, 102, 103, 104, 105] {
                if hour < entry.first || hour > entry.last {
                    continue;
                }
                let expected = crate::scan::column_at(&file, &dir, ti, 0, hour).expect("column_at").expect("present");
                let mut got = Collect(Vec::new());
                file.seek_epoch_into(entry, crate::epoch::ALL_CHUNKS, hour, &mut got).expect("seek_epoch_into");
                assert_eq!(got.0, expected, "mismatch for {tid:?} at hour {hour}");
            }
        }
    }
}

struct Misshapen {
    keys: Vec<(u32, Vec<Hour>)>,
    masks: Vec<u64>,
    tails: [usize; 4],
}

impl Misshapen {
    fn sound(keys: &[(u32, &[Hour])]) -> Self {
        Self { keys: keys.iter().map(|&(step, hours)| (step, hours.to_vec())).collect(), masks: Vec::new(), tails: [0; 4] }
    }

    fn changes(&self) -> usize {
        self.keys.iter().map(|(_, hours)| hours.len()).sum()
    }

    fn head(&self, out: &mut crate::bits::Out) {
        out.varint(self.keys.len() as u64);
        for (step, hours) in &self.keys {
            out.varint(u64::from(*step));
            out.varint(hours.len() as u64);
        }
    }

    fn hours(&self, out: &mut crate::bits::Out) {
        for (_, hours) in &self.keys {
            let (mut before, mut step) = (0i64, 1i64);
            for &hour in hours {
                let next = i64::from(hour) - before;
                out.zigzag(next - step);
                (before, step) = (i64::from(hour), next);
            }
        }
    }

    fn epoch(&self, kind: ColumnKind, last: Hour) -> Vec<u8> {
        let mut chunk = crate::bits::Out::new();
        self.head(&mut chunk);
        chunk.u8(0);
        self.hours(&mut chunk);
        for value in 0..self.changes() {
            match kind {
                ColumnKind::Number => chunk.zigzag(value as i64 + 1),
                ColumnKind::Bytes => {
                    chunk.varint(0);
                    chunk.varint(0);
                    chunk.blob(&[value as u8 + 1]);
                }
            }
        }
        chunk.raw(&vec![0; self.tails[0]]);
        let mut out = crate::bits::Out::new();
        out.u8(kind.tag());
        out.zigzag(0);
        [last as u64, 2, self.changes() as u64, 3].into_iter().for_each(|number| out.varint(number));
        out.raw(&[1, 1, 2]);
        out.raw(if kind == ColumnKind::Number { &[1] } else { &[3, 0] });
        [1, self.changes() as u64, chunk.len() as u64].into_iter().for_each(|number| out.varint(number));
        out.raw(&chunk.bytes);
        out.raw(&vec![0; self.tails[1]]);
        crate::envelope::section(crate::envelope::SectionKind::Epoch, &out.bytes)
    }

    fn bundle(&self, keys: u32, ends: [Hour; 2], counts: [usize; 2]) -> Vec<u8> {
        let mut chunk = crate::bits::Out::new();
        self.head(&mut chunk);
        self.hours(&mut chunk);
        self.masks.iter().for_each(|&mask| chunk.varint(mask));
        let planes: Vec<(Vec<u8>, Vec<u8>)> = [1u64, 2]
            .into_iter()
            .filter(|bit| self.masks.iter().any(|mask| mask & bit != 0))
            .map(|bit| {
                let mut values = crate::bits::Out::new();
                self.masks.iter().filter(|&mask| mask & bit != 0).for_each(|_| values.zigzag(4));
                values.raw(&vec![0; self.tails[2]]);
                (vec![0; 1 + self.tails[3]], values.bytes)
            })
            .collect();
        planes.iter().for_each(|(states, values)| [states.len(), values.len()].into_iter().for_each(|length| chunk.varint(length as u64)));
        planes.iter().for_each(|(states, values)| [states, values].into_iter().for_each(|plane| chunk.raw(plane)));
        chunk.raw(&vec![0; self.tails[0]]);
        let mut out = crate::bits::Out::new();
        out.zigzag(0);
        [10, u64::from(keys), 2].into_iter().for_each(|number| out.varint(number));
        for (end, count) in ends.into_iter().zip(counts) {
            [end as u64, count as u64, 3].into_iter().for_each(|number| out.varint(number));
            out.u8(0);
        }
        [1, self.changes() as u64, chunk.len() as u64].into_iter().for_each(|number| out.varint(number));
        out.raw(&[1, 1, 2, 1, 1, 2]);
        out.raw(&chunk.bytes);
        out.raw(&vec![0; self.tails[1]]);
        crate::envelope::section(crate::envelope::SectionKind::Bundle, &out.bytes)
    }
}

fn entry_of(keys: u32) -> EpochEntry {
    EpochEntry { first: 0, last: 10, closed: true, keys, changes: 0, parts: Default::default() }
}

fn window_of(raw: &[u8], after: Hour, through: Hour) -> Result<Vec<(Hour, u32, OwnedCell)>, String> {
    let mut got = Windowed::default();
    crate::epoch::window_part0(raw, &entry_of(2), &crate::Window { chunks: None, only: None, after, through }, false, &mut got).map(|_| got.changes).map_err(|refused| refused.to_string())
}

fn columns_of(raw: &[u8], slots: &[u16], only: Option<&crate::RowSet>, (after, through): (Hour, Hour)) -> Result<Vec<usize>, String> {
    let mut got: Vec<Windowed> = slots.iter().map(|_| Windowed::default()).collect();
    let (entry, window) = (entry_of(2), crate::Window { chunks: None, only, after, through });
    let read = crate::bundle::window_slots_part0(raw, slots, &vec![&entry; slots.len()], &window, &vec![false; slots.len()], &mut got);
    read.map_err(|refused| refused.to_string())?.expect("a bundle");
    Ok(got.iter().map(|column| column.changes.len()).collect())
}

fn windows_of(raw: &[u8]) -> Result<Vec<usize>, String> {
    columns_of(raw, &[0, 1], None, (0, 10))
}

fn whole_of(raw: &[u8]) -> Result<(), String> {
    [0, 1].into_iter().try_for_each(|slot| {
        let mut out = Vec::new();
        crate::bundle::extract_epoch(raw, slot, &mut out)?;
        crate::epoch::Epoch::decode(&out).map(drop)
    })
    .map_err(|refused: Refused| refused.to_string())
}

#[test]
fn a_stretch_of_a_misshapen_epoch_is_refused_as_the_whole_epoch_is() {
    let refused = |got: Result<(), String>, reason: &str| assert!(got.as_ref().is_err_and(|why| why.contains(reason)), "expected {reason:?}, got {got:?}");
    for kind in [ColumnKind::Number, ColumnKind::Bytes] {
        let sound = Misshapen::sound(&[(0, &[3, 5]), (1, &[4])]);
        assert_eq!(window_of(&sound.epoch(kind, 9), 0, 9).map(|changes| changes.iter().map(|&(hour, ordinal, _)| (hour, ordinal)).collect()), Ok(vec![(3, 0), (4, 1), (5, 0)]));
        refused(window_of(&Misshapen::sound(&[(0, &[3]), (0, &[5])]).epoch(kind, 9), 0, 9).map(drop), "names duplicate keys in a chunk");
        for tail in 0..2 {
            let mut long = Misshapen::sound(&[(0, &[3, 5]), (1, &[4])]);
            long.tails[tail] = 2;
            let raw = long.epoch(kind, 9);
            refused(window_of(&raw, 0, 9).map(drop), "has 2 bytes after its end");
            refused(crate::epoch::Epoch::decode(&raw).map(drop).map_err(|refused| refused.to_string()), "has 2 bytes after its end");
        }
    }
    let shape = || Misshapen { masks: vec![3, 1], ..Misshapen::sound(&[(0, &[5]), (1, &[9])]) };
    let both = |raw: &[u8], reason: &str| {
        refused(windows_of(raw).map(drop), reason);
        refused(whole_of(raw), reason);
    };
    assert_eq!(windows_of(&shape().bundle(2, [10, 6], [2, 1])), Ok(vec![2, 1]));
    assert_eq!(whole_of(&shape().bundle(2, [10, 6], [2, 1])), Ok(()));
    both(&Misshapen { masks: vec![3, 1], ..Misshapen::sound(&[(0, &[5]), (0, &[9])]) }.bundle(2, [10, 10], [2, 1]), "names duplicate keys in a chunk");
    both(&shape().bundle(2, [7, 10], [2, 1]), "holds an event past its column span");
    both(&shape().bundle(2, [10, 10], [2, 2]), "extracted a different change count than declared");
    both(&shape().bundle(2, [10, 10], [2, 0]), "extracted a different change count than declared");
    refused(windows_of(&shape().bundle(u32::MAX, [10, 10], [2, 1])).map(drop), "differs from its directory entry");
    let some = crate::RowSet::new(vec![0]);
    for (after, through) in [(0, 1), (0, 6), (3, 5), (6, 8), (6, 6), (10, 10)] {
        for only in [None, Some(&some)] {
            refused(columns_of(&shape().bundle(2, [7, 10], [2, 1]), &[0], only, (after, through)).map(drop), "holds an event past its column span");
            refused(columns_of(&shape().bundle(2, [10, 10], [2, 0]), &[1], only, (after, through)).map(drop), "extracted a different change count than declared");
            assert!(columns_of(&shape().bundle(2, [10, 6], [2, 1]), &[0, 1], only, (after, through)).is_ok(), "a sound bundle from hour {after} to {through}");
        }
    }
    for tail in 0..4 {
        let mut long = shape();
        long.tails[tail] = 1;
        both(&long.bundle(2, [10, 10], [2, 1]), "has 1 bytes after its end");
    }
}

#[test]
fn values_many_rows_share_stay_shared_and_places_past_4_gib_are_refused() {
    use crate::bits::Out;
    const ROWS: usize = 40;
    let shared = vec![b'x'; 100 << 10];
    let mut chunk = Out::new();
    chunk.u8(64);
    chunk.pack_signed(&vec![0i64; ROWS]);
    [1, 0, shared.len() as u64].into_iter().for_each(|number| chunk.varint(number));
    chunk.raw(&shared);
    let mut snapshot = Out::new();
    snapshot.varint(1);
    snapshot.varint(chunk.len() as u64);
    snapshot.raw(&chunk.bytes);
    let mut prior = crate::epoch::decode_snapshot_into(ColumnKind::Bytes, &snapshot.bytes, ROWS, &crate::Window::at(None, 0), None, &mut Windowed::default()).expect("snapshot");
    for row in 0..ROWS as u32 - 1 {
        prior.set_bytes(row, crate::State::Value as u8, 0, Cell::Value(crate::Value::Bytes(&[row as u8]))).expect("a value");
        for held in 0..ROWS as u32 {
            let own = [held as u8];
            assert!(prior.bytes(held) == if held <= row { &own[..] } else { &shared[..] }, "row {held} after row {row} changed");
        }
        assert!(prior.weight() < 4 * shared.len(), "{} bytes held for one value of {}", prior.weight(), shared.len());
    }
    assert_eq!(crate::epoch::span_after(u32::MAX as usize - 5, 5).ok(), Some((u32::MAX - 5, 5)));
    assert!(crate::epoch::span_after(u32::MAX as usize - 5, 6).is_err_and(|refused| refused.to_string().contains("holds more than 4 GiB of values")));
}

#[test]
fn changes_far_apart_are_read_without_room_for_the_hours_between() {
    const LATE: Hour = 2_000_000_000;
    let raw = Misshapen::sound(&[(0, &[1, LATE]), (1, &[2])]).epoch(ColumnKind::Number, LATE);
    assert_eq!(window_of(&raw, 0, LATE), Ok(vec![(1, 0, OwnedCell::Number(1)), (2, 1, OwnedCell::Number(3)), (LATE, 0, OwnedCell::Number(3))]));
}

#[test]
fn every_format_since_6_opens() {
    let mut writer = FileWriter::create(Vec::new()).expect("create");
    let t_log = TableId::Recorded(610);
    let idx = {
        let run = writer.begin_run(RUN, start(0)).expect("open run");
        run.declare(TableSpec::log(
            t_log,
            &[ColumnKind::Number, ColumnKind::Bytes, ColumnKind::Number, ColumnKind::Bytes],
        ))
    };
    for hour in 0..8i32 {
        {
            let run = writer.run(RUN).expect("open");
            let log = run.log(idx).expect("log");
            let tag = format!("tag-{hour}");
            let payload = format!("payload-value-{hour}");
            log.born(
                hour as u128,
                &[
                    Cell::number(i64::from(hour) * 10),
                    Cell::bytes(tag.as_bytes()),
                    Cell::number(i64::from(hour) + 100),
                    Cell::bytes(payload.as_bytes()),
                ],
            );
        }
        writer.end_hour(RUN, hour).expect("end");
    }
    writer.finish_run(RUN).expect("finish");
    let bytes = writer.into_sink();
    assert_eq!(open(bytes.clone()).format(), FORMAT);
    for format in crate::header::MIN_FORMAT..=FORMAT {
        let mut bytes = bytes.clone();
        bytes[8..12].copy_from_slice(&format.to_le_bytes());
        let file = open(bytes);
        assert_eq!(file.format(), format);
        let dir = file.run_dir(RUN).expect("dir");
        let ti = table_at(&dir, t_log);
        let block = &dir.tables[ti].log_blocks[0];
        let full = file.log_rows(block).expect("full");
        assert_eq!(full.rows(), 8);
    }
}

#[test]
fn swar_bits_and_key_major_seeks_match_full_decode() {
    use crate::{State, Value};
    use crate::bits::{Bytes, Out, plane_all_zero, plane_count_carries};

    let mut states = [0u8; 97];
    for (i, st) in states.iter_mut().enumerate() {
        *st = match i % 13 {
            0 => State::Value as u8,
            1 => State::Missing as u8,
            2 => State::Unrecorded as u8,
            3 => State::Absent as u8,
            _ => State::Value as u8,
        };
    }
    let mut plane = vec![0u8; states.len().div_ceil(4)];
    for (i, &st) in states.iter().enumerate() {
        plane[i / 4] |= (st & 3) << ((i % 4) * 2);
    }
    for start in 0..states.len() {
        for len in 0..=(states.len() - start) {
            let expected_zero = states[start..start + len].iter().all(|&s| s == 0);
            let expected_carries = states[start..start + len].iter().filter(|&&s| (s & 2) == 0).count();
            assert_eq!(plane_all_zero(&plane, start, len), expected_zero, "plane_all_zero({start}, {len})");
            assert_eq!(plane_count_carries(&plane, start, len), expected_carries, "plane_count_carries({start}, {len})");
        }
    }

    let deltas: Vec<i64> = vec![
        0, 0, 0, 0, 0, 0, 0, 0, 1, -1, 2, -2, 63, -64, 0, 5, 1000, -999, 1, 2, 3, 4, 5, 6, 7, 8, -1, -2, -3, -4, -5, -6, -7, -8, 100_000,
    ];
    let mut out = Out::new();
    for &d in &deltas {
        out.zigzag(d);
    }
    let mut b1 = Bytes::new(&out.bytes);
    assert_eq!(b1.sum_zigzags(deltas.len()).expect("sum_zigzags"), deltas.iter().copied().sum::<i64>());
    assert_eq!(b1.remaining(), 0);

    let mut expected_d2 = 0i64;
    let mut prev_d1 = 0i64;
    for &d in &deltas {
        prev_d1 = prev_d1.wrapping_add(d);
        expected_d2 = expected_d2.wrapping_add(prev_d1);
    }
    let mut b2 = Bytes::new(&out.bytes);
    assert_eq!(b2.sum_d2_zigzags(deltas.len()).expect("sum_d2_zigzags"), (expected_d2, prev_d1));
    assert_eq!(b2.remaining(), 0);

    let hours: Vec<i64> = vec![
        101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 112, 115, 119, 124, 130, 137, 145, 154, 155, 156, 300, 301, 302, 303, 304, 305, 306, 307, 308,
    ];
    let mut h_out = Out::new();
    let mut prev_h = 100i64;
    let mut prev_hd = 1i64;
    for &h in &hours {
        let hd = h - prev_h;
        h_out.zigzag(hd - prev_hd);
        prev_h = h;
        prev_hd = hd;
    }
    for upto in [99, 100, 101, 105, 108, 112, 145, 155, 299, 300, 304, 308, 400] {
        let mut bh = Bytes::new(&h_out.bytes);
        let got = bh.count_hours_le(hours.len(), 100, 400, upto, "test", "order").expect("count_hours_le");
        let want = hours.iter().filter(|&&h| h <= upto).count() as u32;
        assert_eq!(got, want, "count_hours_le upto={upto}");
        assert_eq!(bh.remaining(), 0);
    }
    let edges = [100, 101, 105, 108, 112, 145, 155, 299, 300, 304, 308, 400];
    for (at, &after) in edges.iter().enumerate() {
        for &through in &edges[at..] {
            for from in [100, after] {
                let mut bytes = Bytes::new(&h_out.bytes);
                let mut named = Vec::new();
                let got = bytes.split_hours(hours.len(), 100, 400, after, from, through, &mut named, "test", "order").expect("split_hours");
                let within = |low: i32, high: i32| hours.iter().filter(|&&hour| i64::from(low) < hour && hour <= i64::from(high)).map(|&hour| hour as i32).collect::<Vec<i32>>();
                assert_eq!(got, (within(100, after).len() as u32, within(after, through).len() as u32), "split_hours after={after} through={through}");
                assert_eq!(named, within(from, through), "hours named from={from} through={through}");
                assert_eq!(bytes.remaining(), 0);
            }
        }
    }

    let mut writer = FileWriter::create(Vec::new()).expect("writer");
    let t_num = TableId::Recorded(200);
    let t_bytes = TableId::Recorded(201);
    {
        let run = writer.begin_run(RUN, start(500)).expect("run");
        let ti_n = run.declare(TableSpec::state(
            t_num,
            Refresh::Hourly,
            false,
            &[
                (ColumnKind::Number, Class::Hourly),
                (ColumnKind::Number, Class::Hourly),
                (ColumnKind::Number, Class::Hourly),
            ],
        ));
        let ti_b = run.declare(TableSpec::state(
            t_bytes,
            Refresh::Hourly,
            false,
            &[
                (ColumnKind::Bytes, Class::Hourly),
                (ColumnKind::Bytes, Class::Hourly),
            ],
        ));
        let s_n = run.state(ti_n).expect("state n");
        let mut ords_n = Vec::new();
        for k in 1..=48u128 {
            let o = s_n.born(k);
            ords_n.push(o);
            s_n.set(o, 0, Cell::number(k as i64 * 10));
            s_n.set(o, 1, Cell::number(k as i64 * 100));
            s_n.set(o, 2, if k % 7 == 0 { Cell::Absent } else { Cell::number(k as i64) });
        }
        let s_b = run.state(ti_b).expect("state b");
        let mut ords_b = Vec::new();
        for k in 1..=24u128 {
            let o = s_b.born(k);
            ords_b.push(o);
            let init_path: Vec<u8> = (0..10u32).flat_map(|p| (p + k as u32).to_le_bytes()).collect();
            s_b.set(o, 0, Cell::bytes(&init_path));
            s_b.set(o, 1, Cell::bytes(b"alpha"));
        }
        writer.end_hour(RUN, 500).expect("h500");

        for h in 501..=540 {
            let step = (h - 500) as i64;
            let run = writer.run(RUN).expect("run");
            let s_n = run.state(ti_n).expect("state n");
            for (i, &o) in ords_n.iter().enumerate() {
                let k = (i + 1) as i64;
                s_n.set(o, 0, Cell::number(k * 10 + step + if step % 3 == 0 { -2 } else { 1 }));
                s_n.set(o, 1, Cell::number(k * 100 + step * (k + 3)));
                if k % 7 == 0 && step % 5 == 0 {
                    s_n.set(o, 2, Cell::Absent);
                } else if k % 7 == 0 && step % 5 == 1 {
                    s_n.set(o, 2, Cell::Unrecorded);
                } else {
                    s_n.set(o, 2, Cell::number(k + step * 2));
                }
            }
            let s_b = run.state(ti_b).expect("state b");
            for (i, &o) in ords_b.iter().enumerate() {
                let k = (i + 1) as u32;
                let rem = (10usize).saturating_sub((step as usize) % 9);
                let front = (step as usize) % 9;
                let path: Vec<u8> = (front as u32..(front + rem) as u32).flat_map(|p| (p + k).to_le_bytes()).collect();
                s_b.set(o, 0, Cell::bytes(&path));
                let tag: &[u8] = match (i + step as usize) % 4 {
                    0 => b"alpha",
                    1 => b"beta",
                    2 => b"gamma",
                    _ => b"delta",
                };
                s_b.set(o, 1, Cell::bytes(tag));
            }
            writer.end_hour(RUN, h).expect("hour");
        }
    }
    writer.finish_run(RUN).expect("finish");
    let file = open(writer.into_sink());
    let dir = file.run_dir(RUN).expect("dir");

    for (tid, col_count) in [(t_num, 3usize), (t_bytes, 2usize)] {
        let ti = table_at(&dir, tid);
        for col in 1..=col_count {
            let entry = epochs_of(&file, &dir, ti, col).pop().expect("epoch");
            for hour in [500, 501, 505, 513, 520, 533, 540] {
                let mut build = crate::epoch::EpochBuild::default();
                file.seek_epoch_into(&entry, crate::epoch::ALL_CHUNKS, hour, &mut build).expect("seek_epoch_into");
                let sought = build.finish();
                let got_col = sought.column_at(hour);
                let want = crate::scan::column_at(&file, &dir, ti, col, hour).expect("column_at").expect("present");
                assert_eq!(got_col.len(), want.len());
                for k in 0..want.len() {
                    let got = match sought.cell(got_col.states[k], got_col.numbers[k]) {
                        Cell::Value(Value::Number(v)) => OwnedCell::Number(v),
                        Cell::Value(Value::Bytes(b)) => OwnedCell::Bytes(b.to_vec()),
                        Cell::Missing(r) => OwnedCell::Missing(r),
                        Cell::Unrecorded => OwnedCell::Unrecorded,
                        Cell::Absent => OwnedCell::Absent,
                    };
                    assert_eq!(got, want[k], "seek mismatch table={tid:?} col={col} hour={hour} key={k}");
                }
            }
        }
    }

    let mut out = Out::new();
    let deltas = [3i64, -2, 5, 0, -1, 4, 2, -3, 1, 7, -6, 2, 0, 0, 0, 0, 0, 0, 0, 0, 200, -150, 1];
    for &d in &deltas {
        out.zigzag(d);
    }
    let scale = 10_000i128;
    let mut b1 = Bytes::new(&out.bytes);
    let got_d1 = b1.sum_zigzags_scaled(deltas.len(), scale, "test", "overflow").expect("scaled d1");
    let want_d1: i64 = deltas.iter().map(|&d| d * 10_000).sum();
    assert_eq!(got_d1, want_d1);

    let mut b2 = Bytes::new(&out.bytes);
    let (got_d2, got_step) = b2.sum_d2_zigzags_scaled(deltas.len(), scale, "test", "overflow").expect("scaled d2");
    let mut prev = 0i64;
    let mut want_d2 = 0i64;
    for &d in &deltas {
        prev += d;
        want_d2 += prev * 10_000;
    }
    assert_eq!((got_d2, got_step), (want_d2, prev));

    let mut bad_out = Out::new();
    bad_out.zigzag(1_000_000_000_000_000i64);
    let mut b_bad = Bytes::new(&bad_out.bytes);
    assert!(b_bad.sum_zigzags_scaled(1, 10_000, "test", "overflow").is_err());
}

#[test]
fn settled_layout_splits_oversized_epoch_losslessly() {
    use crate::writer::cycle::{Layout, layout_settled};
    let huge_rule = CloseRule { r: 200, floor: 20_000, ceiling: 100_000 };
    let rules = CloseRules { hourly: huge_rule, daily: huge_rule, rare: huge_rule };
    let mut writer = FileWriter::create(Vec::new())
        .expect("create")
        .with_codec(Codec::Zstd)
        .with_rules(rules);
    let cols = [(ColumnKind::Number, Class::Hourly), (ColumnKind::Bytes, Class::Hourly)];
    let tidx = writer
        .begin_run(RUN, start(0))
        .expect("begin")
        .declare(TableSpec::state(STATE, Refresh::Hourly, false, &cols));
    let keys = 512usize;
    let total_hours = 400i32;
    let check_hours = [0, 50, 167, 168, 169, 335, 336, 337, 399];
    let mut expected_num: Vec<Vec<i64>> = Vec::new();
    let mut expected_bytes: Vec<Vec<Vec<u8>>> = Vec::new();
    let mut cur_num = vec![0i64; keys];
    let mut cur_bytes = vec![Vec::new(); keys];
    for h in 0..total_hours {
        let table = writer.run(RUN).expect("open").state(tidx).expect("state");
        for k in 0..keys {
            let ord = if h == 0 { table.born(k as u128 + 1) } else { k as u32 };
            let v = i64::from(h) * 17 + (k as i64) * 3;
            let b = format!("k{k}_h{h}").into_bytes();
            table.set(ord, 0, Cell::number(v));
            table.set(ord, 1, Cell::bytes(&b));
            cur_num[k] = v;
            cur_bytes[k] = b;
        }
        writer.end_hour(RUN, h).expect("end hour");
        if check_hours.contains(&h) {
            expected_num.push(cur_num.clone());
            expected_bytes.push(cur_bytes.clone());
        }
    }
    writer.finish_run(RUN).expect("finish");

    let before = open(writer.sink().clone());
    let dir_before = before.run_dir(RUN).expect("dir before");
    let st_before = table_at(&dir_before, STATE);
    let c0_before = column_of(&dir_before, st_before, Field::Value(0));
    assert_eq!(epochs_of(&before, &dir_before, st_before, c0_before).len(), 1, "starts as one oversized epoch");

    let image = layout_settled(
        &before,
        0,
        &Layout { codec: Codec::Zstd, budget: 8 << 20, threads: 2, chains: &[], pace: &|| true, spent: None },
    )
    .expect("layout_settled");
    writer.install(image).expect("install");
    let _ = writer.settle(&[], 0).expect("settle");

    let after = open(writer.into_sink());
    let dir_after = after.run_dir(RUN).expect("dir after");
    let st_after = table_at(&dir_after, STATE);
    let c0 = column_of(&dir_after, st_after, Field::Value(0));
    let c1 = column_of(&dir_after, st_after, Field::Value(1));
    let eps0 = epochs_of(&after, &dir_after, st_after, c0);
    let eps1 = epochs_of(&after, &dir_after, st_after, c1);
    assert!(eps0.len() >= 3, "oversized number epoch must split (got {})", eps0.len());
    assert!(eps1.len() >= 3, "oversized bytes epoch must split (got {})", eps1.len());

    for (ci, &h) in check_hours.iter().enumerate() {
        let got0 = crate::scan::column_at(&after, &dir_after, st_after, c0, h).expect("c0").expect("present");
        let got1 = crate::scan::column_at(&after, &dir_after, st_after, c1, h).expect("c1").expect("present");
        for k in 0..keys {
            assert_eq!(got0[k], OwnedCell::Number(expected_num[ci][k]), "num mismatch h={h} k={k}");
            assert_eq!(got1[k], OwnedCell::Bytes(expected_bytes[ci][k].clone()), "bytes mismatch h={h} k={k}");
        }
    }
}
