use std::io;

use recording_format::{CloseRules, Codec, FileWriter, Hour, RecordingFile, Revision, RunId, RunStart, Sink};
use replay_columnar::store::Store;
use replay_data::BranchId;

use crate::forms::{FormTables, Forms, HourIn, RunBegin};
use crate::spec::Recorded;
use crate::transpose::Transposer;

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
}

pub struct HourWriter<S: Sink> {
    file: FileWriter<S>,
    forms: Box<dyn Forms>,
    settings: Settings,
    open: Option<Open>,
    committed_hour: Hour,
    committed_length: u64,
}

fn invalid(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

#[derive(Debug, PartialEq, Eq)]
struct Resume {
    open: Option<(RunId, BranchId)>,
    forms: Vec<u8>,
    caller: Vec<u8>,
}

fn put_blob(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    out.extend_from_slice(bytes);
}

impl Resume {
    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(32 + self.forms.len() + self.caller.len());
        out.extend_from_slice(&RESUME_FORMAT.to_le_bytes());
        match self.open {
            None => out.push(0),
            Some((run, branch)) => {
                out.push(1);
                out.extend_from_slice(&run.0.to_le_bytes());
                out.extend_from_slice(&branch.to_le_bytes());
            }
        }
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
        let forms = cursor.blob()?;
        let caller = cursor.blob()?;
        if cursor.at != raw.len() {
            return Err(invalid("the recorder's resume entry holds bytes past its end"));
        }
        Ok(Resume { open, forms, caller })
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

impl<S: Sink> HourWriter<S> {
    pub fn create(sink: S, settings: Settings, forms: Box<dyn Forms>) -> io::Result<HourWriter<S>> {
        let file = FileWriter::create(sink)?.with_codec(settings.codec).with_rules(settings.rules);
        let committed_length = file.sink().len();
        Ok(HourWriter { file, forms, settings, open: None, committed_hour: 0, committed_length })
    }

    pub fn resume(sink: S, file: &RecordingFile, settings: Settings, mut forms: Box<dyn Forms>, store: Option<&Store>) -> io::Result<(HourWriter<S>, Vec<u8>)> {
        let mut writer = FileWriter::resume(sink, file, settings.codec, settings.rules)?;
        let raw = file.named(RESUME)?.ok_or_else(|| invalid("the recording's last revision holds no resume entry for the recorder"))?;
        let resume = Resume::decode(&raw)?;
        forms.load(&resume.forms, file)?;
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
                let transposer = match store {
                    Some(store) => {
                        let run_writer = writer.run(run).ok_or_else(|| invalid("the taken-up writer lost its run"))?;
                        Some(Transposer::resumed(run_writer, &settings.tables, store)?)
                    }
                    None => None,
                };
                committed_hour = through;
                Some(Open { at: OpenRun { run, branch, first, next: through + 1 }, transposer })
            }
        };
        let committed_length = writer.sink().len();
        Ok((HourWriter { file: writer, forms, settings, open, committed_hour, committed_length }, resume.caller))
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
        self.open.as_ref().map(|open| open.at)
    }

    pub fn catch_up(&mut self, store: &Store) -> io::Result<()> {
        let open = self.open.as_mut().ok_or_else(|| invalid("no run under way waits for the recorder's tables"))?;
        if open.transposer.is_some() {
            return Err(invalid("the run under way already holds the recorder's tables"));
        }
        let run_writer = self.file.run(open.at.run).ok_or_else(|| invalid("the run under way is not open"))?;
        open.transposer = Some(Transposer::resumed(run_writer, &self.settings.tables, store)?);
        Ok(())
    }

    pub fn begin_run(&mut self, run: RunId, branch: BranchId, start: RunStart, committed: Option<&RecordingFile>) -> io::Result<()> {
        if let Some(open) = &self.open {
            return Err(invalid(format!("run {} begins while run {} is under way", run.0, open.at.run.0)));
        }
        let first = start.first;
        let held = start.clone();
        self.file.begin_run(run, start)?;
        let (registry, run_writer) = self.file.run_with_forms(run).ok_or_else(|| invalid("the run just begun is not open"))?;
        let transposer = Transposer::declare(run_writer, &self.settings.tables);
        let begin = RunBegin { run, branch, start: &held, committed };
        self.forms.begin_run(&begin, &mut FormTables::new(registry, run_writer))?;
        self.open = Some(Open { at: OpenRun { run, branch, first, next: first }, transposer: Some(transposer) });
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
        open.transposer.as_mut().ok_or_else(|| invalid("a run taken up writes no hour before it catches up with the recorder's tables"))?.hour(store, run_writer)?;
        let input = HourIn { run: at.run, branch: at.branch, hour, first: hour == at.first, store };
        self.forms.hour(&input, &mut FormTables::new(registry, run_writer))?;
        self.file.end_hour(at.run, hour)?;
        open.at.next = hour + 1;
        Ok(())
    }

    pub fn due(&self) -> bool {
        let Some(open) = &self.open else { return false };
        let ended = open.at.next - 1;
        ended - self.committed_hour >= self.settings.cadence.hours || self.file.sink().len() - self.committed_length >= self.settings.cadence.bytes
    }

    fn resume_entry(&self, caller: &[u8]) -> io::Result<Vec<u8>> {
        let open = self.open.as_ref().map(|open| (open.at.run, open.at.branch));
        Ok(Resume { open, forms: self.forms.save()?, caller: caller.to_vec() }.encode())
    }

    pub fn commit(&mut self, caller: &[u8]) -> io::Result<Revision> {
        let entry = self.resume_entry(caller)?;
        self.file.named(RESUME, &entry)?;
        let revision = self.file.commit()?;
        self.committed_hour = self.open.as_ref().map_or(self.committed_hour, |open| open.at.next - 1);
        self.committed_length = self.file.sink().len();
        Ok(revision)
    }

    pub fn finish_run(&mut self, caller: &[u8]) -> io::Result<Revision> {
        let open = self.open.as_ref().ok_or_else(|| invalid("no run is under way to finish"))?;
        let at = open.at;
        let (registry, run_writer) = self.file.run_with_forms(at.run).ok_or_else(|| invalid("the run under way is not open"))?;
        self.forms.end_run(at.next - 1, &mut FormTables::new(registry, run_writer))?;
        self.open = None;
        let entry = self.resume_entry(caller)?;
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
            Resume { open: None, forms: Vec::new(), caller: Vec::new() },
            Resume { open: Some((RunId(3), u64::MAX - 7)), forms: vec![1, 2, 3], caller: b"records".to_vec() },
        ] {
            assert_eq!(Resume::decode(&entry.encode()).expect("a whole entry"), entry);
        }
        let cut = Resume { open: Some((RunId(1), 9)), forms: vec![7; 20], caller: vec![1] }.encode();
        for end in 0..cut.len() {
            assert!(Resume::decode(&cut[..end]).is_err(), "an entry cut at byte {end} is refused");
        }
    }
}
