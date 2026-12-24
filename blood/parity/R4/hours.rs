use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io;
use std::sync::Arc;

use recording_format::{Capture, Class, CloseRule, CloseRules, Codec, ColumnKind, ReadAt, RecordingFile, Refresh, Revision, RunId, RunStart, StartReason, TableId, TableSpec};
use recording_writer::cycle::Cycles;
use recording_writer::{Cadence, FormTables, Forms, HourIn, HourWriter, Rebuilt, Recorded, RunBegin, Settings};
use replay_columnar::manifest::Status;
use replay_columnar::state::{Cell, Kind};
use replay_columnar::store::{Last, Store, Value};
use replay_columnar::unit::Discard;

use super::{Dice, Read, Res, Script};

const KINDS: [Kind; 17] = [
    Kind::U8, Kind::I8, Kind::U16, Kind::I16, Kind::U32, Kind::I32, Kind::U64, Kind::I64, Kind::Bool, Kind::OptionalI32, Kind::OptionalU32, Kind::OptionalI64, Kind::OptionalU64,
    Kind::Bytes, Kind::U32List, Kind::U64List, Kind::Opaque,
];

struct Saved(Vec<u8>);

impl Forms for Saved {
    fn begin_run(&mut self, _begin: &RunBegin<'_>, _tables: &mut FormTables<'_>) -> io::Result<()> {
        Ok(())
    }
    fn hour(&mut self, _hour: &HourIn<'_>, _tables: &mut FormTables<'_>) -> io::Result<()> {
        Ok(())
    }
    fn end_run(&mut self, _last: i32, _tables: &mut FormTables<'_>) -> io::Result<()> {
        Ok(())
    }
    fn save(&self) -> io::Result<Vec<u8>> {
        Ok(self.0.clone())
    }
    fn load(&mut self, saved: &[u8], _committed: &RecordingFile) -> io::Result<()> {
        if saved.is_empty() { Ok(()) } else { Err(io::Error::other("another build's forms")) }
    }
    fn is_noop(&self) -> bool {
        true
    }
}

struct Asked {
    kinds: Vec<Vec<Kind>>,
    logs: Vec<bool>,
    keeps: Vec<bool>,
    settings: Settings,
    every: u64,
    budget: u64,
}

fn asked(read: &mut Read<'_>) -> Asked {
    let mut rule = || CloseRule { r: read.num() as u32, floor: read.num() as i32, ceiling: read.num() as i32 };
    let rules = CloseRules { hourly: rule(), daily: rule(), rare: rule() };
    let cadence = Cadence { hours: read.num() as i32, bytes: read.num() };
    let (every, budget) = (read.num(), read.num());
    let mut out = Asked { kinds: Vec::new(), logs: Vec::new(), keeps: Vec::new(), settings: Settings { codec: Codec::Zstd, rules, cadence, tables: Vec::new() }, every, budget };
    for store in 0..read.num() as usize {
        let table = TableId::Recorded(read.num() as u16);
        let (is_log, tag, slot, map, keeps) = (read.u8() == 1, read.u8(), read.num() as u32, read.u8() == 1, read.u8() == 1);
        let refresh = match tag {
            0 => Refresh::Hourly,
            1 => Refresh::Daily { slot },
            2 => Refresh::Sliced,
            _ => Refresh::Static,
        };
        let kinds: Vec<Kind> = (0..read.num()).map(|_| KINDS[read.u8() as usize]).collect();
        let capture = if map { Capture::Map } else { Capture::Full };
        let held = |kind: Kind| recording_writer::spec::column_kind(kind);
        let spec = if is_log {
            TableSpec::log(table, &kinds.iter().map(|&kind| held(kind)).collect::<Vec<ColumnKind>>()).captured(capture)
        } else {
            let class = match refresh {
                Refresh::Daily { .. } => Class::Daily,
                Refresh::Static => Class::Rare,
                _ => Class::Hourly,
            };
            TableSpec::state(table, refresh, true, &kinds.iter().map(|&kind| (held(kind), class)).collect::<Vec<_>>()).slotted().captured(capture)
        };
        out.settings.tables.push(Recorded { store, spec });
        out.kinds.push(kinds);
        out.logs.push(is_log);
        out.keeps.push(keeps);
    }
    out
}

fn put(kind: Kind, tag: u8, number: i64, bytes: &[u8], call: impl FnOnce(Cell<'_>) -> io::Result<()>) -> io::Result<()> {
    let missing = tag == 2;
    match kind {
        Kind::U8 => call(Cell::U8(number as u8)),
        Kind::I8 => call(Cell::I8(number as i8)),
        Kind::U16 => call(Cell::U16(number as u16)),
        Kind::I16 => call(Cell::I16(number as i16)),
        Kind::U32 => call(Cell::U32(number as u32)),
        Kind::I32 => call(Cell::I32(number as i32)),
        Kind::U64 => call(Cell::U64(number as u64)),
        Kind::I64 => call(Cell::I64(number)),
        Kind::Bool => call(Cell::Bool(number != 0)),
        Kind::OptionalI32 => call(Cell::OptionalI32((!missing).then_some(number as i32))),
        Kind::OptionalU32 => call(Cell::OptionalU32((!missing).then_some(number as u32))),
        Kind::OptionalI64 => call(Cell::OptionalI64((!missing).then_some(number))),
        Kind::OptionalU64 => call(Cell::OptionalU64((!missing).then_some(number as u64))),
        Kind::Bytes => call(Cell::Bytes(number as u32)),
        Kind::U32List => call(Cell::U32List(&bytes.chunks_exact(4).map(|item| u32::from_le_bytes(item.try_into().unwrap_or_default())).collect::<Vec<_>>())),
        Kind::U64List => call(Cell::U64List(&bytes.chunks_exact(8).map(|item| u64::from_le_bytes(item.try_into().unwrap_or_default())).collect::<Vec<_>>())),
        Kind::Opaque => call(Cell::Opaque(bytes)),
    }
}

struct RawCell<'a> {
    tag: u8,
    number: i64,
    bytes: &'a [u8],
}

fn raw_cell<'a>(read: &mut Read<'a>) -> RawCell<'a> {
    let tag = read.u8();
    let mut cell = RawCell { tag, number: 0, bytes: &[] };
    match tag {
        0 => cell.number = read.int(),
        1 => cell.bytes = read.blob(),
        _ => {}
    }
    cell
}

fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

fn opt(value: Option<i32>) -> String {
    value.map_or("-".to_owned(), |value| value.to_string())
}

fn dump(store: &Store, asked: &Asked, all: bool, out: &mut String) {
    for table in 0..asked.kinds.len() {
        let (view, state) = (store.view(table), store.table_state(table).expect("a table"));
        let mut text = String::new();
        let _ = match view.status() {
            Status::NotRecorded => write!(text, "none"),
            Status::Complete => write!(text, "complete"),
            Status::Truncated { missing } => write!(text, "part-{missing}"),
            Status::Unavailable { reason } => write!(text, "refused-{reason}"),
        };
        let _ = write!(text, " at {} last ", opt(state.sampled_at()));
        let _ = match state.last() {
            None => write!(text, "never"),
            Some(Last::Held(read)) => write!(text, "read-{}", opt(*read)),
            Some(Last::Apart(kept, read)) => write!(text, "apart-{}-{}", opt(*read), opt(kept.sampled_at())),
        };
        if let Some(listed) = state.listed() {
            let _ = write!(text, " count {} listed {:?}", state.count().unwrap_or(0), listed.ones().collect::<Vec<_>>());
        }
        if !asked.logs[table] {
            let _ = write!(text, " view {:?}", view.view().unwrap_or(&[]));
            for slot in view.rows() {
                let _ = write!(text, "\n{slot} {:x}", view.key(slot).unwrap_or(0));
                for column in 0..asked.kinds[table].len() {
                    let _ = match view.value(column, slot) {
                        Value::Unrecorded => write!(text, " ?"),
                        Value::Missing => write!(text, " -"),
                        Value::Number(bits) => write!(text, " {}", wide(asked.kinds[table][column], bits)),
                        Value::Text(id) => write!(text, " #{id}"),
                        Value::List(bytes) => write!(text, " {bytes:?}"),
                    };
                }
            }
        }
        if all {
            let _ = writeln!(out, "table {table} {text}");
        } else {
            let _ = writeln!(out, "table {table} {:x} {}", fnv(&text), text.len());
        }
    }
}

pub fn wide(kind: Kind, bits: u64) -> i64 {
    match kind {
        Kind::U8 => i64::from(bits as u8),
        Kind::I8 => i64::from(bits as u8 as i8),
        Kind::U16 => i64::from(bits as u16),
        Kind::I16 => i64::from(bits as u16 as i16),
        Kind::U32 | Kind::OptionalU32 => i64::from(bits as u32),
        Kind::I32 | Kind::OptionalI32 => i64::from(bits as u32 as i32),
        Kind::Bool => i64::from(bits != 0),
        _ => bits as i64,
    }
}

type Out = Vec<u8>;

fn reader(sink: &Out) -> io::Result<Arc<dyn ReadAt + Send + Sync>> {
    Ok(Arc::new(sink.clone()))
}

fn fresh(asked: &Asked) -> Res<Store> {
    let mut store = Store::new(asked.kinds.clone(), asked.keeps.clone());
    store.declare_logs(&asked.logs)?;
    Ok(store)
}

fn state(saves: bool, saved: Option<Revision>, more: &[u8]) -> Vec<u8> {
    let mut out = vec![1, 0, 0, 0, 0];
    let num = |out: &mut Vec<u8>, mut value: u64| {
        while value >= 0x80 {
            out.push(value as u8 | 0x80);
            value >>= 7;
        }
        out.push(value as u8);
    };
    match (saves, saved) {
        (true, _) => out.push(1),
        (false, None) => out.push(0),
        (false, Some(revision)) => {
            out.push(2);
            num(&mut out, revision.number);
            num(&mut out, revision.length);
            out.extend_from_slice(&revision.root);
        }
    }
    out.extend_from_slice(&[0, 0]);
    num(&mut out, more.len() as u64);
    out.extend_from_slice(more);
    out.extend_from_slice(&[0, 0, 0]);
    out
}

fn floor(writer: &HourWriter<Out>, kept: u64, saved: Option<Revision>, revision: Revision) -> u64 {
    [kept, writer.facts_floor(), saved.filter(|held| *held != revision).map_or(0, |held| held.length)].into_iter().max().unwrap_or(0)
}

fn newest(sink: &Out) -> Res<Revision> {
    Ok(RecordingFile::open(Arc::new(sink.clone()) as Arc<dyn ReadAt + Send + Sync>)?.revision())
}

fn play(script: &[u8], prefix: &str, seed: u64, parts: &mut u64) -> Res<(Out, String)> {
    let mut read = Read { bytes: script, at: 0 };
    let asked = asked(&mut read);
    let mut trace = String::new();
    let cycles = |asked: &Asked| if asked.every == 0 { Cycles::off(Codec::Zstd) } else { Cycles::new(Codec::Zstd).every(asked.every).budget(asked.budget) };
    let mut beside = cycles(&asked);
    let mut writer = HourWriter::create(Vec::new(), asked.settings.clone(), Box::new(Saved(Vec::new())))?;
    writer.set_parallel_compression(false);
    let mut store = fresh(&asked)?;
    let mut hour = 0;
    let mut pins: Vec<(u32, Vec<u8>)> = Vec::new();
    let mut saved: Option<Revision> = None;
    let mut stays = 0u64;
    while read.at < script.len() {
        match read.u8() {
            1 => {
                let (run, branch) = (RunId(read.num() as u32), read.num());
                hour = read.int() as i32;
                writer.begin_run(run, branch, RunStart { first: hour, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: Some(branch), loaded: None }, None)?;
                if read.u8() == 0 {
                    store.begin_run(hour);
                    pins.clear();
                }
            }
            2 => {
                let appends: Vec<&[u8]> = (0..read.num()).map(|_| read.blob()).collect();
                store.begin_hour(hour, &appends)?;
            }
            3 => {
                let table = read.num() as usize;
                let (tag, value) = (read.u8(), read.num() as u32);
                let status = match tag {
                    0 => Status::NotRecorded,
                    1 => Status::Complete,
                    2 => Status::Truncated { missing: value },
                    _ => Status::Unavailable { reason: value },
                };
                let was_read = read.u8() == 1;
                let sampled = if was_read { Some(hour) } else { store.table_state(table).and_then(|held| held.sampled_at()) };
                store.status(table, status, was_read, sampled, read.u8() == 1)?;
            }
            4 => {
                let (table, slot, key) = (read.num() as usize, read.num(), read.key());
                let mut changes = store.table(table)?;
                let slot = if slot == 0 {
                    changes.insert(key)?
                } else {
                    changes.insert_given_at(slot as u32 - 1, key)?;
                    slot as u32 - 1
                };
                for (column, &kind) in asked.kinds[table].iter().enumerate() {
                    let cell = raw_cell(&mut read);
                    match cell.tag {
                        3 => changes.unrecord(slot, column)?,
                        4 => {}
                        _ => put(kind, cell.tag, cell.number, cell.bytes, |cell| changes.write(slot, column, cell))?,
                    }
                }
            }
            5 => {
                let (table, key, column) = (read.num() as usize, read.key(), read.num() as usize);
                let cell = raw_cell(&mut read);
                let mut changes = store.table(table)?;
                let slot = changes.slot(key).ok_or("a written key")?;
                match cell.tag {
                    3 => changes.unrecord(slot, column)?,
                    _ => put(asked.kinds[table][column], cell.tag, cell.number, cell.bytes, |cell| changes.write(slot, column, cell))?,
                }
            }
            6 => {
                let (table, key) = (read.num() as usize, read.key());
                let mut changes = store.table(table)?;
                let slot = changes.slot(key).ok_or("a deleted key")?;
                changes.delete(slot)?;
            }
            7 => {
                let table = read.num() as usize;
                let keys: Vec<u128> = (0..read.num()).map(|_| read.key()).collect();
                let mut changes = store.table(table)?;
                let mut slots = Vec::new();
                for key in keys {
                    slots.push(changes.slot(key).ok_or("a read key")?);
                }
                slots.sort_unstable();
                changes.read_rows(&slots)?;
            }
            8 => {
                let (table, key) = (read.num() as usize, read.key());
                let cells: Vec<RawCell<'_>> = asked.kinds[table].iter().map(|_| raw_cell(&mut read)).collect();
                append(&mut store, table, key, &asked.kinds[table], &cells)?;
            }
            9 => {
                let (table, first, count) = (read.num() as usize, read.num(), read.num());
                store.table(table)?.forget_run(first, count)?;
            }
            10 => {
                for table in 0..asked.kinds.len() {
                    if asked.keeps[table] {
                        store.after(table, true);
                    }
                }
                store.end_hour(&mut Discard)?;
                writer.hour(&store, hour)?;
                let _ = writeln!(trace, "hour {hour} due {}", u8::from(writer.due()));
                hour += 1;
            }
            11 | 12 => {
                let ends = script[read.at - 1] == 12;
                let saves = read.u8() == 1;
                let caller = state(saves, saved, read.blob());
                let revision = if ends { writer.finish_run(&caller)? } else { writer.commit(Some(&store), &caller)? };
                if saves {
                    saved = Some(revision);
                }
                beside.floor(floor(&writer, stays, saved, revision));
                let _ = writeln!(trace, "length {}", writer.sink().len());
                let before = beside.newest();
                if ends {
                    beside.end(&mut writer, &reader)?;
                } else {
                    beside.at_commit(&mut writer, &reader)?;
                }
                if beside.newest() != before && saved == Some(revision) {
                    saved = beside.newest();
                }
                let _ = writeln!(trace, "saved {} length {}", saved.map_or(0, |held| held.length), writer.sink().len());
                tell(&mut beside, &mut trace);
            }
            13 => {
                let how = read.u8();
                beside.stop();
                let bytes = writer.sink().clone();
                if how == 2 {
                    *parts += 1;
                    std::fs::write(format!("{prefix}{seed}.part{parts}"), &bytes)?;
                    trace.clear();
                }
                let file = RecordingFile::open(Arc::new(bytes.clone()) as Arc<dyn ReadAt + Send + Sync>)?;
                let mut kept = bytes;
                kept.truncate(file.revision().length as usize);
                let digest = kept.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3));
                let (mut again, caller) = HourWriter::resume(kept, &file, asked.settings.clone(), Box::new(Saved(Vec::new())))?;
                again.set_parallel_compression(false);
                let _ = writeln!(trace, "file {digest:x}\ntaken up {} caller {}", file.revision().number, caller.len());
                beside = cycles(&asked);
                if how == 3 {
                    stays = file.revision().length;
                }
                let revision = file.revision();
                beside.floor(floor(&again, stays, saved, revision));
                beside.taken_up(&mut again)?;
                if beside.newest().is_some() && saved == Some(revision) {
                    saved = beside.newest();
                }
                tell(&mut beside, &mut trace);
                if again.open_run().is_some() {
                    let file = RecordingFile::open(Arc::new(again.sink().clone()) as Arc<dyn ReadAt + Send + Sync>)?;
                    store = fresh(&asked)?;
                    match again.rebuild(&file, &mut store, &mut |store| pins.iter().try_for_each(|(id, text)| store.pin_string(*id, text)))? {
                        Rebuilt::Continues => {
                            dump(&store, &asked, false, &mut trace);
                            let revision = newest(again.sink())?;
                            beside.floor(floor(&again, stays, saved, revision));
                            let before = beside.newest();
                            beside.at_commit(&mut again, &reader)?;
                            if beside.newest() != before && saved == Some(revision) {
                                saved = beside.newest();
                            }
                            tell(&mut beside, &mut trace);
                        }
                        Rebuilt::Retires(_) => trace.push_str("retires\n"),
                    }
                }
                writer = again;
            }
            14 => {
                let (id, text) = (read.num() as u32, read.blob());
                store.pin_string(id, text)?;
                pins.push((id, text.to_vec()));
            }
            15 => {
                let mut again = HourWriter::create(Vec::new(), asked.settings.clone(), Box::new(Saved(vec![7; 9])))?;
                again.set_parallel_compression(false);
                writer = again;
            }
            other => return Err(format!("unknown step {other} at {}", read.at).into()),
        }
    }
    beside.stop();
    dump(&store, &asked, false, &mut trace);
    Ok((writer.into_sink(), trace))
}

fn append(store: &mut Store, table: usize, key: u128, kinds: &[Kind], cells: &[RawCell<'_>]) -> Res<()> {
    let u32s: Vec<Vec<u32>> = cells.iter().map(|cell| cell.bytes.chunks_exact(4).map(|item| u32::from_le_bytes(item.try_into().unwrap_or_default())).collect()).collect();
    let u64s: Vec<Vec<u64>> = cells.iter().map(|cell| cell.bytes.chunks_exact(8).map(|item| u64::from_le_bytes(item.try_into().unwrap_or_default())).collect()).collect();
    let mut row: Vec<Option<Cell<'_>>> = Vec::new();
    for (at, (&kind, cell)) in kinds.iter().zip(cells).enumerate() {
        let missing = cell.tag == 2;
        let number = cell.number;
        row.push(match (cell.tag, kind) {
            (3 | 4, _) => None,
            (_, Kind::U8) => Some(Cell::U8(number as u8)),
            (_, Kind::I8) => Some(Cell::I8(number as i8)),
            (_, Kind::U16) => Some(Cell::U16(number as u16)),
            (_, Kind::I16) => Some(Cell::I16(number as i16)),
            (_, Kind::U32) => Some(Cell::U32(number as u32)),
            (_, Kind::I32) => Some(Cell::I32(number as i32)),
            (_, Kind::U64) => Some(Cell::U64(number as u64)),
            (_, Kind::I64) => Some(Cell::I64(number)),
            (_, Kind::Bool) => Some(Cell::Bool(number != 0)),
            (_, Kind::OptionalI32) => Some(Cell::OptionalI32((!missing).then_some(number as i32))),
            (_, Kind::OptionalU32) => Some(Cell::OptionalU32((!missing).then_some(number as u32))),
            (_, Kind::OptionalI64) => Some(Cell::OptionalI64((!missing).then_some(number))),
            (_, Kind::OptionalU64) => Some(Cell::OptionalU64((!missing).then_some(number as u64))),
            (_, Kind::Bytes) => Some(Cell::Bytes(number as u32)),
            (_, Kind::U32List) => Some(Cell::U32List(&u32s[at])),
            (_, Kind::U64List) => Some(Cell::U64List(&u64s[at])),
            (_, Kind::Opaque) => Some(Cell::Opaque(cell.bytes)),
        });
    }
    store.table(table)?.append(key, &row)?;
    Ok(())
}

fn tell(cycles: &mut Cycles, trace: &mut String) {
    for outcome in cycles.take_outcomes() {
        let _ = writeln!(trace, "{outcome}");
    }
}

struct MadeTable {
    kinds: Vec<Kind>,
    log: bool,
    refresh: u8,
    slot: u64,
    given: u64,
    is_given: bool,
    rows: BTreeSet<u128>,
    count: u64,
    listed: BTreeSet<u64>,
    status: (u8, u64),
    busy: u64,
    size: u64,
}

fn made_cell(out: &mut Script, dice: &mut Dice, kind: Kind, texts: u64, pins: &[(u32, Vec<u8>)], new: bool, log: bool) {
    if !log && dice.one_in(12) {
        out.u8(3);
        return;
    }
    if new && dice.one_in(15) {
        out.u8(4);
        return;
    }
    let bits = match dice.below(5) {
        0 => dice.next() | dice.next() << 40,
        1 => 0,
        2 => u64::MAX - dice.below(3),
        _ => dice.below(60),
    };
    match kind {
        Kind::OptionalI32 | Kind::OptionalU32 | Kind::OptionalI64 | Kind::OptionalU64 if dice.one_in(4) => {
            out.u8(2);
        }
        Kind::Bytes => {
            if !pins.is_empty() && dice.one_in(6) {
                out.u8(0).int(i64::from(pins[dice.below(pins.len() as u64) as usize].0));
            } else if texts == 0 {
                out.u8(if log { 4 } else { 3 });
            } else {
                out.u8(0).int(dice.below(texts) as i64);
            }
        }
        Kind::U32List | Kind::U64List => {
            let width = if kind == Kind::U32List { 4 } else { 8 };
            let bytes: Vec<u8> = (0..dice.below(9)).flat_map(|_| { let mut item = vec![0; width]; item[0] = dice.next() as u8; item[width - 1] = dice.below(2) as u8; item }).collect();
            out.u8(1).blob(&bytes);
        }
        Kind::Opaque => {
            let bytes: Vec<u8> = (0..dice.below(40)).map(|_| dice.next() as u8).collect();
            out.u8(1).blob(&bytes);
        }
        _ => {
            out.u8(0).int(wide(kind, bits));
        }
    }
}

const SLICE_READS: usize = 0;
const SLICED: usize = 1;

pub fn made(seed: u64, hours: i32) -> Vec<u8> {
    let dice = &mut Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    for _ in 0..8 {
        dice.next();
    }
    let mut out = Script::default();
    for _ in 0..3 {
        let floor = 1 + dice.below(60);
        out.num(1 + dice.below(4)).num(floor).num(floor + dice.below(400));
    }
    out.num(1 + dice.below(40)).num(1000 + dice.below(60_000));
    out.num(if dice.one_in(3) { 0 } else { 20 + dice.below(100) }).num(if dice.one_in(2) { 24 << 20 } else { dice.below(100_000) });
    let count = 3 + dice.below(8);
    out.num(count);
    let slices = TableId::from(replay_data::rows::TableId::SliceReads);
    let TableId::Recorded(slices) = slices else { unreachable!() };
    let mut tables = Vec::new();
    for at in 0..count as usize {
        let log = at > 1 && dice.one_in(4);
        let refresh = match at { SLICE_READS => 0, SLICED => 2, _ => [0, 0, 1, 3][dice.below(4) as usize] };
        let kinds: Vec<Kind> = if at == SLICE_READS { vec![Kind::I32] } else { (0..1 + dice.below(7)).map(|_| KINDS[dice.below(17) as usize]).collect() };
        let table = MadeTable {
            kinds, log, refresh, slot: dice.below(30), given: 0, is_given: dice.one_in(2), rows: BTreeSet::new(), count: 0, listed: BTreeSet::new(), status: (1, 0), busy: 1 + dice.below(9),
            size: [4, 40, 1_200][dice.below(3) as usize],
        };
        out.num(if at == SLICE_READS { u64::from(slices) } else { 700 + at as u64 }).u8(u8::from(log)).u8(refresh).num(table.slot).u8(u8::from(dice.one_in(3))).u8(u8::from(!log && dice.one_in(2)));
        out.num(table.kinds.len() as u64);
        for kind in &table.kinds {
            out.u8(KINDS.iter().position(|held| held == kind).unwrap_or(0) as u8);
        }
        tables.push(table);
    }
    let mut foreign = dice.one_in(3);
    let save_every = [0, 3, 6][dice.below(3) as usize];
    if foreign {
        out.u8(15);
    }
    let mut hour = 60_000_000 + dice.below(1000) as i32;
    let mut run = 0u64;
    let mut branch = 5;
    let mut goes_on = false;
    let ends = 1 + dice.below(3);
    let mut left = ends;
    let mut texts: Vec<Vec<u8>> = Vec::new();
    let mut pins: Vec<(u32, Vec<u8>)> = Vec::new();
    while left > 0 {
        let continues = goes_on;
        goes_on = false;
        if !continues {
            branch += 1;
        }
        out.u8(1).num(run).num(branch).int(i64::from(hour)).u8(u8::from(continues));
        run += 1;
        if !continues {
            texts.clear();
            pins.clear();
            for at in 0..dice.below(3) {
                let text = format!("pinned {at}").into_bytes();
                out.u8(14).num(4_000_000_000 + at).blob(&text);
                pins.push((4_000_000_000 + at as u32, text));
            }
            for table in &mut tables {
                table.rows.clear();
                table.listed.clear();
                table.count = 0;
                table.given = 0;
                table.status = (1, 0);
            }
        }
        let first = hour;
        let long = 1 + dice.below(hours as u64) as i32;
        let commit_every = 1 + dice.below(40) as i32;
        while hour < first + long {
            let new = if hour == first { dice.below(6) } else { u64::from(dice.one_in(4)) };
            out.u8(2).num(new);
            for _ in 0..new {
                let text = if !texts.is_empty() && dice.one_in(3) { texts[dice.below(texts.len() as u64) as usize].clone() } else { format!("text {}", dice.below(400)).into_bytes() };
                out.blob(&text);
                texts.push(text);
            }
            for at in 0..tables.len() {
                table_hour(&mut out, dice, &mut tables, at, hour, first, texts.len() as u64, &pins);
            }
            out.u8(10);
            hour += 1;
            if (hour - first) % commit_every == 0 {
                out.u8(11).u8(u8::from(save_every > 0 && dice.one_in(save_every))).blob(&vec![9; dice.below(60) as usize]);
                if foreign && dice.one_in(3) {
                    foreign = false;
                    goes_on = true;
                    out.u8(13).u8(2);
                    break;
                }
                if !foreign && dice.one_in(5) {
                    out.u8(13).u8(if dice.one_in(4) { 3 } else { 1 });
                }
            }
        }
        if goes_on && !dice.one_in(4) {
            continue;
        }
        goes_on = false;
        out.u8(12).u8(u8::from(save_every > 0 && dice.one_in(3))).blob(b"the end");
        if !foreign && dice.one_in(3) {
            out.u8(13).u8(1);
        }
        left -= 1;
        hour += dice.below(3) as i32 * 40;
    }
    out.0
}

#[allow(clippy::too_many_arguments)]
fn table_hour(out: &mut Script, dice: &mut Dice, tables: &mut [MadeTable], at: usize, hour: i32, first: i32, texts: u64, pins: &[(u32, Vec<u8>)]) {
    let begins = hour == first;
    if at == SLICE_READS {
        out.u8(3).num(0).u8(1).num(0).u8(1).u8(1);
        let whole = begins || dice.one_in(12);
        for owner in 0..30u32 {
            if !begins && dice.one_in(200) {
                let key = u128::from((SLICED as u64) << 32 | u64::from(owner));
                if tables[at].rows.remove(&key) {
                    out.u8(6).num(0).key(key);
                }
                continue;
            }
            if whole || owner % 24 == hour.rem_euclid(24) as u32 {
                let key = u128::from((SLICED as u64) << 32 | u64::from(owner));
                if tables[at].rows.insert(key) {
                    out.u8(4).num(0).num(0).key(key).u8(0).int(i64::from(hour));
                } else {
                    out.u8(5).num(0).key(key).num(0).u8(0).int(i64::from(hour));
                }
            }
        }
        return;
    }
    let table = &mut tables[at];
    if !begins && !dice.one_in(table.busy) {
        if dice.one_in(10) {
            out.u8(3).num(at as u64).u8(table.status.0).num(table.status.1).u8(dice.below(2) as u8).u8(0);
        }
        return;
    }
    if table.log {
        out.u8(3).num(at as u64).u8(1).num(0).u8(1).u8(1);
        for _ in 0..if dice.one_in(30) { dice.below(300) } else { dice.below(4) } {
            out.u8(8).num(at as u64).key(u128::from(dice.next()) << dice.below(60));
            for kind in table.kinds.clone() {
                made_cell(out, dice, kind, texts, pins, false, true);
            }
            table.listed.insert(table.count);
            table.count += 1;
        }
        if table.listed.len() > 3 && dice.one_in(4) {
            let rows: Vec<u64> = table.listed.iter().copied().collect();
            let row = if dice.one_in(2) { rows[0] } else { rows[dice.below(rows.len() as u64) as usize] };
            let mut many = 1;
            while dice.one_in(2) && table.listed.contains(&(row + many)) {
                many += 1;
            }
            out.u8(9).num(at as u64).num(row).num(many);
            for gone in row..row + many {
                table.listed.remove(&gone);
            }
        }
        return;
    }
    if !begins && dice.one_in(6) {
        table.status = match dice.below(6) {
            0 | 1 => (1, 0),
            2 | 3 => (2, dice.below(4)),
            4 if texts > 0 => (3, if !pins.is_empty() && dice.one_in(3) { u64::from(pins[0].0) } else { dice.below(texts) }),
            _ => (0, 0),
        };
    }
    out.u8(3).num(at as u64).u8(table.status.0).num(table.status.1).u8(u8::from(!dice.one_in(8))).u8(1);
    let held: Vec<u128> = table.rows.iter().copied().collect();
    let mut gone = Vec::new();
    for _ in 0..if held.is_empty() || begins { 0 } else { dice.below(table.size / 20 + 2) } {
        let key = held[dice.below(held.len() as u64) as usize];
        if table.rows.remove(&key) {
            out.u8(6).num(at as u64).key(key);
            gone.push(key);
        }
    }
    let mut kept: BTreeMap<u128, ()> = BTreeMap::new();
    for &key in table.rows.iter() {
        kept.insert(key, ());
    }
    let kept: Vec<u128> = kept.into_keys().collect();
    let many = if kept.is_empty() || begins { 0 } else if dice.one_in(9) { table.size * 2 } else { table.size / 9 + 2 };
    for _ in 0..dice.below(many + 1).min(if kept.is_empty() { 0 } else { u64::MAX }) {
        let key = kept[dice.below(kept.len() as u64) as usize];
        let column = dice.below(table.kinds.len() as u64);
        if !table.rows.contains(&key) {
            continue;
        }
        out.u8(5).num(at as u64).key(key).num(column);
        made_cell(out, dice, table.kinds[column as usize], texts, pins, false, false);
        if dice.one_in(20) {
            table.rows.remove(&key);
            out.u8(6).num(at as u64).key(key);
            gone.push(key);
        }
    }
    for _ in 0..if begins { dice.below(table.size) } else { dice.below(table.size / 30 + 2) } {
        let key = match dice.below(4) {
            0 if !gone.is_empty() => gone[dice.below(gone.len() as u64) as usize],
            1 => u128::from(dice.next()) << 64 | u128::from(dice.below(1000)),
            _ => u128::from(dice.below(table.size * 3)) << 16 | at as u128,
        };
        if !table.rows.insert(key) {
            continue;
        }
        out.u8(4).num(at as u64);
        if table.is_given {
            table.given += 1 + dice.below(2);
            out.num(table.given);
        } else {
            out.num(0);
        }
        out.key(key);
        for kind in table.kinds.clone() {
            made_cell(out, dice, kind, texts, pins, !table.is_given, false);
        }
    }
    if table.status.0 == 2 {
        let read: Vec<u128> = table.rows.iter().copied().filter(|_| !dice.one_in(3)).collect();
        out.u8(7).num(at as u64).num(read.len() as u64);
        for key in read {
            out.key(key);
        }
    }
}

pub fn seeds(from: u64, to: u64, prefix: &str, hours: i32) -> Res<()> {
    for seed in from..to {
        let script = made(seed, hours);
        let mut parts = 0;
        std::fs::write(format!("{prefix}{seed}.hours"), &script)?;
        let (bytes, trace) = play(&script, prefix, seed, &mut parts).map_err(|error| io::Error::other(format!("seed {seed}: {error}")))?;
        std::fs::write(format!("{prefix}{seed}.rust"), &bytes)?;
        std::fs::write(format!("{prefix}{seed}.trace"), &trace)?;
    }
    Ok(())
}

pub fn take_up(path: &str, prefix: &str) -> Res<()> {
    let bytes = std::fs::read(path)?;
    let file = RecordingFile::open(Arc::new(bytes.clone()) as Arc<dyn ReadAt + Send + Sync>)?;
    let mut bytes = bytes;
    bytes.truncate(file.revision().length as usize);
    let held = file.root().open.first().copied().ok_or("no run goes on")?;
    let dir = file.run_dir(held.run)?;
    let mode = if dir.tables.iter().any(|table| table.spec.capture == Capture::Map) { replay_data::scope::CaptureMode::Map } else { replay_data::scope::CaptureMode::Full };
    let settings = Settings { codec: Codec::Zstd, rules: CloseRules::LIVE, cadence: Cadence::RECORDING, tables: recording_writer::recorded_tables(mode) };
    let kinds = recording_writer::spec::store_kinds();
    let logs: Vec<bool> = settings.tables.iter().map(|table| table.spec.shape == recording_format::Shape::Log).collect();
    let keeps: Vec<bool> = logs.iter().map(|log| !log).collect();
    let asked = Asked { kinds, logs, keeps, settings, every: 0, budget: 0 };
    let mut store = fresh(&asked)?;
    let mut trace = String::new();
    let mut again = HourWriter::resume(bytes, &file, asked.settings.clone(), Box::new(Saved(Vec::new())))?.0;
    again.set_parallel_compression(false);
    let pins = pins_of(&file, &dir, held.through)?;
    let mut told = Script::default();
    told.num(pins.len() as u64);
    for (id, text) in &pins {
        told.num(u64::from(*id)).blob(text);
    }
    std::fs::write(format!("{prefix}.pins"), &told.0)?;
    match again.rebuild(&file, &mut store, &mut |store| pins.iter().try_for_each(|(id, text)| store.pin_string(*id, text)))? {
        Rebuilt::Continues => trace.push_str("goes on\n"),
        Rebuilt::Retires(_) => trace.push_str("retires\n"),
    }
    dump(&store, &asked, false, &mut trace);
    again.finish_run(&state(false, None, b""))?;
    std::fs::write(format!("{prefix}.rust"), again.into_sink())?;
    std::fs::write(format!("{prefix}.trace"), &trace)?;
    Ok(())
}

fn pins_of(file: &RecordingFile, dir: &recording_format::RunDir, hour: i32) -> Res<Vec<(u32, Vec<u8>)>> {
    use recording_format::scan::column_at;
    use recording_format::{Field, OwnedCell};
    let form = file.root().forms.iter().position(|decl| decl.name == "recorder.texts").ok_or("no texts")?;
    let texts = dir.tables.iter().position(|table| table.spec.table == TableId::Carry(recording_format::FormId(form as u16))).ok_or("no texts")?;
    let keys = file.keys(&dir.tables[texts])?.keys().to_vec();
    let (alive, ids) = (column_at(file, dir, texts, 0, hour)?.unwrap_or_default(), column_at(file, dir, texts, 1, hour)?.unwrap_or_default());
    let lexicon = file.lexicon(dir)?;
    let mut pins: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
    let mut columns: BTreeMap<(usize, usize), Vec<OwnedCell>> = BTreeMap::new();
    for (row, key) in keys.iter().enumerate() {
        let (Some(OwnedCell::Number(_)), Some(&OwnedCell::Number(id))) = (alive.get(row), ids.get(row)) else { continue };
        if id < 1 << 31 {
            continue;
        }
        let (table, column, ordinal) = ((key >> 96) as u16, (key >> 64) as u16, *key as u32 as usize);
        let at = dir.tables.iter().position(|held| held.spec.table == TableId::Recorded(table)).ok_or("a text of no table")?;
        let text = if column == u16::MAX {
            match dir.tables[at].standings.at(hour) {
                Some(recording_format::Standing::Unavailable(word)) => lexicon.get(word).unwrap_or_default().as_bytes().to_vec(),
                _ => continue,
            }
        } else {
            let field = dir.tables[at].spec.column(Field::Value(column)).ok_or("a text of no column")?;
            if !columns.contains_key(&(at, field)) {
                columns.insert((at, field), column_at(file, dir, at, field, hour)?.unwrap_or_default());
            }
            match columns[&(at, field)].get(ordinal) {
                Some(OwnedCell::Bytes(bytes)) => bytes.clone(),
                _ => continue,
            }
        };
        pins.insert(id as u32, text);
    }
    Ok(pins.into_iter().collect())
}
