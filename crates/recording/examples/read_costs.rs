use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

use recording::{At, Cell, Choices, ColumnId, Field, Generation, Hour, Key, Keys, Kind, Limits, Line, Reader, RecordingSource, Scalar, TableId, Threads};

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, end: u64) -> u64 {
        (self.next() >> 11) % end.max(1)
    }

    fn hour(&mut self, first: Hour, last: Hour) -> Hour {
        first + self.below(u64::from(last.abs_diff(first)) + 1) as Hour
    }
}

struct Table {
    id: TableId,
    title: String,
    bytes: u64,
    first: Hour,
    last: Hour,
    fields: Vec<(Field, Kind)>,
}

impl Table {
    fn columns(&self) -> impl Iterator<Item = ColumnId> + '_ {
        self.fields.iter().map(|&(field, _)| ColumnId { table: self.id, field })
    }
}

fn hash_cell(cell: &Cell<'_>, into: &mut DefaultHasher) {
    match cell {
        Cell::Value(Scalar::Bytes(bytes)) => (0u8, bytes.as_ref()).hash(into),
        Cell::Value(scalar) => (1u8, scalar.number()).hash(into),
        Cell::Missing(reason) => (2u8, reason.0).hash(into),
        Cell::Unrecorded => 3u8.hash(into),
        Cell::Absent => 4u8.hash(into),
    }
}

trait Identity {
    fn feed(&self, into: &mut DefaultHasher);
}

impl Identity for recording::Gap {
    fn feed(&self, into: &mut DefaultHasher) {
        (self.first, self.last, &*self.reason).hash(into);
    }
}

impl Identity for recording::Refusal {
    fn feed(&self, into: &mut DefaultHasher) {
        use recording::Refusal;
        std::mem::discriminant(self).hash(into);
        match self {
            Refusal::Gap(gap) => gap.feed(into),
            Refusal::Outside { first, last } => (first, last).hash(into),
            Refusal::Beyond { through } => through.hash(into),
            Refusal::Refused { name, detail } => (name, &**detail).hash(into),
            Refusal::Cancelled | Refusal::Late | Refusal::Superseded => {}
        }
    }
}

impl Identity for recording::Standing {
    fn feed(&self, into: &mut DefaultHasher) {
        use recording::Standing;
        std::mem::discriminant(self).hash(into);
        match self {
            Standing::Complete => {}
            Standing::Truncated { missing } => missing.hash(into),
            Standing::Unavailable(why) | Standing::NotRecorded(why) | Standing::Withheld(why) => why.hash(into),
        }
    }
}

impl Identity for recording::Sampled {
    fn feed(&self, into: &mut DefaultHasher) {
        std::mem::discriminant(self).hash(into);
        match self {
            recording::Sampled::Hour(hour) => hour.hash(into),
            recording::Sampled::Unread => {}
            recording::Sampled::PerOwner { at, slots } => (at, slots).hash(into),
        }
    }
}

impl Identity for recording::ColumnAt<'_> {
    fn feed(&self, into: &mut DefaultHasher) {
        self.standing.feed(into);
        (self.at.hour, self.sampled.is_some(), self.frontier).hash(into);
        if let Some(sampled) = &self.sampled {
            sampled.feed(into);
        }
        for (key, cell) in self.values.iter().filter(|(_, cell)| *cell != Cell::Absent) {
            key.hash(into);
            hash_cell(&cell, into);
        }
    }
}

impl Identity for recording::CellsAt {
    fn feed(&self, into: &mut DefaultHasher) {
        self.standing.feed(into);
        (self.at.hour, self.cells.len()).hash(into);
        self.cells.iter().for_each(|cell| hash_cell(cell, into));
    }
}

impl Identity for recording::History {
    fn feed(&self, into: &mut DefaultHasher) {
        use recording::Point;
        (self.column, self.key, self.points.len()).hash(into);
        for point in &self.points {
            std::mem::discriminant(point).hash(into);
            match point {
                Point::Value { hour, run, cell } => {
                    (hour, run).hash(into);
                    hash_cell(cell, into);
                }
                Point::Gap(gap) => gap.feed(into),
                Point::Beyond { through } => through.hash(into),
            }
        }
    }
}

impl Identity for recording::Moves {
    fn feed(&self, into: &mut DefaultHasher) {
        std::mem::discriminant(self).hash(into);
        match self {
            recording::Moves::Whole(why) => std::mem::discriminant(why).hash(into),
            recording::Moves::Set(set) => {
                set.len().hash(into);
                for (hour, key, cell) in set {
                    (hour, key).hash(into);
                    hash_cell(cell, into);
                }
            }
        }
    }
}

impl Identity for recording::Changed {
    fn feed(&self, into: &mut DefaultHasher) {
        std::mem::discriminant(self).hash(into);
        match self {
            recording::Changed::Whole(why) => std::mem::discriminant(why).hash(into),
            recording::Changed::Keys { born, died, revived, cells } => (born, died, revived, cells).hash(into),
        }
    }
}

struct Bench {
    reader: Reader,
    line: Line,
    generation: Generation,
}

impl Bench {
    fn at(&self, hour: Hour) -> At {
        At { revision: self.reader.revision(), line: self.line.id, hour }
    }

    fn whole(&self, table: &Table, hour: Hour) {
        let mut batch = self.reader.batch(&self.generation);
        let slots: Vec<_> = table.columns().map(|column| batch.column(&self.at(hour), column, Keys::All)).collect();
        let mut answers = batch.run(None);
        for slot in slots {
            std::hint::black_box(answers.take(slot).map(|held| held.values.ordinals()).unwrap_or(0));
        }
    }

    fn whole_hash(&self, table: &Table, hour: Hour, into: &mut DefaultHasher) {
        let mut batch = self.reader.batch(&self.generation);
        let slots: Vec<_> = table.columns().map(|column| (column, batch.column(&self.at(hour), column, Keys::All))).collect();
        Self::identify_all(&mut batch.run(None), slots, Some(into));
    }

    fn told(&self, table: &Table, hours: &[Hour], follow: bool, events: bool) -> (usize, usize, usize) {
        let read = |hour: Hour| {
            let mut batch = self.reader.batch(&self.generation);
            if follow {
                batch.follow(recording::Follow::Own);
            }
            let at = self.at(hour);
            let slots: Vec<_> = table.columns().map(|column| if events { batch.column_events(&at, column, Keys::All) } else { batch.column(&at, column, Keys::All) }).collect();
            let mut answers = batch.run(None);
            slots.into_iter().map(|slot| answers.take(slot).ok().map(|held| held.values)).collect::<Vec<_>>()
        };
        let cells = |held: &recording::ColumnRef<'_>| (0..held.ordinals() as u32).map(|ordinal| held.at(ordinal).into_owned()).collect::<Vec<_>>();
        let (mut asked, mut told, mut wrong) = (0, 0, 0);
        let mut before: Vec<Option<Vec<Cell<'static>>>> = Vec::new();
        for (at, &hour) in hours.iter().enumerate() {
            let now = read(hour);
            let owned: Vec<Option<Vec<Cell<'static>>>> = now.iter().map(|held| held.as_ref().map(cells)).collect();
            let Some(from) = at.checked_sub(1).map(|at| hours[at]) else {
                before = owned;
                continue;
            };
            for ((held, now_cells), before) in now.iter().zip(&owned).zip(&before) {
                let (Some(held), Some(now_cells), Some(before)) = (held, now_cells, before) else { continue };
                asked += 1;
                let cell = |held: &[Cell<'static>], ordinal: usize| held.get(ordinal).cloned().unwrap_or(Cell::Absent);
                if let Some(touched) = held.touched_since(from) {
                    told += 1;
                    let touched: std::collections::HashSet<u32> = touched.iter().copied().collect();
                    wrong += (0..now_cells.len().max(before.len())).filter(|&ordinal| cell(before, ordinal) != cell(now_cells, ordinal) && !touched.contains(&(ordinal as u32))).count();
                }
                if let Some(run) = held.events_since(from) {
                    let mut replayed = before.clone();
                    for (_, ordinal, cell) in run {
                        replayed.resize(replayed.len().max(ordinal as usize + 1), Cell::Absent);
                        replayed[ordinal as usize] = cell.into_owned();
                    }
                    wrong += (0..now_cells.len().max(replayed.len())).filter(|&ordinal| cell(&replayed, ordinal) != cell(now_cells, ordinal)).count();
                }
            }
            before = owned;
        }
        (asked, told, wrong)
    }

    fn live_keys(&self, table: &Table, hour: Hour, count: usize, random: &mut Random) -> Vec<Key> {
        let mut batch = self.reader.batch(&self.generation);
        let slot = batch.alive(&self.at(hour), table.id, Keys::All);
        let Ok(alive) = batch.run(None).take(slot) else { return Vec::new() };
        let all: Vec<Key> = alive.keys.iter().map(|(key, _)| key).collect();
        if all.is_empty() { Vec::new() } else { (0..count).map(|_| all[random.below(all.len() as u64) as usize]).collect() }
    }

    fn listed(&self, table: &Table, hour: Hour, keys: &[Key], hash: Option<&mut DefaultHasher>) {
        let mut batch = self.reader.batch(&self.generation);
        let slots: Vec<_> = table.columns().map(|column| (column, batch.column(&self.at(hour), column, Keys::Listed(keys)))).collect();
        Self::identify_all(&mut batch.run(None), slots, hash);
    }

    fn few(&self, table: &Table, hour: Hour, rows: &[u32]) {
        let mut batch = self.reader.batch(&self.generation);
        let slots: Vec<_> = table.columns().map(|column| (column, batch.cells(&self.at(hour), column, rows))).collect();
        Self::identify_all(&mut batch.run(None), slots, None);
    }

    fn identify<'r, T: recording::Answered<'r> + Identity>(answers: &mut recording::Answers<'r>, slot: recording::Slot<T>, hash: Option<&mut DefaultHasher>) {
        let answer = answers.take(slot);
        match (hash, answer) {
            (Some(hash), Ok(answer)) => {
                0u8.hash(hash);
                answer.feed(hash);
            }
            (Some(hash), Err(refusal)) => {
                1u8.hash(hash);
                refusal.feed(hash);
            }
            (None, answer) => {
                std::hint::black_box(answer.is_ok());
            }
        }
    }

    fn identify_all<'r, T: recording::Answered<'r> + Identity>(answers: &mut recording::Answers<'r>, slots: Vec<(ColumnId, recording::Slot<T>)>, mut hash: Option<&mut DefaultHasher>) {
        for (column, slot) in slots {
            if let Some(hash) = hash.as_deref_mut() {
                column.hash(hash);
            }
            Self::identify(answers, slot, hash.as_deref_mut());
        }
    }

    fn history(&self, table: &Table, column: ColumnId, key: Key, hash: Option<&mut DefaultHasher>) {
        let mut batch = self.reader.batch(&self.generation);
        let slot = batch.history(&self.line, column, key, table.first..=table.last);
        Self::identify(&mut batch.run(None), slot, hash);
    }

    fn moves(&self, table: &Table, from: Hour, to: Hour, hash: Option<&mut DefaultHasher>) {
        let mut batch = self.reader.batch(&self.generation);
        let slots: Vec<_> = table.columns().map(|column| (column, batch.moves(&self.at(from), &self.at(to), column))).collect();
        Self::identify_all(&mut batch.run(None), slots, hash);
    }

    fn changed(&self, table: &Table, from: Hour, to: Hour, hash: Option<&mut DefaultHasher>) {
        let columns: Vec<ColumnId> = table.columns().filter(|column| column.field != Field::Alive).collect();
        let mut batch = self.reader.batch(&self.generation);
        let slot = batch.changed(&self.at(from), &self.at(to), &columns);
        Self::identify(&mut batch.run(None), slot, hash);
    }

    fn sections(&self, table: &Table, hour: Hour) -> (f64, u64) {
        let Some(file) = self.reader.file() else { return (0.0, 0) };
        let Some(run) = file.runs().iter().find(|run| run.first <= hour && hour <= run.through) else { return (0.0, 0) };
        let Ok(dir) = file.run_dir(run.run) else { return (0.0, 0) };
        let Some(at) = dir.tables.iter().position(|held| held.spec.table == table.id) else { return (0.0, 0) };
        let mut extents = BTreeMap::new();
        for column in 0..dir.tables[at].columns.len() {
            if let Ok(Some(entry)) = file.epoch_entry(&dir, at, column, hour) {
                for part in entry.parts.iter().take_while(|part| part.after < hour || part.after == entry.first) {
                    extents.insert(part.extent.offset, part.extent);
                }
            }
        }
        let watch = Stopwatch::start();
        let raw = extents.values().map(|extent| file.section(extent).map_or(0, |raw| raw.len() as u64)).sum();
        (watch.spent(), raw)
    }
}

fn middle(mut times: Vec<f64>) -> f64 {
    times.sort_unstable_by(f64::total_cmp);
    times.get(times.len() / 2).copied().unwrap_or(0.0)
}

#[cfg(windows)]
fn cycles() -> Option<u64> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> isize;
        fn QueryThreadCycleTime(thread: isize, cycles: *mut u64) -> i32;
    }
    let mut cycles = 0;
    // SAFETY: the current thread's pseudo handle is always valid and `cycles` outlives the call.
    (unsafe { QueryThreadCycleTime(GetCurrentThread(), &raw mut cycles) } != 0).then_some(cycles)
}

#[cfg(not(windows))]
fn cycles() -> Option<u64> {
    None
}

static CYCLES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn count_cycles() {
    CYCLES.store(cycles().is_some(), std::sync::atomic::Ordering::Relaxed);
}

fn counts_cycles() -> bool {
    CYCLES.load(std::sync::atomic::Ordering::Relaxed)
}

struct Stopwatch(Instant, Option<u64>);

impl Stopwatch {
    fn start() -> Self {
        Self(Instant::now(), counts_cycles().then(cycles).flatten())
    }

    fn spent(&self) -> f64 {
        match self.1 {
            Some(from) => cycles().map_or(0.0, |now| (now - from) as f64 / 1e6),
            None => self.0.elapsed().as_secs_f64() * 1e3,
        }
    }
}

fn timed(rounds: usize, mut prepare: impl FnMut(usize), mut work: impl FnMut(usize)) -> f64 {
    middle(
        (0..rounds)
            .map(|round| {
                prepare(round);
                let watch = Stopwatch::start();
                work(round);
                watch.spent()
            })
            .collect(),
    )
}

fn open(path: &str, threads: Threads) -> Result<Reader, String> {
    let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    Reader::open_with(Arc::new(file), Limits::ASSIGNED, threads).map_err(|refused| refused.to_string())
}

struct Ignored(u64);

impl recording_format::EpochSink for Ignored {
    fn begin(&mut self, _: recording_format::ColumnKind, _: Hour, _: Hour, _: usize, _: usize) -> Result<(), recording_format::Refused> {
        Ok(())
    }

    fn snapshot(&mut self, _: u32, _: recording_format::Cell<'_>) -> Result<(), recording_format::Refused> {
        Ok(())
    }

    fn snapshot_run(&mut self, _: u32, _: &[u8], _: &[i64]) -> Result<(), recording_format::Refused> {
        Ok(())
    }

    fn snapshot_bytes_run(&mut self, _: u32, _: &[u8], _: &[i64], _: &[u8], _: &[(u32, u32)]) -> Result<(), recording_format::Refused> {
        Ok(())
    }

    fn part(&mut self, _: Hour, _: Hour, _: usize) -> Result<(), recording_format::Refused> {
        Ok(())
    }

    fn change(&mut self, _: Hour, _: u32, _: recording_format::Cell<'_>) -> Result<(), recording_format::Refused> {
        self.0 += 1;
        Ok(())
    }

    fn number_run(&mut self, _: &[(Hour, usize)], ordinals: &[u32], _: &[u8], _: &[i64]) -> Result<(), recording_format::Refused> {
        self.0 += ordinals.len() as u64;
        Ok(())
    }

    fn end(&mut self, _: Hour) -> Result<(), recording_format::Refused> {
        Ok(())
    }
}

fn playing(bench: &Bench, table: &Table, rounds: usize, random: &mut Random) -> [f64; 2] {
    let asker = bench.reader.kept_asker();
    let wanted: Vec<recording::Interest> = table.columns().map(|column| recording::Interest { column, keys: Keys::All }).collect();
    asker.declare(&bench.line, &wanted);
    let read = |hour: Hour, follow: recording::Follow| {
        let mut batch = bench.reader.batch(&bench.generation);
        batch.follow(follow);
        let slots: Vec<_> = table.columns().map(|column| batch.column_events(&bench.at(hour), column, Keys::All)).collect();
        let mut answers = batch.run(None);
        for slot in slots {
            let _ = std::hint::black_box(answers.take(slot));
        }
    };
    [false, true].map(|ahead| {
        let mut spent = Vec::new();
        for _ in 0..rounds {
            let from = random.hour(table.first, table.last - 600);
            bench.reader.release_inactive_caches();
            let watch = Stopwatch::start();
            for step in 0..100 {
                read(from + step * 3, recording::Follow::Own);
                if ahead && step % 8 == 0 {
                    read(from + step * 3 + 96, recording::Follow::Capped);
                }
            }
            spent.push(watch.spent());
        }
        middle(spent)
    })
}

fn telling(bench: &Bench, table: &Table, rounds: usize, random: &mut Random) -> usize {
    const WALKS: [&[Hour]; 5] = [&[1, 1, 1, 1, 1, 1, 24, 24, 5, 1], &[-1, -1, -1, -24, -5, -1, -1], &[1, -1, 1, 1, -2, 5, -5, 24, -48], &[34, 34, 34, 34, 200, 34, 34], &[300, -300, 3_000, 1, 1, -3_000, -1]];
    let mut line = String::new();
    let mut wrongs = 0;
    for (follow, events) in [(false, false), (true, false), (true, true)] {
        let (mut asked, mut told, mut wrong) = (0, 0, 0);
        for round in 0..rounds {
            let mut hour = random.hour(table.first, table.last);
            let mut hours = vec![hour];
            for step in WALKS[round % WALKS.len()] {
                hour = (hour + step).clamp(table.first, table.last);
                hours.push(hour);
            }
            let (more, said, bad) = bench.told(table, &hours, follow, events);
            (asked, told, wrong) = (asked + more, told + said, wrong + bad);
        }
        wrongs += wrong;
        line += &format!("  told {told:>6} of {asked:<6} wrong {wrong}");
    }
    println!("{:<34}{line}{}", table.title, if wrongs > 0 { "  WRONG" } else { "" });
    wrongs
}

fn layout(reader: &Reader, table: &Table, hour: Hour) -> Option<()> {
    let file = reader.file()?;
    let run = file.runs().iter().find(|run| run.first <= hour && hour <= run.through)?;
    let dir = file.run_dir(run.run).ok()?;
    let at = dir.tables.iter().position(|held| held.spec.table == table.id)?;
    println!("{} at {hour}\n{:<12}{:>8}{:>10}{:>7}{:>6}{:>9}{:>9}{:>5}{:>9}{:>9}{:>9}{:>9}", table.title, "column", "keys", "changes", "hours", "parts", "stored", "raw", "slot", "layout", "point", "window", "given");
    for (column, spec) in dir.tables[at].spec.columns.iter().enumerate() {
        let Ok(Some(entry)) = file.epoch_entry(&dir, at, column, hour) else { continue };
        let Some(part) = entry.parts.first() else { continue };
        let layout = file.section(&part.extent).map_or(0, |raw| raw[0]);
        let mut given = 0;
        let mut cost = |after: Hour, through: Hour| {
            timed(5, |_| {}, |_| {
                let mut sink = Ignored(0);
                let window = recording_format::Window { chunks: None, only: None, after, through };
                let _ = file.window_into(&entry, &window, &mut sink);
                given = sink.0;
            })
        };
        let point = cost(hour, hour);
        let side = ((entry.last - entry.first) / 16).max(1);
        let window = cost((hour - side).max(entry.first), (hour + side).min(entry.last));
        println!(
            "{:<12}{:>8}{:>10}{:>7}{:>6}{:>9}{:>9}{:>5}{:>9}{point:>9.3}{window:>9.3}{given:>9}",
            format!("{:?}", spec.field), entry.keys, entry.changes, entry.last - entry.first, entry.parts.len(), part.extent.stored, part.extent.raw, part.slot.map_or_else(|| "-".to_owned(), |slot| slot.to_string()), layout
        );
    }
    Some(())
}

fn opening(path: &str) -> Result<(), String> {
    let read = || std::fs::File::open(path).map(Arc::new).map_err(|error| error.to_string());
    let root = timed(9, |_| {}, |_| drop(read().map(|file| recording::RecordingFile::open(file).is_ok())));
    let file = recording::RecordingFile::open(read()?).map_err(|refused| refused.to_string())?;
    println!("root {root:.3} ms");
    for run in file.runs() {
        let Some(extent) = run.directory else { continue };
        let unpack = timed(9, |_| {}, |_| drop(file.section(&extent)));
        let directory = timed(9, |_| {}, |_| drop(file.run_dir(run.run)));
        let dir = file.run_dir(run.run).map_err(|refused| refused.to_string())?;
        let lexicon = timed(9, |_| {}, |_| drop(file.lexicon(&dir)));
        println!("run {:<4}{:>7} hours: directory {} KB, unpack {unpack:.3}, with decoding {directory:.3}, lexicon {lexicon:.3} ms", run.run.0, run.through - run.first, extent.raw >> 10);
    }
    println!("whole reader {:.3} ms", timed(9, |_| {}, |_| drop(open(path, Threads::Inline))));
    Ok(())
}

fn tables(reader: &Reader, line: &Line) -> Result<Vec<Table>, String> {
    let mut bytes: BTreeMap<TableId, u64> = BTreeMap::new();
    for counted in &reader.census().map_err(|refused| refused.to_string())?.parts {
        if let Some(table) = counted.place.table {
            *bytes.entry(table).or_default() += counted.bytes;
        }
    }
    let mut found: BTreeMap<TableId, Table> = BTreeMap::new();
    for stretch in line.stretches.iter() {
        for info in reader.run(stretch.run).map_or(&[][..], |run| &run.tables) {
            if info.log || info.refused.is_some() {
                continue;
            }
            found
                .entry(info.table)
                .and_modify(|held| held.last = stretch.last)
                .or_insert_with(|| Table {
                    id: info.table,
                    title: info.title.to_string(),
                    bytes: bytes.get(&info.table).copied().unwrap_or(0),
                    first: stretch.first,
                    last: stretch.last,
                    fields: std::iter::once(Field::Alive)
                        .chain((0..info.kinds.len() as u16).map(Field::Value))
                        .filter_map(|field| info.kind(field).map(|kind| (field, kind)))
                        .collect(),
                });
        }
    }
    let mut tables: Vec<Table> = found.into_values().collect();
    tables.sort_by_key(|table| std::cmp::Reverse(table.bytes));
    Ok(tables)
}

fn told_apart<'r, A: Identity, B: Identity>(answers: (Result<A, recording::Refusal>, Result<B, recording::Refusal>), same: impl FnOnce(&A, &B) -> bool) -> bool {
    let said = |refusal: &recording::Refusal| {
        let mut hash = DefaultHasher::new();
        refusal.feed(&mut hash);
        hash.finish()
    };
    match &answers {
        (Ok(a), Ok(b)) => !same(a, b),
        (Err(a), Err(b)) => said(a) != said(b),
        _ => true,
    }
}

fn asked_two_ways(bench: &Bench, table: &Table, at: Hour, keys: &[Key]) -> usize {
    let mut batch = bench.reader.batch(&bench.generation);
    let slots: Vec<_> = table.columns().map(|column| (column, batch.column(&bench.at(at), column, Keys::Listed(keys)))).collect();
    let mut answers = batch.run(None);
    let mut apart = 0;
    for (column, listed) in slots {
        let listed = answers.take(listed);
        let ordinals: Vec<u32> = listed.as_ref().map(|listed| keys.iter().filter_map(|&key| listed.values.ordinal(key)).collect()).unwrap_or_default();
        let mut batch = bench.reader.batch(&bench.generation);
        let few = batch.cells(&bench.at(at), column, &ordinals);
        let few = batch.run(None).take(few);
        if told_apart((listed, few), |listed, few| listed.standing == few.standing && few.cells.len() == ordinals.len() && ordinals.iter().zip(&few.cells).all(|(&ordinal, cell)| listed.values.at(ordinal) == *cell)) {
            println!("{} few rows differ at {at} in {:?}", table.title, column.field);
            apart += 1;
        }
    }
    apart
}

fn digest(bench: &Bench, table: &Table, rounds: usize, random: &mut Random, trace: bool) -> (u64, usize) {
    const STEPS: [Hour; 10] = [1, 1, 5, -1, -1, -5, 24, -24, 200, -300];
    let (mut all, mut apart) = (DefaultHasher::new(), 0);
    let mut note = |what: std::fmt::Arguments<'_>, read: &dyn Fn(&mut DefaultHasher)| {
        let mut hash = DefaultHasher::new();
        read(&mut hash);
        let hash = hash.finish();
        if trace {
            println!("{} {what} {hash:016x}", table.title);
        }
        hash.hash(&mut all);
    };
    for round in 0..rounds {
        let mut hour = random.hour(table.first, table.last);
        if round % 3 == 0 {
            bench.reader.release_inactive_caches();
        }
        note(format_args!("jump {hour}"), &|hash| bench.whole_hash(table, hour, hash));
        for _ in 0..STEPS.len() {
            let from = hour;
            hour = (hour + STEPS[random.below(STEPS.len() as u64) as usize]).clamp(table.first, table.last);
            note(format_args!("step {from} {hour}"), &|hash| bench.whole_hash(table, hour, hash));
        }
        let keys = bench.live_keys(table, hour, 16, random);
        let at = random.hour(table.first, table.last);
        let mut each = keys.clone();
        each.sort_unstable();
        each.dedup();
        note(format_args!("listed {at}"), &|hash| bench.listed(table, at, &keys, Some(hash)));
        if let Some(&key) = keys.first() {
            let field = table.fields[random.below(table.fields.len() as u64) as usize].0;
            note(format_args!("history {field:?} {key}"), &|hash| bench.history(table, ColumnId { table: table.id, field }, key, Some(hash)));
        }
        let from = random.hour(table.first, table.last);
        let to = (from + [1, 24, 720, -24, 3000][round % 5]).clamp(table.first, table.last);
        apart += asked_two_ways(bench, table, at, &each);
        note(format_args!("moves {from} {to}"), &|hash| bench.moves(table, from, to, Some(hash)));
        note(format_args!("changed {from} {to}"), &|hash| bench.changed(table, from, to, Some(hash)));
    }
    (all.finish(), apart)
}

fn time(bench: &Bench, table: &Table, rounds: usize, random: &mut Random) -> [f64; 17] {
    let hours: Vec<Hour> = (0..rounds).map(|_| random.hour(table.first + 48, table.last - 48)).collect();
    let keys: Vec<Vec<Key>> = hours.iter().map(|&hour| bench.live_keys(table, hour, 16, random)).collect();
    let rows: Vec<u32> = (0..16).map(|at| at * 97).collect();
    let release = |_: usize| bench.reader.release_inactive_caches();
    let nothing = |_: usize| {};
    let field = |round: usize| ColumnId { table: table.id, field: table.fields[round % table.fields.len()].0 };
    let sections: Vec<(f64, u64)> = hours
        .iter()
        .map(|&hour| {
            bench.reader.release_inactive_caches();
            bench.sections(table, hour)
        })
        .collect();
    let raw = middle(sections.iter().map(|&(_, raw)| raw as f64 / f64::from(1 << 20)).collect());
    let unpack = middle(sections.iter().map(|&(ms, _)| ms).collect());
    let cold = timed(rounds, release, |round| bench.whole(table, hours[round]));
    let warm = timed(rounds, nothing, |round| bench.whole(table, hours[(round * 7 + 3) % rounds]));
    let near = timed(rounds, |round| bench.whole(table, hours[round]), |round| bench.whole(table, (hours[round] - 400).max(table.first)));
    let walk = |step: Hour| {
        let (middles, worst): (Vec<f64>, Vec<f64>) = hours
            .iter()
            .map(|&hour| {
                bench.whole(table, hour);
                let steps: Vec<f64> = (1..=24).map(|at| timed(1, nothing, |_| bench.whole(table, (hour + step * at).clamp(table.first, table.last)))).collect();
                (middle(steps.clone()), steps.into_iter().fold(0.0, f64::max))
            })
            .unzip();
        [middle(middles), middle(worst)]
    };
    let ([forward, forward_worst], [back, back_worst]) = (walk(1), walk(-1));
    let rows_cold = timed(rounds, release, |round| bench.listed(table, hours[round], &keys[round], None));
    let few_cold = timed(rounds, release, |round| bench.few(table, hours[round], &rows));
    let few_warm = timed(rounds, |round| bench.few(table, hours[round], &rows), |round| bench.few(table, hours[round] - 30, &rows));
    let history = timed(rounds, release, |round| {
        if let Some(&key) = keys[round].first() {
            bench.history(table, field(round), key, None);
        }
    });
    let changed = timed(rounds, release, |round| bench.changed(table, hours[round], hours[round] + 24, None));
    let moves_day = timed(rounds, release, |round| bench.moves(table, hours[round], hours[round] + 24, None));
    let moves_year = timed(1, release, |_| bench.moves(table, table.first, (table.first + 8_760).min(table.last), None));
    [raw, unpack, cold, warm, near, forward, forward_worst, back, back_worst, rows_cold, few_cold, few_warm, history, changed, moves_day, moves_year, table.bytes as f64 / f64::from(1 << 20)]
}

const COLUMNS: [&str; 17] = ["rawMiB", "unpack", "cold", "warm", "near", "fwd", "fwdmax", "back", "backmax", "16rows", "few", "fewnear", "history", "changed", "moves24", "movesYr", "fileMiB"];

fn tighten(path: &str, out: &str) -> Result<(), String> {
    use recording_format::writer::tighten::Tightener;
    use recording_format::{FileSink, FileWriter};
    let src = recording::RecordingFile::open(Arc::new(std::fs::File::open(path).map_err(|error| error.to_string())?)).map_err(|refused| refused.to_string())?;
    let pack = || -> std::io::Result<()> {
        let file = std::fs::File::options().read(true).write(true).create_new(true).open(out)?;
        let mut writer = FileWriter::create(FileSink::new(file)?)?;
        writer.copy_facts(&src)?;
        let mut go = || true;
        let mut tightener = Tightener::new(&mut go)?;
        for run in src.runs() {
            writer.append_tightened_run(&src, &src.run_dir(run.run)?, &mut tightener)?;
        }
        writer.finish_rebuilt().map(drop)
    };
    pack().map_err(|error| error.to_string())
}

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let mut path: Option<String> = None;
    let (mut largest, mut named, mut rounds, mut threads, mut seed, mut digests, mut trace, mut layouts, mut tells, mut plays, mut part) = (14, None, 9, Threads::Global, 0x9E37_79B9_7F4A_7C15, false, false, false, false, false, (0, 1));
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--largest" => largest = value()?.parse().map_err(|_| "--largest takes a number")?,
            "--tables" => named = Some(value()?),
            "--hours" => rounds = value()?.parse().map_err(|_| "--hours takes a number")?,
            "--seed" => seed = value()?.parse().map_err(|_| "--seed takes a number")?,
            "--inline" => {
                threads = Threads::Inline;
                recording::read_on_the_calling_thread();
                count_cycles();
            }
            "--open" => return opening(&path.ok_or("--open comes after FILE")?),
            "--tighten" => return tighten(&path.ok_or("--tighten comes after FILE")?, &value()?),
            "--digest" => digests = true,
            "--trace" => (digests, trace) = (true, true),
            "--layout" => layouts = true,
            "--told" => tells = true,
            "--play" => plays = true,
            "--part" => {
                let (at, of) = value()?.split_once('/').and_then(|(at, of)| Some((at.parse::<usize>().ok()?, of.parse::<usize>().ok()?))).ok_or("--part takes I/N")?;
                part = (at, of.max(1));
            }
            _ => path = Some(arg),
        }
    }
    let path = path.ok_or("usage: read_costs FILE [--largest N | --tables A,B] [--hours N] [--inline] [--seed N] [--part I/N] [--digest | --trace | --told | --play | --layout]\n       read_costs FILE --open | --tighten OUT\n--inline counts one thread's cycles, in millions, which hold on a busy machine; two builds that print the same --trace answer the same")?;
    let opened = timed(7, |_| {}, |_| {
        std::hint::black_box(open(&path, threads).is_ok());
    });
    let reader = open(&path, threads)?;
    let hours = |line: &Line| line.stretches.iter().map(|stretch| i64::from(stretch.last) - i64::from(stretch.first)).sum::<i64>();
    let lines = reader.branches().branches.iter().map(|branch| reader.line(branch.id, &Choices::default())).collect::<Result<Vec<Line>, _>>().map_err(|refused| refused.to_string())?;
    let line = lines.into_iter().max_by_key(hours).ok_or("the recording holds no branch")?;
    let mut chosen: Vec<Table> = tables(&reader, &line)?
        .into_iter()
        .filter(|table| table.last - table.first > 200 && named.as_ref().is_none_or(|named| named.split(',').any(|name| name == table.title)))
        .take(if named.is_some() { usize::MAX } else { largest })
        .skip(part.0)
        .step_by(part.1)
        .collect();
    if !digests && let Some(longest) = line.stretches.iter().max_by_key(|stretch| i64::from(stretch.last) - i64::from(stretch.first)) {
        chosen.iter_mut().for_each(|table| (table.first, table.last) = (longest.first, longest.last));
    }
    println!("{} hours in {} stretches", hours(&line), line.stretches.len());
    let bench = Bench { reader, line, generation: Generation::new(0) };
    println!("open {opened:.2} ms");
    if layouts {
        for table in &chosen {
            layout(&bench.reader, table, Random(seed).hour(table.first, table.last));
        }
        return Ok(());
    }
    if plays {
        let mut sums = [0.0; 2];
        for table in &chosen {
            let row = playing(&bench, table, rounds, &mut Random(seed));
            println!("{:<34}{:>10.2}{:>10.2}", table.title, row[0], row[1]);
            sums.iter_mut().zip(row).for_each(|(sum, value)| *sum += value);
        }
        println!("{:<34}{:>10.2}{:>10.2}", "sum", sums[0], sums[1]);
        return Ok(());
    }
    if tells {
        let wrong: usize = chosen.iter().map(|table| telling(&bench, table, rounds, &mut Random(seed))).sum();
        return if wrong == 0 { Ok(()) } else { Err(format!("{wrong} cells changed without being told")) };
    }
    if digests {
        let mut apart = 0;
        for table in &chosen {
            let (hash, wrong) = digest(&bench, table, rounds, &mut Random(seed), trace);
            println!("{:<34}{hash:016x}", table.title);
            apart += wrong;
        }
        return if apart == 0 { Ok(()) } else { Err(format!("{apart} questions asked two ways were answered differently")) };
    }
    println!("{:<30}{}", if counts_cycles() { "p50 Mcycles" } else { "p50 ms" }, COLUMNS.map(|name| format!("{name:>9}")).concat());
    let mut sums = [0.0; COLUMNS.len()];
    for table in &chosen {
        let row = time(&bench, table, rounds, &mut Random(seed));
        println!("{:<30}{}", table.title, row.map(|value| format!("{value:>9.3}")).concat());
        sums.iter_mut().zip(row).for_each(|(sum, value)| *sum += value);
    }
    println!("{:<30}{}", "sum", sums.map(|value| format!("{value:>9.3}")).concat());
    println!("{:?}", bench.reader.memory());
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

const _: fn() = || {
    fn shared<T: Send + Sync>() {}
    shared::<RecordingSource>();
};
