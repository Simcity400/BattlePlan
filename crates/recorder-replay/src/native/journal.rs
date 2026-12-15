use super::game::{Clock, Snapshot};
use replay_capture_spool::spool::{Record, encode_record};
use replay_columnar::envelope;
use replay_data::{
    format::FormatVersion,
    identity::{IdentityCodec, SessionStart},
};
use replay_frame::{
    branches::{BranchTracker, Gap},
    frame::{FrameInput, Metrics, READ_TIME_NOT_RECORDED, TableInput, TableView},
};
use replay_journal::{
    columnar_journal::{JournalWriter, Witness},
    native_frame::FrameWriter,
};
use replay_recording::{
    capture::Capture,
    command_packet::{Batch, Packet, SPEEDS, Span},
    control::ControlRecord,
    schema::schema,
};
use std::{fs, io, path::Path};

pub(super) struct Journal {
    writer: JournalWriter,
    tracker: BranchTracker,
    frames: FrameWriter,
    ordinal: u32,
    session: u64,
    timing: Timing,
}

#[derive(Default)]
struct Timing {
    ordinal: u64,
    batch: Batch,
    interrupted: bool,
}

impl Timing {
    fn observe(&mut self, hour: i32, paused: Option<bool>, speed: i32, now: u64) {
        let Some(paused) = paused else {
            self.interrupted = true;
            return;
        };
        let speed = SPEEDS.contains(&speed).then_some(speed);
        if !self.interrupted
            && let Some(last) = self.batch.spans.last_mut()
        {
            last.to_qpc = now;
            if last.paused == paused && last.speed == speed {
                return;
            }
        }
        self.interrupted = false;
        self.batch.spans.push(Span {
            from_qpc: now,
            to_qpc: now,
            // Sampled time cannot certify that all intervening player orders were observed.
            complete: false,
            hour,
            paused,
            speed,
        });
    }

    fn packet(&mut self, session: u64, branch: u64, until: Option<u64>) -> io::Result<Option<Packet>> {
        let Some(last) = self.batch.spans.last_mut() else {
            return Ok(None);
        };
        if !self.interrupted
            && let Some(end) = until
        {
            last.to_qpc = end;
        }
        let end = last.to_qpc;
        let start = self.batch.spans[0].from_qpc;
        let packet = Packet::pack(branch, session, branch, self.ordinal, start, end, 0, &self.batch)?;
        self.batch.spans.clear();
        self.ordinal += 1;
        Ok(Some(packet))
    }
}

impl Journal {
    pub fn create(root: &Path, start: &SessionStart, campaign: &[u8]) -> io::Result<Self> {
        let name = std::str::from_utf8(campaign).map_err(io::Error::other)?;
        let directory = root.join(name);
        fs::create_dir(&directory)?;
        let mut content = Vec::new();
        start.identity.encode(&mut content)?;
        let identity = envelope::Identity {
            schema: envelope::schema_digest(&schema()?),
            campaign: campaign.to_vec(),
            content,
            capture_mode: start.capture_mode.byte(),
        };
        let mut session = Vec::new();
        start.encode(&mut session)?;
        let capture = Capture {
            campaign_id: campaign.to_vec(),
            content: identity.content.clone(),
            capture_mode: identity.capture_mode,
            sessions: vec![session],
            run_sessions: Vec::new(),
            stop: None,
            format: FormatVersion::CURRENT.version(),
            journaled: 0,
            controls: Vec::new(),
        };
        let writer = JournalWriter::create(&directory, 0, &identity.chain_bytes()?, &capture)?;
        let mut tracker = BranchTracker::new();
        tracker.begin_session(start.id)?;
        Ok(Self {
            writer,
            tracker,
            frames: FrameWriter::new()?,
            ordinal: 0,
            session: start.id,
            timing: Timing::default(),
        })
    }

    pub fn observe(&mut self, clock: &Clock, now: u64) {
        self.timing.observe(clock.row.hour, clock.paused, clock.row.speed, now);
    }

    fn flush_clock(&mut self, until: Option<u64>) -> io::Result<()> {
        if let Some(branch) = self.tracker.current_branch()
            && let Some(packet) = self.timing.packet(self.session, branch, until)?
        {
            let record = Record::Control(ControlRecord::PlayerCommands {
                session: self.session,
                packet: Box::new(packet),
            });
            self.writer.controls(&[encode_record(&record)?])?;
        }
        Ok(())
    }

    fn end_segment(&mut self) -> io::Result<()> {
        if let Some(file) = self.writer.next_segment()? {
            file.sync_data()?;
        }
        Ok(())
    }

    pub fn append(&mut self, clock: &Clock, snapshot: Snapshot, qpc: u64, elapsed: u64) -> io::Result<u64> {
        let hour = clock.row.hour;
        let load_signal = Some(clock.row.play_session_started_at);
        let follows = self.tracker.last_load_signal() == load_signal
            && self
                .tracker
                .last_observation()
                .is_some_and(|(_, last)| last.checked_add(1) == Some(hour));
        self.flush_clock(follows.then_some(qpc))?;
        let mut gaps = Vec::new();
        if let Some((branch, last)) = self.tracker.last_observation()
            && self.tracker.last_load_signal() == load_signal
            && hour > last.saturating_add(1)
        {
            gaps.push(Gap {
                branch,
                first_hour: last + 1,
                last_hour: hour - 1,
                reason: "Native recorder could not observe a complete hour before the game advanced".into(),
            });
        }
        let observation = self.tracker.observe(Some(hour), hour, load_signal, &gaps)?;
        let branch = observation.branch;
        let mut controls = Vec::new();
        let new_branch = observation.start.is_some();
        if let Some(start) = observation.start {
            self.timing = Timing::default();
            controls.push(encode_record(&Record::BranchStart(start))?);
        }
        let mut missed = 0;
        for gap in gaps {
            missed += u64::from(gap.last_hour.abs_diff(gap.first_hour)) + 1;
            eprintln!("Missed native game hours {} through {}", gap.first_hour, gap.last_hour);
            controls.push(encode_record(&Record::Gap(gap))?);
        }
        if !controls.is_empty() {
            self.writer.controls(&controls)?;
            self.end_segment()?;
            let epoch = if self.ordinal == 0 {
                envelope::epoch::START
            } else if new_branch {
                envelope::epoch::BRANCH
            } else {
                envelope::epoch::GAP
            };
            self.writer.run(branch, epoch, hour)?;
            if self.ordinal != 0 {
                self.frames = FrameWriter::new()?;
            }
            self.ordinal = 0;
        }
        let mut frame = FrameInput {
            branch,
            hour,
            tables: std::array::from_fn(|_| {
                TableInput::Sampled(TableView::Unavailable {
                    reason: "This table is unavailable in the native Linux collector".to_owned(),
                })
            }),
            metrics: Metrics {
                total_ns: elapsed,
                ..Metrics::default()
            },
        };
        for (table, reason) in snapshot.unavailable {
            frame.tables[table.index()] = TableInput::Sampled(TableView::Unavailable { reason: reason.into() });
        }
        for rows in snapshot.tables {
            let index = rows.table().index();
            frame.tables[index] = TableInput::Sampled(TableView::Complete(rows));
            frame.metrics.table_ns[index] = READ_TIME_NOT_RECORDED;
        }
        let encoded = self.frames.hour(&frame)?;
        let sections: Vec<&[u8]> = encoded.sections().map(|(_, bytes)| bytes).collect();
        self.writer
            .hour(Some(Witness { qpc, load_signal }), &encoded.manifest, &sections)?;
        self.frames.commit(encoded)?;
        self.tracker.record_hour(branch, hour)?;
        self.observe(clock, qpc);
        self.ordinal += 1;
        if self.ordinal.is_multiple_of(envelope::UNIT_ORDINALS) {
            self.end_segment()?;
        }
        Ok(missed)
    }

    pub fn finish(mut self) -> io::Result<()> {
        self.flush_clock(None)?;
        self.writer.finish(None)
    }
}

#[test]
fn recorder_oracle_native_clock_keeps_pause_speed_and_interruptions_without_inventing_orders() {
    let mut time = Timing::default();
    time.observe(3, Some(true), 1, 10);
    time.observe(3, Some(false), 1, 20);
    time.observe(3, Some(false), 2, 25);
    time.observe(3, Some(false), 2, 30);
    time.observe(3, None, 2, 40);
    time.observe(3, Some(true), 2, 50);
    let packet = time.packet(6, 7, Some(60)).unwrap().unwrap();
    let batch = packet.unpack().unwrap();
    assert!(batch.events.is_empty() && batch.actors.is_empty() && batch.kinds.is_empty());
    assert!(batch.spans.iter().all(|s| !s.complete && s.hour == 3));
    let changes = replay_capture_spool::commands::clock_changes(&batch.spans, &batch.clock).unwrap();
    assert_eq!(changes.len(), 2);
    assert!(!changes[0].paused);
    assert_eq!(changes[1].speed, Some(2));
    assert!(changes.iter().all(|c| !c.complete && c.by.is_none()));
    assert_eq!((batch.spans[2].to_qpc, batch.spans[3].from_qpc), (30, 50));
    time.observe(4, Some(true), 2, 60);
    time.observe(4, Some(true), 2, 100);
    let final_packet = time.packet(6, 7, None).unwrap().unwrap();
    assert_eq!(
        (final_packet.ordinal, final_packet.from_qpc, final_packet.to_qpc),
        (1, 60, 100)
    );
}
