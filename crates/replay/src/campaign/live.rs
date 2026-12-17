use replay_recording::records::{CaptureStop, Cursor, Records, RecoveryNote};
use replay_data::{BranchId, Hour, codec::Decoder, format::FormatVersion, identity::{Identity, IdentityCodec, SessionStart}, rows::TableId, scope::CaptureMode};
use replay_frame::branches::{BranchReason, BranchStart, Gap};
use replay_journal::columnar_journal::{Record, Sections, Source, Witness};
use replay_recording::{capture::{Capture, Stop}, schema::schema, control::ControlRecord};
use replay_capture_spool::spool;
use recorder_derive_framework::framework::{Definitions, Facts, Writers};
use recording::links::{Clocks, Counters, Evidence as Links, Extent, found_link, run_counters, store_counters};
use recording_format::{Candidate, CloseRules, Codec, Evidence, FileSink, Join, ReadAt, RecordingFile, RunId, RunStart, Sink, StartReason};
use recording_writer::{Cadence, Forms, HourTimings, HourWriter, KeptForms, NoForms, Rebuilt, Settings as HourSettings, records};
pub use recording_writer::cycle::{Cycles, Outcome as Compaction, Pace, Timing};
pub use recording_writer::{NOT_CONTINUED, not_continued};
use replay_columnar::{
    envelope,
    leaf::{Reader, Writer as Bytes},
    manifest::{Manifest, Status},
    store::{Store, journal::Journal as Adapter},
    unit::Discard,
};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    sync::Arc,
    time::Instant,
};

static FACTS_SPILL_SEQ: AtomicU64 = AtomicU64::new(0);

fn spill_facts_pack(bytes: &[u8]) -> io::Result<recording_facts::FactSlice> {
    let dir = engine_allocation::spill::room()
        .map(|room| room.folder().to_path_buf())
        .unwrap_or_else(std::env::temp_dir);
    let pid = std::process::id();
    for _ in 0..16 {
        let seq = FACTS_SPILL_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!("bp-facts-{pid}-{seq}.tmp"));
        let mut opts = OpenOptions::new();
        opts.read(true).write(true).create_new(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
            const FILE_ATTRIBUTE_TEMPORARY: u32 = 0x0000_0100;
            opts.custom_flags(FILE_FLAG_DELETE_ON_CLOSE | FILE_ATTRIBUTE_TEMPORARY);
        }
        match opts.open(&path) {
            Ok(mut file) => {
                #[cfg(not(windows))]
                let _ = fs::remove_file(&path);
                io::Write::write_all(&mut file, bytes)?;
                return Ok(recording_facts::FactSlice::File {
                    read: Arc::new(file),
                    offset: 0,
                    length: bytes.len() as u64,
                });
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "could not allocate facts spill file"))
}

pub const CODEC: Codec = recording_format::codec::CHOSEN;

pub fn capture_session(capture: &[u8]) -> io::Result<SessionStart> {
    let capture = Capture::read(capture)?;
    if capture.format != FormatVersion::CURRENT.version() {
        return Err(invalid(format!(
            "A capture of row format {}; this build writes row format {} only",
            capture.format,
            FormatVersion::CURRENT.version()
        )));
    }
    let [session] = capture.sessions.as_slice() else {
        return Err(invalid("A capture begins with its one session"));
    };
    let mut input = Decoder::new(session);
    input.format = capture.format;
    let session = SessionStart::decode(&mut input)?;
    input.finish()?;
    Ok(session)
}

fn label(name: &str) -> engine_allocation::labels::Scope {
    use engine_allocation::labels;
    labels::enter(labels::owner(name), labels::Kind::Operator)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admit {
    Write,
    Skip,
    Wait,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asked {
    pub branch: BranchId,
    pub load: Option<i64>,
    pub qpc: Option<u64>,
    pub hour: bool,
    pub last: bool,
}

pub struct Applied<'a> {
    pub store: &'a Store,
    pub branch: BranchId,
    pub hour: Hour,
}

pub use recording_format::Revision;
use super::file::{Position, ResumeState, Saved, blob, invalid, open_reading, put_blob, reading};
pub use super::file::{Newest, RunEntry, SESSION_FACTS, SESSION_FACTS_FORMAT, holds_no_revision, holds_revision, intact_newest, newest, read_records, saved_revision};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Committed {
    pub revision: Revision,
    pub saved: bool,
    pub hours: u64,
    pub finished: bool,
}

pub struct FactsFile {
    pub file: File,
    pub offset: u64,
    pub length: u64,
}

enum GivenFacts {
    Held(Vec<u8>),
    Placed(FactsFile),
}

fn given_facts(host: &mut dyn Host, identity: &Identity) -> Option<GivenFacts> {
    host.facts_file(identity).map(GivenFacts::Placed).or_else(|| host.facts(identity).map(GivenFacts::Held))
}

pub trait Host {
    fn admit(&mut self, asked: &Asked) -> Admit;

    fn saves(&mut self) -> bool;

    fn facts(&mut self, identity: &Identity) -> Option<Vec<u8>> {
        let _ = identity;
        None
    }

    fn facts_file(&mut self, identity: &Identity) -> Option<FactsFile> {
        let _ = identity;
        None
    }

    fn facts_packing(&mut self) -> bool {
        false
    }

    fn hour(&mut self, hour: &Applied<'_>) {
        let _ = hour;
    }

    fn skipped(&mut self, asked: &Asked, hours: u64) {
        let _ = (asked, hours);
    }

    fn stopping(&self) -> bool {
        false
    }

    fn committed(&mut self, committed: &Committed) {
        let _ = committed;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    Moved,
    Settled,
    Waits(Asked),
    AwaitsFacts,
    Finished,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Waiting,
    Paused,
    Undecided(Asked),
    AwaitsFacts,
    Finished,
}

#[derive(Default)]
struct Branch {
    load: Option<i64>,
    bootstrap: bool,
    qpc: Option<u64>,
    admit: Option<bool>,
    held: Vec<spool::Record>,
}

impl Branch {
    fn load(&self) -> Option<i64> {
        if self.bootstrap { Some(0) } else { self.load }
    }
}

#[derive(Clone, Copy)]
struct Run {
    branch: BranchId,
    epoch: u8,
    first_hour: Hour,
    hours: u32,
    skipped: bool,
    started: bool,
}

#[derive(Default)]
struct Known {
    sessions: Vec<SessionStart>,
    branches: BTreeMap<BranchId, BranchStart>,
    gaps: Vec<Gap>,
    losses: Vec<ControlRecord>,
    stops: Vec<(String, u32)>,
    facts: bool,
}

struct Catching {
    to: Position,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Spent {
    pub journal: std::time::Duration,
    pub store: std::time::Duration,
    pub writers: std::time::Duration,
    pub ending: std::time::Duration,
}

pub(super) fn open_for_writing(options: &fs::OpenOptions, path: &Path) -> io::Result<File> {
    let busy = || io::Error::new(io::ErrorKind::ResourceBusy, format!("{}: another writer has this recording open", path.display()));
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::{Foundation::ERROR_SHARING_VIOLATION, Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ}};
        let mut options = options.clone();
        match options.share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE).open(path) {
            Err(error) if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) => return Err(busy()),
            opened => opened?,
        }
    };
    #[cfg(not(windows))]
    let file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match file.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Err(busy()),
            Err(std::fs::TryLockError::Error(error)) => return Err(error),
        }
        let held = file.metadata()?;
        let named = fs::metadata(path)?;
        if (held.dev(), held.ino()) != (named.dev(), named.ino()) {
            return Err(busy());
        }
    }
    Ok(file)
}

fn held() -> fs::OpenOptions {
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true);
    options
}

fn check_campaign(store: &Store, campaign: &[u8]) -> io::Result<()> {
    let table = replay_data::rows::TableId::Campaign.index();
    let log = &store.log().tables[table];
    let held = store.view(table);
    let changed = if log.whole { held.rows().next().is_some() } else { !log.inserted.is_empty() || log.has_written() || !log.deleted.is_empty() };
    if !changed || held.status() != Status::Complete {
        return Ok(());
    }
    let mut live = held.rows();
    let named = match (live.next(), live.next()) {
        (Some(slot), None) => held.text(0, slot).and_then(|id| held.string(id)),
        _ => None,
    };
    if named != Some(campaign) {
        return Err(invalid("An hour's campaign identity differs from its recording's"));
    }
    Ok(())
}

fn records_chunk(records: &Records, runs: &[RunEntry]) -> io::Result<Vec<u8>> {
    let encoded = records.encode(FormatVersion::CURRENT)?;
    let mut out = Bytes::new();
    put_blob(&mut out, &encoded)?;
    out.varint(runs.len() as u64)?;
    for run in runs {
        out.varint(u64::from(run.run.0))?;
        out.varint(run.branch)?;
        out.u8(run.epoch)?;
        out.varint(u64::from(run.first_hour as u32))?;
    }
    Ok(out.into_bytes())
}

#[cfg(test)]
fn forms(pack: Option<&recording_facts::FactSlice>, identity: Option<&Identity>) -> Box<dyn Forms> {
    let withheld = identity.and_then(|identity| recording_facts::unverified(identity, [identity]));
    Box::new(recorder_forms::RecordedForms::new(recording_facts::facts_from_slice(
        pack.map(|pack| (SESSION_FACTS_FORMAT, pack.clone())),
        identity,
        withheld.as_deref(),
    )))
}

fn hour_settings(mode: CaptureMode) -> HourSettings {
    HourSettings { codec: CODEC, rules: CloseRules::LIVE, cadence: Cadence::RECORDING, tables: recording_writer::recorded_tables(mode) }
}

pub fn create(path: &Path, records: &Records, mode: CaptureMode, campaign: &[u8]) -> io::Result<Revision> {
    let file = open_for_writing(held().create_new(true), path)?;
    let mut writer = HourWriter::create(FileSink::new(file)?, hour_settings(mode), Box::new(NoForms))?;
    records::append(writer.file(), &records_chunk(records, &[])?)?;
    let revision = writer.commit(None, &ResumeState::outside(campaign).encode()?)?;
    writer.into_sink().into_inner()?.sync_all()?;
    Ok(revision)
}

fn writable_revision(file: &File) -> Result<RecordingFile, recording_format::Refused> {
    let recording = RecordingFile::open(Arc::new(file.try_clone()?))?;
    super::file::require_intact(&recording)?;
    Ok(recording)
}

pub fn revise(path: &Path, records: Option<&Records>, facts: Option<&[u8]>, saved: bool) -> io::Result<Revision> {
    let file = open_for_writing(&held(), path)?;
    let recording = writable_revision(&file)?;
    revise_held(file, recording, records, facts, saved)
}

fn revise_held(file: File, recording: RecordingFile, records: Option<&Records>, facts: Option<&[u8]>, saved: bool) -> io::Result<Revision> {
    file.set_len(recording.revision().length)?;
    let taken = recording.revision();
    let (held_records, _) = read_records(&recording)?;
    let settings = match held_records.sessions.last() {
        Some(session) => hour_settings(session.capture_mode),
        None => HourSettings { codec: CODEC, rules: CloseRules::LIVE, cadence: Cadence::RECORDING, tables: Vec::new() },
    };
    let has_facts = recording.fact(SESSION_FACTS)?.is_some();
    let (mut writer, caller) = HourWriter::resume(FileSink::new(file)?, &recording, settings, Box::new(KeptForms::default()))?;
    drop(recording);
    let mut state = ResumeState::decode(&caller)?;
    state.saved = match (saved, state.saved) {
        (true, _) => Saved::This,
        (false, Saved::This) => Saved::Earlier(taken),
        (false, held) => held,
    };
    if let Some(records) = records.filter(|records| !records.is_empty()) {
        records::append(writer.file(), &records_chunk(records, &[])?)?;
    }
    if let Some(pack) = facts.filter(|_| !has_facts) {
        writer.file().fact(SESSION_FACTS, SESSION_FACTS_FORMAT, pack)?;
    }
    let revision = writer.commit(None, &state.encode()?)?;
    writer.into_sink().into_inner()?.sync_all()?;
    Ok(revision)
}

pub fn attach_facts(path: &Path, session_facts: &[u8]) -> io::Result<bool> {
    let recording = open_reading(path)?;
    if recording.fact(SESSION_FACTS)?.is_some() {
        return Ok(true);
    }
    let (held, _) = read_records(&recording)?;
    let Some(session) = held.sessions.last() else { return Ok(false) };
    let Some(pack) = super::session_facts_for(session_facts, &session.identity) else { return Ok(false) };
    let saved = saved_revision(&recording)? == Some(recording.revision());
    drop(recording);
    revise(path, None, Some(pack), saved)?;
    Ok(true)
}

pub fn cut_back(path: &Path, revision: Revision) -> io::Result<()> {
    discard_tail(path, newest(path)?.revision, revision, None)
}

pub fn discard_tail(path: &Path, expected: Revision, revision: Revision, source: Option<&str>) -> io::Result<()> {
    let file = open_for_writing(&held(), path)?;
    let recording = writable_revision(&file)?;
    if recording.revision() != expected {
        return Err(invalid("the recording changed; nothing discarded"));
    }
    if expected == revision {
        return Ok(());
    }
    let Some(kept) = super::file::prefix(file.try_clone()?, revision)? else {
        return Err(invalid(format!("{} does not hold revision {}", path.display(), revision.number)));
    };
    if let Some(source) = source {
        let before = read_records(&kept)?.0.cursors;
        let after = read_records(&recording)?.0.cursors;
        let owned = after.strip_prefix(before.as_slice()).is_some_and(|suffix| {
            !suffix.is_empty() && suffix.iter().all(|cursor| cursor.source == source)
        });
        if !owned {
            return Err(invalid("the continuation does not belong to this session; nothing discarded"));
        }
    }
    file.set_len(revision.length)?;
    file.sync_all()
}

#[cfg(feature = "test-support")]
pub fn compacted_through_every_hour(path: &Path) -> io::Result<bool> {
    let file = open_reading(path)?;
    let settled = recording_format::writer::cycle::Settled::of(&file)?;
    let hours: u64 = file.runs().iter().map(|run| (i64::from(run.through) - i64::from(run.first) + 1).max(0) as u64).sum();
    Ok(settled.moving.is_none() && settled.hours == hours)
}

pub fn save_recording(path: &Path, campaign: &[u8]) -> io::Result<bool> {
    let file = open_for_writing(&held(), path)?;
    let recording = writable_revision(&file)?;
    if let Some(caller) = recording_writer::caller_state(&recording)?
        && let Some(held) = ResumeState::decode(&caller)?.campaign_named()?
        && !held.eq_ignore_ascii_case(campaign)
    {
        return Err(invalid("existing replay belongs to a different campaign"));
    }
    if saved_revision(&recording)? == Some(recording.revision()) {
        return Ok(false);
    }
    revise_held(file, recording, None, None, true)?;
    Ok(true)
}

struct FileClocks<'a> {
    file: &'a RecordingFile,
    runs: &'a [(RunEntry, Hour)],
    current: (BranchId, Hour, Option<Counters>),
}

impl FileClocks<'_> {
    fn read(&self, segment: BranchId, hour: Hour) -> Option<Counters> {
        let (entry, _) = self.runs.iter().rev().find(|(entry, through)| entry.branch == segment && entry.first_hour <= hour && hour <= *through)?;
        let dir = self.file.run_dir(entry.run).ok()?;
        run_counters(self.file, &dir, hour)
    }
}

impl Clocks for FileClocks<'_> {
    fn at(&mut self, segment: BranchId, hour: Hour) -> Option<Counters> {
        if (segment, hour) == (self.current.0, self.current.1) {
            return self.current.2;
        }
        self.read(segment, hour)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    Through(Option<Revision>),
    Newest,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug)]
enum Wrote<Bytes> {
    Appended(Bytes),
    Synced,
    At(u64, Bytes),
    Cut(u64),
}

#[cfg(test)]
type Watch = Arc<std::sync::Mutex<Option<Box<dyn FnMut(Wrote<&[u8]>) + Send>>>>;

struct Disk {
    file: FileSink,
    #[cfg(test)]
    watch: Watch,
}

#[cfg(test)]
impl Disk {
    fn done(&mut self, wrote: Wrote<&[u8]>) -> io::Result<()> {
        if let Some(watch) = self.watch.lock().map_err(|_| io::Error::other("a watch of the recording's writes was poisoned"))?.as_mut() {
            watch(wrote);
        }
        Ok(())
    }
}

impl Sink for Disk {
    fn len(&self) -> u64 {
        self.file.len()
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.append(bytes)?;
        #[cfg(test)]
        self.done(Wrote::Appended(bytes))?;
        Ok(())
    }

    fn sync(&mut self) -> io::Result<()> {
        self.file.sync()?;
        #[cfg(test)]
        self.done(Wrote::Synced)?;
        Ok(())
    }

    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        self.file.read_at(at, out)
    }

    fn write_at(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        self.file.write_at(at, bytes)?;
        #[cfg(test)]
        self.done(Wrote::At(at, bytes))?;
        Ok(())
    }

    fn set_len(&mut self, length: u64) -> io::Result<()> {
        self.file.set_len(length)?;
        #[cfg(test)]
        self.done(Wrote::Cut(length))?;
        Ok(())
    }

    fn flush_sink(&mut self) -> io::Result<()> {
        self.file.flush_sink()
    }

    fn reader(&self) -> Option<Arc<dyn ReadAt + Send + Sync>> {
        self.file.reader()
    }
}

pub struct LiveWriter {
    path: PathBuf,
    source: String,
    capture: u32,
    known: Known,
    file: Option<HourWriter<Disk>>,
    begun: Option<(envelope::Identity, SessionStart)>,
    begun_raw: Vec<u8>,
    run: Option<Run>,
    context: Option<BranchId>,
    branches: BTreeMap<BranchId, Branch>,
    pending: Records,
    pending_runs: Vec<RunEntry>,
    run_entries: Vec<RunEntry>,
    runs: u32,
    last_branch: Option<BranchId>,
    segments: u32,
    read: u64,
    started: Option<RunEntry>,
    continuing: Option<RecoveryNote>,
    catching: Option<Catching>,
    hours: u64,
    finished: bool,
    columns: Vec<usize>,
    store: Store,
    adapter: Adapter,
    writers: Writers,
    writer_ns: u64,
    spent: Spent,
    saved: Option<Revision>,
    defined: bool,
    defined_with: Option<(recording_facts::FactSlice, Option<replay_data::identity::Loaded>)>,
    stale_forms: bool,
    pack: Option<recording_facts::FactSlice>,
    kept: Option<Revision>,
    cycles: Cycles,
    defer_compactions: bool,
    finalizing: bool,
    parallel_compression: bool,
    cadence: Cadence,
    batch_hours: Option<Hour>,
    #[cfg(test)]
    codec: Codec,
    #[cfg(test)]
    with_forms: bool,
    #[cfg(test)]
    watch: Watch,
}

#[cfg(test)]
struct TestConfig {
    codec: Codec,
    with_forms: bool,
    cadence: Cadence,
}

impl LiveWriter {
    pub fn open_with(path: &Path, source: &str, capture: u32, writers: Writers) -> io::Result<Self> {
        Self::open_compacting(path, source, capture, writers, Cycles::new(CODEC), Kept::Through(None))
    }

    pub fn open_compacting(path: &Path, source: &str, capture: u32, writers: Writers, cycles: Cycles, kept: Kept) -> io::Result<Self> {
        Self::open_for_session(path, source, capture, writers, cycles, kept, false)
    }

    pub fn open_for_session(path: &Path, source: &str, capture: u32, writers: Writers, cycles: Cycles, kept: Kept, finalizing: bool) -> io::Result<Self> {
        Self::open_configured(
            path,
            source,
            capture,
            writers,
            cycles,
            kept,
            finalizing,
            #[cfg(test)]
            TestConfig { codec: CODEC, with_forms: false, cadence: Cadence::RECORDING },
            #[cfg(test)]
            true,
        )
    }

    #[cfg(test)]
    fn open_test(
        path: &Path,
        source: &str,
        capture: u32,
        writers: Writers,
        cycles: Cycles,
        kept: Kept,
        config: TestConfig,
    ) -> io::Result<Self> {
        Self::open_configured(path, source, capture, writers, cycles, kept, false, config, false)
    }

    fn open_configured(
        path: &Path,
        source: &str,
        capture: u32,
        writers: Writers,
        cycles: Cycles,
        kept: Kept,
        finalizing: bool,
        #[cfg(test)] config: TestConfig,
        #[cfg(test)] parallel_compression: bool,
    ) -> io::Result<Self> {
        #[cfg(not(test))]
        let (cadence, parallel_compression) = (Cadence::RECORDING, true);
        #[cfg(test)]
        let TestConfig { codec, with_forms, cadence } = config;
        let kinds = schema()?;
        let columns: Vec<usize> = kinds.iter().map(Vec::len).collect();
        let derived = writers.tables();
        let mut store = {
            let _label = label("store");
            Store::new(kinds, replay_recording::schema::keeps_last().to_vec())
        };
        store.declare_logs(&replay_data::rows::logs())?;
        let mut live_read = vec![false; columns.len()];
        for table in recorder_forms::inline_input_tables() {
            if let Some(slot) = live_read.get_mut(table.index()) {
                *slot = true;
            }
        }
        for &table in &derived {
            if let Some(slot) = live_read.get_mut(table) {
                *slot = true;
            }
        }
        for table in [
            TableId::Campaign,
            TableId::Clock,
            TableId::Players,
            TableId::LocalPlayer,
            TableId::TagHolders,
            TableId::TagNames,
            TableId::Countries,
            TableId::Divisions,
            TableId::DivisionMovement,
            TableId::DivisionStatus,
            TableId::DivisionTransportSpeeds,
            TableId::LexicalTokens,
            TableId::ModifierDefinitions,
            TableId::NavalCombatDetails,
            TableId::NavalCombatShips,
            TableId::NavalModifierTrees,
            TableId::NavalModifierTreeSamples,
            TableId::PowerBalanceModifierBreakdowns,
            TableId::SimulationFeatures,
            TableId::WeatherProvinces,
        ] {
            if let Some(slot) = live_read.get_mut(table.index()) {
                *slot = true;
            }
        }
        store.set_freezeable(live_read.into_iter().map(|read| !read).collect());
        let mut writer = Self {
            path: path.to_path_buf(),
            source: source.to_owned(),
            capture,
            known: Known::default(),
            file: None,
            begun: None,
            begun_raw: Vec::new(),
            run: None,
            context: None,
            branches: BTreeMap::new(),
            pending: Records::default(),
            pending_runs: Vec::new(),
            run_entries: Vec::new(),
            runs: 0,
            last_branch: None,
            segments: 0,
            read: 0,
            started: None,
            continuing: None,
            catching: None,
            hours: 0,
            finished: false,
            columns,
            store,
            adapter: Adapter::leaving(&derived, replay_recording::schema::names()),
            writers,
            writer_ns: 0,
            spent: Spent::default(),
            saved: None,
            defined: false,
            defined_with: None,
            stale_forms: false,
            pack: None,
            kept: match kept {
                Kept::Through(revision) => revision,
                Kept::Newest => None,
            },
            cycles,
            defer_compactions: false,
            finalizing,
            batch_hours: None,
            parallel_compression,
            cadence,
            #[cfg(test)]
            codec,
            #[cfg(test)]
            with_forms,
            #[cfg(test)]
            watch: Watch::default(),
        };
        match fs::metadata(path) {
            Ok(_) => writer.take_up(kept == Kept::Newest)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        Ok(writer)
    }

    pub fn segments(&self) -> u32 {
        self.segments
    }

    pub fn finished(&self) -> bool {
        self.finished
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn moved(&mut self, path: &Path) {
        self.path = path.to_path_buf();
    }

    pub fn created(&self) -> bool {
        self.file.is_some() || self.finished && self.path.exists()
    }

    pub fn saved(&self) -> Option<Revision> {
        self.saved
    }

    pub fn kept(&self) -> Option<Revision> {
        self.kept
    }

    pub fn compaction_running(&self) -> bool {
        self.cycles.running()
    }

    pub fn compactions(&mut self) -> Vec<Compaction> {
        self.cycles.take_outcomes()
    }

    pub fn defer_compactions(&mut self, defer: bool) {
        self.defer_compactions = defer;
    }

    pub fn set_finalizing(&mut self, finalizing: bool) {
        self.finalizing = finalizing;
        if let Some(file) = &mut self.file {
            file.set_finalizing(finalizing);
        }
    }

    pub fn set_batch_hours(&mut self, hours: Hour) {
        let hours = hours.max(1);
        self.batch_hours = Some(hours);
        if let Some(file) = &mut self.file {
            file.set_batch_hours(hours);
        }
    }

    pub fn set_parallel_compression(&mut self, parallel: bool) {
        self.parallel_compression = parallel;
        if let Some(file) = &mut self.file {
            file.set_parallel_compression(parallel);
        }
    }

    pub fn set_cadence(&mut self, hours: Hour, bytes: u64) {
        self.cadence = Cadence { hours: hours.max(1), bytes: bytes.max(1) };
        if let Some(file) = &mut self.file {
            file.set_cadence(self.cadence);
        }
    }

    pub fn derive_ns(&self) -> u64 {
        self.writer_ns
    }

    pub fn writer_spent(&self) -> Vec<(&'static str, u64)> {
        self.writers.spent()
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn spent(&self) -> Spent {
        self.spent
    }

    pub fn length(&self) -> Option<u64> {
        self.file.as_ref().map(|file| recording_format::Sink::len(file.sink()))
    }

    pub fn resume_bytes(&self) -> Option<recording_writer::ResumeBytes> {
        self.file.as_ref().map(HourWriter::resume_bytes)
    }

    pub fn writer_memory_bytes(&self) -> Option<recording_format::writer::WriterMemoryBytes> {
        self.file.as_ref().map(HourWriter::writer_memory_bytes)
    }

    pub fn writer_blobs(&self) -> io::Result<Vec<(&'static str, usize)>> {
        self.writers.blob_sizes()
    }

    pub fn held_parts(&self) -> Vec<(String, u64)> {
        let (store, _) = self.store.bytes();
        vec![
            ("store".to_owned(), store.total() as u64),
            ("of the store, strings".to_owned(), store.strings as u64),
            ("writers' definitions".to_owned(), self.writers.definitions().bytes() as u64),
        ]
    }

    pub fn capture_mode(&self) -> Option<CaptureMode> {
        self.begun.as_ref().map(|(_, session)| session.capture_mode)
    }

    fn make_forms(&self, pack: Option<&recording_facts::FactSlice>, identity: Option<&Identity>) -> Box<dyn Forms> {
        #[cfg(test)]
        if self.with_forms {
            return forms(pack, identity);
        }
        let _ = (pack, identity);
        Box::new(NoForms)
    }

    fn settings(&self) -> io::Result<HourSettings> {
        let mut settings = hour_settings(self.capture_mode().ok_or_else(|| invalid("A recording's tables are declared once its session is known"))?);
        settings.cadence = self.cadence;
        #[cfg(test)]
        {
            settings.codec = self.codec;
        }
        Ok(settings)
    }

    #[cfg(test)]
    fn watched(&self, watch: Option<Box<dyn FnMut(Wrote<&[u8]>) + Send>>) {
        *self.watch.lock().expect("the watch of the recording's writes") = watch;
    }

    fn disk(&self, file: File) -> io::Result<Disk> {
        Ok(Disk {
            file: FileSink::new(file)?,
            #[cfg(test)]
            watch: Arc::clone(&self.watch),
        })
    }

    fn position(&self) -> Position {
        Position { segment: self.segments, read: self.read }
    }

    fn take_up(&mut self, newest_kept: bool) -> io::Result<()> {
        let _lt = engine_allocation::labels::enter(engine_allocation::labels::owner("take_up_open"), engine_allocation::labels::Kind::Operator);
        let file = open_for_writing(&held(), &self.path)?;
        let recording = match writable_revision(&file) {
            Ok(recording) => recording,
            Err(recording_format::Refused::NoRevision) => {
                drop(file);
                fs::remove_file(&self.path)?;
                return Ok(());
            }
            Err(refused) => return Err(refused.into()),
        };
        for dir in recording::run_directories(&recording) {
            dir.map_err(|why| io::Error::new(io::ErrorKind::InvalidData, why))?;
        }
        let length = recording.revision().length;
        file.set_len(length)?;
        let (records, runs) = read_records(&recording)?;
        let cursor = records.cursors.iter().rev().find(|cursor| cursor.source == self.source && cursor.capture == self.capture).cloned();
        self.known = Known {
            sessions: records.sessions.clone(),
            branches: records.branches.iter().map(|branch| (branch.id, branch.clone())).collect(),
            gaps: records.gaps.iter().map(Gap::try_clone).collect::<io::Result<_>>()?,
            losses: records.controls.iter().filter(|control| matches!(control, ControlRecord::EventLoss { .. })).cloned().collect(),
            stops: records.stops.iter().map(|stop| (stop.spool.clone(), stop.capture)).collect(),
            facts: recording.facts().iter().any(|fact| fact.name == SESSION_FACTS),
        };
        for run in &runs {
            self.branches.entry(run.branch).or_default().admit = Some(true);
        }
        self.runs = runs.len() as u32;
        self.run_entries = runs.clone();
        self.last_branch = runs.last().map(|run| run.branch);
        if let Some(cursor) = &cursor {
            self.finished = cursor.finished;
        }
        let pack = if let Some(fact) = recording.facts().iter().find(|fact| fact.name == SESSION_FACTS) {
            let settled_end = recording_format::writer::cycle::Settled::of(&recording).map_or(0, |s| s.settled);
            let file_backed = fact.extent.codec == Codec::Packed && fact.extent.stored > 1 && fact.extent.end() <= settled_end;
            let loaded_pack = if !file_backed || !self.writers.wanted().is_empty() {
                recording.fact(SESSION_FACTS)?.map(|(_, pack)| Arc::new(pack))
            } else {
                None
            };
            let backing = if file_backed {
                recording_facts::FactSlice::File {
                    read: Arc::new(reading(&self.path)?),
                    offset: fact.extent.offset + 1,
                    length: u64::from(fact.extent.stored - 1),
                }
            } else {
                let pack = loaded_pack.as_ref().expect("loaded session facts");
                match spill_facts_pack(pack) {
                    Ok(slice) => slice,
                    Err(_) => recording_facts::FactSlice::Bytes(Arc::clone(pack)),
                }
            };
            if !self.writers.wanted().is_empty()
                && let Some(held_pack) = loaded_pack
            {
                let _label = label("definitions");
                match self.known.sessions.last() {
                    Some(session) => {
                        self.writers.define_from(&Facts::held(held_pack), &session.identity);
                        self.defined_with = Some((backing.clone(), session.identity.verification.loaded().cloned()));
                    }
                    None => self.writers.define(Definitions::absent("the recording's game facts name no session")),
                }
            }
            self.defined = true;
            Some(backing)
        } else {
            None
        };
        let under_way = cursor.as_ref().is_some_and(|cursor| !cursor.finished);
        let mut settings = match self.known.sessions.last() {
            Some(session) => hour_settings(session.capture_mode),
            None => HourSettings { codec: CODEC, rules: CloseRules::LIVE, cadence: Cadence::RECORDING, tables: Vec::new() },
        };
        settings.cadence = self.cadence;
        #[cfg(test)]
        {
            settings.codec = self.codec;
        }
        let forms_box = self.make_forms(pack.as_ref(), self.known.sessions.last().map(|session| &session.identity));
        drop(_lt);
        let (mut writer, caller) = {
            let _lr = engine_allocation::labels::enter(engine_allocation::labels::owner("take_up_resume"), engine_allocation::labels::Kind::Operator);
            HourWriter::resume(self.disk(file)?, &recording, settings, forms_box)?
        };
        writer.set_parallel_compression(self.parallel_compression);
        writer.set_finalizing(self.finalizing);
        if let Some(hours) = self.batch_hours {
            writer.set_batch_hours(hours);
        }
        let ResumeState { source, capture, at, saved, identity, campaign: _, records: records_state, run, adapter, writers } = ResumeState::decode(&caller)?;
        let own = source == self.source.as_bytes() && capture == self.capture;
        if self.finished && !own {
            if newest_kept {
                self.kept = Some(recording.revision());
            }
            return Ok(());
        }
        if let Saved::Earlier(revision) = saved {
            self.saved = Some(revision);
        }
        self.set_cycle_floor(recording.revision(), writer.facts_floor());
        self.cycles.taken_up(&mut writer)?;
        let recording = match self.cycles.newest() {
            Some(_) => RecordingFile::open(Arc::new(reading(&self.path)?))?,
            None => recording,
        };
        let taken = recording.revision();
        if newest_kept {
            self.kept = Some(taken);
        }
        let mut refused = None;
        if matches!(saved, Saved::This) {
            self.saved = Some(taken);
        }
        if self.finished {
            drop(recording);
            self.file = Some(writer);
            let revision = self.cycle(taken, false)?;
            self.cycle(revision, true)?;
            self.file = None;
            return Ok(());
        }
        if !own {
            if under_way {
                return Err(invalid(format!(
                    "{}: its resume state is of capture {capture} of {}, which is under way in it; finish that session first",
                    self.path.display(),
                    String::from_utf8_lossy(&source),
                )));
            }
            if writer.open_run().is_some() {
                return Err(invalid(format!("{}: a run under way in it is of another capture than its resume state names", self.path.display())));
            }
            self.file = Some(writer);
            self.segments = 0;
            return Ok(());
        }
        self.segments = at.segment;
        self.read = 0;
        if !identity.is_empty() {
            let session = cursor
                .as_ref()
                .and_then(|cursor| self.known.sessions.iter().find(|session| session.id == cursor.session))
                .cloned()
                .ok_or_else(|| invalid("The recording's cursor names a session it does not hold"))?;
            self.begun = Some((envelope::Identity::read_capture(&identity)?, session));
            self.begun_raw = identity;
        }
        if !records_state.is_empty() {
            self.restore_records(&records_state)?;
        }
        if let Some(entry) = run {
            let open = writer.open_run().ok_or_else(|| invalid(format!("{}: its resume state names a run the recording does not hold under way", self.path.display())))?;
            if open.run != entry.run || open.branch != entry.branch || open.first != entry.first_hour {
                return Err(invalid(format!("{}: its resume state and its run under way differ", self.path.display())));
            }
            let through = open.next - 1;
            let hours = u32::try_from(through - entry.first_hour + 1).map_err(|_| invalid("A run taken up ends before it begins"))?;
            let (journal, derived) = (&mut self.adapter, &mut self.writers);
            let mut pins = |store: &mut Store| -> io::Result<()> {
                journal.load(&adapter)?;
                journal.pin_refusals(store)?;
                derived.start_run();
                derived.load(&writers, store)
            };
            match {
                let _lrb = engine_allocation::labels::enter(engine_allocation::labels::owner("take_up_rebuild"), engine_allocation::labels::Kind::Operator);
                writer.rebuild(&recording, &mut self.store, &mut pins)
            } {
                Ok(Rebuilt::Continues) => {
                    self.writers.prime(&self.store, entry.branch, through);
                    self.store.trim_tables();
                    self.run = Some(Run { branch: entry.branch, epoch: entry.epoch, first_hour: entry.first_hour, hours, skipped: false, started: true });
                    self.started = Some(entry);
                }
                Ok(Rebuilt::Retires(why)) => {
                    writer.renew_forms(self.make_forms(pack.as_ref(), self.known.sessions.last().map(|session| &session.identity)))?;
                    writer.set_finalizing(self.finalizing);
                    self.writers.prime(&self.store, entry.branch, through);
                    self.store.trim_tables();
                    self.run = Some(Run { branch: entry.branch, epoch: entry.epoch, first_hour: through + 1, hours: 0, skipped: false, started: true });
                    self.started = Some(entry);
                    self.continuing = Some(RecoveryNote {
                        session: self.begun.as_ref().map(|(_, session)| session.id),
                        segment: at.segment,
                        valid_bytes: 0,
                        reason: format!("{why}; its run ends at hour {through}, and its branch goes on in a new run from hour {}", through + 1),
                    });
                }
                Err(error) if not_continued(&error) => {
                    self.run = Some(Run { branch: entry.branch, epoch: entry.epoch, first_hour: entry.first_hour, hours, skipped: true, started: false });
                    refused = Some(RecoveryNote {
                        session: self.begun.as_ref().map(|(_, session)| session.id),
                        segment: at.segment,
                        valid_bytes: 0,
                        reason: format!("{error}; its run ends at hour {through}, and the hours after it until the next run are not recorded"),
                    });
                }
                Err(error) => return Err(error),
            }
        }
        drop(recording);
        self.catching = (at.read > 0).then_some(Catching { to: at });
        if under_way && cursor.as_ref().is_some_and(|cursor| cursor.segments > 0) && self.begun.is_none() {
            return Err(invalid(format!(
                "{}: capture {} of {} is under way in it, and its resume state is gone, so its hours cannot go on",
                self.path.display(),
                self.capture,
                self.source
            )));
        }
        self.file = Some(writer);
        if let Some(note) = refused {
            self.pending.notes.push(note);
            let chunk = records_chunk(&self.pending, &[])?;
            let resume = self.resume_state(at, false)?;
            let file = self.file.as_mut().expect("taken up");
            records::append(file.file(), &chunk)?;
            file.finish_run(&resume)?;
            self.pending = Records::default();
        } else {
            self.cycle(taken, false)?;
        }
        Ok(())
    }

    fn resume_state(&self, at: Position, saves: bool) -> io::Result<Vec<u8>> {
        let open = self.file.as_ref().is_some_and(|file| file.open_run().is_some());
        let run = self.started.clone().filter(|_| open);
        let (adapter, writers) = match run {
            Some(_) => (self.adapter.save(), self.writers.save()?),
            None => (Vec::new(), Vec::new()),
        };
        ResumeState {
            source: self.source.as_bytes().to_vec(),
            capture: self.capture,
            at,
            saved: if saves { Saved::This } else { self.saved.map_or(Saved::No, Saved::Earlier) },
            identity: self.begun_raw.clone(),
            campaign: self.begun.as_ref().map(|(identity, _)| identity.campaign.clone()).unwrap_or_default(),
            records: if self.begun.is_some() { self.records_state()? } else { Vec::new() },
            run,
            adapter,
            writers,
        }
        .encode()
    }

    fn records_state(&self) -> io::Result<Vec<u8>> {
        let mut out = Bytes::new();
        match self.context {
            None => out.u8(0)?,
            Some(branch) => {
                out.u8(1)?;
                out.varint(branch)?;
            }
        }
        match self.run.filter(|run| run.skipped) {
            None => out.u8(0)?,
            Some(run) => {
                out.u8(1)?;
                out.varint(run.branch)?;
                out.u8(run.epoch)?;
                out.varint(u64::from(run.first_hour as u32))?;
                out.varint(u64::from(run.hours))?;
            }
        }
        let unwritten: Vec<_> = self.branches.iter().filter(|(_, branch)| branch.admit != Some(true)).collect();
        out.varint(unwritten.len() as u64)?;
        for (id, branch) in unwritten {
            out.varint(*id)?;
            out.u8(u8::from(branch.load.is_some()) | u8::from(branch.bootstrap) << 1 | u8::from(branch.qpc.is_some()) << 2 | u8::from(branch.admit == Some(false)) << 3)?;
            out.raw(&branch.load.unwrap_or(0).to_le_bytes())?;
            out.raw(&branch.qpc.unwrap_or(0).to_le_bytes())?;
            out.varint(branch.held.len() as u64)?;
            for record in &branch.held {
                put_blob(&mut out, &spool::encode_record(record)?)?;
            }
        }
        Ok(out.into_bytes())
    }

    fn restore_records(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut reader = Reader::new(bytes);
        self.context = match reader.u8()? {
            0 => None,
            _ => Some(reader.varint()?),
        };
        if reader.u8()? != 0 {
            self.run = Some(Run {
                branch: reader.varint()?,
                epoch: reader.u8()?,
                first_hour: reader.varint_u32()? as i32,
                hours: reader.varint_u32()?,
                skipped: true,
                started: false,
            });
        }
        let count = reader.count()?;
        if count > bytes.len() {
            return Err(invalid("The records' resume state counts more branches than it holds"));
        }
        for _ in 0..count {
            let id = reader.varint()?;
            let flags = reader.u8()?;
            let load = i64::from_le_bytes(reader.raw(8)?.try_into().expect("eight bytes"));
            let qpc = u64::from_le_bytes(reader.raw(8)?.try_into().expect("eight bytes"));
            let records = reader.count()?;
            if records > bytes.len() {
                return Err(invalid("The records' resume state counts more records than it holds"));
            }
            let mut held = Vec::with_capacity(records);
            for _ in 0..records {
                held.push(spool::decode_record(&blob(&mut reader)?)?);
            }
            self.branches.insert(
                id,
                Branch {
                    load: (flags & 1 != 0).then_some(load),
                    bootstrap: flags & 2 != 0,
                    qpc: (flags & 4 != 0).then_some(qpc),
                    admit: (flags & 8 != 0).then_some(false),
                    held,
                },
            );
        }
        reader.finish()
    }

    pub fn advance(&mut self, source: &mut dyn Source, host: &mut dyn Host, stop: &dyn Fn() -> bool) -> io::Result<Progress> {
        loop {
            if self.finished {
                return Ok(Progress::Finished);
            }
            let reading = Instant::now();
            let record = source.record()?;
            self.spent.journal += reading.elapsed();
            let Some(record) = record else { return Ok(Progress::Waiting) };
            if self.catching.is_some() {
                self.catch_up(record)?;
                source.advance();
                continue;
            }
            let ends_segment = matches!(record, Record::Next | Record::Finish { .. });
            let taken = self.take(record, host)?;
            match taken {
                Taken::Waits(asked) => return Ok(Progress::Undecided(asked)),
                Taken::AwaitsFacts => return Ok(Progress::AwaitsFacts),
                Taken::Moved => {
                    source.advance();
                    if !ends_segment {
                        self.read += 1;
                    }
                }
                Taken::Settled => {
                    source.advance();
                    source.retire(self.segments)?;
                }
                Taken::Finished => {
                    source.advance();
                    source.retire(self.segments)?;
                    return Ok(Progress::Finished);
                }
            }
            if stop() {
                return Ok(Progress::Paused);
            }
        }
    }

    fn catch_up(&mut self, record: Record<'_>) -> io::Result<()> {
        let Some(Catching { to }) = self.catching else { return Ok(()) };
        match record {
            Record::Next | Record::Finish { .. } => {
                self.segments = self.segments.checked_add(1).ok_or_else(|| invalid("A capture's segments pass 2^32"))?;
                self.read = 0;
            }
            _ => self.read += 1,
        }
        if self.position() == to {
            self.catching = None;
        } else if self.position() > to {
            return Err(invalid("The journal passed the place its recording committed"));
        }
        Ok(())
    }

    pub fn take(&mut self, record: Record<'_>, host: &mut dyn Host) -> io::Result<Taken> {
        if self.finished {
            return Err(invalid("A capture's records end with its finish"));
        }
        match record {
            Record::Begin { identity, capture } => {
                if self.begun.is_some() {
                    return Err(invalid("A capture begins once"));
                }
                let raw = identity.to_vec();
                let identity = envelope::Identity::read_capture(identity)?;
                let session = capture_session(capture)?;
                self.begin(identity, session)?;
                self.begun_raw = raw;
                Ok(Taken::Moved)
            }
            Record::Controls(records) => {
                for bytes in records {
                    self.given(spool::decode_record(bytes)?, host)?;
                }
                Ok(Taken::Moved)
            }
            Record::Run { branch, epoch, first_hour } => {
                self.end_run(host)?;
                self.run = Some(Run { branch, epoch, first_hour, hours: 0, skipped: false, started: false });
                self.started = Some(RunEntry { run: RunId(self.runs), branch, epoch, first_hour });
                Ok(Taken::Moved)
            }
            Record::Hour { witness, manifest, sections } => self.hour(witness, manifest, sections, host),
            Record::Next => {
                self.segments = self.segments.checked_add(1).ok_or_else(|| invalid("A capture's segments pass 2^32"))?;
                self.read = 0;
                self.settle(host, None, false)
            }
            Record::Finish { stop } => {
                let mut ends_run = false;
                if let Some(run) = self.run {
                    if run.skipped {
                        host.skipped(&self.asked(run.branch, false, false), u64::from(run.hours));
                    } else if run.started {
                        ends_run = true;
                    }
                    self.run = None;
                    self.started = None;
                    self.continuing = None;
                }
                self.segments = self.segments.saturating_add(1);
                self.read = 0;
                self.settle(host, Some(stop), ends_run)
            }
        }
    }

    fn begin(&mut self, identity: envelope::Identity, session: SessionStart) -> io::Result<()> {
        session.identity.validate()?;
        if let Some(held) = self.known.sessions.first()
            && (!held.identity.same_content(&session.identity) || held.capture_mode != session.capture_mode)
        {
            return Err(invalid("A capture of other content or another capture mode than its recording's; record into a new file"));
        }
        if self.known.sessions.iter().any(|held| held.id == session.id && *held != session) {
            return Err(invalid("conflicting session context"));
        }
        let unproven = session.identity.verification.loaded().cloned();
        if let Some((facts, defined)) = &self.defined_with
            && *defined != unproven
        {
            let _label = label("definitions");
            let mut held = vec![0; usize::try_from(facts.len()).map_err(|_| invalid("A game facts pack exceeds memory"))?];
            facts.read_at(0, &mut held)?;
            facts.release();
            self.writers.define_from(&Facts::held(Arc::new(held)), &session.identity);
            let facts = self.defined_with.take().map(|(facts, _)| facts).expect("a definition's facts");
            self.defined_with = Some((facts, unproven));
            self.stale_forms = true;
        }
        self.begun = Some((identity, session));
        self.renew_stale_forms()
    }

    fn renew_stale_forms(&mut self) -> io::Result<()> {
        if !self.stale_forms || self.file.as_ref().is_none_or(|file| file.open_run().is_some()) {
            return Ok(());
        }
        let facts = self.defined_with.as_ref().map(|(facts, _)| facts.clone());
        let forms = self.make_forms(facts.as_ref(), self.session().ok().map(|session| &session.identity));
        self.file.as_mut().expect("a file to renew").renew_forms(forms)?;
        self.stale_forms = false;
        Ok(())
    }

    fn session(&self) -> io::Result<&SessionStart> {
        self.begun.as_ref().map(|(_, session)| session).ok_or_else(|| invalid("A capture's records precede its start"))
    }

    fn asked(&self, branch: BranchId, hour: bool, last: bool) -> Asked {
        let known = self.branches.get(&branch);
        Asked { branch, load: known.and_then(Branch::load), qpc: known.and_then(|known| known.qpc), hour, last }
    }

    fn decide(&mut self, branch: BranchId, host: &mut dyn Host, hour: bool, last: bool) -> io::Result<Admit> {
        let decided = match self.branches.get(&branch).and_then(|known| known.admit) {
            Some(admit) => return Ok(if admit { Admit::Write } else { Admit::Skip }),
            None if self.known.branches.contains_key(&branch) => Admit::Write,
            None => match host.admit(&self.asked(branch, hour, last)) {
                Admit::Wait if last => Admit::Skip,
                admit => admit,
            },
        };
        if decided == Admit::Wait {
            return Ok(Admit::Wait);
        }
        let known = self.branches.entry(branch).or_default();
        known.admit = Some(decided == Admit::Write);
        let held = std::mem::take(&mut known.held);
        if decided == Admit::Write {
            for record in held {
                self.keep(record)?;
            }
        }
        Ok(decided)
    }

    fn given(&mut self, record: spool::Record, host: &mut dyn Host) -> io::Result<()> {
        let branch = match &record {
            spool::Record::SessionStart(_) => return Ok(()),
            spool::Record::Frame(_) => return Err(invalid("A capture's records hold no frame")),
            spool::Record::BranchStart(start) => {
                self.context = Some(start.id);
                Some(start.id)
            }
            spool::Record::Gap(gap) => Some(gap.branch),
            spool::Record::Control(ControlRecord::PlayerCommands { packet, .. }) => {
                if let Some(phase) = &packet.phase {
                    let known = self.branches.entry(packet.branch).or_default();
                    known.qpc.get_or_insert(phase.qpc);
                    if phase.load_signal == 0 {
                        known.bootstrap = true;
                    } else {
                        known.load.get_or_insert(phase.load_signal);
                    }
                }
                Some(packet.branch)
            }
            spool::Record::Control(ControlRecord::EventLoss { branch, .. }) => Some(*branch),
            spool::Record::Control(_) => self.context,
        };
        let Some(branch) = branch else {
            return self.keep(record);
        };
        match self.decide(branch, host, false, false)? {
            Admit::Write => self.keep(record),
            Admit::Skip => Ok(()),
            Admit::Wait => {
                self.branches.entry(branch).or_default().held.push(record);
                Ok(())
            }
        }
    }

    fn keep_session(&mut self) -> io::Result<()> {
        let session = self.session()?;
        if self.known.sessions.iter().any(|held| held.id == session.id) {
            return Ok(());
        }
        session.validate()?;
        let session = session.clone();
        self.known.sessions.push(session.clone());
        self.pending.sessions.push(session);
        Ok(())
    }

    fn keep_branch(&mut self, start: BranchStart) -> io::Result<()> {
        start.validate()?;
        if !self.known.sessions.iter().any(|session| session.id == start.session) {
            return Err(invalid("branch refers to an unknown session"));
        }
        match self.known.branches.get(&start.id) {
            Some(held) if *held != start => Err(invalid("conflicting branch context")),
            Some(_) => Ok(()),
            None => {
                self.known.branches.insert(start.id, start.clone());
                self.pending.branches.push(start);
                Ok(())
            }
        }
    }

    fn keep(&mut self, record: spool::Record) -> io::Result<()> {
        self.keep_session()?;
        match record {
            spool::Record::SessionStart(_) | spool::Record::Frame(_) => Ok(()),
            spool::Record::BranchStart(start) => self.keep_branch(start),
            spool::Record::Gap(gap) => {
                gap.validate()?;
                if !self.known.gaps.contains(&gap) {
                    self.known.gaps.push(gap.try_clone()?);
                    self.pending.gaps.push(gap);
                }
                Ok(())
            }
            spool::Record::Control(control) => {
                if !self.known.sessions.iter().any(|session| session.id == control.session()) {
                    return Err(invalid("control has no matching session context"));
                }
                if let ControlRecord::PlayerCommands { session, packet } = &control
                    && let Some(phase) = &packet.phase
                {
                    phase.validate()?;
                    let campaign = &self.begun.as_ref().expect("a session was kept").0.campaign;
                    if phase.start.session != *session || phase.start.id != packet.branch || !phase.campaign.eq_ignore_ascii_case(campaign) {
                        return Err(invalid("command phase has conflicting campaign or branch context"));
                    }
                    self.keep_branch(phase.start.clone())?;
                }
                if matches!(control, ControlRecord::EventLoss { .. }) {
                    if self.known.losses.contains(&control) {
                        return Ok(());
                    }
                    self.known.losses.push(control.clone());
                }
                self.pending.controls.push(control);
                Ok(())
            }
        }
    }

    fn hour(&mut self, witness: Option<Witness>, manifest: &[u8], sections: Sections<'_>, host: &mut dyn Host) -> io::Result<Taken> {
        let run = self.run.ok_or_else(|| invalid("An hour needs a run under way"))?;
        if !run.skipped && !self.defined && !self.known.facts && host.facts_packing() {
            return Ok(Taken::AwaitsFacts);
        }
        if let Some(witness) = witness {
            let known = self.branches.entry(run.branch).or_default();
            known.qpc.get_or_insert(witness.qpc);
            if let Some(signal) = witness.load_signal {
                known.load.get_or_insert(signal);
            }
        }
        let skipped = run.skipped
            || !run.started
                && run.hours == 0
                && match self.decide(run.branch, host, true, false)? {
                    Admit::Write => false,
                    Admit::Skip => true,
                    Admit::Wait => return Ok(Taken::Waits(self.asked(run.branch, true, false))),
                };
        let hour = run.first_hour.checked_add_unsigned(run.hours).ok_or_else(|| invalid("A run's hours pass 2^31"))?;
        if skipped {
            let run = self.run.as_mut().expect("a run under way");
            run.skipped = true;
            run.hours += 1;
            return Ok(Taken::Moved);
        }
        if !run.started {
            self.start_run()?;
        }
        if !self.defined && !self.known.facts {
            self.take_facts(host)?;
        }
        let continues = self.continuing.is_some();
        let timings = self.apply(manifest, sections, run.branch, hour)?;
        if run.hours == 0 {
            self.begin_file_run(run)?;
        }
        let ending = Instant::now();
        let file = self.file.as_mut().ok_or_else(|| invalid("A run under way writes its file"))?;
        file.timed(timings);
        let batch_due = file.hour_deferred_batch(&self.store, hour)?;
        let promoted = self.cycles.promoted();
        if batch_due && !(promoted && !self.finalizing) {
            if !self.finalizing && !promoted {
                self.store.trim_tables();
                self.adapter.shed(&mut self.store);
                engine_allocation::collect_now();
            }
            self.file.as_mut().expect("open").flush_forms_batch()?;
        }
        if run.hours == 0 && !continues {
            self.adapter.shed(&mut self.store);
            if let Some(file) = self.file.as_mut() {
                file.shed_forms(false, &engine_allocation::collect_now);
            }
            engine_allocation::collect_now();
            if let Some(file) = self.file.as_mut() {
                file.refresh_memory_pressure();
            }
        }
        self.spent.ending += ending.elapsed();
        if let Some(witness) = witness {
            let session = self.session()?.id;
            self.pending.controls.push(ControlRecord::ClockWitness { session, qpc: witness.qpc, hour, load_signal: witness.load_signal });
        }
        self.hours += 1;
        host.hour(&Applied { store: &self.store, branch: run.branch, hour });
        if !(promoted && !self.finalizing) {
            if self.file.as_ref().is_some_and(HourWriter::due) {
                let at = Position { segment: self.segments, read: self.read + 1 };
                self.publish(host, at, false)?;
            } else if !self.finalizing && self.file.as_ref().is_some_and(HourWriter::due_trim) {
                if let Some(file) = self.file.as_mut() {
                    file.flush_deferred()?;
                }
                self.store.trim_tables();
                self.adapter.shed(&mut self.store);
                engine_allocation::collect_now();
            }
        }
        Ok(Taken::Moved)
    }

    fn apply(&mut self, manifest: &[u8], mut sections: Sections<'_>, branch: BranchId, hour: Hour) -> io::Result<HourTimings> {
        let manifest = Manifest::read(manifest, &self.columns)?;
        if manifest.branch != branch || manifest.hour != hour {
            return Err(invalid("A run's hours are continuous from its first, on its branch"));
        }
        let first = self.run.is_some_and(|run| run.hours == 0) && self.continuing.is_none();
        {
            let _label = label("store");
            let applying = Instant::now();
            self.adapter.begin_hour(&mut self.store, &manifest)?;
            for entry in &manifest.sections {
                let bytes = sections.next(entry.bytes)?;
                self.adapter.section(&mut self.store, entry, bytes)?;
            }
            if sections.left() != 0 {
                return Err(invalid("An hour holds bytes past its manifest's sections"));
            }
            self.adapter.applied(&mut self.store);
            self.spent.store += applying.elapsed();
        }
        {
            let _label = label("writers");
            let clock = Instant::now();
            self.writers.hour(branch, hour, first, &mut self.store)?;
            let spent = clock.elapsed();
            self.writer_ns += spent.as_nanos() as u64;
            self.spent.writers += spent;
        }
        let campaign = &self.begun.as_ref().ok_or_else(|| invalid("A capture's records precede its start"))?.0.campaign;
        check_campaign(&self.store, campaign)?;
        self.store.end_hour(&mut Discard)?;
        self.adapter.moved(&mut self.store);
        self.run.as_mut().expect("a run under way").hours += 1;
        Ok(HourTimings { flags: manifest.flags, callback_ns: manifest.total_ns, pool_bytes: manifest.pool_bytes, dropped_frames: manifest.dropped_frames })
    }

    fn start_run(&mut self) -> io::Result<()> {
        let run = self.run.ok_or_else(|| invalid("A run needs its start"))?;
        self.keep_session()?;
        let start = self.known.branches.get(&run.branch).ok_or_else(|| invalid("A run's branch has no start among its capture's records"))?;
        if run.first_hour < start.first_hour {
            return Err(invalid("frame precedes its branch start"));
        }
        self.begin_store_run(run.first_hour);
        self.writers.start_run();
        self.run.as_mut().expect("a run under way").started = true;
        Ok(())
    }

    fn begin_file_run(&mut self, run: Run) -> io::Result<()> {
        let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("begin_file_run"), engine_allocation::labels::Kind::Operator);
        self.file()?;
        self.renew_stale_forms()?;
        let start = self.known.branches.get(&run.branch).cloned().ok_or_else(|| invalid("A run's branch has no start among its capture's records"))?;
        let reason = match self.last_branch {
            None => StartReason::Start,
            Some(previous) if previous == run.branch => StartReason::Continuation,
            Some(_) if start.loaded_hour.is_some() => StartReason::Load,
            Some(_) => StartReason::Branch,
        };
        let entry = match self.continuing.take() {
            Some(note) => {
                self.store.thaw_all();
                self.pending.notes.push(note);
                let entry = RunEntry { run: RunId(self.runs), branch: run.branch, epoch: run.epoch, first_hour: run.first_hour };
                self.started = Some(entry.clone());
                entry
            }
            None => self.started.clone().ok_or_else(|| invalid("A run needs its start"))?,
        };
        let committed = open_reading(&self.path).ok();
        let (join, candidates) = match &committed {
            Some(file) => self.infer_join(file, &run, &start)?,
            None => (None, Vec::new()),
        };
        let file = self.file.as_mut().ok_or_else(|| invalid("A run under way writes its file"))?;
        file.begin_run(entry.run, run.branch, RunStart { first: run.first_hour, reason, join, candidates, branch: Some(run.branch), loaded: start.loaded_hour.filter(|_| start.reason == BranchReason::LoadSignal) }, committed.as_ref())?;
        self.runs += 1;
        self.last_branch = Some(run.branch);
        self.pending_runs.push(entry.clone());
        self.run_entries.push(entry);
        Ok(())
    }

    fn infer_join(&self, file: &RecordingFile, run: &Run, start: &BranchStart) -> io::Result<(Option<Join>, Vec<Candidate>)> {
        let throughs: BTreeMap<RunId, Hour> = file.runs().iter().map(|held| (held.run, held.through)).collect();
        let runs: Vec<(RunEntry, Hour)> = self.run_entries.iter().filter_map(|entry| throughs.get(&entry.run).map(|&through| (entry.clone(), through))).collect();
        if let Some((previous, through)) = runs.iter().rev().find(|(entry, _)| entry.branch == run.branch) {
            return Ok((Some(Join { parent: previous.run, hour: *through + 1, evidence: Evidence::Process, carried: true }), Vec::new()));
        }
        let mut held: BTreeMap<BranchId, Extent> = self
            .known
            .branches
            .values()
            .map(|branch| (branch.id, Extent { start: branch.clone(), first: Hour::MAX, last: Hour::MIN, recorded: Vec::new() }))
            .collect();
        for (entry, through) in &runs {
            if let Some(extent) = held.get_mut(&entry.branch) {
                extent.recorded.push((entry.first_hour, *through));
                extent.first = extent.first.min(entry.first_hour);
                extent.last = extent.last.max(*through);
            }
        }
        for gap in &self.known.gaps {
            if let Some(extent) = held.get_mut(&gap.branch) {
                extent.first = extent.first.min(gap.first_hour);
                extent.last = extent.last.max(gap.last_hour);
            }
        }
        let starts: Vec<BranchId> = held.keys().copied().collect();
        let mut current = held.remove(&run.branch).unwrap_or(Extent { start: start.clone(), first: Hour::MAX, last: Hour::MIN, recorded: Vec::new() });
        current.recorded.push((run.first_hour, run.first_hour));
        current.first = current.first.min(run.first_hour);
        current.last = current.last.max(run.first_hour);
        let mut earlier = Vec::new();
        let mut unseen = Vec::new();
        for (id, mut extent) in held {
            if extent.recorded.is_empty() {
                if extent.first <= extent.last {
                    unseen.push((id, extent.first, extent.last));
                }
            } else if id < run.branch {
                extent.recorded.sort_unstable();
                earlier.push(extent);
            }
        }
        let mut clocks = FileClocks { file, runs: &runs, current: (run.branch, run.first_hour, store_counters(&self.store)) };
        let link = found_link(&mut clocks, &earlier, &unseen, &starts, &current);
        let evidence = match link.evidence {
            Links::Counters => Evidence::Counters,
            Links::Only => Evidence::Only,
            Links::Process => Evidence::Process,
            Links::Unrecorded => Evidence::Unrecorded,
            Links::Unconfirmed => Evidence::Unconfirmed,
            Links::Chosen => return Ok((None, Vec::new())),
        };
        let Some(parent) = link.parent else { return Ok((None, Vec::new())) };
        let Some(extent) = earlier.iter().find(|extent| extent.start.id == parent) else { return Ok((None, Vec::new())) };
        let hour = match link.evidence {
            Links::Process => extent.last + 1,
            _ => recording::links::join_hour(start, run.first_hour),
        };
        let before = |branch: BranchId| runs.iter().rev().find(|(entry, _)| entry.branch == branch && entry.first_hour < hour).map(|(entry, _)| entry.run);
        let open = link.evidence.open();
        let candidates = if open { link.candidates.iter().filter_map(|&branch| before(branch)).map(|parent| Candidate { parent, hour, evidence }).collect() } else { Vec::new() };
        Ok((before(parent).map(|parent| Join { parent, hour, evidence, carried: !open }), candidates))
    }

    fn begin_store_run(&mut self, first_hour: Hour) {
        let _label = label("store");
        self.store.begin_run(first_hour);
    }

    fn file(&mut self) -> io::Result<&mut HourWriter<Disk>> {
        if self.file.is_none() {
            let forms = self.make_forms(self.pack.as_ref(), self.session().ok().map(|session| &session.identity));
            let file = open_for_writing(held().create_new(true), &self.path)?;
            let mut writer = HourWriter::create(self.disk(file)?, self.settings()?, forms)?;
            writer.set_parallel_compression(self.parallel_compression);
            writer.set_finalizing(self.finalizing);
            if let Some(hours) = self.batch_hours {
                writer.set_batch_hours(hours);
            }
            self.file = Some(writer);
        }
        Ok(self.file.as_mut().expect("created"))
    }

    fn end_run(&mut self, host: &mut dyn Host) -> io::Result<()> {
        let Some(run) = self.run else { return Ok(()) };
        if run.skipped {
            host.skipped(&self.asked(run.branch, false, false), u64::from(run.hours));
        } else if run.started {
            let at = self.position();
            self.publish(host, at, true)?;
        }
        self.run = None;
        self.started = None;
        self.continuing = None;
        Ok(())
    }

    fn settle(&mut self, host: &mut dyn Host, finish: Option<Option<Stop>>, ends_run: bool) -> io::Result<Taken> {
        if finish.is_some() {
            let waiting: Vec<BranchId> = self.branches.iter().filter(|(_, known)| known.admit.is_none() && !known.held.is_empty()).map(|(id, _)| *id).collect();
            for branch in waiting {
                self.decide(branch, host, false, true)?;
            }
        }
        let held = self.branches.values().any(|known| !known.held.is_empty());
        if self.file.is_none() && (self.pending.is_empty() || finish.is_none()) {
            return Ok(match (&finish, self.pending.is_empty() && !held) {
                (Some(_), _) => {
                    self.finished = true;
                    Taken::Finished
                }
                (None, true) => Taken::Settled,
                (None, false) => Taken::Moved,
            });
        }
        if let Some(Some(stop)) = &finish
            && self.known.branches.contains_key(&stop.branch)
            && !self.known.stops.contains(&(self.source.clone(), self.capture))
        {
            self.known.stops.push((self.source.clone(), self.capture));
            self.pending.stops.push(CaptureStop { spool: self.source.clone(), capture: self.capture, branch: stop.branch, last_hour: stop.last_hour, reason: stop.reason.clone() });
        }
        let at = self.position();
        self.finished = finish.is_some();
        let revision = self.publish(host, at, ends_run)?;
        if self.finished {
            if let Some(file) = self.file.as_mut() {
                file.drop_forms();
            }
            engine_allocation::collect_now();
            self.cycle(revision, true)?;
            self.file = None;
            engine_allocation::collect_now();
        }
        Ok(match finish {
            Some(_) => Taken::Finished,
            None => Taken::Settled,
        })
    }

    fn publish(&mut self, host: &mut dyn Host, at: Position, ends_run: bool) -> io::Result<Revision> {
        let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("live_publish"), engine_allocation::labels::Kind::Operator);
        self.keep_session()?;
        let session = self.session()?.id;
        self.pending.cursors.push(Cursor { source: self.source.clone(), capture: self.capture, session, segments: at.segment, finished: self.finished });
        let saves = host.saves();
        let identity = self.session()?.identity.clone();
        if !self.known.facts
            && let Some(pack) = given_facts(host, &identity)
        {
            self.put_facts(pack)?;
        }
        let chunk = records_chunk(&self.pending, &self.pending_runs)?;
        let open = self.file.as_ref().and_then(HourWriter::open_run).is_some();
        let finishing = ends_run && open;
        if finishing {
            self.started = None;
        }
        let file = self.file()?;
        records::append(file.file(), &chunk)?;
        drop(chunk);
        let stopping = self.finalizing || self.cycles.promoted();
        let tight = !stopping && self.file.as_ref().is_some_and(HourWriter::tight_memory);
        if tight {
            self.store.trim_tables();
            self.adapter.shed(&mut self.store);
            if let Some(file) = self.file.as_mut() {
                file.shed_forms(false, &engine_allocation::collect_now);
            }
            engine_allocation::collect_now();
        }
        let resume = self.resume_state(at, saves)?;
        if finishing && self.finished {
            self.store.release();
            engine_allocation::collect_now();
        }
        let file = self.file.as_mut().expect("created");
        let revision = if finishing && self.finished {
            file.finish_run_final(&resume)?
        } else if finishing {
            file.finish_run(&resume)?
        } else {
            file.commit(Some(&self.store), &resume)?
        };
        if saves {
            self.saved = Some(revision);
        }
        let revision = self.cycle(revision, false)?;
        self.pending = Records::default();
        self.pending_runs = Vec::new();
        let committed = Committed { revision, saved: saves, hours: std::mem::take(&mut self.hours), finished: self.finished };
        host.committed(&committed);
        if !stopping {
            if !tight {
                self.store.trim_tables();
                self.adapter.shed(&mut self.store);
                if let Some(file) = self.file.as_mut() {
                    file.shed_forms(false, &engine_allocation::collect);
                }
                engine_allocation::collect();
            } else {
                engine_allocation::collect_now();
            }
        }
        Ok(revision)
    }

    fn set_cycle_floor(&mut self, revision: Revision, facts_floor: u64) {
        let floor = [self.kept, self.saved.filter(|saved| *saved != revision)]
            .into_iter()
            .flatten()
            .map(|held| held.length)
            .fold(facts_floor, u64::max);
        self.cycles.floor(floor);
    }

    fn cycle(&mut self, revision: Revision, end: bool) -> io::Result<Revision> {
        if !end && (self.finalizing || self.cycles.promoted()) {
            return Ok(revision);
        }
        if !end && self.defer_compactions {
            let overdue = self.file.as_mut().is_some_and(|file| {
                let pending = file.file().pending().ok().flatten().is_some();
                let settled_hours = file.file().settled().ok().map_or(0, |s| s.hours);
                pending || file.file().hours().saturating_sub(settled_hours) >= 24 * 60
            });
            if !overdue {
                return Ok(revision);
            }
        }
        self.set_cycle_floor(revision, self.file.as_ref().map_or(0, HourWriter::facts_floor));
        let path = self.path.clone();
        let reader = move |_: &Disk| -> io::Result<Arc<dyn ReadAt + Send + Sync>> { Ok(Arc::new(reading(&path)?)) };
        let Some(file) = self.file.as_mut() else { return Ok(revision) };
        let tight = file.tight_memory();
        let before = self.cycles.newest();
        if end {
            self.cycles.end(file, &reader)?;
        } else {
            self.cycles.at_commit(file, &reader)?;
        }
        let newest = self.cycles.newest().filter(|newest| Some(*newest) != before);
        if tight || newest.is_some() {
            engine_allocation::collect_now();
        }
        let Some(newest) = newest else { return Ok(revision) };
        if self.saved == Some(revision) {
            self.saved = Some(newest);
        }
        Ok(newest)
    }

    fn take_facts(&mut self, host: &mut dyn Host) -> io::Result<()> {
        let identity = self.session()?.identity.clone();
        if let Some(pack) = given_facts(host, &identity) {
            self.put_facts(pack)?;
        }
        self.defined |= self.writers.wanted().is_empty();
        Ok(())
    }

    fn put_facts(&mut self, pack: GivenFacts) -> io::Result<()> {
        let identity = self.session()?.identity.clone();
        let (pack, backing) = match pack {
            GivenFacts::Held(pack) => {
                let pack = Arc::new(pack);
                let backing = match spill_facts_pack(&pack) {
                    Ok(slice) => slice,
                    Err(_) => recording_facts::FactSlice::Bytes(Arc::clone(&pack)),
                };
                (pack, backing)
            }
            GivenFacts::Placed(FactsFile { mut file, offset, length }) => {
                file.seek(SeekFrom::Start(offset))?;
                let mut pack = Vec::new();
                file.by_ref().take(length).read_to_end(&mut pack)?;
                if pack.len() as u64 != length {
                    return Err(invalid("A game facts pack was not copied whole"));
                }
                let backing = recording_facts::FactSlice::File {
                    read: Arc::new(file),
                    offset,
                    length,
                };
                (Arc::new(pack), backing)
            }
        };
        self.pack = Some(backing.clone());
        if !self.defined {
            let _label = label("definitions");
            self.writers.define_from(&Facts::held(Arc::clone(&pack)), &identity);
            self.defined_with = Some((backing, identity.verification.loaded().cloned()));
            self.defined = true;
        }
        self.file()?.file().fact(SESSION_FACTS, SESSION_FACTS_FORMAT, &pack)?;
        self.pack = None;
        self.known.facts = true;
        Ok(())
    }

    pub fn carries_facts(&self) -> bool {
        self.known.facts
    }

    pub fn finish_stopped(&mut self, source: &mut dyn Source, host: &mut dyn Host, reason: &str) -> io::Result<()> {
        if self.finished {
            return Ok(());
        }
        let damage = source.damage()?;
        let last = self.run.filter(|run| run.started && run.hours > 0).map(|run| (run.branch, run.first_hour + run.hours as i32 - 1));
        self.end_run(host)?;
        if self.begun.is_none() {
            self.finished = true;
            return Ok(());
        }
        if let Some((segment, valid_bytes)) = damage {
            self.keep_session()?;
            self.pending.notes.push(RecoveryNote { session: Some(self.session()?.id), segment, valid_bytes, reason: "the capture's records end before its journal does".to_owned() });
        }
        let stop = Stop { branch: last.map_or(0, |(branch, _)| branch), last_hour: last.map(|(_, hour)| hour), reason: reason.to_owned() };
        self.segments = self.segments.saturating_add(1);
        self.read = 0;
        self.settle(host, Some(Some(stop)), false)?;
        source.finish()
    }

    pub fn note(&mut self, note: RecoveryNote) -> io::Result<()> {
        if note.reason.trim().is_empty() {
            return Err(invalid("empty recovery reason"));
        }
        self.pending.notes.push(note);
        Ok(())
    }

    pub fn save(&mut self, host: &mut dyn Host) -> io::Result<Option<Revision>> {
        if self.file.is_none() || self.catching.is_some() {
            return Ok(None);
        }
        let at = self.position();
        self.publish(host, at, false).map(Some)
    }
}

#[cfg(test)]
mod tests;
