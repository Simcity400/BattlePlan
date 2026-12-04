use std::sync::Arc;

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
}

impl Handle {
    pub fn over(branch: &Live) -> Option<Self> {
        let shared = branch.reader()?;
        let on = Arc::new(OnReader::new(shared.reader().clone(), shared.line().clone(), shared.facts().clone()));
        Some(Self { live: Live::on_reader(Arc::clone(&on), registered, catalogue::recorded_series), on })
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

    pub fn live(&self) -> &Live {
        &self.live
    }

    pub fn counts(&self) -> Counts {
        self.on.counts()
    }
}
