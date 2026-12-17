use collector_primitives::{
    clock::qpc,
    table_capture::{CaptureRows, grow_capacity, grow_vec},
};
use collector_projection::table_conversion::table;
use engine_allocation::{copy_vec, default_vec, owned_vec};
use engine_native_memory::{Memory, walk::Outcome};
use engine_native::cstate;
use replay_data::{rows::StateFlagRow, rows::TableId, rows::tables};
use replay_frame::frame::TableView;
use std::mem::size_of;

pub const N: usize = 1;
pub const TABLES: [TableId; N] = [TableId::StateFlags];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Capacities {
    pub rows: usize,
}

collector_primitives::capacity_max!(Capacities { rows });

impl Capacities {
    pub fn raise_for_states(&mut self, states: usize) {
        self.rows = self.rows.max(states);
    }
}

pub struct Captured {
    rows: CaptureRows<cstate::FlagRow>,
    pub first: Vec<cstate::Source>,
    seen: usize,
    pub source: Outcome,
    pub required: usize,
    acquired_ticks: Option<u64>,
    source_failure: Option<&'static str>,
}

impl Default for Captured {
    fn default() -> Self {
        let mut rows = CaptureRows::new(0);
        rows.outcome = collector_extended_support::outcomes::MISSING;
        Self {
            rows,
            first: Vec::new(),
            seen: 0,
            source: collector_extended_support::outcomes::MISSING,
            required: 0,
            acquired_ticks: None,
            source_failure: None,
        }
    }
}

impl Captured {

    pub fn with_capacities(capacity: &Capacities) -> Self {
        Self {
            rows: CaptureRows::new(capacity.rows),
            first: owned_vec(default_vec(capacity.rows)),
            seen: 0,
            source: collector_extended_support::outcomes::MISSING,
            required: 0,
            acquired_ticks: None,
            source_failure: None,
        }
    }
    pub fn reset(&mut self) {
        self.rows.reset();
        self.seen = 0;
        self.source = collector_extended_support::outcomes::MISSING;
        self.required = 0;
        self.acquired_ticks = None;
        self.source_failure = None;
    }
    pub fn allocated_bytes(&self) -> usize {
        self.rows.allocated_bytes()
            + self.first.capacity() * size_of::<cstate::Source>()
            + self
                .rows
                .rows
                .iter()
                .map(|row| row.border_conflict_countries.capacity() * size_of::<[i32; 2]>())
                .sum::<usize>()
    }
    pub fn grow(&mut self, capacity: &mut Capacities) {
        grow_capacity(&mut capacity.rows, self.required);
        self.rows.grow(&mut capacity.rows);
        grow_vec(&mut self.first, capacity.rows);
    }
    pub fn visit(&mut self, source: cstate::Source) {
        if self.source_failure.is_none() {
            match self
                .seen
                .checked_add(1)
                .ok_or("state visitor demand overflow")
                .and_then(|required| {
                    engine_native_memory::walk::Buffer::Growing(&mut self.first).ensure(required)
                }) {
                Ok(_) => {}
                Err(reason) => self.source_failure = Some(reason),
            }
        }
        if let Some(row) = self.first.get_mut(self.seen) {
            *row = source;
        }
        self.seen = self.seen.saturating_add(1);
        self.required = self.required.max(self.seen);
    }

    pub fn finish(&mut self, outcome: Outcome) {
        if let Some(reason) = self.source_failure {
            self.source = Outcome::Unavailable { reason };
            return;
        }
        let capacity = self.first.len();
        self.source = match outcome {
            Outcome::Unavailable { .. } => outcome,
            _ if outcome.len() != self.seen => Outcome::Unavailable {
                reason: "state visitor and source row count disagree",
            },
            _ => {
                let missing = match outcome {
                    Outcome::Truncated { unread_rows, .. } => unread_rows as usize,
                    _ => 0,
                };
                let total = outcome.len().saturating_add(missing);
                self.required = self.required.max(total);
                let stored = outcome.len().min(capacity);
                if total == stored {
                    Outcome::Rows { len: stored }
                } else {
                    collector_extended_support::outcomes::truncated_source(
                        stored,
                        total.saturating_sub(stored),
                    )
                }
            }
        };
    }

    pub fn completed_sources(&self) -> (&[cstate::Source], Outcome, usize) {
        (&self.first[..self.source.len()], self.source, self.required)
    }

    pub fn fail_sources(&mut self, reason: &'static str) {
        self.release_sources();
        self.source = Outcome::Unavailable { reason };
        self.rows.outcome = Outcome::Unavailable { reason };
        self.acquired_ticks = Some(0);
    }

    fn release_sources(&mut self) {
        let len = self.first.len().min(self.seen);
        self.first[..len].fill(cstate::Source::default());
    }

    pub fn capture(&mut self, memory: &impl Memory, base: usize, state: usize) -> [u64; N] {
        if let Some(ticks) = self.acquired_ticks.take() {
            return [ticks];
        }
        self.acquire(memory, base, state)
    }

    pub fn acquire_owned(&mut self, memory: &impl Memory, base: usize, state: usize) {
        if let Err(reason) =
                engine_native_memory::walk::Buffer::Growing(&mut self.rows.rows).ensure(self.source.len())
        {
            self.fail_sources(reason);
            return;
        }
        self.acquired_ticks = Some(self.acquire(memory, base, state)[0]);
    }

    fn acquire(&mut self, memory: &impl Memory, base: usize, state: usize) -> [u64; N] {
        let _reads = collector_memory::read_accounting::table(TABLES[0]);
        let begin = qpc();
        self.rows.outcome = cstate::read_flags(
            memory,
            base,
            state,
            &self.first,
            self.source,
            &mut self.rows.rows,
        );
        self.release_sources();
        self.source = collector_extended_support::outcomes::MISSING;
        [qpc().saturating_sub(begin).max(0) as u64]
    }
    pub fn outcomes(&self) -> [Outcome; N] {
        [self.rows.outcome]
    }
    pub fn rows(&self) -> Result<&[cstate::FlagRow], &'static str> {
        match self.rows.outcome {
            Outcome::Rows { len } => self
                .rows
                .rows
                .get(..len)
                .ok_or("state flag rows exceed buffer"),
            Outcome::Unavailable { reason } => Err(reason),
            Outcome::Truncated { .. } => Err("border demand state flags truncated"),
        }
    }
    pub fn tables(&self) -> [TableView; N] {
        [table::<tables::StateFlags, _>(
            self.outcomes()[0],
            &self.rows.rows,
            |r| StateFlagRow {
                state: r.state,
                demilitarized: r.demilitarized,
                border_conflict_active: replay_data::rows::Recorded::Value(
                    r.border_conflict_active,
                ),
                border_conflict_countries: replay_data::rows::Recorded::Value(owned_vec(copy_vec(
                    &r.border_conflict_countries,
                ))),
            },
        )]
    }
}

