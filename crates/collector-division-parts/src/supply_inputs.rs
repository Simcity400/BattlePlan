
use engine_native_parts::cunit_supply_inputs::{Demand, Failure, Inputs, Origin};
use replay_data::{
    rows::DivisionSupplyFooter, rows::Recorded, rows::UnitSupplyDemand, rows::UnitSupplyInputs,
    rows::UnitSupplyOrigin,
};

static NEXT_SAMPLE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[derive(Default)]
pub struct Sample {
    id: u64,
    pub inputs: Option<Inputs>,
    pub failure: Option<Failure>,
    origins: Option<Vec<Origin>>,
    charge: collector_primitives::raw_memory::Charge,
}
impl Sample {
    #[inline]
    pub fn id(&self) -> u64 {
        self.id
    }
    pub fn owned(
        inputs: Option<Inputs>,
        failure: Option<Failure>,
        origins: Option<&[Origin]>,
    ) -> Result<std::sync::Arc<Self>, &'static str> {
        let origins = origins
            .map(|rows| {
                let mut owned = Vec::new();
                engine_allocation::reserve(&mut owned, rows.len())
                    .map_err(|_| "daily division supply allocation failed")?;
                owned.extend_from_slice(rows);
                Ok(owned)
            })
            .transpose()?;
        let id = NEXT_SAMPLE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut sample = Self {
            id,
            inputs,
            failure,
            origins,
            charge: Default::default(),
        };
        sample
            .charge
            .set(collector_primitives::raw_memory::Capacity {
                auxiliary_vectors: sample.allocated_bytes() as u64,
                ..Default::default()
            });
        Ok(std::sync::Arc::new(sample))
    }
    pub fn origins(&self) -> Option<&[Origin]> {
        self.origins.as_deref()
    }
    pub fn allocated_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + 2 * std::mem::size_of::<usize>()
            + self
                .origins
                .as_ref()
                .map_or(0, |rows| rows.capacity() * std::mem::size_of::<Origin>())
    }
}

pub fn displayed(value: i64) -> i64 {
    UnitSupplyInputs::STEP.round(value)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DisplayedInputs {
    asked: i64,
    received: i64,
    from_state: i64,
    air_drops: i64,
    disruption: i64,
    division_demand: (i32, i64),
    airplane_demand: (i32, i64),
    ship_demand: (i32, i64),
}

pub fn record_displayed(
    current: Option<Inputs>,
    record: &mut collector_projection::projection::Record<'_>,
) {
    match current {
        Some(current) => {
            let words = [
                1_i64,
                displayed(current.asked),
                displayed(current.received),
                displayed(current.from_state),
                displayed(current.air_drops),
                displayed(current.disruption),
                i64::from(current.division_demand.count),
                displayed(current.division_demand.value),
                i64::from(current.airplane_demand.count),
                displayed(current.airplane_demand.value),
                i64::from(current.ship_demand.count),
                displayed(current.ship_demand.value),
            ];
            record.words(Some(words.as_slice()));
        }
        None => record.word(0),
    }
}

pub fn displayed_inputs(current: Option<Inputs>) -> Option<DisplayedInputs> {
    current.map(|current| DisplayedInputs {
        asked: displayed(current.asked),
        received: displayed(current.received),
        from_state: displayed(current.from_state),
        air_drops: displayed(current.air_drops),
        disruption: displayed(current.disruption),
        division_demand: (
            current.division_demand.count,
            displayed(current.division_demand.value),
        ),
        airplane_demand: (
            current.airplane_demand.count,
            displayed(current.airplane_demand.value),
        ),
        ship_demand: (
            current.ship_demand.count,
            displayed(current.ship_demand.value),
        ),
    })
}

fn demand(value: Demand) -> UnitSupplyDemand {
    UnitSupplyDemand {
        count: value.count,
        value: displayed(value.value),
    }
}

pub fn project(current: Option<Inputs>, origins: Option<&[Origin]>) -> Option<UnitSupplyInputs> {
    current.map(|current| UnitSupplyInputs {
        asked: displayed(current.asked),
        received: displayed(current.received),
        from_state: displayed(current.from_state),
        air_drops: displayed(current.air_drops),
        disruption: displayed(current.disruption),
        division_demand: demand(current.division_demand),
        airplane_demand: demand(current.airplane_demand),
        ship_demand: demand(current.ship_demand),
        origins: origins.map(|origins| {
            engine_allocation::owned_vec(engine_allocation::collect_vec(origins.iter().map(
                |origin| UnitSupplyOrigin {
                    province: origin.province,
                    requested: displayed(origin.requested),
                    received: displayed(origin.received),
                },
            )))
        }),
    })
}

pub fn project_division(
    current: Option<Inputs>,
    origins: Option<&[Origin]>,
) -> Option<DivisionSupplyFooter> {
    project(current, origins).map(Into::into)
}

pub fn matches(
    current: Option<Inputs>,
    origins: Option<&[Origin]>,
    previous: &Recorded<Option<UnitSupplyInputs>>,
) -> bool {
    let Recorded::Value(previous) = previous else {
        return false;
    };
    match (current, previous) {
        (None, None) => true,
        (Some(current), Some(previous)) => {
            displayed(current.asked) == previous.asked
                && displayed(current.received) == previous.received
                && displayed(current.from_state) == previous.from_state
                && displayed(current.air_drops) == previous.air_drops
                && displayed(current.disruption) == previous.disruption
                && demand(current.division_demand) == previous.division_demand
                && demand(current.airplane_demand) == previous.airplane_demand
                && demand(current.ship_demand) == previous.ship_demand
                && match (origins, &previous.origins) {
                    (None, None) => true,
                    (Some(current), Some(previous)) => {
                        current.len() == previous.len()
                            && current.iter().zip(previous).all(|(a, b)| {
                                a.province == b.province
                                    && displayed(a.requested) == b.requested
                                    && displayed(a.received) == b.received
                            })
                    }
                    _ => false,
                }
        }
        _ => false,
    }
}

pub fn matches_division(
    current: Option<Inputs>,
    origins: Option<&[Origin]>,
    previous: &Recorded<Option<DivisionSupplyFooter>>,
) -> bool {
    let Recorded::Value(previous) = previous else {
        return false;
    };
    match (current, previous) {
        (None, None) => true,
        (Some(current), Some(previous)) => {
            displayed(current.asked) == previous.asked
                && displayed(current.received) == previous.received
                && displayed(current.from_state) == previous.from_state
                && displayed(current.air_drops) == previous.air_drops
                && displayed(current.disruption) == previous.disruption
                && demand(current.division_demand) == previous.division_demand
                && demand(current.airplane_demand) == previous.airplane_demand
                && demand(current.ship_demand) == previous.ship_demand
                && match (origins, &previous.origins) {
                    (None, None) => true,
                    (Some(current), Some(previous)) => {
                        current.len() == previous.len()
                            && current.iter().zip(previous).all(|(a, b)| {
                                a.province == b.province
                                    && displayed(a.requested) == b.requested
                                    && displayed(a.received) == b.received
                            })
                    }
                    _ => false,
                }
        }
        _ => false,
    }
}
