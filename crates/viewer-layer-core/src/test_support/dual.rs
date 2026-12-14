use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use playhead::{lane::Lane, pages::Pages};
use recording::{Choices, Clock, Limits, Line, ReadAt, Reader};
use recording_format::{Cell as Written, Class, ColumnKind, FileWriter, ReasonId, Refresh, RunId, RunStart, StartReason, Standing as WrittenStanding, TableSpec, Value as Number, cell::OPTIONAL_NONE};
use replay_columnar::{manifest::Status, state::{Cell, Kind}, store::{Store, Value}};
use replay_data::{Hour, rows::{LOGS, TableId}};

use super::host_recording::{Recording, record_schema};
use crate::playhead_host::mirror::Mirror;

pub const NONE_HERE: &str = "the game had none here";

pub struct Ticking {
    origin: Instant,
    step: Duration,
    calls: AtomicU32,
}

impl Ticking {
    pub fn new(step: Duration) -> Self {
        Self { origin: recording::Wall.now(), step, calls: AtomicU32::new(0) }
    }

    pub fn past_every_deadline(step: Duration) -> Self {
        let clock = Self::new(step);
        clock.calls.store(1, Ordering::Relaxed);
        clock
    }

    pub fn after(&self, steps: u32) -> Instant {
        self.origin + self.step * steps
    }
}

impl Clock for Ticking {
    fn now(&self) -> Instant {
        self.origin + self.step * self.calls.fetch_add(1, Ordering::Relaxed)
    }
}

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound.max(1)
    }

    pub fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Made {
    Number(i64),
    Narrow(Option<i64>),
    Wide(Option<[u8; 8]>),
    Text(u32),
    List(Vec<u8>),
    Missing,
    Unrecorded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stands {
    Complete,
    NotRecorded,
    Unavailable(u32),
    Truncated(u32),
}

enum Event {
    Stands(Stands),
    Read(Vec<u128>),
    Born(u128),
    Died(u128),
    Set(u128, usize, Made),
    Logged(u128, Vec<Option<i64>>),
}

pub fn logged_number(kind: Kind) -> bool {
    matches!(kind, Kind::U8 | Kind::I8 | Kind::U16 | Kind::I16 | Kind::U32 | Kind::I32 | Kind::U64 | Kind::I64 | Kind::Bool)
}

fn old_number(kind: Kind, value: i64) -> Cell<'static> {
    match kind {
        Kind::Bool => Cell::Bool(value != 0),
        Kind::U8 => Cell::U8(value as u8),
        Kind::I8 => Cell::I8(value as i8),
        Kind::U16 => Cell::U16(value as u16),
        Kind::I16 => Cell::I16(value as i16),
        Kind::U32 => Cell::U32(value as u32),
        Kind::I32 => Cell::I32(value as i32),
        Kind::U64 => Cell::U64(value as u64),
        _ => Cell::I64(value),
    }
}

fn made(kind: Kind, hour: u32, plain: bool, rng: &mut Rng) -> Made {
    if plain {
        return Made::Number(rng.below(2) as i64);
    }
    if kind != Kind::Bool {
        match rng.below(20) {
            0 if matches!(kind, Kind::OptionalI32 | Kind::OptionalU32 | Kind::OptionalI64 | Kind::OptionalU64) => return Made::Missing,
            1 => return Made::Unrecorded,
            _ => {}
        }
    }
    let small = rng.below(200) as i64;
    match kind {
        Kind::Bool => Made::Number(small % 2),
        Kind::U8 | Kind::U16 | Kind::U32 | Kind::U64 => Made::Number(small),
        Kind::I8 | Kind::I16 | Kind::I32 | Kind::I64 => Made::Number(small - 100),
        Kind::OptionalI32 => Made::Narrow(rng.chance(80).then_some(small - 100)),
        Kind::OptionalU32 => Made::Narrow(rng.chance(80).then_some(small)),
        Kind::OptionalI64 => Made::Wide(rng.chance(80).then_some((small - 100).to_le_bytes())),
        Kind::OptionalU64 => Made::Wide(rng.chance(80).then_some(small.to_le_bytes())),
        Kind::Bytes => Made::Text(rng.below(u64::from(hour) + 1) as u32),
        Kind::U32List => Made::List((0..rng.below(4)).flat_map(|_| (rng.below(9_000) as u32).to_le_bytes()).collect()),
        Kind::U64List => Made::List((0..rng.below(4)).flat_map(|_| rng.below(9_000).to_le_bytes()).collect()),
        Kind::Opaque => Made::List((0..rng.below(12)).map(|_| rng.below(256) as u8).collect()),
    }
}

fn write_old(store: &mut Store, table: usize, slot: u32, column: usize, kind: Kind, value: &Made) {
    let mut changes = store.table(table).unwrap();
    let wide = |held: &Option<[u8; 8]>| held.map(i64::from_le_bytes);
    let written = match (kind, value) {
        (_, Made::Missing) => return changes.put_value(slot, column, Value::Missing).unwrap(),
        (_, Made::Unrecorded) => return changes.put_value(slot, column, Value::Unrecorded).unwrap(),
        (Kind::U32List, Made::List(bytes)) => {
            let items: Vec<u32> = bytes.chunks_exact(4).map(|held| u32::from_le_bytes(held.try_into().expect("four bytes"))).collect();
            return changes.write(slot, column, Cell::U32List(&items)).unwrap();
        }
        (Kind::U64List, Made::List(bytes)) => {
            let items: Vec<u64> = bytes.chunks_exact(8).map(|held| u64::from_le_bytes(held.try_into().expect("eight bytes"))).collect();
            return changes.write(slot, column, Cell::U64List(&items)).unwrap();
        }
        (Kind::Opaque, Made::List(bytes)) => return changes.write(slot, column, Cell::Opaque(bytes)).unwrap(),
        (Kind::Bool, Made::Number(value)) => Cell::Bool(*value != 0),
        (Kind::U8, Made::Number(value)) => Cell::U8(*value as u8),
        (Kind::I8, Made::Number(value)) => Cell::I8(*value as i8),
        (Kind::U16, Made::Number(value)) => Cell::U16(*value as u16),
        (Kind::I16, Made::Number(value)) => Cell::I16(*value as i16),
        (Kind::U32, Made::Number(value)) => Cell::U32(*value as u32),
        (Kind::I32, Made::Number(value)) => Cell::I32(*value as i32),
        (Kind::U64, Made::Number(value)) => Cell::U64(*value as u64),
        (Kind::I64, Made::Number(value)) => Cell::I64(*value),
        (Kind::OptionalI32, Made::Narrow(value)) => Cell::OptionalI32(value.map(|value| value as i32)),
        (Kind::OptionalU32, Made::Narrow(value)) => Cell::OptionalU32(value.map(|value| value as u32)),
        (Kind::OptionalI64, Made::Wide(value)) => Cell::OptionalI64(wide(value)),
        (Kind::OptionalU64, Made::Wide(value)) => Cell::OptionalU64(wide(value).map(|value| value as u64)),
        (Kind::Bytes, Made::Text(id)) => Cell::Bytes(*id),
        (kind, value) => panic!("the campaign made {value:?} for a {kind:?} column"),
    };
    changes.write(slot, column, written).unwrap();
}

fn new_cell<'a>(value: &'a Made, texts: &'a [String], none: ReasonId) -> Written<'a> {
    match value {
        Made::Missing => Written::Missing(none),
        Made::Unrecorded => Written::Unrecorded,
        Made::Number(value) => Written::Value(Number::Number(*value)),
        Made::Narrow(value) => Written::Value(Number::Number(value.unwrap_or(OPTIONAL_NONE))),
        Made::Wide(Some(bytes)) => Written::Value(Number::Bytes(bytes)),
        Made::Wide(None) => Written::Value(Number::Bytes(&[])),
        Made::Text(id) => Written::Value(Number::Bytes(texts[*id as usize].as_bytes())),
        Made::List(bytes) => Written::Value(Number::Bytes(bytes)),
    }
}

fn old_status(stands: Stands) -> Status {
    match stands {
        Stands::Complete => Status::Complete,
        Stands::NotRecorded => Status::NotRecorded,
        Stands::Unavailable(reason) => Status::Unavailable { reason },
        Stands::Truncated(missing) => Status::Truncated { missing },
    }
}

pub struct Campaign {
    pub old: Arc<Recording>,
    pub bytes: Arc<Vec<u8>>,
    pub reader: Reader,
    pub line: Line,
    pub kinds: Arc<Vec<Vec<Kind>>>,
    pub tables: Vec<TableId>,
    pub hours: u32,
    pub read: BTreeMap<(TableId, Hour), BTreeSet<u128>>,
}

pub fn state_tables() -> Vec<TableId> {
    TableId::ALL.into_iter().filter(|table| !LOGS.contains(table) && !table.schema().is_empty()).collect()
}

fn events(seed: u64, tables: &[TableId], kinds: &[Vec<Kind>], hours: u32, plain: bool, truncating: bool, always_complete: bool) -> Vec<Vec<Vec<Event>>> {
    let mut rng = Rng::new(seed);
    let mut events: Vec<Vec<Vec<Event>>> = Vec::with_capacity(hours as usize);
    let mut alive: Vec<Vec<u128>> = vec![Vec::new(); tables.len()];
    let mut stands = vec![Stands::Complete; tables.len()];
    let mut next = vec![1u128; tables.len()];
    for hour in 0..hours {
        let mut this = Vec::with_capacity(tables.len());
        for (at, table) in tables.iter().enumerate() {
            let columns = &kinds[table.index()];
            let mut made_here = Vec::new();
            if LOGS.contains(table) {
                if hour == 0 {
                    made_here.push(Event::Stands(Stands::Complete));
                }
                for _ in 0..rng.below(3) {
                    let key = next[at];
                    next[at] += 1;
                    let values = columns.iter().map(|&kind| logged_number(kind).then(|| if kind == Kind::Bool { rng.below(2) as i64 } else { rng.below(100) as i64 })).collect();
                    made_here.push(Event::Logged(key, values));
                }
                this.push(made_here);
                continue;
            }
            let standing = match stands[at] {
                _ if hour == 0 || always_complete => Stands::Complete,
                Stands::Complete if rng.chance(3) => {
                    if rng.chance(50) { Stands::NotRecorded } else { Stands::Unavailable(hour) }
                }
                Stands::Complete if truncating && rng.chance(6) => Stands::Truncated(0),
                Stands::NotRecorded | Stands::Unavailable(_) | Stands::Truncated(_) if rng.chance(40) => Stands::Complete,
                held => held,
            };
            let read: Option<Vec<u128>> = matches!(standing, Stands::Truncated(_)).then(|| alive[at].iter().copied().filter(|_| rng.chance(60)).collect());
            let standing = match &read {
                Some(read) => Stands::Truncated((alive[at].len() - read.len()) as u32),
                None => standing,
            };
            if standing != stands[at] || hour == 0 {
                made_here.push(Event::Stands(standing));
                stands[at] = standing;
            }
            if let Some(read) = &read {
                made_here.push(Event::Read(read.clone()));
            }
            if matches!(standing, Stands::Complete | Stands::Truncated(_)) {
                let seen = |key: &u128| read.as_ref().is_none_or(|read| read.contains(key));
                let born = if hour == 0 { 4 + rng.below(8) } else { u64::from(rng.chance(10)) };
                let mut fresh = Vec::new();
                for _ in 0..born {
                    let revived = next[at] > 2 && rng.chance(20);
                    let key = if revived { rng.below(next[at] as u64 - 1) as u128 + 1 } else { next[at] };
                    if alive[at].contains(&key) {
                        continue;
                    }
                    next[at] = next[at].max(key + 1);
                    alive[at].push(key);
                    fresh.push(key);
                    made_here.push(Event::Born(key));
                    for (column, &kind) in columns.iter().enumerate() {
                        made_here.push(Event::Set(key, column, made(kind, hour, plain, &mut rng)));
                    }
                }
                if hour > 0 && alive[at].len() > 1 && rng.chance(8) {
                    let at_key = rng.below(alive[at].len() as u64) as usize;
                    if !fresh.contains(&alive[at][at_key]) && seen(&alive[at][at_key]) {
                        made_here.push(Event::Died(alive[at].remove(at_key)));
                    }
                }
                for &key in alive[at].iter().filter(|key| !fresh.contains(key) && seen(key)) {
                    for (column, &kind) in columns.iter().enumerate() {
                        if rng.chance(15) {
                            made_here.push(Event::Set(key, column, made(kind, hour, plain, &mut rng)));
                        }
                    }
                }
            }
            this.push(made_here);
        }
        events.push(this);
    }
    events
}

const DAILY_EPOCHS: recording_format::CloseRules = {
    let daily = recording_format::CloseRule { ceiling: 24, ..recording_format::CloseRule::START };
    recording_format::CloseRules { hourly: daily, daily, rare: daily }
};

pub fn campaign(seed: u64, tables: &[TableId], hours: u32) -> Campaign {
    written(seed, tables, hours, false, false, false)
}

pub fn plain_campaign(seed: u64, tables: &[TableId], hours: u32) -> Campaign {
    written(seed, tables, hours, true, false, false)
}

pub fn complete_campaign(seed: u64, tables: &[TableId], hours: u32) -> Campaign {
    written(seed, tables, hours, true, false, true)
}

pub fn truncating_campaign(seed: u64, tables: &[TableId], hours: u32) -> Campaign {
    written(seed, tables, hours, false, true, false)
}

pub fn plain(table: TableId) -> bool {
    let kinds = table.schema();
    !kinds.is_empty() && kinds.iter().all(|&kind| matches!(ColumnKind::of(kind), ColumnKind::Number)) && replay_recording::column_kind::columns(kinds).is_ok_and(|kinds| kinds.iter().all(|kind| matches!(kind, Kind::U8 | Kind::U16 | Kind::U32 | Kind::I32 | Kind::U64 | Kind::I64 | Kind::Bool)))
}

fn written(seed: u64, tables: &[TableId], hours: u32, plain: bool, truncating: bool, always_complete: bool) -> Campaign {
    let kinds: Vec<Vec<Kind>> = TableId::ALL.iter().map(|table| replay_recording::column_kind::columns(table.schema()).expect("the schema's kinds")).collect();
    let events = events(seed, tables, &kinds, hours, plain, truncating, always_complete);
    let mut read = BTreeMap::new();
    for (hour, then) in events.iter().enumerate() {
        for (at, events) in then.iter().enumerate() {
            let Some(mut keys) = events.iter().find_map(|event| if let Event::Read(keys) = event { Some(keys.iter().copied().collect::<BTreeSet<u128>>()) } else { None }) else { continue };
            for event in events {
                match event {
                    Event::Born(key) => {
                        keys.insert(*key);
                    }
                    Event::Died(key) => {
                        keys.remove(key);
                    }
                    _ => {}
                }
            }
            read.insert((tables[at], hour as Hour), keys);
        }
    }
    let indices: Vec<usize> = tables.iter().map(|table| table.index()).collect();
    let mut slots: Vec<BTreeMap<u128, u32>> = vec![BTreeMap::new(); tables.len()];
    let mut standing = vec![Stands::Complete; tables.len()];
    let old = record_schema(kinds.clone(), &indices, hours, |hour, index, store| {
        let at = indices.iter().position(|&held| held == index).expect("a campaign table");
        let columns = &kinds[index];
        for event in &events[hour as usize][at] {
            if let Event::Stands(stands) = event {
                standing[at] = *stands;
            }
        }
        store.status(index, old_status(standing[at]), true, None, true).unwrap();
        for event in &events[hour as usize][at] {
            match event {
                Event::Stands(_) => {}
                Event::Read(keys) => {
                    let read: Vec<u32> = keys.iter().map(|key| slots[at][key]).collect();
                    store.table(index).unwrap().read_rows(&read).unwrap();
                }
                Event::Born(key) => {
                    let slot = (0..).find(|slot| !slots[at].values().any(|held| held == slot)).expect("a free slot");
                    store.table(index).unwrap().insert_at(slot, *key).unwrap();
                    slots[at].insert(*key, slot);
                }
                Event::Died(key) => {
                    let slot = slots[at].remove(key).expect("a live key");
                    store.table(index).unwrap().delete(slot).unwrap();
                }
                Event::Set(key, column, value) => write_old(store, index, slots[at][key], *column, columns[*column], value),
                Event::Logged(key, values) => {
                    let cells: Vec<Option<Cell<'_>>> = columns.iter().zip(values).map(|(&kind, value)| value.map(|value| old_number(kind, value))).collect();
                    store.table(index).unwrap().append(*key, &cells).unwrap();
                }
            }
        }
        if matches!(standing[at], Stands::Truncated(_)) {
            store.table(index).unwrap().read_done();
        }
    });
    let texts: Vec<String> = (0..hours).map(|hour| format!("text {hour}")).collect();
    let mut writer = FileWriter::create(Vec::new()).expect("a file in memory").with_rules(DAILY_EPOCHS);
    let run = RunId(0);
    let (declared, none) = {
        let started = writer.begin_run(run, RunStart { first: 0, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: None, loaded: None }).expect("a run begins");
        let none = started.lexicon().id(NONE_HERE);
        let declared: Vec<u32> = tables
            .iter()
            .map(|table| {
                let fields: Vec<(ColumnKind, Class)> = table.schema().iter().map(|&kind| (ColumnKind::of(kind), Class::Hourly)).collect();
                if LOGS.contains(table) {
                    let logged: Vec<ColumnKind> = fields.iter().map(|&(kind, _)| kind).collect();
                    return started.declare(TableSpec::log(recording_format::TableId::from(*table), &logged));
                }
                started.declare(TableSpec::state(recording_format::TableId::from(*table), Refresh::Hourly, truncating, &fields))
            })
            .collect();
        (declared, none)
    };
    let mut live: Vec<BTreeMap<u128, u32>> = vec![BTreeMap::new(); tables.len()];
    let mut flagged: Vec<BTreeSet<u128>> = vec![BTreeSet::new(); tables.len()];
    for hour in 0..hours {
        let held = writer.run(run).expect("the run is open");
        for (at, events) in events[hour as usize].iter().enumerate() {
            let truncated = events.iter().any(|event| matches!(event, Event::Read(_)));
            if !truncated && !flagged[at].is_empty() {
                let state = held.state(declared[at]).expect("a declared table");
                for key in std::mem::take(&mut flagged[at]) {
                    state.read(live[at][&key], false);
                }
            }
            for event in events {
                let reason = match event {
                    Event::Stands(Stands::Unavailable(reason)) => Some(held.lexicon().id(&texts[*reason as usize])),
                    _ => None,
                };
                if let Some(log) = held.log(declared[at]) {
                    match event {
                        Event::Stands(_) => log.standing(WrittenStanding::Complete),
                        Event::Logged(key, values) => {
                            let cells: Vec<Written<'_>> = values.iter().map(|value| value.map_or(Written::Unrecorded, |value| Written::Value(Number::Number(value)))).collect();
                            log.born(*key, &cells);
                        }
                        Event::Born(_) | Event::Died(_) | Event::Set(..) | Event::Read(_) => panic!("a log table is only appended"),
                    }
                    continue;
                }
                let state = held.state(declared[at]).expect("a declared table");
                match event {
                    Event::Stands(Stands::Complete) => state.standing(WrittenStanding::Complete),
                    Event::Stands(Stands::NotRecorded) => state.standing(WrittenStanding::NotRecorded(none)),
                    Event::Stands(Stands::Unavailable(_)) => state.standing(WrittenStanding::Unavailable(reason.expect("a named reason"))),
                    Event::Stands(Stands::Truncated(missing)) => state.standing(WrittenStanding::Truncated { missing: *missing }),
                    Event::Read(keys) => {
                        for key in flagged[at].iter().filter(|key| !keys.contains(key)) {
                            state.read(live[at][key], false);
                        }
                        for key in keys {
                            state.read(live[at][key], true);
                        }
                        flagged[at] = keys.iter().copied().collect();
                    }
                    Event::Born(key) => {
                        let ordinal = state.born(*key);
                        live[at].insert(*key, ordinal);
                        if truncated {
                            state.read(ordinal, true);
                            flagged[at].insert(*key);
                        }
                    }
                    Event::Died(key) => {
                        flagged[at].remove(key);
                        state.died(live[at].remove(key).expect("a live key"));
                    }
                    Event::Set(key, column, value) => state.set(live[at][key], *column as u16, new_cell(value, &texts, none)),
                    Event::Logged(..) => panic!("a state table is never appended"),
                }
            }
        }
        writer.end_hour(run, hour as Hour).expect("an hour ends");
        if hour % 50 == 49 {
            writer.commit().expect("a commit");
        }
    }
    writer.finish_run(run).expect("the run finishes");
    let bytes = Arc::new(writer.into_sink());
    let reader = Reader::open(Arc::clone(&bytes) as Arc<dyn ReadAt + Send + Sync>, Limits::ASSIGNED).expect("the reader opens the campaign");
    let line = reader.line(0, &Choices::default()).expect("the campaign's one line");
    Campaign { old, bytes, reader, line, kinds: Arc::new(kinds), tables: tables.to_vec(), hours, read }
}

fn write_run<S: recording_format::Sink>(writer: &mut FileWriter<S>, run: RunId, start: RunStart, tables: &[TableId], events: &[Vec<Vec<Event>>], texts: &[String]) {
    let first = start.first;
    let (declared, none) = {
        let started = writer.begin_run(run, start).expect("a run begins");
        let none = started.lexicon().id(NONE_HERE);
        let declared: Vec<u32> = tables
            .iter()
            .map(|table| {
                let fields: Vec<(ColumnKind, Class)> = table.schema().iter().map(|&kind| (ColumnKind::of(kind), Class::Hourly)).collect();
                started.declare(TableSpec::state(recording_format::TableId::from(*table), Refresh::Hourly, false, &fields))
            })
            .collect();
        (declared, none)
    };
    let mut live: Vec<BTreeMap<u128, u32>> = vec![BTreeMap::new(); tables.len()];
    for (offset, made_then) in events.iter().enumerate() {
        let hour = first + offset as Hour;
        let held = writer.run(run).expect("the run is open");
        for (at, events) in made_then.iter().enumerate() {
            for event in events {
                let reason = match event {
                    Event::Stands(Stands::Unavailable(reason)) => Some(held.lexicon().id(&texts[*reason as usize])),
                    _ => None,
                };
                let state = held.state(declared[at]).expect("a declared table");
                match event {
                    Event::Stands(Stands::Complete) => state.standing(WrittenStanding::Complete),
                    Event::Stands(Stands::NotRecorded) => state.standing(WrittenStanding::NotRecorded(none)),
                    Event::Stands(Stands::Unavailable(_)) => state.standing(WrittenStanding::Unavailable(reason.expect("a named reason"))),
                    Event::Born(key) => {
                        live[at].insert(*key, state.born(*key));
                    }
                    Event::Died(key) => state.died(live[at].remove(key).expect("a live key")),
                    Event::Set(key, column, value) => state.set(live[at][key], *column as u16, new_cell(value, texts, none)),
                    Event::Stands(Stands::Truncated(_)) | Event::Read(_) => panic!("two runs are written without truncated tables"),
                    Event::Logged(..) => panic!("two runs are written without log tables"),
                }
            }
        }
        writer.end_hour(run, hour).expect("an hour ends");
        if offset % 50 == 49 {
            writer.commit().expect("a commit");
        }
    }
    writer.finish_run(run).expect("the run finishes");
}

pub struct Runs {
    pub reader: Reader,
    pub line: Line,
    pub kinds: Arc<Vec<Vec<Kind>>>,
    pub tables: Vec<TableId>,
    pub hours: Vec<Hour>,
}

pub fn sized(table: TableId, keys: u32, hours: u32, changes: u32) -> (Reader, Line, Arc<Vec<Vec<Kind>>>) {
    let kinds: Vec<Vec<Kind>> = TableId::ALL.iter().map(|table| replay_recording::column_kind::columns(table.schema()).expect("the schema's kinds")).collect();
    let mut writer = FileWriter::create(Vec::new()).expect("a file in memory");
    let run = RunId(0);
    let declared = {
        let started = writer.begin_run(run, RunStart { first: 0, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: None, loaded: None }).expect("a run begins");
        let fields: Vec<(ColumnKind, Class)> = table.schema().iter().map(|&kind| (ColumnKind::of(kind), Class::Hourly)).collect();
        started.declare(TableSpec::state(recording_format::TableId::from(table), Refresh::Hourly, false, &fields))
    };
    let width = u16::try_from(table.schema().len()).expect("a table's width");
    let (mut ordinals, mut held) = (Vec::with_capacity(keys as usize), vec![0i64; keys as usize]);
    for hour in 0..hours {
        let state = writer.run(run).expect("the run is open").state(declared).expect("the declared table");
        if hour == 0 {
            state.standing(WrittenStanding::Complete);
            for key in 0..keys {
                let ordinal = state.born(u128::from(key) + 1);
                for column in 0..width {
                    state.set(ordinal, column, Written::Value(Number::Number(0)));
                }
                ordinals.push(ordinal);
            }
        } else {
            for at in 0..changes {
                let index = ((hour * changes + at) % keys) as usize;
                held[index] = 1 - held[index];
                state.set(ordinals[index], 0, Written::Value(Number::Number(held[index])));
            }
        }
        writer.end_hour(run, hour as Hour).expect("an hour ends");
        if hour % 50 == 49 {
            writer.commit().expect("a commit");
        }
    }
    writer.finish_run(run).expect("the run finishes");
    let reader = Reader::open(Arc::new(writer.into_sink()) as Arc<dyn ReadAt + Send + Sync>, Limits::ASSIGNED).expect("the reader opens the campaign");
    let line = reader.line(0, &Choices::default()).expect("the campaign's one line");
    (reader, line, Arc::new(kinds))
}

pub fn two_runs(seed: u64, tables: &[TableId], hours: u32, second: Hour) -> Runs {
    loaded_runs(seed, tables, hours, second, Some(second))
}

pub fn loaded_runs(seed: u64, tables: &[TableId], hours: u32, second: Hour, loaded: Option<Hour>) -> Runs {
    let kinds: Vec<Vec<Kind>> = TableId::ALL.iter().map(|table| replay_recording::column_kind::columns(table.schema()).expect("the schema's kinds")).collect();
    let texts: Vec<String> = (0..hours).map(|hour| format!("text {hour}")).collect();
    let mut writer = FileWriter::create(Vec::new()).expect("a file in memory").with_rules(DAILY_EPOCHS);
    write_run(&mut writer, RunId(0), RunStart { first: 0, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: None, loaded: None }, tables, &events(seed, tables, &kinds, hours, false, false, false), &texts);
    let join = recording_format::Join { parent: RunId(0), hour: second, evidence: recording_format::Evidence::Only, carried: false };
    write_run(&mut writer, RunId(1), RunStart { first: second, reason: StartReason::Load, join: Some(join), candidates: Vec::new(), branch: None, loaded }, tables, &events(seed + 1, tables, &kinds, hours, false, false, false), &texts);
    let bytes = Arc::new(writer.into_sink());
    let reader = Reader::open(bytes as Arc<dyn ReadAt + Send + Sync>, Limits::ASSIGNED).expect("the reader opens the two runs");
    let line = reader.line(1, &Choices::default()).expect("the line through the second run");
    let hours = line.stretches.iter().flat_map(|stretch| stretch.first..=stretch.last).collect();
    Runs { reader, line, kinds: Arc::new(kinds), tables: tables.to_vec(), hours }
}

impl Campaign {
    pub fn clocked(&self, clock: Arc<dyn Clock>) -> (Reader, Line) {
        let reader = Reader::open_clocked(Arc::clone(&self.bytes) as Arc<dyn ReadAt + Send + Sync>, Limits::ASSIGNED, clock).expect("the reader opens the campaign");
        let line = reader.line(0, &Choices::default()).expect("the campaign's one line");
        (reader, line)
    }

    pub fn old_mirror(&self, table: TableId, columns: &[usize], keyed: bool, hour: Hour) -> Mirror {
        let pages: Arc<dyn Pages> = Arc::clone(&self.old) as Arc<dyn Pages>;
        let mut lane = Lane::new(Arc::clone(&pages), 0, table.index(), columns, keyed).expect("a lane of the old recording");
        lane.seek(hour).expect("the old recording seeks");
        let mut mirror = Mirror::rebuild(&lane, columns);
        if let Some(log) = lane.log() {
            let wanted = playhead::lane::log::Wanted { run: lane.run(), table: lane.table(), ordinals: log.live().ones().collect(), columns: columns.to_vec() };
            mirror.put_listed(&playhead::lane::log::rows(&*pages, &wanted).expect("the old log's listed rows"));
        }
        mirror
    }

    pub fn old_read(&self, table: TableId, hour: Hour) -> Option<BTreeSet<u128>> {
        let pages: Arc<dyn Pages> = Arc::clone(&self.old) as Arc<dyn Pages>;
        let mut lane = Lane::new(pages, 0, table.index(), &[], true).expect("a lane of the old recording");
        lane.seek(hour).expect("the old recording seeks");
        lane.read_rows().map(|slots| slots.iter().filter_map(|&slot| lane.cells().key(slot)).collect())
    }
}
