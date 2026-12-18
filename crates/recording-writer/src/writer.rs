use std::io;

use engine_allocation::Arena;
use recording_format::{CloseRules, Codec, FileWriter, Hour, RecordingFile, Revision, RunId, RunStart, Sink};
use replay_columnar::store::Store;
use replay_data::BranchId;

use crate::forms::{BatchTarget, FormTables, Forms, HourIn, RunBegin};
use crate::spec::Recorded;
use crate::marks::{HourTimings, Marks};
use crate::rebuild::rebuild_store;
use crate::texts::TEXTS;
use crate::transpose::{NotContinued, STRINGS, Transposer};

pub const RESUME: &str = "recorder.resume";

const RESUME_FORMAT: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cadence {
    pub hours: Hour,
    pub bytes: u64,
}

impl Cadence {
    pub const RECORDING: Cadence = Cadence { hours: 24, bytes: 4 << 20 };
}

const TIGHT_MEMORY_ENTER_BYTES: usize = 200 << 20;
const TIGHT_MEMORY_EXIT_BYTES: usize = 160 << 20;
const TIGHT_CADENCE_HOURS: Hour = 168;
const TIGHT_CADENCE_BYTES: u64 = 48 << 20;
const TIGHT_TRIM_HOURS: Hour = 48;
const TIGHT_TRIM_BYTES: u64 = 24 << 20;
const DEFAULT_BATCH_HOURS: Hour = 168;

#[derive(Clone, Debug)]
pub struct Settings {
    pub codec: Codec,
    pub rules: CloseRules,
    pub cadence: Cadence,
    pub tables: Vec<Recorded>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenRun {
    pub run: RunId,
    pub branch: BranchId,
    pub first: Hour,
    pub next: Hour,
}

struct Open {
    at: OpenRun,
    forms_through: Hour,
    inline_tables: Vec<u32>,
    transposer: Option<Transposer>,
    marks: Option<Marks>,
    tables: Vec<u8>,
}

fn inline_tables(transposer: &Transposer, marks: &Marks, forms: &dyn Forms) -> Vec<u32> {
    let mut tables = forms.inline_tables();
    tables.reserve(4);
    tables.extend(transposer.inline_tables());
    tables.extend(marks.inline_tables());
    tables
}

struct Retiring {
    at: OpenRun,
    tables: Vec<u8>,
    forms: Vec<u8>,
}

#[derive(Debug)]
pub enum Rebuilt {
    Continues,
    Retires(NotContinued),
}

struct FileBatchTarget<'a, S: Sink>(&'a mut FileWriter<S>);

impl<S: Sink> BatchTarget for FileBatchTarget<'_, S> {
    fn begin_lanes(&mut self, run: RunId) -> io::Result<std::sync::Arc<std::sync::Mutex<recording_format::LexiconWriter>>> {
        self.0.begin_lanes(run)
    }

    fn checkout_lane(
        &mut self,
        run: RunId,
        indices: &[u32],
        shared_lex: std::sync::Arc<std::sync::Mutex<recording_format::LexiconWriter>>,
    ) -> io::Result<recording_format::TableLane> {
        self.0.checkout_lane(run, indices, shared_lex)
    }

    fn checkin_lane(&mut self, run: RunId, through: Hour, lane: recording_format::TableLane) -> io::Result<()> {
        self.0.checkin_lane(run, through, lane)
    }

    fn end_lanes(&mut self, run: RunId, shared_lex: std::sync::Arc<std::sync::Mutex<recording_format::LexiconWriter>>) -> io::Result<()> {
        self.0.end_lanes(run, shared_lex)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResumeBytes {
    pub tables: u64,
    pub caller: u64,
    pub forms: u64,
}

pub struct HourWriter<S: Sink> {
    resume_bytes: ResumeBytes,
    file: FileWriter<S>,
    forms: Box<dyn Forms>,
    forms_refused: Option<(String, Vec<u8>)>,
    settings: Settings,
    open: Option<Open>,
    retiring: Option<Retiring>,
    committed_hour: Hour,
    committed_length: u64,
    trimmed_hour: Hour,
    trimmed_length: u64,
    tight_memory: bool,
    finalizing: bool,
    batch_hours: Hour,
}

fn invalid(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

#[derive(Debug, PartialEq, Eq)]
struct Resume {
    open: Option<(RunId, BranchId)>,
    tables: Vec<u8>,
    forms: Vec<u8>,
    caller: Vec<u8>,
}

fn put_blob(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    out.extend_from_slice(bytes);
}

impl Resume {
    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(40 + self.tables.len() + self.forms.len() + self.caller.len());
        out.extend_from_slice(&RESUME_FORMAT.to_le_bytes());
        match self.open {
            None => out.push(0),
            Some((run, branch)) => {
                out.push(1);
                out.extend_from_slice(&run.0.to_le_bytes());
                out.extend_from_slice(&branch.to_le_bytes());
            }
        }
        put_blob(&mut out, &self.tables);
        put_blob(&mut out, &self.forms);
        put_blob(&mut out, &self.caller);
        out
    }

    fn decode(raw: &[u8]) -> io::Result<Resume> {
        let mut cursor = Cursor { raw, at: 0 };
        let format = cursor.u32()?;
        if format != RESUME_FORMAT {
            return Err(invalid(format!("the recorder's resume entry is of format {format}; this build takes up format {RESUME_FORMAT}")));
        }
        let open = match cursor.take(1)?[0] {
            0 => None,
            _ => Some((RunId(cursor.u32()?), cursor.u64()?)),
        };
        let tables = cursor.blob()?;
        let forms = cursor.blob()?;
        let caller = cursor.blob()?;
        if cursor.at != raw.len() {
            return Err(invalid("the recorder's resume entry holds bytes past its end"));
        }
        Ok(Resume { open, tables, forms, caller })
    }
}

struct Cursor<'r> {
    raw: &'r [u8],
    at: usize,
}

impl<'r> Cursor<'r> {
    fn take(&mut self, count: usize) -> io::Result<&'r [u8]> {
        let end = self.at.checked_add(count).filter(|&end| end <= self.raw.len()).ok_or_else(|| invalid("the recorder's resume entry ends early"))?;
        let bytes = &self.raw[self.at..end];
        self.at = end;
        Ok(bytes)
    }

    fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().expect("four bytes")))
    }

    fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().expect("eight bytes")))
    }

    fn blob(&mut self) -> io::Result<Vec<u8>> {
        let length = usize::try_from(self.u64()?).map_err(|_| invalid("the recorder's resume entry names a blob past memory"))?;
        Ok(self.take(length)?.to_vec())
    }
}

pub fn caller_state(file: &RecordingFile) -> io::Result<Option<Vec<u8>>> {
    let Some(raw) = file.named(RESUME)? else { return Ok(None) };
    Ok(Some(Resume::decode(&raw)?.caller))
}

pub fn forms_state(file: &RecordingFile) -> io::Result<Option<Vec<u8>>> {
    let Some(raw) = file.named(RESUME)? else { return Ok(None) };
    Ok(Some(Resume::decode(&raw)?.forms))
}

pub fn encode_closed_resume(caller: &[u8]) -> Vec<u8> {
    Resume { open: None, tables: Vec::new(), forms: Vec::new(), caller: caller.to_vec() }.encode()
}

impl<S: Sink> HourWriter<S> {
    pub fn create(sink: S, settings: Settings, forms: Box<dyn Forms>) -> io::Result<HourWriter<S>> {
        let file = FileWriter::create(sink)?.with_codec(settings.codec).with_rules(settings.rules);
        let committed_length = file.sink().len();
        Ok(HourWriter { resume_bytes: ResumeBytes::default(), file, forms, forms_refused: None, settings, open: None, retiring: None, committed_hour: 0, committed_length, trimmed_hour: 0, trimmed_length: committed_length, tight_memory: false, finalizing: false, batch_hours: DEFAULT_BATCH_HOURS })
    }

    pub fn resume(sink: S, file: &RecordingFile, settings: Settings, mut forms: Box<dyn Forms>) -> io::Result<(HourWriter<S>, Vec<u8>)> {
        let writer = FileWriter::resume(sink, file, settings.codec, settings.rules)?;
        let raw = file.named(RESUME)?.ok_or_else(|| invalid("the recording's last revision holds no resume entry for the recorder"))?;
        let resume = Resume::decode(&raw)?;
        drop(raw);
        let forms_refused = match forms.load(&resume.forms, file) {
            Ok(()) => None,
            Err(why) if resume.open.is_some() => Some((why.to_string(), resume.forms)),
            Err(why) => return Err(why),
        };
        let mut committed_hour = 0;
        let open = match resume.open {
            None => {
                if !file.root().open.is_empty() {
                    return Err(invalid("the recording holds a run under way that its resume entry does not name"));
                }
                None
            }
            Some((run, branch)) => {
                let held = file.root().open.iter().find(|held| held.run == run).ok_or_else(|| invalid(format!("the resume entry names run {}, which is not under way", run.0)))?;
                if file.root().open.len() != 1 {
                    return Err(invalid("the recording holds more than one run under way"));
                }
                let (first, through) = (held.first, held.through);
                committed_hour = through;
                Some(Open {
                    at: OpenRun { run, branch, first, next: through + 1 },
                    forms_through: through,
                    inline_tables: Vec::new(),
                    transposer: None,
                    marks: None,
                    tables: resume.tables,
                })
            }
        };
        let committed_length = writer.sink().len();
        Ok((HourWriter { resume_bytes: ResumeBytes::default(), file: writer, forms, forms_refused, settings, open, retiring: None, committed_hour, committed_length, trimmed_hour: committed_hour, trimmed_length: committed_length, tight_memory: false, finalizing: false, batch_hours: DEFAULT_BATCH_HOURS }, resume.caller))
    }

    pub fn file(&mut self) -> &mut FileWriter<S> {
        &mut self.file
    }

    pub fn sink(&self) -> &S {
        self.file.sink()
    }

    pub fn into_sink(self) -> S {
        self.file.into_sink()
    }

    pub fn open_run(&self) -> Option<OpenRun> {
        self.open.as_ref().map(|open| open.at).or_else(|| self.retiring.as_ref().map(|retiring| retiring.at))
    }

    pub fn renew_forms(&mut self, forms: Box<dyn Forms>) -> io::Result<()> {
        if self.open.is_some() {
            return Err(invalid("the forms are renewed only between runs"));
        }
        self.forms = forms;
        Ok(())
    }

    pub fn rebuild(&mut self, file: &RecordingFile, store: &mut Store, pins: &mut dyn FnMut(&mut Store) -> io::Result<()>) -> io::Result<Rebuilt> {
        let open = self.open.as_mut().ok_or_else(|| invalid("no run under way waits for the recorder's tables"))?;
        if open.transposer.is_some() {
            return Err(invalid("the run under way already holds the recorder's tables"));
        }
        let (mut registry, run_writer) = self.file.run_with_forms(open.at.run).ok_or_else(|| invalid("the run under way is not open"))?;
        for recorded in &self.settings.tables {
            if run_writer.declared(recorded.spec.table).is_some_and(|held| *held != recorded.spec) {
                return Err(io::Error::new(io::ErrorKind::InvalidData, NotContinued::Table(recorded.spec.table)));
            }
        }
        let apart = rebuild_store(file, open.at.run, store, &self.settings.tables, &open.tables, pins)?;
        if let Some((why, forms)) = self.forms_refused.take() {
            let Open { at, tables, .. } = self.open.take().expect("the run under way");
            self.retiring = Some(Retiring { at, tables, forms });
            return Ok(Rebuilt::Retires(NotContinued::Forms(why)));
        }
        let transposer = Transposer::resumed(&mut registry, run_writer, &self.settings.tables, store, apart)?;
        let mut marks = Marks::declare(&mut registry, run_writer, &self.settings.tables);
        marks.recount(store);
        open.inline_tables = inline_tables(&transposer, &marks, &*self.forms);
        open.transposer = Some(transposer);
        open.marks = Some(marks);
        open.tables = Vec::new();
        let _ = self.file.trim_keys(open.at.run);
        Ok(Rebuilt::Continues)
    }

    pub fn begin_run(&mut self, run: RunId, branch: BranchId, start: RunStart, committed: Option<&RecordingFile>) -> io::Result<()> {
        if let Some(open) = &self.open {
            return Err(invalid(format!("run {} begins while run {} is under way", run.0, open.at.run.0)));
        }
        if let Some(retiring) = &self.retiring {
            if (branch, start.first) != (retiring.at.branch, retiring.at.next) {
                return Err(invalid(format!("run {} retires at hour {}, so the run after it continues its branch from there", retiring.at.run.0, retiring.at.next)));
            }
            let drop_tables = self.file.find_carry_tables(retiring.at.run, &[STRINGS, TEXTS]);
            self.file.close_run_dropping(retiring.at.run, &drop_tables)?;
            self.retiring = None;
        }
        let first = start.first;
        let held = start.clone();
        self.file.begin_run(run, start)?;
        let (mut registry, run_writer) = self.file.run_with_forms(run).ok_or_else(|| invalid("the run just begun is not open"))?;
        let transposer = Transposer::declare(&mut registry, run_writer, &self.settings.tables)?;
        let marks = Marks::declare(&mut registry, run_writer, &self.settings.tables);
        let begin = RunBegin { run, branch, start: &held, committed };
        self.forms.begin_run(&begin, &mut FormTables::new(registry, run_writer))?;
        self.open = Some(Open {
            at: OpenRun { run, branch, first, next: first },
            forms_through: first - 1,
            inline_tables: inline_tables(&transposer, &marks, &*self.forms),
            transposer: Some(transposer),
            marks: Some(marks),
            tables: Vec::new(),
        });
        self.committed_hour = first - 1;
        self.trimmed_hour = first - 1;
        self.trimmed_length = self.file.sink().len();
        Ok(())
    }

    pub fn refresh_memory_pressure(&mut self) {
        let Some((working, commit)) = engine_allocation::process_memory_bytes() else {
            return;
        };
        let used = working.max(commit);
        let next = if self.tight_memory {
            used >= TIGHT_MEMORY_EXIT_BYTES
        } else {
            used >= TIGHT_MEMORY_ENTER_BYTES
        };
        if next != self.tight_memory {
            self.tight_memory = next;
            self.file.set_tight_memory(next);
        }
    }

    pub fn tight_memory(&self) -> bool {
        self.tight_memory
    }

    pub fn set_batch_hours(&mut self, hours: Hour) {
        self.batch_hours = hours.max(1);
    }

    pub fn set_finalizing(&mut self, finalizing: bool) {
        self.finalizing = finalizing;
        self.forms.set_finalizing(finalizing);
    }

    fn batched(&self) -> bool {
        self.file.has_disk_reader() && self.forms.supports_batch()
    }

    pub fn flush_forms_batch(&mut self) -> io::Result<()> {
        if !self.batched() {
            return Ok(());
        }
        let Some(open) = self.open.as_ref() else {
            return Ok(());
        };
        let through = open.at.next - 1;
        if through <= open.forms_through {
            return Ok(());
        }
        let from = open.forms_through + 1;
        let run = open.at.run;
        let branch = open.at.branch;
        let run_first = open.at.first;
        let Some((recorded_dir, recorded_file)) = self.file.flush_recorded_for_read(run, from, through)? else {
            return Ok(());
        };
        if !self.finalizing {
            engine_allocation::collect_now();
        }
        {
            let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("fold_batch"), engine_allocation::labels::Kind::Seal);
            let mut target = FileBatchTarget(&mut self.file);
            self.forms.fold_batch(run, branch, from, through, run_first, &recorded_dir, &recorded_file, &mut target)?;
        }
        drop(recorded_dir);
        drop(recorded_file);
        self.file.mark_ended(run, through)?;
        if let Some(open) = self.open.as_mut() {
            open.forms_through = through;
        }
        if !self.finalizing {
            let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("forms_shed"), engine_allocation::labels::Kind::Seal);
            self.forms.shed(false, &engine_allocation::collect_now);
            engine_allocation::collect_now();
        }
        Ok(())
    }

    pub fn hour(&mut self, store: &Store, hour: Hour) -> io::Result<()> {
        if self.hour_deferred_batch(store, hour)? {
            self.flush_forms_batch()?;
        }
        Ok(())
    }

    pub fn hour_deferred_batch(&mut self, store: &Store, hour: Hour) -> io::Result<bool> {
        let open = self.open.as_mut().ok_or_else(|| invalid("an hour is written with no run under way"))?;
        if hour != open.at.next {
            return Err(invalid(format!("hour {hour} is written where hour {} is next", open.at.next)));
        }
        let at = open.at;
        let check_period = if self.tight_memory { 24 } else { 48 };
        if hour == at.first || (hour - at.first) % check_period == 0 {
            self.refresh_memory_pressure();
        }
        let batched = self.batched();
        let open = self.open.as_mut().expect("open run checked");
        {
            let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("transposer"), engine_allocation::labels::Kind::Seal);
            open.transposer
                .as_mut()
                .ok_or_else(|| invalid("a run taken up writes no hour before the recorder's tables are rebuilt"))?
                .hour_streaming(store, &mut self.file, at.run, hour)?;
        }
        let run_writer = self.file.run(at.run).ok_or_else(|| invalid("the run under way is not open"))?;
        {
            let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("marks"), engine_allocation::labels::Kind::Seal);
            open.marks.as_mut().ok_or_else(|| invalid("a run taken up writes no hour before the recorder's tables are rebuilt"))?.hour(store, run_writer, hour)?;
        }
        let mut batch_due = false;
        if batched {
            {
                let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("hour_inline"), engine_allocation::labels::Kind::Operator);
                let (registry, run_writer) = self.file.run_with_forms(at.run).ok_or_else(|| invalid("the run under way is not open"))?;
                let input = HourIn { run: at.run, branch: at.branch, hour, first: hour == at.first, store };
                self.forms.hour_inline(&input, &mut FormTables::new(registry, run_writer))?;
            }
            {
                let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("file_writer"), engine_allocation::labels::Kind::Seal);
                self.file.end_recorded_and_inline_hour(at.run, hour, &open.inline_tables)?;
            }
            let open = self.open.as_mut().expect("open run checked");
            open.at.next = hour + 1;
            let buffered = hour - open.forms_through;
            if buffered >= self.batch_hours {
                batch_due = true;
            }
        } else if self.forms.is_noop() {
            {
                let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("file_writer"), engine_allocation::labels::Kind::Seal);
                self.file.end_hour(at.run, hour)?;
            }
            let open = self.open.as_mut().expect("open run checked");
            open.at.next = hour + 1;
        } else {
            {
                let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("file_writer"), engine_allocation::labels::Kind::Seal);
                self.file.settle_written_before_forms(at.run, hour)?;
            }
            if hour == at.first {
                engine_allocation::collect_now();
            }
            let (registry, run_writer) = self.file.run_with_forms(at.run).ok_or_else(|| invalid("the run under way is not open"))?;
            let input = HourIn { run: at.run, branch: at.branch, hour, first: hour == at.first, store };
            self.forms.hour(&input, &mut FormTables::new(registry, run_writer))?;
            {
                let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("file_writer"), engine_allocation::labels::Kind::Seal);
                self.file.end_hour(at.run, hour)?;
            }
            let open = self.open.as_mut().expect("open run checked");
            open.at.next = hour + 1;
        }
        if hour == at.first {
            engine_allocation::collect_now();
            self.refresh_memory_pressure();
        }
        Ok(batch_due)
    }

    pub fn timed(&mut self, timings: HourTimings) {
        if let Some(marks) = self.open.as_mut().and_then(|open| open.marks.as_mut()) {
            marks.timed(timings);
        }
    }

    pub fn set_cadence(&mut self, cadence: Cadence) {
        self.settings.cadence = cadence;
    }

    pub fn set_parallel_compression(&mut self, parallel: bool) {
        self.file.set_parallel_compression(parallel);
    }

    pub fn facts_floor(&self) -> u64 {
        self.file.facts_floor()
    }

    pub fn due(&self) -> bool {
        let Some(open) = &self.open else { return false };
        let ended = open.at.next - 1;
        let (hours, bytes) = if self.tight_memory && !self.finalizing {
            (self.settings.cadence.hours.min(TIGHT_CADENCE_HOURS), self.settings.cadence.bytes.min(TIGHT_CADENCE_BYTES))
        } else {
            (self.settings.cadence.hours, self.settings.cadence.bytes)
        };
        ended - self.committed_hour >= hours || self.file.sink().len() - self.committed_length >= bytes
    }

    pub fn due_trim(&self) -> bool {
        if !self.tight_memory || self.finalizing {
            return false;
        }
        let Some(open) = &self.open else { return false };
        let ended = open.at.next - 1;
        ended - self.trimmed_hour >= TIGHT_TRIM_HOURS || self.file.sink().len() - self.trimmed_length >= TIGHT_TRIM_BYTES
    }

    pub fn resume_bytes(&self) -> ResumeBytes {
        self.resume_bytes
    }

    pub fn flush_deferred(&mut self) -> io::Result<()> {
        self.refresh_memory_pressure();
        let batched = self.batched();
        if let Some(open) = &self.open {
            let run = open.at.run;
            let ended = open.at.next - 1;
            if batched {
                self.file.trim_deferred_recorded(run, ended, &open.inline_tables)?;
            } else if self.tight_memory {
                self.file.trim_deferred(run)?;
                self.forms.shed(false, &|| engine_allocation::collect_now());
            } else {
                self.file.flush_open_runs(run, 128 << 10)?;
            }
            engine_allocation::collect_now();
            self.trimmed_hour = ended;
            self.trimmed_length = self.file.sink().len();
        }
        Ok(())
    }

    pub fn shed_forms(&mut self, evict_idle: bool, collect: &(dyn Fn() + Sync)) {
        self.forms.shed(evict_idle, collect);
        engine_allocation::collect_now();
    }

    pub fn drop_forms(&mut self) {
        self.forms = Box::new(crate::forms::NoForms);
        engine_allocation::collect_now();
    }

    pub fn writer_memory_bytes(&self) -> recording_format::writer::WriterMemoryBytes {
        self.file.memory_bytes()
    }

    fn write_resume_entry(&mut self, store: Option<&Store>, caller: &[u8]) -> io::Result<()> {
        let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("write_resume"), engine_allocation::labels::Kind::Seal);
        if let (None, Some(retiring)) = (&self.open, &self.retiring) {
            let (tables, forms) = (retiring.tables.clone(), retiring.forms.clone());
            self.resume_bytes = ResumeBytes { tables: tables.len() as u64, caller: caller.len() as u64, forms: forms.len() as u64 };
            let entry = Resume { open: Some((retiring.at.run, retiring.at.branch)), tables, forms, caller: caller.to_vec() }.encode();
            return self.file.named(RESUME, &entry);
        }
        let scratch = Arena::new();
        let _g = scratch.enter();
        let open = self.open.as_ref().map(|open| (open.at.run, open.at.branch));
        let tables = match (self.open.as_ref(), store) {
            (Some(Open { transposer: Some(transposer), .. }), Some(store)) => transposer.extras(store),
            (Some(Open { transposer: None, tables, .. }), _) => tables.clone(),
            (Some(_), None) => return Err(invalid("a revision of a run under way holds the recorder's tables")),
            (None, _) => Vec::new(),
        };
        let forms_ref = &*self.forms;
        let tables_len = tables.len() as u64;
        let caller_len = caller.len() as u64;
        let mut forms_len = 0u64;
        let forms_est = usize::try_from(self.resume_bytes.forms).unwrap_or(0);
        self.file.named_with(RESUME, |out| {
            out.reserve(40 + tables.len() + caller.len() + forms_est);
            out.extend_from_slice(&RESUME_FORMAT.to_le_bytes());
            match open {
                None => out.push(0),
                Some((run, branch)) => {
                    out.push(1);
                    out.extend_from_slice(&run.0.to_le_bytes());
                    out.extend_from_slice(&branch.to_le_bytes());
                }
            }
            put_blob(out, &tables);
            drop(tables);
            let len_at = out.len();
            out.extend_from_slice(&0u64.to_le_bytes());
            let body_at = out.len();
            forms_ref.save_into(out)?;
            let flen = (out.len() - body_at) as u64;
            out[len_at..len_at + 8].copy_from_slice(&flen.to_le_bytes());
            forms_len = flen;
            put_blob(out, caller);
            Ok(())
        })?;
        self.resume_bytes = ResumeBytes { tables: tables_len, caller: caller_len, forms: forms_len };
        Ok(())
    }

    pub fn commit(&mut self, store: Option<&Store>, caller: &[u8]) -> io::Result<Revision> {
        self.refresh_memory_pressure();
        self.flush_forms_batch()?;
        if let Some(open) = &self.open
            && !self.batched()
            && self.tight_memory
        {
            let run = open.at.run;
            self.file.flush_open_runs(run, 0)?;
            engine_allocation::collect_now();
        }
        self.write_resume_entry(store, caller)?;
        let revision = self.file.commit()?;
        engine_allocation::collect_now();
        self.committed_hour = self.open.as_ref().map_or(self.committed_hour, |open| open.at.next - 1);
        self.committed_length = self.file.sink().len();
        self.trimmed_hour = self.committed_hour;
        self.trimmed_length = self.committed_length;
        Ok(revision)
    }

    pub(crate) fn rebased(&mut self) {
        self.committed_length = self.file.sink().len();
        self.trimmed_length = self.committed_length;
    }

    pub fn finish_run(&mut self, caller: &[u8]) -> io::Result<Revision> {
        self.finish_run_inner(caller, false)
    }

    pub fn finish_run_final(&mut self, caller: &[u8]) -> io::Result<Revision> {
        self.finish_run_inner(caller, true)
    }

    fn finish_run_drop_tables(&self, run: RunId) -> Vec<u32> {
        let mut drop_tables = self.file.find_carry_tables(run, &[STRINGS, TEXTS]);
        #[cfg(not(test))]
        if std::env::var_os("BATTLEPLAN_KEEP_ORACLE_TABLES").is_none() {
            use replay_data::rows::TableId as T;
            const DERIVE_CONSUMED_RAW: &[T] = &[
                T::FuelDemandParts,
                T::EquipmentDestruction,
                T::LandDivisionDamage,
                T::LandCombatResults,
                T::CountryPowerChanges,
                T::ConstructionLineOutput,
                T::CountryExperienceGains,
                T::CountryPowerDailyCosts,
                T::CountryStabilityLines,
                T::CountryPowerDaily,
            ];
            drop_tables.extend(self.file.find_recorded_tables(run, DERIVE_CONSUMED_RAW));
        }
        drop_tables
    }

    fn finish_run_inner(&mut self, caller: &[u8], drop_forms: bool) -> io::Result<Revision> {
        if self.open.is_none()
            && let Some(retiring) = self.retiring.take()
        {
            self.write_resume_entry(None, caller)?;
            let drop_tables = self.finish_run_drop_tables(retiring.at.run);
            let revision = self.file.finish_run_dropping(retiring.at.run, &drop_tables)?;
            self.committed_length = self.file.sink().len();
            self.trimmed_length = self.committed_length;
            return Ok(revision);
        }
        self.flush_forms_batch()?;
        let open = self.open.as_ref().ok_or_else(|| invalid("no run is under way to finish"))?;
        let at = open.at;
        {
            let (registry, run_writer) = self.file.run_with_forms(at.run).ok_or_else(|| invalid("the run under way is not open"))?;
            self.forms.end_run(at.next - 1, &mut FormTables::new(registry, run_writer))?;
        }
        self.open = None;
        self.write_resume_entry(None, caller)?;
        if drop_forms {
            self.forms = Box::new(crate::forms::NoForms);
            engine_allocation::collect_now();
        }
        let drop_tables = self.finish_run_drop_tables(at.run);
        let revision = self.file.finish_run_dropping(at.run, &drop_tables)?;
        engine_allocation::collect_now();
        self.committed_length = self.file.sink().len();
        self.trimmed_length = self.committed_length;
        Ok(revision)
    }
}

#[cfg(test)]
mod tests {
    use super::Resume;
    use recording_format::RunId;

    #[test]
    fn a_resume_entry_reads_back_as_written() {
        for entry in [
            Resume { open: None, tables: Vec::new(), forms: Vec::new(), caller: Vec::new() },
            Resume { open: Some((RunId(3), u64::MAX - 7)), tables: vec![4, 0, 0, 0], forms: vec![1, 2, 3], caller: b"records".to_vec() },
        ] {
            assert_eq!(Resume::decode(&entry.encode()).expect("a whole entry"), entry);
        }
        let cut = Resume { open: Some((RunId(1), 9)), tables: vec![2; 9], forms: vec![7; 20], caller: vec![1] }.encode();
        for end in 0..cut.len() {
            assert!(Resume::decode(&cut[..end]).is_err(), "an entry cut at byte {end} is refused");
        }
    }
}
