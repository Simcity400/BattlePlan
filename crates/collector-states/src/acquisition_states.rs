#[cfg(test)]
use engine_native_memory::memory::SliceMemory;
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

#[cfg(any(test, feature = "test-support"))]
pub mod tests {
    use super::*;
    use engine_native_parts::{cbuilding_database, cbuilding_template};
    #[cfg(test)]
    use engine_native::cgame_state;
        #[cfg(test)]
    use std::cell::RefCell;

    pub const STATE: usize = 0x1000;
    #[cfg(test)]
    const ROOT: usize = 0x1800;
    pub const FIRST: usize = 0x2000;
    #[cfg(test)]
    const LAST: usize = 0x4000;

    #[cfg(test)]
    fn put<const N: usize>(bytes: &mut [u8], at: usize, value: [u8; N]) {
        bytes[at..at + N].copy_from_slice(&value);
    }

    #[cfg(test)]
    fn fixture() -> Vec<u8> {
        let mut bytes = vec![0; 0x6000];
        let root = STATE + cgame_state::STATES;
        put(&mut bytes, root, (ROOT as u64).to_le_bytes());
        put(&mut bytes, root + 8, 5_u32.to_le_bytes());
        put(&mut bytes, root + 12, 4_u32.to_le_bytes());
        for (slot, pointer) in [
            (0, u64::MAX),
            (1, FIRST as u64),
            (3, LAST as u64),
            (4, u64::MAX),
        ] {
            put(&mut bytes, ROOT + slot * 8, pointer.to_le_bytes());
        }
        for (pointer, row, flag) in [
            (
                FIRST,
                cstate::Row {
                    id: 1,
                    owner: 0,
                    controller: 0xffff_fffe,
                    ..Default::default()
                },
                2,
            ),
            (
                LAST,
                cstate::Row {
                    id: 3,
                    owner: 0x8000_0001,
                    controller: 0,
                    ..Default::default()
                },
                255,
            ),
        ] {
            put(
                &mut bytes,
                pointer,
                (cstate::VTABLE_RVA.0 as u64).to_le_bytes(),
            );
            put(&mut bytes, pointer + cstate::ID, row.id.to_le_bytes());
            put(&mut bytes, pointer + cstate::OWNER, row.owner.to_le_bytes());
            put(
                &mut bytes,
                pointer + cstate::CONTROLLER,
                row.controller.to_le_bytes(),
            );
            bytes[pointer + cstate::DEMILITARIZED] = flag;
            for field in [cstate::PRIMARY_DISPLAY_NAME, cstate::SECONDARY_DISPLAY_NAME] {
                put(
                    &mut bytes,
                    pointer + field + engine_native_memory::msvc_string::CAPACITY,
                    15_u64.to_le_bytes(),
                );
            }
        }
        bytes
    }

    const DATABASE: usize = 0x0331_0000;
    const DEFINITION: usize = 0x0331_1000;
    const MAXIMUM: i32 = 5;
    const PER_LEVEL: i64 = -10_000;

    fn movement_globals() -> [(usize, [u8; 8]); 5] {
        [
            (
                cbuilding_database::SINGLETON_RVA.0,
                (DATABASE as u64).to_le_bytes(),
            ),
            (DATABASE + 0x3b0, (DEFINITION as u64).to_le_bytes()),
            (
                DEFINITION + cbuilding_template::SCOPE,
                i64::from(MAXIMUM).to_le_bytes(),
            ),
            (
                DEFINITION + cbuilding_template::LOOKUP_ENABLED_CANDIDATE,
                [0; 8],
            ),
            (0x033e_5080, PER_LEVEL.to_le_bytes()),
        ]
    }

    fn carry_globals() -> [(usize, [u8; 16]); 5] {
        [
            (DEFINITION + 0x8, [0x2f; 16]),
            (DEFINITION + 0x2b8, [0; 16]),
            (DEFINITION + 0x2e0, [3; 16]),
            (DATABASE + 0x40, [0; 16]),
            (0x033e_5274, [0; 16]),
        ]
    }

    pub struct Movement<M>(pub M);

    fn overlay(at: usize, bytes: &[u8], address: usize, destination: &mut [u8]) -> bool {
        let Some(start) = address.checked_sub(at) else {
            return false;
        };
        let Some(end) = start
            .checked_add(destination.len())
            .filter(|end| *end <= bytes.len())
        else {
            return false;
        };
        destination.copy_from_slice(&bytes[start..end]);
        true
    }

    impl<M: Memory> Memory for Movement<M> {
        fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
            for (at, bytes) in movement_globals() {
                if overlay(at, &bytes, address, destination) {
                    return true;
                }
            }
            for (at, bytes) in carry_globals() {
                if overlay(at, &bytes, address, destination) {
                    return true;
                }
            }
            self.0.copy(address, destination)
        }
    }

    #[cfg(test)]
    fn request(capacity: usize) -> Request {
        let mut flags = state_flags::Capacities::default();
        flags.raise_for_states(2);
        Request {
            census: acquisition_gather::Request {
                base: 0,
                game_state: STATE,
                payload: vec![cstate::Row::default(); capacity],
            },
            names: Names {
                bytes: vec![0; 64],
                len: 0,
                required: 0,
            },
            visitor: state_flags::Captured::with_capacities(&flags),
            inputs: Inputs::default(),
            store: None,
            countries: None,
            occupation_store: None,
        }
    }

    #[cfg(test)]
    struct Traced<'a> {
        bytes: &'a [u8],
        calls: RefCell<Vec<(usize, usize)>>,
        fault: Option<usize>,
    }
    #[cfg(test)]
    impl<'a> Traced<'a> {
        #[cfg(test)]
        fn new(bytes: &'a [u8]) -> Self {
            Self {
                bytes,
                calls: RefCell::default(),
                fault: None,
            }
        }
    }
    #[cfg(test)]
    impl Memory for Traced<'_> {
        fn copy(&self, address: usize, output: &mut [u8]) -> bool {
            let index = self.calls.borrow().len();
            self.calls.borrow_mut().push((address, output.len()));
            if self.fault == Some(index) {
                return false;
            }
            Movement(SliceMemory {
                base: 0,
                bytes: self.bytes,
            })
            .copy(address, output)
        }
    }


    #[cfg(test)]
    fn infrastructure_snapshot(bytes: &[u8], trace: &[(usize, usize)]) -> std::ops::Range<usize> {
        let alone = Traced::new(bytes);
        let mut rows = vec![cstate::Row::default(); 2];
        cstate::infrastructure_map::snapshot(&alone, 0, STATE, Outcome::Rows { len: 2 }, &mut rows);
        let alone = alone.calls.into_inner();
        let start = trace
            .windows(alone.len())
            .rposition(|reads| reads == alone.as_slice())
            .unwrap();
        start..start + alone.len()
    }

    #[test]
    fn growing_states_fills_the_first_census_without_repeating_its_root() {
        let bytes = fixture();
        let memory = Traced::new(&bytes);
        let mut request = request(0);
        request.visitor = state_flags::Captured::default();
        let report = request.run(&memory);
        assert_eq!(report.census.result, Outcome::Rows { len: 2 });
        assert_eq!(request.census.payload[1].id, 3);
        assert_eq!(request.inputs.outcome, Outcome::Rows { len: 2 });
        assert_eq!(
            memory
                .calls
                .borrow()
                .iter()
                .filter(|(at, _)| *at == STATE + cgame_state::STATES)
                .count(),
            4
        );
    }

    #[test]
    fn fraction_control_failure_preserves_existing_states_names_and_flags() {
        let bytes = fixture();
        let mut healthy = request(2);
        healthy.inputs = Inputs::with_capacity(2).unwrap();
        let observed = Traced::new(&bytes);
        healthy.run(&observed);
        let trace = observed.calls.into_inner();
        let fault = trace[..infrastructure_snapshot(&bytes, &trace).start]
            .iter()
            .rposition(|(address, _)| *address == cbuilding_database::SINGLETON_RVA.0)
            .unwrap();
        let mut memory = Traced::new(&bytes);
        memory.fault = Some(fault);
        let mut captured = request(2);
        captured.inputs = Inputs::with_capacity(2).unwrap();
        let report = captured.run(&memory);
        assert_eq!(report.census.result, Outcome::Rows { len: 2 });
        assert_eq!(captured.census.payload, healthy.census.payload);
        assert_eq!(captured.names.len, healthy.names.len);
        assert_eq!(captured.visitor.outcomes(), [Outcome::Rows { len: 2 }]);
        assert_eq!(captured.inputs.required(), 2);
        assert_eq!(captured.inputs.fraction(1), None);
        assert_eq!(captured.inputs.fraction(3), None);
        assert_eq!(healthy.inputs.fraction(1), Some(0));
        assert_eq!(healthy.inputs.fraction(3), Some(0));
    }

    #[cfg(test)]
    mod carry;
}
