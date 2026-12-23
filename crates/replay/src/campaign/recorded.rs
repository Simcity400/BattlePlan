use super::{CampaignHistory, SeekResult, build_history, file::{self, Newest}, validate_records};
use recording::{At, Choices, Generation, Limits, Line, Reader, RecordingSource, Refusal, RunId};
pub use recording::Threads;
use recording_format::{ReadAt, RecordingFile, Revision};
use replay_data::{
    BranchId, Hour,
    codec::invalid_static,
    format::FormatVersion,
    rows::{LOGS, TableId},
    scope::CaptureMode,
};
use replay_recording::identity::{Identity, SessionStart, Verification};
use replay_recording::branches::{BranchStart, Gap};
use replay_frame::{
    frame::{DecodedFrame, Metrics, SharedView, TableView, not_selected},
};
use replay_recording::{
    control::ControlRecord,
    records::{CaptureStop, Cursor, RecoveryNote},
};
use std::{
    collections::BTreeMap,
    io,
    ops::RangeInclusive,
    path::{Path, PathBuf},
    sync::Arc,
};

pub use recording::{Cell, Changed, Field, Scalar, read_on_the_calling_thread, release_scratch, says_unreadable};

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

fn refused_by_format(error: &io::Error) -> Option<&recording_format::Refused> {
    error.get_ref()?.downcast_ref()
}

pub fn read_failed(error: &io::Error) -> bool {
    matches!(refused_by_format(error), Some(recording_format::Refused::Superseded { .. })) || error.kind() != io::ErrorKind::InvalidData
}

pub fn holds_nothing_yet(error: &io::Error) -> bool {
    matches!(refused_by_format(error), Some(recording_format::Refused::NoRevision))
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
        Refusal::Refused { name: recording::UNREADABLE, detail } => io::Error::other(detail.to_string()),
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
    revision: Revision,
    saved: Option<Revision>,
}

impl playback_reader::Campaign for Recorded {
    fn reader(&self) -> &playback_reader::Reader {
        &self.reader
    }

    fn identity(&self) -> &Identity {
        &self.identity
    }

    fn sessions(&self) -> &[SessionStart] {
        &self.sessions
    }

    fn session_for(&self, run: RunId) -> Option<&SessionStart> {
        let span = self.index.iter().find(|span| span.run == run)?;
        let branch = self.branches.iter().find(|branch| branch.id == span.branch)?;
        self.sessions.iter().find(|session| session.id == branch.session)
    }

    fn campaign_id(&self) -> &[u8] {
        &self.campaign_id
    }

    fn capture_mode(&self) -> CaptureMode {
        self.capture_mode
    }

    fn warnings(&self) -> &[String] {
        &self.warnings
    }

    fn partial(&self) -> Option<&ControlRecord> {
        self.partial()
    }
}

impl Recorded {
    pub fn open_for_playback(path: &Path) -> io::Result<Arc<dyn playback_reader::Campaign>> {
        Ok(Arc::new(Self::open_path(path)?))
    }

    pub fn open_path(path: &Path) -> io::Result<Self> {
        Self::open_as(path, Which::Saved)
    }

    pub fn open_path_immediate(path: &Path, threads: Threads) -> io::Result<Self> {
        Self::open_revision(path, Which::Saved, threads, |_| Vec::new()).map(|(recorded, _)| recorded)
    }

    pub fn open_path_cli(path: &Path) -> io::Result<Self> {
        use std::io::Write;
        let recorded = Self::open_path(path)?;
        for warning in &recorded.warnings {
            let _ = writeln!(io::stderr(), "{warning}");
        }
        Ok(recorded)
    }

    pub fn open_newest(path: &Path) -> io::Result<Self> {
        Self::open_as(path, Which::Newest)
    }

    pub fn open_newest_with(path: &Path, threads: Threads) -> io::Result<Self> {
        Self::open_revision(path, Which::Newest, threads, |_| Vec::new()).map(|(recorded, _)| recorded)
    }

    pub fn open_as(path: &Path, which: Which) -> io::Result<Self> {
        Self::open_revision(path, which, Threads::Global, |_| Vec::new()).map(|(recorded, _)| recorded)
    }

    pub fn open_revision(
        path: &Path,
        which: Which,
        threads: Threads,
        overlays: impl FnOnce(&RecordingFile) -> Vec<Arc<RecordingSource>>,
    ) -> io::Result<(Self, Newest)> {
        let file: Arc<dyn ReadAt + Send + Sync> = Arc::new(file::PooledFile::open(path)?);
        let recording = RecordingFile::open(Arc::clone(&file))?;
        if which == Which::IntactNewest {
            file::require_intact(&recording)?;
        }
        let newest = file::newest_in(&recording)?;
        let revision = match which {
            Which::Newest | Which::IntactNewest => newest.revision,
            Which::Saved => newest.saved.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, NotSaved))?,
        };
        let (primary, known_saved) = if recording.revision() == revision && file.len().ok() == Some(revision.length) {
            let primary = Reader::source_from_file(recording, threads).map_err(|refused| refusal(refused.into()))?;
            (primary, Some(newest.saved))
        } else {
            drop(recording);
            let held: Arc<dyn ReadAt + Send + Sync> = Arc::new(Upto { file, length: revision.length });
            let primary = Reader::open_source(held, threads).map_err(|refused| refusal(refused.into()))?;
            (primary, None)
        };
        let mut recorded = Self::read_in(primary, newest.campaign.clone().unwrap_or_default(), threads, newest.damaged_roots, known_saved, overlays)?;
        if recorded.revision != revision {
            return Err(io::Error::new(io::ErrorKind::ResourceBusy, "the recording changed while it was opened"));
        }
        recorded.path = Some(path.to_path_buf());
        Ok((recorded, newest))
    }

    pub fn with_overlays(&self, added: Vec<Arc<RecordingSource>>) -> Option<Self> {
        if added.is_empty() {
            return None;
        }
        let primary = self.reader.primary_file()?;
        let stable_cache = primary.recording_file().root().forms.iter().all(|decl| !decl.derived);
        let reader = self.reader.attach_overlays(added)?;
        let lines = if stable_cache {
            self.lines.clone()
        } else {
            let mut rebuilt = BTreeMap::new();
            for run in &reader.branches().runs {
                if run.last < run.first {
                    continue;
                }
                let alone = Choices { parents: BTreeMap::from([(run.id, None)]) };
                if let Ok(line) = reader.line(BranchId::from(run.id.0), &alone) {
                    rebuilt.insert(run.id.0, line);
                }
            }
            rebuilt
        };
        Some(Self {
            reader,
            path: self.path.clone(),
            lines,
            generation: Generation::new(0),
            format: self.format,
            campaign_id: self.campaign_id.clone(),
            identity: self.identity.clone(),
            capture_mode: self.capture_mode,
            sessions: self.sessions.clone(),
            branches: self.branches.clone(),
            gaps: self.gaps.clone(),
            controls: Arc::clone(&self.controls),
            recovery_notes: self.recovery_notes.clone(),
            cursors: self.cursors.clone(),
            stops: self.stops.clone(),
            warnings: self.warnings.clone(),
            damaged_parts: self.damaged_parts,
            index: self.index.clone(),
            revision: self.revision,
            saved: self.saved,
        })
    }

    pub fn from_bytes(bytes: Vec<u8>, campaign_id: Vec<u8>) -> io::Result<Self> {
        Self::from_source(Arc::new(bytes), campaign_id)
    }

    pub fn from_source(file: Arc<dyn ReadAt + Send + Sync>, campaign_id: Vec<u8>) -> io::Result<Self> {
        let primary = Reader::open_source(file, Threads::Global).map_err(|refused| refusal(refused.into()))?;
        Self::read_in(primary, campaign_id, Threads::Global, 0, None, |_| Vec::new())
    }

    fn read_in(
        primary: Arc<RecordingSource>,
        campaign_id: Vec<u8>,
        threads: Threads,
        damaged_roots: usize,
        known_saved: Option<Option<Revision>>,
        overlays: impl FnOnce(&RecordingFile) -> Vec<Arc<RecordingSource>>,
    ) -> io::Result<Self> {
        let overlays = overlays(primary.recording_file());
        let reader = Reader::open_with_overlays(primary, overlays, Limits::ASSIGNED, threads);
        let file = reader.file().ok_or_else(|| invalid_static("the reader opened no recording file"))?;
        let revision = file.revision();
        let saved = match known_saved {
            Some(saved) => saved,
            None => file::saved_revision(file)?,
        };
        let (records, runs) = file::read_records(file)?;
        let replay_recording::records::Records { sessions, branches, mut gaps, mut controls, notes, cursors, stops } = records;
        let first = sessions.first().ok_or_else(|| invalid_static("the recording names no session"))?;
        let identity = first.identity.with_sessions_loaded(sessions.iter().map(|session| &session.identity));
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
            let line = reader.line(BranchId::from(run.id.0), &alone).map_err(|refused| refusal(refused.into()))?;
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

    pub(crate) fn gap_reason(&self, branch: BranchId, hour: Hour) -> String {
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

    fn held(&self, span: &Span, table: TableId) -> io::Result<Option<(&Line, recording::TableId)>> {
        let line = self.lines.get(&span.run.0).ok_or_else(|| invalid_static("the span names a run the reader does not hold"))?;
        let id = recording::TableId::from(table);
        Ok((replay_data::scope::records(self.capture_mode, table) && self.reader.run_holds(span.run, id)).then_some((line, id)))
    }

    pub fn hours_with_rows(&self, span: &Span, table: TableId) -> io::Result<Vec<RangeInclusive<Hour>>> {
        let Some((line, id)) = self.held(span, table)? else { return Ok(Vec::new()) };
        let mut batch = self.reader.batch(&self.generation);
        let standings = batch.standings(line, id, span.first_hour..=span.last_hour);
        let standings = batch.run(None).take(standings).map_err(refusal)?;
        let held = |run: &&recording::StandingRun| matches!(run.stood, recording::Stood::Held { standing: recording::Standing::Complete | recording::Standing::Truncated { .. }, .. });
        Ok(standings.runs.iter().filter(held).map(|run| run.first..=run.last).collect())
    }

    pub fn log_keys(&self, span: &Span, table: TableId, mut seen: impl FnMut(recording::Key)) -> io::Result<()> {
        const PAGE: u64 = 4_096;
        let Some((line, id)) = self.held(span, table)? else { return Ok(()) };
        let at = At { revision: self.reader.revision(), line: line.id, hour: span.last_hour };
        let mut next = 0;
        loop {
            let mut batch = self.reader.batch(&self.generation);
            let page = batch.log(&at, id, next..next + PAGE);
            let rows = batch.run(None).take(page).map_err(refusal)?.rows;
            let Some(last) = rows.last() else { return Ok(()) };
            next = last.row + 1;
            rows.iter().for_each(|row| seen(row.key));
        }
    }

    pub fn column_cells(&self, span: &Span, table: TableId, column: u16, mut seen: impl FnMut(&recording::Cell<'_>)) -> io::Result<()> {
        let Some((line, id)) = self.held(span, table)? else { return Ok(()) };
        let column = recording::ColumnId { table: id, field: Field::Value(column) };
        let at = |hour| At { revision: self.reader.revision(), line: line.id, hour };
        let mut pieces: Vec<(Hour, Hour)> = (span.first_hour..=span.last_hour)
            .step_by(recording_format::HOURS_A_YEAR as usize)
            .map(|first| (first, first.saturating_add(recording_format::HOURS_A_YEAR - 1).min(span.last_hour)))
            .collect();
        while let Some((first, last)) = pieces.pop() {
            let mut batch = self.reader.batch(&self.generation);
            let (start, moves) = (batch.column(&at(first), column, recording::Keys::All), batch.moves(&at(first), &at(last), column));
            let mut answers = batch.run(None);
            let start = match answers.take(start) {
                Err(Refusal::Refused { name: recording::NO_SUCH_COLUMN, .. }) => return Ok(()),
                start => start.map_err(refusal)?,
            };
            match answers.take(moves).map_err(refusal)? {
                recording::Moves::Set(moves) => {
                    start.values.iter().for_each(|(_, cell)| seen(&cell));
                    moves.iter().for_each(|(_, _, cell)| seen(cell));
                }
                recording::Moves::Whole(_) if first < last => {
                    let middle = first + (last - first) / 2;
                    pieces.extend([(middle + 1, last), (first, middle)]);
                }
                recording::Moves::Whole(_) => return Err(invalid_static("a recorded hour cannot be read on its own")),
            }
        }
        Ok(())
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
