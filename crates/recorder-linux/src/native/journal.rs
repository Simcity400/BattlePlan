use super::game::{Clock, Observer, Snapshot, Timing};
use replay_capture_spool::spool::{Record, encode_record};
use replay_columnar::envelope;
use replay_data::{
    economy::observer_projection,
    format::FormatVersion,
    identity::{CaptureMode, IdentityCodec, SessionStart},
    rows::{CombatLogObserverRow, TableId, TableRows},
};
use replay_frame::frame::{FrameInput, Metrics, READ_TIME_NOT_RECORDED, TableInput, TableView};
use replay_journal::{
    capture::Capture,
    columnar_journal::{JournalWriter, Witness},
    native_frame::FrameWriter,
    schema::schema,
};
use replay_recording::{
    branches::{BranchTracker, Gap},
    control::ControlRecord,
};
use std::{fs, io, path::Path};

pub(super) struct Journal {
    writer: JournalWriter,
    tracker: BranchTracker,
    frames: FrameWriter,
    ordinal: u32,
    session: u64,
    capture_mode: CaptureMode,
    timing: Timing,
    previous_observers: Vec<CombatLogObserverRow>,
    air_loss_sequence: u64,
    damage_sequence: u64,
    operation_sequence: u64,
    strike_sequence: u64,
    map_events: super::game::map_events::Ledger,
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
            capture_mode: start.capture_mode,
            timing: Timing::default(),
            previous_observers: Vec::new(),
            air_loss_sequence: 0,
            damage_sequence: 0,
            operation_sequence: 0,
            strike_sequence: 0,
            map_events: Default::default(),
        })
    }

    pub fn observe(&mut self, clock: &Clock, now: u64) {
        self.timing
            .observe(clock.row.hour, clock.paused, clock.row.speed, now);
    }

    pub fn commands(&mut self, observer: &Observer, until: u64) {
        observer.drain(&mut self.timing, until);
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

    pub fn append(
        &mut self,
        clock: &Clock,
        mut snapshot: Snapshot,
        qpc: u64,
        elapsed: u64,
        new_session: bool,
        observer: &Observer,
    ) -> io::Result<u64> {
        let hour = clock.row.hour;
        if new_session {
            self.tracker.world_changed();
        }
        let load_signal = Some(clock.row.play_session_started_at);
        let follows = !new_session
            && self.tracker.last_load_signal() == load_signal
            && self
                .tracker
                .last_observation()
                .is_some_and(|(_, last)| last.checked_add(1) == Some(hour));
        let continuous_clock = follows || (!new_session && self.timing.active());
        self.flush_clock(continuous_clock.then_some(qpc))?;
        let mut gaps = Vec::new();
        if let Some((branch, last)) = self.tracker.last_observation()
            && !new_session
            && self.tracker.last_load_signal() == load_signal
            && hour > last.saturating_add(1)
        {
            gaps.push(Gap {
                branch,
                first_hour: last + 1,
                last_hour: hour - 1,
                reason:
                    "Native recorder could not observe a complete hour before the game advanced"
                        .into(),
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
        if new_session {
            self.commands(observer, qpc);
        }
        let mut missed = 0;
        for gap in gaps {
            missed += u64::from(gap.last_hour.abs_diff(gap.first_hour)) + 1;
            eprintln!(
                "Missed native game hours {} through {}",
                gap.first_hour, gap.last_hour
            );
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
                self.previous_observers.clear();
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
        let active = self.timing.end_interval();
        let continuous = active && follows;
        let opening = active && new_session && new_branch;
        self.timing.market.assemble(&mut snapshot, hour, continuous);
        self.timing
            .experience
            .assemble(&mut snapshot, hour, continuous);
        self.timing.operations.assemble(
            &mut snapshot,
            hour,
            continuous,
            &mut self.operation_sequence,
        );
        self.timing
            .choices
            .assemble(&mut snapshot, branch, continuous)?;
        self.timing
            .strikes
            .assemble(&mut snapshot, hour, continuous, &mut self.strike_sequence);
        self.timing.air_losses.assemble(
            &mut snapshot,
            hour,
            continuous,
            &mut self.air_loss_sequence,
        );
        self.timing.building_damage.assemble(
            &mut snapshot,
            hour,
            continuous,
            &mut self.damage_sequence,
        );
        snapshot.apply_prune(hour, continuous, self.timing.pruned_equipment.take());
        let settlements = TableId::PeaceSettlements.index();
        frame.tables[settlements] =
            TableInput::Sampled(self.timing.settlements(continuous || opening));
        frame.metrics.table_ns[settlements] = READ_TIME_NOT_RECORDED;
        for rows in snapshot.shared_tables {
            let index = rows.table().index();
            frame.tables[index] = TableInput::SharedComplete(rows);
            frame.metrics.table_ns[index] = READ_TIME_NOT_RECORDED;
        }
        for (table, reason) in snapshot.unavailable {
            frame.tables[table.index()] = TableInput::Sampled(TableView::Unavailable {
                reason: reason.into(),
            });
        }
        for rows in snapshot.tables {
            let index = rows.table().index();
            let table = match rows {
                TableRows::CombatLogObservers(rows) => {
                    match observer_projection::project(&rows, &self.previous_observers) {
                        Ok(rows) => TableView::Complete(TableRows::CombatLogObservers(rows)),
                        Err(reason) => TableView::Unavailable {
                            reason: reason.into(),
                        },
                    }
                }
                rows => TableView::Complete(rows),
            };
            frame.tables[index] = TableInput::Sampled(table);
            frame.metrics.table_ns[index] = READ_TIME_NOT_RECORDED;
        }
        self.timing
            .power
            .assemble(&mut frame, snapshot.balances, continuous)?;
        self.timing.fuel.assemble(&mut frame, active, follows)?;
        let accounted = self.timing.land_results.assemble(
            &mut frame,
            active,
            follows,
            self.timing.attrition.disbands(),
        );
        self.map_events.assemble(
            &mut frame,
            continuous,
            opening,
            self.timing.map_events.take(),
            accounted,
            snapshot.captures_unallocated,
        );
        self.timing
            .attrition
            .assemble(&mut frame, active, follows, accounted);
        self.timing
            .naval_results
            .assemble(&mut frame, continuous, opening);
        self.timing
            .land_results
            .engagements
            .assemble(&mut frame, continuous);
        let production = self.timing.production.assemble(&mut frame, active, follows);
        frame.scope_to(self.capture_mode);
        let encoded = self.frames.hour(&frame)?;
        let sections: Vec<&[u8]> = encoded.sections().map(|(_, bytes)| bytes).collect();
        self.writer.hour(
            Some(Witness { qpc, load_signal }),
            &encoded.manifest,
            &sections,
        )?;
        self.frames.commit(encoded)?;
        self.previous_observers = match &mut frame.tables[TableId::CombatLogObservers.index()] {
            TableInput::Sampled(TableView::Complete(TableRows::CombatLogObservers(rows))) => {
                std::mem::take(rows)
            }
            _ => Vec::new(),
        };
        self.timing.production.written(production);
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
