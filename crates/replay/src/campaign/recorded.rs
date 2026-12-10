use super::{CampaignHistory, SeekResult, build_history, file, validate_records};
use recording::{At, Choices, Generation, Limits, Line, Reader, Refusal, RunId};
pub use recording::Threads;
use recording_format::ReadAt;
use recording_format::Revision;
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
const CANCELLED_MESSAGE: &str = "recording update cancelled";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateProgress {
    pub forms_done: usize,
    pub forms_total: usize,
    pub hours_done: usize,
    pub hours_total: usize,
    pub elapsed: Duration,
    pub stale_names: Vec<String>,
}

fn grouped_count(mut n: usize) -> String {
    if n < 1_000 {
        return n.to_string();
    }
    let mut parts = Vec::new();
    while n >= 1_000 {
        parts.push(format!("{:03}", n % 1_000));
        n /= 1_000;
    }
    parts.push(n.to_string());
    parts.reverse();
    parts.join(",")
}

fn format_eta(remaining: Duration) -> String {
    let secs = remaining.as_secs().max(1);
    if secs < 60 {
        format!("~{secs}s")
    } else {
        let mins = secs / 60;
        let rem = secs % 60;
        if rem == 0 { format!("~{mins}m") } else { format!("~{mins}m {rem}s") }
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

    pub fn quantity(&self) -> String {
        let base = if self.hours_total > 0 {
            format!("{} / {} Hours", grouped_count(self.hours_done.min(self.hours_total)), grouped_count(self.hours_total))
        } else {
            format!("{} / {} Forms", grouped_count(self.forms_done.min(self.forms_total)), grouped_count(self.forms_total))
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

#[derive(Clone, Default)]
pub struct OpenControl {
    pub cancel: Option<Arc<AtomicBool>>,
    pub progress: Option<Arc<dyn Fn(UpdateProgress) + Send + Sync>>,
}

pub fn is_cancelled(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::Interrupted && error.to_string().contains(CANCELLED_MESSAGE)
}

fn check_cancelled(cancel: Option<&AtomicBool>) -> io::Result<()> {
    if cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) {
        return Err(io::Error::new(io::ErrorKind::Interrupted, CANCELLED_MESSAGE));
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
    file: Option<File>,
    path: PathBuf,
}

impl TempReadFile {
    fn open(path: PathBuf) -> io::Result<Self> {
        let file = File::open(&path)?;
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
    ThisSession,
    StillRecording,
    NotUpdated(String),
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
        };
        let result = Self::open_path_with(path, &control);
        drop(control);
        if let Some(handle) = printer {
            let _ = handle.join();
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

        let read_path = fallback.as_deref().unwrap_or(path);
        let newest = file::newest(read_path)?;
        let revision = match which {
            Which::Newest => newest.revision,
            Which::Saved => newest.saved.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, NotSaved))?,
        };
        let file: Arc<dyn ReadAt + Send + Sync> = match fallback {
            Some(temp) => Arc::new(TempReadFile::open(temp)?),
            None => Arc::new(File::open(path)?),
        };
        let held: Arc<dyn ReadAt + Send + Sync> = Arc::new(Upto { file, length: revision.length });
        let mut recorded = Self::read(held, newest.campaign.unwrap_or_default(), threads)?;
        if recorded.revision != revision {
            return Err(invalid_static("the recording changed while it was opened"));
        }
        recorded.path = Some(path.to_path_buf());
        recorded.views = views;
        Ok((recorded, replaced_in_place))
    }

    pub fn from_bytes(bytes: Vec<u8>, campaign_id: Vec<u8>) -> io::Result<Self> {
        Self::read(Arc::new(bytes), campaign_id, Threads::Global)
    }

    fn read(held: Arc<dyn ReadAt + Send + Sync>, campaign_id: Vec<u8>, threads: Threads) -> io::Result<Self> {
        let reader = Reader::open_with(held, Limits::ASSIGNED, threads).map_err(|refused| io::Error::new(io::ErrorKind::InvalidData, refused))?;
        let file = reader.file().ok_or_else(|| invalid_static("the reader opened no recording file"))?;
        let revision = file.revision();
        let saved = file::saved_revision(file)?;
        let (records, runs) = file::read_records(file)?;
        let replay_recording::records::Records { sessions, branches, mut gaps, mut controls, notes, cursors, stops } = records;
        let first = sessions.first().ok_or_else(|| invalid_static("the recording names no session"))?;
        let identity = first.identity.clone();
        let capture_mode = first.capture_mode;
        if sessions.iter().any(|session| session.capture_mode != capture_mode) {
            return Err(invalid_static("the recording's sessions name different capture modes"));
        }
        let mut warnings = Vec::new();
        let mut damaged_parts = 0;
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
fn rebuild_opened(src: &recording_format::RecordingFile, dst_path: &Path, options: &recorder_forms::rebuild::RebuildOptions) -> io::Result<recorder_forms::rebuild::RebuildReport> {
    let pack = src.fact(recording_facts::SESSION_FACTS).map_err(io::Error::from)?.map(|(fmt, bytes)| (fmt, Arc::new(bytes)));
    let identity = file::read_records(src)?.0.sessions.first().map(|s| s.identity.clone());
    let facts = recording_facts::facts(pack, identity.as_ref(), None);
    let mut opts = options.clone();
    if opts.resume_caller.is_none() {
        opts.resume_caller = resume_caller_for_rebuild(src)?;
    }
    recorder_forms::rebuild::rebuild_to_path(src, dst_path, &facts, &opts)
}

#[cfg(feature = "recording")]
fn resume_caller_for_rebuild(src: &recording_format::RecordingFile) -> io::Result<Option<Vec<u8>>> {
    let Some(caller) = recording_writer::caller_state(src)? else { return Ok(None) };
    let mut state = file::ResumeState::decode(&caller)?;
    if matches!(state.saved, file::Saved::Earlier(_)) {
        state.saved = file::Saved::This;
    }
    Ok(Some(state.encode()?))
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
    let src = file::open_reading(path)?;
    if src.runs().is_empty() || !src.root().forms.iter().any(|decl| decl.derived) {
        return Ok(RefreshOutcome::Unchanged);
    }
    let stale = recorder_forms::cache::stale_forms(&src);
    if stale.is_empty() {
        return Ok(RefreshOutcome::Unchanged);
    }
    if !src.root().open.is_empty() {
        return Ok(RefreshOutcome::Kept(Views::StillRecording));
    }
    let options = rebuild_options_from(control);
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let stem = path.file_name().and_then(|name| name.to_str()).unwrap_or("recording");
    let beside = path.with_file_name(format!(".{stem}.{}.{seq}.refresh.tmp", std::process::id()));
    let result = match rebuild_opened(&src, &beside, &options) {
        Ok(_) => Ok((beside, true)),
        Err(error) if is_cancelled(&error) => {
            let _ = std::fs::remove_file(&beside);
            Err(error)
        }
        Err(error) if matches!(error.kind(), io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem) => {
            let _ = std::fs::remove_file(&beside);
            let fallback = std::env::temp_dir().join(format!("battleplan-refresh-{stem}-{}-{seq}.battleplan", std::process::id()));
            match rebuild_opened(&src, &fallback, &options) {
                Ok(_) => Ok((fallback, false)),
                Err(err) => {
                    let _ = std::fs::remove_file(&fallback);
                    Err(err)
                }
            }
        }
        Err(error) => {
            let _ = std::fs::remove_file(&beside);
            Err(error)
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
        drop(src);
        let _ = std::fs::remove_file(&tmp);
        return Err(error);
    }
    drop(src);
    let read_only = std::fs::metadata(path).is_ok_and(|held| held.permissions().readonly());
    if in_place && !read_only && std::fs::rename(&tmp, path).is_ok() {
        return Ok(RefreshOutcome::ReplacedInPlace);
    }
    Ok(RefreshOutcome::TempFallback(tmp))
}

#[cfg(feature = "recording")]
pub fn refresh_if_stale(path: &Path) -> io::Result<Option<recorder_forms::rebuild::RebuildReport>> {
    let src = file::open_reading(path)?;
    if !src.root().open.is_empty() || src.runs().is_empty() || !src.root().forms.iter().any(|decl| decl.derived) {
        return Ok(None);
    }
    let stale = recorder_forms::cache::stale_forms(&src);
    if stale.is_empty() {
        return Ok(None);
    }
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let stem = path.file_name().and_then(|name| name.to_str()).unwrap_or("recording");
    let tmp = path.with_file_name(format!(".{stem}.{}.{seq}.refresh.tmp", std::process::id()));
    let report = match rebuild_opened(&src, &tmp, &recorder_forms::rebuild::RebuildOptions::default()) {
        Ok(report) => report,
        Err(error) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(error);
        }
    };
    drop(src);
    if let Err(error) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(error);
    }
    Ok(Some(report))
}

#[cfg(feature = "recording")]
pub fn rebuild_forms_file(src_path: &Path, dst_path: &Path, options: &recorder_forms::rebuild::RebuildOptions) -> io::Result<recorder_forms::rebuild::RebuildReport> {
    let src = file::open_reading(src_path)?;
    rebuild_opened(&src, dst_path, options)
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
}
