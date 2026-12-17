use crate::{
    clock::qpc,
    table_capture::{Arena, CaptureRows},
    table_conversion::{table, unavailable},
    world_input_changes::{self as changes, Changes, Domain, Held, Plan},
};
use engine_allocation::{copy_vec, owned_vec};
use engine_native_memory::{Memory, walk::Outcome};
use engine_native::cprovince;
use replay_data::{rows::ProvinceNameRow, rows::TableId, rows::tables};
use replay_frame::frame::TableView;
use std::sync::Mutex;

pub const N: usize = 1;
pub const TABLES: [TableId; N] = [TableId::ProvinceNames];

type Names = (Vec<cprovince::NameRow>, Vec<u8>);

static HELD: Mutex<Held<Names>> = Mutex::new(Held::new((Vec::new(), Vec::new())));

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub struct Capacities {
    rows: usize,
    bytes: usize,
}

collector_primitives::capacity_max!(Capacities { rows, bytes });

impl Capacities {
    pub fn presize(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
    ) -> Result<(), &'static str> {
        let demand = cprovince::count_names(memory, base, state);
        let rows = collector_extended_support::demand::rows(demand.outcome)?;
        crate::country_scale::raise(&mut self.rows, rows);
        crate::country_scale::raise(&mut self.bytes, demand.required_bytes);
        Ok(())
    }
}

pub struct Captured {
    names: CaptureRows<cprovince::NameRow>,
    bytes: Arena<u8>,
}
impl Captured {
    pub fn fail_capture(&mut self, hour: i32, force_full: bool, reason: &'static str) {
        self.names
            .fail(super::failed_capture(TABLES[0], hour, force_full, reason));
    }

    pub fn vacant() -> Self {
        Self::with_capacities(&Capacities { rows: 0, bytes: 0 })
    }

    pub fn with_capacities(capacity: &Capacities) -> Self {
        Self {
            names: CaptureRows::new(capacity.rows),
            bytes: Arena::new(capacity.bytes),
        }
    }
    pub fn reset(&mut self) {
        self.names.reset();
        self.bytes.reset();
    }
    pub fn allocated_bytes(&self) -> usize {
        self.names.allocated_bytes() + self.bytes.allocated_bytes()
    }
    pub fn grow(&mut self, capacity: &mut Capacities) {
        self.names.grow(&mut capacity.rows);
        self.bytes.grow(&mut capacity.bytes);
    }
    pub fn capture(
        &mut self,
        memory: &impl Memory,
        base: usize,
        game_state: usize,
        hour: i32,
        force_full: bool,
    ) -> [u64; N] {
        self.capture_held(
            memory,
            base,
            game_state,
            hour,
            force_full,
            &changes::Observer,
            &HELD,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the hourly capture operands (memory, base, game state, hour, full flag) travel beside the change source and held names"
    )]
    fn capture_held(
        &mut self,
        memory: &impl Memory,
        base: usize,
        game_state: usize,
        hour: i32,
        force_full: bool,
        changes: &impl Changes,
        held: &Mutex<Held<Names>>,
    ) -> [u64; N] {
        let _reads = crate::read_accounting::table(TABLES[0]);
        self.reset();
        if !replay_data::cadence::should_walk(TABLES[0], hour, force_full) {
            self.names.outcome = Outcome::Unavailable {
                reason: replay_data::cadence::SKIPPED_REASON,
            };
            return [0];
        }
        let started = qpc();
        let mut held = held.try_lock().ok();
        let plan = held.as_ref().map_or(Plan::READ, |held| {
            held.plan(Domain::ProvinceNames, changes, force_full)
        });
        if plan.carry
            && let Some(held) = &held
        {
            let (rows, bytes) = held.carried(Domain::ProvinceNames);
            let ensured = (
                engine_native_memory::walk::Buffer::Growing(&mut self.names.rows).ensure(rows.len()),
                engine_native_memory::walk::Buffer::Growing(&mut self.bytes.first).ensure(bytes.len()),
            );
            self.names.outcome = match ensured {
                (Ok(_), Ok(_)) => {
                    self.names.rows[..rows.len()].copy_from_slice(rows);
                    self.bytes.first[..bytes.len()].copy_from_slice(bytes);
                    self.bytes.len = bytes.len();
                    self.bytes.required = bytes.len();
                    Outcome::Rows { len: rows.len() }
                }
                (Err(reason), _) | (_, Err(reason)) => Outcome::Unavailable { reason },
            };
            return [qpc().saturating_sub(started).max(0) as u64];
        }
        let first = cprovince::walk_names(
            memory,
            base,
            game_state,
            &mut self.names.rows,
            &mut self.bytes.first,
        );
        self.names.outcome = first.outcome;
        self.bytes.len = first.bytes_len;
        self.bytes.required = first.required_bytes;
        if let Some(held) = &mut held {
            let read = match first.outcome {
                Outcome::Rows { len } => Some((
                    &self.names.rows[..len],
                    &self.bytes.first[..first.bytes_len],
                )),
                _ => None,
            };
            held.settle(
                Domain::ProvinceNames,
                plan.read(Domain::ProvinceNames, changes),
                read.is_some(),
                |(rows, bytes)| {
                    read.is_some_and(|(fresh, text)| {
                        changes::assign(rows, fresh) && changes::assign(bytes, text)
                    })
                },
            );
        }
        [qpc().saturating_sub(started).max(0) as u64]
    }
    pub fn outcomes(&self) -> [Outcome; N] {
        [self.names.outcome]
    }
    pub fn tables(&self) -> [TableView; N] {
        let outcome = self.outcomes()[0];
        let Some(bytes) = self.bytes.first.get(..self.bytes.len) else {
            return [unavailable("province name arena length invalid")];
        };
        let Some(rows) = self.names.rows.get(..outcome.len()) else {
            return [unavailable("province name row count invalid")];
        };
        let text = |r: &cprovince::NameRow| {
            r.start
                .checked_add(r.len)
                .and_then(|end| bytes.get(r.start..end))
        };
        if rows.iter().any(|r| text(r).is_none()) {
            return [unavailable("province name lies outside captured arena")];
        }
        [table::<tables::ProvinceNames, _>(
            outcome,
            &self.names.rows,
            |r| ProvinceNameRow {
                province: r.province,
                name: owned_vec(copy_vec(text(r).unwrap())),
            },
        )]
    }
}
