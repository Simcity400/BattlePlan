use replay::campaign::Replay;
use replay_recording::{columnar_frames::Pool, columnar_natives::{Cursor, Natives}};
use replay_data::{BranchId, Hour, rows::TableId, rows::tables};
use replay_frame::frame::{DecodedFrame, TableView};
use std::{
    io,
    sync::{Arc, Mutex, OnceLock},
};
use viewer_counter_products::map::province_tooltips::air_region::{SUPERSEDED, SampleSource, Span, roster};

static BACKGROUND: OnceLock<Arc<Pool>> = OnceLock::new();

fn background() -> io::Result<Arc<Pool>> {
    if let Some(pool) = BACKGROUND.get() {
        return Ok(Arc::clone(pool));
    }
    let pool = Arc::new(Pool::new(
        viewer_runtime::retirement::builder_count(),
        "map background",
        viewer_runtime::worker_priority::background_priority,
    )?);
    Ok(Arc::clone(BACKGROUND.get_or_init(|| pool)))
}

pub struct Columnar {
    natives: Arc<Natives>,
}

impl Columnar {
    pub fn new(natives: Arc<Natives>) -> Self {
        Self { natives }
    }

    pub fn open(&self, replay: Arc<Replay>) -> io::Result<MapSource> {
        let cursor = Cursor::new(
            Arc::clone(&self.natives),
            dashboard_base::map_tables::selected_tables(),
        )?
        .with_change_facts();
        Ok(MapSource { source: Source::Columnar { cursor, replay } })
    }
}

fn said(refusal: &recording::Refusal) -> String {
    match refusal {
        recording::Refusal::Gap(gap) => format!("a gap in the recording: {}", gap.reason),
        recording::Refusal::Outside { first, last } => format!("outside the recorded hours {first} to {last}"),
        recording::Refusal::Beyond { through } => format!("beyond the last recorded hour {through}"),
        recording::Refusal::Refused { name, detail } => format!("{name}: {detail}"),
        recording::Refusal::Cancelled => "the read was cancelled".to_owned(),
        recording::Refusal::Late => "the read was late".to_owned(),
        recording::Refusal::Superseded => "the read was asked of a revision the recorder rewrote".to_owned(),
    }
}

pub(crate) fn line_of(reader: &recording::Reader, choices: &recording::Choices, branch: BranchId) -> Result<recording::Line, recording::Refused> {
    if !reader.branches().tips(choices).iter().any(|held| held.id == branch) {
        return Err(recording::Refused { name: "no such branch", detail: format!("branch {branch} is not one of this recording's branches").into() });
    }
    reader.line(branch, choices)
}

struct ReaderRows {
    reader: recording::Reader,
    choices: recording::Choices,
    lines: Vec<(BranchId, recording::Line)>,
    tables: Vec<recording::TableId>,
    generation: recording::Generation,
    rosters: ReaderRosters,
}

impl ReaderRows {
    fn line(&mut self, branch: BranchId) -> Result<recording::Line, recording::Refused> {
        if let Some((_, line)) = self.lines.iter().find(|(held, _)| *held == branch) {
            return Ok(line.clone());
        }
        let line = line_of(&self.reader, &self.choices, branch)?;
        self.lines.push((branch, line.clone()));
        Ok(line)
    }

    fn read(&mut self, branch: BranchId, hour: Hour, materialize: bool, cancelled: &dyn Fn() -> bool) -> io::Result<Current> {
        if cancelled() {
            return Err(io::Error::from(io::ErrorKind::Interrupted));
        }
        let refused = |reason: String| Current::Refused { branch, hour, reason };
        let line = match self.line(branch) {
            Ok(line) => line,
            Err(why) => return Ok(refused(format!("the map's hour cannot be read: {why}"))),
        };
        if !materialize {
            return Ok(Current::Gap { branch, hour, reason: "hour has not been decoded".into() });
        }
        let at = recording::At { revision: self.reader.revision(), line: line.id, hour };
        let mut batch = self.reader.batch(&self.generation);
        let slot = batch.rows(&at, &self.tables);
        let answer = batch.run(None).take(slot);
        if cancelled() {
            return Err(io::Error::from(io::ErrorKind::Interrupted));
        }
        let gap = |reason: String| Current::Gap { branch, hour, reason };
        Ok(match answer {
            Ok(rows) => Current::Frame(Arc::new(rows.into_frame())),
            Err(recording::Refusal::Gap(held)) => gap(held.reason.to_string()),
            Err(recording::Refusal::Outside { .. } | recording::Refusal::Beyond { .. }) => gap("hour was not recorded".into()),
            Err(recording::Refusal::Late | recording::Refusal::Cancelled | recording::Refusal::Superseded) => return Err(io::Error::from(io::ErrorKind::Interrupted)),
            Err(recording::Refusal::Refused { name, detail }) => refused(format!("the map's hour cannot be read: {name}: {detail}")),
        })
    }
}

struct RosterReading {
    reader: recording::Reader,
    choices: recording::Choices,
    lines: Mutex<Vec<(BranchId, recording::Line)>>,
    generation: recording::Generation,
}

#[derive(Clone)]
pub struct ReaderRosters(Arc<RosterReading>);

impl ReaderRosters {
    pub(crate) fn new(reader: recording::Reader, choices: recording::Choices) -> Self {
        Self(Arc::new(RosterReading { reader, choices, lines: Mutex::default(), generation: recording::Generation::new(0) }))
    }

    pub fn of(frames: &crate::reader_frames::Frames) -> Self {
        Self::new(frames.reader().clone(), frames.choices().clone())
    }

    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    fn line(&self, branch: BranchId) -> Result<recording::Line, String> {
        let mut lines = self.0.lines.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, line)) = lines.iter().find(|(held, _)| *held == branch) {
            return Ok(line.clone());
        }
        let line = line_of(&self.0.reader, &self.0.choices, branch).map_err(|why| format!("branch {branch} cannot be read: {why}"))?;
        lines.push((branch, line.clone()));
        Ok(line)
    }
}

impl SampleSource for ReaderRosters {
    fn span(&self, branch: BranchId, hour: Hour, superseded: &dyn Fn() -> bool) -> Result<Span, String> {
        if superseded() {
            return Err(SUPERSEDED.into());
        }
        let only = |sample| Ok(Span { first: hour, last: hour, samples: vec![(hour, sample)] });
        let line = match self.line(branch) {
            Ok(line) => line,
            Err(why) => return only(Err(why)),
        };
        let reader = &self.0.reader;
        let at = recording::At { revision: reader.revision(), line: line.id, hour };
        let mut batch = reader.batch(&self.0.generation);
        let slot = batch.rows(&at, &[recording::TableId::from(TableId::AirDailyRoster), recording::TableId::from(TableId::CountryLinks)]);
        let answer = batch.run(None).take(slot);
        match answer {
            Ok(rows) => only(roster(rows.frame())),
            Err(recording::Refusal::Superseded) => Err(SUPERSEDED.into()),
            Err(recording::Refusal::Late | recording::Refusal::Cancelled) if superseded() => Err(SUPERSEDED.into()),
            Err(refusal) => only(Err(format!("hour {hour} of branch {branch} cannot be read: {}", said(&refusal)))),
        }
    }

    fn first_hour(&self, branch: BranchId, hour: Hour) -> Option<Option<Hour>> {
        let Ok(line) = self.line(branch) else { return Some(None) };
        Some(line.stretches.iter().rev().find(|stretch| stretch.first <= hour).map(|stretch| stretch.first))
    }
}

enum Source {
    Columnar { cursor: Cursor, replay: Arc<Replay> },
    Reader(ReaderRows),
}

pub struct MapSource {
    source: Source,
}

impl MapSource {
    pub fn reading(reader: recording::Reader, choices: recording::Choices) -> Self {
        let tables = dashboard_base::map_tables::selected_tables().iter().map(|&table| recording::TableId::from(table)).collect();
        let rosters = ReaderRosters::new(reader.clone(), choices.clone());
        Self { source: Source::Reader(ReaderRows { reader, choices, lines: Vec::new(), tables, generation: recording::Generation::new(0), rosters }) }
    }

    pub fn roster_source(&self) -> Option<Arc<Natives>> {
        match &self.source {
            Source::Columnar { cursor, .. } => Some(Arc::clone(cursor.natives())),
            Source::Reader(_) => None,
        }
    }

    pub fn roster_reader(&self) -> Option<ReaderRosters> {
        match &self.source {
            Source::Columnar { .. } => None,
            Source::Reader(rows) => Some(rows.rosters.clone()),
        }
    }

    pub fn read(
        &mut self,
        branch: BranchId,
        hour: Hour,
        materialize: bool,
        cancelled: &dyn Fn() -> bool,
    ) -> io::Result<Current> {
        let (cursor, replay) = match &mut self.source {
            Source::Columnar { cursor, replay } => (cursor, replay),
            Source::Reader(rows) => return rows.read(branch, hour, materialize, cancelled),
        };
        let priority = viewer_runtime::worker_priority::current_priority();
        let behind = priority.is_some_and(|priority| priority < 0);
        cursor.set_pool(if behind { Some(background()?) } else { None });
        let gap = |reason: String| Current::Gap {
            branch,
            hour,
            reason,
        };
        let Some(segment) = replay
            .segment_at(branch, hour)
            .filter(|segment| cursor.natives().find(*segment, hour).is_some())
        else {
            return Ok(gap(gap_reason(replay, branch, hour)));
        };
        let read = (|| -> io::Result<Option<DecodedFrame>> {
            cursor.move_to(segment, branch, hour, cancelled)?;
            materialize.then(|| cursor.build()).transpose()
        })();
        let refused = |reason: String| Current::Refused {
            branch,
            hour,
            reason,
        };
        match read {
            Ok(Some(frame)) if campaign_holds(&frame, &replay.campaign_id) => {
                Ok(Current::Frame(Arc::new(frame)))
            }
            Ok(Some(_)) => Ok(refused(
                "frame campaign identity differs from replay header".into(),
            )),
            Ok(None) => Ok(gap("hour has not been decoded".into())),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => Err(error),
            Err(error) => Ok(refused(format!("the map's hour cannot be read: {error}"))),
        }
    }
}

#[cfg(test)]
mod tests;

fn campaign_holds(frame: &DecodedFrame, campaign: &[u8]) -> bool {
    match &*frame.tables[TableId::Campaign.index()] {
        TableView::Complete(rows) => rows
            .rows::<tables::Campaign>()
            .is_some_and(|rows| rows.len() == 1 && rows[0].id == campaign),
        _ => true,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Current {
    Frame(Arc<DecodedFrame>),
    Published,
    Gap {
        branch: BranchId,
        hour: Hour,
        reason: String,
    },
    Refused {
        branch: BranchId,
        hour: Hour,
        reason: String,
    },
}

pub fn gap_reason(replay: &Replay, branch: BranchId, hour: Hour) -> String {
    let reason = replay
        .gaps
        .iter()
        .filter(|gap| gap.branch == branch && gap.first_hour <= hour && hour <= gap.last_hour)
        .map(|gap| gap.reason.as_str())
        .collect::<Vec<_>>()
        .join("; ");
    if reason.is_empty() {
        "hour was not recorded".into()
    } else {
        reason
    }
}
