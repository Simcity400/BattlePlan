use replay_data::{BranchId, Hour, format::FormatVersion, identity::IdentityCodec};
use replay_recording::{capture::Capture, schema::schema, control::ControlRecord};
use replay_journal::{columnar_journal::{JournalWriter, Source, Witness}, native_frame::FrameWriter};
use replay_frame::frame::{DecodedFrame, FrameDecoder, FrameInput, TableInput, TableView};
use replay_capture_spool::spool::{Record, Recovery, encode_record};
use recorder_derive_framework::framework::Writers;
use replay_columnar::envelope::{self, UNIT_ORDINALS};
use std::{io, path::Path, sync::Arc};

pub fn record(path: &Path, writers: Writers, campaign_id: &[u8], segments: &[Vec<Record>]) -> io::Result<()> {
    recorded(path, writers, campaign_id, segments, &mut Given(None))
}

pub fn record_with_facts(path: &Path, writers: Writers, campaign_id: &[u8], segments: &[Vec<Record>], facts: Vec<u8>) -> io::Result<()> {
    recorded(path, writers, campaign_id, segments, &mut Given(Some(facts)))
}

fn recorded(path: &Path, writers: Writers, campaign_id: &[u8], segments: &[Vec<Record>], host: &mut dyn super::live::Host) -> io::Result<()> {
    let journal = path.with_extension("journal");
    let _ = std::fs::remove_dir_all(&journal);
    write_journal(&journal, 0, campaign_id, segments, true)?;
    let mut writer = super::live::LiveWriter::open_with(path, "fixture", 0, writers)?;
    let mut source = replay_journal::columnar_journal::Journal::open(&journal, 0);
    source.start(writer.segments())?;
    let progress = writer.advance(&mut source, host, &|| false)?;
    drop(source);
    drop(writer);
    std::fs::remove_dir_all(&journal)?;
    match progress {
        super::live::Progress::Finished => Ok(()),
        other => Err(io::Error::other(format!("the fixture's journal was not written to its end: {other:?}"))),
    }
}

struct Given(Option<Vec<u8>>);

impl super::live::Host for Given {
    fn admit(&mut self, _: &super::live::Asked) -> super::live::Admit {
        super::live::Admit::Write
    }

    fn saves(&mut self) -> bool {
        true
    }

    fn facts(&mut self, _: &replay_data::identity::Identity) -> Option<Vec<u8>> {
        self.0.clone()
    }
}

pub fn record_compacted_while_open(path: &Path, writers: Writers, campaign_id: &[u8], segments: &[Vec<Record>], facts: Option<Vec<u8>>, opened_after: usize, opened: &mut dyn FnMut()) -> io::Result<Vec<super::live::Compaction>> {
    use super::live::{CODEC, Cycles, Kept, LiveWriter, Progress, Timing};
    let journal = path.with_extension("journal");
    let _ = std::fs::remove_dir_all(&journal);
    write_journal(&journal, 0, campaign_id, segments, true)?;
    let mut host = Given(facts);
    let mut writer = LiveWriter::open_compacting(path, "fixture", 0, writers, Cycles::new(CODEC).timed(Timing::Inline), Kept::Through(None))?;
    let mut source = replay_journal::columnar_journal::Journal::open(&journal, 0);
    source.start(writer.segments())?;
    let taken = std::cell::Cell::new(0_usize);
    let paused = writer.advance(&mut source, &mut host, &|| {
        taken.set(taken.get() + 1);
        taken.get() >= opened_after
    })?;
    if paused != Progress::Paused {
        return Err(io::Error::other(format!("the fixture's journal ended before the recording was opened: {paused:?}")));
    }
    opened();
    let progress = writer.advance(&mut source, &mut host, &|| false)?;
    let compactions = writer.compactions();
    drop(source);
    drop(writer);
    std::fs::remove_dir_all(&journal)?;
    match progress {
        Progress::Finished => Ok(compactions),
        other => Err(io::Error::other(format!("the fixture's journal was not written to its end: {other:?}"))),
    }
}

pub struct Written {
    recorded: super::recorded::Recorded,
    bytes: Vec<u8>,
}

impl Written {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn into_recorded(self) -> super::recorded::Recorded {
        self.recorded
    }

    pub fn into_history(self) -> io::Result<super::CampaignHistory> {
        self.recorded.into_history()
    }

    pub fn write_atomic(&self, path: &Path) -> io::Result<()> {
        let temporary = path.with_extension("write.tmp");
        std::fs::write(&temporary, &self.bytes)?;
        std::fs::rename(&temporary, path)
    }
}

impl std::ops::Deref for Written {
    type Target = super::recorded::Recorded;

    fn deref(&self) -> &Self::Target {
        &self.recorded
    }
}

pub fn written(writers: Writers, campaign_id: Vec<u8>, segments: &[Vec<Record>]) -> io::Result<Written> {
    static MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let made = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let folder = std::env::temp_dir().join(format!("battleplan-recorded-{}-{made}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder)?;
    let path = folder.join("recording.battleplan");
    let bytes = record(&path, writers, &campaign_id, segments).and_then(|()| std::fs::read(&path));
    let _ = std::fs::remove_dir_all(&folder);
    let bytes = bytes?;
    Ok(Written { recorded: super::recorded::Recorded::from_bytes(bytes.clone(), campaign_id)?, bytes })
}

pub fn written_recovered(writers: Writers, campaign_id: Vec<u8>, segments: &[(u32, Recovery<Record>)]) -> io::Result<Written> {
    let mut ordered: Vec<_> = segments.iter().collect();
    ordered.sort_unstable_by_key(|(number, _)| *number);
    let records: Vec<Vec<Record>> = ordered.into_iter().map(|(_, recovery)| recovery.records.clone()).collect();
    written(writers, campaign_id, &records)
}

impl super::recorded::Recorded {
    pub fn from_records(writers: Writers, campaign_id: Vec<u8>, segments: &[Vec<Record>]) -> io::Result<Self> {
        written(writers, campaign_id, segments).map(Written::into_recorded)
    }

    pub fn from_recovered(writers: Writers, campaign_id: Vec<u8>, segments: &[(u32, Recovery<Record>)]) -> io::Result<Self> {
        written_recovered(writers, campaign_id, segments).map(Written::into_recorded)
    }
}

pub fn write_journal(
    directory: &Path,
    capture: u32,
    campaign_id: &[u8],
    segments: &[Vec<Record>],
    finish: bool,
) -> io::Result<()> {
    write_journal_with(directory, capture, campaign_id, segments, finish, UNIT_ORDINALS)
}

#[cfg(test)]
pub fn write_journal_every(
    directory: &Path,
    capture: u32,
    campaign_id: &[u8],
    segments: &[Vec<Record>],
    finish: bool,
    unit_ordinals: u32,
) -> io::Result<()> {
    write_journal_with(directory, capture, campaign_id, segments, finish, unit_ordinals)
}

fn write_journal_with(
    directory: &Path,
    capture: u32,
    campaign_id: &[u8],
    segments: &[Vec<Record>],
    finish: bool,
    unit_ordinals: u32,
) -> io::Result<()> {
    let first = segments.iter().flatten().find_map(|record| match record {
        Record::SessionStart(session) => Some(session),
        _ => None,
    }).ok_or_else(|| io::Error::other("a recording holds a session"))?;
    let mut content = Vec::new();
    first.identity.encode(&mut content)?;
    let identity = envelope::Identity {
        schema: envelope::schema_digest(&schema()?),
        campaign: campaign_id.to_vec(),
        content,
        capture_mode: first.capture_mode.byte(),
    };
    let mut session = Vec::new();
    first.encode(&mut session)?;
    let begun = Capture {
        campaign_id: campaign_id.to_vec(),
        content: identity.content.clone(),
        capture_mode: identity.capture_mode,
        sessions: vec![session],
        run_sessions: Vec::new(),
        stop: None,
        format: FormatVersion::CURRENT.version(),
        journaled: 0,
        controls: Vec::new(),
    };
    std::fs::create_dir_all(directory)?;
    let mut journal = JournalWriter::create(directory, capture, &identity.chain_bytes()?, &begun)?;
    let mut run: Option<(FrameWriter, BranchId, Hour, u32)> = None;
    let mut controls = Vec::new();
    for segment in segments {
        let mut decoder = FrameDecoder::new();
        let mut witnesses: std::collections::BTreeMap<Hour, std::collections::VecDeque<Witness>> = Default::default();
        for record in segment {
            if let Record::Control(ControlRecord::ClockWitness {
                qpc, hour, load_signal, ..
            }) = record
            {
                witnesses.entry(*hour).or_default().push_back(Witness {
                    qpc: *qpc,
                    load_signal: *load_signal,
                });
            }
        }
        for record in segment {
            let frame = match record {
                Record::SessionStart(_) => {
                    decoder = FrameDecoder::new();
                    continue;
                }
                Record::Control(ControlRecord::ClockWitness { .. }) => continue,
                Record::Frame(frame) => frame,
                _ => {
                    if matches!(record, Record::BranchStart(_)) {
                        decoder = FrameDecoder::new();
                    }
                    controls.push(encode_record(record)?);
                    continue;
                }
            };
            journal.controls(&controls)?;
            controls.clear();
            let decoded = decoder.advance(frame)?.clone();
            let continues = run
                .as_ref()
                .is_some_and(|(_, branch, next, _)| *branch == decoded.branch && *next == decoded.hour);
            if !continues {
                let epoch = match &run {
                    None => envelope::epoch::START,
                    Some((_, branch, ..)) if *branch != decoded.branch => envelope::epoch::BRANCH,
                    Some(_) => envelope::epoch::GAP,
                };
                let _ = journal.next_segment()?;
                journal.run(decoded.branch, epoch, decoded.hour)?;
                run = Some((FrameWriter::new()?, decoded.branch, decoded.hour, 0));
            }
            let (writer, _, next, ordinal) = run.as_mut().expect("a run under way");
            let hour = writer.hour(&input_of(&decoded))?;
            let sections: Vec<&[u8]> = hour.sections().map(|(_, bytes)| bytes).collect();
            let witness = witnesses.get_mut(&decoded.hour).and_then(std::collections::VecDeque::pop_front);
            journal.hour(witness, &hour.manifest, &sections)?;
            writer.commit(hour)?;
            *next = decoded.hour + 1;
            *ordinal += 1;
            if *ordinal % unit_ordinals == 0 {
                let _ = journal.next_segment()?;
            }
        }
    }
    journal.controls(&controls)?;
    if finish {
        journal.finish(None)?;
    }
    Ok(())
}

fn input_of(decoded: &DecodedFrame) -> FrameInput {
    FrameInput {
        branch: decoded.branch,
        hour: decoded.hour,
        tables: std::array::from_fn(|index| match &*decoded.tables[index] {
            TableView::Complete(rows) => TableInput::SharedComplete(Arc::new(rows.clone())),
            view => TableInput::Sampled(view.clone()),
        }),
        metrics: decoded.metrics.stored(),
    }
}
