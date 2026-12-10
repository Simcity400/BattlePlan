use std::io;

use recording_format::{CloseRules, Codec, FileWriter, Hour, RecordingFile, Revision, RunId, RunStart, Sink};
use replay_columnar::store::Store;
use replay_data::BranchId;

use crate::forms::{FormTables, Forms, HourIn, RunBegin};
use crate::spec::Recorded;
use crate::marks::{HourTimings, Marks};
use crate::rebuild::rebuild_store;
use crate::transpose::{NotContinued, Transposer};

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
    transposer: Option<Transposer>,
    marks: Option<Marks>,
    tables: Vec<u8>,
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
        Ok(HourWriter { resume_bytes: ResumeBytes::default(), file, forms, forms_refused: None, settings, open: None, retiring: None, committed_hour: 0, committed_length })
    }

    pub fn resume(sink: S, file: &RecordingFile, settings: Settings, mut forms: Box<dyn Forms>) -> io::Result<(HourWriter<S>, Vec<u8>)> {
        let writer = FileWriter::resume(sink, file, settings.codec, settings.rules)?;
        let raw = file.named(RESUME)?.ok_or_else(|| invalid("the recording's last revision holds no resume entry for the recorder"))?;
        let resume = Resume::decode(&raw)?;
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
                Some(Open { at: OpenRun { run, branch, first, next: through + 1 }, transposer: None, marks: None, tables: resume.tables })
            }
        };
        let committed_length = writer.sink().len();
        Ok((HourWriter { resume_bytes: ResumeBytes::default(), file: writer, forms, forms_refused, settings, open, retiring: None, committed_hour, committed_length }, resume.caller))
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
        open.transposer = Some(Transposer::resumed(&mut registry, run_writer, &self.settings.tables, store, apart)?);
        let mut marks = Marks::declare(&mut registry, run_writer, &self.settings.tables);
        marks.recount(store);
        open.marks = Some(marks);
        open.tables = Vec::new();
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
            self.file.close_run(retiring.at.run)?;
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
        self.open = Some(Open { at: OpenRun { run, branch, first, next: first }, transposer: Some(transposer), marks: Some(marks), tables: Vec::new() });
        self.committed_hour = first - 1;
        Ok(())
    }

    pub fn hour(&mut self, store: &Store, hour: Hour) -> io::Result<()> {
        let open = self.open.as_mut().ok_or_else(|| invalid("an hour is written with no run under way"))?;
        if hour != open.at.next {
            return Err(invalid(format!("hour {hour} is written where hour {} is next", open.at.next)));
        }
        let at = open.at;
        let (registry, run_writer) = self.file.run_with_forms(at.run).ok_or_else(|| invalid("the run under way is not open"))?;
        open.transposer.as_mut().ok_or_else(|| invalid("a run taken up writes no hour before the recorder's tables are rebuilt"))?.hour(store, run_writer, hour)?;
        open.marks.as_mut().ok_or_else(|| invalid("a run taken up writes no hour before the recorder's tables are rebuilt"))?.hour(store, run_writer, hour)?;
        let input = HourIn { run: at.run, branch: at.branch, hour, first: hour == at.first, store };
        self.forms.hour(&input, &mut FormTables::new(registry, run_writer))?;
        self.file.end_hour(at.run, hour)?;
        open.at.next = hour + 1;
        Ok(())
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
        ended - self.committed_hour >= self.settings.cadence.hours || self.file.sink().len() - self.committed_length >= self.settings.cadence.bytes
    }

    pub fn resume_bytes(&self) -> ResumeBytes {
        self.resume_bytes
    }

    fn resume_entry(&mut self, store: Option<&Store>, caller: &[u8]) -> io::Result<Vec<u8>> {
        if let (None, Some(retiring)) = (&self.open, &self.retiring) {
            let (tables, forms) = (retiring.tables.clone(), retiring.forms.clone());
            self.resume_bytes = ResumeBytes { tables: tables.len() as u64, caller: caller.len() as u64, forms: forms.len() as u64 };
            return Ok(Resume { open: Some((retiring.at.run, retiring.at.branch)), tables, forms, caller: caller.to_vec() }.encode());
        }
        let open = self.open.as_ref().map(|open| (open.at.run, open.at.branch));
        let tables = match (self.open.as_ref(), store) {
            (Some(Open { transposer: Some(transposer), .. }), Some(store)) => transposer.extras(store),
            (Some(Open { transposer: None, tables, .. }), _) => tables.clone(),
            (Some(_), None) => return Err(invalid("a revision of a run under way holds the recorder's tables")),
            (None, _) => Vec::new(),
        };
        let forms = self.forms.save()?;
        self.resume_bytes = ResumeBytes { tables: tables.len() as u64, caller: caller.len() as u64, forms: forms.len() as u64 };
        Ok(Resume { open, tables, forms, caller: caller.to_vec() }.encode())
    }

    pub fn commit(&mut self, store: Option<&Store>, caller: &[u8]) -> io::Result<Revision> {
        let entry = self.resume_entry(store, caller)?;
        self.file.named(RESUME, &entry)?;
        let revision = self.file.commit()?;
        self.committed_hour = self.open.as_ref().map_or(self.committed_hour, |open| open.at.next - 1);
        self.committed_length = self.file.sink().len();
        Ok(revision)
    }

    pub(crate) fn rebased(&mut self) {
        self.committed_length = self.file.sink().len();
    }

    pub fn finish_run(&mut self, caller: &[u8]) -> io::Result<Revision> {
        if self.open.is_none()
            && let Some(retiring) = self.retiring.take()
        {
            let entry = self.resume_entry(None, caller)?;
            self.file.named(RESUME, &entry)?;
            let revision = self.file.finish_run(retiring.at.run)?;
            self.committed_length = self.file.sink().len();
            return Ok(revision);
        }
        let open = self.open.as_ref().ok_or_else(|| invalid("no run is under way to finish"))?;
        let at = open.at;
        let (registry, run_writer) = self.file.run_with_forms(at.run).ok_or_else(|| invalid("the run under way is not open"))?;
        self.forms.end_run(at.next - 1, &mut FormTables::new(registry, run_writer))?;
        self.open = None;
        let entry = self.resume_entry(None, caller)?;
        self.file.named(RESUME, &entry)?;
        let revision = self.file.finish_run(at.run)?;
        self.committed_length = self.file.sink().len();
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
