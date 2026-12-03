use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io;
use std::ops::{Range, RangeInclusive};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use recording_format::{Codec, Extent};
use replay_data::scope::CaptureMode;

use crate::clock::Clock;
use crate::plane::{ABSENT, MISSING, Plane, UNRECORDED};
use crate::source::{
    Amendment, Changes, Chunks, Epoch, EpochEntry, EpochPart, Lexicon, LogRows, Marks, Parent, Refresh, RunInfo, Segment, Source, SummaryBlock, SummaryEntry, TableInfo, YEAR, YearPage,
    state_fields,
};
use recording_format::{LEVELS, State, bucket_hours};
use crate::{
    Carry, Cell, ColumnId, NONE_REASON, Evidence, Facts, Field, FormId, Generation, Hour, Key, Kind, LogRow, Revision, RunId, Scalar, Standing, StringId, Summary, TableId,
};

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, bound: u64) -> u64 {
        if bound == 0 { 0 } else { self.next() % bound }
    }

    pub fn chance(&mut self, per_mille: u64) -> bool {
        self.below(1000) < per_mille
    }

    pub fn hour(&mut self, low: Hour, high: Hour) -> Hour {
        if high <= low { low } else { low + self.below((high - low + 1) as u64) as Hour }
    }
}

pub const STATE: TableId = TableId::Recorded(u16::MAX - 1);
pub const LOG: TableId = TableId::Recorded(u16::MAX - 2);
pub const TOTALS: FormId = FormId(1);
pub const SPANS: FormId = FormId(2);
pub const SEEDED: FormId = FormId(3);
pub const UNSEEDED: FormId = FormId(4);
pub const NOT_SEEDED: &str = "the fold could not take up the branch's state";
pub const STATE_KINDS: [Kind; 5] = [Kind::I32, Kind::U8, Kind::Bytes, Kind::OptionalI32, Kind::U32];
pub const OWNER: u16 = 4;
pub const TOTAL_KINDS: [Kind; 2] = [Kind::I64, Kind::U8];
pub const SPAN_KINDS: [Kind; 3] = [Kind::I32, Kind::Bool, Kind::U16];
pub const LOG_KINDS: [Kind; 2] = [Kind::I32, Kind::U8];

pub fn column(table: TableId, field: Field) -> ColumnId {
    ColumnId { table, field }
}

pub struct TableTruth {
    pub kinds: Vec<Kind>,
    pub keys: Vec<Key>,
    pub points: HashMap<Field, Vec<Vec<(Hour, Cell<'static>)>>>,
    pub standing: Vec<(Hour, Standing)>,
    pub truncatable: bool,
}

impl TableTruth {
    pub fn cell(&self, field: Field, ordinal: usize, hour: Hour) -> Cell<'static> {
        let Some(points) = self.points.get(&field).and_then(|per| per.get(ordinal)) else { return Cell::Absent };
        let at = points.partition_point(|(held, _)| *held <= hour);
        at.checked_sub(1).map_or(Cell::Absent, |at| points[at].1.clone())
    }

    pub fn alive(&self, ordinal: usize, hour: Hour) -> bool {
        matches!(self.cell(Field::Alive, ordinal, hour), Cell::Value(_))
    }

    pub fn ordinal(&self, key: Key) -> Option<usize> {
        self.keys.iter().position(|&held| held == key)
    }

    pub fn standing_at(&self, hour: Hour) -> Standing {
        let at = self.standing.partition_point(|(from, _)| *from <= hour);
        at.checked_sub(1).map_or(Standing::Complete, |at| self.standing[at].1.clone())
    }

    pub fn seen(&self, field: Field, cell: Cell<'static>, ordinal: usize, hour: Hour) -> Cell<'static> {
        let _ = field;
        if matches!(self.standing_at(hour), Standing::Truncated { .. })
            && self.truncatable
            && !matches!(cell, Cell::Absent)
            && !matches!(self.cell(Field::Read, ordinal, hour), Cell::Value(Scalar::Bool(true)))
        {
            return Cell::Unrecorded;
        }
        cell
    }
}

pub struct LogTruth {
    pub columns: usize,
    pub rows: Vec<LogRow>,
    pub cells: Vec<Cell<'static>>,
    pub amendments: Vec<Amendment>,
    pub standing: Vec<(Hour, Standing)>,
}

impl LogTruth {
    pub fn standing_at(&self, hour: Hour) -> Standing {
        let at = self.standing.partition_point(|(from, _)| *from <= hour);
        at.checked_sub(1).map_or(Standing::Complete, |at| self.standing[at].1.clone())
    }

    pub fn appended(&self, hour: Hour) -> Vec<(LogRow, Vec<Cell<'static>>)> {
        self.rows
            .iter()
            .filter(|row| row.born == hour)
            .map(|row| {
                let at = row.row as usize * self.columns;
                let mut cells = self.cells[at..at + self.columns].to_vec();
                for amendment in self.amendments.iter().filter(|amendment| amendment.row == row.row && amendment.hour <= hour) {
                    cells[usize::from(amendment.column)] = amendment.cell.clone();
                }
                (*row, cells)
            })
            .collect()
    }
}

pub struct RunTruth {
    pub info: RunInfo,
    pub tables: HashMap<TableId, TableTruth>,
    pub log: LogTruth,
}

pub struct World {
    pub runs: Vec<RunTruth>,
}

impl World {
    pub fn run(&self, run: RunId) -> &RunTruth {
        self.runs.iter().find(|held| held.info.id == run).expect("a generated run")
    }

    pub fn table(&self, run: RunId, table: TableId) -> &TableTruth {
        &self.run(run).tables[&table]
    }
}

pub struct RunPlan {
    pub first: Hour,
    pub last: Hour,
    pub parent: Option<(u32, Hour, bool)>,
    pub hole: Option<(Hour, Hour)>,
}

fn random_scalar(rng: &mut Rng, kind: Kind, tiny: bool) -> Scalar<'static> {
    if tiny {
        return match kind {
            Kind::I8 | Kind::I16 | Kind::I32 | Kind::I64 => Scalar::Int(rng.below(2) as i64),
            Kind::Bool => Scalar::Bool(rng.below(2) == 1),
            _ => Scalar::Uint(rng.below(2)),
        };
    }
    match kind {
        Kind::I32 => Scalar::Int(rng.below(2001) as i64 - 1000),
        Kind::I64 => Scalar::Int(rng.below(1_000_000) as i64 - 500_000),
        Kind::U8 => Scalar::Uint(rng.below(256)),
        Kind::U16 => Scalar::Uint(rng.below(65_536)),
        Kind::U32 => Scalar::Uint(rng.below(4)),
        Kind::Bool => Scalar::Bool(rng.below(2) == 1),
        Kind::OptionalI32 => Scalar::Int(rng.below(101) as i64 - 50),
        Kind::Bytes => Scalar::Bytes(Cow::Owned((0..rng.below(7)).map(|_| rng.below(256) as u8).collect())),
        _ => Scalar::Uint(rng.below(2)),
    }
}

fn random_cell(rng: &mut Rng, kind: Kind, plain: bool, tiny: bool) -> Cell<'static> {
    if kind == Kind::OptionalI32 && !tiny && rng.below(4) == 0 {
        return Cell::Missing(NONE_REASON);
    }
    if !plain {
        let roll = rng.below(100);
        if roll < 8 {
            return Cell::Missing(StringId(1 + rng.below(3) as u32));
        }
        if roll < 12 {
            return Cell::Unrecorded;
        }
    }
    Cell::Value(random_scalar(rng, kind, tiny))
}

fn push(points: &mut Vec<(Hour, Cell<'static>)>, hour: Hour, cell: Cell<'static>) {
    if points.last().is_some_and(|(_, held)| *held == cell) {
        return;
    }
    if points.last().is_some_and(|(held, _)| *held == hour) {
        points.pop();
    }
    points.push((hour, cell));
}

pub struct Shape<'a> {
    pub kinds: &'a [Kind],
    pub keys: usize,
    pub owner: Option<u16>,
    pub truncatable: bool,
    pub plain: bool,
    pub tiny: bool,
    pub churn: u64,
}

pub fn generate_table(rng: &mut Rng, first: Hour, last: Hour, shape: &Shape<'_>) -> TableTruth {
    let mut births: Vec<Hour> = (0..shape.keys).map(|at| if at < shape.keys / 2 { first } else { rng.hour(first + 1, last) }).collect();
    births.sort_unstable();
    let mut order: Vec<usize> = (0..shape.keys).collect();
    for at in (1..order.len()).rev() {
        order.swap(at, rng.below(at as u64 + 1) as usize);
    }
    let keys: Vec<Key> = order.iter().map(|&at| 1_000 + at as Key * 7_919).collect();
    let mut fields: Vec<Field> = vec![Field::Alive];
    fields.extend((0..shape.kinds.len() as u16).map(Field::Value));
    if shape.truncatable {
        fields.push(Field::Read);
    }
    let mut points: HashMap<Field, Vec<Vec<(Hour, Cell<'static>)>>> = fields.iter().map(|&field| (field, vec![Vec::new(); shape.keys])).collect();
    let mut alive = vec![false; shape.keys];
    for hour in first..=last {
        for ordinal in 0..shape.keys {
            if births[ordinal] > hour {
                continue;
            }
            let never = points[&Field::Alive][ordinal].is_empty();
            let born = (never && births[ordinal] == hour) || (!never && !alive[ordinal] && rng.chance(10));
            if born {
                alive[ordinal] = true;
                push(&mut points.get_mut(&Field::Alive).expect("alive")[ordinal], hour, Cell::Value(Scalar::Int(i64::from(hour))));
                for (at, &kind) in shape.kinds.iter().enumerate() {
                    let plain = shape.plain || Some(at as u16) == shape.owner;
                    let cell = random_cell(rng, kind, plain, shape.tiny);
                    push(&mut points.get_mut(&Field::Value(at as u16)).expect("value")[ordinal], hour, cell);
                }
                if shape.truncatable {
                    push(&mut points.get_mut(&Field::Read).expect("read")[ordinal], hour, Cell::Value(Scalar::Bool(true)));
                }
                continue;
            }
            if !alive[ordinal] {
                continue;
            }
            if rng.chance(4) {
                alive[ordinal] = false;
                for field in &fields {
                    push(&mut points.get_mut(field).expect("field")[ordinal], hour, Cell::Absent);
                }
                continue;
            }
            for (at, &kind) in shape.kinds.iter().enumerate() {
                if rng.chance(shape.churn) {
                    let plain = shape.plain || Some(at as u16) == shape.owner;
                    let cell = random_cell(rng, kind, plain, shape.tiny);
                    push(&mut points.get_mut(&Field::Value(at as u16)).expect("value")[ordinal], hour, cell);
                }
            }
            if shape.truncatable && rng.chance(20) {
                let now = !matches!(points[&Field::Read][ordinal].last(), Some((_, Cell::Value(Scalar::Bool(true)))));
                push(&mut points.get_mut(&Field::Read).expect("read")[ordinal], hour, Cell::Value(Scalar::Bool(now)));
            }
        }
    }
    let mut standing = Vec::new();
    if last - first > 300 {
        let third = first + (last - first) / 3;
        if shape.truncatable {
            standing.push((third, Standing::Truncated { missing: 2 }));
        }
        standing.push((third + 40, Standing::NotRecorded(Arc::from("not recorded in this stretch"))));
        standing.push((third + 70, Standing::Unavailable(Arc::from("the game had no such list"))));
        standing.push((third + 90, Standing::Complete));
    }
    TableTruth { kinds: shape.kinds.to_vec(), keys, points, standing, truncatable: shape.truncatable }
}

fn entry_of(changes: &mut Changes, kind: Kind, hour: Hour, ordinal: u32, cell: &Cell<'static>) {
    match cell {
        Cell::Value(scalar) => match scalar {
            Scalar::Int(value) => changes.push_value(hour, ordinal, *value as u64 & width_mask(kind)),
            Scalar::Uint(value) => changes.push_value(hour, ordinal, *value),
            Scalar::Bool(value) => changes.push_value(hour, ordinal, u64::from(*value)),
            Scalar::Bytes(bytes) => changes.push_bytes(hour, ordinal, bytes),
        },
        Cell::Missing(reason) => changes.push_state(hour, ordinal, MISSING, reason.0),
        Cell::Unrecorded => changes.push_state(hour, ordinal, UNRECORDED, 0),
        Cell::Absent => changes.push_state(hour, ordinal, ABSENT, 0),
    }
}

fn width_mask(kind: Kind) -> u64 {
    match kind {
        Kind::OptionalI32 | Kind::I32 => u64::from(u32::MAX),
        _ => u64::MAX,
    }
}

pub fn encode(points: &[Vec<(Hour, Cell<'static>)>], kind: Kind, first: Hour, last: Hour, r: usize, ceiling: Hour) -> Vec<Epoch> {
    let mut all: Vec<(Hour, u32, &Cell<'static>)> = points.iter().enumerate().flat_map(|(ordinal, list)| list.iter().map(move |(hour, cell)| (*hour, ordinal as u32, cell))).collect();
    all.sort_unstable_by_key(|&(hour, ordinal, _)| (hour, ordinal));
    let mut current = Plane::new(kind);
    let mut epochs = Vec::new();
    let mut next = 0;
    let mut opened = first;
    let mut snapshot: Option<Plane> = None;
    let mut run = Changes::new(kind);
    for hour in first..=last {
        let mut hourly = Changes::new(kind);
        while next < all.len() && all[next].0 == hour {
            let (_, ordinal, cell) = all[next];
            entry_of(&mut hourly, kind, hour, ordinal, cell);
            next += 1;
        }
        current.apply(&hourly, 0..hourly.len());
        if snapshot.is_none() {
            snapshot = Some(current.clone());
        } else {
            for at in 0..hourly.len() {
                let ordinal = hourly.ordinals[at];
                let cell = cell_of(&hourly, kind, at);
                entry_of(&mut run, kind, hour, ordinal, &cell);
            }
        }
        let live = current.states.iter().filter(|&&state| state != ABSENT).count().max(1);
        if run.len() >= r * live || hour - opened + 1 >= ceiling || hour == last {
            epochs.push(Epoch { first: opened, last: hour, snapshot: snapshot.take().expect("an open epoch"), changes: std::mem::replace(&mut run, Changes::new(kind)) });
            opened = hour + 1;
        }
    }
    epochs
}

fn cell_of(changes: &Changes, kind: Kind, at: usize) -> Cell<'static> {
    changes.cell(kind, at).into_owned()
}

pub struct Ticks {
    base: Instant,
    micros: AtomicU64,
}

impl Ticks {
    pub fn new() -> Arc<Self> {
        Arc::new(Self { base: crate::clock::Wall.now(), micros: AtomicU64::new(0) })
    }

    pub fn advance(&self, micros: u64) {
        self.micros.fetch_add(micros, Ordering::SeqCst);
    }

    pub fn after(&self, micros: u64) -> Instant {
        self.now() + Duration::from_micros(micros)
    }
}

impl Clock for Ticks {
    fn now(&self) -> Instant {
        self.base + Duration::from_micros(self.micros.load(Ordering::SeqCst))
    }
}

pub struct Memory {
    pub world: Arc<World>,
    runs: Vec<RunInfo>,
    epochs: HashMap<(RunId, ColumnId), Vec<Epoch>>,
    pages: HashMap<(RunId, ColumnId, u32), YearPage>,
    lexicons: HashMap<RunId, Lexicon>,
    summaries: HashMap<(RunId, TableId, u8), SummaryBlock>,
    facts: Facts,
    pub decodes: AtomicUsize,
    pub ticks: Option<(Arc<Ticks>, u64)>,
    pub cancel: Option<(usize, Generation, u64)>,
    pub marks: Option<HashMap<RunId, Marks>>,
    pub decoded_on: Mutex<HashSet<ThreadId>>,
}

pub struct Built {
    pub world: Arc<World>,
    pub memory: Memory,
}

fn info(table: TableId, title: &str, truth: &TableTruth, owner: Option<u16>, carry: Carry, added: Vec<u16>, years: u32, capture: CaptureMode) -> TableInfo {
    TableInfo {
        table,
        title: Arc::from(title),
        kinds: truth.kinds.clone(),
        fields: state_fields(truth.truncatable, truth.kinds.len()),
        owner,
        log: false,
        truncatable: truth.truncatable,
        capture,
        carry,
        added,
        refresh: Refresh::Hourly,
        standing: truth.standing.clone(),
        summaries: Vec::new(),
        years,
        refused: None,
    }
}

pub fn summarised(kind: Kind) -> bool {
    !matches!(kind, Kind::Bytes | Kind::Opaque | Kind::U32List | Kind::U64List | Kind::OptionalI64 | Kind::OptionalU64)
}

pub fn number_of(scalar: &Scalar<'_>) -> i64 {
    match scalar {
        Scalar::Int(value) => *value,
        Scalar::Uint(value) => *value as i64,
        Scalar::Bool(value) => i64::from(*value),
        Scalar::Bytes(_) => 0,
    }
}

pub fn observe(truth: &TableTruth, field: Field, ordinal: usize, hours: RangeInclusive<Hour>) -> Summary {
    let mut summary = Summary::default();
    for hour in hours {
        let cell = truth.cell(field, ordinal, hour);
        let blind = !matches!(truth.standing_at(hour), Standing::Complete | Standing::Truncated { .. });
        match cell {
            Cell::Absent => summary.add(State::Absent, 0, 1),
            _ if blind => summary.add(State::Unrecorded, 0, 1),
            Cell::Value(scalar) => summary.add(State::Value, number_of(&scalar), 1),
            Cell::Missing(_) => summary.add(State::Missing, 0, 1),
            Cell::Unrecorded => summary.add(State::Unrecorded, 0, 1),
        }
    }
    summary
}

fn pyramid(truth: &TableTruth, run_first: Hour, run_last: Hour) -> Vec<(u8, SummaryBlock)> {
    let fields = state_fields(truth.truncatable, truth.kinds.len());
    let positions: Vec<u32> = fields.iter().enumerate().filter(|(_, field)| matches!(field, Field::Value(at) if summarised(truth.kinds[usize::from(*at)]))).map(|(at, _)| at as u32).collect();
    let mut levels = Vec::new();
    for level in 0..LEVELS {
        let length = bucket_hours(level);
        let mut buckets = Vec::new();
        let mut first = run_first;
        while first + length - 1 <= run_last {
            let last = first + length - 1;
            let columns = positions
                .iter()
                .map(|&position| (0..truth.keys.len()).map(|ordinal| observe(truth, fields[position as usize], ordinal, first..=last)).collect())
                .collect();
            buckets.push(recording_format::Bucket { first, last, columns });
            first += length;
        }
        if !buckets.is_empty() {
            levels.push((level, SummaryBlock { level, columns: positions.clone(), buckets }));
        }
    }
    levels
}

pub struct Setup {
    pub state: TableId,
    pub kinds: Vec<Kind>,
    pub owner: Option<u16>,
    pub tiny: bool,
    pub capture: CaptureMode,
    pub log: TableId,
    pub log_kinds: Vec<Kind>,
    pub quiet_log: bool,
}

impl Setup {
    pub fn standard() -> Self {
        Self { state: STATE, kinds: STATE_KINDS.to_vec(), owner: Some(OWNER), tiny: false, capture: CaptureMode::Full, log: LOG, log_kinds: LOG_KINDS.to_vec(), quiet_log: false }
    }
}

fn log_value(rng: &mut Rng, kind: Kind, quiet: bool) -> Scalar<'static> {
    let value = match kind {
        Kind::U8 => rng.below(9),
        _ => rng.below(100),
    };
    let value = if quiet { 0 } else { value };
    match kind {
        Kind::I8 | Kind::I16 | Kind::I32 | Kind::I64 | Kind::OptionalI32 | Kind::OptionalI64 => Scalar::Int(value as i64),
        Kind::Bool => Scalar::Bool(value % 2 == 1),
        _ => Scalar::Uint(value),
    }
}

fn log_standing(first: Hour, last: Hour) -> Vec<(Hour, Standing)> {
    if last - first <= 300 {
        return Vec::new();
    }
    let quarter = first + (last - first) / 4;
    vec![
        (quarter, Standing::NotRecorded(Arc::from("not recorded in this stretch"))),
        (quarter + 25, Standing::Unavailable(Arc::from("the game had no such list"))),
        (quarter + 50, Standing::Truncated { missing: 1 }),
        (quarter + 75, Standing::Complete),
    ]
}

pub fn build(seed: u64, plans: &[RunPlan], keys: usize, r: usize, ceiling: Hour) -> Built {
    build_with(seed, plans, keys, r, ceiling, &Setup::standard())
}

pub fn build_with(seed: u64, plans: &[RunPlan], keys: usize, r: usize, ceiling: Hour, setup: &Setup) -> Built {
    let mut rng = Rng::new(seed);
    let mut runs = Vec::new();
    let mut truths = Vec::new();
    for (index, plan) in plans.iter().enumerate() {
        let id = RunId(index as u32);
        let state = generate_table(&mut rng, plan.first, plan.last, &Shape { kinds: &setup.kinds, keys, owner: setup.owner, truncatable: true, plain: setup.tiny, tiny: setup.tiny, churn: 30 });
        let totals = generate_table(&mut rng, plan.first, plan.last, &Shape { kinds: &TOTAL_KINDS, keys: keys / 2, owner: None, truncatable: false, plain: true, tiny: false, churn: 20 });
        let spans = generate_table(&mut rng, plan.first, plan.last, &Shape { kinds: &SPAN_KINDS, keys: keys / 2, owner: None, truncatable: false, plain: true, tiny: false, churn: 10 });
        let columns = setup.log_kinds.len();
        let amended = columns.saturating_sub(1);
        let mut log = LogTruth { columns, rows: Vec::new(), cells: Vec::new(), amendments: Vec::new(), standing: log_standing(plan.first, plan.last) };
        for hour in plan.first..=plan.last {
            if rng.chance(100) {
                let row = log.rows.len() as u64;
                log.rows.push(LogRow { row, key: 50_000 + row as Key, born: hour });
                for &kind in &setup.log_kinds {
                    log.cells.push(Cell::Value(log_value(&mut rng, kind, setup.quiet_log)));
                }
            }
            if !log.rows.is_empty() && rng.chance(30) {
                let row = rng.below(log.rows.len() as u64);
                let cell = Cell::Value(log_value(&mut rng, setup.log_kinds[amended], setup.quiet_log));
                log.amendments.push(Amendment { hour, row, column: amended as u16, cell });
            }
        }
        let segments = match plan.hole {
            None => vec![Segment { first: plan.first, last: plan.last, gap_after: None }],
            Some((low, high)) => vec![
                Segment { first: plan.first, last: low - 1, gap_after: Some(Arc::from("the recorder was paused")) },
                Segment { first: high + 1, last: plan.last, gap_after: None },
            ],
        };
        let mut seeds_rng = Rng::new(seed.wrapping_add(1_000 + index as u64));
        let seeds: Vec<(FormId, TableTruth)> = [SEEDED, UNSEEDED]
            .into_iter()
            .map(|form| (form, generate_table(&mut seeds_rng, plan.first, plan.last, &Shape { kinds: &TOTAL_KINDS, keys: keys / 2, owner: None, truncatable: false, plain: true, tiny: false, churn: 20 })))
            .collect();
        let parent = plan.parent.map(|(run, hour, carried)| Parent { run: RunId(run), hour, evidence: Evidence::Process, carried });
        let candidates = parent.iter().map(|parent| Parent { carried: false, ..parent.clone() }).collect();
        let years = ((plan.last - plan.first) / YEAR + 1) as u32;
        let mut tables = vec![
            info(setup.state, "Divisions", &state, setup.owner, Carry::Local, Vec::new(), years, setup.capture),
            info(TableId::Form(TOTALS), "Losses", &totals, None, Carry::Add, vec![0], years, CaptureMode::Full),
            info(TableId::Form(SPANS), "Commands", &spans, None, Carry::Continue, Vec::new(), years, CaptureMode::Full),
            TableInfo {
                table: setup.log,
                title: Arc::from("Battles"),
                kinds: setup.log_kinds.clone(),
                fields: (0..setup.log_kinds.len() as u16).map(Field::Value).collect(),
                owner: None,
                log: true,
                truncatable: false,
                capture: CaptureMode::Full,
                carry: Carry::Concatenate,
                added: Vec::new(),
                refresh: Refresh::Hourly,
                standing: log.standing.clone(),
                summaries: Vec::new(),
                years: 0,
                refused: None,
            },
        ];
        for (form, truth) in &seeds {
            let title = if *form == SEEDED { "Identities" } else { "Raids" };
            tables.push(info(TableId::Form(*form), title, truth, None, Carry::None, Vec::new(), years, CaptureMode::Full));
            let seeded = match plan.parent {
                None => Standing::Complete,
                Some((_, _, false)) => Standing::NotRecorded(Arc::from("the session's join was not carried")),
                Some((_, _, true)) if *form == SEEDED => Standing::Complete,
                Some((_, _, true)) => Standing::NotRecorded(Arc::from(NOT_SEEDED)),
            };
            tables.push(TableInfo {
                table: TableId::Carry(*form),
                title: Arc::from(title),
                kinds: vec![Kind::Bytes],
                fields: state_fields(false, 1),
                owner: None,
                log: false,
                truncatable: false,
                capture: CaptureMode::Full,
                carry: Carry::None,
                added: Vec::new(),
                refresh: Refresh::Hourly,
                standing: vec![(plan.first, seeded)],
                summaries: Vec::new(),
                years: 0,
                refused: None,
            });
        }
        tables.sort_by_key(|table| table.table);
        runs.push(RunInfo { id, first: plan.first, last: plan.last, live: false, loaded: false, segments, parent, candidates, spool_branch: None, tables });
        let mut held = HashMap::new();
        held.insert(setup.state, state);
        held.insert(TableId::Form(TOTALS), totals);
        held.insert(TableId::Form(SPANS), spans);
        held.extend(seeds.into_iter().map(|(form, truth)| (TableId::Form(form), truth)));
        truths.push((held, log));
    }
    let world = Arc::new(World {
        runs: runs.iter().cloned().zip(truths).map(|(info, (tables, log))| RunTruth { info, tables, log }).collect(),
    });
    let mut epochs = HashMap::new();
    let mut pages: HashMap<(RunId, ColumnId, u32), YearPage> = HashMap::new();
    let mut lexicons = HashMap::new();
    let mut summaries = HashMap::new();
    for (index, run) in world.runs.iter().enumerate() {
        for (&table, truth) in &run.tables {
            for (level, block) in pyramid(truth, run.info.first, run.info.last) {
                let (Some(first), Some(last)) = (block.buckets.first().map(|bucket| bucket.first), block.buckets.last().map(|bucket| bucket.last)) else { continue };
                let entry = SummaryEntry { level, first, last, buckets: block.buckets.len() as u32, extent: Extent { offset: 0, stored: 0, raw: 0, codec: Codec::Packed, check: 0 } };
                if let Some(info) = runs[index].tables.iter_mut().find(|info| info.table == table) {
                    info.summaries.push(entry);
                    info.summaries.sort_by_key(|entry| (entry.level, entry.first));
                }
                summaries.insert((run.info.id, table, level), block);
            }
        }
    }
    for run in &world.runs {
        for (&table, truth) in &run.tables {
            for (&field, points) in &truth.points {
                let kind = match field {
                    Field::Alive => Kind::I32,
                    Field::Read => Kind::Bool,
                    Field::Value(at) => truth.kinds[usize::from(at)],
                };
                let column = ColumnId { table, field };
                let cut = encode(points, kind, run.info.first, run.info.last, r, ceiling);
                for (offset, epoch) in cut.iter().enumerate() {
                    let year = run.info.year_of(epoch.first);
                    let stored = (epoch.snapshot.held() + epoch.changes.held()) as u32;
                    let extent = Extent { offset: offset as u64, stored, raw: stored, codec: Codec::Packed, check: 0 };
                    pages.entry((run.info.id, column, year)).or_default().epochs.push(EpochEntry {
                        first: epoch.first,
                        last: epoch.last,
                        closed: true,
                        keys: epoch.snapshot.len() as u32,
                        changes: epoch.changes.len() as u32,
                        parts: vec![EpochPart { after: epoch.first, through: epoch.last, changes: epoch.changes.len() as u32, extent }],
                    });
                }
                epochs.insert((run.info.id, column), cut);
            }
        }
        let mut lexicon = Lexicon::default();
        for text in ["", "the game had none", "out of reach", "not visible"] {
            lexicon.push(text);
        }
        lexicons.insert(run.info.id, lexicon);
    }
    let memory = Memory {
        world: Arc::clone(&world),
        runs,
        epochs,
        pages,
        lexicons,
        summaries,
        facts: Facts::default(),
        decodes: AtomicUsize::new(0),
        ticks: None,
        cancel: None,
        marks: None,
        decoded_on: Mutex::new(HashSet::new()),
    };
    Built { world, memory }
}

impl Memory {
    pub fn epoch_first(&self, run: RunId, column: ColumnId, hour: Hour) -> Option<Hour> {
        self.epochs.get(&(run, column))?.iter().find(|epoch| epoch.first <= hour && hour <= epoch.last).map(|epoch| epoch.first)
    }

    pub fn refresh(&mut self, table: TableId, refresh: Refresh) {
        for run in &mut self.runs {
            for info in run.tables.iter_mut().filter(|info| info.table == table) {
                info.refresh = refresh;
            }
        }
    }

    pub fn decoded_on(&self) -> HashSet<ThreadId> {
        self.decoded_on.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

pub fn three_runs() -> Vec<RunPlan> {
    vec![
        RunPlan { first: 0, last: 9_999, parent: None, hole: None },
        RunPlan { first: 6_000, last: 15_999, parent: Some((0, 6_000, false)), hole: Some((9_000, 9_499)) },
        RunPlan { first: 3_000, last: 4_999, parent: Some((0, 3_000, true)), hole: None },
    ]
}

impl Source for Memory {
    fn revision(&self) -> Revision {
        Revision { number: 1, length: 4_096, root: [7; 16] }
    }

    fn facts(&self) -> &Facts {
        &self.facts
    }

    fn runs(&self) -> &[RunInfo] {
        &self.runs
    }

    fn year(&self, run: RunId, column: ColumnId, year: u32) -> io::Result<YearPage> {
        Ok(self.pages.get(&(run, column, year)).cloned().unwrap_or_default())
    }

    fn epoch(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks) -> io::Result<Epoch> {
        let _ = chunks;
        let decoded = self.decodes.fetch_add(1, Ordering::SeqCst) + 1;
        self.decoded_on.lock().unwrap_or_else(PoisonError::into_inner).insert(std::thread::current().id());
        if let Some((ticks, step)) = &self.ticks {
            ticks.advance(*step);
        }
        if let Some((after, generation, value)) = &self.cancel
            && decoded >= *after
        {
            generation.move_to(*value);
        }
        self.epochs.get(&(run, column)).and_then(|list| list.get(entry.parts[0].extent.offset as usize)).cloned().ok_or_else(|| io::Error::other("no such epoch"))
    }

    fn keys(&self, run: RunId, table: TableId) -> io::Result<Vec<Key>> {
        Ok(self.world.run(run).tables.get(&table).map(|truth| truth.keys.clone()).unwrap_or_default())
    }

    fn lexicon(&self, run: RunId) -> io::Result<Lexicon> {
        self.lexicons.get(&run).cloned().ok_or_else(|| io::Error::other("no lexicon"))
    }

    fn log(&self, run: RunId, table: TableId, rows: Range<u64>) -> io::Result<LogRows> {
        let _ = table;
        let log = &self.world.run(run).log;
        let low = (rows.start as usize).min(log.rows.len());
        let high = (rows.end as usize).min(log.rows.len());
        Ok(LogRows {
            columns: log.columns,
            rows: log.rows[low..high].to_vec(),
            cells: log.cells[low * log.columns..high * log.columns].to_vec(),
            amendments: log.amendments.iter().filter(|amendment| (rows.start..rows.end).contains(&amendment.row)).cloned().collect(),
        })
    }

    fn births(&self, run: RunId, table: TableId, hours: RangeInclusive<Hour>) -> io::Result<Range<u64>> {
        let _ = table;
        let log = &self.world.run(run).log;
        let low = log.rows.partition_point(|row| row.born < *hours.start()) as u64;
        let high = log.rows.partition_point(|row| row.born <= *hours.end()) as u64;
        Ok(low..high)
    }

    fn summary(&self, run: RunId, table: TableId, entry: &SummaryEntry) -> io::Result<SummaryBlock> {
        self.summaries.get(&(run, table, entry.level)).cloned().ok_or_else(|| io::Error::other("no such summary block"))
    }

    fn marks(&self, run: RunId) -> io::Result<Option<Marks>> {
        Ok(self.marks.as_ref().map(|marks| marks.get(&run).cloned().unwrap_or_default()))
    }
}