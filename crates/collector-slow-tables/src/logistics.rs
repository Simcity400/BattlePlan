use crate::{clock::qpc, table_capture::CaptureRows, table_conversion::table};
use engine_land_inputs::clogistics_status as native;
use engine_land_inputs::clogistics_status::availability;
use engine_native_memory::{Memory, walk::Outcome};
use replay_data::{
    cadence::SKIPPED_REASON, cadence::should_walk, rows::EquipmentAvailabilityRow,
    rows::LogisticsEquipmentRow, rows::TableId, rows::tables,
};
use replay_frame::frame::TableView;

pub const N: usize = 2;
pub const TABLES: [TableId; N] = [TableId::LogisticsEquipment, TableId::EquipmentAvailability];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Capacities {
    rows: usize,
    available: usize,
}

collector_primitives::capacity_max!(Capacities { rows, available });
impl Capacities {
    pub fn presize(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
    ) -> Result<(), &'static str> {
        self.raise(native::row_demand(memory, base, state)?);
        Ok(())
    }
    pub fn raise(&mut self, rows: usize) {
        self.rows = self.rows.max(rows);
    }
}

pub struct Captured {
    rows: CaptureRows<native::Row>,
    available: CaptureRows<availability::Row>,
    kinds: Vec<availability::Kind>,
    daily_released: bool,
    last_capacity: Capacities,
}

impl Captured {
    pub fn fail_capture(&mut self, hour: i32, force_full: bool, reason: &'static str) {
        self.rows
            .fail(super::failed_capture(TABLES[0], hour, force_full, reason));
        self.available
            .fail(super::failed_capture(TABLES[1], hour, force_full, reason));
    }
    pub fn vacant() -> Self {
        Self::with_capacities(&Capacities::default())
    }
    pub fn with_capacities(capacity: &Capacities) -> Self {
        Self {
            rows: CaptureRows::new(capacity.rows),
            available: CaptureRows::new(capacity.available),
            kinds: Vec::new(),
            daily_released: false,
            last_capacity: *capacity,
        }
    }
    pub fn reset(&mut self) {
        self.rows.reset();
        self.available.reset();
    }
    pub fn allocated_bytes(&self) -> usize {
        self.rows.allocated_bytes()
            + self.available.allocated_bytes()
            + self.kinds.capacity() * size_of::<availability::Kind>()
    }
    pub fn release_daily(&mut self) {
        if self.daily_released {
            return;
        }
        self.last_capacity.rows = self.last_capacity.rows.max(self.rows.rows.len());
        self.last_capacity.available = self.last_capacity.available.max(self.available.rows.len());
        self.rows.release();
        self.available.release();
        self.kinds = Vec::new();
        self.daily_released = true;
    }
    pub fn grow(&mut self, capacity: &mut Capacities) {
        if self.daily_released {
            self.rows.record_demand(&mut capacity.rows);
            self.available.record_demand(&mut capacity.available);
        } else {
            self.rows.grow(&mut capacity.rows);
            self.available.grow(&mut capacity.available);
        }
        self.last_capacity = *capacity;
    }
    pub fn capture(
        &mut self,
        memory: &impl Memory,
        base: usize,
        game_state: usize,
        hour: i32,
        force_full: bool,
    ) -> [u64; N] {
        self.reset();
        if !should_walk(TABLES[0], hour, force_full) {
            self.rows.outcome = Outcome::Unavailable {
                reason: SKIPPED_REASON,
            };
            self.available.outcome = Outcome::Unavailable {
                reason: SKIPPED_REASON,
            };
            return [0; N];
        }
        if self.daily_released {
            self.daily_released = false;
            crate::table_capture::grow_vec(&mut self.rows.rows, self.last_capacity.rows);
            crate::table_capture::grow_vec(&mut self.available.rows, self.last_capacity.available);
        }
        let started = qpc();
        {
            let _reads = crate::read_accounting::table(TABLES[0]);
            self.rows.outcome = native::walk(memory, base, game_state, &mut self.rows.rows);
            crate::logistics_balance::fill(
                memory,
                base,
                &mut self.rows.rows[..self.rows.outcome.len()],
            );
        }
        let split = qpc();
        {
            let _reads = crate::read_accounting::table(TABLES[1]);
            self.available.outcome = availability::walk(
                memory,
                base,
                game_state,
                &mut self.kinds,
                &mut self.available.rows,
            );
        }
        let ended = qpc();
        [
            split.saturating_sub(started).max(0) as u64,
            ended.saturating_sub(split).max(0) as u64,
        ]
    }
    pub fn outcomes(&self) -> [Outcome; N] {
        [self.rows.outcome, self.available.outcome]
    }
    pub fn tables(&self) -> [TableView; N] {
        [
            table::<tables::LogisticsEquipment, _>(
            self.rows.outcome,
            &self.rows.rows,
            |row| LogisticsEquipmentRow {
                country: row.country,
                archetype: row.archetype,
                token: row.token,
                balance_raw: row.balance_raw,
                stock_raw: row.stock_raw,
                available_raw: replay_data::rows::Recorded::Value(row.available_raw),
            },
            ),
            table::<tables::EquipmentAvailability, _>(
                self.available.outcome,
                &self.available.rows,
                |row| EquipmentAvailabilityRow {
                    country: row.country,
                    archetype: row.archetype,
                    token: row.token,
                    state: row.state,
                },
            ),
        ]
    }
}
