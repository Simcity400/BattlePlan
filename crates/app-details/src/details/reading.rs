use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use dashboard_live::live::{Ask, Counts, Generation, Live, OnReader, Refusal};
use dataset::{Instance, Registration, State};
use replay_data::rows::TableId;
use replay_frame::frame::{DecodedFrame, SharedView, discovering_fields, not_declared};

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

type Fields = BTreeMap<TableId, u64>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowCounts {
    pub batches: usize,
    pub tables: usize,
    pub columns: usize,
}

#[derive(Default)]
struct Declared {
    fields: Fields,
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

    pub(crate) fn at<'h>(&'h self, hours: &[i32], start: impl IntoIterator<Item = (TableId, u64)>) -> Rows<'h> {
        let mut rows = Rows { handle: self, frames: hours.iter().map(|&hour| (hour, None)).collect(), needed: Fields::new(), found: Fields::new() };
        start.into_iter().for_each(|(table, fields)| need(&mut rows.needed, table, fields));
        rows
    }

    fn rows(&self, asked: &[(i32, Vec<(TableId, u64)>)]) -> Vec<Result<DecodedFrame, Missing>> {
        let (reader, line) = (self.on.reader(), self.on.line());
        {
            let mut declared = self.declared.lock().unwrap_or_else(PoisonError::into_inner);
            let before = declared.fields.clone();
            for &(table, fields) in asked.iter().flat_map(|(_, tables)| tables) {
                need(&mut declared.fields, table, fields);
                declared.counts.tables += 1;
                declared.counts.columns += columns(table, fields).count();
            }
            declared.counts.batches += 1;
            if declared.fields != before {
                let wanted: Vec<recording::Interest> = declared
                    .fields
                    .iter()
                    .flat_map(|(&table, &fields)| std::iter::once(recording::Field::Alive).chain(columns(table, fields)).map(move |field| recording::ColumnId { table: table.into(), field }))
                    .map(|column| recording::Interest { column, keys: recording::Keys::All })
                    .collect();
                self.asker.declare(line, &wanted);
            }
        }
        let mut batch = reader.batch(&recording::Generation::new(0));
        let slots: Vec<_> = asked
            .iter()
            .map(|(hour, tables)| {
                let tables: Vec<(recording::TableId, u64)> = tables.iter().map(|&(table, fields)| (table.into(), fields)).collect();
                batch.rows_masked(&recording::At { revision: reader.revision(), line: line.id, hour: *hour }, &tables)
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

    pub fn row_counts(&self) -> RowCounts {
        self.declared.lock().unwrap_or_else(PoisonError::into_inner).counts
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
    needed: Fields,
    found: Fields,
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
                let (value, missed) = discovering_fields(|| look(frame));
                if missed.is_empty() {
                    answers[at] = Some(Ok(value));
                }
                for (table, fields) in missed {
                    need(&mut self.needed, table, fields);
                    need(&mut self.found, table, fields);
                }
            }
        }
    }

    pub(crate) fn look_once<T>(&mut self, look: impl FnMut(&DecodedFrame) -> T) -> Result<T, Missing> {
        self.look(look).pop().unwrap_or_else(|| Err(Missing::Refused(NOT_FINISHED.to_owned())))
    }

    pub(crate) fn found(&self) -> impl Iterator<Item = (TableId, u64)> + '_ {
        self.found.iter().map(|(&table, &fields)| (table, fields))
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
                    for &(table, fields) in tables {
                        frame.tables[table.index()] = holding(read.tables[table.index()].clone(), table, fields);
                    }
                }
                Err(missing) => refused.push((at, missing)),
            }
        }
        refused
    }

    fn lacking(&self, frame: Option<&DecodedFrame>) -> Vec<(TableId, u64)> {
        self.needed
            .iter()
            .filter_map(|(&table, &fields)| {
                let held = match frame.map(|frame| &frame.tables[table.index()]) {
                    Some(view) if !view.is_not_declared() => view.fields().unwrap_or(u64::MAX),
                    _ => return Some((table, fields)),
                };
                (fields & !held != 0).then_some((table, fields | held))
            })
            .collect()
    }
}

fn need(needed: &mut Fields, table: TableId, fields: u64) {
    *needed.entry(table).or_default() |= fields;
}

fn holding(view: SharedView, table: TableId, fields: u64) -> SharedView {
    let every = table.full_mask();
    if fields & every == every { view } else { view.with_fields(fields) }
}

fn columns(table: TableId, fields: u64) -> impl Iterator<Item = recording::Field> {
    (0..table.schema().len()).filter(move |&column| fields == u64::MAX || (column < 64 && fields & (1 << column) != 0)).map(|column| recording::Field::Value(u16::try_from(column).unwrap_or(u16::MAX)))
}
