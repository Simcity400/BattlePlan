pub mod on_reader;

use replay_data::{BranchId, Hour, rows::TableId};
use replay_frame::frame::DecodedFrame;
use std::{
    ops::RangeInclusive,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unread {
    NotReady,
    Outside { first: Hour, last: Hour },
    Beyond { through: Hour },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Framed {
    Frame(Box<DecodedFrame>),
    Gap(String),
    Refused(String),
    NotReady,
}

pub struct Frames {
    reader: recording::Reader,
    asker: recording::Asker,
    choices: recording::Choices,
    generation: recording::Generation,
    lines: Mutex<Vec<(BranchId, recording::Line)>>,
    asks: AtomicU64,
}

impl Frames {
    pub fn new(reader: &recording::Reader, choices: recording::Choices) -> Self {
        Self { reader: reader.clone(), asker: reader.asker(), choices, generation: recording::Generation::new(0), lines: Mutex::default(), asks: AtomicU64::new(0) }
    }

    pub fn generation(&self) -> &recording::Generation {
        &self.generation
    }

    pub fn reader(&self) -> &recording::Reader {
        &self.reader
    }

    pub fn choices(&self) -> &recording::Choices {
        &self.choices
    }

    pub fn asks(&self) -> u64 {
        self.asks.load(Ordering::Relaxed)
    }

    pub fn line(&self, branch: BranchId) -> Result<recording::Line, String> {
        let mut lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, line)) = lines.iter().find(|(held, _)| *held == branch) {
            return Ok(line.clone());
        }
        let line = line_of(self.reader(), &self.choices, branch).map_err(|why| format!("branch {branch} cannot be read: {why}"))?;
        lines.push((branch, line.clone()));
        Ok(line)
    }

    pub fn declare(&self, branch: BranchId, tables: &[TableId]) {
        let Ok(line) = self.line(branch) else { return };
        let wanted: Vec<recording::Interest> = tables.iter().flat_map(|&table| columns(table)).map(|column| recording::Interest { column, keys: recording::Keys::All }).collect();
        self.asker.declare(&line, &wanted);
    }

    pub fn at(&self, branch: BranchId, hour: Hour, tables: &[TableId], deadline: Option<Instant>) -> Framed {
        self.hours(branch, hour..=hour, tables, deadline).pop().map_or(Framed::NotReady, |(_, framed)| framed)
    }

    pub fn hours(&self, branch: BranchId, hours: RangeInclusive<Hour>, tables: &[TableId], deadline: Option<Instant>) -> Vec<(Hour, Framed)> {
        let line = match self.line(branch) {
            Ok(line) => line,
            Err(why) => return hours.map(|hour| (hour, Framed::Refused(why.clone()))).collect(),
        };
        let reader = self.reader();
        let asked: Vec<recording::TableId> = tables.iter().map(|&table| recording::TableId::from(table)).collect();
        let mut batch = reader.batch(&self.generation);
        let slots: Vec<(Hour, recording::Slot<recording::HourRows>)> = hours
            .map(|hour| {
                let at = recording::At { revision: reader.revision(), line: line.id, hour };
                (hour, batch.rows(&at, &asked))
            })
            .collect();
        self.asks.fetch_add(slots.len() as u64, Ordering::Relaxed);
        let mut answers = batch.run(deadline);
        slots.into_iter().map(|(hour, slot)| (hour, framed(answers.take(slot)))).collect()
    }
}

pub fn line_of(reader: &recording::Reader, choices: &recording::Choices, branch: BranchId) -> Result<recording::Line, recording::Refused> {
    if !reader.branches().tips(choices).iter().any(|held| held.id == branch) {
        return Err(recording::Refused { name: "no such branch", detail: format!("branch {branch} is not one of this recording's branches").into() });
    }
    reader.line(branch, choices)
}

fn columns(table: TableId) -> impl Iterator<Item = recording::ColumnId> {
    let recorded = recording::TableId::from(table);
    let values = (0..table.schema().len()).map(|column| recording::Field::Value(u16::try_from(column).unwrap_or(u16::MAX)));
    std::iter::once(recording::Field::Alive).chain(values).map(move |field| recording::ColumnId { table: recorded, field })
}

fn framed(answer: Result<recording::HourRows, recording::Refusal>) -> Framed {
    match answer {
        Ok(rows) => Framed::Frame(Box::new(rows.into_frame())),
        Err(recording::Refusal::Gap(gap)) => Framed::Gap(gap.reason.to_string()),
        Err(recording::Refusal::Outside { .. } | recording::Refusal::Beyond { .. }) => Framed::Gap("hour was not recorded".into()),
        Err(recording::Refusal::Late | recording::Refusal::Cancelled | recording::Refusal::Superseded) => Framed::NotReady,
        Err(recording::Refusal::Refused { name, detail }) => Framed::Refused(format!("{name}: {detail}")),
    }
}
