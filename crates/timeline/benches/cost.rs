#[path = "../tests/support/mod.rs"]
mod support;

use std::{cell::Cell, collections::BTreeMap};
use support::{Composed, Keyed, Rng, Scratch, Table, key};
use timeline::{Codec, CodecError, Cursor, KEYFRAME_EVERY, Span, Writer, WriterStats};

const EPOCH: i32 = 43_800_000;
const YEAR: usize = 24 * 365;

#[cfg(windows)]
mod clock {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::{Threading::GetCurrentThread, Threading::GetThreadTimes, WindowsProgramming::QueryThreadCycleTime},
    };

    pub fn cycles() -> u64 {
        let mut cycles = 0u64;
        // SAFETY: the pseudo-handle of the current thread is always valid and `cycles` outlives the call.
        unsafe { QueryThreadCycleTime(GetCurrentThread(), &raw mut cycles) };
        cycles
    }

    pub fn thread_ns() -> u64 {
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
        // SAFETY: the pseudo-handle of the current thread is always valid and the four FILETIMEs outlive the call.
        unsafe { GetThreadTimes(GetCurrentThread(), &raw mut created, &raw mut exited, &raw mut kernel, &raw mut user) };
        let ticks = |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
        (ticks(kernel) + ticks(user)) * 100
    }
}

#[cfg(target_os = "linux")]
mod clock {
    pub fn cycles() -> u64 {
        thread_ns()
    }

    pub fn thread_ns() -> u64 {
        let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: `time` is a valid timespec that outlives the call.
        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) };
        time.tv_sec as u64 * 1_000_000_000 + time.tv_nsec as u64
    }
}

thread_local! {
    static CODEC_CYCLES: Cell<u64> = const { Cell::new(0) };
}

#[derive(Default)]
struct Timed(Keyed);

fn timed<T>(work: impl FnOnce() -> T) -> T {
    let start = clock::cycles();
    let out = work();
    let spent = clock::cycles() - start;
    CODEC_CYCLES.with(|cell| cell.set(cell.get() + spent));
    out
}

impl Codec for Timed {
    type State = Table;

    fn encode_full(&mut self, state: &Table, out: &mut Vec<u8>) {
        self.0.encode_full(state, out);
    }

    fn decode_full(&mut self, bytes: &[u8]) -> Result<Table, CodecError> {
        timed(|| self.0.decode_full(bytes))
    }

    fn encode_delta(&mut self, base: &Table, new: &Table, out: &mut Vec<u8>) {
        self.0.encode_delta(base, new, out);
    }

    fn apply_delta(&mut self, state: &mut Table, delta: &[u8]) -> Result<(), CodecError> {
        timed(|| self.0.apply_delta(state, delta))
    }
}

#[derive(Clone, Copy)]
struct Source {
    name: &'static str,
    rows: usize,
    columns: usize,
    change_per_mille: u64,
    rows_per_change: usize,
    churn_per_mille: u64,
}

struct Walk {
    rng: Rng,
    table: Table,
    keys: Vec<u64>,
    next_key: u64,
    source: Source,
    changes: BTreeMap<u64, Composed>,
}

impl Walk {
    fn new(source: Source, seed: u64) -> Self {
        let mut rng = Rng(seed);
        let mut table = Table { columns: source.columns, rows: BTreeMap::new() };
        let mut keys = Vec::new();
        for key in 0..source.rows as u64 {
            table.rows.insert(key * 2, (0..source.columns).map(|_| rng.below(100_000) as i64).collect());
            keys.push(key * 2);
        }
        Self { rng, table, keys, next_key: source.rows as u64 * 2, source, changes: BTreeMap::new() }
    }

    fn step(&mut self, delta: &mut Vec<u8>) -> bool {
        delta.clear();
        self.changes.clear();
        if !self.rng.chance(self.source.change_per_mille) {
            return false;
        }
        for _ in 0..self.source.rows_per_change {
            let key = self.keys[self.rng.below(self.keys.len() as u64) as usize];
            let column = self.rng.below(self.source.columns as u64) as usize;
            if let Some(row) = self.table.rows.get_mut(&key) {
                row[column] += self.rng.below(200) as i64 - 50;
                if let Composed::Cells(cells) = self.changes.entry(key).or_insert_with(|| Composed::Cells(BTreeMap::new())) {
                    cells.insert(column, row[column]);
                }
            }
        }
        if self.rng.chance(self.source.churn_per_mille) {
            let at = self.rng.below(self.keys.len() as u64) as usize;
            let gone = self.keys.swap_remove(at);
            self.table.rows.remove(&gone);
            self.changes.insert(gone, Composed::Remove);
            let row: Vec<i64> = (0..self.source.columns).map(|_| self.rng.below(100_000) as i64).collect();
            self.changes.insert(self.next_key, Composed::Row(row.clone()));
            self.table.rows.insert(self.next_key, row);
            self.keys.push(self.next_key);
            self.next_key += 1;
        }
        Keyed::encode_changes(&self.changes, delta);
        true
    }
}

struct Sample {
    total: Vec<u64>,
    codec: u64,
}

fn percentile(sorted: &[u64], share: f64) -> u64 {
    sorted[((sorted.len() - 1) as f64 * share).round() as usize]
}

fn measure(cursor: &mut Cursor<Timed>, hours: &[i32], seek: bool, overhead: u64) -> Sample {
    CODEC_CYCLES.with(|cell| cell.set(0));
    let mut total = Vec::with_capacity(hours.len());
    for &hour in hours {
        let start = clock::cycles();
        let result = if seek { cursor.seek(hour) } else { cursor.step_to(hour) };
        let spent = clock::cycles() - start;
        result.expect("read");
        total.push(spent.saturating_sub(overhead));
    }
    Sample { total, codec: CODEC_CYCLES.with(Cell::get) }
}

fn runs_of(cursor: &mut Cursor<Timed>, hours: &[i32], overhead: u64) -> Sample {
    let mut sample = Sample { total: Vec::new(), codec: 0 };
    for run in hours.chunks(200) {
        cursor.seek(run[0]).expect("start");
        let part = measure(cursor, &run[1..], false, overhead);
        sample.total.extend(part.total);
        sample.codec += part.codec;
    }
    sample
}

fn backward(cursor: &mut Cursor<Timed>, hours: &[i32], overhead: u64) -> Sample {
    let mut sample = Sample { total: Vec::new(), codec: 0 };
    for &hour in hours {
        cursor.seek(hour).expect("seek");
        let part = measure(cursor, &[hour - 1], true, overhead);
        sample.total.extend(part.total);
        sample.codec += part.codec;
    }
    sample
}

struct Baked {
    writer: Writer<Timed>,
    walk: Walk,
    store: u64,
    looped: u64,
}

fn append(writer: &mut Writer<Timed>, walk: &mut Walk, hour: i32, deltas: bool, delta: &mut Vec<u8>) -> u64 {
    let changed = walk.step(delta);
    let start = clock::cycles();
    if deltas {
        let table = &walk.table;
        writer.append_hour_delta(hour, changed.then_some(delta.as_slice()), || table.clone()).expect("append");
    } else {
        writer.append_hour(hour, changed.then_some(&walk.table)).expect("append");
    }
    if hour % 500 == 0 || hour == writer.span().last() {
        writer.commit().expect("commit");
    }
    clock::cycles() - start
}

fn bake(path: &std::path::Path, span: Span, source: Source, seed: u64, deltas: bool, through: i32) -> Baked {
    let start = clock::cycles();
    let mut walk = Walk::new(source, seed);
    let mut writer = Writer::create(path, &key("bench"), span, Timed::default(), &walk.table).expect("create");
    let mut delta = Vec::new();
    let mut store = 0;
    for hour in span.first() + 1..=through {
        store += append(&mut writer, &mut walk, hour, deltas, &mut delta);
    }
    let commit = clock::cycles();
    writer.commit().expect("commit");
    store += clock::cycles() - commit;
    Baked { writer, walk, store, looped: clock::cycles() - start }
}

#[derive(Default)]
struct DayChain {
    compose: u64,
    ask: u64,
    seek_days: u64,
    seek_hours: u64,
    applied_days: u64,
    applied_hours: u64,
    bytes_days: u64,
    bytes_hours: u64,
    seeks: u64,
}

struct Day {
    hours: Vec<(i32, Vec<u8>)>,
    composed: Vec<u8>,
    key_days: Option<Vec<u8>>,
    key_hours: Option<Vec<u8>>,
}

struct Since {
    days: u32,
    bytes: u64,
    key: u64,
}

impl Since {
    fn due(&mut self, bytes: u64) -> bool {
        self.days += 1;
        self.bytes += bytes;
        self.days >= KEYFRAME_EVERY || self.bytes >= self.key
    }
}

fn day_chain(source: Source, seed: u64, span: Span) -> DayChain {
    let mut walk = Walk::new(source, seed);
    let mut keyed = Keyed;
    let mut out = DayChain::default();
    let mut initial = Vec::new();
    keyed.encode_full(&walk.table, &mut initial);
    let mut previous_end = walk.table.clone();
    let mut days: Vec<Day> = Vec::new();
    let mut today: Vec<(i32, Vec<u8>)> = Vec::new();
    let mut since_days = Since { days: 0, bytes: 0, key: initial.len() as u64 };
    let mut since_hours = Since { days: 0, bytes: 0, key: initial.len() as u64 };
    let mut delta = Vec::new();
    for hour in span.first() + 1..=span.last() {
        if walk.step(&mut delta) {
            today.push((hour, delta.clone()));
        }
        if hour != span.day_end(span.day_of(hour)) {
            continue;
        }
        let start = clock::cycles();
        let mut composed = Vec::new();
        let parts: Vec<&[u8]> = today.iter().map(|(_, bytes)| bytes.as_slice()).collect();
        if parts.len() > 1 {
            keyed.compose(&parts, &mut composed).expect("compose");
        } else if let Some(only) = parts.first() {
            composed.extend_from_slice(only);
        }
        out.compose += clock::cycles() - start;
        let start = clock::cycles();
        let asked = walk.table.clone();
        let mut diffed = Vec::new();
        if !today.is_empty() {
            keyed.encode_delta(&previous_end, &asked, &mut diffed);
        }
        previous_end = asked;
        out.ask += clock::cycles() - start;
        let hourly: u64 = today.iter().map(|(_, bytes)| bytes.len() as u64).sum();
        let mut full = Vec::new();
        let changed = !today.is_empty();
        let mut key = |since: &mut Since, bytes: u64| {
            (changed && since.due(bytes)).then(|| {
                if full.is_empty() {
                    keyed.encode_full(&walk.table, &mut full);
                }
                (since.days, since.bytes, since.key) = (0, 0, full.len() as u64);
                full.clone()
            })
        };
        let key_days = key(&mut since_days, composed.len() as u64);
        let key_hours = key(&mut since_hours, hourly);
        out.bytes_days += hourly + if today.len() > 1 { composed.len() as u64 } else { 0 } + key_days.as_ref().map_or(0, |key| key.len() as u64);
        out.bytes_hours += hourly + key_hours.as_ref().map_or(0, |key| key.len() as u64);
        days.push(Day { hours: std::mem::take(&mut today), composed, key_days, key_hours });
    }
    let mut rng = Rng(seed ^ 77);
    for _ in 0..300 {
        let hour = span.first() + 1 + rng.below((span.last() - span.first()) as u64) as i32;
        let day = span.day_of(hour) as usize;
        for by_days in [true, false] {
            let start = clock::cycles();
            let key_of = |at: usize| if by_days { days[at].key_days.as_ref() } else { days[at].key_hours.as_ref() };
            let key = (0..day).rev().find(|&at| key_of(at).is_some());
            let mut state = keyed.decode_full(key.map_or(&initial, |at| key_of(at).expect("a keyframe"))).expect("decode");
            let mut applied = 0;
            for earlier in &days[key.map_or(0, |at| at + 1)..day] {
                if by_days {
                    if !earlier.composed.is_empty() {
                        keyed.apply_delta(&mut state, &earlier.composed).expect("apply");
                        applied += 1;
                    }
                } else {
                    for (_, bytes) in &earlier.hours {
                        keyed.apply_delta(&mut state, bytes).expect("apply");
                        applied += 1;
                    }
                }
            }
            for (_, bytes) in days[day].hours.iter().filter(|(at, _)| *at <= hour) {
                keyed.apply_delta(&mut state, bytes).expect("apply");
                applied += 1;
            }
            let spent = clock::cycles() - start;
            if by_days {
                (out.seek_days, out.applied_days) = (out.seek_days + spent, out.applied_days + applied);
            } else {
                (out.seek_hours, out.applied_hours) = (out.seek_hours + spent, out.applied_hours + applied);
            }
        }
        out.seeks += 1;
    }
    out
}

struct Row {
    name: &'static str,
    paths: [(&'static str, u64, WriterStats, u64, u64); 2],
    state_bytes: usize,
    samples: Vec<(&'static str, &'static str, Sample)>,
    chain: DayChain,
}

fn main() {
    let sources = [
        Source { name: "ranked table, 100 rows", rows: 100, columns: 7, change_per_mille: 600, rows_per_change: 12, churn_per_mille: 10 },
        Source { name: "ranked table, 1,500 rows", rows: 1500, columns: 7, change_per_mille: 600, rows_per_change: 187, churn_per_mille: 10 },
        Source { name: "slow table, 1,000 rows", rows: 1000, columns: 7, change_per_mille: 31, rows_per_change: 26, churn_per_mille: 30 },
        Source { name: "every-hour table, 1,500 rows", rows: 1500, columns: 7, change_per_mille: 980, rows_per_change: 60, churn_per_mille: 50 },
    ];
    let scratch = Scratch::new("bench");
    let overhead = {
        let mut least = u64::MAX;
        for _ in 0..10_000 {
            let start = clock::cycles();
            least = least.min(clock::cycles() - start);
        }
        least
    };
    let (cycles_start, ns_start) = (clock::cycles(), clock::thread_ns());
    let mut rows = Vec::new();
    for (index, source) in sources.iter().enumerate() {
        let span = Span::new(EPOCH + 24 * 3000, EPOCH + 24 * 3000 + YEAR as i32 - 1).expect("span");
        let seed = index as u64 + 1;
        let by_states = scratch.file(&format!("{index}-states.bptl"));
        let states = bake(&by_states, span, *source, seed, false, span.last());
        let states_stats = states.writer.stats();
        drop(states.writer);
        let states_bytes = std::fs::metadata(&by_states).expect("metadata").len();
        let path = scratch.file(&format!("{index}.bptl"));
        let mut baked = bake(&path, span, *source, seed, true, span.last() - 1);
        let mut cursor = Cursor::open(&path, &key("bench"), span, Timed::default()).expect("open");
        let mut rng = Rng(77);
        let runs = |stride: i32, count: usize, rng: &mut Rng| {
            let mut hours = Vec::new();
            while hours.len() < count {
                let mut hour = span.first() + rng.below((YEAR - stride as usize * 201) as u64) as i32;
                for _ in 0..200 {
                    hours.push(hour);
                    hour += stride;
                }
            }
            hours
        };
        let one = runs(1, 20_000, &mut rng);
        let day = runs(24, 20_000, &mut rng);
        let seeks: Vec<i32> = (0..5_000).map(|_| span.first() + rng.below(YEAR as u64) as i32).collect();
        let back: Vec<i32> = (0..5_000).map(|_| span.first() + 1 + rng.below(YEAR as u64 - 1) as i32).collect();
        let measure_all = |cursor: &mut Cursor<Timed>, state: &'static str| {
            cursor.seek(one[0]).expect("warm");
            [
                (state, "step 1 h", runs_of(cursor, &one, overhead)),
                (state, "step 24 h", runs_of(cursor, &day, overhead)),
                (state, "random seek", measure(cursor, &seeks, true, overhead)),
                (state, "back 1 h", backward(cursor, &back, overhead)),
            ]
        };
        let following = measure_all(&mut cursor, "following");
        let mut delta = Vec::new();
        baked.store += append(&mut baked.writer, &mut baked.walk, span.last(), true, &mut delta);
        let stats = baked.writer.stats();
        drop(baked.writer);
        let bytes = std::fs::metadata(&path).expect("metadata").len();
        assert_eq!(cursor.refresh().expect("refresh").fine_through, span.last());
        let settled = measure_all(&mut cursor, "settled");
        rows.push(Row {
            name: source.name,
            paths: [("states", states_bytes, states_stats, states.store, states.looped), ("deltas", bytes, stats, baked.store, baked.looped)],
            state_bytes: baked.walk.table.heap_bytes(),
            samples: following.into_iter().chain(settled).collect(),
            chain: day_chain(*source, seed, span),
        });
    }
    let ns_per_cycle = (clock::thread_ns() - ns_start) as f64 / (clock::cycles() - cycles_start) as f64;
    let ns = |cycles: u64| cycles as f64 * ns_per_cycle;
    let seconds = |cycles: u64| ns(cycles) / 1e9;
    println!("thread CPU per operation, calibrated at {:.4} ns per cycle; timer overhead {overhead} cycles removed", ns_per_cycle);
    for row in rows {
        println!();
        println!("{}: one decoded state about {} KB", row.name, row.state_bytes / 1024);
        for (path, bytes, stats, store, looped) in row.paths {
            println!(
                "  fed {path:<6} {:>6.2} MB per game year, {} readings, {} keyframes; store {:.4} CPU-s per game year (with the walk {:.4})",
                bytes as f64 / 1e6,
                stats.readings,
                stats.keyframes,
                seconds(store),
                seconds(looped),
            );
        }
        let chain = &row.chain;
        let per_seek = |cycles: u64| ns(cycles) / 1e3 / chain.seeks as f64;
        println!(
            "  day chain: composing each day's deltas {:.4} CPU-s per game year, asking a state each day and diffing it {:.4}",
            seconds(chain.compose),
            seconds(chain.ask)
        );
        println!(
            "  seek with day deltas {:.1} us applying {:.1} payloads, {:.2} MB per game year; with hour deltas only {:.1} us applying {:.1}, {:.2} MB",
            per_seek(chain.seek_days),
            chain.applied_days as f64 / chain.seeks as f64,
            chain.bytes_days as f64 / 1e6,
            per_seek(chain.seek_hours),
            chain.applied_hours as f64 / chain.seeks as f64,
            chain.bytes_hours as f64 / 1e6,
        );
        for (state, what, sample) in row.samples {
            let mut sorted = sample.total.clone();
            sorted.sort_unstable();
            let sum: u64 = sorted.iter().sum();
            let count = sorted.len() as f64;
            println!(
                "  {state:<9} {what:<12} p50 {:>8.2} us  p95 {:>8.2} us  max {:>8.2} us  mean {:>8.2} us, of which payload codec {:>8.2} us and store {:>8.2} us",
                ns(percentile(&sorted, 0.5)) / 1e3,
                ns(percentile(&sorted, 0.95)) / 1e3,
                ns(*sorted.last().unwrap_or(&0)) / 1e3,
                ns(sum) / 1e3 / count,
                ns(sample.codec) / 1e3 / count,
                ns(sum.saturating_sub(sample.codec)) / 1e3 / count,
            );
        }
    }
}
