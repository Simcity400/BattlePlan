use crate::{
    clock::qpc,
    table_capture::{Arena, CaptureRows, grow_capacity, grow_vec},
    table_conversion::table,
};
use engine_allocation::{copy_vec, owned_vec};
use engine_native_memory::{Memory, walk::Outcome};
use engine_scripts::saved_event_targets as native;
use replay_data::{rows::GlobalSavedEventTargetRow, rows::TableId, rows::tables};
use replay_frame::frame::TableView;
pub const N: usize = 1;
pub const TABLES: [TableId; N] = [TableId::GlobalSavedEventTargets];
pub type Capacities = native::Demand;
pub struct Captured {
    rows: CaptureRows<native::Row>,
    text: Arena<u8>,
    required: native::Demand,
}
impl Captured {
    pub fn vacant() -> Self {
        Self::with_capacities(&Capacities::default())
    }
    pub fn with_capacities(c: &Capacities) -> Self {
        Self {
            rows: CaptureRows::new(c.rows),
            text: Arena::new(c.bytes),
            required: Default::default(),
        }
    }
    pub fn reset(&mut self) {
        self.rows.reset();
        self.text.reset();
        self.required = Default::default();
    }
    pub fn allocated_bytes(&self) -> usize {
        self.rows.allocated_bytes() + self.text.allocated_bytes()
    }
    pub fn grow(&mut self, c: &mut Capacities) {
        grow_capacity(&mut c.rows, self.required.rows);
        grow_capacity(&mut c.bytes, self.required.bytes);
        self.rows.grow(&mut c.rows);
        grow_vec(&mut self.text.first, c.bytes);
    }
    pub fn capture(&mut self, memory: &impl Memory, base: usize, state: usize) -> [u64; N] {
        self.reset();
        let _reads = crate::read_accounting::table(TABLES[0]);
        let begin = qpc();
        let result = native::walk(
            memory,
            base,
            state,
            &mut self.rows.rows,
            &mut self.text.first,
        );
        self.rows.outcome = result.outcome;
        self.text.len = result.bytes;
        self.text.required = result.required.bytes;
        self.required = result.required;
        [qpc().saturating_sub(begin).max(0) as u64]
    }
    pub fn outcomes(&self) -> [Outcome; N] {
        [self.rows.outcome]
    }
    pub fn tables(&self) -> [TableView; N] {
        [table::<tables::GlobalSavedEventTargets, _>(
            self.rows.outcome,
            &self.rows.rows,
            |r| GlobalSavedEventTargetRow {
                ordinal: r.ordinal,
                name: owned_vec(copy_vec(
                    &self.text.first[r.name_start..r.name_start + r.name_len],
                )),
                state: r.state,
                country: r.country,
                character: r.character,
                live: r.live,
                character_leader: r.character_leader,
            },
        )]
    }
}
