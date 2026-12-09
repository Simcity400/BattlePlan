use replay_data::{BranchId, Hour, rows::TableId};
use replay_frame::frame::DecodedFrame;
use std::{io, sync::{Arc, Mutex}};
use viewer_counter_products::map::province_tooltips::air_region::{SUPERSEDED, SampleSource, Span, roster};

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

pub struct MapSource {
    reader: recording::Reader,
    choices: recording::Choices,
    lines: Vec<(BranchId, recording::Line)>,
    tables: Vec<recording::TableId>,
    generation: recording::Generation,
}

impl MapSource {
    pub fn reading(reader: recording::Reader, choices: recording::Choices) -> Self {
        let tables = dashboard_base::map_tables::selected_tables().iter().map(|&table| recording::TableId::from(table)).collect();
        Self { reader, choices, lines: Vec::new(), tables, generation: recording::Generation::new(0) }
    }

    fn line(&mut self, branch: BranchId) -> Result<recording::Line, recording::Refused> {
        if let Some((_, line)) = self.lines.iter().find(|(held, _)| *held == branch) {
            return Ok(line.clone());
        }
        let line = line_of(&self.reader, &self.choices, branch)?;
        self.lines.push((branch, line.clone()));
        Ok(line)
    }

    pub fn read(&mut self, branch: BranchId, hour: Hour) -> io::Result<Current> {
        let tables = self.tables.clone();
        self.read_tables(branch, hour, &tables)
    }

    pub fn read_flag_tables(&mut self, branch: BranchId, hour: Hour) -> io::Result<Current> {
        const FLAG_TABLES: [TableId; 5] = [
            TableId::CountryLinks,
            TableId::Countries,
            TableId::CountryAppearance,
            TableId::Politics,
            TableId::PoliticalParties,
        ];
        let tables: Vec<recording::TableId> = FLAG_TABLES
            .iter()
            .map(|&table| recording::TableId::from(table))
            .collect();
        self.read_tables(branch, hour, &tables)
    }

    fn read_tables(
        &mut self,
        branch: BranchId,
        hour: Hour,
        tables: &[recording::TableId],
    ) -> io::Result<Current> {
        let refused = |reason: String| Current::Refused { branch, hour, reason };
        let line = match self.line(branch) {
            Ok(line) => line,
            Err(why) => return Ok(refused(format!("the map's hour cannot be read: {why}"))),
        };
        let at = recording::At { revision: self.reader.revision(), line: line.id, hour };
        let mut batch = self.reader.batch(&self.generation);
        let slot = batch.rows(&at, tables);
        let answer = batch.run(None).take(slot);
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

    fn first_hour(&self, branch: BranchId, hour: Hour) -> Option<Hour> {
        let line = self.line(branch).ok()?;
        line.stretches.iter().rev().find(|stretch| stretch.first <= hour).map(|stretch| stretch.first)
    }
}

#[cfg(test)]
mod tests;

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
