use crate::spooling::campaign_name;
use replay::campaign::recorded::{Cell, Recorded, Scalar, Span};
use replay_files::recording_files;
use replay_data::Hour;
use replay_data::rows::{TableId, TableRows, tables};
use replay_frame::frame::TableView;
use replay_data::codec::invalid;
use replay_recording::identity::{Identity, SessionStart};
use replay_recording::branches::BranchTracker;
use std::{
    collections::{BTreeMap, BTreeSet, btree_map},
    fs::{self, File, OpenOptions},
    io,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
};

struct Prepared {
    campaign_id: Vec<u8>,
    identity: Identity,
    previous_session: Option<SessionStart>,
    tracker: BranchTracker,
    politics_epoch: u64,
    completion_sequence: u64,
    naval_result_sequence: u64,
    event_ledger_sequences: [Option<u64>; 4],
    event_feed_sequence: Option<u64>,
    event_feed_generation: Option<u64>,
    event_feed_counts: replay_data::event_feed_rows::EventFeedCounts,
    map_events: (u64, u64),
    lease: Option<File>,
}

#[derive(Default)]
pub struct PreparedCampaigns {
    directory: PathBuf,
    entries: BTreeMap<String, Result<Prepared, String>>,
    completion_sequence: u64,
    naval_result_sequence: u64,
    event_ledger_sequences: [Option<u64>; 4],
    event_feed_sequence: Option<u64>,
    event_feed_generation: Option<u64>,
    event_feed_counts: replay_data::event_feed_rows::EventFeedCounts,
    map_events: (u64, u64),
    without_history: BTreeSet<String>,
}

impl PreparedCampaigns {
    pub fn without_history(&mut self, id: &str) {
        let key = id.to_ascii_lowercase();
        self.entries.remove(&key);
        self.without_history.insert(key);
    }

    pub fn load(
        directory: &Path,
        session: &SessionStart,
        mut progress: impl FnMut(&str) -> io::Result<()>,
    ) -> io::Result<Self> {
        replay::campaign::recorded::read_on_the_calling_thread();
        let mut paths = recordings(directory)?;
        let mut entries = BTreeMap::new();
        for (campaign, unsaved) in recording_files::unsaved_recordings(directory)? {
            let id = campaign_name(&campaign)?;
            let saved = paths
                .iter()
                .position(|(saved, _)| saved.eq_ignore_ascii_case(&id));
            match (unsaved, saved) {
                (Ok(path), Some(saved)) => paths[saved].1 = path,
                (Ok(path), None) => {
                    engine_allocation::reserve(&mut paths, 1)?;
                    paths.push((id, path));
                }
                (Err(reason), _) => {
                    paths.retain(|(saved, _)| !saved.eq_ignore_ascii_case(&id));
                    entries.insert(id, Err(reason));
                }
            }
        }
        paths.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let mut completion_sequence = 0;
        let mut naval_result_sequence = 0;
        let mut event_ledger_sequences = [None; 4];
        let mut event_feed_sequence = None;
        let mut event_feed_generation = None;
        let mut event_feed_counts = replay_data::event_feed_rows::EventFeedCounts::default();
        let mut map_events = (0, 0);
        for (id, path) in paths {
            let deadline = Instant::now() + Duration::from_secs(2);
            let prepared = loop {
                progress(&id)?;
                match Self::read(&path, &id, session)
                    .map_err(engine_allocation::allocation_error)
                {
                    Err(error)
                        if matches!(error.raw_os_error(), Some(5 | 32 | 33))
                            && Instant::now() < deadline =>
                    {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    Err(error) if error.kind() == io::ErrorKind::OutOfMemory => return Err(error),
                    result => break result.map_err(|error| format!("{}: {error}", path.display())),
                }
            };
            if let Ok(prepared) = &prepared {
                completion_sequence = completion_sequence.max(prepared.completion_sequence);
                map_events = (
                    map_events.0.max(prepared.map_events.0),
                    map_events.1.max(prepared.map_events.1),
                );
                naval_result_sequence = naval_result_sequence.max(prepared.naval_result_sequence);
                event_feed_sequence = event_feed_sequence.max(prepared.event_feed_sequence);
                event_feed_generation = event_feed_generation.max(prepared.event_feed_generation);
                merge_event_counts(&mut event_feed_counts, prepared.event_feed_counts);
                for (maximum, prior) in event_ledger_sequences
                    .iter_mut()
                    .zip(prepared.event_ledger_sequences)
                {
                    *maximum = (*maximum).max(prior);
                }
            }
            match entries.entry(id.to_ascii_lowercase()) {
                btree_map::Entry::Occupied(mut entry) => {
                    let _ = entry.insert(Err(
                        "the replay folder holds more than one recording of this campaign".into(),
                    ));
                }
                btree_map::Entry::Vacant(entry) => {
                    entry.insert(prepared);
                }
            }
        }
        Ok(Self {
            directory: directory.into(),
            entries,
            completion_sequence,
            naval_result_sequence,
            event_ledger_sequences,
            event_feed_sequence,
            event_feed_generation,
            event_feed_counts,
            map_events,
            without_history: BTreeSet::new(),
        })
    }

    fn read(
        path: &Path,
        name: &str,
        session: &SessionStart,
    ) -> io::Result<Prepared> {
        let prepared = Self::read_inline(path, name, session);
        replay::campaign::recorded::release_scratch();
        prepared
    }

    fn read_inline(
        path: &Path,
        name: &str,
        session: &SessionStart,
    ) -> io::Result<Prepared> {
        let lease = lease(path)?;
        let replay = Recorded::open_newest_with(path, replay::campaign::recorded::Threads::Inline)?;
        let numbers = Numbers::of(&replay)?;
        let mut event_feed_generation = numbers.event_feed_generation;
        for control in replay.controls.iter() {
            if let replay_recording::control::ControlRecord::PlayerCommands { packet, .. } = control {
                event_feed_generation = event_feed_generation.max(Some(packet.world));
            }
        }
        let history = replay.into_history()?;
        if !history.campaign_id.eq_ignore_ascii_case(name.as_bytes()) {
            return Err(invalid("existing replay changed while it was read"));
        }
        let previous_session = history
            .sessions
            .iter()
            .find(|old| old.id == session.id)
            .cloned();
        let tracker = history.tracker_for(previous_session.as_ref().unwrap_or(session))?;
        Ok(Prepared {
            campaign_id: history.campaign_id,
            identity: history.identity,
            previous_session,
            tracker,
            politics_epoch: numbers.politics_epoch,
            completion_sequence: numbers.completion_sequence,
            naval_result_sequence: numbers.naval_result_sequence,
            event_ledger_sequences: numbers.event_ledger_sequences,
            event_feed_sequence: numbers.event_feed_sequence,
            event_feed_generation,
            event_feed_counts: numbers.event_feed_counts,
            map_events: numbers.map_events,
            lease: Some(lease),
        })
    }

    #[cfg(test)]
    pub(crate) fn release(&mut self, id: &str) {
        if let Some(Ok(prepared)) = self.entries.get_mut(&id.to_ascii_lowercase()) {
            prepared.lease = None;
        }
    }

    pub(crate) fn exchange_lease(&mut self, id: &str, mut file: Option<File>) -> Option<File> {
        if let Some(Ok(prepared)) = self.entries.get_mut(&id.to_ascii_lowercase()) {
            std::mem::swap(&mut prepared.lease, &mut file);
        }
        file
    }

    #[cfg(test)]
    pub(crate) fn retake(&mut self, id: &str, file: Option<File>) {
        if let Some(Ok(prepared)) = self.entries.get_mut(&id.to_ascii_lowercase()) {
            prepared.lease = file;
        }
    }

    #[cfg(test)]
    pub(crate) fn history_path(&self, id: &str) -> io::Result<Option<PathBuf>> {
        match recording_files::unsaved_recording(&self.directory, id.as_bytes())? {
            Some(unsaved) => Ok(Some(unsaved)),
            None => recording_files::recording_of(&self.directory, id.as_bytes()),
        }
    }

    pub fn event_feed_sequence(&self) -> Option<u64> {
        self.event_feed_sequence
    }
    pub fn event_feed_generation(&self) -> Option<u64> {
        self.event_feed_generation
    }
    pub fn event_feed_counts(&self) -> replay_data::event_feed_rows::EventFeedCounts {
        self.event_feed_counts
    }
    pub(crate) fn campaign_world_generation(&self, id: &str) -> Option<u64> {
        self.entries
            .get(&id.to_ascii_lowercase())
            .and_then(|prepared| prepared.as_ref().ok())
            .and_then(|prepared| prepared.event_feed_generation)
    }

    pub fn naval_result_sequence(&self) -> u64 {
        self.naval_result_sequence
    }

    pub fn event_ledger_sequences(&self) -> [Option<u64>; 4] {
        self.event_ledger_sequences
    }

    pub fn completion_sequence(&self) -> u64 {
        self.completion_sequence
    }

    pub fn map_events(&self) -> (u64, u64) {
        self.map_events
    }

    pub fn politics_epoch(&self) -> u64 {
        self.entries
            .values()
            .filter_map(|entry| entry.as_ref().ok())
            .map(|entry| entry.politics_epoch)
            .max()
            .unwrap_or(0)
    }

    pub(crate) fn take(
        &mut self,
        id: &str,
        session: &SessionStart,
    ) -> io::Result<(BranchTracker, Option<File>)> {
        let key = id.to_ascii_lowercase();
        if self.without_history.contains(&key) {
            let mut tracker = BranchTracker::new();
            tracker.begin_session(session.id)?;
            return Ok((tracker, None));
        }
        match self.entries.get(&key) {
            Some(Err(reason)) => return Err(invalid(reason.clone())),
            Some(Ok(prepared)) => {
                if prepared.campaign_id != id.as_bytes() {
                    return Err(invalid("existing replay has a different campaign id"));
                }
                if !prepared.identity.same_content(&session.identity) {
                    return Err(invalid("existing campaign replay has different content"));
                }
                if prepared
                    .previous_session
                    .as_ref()
                    .is_some_and(|old| old != session)
                {
                    return Err(invalid(
                        "same process session has conflicting collector or content metadata",
                    ));
                }
            }
            None => {
                if !recording_files::recordings_of(&self.directory, id.as_bytes())?.is_empty()
                    || recording_files::unsaved_recording(&self.directory, id.as_bytes())?.is_some()
                {
                    return Err(invalid(
                        "campaign replay appeared after history preparation; restart the recorder",
                    ));
                }
                let mut tracker = BranchTracker::new();
                tracker.begin_session(session.id)?;
                return Ok((tracker, None));
            }
        }
        let prepared = self.entries.remove(&key).unwrap().map_err(invalid)?;
        Ok((prepared.tracker, prepared.lease))
    }
}

fn recordings(folder: &Path) -> io::Result<Vec<(String, PathBuf)>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type()?.is_file() || !recording_files::is_recording(&path) {
            continue;
        }
        let id = match recording_files::campaign_of(&path) {
            Ok(id) => id,
            Err(error) => match recording_files::uncommitted(&path) {
                Ok(true) => Some(
                    path.file_stem()
                        .and_then(|stem| stem.to_str())
                        .filter(|stem| replay_data::witness::is_campaign_uuid(stem.as_bytes()))
                        .ok_or(error)?
                        .as_bytes()
                        .to_vec(),
                ),
                _ => return Err(error),
            },
        };
        if let Some(id) = id.and_then(|id| campaign_name(&id).ok()) {
            engine_allocation::reserve(&mut paths, 1)?;
            paths.push((id, path));
        }
    }
    Ok(paths)
}

const LOGS: [TableId; 6] = [
    TableId::OperationCompletions,
    TableId::NavalResultSources,
    TableId::AirLossEvents,
    TableId::BuildingBombingDamage,
    TableId::NuclearStrikes,
    TableId::MarketEvents,
];

fn numbered() -> impl Iterator<Item = TableId> {
    LOGS.into_iter()
        .chain([TableId::EventFeedHistory, TableId::MapEvents])
        .chain(collector_politics::politics::TABLES)
}

pub fn reads(table: TableId) -> bool {
    numbered().any(|numbered| numbered == table)
}

pub fn lease(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .open(path)
}

fn merge_event_counts(
    into: &mut replay_data::event_feed_rows::EventFeedCounts,
    counts: replay_data::event_feed_rows::EventFeedCounts,
) {
    into.acquired = into.acquired.max(counts.acquired);
    into.settled = into.settled.max(counts.settled);
    into.failed = into.failed.max(counts.failed);
    into.rejected = into.rejected.max(counts.rejected);
}

#[derive(Debug, Default, PartialEq)]
struct Numbers {
    completion_sequence: u64,
    naval_result_sequence: u64,
    event_ledger_sequences: [Option<u64>; 4],
    event_feed_sequence: Option<u64>,
    event_feed_generation: Option<u64>,
    event_feed_counts: replay_data::event_feed_rows::EventFeedCounts,
    politics_epoch: u64,
    map_events: (u64, u64),
}

impl Numbers {
    fn of(replay: &Recorded) -> io::Result<Self> {
        let mut numbers = Self::default();
        for table in numbered() {
            for span in &replay.index {
                match numbers.see_changes(replay, span, table) {
                    Err(error) if error.kind() == io::ErrorKind::OutOfMemory => return Err(error),
                    Err(_) => numbers.see_hours(replay, span, table, span.first_hour..=span.last_hour)?,
                    Ok(()) => {}
                }
            }
        }
        Ok(numbers)
    }

    fn see_changes(&mut self, replay: &Recorded, span: &Span, table: TableId) -> io::Result<()> {
        if LOGS.contains(&table) {
            return replay.log_keys(span, table, |key| self.see_event(table, key as u64));
        }
        match table {
            TableId::EventFeedHistory => {
                self.see_hours(replay, span, table, span.first_hour..=span.last_hour)
            }
            TableId::MapEvents => {
                const EPOCH: u16 = 0;
                const NEXT_SEQUENCE: u16 = 4;
                replay.column_cells(span, table, EPOCH, |cell| {
                    self.map_events.0 = self.map_events.0.max(number(cell));
                })?;
                replay.column_cells(span, table, NEXT_SEQUENCE, |cell| {
                    self.map_events.1 = self.map_events.1.max(number(cell).saturating_sub(1));
                })
            }
            _ => {
                const EPOCH: u16 = 0;
                replay.column_cells(span, table, EPOCH, |cell| {
                    self.politics_epoch = self.politics_epoch.max(number(cell));
                })
            }
        }
    }

    fn see_hours(
        &mut self,
        replay: &Recorded,
        span: &Span,
        table: TableId,
        hours: impl IntoIterator<Item = Hour>,
    ) -> io::Result<()> {
        for hour in hours {
            let frame = replay.frame(span, hour, &[table])?;
            if let TableView::Complete(rows) | TableView::Truncated { rows, .. } =
                &*frame.tables[table.index()]
            {
                self.see_rows(table, rows)?;
            }
        }
        Ok(())
    }

    fn see_rows(&mut self, table: TableId, rows: &TableRows) -> io::Result<()> {
        macro_rules! rows {
            ($table:ident) => {
                rows.rows::<tables::$table>()
                    .ok_or_else(|| invalid("a table's recorded history holds another table"))?
            };
        }
        macro_rules! events {
            ($table:ident) => {
                rows!($table).iter().for_each(|row| self.see_event(table, row.key() as u64))
            };
        }
        macro_rules! epochs {
            ($table:ident) => {
                for row in rows!($table) {
                    self.politics_epoch = self.politics_epoch.max(row.epoch);
                }
            };
        }
        match table {
            TableId::OperationCompletions => events!(OperationCompletions),
            TableId::NavalResultSources => events!(NavalResultSources),
            TableId::AirLossEvents => events!(AirLossEvents),
            TableId::BuildingBombingDamage => events!(BuildingBombingDamage),
            TableId::NuclearStrikes => events!(NuclearStrikes),
            TableId::MarketEvents => events!(MarketEvents),
            TableId::CountryPowerDaily => epochs!(CountryPowerDaily),
            TableId::CountryPowerChanges => epochs!(CountryPowerChanges),
            TableId::CountryPowerDailyCosts => epochs!(CountryPowerDailyCosts),
            TableId::GovernmentChanges => epochs!(GovernmentChanges),
            TableId::PoliticsCaptureCoverage => epochs!(PoliticsCaptureCoverage),
            TableId::MapEvents => {
                for row in rows!(MapEvents) {
                    self.map_events = (
                        self.map_events.0.max(row.epoch),
                        self.map_events.1.max(row.next_sequence.saturating_sub(1)),
                    );
                }
            }
            TableId::EventFeedHistory => {
                for row in rows!(EventFeedHistory) {
                    row.validate()?;
                    let last = row.events.iter().map(|event| event.sequence).max();
                    self.event_feed_sequence = self.event_feed_sequence.max(last);
                    self.event_feed_generation =
                        self.event_feed_generation.max(Some(row.generation));
                    if let Some(counts) = row.counts {
                        merge_event_counts(&mut self.event_feed_counts, counts);
                    }
                }
            }
            _ => unreachable!("only numbered tables are read"),
        }
        Ok(())
    }

    fn see_event(&mut self, log: TableId, sequence: u64) {
        match log {
            TableId::OperationCompletions => {
                self.completion_sequence = self.completion_sequence.max(sequence);
            }
            TableId::NavalResultSources => {
                self.naval_result_sequence = self.naval_result_sequence.max(sequence);
            }
            _ => {
                let ledger = LOGS[2..].iter().position(|&ledger| ledger == log);
                let highest = &mut self.event_ledger_sequences[ledger.expect("a ledger")];
                *highest = (*highest).max(Some(sequence));
            }
        }
    }
}

fn number(cell: &Cell<'_>) -> u64 {
    match cell {
        Cell::Value(Scalar::Uint(value)) => *value,
        _ => 0,
    }
}

#[cfg(test)]
mod tests;
