use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dashboard_live::live::{Ask, Counts, Generation, Live, OnReader, Refusal};
use dataset::{Instance, Registration, State};
use replay_data::rows::TableId;
use replay_frame::frame::{DecodedFrame, discovering, not_declared};
use unheld::Unheld;

const NOT_FINISHED: &str = "the read was not finished";
pub const NO_READER: &str = "This window reads only through the recording’s reader.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Missing {
    Gap { first: i32, last: i32 },
    Refused(String),
}

pub type Table = Result<Arc<State>, Missing>;

pub fn registered(name: &str) -> Option<Registration> {
    native_production::detail::query(name).or_else(|| native_naval::detail::query(name)).or_else(|| catalogue::dataset(name))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowCounts {
    pub batches: usize,
    pub tables: usize,
}

#[derive(Default)]
struct Declared {
    tables: BTreeSet<TableId>,
    found: BTreeSet<TableId>,
    counts: RowCounts,
}

pub struct Handle {
    on: Arc<OnReader>,
    live: Live,
    asker: recording::Asker,
    declared: Mutex<Declared>,
}

impl Handle {
    pub fn over(branch: &Live) -> Self {
        let shared = branch.reader();
        let on = Arc::new(OnReader::new(shared.reader().clone(), shared.line().clone(), shared.facts().clone()).keeping_rows_of(shared));
        let asker = on.reader().asker();
        Self { live: Live::on_reader(Arc::clone(&on), registered, catalogue::recorded_series), on, asker, declared: Mutex::default() }
    }

    pub fn read(&self, instances: &[Instance], hour: i32) -> Vec<Table> {
        let asks: Vec<(Instance, i32)> = instances.iter().map(|instance| (instance.clone(), hour)).collect();
        self.read_hours(&asks)
    }

    pub fn read_hours(&self, asked: &[(Instance, i32)]) -> Vec<Table> {
        let asks: Vec<Ask> = asked.iter().map(|(instance, hour)| Ask { instance: instance.clone(), at: self.live.at(*hour) }).collect();
        self.live
            .answer(&asks, &Generation::new(0))
            .into_iter()
            .map(|answer| {
                answer.map(|answer| answer.state).map_err(|refusal| match refusal {
                    Refusal::Gap(gap) => Missing::Gap { first: gap.first, last: gap.last },
                    Refusal::Outside { first, last } => Missing::Refused(format!("outside the recorded hours {first} to {last}")),
                    Refusal::Beyond { through } => Missing::Refused(format!("hours after {through} are not recorded yet")),
                    Refusal::Refused { name, detail } => Missing::Refused(format!("{name}: {detail}")),
                    Refusal::Cancelled | Refusal::Late | Refusal::Superseded => Missing::Refused(NOT_FINISHED.to_owned()),
                })
            })
            .collect()
    }

    pub(crate) fn at<'h>(&'h self, hours: &[i32], start: impl IntoIterator<Item = TableId>) -> Rows<'h> {
        let needed = self.declared().found.iter().copied().chain(start).collect();
        Rows { handle: self, frames: hours.iter().map(|&hour| (hour, None)).collect(), needed }
    }

    fn rows(&self, asked: &[(i32, Vec<TableId>)]) -> Vec<Result<DecodedFrame, Missing>> {
        let (reader, line) = (self.on.reader(), self.on.line());
        {
            let mut declared = self.declared();
            let before = declared.tables.len();
            declared.tables.extend(asked.iter().flat_map(|(_, tables)| tables));
            declared.counts.batches += 1;
            declared.counts.tables += asked.iter().map(|(_, tables)| tables.len()).sum::<usize>();
            if declared.tables.len() != before {
                let wanted: Vec<recording::Interest> = declared.tables.iter().flat_map(|&table| columns(table)).map(|column| recording::Interest { column, keys: recording::Keys::All }).collect();
                self.asker.declare(line, &wanted);
            }
        }
        let mut batch = reader.batch(&recording::Generation::new(0));
        let slots: Vec<_> = asked
            .iter()
            .map(|(hour, tables)| {
                let tables: Vec<recording::TableId> = tables.iter().map(|&table| recording::TableId::from(table)).collect();
                batch.rows(&recording::At { revision: reader.revision(), line: line.id, hour: *hour }, &tables)
            })
            .collect();
        let mut answers = batch.run(None);
        slots
            .into_iter()
            .map(|slot| {
                answers.take(slot).map(recording::HourRows::into_frame).map_err(|refusal| match refusal {
                    recording::Refusal::Gap(gap) => Missing::Gap { first: gap.first, last: gap.last },
                    recording::Refusal::Outside { first, last } => Missing::Refused(format!("outside the recorded hours {first} to {last}")),
                    recording::Refusal::Beyond { through } => Missing::Refused(format!("hours after {through} are not recorded yet")),
                    recording::Refusal::Refused { name, detail } => Missing::Refused(format!("{name}: {detail}")),
                    recording::Refusal::Cancelled | recording::Refusal::Late | recording::Refusal::Superseded => Missing::Refused(NOT_FINISHED.to_owned()),
                })
            })
            .collect()
    }

    fn declared(&self) -> MutexGuard<'_, Declared> {
        self.declared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn row_counts(&self) -> RowCounts {
        self.declared().counts
    }

    pub fn facts(&self) -> &dataset::Facts {
        self.on.facts()
    }

    pub fn live(&self) -> &Live {
        &self.live
    }

    pub fn counts(&self) -> Counts {
        self.on.counts()
    }
}

pub(crate) struct Rows<'h> {
    handle: &'h Handle,
    frames: Vec<(i32, Option<DecodedFrame>)>,
    needed: BTreeSet<TableId>,
}

impl Rows<'_> {
    pub(crate) fn look<T>(&mut self, mut look: impl FnMut(&DecodedFrame) -> T) -> Vec<Result<T, Missing>> {
        let mut answers: Vec<Option<Result<T, Missing>>> = self.frames.iter().map(|_| None).collect();
        loop {
            let open: Vec<usize> = (0..answers.len()).filter(|&at| answers[at].is_none()).collect();
            if open.is_empty() {
                return answers.into_iter().flatten().collect();
            }
            for (at, missing) in self.fetch(&open) {
                answers[at] = Some(Err(missing));
            }
            for at in open {
                let (_, Some(frame)) = &self.frames[at] else { continue };
                if answers[at].is_some() {
                    continue;
                }
                let round = Arc::new(Unheld::default());
                let (value, missed) = {
                    let _told = round.enter();
                    discovering(|| look(frame))
                };
                if missed.is_empty() {
                    pass_on(&round);
                    answers[at] = Some(Ok(value));
                } else {
                    self.needed.extend(&missed);
                    self.handle.declared().found.extend(missed);
                }
            }
        }
    }

    pub(crate) fn look_once<T>(&mut self, look: impl FnMut(&DecodedFrame) -> T) -> Result<T, Missing> {
        self.look(look).pop().unwrap_or_else(|| Err(Missing::Refused(NOT_FINISHED.to_owned())))
    }

    fn fetch(&mut self, open: &[usize]) -> Vec<(usize, Missing)> {
        let (at, asked): (Vec<usize>, Vec<_>) = open
            .iter()
            .map(|&at| (at, (self.frames[at].0, self.lacking(self.frames[at].1.as_ref()))))
            .filter(|(at, (_, tables))| self.frames[*at].1.is_none() || !tables.is_empty())
            .unzip();
        if asked.is_empty() {
            return Vec::new();
        }
        let mut refused = Vec::new();
        for ((at, (_, tables)), read) in at.into_iter().zip(&asked).zip(self.handle.rows(&asked)) {
            match read {
                Ok(read) => {
                    let frame = self.frames[at].1.get_or_insert_with(|| DecodedFrame { branch: read.branch, hour: read.hour, tables: std::array::from_fn(|index| not_declared(TableId::ALL[index])), metrics: read.metrics.clone() });
                    for table in tables {
                        frame.tables[table.index()] = read.tables[table.index()].clone();
                    }
                }
                Err(missing) => refused.push((at, missing)),
            }
        }
        refused
    }

    fn lacking(&self, frame: Option<&DecodedFrame>) -> Vec<TableId> {
        self.needed.iter().copied().filter(|table| frame.is_none_or(|frame| frame.tables[table.index()].is_not_declared())).collect()
    }
}

fn pass_on(round: &Unheld) {
    for group in round.groups() {
        for (data, hour) in group.data {
            unheld::report(&data, &group.reason, group.cause.clone(), hour);
        }
    }
}

fn columns(table: TableId) -> impl Iterator<Item = recording::ColumnId> {
    let recorded = recording::TableId::from(table);
    let values = (0..table.schema().len()).map(|column| recording::Field::Value(u16::try_from(column).unwrap_or(u16::MAX)));
    std::iter::once(recording::Field::Alive).chain(values).map(move |field| recording::ColumnId { table: recorded, field })
}
