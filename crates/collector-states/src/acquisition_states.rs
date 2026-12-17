use crate::{acquisition_gather, extended::state_flags};
use collector_primitives::clock::qpc;
use engine_native_memory::{Memory, walk::Outcome};
use engine_native::cstate;
use engine_railways::crailway_manager::fresh_inputs;

mod occupation;
mod state_store;
pub use occupation::{OccupationShard, Store as OccupationStore};
pub use state_store::StateStore;

pub struct Request {
    pub census: acquisition_gather::Request<Vec<cstate::Row>>,
    pub names: Names,
    pub visitor: state_flags::Captured,
    pub inputs: Inputs,
    pub store: Option<Box<StateStore>>,
    pub countries: Option<engine_allocation::SharedBox<engine_native_intelligence::country_memory::Cache>>,
    pub occupation_store: Option<Box<OccupationStore>>,
}

pub struct Inputs {
    pub rows: Vec<fresh_inputs::StateFractionRow>,
    outcome: Outcome,
    required: usize,
    pub occupation: occupation::Occupation,
}

impl Default for Inputs {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            outcome: Outcome::Unavailable {
                reason: "clock unavailable",
            },
            required: 0,
            occupation: Default::default(),
        }
    }
}

impl Inputs {
    pub fn with_capacity(capacity: usize) -> std::io::Result<Self> {
        Ok(Self {
            rows: engine_allocation::default_vec(capacity)?,
            ..Self::default()
        })
    }

    pub fn reset(&mut self) {
        self.occupation.reset();
        self.outcome = Outcome::Unavailable {
            reason: "clock unavailable",
        };
        self.required = 0;
    }

    pub fn fail(&mut self, reason: &'static str) {
        self.occupation.fail(reason);
        self.outcome = Outcome::Unavailable { reason };
    }

    pub fn required(&self) -> usize {
        self.required
    }

    pub fn retain_required(&mut self, required: usize) {
        self.required = self.required.max(required);
    }

    pub fn grow(&mut self, capacity: usize) {
        collector_primitives::table_capture::grow_vec(&mut self.rows, capacity);
    }

    pub fn allocated_bytes(&self) -> usize {
        self.rows.capacity() * std::mem::size_of::<fresh_inputs::StateFractionRow>()
            + self.occupation.bytes()
    }

    fn acquire(&mut self, memory: &impl Memory, base: usize, visitor: &state_flags::Captured) {
        self.acquire_carried(memory, base, visitor, |_| None);
    }

    fn acquire_carried(
        &mut self,
        memory: &impl Memory,
        base: usize,
        visitor: &state_flags::Captured,
        carried: impl FnMut(usize) -> Option<Result<i64, &'static str>>,
    ) {
        let (sources, source, required) = visitor.completed_sources();
        self.required = self.required.max(required);
        if let Outcome::Unavailable { reason } = source {
            self.fail(reason);
            return;
        }
        let capacity = sources.len().max(self.rows.len());
        if engine_allocation::resize_default(&mut self.rows, capacity).is_err() {
            self.fail("state fraction buffer allocation failed");
            return;
        }
        let outcome =
            fresh_inputs::state_fractions_carried(memory, base, sources, &mut self.rows, carried);
        self.outcome = match outcome {
            Outcome::Unavailable { .. } => outcome,
            _ => {
                let len = outcome.len();
                let omitted = self.required.saturating_sub(len);
                match u32::try_from(omitted) {
                    Ok(0) => Outcome::Rows { len },
                    Ok(unread_rows) => Outcome::Truncated { len, unread_rows },
                    Err(_) => Outcome::Unavailable {
                        reason: "state fraction demand overflow",
                    },
                }
            }
        };
    }

    pub fn fraction(&self, state: u32) -> Option<i64> {
        let rows = self.rows.get(..self.outcome.len())?;
        rows.binary_search_by_key(&state, |row| row.state)
            .ok()
            .and_then(|index| rows[index].fraction.ok())
    }
}

#[derive(Default)]
pub struct Names {
    bytes: Vec<u8>,
    len: usize,
    required: usize,
}

impl Names {
    pub fn take(bytes: &mut Vec<u8>) -> Self {
        Self {
            bytes: std::mem::take(bytes),
            len: 0,
            required: 0,
        }
    }

    pub fn restore(self, bytes: &mut Vec<u8>) -> (usize, usize) {
        *bytes = self.bytes;
        (self.len, self.required)
    }
}

#[derive(Clone, Copy, Default)]
pub struct Report {
    pub census: acquisition_gather::Report,
    pub ticks: i64,
    pub occupation_ticks: i64,
}
impl Report {
    pub fn failed(reason: &'static str) -> Self {
        Self {
            census: acquisition_gather::Report {
                result: Outcome::Unavailable { reason },
            },
            ticks: 0,
            occupation_ticks: 0,
        }
    }
}
impl Request {
    pub fn run_parallel(
        &mut self,
        memory: &impl Memory,
        lanes: usize,
        run_shards: &mut dyn FnMut(
            Vec<OccupationShard>,
            &mut dyn FnMut(),
        ) -> Option<Vec<OccupationShard>>,
    ) -> Report {
        self.run_with(memory, lanes, run_shards)
    }

    pub fn run(&mut self, memory: &impl Memory) -> Report {
        self.run_with(memory, 1, &mut |_, _| None)
    }

    fn run_with(
        &mut self,
        memory: &impl Memory,
        lanes: usize,
        run_shards: &mut dyn FnMut(
            Vec<OccupationShard>,
            &mut dyn FnMut(),
        ) -> Option<Vec<OccupationShard>>,
    ) -> Report {
        let _reads = collector_memory::read_accounting::table(replay_data::rows::TableId::States);
        let Self {
            census,
            names,
            visitor,
            inputs,
            store,
            countries,
            occupation_store,
        } = self;
        let (base, game_state) = (census.base, census.game_state);
        let begin = qpc();
        if let Some(store) = store.as_deref_mut() {
            store.begin(memory, base, game_state);
        }
        let report = census.run(|rows| {
            if let Some(store) = store.as_deref_mut()
                && let Some((outcome, walk)) = store.carry(
                    memory,
                    base,
                    game_state,
                    rows,
                    &mut names.bytes,
                    visitor,
                    inputs,
                )
            {
                names.len = walk.bytes_len;
                names.required = walk.required_bytes;
                store.finish(false, outcome.len());
                return walk.outcome;
            }
            let outcome = {
                cstate::walk_with(memory, base, game_state, rows, |source| {
                    visitor.visit(source)
                })
            };
            visitor.finish(outcome);
            cstate::read_continents(memory, base, game_state, outcome, rows);
            let outcome =
                cstate::read_movement_infrastructure(memory, base, game_state, outcome, rows);
            let walk = cstate::read_names_carried_scripted(
                memory,
                game_state,
                outcome,
                rows,
                engine_native_memory::walk::Buffer::Growing(&mut names.bytes),
                |_| None,
                |id| {
                    store
                        .as_deref()
                        .map_or((false, false), |store| store.scripted(id))
                },
            );
            names.len = walk.bytes_len;
            names.required = walk.required_bytes;
            inputs.acquire(memory, base, visitor);
            if let Some(store) = store.as_deref_mut() {
                store.hold(rows, &names.bytes, walk, visitor, inputs);
                store.finish(true, walk.outcome.len());
            }
            walk.outcome
        });
        match store.as_deref_mut() {
            Some(store) => {
                store.infrastructure(memory, base, game_state, report.result, &mut census.payload)
            }
            None => cstate::infrastructure_map::snapshot(
                memory,
                base,
                game_state,
                report.result,
                &mut census.payload,
            ),
        }
        let ticks = qpc() - begin;
        let occupation_begin = qpc();
        let (sources, source_outcome, _) = visitor.completed_sources();
        {
            let _reads = collector_memory::read_accounting::table(
                replay_data::rows::TableId::StateResistance,
            );
            if let Some(store) = occupation_store.as_deref_mut() {
                if let Some(countries) = countries.as_ref() {
                    let cached = countries.view(memory);
                    store.acquire_parallel(
                        &cached,
                        base,
                        game_state,
                        sources,
                        source_outcome,
                        Some(countries),
                        lanes,
                        run_shards,
                    );
                } else {
                    store.acquire_parallel(
                        memory,
                        base,
                        game_state,
                        sources,
                        source_outcome,
                        None,
                        lanes,
                        run_shards,
                    );
                }
                inputs.occupation.publish(store);
            } else {
                inputs.occupation.reset();
            }
        }
        let occupation_ticks = qpc() - occupation_begin;
        visitor.acquire_owned(memory, base, game_state);
        Report {
            census: report,
            ticks,
            occupation_ticks,
        }
    }
}

