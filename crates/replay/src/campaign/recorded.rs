use super::{CampaignHistory, SeekResult, build_history, file, validate_records};
use recording::{At, Choices, Generation, Limits, Line, Reader, Refusal, RunId};
pub use recording::Threads;
use recording_format::ReadAt;
use recording_format::Revision;
use widget_data::format::grouped;
use replay_data::{
    BranchId, Hour,
    codec::invalid_static,
    format::FormatVersion,
    identity::{Identity, SessionStart, Verification},
    rows::{LOGS, TableId},
    scope::CaptureMode,
};
use replay_frame::{
    branches::{BranchStart, Gap},
    frame::{DecodedFrame, Metrics, SharedView, TableView, not_selected},
};
use replay_recording::{
    control::ControlRecord,
    records::{CaptureStop, Cursor, RecoveryNote},
};
use std::{
    collections::BTreeMap,
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub use recording::{Changed, Field, release_scratch};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Saved,
    Newest,
    IntactNewest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Span {
    pub branch: BranchId,
    pub run: RunId,
    pub epoch: u8,
    pub first_hour: Hour,
    pub last_hour: Hour,
}

impl Span {
    pub fn hours(&self) -> u64 {
        u64::try_from(i64::from(self.last_hour) - i64::from(self.first_hour) + 1).unwrap_or(0)
    }

    pub fn holds(&self, branch: BranchId, hour: Hour) -> bool {
        self.branch == branch && self.first_hour <= hour && hour <= self.last_hour
    }
}

#[derive(Debug)]
struct NotSaved;

impl std::fmt::Display for NotSaved {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("The recording holds no saved revision yet")
    }
}

impl std::error::Error for NotSaved {}

pub fn is_not_saved(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|inner| inner.is::<NotSaved>())
}

pub const UPDATING_RECORDING: &str = "Updating Recording";
#[cfg(feature = "recording")]
const DAMAGED_SAVE: &str = "The recording has a damaged revision. Its saved analytics were left in place.";

#[derive(Debug)]
struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("recording update cancelled")
    }
}

impl std::error::Error for Cancelled {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateProgress {
    pub forms_done: usize,
    pub forms_total: usize,
    pub hours_done: usize,
    pub hours_total: usize,
    pub elapsed: Duration,
    pub stale_names: Vec<String>,
}

fn format_eta(remaining: Duration) -> String {
    let secs = remaining.as_secs().max(1);
    if secs >= 60 {
        format!("about {} min left", secs.div_ceil(60))
    } else {
        format!("about {secs} s left")
    }
}

impl UpdateProgress {
    pub fn estimate_remaining(&self) -> Option<Duration> {
        if self.hours_done == 0 || self.hours_done >= self.hours_total {
            return None;
        }
        let elapsed_ms = self.elapsed.as_millis();
        if elapsed_ms < 250 {
            return None;
        }
        let remaining_hours = (self.hours_total - self.hours_done) as u128;
        let est_ms = elapsed_ms.saturating_mul(remaining_hours) / (self.hours_done as u128);
        u64::try_from(est_ms).ok().map(Duration::from_millis)
    }

    pub fn fraction(&self) -> Option<f32> {
        if self.hours_total > 0 {
            Some((self.hours_done.min(self.hours_total) as f32) / (self.hours_total as f32))
        } else if self.forms_total > 0 {
            Some((self.forms_done.min(self.forms_total) as f32) / (self.forms_total as f32))
        } else {
            None
        }
    }

    pub fn quantity(&self) -> String {
        let base = if self.hours_total > 0 {
            format!("{} Of {} Hours", grouped(self.hours_done.min(self.hours_total) as u128), grouped(self.hours_total as u128))
        } else {
            format!("{} Of {} Forms", grouped(self.forms_done.min(self.forms_total) as u128), grouped(self.forms_total as u128))
        };
        match self.estimate_remaining() {
            Some(rem) => format!("{base} · {}", format_eta(rem)),
            None => base,
        }
    }

    pub fn hover_stale_names(&self) -> Option<String> {
        if self.stale_names.is_empty() {
            return None;
        }
        if self.stale_names.len() <= 12 {
            Some(self.stale_names.join("\n"))
        } else {
            Some(format!("{}\n+ {} More", self.stale_names[..10].join("\n"), self.stale_names.len() - 10))
        }
    }
}

pub type CanWriteIn = Arc<dyn Fn(&Path) -> bool + Send + Sync>;

#[derive(Clone, Default)]
pub struct OpenControl {
    pub cancel: Option<Arc<AtomicBool>>,
    pub progress: Option<Arc<dyn Fn(UpdateProgress) + Send + Sync>>,
    pub can_write_in: Option<CanWriteIn>,
    pub replaced_in_place: Option<Arc<AtomicBool>>,
}

pub fn is_cancelled(error: &io::Error) -> bool {
    #[cfg(feature = "recording")]
    if recorder_forms::rebuild::is_cancelled(error) {
        return true;
    }
    error.get_ref().is_some_and(|inner| inner.is::<Cancelled>())
}

fn check_cancelled(cancel: Option<&AtomicBool>) -> io::Result<()> {
    if cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) {
        return Err(io::Error::new(io::ErrorKind::Interrupted, Cancelled));
    }
    Ok(())
}

pub fn is_development_build(error: &io::Error) -> bool {
    error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<recording_format::Refused>())
        .is_some_and(|refused| matches!(refused, recording_format::Refused::DevelopmentBuild))
}

struct TempReadFile {
    file: Option<file::PooledFile>,
    path: PathBuf,
}

impl TempReadFile {
    fn open(path: PathBuf) -> io::Result<Self> {
        let file = file::PooledFile::from_file(File::open(&path)?)?;
        Ok(Self { file: Some(file), path })
    }
}

impl ReadAt for TempReadFile {
    fn len(&self) -> io::Result<u64> {
        self.file.as_ref().ok_or_else(|| io::Error::other("closed"))?.len()
    }

    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        self.file.as_ref().ok_or_else(|| io::Error::other("closed"))?.read_at(at, out)
    }
}

impl Drop for TempReadFile {
    fn drop(&mut self) {
        self.file.take();
        let _ = std::fs::remove_file(&self.path);
    }
}

struct Upto {
    file: Arc<dyn ReadAt + Send + Sync>,
    length: u64,
}

impl ReadAt for Upto {
    fn len(&self) -> io::Result<u64> {
        Ok(self.length)
    }

    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        if at.checked_add(out.len() as u64).is_none_or(|end| end > self.length) {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "a read past the revision opened"));
        }
        self.file.read_at(at, out)
    }
}

fn refusal(refused: Refusal) -> io::Error {
    match refused {
        Refusal::Refused { name, detail } => io::Error::new(io::ErrorKind::InvalidData, format!("{name}: {detail}")),
        Refusal::Gap(gap) => io::Error::other(format!("hours {} to {} are a gap: {}", gap.first, gap.last, gap.reason)),
        Refusal::Outside { first, last } => io::Error::other(format!("the hour lies outside hours {first} to {last}")),
        Refusal::Beyond { through } => io::Error::other(format!("the hour lies past hour {through}, the last written")),
        Refusal::Cancelled | Refusal::Late => io::Error::other("a recording read was withheld before it finished"),
        Refusal::Superseded => io::Error::new(io::ErrorKind::Interrupted, "the recorder rewrote the revision this read was asked of; it is asked again of the newest"),
    }
}

pub struct Recorded {
    reader: Reader,
    path: Option<PathBuf>,
    lines: BTreeMap<u32, Line>,
    generation: Generation,
    pub format: FormatVersion,
    pub campaign_id: Vec<u8>,
    pub identity: Identity,
    pub capture_mode: CaptureMode,
    pub sessions: Vec<SessionStart>,
    pub branches: Vec<BranchStart>,
    pub gaps: Vec<Gap>,
    pub controls: Arc<[ControlRecord]>,
    pub recovery_notes: Vec<RecoveryNote>,
    pub cursors: Vec<Cursor>,
    pub stops: Vec<CaptureStop>,
    pub warnings: Vec<String>,
    pub damaged_parts: usize,
    pub index: Vec<Span>,
    pub views: Views,
    revision: Revision,
    saved: Option<Revision>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Views {
    #[default]
    Current,
    Updating,
    Stale { stale_groups: usize, total_groups: usize },
    ThisSession,
    StillRecording,
    NotUpdated(String),
}

pub enum Refreshed {
    Updated { recorded: Box<Recorded>, replaced_in_place: bool },
    Kept(Views),
}

impl Recorded {
    pub fn open_path(path: &Path) -> io::Result<Self> {
        Self::open_as(path, Which::Saved)
    }

    pub fn open_path_with(path: &Path, control: &OpenControl) -> io::Result<Self> {
        Self::open_with_control(path, Which::Saved, Threads::Global, control).map(|(recorded, _)| recorded)
    }

    pub fn open_path_reporting(path: &Path, control: &OpenControl) -> io::Result<(Self, bool)> {
        Self::open_with_control(path, Which::Saved, Threads::bounded(), control)
    }

    pub fn open_path_immediate(path: &Path, threads: Threads) -> io::Result<Self> {
        Self::open_saved_from(path, None, threads)
    }

    pub fn is_refresh_active(path: &Path) -> bool {
        refresh_lock::is_active(path)
    }

    #[cfg(feature = "recording")]
    pub fn refresh_in_background(
        path: &Path,
        threads: Threads,
        control: &OpenControl,
        on_waiting: impl Fn(),
    ) -> io::Result<Refreshed> {
        Self::refresh_from_reader(path, threads, control, on_waiting, None)
    }

    #[cfg(feature = "recording")]
    pub fn refresh_from_reader(
        path: &Path,
        threads: Threads,
        control: &OpenControl,
        on_waiting: impl Fn(),
        opened: Option<&Self>,
    ) -> io::Result<Refreshed> {
        check_cancelled(control.cancel.as_deref())?;
        let _guard = refresh_lock::acquire(path, control.cancel.as_deref(), on_waiting)?;
        match refresh_locked(path, control, opened)? {
            RefreshOutcome::Unchanged => {
                let recorded = Self::open_saved_from(path, None, threads)?;
                Ok(Refreshed::Updated { recorded: Box::new(recorded), replaced_in_place: false })
            }
            RefreshOutcome::ReplacedInPlace => {
                let recorded = Self::open_saved_from(path, None, threads)?;
                Ok(Refreshed::Updated { recorded: Box::new(recorded), replaced_in_place: true })
            }
            RefreshOutcome::TempFallback(temp) => {
                let recorded = Self::open_saved_from(path, Some(temp), threads)?;
                Ok(Refreshed::Updated { recorded: Box::new(recorded), replaced_in_place: false })
            }
            RefreshOutcome::Kept(views) => Ok(Refreshed::Kept(views)),
        }
    }

    #[cfg(not(feature = "recording"))]
    pub fn refresh_in_background(
        path: &Path,
        threads: Threads,
        control: &OpenControl,
        _on_waiting: impl Fn(),
    ) -> io::Result<Refreshed> {
        check_cancelled(control.cancel.as_deref())?;
        let recorded = Self::open_saved_from(path, None, threads)?;
        Ok(Refreshed::Updated { recorded: Box::new(recorded), replaced_in_place: false })
    }

    fn classify_views(path: &Path, recorded: &Self, newest: Revision, damaged_roots: usize) -> Views {
        #[cfg(feature = "recording")]
        {
            let Some(file) = recorded.reader.file() else {
                return Views::Current;
            };
            if file.runs().is_empty() || !file.root().forms.iter().any(|decl| decl.derived) {
                return Views::Current;
            }
            let stale = recorder_forms::cache::stale_forms(file);
            if stale.is_empty() {
                return Views::Current;
            }
            if damaged_roots > 0 {
                return Views::NotUpdated(DAMAGED_SAVE.to_owned());
            }
            if !file.root().open.is_empty() || recorded.revision != newest {
                return Views::StillRecording;
            }
            if refresh_lock::is_active(path) {
                return Views::Updating;
            }
            Views::Stale { stale_groups: stale.groups.len(), total_groups: stale.total_groups }
        }
        #[cfg(not(feature = "recording"))]
        {
            let _ = (path, recorded, newest, damaged_roots);
            Views::Current
        }
    }

    fn open_saved_from(path: &Path, fallback: Option<PathBuf>, threads: Threads) -> io::Result<Self> {
        let views = fallback.is_some().then_some(Views::ThisSession);
        Self::open_revision(path, fallback, Which::Saved, threads, views)
    }

    pub fn open_path_cli(path: &Path) -> io::Result<Self> {
        let (tx, rx) = std::sync::mpsc::channel::<UpdateProgress>();
        let printer = std::thread::Builder::new()
            .name("recording-update-progress".into())
            .spawn(move || {
                use std::io::{IsTerminal, Write};
                let tty = io::stderr().is_terminal();
                let mut shown = false;
                let mut last_bucket = None;
                while let Ok(mut update) = rx.recv() {
                    while let Ok(newer) = rx.try_recv() {
                        update = newer;
                    }
                    if tty {
                        let _ = write!(io::stderr(), "\r\x1b[2K{UPDATING_RECORDING} · {}", update.quantity());
                        let _ = io::stderr().flush();
                        shown = true;
                    } else {
                        let bucket = if update.hours_total > 0 {
                            (update.hours_done * 10) / update.hours_total
                        } else {
                            update.forms_done
                        };
                        if !shown || last_bucket != Some(bucket) {
                            let _ = writeln!(io::stderr(), "{UPDATING_RECORDING} · {}", update.quantity());
                            last_bucket = Some(bucket);
                            shown = true;
                        }
                    }
                }
                if tty && shown {
                    let _ = write!(io::stderr(), "\r\x1b[2K");
                    let _ = io::stderr().flush();
                }
            })
            .ok();
        let control = OpenControl {
            cancel: None,
            progress: Some(Arc::new(move |update| {
                let _ = tx.send(update);
            })),
            ..OpenControl::default()
        };
        let result = Self::open_path_with(path, &control);
        drop(control);
        if let Some(handle) = printer {
            let _ = handle.join();
        }
        if let Ok(recorded) = &result {
            use std::io::Write;
            for warning in &recorded.warnings {
                let _ = writeln!(io::stderr(), "{warning}");
            }
        }
        result
    }

    pub fn open_newest(path: &Path) -> io::Result<Self> {
        Self::open_as(path, Which::Newest)
    }

    pub fn open_newest_with(path: &Path, threads: Threads) -> io::Result<Self> {
        Self::open_with(path, Which::Newest, threads)
    }

    pub fn open_as(path: &Path, which: Which) -> io::Result<Self> {
        Self::open_with(path, which, Threads::Global)
    }

    fn open_with(path: &Path, which: Which, threads: Threads) -> io::Result<Self> {
        Self::open_with_control(path, which, threads, &OpenControl::default()).map(|(recorded, _)| recorded)
    }

    fn open_with_control(path: &Path, which: Which, threads: Threads, control: &OpenControl) -> io::Result<(Self, bool)> {
        check_cancelled(control.cancel.as_deref())?;
        #[cfg(feature = "recording")]
        let (fallback, replaced_in_place, views) = if which == Which::Saved {
            match refresh_for_open(path, control)? {
                RefreshOutcome::Unchanged => (None, false, Views::Current),
                RefreshOutcome::ReplacedInPlace => (None, true, Views::Current),
                RefreshOutcome::TempFallback(temp) => (Some(temp), false, Views::ThisSession),
                RefreshOutcome::Kept(views) => (None, false, views),
            }
        } else {
            (None, false, Views::Current)
        };
        #[cfg(not(feature = "recording"))]
        let (fallback, replaced_in_place, views): (Option<PathBuf>, bool, Views) = (None, false, Views::Current);

        let recorded = Self::open_revision(path, fallback, which, threads, Some(views))?;
        Ok((recorded, replaced_in_place))
    }

    fn open_revision(path: &Path, fallback: Option<PathBuf>, which: Which, threads: Threads, views: Option<Views>) -> io::Result<Self> {
        let file: Arc<dyn ReadAt + Send + Sync> = match fallback {
            Some(temp) => Arc::new(TempReadFile::open(temp)?),
            None => Arc::new(file::PooledFile::open(path)?),
        };
        let recording = recording_format::RecordingFile::open(Arc::clone(&file))?;
        if which == Which::IntactNewest {
            file::require_intact(&recording)?;
        }
        let newest = file::newest_in(&recording)?;
        drop(recording);
        let revision = match which {
            Which::Newest | Which::IntactNewest => newest.revision,
            Which::Saved => newest.saved.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, NotSaved))?,
        };
        let held: Arc<dyn ReadAt + Send + Sync> = Arc::new(Upto { file, length: revision.length });
        let mut recorded = Self::read(held, newest.campaign.unwrap_or_default(), threads, newest.damaged_roots)?;
        if recorded.revision != revision {
            return Err(invalid_static("the recording changed while it was opened"));
        }
        recorded.path = Some(path.to_path_buf());
        recorded.views = views.unwrap_or_else(|| Self::classify_views(path, &recorded, newest.revision, newest.damaged_roots));
        Ok(recorded)
    }

    pub fn from_bytes(bytes: Vec<u8>, campaign_id: Vec<u8>) -> io::Result<Self> {
        Self::read(Arc::new(bytes), campaign_id, Threads::Global, 0)
    }

    fn read(held: Arc<dyn ReadAt + Send + Sync>, campaign_id: Vec<u8>, threads: Threads, damaged_roots: usize) -> io::Result<Self> {
        let reader = Reader::open_with(held, Limits::ASSIGNED, threads).map_err(|refused| io::Error::new(io::ErrorKind::InvalidData, refused))?;
        let file = reader.file().ok_or_else(|| invalid_static("the reader opened no recording file"))?;
        let revision = file.revision();
        let saved = file::saved_revision(file)?;
        let (records, runs) = file::read_records(file)?;
        let replay_recording::records::Records { sessions, branches, mut gaps, mut controls, notes, cursors, stops } = records;
        let first = sessions.first().ok_or_else(|| invalid_static("the recording names no session"))?;
        let identity = first.identity.with_sessions_unproven(sessions.iter().map(|session| &session.identity));
        let capture_mode = first.capture_mode;
        if sessions.iter().any(|session| session.capture_mode != capture_mode) {
            return Err(invalid_static("the recording's sessions name different capture modes"));
        }
        let mut warnings = Vec::new();
        let mut damaged_parts = damaged_roots + file.damaged_roots();
        if damaged_parts > 0 {
            warnings.push(format!("The latest revision failed its integrity check. BattlePlan opened earlier revision {}. Later changes may be missing.", revision.number));
        }
        validate_records(&identity, &campaign_id, &sessions, &branches, &mut gaps, &mut controls, &mut warnings, &mut damaged_parts)?;
        let mut index = Vec::new();
        let mut lines = BTreeMap::new();
        for run in &reader.branches().runs {
            if run.last < run.first {
                continue;
            }
            let Some(entry) = runs.iter().find(|entry| entry.run == run.id) else {
                warnings.push(format!("Run {} names no branch in the recorder's records", run.id.0));
                damaged_parts += 1;
                continue;
            };
            if !branches.iter().any(|start| start.id == entry.branch) {
                warnings.push(format!("Run {} records branch {}, which no branch start names", run.id.0, entry.branch));
                damaged_parts += 1;
                continue;
            }
            let alone = Choices { parents: BTreeMap::from([(run.id, None)]) };
            let line = reader.line(BranchId::from(run.id.0), &alone).map_err(|refused| io::Error::new(io::ErrorKind::InvalidData, refused))?;
            lines.insert(run.id.0, line);
            index.push(Span { branch: entry.branch, run: run.id, epoch: entry.epoch, first_hour: run.first, last_hour: run.last });
        }
        Ok(Self {
            reader,
            path: None,
            lines,
            generation: Generation::new(0),
            format: FormatVersion::CURRENT,
            campaign_id,
            identity,
            capture_mode,
            sessions,
            branches,
            gaps,
            controls: Arc::from(controls),
            recovery_notes: notes,
            cursors,
            stops,
            warnings,
            damaged_parts,
            index,
            views: Views::Current,
            revision,
            saved,
        })
    }

    pub fn declared_format(&self) -> Option<u32> {
        self.reader.file().map(recording::RecordingFile::format)
    }

    pub fn reader(&self) -> &Reader {
        &self.reader
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    pub fn saved_revision(&self) -> Option<Revision> {
        self.saved
    }

    pub fn unsaved(&self) -> bool {
        self.saved != Some(self.revision)
    }

    pub fn saved_length(&self) -> u64 {
        self.revision.length
    }

    pub fn contains_revision(&self, revision: Revision) -> io::Result<bool> {
        if revision == self.revision {
            return Ok(true);
        }
        match &self.path {
            Some(path) if revision.number < self.revision.number => file::holds_revision(path, revision),
            _ => Ok(false),
        }
    }

    pub fn cursor(&self, source: &str, capture: u32) -> Option<&Cursor> {
        self.cursors.iter().rev().find(|cursor| cursor.source == source && cursor.capture == capture)
    }

    pub fn partial(&self) -> Option<&ControlRecord> {
        self.controls.iter().find(|control| matches!(control, ControlRecord::Partial { .. }))
    }

    pub fn event_losses(&self, branch: BranchId) -> impl Iterator<Item = (Hour, Hour)> + '_ {
        self.controls.iter().filter_map(move |control| match *control {
            ControlRecord::EventLoss { branch: lost, after_hour, hour, .. } if lost == branch => Some((after_hour, hour)),
            _ => None,
        })
    }

    pub fn content_verified(&self) -> bool {
        self.sessions.iter().all(|session| matches!(session.identity.verification, Verification::Verified { .. }))
    }

    pub fn facts(&self) -> Option<&[u8]> {
        self.reader.facts().raw(file::SESSION_FACTS).map(|(_, pack)| pack)
    }

    pub fn hours(&self) -> u64 {
        self.index.iter().map(Span::hours).sum()
    }

    pub fn hour_span(&self) -> Option<(Hour, Hour)> {
        let first = self.index.iter().map(|span| span.first_hour).min()?;
        let last = self.index.iter().map(|span| span.last_hour).max()?;
        Some((first, last))
    }

    pub fn recorded_hours(&self, branch: BranchId) -> io::Result<Vec<Hour>> {
        Ok(self.index.iter().filter(|span| span.branch == branch).flat_map(|span| span.first_hour..=span.last_hour).collect())
    }

    pub fn span_at(&self, branch: BranchId, hour: Hour) -> Option<&Span> {
        self.index.iter().find(|span| span.holds(branch, hour))
    }

    pub fn gap_reason(&self, branch: BranchId, hour: Hour) -> String {
        let stopped = self.stops.iter().filter(|stop| stop.branch == branch && stop.last_hour.is_none_or(|last| last < hour));
        let gaps = self.gaps.iter().filter(|gap| gap.branch == branch && gap.first_hour <= hour && hour <= gap.last_hour).map(|gap| gap.reason.as_str());
        let reasons: Vec<&str> = gaps.chain(stopped.map(|stop| stop.reason.as_str())).filter(|text| !text.is_empty()).collect();
        if reasons.is_empty() { "hour was not recorded".to_owned() } else { reasons.join("; ") }
    }

    pub fn seek(&self, branch: BranchId, hour: Hour) -> io::Result<SeekResult> {
        self.seek_selected(branch, hour, None)
    }

    pub fn seek_selected(&self, branch: BranchId, hour: Hour, tables: Option<&[TableId]>) -> io::Result<SeekResult> {
        let Some(span) = self.span_at(branch, hour).copied() else {
            return Ok(SeekResult::Gap { branch, hour, reason: self.gap_reason(branch, hour) });
        };
        Ok(SeekResult::Frame(Box::new(self.frame(&span, hour, tables.unwrap_or(&TableId::ALL))?)))
    }

    pub fn visit(
        &self,
        spans: &[&Span],
        tables: &[TableId],
        mut visit: impl FnMut(&Span, &DecodedFrame) -> io::Result<bool>,
        mut check: impl FnMut() -> io::Result<()>,
    ) -> io::Result<()> {
        for span in spans {
            for hour in span.first_hour..=span.last_hour {
                check()?;
                let frame = self.frame(span, hour, tables)?;
                if !visit(span, &frame)? {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    pub fn frame(&self, span: &Span, hour: Hour, tables: &[TableId]) -> io::Result<DecodedFrame> {
        let line = self.lines.get(&span.run.0).ok_or_else(|| invalid_static("the span names a run the reader does not hold"))?;
        let at = At { revision: self.reader.revision(), line: line.id, hour };
        let mut asked = Vec::new();
        let mut absent = Vec::new();
        for &table in tables {
            if replay_data::scope::records(self.capture_mode, table) {
                asked.push(recording::TableId::from(table));
            } else {
                absent.push(table);
            }
        }
        let mut batch = self.reader.batch(&self.generation);
        let rows = (!asked.is_empty()).then(|| batch.rows(&at, &asked));
        let mut answers = batch.run(None);
        let mut frame = match rows {
            Some(slot) => match answers.take(slot) {
                Ok(rows) => rows.into_frame(),
                Err(Refusal::Gap(gap)) => return Err(io::Error::other(format!("hour {hour} is a gap: {}", gap.reason))),
                Err(refused) => return Err(refusal(refused)),
            },
            None => DecodedFrame { branch: span.branch, hour, tables: std::array::from_fn(|_| not_selected()), metrics: Metrics::default() },
        };
        frame.branch = span.branch;
        for table in absent {
            frame.tables[table.index()] = SharedView::from(TableView::NotRecorded { mode: self.capture_mode });
        }
        Ok(frame)
    }

    pub fn changed(&self, span: &Span, hour: Hour, tables: &[TableId]) -> io::Result<Vec<Option<Changed>>> {
        if hour <= span.first_hour || hour > span.last_hour {
            return Ok(vec![None; tables.len()]);
        }
        let line = self.lines.get(&span.run.0).ok_or_else(|| invalid_static("the span names a run the reader does not hold"))?;
        let to = At { revision: self.reader.revision(), line: line.id, hour };
        let from = At { hour: hour - 1, ..to };
        let mut batch = self.reader.batch(&self.generation);
        let slots: Vec<_> = tables
            .iter()
            .map(|&table| {
                let id = recording::TableId::from(table);
                let columns: Vec<recording::ColumnId> = (0..table.schema().len() as u16).map(|column| recording::ColumnId { table: id, field: recording::Field::Value(column) }).collect();
                (!LOGS.contains(&table) && replay_data::scope::records(self.capture_mode, table)).then(|| batch.changed(&from, &to, &columns))
            })
            .collect();
        let mut answers = batch.run(None);
        slots
            .into_iter()
            .map(|slot| match slot.map(|slot| answers.take(slot)) {
                None | Some(Err(Refusal::Refused { .. })) => Ok(None),
                Some(Ok(changed)) => Ok(Some(changed)),
                Some(Err(refused)) => Err(refusal(refused)),
            })
            .collect()
    }

    pub fn into_history(self) -> io::Result<CampaignHistory> {
        if !self.warnings.is_empty() {
            return Err(invalid_static("This recording is damaged, so it can't be added to; start a new file."));
        }
        let mut spans = Vec::with_capacity(self.index.len());
        for span in &self.index {
            let frame = self.frame(span, span.last_hour, &[TableId::Clock])?;
            spans.push((span.branch, span.first_hour, span.last_hour, super::clock_signal(&frame)));
        }
        build_history(self.campaign_id, self.identity, self.sessions, &self.branches, &self.gaps, &self.controls, &spans)
    }
}

#[cfg(feature = "recording")]
fn refresh_path(folder: &Path) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    folder.join(format!(".battleplan.{}.{seq}.refresh.tmp", std::process::id()))
}

#[cfg(feature = "recording")]
fn refresh_temp_pid(name: &str) -> Option<u32> {
    let rest = name.strip_prefix(".battleplan.")?.strip_suffix(".refresh.tmp")?;
    let (pid, seq) = rest.split_once('.')?;
    let _ = seq.parse::<u64>().ok()?;
    pid.parse::<u32>().ok()
}

#[cfg(feature = "recording")]
fn pid_is_definitely_dead(pid: u32) -> bool {
    if pid == 0 || pid == std::process::id() {
        return false;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, GetLastError, WAIT_OBJECT_0};
        use windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE;
        use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, WaitForSingleObject};
        // SAFETY: OpenProcess takes no pointers; null return and GetLastError are checked.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, 0, pid) };
        if handle.is_null() {
            // SAFETY: GetLastError reads the calling thread's last-error slot set by OpenProcess.
            return unsafe { GetLastError() } == ERROR_INVALID_PARAMETER;
        }
        // SAFETY: handle is a valid owned process handle with SYNCHRONIZE rights.
        let exited = unsafe { WaitForSingleObject(handle, 0) == WAIT_OBJECT_0 };
        // SAFETY: handle is owned exclusively by this function and closed once.
        unsafe { CloseHandle(handle) };
        exited
    }
    #[cfg(target_os = "linux")]
    {
        !Path::new(&format!("/proc/{pid}")).exists()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = pid;
        false
    }
}

#[cfg(feature = "recording")]
fn sweep_orphaned_refresh_temps(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else { continue };
        let Some(pid) = refresh_temp_pid(&name) else { continue };
        if pid_is_definitely_dead(pid) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(feature = "recording")]
fn rebuild_temporary(
    src: &recording_format::RecordingFile,
    folder: &Path,
    options: &recorder_forms::rebuild::RebuildOptions,
    opened: Option<&Recorded>,
) -> io::Result<(PathBuf, recorder_forms::rebuild::RebuildReport)> {
    let name = recording_facts::SESSION_FACTS;
    let pack = if let Some(current) = opened.filter(|current| current.revision() == src.revision()) {
        current.reader().facts().slice(name)
    } else if let Some((format, read, offset, length)) = src.fact_extent(name)? {
        Some((format, recording::FactSlice::File { read, offset, length }))
    } else {
        src.fact(name)?.map(|(format, bytes)| (format, recording::FactSlice::Bytes(Arc::new(bytes))))
    };
    let sessions = file::read_records(src)?.0.sessions;
    let identity = sessions.first().map(|first| first.identity.with_sessions_unproven(sessions.iter().map(|session| &session.identity)));
    let withheld = identity.as_ref().and_then(|first| recording_facts::unverified(first, sessions.iter().map(|session| &session.identity)));
    let facts = recording_facts::facts_from_slice(pack, identity.as_ref(), withheld.as_deref());
    let mut opts = options.clone();
    if opts.resume_caller.is_none() {
        opts.resume_caller = recording_writer::caller_state(src)?;
    }
    loop {
        let path = refresh_path(folder);
        match recorder_forms::rebuild::rebuild_to_path(src, &path, &facts, &opts) {
            Ok(report) => return Ok((path, report)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
}

#[cfg(feature = "recording")]
struct RefreshSource {
    original: same_file::Handle,
    file: recording_format::RecordingFile,
}

#[cfg(feature = "recording")]
impl RefreshSource {
    fn open(path: &Path) -> io::Result<Self> {
        let read = file::reading(path)?;
        let original = same_file::Handle::from_file(read.try_clone()?)?;
        let file = recording_format::RecordingFile::open(Arc::new(read))?;
        Ok(Self { original, file })
    }

    fn still_recording(&self) -> io::Result<bool> {
        Ok(!self.file.root().open.is_empty() || file::saved_revision(&self.file)? != Some(self.file.revision()))
    }

    fn lock_for_replacement(&self, path: &Path) -> io::Result<same_file::Handle> {
        let held = super::live::open_for_writing(File::options().read(true), path)?;
        let locked = same_file::Handle::from_file(held)?;
        if locked != self.original || locked.as_file().metadata()?.len() != self.file.revision().length || !self.file.still_holds() {
            return Err(io::Error::other("The recording changed while its analytics were updating"));
        }
        Ok(locked)
    }
}

#[cfg(feature = "recording")]
enum RefreshOutcome {
    Unchanged,
    ReplacedInPlace,
    TempFallback(PathBuf),
    Kept(Views),
}

#[cfg(feature = "recording")]
fn rebuild_options_from(control: &OpenControl) -> recorder_forms::rebuild::RebuildOptions {
    let progress = control.progress.as_ref().map(|sink| {
        let sink = Arc::clone(sink);
        Arc::new(move |p: recorder_forms::rebuild::RebuildProgress| {
            sink(UpdateProgress {
                forms_done: p.forms_done,
                forms_total: p.forms_total,
                hours_done: p.hours_done,
                hours_total: p.hours_total,
                elapsed: p.elapsed,
                stale_names: p.stale_names,
            });
        }) as recorder_forms::rebuild::ProgressSink
    });
    recorder_forms::rebuild::RebuildOptions {
        cancel: control.cancel.clone(),
        progress,
        ..recorder_forms::rebuild::RebuildOptions::default()
    }
}

#[cfg(feature = "recording")]
fn refresh_for_open(path: &Path, control: &OpenControl) -> io::Result<RefreshOutcome> {
    check_cancelled(control.cancel.as_deref())?;
    let _guard = refresh_lock::acquire(path, control.cancel.as_deref(), || {})?;
    refresh_locked(path, control, None)
}

#[cfg(feature = "recording")]
fn refresh_locked(path: &Path, control: &OpenControl, opened: Option<&Recorded>) -> io::Result<RefreshOutcome> {
    check_cancelled(control.cancel.as_deref())?;
    let source = match RefreshSource::open(path) {
        Ok(src) => src,
        Err(error) => return Ok(RefreshOutcome::Kept(Views::NotUpdated(error.to_string()))),
    };
    let src = &source.file;
    if src.runs().is_empty() || !src.root().forms.iter().any(|decl| decl.derived) {
        return Ok(RefreshOutcome::Unchanged);
    }
    let stale = recorder_forms::cache::stale_forms(src);
    if stale.is_empty() {
        return Ok(RefreshOutcome::Unchanged);
    }
    if src.damaged_roots() > 0 {
        return Ok(RefreshOutcome::Kept(Views::NotUpdated(DAMAGED_SAVE.to_owned())));
    }
    match source.still_recording() {
        Ok(true) => return Ok(RefreshOutcome::Kept(Views::StillRecording)),
        Ok(false) => {}
        Err(error) => return Ok(RefreshOutcome::Kept(Views::NotUpdated(error.to_string()))),
    }
    let options = rebuild_options_from(control);
    let parent = path.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let temp = std::env::temp_dir();
    let writable = |folder: &Path| control.can_write_in.as_ref().is_none_or(|allow| allow(folder));
    let fallback = || {
        if !writable(&temp) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "The temporary folder is protected."));
        }
        sweep_orphaned_refresh_temps(&temp);
        rebuild_temporary(src, &temp, &options, opened).map(|(path, _)| (path, false))
    };
    let result = if !writable(parent) || std::fs::metadata(path).is_ok_and(|held| held.permissions().readonly()) {
        fallback()
    } else {
        sweep_orphaned_refresh_temps(parent);
        match rebuild_temporary(src, parent, &options, opened) {
            Ok((beside, _)) => Ok((beside, true)),
            Err(error) if matches!(error.kind(), io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem) => fallback(),
            Err(error) => Err(error),
        }
    };
    recording_format::codec::release_encoder();
    engine_allocation::collect();
    let (tmp, in_place) = match result {
        Ok(made) => made,
        Err(error) if is_cancelled(&error) => return Err(error),
        Err(error) => return Ok(RefreshOutcome::Kept(Views::NotUpdated(error.to_string()))),
    };
    if let Err(error) = check_cancelled(control.cancel.as_deref()) {
        let _ = std::fs::remove_file(&tmp);
        return Err(error);
    }
    if in_place {
        let locked = match source.lock_for_replacement(path) {
            Ok(locked) => locked,
            Err(error) => {
                let _ = std::fs::remove_file(&tmp);
                let views = if error.kind() == io::ErrorKind::ResourceBusy { Views::StillRecording } else { Views::NotUpdated(error.to_string()) };
                return Ok(RefreshOutcome::Kept(views));
            }
        };
        if writable(parent) && locked.as_file().metadata().is_ok_and(|held| !held.permissions().readonly()) && std::fs::rename(&tmp, path).is_ok() {
            if let Some(replaced) = &control.replaced_in_place {
                replaced.store(true, Ordering::Release);
            }
            return Ok(RefreshOutcome::ReplacedInPlace);
        }
        let fallback = refresh_path(&temp);
        if writable(&temp) && std::fs::hard_link(&tmp, &fallback).is_ok() {
            let _ = std::fs::remove_file(&tmp);
            return Ok(RefreshOutcome::TempFallback(fallback));
        }
    }
    Ok(RefreshOutcome::TempFallback(tmp))
}

#[cfg(feature = "recording")]
pub fn refresh_if_stale(path: &Path) -> io::Result<Option<recorder_forms::rebuild::RebuildReport>> {
    let _guard = refresh_lock::acquire(path, None, || {})?;
    let source = RefreshSource::open(path)?;
    let src = &source.file;
    if src.runs().is_empty() || !src.root().forms.iter().any(|decl| decl.derived) {
        return Ok(None);
    }
    if src.damaged_roots() > 0 || recorder_forms::cache::stale_forms(src).is_empty() || source.still_recording()? {
        return Ok(None);
    }
    let (tmp, report) = rebuild_temporary(src, path.parent().unwrap_or(Path::new(".")), &recorder_forms::rebuild::RebuildOptions::default(), None)?;
    let replaced = source.lock_for_replacement(path).and_then(|locked| {
        if locked.as_file().metadata()?.permissions().readonly() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        std::fs::rename(&tmp, path)
    });
    if let Err(error) = replaced {
        let _ = std::fs::remove_file(&tmp);
        return Err(error);
    }
    Ok(Some(report))
}

#[cfg(feature = "recording")]
pub fn rebuild_forms_file(src_path: &Path, dst_path: &Path, options: &recorder_forms::rebuild::RebuildOptions) -> io::Result<recorder_forms::rebuild::RebuildReport> {
    let src = file::open_reading(src_path)?;
    if dst_path.try_exists()? && same_file::is_same_file(src_path, dst_path)? {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "A rebuild needs a different output file from its input recording"));
    }
    if src.damaged_roots() > 0 {
        return Err(invalid_static(DAMAGED_SAVE));
    }
    if file::saved_revision(&src)?.is_some_and(|saved| saved != src.revision()) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "The recording has unsaved changes"));
    }
    let (tmp, report) = rebuild_temporary(&src, dst_path.parent().unwrap_or(Path::new(".")), options, None)?;
    if let Err(error) = std::fs::rename(&tmp, dst_path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(error);
    }
    Ok(report)
}

mod refresh_lock {
    use std::collections::HashSet;
    use std::io;
    use std::marker::PhantomData;
    use std::path::Path;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Condvar, LazyLock, Mutex, PoisonError};
    use std::time::Duration;

    use super::check_cancelled;

    static ACTIVE: LazyLock<(Mutex<HashSet<String>>, Condvar)> = LazyLock::new(|| (Mutex::new(HashSet::new()), Condvar::new()));

    fn fnv1a_128(bytes: &[u8]) -> u128 {
        const OFFSET: u128 = 0x6c62272e07bb0142_62b821756295c58d;
        const PRIME: u128 = 0x0000000001000000_000000000000013b;
        let mut hash = OFFSET;
        for &byte in bytes {
            hash ^= u128::from(byte);
            hash = hash.wrapping_mul(PRIME);
        }
        hash
    }

    fn key_of(path: &Path) -> String {
        let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let text = canonical.to_string_lossy();
        let normalised = if cfg!(windows) { text.to_lowercase() } else { text.into_owned() };
        format!("{:032x}", fnv1a_128(normalised.as_bytes()))
    }

    pub(super) struct Guard {
        key: String,
        #[cfg(windows)]
        os: windows::OsGuard,
        #[cfg(not(windows))]
        _os: std::fs::File,
        _not_send: PhantomData<*mut ()>,
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            #[cfg(windows)]
            self.os.release();
            let (lock, cv) = &*ACTIVE;
            lock.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.key);
            cv.notify_all();
        }
    }

    pub(super) fn is_active(path: &Path) -> bool {
        let key = key_of(path);
        let (lock, _) = &*ACTIVE;
        if lock.lock().unwrap_or_else(PoisonError::into_inner).contains(&key) {
            return true;
        }
        #[cfg(windows)]
        {
            windows::is_locked(&key)
        }
        #[cfg(not(windows))]
        {
            unix::is_locked(&key)
        }
    }

    pub(super) fn acquire(path: &Path, cancel: Option<&AtomicBool>, on_waiting: impl Fn()) -> io::Result<Guard> {
        let key = key_of(path);
        let mut notified = false;
        let mut notify = || {
            if !notified {
                notified = true;
                on_waiting();
            }
        };

        let (lock, cv) = &*ACTIVE;
        loop {
            check_cancelled(cancel)?;
            let mut active = lock.lock().unwrap_or_else(PoisonError::into_inner);
            if active.insert(key.clone()) {
                drop(active);
                break;
            }
            notify();
            let _ = cv.wait_timeout(active, Duration::from_millis(50));
        }

        let release_local = || {
            let mut active = lock.lock().unwrap_or_else(PoisonError::into_inner);
            active.remove(&key);
            cv.notify_all();
        };

        #[cfg(windows)]
        let os = match windows::acquire(&key, cancel, &mut notify) {
            Ok(guard) => guard,
            Err(err) => {
                release_local();
                return Err(err);
            }
        };

        #[cfg(not(windows))]
        let _os = match unix::acquire(&key, cancel, &mut notify) {
            Ok(file) => file,
            Err(err) => {
                release_local();
                return Err(err);
            }
        };

        Ok(Guard {
            key,
            #[cfg(windows)]
            os,
            #[cfg(not(windows))]
            _os,
            _not_send: PhantomData,
        })
    }

    #[cfg(windows)]
    mod windows {
        use std::io;
        use std::sync::atomic::AtomicBool;
        use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT};
        use windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE;
        use windows_sys::Win32::System::Threading::{CreateMutexW, OpenMutexW, ReleaseMutex, WaitForSingleObject};

        use super::super::check_cancelled;

        pub(super) struct OsGuard {
            handle: HANDLE,
            released: bool,
        }

        impl OsGuard {
            pub(super) fn release(&mut self) {
                if !self.released && !self.handle.is_null() {
                    self.released = true;
                    // SAFETY: `self.handle` is a valid mutex handle owned and held by this thread.
                    unsafe {
                        ReleaseMutex(self.handle);
                        CloseHandle(self.handle);
                    }
                }
            }
        }

        impl Drop for OsGuard {
            fn drop(&mut self) {
                self.release();
            }
        }

        fn mutex_name(key: &str) -> Vec<u16> {
            format!("Local\\BattlePlan.Refresh.{key}").encode_utf16().chain([0]).collect()
        }

        pub(super) fn is_locked(key: &str) -> bool {
            let name = mutex_name(key);
            // SAFETY: `name` is a NUL-terminated UTF-16 string; the returned handle is closed below when non-null.
            let handle = unsafe { OpenMutexW(SYNCHRONIZE, 0, name.as_ptr()) };
            if handle.is_null() {
                return false;
            }
            // SAFETY: `handle` is a valid mutex handle opened with `SYNCHRONIZE`; zero-timeout wait only probes ownership.
            let wait = unsafe { WaitForSingleObject(handle, 0) };
            if wait == WAIT_OBJECT_0 || wait == WAIT_ABANDONED {
                // SAFETY: this thread acquired the mutex above and immediately releases and closes it.
                unsafe {
                    ReleaseMutex(handle);
                    CloseHandle(handle);
                }
                false
            } else {
                // SAFETY: `handle` is not owned by this thread and is closed here.
                unsafe { CloseHandle(handle) };
                wait == WAIT_TIMEOUT
            }
        }

        pub(super) fn acquire(key: &str, cancel: Option<&AtomicBool>, notify: &mut impl FnMut()) -> io::Result<OsGuard> {
            let name = mutex_name(key);
            // SAFETY: `name` is a NUL-terminated UTF-16 string; `bInitialOwner` is 0 so ownership is acquired via wait below.
            let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: `handle` is a valid mutex handle created above.
            let first = unsafe { WaitForSingleObject(handle, 0) };
            if first == WAIT_OBJECT_0 || first == WAIT_ABANDONED {
                return Ok(OsGuard { handle, released: false });
            }
            notify();
            loop {
                if let Err(err) = check_cancelled(cancel) {
                    // SAFETY: this thread does not own the mutex and closes the handle before returning.
                    unsafe { CloseHandle(handle) };
                    return Err(err);
                }
                // SAFETY: `handle` is a valid mutex handle created above.
                let wait = unsafe { WaitForSingleObject(handle, 50) };
                if wait == WAIT_OBJECT_0 || wait == WAIT_ABANDONED {
                    return Ok(OsGuard { handle, released: false });
                }
                if wait != WAIT_TIMEOUT {
                    let err = io::Error::last_os_error();
                    // SAFETY: this thread does not own the mutex and closes the handle before returning.
                    unsafe { CloseHandle(handle) };
                    return Err(err);
                }
            }
        }
    }

    #[cfg(not(windows))]
    mod unix {
        use std::fs::{File, OpenOptions};
        use std::io;
        use std::path::PathBuf;
        use std::sync::atomic::AtomicBool;
        use std::time::Duration;

        use super::super::check_cancelled;

        fn lock_path(key: &str) -> PathBuf {
            std::env::temp_dir().join(format!("battleplan-refresh-{key}.lock"))
        }

        pub(super) fn is_locked(key: &str) -> bool {
            let path = lock_path(key);
            let Ok(file) = OpenOptions::new().read(true).write(true).open(&path) else {
                return false;
            };
            matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock))
        }

        pub(super) fn acquire(key: &str, cancel: Option<&AtomicBool>, notify: &mut impl FnMut()) -> io::Result<File> {
            let path = lock_path(key);
            let file = OpenOptions::new().create(true).truncate(false).read(true).write(true).open(&path)?;
            loop {
                check_cancelled(cancel)?;
                match file.try_lock() {
                    Ok(()) => return Ok(file),
                    Err(std::fs::TryLockError::WouldBlock) => {
                        notify();
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    Err(std::fs::TryLockError::Error(err)) => return Err(err),
                }
            }
        }
    }
}

#[cfg(test)]
mod schema_tests {
    use std::collections::HashMap;

    use recording_format::{ColumnKind, FORMAT};
    use replay_data::rows::{LOGS, TableId};

    #[test]
    fn recorded_schema_is_monotonic_extension_of_v1_baseline() {
        let doc: serde_json::Value = serde_json::from_str(include_str!("../../../recording-format/schema-v1.json")).expect("valid schema-v1.json");
        assert!(doc["format"].as_u64().is_some_and(|baseline| baseline <= u64::from(FORMAT)));
        let baseline = doc["tables"].as_array().expect("tables array");

        let mut live: HashMap<u16, TableId> = HashMap::new();
        for table in TableId::ALL {
            let id = table as u16;
            assert!(live.insert(id, table).is_none(), "duplicate TableId discriminant {id} ({table:?})");
        }

        for entry in baseline {
            let id = u16::try_from(entry["id"].as_u64().expect("table id")).expect("u16 id");
            let expected_name = entry["name"].as_str().expect("table name");
            let expected_shape = entry["shape"].as_str().expect("table shape");
            let expected_key_bits = entry["key_bits"].as_u64().expect("key_bits") as u32;
            let expected_cols = entry["columns"].as_array().expect("columns");

            let table = *live.get(&id).unwrap_or_else(|| panic!("breaking schema change: baseline table {expected_name} (id {id}) was removed"));
            let live_name = format!("{table:?}");
            assert_eq!(live_name, expected_name, "breaking schema change: table id {id} renamed from {expected_name} to {live_name}");
            let live_shape = if LOGS.contains(&table) { "log" } else { "state" };
            assert_eq!(live_shape, expected_shape, "breaking schema change: table {expected_name} (id {id}) shape changed");
            assert_eq!(table.key_bits(), expected_key_bits, "breaking schema change: table {expected_name} (id {id}) key_bits changed");

            let live_schema = table.schema();
            assert!(
                live_schema.len() >= expected_cols.len(),
                "breaking schema change: table {expected_name} (id {id}) shrank from {} to {} columns",
                expected_cols.len(),
                live_schema.len()
            );
            for (idx, col) in expected_cols.iter().enumerate() {
                let want_name = col["name"].as_str().expect("column name");
                assert_eq!(table.field_name(idx), Some(want_name), "breaking schema change: table {expected_name} column {idx} changed name or position");
                let want_kind = col["kind"].as_str().expect("column kind");
                let want_stored = col["stored"].as_str().expect("stored kind");
                let got_kind = format!("{:?}", live_schema[idx]);
                let got_stored = match ColumnKind::of(live_schema[idx]) {
                    ColumnKind::Number => "number",
                    ColumnKind::Bytes => "bytes",
                };
                assert_eq!(got_kind, want_kind, "breaking schema change: table {expected_name} column {idx} kind changed from {want_kind} to {got_kind}");
                assert_eq!(got_stored, want_stored, "breaking schema change: table {expected_name} column {idx} stored kind changed from {want_stored} to {got_stored}");
            }
        }
    }
}

#[cfg(all(test, feature = "recording"))]
mod open_refresh_tests {
    use super::*;
    use crate::campaign::live;
    use std::io::Write;
    use std::sync::atomic::AtomicU64;
    use std::sync::mpsc;

    use replay_capture_spool::spool::Record;
    use replay_capture_spool::spool::test_support::{branch, frame, session};

    fn scratch_dir(label: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "battleplan-open-refresh-{label}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn write_stale_recording(path: &Path) -> String {
        write_recording_changing(path, |decl| decl.version = 0)
    }

    fn write_recording_changing(path: &Path, change: impl FnOnce(&mut recording_format::FormDecl)) -> String {
        write_root_changing(path, |root, _| {
            let decl = root.forms.iter_mut().find(|form| form.derived).expect("fixture has at least one derived form");
            let stale_name = decl.name.clone();
            change(decl);
            stale_name
        })
    }

    fn write_root_changing(path: &Path, change: impl FnOnce(&mut recording_format::directory::Root, &[recording_format::directory::RunRef]) -> String) -> String {
        let records = vec![
            session(),
            branch(),
            Record::Frame(frame(10, true)),
            Record::Frame(frame(11, false)),
            Record::Frame(frame(12, false)),
            Record::Frame(frame(13, false)),
        ];
        crate::campaign::fixtures::record(path, recorder_derive::writers(), b"open-refresh-test", &[records])
            .expect("write fixture recording");
        let src = file::open_reading(path).expect("open fixture");
        let mut root = src.root().clone();
        let stale_name = change(&mut root, src.runs());
        root.revision += 1;
        drop(src);
        let encoded = root.encode();
        let mut out = std::fs::OpenOptions::new().append(true).open(path).expect("append stale root");
        let offset = out.metadata().expect("metadata").len();
        let foot = recording_format::envelope::footer(
            offset,
            encoded.len() as u64,
            &recording_format::envelope::root_digest(&encoded),
        );
        out.write_all(&encoded).expect("write stale root");
        out.write_all(&foot).expect("write stale footer");
        stale_name
    }

    #[test]
    fn open_path_with_reports_progress_and_replaces_stale_recording_in_place() {
        let dir = scratch_dir("progress");
        let path = dir.join("campaign.battleplan");
        let stale_name = write_stale_recording(&path);

        let (tx, rx) = mpsc::channel();
        let control = OpenControl {
            cancel: None,
            progress: Some(Arc::new(move |update| {
                let _ = tx.send(update);
            })),
            ..OpenControl::default()
        };
        let (recorded, replaced) = Recorded::open_path_reporting(&path, &control).expect("open refreshes stale form");
        drop(control);
        assert!(replaced, "writable stale recording should refresh in place");
        assert_eq!(recorded.views, Views::Current);
        assert_eq!(recorded.hour_span(), Some((10, 13)));

        let updates: Vec<_> = rx.try_iter().collect();
        assert!(!updates.is_empty(), "expected progress updates during refresh");
        assert!(updates.iter().any(|u| u.stale_names.iter().any(|n| n == &stale_name)));
        let last = updates.last().expect("final progress");
        assert_eq!(last.hours_done, last.hours_total);
        assert!(last.hours_total >= 4);

        let after = file::open_reading(&path).expect("reopen refreshed file");
        assert!(recorder_forms::cache::stale_forms(&after).is_empty(), "refreshed file has no stale forms");
        drop(after);
        drop(recorded);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stale_recording_still_open_for_recording_opens_with_its_views_kept_and_says_so() {
        let dir = scratch_dir("still-recording");
        let path = dir.join("campaign.battleplan");
        write_root_changing(&path, |root, runs| {
            let decl = root.forms.iter_mut().find(|form| form.derived).expect("fixture has at least one derived form");
            decl.version = 0;
            let stale_name = decl.name.clone();
            root.open = runs.to_vec();
            root.finished = None;
            stale_name
        });
        let original_bytes = std::fs::read(&path).expect("read original bytes");
        let (recorded, replaced) = Recorded::open_path_reporting(&path, &OpenControl::default()).expect("a recording still open for recording opens");
        assert!(!replaced, "a file the recorder may still write is never rewritten on open");
        assert_eq!(recorded.views, Views::StillRecording, "its views stay as an earlier version made them, and the recording says so");
        assert_eq!(recorded.hour_span(), Some((10, 13)));
        drop(recorded);
        assert_eq!(std::fs::read(&path).expect("read after open"), original_bytes, "the file is untouched");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refresh_respects_the_input_even_when_the_output_is_a_hard_link_to_it() {
        let dir = scratch_dir("alias");
        let path = dir.join("campaign.battleplan");
        write_stale_recording(&path);
        let alias = dir.join("copy.battleplan");
        std::fs::hard_link(&path, &alias).unwrap();
        let original = std::fs::read(&path).unwrap();
        let err = rebuild_forms_file(&path, &alias, &recorder_forms::rebuild::RebuildOptions::default()).unwrap_err();
        assert!(std::fs::read(&path).unwrap() == original, "the input must survive a refused rebuild");
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refresh_respects_the_saved_revision_when_a_closed_run_has_an_unsaved_tail() {
        let dir = scratch_dir("unsaved");
        let path = dir.join("campaign.battleplan");
        write_stale_recording(&path);
        let saved = file::newest(&path).unwrap().revision;
        let latest = live::revise(&path, None, None, false).unwrap();
        assert_ne!(latest, saved);
        assert_eq!(file::newest(&path).unwrap().saved, Some(saved));
        let original = std::fs::read(&path).unwrap();

        let (opened, replaced) = Recorded::open_path_reporting(&path, &OpenControl::default()).unwrap();
        assert_eq!(opened.revision(), saved, "opening must never publish an unsaved revision");
        assert!(!replaced);
        assert_eq!(opened.views, Views::StillRecording);
        drop(opened);
        let immediate = Recorded::open_path_immediate(&path, Threads::Global).unwrap();
        assert_eq!(immediate.views, Views::StillRecording);
        drop(immediate);
        assert!(refresh_if_stale(&path).unwrap().is_none());
        assert_eq!(file::newest(&path).unwrap().revision, latest);
        assert!(std::fs::read(&path).unwrap() == original);
        live::cut_back(&path, saved).expect("the recorder can still discard the unsaved tail");

        let mut damaged = original;
        let root = damaged.len() - recording_format::envelope::FOOTER_BYTES - 2;
        damaged[root] ^= 0x5a;
        std::fs::write(&path, &damaged).unwrap();
        let (opened, replaced) = Recorded::open_path_reporting(&path, &OpenControl::default()).unwrap();
        assert_eq!(opened.revision(), saved);
        assert_eq!(opened.damaged_parts, 1);
        assert!(matches!(opened.views, Views::NotUpdated(_)));
        assert!(!replaced);
        drop(opened);
        assert!(refresh_if_stale(&path).unwrap().is_none());
        let copy = dir.join("rebuilt.battleplan");
        assert!(rebuild_forms_file(&path, &copy, &recorder_forms::rebuild::RebuildOptions::default()).is_err());
        assert!(!copy.exists());
        assert!(live::save_recording(&path, b"open-refresh-test").is_err(), "the earlier save must not acknowledge a damaged continuation");
        assert!(std::fs::read(&path).unwrap() == damaged);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refresh_respects_a_new_revision_committed_while_folding() {
        let dir = scratch_dir("new-revision");
        let path = dir.join("campaign.battleplan");
        write_stale_recording(&path);
        let written = Arc::new(std::sync::OnceLock::new());
        let committed = Arc::clone(&written);
        let writing = path.clone();
        let control = OpenControl {
            cancel: None,
            progress: Some(Arc::new(move |_| {
                committed.get_or_init(|| live::revise(&writing, None, None, true).unwrap());
            })),
            ..OpenControl::default()
        };
        let refreshed = Recorded::refresh_in_background(&path, Threads::Global, &control, || {}).unwrap();
        assert_eq!(file::newest(&path).unwrap().revision, *written.get().unwrap());
        assert!(matches!(refreshed, Refreshed::Kept(_)));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refresh_respects_the_recorder_taking_up_a_closed_file() {
        let dir = scratch_dir("writer");
        let path = dir.join("campaign.battleplan");
        write_stale_recording(&path);
        let writer = live::LiveWriter::open_with(&path, "resumed", 1, recorder_derive::writers()).unwrap();
        let original = file::newest(&path).unwrap().revision;
        let refreshed = Recorded::refresh_in_background(&path, Threads::Global, &OpenControl::default(), || {}).unwrap();
        assert_eq!(file::newest(&path).unwrap().revision, original);
        assert!(matches!(refreshed, Refreshed::Kept(Views::StillRecording)));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        drop(writer);
        assert!(refresh_if_stale(&path).unwrap().is_some(), "the file can update once the writer lets go");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refresh_respects_a_replacement_at_the_same_path_even_with_the_same_revision() {
        let dir = scratch_dir("replacement");
        let path = dir.join("campaign.battleplan");
        write_stale_recording(&path);
        let original = file::newest(&path).unwrap().revision;
        let destination = path.clone();
        let replace = std::sync::Once::new();
        let control = OpenControl {
            cancel: None,
            progress: Some(Arc::new(move |_| {
                replace.call_once(|| {
                    let copy = destination.with_extension("copy");
                    std::fs::copy(&destination, &copy).unwrap();
                    std::fs::rename(copy, &destination).unwrap();
                });
            })),
            ..OpenControl::default()
        };
        let refreshed = Recorded::refresh_in_background(&path, Threads::Global, &control, || {}).unwrap();
        assert_eq!(file::newest(&path).unwrap().revision, original);
        assert!(matches!(refreshed, Refreshed::Kept(_)));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_path_adds_a_derived_form_the_recording_lacks() {
        let dir = scratch_dir("lacking");
        let path = dir.join("campaign.battleplan");
        let lacking = write_recording_changing(&path, |decl| decl.name = "retired.form-no-build-writes".into());
        let before = file::open_reading(&path).expect("open the lacking recording");
        assert!(before.root().forms.iter().all(|decl| decl.name != lacking), "the fixture lacks {lacking}");
        assert!(recorder_forms::cache::stale_forms(&before).groups.iter().any(|group| lacking.starts_with(group.as_str())), "the form it lacks reads as stale");
        drop(before);

        let recorded = Recorded::open_path(&path).expect("open brings the recording's forms up to date");
        drop(recorded);
        let after = file::open_reading(&path).expect("reopen the refreshed recording");
        assert!(after.root().forms.iter().any(|decl| decl.name == lacking && decl.derived), "open wrote {lacking}");
        assert!(after.root().forms.iter().all(|decl| decl.name != "retired.form-no-build-writes"), "open dropped the form no build writes");
        assert!(recorder_forms::cache::stale_forms(&after).is_empty(), "nothing is stale after open");
        drop(after);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_path_with_cancel_aborts_cleans_temp_and_keeps_original_intact() {
        let dir = scratch_dir("cancel");
        let path = dir.join("campaign.battleplan");
        let _ = write_stale_recording(&path);
        let original_bytes = std::fs::read(&path).expect("read original bytes");

        let cancel = Arc::new(AtomicBool::new(false));
        let trigger = Arc::clone(&cancel);
        let control = OpenControl {
            cancel: Some(cancel),
            progress: Some(Arc::new(move |_| {
                trigger.store(true, Ordering::Release);
            })),
            ..OpenControl::default()
        };
        let err = match Recorded::open_path_with(&path, &control) {
            Ok(_) => panic!("cancelled open must not succeed"),
            Err(err) => err,
        };
        assert!(is_cancelled(&err), "expected cancellation error, got: {err}");
        assert_eq!(std::fs::read(&path).expect("read after cancel"), original_bytes, "original file must stay intact on cancel");
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".refresh.tmp"))
            .collect();
        assert!(leftovers.is_empty(), "temp refresh files must be cleaned up: {leftovers:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_path_with_readonly_file_reports_progress_via_temp_fallback_and_keeps_original_intact() {
        let dir = scratch_dir("readonly");
        let path = dir.join("campaign.battleplan");
        let stale_name = write_stale_recording(&path);
        let original_bytes = std::fs::read(&path).expect("read original bytes");

        let original_perms = std::fs::metadata(&path).expect("metadata").permissions();
        let mut perms = original_perms.clone();
        perms.set_readonly(true);
        std::fs::set_permissions(&path, perms).expect("set readonly");

        let (tx, rx) = mpsc::channel();
        let control = OpenControl {
            cancel: None,
            progress: Some(Arc::new(move |update| {
                let _ = tx.send(update);
            })),
            ..OpenControl::default()
        };
        let opened = Recorded::open_path_reporting(&path, &control);
        drop(control);

        let _ = std::fs::set_permissions(&path, original_perms);

        let (recorded, replaced) = opened.expect("readonly recording opens via temp fallback");
        assert!(!replaced, "readonly recording must use temp fallback rather than replacing in place");
        assert_eq!(recorded.views, Views::ThisSession, "the views are updated for this session only, and the recording says so");
        assert_eq!(recorded.hour_span(), Some((10, 13)));
        assert_eq!(std::fs::read(&path).expect("read after fallback"), original_bytes, "readonly original file must remain untouched");

        let updates: Vec<_> = rx.try_iter().collect();
        assert!(!updates.is_empty(), "temp fallback must still deliver progress updates");
        assert!(updates.iter().any(|u| u.stale_names.iter().any(|n| n == &stale_name)));
        drop(recorded);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn immediate_open_returns_stale_and_background_refresh_replaces_in_place_while_open() {
        let dir = scratch_dir("bg-replace");
        let path = dir.join("campaign.battleplan");
        let stale_name = write_stale_recording(&path);

        let opened_now = Recorded::open_path_immediate(&path, Threads::Global).expect("immediate open succeeds");
        assert!(
            matches!(opened_now.views, Views::Stale { stale_groups, total_groups } if stale_groups >= 1 && total_groups >= stale_groups),
            "expected Stale views, got {:?}",
            opened_now.views
        );
        assert_eq!(opened_now.hour_span(), Some((10, 13)));

        let (tx, rx) = mpsc::channel();
        let control = OpenControl {
            cancel: None,
            progress: Some(Arc::new(move |update| {
                let _ = tx.send(update);
            })),
            ..OpenControl::default()
        };
        let refreshed = Recorded::refresh_from_reader(&path, Threads::Global, &control, || {}, Some(&opened_now)).expect("background refresh succeeds while initial handle is open");
        drop(control);

        let (updated, replaced) = match refreshed {
            Refreshed::Updated { recorded, replaced_in_place } => (*recorded, replaced_in_place),
            Refreshed::Kept(views) => panic!("expected Updated, got Kept({views:?})"),
        };
        assert!(replaced, "background refresh must replace writable file in place even while opened_now is held");
        assert_eq!(updated.views, Views::Current);
        assert_eq!(opened_now.hour_span(), Some((10, 13)));
        assert!(opened_now.seek(opened_now.index[0].branch, 10).is_ok(), "initial handle remains readable until dropped");

        let updates: Vec<_> = rx.try_iter().collect();
        assert!(updates.iter().any(|u| u.stale_names.iter().any(|n| n == &stale_name)));
        assert!(!Recorded::is_refresh_active(&path));

        let entries: Vec<_> = std::fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["campaign.battleplan".to_owned()], "no temp file may outlive the update");

        drop(updated);
        drop(opened_now);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn readonly_background_refresh_uses_temp_fallback_with_nothing_beside_recording() {
        let dir = scratch_dir("bg-readonly");
        let path = dir.join("campaign.battleplan");
        let _ = write_stale_recording(&path);
        let original_bytes = std::fs::read(&path).expect("read original bytes");

        let original_perms = std::fs::metadata(&path).expect("metadata").permissions();
        let mut perms = original_perms.clone();
        perms.set_readonly(true);
        std::fs::set_permissions(&path, perms).expect("set readonly");

        let opened_now = Recorded::open_path_immediate(&path, Threads::Global).expect("readonly opens immediately");
        assert!(matches!(opened_now.views, Views::Stale { .. }));

        let refreshed = Recorded::refresh_in_background(&path, Threads::Global, &OpenControl::default(), || {});
        let entries_during: Vec<_> = std::fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        let _ = std::fs::set_permissions(&path, original_perms);

        let (updated, replaced) = match refreshed.expect("readonly refresh succeeds") {
            Refreshed::Updated { recorded, replaced_in_place } => (*recorded, replaced_in_place),
            Refreshed::Kept(views) => panic!("expected Updated, got Kept({views:?})"),
        };
        assert!(!replaced);
        assert_eq!(updated.views, Views::ThisSession);
        assert_eq!(entries_during, vec!["campaign.battleplan".to_owned()], "nothing beside a read-only recording");
        assert_eq!(std::fs::read(&path).expect("read after"), original_bytes);
        drop(updated);

        let protected = dir.clone();
        let watched = dir.clone();
        let control = OpenControl {
            can_write_in: Some(Arc::new(move |folder| folder != protected)),
            progress: Some(Arc::new(move |_| {
                assert_eq!(std::fs::read_dir(&watched).unwrap().count(), 1, "a protected folder must never contain the work file");
            })),
            ..Default::default()
        };
        let refreshed = Recorded::refresh_in_background(&path, Threads::Global, &control, || {}).unwrap();
        assert!(matches!(refreshed, Refreshed::Updated { recorded, replaced_in_place: false } if recorded.views == Views::ThisSession));
        assert!(std::fs::read(&path).unwrap() == original_bytes);
        drop(opened_now);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn still_recording_immediate_open_and_background_refresh_leave_file_untouched() {
        let dir = scratch_dir("bg-still-recording");
        let path = dir.join("campaign.battleplan");
        write_root_changing(&path, |root, runs| {
            let decl = root.forms.iter_mut().find(|form| form.derived).expect("derived form");
            decl.version = 0;
            let stale_name = decl.name.clone();
            root.open = runs.to_vec();
            root.finished = None;
            stale_name
        });
        let original_bytes = std::fs::read(&path).expect("read original bytes");

        let opened_now = Recorded::open_path_immediate(&path, Threads::Global).expect("still recording opens immediately");
        assert_eq!(opened_now.views, Views::StillRecording);

        let refreshed = Recorded::refresh_in_background(&path, Threads::Global, &OpenControl::default(), || {}).expect("refresh returns kept");
        assert!(matches!(refreshed, Refreshed::Kept(Views::StillRecording)));
        drop(opened_now);
        assert_eq!(std::fs::read(&path).expect("read after"), original_bytes);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn background_refresh_cancel_aborts_cleans_temp_and_keeps_original_intact() {
        let dir = scratch_dir("bg-cancel");
        let path = dir.join("campaign.battleplan");
        let _ = write_stale_recording(&path);
        let original_bytes = std::fs::read(&path).expect("read original bytes");

        let cancel = Arc::new(AtomicBool::new(false));
        let trigger = Arc::clone(&cancel);
        let control = OpenControl {
            cancel: Some(cancel),
            progress: Some(Arc::new(move |_| {
                trigger.store(true, Ordering::Release);
            })),
            ..OpenControl::default()
        };
        let err = match Recorded::refresh_in_background(&path, Threads::Global, &control, || {}) {
            Ok(_) => panic!("cancelled background refresh must return Interrupted"),
            Err(err) => err,
        };
        assert!(is_cancelled(&err), "expected cancellation error, got {err}");
        assert!(!Recorded::is_refresh_active(&path));
        assert_eq!(std::fs::read(&path).expect("read after cancel"), original_bytes);
        let entries: Vec<_> = std::fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["campaign.battleplan".to_owned()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_windows_on_one_recording_serialize_and_second_reuses_first_rebuild() {
        let dir = scratch_dir("bg-two-windows");
        let path = dir.join("campaign.battleplan");
        let _ = write_stale_recording(&path);

        let win1_open = Recorded::open_path_immediate(&path, Threads::Global).expect("window 1 opens immediately");
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let entered_tx = std::sync::Mutex::new(Some(entered_tx));
        let release_rx = std::sync::Mutex::new(Some(release_rx));

        let path1 = path.clone();
        let first = std::thread::spawn(move || {
            let control = OpenControl {
                cancel: None,
                progress: Some(Arc::new(move |_| {
                    if let Some(tx) = entered_tx.lock().unwrap().take() {
                        let _ = tx.send(());
                    }
                    if let Some(rx) = release_rx.lock().unwrap().take() {
                        let _ = rx.recv();
                    }
                })),
                ..OpenControl::default()
            };
            Recorded::refresh_in_background(&path1, Threads::Global, &control, || {})
        });

        entered_rx.recv().expect("window 1 entered rebuild");
        assert!(Recorded::is_refresh_active(&path), "refresh lock must be visible while window 1 rebuilds");
        let win2_open = Recorded::open_path_immediate(&path, Threads::Global).expect("window 2 opens immediately while window 1 updates");
        assert_eq!(win2_open.views, Views::Updating, "window 2 sees that an update is already running");

        let waited = Arc::new(AtomicBool::new(false));
        let waited_flag = Arc::clone(&waited);
        let (wait_tx, wait_rx) = mpsc::channel();
        let wait_tx = std::sync::Mutex::new(Some(wait_tx));
        let win2_progress = Arc::new(AtomicU64::new(0));
        let win2_progress_cb = Arc::clone(&win2_progress);
        let path2 = path.clone();
        let second = std::thread::spawn(move || {
            let control = OpenControl {
                cancel: None,
                progress: Some(Arc::new(move |_| {
                    win2_progress_cb.fetch_add(1, Ordering::Relaxed);
                })),
                ..OpenControl::default()
            };
            Recorded::refresh_in_background(&path2, Threads::Global, &control, move || {
                waited_flag.store(true, Ordering::Release);
                if let Some(tx) = wait_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
            })
        });

        wait_rx.recv().expect("window 2 waited for window 1's lock");
        assert!(waited.load(Ordering::Acquire));
        let _ = release_tx.send(());

        let r1 = first.join().expect("thread 1").expect("window 1 refresh");
        let r2 = second.join().expect("thread 2").expect("window 2 refresh");
        assert!(matches!(r1, Refreshed::Updated { ref recorded, replaced_in_place: true } if recorded.views == Views::Current));
        assert!(matches!(r2, Refreshed::Updated { ref recorded, replaced_in_place: false } if recorded.views == Views::Current));
        assert_eq!(win2_progress.load(Ordering::Relaxed), 0, "window 2 must reuse window 1's rebuilt file without rebuilding again");
        assert!(!Recorded::is_refresh_active(&path));
        drop(r1);
        drop(r2);
        drop(win2_open);
        drop(win1_open);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_windows_second_takes_over_when_first_cancels() {
        let dir = scratch_dir("bg-two-windows-takeover");
        let path = dir.join("campaign.battleplan");
        let _ = write_stale_recording(&path);

        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let entered_tx = std::sync::Mutex::new(Some(entered_tx));
        let release_rx = std::sync::Mutex::new(Some(release_rx));
        let cancel1 = Arc::new(AtomicBool::new(false));
        let cancel1_cb = Arc::clone(&cancel1);

        let path1 = path.clone();
        let first = std::thread::spawn(move || {
            let control = OpenControl {
                cancel: Some(cancel1_cb),
                progress: Some(Arc::new(move |_| {
                    if let Some(tx) = entered_tx.lock().unwrap().take() {
                        let _ = tx.send(());
                    }
                    if let Some(rx) = release_rx.lock().unwrap().take() {
                        let _ = rx.recv();
                    }
                })),
                ..OpenControl::default()
            };
            Recorded::refresh_in_background(&path1, Threads::Global, &control, || {})
        });

        entered_rx.recv().expect("window 1 entered rebuild");
        let (wait_tx, wait_rx) = mpsc::channel();
        let wait_tx = std::sync::Mutex::new(Some(wait_tx));
        let path2 = path.clone();
        let second = std::thread::spawn(move || {
            Recorded::refresh_in_background(&path2, Threads::Global, &OpenControl::default(), move || {
                if let Some(tx) = wait_tx.lock().unwrap().take() {
                    let _ = tx.send(());
                }
            })
        });

        wait_rx.recv().expect("window 2 waiting on window 1");
        cancel1.store(true, Ordering::Release);
        let _ = release_tx.send(());

        let r1 = first.join().expect("thread 1");
        assert!(r1.err().is_some_and(|e| is_cancelled(&e)), "window 1 cancelled cleanly");
        let r2 = second.join().expect("thread 2").expect("window 2 takes over and completes");
        assert!(matches!(r2, Refreshed::Updated { ref recorded, replaced_in_place: true } if recorded.views == Views::Current));
        assert!(!Recorded::is_refresh_active(&path));
        drop(r2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_background_refresh_keeps_original_intact_cleans_temp_and_reports_not_updated() {
        let dir = scratch_dir("bg-failed");
        let path = dir.join("campaign.battleplan");
        write_root_changing(&path, |root, _| {
            let decl = root.forms.iter_mut().find(|form| form.derived).expect("derived form");
            decl.version = 0;
            if let Some(named) = root.named.first_mut() {
                named.1.offset = u64::MAX / 2;
            } else {
                panic!("fixture has named records");
            }
            decl.name.clone()
        });
        let original_bytes = std::fs::read(&path).expect("read original bytes");

        let refreshed = Recorded::refresh_in_background(&path, Threads::Global, &OpenControl::default(), || {}).expect("failed refresh returns Kept(NotUpdated)");
        match refreshed {
            Refreshed::Kept(Views::NotUpdated(why)) => assert!(!why.is_empty()),
            other => panic!("expected Kept(NotUpdated), got {}", match other { Refreshed::Updated { .. } => "Updated".to_owned(), Refreshed::Kept(v) => format!("Kept({v:?})") }),
        }
        assert!(!Recorded::is_refresh_active(&path));
        assert_eq!(std::fs::read(&path).expect("read after failed"), original_bytes);
        let entries: Vec<_> = std::fs::read_dir(&dir)
            .expect("read dir")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["campaign.battleplan".to_owned()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sweep_orphaned_refresh_temps_removes_dead_pid_files_only() {
        let dir = scratch_dir("sweep-orphans");
        let live = dir.join(format!(".battleplan.{}.0.refresh.tmp", std::process::id()));
        let dead = dir.join(".battleplan.999999999.0.refresh.tmp");
        let keep = dir.join("campaign.battleplan");
        std::fs::write(&live, b"live").unwrap();
        std::fs::write(&dead, b"dead").unwrap();
        std::fs::write(&keep, b"keep").unwrap();

        sweep_orphaned_refresh_temps(&dir);

        assert!(live.exists(), "live process temp file must stay");
        assert!(!dead.exists(), "dead process orphan temp file must be removed");
        assert!(keep.exists(), "recording file must stay");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
