use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::File;
use std::sync::Arc;
use std::time::Instant;

use recording::links::{Clocks, Counters, Extent, found_link, join_hour, run_counters};
use recording::{At, Choices, Generation, Limits, Reader, RunId};
use recording_format::{Cell, CloseRules, Codec, ColumnKind, FileWriter, RecordingFile, RunStart, Standing, StartReason, TableSpec};
use replay_data::rows::{Field, LOGS, TableId, TableRows};
use replay_frame::frame::TableView;
use replay_recording::branches::{BranchReason, BranchStart, Parentage};

fn mix(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn digest(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |held, &byte| (held ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3))
}

fn maybe<T: std::fmt::Display>(held: Option<T>) -> String {
    held.map_or_else(|| "-".to_owned(), |value| value.to_string())
}

struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        mix(self.0)
    }

    fn below(&mut self, count: u64) -> u64 {
        self.next() % count
    }

    fn hours(&mut self, count: u64) -> i32 {
        self.below(count) as i32
    }

    fn one_in(&mut self, count: u64) -> bool {
        self.below(count) == 0
    }
}

struct Clock {
    base: [Option<u32>; 13],
    dark: Option<i32>,
}

struct Made {
    from: i32,
    pace: u32,
    clocks: BTreeMap<u64, Clock>,
    asked: Vec<(u64, i32)>,
}

impl Clocks for Made {
    fn at(&mut self, segment: u64, hour: i32) -> Option<Counters> {
        self.asked.push((segment, hour));
        let clock = self.clocks.get(&segment)?;
        if clock.dark == Some(hour) {
            return None;
        }
        Some(clock.base.map(|base| base.map(|base| base.wrapping_add((hour.wrapping_sub(self.from) as u32).wrapping_mul(self.pace)))))
    }
}

fn made_branch(dice: &mut Dice, id: u64, from: i32, own: bool) -> Extent {
    let mut recorded = Vec::new();
    let mut cursor = dice.hours(if own { 60 } else { 30 });
    let stretches = if dice.one_in(15) { 0 } else { 1 + dice.below(if own { 2 } else { 3 }) };
    for _ in 0..stretches {
        let first = cursor + dice.hours(6);
        let last = first + dice.hours(if own { 3 } else { 14 });
        recorded.push((from + first, from + last));
        cursor = last + 1 + dice.hours(5);
    }
    let mut first = recorded.first().map_or(from + cursor, |held| held.0);
    let mut last = recorded.last().map_or(from + cursor, |held| held.1);
    if dice.one_in(3) {
        first = (first - dice.hours(5)).max(from);
        last += dice.hours(8);
    }
    let reason = match dice.below(4) {
        0 => BranchReason::SessionStart,
        1 => BranchReason::HourDiscontinuity,
        _ => BranchReason::LoadSignal,
    };
    let loaded_hour = (!dice.one_in(3)).then(|| from + dice.hours(60));
    Extent { start: BranchStart { id, session: 1 + dice.below(2), loaded_hour, first_hour: first, parent: Parentage::Unknown, reason }, first, last, recorded }
}

fn made_clock(dice: &mut Dice, truth: u32, from: i32) -> Clock {
    let ahead = if dice.one_in(3) { 40_000 } else { 0u32 };
    let known = 1 + dice.below(6);
    let base = std::array::from_fn(|k| (dice.below(6) < known).then(|| truth.wrapping_add(100_000 * k as u32).wrapping_add(if ahead > 0 && dice.one_in(4) { ahead } else { 0 })));
    Clock { base, dark: dice.one_in(6).then(|| from + dice.hours(60)) }
}

fn put_branch(line: &mut String, branch: &Extent) {
    let reason = match branch.start.reason {
        BranchReason::SessionStart => 0,
        BranchReason::LoadSignal => 1,
        BranchReason::HourDiscontinuity => 2,
    };
    write!(line, "{} {} {} {reason} {} {} {}", branch.start.id, branch.start.session, maybe(branch.start.loaded_hour), branch.first, branch.last, branch.recorded.len()).unwrap();
    for (first, last) in &branch.recorded {
        write!(line, " {first} {last}").unwrap();
    }
    line.push(' ');
}

fn links(seed: u64, count: u64) -> String {
    let mut out = String::new();
    for n in 0..count {
        let mut dice = Dice(mix(seed.wrapping_mul(0x1000_0000_01b3) ^ n));
        let from = match dice.below(12) {
            0 => i32::MIN,
            1 => i32::MAX - 200,
            _ => 1_000,
        };
        let truth = if dice.one_in(4) { u32::MAX - 20_000 } else { 5_000 };
        let mut id = dice.below(3);
        let mut earlier = Vec::new();
        for _ in 0..dice.below(5) {
            id += 1 + dice.below(3);
            earlier.push(made_branch(&mut dice, id, from, false));
        }
        id += 1 + dice.below(3);
        let own = made_branch(&mut dice, id, from, true);
        let mut unseen = Vec::new();
        for _ in 0..dice.below(6).saturating_sub(3) {
            let first = from + dice.hours(40);
            unseen.push((dice.below(id + 3), first, first + dice.hours(20)));
        }
        let mut starts: Vec<u64> = earlier.iter().map(|branch| branch.start.id).chain([id]).chain(unseen.iter().map(|one| one.0)).collect();
        if dice.one_in(4) {
            starts.push(dice.below(id + 2));
        }
        starts.sort_unstable();
        starts.dedup();
        let mut made = Made { from, pace: 1 + dice.below(90) as u32, clocks: BTreeMap::new(), asked: Vec::new() };
        for branch in earlier.iter().map(|branch| branch.start.id).chain([id]) {
            made.clocks.insert(branch, made_clock(&mut dice, truth, from));
        }

        let mut line = String::new();
        put_branch(&mut line, &own);
        write!(line, "{} ", earlier.len()).unwrap();
        for branch in &earlier {
            put_branch(&mut line, branch);
        }
        write!(line, "{} ", unseen.len()).unwrap();
        for (branch, first, last) in &unseen {
            write!(line, "{branch} {first} {last} ").unwrap();
        }
        write!(line, "{} ", starts.len()).unwrap();
        for start in &starts {
            write!(line, "{start} ").unwrap();
        }
        write!(line, "{} {} {} ", made.from, made.pace, made.clocks.len()).unwrap();
        for (branch, clock) in &made.clocks {
            write!(line, "{branch} {} ", maybe(clock.dark)).unwrap();
            for base in clock.base {
                write!(line, "{} ", maybe(base)).unwrap();
            }
        }

        let link = found_link(&mut made, &earlier, &unseen, &starts, &own);
        let code = match link.evidence {
            recording::links::Evidence::Counters => Some(recording_format::Evidence::Counters),
            recording::links::Evidence::Only => Some(recording_format::Evidence::Only),
            recording::links::Evidence::Process => Some(recording_format::Evidence::Process),
            recording::links::Evidence::Unrecorded => Some(recording_format::Evidence::Unrecorded),
            recording::links::Evidence::Unconfirmed => Some(recording_format::Evidence::Unconfirmed),
            recording::links::Evidence::Chosen => None,
        };
        let candidates: Vec<String> = link.candidates.iter().map(u64::to_string).collect();
        let asked: Vec<String> = made.asked.iter().filter(|(branch, _)| *branch != id).map(|(branch, hour)| format!("{branch}@{hour}")).collect();
        let joined = own.first_recorded().map(|first| join_hour(&own.start, first));
        writeln!(out, "{line}| {} {} {} [{}] {} [{}]", maybe(link.parent), maybe(code.map(|code| code as u8)), link.evidence.open(), candidates.join(" "), maybe(joined), asked.join(" ")).unwrap();
    }
    out
}

fn asked_hours(path: &str) -> Vec<(u32, i32)> {
    std::fs::read_to_string(path)
        .expect("the hours are readable")
        .lines()
        .map(|line| {
            let (run, hour) = line.split_once(' ').expect("a run and an hour");
            (run.parse().expect("a run"), hour.trim().parse().expect("an hour"))
        })
        .collect()
}

fn counters(path: &str, hours: &str) -> String {
    let mut out = String::new();
    let file = RecordingFile::open(Arc::new(File::open(path).expect("the recording"))).unwrap_or_else(|why| panic!("{why}"));
    for (run, hour) in asked_hours(hours) {
        let dir = file.run_dir(RunId(run)).unwrap_or_else(|why| panic!("{why}"));
        for hour in [hour, dir.start.first, dir.through, dir.through.saturating_add(1)] {
            let told = run_counters(&file, &dir, hour).map_or_else(|| "none".to_owned(), |held| held.map(maybe).join(" "));
            writeln!(out, "{run} {hour} {told}").unwrap();
        }
    }
    out
}

fn cell(field: Field<'_>) -> String {
    let behind = |encoded: Vec<u8>| format!("b{:016x}", digest(&encoded[4..]));
    let mut encoded = Vec::new();
    match field {
        Field::Empty => "empty".to_owned(),
        Field::NotRecorded => "?".to_owned(),
        Field::U8(value) => value.to_string(),
        Field::I8(value) => value.to_string(),
        Field::U16(value) => value.to_string(),
        Field::I16(value) => value.to_string(),
        Field::U32(value) => value.to_string(),
        Field::I32(value) => value.to_string(),
        Field::U64(value) => (value as i64).to_string(),
        Field::I64(value) => value.to_string(),
        Field::Bool(value) => u8::from(value).to_string(),
        Field::OptionalI32(value) => maybe(value),
        Field::OptionalU32(value) => maybe(value),
        Field::OptionalI64(value) => maybe(value),
        Field::OptionalU64(value) => maybe(value.map(|value| value as i64)),
        Field::Bytes(value) => format!("b{:016x}", digest(value)),
        Field::U32List(value) => {
            value.encode(&mut encoded).expect("a list");
            behind(encoded)
        }
        Field::U64List(value) => {
            value.encode(&mut encoded).expect("a list");
            behind(encoded)
        }
        Field::Opaque(value) => {
            value.encode(&mut encoded).expect("a value");
            behind(encoded)
        }
    }
}

fn tell_gaps(out: &mut String, head: &str, rows: &TableRows) {
    let (fields, nested) = rows.field_gaps_by_level();
    let told: Vec<String> = fields.map(|(name, count)| format!("{name}={count}")).chain(nested.map(|(name, count)| format!("nested {name}={count}"))).collect();
    if !told.is_empty() {
        writeln!(out, "{head} lacks {}", told.join(" ")).unwrap();
    }
}

fn tell_log(out: &mut String, head: &str, view: &TableView) {
    let rows = match view {
        TableView::Complete(rows) => {
            writeln!(out, "{head} whole {}", rows.len()).unwrap();
            rows
        }
        TableView::Truncated { rows, missing } => {
            writeln!(out, "{head} truncated {missing} {}", rows.len()).unwrap();
            rows
        }
        TableView::Unavailable { reason } => {
            writeln!(out, "{head} unavailable: {reason}").unwrap();
            return;
        }
        TableView::NotRecorded { mode } => {
            writeln!(out, "{head} not recorded in {mode:?}").unwrap();
            return;
        }
    };
    for row in rows {
        write!(out, "  {:x}:", row.key()).unwrap();
        row.visit_wire(&mut |_, field| {
            write!(out, " {}", cell(field)).unwrap();
            Ok(())
        })
        .expect("a row tells its cells");
        out.push('\n');
    }
}

fn opened(path: &str) -> Reader {
    Reader::open(Arc::new(File::open(path).expect("the recording")), Limits::ASSIGNED).unwrap_or_else(|why| panic!("{why}"))
}

fn place(reader: &Reader, run: u32, hour: i32) -> At {
    let mut choices = Choices::default();
    choices.parents.insert(RunId(run), None);
    let line = reader.line(u64::from(run), &choices).unwrap_or_else(|why| panic!("{why}"));
    At { revision: reader.revision(), line: line.id, hour }
}

fn frame_of(reader: &Reader, at: &At, tables: &[TableId]) -> replay_frame::frame::DecodedFrame {
    let every: Vec<recording::TableId> = tables.iter().map(|&table| recording::TableId::from(table)).collect();
    let generation = Generation::default();
    let mut batch = reader.batch(&generation);
    let rows = batch.rows(at, &every);
    batch.run(None).take(rows).unwrap_or_else(|why| panic!("{why:?}")).into_frame()
}

fn tables(path: &str, hours: &str) -> String {
    let mut out = String::new();
    let reader = opened(path);
    for (run, hour) in asked_hours(hours) {
        let frame = frame_of(&reader, &place(&reader, run, hour), &TableId::ALL);
        for table in TableId::ALL {
            let head = format!("{run} {hour} {table:?}");
            let view: &TableView = &frame.tables[table.index()];
            if let TableView::Complete(rows) | TableView::Truncated { rows, .. } = view {
                tell_gaps(&mut out, &head, rows);
            }
            if LOGS.contains(&table) {
                tell_log(&mut out, &head, view);
            }
        }
        reader.release_inactive_caches();
    }
    out
}

fn made_logs(path: &str) {
    let mut writer = FileWriter::create(Vec::new()).expect("a file").with_codec(Codec::Zstd).with_rules(CloseRules::LIVE);
    let run = RunId(1);
    let start = RunStart { first: 100, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: Some(1), loaded: None };
    let held = writer.begin_run(run, start).expect("a run");
    let battles = held.declare(TableSpec::log(TableId::LeaderBattles.into(), &[ColumnKind::Number; 8]));
    let gains = held.declare(TableSpec::log(TableId::LeaderTraitGains.into(), &[ColumnKind::Number]));
    let modifiers = held.declare(TableSpec::log(TableId::CombatLogBattleModifiers.into(), &[ColumnKind::Bytes, ColumnKind::Number]));
    let late = held.lexicon().id("the battles were not read");
    let key = |leader: u128, hour: i32, ordinal: u128| leader << 64 | (hour as u128) << 32 | ordinal;
    let cells = |combat: i64, sides: i64| [Cell::number(0), Cell::number(1), Cell::number(combat), Cell::number(sides), Cell::number(90), Cell::number(0), Cell::number(1), Cell::Unrecorded];
    for hour in 100..=107 {
        let held = writer.run(run).expect("the run");
        let log = held.log(battles).expect("a log");
        log.standing(match hour {
            104 => Standing::Truncated { missing: 4 },
            105 => Standing::Unavailable(late),
            _ => Standing::Complete,
        });
        match hour {
            102 => {
                let first = log.born(key(9, hour, 1), &cells(77, 3));
                log.born(key(3, hour, 0), &cells(-5, 1));
                log.born(key(9, hour, 0), &cells(78, 2));
                log.amend(first, 3, Cell::number(5));
                log.amend(first, 7, Cell::number(101));
            }
            103 => {
                log.born(key(1, hour, 0), &cells(79, 1));
                log.amend(0, 6, Cell::number(2));
                log.amend(1, 7, Cell::number(103));
            }
            104..=106 => {
                log.born(key(2, hour, 0), &cells(i64::from(hour), 1));
            }
            _ => {}
        }
        if hour == 102 {
            held.log(gains).expect("a log").born(key(9, hour, 4), &[Cell::number(1)]);
            held.log(modifiers).expect("a log").born(1 << 40, &[Cell::bytes(b"no number"), Cell::number(3)]);
        }
        writer.end_hour(run, hour).expect("the hour ends");
        if hour == 102 {
            writer.commit().expect("a commit");
        }
    }
    writer.finish_run(run).expect("the run ends");
    std::fs::write(path, writer.sink()).expect("the recording is written");
}

fn spread(mut times: Vec<f64>) -> String {
    times.sort_by(f64::total_cmp);
    format!("{:.1} [{:.1}, {:.1}]", times[times.len() / 2], times[0], times[times.len() - 1])
}

fn pace(path: &str, hours: &str, rounds: usize) -> String {
    let reader = opened(path);
    let asked: Vec<At> = asked_hours(hours).into_iter().map(|(run, hour)| place(&reader, run, hour)).collect();
    let each = 1e6 / asked.len() as f64;
    let mut out = String::new();
    for (what, release) in [("from the file", true), ("kept", false)] {
        let mut logs = Vec::new();
        for _ in 0..rounds {
            if release {
                reader.release_inactive_caches();
            }
            let start = Instant::now();
            for at in &asked {
                std::hint::black_box(frame_of(&reader, at, &LOGS));
            }
            logs.push(start.elapsed().as_secs_f64() * each);
        }
        writeln!(out, "logs of an hour, {what}: {} us", spread(logs)).unwrap();
    }
    let mut walks = Vec::new();
    for _ in 0..rounds {
        reader.release_inactive_caches();
        let start = Instant::now();
        for at in &asked {
            for before in 0..32 {
                std::hint::black_box(frame_of(&reader, &At { hour: at.hour - before, ..*at }, &LOGS));
            }
        }
        walks.push(start.elapsed().as_secs_f64() * each);
    }
    writeln!(out, "logs of 32 hours: {} us", spread(walks)).unwrap();
    let frames: Vec<_> = asked.iter().map(|at| frame_of(&reader, at, &TableId::ALL)).collect();
    let mut gaps = Vec::new();
    for _ in 0..rounds {
        let start = Instant::now();
        for frame in &frames {
            for view in &frame.tables {
                if let TableView::Complete(rows) | TableView::Truncated { rows, .. } = &**view {
                    std::hint::black_box(rows.field_gaps().count());
                }
            }
        }
        gaps.push(start.elapsed().as_secs_f64() * each);
    }
    writeln!(out, "gaps of an hour: {} us", spread(gaps)).unwrap();
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let told = match args[0].as_str() {
        "links" => links(args[1].parse().expect("a seed"), args[2].parse().expect("a count")),
        "counters" => counters(&args[1], &args[2]),
        "tables" => tables(&args[1], &args[2]),
        "pace" => pace(&args[1], &args[2], args[3].parse().expect("a count")),
        "made-logs" => return made_logs(&args[1]),
        other => panic!("no command {other}"),
    };
    std::fs::write(args.last().expect("a file for the answer"), told).expect("the answer is written");
}
