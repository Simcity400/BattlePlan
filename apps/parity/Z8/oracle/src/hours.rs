use std::fs::File;
use std::sync::Arc;

use recording::{At, Cell, Choices, ColumnAt, ColumnId, Field, Generation, Keys, Limits, Line, Place, Reader, RunId, Scalar, Standing, TableId, Threads};

use crate::pace;

#[derive(Clone)]
pub struct Asked {
    pub path: String,
    pub hours: Vec<(u32, i32)>,
    pub columns: Vec<ColumnId>,
    pub threads: Threads,
}

fn pairs(path: &str) -> Vec<(i64, i64)> {
    let text = std::fs::read_to_string(path).expect("a list of pairs");
    text.lines()
        .map(|line| {
            let (first, second) = line.split_once(' ').expect("two numbers");
            (first.parse().expect("a number"), second.parse().expect("a number"))
        })
        .collect()
}

impl Asked {
    pub fn new(path: &str, hours: &str, columns: &str, one_thread: bool) -> Self {
        Self {
            path: path.to_owned(),
            hours: pairs(hours).into_iter().map(|(run, hour)| (run as u32, hour as i32)).collect(),
            columns: pairs(columns).into_iter().map(|(table, field)| ColumnId { table: TableId::Recorded(table as u16), field: Field::Value(field as u16) }).collect(),
            threads: if one_thread { Threads::Inline } else { Threads::Global },
        }
    }

    pub fn open(&self) -> Reader {
        let file = File::open(&self.path).expect("the recording is there");
        Reader::open_with(Arc::new(file), Limits::ASSIGNED, self.threads.clone()).expect("the recording opens")
    }

    pub fn line(&self, reader: &Reader, run: u32) -> Line {
        reader.line(u64::from(run), &Choices::default()).expect("the run has a line")
    }

    pub fn read<'r>(&self, reader: &'r Reader, line: &Line, generation: &Generation, asked: (u32, i32)) -> Vec<Option<ColumnAt<'r>>> {
        let (run, hour) = asked;
        assert!(matches!(reader.place(line, hour), Place::Recorded { run: held, .. } if held == RunId(run).0), "the run answers for the hour");
        let at = At { revision: reader.revision(), line: line.id, hour };
        let mut batch = reader.batch(generation);
        let slots: Vec<_> = self.columns.iter().map(|&column| batch.column(&at, column, Keys::All)).collect();
        let mut answers = batch.run(None);
        slots.into_iter().map(|slot| answers.take(slot).ok()).collect()
    }
}

fn number_of(plane: &Option<ColumnAt<'_>>) -> u64 {
    match plane.as_ref().map(|plane| &plane.standing) {
        Some(Standing::Complete) => 0,
        Some(Standing::Truncated { missing }) => 6 + u64::from(*missing),
        Some(Standing::Unavailable(_)) => 2,
        Some(Standing::NotRecorded(_)) => 3,
        Some(Standing::Withheld(_)) => 4,
        None => 5,
    }
}

pub fn digest(planes: &[Option<ColumnAt<'_>>]) -> Option<u64> {
    let (mut digest, mut answered) = (0, false);
    for plane in planes {
        digest = pace::folded(digest, number_of(plane));
        let Some(plane) = plane.as_ref().filter(|plane| matches!(plane.standing, Standing::Complete | Standing::Truncated { .. })) else { continue };
        answered = true;
        for ordinal in 0..plane.values.ordinals() as u32 {
            let (state, value) = match plane.values.at(ordinal) {
                Cell::Value(Scalar::Int(value)) => (1, value as u64),
                Cell::Value(Scalar::Uint(value)) => (1, value),
                Cell::Value(Scalar::Bool(value)) => (1, u64::from(value)),
                Cell::Value(Scalar::Bytes(bytes)) => (2, pace::hash(&bytes)),
                Cell::Missing(_) => (3, 0),
                Cell::Unrecorded => (4, 0),
                Cell::Absent => continue,
            };
            digest = pace::folded(pace::folded(pace::folded(digest, u64::from(ordinal)), state), value);
        }
    }
    answered.then_some(digest)
}
