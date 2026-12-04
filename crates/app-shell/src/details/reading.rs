use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use dashboard_engine::live::{Ask, Counts, Generation, Live, OnReader, Refusal};
use dataset::{Instance, Registration, State};

pub const NO_READER: &str = "This window reads only through the recording’s reader.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Missing {
    Gap { first: i32, last: i32 },
    Refused(String),
}

pub type Table = Result<Arc<State>, Missing>;

pub fn registered(name: &str) -> Option<Registration> {
    native_research::detail::query(name).or_else(|| native_production::detail::query(name)).or_else(|| native_economy::detail::query(name)).or_else(|| native_politics::detail::query(name)).or_else(|| native_naval::detail::query(name)).or_else(|| catalogue::dataset(name))
}

pub struct Handle {
    on: Arc<OnReader>,
    live: Live,
    asker: recording::Asker,
    declared: Mutex<BTreeSet<replay_data::rows::TableId>>,
    row_batches: AtomicU64,
}

impl Handle {
    pub fn over(branch: &Live) -> Option<Self> {
        let shared = branch.reader()?;
        let on = Arc::new(OnReader::new(shared.reader().clone(), shared.line().clone(), shared.facts().clone()));
        let asker = on.reader().asker();
        Some(Self { live: Live::on_reader(Arc::clone(&on), registered, catalogue::recorded_series), on, asker, declared: Mutex::default(), row_batches: AtomicU64::new(0) })
    }

    pub fn read(&self, instances: &[Instance], hour: i32) -> Vec<Table> {
        let asks: Vec<(Instance, i32)> = instances.iter().map(|instance| (instance.clone(), hour)).collect();
        self.read_hours(&asks)
    }

    pub fn read_hours(&self, asked: &[(Instance, i32)]) -> Vec<Table> {
        let asks: Vec<Ask> = asked.iter().map(|(instance, hour)| Ask { instance: instance.clone(), at: self.live.at(*hour), sort: None, rows: None }).collect();
        self.live
            .answer(&asks, &Generation::new(0))
            .into_iter()
            .map(|answer| {
                answer.map(|answer| answer.state).map_err(|refusal| match refusal {
                    Refusal::Gap(gap) => Missing::Gap { first: gap.first, last: gap.last },
                    Refusal::Outside { first, last } => Missing::Refused(format!("outside the recorded hours {first} to {last}")),
                    Refusal::Beyond { through } => Missing::Refused(format!("hours after {through} are not recorded yet")),
                    Refusal::Refused { name, detail } => Missing::Refused(format!("{name}: {detail}")),
                    Refusal::Cancelled | Refusal::Late | Refusal::Superseded => Missing::Refused("the read was not finished".to_owned()),
                })
            })
            .collect()
    }

    pub fn rows(&self, asked: &[(i32, &[replay_data::rows::TableId])]) -> Vec<Result<replay_frame::frame::DecodedFrame, Missing>> {
        let (reader, line) = (self.on.reader(), self.on.line());
        {
            let mut declared = self.declared.lock().unwrap_or_else(PoisonError::into_inner);
            let before = declared.len();
            declared.extend(asked.iter().flat_map(|(_, tables)| tables.iter().copied()));
            if declared.len() != before {
                let wanted: Vec<recording::Interest> = declared.iter().flat_map(|&table| columns(table)).map(|column| recording::Interest { column, keys: recording::Keys::All }).collect();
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
        self.row_batches.fetch_add(1, Ordering::Relaxed);
        let mut answers = batch.run(None);
        slots
            .into_iter()
            .map(|slot| {
                answers.take(slot).map(recording::HourRows::into_frame).map_err(|refusal| match refusal {
                    recording::Refusal::Gap(gap) => Missing::Gap { first: gap.first, last: gap.last },
                    recording::Refusal::Outside { first, last } => Missing::Refused(format!("outside the recorded hours {first} to {last}")),
                    recording::Refusal::Beyond { through } => Missing::Refused(format!("hours after {through} are not recorded yet")),
                    recording::Refusal::Refused { name, detail } => Missing::Refused(format!("{name}: {detail}")),
                    recording::Refusal::Cancelled | recording::Refusal::Late | recording::Refusal::Superseded => Missing::Refused("the read was not finished".to_owned()),
                })
            })
            .collect()
    }

    pub fn row_batches(&self) -> u64 {
        self.row_batches.load(Ordering::Relaxed)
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

fn columns(table: replay_data::rows::TableId) -> impl Iterator<Item = recording::ColumnId> {
    let recorded = recording::TableId::from(table);
    let values = (0..table.schema().len()).map(|column| recording::Field::Value(u16::try_from(column).unwrap_or(u16::MAX)));
    std::iter::once(recording::Field::Alive).chain(values).map(move |field| recording::ColumnId { table: recorded, field })
}
