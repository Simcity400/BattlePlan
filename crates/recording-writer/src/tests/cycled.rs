use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use recording_format::scan::column_at;
use recording_format::writer::cycle::{Image, Pending, Layout, Spent, layout};
use recording_format::{Codec, Field, HOURS_A_YEAR, Hour, OwnedCell, ReadAt, RecordingFile, Revision, RunId, RunStart, Shape, Sink, StartReason};
use replay_columnar::manifest::Status;
use replay_columnar::state::{Cell as Put, Kind as Held};
use replay_columnar::store::Store;
use replay_columnar::unit::Discard;

use super::{BRANCH, Cadence, History, RULES, RUN, Steps, UNCOMMITTED, apply, campaign, check_every_hour, forms_of, fresh_store, history, hour_of, record, settings, start, timings_of, written_runs};
use crate::cycle::{CHAINS, CYCLE_HOURS, Cycles, Outcome, Pace, Reader, TAIL_BUDGET, Timing};
use crate::{HourWriter, NoForms, Settings};

fn cycled(timing: Timing, every: u64, budget: u64) -> Cycles {
    Cycles::new(Codec::Packed).every(every).budget(budget).timed(timing)
}

fn copied(bytes: &[u8]) -> io::Result<Arc<dyn ReadAt + Send + Sync>> {
    Ok(Arc::new(bytes.to_vec()))
}

fn vec_reader(sink: &Vec<u8>) -> io::Result<Arc<dyn ReadAt + Send + Sync>> {
    copied(sink)
}

fn installed(cycles: &mut Cycles) -> usize {
    cycles.take_outcomes().iter().filter(|outcome| matches!(outcome, Outcome::Installed { settled: true, .. })).count()
}

fn step<S: Sink + Send>(writer: &mut HourWriter<S>, store: &mut Store, history: &History, at: usize) -> io::Result<bool> {
    let hour = hour_of(history, at);
    apply(store, hour, &history.steps[at])?;
    writer.timed(timings_of(hour));
    writer.hour(store, hour)?;
    if !writer.due() {
        return Ok(false);
    }
    writer.commit(Some(&*store), b"the caller's own state")?;
    Ok(true)
}

fn write_cycled<S: Sink + Send>(writer: &mut HourWriter<S>, store: &mut Store, history: &History, from: usize, cycles: &mut Cycles, reader: &Reader<S>) -> io::Result<()> {
    for at in from..history.steps.len() {
        if step(writer, store, history, at)? {
            cycles.at_commit(writer, reader)?;
        }
    }
    writer.finish_run(b"the caller's own state")?;
    cycles.end(writer, reader)
}

fn begun<S: Sink>(sink: S, history: &History, settings: &Settings) -> io::Result<(HourWriter<S>, Store)> {
    let mut writer = HourWriter::create(sink, settings.clone(), Box::new(NoForms))?;
    let mut store = fresh_store();
    store.begin_run(history.first);
    writer.begin_run(RUN, BRANCH, start(history.first), None)?;
    Ok((writer, store))
}

fn record_cycled<S: Sink + Send>(sink: S, history: &History, settings: &Settings, cycles: &mut Cycles, reader: &Reader<S>) -> (Option<S>, io::Result<()>) {
    let mut writer = match HourWriter::create(sink, settings.clone(), Box::new(NoForms)) {
        Ok(writer) => writer,
        Err(error) => return (None, Err(error)),
    };
    let mut store = fresh_store();
    store.begin_run(history.first);
    let result = writer.begin_run(RUN, BRANCH, start(history.first), None).and_then(|()| write_cycled(&mut writer, &mut store, history, 0, cycles, reader));
    (Some(writer.into_sink()), result)
}

fn opened(bytes: &[u8]) -> RecordingFile {
    RecordingFile::open(Arc::new(bytes.to_vec())).expect("the recording opens")
}

fn parts_per_epoch(bytes: &[u8]) -> usize {
    let file = opened(bytes);
    let mut most = 0;
    for run in file.runs() {
        let dir = file.run_dir(run.run).expect("the run's directory");
        for table in &dir.tables {
            for column in &table.columns {
                let mut entries = column.recent.clone();
                for extent in column.years.iter().flatten() {
                    entries.extend(file.year_page(extent).expect("a year page").epochs);
                }
                most = entries.iter().map(|entry| entry.parts.len()).max().unwrap_or(0).max(most);
            }
        }
    }
    most
}

fn superseded(bytes: &[u8]) -> u64 {
    opened(bytes).census().expect("its census").by_part().get(&recording_format::census::Part::Superseded).copied().unwrap_or(0)
}

const TIMINGS: [Timing; 2] = [Timing::Inline, Timing::Background];

struct Stepped {
    spent: Arc<Spent>,
    asks: std::sync::Mutex<Asks>,
    changed: std::sync::Condvar,
}

#[derive(Default)]
struct Asks {
    answered: u64,
    laid_before: Vec<u64>,
}

impl Stepped {
    fn new(spent: &Arc<Spent>) -> Arc<Stepped> {
        Arc::new(Stepped { spent: Arc::clone(spent), asks: std::sync::Mutex::default(), changed: std::sync::Condvar::new() })
    }

    fn answer(&self, asks: u64) {
        let mut steps = self.asks.lock().expect("the gate");
        let until = steps.answered + asks;
        while steps.answered < until {
            if steps.laid_before.len() as u64 > steps.answered {
                steps.answered += 1;
                self.changed.notify_all();
            } else {
                steps = self.changed.wait(steps).expect("the gate");
            }
        }
    }

    fn asked(&self) -> Vec<u64> {
        self.asks.lock().expect("the gate").laid_before.clone()
    }
}

impl Pace for Stepped {
    fn wait(&self, urgent: &AtomicBool) -> bool {
        let mut steps = self.asks.lock().expect("the gate");
        steps.laid_before.push(self.spent.pieces.load(Ordering::Acquire));
        let ask = steps.laid_before.len() as u64;
        self.changed.notify_all();
        while steps.answered < ask && !urgent.load(Ordering::Acquire) {
            steps = self.changed.wait(steps).expect("the gate");
        }
        true
    }

    fn wake(&self) {
        let _steps = self.asks.lock().expect("the gate");
        self.changed.notify_all();
    }
}

fn assert_asked_before_every_piece(gate: &Stepped, what: &str) {
    let asked = gate.asked();
    assert!(!asked.is_empty(), "{what}: the background passes asked the game's gate");
    for (ask, laid) in asked.iter().enumerate() {
        assert_eq!(*laid, ask as u64, "{what}: the gate's ask {ask} came after {laid} pieces were laid: a piece was laid without the game's answer");
    }
}

fn pieces_laid_from(bytes: &[u8], pending: Pending, budget: u64) -> u64 {
    let spent = Spent::default();
    let input = opened(&bytes[..pending.length as usize]);
    layout(&input, pending.from, &Layout { codec: Codec::Packed, budget, threads: 1, chains: CHAINS, pace: &|| true, spent: Some(&spent) }).expect("the image laid out at the snapshot");
    spent.pieces.load(Ordering::Acquire)
}

#[test]
fn what_the_recorder_held_each_hour_reads_back_exactly_from_a_recording_compacted_while_it_was_written() {
    for seed in 0..10 {
        let history = history(seed, 100 + seed as Hour, 150);
        for rule in RULES {
            let settings = settings(Cadence { hours: 1 + (seed % 5) as Hour, bytes: if seed % 3 == 0 { 700 } else { u64::MAX } }, rule);
            let reference = record(Vec::new(), &history, &Settings { cadence: UNCOMMITTED, ..settings.clone() }).0.expect("the uncommitted recording");
            for timing in TIMINGS {
                for budget in [96, u64::MAX] {
                    let mut cycles = cycled(timing, 6 + seed % 9, budget);
                    let (sink, result) = record_cycled(Vec::new(), &history, &settings, &mut cycles, &vec_reader);
                    result.expect("an unbroken recording compacted as it goes");
                    let bytes = sink.expect("the recording's bytes");
                    let count = installed(&mut cycles);
                    assert!(count > 1, "seed {seed} {timing:?}: the recording was compacted more than once ({count})");
                    assert_eq!(superseded(&bytes), 0, "seed {seed} {timing:?} budget {budget}: a recording ended cleanly holds no byte its last revision does not name");
                    let parts = parts_per_epoch(&bytes);
                    let most = if budget == u64::MAX { 2 } else { 2 + count };
                    assert!(parts <= most, "seed {seed} {timing:?} budget {budget}: an epoch holds {parts} parts after a clean end, more than {most}");
                    if budget == u64::MAX {
                        let slack = bytes.len().saturating_sub(reference.len());
                        assert!(slack <= reference.len() / 50 + 512, "seed {seed} {timing:?}: {} bytes after a clean end against {} without commits", bytes.len(), reference.len());
                    }
                    check_every_hour(bytes, &history);
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum SinkOp {
    Append(Vec<u8>),
    Sync,
    WriteAt(u64, Vec<u8>),
    SetLen(u64),
}

#[derive(Clone, Debug)]
struct Crashing {
    bytes: Vec<u8>,
    synced: Vec<u8>,
    ops: u64,
    stop: u64,
    states: Option<Vec<(u64, u64)>>,
    log: Option<Vec<SinkOp>>,
}

fn hash_of(bytes: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

impl Crashing {
    fn holding(bytes: Vec<u8>) -> Crashing {
        Crashing::stopping(bytes, u64::MAX)
    }

    fn stopping(bytes: Vec<u8>, stop: u64) -> Crashing {
        Crashing { synced: bytes.clone(), bytes, ops: 0, stop, states: None, log: None }
    }

    fn unbroken(bytes: Vec<u8>) -> Crashing {
        Crashing { states: Some(Vec::new()), ..Crashing::holding(bytes) }
    }

    fn recording() -> Crashing {
        Crashing { log: Some(Vec::new()), ..Crashing::holding(Vec::new()) }
    }

    fn state_after(&self, op: u64) -> (u64, u64) {
        self.states.as_ref().expect("the unbroken recorder's states")[op as usize - 1]
    }

    fn tick(&mut self) -> io::Result<()> {
        self.ops += 1;
        if let Some(states) = &mut self.states {
            states.push((hash_of(&self.bytes), hash_of(&self.synced)));
        }
        if self.ops >= self.stop { Err(io::Error::other("the recorder stops here")) } else { Ok(()) }
    }

    fn stopped(&self) -> io::Result<()> {
        if self.ops >= self.stop { Err(io::Error::other("the recorder has stopped")) } else { Ok(()) }
    }
}

impl Sink for Crashing {
    fn len(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.stopped()?;
        self.bytes.extend_from_slice(bytes);
        if let Some(log) = &mut self.log {
            log.push(SinkOp::Append(bytes.to_vec()));
        }
        self.tick()
    }

    fn sync(&mut self) -> io::Result<()> {
        self.stopped()?;
        if self.states.is_some() || self.stop != u64::MAX {
            self.synced.clone_from(&self.bytes);
        }
        if let Some(log) = &mut self.log {
            log.push(SinkOp::Sync);
        }
        self.tick()
    }

    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        ReadAt::read_at(self.bytes.as_slice(), at, out)
    }

    fn write_at(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        self.stopped()?;
        Sink::write_at(&mut self.bytes, at, bytes)?;
        if let Some(log) = &mut self.log {
            log.push(SinkOp::WriteAt(at, bytes.to_vec()));
        }
        self.tick()
    }

    fn set_len(&mut self, length: u64) -> io::Result<()> {
        self.stopped()?;
        Sink::set_len(&mut self.bytes, length)?;
        if let Some(log) = &mut self.log {
            log.push(SinkOp::SetLen(length));
        }
        self.tick()
    }
}

fn crashing_reader(sink: &Crashing) -> io::Result<Arc<dyn ReadAt + Send + Sync>> {
    copied(&sink.bytes)
}

fn take_up_cycled(survived: Vec<u8>, history: &History, settings: &Settings, made: &dyn Fn() -> Cycles) -> Vec<u8> {
    let mut cycles = made();
    let file = match RecordingFile::open(Arc::new(survived.clone())) {
        Ok(file) => file,
        Err(_) => {
            let (sink, result) = record_cycled(Crashing::holding(Vec::new()), history, settings, &mut cycles, &crashing_reader);
            result.expect("a recording begun again");
            return sink.expect("the recording's bytes").bytes;
        }
    };
    let mut bytes = survived;
    bytes.truncate(file.revision().length as usize);
    let open = file.root().open.first().copied();
    let (mut writer, _) = HourWriter::resume(Crashing::holding(bytes), &file, settings.clone(), Box::new(NoForms)).expect("the recording is taken up");
    cycles.taken_up(&mut writer).expect("a move left part way is finished");
    match open {
        Some(held) => {
            let committed = opened(&writer.sink().bytes);
            let mut store = fresh_store();
            writer.rebuild(&committed, &mut store, &mut |_| Ok(())).expect("the recorder's tables are rebuilt from the recording");
            cycles.at_commit(&mut writer, &crashing_reader).expect("the compaction due at the revision taken up");
            let through = (held.through - history.first + 1) as usize;
            write_cycled(&mut writer, &mut store, history, through, &mut cycles, &crashing_reader).expect("the recording goes on");
        }
        None => cycles.end(&mut writer, &crashing_reader).expect("the end's compaction"),
    }
    writer.into_sink().bytes
}

fn crash_cycled(history: &History, settings: &Settings, made: &dyn Fn() -> Cycles, every: u64, check_determinism: bool) {
    let mut cycles = made();
    let (sink, result) = record_cycled(Crashing::recording(), history, settings, &mut cycles, &crashing_reader);
    result.expect("an unbroken recording");
    let unbroken = sink.expect("the recording's bytes");
    let installs = cycles.take_outcomes().iter().filter(|outcome| matches!(outcome, Outcome::Installed { .. })).count();
    assert!(installs > 1, "the history is compacted more than once while it is written ({installs} installs)");
    let ops = unbroken.log.as_ref().expect("recorded sink ops");
    if check_determinism {
        let (again, result) = record_cycled(Crashing::recording(), history, settings, &mut made(), &crashing_reader);
        result.expect("the same recording written again");
        let again = again.expect("the recording's bytes");
        assert_eq!(again.ops, unbroken.ops, "written again, the recorder writes and syncs as often");
        assert_eq!(again.log.as_ref().expect("recorded sink ops"), ops, "written again, the recorder issues the same writes and syncs");
        assert!(again.bytes == unbroken.bytes, "written again, the recorder produces the same file");
    }
    let mut taken: std::collections::HashSet<Option<Vec<u8>>> = std::collections::HashSet::new();
    let mut bytes = Vec::new();
    let mut synced = Vec::new();
    for (idx, op) in ops.iter().enumerate() {
        let stop = (idx + 1) as u64;
        let critical = match op {
            SinkOp::Append(data) => {
                bytes.extend_from_slice(data);
                false
            }
            SinkOp::Sync => {
                synced.clone_from(&bytes);
                true
            }
            SinkOp::WriteAt(at, data) => {
                Sink::write_at(&mut bytes, *at, data).expect("replay write_at");
                true
            }
            SinkOp::SetLen(length) => {
                Sink::set_len(&mut bytes, *length).expect("replay set_len");
                true
            }
        };
        if stop < 2 || (!critical && (stop - 2) % every != 0) {
            continue;
        }
        for lost in [false, true] {
            let survived = if lost { &synced } else { &bytes };
            let committed = RecordingFile::open(Arc::new(survived.clone())).ok().map(|file| survived[..file.revision().length as usize].to_vec());
            if !taken.insert(committed) {
                continue;
            }
            let finished = take_up_cycled(survived.clone(), history, settings, made);
            assert!(finished == unbroken.bytes, "stopped after operation {stop} (unsynced lost: {lost}), taken up and finished, the file is the unbroken one");
        }
    }
}

#[test]
fn a_recorder_stopped_after_any_write_or_sync_of_a_compaction_while_recording_takes_up_its_last_revision_and_finishes_the_same_file() {
    let histories = [history(0, 40, 70), history(1, 41, 70)];
    let hour_cadence = Cadence { hours: 5, bytes: u64::MAX };
    let byte_cadence = Cadence { hours: 24, bytes: 700 };
    let combos = [
        (0usize, RULES[0], Timing::Inline, u64::MAX, hour_cadence, true),
        (1, RULES[1], Timing::Background, 64, byte_cadence, false),
        (0, RULES[1], Timing::Background, u64::MAX, hour_cadence, false),
        (1, RULES[0], Timing::Inline, 64, byte_cadence, false),
        (0, RULES[0], Timing::Background, 64, byte_cadence, false),
        (1, RULES[1], Timing::Inline, u64::MAX, hour_cadence, false),
    ];
    for (seed, rule, timing, budget, cadence, check_determinism) in combos {
        let made = move || cycled(timing, 10 + seed as u64, budget);
        crash_cycled(&histories[seed], &settings(cadence, rule), &made, 3, check_determinism);
    }
}

type Op = (u64, &'static str, Option<Vec<u8>>);

#[derive(Default)]
struct Ledger {
    loop_thread: Option<std::thread::ThreadId>,
    loop_ops: Vec<Op>,
    other_ops: u64,
}

struct Counting {
    bytes: Vec<u8>,
    hour: Arc<AtomicU64>,
    ledger: Arc<std::sync::Mutex<Ledger>>,
}

impl Counting {
    fn note(&self, op: &'static str, bytes: Option<&[u8]>) {
        let mut ledger = self.ledger.lock().expect("the ledger");
        if Some(std::thread::current().id()) == ledger.loop_thread {
            let footer = |held: &[u8]| held.len() == recording_format::envelope::FOOTER_BYTES && held.ends_with(recording_format::envelope::FOOTER_MAGIC);
            let data = bytes.filter(|held| !footer(held) && held.first().is_some_and(|tag| [3, 4, 8, 9, 10, 11, 12, 13].contains(tag))).map(<[u8]>::to_vec);
            let hour = self.hour.load(Ordering::Acquire);
            ledger.loop_ops.push((hour, op, data));
        } else {
            ledger.other_ops += 1;
        }
    }
}

impl Sink for Counting {
    fn len(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.note("append", Some(bytes));
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }

    fn sync(&mut self) -> io::Result<()> {
        self.note("sync", None);
        Ok(())
    }

    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        ReadAt::read_at(self.bytes.as_slice(), at, out)
    }

    fn write_at(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        self.note("write_at", Some(bytes));
        Sink::write_at(&mut self.bytes, at, bytes)
    }

    fn set_len(&mut self, length: u64) -> io::Result<()> {
        self.note("set_len", None);
        Sink::set_len(&mut self.bytes, length)
    }
}

fn counting_reader(sink: &Counting) -> io::Result<Arc<dyn ReadAt + Send + Sync>> {
    copied(&sink.bytes)
}

fn counted(history: &History, settings: &Settings, cycles: Option<Cycles>) -> Ledger {
    let ledger = Arc::new(std::sync::Mutex::new(Ledger { loop_thread: Some(std::thread::current().id()), ..Ledger::default() }));
    let hour = Arc::new(AtomicU64::new(0));
    let sink = Counting { bytes: Vec::new(), hour: Arc::clone(&hour), ledger: Arc::clone(&ledger) };
    let (mut writer, mut store) = begun(sink, history, settings).expect("a new recording");
    let mut cycles = cycles;
    for at in 0..history.steps.len() {
        hour.store(at as u64, Ordering::Release);
        if step(&mut writer, &mut store, history, at).expect("an hour written")
            && let Some(cycles) = &mut cycles
        {
            cycles.at_commit(&mut writer, &counting_reader).expect("a compaction step");
        }
    }
    hour.store(u64::MAX, Ordering::Release);
    writer.finish_run(b"the caller's own state").expect("the run finishes");
    drop(writer);
    drop(cycles);
    std::mem::take(&mut *ledger.lock().expect("the ledger"))
}

#[test]
fn the_hour_loop_writes_and_syncs_the_same_with_compaction_running() {
    for seed in [3, 8] {
        let history = history(seed, 60, 400);
        let settings = settings(Cadence { hours: 6, bytes: u64::MAX }, RULES[0]);
        let alone = counted(&history, &settings, None);
        for timing in TIMINGS {
            let with = counted(&history, &settings, Some(cycled(timing, 24, 128)));
            assert!(with.other_ops > 0, "seed {seed} {timing:?}: the compaction wrote, on its own thread");
            assert_eq!(with.loop_ops.len(), alone.loop_ops.len(), "seed {seed} {timing:?}: the loop wrote and synced as often as without compaction");
            for (at, (held, wanted)) in with.loop_ops.iter().zip(&alone.loop_ops).enumerate() {
                assert_eq!((held.0, held.1), (wanted.0, wanted.1), "seed {seed} {timing:?}: the loop's operation {at} is the same operation in the same hour");
                assert!(held.2 == wanted.2, "seed {seed} {timing:?}: the loop's operation {at} in hour {} wrote the same data ({:?} against {:?})", held.0, held.2.as_ref().map(|bytes| (bytes[0], bytes.len())), wanted.2.as_ref().map(|bytes| (bytes[0], bytes.len())));
            }
        }
    }
}

fn tail_raw_in(file: &RecordingFile, from: u64) -> u64 {
    let mut raw = 0;
    let mut note = |extent: &recording_format::Extent| {
        if extent.offset >= from {
            raw += u64::from(extent.raw);
        }
    };
    for run in file.runs() {
        let dir = file.run_dir(run.run).expect("the run's directory");
        dir.lexicon.iter().for_each(&mut note);
        for table in &dir.tables {
            table.key_blocks.iter().for_each(|block| note(&block.extent));
            table.log_blocks.iter().for_each(|block| note(&block.extent));
            table.amendments.iter().for_each(|block| note(&block.extent));
            for column in &table.columns {
                for entry in &column.recent {
                    entry.parts.iter().for_each(|part| note(&part.extent));
                }
                for extent in column.years.iter().flatten() {
                    for entry in file.year_page(extent).expect("a year page").epochs {
                        entry.parts.iter().for_each(|part| note(&part.extent));
                    }
                }
            }
        }
    }
    raw
}

fn tail_raw(bytes: &[u8], from: u64) -> u64 {
    tail_raw_in(&opened(bytes), from)
}

#[test]
fn a_compaction_re_encodes_at_most_its_tail_waits_for_the_game_before_every_piece_and_keeps_its_tail_within_budget() {
    let history = history(21, 30, 600);
    let settings = settings(Cadence { hours: 4, bytes: u64::MAX }, RULES[1]);
    let budget = 160;
    let mut cycles = cycled(Timing::Background, 24, budget);
    let gate = Stepped::new(cycles.spent());
    cycles.paced(gate.clone());
    let (mut writer, mut store) = begun(Vec::new(), &history, &settings).expect("a new recording");
    let (mut checked, mut laid_tail) = (0, None);
    for at in 0..history.steps.len() {
        if !step(&mut writer, &mut store, &history, at).expect("an hour written") {
            continue;
        }
        let spent = Arc::clone(cycles.spent());
        let before = spent.encoded.load(Ordering::Acquire);
        cycles.at_commit(&mut writer, &vec_reader).expect("a compaction step");
        let encoded = spent.encoded.load(Ordering::Acquire) - before;
        match laid_tail.take() {
            Some(tail) => assert!(encoded <= tail, "hour {at}: a compaction encoded {encoded} bytes, more than the {tail} raw bytes of its tail"),
            None => assert_eq!(encoded, 0, "hour {at}: a pass the game holds at its gate encodes nothing before its install point"),
        }
        if installed(&mut cycles) > 0 {
            let now = writer.file().settled().expect("the settled record");
            let logs = open_logs(writer.sink(), now.settled..now.pieces);
            let pieces = now.pieces - now.settled - logs;
            assert!(pieces <= budget, "hour {at}: the tail's open pieces and blocks hold {pieces} bytes, more than the budget of {budget}");
            checked += 1;
        }
        if cycles.running() {
            let pending = writer.file().pending().expect("the pending cycle's record").expect("a pass under way is recorded in the recording");
            laid_tail = Some(tail_raw(&writer.sink()[..pending.length as usize], pending.from));
        }
    }
    writer.finish_run(b"the caller's own state").expect("the run finishes");
    cycles.stop();
    assert!(checked > 3, "the budget was checked after {checked} compactions");
    assert_asked_before_every_piece(&gate, "held at the gate until its install point");
}

#[test]
fn a_compaction_in_the_background_waits_for_the_game_before_every_piece() {
    let history = history(22, 30, 400);
    let settings = settings(Cadence { hours: 4, bytes: u64::MAX }, RULES[0]);
    let budget = 160;
    let mut files = Vec::new();
    for answered in [true, false] {
        let what = if answered { "the game answered every ask before the install point" } else { "the game answered no ask, the install point needed it" };
        let mut cycles = cycled(Timing::Background, 24, budget);
        let gate = Stepped::new(cycles.spent());
        cycles.paced(gate.clone());
        let (mut writer, mut store) = begun(Vec::new(), &history, &settings).expect("a new recording");
        let mut passes = 0;
        for at in 0..history.steps.len() {
            if !step(&mut writer, &mut store, &history, at).expect("an hour written") {
                continue;
            }
            cycles.at_commit(&mut writer, &vec_reader).expect("a compaction step");
            if !cycles.running() {
                continue;
            }
            passes += 1;
            if answered {
                let pending = writer.file().pending().expect("the pending cycle's record").expect("a pass under way is recorded in the recording");
                gate.answer(pieces_laid_from(writer.sink(), pending, budget));
            }
        }
        writer.finish_run(b"the caller's own state").expect("the run finishes");
        cycles.end(&mut writer, &vec_reader).expect("the session's end");
        assert!(passes > 1, "{what}: {passes} background passes");
        let outcomes = cycles.take_outcomes();
        assert!(outcomes.iter().all(|outcome| matches!(outcome, Outcome::Installed { .. })), "{what}: every pass that reached its install point was installed: {outcomes:?}");
        assert_asked_before_every_piece(&gate, what);
        files.push(writer.into_sink());
    }
    assert!(files[0] == files[1], "a pass the game let finish before its install point and one it held until the install point leave the same file: {} bytes against {}", files[0].len(), files[1].len());
    check_every_hour(files.swap_remove(0), &history);
}

fn live_reader(sink: &SharedFile) -> io::Result<Arc<dyn ReadAt + Send + Sync>> {
    Ok(Arc::new(sink.clone()))
}

struct Long {
    writer: HourWriter<SharedFile>,
    store: Store,
    cycles: Cycles,
    peaks: Vec<(usize, u64, u64, u64, u64)>,
}

fn long_session(days: usize, budget: u64) -> Long {
    let first = 1_000;
    let mut steps = Steps::new(5, first);
    let settings = settings(super::Cadence::RECORDING, RULES[0]);
    let mut cycles = cycled(Timing::Inline, CYCLE_HOURS, budget);
    let mut writer = HourWriter::create(SharedFile(Arc::default()), settings, Box::new(NoForms)).expect("a new recording");
    let mut store = fresh_store();
    store.begin_run(first);
    writer.begin_run(RUN, BRANCH, start(first), None).expect("the run begins");
    let mut peaks = Vec::new();
    let mut installed_at = 0u64;
    for at in 0..days * 24 {
        let hour = first + at as Hour;
        apply(&mut store, hour, &steps.step()).expect("an hour applied");
        writer.timed(timings_of(hour));
        writer.hour(&store, hour).expect("an hour written");
        if !writer.due() {
            continue;
        }
        writer.commit(Some(&store), b"the caller's own state").expect("a commit");
        let settled = writer.file().settled().expect("the settled record");
        let length = Sink::len(writer.sink());
        let tail = length - settled.from(false);
        let blocks = tail_blocks_in(&RecordingFile::open(Arc::new(writer.sink().clone())).expect("the recording opens"), settled.from(false));
        cycles.spent().held.store(0, Ordering::Release);
        cycles.at_commit(&mut writer, &live_reader).expect("a compaction step");
        let held = cycles.spent().held.load(Ordering::Acquire);
        if held > 0 {
            peaks.push((at, held, tail, length - installed_at, blocks));
            installed_at = Sink::len(writer.sink());
        }
    }
    Long { writer, store, cycles, peaks }
}

fn open_logs_in(file: &RecordingFile, within: std::ops::Range<u64>) -> u64 {
    let mut held = 0;
    for run in file.runs() {
        let dir = file.run_dir(run.run).expect("the run's directory");
        for table in &dir.tables {
            held += table.log_blocks.iter().filter(|block| within.contains(&block.extent.offset) && (block.rows as usize) < recording_format::writer::LOG_BLOCK_ROWS).map(|block| u64::from(block.extent.stored)).sum::<u64>();
        }
    }
    held
}

fn open_logs(bytes: &[u8], within: std::ops::Range<u64>) -> u64 {
    open_logs_in(&opened(bytes), within)
}

fn tail_blocks_in(file: &RecordingFile, from: u64) -> u64 {
    let mut held = 0;
    for run in file.runs() {
        let dir = file.run_dir(run.run).expect("the run's directory");
        held += dir.lexicon.iter().filter(|extent| extent.offset >= from).map(|extent| u64::from(extent.stored)).sum::<u64>();
        for table in &dir.tables {
            held += table.key_blocks.iter().filter(|block| block.extent.offset >= from).map(|block| u64::from(block.extent.stored)).sum::<u64>();
            held += table.amendments.iter().filter(|block| block.extent.offset >= from).map(|block| u64::from(block.extent.stored)).sum::<u64>();
            held += table.log_blocks.iter().filter(|block| block.extent.offset >= from && (block.rows as usize) < recording_format::writer::LOG_BLOCK_ROWS).map(|block| u64::from(block.extent.stored)).sum::<u64>();
        }
    }
    held
}

fn end_work(days: usize) -> (u64, u64, usize) {
    let Long { mut writer, cycles: mut held_cycles, store, .. } = long_session(days, TAIL_BUDGET);
    drop(store);
    writer.finish_run(b"the caller's own state").expect("the run finishes");
    let length = Sink::len(writer.sink()) as usize;
    let from = writer.file().settled().expect("the settled record").from(true);
    let laid = tail_raw_in(&RecordingFile::open(Arc::new(writer.sink().clone())).expect("the recording opens"), from);
    let spent = Arc::clone(held_cycles.spent());
    let before = spent.decoded.load(Ordering::Acquire) + spent.encoded.load(Ordering::Acquire);
    held_cycles.end(&mut writer, &live_reader).expect("the session's end");
    let work = spent.decoded.load(Ordering::Acquire) + spent.encoded.load(Ordering::Acquire) - before;
    assert!(work <= 2 * laid + 16_384, "{days} days: the end re-encoded {work} bytes, more than twice the {laid} raw bytes written since the last compaction");
    let tail = length as u64 - from;
    let bytes = writer.into_sink().0.lock().expect("the file").clone();
    assert!(opened(&bytes).root().open.is_empty(), "{days} days: the recording is closed when the end returns");
    let given = length.abs_diff(bytes.len()) as u64;
    assert!(given <= tail, "{days} days: the end gave back {given} bytes, more than the {tail} bytes after its settled part");
    (work, given, bytes.len())
}

#[test]
fn a_session_of_30_days_and_one_of_3000_days_end_with_the_same_work() {
    let (short, short_moved, short_length) = end_work(30);
    let (long, long_moved, long_length) = end_work(3_000);
    assert!(long_length > 20 * short_length, "the long session's recording is far larger ({long_length} against {short_length} bytes)");
    assert!(long <= 4 * short.max(1) + 16_384, "the end re-encodes {long} bytes after 3,000 days against {short} after 30");
    let _ = (short_moved, long_moved);
}

#[test]
fn end_with_stale_pending_compaction_does_not_double_compact() {
    let first = 1_000;
    let mut steps = Steps::new(5, first);
    let settings = settings(super::Cadence::RECORDING, RULES[0]);
    let mut cycles = cycled(Timing::Background, 7 * 24, TAIL_BUDGET);
    cycles.paced(Arc::new(Shut { held: std::sync::Mutex::new(()), woken: std::sync::Condvar::new() }));
    let shared = SharedFile(Arc::default());
    let mut writer = HourWriter::create(shared.clone(), settings, Box::new(NoForms)).expect("a new recording");
    let mut store = fresh_store();
    store.begin_run(first);
    writer.begin_run(RUN, BRANCH, start(first), None).expect("the run begins");
    let mut at = 0usize;
    let mut pending_laid = false;
    while at < 40 * 24 {
        let hour = first + at as Hour;
        apply(&mut store, hour, &steps.step()).expect("an hour applied");
        writer.timed(timings_of(hour));
        writer.hour(&store, hour).expect("an hour written");
        at += 1;
        if writer.due() {
            writer.commit(Some(&store), b"the caller's own state").expect("a commit");
            cycles.at_commit(&mut writer, &live_reader).expect("a compaction step");
            if at >= 20 * 24 && cycles.running() && writer.file().pending().expect("pending").is_some() {
                pending_laid = true;
                break;
            }
        }
    }
    assert!(pending_laid, "a background compaction was laid out before ending");
    for _ in 0..48 {
        let hour = first + at as Hour;
        apply(&mut store, hour, &steps.step()).expect("an hour applied");
        writer.timed(timings_of(hour));
        writer.hour(&store, hour).expect("an hour written");
        at += 1;
    }
    drop(store);
    writer.finish_run(b"the caller's own state").expect("the run finishes");
    cycles.take_outcomes();
    let from = writer.file().settled().expect("the settled record").from(true);
    let laid = tail_raw(&shared.0.lock().expect("the file"), from);
    let spent = Arc::clone(cycles.spent());
    let before = spent.decoded.load(Ordering::Acquire) + spent.encoded.load(Ordering::Acquire);
    cycles.end(&mut writer, &live_reader).expect("the session's end");
    let work = spent.decoded.load(Ordering::Acquire) + spent.encoded.load(Ordering::Acquire) - before;
    let outcomes = cycles.take_outcomes();
    let unsettled = outcomes.iter().filter(|outcome| matches!(outcome, Outcome::Installed { settled: false, .. })).count();
    assert_eq!(unsettled, 0, "ending over a stale pending compaction settles in one pass without an unsettled install: {outcomes:?}");
    assert!(work <= 2 * laid + 16_384, "ending re-encoded {work} bytes against {laid} raw bytes after settled.pieces");
    assert!(writer.file().pending().expect("pending after end").is_none(), "no pending record remains after end");
    let bytes = writer.into_sink().0.lock().expect("the file").clone();
    assert_eq!(superseded(&bytes), 0, "the ended recording holds no dead byte");
    assert!(opened(&bytes).root().open.is_empty(), "the recording is closed when the end returns");
}

#[test]
fn a_compaction_holds_at_most_its_tail_at_once_whatever_the_recording_s_length() {
    let budget = 64 << 10;
    let session = long_session(500, budget);
    assert!(session.peaks.len() > 60, "the session was compacted {} times", session.peaks.len());
    for &(at, held, tail, since, blocks) in &session.peaks {
        assert!(held <= tail, "hour {at}: a compaction held {held} bytes at once, more than its tail of {tail}");
        assert!(held <= budget + since + blocks, "hour {at}: a compaction held {held} bytes at once, more than its budget of {budget}, the {since} bytes written since the last one and its {blocks} bytes of open blocks");
    }
    let most = |range: std::ops::Range<usize>| session.peaks.iter().filter(|(at, ..)| range.contains(at)).map(|&(_, held, ..)| held).max().expect("compactions in that stretch");
    let (early, late) = (most(100 * 24..200 * 24), most(400 * 24..500 * 24));
    assert!(late <= 2 * early + 16_384, "a compaction late in the session held {late} bytes at once against {early} early: what it holds does not grow with the recording");
    drop(session.store);
}
struct Shut {
    held: std::sync::Mutex<()>,
    woken: std::sync::Condvar,
}

impl Pace for Shut {
    fn wait(&self, urgent: &AtomicBool) -> bool {
        let mut held = self.held.lock().expect("the gate");
        while !urgent.load(Ordering::Acquire) {
            held = self.woken.wait(held).expect("the gate");
        }
        true
    }

    fn wake(&self) {
        let _held = self.held.lock().expect("the gate");
        self.woken.notify_all();
    }
}

#[test]
fn with_the_game_never_idle_the_recording_is_still_compacted_and_its_end_stays_bounded() {
    let history = history(9, 10, 60 * 24);
    let settings = settings(super::Cadence::RECORDING, RULES[0]);
    let every = 7 * 24;
    let mut cycles = cycled(Timing::Background, every, TAIL_BUDGET);
    cycles.paced(Arc::new(Shut { held: std::sync::Mutex::new(()), woken: std::sync::Condvar::new() }));
    let (mut writer, mut store) = begun(Vec::new(), &history, &settings).expect("a new recording");
    let (mut since, mut most, mut count) = (0u64, 0u64, 0);
    for at in 0..history.steps.len() {
        if !step(&mut writer, &mut store, &history, at).expect("an hour written") {
            continue;
        }
        cycles.at_commit(&mut writer, &vec_reader).expect("a compaction step");
        since += 24;
        if installed(&mut cycles) > 0 {
            most = most.max(since);
            since = 0;
            count += 1;
            assert_eq!(superseded(writer.sink()), 0, "hour {at}: a compaction gives back every byte it replaced");
        }
    }
    most = most.max(since);
    assert!(count >= 3, "with the game's gate shut, the recording is still compacted ({count} times)");
    assert!(most <= every + 24, "with the game's gate shut, a compaction is installed at the commit after it falls due, at least every {} hours ({most})", every + 24);
    writer.finish_run(b"the caller's own state").expect("the run finishes");
    cycles.end(&mut writer, &vec_reader).expect("the session's end");
    assert_eq!(superseded(writer.sink()), 0, "the ended recording holds no dead byte");
    check_every_hour(writer.into_sink(), &history);
}

#[derive(Clone)]
struct SharedFile(Arc<std::sync::Mutex<Vec<u8>>>);

impl ReadAt for SharedFile {
    fn len(&self) -> io::Result<u64> {
        Ok(self.0.lock().expect("the file").len() as u64)
    }

    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        ReadAt::read_at(self.0.lock().expect("the file").as_slice(), at, out)
    }
}

impl Sink for SharedFile {
    fn len(&self) -> u64 {
        self.0.lock().expect("the file").len() as u64
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.lock().expect("the file").extend_from_slice(bytes);
        Ok(())
    }

    fn sync(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        ReadAt::read_at(self, at, out)
    }

    fn write_at(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        Sink::write_at(&mut *self.0.lock().expect("the file"), at, bytes)
    }

    fn set_len(&mut self, length: u64) -> io::Result<()> {
        Sink::set_len(&mut *self.0.lock().expect("the file"), length)
    }
}

fn shared_reader(sink: &SharedFile) -> io::Result<Arc<dyn ReadAt + Send + Sync>> {
    copied(&sink.0.lock().expect("the file"))
}

#[test]
fn a_reader_on_an_older_revision_reads_right_or_is_told_superseded_across_a_compaction() {
    let history = history(17, 200, 240);
    let settings = settings(Cadence { hours: 6, bytes: u64::MAX }, RULES[1]);
    let shared = SharedFile(Arc::default());
    let mut cycles = cycled(Timing::Inline, 30, 128);
    let (mut writer, mut store) = begun(shared.clone(), &history, &settings).expect("a new recording");
    let mut readers: Vec<(RecordingFile, usize)> = Vec::new();
    let (mut answered, mut superseded) = (0, 0);
    let look = |readers: &[(RecordingFile, usize)], answered: &mut usize, superseded: &mut usize| {
        for (reader, through) in readers {
            match read_through(reader, &history, *through) {
                Ok(()) => *answered += 1,
                Err(refused) => {
                    assert!(matches!(refused, recording_format::Refused::Superseded { .. }), "a reader on an older revision is told it was superseded, never that the recording is damaged: {refused}");
                    *superseded += 1;
                }
            }
        }
    };
    for at in 0..history.steps.len() {
        if step(&mut writer, &mut store, &history, at).expect("an hour written") {
            readers.push((RecordingFile::open(Arc::new(shared.clone())).expect("the app opens the recording"), at));
            cycles.at_commit(&mut writer, &shared_reader).expect("a compaction step");
            look(&readers, &mut answered, &mut superseded);
        }
    }
    writer.finish_run(b"the caller's own state").expect("the run finishes");
    cycles.end(&mut writer, &shared_reader).expect("the session's end");
    look(&readers, &mut answered, &mut superseded);
    assert!(answered > 0 && superseded > 0, "older readers both read ({answered}) and were told to open the newest revision ({superseded})");
    let newest = shared.0.lock().expect("the file").clone();
    check_every_hour(newest, &history);
}

fn read_through(reader: &RecordingFile, history: &History, through: usize) -> Result<(), recording_format::Refused> {
    let dir = reader.run_dir(RUN)?;
    let keys = reader.keys(&dir.tables[0])?;
    let column = dir.tables[0].spec.column(Field::Value(0)).expect("a value column");
    for at in [0, through / 2, through] {
        let hour = hour_of(history, at);
        let cells = column_at(reader, &dir, 0, column, hour)?.unwrap_or_default();
        for (ordinal, &key) in keys.keys().iter().enumerate() {
            let held = cells.get(ordinal).cloned().unwrap_or(OwnedCell::Absent);
            let wanted = history.truth[at].tables[0].get(&key).map_or(OwnedCell::Absent, |row| row.cells[0].clone());
            assert_eq!(held, wanted, "a reader on an older revision reads the right value or none, key {key:x} at hour {hour}");
        }
    }
    Ok(())
}
fn step_column<'e>(
    file: &RecordingFile,
    dir: &recording_format::RunDir,
    table: usize,
    column: usize,
    hour: Hour,
    epoch: &'e mut Option<recording_format::Epoch>,
    values: &mut recording_format::Column,
) -> Option<&'e recording_format::Epoch> {
    if !epoch.as_ref().is_some_and(|held| held.holds(hour)) {
        let Some(entry) = file.epoch_entry(dir, table, column, hour).expect("a column epoch") else {
            *epoch = None;
            return None;
        };
        let held = file.epoch(&entry, recording_format::ALL_CHUNKS).expect("a column");
        held.reset(values, hour);
        *epoch = Some(held);
    }
    let held = epoch.as_ref().expect("the epoch holding the hour");
    held.advance(values, hour);
    Some(held)
}

fn same_log_table(
    a: &RecordingFile,
    ta: &recording_format::TableDir,
    b: &RecordingFile,
    tb: &recording_format::TableDir,
    first: Hour,
    through: Hour,
    stride: usize,
    what: &str,
    run: u32,
    table: usize,
) {
    struct LogCursor {
        blocks: Vec<recording_format::LogRows>,
        amends: Vec<recording_format::Amendments>,
        rows: Vec<recording_format::scan::LoggedRow>,
        block_idx: usize,
        row_at: usize,
        amend_idx: usize,
        amend_at: usize,
    }
    impl LogCursor {
        fn open(file: &RecordingFile, dir: &recording_format::TableDir) -> Self {
            let blocks = dir.log_blocks.iter().map(|entry| file.log_rows(entry).expect("log rows")).collect();
            let kinds: Vec<_> = dir.spec.columns.iter().map(|column| column.kind).collect();
            let amends = dir.amendments.iter().map(|entry| file.amendments(entry, &kinds).expect("amendments")).collect();
            Self { blocks, amends, rows: Vec::new(), block_idx: 0, row_at: 0, amend_idx: 0, amend_at: 0 }
        }
        fn advance(&mut self, hour: Hour) {
            while self.block_idx < self.blocks.len() {
                let block = &self.blocks[self.block_idx];
                let upto = block.born_through(hour);
                while self.row_at < upto {
                    let cells = (0..block.fields.len()).map(|field| block.cell(self.row_at, field).owned()).collect();
                    self.rows.push(recording_format::scan::LoggedRow {
                        row: block.first_row + self.row_at as u64,
                        born: block.born[self.row_at],
                        key: block.keys[self.row_at],
                        cells,
                    });
                    self.row_at += 1;
                }
                if self.row_at < block.born.len() {
                    break;
                }
                self.block_idx += 1;
                self.row_at = 0;
            }
            while self.amend_idx < self.amends.len() {
                let amendments = &self.amends[self.amend_idx];
                let upto = amendments.through(hour);
                while self.amend_at < upto {
                    if let Some(row) = self.rows.get_mut(amendments.rows[self.amend_at] as usize)
                        && let Some(cell) = row.cells.get_mut(amendments.fields[self.amend_at] as usize)
                    {
                        *cell = amendments.cell(self.amend_at).owned();
                    }
                    self.amend_at += 1;
                }
                if self.amend_at < amendments.hours.len() {
                    break;
                }
                self.amend_idx += 1;
                self.amend_at = 0;
            }
        }
    }
    let (mut la, mut lb) = (LogCursor::open(a, ta), LogCursor::open(b, tb));
    for hour in (first..=through).step_by(stride) {
        la.advance(hour);
        lb.advance(hour);
        assert_eq!(la.rows, lb.rows, "{what}: run {run} log {table} at hour {hour}");
    }
}

fn same_reads(a: &[u8], b: &[u8], what: &str) {
    same_reads_every(a, b, what, 1);
}

fn same_reads_every(a: &[u8], b: &[u8], what: &str, stride: usize) {
    let (a, b) = (opened(a), opened(b));
    assert_eq!(a.root().forms, b.root().forms, "{what}: the forms");
    let runs = |file: &RecordingFile| file.runs().iter().map(|run| (run.run, run.first, run.through)).collect::<Vec<_>>();
    assert_eq!(runs(&a), runs(&b), "{what}: the runs");
    for run in a.runs() {
        let (da, db) = (a.run_dir(run.run).expect("a run directory"), b.run_dir(run.run).expect("a run directory"));
        assert_eq!((&da.start, da.through, da.finished), (&db.start, db.through, db.finished), "{what}: run {} starts and ends the same", run.run.0);
        assert_eq!(a.lexicon(&da).expect("a lexicon"), b.lexicon(&db).expect("a lexicon"), "{what}: run {}'s lexicon", run.run.0);
        assert_eq!(da.tables.len(), db.tables.len(), "{what}: run {}'s tables", run.run.0);
        for (table, (ta, tb)) in da.tables.iter().zip(&db.tables).enumerate() {
            let norm = |t: &recording_format::TableDir| {
                let trunc = t.standings.runs().iter().any(|(_, s)| matches!(s, recording_format::Standing::Truncated { .. }));
                let mut spec = t.spec.clone();
                if spec.shape == Shape::State {
                    spec.columns.retain(|c| c.field != Field::Slot && (c.field != Field::Read || trunc));
                    if !trunc {
                        spec.truncatable = false;
                    }
                }
                spec
            };
            assert_eq!((norm(ta), &ta.standings), (norm(tb), &tb.standings), "{what}: run {} table {table}", run.run.0);
            assert_eq!(a.keys(ta).expect("keys").keys(), b.keys(tb).expect("keys").keys(), "{what}: run {} table {table}'s keys", run.run.0);
            match ta.spec.shape {
                Shape::State => {
                    for spec in &norm(ta).columns {
                        let col_a = ta.spec.column(spec.field).expect("col in a");
                        let col_b = tb.spec.column(spec.field).expect("col in b");
                        let (mut ea, mut ca) = (None, recording_format::Column::default());
                        let (mut eb, mut cb) = (None, recording_format::Column::default());
                        for hour in (da.start.first..=da.through).step_by(stride) {
                            let ha = step_column(&a, &da, table, col_a, hour, &mut ea, &mut ca);
                            let hb = step_column(&b, &db, table, col_b, hour, &mut eb, &mut cb);
                            match (ha, hb) {
                                (None, None) => {}
                                (Some(ha), Some(hb)) if ca.len() == cb.len() && (0..ca.len() as u32).all(|ordinal| ca.get(ordinal, ha) == cb.get(ordinal, hb)) => {}
                                (ha, hb) => {
                                    let va = ha.map(|e| (0..ca.len() as u32).map(|ordinal| ca.get(ordinal, e).owned()).collect::<Vec<_>>());
                                    let vb = hb.map(|e| (0..cb.len() as u32).map(|ordinal| cb.get(ordinal, e).owned()).collect::<Vec<_>>());
                                    assert_eq!(va, vb, "{what}: run {} table {table} field {:?} at hour {hour}", run.run.0, spec.field);
                                }
                            }
                        }
                    }
                }
                Shape::Log => same_log_table(&a, ta, &b, tb, da.start.first, da.through, stride, what, run.run.0, table),
            }
        }
    }
    let facts = |file: &RecordingFile| file.facts().iter().map(|fact| (fact.name.clone(), file.fact(&fact.name).expect("a fact"))).collect::<Vec<_>>();
    assert_eq!(facts(&a), facts(&b), "{what}: the facts");
    let named = |file: &RecordingFile| {
        let mut held: Vec<(String, Option<Vec<u8>>)> = file
            .root()
            .named
            .iter()
            .filter(|(name, _)| ![recording_format::writer::cycle::SETTLED, recording_format::writer::cycle::PENDING].contains(&name.as_str()))
            .map(|(name, _)| (name.clone(), file.named(name).expect("a named section")))
            .collect();
        held.sort();
        held
    };
    assert_eq!(named(&a), named(&b), "{what}: the named sections");
}

fn written_cycled(runs: &[History], settings: &Settings, cycles: &mut Cycles) -> Vec<u8> {
    let mut writer = HourWriter::create(Vec::new(), settings.clone(), forms_of(true)).expect("a new recording");
    for (at, history) in runs.iter().enumerate() {
        let run = RunId(at as u32);
        let branch = BRANCH + u64::from(run.0);
        let reason = [StartReason::Start, StartReason::Load, StartReason::Gap][run.0 as usize % 3];
        let loaded = (reason == StartReason::Load).then_some(history.first - 1);
        let start = RunStart { first: history.first, reason, join: None, candidates: Vec::new(), branch: Some(branch), loaded };
        let mut store = fresh_store();
        store.begin_run(history.first);
        writer.begin_run(run, branch, start, None).expect("a run begins");
        for hour in 0..history.steps.len() {
            if step(&mut writer, &mut store, history, hour).expect("an hour written") {
                cycles.at_commit(&mut writer, &vec_reader).expect("a compaction step");
            }
        }
        writer.finish_run(b"the caller's own state").expect("the run finishes");
        cycles.at_commit(&mut writer, &vec_reader).expect("a compaction step");
    }
    cycles.end(&mut writer, &vec_reader).expect("the session's end");
    writer.into_sink()
}

#[test]
fn a_campaign_of_several_runs_and_forms_reads_the_same_at_every_hour_compacted_while_it_was_written() {
    for seed in 0..8 {
        let runs = campaign(seed);
        for rule in RULES {
            let cadence = Cadence { hours: 1 + (seed % 9) as Hour, bytes: if seed % 4 == 0 { 900 } else { u64::MAX } };
            let settings = Settings { codec: if seed % 3 == 0 { Codec::Zstd } else { Codec::Packed }, ..settings(cadence, rule) };
            let reference = written_runs(&runs, &settings, true);
            for timing in TIMINGS {
                for budget in [80, u64::MAX] {
                    let mut cycles = Cycles::new(settings.codec).every(5 + seed % 7).budget(budget).timed(timing);
                    let bytes = written_cycled(&runs, &settings, &mut cycles);
                    let outcomes = cycles.take_outcomes();
                    assert!(outcomes.iter().any(|outcome| matches!(outcome, Outcome::Installed { .. })), "seed {seed}: the campaign was compacted while written");
                    let dropped = outcomes.iter().filter(|outcome| **outcome == Outcome::Dropped).count();
                    assert_eq!(dropped, 0, "seed {seed} {timing:?} budget {budget}: a compaction laid out before a run ended is installed after it");
                    assert_eq!(superseded(&bytes), 0, "seed {seed} {timing:?}: no dead byte after a clean end");
                    same_reads(&bytes, &reference, &format!("seed {seed} rule {rule:?} {timing:?} budget {budget}"));
                }
            }
        }
    }
}

const WIDE: usize = 32;

const WIDE_KEYS: u64 = 16;

fn changes_by(column: usize, at: usize) -> u64 {
    let span = (48.0 * (f64::from(HOURS_A_YEAR) / 48.0).powf(column as f64 / (WIDE - 1) as f64)) as u64;
    at as u64 * recording_format::epoch::CHUNK as u64 / span
}

fn wide_settings() -> Settings {
    let rule = recording_format::CloseRule { r: 1, floor: 24, ceiling: HOURS_A_YEAR };
    let spec = crate::spec::table_spec(recording_format::TableId::Recorded(900), &[Held::I32; WIDE], Shape::State, recording_format::Refresh::Hourly, replay_data::scope::CaptureMode::Full);
    Settings { codec: Codec::Packed, rules: recording_format::CloseRules { hourly: rule, daily: rule, rare: rule }, cadence: super::Cadence::RECORDING, tables: vec![crate::spec::Recorded { store: 0, spec }] }
}

fn wide_store() -> Store {
    let mut store = Store::new(vec![vec![Held::I32; WIDE]], vec![false]);
    store.declare_logs(&[false]).expect("the wide table is declared");
    store
}

fn wide_changes(store: &mut Store, at: usize) -> io::Result<()> {
    let mut changes = store.table(0)?;
    for column in 0..WIDE {
        if at == 0 {
            for key in 0..WIDE_KEYS {
                let slot = match changes.slot(u128::from(key)) {
                    Some(slot) => slot,
                    None => changes.insert(u128::from(key))?,
                };
                changes.write(slot, column, Put::I32(0))?;
            }
            continue;
        }
        for change in changes_by(column, at - 1)..changes_by(column, at) {
            let slot = changes.slot(u128::from(change % WIDE_KEYS)).ok_or_else(|| io::Error::other("a wide key"))?;
            changes.write(slot, column, Put::I32(at as i32))?;
        }
    }
    Ok(())
}

fn wide_hour(store: &mut Store, hour: Hour, at: usize) -> io::Result<()> {
    store.begin_hour(hour, &[])?;
    store.status(0, Status::Complete, true, Some(hour), false)?;
    wide_changes(store, at)?;
    store.after(0, false);
    store.end_hour(&mut Discard)
}
fn late_pages(file: &SharedFile, since: u64, from: u64) -> usize {
    let file = RecordingFile::open(Arc::new(file.clone())).expect("the recording opens");
    let dir = file.run_dir(RUN).expect("the run's directory");
    let mut late = 0;
    for column in dir.tables.iter().flat_map(|table| &table.columns) {
        for year in column.years.iter().flatten().filter(|year| year.offset >= since) {
            let page = file.year_page(year).expect("a year page");
            late += usize::from(page.epochs.iter().flat_map(|entry| &entry.parts).any(|part| part.extent.offset >= from && part.extent.offset < since));
        }
    }
    late
}

const DAYS_PAST_A_YEAR: usize = 450;

#[test]
fn a_compaction_laid_out_before_the_loop_writes_year_pages_is_installed_and_its_tail_work_and_memory_stay_bounded() {
    let first = 1_000;
    let settings = wide_settings();
    let (every, budget) = (2 * 24, 64 << 10);
    let mut cycles = cycled(Timing::Background, every, budget);
    let gate = Stepped::new(cycles.spent());
    cycles.paced(gate.clone());
    let shared = SharedFile(Arc::default());
    let mut writer = HourWriter::create(shared.clone(), settings.clone(), Box::new(NoForms)).expect("a new recording");
    let mut reference = HourWriter::create(Vec::new(), settings, Box::new(NoForms)).expect("the recording written without compaction");
    let mut store = wide_store();
    store.begin_run(first);
    writer.begin_run(RUN, BRANCH, start(first), None).expect("the run begins");
    reference.begin_run(RUN, BRANCH, start(first), None).expect("the run begins");
    let (mut snapshot, mut laid, mut installed_at) = (None::<(u64, u64)>, None::<(usize, u64, u64)>, 0usize);
    let (mut late, mut dropped, mut installs, mut widest) = (0, 0, 0, 0);
    let (mut encoded_all, mut peaks) = (0u64, Vec::new());
    for at in 0..DAYS_PAST_A_YEAR * 24 {
        let hour = first + at as Hour;
        wide_hour(&mut store, hour, at).expect("an hour applied");
        reference.timed(timings_of(hour));
        reference.hour(&store, hour).expect("an hour written");
        if reference.due() {
            reference.commit(Some(&store), b"the caller's own state").expect("a commit");
        }
        writer.timed(timings_of(hour));
        writer.hour(&store, hour).expect("an hour written");
        if !writer.due() {
            continue;
        }
        writer.commit(Some(&store), b"the caller's own state").expect("a commit");
        let length = Sink::len(&shared);
        if let Some((since, from)) = snapshot {
            late += usize::from(late_pages(&shared, since, from) > 0);
        }
        let from = writer.file().settled().expect("the settled record").from(false);
        let spent = Arc::clone(cycles.spent());
        let before = spent.encoded.load(Ordering::Acquire);
        spent.held.store(0, Ordering::Release);
        cycles.at_commit(&mut writer, &live_reader).expect("a compaction step");
        let encoded = spent.encoded.load(Ordering::Acquire) - before;
        encoded_all += encoded;
        let held = spent.held.load(Ordering::Acquire);
        match laid.take() {
            Some((laid_at, tail, tail_bytes)) => {
                assert!(encoded <= tail + tail / 50, "hour {laid_at}: a compaction encoded {encoded} bytes, more than the {tail} raw bytes of its tail and 2%");
                assert!(held <= tail_bytes, "hour {laid_at}: a compaction held {held} bytes at once, more than the {tail_bytes} bytes of its tail");
                peaks.push((laid_at, held));
            }
            None => assert_eq!(encoded, 0, "hour {at}: a pass the game holds at its gate encodes nothing before its install point"),
        }
        for outcome in cycles.take_outcomes() {
            match outcome {
                Outcome::Dropped => dropped += 1,
                Outcome::Installed { settled, .. } => {
                    installs += 1;
                    widest = widest.max(at - installed_at);
                    installed_at = at;
                    if !settled {
                        continue;
                    }
                    let now = writer.file().settled().expect("the settled record");
                    let pieces = now.pieces - now.settled - open_logs_in(&RecordingFile::open(Arc::new(shared.clone())).expect("the recording opens"), now.settled..now.pieces);
                    assert!(pieces <= budget, "hour {at}: the tail's open pieces and blocks hold {pieces} bytes after an install, more than the budget of {budget}");
                }
                Outcome::Failed(why) => panic!("hour {at}: a compaction failed: {why}"),
            }
        }
        match (cycles.running(), snapshot) {
            (true, None) => {
                let file = RecordingFile::open(Arc::new(shared.clone())).expect("the recording opens");
                laid = Some((at, tail_raw_in(&file, from), length - from));
                snapshot = Some((length, from));
            }
            (false, _) => snapshot = None,
            (true, Some(_)) => {}
        }
    }
    writer.finish_run(b"the caller's own state").expect("the run finishes");
    cycles.end(&mut writer, &live_reader).expect("the session's end");
    reference.finish_run(b"the caller's own state").expect("the run finishes");
    let days = DAYS_PAST_A_YEAR as u64;
    assert!(late >= 10, "the loop wrote year pages between a compaction's snapshot and its install in {late} windows");
    assert_eq!(dropped, 0, "no compaction is dropped because the loop wrote year pages after its snapshot ({installs} installed)");
    assert!(widest <= every as usize + 24, "a compaction is installed at least every {} hours ({widest})", every + 24);
    let most = |range: std::ops::Range<usize>| peaks.iter().filter(|(at, _)| range.contains(at)).map(|&(_, held)| held).max().expect("compactions in that stretch");
    let (early, past) = (most(100 * 24..200 * 24), most(365 * 24..DAYS_PAST_A_YEAR * 24));
    assert!(past <= 2 * early + 16_384, "a compaction past the year held {past} bytes at once against {early} early");
    let written = reference.sink().len() as u64;
    assert!(encoded_all <= 3 * written + days * budget / (every / 24), "the compactions encoded {encoded_all} bytes over {days} days against the {written} bytes the loop wrote");
    let bytes = shared.0.lock().expect("the file").clone();
    assert_eq!(superseded(&bytes), 0, "the ended recording holds no dead byte");
    same_reads_every(&bytes, &reference.into_sink(), "compacted while its year pages were written", 5);
    assert_asked_before_every_piece(&gate, "held at the gate until its install point");
    drop(store);
}

fn resumed(sink: Crashing, settings: &Settings) -> HourWriter<Crashing> {
    let file = opened(&sink.bytes);
    HourWriter::resume(sink, &file, settings.clone(), Box::new(NoForms)).expect("the recording is taken up").0
}

fn laid(bytes: &[u8], snapshot: u64, from: u64) -> Image {
    let input = opened(&bytes[..snapshot as usize]);
    layout(&input, from, &Layout { codec: Codec::Packed, budget: TAIL_BUDGET, threads: 1, chains: CHAINS, pace: &|| true, spent: None }).expect("the image laid out at the snapshot")
}

fn install_settled<S: Sink + Send>(writer: &mut HourWriter<S>, image: Image) -> io::Result<Option<Revision>> {
    let Some(revision) = writer.file().install(image)? else { return Ok(None) };
    let settled = writer.file().settle(CHAINS, 0)?;
    writer.rebased();
    Ok(Some(settled.unwrap_or(revision)))
}

fn session_with_late_pages() -> (Vec<u8>, u64, u64, Settings) {
    let first = 1_000;
    let settings = wide_settings();
    let mut cycles = cycled(Timing::Inline, CYCLE_HOURS, TAIL_BUDGET);
    let shared = SharedFile(Arc::default());
    let mut writer = HourWriter::create(shared.clone(), settings.clone(), Box::new(NoForms)).expect("a new recording");
    let mut store = wide_store();
    store.begin_run(first);
    writer.begin_run(RUN, BRANCH, start(first), None).expect("the run begins");
    let quiet = HOURS_A_YEAR as usize - 48;
    let mut previous = None;
    for at in 0..2 * HOURS_A_YEAR as usize {
        let hour = first + at as Hour;
        wide_hour(&mut store, hour, at).expect("an hour applied");
        writer.timed(timings_of(hour));
        writer.hour(&store, hour).expect("an hour written");
        if !writer.due() {
            continue;
        }
        writer.commit(Some(&store), b"the caller's own state").expect("a commit");
        if at < quiet {
            cycles.at_commit(&mut writer, &live_reader).expect("a compaction step");
            continue;
        }
        let from = writer.file().settled().expect("the settled record").from(false);
        if let Some(snapshot) = previous
            && late_pages(&shared, snapshot, from) > 0
        {
            return (shared.0.lock().expect("the file").clone(), snapshot, from, settings);
        }
        previous = Some(Sink::len(&shared));
    }
    panic!("the session wrote a year page that moves laid epochs");
}

fn take_up_install(survived: Vec<u8>, settings: &Settings, snapshot: u64, from: u64, before: u64) -> Vec<u8> {
    let file = opened(&survived);
    let mut bytes = survived;
    bytes.truncate(file.revision().length as usize);
    let mut writer = resumed(Crashing::holding(bytes), settings);
    Cycles::new(Codec::Packed).taken_up(&mut writer).expect("a move left part way is finished");
    if file.revision().number == before {
        let image = laid(&writer.sink().bytes, snapshot, from);
        assert!(install_settled(&mut writer, image).expect("the install taken up").is_some(), "the install taken up is not dropped");
    }
    writer.into_sink().bytes
}

#[test]
fn a_recorder_stopped_after_any_write_of_an_install_that_carries_year_pages_written_since_its_snapshot_takes_up_and_installs_the_same_file() {
    let (bytes, snapshot, from, settings) = session_with_late_pages();
    let before = opened(&bytes).revision().number;
    let mut writer = resumed(Crashing::unbroken(bytes.clone()), &settings);
    let installed = install_settled(&mut writer, laid(&bytes, snapshot, from)).expect("the install");
    assert!(installed.is_some(), "a compaction is installed over the year pages written since its snapshot");
    let unbroken = writer.into_sink();
    same_reads_every(&bytes, &unbroken.bytes, "installed over year pages written since its snapshot", 3);
    for stop in 1..=unbroken.ops {
        let mut writer = resumed(Crashing::stopping(bytes.clone(), stop), &settings);
        assert!(install_settled(&mut writer, laid(&bytes, snapshot, from)).is_err(), "the recorder stops after operation {stop}");
        let stopped = writer.into_sink();
        let (state, synced) = unbroken.state_after(stop);
        assert_eq!(hash_of(&stopped.bytes), state, "what survives operation {stop} is what the unbroken install held after it");
        assert_eq!(hash_of(&stopped.synced), synced, "what survives operation {stop} once unsynced bytes are lost is what the unbroken install had synced");
        for lost in [false, true] {
            let survived = if lost { stopped.synced.clone() } else { stopped.bytes.clone() };
            let finished = take_up_install(survived, &settings, snapshot, from, before);
            assert!(finished == unbroken.bytes, "stopped after operation {stop} of {} (unsynced lost: {lost}), taken up and installed, the file is the unbroken one", unbroken.ops);
        }
    }
}
