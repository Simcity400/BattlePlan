use replay_recording::records::{CaptureStop, Cursor, Records, RecoveryNote};
use replay_data::{BranchId, Hour, codec::Decoder, format::FormatVersion, identity::{Identity, IdentityCodec, SessionStart}, scope::CaptureMode};
use replay_frame::branches::{BranchReason, BranchStart, Gap};
use replay_journal::columnar_journal::{Record, Sections, Source, Witness};
use replay_recording::{capture::{Capture, Stop}, schema::schema, control::ControlRecord};
use replay_capture_spool::spool;
use recorder_derive_framework::framework::{Definitions, Facts, Writers};
use branch_links::{Clocks, Counters, Evidence as Links, Extent, counters, found_link};
use recording_format::{CloseRules, Codec, Evidence, FileSink, Join, ReadAt, RecordingFile, RunId, RunStart, StartReason};
use replay_data::rows::{ClockRow, TableId};
use recording_writer::{Cadence, Forms, HourTimings, HourWriter, KeptForms, NoForms, Settings as HourSettings, records};
use recording_writer::compact::{Compacting, THREADS, compact_path_from};
pub use recording_writer::compact::{Outcome as Compaction, Running, compact_path, spawn, spawn_with};
pub use recording_writer::compact::{Start, copy_file, synced, temporary};
pub use recording_writer::{NOT_CONTINUED, not_continued};
use replay_columnar::{
    envelope,
    leaf::{Reader, Writer as Bytes},
    manifest::{Manifest, Status},
    store::{Store, journal::Journal as Adapter},
    summary::{Shape, Source as Summed},
    unit::Discard,
};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

fn invalid(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

pub const SESSION_FACTS: &str = "session facts";

pub const SESSION_FACTS_FORMAT: u32 = 1;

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

pub use replay_columnar::container::Revision;

fn revision_of(revision: recording_format::Revision) -> Revision {
    Revision { number: revision.number, length: revision.length, root: revision.root }
}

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

const RESUME_FORMAT: u32 = 3;

pub const COMPACTS: bool = true;

pub type Compactor = Arc<dyn Fn(&Path, Start) -> Running + Send + Sync>;

pub const COMPACTING: Compacting = Compacting { codec: CODEC, rules: CloseRules::START, threads: THREADS };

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Position {
    segment: u32,
    read: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunEntry {
    pub run: RunId,
    pub branch: BranchId,
    pub epoch: u8,
    pub first_hour: Hour,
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

pub fn read_records(file: &RecordingFile) -> io::Result<(Records, Vec<RunEntry>)> {
    let mut held = Records::default();
    let mut runs = Vec::new();
    for chunk in records::read(file)? {
        let mut reader = Reader::new(&chunk);
        let length = reader.count()?;
        held.decode_into(reader.raw(length)?)?;
        let count = reader.count()?;
        if count > chunk.len() {
            return Err(invalid("The recording's records count more runs than they hold"));
        }
        for _ in 0..count {
            runs.push(RunEntry {
                run: RunId(reader.varint_u32()?),
                branch: reader.varint()?,
                epoch: reader.u8()?,
                first_hour: reader.varint_u32()? as i32,
            });
        }
        reader.finish()?;
    }
    Ok((held, runs))
}

fn summarised() -> io::Result<Vec<(usize, Vec<u16>)>> {
    let mut out = Vec::new();
    for (table, shape) in replay_recording::summaries::registry()? {
        let Shape::Values(columns) = shape else { continue };
        let fields: Vec<u16> = columns
            .iter()
            .filter_map(|column| match column.source {
                Summed::Cell(at) => u16::try_from(at).ok(),
                Summed::Computed { .. } => None,
            })
            .collect();
        if !fields.is_empty() {
            out.push((table, fields));
        }
    }
    Ok(out)
}

fn reading(path: &Path) -> io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE};
        options.share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE);
    }
    options.open(path)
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
    let changed = if log.whole { held.rows().next().is_some() } else { !log.inserted.is_empty() || !log.written.is_empty() || !log.deleted.is_empty() };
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

fn put_blob(out: &mut Bytes, bytes: &[u8]) -> io::Result<()> {
    out.varint(bytes.len() as u64)?;
    out.raw(bytes)
}

fn blob(reader: &mut Reader<'_>) -> io::Result<Vec<u8>> {
    let length = reader.count()?;
    Ok(reader.raw(length)?.to_vec())
}

enum Saved {
    No,
    This,
    Earlier(Revision),
}

struct ResumeState {
    source: Vec<u8>,
    capture: u32,
    at: Position,
    saved: Saved,
    identity: Vec<u8>,
    campaign: Vec<u8>,
    records: Vec<u8>,
    run: Option<RunEntry>,
    adapter: Vec<u8>,
    writers: Vec<u8>,
}

impl ResumeState {
    fn encode(&self) -> io::Result<Vec<u8>> {
        let mut out = Bytes::new();
        out.varint(u64::from(RESUME_FORMAT))?;
        put_blob(&mut out, &self.source)?;
        out.varint(u64::from(self.capture))?;
        out.varint(u64::from(self.at.segment))?;
        out.varint(self.at.read)?;
        match self.saved {
            Saved::No => out.u8(0)?,
            Saved::This => out.u8(1)?,
            Saved::Earlier(saved) => {
                out.u8(2)?;
                out.varint(saved.number)?;
                out.varint(saved.length)?;
                out.raw(&saved.root)?;
            }
        }
        put_blob(&mut out, &self.identity)?;
        put_blob(&mut out, &self.campaign)?;
        put_blob(&mut out, &self.records)?;
        match &self.run {
            None => out.u8(0)?,
            Some(run) => {
                out.u8(1)?;
                out.varint(u64::from(run.run.0))?;
                out.varint(run.branch)?;
                out.u8(run.epoch)?;
                out.varint(u64::from(run.first_hour as u32))?;
            }
        }
        put_blob(&mut out, &self.adapter)?;
        put_blob(&mut out, &self.writers)?;
        Ok(out.into_bytes())
    }

    fn decode(raw: &[u8]) -> io::Result<ResumeState> {
        let mut reader = Reader::new(raw);
        let format = reader.varint_u32()?;
        if format != RESUME_FORMAT {
            return Err(invalid(format!("The recording's resume entry is of format {format}; this build takes up format {RESUME_FORMAT}")));
        }
        let source = blob(&mut reader)?;
        let capture = reader.varint_u32()?;
        let at = Position { segment: reader.varint_u32()?, read: reader.varint()? };
        let saved = match reader.u8()? {
            0 => Saved::No,
            1 => Saved::This,
            _ => Saved::Earlier(Revision { number: reader.varint()?, length: reader.varint()?, root: reader.raw(16)?.try_into().expect("sixteen bytes") }),
        };
        let identity = blob(&mut reader)?;
        let campaign = blob(&mut reader)?;
        let records = blob(&mut reader)?;
        let run = match reader.u8()? {
            0 => None,
            _ => Some(RunEntry { run: RunId(reader.varint_u32()?), branch: reader.varint()?, epoch: reader.u8()?, first_hour: reader.varint_u32()? as i32 }),
        };
        let adapter = blob(&mut reader)?;
        let writers = blob(&mut reader)?;
        reader.finish()?;
        Ok(ResumeState { source, capture, at, saved, identity, campaign, records, run, adapter, writers })
    }

    fn campaign_named(&self) -> io::Result<Option<Vec<u8>>> {
        if !self.campaign.is_empty() {
            return Ok(Some(self.campaign.clone()));
        }
        if self.identity.is_empty() {
            return Ok(None);
        }
        Ok(Some(envelope::Identity::read_capture(&self.identity)?.campaign))
    }

    fn outside(campaign: &[u8]) -> ResumeState {
        ResumeState {
            source: Vec::new(),
            capture: 0,
            at: Position::default(),
            saved: Saved::No,
            identity: Vec::new(),
            campaign: campaign.to_vec(),
            records: Vec::new(),
            run: None,
            adapter: Vec::new(),
            writers: Vec::new(),
        }
    }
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

fn forms(pack: Option<&Arc<Vec<u8>>>, identity: Option<&Identity>) -> Box<dyn Forms> {
    let withheld = identity.and_then(|identity| recording_facts::unverified(identity, [identity]));
    Box::new(recorder_forms::RecordedForms::new(recording_facts::facts(pack.map(|pack| (SESSION_FACTS_FORMAT, Arc::clone(pack))), identity, withheld.as_deref())))
}

fn hour_settings(mode: CaptureMode) -> io::Result<HourSettings> {
    Ok(HourSettings { codec: CODEC, rules: CloseRules::START, cadence: Cadence::RECORDING, tables: recording_writer::recorded_tables(mode, &summarised()?) })
}

pub fn create(path: &Path, records: &Records, mode: CaptureMode, campaign: &[u8]) -> io::Result<Revision> {
    let file = super::writer::open_for_writing(held().create_new(true), path)?;
    let mut writer = HourWriter::create(FileSink::new(file)?, hour_settings(mode)?, Box::new(NoForms))?;
    records::append(writer.file(), &records_chunk(records, &[])?)?;
    let revision = writer.commit(None, &ResumeState::outside(campaign).encode()?)?;
    writer.into_sink().into_inner().sync_all()?;
    Ok(revision_of(revision))
}

pub fn revise(path: &Path, records: Option<&Records>, facts: Option<&[u8]>, saved: bool) -> io::Result<Revision> {
    let file = super::writer::open_for_writing(&held(), path)?;
    let read: Arc<dyn ReadAt + Send + Sync> = Arc::new(reading(path)?);
    let recording = RecordingFile::open(read)?;
    file.set_len(recording.revision().length)?;
    let taken = revision_of(recording.revision());
    let (held_records, _) = read_records(&recording)?;
    let settings = match held_records.sessions.last() {
        Some(session) => hour_settings(session.capture_mode)?,
        None => HourSettings { codec: CODEC, rules: CloseRules::START, cadence: Cadence::RECORDING, tables: Vec::new() },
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
    writer.into_sink().into_inner().sync_all()?;
    Ok(revision_of(revision))
}

pub fn saved_revision(file: &RecordingFile) -> io::Result<Option<Revision>> {
    let Some(caller) = recording_writer::caller_state(file)? else { return Ok(None) };
    Ok(match ResumeState::decode(&caller)?.saved {
        Saved::No => None,
        Saved::This => Some(revision_of(file.revision())),
        Saved::Earlier(revision) => Some(revision),
    })
}

pub fn holds_no_revision(path: &Path) -> bool {
    reading(path).is_ok_and(|file| matches!(RecordingFile::open(Arc::new(file)), Err(recording_format::Refused::NoRevision)))
}

fn open_reading(path: &Path) -> io::Result<RecordingFile> {
    let read: Arc<dyn ReadAt + Send + Sync> = Arc::new(reading(path)?);
    Ok(RecordingFile::open(read)?)
}

pub fn attach_facts(path: &Path, session_facts: &[u8]) -> io::Result<bool> {
    let recording = open_reading(path)?;
    if recording.fact(SESSION_FACTS)?.is_some() {
        return Ok(true);
    }
    let (held, _) = read_records(&recording)?;
    let Some(session) = held.sessions.last() else { return Ok(false) };
    let Some(pack) = super::session_facts_for(session_facts, &session.identity) else { return Ok(false) };
    let saved = saved_revision(&recording)? == Some(revision_of(recording.revision()));
    drop(recording);
    revise(path, None, Some(pack), saved)?;
    Ok(true)
}

struct Prefix {
    file: File,
    length: u64,
}

impl ReadAt for Prefix {
    fn len(&self) -> io::Result<u64> {
        Ok(self.length)
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> io::Result<()> {
        if offset.checked_add(buffer.len() as u64).is_none_or(|end| end > self.length) {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "a read past the revision asked"));
        }
        <File as ReadAt>::read_at(&self.file, offset, buffer)
    }
}

pub fn holds_revision(path: &Path, revision: Revision) -> io::Result<bool> {
    let file = reading(path)?;
    if file.metadata()?.len() < revision.length {
        return Ok(false);
    }
    let read: Arc<dyn ReadAt + Send + Sync> = Arc::new(Prefix { file, length: revision.length });
    Ok(RecordingFile::open(read).is_ok_and(|held| revision_of(held.revision()) == revision))
}

pub fn cut_back(path: &Path, revision: Revision) -> io::Result<()> {
    if !holds_revision(path, revision)? {
        return Err(invalid(format!("{} does not hold revision {}", path.display(), revision.number)));
    }
    let file = super::writer::open_for_writing(&held(), path)?;
    file.set_len(revision.length)?;
    file.sync_all()
}

fn format_revision(revision: Revision) -> recording_format::Revision {
    recording_format::Revision { number: revision.number, length: revision.length, root: revision.root }
}

fn compact_with(compactor: Option<&Compactor>, path: &Path, start: Start, stop: &dyn Fn() -> bool) -> Running {
    match compactor {
        Some(compactor) => compactor(path, start),
        None => Running::finished(compact_path_from(path, start, &COMPACTING, stop, copy_file, synced)),
    }
}

pub fn compact_ended(path: &Path, compactor: Option<&Compactor>, stop: &dyn Fn() -> bool) -> Option<Running> {
    if !COMPACTS {
        return None;
    }
    Some(match newest(path) {
        Ok(newest) => compact_with(compactor, path, Start::Earliest(newest.saved.filter(|saved| *saved != newest.revision).map(format_revision)), stop),
        Err(error) => Running::finished(Compaction::Failed(error.to_string())),
    })
}

pub struct Newest {
    pub revision: Revision,
    pub saved: Option<Revision>,
    pub campaign: Option<Vec<u8>>,
}

pub fn newest(path: &Path) -> io::Result<Newest> {
    let recording = open_reading(path)?;
    let campaign = match recording_writer::caller_state(&recording)? {
        Some(caller) => ResumeState::decode(&caller)?.campaign_named()?,
        None => None,
    };
    Ok(Newest { revision: revision_of(recording.revision()), saved: saved_revision(&recording)?, campaign })
}

pub fn save_recording(path: &Path, campaign: &[u8]) -> io::Result<bool> {
    let recording = open_reading(path)?;
    if let Some(caller) = recording_writer::caller_state(&recording)?
        && let Some(held) = ResumeState::decode(&caller)?.campaign_named()?
        && !held.eq_ignore_ascii_case(campaign)
    {
        return Err(invalid("existing replay belongs to a different campaign"));
    }
    if saved_revision(&recording)? == Some(revision_of(recording.revision())) {
        return Ok(false);
    }
    drop(recording);
    revise(path, None, None, true)?;
    Ok(true)
}

fn clock_column(name: &str) -> Option<usize> {
    (0..TableId::Clock.schema().len()).find(|&column| TableId::Clock.field_name(column) == Some(name))
}

fn clock_row(value: impl Fn(&str) -> Option<i64>) -> ClockRow {
    let signed = |name: &str| value(name).map(|held| held as i32);
    ClockRow {
        debug_current_ref_id: value("debug_current_ref_id").map(|held| held as u32),
        unit: signed("unit"),
        order_index: signed("order_index"),
        front_index: signed("front_index"),
        theatre_index: signed("theatre_index"),
        theater_group_index: signed("theater_group_index"),
        military_deployment_line_index: signed("military_deployment_line_index"),
        military_deployment_conveyor_index: signed("military_deployment_conveyor_index"),
        equipment_variant_index: signed("equipment_variant_index"),
        country_leader_index: signed("country_leader_index"),
        navy_id: signed("navy_id"),
        land_combat_id: signed("land_combat_id"),
        multiplayer_random_count: signed("multiplayer_random_count"),
        ..ClockRow::default()
    }
}

fn store_counters(store: &Store) -> Option<Counters> {
    let view = store.view(TableId::Clock.index());
    let slot = view.rows().next()?;
    Some(counters(&clock_row(|name| view.number(clock_column(name)?, slot))))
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
        let clock = recording_format::TableId::from(TableId::Clock);
        let at = dir.tables.iter().position(|held| held.spec.table == clock)?;
        let spec = &dir.tables[at].spec;
        let alive = recording_format::scan::column_at(self.file, &dir, at, spec.column(recording_format::Field::Alive)?, hour).ok()??;
        let ordinal = alive.iter().position(|cell| matches!(cell, recording_format::OwnedCell::Number(_)))?;
        let value = |name: &str| -> Option<i64> {
            let column = spec.column(recording_format::Field::Value(u16::try_from(clock_column(name)?).ok()?))?;
            match recording_format::scan::column_at(self.file, &dir, at, column, hour).ok()??.get(ordinal) {
                Some(&recording_format::OwnedCell::Number(held)) if held != recording_format::cell::OPTIONAL_NONE => Some(held),
                _ => None,
            }
        };
        Some(counters(&clock_row(value)))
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

pub struct LiveWriter {
    path: PathBuf,
    source: String,
    capture: u32,
    known: Known,
    file: Option<HourWriter<FileSink>>,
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
    pack: Option<Arc<Vec<u8>>>,
    kept: Option<Revision>,
    compactor: Option<Compactor>,
    compacting: Option<(Running, bool)>,
    compaction: Option<Compaction>,
}

impl LiveWriter {
    pub fn open_with(path: &Path, source: &str, capture: u32, writers: Writers) -> io::Result<Self> {
        let kinds = schema()?;
        let columns = kinds.iter().map(Vec::len).collect();
        let derived = writers.tables();
        let mut store = {
            let _label = label("store");
            Store::new(kinds, replay_recording::schema::keeps_last().to_vec())
        };
        store.declare_logs(&replay_data::rows::logs())?;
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
            pack: None,
            kept: None,
            compactor: None,
            compacting: None,
            compaction: None,
        };
        match fs::metadata(path) {
            Ok(_) => writer.take_up()?,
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

    pub fn keeps(&mut self, revision: Option<Revision>) {
        self.kept = revision;
    }

    pub fn compacts_with(&mut self, compactor: Option<Compactor>) {
        self.compactor = compactor;
    }

    pub fn compaction(&mut self) -> Option<&Compaction> {
        if let Some((running, saved_last)) = &mut self.compacting
            && let Some(outcome) = running.poll().cloned()
        {
            if let Compaction::Compacted { revision, .. } = outcome
                && *saved_last
            {
                self.saved = Some(revision_of(revision));
            }
            self.compacting = None;
            self.compaction = Some(outcome);
        }
        self.compaction.as_ref()
    }

    pub fn take_compaction(&mut self) -> Option<Running> {
        self.compacting.take().map(|(running, _)| running)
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

    fn settings(&self) -> io::Result<HourSettings> {
        hour_settings(self.capture_mode().ok_or_else(|| invalid("A recording's tables are declared once its session is known"))?)
    }

    fn position(&self) -> Position {
        Position { segment: self.segments, read: self.read }
    }

    fn take_up(&mut self) -> io::Result<()> {
        let _ = fs::remove_file(temporary(&self.path));
        let file = super::writer::open_for_writing(&held(), &self.path)?;
        let read: Arc<dyn ReadAt + Send + Sync> = Arc::new(reading(&self.path)?);
        let recording = match RecordingFile::open(read) {
            Ok(recording) => recording,
            Err(recording_format::Refused::NoRevision) => {
                drop(file);
                fs::remove_file(&self.path)?;
                return Ok(());
            }
            Err(refused) => return Err(refused.into()),
        };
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
            facts: recording.fact(SESSION_FACTS)?.is_some(),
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
        if let Some((_, pack)) = recording.fact(SESSION_FACTS)? {
            let pack = Arc::new(pack);
            self.pack = Some(Arc::clone(&pack));
            if !self.writers.wanted().is_empty() {
                let _label = label("definitions");
                match self.known.sessions.last() {
                    Some(session) => self.writers.define_from(&Facts::held(pack), &session.identity),
                    None => self.writers.define(Definitions::absent("the recording's game facts name no session")),
                }
            }
            self.defined = true;
        }
        if self.finished {
            return Ok(());
        }
        let under_way = cursor.as_ref().is_some_and(|cursor| !cursor.finished);
        let settings = match self.known.sessions.last() {
            Some(session) => hour_settings(session.capture_mode)?,
            None => HourSettings { codec: CODEC, rules: CloseRules::START, cadence: Cadence::RECORDING, tables: Vec::new() },
        };
        let taken = revision_of(recording.revision());
        let (mut writer, caller) = HourWriter::resume(FileSink::new(file)?, &recording, settings, forms(self.pack.as_ref(), self.known.sessions.last().map(|session| &session.identity)))?;
        let ResumeState { source, capture, at, saved, identity, campaign: _, records: records_state, run, adapter, writers } = ResumeState::decode(&caller)?;
        let mut refused = None;
        let saved = match saved {
            Saved::No => None,
            Saved::This => Some(taken),
            Saved::Earlier(revision) => Some(revision),
        };
        self.saved = saved;
        if source != self.source.as_bytes() || capture != self.capture {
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
            match writer.rebuild(&recording, &mut self.store, &mut pins) {
                Ok(()) => {
                    self.writers.prime(&self.store, entry.branch, through);
                    self.run = Some(Run { branch: entry.branch, epoch: entry.epoch, first_hour: entry.first_hour, hours, skipped: false, started: true });
                    self.started = Some(entry);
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
                self.settle(host, None)
            }
            Record::Finish { stop } => {
                self.end_run(host)?;
                self.segments = self.segments.saturating_add(1);
                self.read = 0;
                self.settle(host, Some(stop))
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
        self.begun = Some((identity, session));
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
        let timings = self.apply(manifest, sections, run.branch, hour)?;
        if run.hours == 0 {
            self.begin_file_run(run)?;
        }
        let ending = Instant::now();
        let file = self.file.as_mut().ok_or_else(|| invalid("A run under way writes its file"))?;
        file.timed(timings);
        file.hour(&self.store, hour)?;
        if run.hours == 0 {
            self.adapter.shed(&mut self.store);
        }
        self.spent.ending += ending.elapsed();
        if let Some(witness) = witness {
            let session = self.session()?.id;
            self.pending.controls.push(ControlRecord::ClockWitness { session, qpc: witness.qpc, hour, load_signal: witness.load_signal });
        }
        self.hours += 1;
        host.hour(&Applied { store: &self.store, branch: run.branch, hour });
        if self.file.as_ref().is_some_and(HourWriter::due) {
            let at = Position { segment: self.segments, read: self.read + 1 };
            self.publish(host, at, false)?;
        }
        Ok(Taken::Moved)
    }

    fn apply(&mut self, manifest: &[u8], mut sections: Sections<'_>, branch: BranchId, hour: Hour) -> io::Result<HourTimings> {
        let manifest = Manifest::read(manifest, &self.columns)?;
        if manifest.branch != branch || manifest.hour != hour {
            return Err(invalid("A run's hours are continuous from its first, on its branch"));
        }
        let first = self.run.is_some_and(|run| run.hours == 0);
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
        self.file()?;
        let start = self.known.branches.get(&run.branch).cloned().ok_or_else(|| invalid("A run's branch has no start among its capture's records"))?;
        let reason = match self.last_branch {
            None => StartReason::Start,
            Some(previous) if previous == run.branch => StartReason::Continuation,
            Some(_) if start.loaded_hour.is_some() => StartReason::Load,
            Some(_) => StartReason::Branch,
        };
        let entry = self.started.clone().ok_or_else(|| invalid("A run needs its start"))?;
        let committed = open_reading(&self.path).ok();
        let join = match &committed {
            Some(file) => self.infer_join(file, &run, &start)?,
            None => None,
        };
        let file = self.file.as_mut().ok_or_else(|| invalid("A run under way writes its file"))?;
        file.begin_run(entry.run, run.branch, RunStart { first: run.first_hour, reason, join, candidates: Vec::new(), branch: Some(run.branch), loaded: start.loaded_hour.filter(|_| start.reason == BranchReason::LoadSignal) }, committed.as_ref())?;
        self.runs += 1;
        self.last_branch = Some(run.branch);
        self.pending_runs.push(entry.clone());
        self.run_entries.push(entry);
        Ok(())
    }

    fn infer_join(&self, file: &RecordingFile, run: &Run, start: &BranchStart) -> io::Result<Option<Join>> {
        let throughs: BTreeMap<RunId, Hour> = file.runs().iter().map(|held| (held.run, held.through)).collect();
        let runs: Vec<(RunEntry, Hour)> = self.run_entries.iter().filter_map(|entry| throughs.get(&entry.run).map(|&through| (entry.clone(), through))).collect();
        if let Some((previous, through)) = runs.iter().rev().find(|(entry, _)| entry.branch == run.branch) {
            return Ok(Some(Join { parent: previous.run, hour: *through + 1, evidence: Evidence::Process, carried: true }));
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
            Links::Unrecorded | Links::Unconfirmed | Links::Chosen => return Ok(None),
        };
        let Some(parent) = link.parent else { return Ok(None) };
        let Some(extent) = earlier.iter().find(|extent| extent.start.id == parent) else { return Ok(None) };
        let hour = match link.evidence {
            Links::Process => extent.last + 1,
            _ => start.loaded_hour.filter(|hour| *hour < run.first_hour).map_or(run.first_hour, |hour| hour + 1),
        };
        let held = runs.iter().rev().find(|(entry, through)| entry.branch == parent && entry.first_hour < hour && hour - 1 <= *through);
        Ok(held.map(|(entry, _)| Join { parent: entry.run, hour, evidence, carried: true }))
    }

    fn begin_store_run(&mut self, first_hour: Hour) {
        let _label = label("store");
        self.store.begin_run(first_hour);
    }

    fn file(&mut self) -> io::Result<&mut HourWriter<FileSink>> {
        if self.file.is_none() {
            let forms = forms(self.pack.as_ref(), self.session().ok().map(|session| &session.identity));
            let file = super::writer::open_for_writing(held().create_new(true), &self.path)?;
            let writer = HourWriter::create(FileSink::new(file)?, self.settings()?, forms)?;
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
        Ok(())
    }

    fn settle(&mut self, host: &mut dyn Host, finish: Option<Option<Stop>>) -> io::Result<Taken> {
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
        let revision = self.publish(host, at, false)?;
        if self.finished {
            self.file = None;
            self.compact(host, revision);
        }
        Ok(match finish {
            Some(_) => Taken::Finished,
            None => Taken::Settled,
        })
    }

    fn publish(&mut self, host: &mut dyn Host, at: Position, ends_run: bool) -> io::Result<Revision> {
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
        let resume = self.resume_state(at, saves)?;
        let file = self.file.as_mut().expect("created");
        let revision = if finishing { file.finish_run(&resume)? } else { file.commit(Some(&self.store), &resume)? };
        let revision = revision_of(revision);
        if saves {
            self.saved = Some(revision);
        }
        self.pending = Records::default();
        self.pending_runs = Vec::new();
        let committed = Committed { revision, saved: saves, hours: std::mem::take(&mut self.hours), finished: self.finished };
        host.committed(&committed);
        Ok(revision)
    }

    fn compact(&mut self, host: &mut dyn Host, last: Revision) {
        if !COMPACTS {
            return;
        }
        let saved = self.saved.filter(|saved| *saved != last);
        let kept = [self.kept, saved].into_iter().flatten().max_by_key(|revision| revision.length);
        let kept = kept.map(format_revision);
        let running = if host.stopping() {
            Running::finished(Compaction::Stopped)
        } else {
            compact_with(self.compactor.as_ref(), &self.path, Start::After(kept), &|| host.stopping())
        };
        self.compacting = Some((running, self.saved == Some(last)));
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
        let pack = match pack {
            GivenFacts::Held(pack) => pack,
            GivenFacts::Placed(FactsFile { mut file, offset, length }) => {
                file.seek(SeekFrom::Start(offset))?;
                let mut pack = Vec::new();
                file.take(length).read_to_end(&mut pack)?;
                if pack.len() as u64 != length {
                    return Err(invalid("A game facts pack was not copied whole"));
                }
                pack
            }
        };
        let pack = Arc::new(pack);
        self.pack = Some(Arc::clone(&pack));
        if !self.defined {
            let _label = label("definitions");
            self.writers.define_from(&Facts::held(Arc::clone(&pack)), &identity);
            self.defined = true;
        }
        self.file()?.file().fact(SESSION_FACTS, SESSION_FACTS_FORMAT, &pack)?;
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
        self.settle(host, Some(Some(stop)))?;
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
