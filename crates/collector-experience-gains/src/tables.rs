use crate::{
    clock::qpc,
    experience_gains as producer,
    table_capture::{CaptureRows, grow_vec},
    table_conversion::table,
};
use engine_native_memory::{Memory, walk::Outcome};
use replay_data::{rows::CountryExperienceGainRow, rows::TableId, rows::tables};
use replay_frame::frame::TableView;

pub const N: usize = 1;
pub const TABLES: [TableId; N] = [TableId::CountryExperienceGains];
pub type Capacities = usize;
pub struct Captured {
    rows: CaptureRows<CountryExperienceGainRow>,
}
impl Captured {
    pub fn vacant() -> Self {
        Self::with_capacities(&0)
    }
    pub fn fail(&mut self, reason: &'static str) {
        self.rows.fail(Outcome::Unavailable { reason });
    }

    pub fn with_capacities(capacity: &Capacities) -> Self {
        Self {
            rows: CaptureRows::new(*capacity),
        }
    }
    pub fn reset(&mut self) {
        self.rows.reset();
    }
    pub fn allocated_bytes(&self) -> usize {
        self.rows.allocated_bytes()
    }
    pub fn grow(&mut self, capacity: &mut Capacities) {
        grow_vec(&mut self.rows.rows, *capacity);
    }
    pub fn capture(&mut self, memory: &impl Memory, base: usize, state: usize) -> [u64; N] {
        self.reset();
        let _reads = crate::read_accounting::table(TableId::CountryExperienceGains);
        let start = qpc();
        self.rows.outcome = match producer::drain(memory, base, state, &mut self.rows.rows) {
            Ok(len) => Outcome::Rows { len },
            Err(reason) => Outcome::Unavailable { reason },
        };
        [qpc().saturating_sub(start).max(0) as u64]
    }
    pub fn outcomes(&self) -> [Outcome; N] {
        [self.rows.outcome]
    }
    pub fn tables(&self) -> [TableView; N] {
        [table::<tables::CountryExperienceGains, _>(
            self.rows.outcome,
            &self.rows.rows,
            Clone::clone,
        )]
    }
}
