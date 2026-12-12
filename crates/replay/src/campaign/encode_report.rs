
use replay_data::Hour;
use super::{SESSION_FACTS_FILE, SESSION_FACTS_MAGIC, live::{self, Admit, Applied, Asked, Committed, Host, LiveWriter, SESSION_FACTS, SESSION_FACTS_FORMAT}, session_facts_for};
use replay_journal::columnar_journal::{Journal, Record, Source};
use recorder_derive_framework::framework::Writers;
use replay_data::identity::{Identity, SessionStart};
use serde_json::{Map, Value, json};
use std::{
    cell::Cell,
    io,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Instant,
};

pub fn journal_start(directory: &Path, capture: u32) -> io::Result<(Vec<u8>, SessionStart)> {
    let mut journal = Journal::open_read_only(directory, capture);
    journal.start(0)?;
    match journal.record()? {
        Some(Record::Begin { identity, capture }) => Ok((
            replay_columnar::envelope::Identity::read_capture(identity)?.campaign,
            live::capture_session(capture)?,
        )),
        _ => Err(io::Error::other(format!("{}'s journal does not begin with its capture's start", directory.display()))),
    }
}

const ENCODER: &str = "journal-encode";

pub fn encoder_source(multiplied: bool, start: Option<u32>) -> String {
    let mut source = ENCODER.to_owned();
    if multiplied {
        source.push_str(" --times");
    }
    if let Some(block) = start {
        source.push_str(&format!(" --start={block}"));
    }
    source
}

pub fn open_encoded(out: &Path, capture: u32, source: &str, writers: Writers) -> io::Result<LiveWriter> {
    let cursors = match std::fs::metadata(out) {
        Ok(_) => {
            let read: std::sync::Arc<dyn recording_format::ReadAt + Send + Sync> = std::sync::Arc::new(std::fs::File::open(out)?);
            live::read_records(&recording_format::RecordingFile::open(read)?)?.0.cursors
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error),
    };
    let encoder = |held: &str| held.strip_prefix(ENCODER).is_some_and(|rest| rest.is_empty() || rest.starts_with(' '));
    if let Some(other) = cursors.iter().find(|cursor| cursor.capture == capture && cursor.source != source && encoder(&cursor.source)) {
        return Err(io::Error::other(format!(
            "{} holds capture {capture} encoded as `{}`, whose blocks a run encoding as `{source}` does not follow on from: encode into a new file",
            out.display(),
            other.source
        )));
    }
    let effective_source = cursors
        .iter()
        .rev()
        .find(|cursor| cursor.capture == capture && !encoder(&cursor.source))
        .map(|cursor| cursor.source.as_str())
        .unwrap_or(source);
    LiveWriter::open_with(out, effective_source, capture, writers)
}

pub fn session_facts_file(directory: &Path, campaign: &[u8]) -> Option<PathBuf> {
    let folder = match directory.file_name()? == "kept-journal" {
        true => directory.parent()?,
        false => directory,
    };
    let named = folder.file_name()?.as_encoded_bytes().eq_ignore_ascii_case(campaign);
    let file = folder.parent()?.join(SESSION_FACTS_FILE);
    (named && file.is_file()).then_some(file)
}

pub fn facts_pack(path: &Path, bytes: Vec<u8>, content: &Identity, session_only: bool) -> io::Result<Vec<u8>> {
    if !bytes.starts_with(SESSION_FACTS_MAGIC) {
        return match session_only {
            true => Err(io::Error::other(format!("{} is not a session's facts file", path.display()))),
            false => Ok(bytes),
        };
    }
    session_facts_for(&bytes, content)
        .map(<[u8]>::to_vec)
        .ok_or_else(|| io::Error::other(format!("{} is another content's facts", path.display())))
}

pub const NO_TABLES: &str = "The journal is not encoded without the recording's executable tables, which its recording facts hold";

pub fn tables(facts: Option<&[u8]>, out: &Path) -> io::Result<recording_facts::Scope> {
    let refused = |why: String| io::Error::other(format!("{NO_TABLES}: {why}"));
    let pack = match facts {
        Some(pack) => pack.to_vec(),
        None => carried(out)?.ok_or_else(|| refused(format!("no facts file was given or found beside the journal, and {} holds none", out.display())))?,
    };
    recording_facts::Scope::held(Arc::new(pack)).map_err(refused)
}

fn carried(out: &Path) -> io::Result<Option<Vec<u8>>> {
    let file = match std::fs::File::open(out) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let read: Arc<dyn recording_format::ReadAt + Send + Sync> = Arc::new(file);
    match recording_format::RecordingFile::open(read)?.fact(SESSION_FACTS)? {
        None => Ok(None),
        Some((SESSION_FACTS_FORMAT, pack)) => Ok(Some(pack)),
        Some((format, _)) => Err(io::Error::other(format!("{NO_TABLES}: {} holds its facts in format {format}, which this build does not read", out.display()))),
    }
}

pub struct Everything {
    pub facts: Option<Vec<u8>>,
    pub revisions: u64,
    pub committed: bool,
    pub blocks: u64,
    pub pace: Option<(f64, u64)>,
    pub hours: u64,
    pub paced: Option<Instant>,
    pub taken: Rc<Cell<u64>>,
    pub last: Option<Hour>,
}

impl Everything {
    pub fn new(facts: Option<Vec<u8>>, pace: Option<(f64, u64)>) -> Self {
        Self { facts, revisions: 0, committed: false, blocks: 0, pace, hours: 0, paced: None, taken: Rc::default(), last: None }
    }
}

impl Host for Everything {
    fn admit(&mut self, _: &Asked) -> Admit {
        Admit::Write
    }

    fn saves(&mut self) -> bool {
        true
    }

    fn facts(&mut self, _: &Identity) -> Option<Vec<u8>> {
        self.facts.take()
    }

    fn hour(&mut self, applied: &Applied<'_>) {
        engine_allocation::labels::at_hour(i64::from(applied.hour) + 1);
        self.hours += 1;
        if self.hours == 1 {
            engine_allocation::labels::phase("block");
        }
        self.taken.set(self.hours);
        self.last = Some(applied.hour);
        let Some((rate, from)) = self.pace else { return };
        if self.hours < from {
            return;
        }
        let started = *self.paced.get_or_insert_with(Instant::now);
        let due = std::time::Duration::from_secs_f64((self.hours - from) as f64 / rate);
        if let Some(wait) = due.checked_sub(started.elapsed()) {
            std::thread::sleep(wait);
        }
    }

    fn committed(&mut self, committed: &Committed) {
        self.revisions += 1;
        self.committed = true;
        self.blocks += u64::from(committed.hours > 0);
    }
}

pub fn sample_memory() -> io::Result<()> {
    if !engine_allocation::labels::ENABLED {
        return Ok(());
    }
    std::thread::Builder::new().name("memory sampler".into()).spawn(|| {
        loop {
            engine_allocation::labels::sample_os();
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    })?;
    Ok(())
}

const TABLE_LINE_BYTES: usize = 64 << 10;

pub fn revision_line(writer: &LiveWriter, revision: u64, hours: u64, started: Instant) -> Map<String, Value> {
    let parts: Map<String, Value> = writer.held_parts().into_iter().map(|(name, bytes)| (name, json!(bytes))).collect();
    let by_table = writer.store().bytes().1;
    let name = |table: usize| format!("{:?}", replay_data::rows::TableId::ALL[table]);
    let key_index: Map<String, Value> =
        by_table.iter().enumerate().filter(|(_, bytes)| bytes.index > 0).map(|(table, bytes)| (name(table), json!([bytes.index, bytes.live_rows]))).collect();
    let tables: Map<String, Value> = by_table
        .iter()
        .enumerate()
        .filter(|(_, bytes)| bytes.total() > TABLE_LINE_BYTES)
        .map(|(table, bytes)| {
            let held = json!({ "total": bytes.total(), "cells": bytes.columns.numbers, "lists": bytes.columns.list_spans + bytes.columns.list_items,
                "bits": bytes.columns.bits + bytes.live, "keys": bytes.keys, "index": bytes.index, "other": bytes.views + bytes.last_complete, "live_rows": bytes.live_rows });
            (name(table), held)
        })
        .collect();
    let blobs: Map<String, Value> = writer.writer_blobs().unwrap_or_default().into_iter().map(|(writer, bytes)| (writer.to_owned(), json!(bytes))).collect();
    let resume = writer.resume_bytes().map(|bytes| json!({ "recorder_tables": bytes.tables, "recorder_live_writer": bytes.caller, "forms": bytes.forms }));
    let writer_memory = writer.writer_memory_bytes().map(|wm| json!({
        "total": wm.total(),
        "keys_ordinals": wm.keys_ordinals,
        "states_numbers": wm.states_numbers,
        "bytes_arena": wm.bytes_arena,
        "open_epochs": wm.open_epochs,
        "pending": wm.pending,
        "log_tables": wm.log_tables,
        "top_tables": wm.top_tables,
    }));
    let Value::Object(line) = json!({ "resume_entry_bytes": resume, "writer_memory": writer_memory, "writer_blobs": blobs, "revision": revision, "hours": hours, "seconds": started.elapsed().as_secs_f64(), "held": parts,
        "key_index": key_index, "tables": tables
    }) else {
        unreachable!("an object")
    };
    line
}

pub fn stopped_after(block: Option<u64>, blocks: u64, hours: u64) -> bool {
    if !block.is_some_and(|block| blocks == block + 1) {
        return false;
    }
    eprintln!("{}", json!({ "stopped_after_block": block, "hours": hours }));
    true
}

pub fn unwritten_line(writer: &LiveWriter) -> Value {
    let unwritten: Map<String, Value> = writer
        .store()
        .unwritten()
        .iter()
        .enumerate()
        .filter(|(_, count)| **count > 0)
        .map(|(table, &count)| (format!("{:?}", replay_data::rows::TableId::ALL[table]), json!(count)))
        .collect();
    json!({ "inserted_cells_not_given": unwritten })
}

pub fn written(writer: &LiveWriter, out: &Path, revisions: u64, hours_written: u64, started: Instant, timed: bool) -> io::Result<Map<String, Value>> {
    let hours = hours_written.max(1) as f64;
    let ms = |duration: std::time::Duration| duration.as_secs_f64() * 1e3 / hours;
    let spent = writer.spent();
    let Value::Object(line) = json!({
        "out": out.display().to_string(),
        "bytes": std::fs::metadata(out)?.len(),
        "revisions": revisions,
        "hours": hours_written,
        "wall_s": started.elapsed().as_secs_f64(),
        "time_split_ms_per_game_hour": {
            "reading_the_journal": ms(spent.journal),
            "applying_to_the_store": ms(spent.store),
            "writers": ms(spent.writers),
            "transposing_and_writing": ms(spent.ending),
        },
        "timed": timed,
        "writers_us_per_hour": writer.derive_ns() as f64 / 1e3 / hours,
        "writer_ns": writer.writer_spent().into_iter().map(|(name, ns)| (name.to_owned(), json!(ns))).collect::<Map<_, _>>(),
    }) else {
        unreachable!("an object")
    };
    Ok(line)
}

pub fn report_phases() {
    for (at, phase) in engine_allocation::labels::phases().iter().enumerate() {
        let os = phase.os_at_peak.map(|os| json!({ "working": os.working, "commit": os.commit, "peak_working": os.peak_working }));
        let summary = json!({ "block": at.checked_sub(1), "first_hour": at == 0, "phase_peak": phase.tracked_peak, "hour_at_peak": phase.hour_at_peak,
            "os_peak_working": phase.os_peak_working, "os_peak_commit": phase.os_peak_commit, "os_at_peak": os });
        let mut labels: Vec<_> = phase.labels.iter().filter(|charge| charge.at_peak.abs() > 1 << 20 || charge.peak > 1 << 20).collect();
        labels.sort_by_key(|charge| std::cmp::Reverse(charge.at_peak));
        let held: Vec<Value> = labels
            .iter()
            .map(|charge| json!({ "owner": charge.owner, "kind": charge.kind.name(), "at_peak": charge.at_peak, "peak": charge.peak, "end": charge.end }))
            .collect();
        eprintln!("{}", json!({ "phase": summary, "phase_peak": phase.tracked_peak, "os_at_peak": os, "labels": held }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn journal_encode_refuses_by_name_when_no_recording_facts_hold_the_executable_tables() {
        let out = std::env::temp_dir().join(format!("journal-encode-no-recording-{}.battleplan", std::process::id()));
        let refused = |facts: Option<&[u8]>| tables(facts, &out).err().map(|error| error.to_string()).expect("encoding without the tables is refused");
        let none = refused(None);
        assert!(none.starts_with(NO_TABLES) && none.contains("holds none"), "{none}");
        let unreadable = refused(Some(b"not a pack"));
        assert!(unreadable.starts_with(NO_TABLES) && unreadable.contains("cannot be read"), "{unreadable}");
    }
}
